use std::collections::HashSet;

use tla_sema::ast::USER_DEFINED_OP_KIND;
use tla_sema::graph::{Data, Nid};
use tla_value::Value;

use crate::context::Context;
use crate::obj::Obj;
use crate::opcode::{
    OPCODE_CAP, OPCODE_CASE, OPCODE_CP, OPCODE_CUP, OPCODE_ITE, OPCODE_NOP, OPCODE_SE,
    OPCODE_SETDIFF, OPCODE_SOA, OPCODE_SOF, OPCODE_SOR, OPCODE_SSO, OPCODE_SUBSET, OPCODE_UNION,
};
use crate::tool::conjunct_reorder::MAX_WALK_DEPTH;
use crate::tool::ToolInner;
use crate::values::{LazyValue, MethodValue, SetPredValue, UserValue};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum DomKind {
    FiniteSet,
    InfiniteSet,
    NotSet,
    Unknown,
}

impl DomKind {
    fn is_set(self) -> bool {
        matches!(self, DomKind::FiniteSet | DomKind::InfiniteSet)
    }
}

impl ToolInner {
    pub(super) fn domain_kind(&self, node: Nid, c: &Context, depth: usize) -> DomKind {
        if node == Nid::NULL || depth > MAX_WALK_DEPTH {
            return DomKind::Unknown;
        }
        match &self.sema.node(node).data {
            Data::Label(label) => self.domain_kind(label.body, c, depth + 1),
            Data::LetIn(let_in) => {
                let body_c = self.without_let_defs(&let_in.op_defs, c);
                self.domain_kind(let_in.body, &body_c, depth + 1)
            }
            Data::SubstIn(subst) | Data::ApSubstIn(subst) => {
                let mut con1 = c.clone();
                for sub in &subst.substs {
                    con1.push(sub.op, self.get_val(sub.expr, c, false));
                }
                self.domain_kind(subst.body, &con1, depth + 1)
            }
            Data::Numeral(_) | Data::Str { .. } => DomKind::NotSet,
            Data::OpAppl(_) => self.appl_domain_kind(node, c, depth),
            _ => DomKind::Unknown,
        }
    }

