use std::collections::HashSet;

use tla_sema::ast::{CONSTANT_DECL_KIND, USER_DEFINED_OP_KIND, VARIABLE_DECL_KIND};
use tla_sema::graph::{Data, Nid};
use tla_value::Value;

use crate::context::Context;
use crate::modules::SeqSet;
use crate::obj::Obj;
use crate::opcode::{
    OPCODE_CAP, OPCODE_CP, OPCODE_CUP, OPCODE_DOMAIN, OPCODE_EQ, OPCODE_EQUIV, OPCODE_FA,
    OPCODE_IN, OPCODE_LNOT, OPCODE_NEG, OPCODE_NOP, OPCODE_NOTEQ, OPCODE_NOTIN, OPCODE_PAIR,
    OPCODE_PRIME, OPCODE_RC, OPCODE_SE, OPCODE_SETDIFF, OPCODE_SOF, OPCODE_SOR, OPCODE_SUBSET,
    OPCODE_SUBSETEQ, OPCODE_TUP, OPCODE_UNION,
};
use crate::tool::conjunct_reorder::MAX_WALK_DEPTH;
use crate::tool::ToolInner;
use crate::values::{LazyValue, MethodValue, SetPredValue, UserValue};

impl ToolInner {
    pub(super) fn has_short_circuit_guard(&self, node: Nid, c: &Context, depth: usize) -> bool {
        let mut visited = HashSet::new();
        self.scan_short_circuit_guard(node, c, depth, &mut visited)
    }

    fn scan_short_circuit_guard(
        &self,
        node: Nid,
        c: &Context,
        depth: usize,
        visited: &mut HashSet<Nid>,
    ) -> bool {
        if node == Nid::NULL || depth > MAX_WALK_DEPTH {
            return true;
        }
        match &self.sema.node(node).data {
            Data::Numeral(_) | Data::Str { .. } => false,
            Data::Label(label) => self.scan_short_circuit_guard(label.body, c, depth + 1, visited),
            Data::LetIn(_) | Data::SubstIn(_) | Data::ApSubstIn(_) => true,
            Data::OpAppl(appl) => {
                if !appl.ranges.is_empty() {
                    return true;
                }
                let code = self.resolved_opcode(appl.operator, c, false);
                match code {
                    OPCODE_NOP | OPCODE_PRIME | OPCODE_LNOT | OPCODE_EQ | OPCODE_NOTEQ
                    | OPCODE_EQUIV | OPCODE_IN | OPCODE_NOTIN | OPCODE_SUBSETEQ | OPCODE_SE
                    | OPCODE_TUP | OPCODE_RC | OPCODE_PAIR | OPCODE_CP | OPCODE_CUP
                    | OPCODE_CAP | OPCODE_SETDIFF | OPCODE_SUBSET | OPCODE_UNION | OPCODE_SOF
                    | OPCODE_SOR | OPCODE_FA | OPCODE_DOMAIN | OPCODE_NEG => appl
                        .operands
                        .iter()
                        .any(|&a| self.scan_short_circuit_guard(a, c, depth + 1, visited)),
                    0 => {
                        if appl
                            .operands
                            .iter()
                            .any(|&a| self.scan_short_circuit_guard(a, c, depth + 1, visited))
                        {
                            return true;
                        }
                        match self.lookup(appl.operator, c, false) {
                            Obj::Node(def) => match self.sema.kind(def) {
                                VARIABLE_DECL_KIND | CONSTANT_DECL_KIND => {
                                    !appl.operands.is_empty()
                                }
                                USER_DEFINED_OP_KIND => {
                                    if self.sema.arity(def) == 0 && appl.operands.is_empty() {
                                        let body = self.op_body(def);
                                        if body != Nid::NULL && visited.insert(body) {
                                            let found = self.scan_short_circuit_guard(
                                                body,
                                                c,
                                                depth + 1,
                                                visited,
                                            );
                                            visited.remove(&body);
                                            return found;
                                        }
                                    }
                                    true
                                }
                                _ => true,
                            },
                            Obj::Value(val) => {
                                if let Some(method) = MethodValue::of(&val) {
                                    return !is_strict_first_order_method(method.signature);
                                }
                                self.value_has_guard(&val, depth + 1, visited)
                            }
                        }
                    }
                    _ => true,
                }
            }
            _ => true,
        }
    }

