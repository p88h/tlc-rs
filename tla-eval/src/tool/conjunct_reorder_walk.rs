use std::collections::HashSet;

use tla_sema::ast::{USER_DEFINED_OP_KIND, VARIABLE_DECL_KIND};
use tla_sema::graph::{Data, Nid};

use crate::context::Context;
use crate::obj::Obj;
use crate::opcode::{OPCODE_AA, OPCODE_ENABLED, OPCODE_PRIME, OPCODE_SA, OPCODE_UNCHANGED};
use crate::tool::conjunct_reorder::MAX_WALK_DEPTH;
use crate::tool::ToolInner;
use crate::values::LazyValue;

pub(super) enum VarOrExpr {
    Var(Nid),
    Expr(Nid, Context),
}

impl ToolInner {
    pub(super) fn resolved_opcode(&self, op: Nid, c: &Context, cutoff: bool) -> i32 {
        let direct = self.op_code_of(op);
        if direct != 0 {
            return direct;
        }
        if let Obj::Node(def) = self.lookup(op, c, cutoff) {
            return self.op_code_of(def);
        }
        0
    }

    pub(super) fn collect_range_uses(
        &self,
        ranges: &[Nid],
        c: &Context,
        cutoff: bool,
        depth: usize,
        visited: &mut HashSet<Nid>,
        uses: &mut HashSet<Nid>,
    ) -> bool {
        ranges
            .iter()
            .all(|&r| self.collect_primed_uses(r, c, cutoff, false, depth, visited, uses))
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn collect_primed_uses(
        &self,
        node: Nid,
        c: &Context,
        in_enabled: bool,
        in_prime: bool,
        depth: usize,
        visited: &mut HashSet<Nid>,
        uses: &mut HashSet<Nid>,
    ) -> bool {
        if node == Nid::NULL || depth > MAX_WALK_DEPTH {
            return node == Nid::NULL;
        }
        let eff_cutoff = in_enabled && in_prime;
        match &self.sema.node(node).data {
            Data::At { .. } => !in_prime,
            Data::Label(label) => self.collect_primed_uses(
                label.body,
                c,
                in_enabled,
                in_prime,
                depth + 1,
                visited,
                uses,
            ),
            Data::OpArg(op_arg) => {
                self.collect_op_arg_uses(op_arg.op, c, in_enabled, in_prime, depth, visited, uses)
            }
            Data::OpAppl(appl) => {
                let code = self.resolved_opcode(appl.operator, c, eff_cutoff);
                if code == OPCODE_ENABLED {
                    return true;
                }
                if code == OPCODE_PRIME || code == OPCODE_UNCHANGED {
                    return appl.operands.iter().all(|&arg| {
                        self.collect_primed_uses(arg, c, in_enabled, true, depth + 1, visited, uses)
                    });
                }
                if (code == OPCODE_AA || code == OPCODE_SA) && appl.operands.len() == 2 {
                    return self.collect_primed_uses(
                        appl.operands[0],
                        c,
                        in_enabled,
                        in_prime,
                        depth + 1,
                        visited,
                        uses,
                    ) && self.collect_primed_uses(
                        appl.operands[1],
                        c,
                        in_enabled,
                        true,
                        depth + 1,
                        visited,
                        uses,
                    );
                }
                for &range in &appl.ranges {
                    if !self.collect_primed_uses(
                        range,
                        c,
                        in_enabled,
                        in_prime,
                        depth + 1,
                        visited,
                        uses,
                    ) {
                        return false;
                    }
                }
                if appl.operands.is_empty() {
                    if code == 0 {
                        if let Obj::Node(def) = self.lookup(appl.operator, c, eff_cutoff) {
                            if self.thm_body(def).is_some() {
                                return false;
                            }
                        }
                    }
                    if let Some(target) =
                        self.resolve_var_or_expr(appl.operator, c, eff_cutoff, depth + 1)
                    {
                        return match target {
                            VarOrExpr::Var(var) => {
                                if in_prime {
                                    uses.insert(var);
                                }
                                true
                            }
                            VarOrExpr::Expr(expr, expr_c) => self.walk_visited_uses(
                                expr, &expr_c, in_enabled, in_prime, depth, visited, uses,
                            ),
                        };
                    }
                } else if code == 0 {
                    if let Obj::Node(def) = self.lookup(appl.operator, c, eff_cutoff) {
                        if self.sema.kind(def) == USER_DEFINED_OP_KIND {
                            let body = self.op_body(def);
                            if body != Nid::NULL {
                                let c1 = self.get_op_context(def, &appl.operands, c, true);
                                if !self.walk_visited_uses(
                                    body, &c1, in_enabled, in_prime, depth, visited, uses,
                                ) {
                                    return false;
                                }
                            }
                        } else if self.thm_body(def).is_some() {
                            return false;
                        }
                    }
                }
                let body_c = self.without_bound_symbols(appl, c);
                appl.operands.iter().all(|&arg| {
                    self.collect_primed_uses(
                        arg,
                        &body_c,
                        in_enabled,
                        in_prime,
                        depth + 1,
                        visited,
                        uses,
                    )
                })
            }
            Data::LetIn(let_in) => {
                let body_c = self.without_let_defs(&let_in.op_defs, c);
                for &def in &let_in.op_defs {
                    if self.sema.kind(def) != USER_DEFINED_OP_KIND {
                        continue;
                    }
                    let body = self.sema.op_def(def).body;
                    if body != Nid::NULL
                        && !self.walk_visited_uses(
                            body, &body_c, in_enabled, in_prime, depth, visited, uses,
                        )
                    {
                        return false;
                    }
                }
                self.collect_primed_uses(
                    let_in.body,
                    &body_c,
                    in_enabled,
                    in_prime,
                    depth + 1,
                    visited,
                    uses,
                )
            }
            Data::SubstIn(subst) | Data::ApSubstIn(subst) => {
                let mut con1 = c.clone();
                for sub in &subst.substs {
                    if !self.collect_primed_uses(
                        sub.expr,
                        c,
                        in_enabled,
                        in_prime,
                        depth + 1,
                        visited,
                        uses,
                    ) {
                        return false;
                    }
                    con1.push(sub.op, self.get_val(sub.expr, c, false));
                }
                self.collect_primed_uses(
                    subst.body,
                    &con1,
                    in_enabled,
                    in_prime,
                    depth + 1,
                    visited,
                    uses,
                )
            }
            _ => true,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn collect_op_arg_uses(
        &self,
        target: Nid,
        c: &Context,
        in_enabled: bool,
        in_prime: bool,
        depth: usize,
        visited: &mut HashSet<Nid>,
        uses: &mut HashSet<Nid>,
    ) -> bool {
        let eff_cutoff = in_enabled && in_prime;
        match self.lookup(target, c, eff_cutoff) {
            Obj::Node(def) if self.sema.kind(def) == USER_DEFINED_OP_KIND => {
                let body = self.op_body(def);
                if body != Nid::NULL {
                    return self
                        .walk_visited_uses(body, c, in_enabled, in_prime, depth, visited, uses);
                }
            }
            Obj::Node(def) if self.thm_body(def).is_some() => {
                return false;
            }
            Obj::Value(val) => {
                if let Some(lazy) = LazyValue::of(&val) {
                    return self.collect_primed_uses(
                        lazy.expr,
                        &lazy.con,
                        in_enabled,
                        in_prime,
                        depth + 1,
                        visited,
                        uses,
                    );
                }
            }
            _ => {}
        }
        true
    }

    #[allow(clippy::too_many_arguments)]
    fn walk_visited_uses(
        &self,
        body: Nid,
        c: &Context,
        in_enabled: bool,
        in_prime: bool,
        depth: usize,
        visited: &mut HashSet<Nid>,
        uses: &mut HashSet<Nid>,
    ) -> bool {
        if !visited.insert(body) {
            return false;
        }
        let ok = self.collect_primed_uses(body, c, in_enabled, in_prime, depth + 1, visited, uses);
        visited.remove(&body);
        ok
    }

    pub(super) fn resolve_zero_arg_target(
        &self,
        op: Nid,
        c: &Context,
        cutoff: bool,
    ) -> Option<(Nid, Context)> {
        match self.lookup(op, c, cutoff) {
            Obj::Node(def)
                if self.sema.kind(def) == USER_DEFINED_OP_KIND && self.sema.arity(def) == 0 =>
            {
                let body = self.op_body(def);
                (body != Nid::NULL).then(|| (body, c.clone()))
            }
            Obj::Value(val) => {
                let lazy = LazyValue::of(&val)?;
                Some((lazy.expr, lazy.con.clone()))
            }
            _ => None,
        }
    }

    pub(super) fn resolve_var_or_expr(
        &self,
        op: Nid,
        c: &Context,
        cutoff: bool,
        depth: usize,
    ) -> Option<VarOrExpr> {
        if depth > MAX_WALK_DEPTH {
            return None;
        }
        match self.lookup(op, c, cutoff) {
            Obj::Node(node) if self.sema.kind(node) == VARIABLE_DECL_KIND => {
                Some(VarOrExpr::Var(node))
            }
            Obj::Node(def)
                if self.sema.kind(def) == USER_DEFINED_OP_KIND && self.sema.arity(def) == 0 =>
            {
                let body = self.op_body(def);
                (body != Nid::NULL).then(|| VarOrExpr::Expr(body, c.clone()))
            }
            Obj::Value(val) => {
                let lazy = LazyValue::of(&val)?;
                Some(VarOrExpr::Expr(lazy.expr, lazy.con.clone()))
            }
            _ => None,
        }
    }
}