    fn appl_domain_kind(&self, node: Nid, c: &Context, depth: usize) -> DomKind {
        let appl = self.sema.op_appl(node);
        let code = self.resolved_opcode(appl.operator, c, false);
        let args = &appl.operands;
        match code {
            OPCODE_SE => return DomKind::FiniteSet,
            OPCODE_NOP | OPCODE_SUBSET if args.len() == 1 => {
                return self.domain_kind(args[0], c, depth + 1);
            }
            OPCODE_UNION if args.len() == 1 => {
                return self.union_arg_kind(args[0], c, depth + 1);
            }
            OPCODE_SOF if args.len() == 2 => {
                return combine_product_finite([
                    self.domain_kind(args[0], c, depth + 1),
                    self.domain_kind(args[1], c, depth + 1),
                ]);
            }
            OPCODE_CAP if args.len() == 2 => {
                let l = self.domain_kind(args[0], c, depth + 1);
                let r = self.domain_kind(args[1], c, depth + 1);
                return combine_cap(l, r);
            }
            OPCODE_SETDIFF if args.len() == 2 => {
                let l = self.domain_kind(args[0], c, depth + 1);
                let r = self.domain_kind(args[1], c, depth + 1);
                return combine_diff(l, r);
            }
            OPCODE_SOR => {
                let mut kinds = Vec::with_capacity(args.len());
                for &p in args {
                    if !matches!(self.sema.node(p).data, Data::OpAppl(_)) {
                        return DomKind::Unknown;
                    }
                    let pa = &self.sema.op_appl(p).operands;
                    if pa.len() < 2 {
                        return DomKind::Unknown;
                    }
                    kinds.push(self.domain_kind(pa[1], c, depth + 1));
                }
                return combine_product_finite(kinds);
            }
            OPCODE_CP => {
                let kinds = args
                    .iter()
                    .map(|&n| self.domain_kind(n, c, depth + 1))
                    .collect::<Vec<_>>();
                return combine_product_finite(kinds);
            }
            OPCODE_CUP => {
                let kinds = args
                    .iter()
                    .map(|&n| self.domain_kind(n, c, depth + 1))
                    .collect::<Vec<_>>();
                return combine_all_finite(kinds);
            }
            OPCODE_SSO => {
                if appl.ranges.len() == 1 {
                    return self.domain_kind(appl.ranges[0], c, depth + 1);
                }
                let kinds = appl
                    .ranges
                    .iter()
                    .map(|&r| self.domain_kind(r, c, depth + 1))
                    .collect::<Vec<_>>();
                return combine_product_finite(kinds);
            }
            OPCODE_SOA => {
                let kinds = appl
                    .ranges
                    .iter()
                    .map(|&r| self.domain_kind(r, c, depth + 1))
                    .collect::<Vec<_>>();
                return combine_product_finite(kinds);
            }
            OPCODE_ITE if args.len() == 3 => {
                return combine_branches([
                    self.domain_kind(args[1], c, depth + 1),
                    self.domain_kind(args[2], c, depth + 1),
                ]);
            }
            OPCODE_CASE => {
                if args.is_empty() {
                    return DomKind::Unknown;
                }
                let mut kinds = Vec::with_capacity(args.len());
                for &p in args {
                    if !matches!(self.sema.node(p).data, Data::OpAppl(_)) {
                        return DomKind::Unknown;
                    }
                    let pa = &self.sema.op_appl(p).operands;
                    if pa.len() < 2 {
                        return DomKind::Unknown;
                    }
                    kinds.push(self.domain_kind(pa[1], c, depth + 1));
                }
                return combine_branches(kinds);
            }
            _ => {}
        }
        match self.lookup(appl.operator, c, false) {
            Obj::Value(value) => {
                if let Some(lazy) = LazyValue::of(&value) {
                    return self.domain_kind(lazy.expr, &lazy.con, depth + 1);
                }
                if let Some(method) = MethodValue::of(&value) {
                    let sig = method.signature;
                    if sig.contains("tlc2.module.Sequences.Seq(") {
                        return if args.len() == 1
                            && self.domain_kind(args[0], c, depth + 1).is_set()
                        {
                            DomKind::InfiniteSet
                        } else {
                            DomKind::Unknown
                        };
                    }
                    if sig.contains("tlc2.module.Naturals.Nat(")
                        || sig.contains("tlc2.module.Integers.Nat(")
                        || sig.contains("tlc2.module.Integers.Int(")
                        || sig.contains("tlc2.module.Strings.STRING(")
                        || sig.contains("tlc2.module.AnySet.ANY(")
                        || sig.contains("tlc2.module.TLC.Any(")
                    {
                        return DomKind::InfiniteSet;
                    }
                    if sig.contains("tlc2.module.Naturals.DotDot(")
                        || sig.contains("tlc2.module.Integers.DotDot(")
                    {
                        return if args.len() == 2 {
                            DomKind::FiniteSet
                        } else {
                            DomKind::Unknown
                        };
                    }
                    return DomKind::Unknown;
                }
                self.value_domain_kind(&value, depth + 1)
            }
            Obj::Node(def) if self.sema.kind(def) == USER_DEFINED_OP_KIND => {
                let arity = self.sema.arity(def);
                if arity == 0 {
                    return self.domain_kind(self.op_body(def), c, depth + 1);
                }
                if arity > 0 && args.len() == arity as usize {
                    let c1 = self.get_op_context(def, args, c, true);
                    return self.domain_kind(self.op_body(def), &c1, depth + 1);
                }
                DomKind::Unknown
            }
            _ => DomKind::Unknown,
        }
    }

    fn union_arg_kind(&self, arg: Nid, c: &Context, depth: usize) -> DomKind {
        if depth > MAX_WALK_DEPTH {
            return DomKind::Unknown;
        }
        if matches!(self.sema.node(arg).data, Data::OpAppl(_)) {
            let appl = self.sema.op_appl(arg);
            if self.resolved_opcode(appl.operator, c, false) == OPCODE_SE {
                let kinds = appl
                    .operands
                    .iter()
                    .map(|&e| self.domain_kind(e, c, depth + 1))
                    .collect::<Vec<_>>();
                return combine_all_finite(kinds);
            }
            if appl.operands.is_empty() {
                match self.lookup(appl.operator, c, false) {
                    Obj::Value(val) => {
                        if let Some(lazy) = LazyValue::of(&val) {
                            return self.union_arg_kind(lazy.expr, &lazy.con, depth + 1);
                        }
                        return self.union_value_kind(&val, depth + 1);
                    }
                    Obj::Node(def)
                        if self.sema.kind(def) == USER_DEFINED_OP_KIND
                            && self.sema.arity(def) == 0 =>
                    {
                        return self.union_arg_kind(self.op_body(def), c, depth + 1);
                    }
                    _ => return DomKind::Unknown,
                }
            }
        }
        DomKind::Unknown
    }

    fn union_value_kind(&self, value: &Value, depth: usize) -> DomKind {
        if depth > MAX_WALK_DEPTH {
            return DomKind::Unknown;
        }
        match value {
            Value::Set(se) => {
                let elems = se.with_raw_elems(|e| e.to_vec());
                combine_all_finite(elems.iter().map(|v| self.value_domain_kind(v, depth + 1)))
            }
            _ => DomKind::Unknown,
        }
    }