    fn value_has_guard(&self, value: &Value, depth: usize, visited: &mut HashSet<Nid>) -> bool {
        if depth > MAX_WALK_DEPTH {
            return true;
        }
        match value {
            Value::Set(se) => {
                let elems = se.with_raw_elems(|e| e.to_vec());
                elems
                    .iter()
                    .any(|v| self.value_has_guard(v, depth + 1, visited))
            }
            Value::Tuple(t) => t
                .elems
                .iter()
                .any(|v| self.value_has_guard(v, depth + 1, visited)),
            Value::Record(r) => {
                let vals = crate::lock::lock(&r.values).clone();
                vals.iter()
                    .any(|v| self.value_has_guard(v, depth + 1, visited))
            }
            Value::Fcn(f) => {
                let (dom, vals) = f.with_raw_parts(|d, v| (d.map(<[Value]>::to_vec), v.to_vec()));
                if let Some(dom) = dom {
                    if dom
                        .iter()
                        .any(|v| self.value_has_guard(v, depth + 1, visited))
                    {
                        return true;
                    }
                }
                vals.iter()
                    .any(|v| self.value_has_guard(v, depth + 1, visited))
            }
            Value::Subset(s) => self.value_has_guard(&s.set, depth + 1, visited),
            Value::Union(u) => self.value_has_guard(&u.set, depth + 1, visited),
            Value::Cup(u) => {
                self.value_has_guard(&u.set1, depth + 1, visited)
                    || self.value_has_guard(&u.set2, depth + 1, visited)
            }
            Value::Cap(u) => {
                self.value_has_guard(&u.set1, depth + 1, visited)
                    || self.value_has_guard(&u.set2, depth + 1, visited)
            }
            Value::Diff(d) => {
                self.value_has_guard(&d.set1, depth + 1, visited)
                    || self.value_has_guard(&d.set2, depth + 1, visited)
            }
            Value::SetOfFcns(f) => {
                self.value_has_guard(&f.domain, depth + 1, visited)
                    || self.value_has_guard(&f.range, depth + 1, visited)
            }
            Value::SetOfRcds(r) => r
                .values
                .iter()
                .any(|v| self.value_has_guard(v, depth + 1, visited)),
            Value::SetOfTuples(t) => t
                .sets
                .iter()
                .any(|v| self.value_has_guard(v, depth + 1, visited)),
            Value::Ext(_) => {
                if let Some(lazy) = LazyValue::of(value) {
                    return self.scan_short_circuit_guard(lazy.expr, &lazy.con, depth + 1, visited);
                }
                if SetPredValue::of(value).is_some()
                    || MethodValue::of(value).is_some()
                    || UserValue::of(value).is_some()
                {
                    return true;
                }
                true
            }
            Value::Undef | Value::Null => true,
            Value::Bool(_)
            | Value::Int(_)
            | Value::Str(_)
            | Value::Model(_)
            | Value::Interval(_) => false,
        }
    }

    pub(super) fn without_let_defs(&self, op_defs: &[Nid], c: &Context) -> Context {
        if op_defs.is_empty() {
            return c.clone();
        }
        let mut exclude = HashSet::new();
        for &def in op_defs {
            exclude.insert(def);
            if self.sema.kind(def) == USER_DEFINED_OP_KIND {
                if let Some(params) = &self.sema.op_def(def).params {
                    exclude.extend(params.iter().copied());
                }
            }
        }
        c.without(&exclude)
    }

