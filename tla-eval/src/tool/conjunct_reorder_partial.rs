use std::collections::HashSet;

use tla_sema::ast::{
    CONSTANT_DECL_KIND, FORMAL_PARAM_KIND, USER_DEFINED_OP_KIND, VARIABLE_DECL_KIND,
};
use tla_sema::graph::{Data, Nid};
use tla_value::Value;

use crate::context::Context;
use crate::obj::Obj;
use crate::opcode::{
    OPCODE_EQ, OPCODE_IN, OPCODE_NOP, OPCODE_PAIR, OPCODE_PRIME, OPCODE_RC, OPCODE_SE, OPCODE_TUP,
    OPCODE_UNCHANGED,
};
use crate::tool::conjunct_reorder::MAX_WALK_DEPTH;
use crate::tool::ToolInner;
use crate::values::{LazyValue, MethodValue};

#[derive(Clone, Copy, PartialEq, Eq)]
enum LitKind {
    Int,
    Str,
    Bool,
}

impl ToolInner {
    pub(super) fn has_partial_conjunct(
        &self,
        node: Nid,
        c: &Context,
        initial_bound: &HashSet<Nid>,
    ) -> bool {
        let mut visited = HashSet::new();
        self.has_partial_top(node, c, initial_bound, 0, &mut visited)
    }

    fn has_partial_top(
        &self,
        node: Nid,
        c: &Context,
        initial_bound: &HashSet<Nid>,
        depth: usize,
        visited: &mut HashSet<Nid>,
    ) -> bool {
        if node == Nid::NULL || depth > MAX_WALK_DEPTH {
            return true;
        }
        match &self.sema.node(node).data {
            Data::Label(label) => {
                self.has_partial_top(label.body, c, initial_bound, depth + 1, visited)
            }
            Data::SubstIn(subst) | Data::ApSubstIn(subst) => {
                let mut con1 = c.clone();
                for sub in &subst.substs {
                    if self.has_partial_expr(sub.expr, c, depth + 1, visited) {
                        return true;
                    }
                    con1.push(sub.op, self.get_val(sub.expr, c, false));
                }
                self.has_partial_top(subst.body, &con1, initial_bound, depth + 1, visited)
            }
            Data::OpAppl(appl) => {
                let code = self.resolved_opcode(appl.operator, c, false);
                let args = &appl.operands;
                match code {
                    OPCODE_NOP if args.len() == 1 => {
                        self.has_partial_top(args[0], c, initial_bound, depth + 1, visited)
                    }
                    OPCODE_EQ if args.len() == 2 => {
                        let Some(var) = self.fresh_primed_var(args[0], c, initial_bound) else {
                            return true;
                        };
                        let _ = var;
                        self.has_partial_expr(args[1], c, depth + 1, visited)
                    }
                    OPCODE_IN if args.len() == 2 => {
                        if self.fresh_primed_var(args[0], c, initial_bound).is_none() {
                            return true;
                        }
                        !self.is_total_finite_set(args[1], c, depth + 1, visited)
                    }
                    OPCODE_UNCHANGED if args.len() == 1 => {
                        let mut seen = HashSet::new();
                        !self.is_fresh_unchanged_target(
                            args[0],
                            c,
                            initial_bound,
                            &mut seen,
                            depth + 1,
                            visited,
                        )
                    }
                    0 if args.is_empty() => match self.lookup(appl.operator, c, false) {
                        Obj::Node(def)
                            if self.sema.kind(def) == USER_DEFINED_OP_KIND
                                && self.sema.arity(def) == 0 =>
                        {
                            let body = self.op_body(def);
                            if body != Nid::NULL && visited.insert(body) {
                                let partial = self.has_partial_top(
                                    body,
                                    c,
                                    initial_bound,
                                    depth + 1,
                                    visited,
                                );
                                visited.remove(&body);
                                return partial;
                            }
                            true
                        }
                        Obj::Value(val) => {
                            if let Some(lazy) = LazyValue::of(&val) {
                                return self.has_partial_top(
                                    lazy.expr,
                                    &lazy.con,
                                    initial_bound,
                                    depth + 1,
                                    visited,
                                );
                            }
                            true
                        }
                        _ => true,
                    },
                    _ => true,
                }
            }
            _ => true,
        }
    }

    fn fresh_primed_var(
        &self,
        node: Nid,
        c: &Context,
        initial_bound: &HashSet<Nid>,
    ) -> Option<Nid> {
        let Data::OpAppl(appl) = &self.sema.node(node).data else {
            return None;
        };
        if self.resolved_opcode(appl.operator, c, false) != OPCODE_PRIME || appl.operands.len() != 1
        {
            return None;
        }
        let var = self.plain_var_node(appl.operands[0], c)?;
        (!initial_bound.contains(&var)).then_some(var)
    }