    pub(super) fn value_domain_kind(&self, value: &Value, depth: usize) -> DomKind {
        if depth > MAX_WALK_DEPTH {
            return DomKind::Unknown;
        }
        match value {
            Value::Set(_) | Value::Interval(_) => DomKind::FiniteSet,
            Value::Int(_)
            | Value::Bool(_)
            | Value::Str(_)
            | Value::Model(_)
            | Value::Tuple(_)
            | Value::Record(_)
            | Value::Fcn(_) => DomKind::NotSet,
            Value::Subset(s) => self.value_domain_kind(&s.set, depth + 1),
            Value::Diff(d) => combine_diff(
                self.value_domain_kind(&d.set1, depth + 1),
                self.value_domain_kind(&d.set2, depth + 1),
            ),
            Value::Cup(u) => combine_all_finite([
                self.value_domain_kind(&u.set1, depth + 1),
                self.value_domain_kind(&u.set2, depth + 1),
            ]),
            Value::Cap(u) => combine_cap(
                self.value_domain_kind(&u.set1, depth + 1),
                self.value_domain_kind(&u.set2, depth + 1),
            ),
            Value::SetOfFcns(f) => combine_product_finite([
                self.value_domain_kind(&f.domain, depth + 1),
                self.value_domain_kind(&f.range, depth + 1),
            ]),
            Value::SetOfRcds(r) => combine_product_finite(
                r.values
                    .iter()
                    .map(|v| self.value_domain_kind(v, depth + 1)),
            ),
            Value::SetOfTuples(t) => {
                combine_product_finite(t.sets.iter().map(|v| self.value_domain_kind(v, depth + 1)))
            }
            Value::Union(u) => self.union_value_kind(&u.set, depth + 1),
            Value::Ext(_) => {
                if let Some(sp) = SetPredValue::of(value) {
                    return self.value_domain_kind(&sp.base_set(), depth + 1);
                }
                if let Some(seq) = UserValue::obj_of::<crate::modules::SeqSet>(value) {
                    return if self.value_domain_kind(seq.range(), depth + 1).is_set() {
                        DomKind::InfiniteSet
                    } else {
                        DomKind::Unknown
                    };
                }
                if UserValue::of(value).is_some() {
                    return DomKind::InfiniteSet;
                }
                DomKind::Unknown
            }
            _ => DomKind::Unknown,
        }
    }

    pub(super) fn has_observable_side_effect(
        &self,
        node: Nid,
        c: &Context,
        depth: usize,
        visited: &mut HashSet<Nid>,
    ) -> bool {
        if node == Nid::NULL || depth > MAX_WALK_DEPTH {
            return node != Nid::NULL;
        }
        match &self.sema.node(node).data {
            Data::Label(label) => {
                self.has_observable_side_effect(label.body, c, depth + 1, visited)
            }
            Data::OpArg(op_arg) => self.has_op_ref_side_effect(op_arg.op, &[], c, depth, visited),
            Data::OpAppl(appl) => {
                let op = appl.operator;
                if is_impure_op_name(&self.sema.name(op)) {
                    return true;
                }
                if self.has_op_ref_side_effect(op, &appl.operands, c, depth, visited) {
                    return true;
                }
                if appl
                    .ranges
                    .iter()
                    .any(|&r| self.has_observable_side_effect(r, c, depth + 1, visited))
                {
                    return true;
                }
                let body_c = self.without_bound_symbols(appl, c);
                appl.operands
                    .iter()
                    .any(|&arg| self.has_observable_side_effect(arg, &body_c, depth + 1, visited))
            }
            Data::LetIn(let_in) => {
                let body_c = self.without_let_defs(&let_in.op_defs, c);
                for &def in &let_in.op_defs {
                    if self.sema.kind(def) != USER_DEFINED_OP_KIND {
                        continue;
                    }
                    let body = self.sema.op_def(def).body;
                    if body != Nid::NULL && visited.insert(body) {
                        let impure =
                            self.has_observable_side_effect(body, &body_c, depth + 1, visited);
                        visited.remove(&body);
                        if impure {
                            return true;
                        }
                    }
                }
                self.has_observable_side_effect(let_in.body, &body_c, depth + 1, visited)
            }
            Data::SubstIn(subst) | Data::ApSubstIn(subst) => {
                let mut con1 = c.clone();
                for sub in &subst.substs {
                    if self.has_observable_side_effect(sub.expr, c, depth + 1, visited) {
                        return true;
                    }
                    con1.push(sub.op, self.get_val(sub.expr, c, false));
                }
                self.has_observable_side_effect(subst.body, &con1, depth + 1, visited)
            }
            _ => false,
        }
    }