    pub(super) fn value_has_effect_or_partial(
        &self,
        value: &Value,
        depth: usize,
        visited: &mut HashSet<Nid>,
        check_partial: bool,
    ) -> bool {
        if depth > MAX_WALK_DEPTH {
            return true;
        }
        match value {
            Value::Set(se) => {
                let elems = se.with_raw_elems(|e| e.to_vec());
                if check_partial && !se.is_normalized() && elems.len() > 1 {
                    return true;
                }
                elems
                    .iter()
                    .any(|v| self.value_has_effect_or_partial(v, depth + 1, visited, check_partial))
            }
            Value::Tuple(t) => t
                .elems
                .iter()
                .any(|v| self.value_has_effect_or_partial(v, depth + 1, visited, check_partial)),
            Value::Record(r) => {
                let vals = crate::lock::lock(&r.values).clone();
                vals.iter()
                    .any(|v| self.value_has_effect_or_partial(v, depth + 1, visited, check_partial))
            }
            Value::Fcn(f) => {
                let (dom, vals) = f.with_raw_parts(|d, v| (d.map(<[Value]>::to_vec), v.to_vec()));
                if let Some(dom) = dom {
                    if dom.iter().any(|v| {
                        self.value_has_effect_or_partial(v, depth + 1, visited, check_partial)
                    }) {
                        return true;
                    }
                }
                vals.iter()
                    .any(|v| self.value_has_effect_or_partial(v, depth + 1, visited, check_partial))
            }
            Value::Subset(s) => {
                self.value_has_effect_or_partial(&s.set, depth + 1, visited, check_partial)
            }
            Value::Union(u) => {
                check_partial || self.value_has_effect_or_partial(&u.set, depth + 1, visited, false)
            }
            Value::Cup(u) => {
                check_partial
                    || self.value_has_effect_or_partial(&u.set1, depth + 1, visited, false)
                    || self.value_has_effect_or_partial(&u.set2, depth + 1, visited, false)
            }
            Value::Cap(u) => {
                check_partial
                    || self.value_has_effect_or_partial(&u.set1, depth + 1, visited, false)
                    || self.value_has_effect_or_partial(&u.set2, depth + 1, visited, false)
            }
            Value::Diff(d) => {
                check_partial
                    || self.value_has_effect_or_partial(&d.set1, depth + 1, visited, false)
                    || self.value_has_effect_or_partial(&d.set2, depth + 1, visited, false)
            }
            Value::SetOfFcns(f) => {
                self.value_has_effect_or_partial(&f.domain, depth + 1, visited, check_partial)
                    || self.value_has_effect_or_partial(&f.range, depth + 1, visited, check_partial)
            }
            Value::SetOfRcds(r) => r
                .values
                .iter()
                .any(|v| self.value_has_effect_or_partial(v, depth + 1, visited, check_partial)),
            Value::SetOfTuples(t) => t
                .sets
                .iter()
                .any(|v| self.value_has_effect_or_partial(v, depth + 1, visited, check_partial)),
            Value::Ext(_) => {
                if let Some(lazy) = LazyValue::of(value) {
                    return if check_partial {
                        self.has_partial_expr(lazy.expr, &lazy.con, depth + 1, visited)
                    } else {
                        self.has_observable_side_effect(lazy.expr, &lazy.con, depth + 1, visited)
                    };
                }
                if let Some(sp) = SetPredValue::of(value) {
                    if check_partial {
                        return true;
                    }
                    return self.value_has_effect_or_partial(
                        &sp.base_set(),
                        depth + 1,
                        visited,
                        false,
                    ) || self.has_observable_side_effect(
                        sp.pred_node(),
                        sp.pred_context(),
                        depth + 1,
                        visited,
                    );
                }
                if let Some(method) = MethodValue::of(value) {
                    return if check_partial {
                        true
                    } else {
                        !crate::tool::strict_analysis::is_pure_method_sig(method.signature)
                    };
                }
                if let Some(seq) = UserValue::obj_of::<SeqSet>(value) {
                    return check_partial
                        || self.value_has_effect_or_partial(
                            seq.range(),
                            depth + 1,
                            visited,
                            false,
                        );
                }
                if UserValue::of(value).is_some() {
                    return check_partial;
                }
                true
            }
            Value::Undef | Value::Null => true,
            Value::Bool(_)
            | Value::Int(_)
            | Value::Str(_)
            | Value::Model(_)
            | Value::Interval(_) => false,
        }
    }
}

fn is_strict_first_order_method(sig: &str) -> bool {
    let Some(pos) = sig.find("tlc2.module.") else {
        return false;
    };
    let rest = &sig[pos + 12..];
    let Some((name, _)) = rest.split_once('(') else {
        return false;
    };
    matches!(
        name,
        "Naturals.LE"
            | "Naturals.GEQ"
            | "Naturals.LT"
            | "Naturals.GT"
            | "Naturals.Plus"
            | "Naturals.Minus"
            | "Naturals.Times"
            | "Naturals.DotDot"
            | "Naturals.Divide"
            | "Naturals.Mod"
            | "Naturals.Expt"
            | "Naturals.Nat"
            | "Integers.LE"
            | "Integers.GEQ"
            | "Integers.LT"
            | "Integers.GT"
            | "Integers.Plus"
            | "Integers.Minus"
            | "Integers.Times"
            | "Integers.DotDot"
            | "Integers.Divide"
            | "Integers.Mod"
            | "Integers.Expt"
            | "Integers.Neg"
            | "Integers.Nat"
            | "Integers.Int"
            | "FiniteSets.IsFiniteSet"
            | "FiniteSets.Cardinality"
            | "Sequences.Len"
            | "Sequences.Tail"
            | "Sequences.Cons"
            | "Sequences.Append"
            | "Sequences.Concat"
            | "Sequences.SubSeq"
            | "Sequences.Head"
    )
}