    fn is_fresh_unchanged_target(
        &self,
        node: Nid,
        c: &Context,
        initial_bound: &HashSet<Nid>,
        seen: &mut HashSet<Nid>,
        depth: usize,
        visited: &mut HashSet<Nid>,
    ) -> bool {
        if node == Nid::NULL || depth > MAX_WALK_DEPTH {
            return false;
        }
        match &self.sema.node(node).data {
            Data::OpAppl(appl) => {
                let code = self.resolved_opcode(appl.operator, c, false);
                let args = &appl.operands;
                match code {
                    OPCODE_TUP => args.iter().all(|&arg| {
                        self.is_fresh_unchanged_target(
                            arg,
                            c,
                            initial_bound,
                            seen,
                            depth + 1,
                            visited,
                        )
                    }),
                    0 if args.is_empty() => match self.lookup(appl.operator, c, false) {
                        Obj::Node(def) => match self.sema.kind(def) {
                            VARIABLE_DECL_KIND => !initial_bound.contains(&def) && seen.insert(def),
                            USER_DEFINED_OP_KIND if self.sema.arity(def) == 0 => {
                                let body = self.op_body(def);
                                if body != Nid::NULL && visited.insert(body) {
                                    let ok = self.is_fresh_unchanged_target(
                                        body,
                                        c,
                                        initial_bound,
                                        seen,
                                        depth + 1,
                                        visited,
                                    );
                                    visited.remove(&body);
                                    return ok;
                                }
                                false
                            }
                            _ => false,
                        },
                        Obj::Value(val) => {
                            if let Some(lazy) = LazyValue::of(&val) {
                                return self.is_fresh_unchanged_target(
                                    lazy.expr,
                                    &lazy.con,
                                    initial_bound,
                                    seen,
                                    depth + 1,
                                    visited,
                                );
                            }
                            false
                        }
                    },
                    _ => false,
                }
            }
            _ => false,
        }
    }