    fn has_op_ref_side_effect(
        &self,
        op: Nid,
        args: &[Nid],
        c: &Context,
        depth: usize,
        visited: &mut HashSet<Nid>,
    ) -> bool {
        match self.lookup(op, c, false) {
            Obj::Value(value) => {
                self.value_has_effect_or_partial(&value, depth + 1, visited, false)
            }
            Obj::Node(def) => {
                if is_impure_op_name(&self.sema.name(def)) {
                    return true;
                }
                if self.sema.is_op_def(def) && self.op_code_of(def) == 0 {
                    let body = self.op_body(def);
                    if body != Nid::NULL && visited.insert(body) {
                        let c1 = if args.is_empty() {
                            c.clone()
                        } else {
                            self.get_op_context(def, args, c, true)
                        };
                        let impure = self.has_observable_side_effect(body, &c1, depth + 1, visited);
                        visited.remove(&body);
                        return impure;
                    }
                } else if let Some(body) = self.thm_body(def) {
                    if body != Nid::NULL && visited.insert(body) {
                        let impure = self.has_observable_side_effect(body, c, depth + 1, visited);
                        visited.remove(&body);
                        return impure;
                    }
                }
                false
            }
        }
    }
    pub(super) fn without_bound_symbols(
        &self,
        appl: &tla_sema::graph::OpAppl,
        c: &Context,
    ) -> Context {
        if appl.bounded_bound_symbols.is_none() && appl.unbounded_bound_symbols.is_none() {
            return c.clone();
        }
        let mut exclude = HashSet::new();
        if let Some(groups) = &appl.bounded_bound_symbols {
            for group in groups {
                exclude.extend(group.iter().copied());
            }
        }
        if let Some(syms) = &appl.unbounded_bound_symbols {
            exclude.extend(syms.iter().copied());
        }
        c.without(&exclude)
    }
}

fn combine_branches(iter: impl IntoIterator<Item = DomKind>) -> DomKind {
    let mut saw_fin = false;
    let mut saw_inf = false;
    let mut saw_unk = false;
    for kind in iter {
        match kind {
            DomKind::NotSet => return DomKind::NotSet,
            DomKind::FiniteSet => saw_fin = true,
            DomKind::InfiniteSet => saw_inf = true,
            DomKind::Unknown => saw_unk = true,
        }
    }
    if saw_unk || (saw_fin && saw_inf) {
        DomKind::Unknown
    } else if saw_inf {
        DomKind::InfiniteSet
    } else if saw_fin {
        DomKind::FiniteSet
    } else {
        DomKind::Unknown
    }
}

fn combine_product_finite(iter: impl IntoIterator<Item = DomKind>) -> DomKind {
    let mut saw_non_finite = false;
    for kind in iter {
        match kind {
            DomKind::NotSet => return DomKind::NotSet,
            DomKind::InfiniteSet | DomKind::Unknown => saw_non_finite = true,
            DomKind::FiniteSet => {}
        }
    }
    if saw_non_finite {
        DomKind::Unknown
    } else {
        DomKind::FiniteSet
    }
}

fn combine_all_finite(iter: impl IntoIterator<Item = DomKind>) -> DomKind {
    let mut saw_inf = false;
    let mut saw_unk = false;
    for kind in iter {
        match kind {
            DomKind::NotSet => return DomKind::NotSet,
            DomKind::InfiniteSet => saw_inf = true,
            DomKind::Unknown => saw_unk = true,
            DomKind::FiniteSet => {}
        }
    }
    if saw_unk {
        DomKind::Unknown
    } else if saw_inf {
        DomKind::InfiniteSet
    } else {
        DomKind::FiniteSet
    }
}

fn combine_cap(l: DomKind, r: DomKind) -> DomKind {
    if l == DomKind::NotSet || r == DomKind::NotSet {
        return DomKind::NotSet;
    }
    if !l.is_set() || !r.is_set() {
        return DomKind::Unknown;
    }
    if l == DomKind::FiniteSet || r == DomKind::FiniteSet {
        DomKind::FiniteSet
    } else {
        DomKind::InfiniteSet
    }
}

fn combine_diff(l: DomKind, r: DomKind) -> DomKind {
    if l == DomKind::NotSet || r == DomKind::NotSet {
        return DomKind::NotSet;
    }
    if !l.is_set() || !r.is_set() {
        return DomKind::Unknown;
    }
    l
}

pub(super) fn is_impure_op_name(name: &str) -> bool {
    matches!(
        name,
        "Print"
            | "PrintT"
            | "TLCSet"
            | "TLCGet"
            | "Assert"
            | "RandomElement"
            | "RandomSubset"
            | "RandomSetOfSubsets"
            | "RandomSubsetSet"
            | "JavaTime"
            | "TLCEval"
    )
}