    pub(super) fn has_partial_expr(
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
            Data::Label(label) => self.has_partial_expr(label.body, c, depth + 1, visited),
            Data::OpAppl(_) => self.has_appl_partial_expr(node, c, depth, visited),
            Data::LetIn(let_in) => {
                let body_c = self.without_let_defs(&let_in.op_defs, c);
                for &def in &let_in.op_defs {
                    if self.sema.kind(def) == USER_DEFINED_OP_KIND {
                        let body = self.sema.op_def(def).body;
                        if body != Nid::NULL && visited.insert(body) {
                            let partial = self.has_partial_expr(body, &body_c, depth + 1, visited);
                            visited.remove(&body);
                            if partial {
                                return true;
                            }
                        }
                    }
                }
                self.has_partial_expr(let_in.body, &body_c, depth + 1, visited)
            }
            Data::SubstIn(subst) | Data::ApSubstIn(subst) => {
                let mut con1 = c.clone();
                for sub in &subst.substs {
                    if self.has_partial_expr(sub.expr, c, depth + 1, visited) {
                        return true;
                    }
                    con1.push(sub.op, self.get_val(sub.expr, c, false));
                }
                self.has_partial_expr(subst.body, &con1, depth + 1, visited)
            }
            _ => true,
        }
    }

    fn has_appl_partial_expr(
        &self,
        node: Nid,
        c: &Context,
        depth: usize,
        visited: &mut HashSet<Nid>,
    ) -> bool {
        let appl = self.sema.op_appl(node);
        let code = self.resolved_opcode(appl.operator, c, false);
        let args = &appl.operands;
        match code {
            OPCODE_NOP if args.len() == 1 => self.has_partial_expr(args[0], c, depth + 1, visited),
            OPCODE_TUP | OPCODE_PAIR => args
                .iter()
                .any(|&arg| self.has_partial_expr(arg, c, depth + 1, visited)),
            OPCODE_RC => args.iter().any(|&p| {
                if !matches!(self.sema.node(p).data, Data::OpAppl(_)) {
                    return true;
                }
                let pa = self.sema.op_appl(p);
                self.resolved_opcode(pa.operator, c, false) != OPCODE_PAIR
                    || pa.operands.len() != 2
                    || self.has_partial_expr(pa.operands[1], c, depth + 1, visited)
            }),
            OPCODE_SE => match args.len() {
                0 => false,
                1 => self.has_partial_expr(args[0], c, depth + 1, visited),
                _ => !self.are_homogeneous_primitive_literals(args, c),
            },
            OPCODE_PRIME if args.len() == 1 => self.plain_var_node(args[0], c).is_none(),
            0 if args.is_empty() => self.has_op_ref_partial(appl.operator, c, depth, visited),
            _ => true,
        }
    }

    fn is_total_finite_set(
        &self,
        node: Nid,
        c: &Context,
        depth: usize,
        visited: &mut HashSet<Nid>,
    ) -> bool {
        if node == Nid::NULL || depth > MAX_WALK_DEPTH {
            return false;
        }
        match &self.sema.node(node).data {
            Data::Label(label) => self.is_total_finite_set(label.body, c, depth + 1, visited),
            Data::SubstIn(subst) | Data::ApSubstIn(subst) => {
                let mut con1 = c.clone();
                for sub in &subst.substs {
                    if self.has_partial_expr(sub.expr, c, depth + 1, visited) {
                        return false;
                    }
                    con1.push(sub.op, self.get_val(sub.expr, c, false));
                }
                self.is_total_finite_set(subst.body, &con1, depth + 1, visited)
            }
            Data::OpAppl(appl) => {
                let code = self.resolved_opcode(appl.operator, c, false);
                let args = &appl.operands;
                match code {
                    OPCODE_NOP if args.len() == 1 => {
                        self.is_total_finite_set(args[0], c, depth + 1, visited)
                    }
                    OPCODE_SE => match args.len() {
                        0 => false,
                        1 => !self.has_partial_expr(args[0], c, depth + 1, visited),
                        _ => self.are_homogeneous_primitive_literals(args, c),
                    },
                    0 if args.is_empty() => match self.lookup(appl.operator, c, false) {
                        Obj::Node(def)
                            if self.sema.kind(def) == USER_DEFINED_OP_KIND
                                && self.sema.arity(def) == 0 =>
                        {
                            let body = self.op_body(def);
                            if body != Nid::NULL && visited.insert(body) {
                                let ok = self.is_total_finite_set(body, c, depth + 1, visited);
                                visited.remove(&body);
                                return ok;
                            }
                            false
                        }
                        Obj::Value(val) => match &val {
                            Value::Interval(iv) => is_safe_interval(iv.low, iv.high),
                            Value::Set(se) => {
                                let elems = se.with_raw_elems(|e| e.to_vec());
                                !elems.is_empty()
                                    && (se.is_normalized() || elems.len() == 1)
                                    && elems.iter().all(|v| {
                                        !self.value_has_effect_or_partial(
                                            v,
                                            depth + 1,
                                            visited,
                                            true,
                                        )
                                    })
                            }
                            Value::Ext(_) => {
                                if let Some(lazy) = LazyValue::of(&val) {
                                    return self.is_total_finite_set(
                                        lazy.expr,
                                        &lazy.con,
                                        depth + 1,
                                        visited,
                                    );
                                }
                                false
                            }
                            _ => false,
                        },
                        _ => false,
                    },
                    0 if args.len() == 2 => {
                        if let Obj::Value(val) = self.lookup(appl.operator, c, false) {
                            if let Some(method) = MethodValue::of(&val) {
                                return (method.signature.contains("tlc2.module.Naturals.DotDot(")
                                    || method.signature.contains("tlc2.module.Integers.DotDot("))
                                    && match (
                                        &self.sema.node(args[0]).data,
                                        &self.sema.node(args[1]).data,
                                    ) {
                                        (Data::Numeral(a), Data::Numeral(b)) => {
                                            a.big.is_none()
                                                && b.big.is_none()
                                                && is_safe_interval(a.value, b.value)
                                        }
                                        _ => false,
                                    };
                            }
                        }
                        false
                    }
                    _ => false,
                }
            }
            _ => false,
        }
    }

    fn are_homogeneous_primitive_literals(&self, args: &[Nid], c: &Context) -> bool {
        let mut expected: Option<LitKind> = None;
        for &arg in args {
            let kind = match &self.sema.node(arg).data {
                Data::Numeral(_) => LitKind::Int,
                Data::Str { .. } => LitKind::Str,
                Data::OpAppl(appl) if appl.operands.is_empty() => {
                    if matches!(
                        self.lookup(appl.operator, c, false),
                        Obj::Value(Value::Bool(_))
                    ) {
                        LitKind::Bool
                    } else {
                        return false;
                    }
                }
                _ => return false,
            };
            match expected {
                None => expected = Some(kind),
                Some(prev) if prev == kind => {}
                Some(_) => return false,
            }
        }
        expected.is_some()
    }

    pub(super) fn plain_var_node(&self, node: Nid, c: &Context) -> Option<Nid> {
        if !matches!(self.sema.node(node).data, Data::OpAppl(_)) {
            return None;
        }
        let appl = self.sema.op_appl(node);
        if !appl.operands.is_empty() {
            return None;
        }
        match self.lookup(appl.operator, c, false) {
            Obj::Node(n) if self.sema.kind(n) == VARIABLE_DECL_KIND => Some(n),
            _ => None,
        }
    }

    fn has_op_ref_partial(
        &self,
        op: Nid,
        c: &Context,
        depth: usize,
        visited: &mut HashSet<Nid>,
    ) -> bool {
        match self.lookup(op, c, false) {
            Obj::Node(def) => {
                let kind = self.sema.kind(def);
                if matches!(
                    kind,
                    VARIABLE_DECL_KIND | CONSTANT_DECL_KIND | FORMAL_PARAM_KIND
                ) {
                    return self.sema.arity(def) != 0;
                }
                if kind == USER_DEFINED_OP_KIND && self.sema.arity(def) == 0 {
                    let body = self.op_body(def);
                    if body != Nid::NULL && visited.insert(body) {
                        let partial = self.has_partial_expr(body, c, depth + 1, visited);
                        visited.remove(&body);
                        return partial;
                    }
                    return true;
                }
                true
            }
            Obj::Value(val) => self.value_has_effect_or_partial(&val, depth + 1, visited, true),
        }
    }
}

fn is_safe_interval(low: i32, high: i32) -> bool {
    low <= high && high < i32::MAX && i64::from(high) - i64::from(low) < 1_000_000
}
