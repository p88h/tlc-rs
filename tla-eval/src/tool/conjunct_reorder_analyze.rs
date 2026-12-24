use std::collections::HashSet;

use tla_sema::ast::USER_DEFINED_OP_KIND;
use tla_sema::graph::{Data, Nid};
use tla_value::Value;

use crate::context::Context;
use crate::obj::Obj;
use crate::opcode::{
    OPCODE_AA, OPCODE_BE, OPCODE_BF, OPCODE_CASE, OPCODE_CDOT, OPCODE_CL, OPCODE_DL,
    OPCODE_ENABLED, OPCODE_EQ, OPCODE_FA, OPCODE_IMPLIES, OPCODE_IN, OPCODE_ITE, OPCODE_LAND,
    OPCODE_LOR, OPCODE_NOP, OPCODE_SA, OPCODE_TUP, OPCODE_UNCHANGED,
};
use crate::tool::conjunct_reorder::{ConjunctDeps, MAX_WALK_DEPTH};
use crate::tool::conjunct_reorder_walk::VarOrExpr;
use crate::tool::ToolInner;
use crate::values::MethodValue;

impl ToolInner {
    pub(super) fn collect_conjunct_deps(
        &self,
        node: Nid,
        c: &Context,
        cutoff: bool,
    ) -> Option<ConjunctDeps> {
        let mut out = ConjunctDeps::default();
        let mut visited = HashSet::new();
        self.analyze_action_conjunct(node, c, cutoff, 0, &mut visited, &mut out)
            .then_some(out)
    }

    fn analyze_action_conjunct(
        &self,
        node: Nid,
        c: &Context,
        cutoff: bool,
        depth: usize,
        visited: &mut HashSet<Nid>,
        out: &mut ConjunctDeps,
    ) -> bool {
        if node == Nid::NULL || depth > MAX_WALK_DEPTH {
            return false;
        }
        match &self.sema.node(node).data {
            Data::Label(label) => {
                self.analyze_action_conjunct(label.body, c, cutoff, depth + 1, visited, out)
            }
            Data::LetIn(let_in) => {
                let body_c = self.without_let_defs(&let_in.op_defs, c);
                self.analyze_action_conjunct(let_in.body, &body_c, cutoff, depth + 1, visited, out)
            }
            Data::SubstIn(subst) | Data::ApSubstIn(subst) => {
                let mut con1 = c.clone();
                for sub in &subst.substs {
                    con1.push(sub.op, self.get_val(sub.expr, c, false));
                }
                self.analyze_action_conjunct(subst.body, &con1, cutoff, depth + 1, visited, out)
            }
            Data::OpAppl(_) => self.analyze_action_appl(node, c, cutoff, depth, visited, out),
            _ => self.collect_primed_uses(node, c, cutoff, false, depth, visited, &mut out.uses),
        }
    }

    fn analyze_action_appl(
        &self,
        node: Nid,
        c: &Context,
        cutoff: bool,
        depth: usize,
        visited: &mut HashSet<Nid>,
        out: &mut ConjunctDeps,
    ) -> bool {
        let appl = self.sema.op_appl(node);
        let code = self
            .info(node)
            .map(|i| i.opcode())
            .filter(|&k| k != 0)
            .unwrap_or_else(|| self.resolved_opcode(appl.operator, c, cutoff));
        let args = &appl.operands;
        match code {
            OPCODE_NOP if args.len() == 1 => {
                self.analyze_action_conjunct(args[0], c, cutoff, depth + 1, visited, out)
            }
            OPCODE_CL | OPCODE_LAND => {
                let mut local_bound = HashSet::new();
                for &arg in args {
                    let mut step = ConjunctDeps::default();
                    if !self.analyze_action_conjunct(arg, c, cutoff, depth + 1, visited, &mut step)
                    {
                        return false;
                    }
                    out.absorb_seq(&mut local_bound, step);
                }
                true
            }
            OPCODE_DL | OPCODE_LOR => {
                self.analyze_branch_list(args, c, cutoff, depth, visited, true, out)
            }
            OPCODE_ITE if args.len() == 3 => {
                if !self.collect_primed_uses(
                    args[0],
                    c,
                    cutoff,
                    false,
                    depth + 1,
                    visited,
                    &mut out.uses,
                ) {
                    return false;
                }
                let (mut t_dep, mut e_dep) = (ConjunctDeps::default(), ConjunctDeps::default());
                if !self.analyze_action_conjunct(args[1], c, cutoff, depth + 1, visited, &mut t_dep)
                    || !self.analyze_action_conjunct(
                        args[2],
                        c,
                        cutoff,
                        depth + 1,
                        visited,
                        &mut e_dep,
                    )
                {
                    return false;
                }
                for v in &t_dep.defs {
                    if e_dep.defs.contains(v) {
                        out.defs.insert(*v);
                    }
                }
                out.absorb_branch(t_dep);
                out.absorb_branch(e_dep);
                true
            }
            OPCODE_IMPLIES if args.len() == 2 => {
                if !self.collect_primed_uses(
                    args[0],
                    c,
                    cutoff,
                    false,
                    depth + 1,
                    visited,
                    &mut out.uses,
                ) {
                    return false;
                }
                let mut rhs = ConjunctDeps::default();
                if !self.analyze_action_conjunct(args[1], c, cutoff, depth + 1, visited, &mut rhs) {
                    return false;
                }
                out.absorb_branch(rhs);
                true
            }
            OPCODE_BE if args.len() == 1 => {
                if !self.collect_range_uses(
                    &appl.ranges,
                    c,
                    cutoff,
                    depth + 1,
                    visited,
                    &mut out.uses,
                ) {
                    return false;
                }
                let body_c = self.without_bound_symbols(appl, c);
                self.analyze_action_conjunct(args[0], &body_c, cutoff, depth + 1, visited, out)
            }
            OPCODE_BF if args.len() == 1 => {
                if !self.collect_range_uses(
                    &appl.ranges,
                    c,
                    cutoff,
                    depth + 1,
                    visited,
                    &mut out.uses,
                ) {
                    return false;
                }
                let body_c = self.without_bound_symbols(appl, c);
                let mut body = ConjunctDeps::default();
                if !self.analyze_action_conjunct(
                    args[0],
                    &body_c,
                    cutoff,
                    depth + 1,
                    visited,
                    &mut body,
                ) {
                    return false;
                }
                out.absorb_branch(body);
                true
            }
            OPCODE_AA if args.len() == 2 => {
                let mut step = ConjunctDeps::default();
                if !self.analyze_action_conjunct(args[0], c, cutoff, depth + 1, visited, &mut step)
                {
                    return false;
                }
                let mut sub_uses = HashSet::new();
                if !self.collect_primed_uses(
                    args[1],
                    c,
                    cutoff,
                    true,
                    depth + 1,
                    visited,
                    &mut sub_uses,
                ) {
                    return false;
                }
                for v in sub_uses {
                    if !step.defs.contains(&v) {
                        out.uses.insert(v);
                    }
                }
                out.defs.extend(step.defs);
                out.may_defs.extend(step.may_defs);
                out.uses.extend(step.uses);
                true
            }
            OPCODE_SA if args.len() == 2 => {
                let (mut a_dep, mut u_dep) = (ConjunctDeps::default(), ConjunctDeps::default());
                if !self.analyze_action_conjunct(args[0], c, cutoff, depth + 1, visited, &mut a_dep)
                {
                    return false;
                }
                let mut u_visited = HashSet::new();
                if !self.collect_unchanged_deps(
                    args[1],
                    c,
                    cutoff,
                    depth + 1,
                    &mut u_visited,
                    &mut u_dep,
                ) {
                    return false;
                }
                for v in &a_dep.defs {
                    if u_dep.defs.contains(v) {
                        out.defs.insert(*v);
                    }
                }
                out.absorb_branch(a_dep);
                out.absorb_branch(u_dep);
                true
            }
            OPCODE_CASE => self.analyze_case(args, c, cutoff, depth, visited, out),
            OPCODE_EQ if args.len() == 2 => self.analyze_def_or_guard(
                node, args[0], args[1], false, c, cutoff, depth, visited, out,
            ),
            OPCODE_IN if args.len() == 2 => self
                .analyze_def_or_guard(node, args[0], args[1], true, c, cutoff, depth, visited, out),
            OPCODE_UNCHANGED if args.len() == 1 => {
                let mut u_visited = HashSet::new();
                self.collect_unchanged_deps(args[0], c, cutoff, depth + 1, &mut u_visited, out)
            }
            OPCODE_FA | OPCODE_CDOT => false,
            OPCODE_ENABLED => true,
            0 if args.is_empty() => {
                if let Obj::Node(def) = self.lookup(appl.operator, c, false) {
                    if self.thm_body(def).is_some() {
                        return false;
                    }
                }
                match self.resolve_zero_arg_target(appl.operator, c, false) {
                    Some((target, target_c)) => {
                        if !visited.insert(target) {
                            return false;
                        }
                        let ok = self.analyze_action_conjunct(
                            target,
                            &target_c,
                            cutoff,
                            depth + 1,
                            visited,
                            out,
                        );
                        visited.remove(&target);
                        ok
                    }
                    None => self.collect_primed_uses(
                        node,
                        c,
                        cutoff,
                        false,
                        depth + 1,
                        visited,
                        &mut out.uses,
                    ),
                }
            }
            0 => match self.lookup(appl.operator, c, false) {
                Obj::Node(def) if self.sema.kind(def) == USER_DEFINED_OP_KIND => {
                    let body = self.op_body(def);
                    if body == Nid::NULL {
                        return false;
                    }
                    let c1 = self.get_op_context(def, args, c, true);
                    if !visited.insert(body) {
                        return false;
                    }
                    let ok =
                        self.analyze_action_conjunct(body, &c1, cutoff, depth + 1, visited, out);
                    visited.remove(&body);
                    ok
                }
                Obj::Value(val)
                    if MethodValue::of(&val).is_some() || matches!(val, Value::Bool(_)) =>
                {
                    self.collect_primed_uses(
                        node,
                        c,
                        cutoff,
                        false,
                        depth + 1,
                        visited,
                        &mut out.uses,
                    )
                }
                _ => false,
            },
            _ => {
                self.collect_primed_uses(node, c, cutoff, false, depth + 1, visited, &mut out.uses)
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn analyze_branch_list(
        &self,
        args: &[Nid],
        c: &Context,
        cutoff: bool,
        depth: usize,
        visited: &mut HashSet<Nid>,
        merge_defs: bool,
        out: &mut ConjunctDeps,
    ) -> bool {
        let mut common: Option<HashSet<Nid>> = None;
        for &arg in args {
            let mut branch = ConjunctDeps::default();
            if !self.analyze_action_conjunct(arg, c, cutoff, depth + 1, visited, &mut branch) {
                return false;
            }
            let branch_defs = branch.defs.clone();
            out.absorb_branch(branch);
            common = match common {
                None => Some(branch_defs),
                Some(mut prev) => {
                    prev.retain(|v| branch_defs.contains(v));
                    Some(prev)
                }
            };
        }
        if merge_defs {
            if let Some(inter) = common {
                out.defs.extend(inter);
            }
        }
        true
    }

    fn analyze_case(
        &self,
        args: &[Nid],
        c: &Context,
        cutoff: bool,
        depth: usize,
        visited: &mut HashSet<Nid>,
        out: &mut ConjunctDeps,
    ) -> bool {
        let mut has_other = false;
        let mut common: Option<HashSet<Nid>> = None;
        for &pair_node in args {
            let pa = &self.sema.op_appl(pair_node).operands;
            if pa.len() < 2 {
                return false;
            }
            if pa[0].is_null() {
                has_other = true;
            } else if !self.collect_primed_uses(
                pa[0],
                c,
                cutoff,
                false,
                depth + 1,
                visited,
                &mut out.uses,
            ) {
                return false;
            }
            let mut branch = ConjunctDeps::default();
            if !self.analyze_action_conjunct(pa[1], c, cutoff, depth + 1, visited, &mut branch) {
                return false;
            }
            let branch_defs = branch.defs.clone();
            out.absorb_branch(branch);
            common = match common {
                None => Some(branch_defs),
                Some(mut prev) => {
                    prev.retain(|v| branch_defs.contains(v));
                    Some(prev)
                }
            };
        }
        if has_other {
            if let Some(inter) = common {
                out.defs.extend(inter);
            }
        }
        true
    }

    #[allow(clippy::too_many_arguments)]
    fn analyze_def_or_guard(
        &self,
        node: Nid,
        lhs: Nid,
        rhs: Nid,
        is_member: bool,
        c: &Context,
        cutoff: bool,
        depth: usize,
        visited: &mut HashSet<Nid>,
        out: &mut ConjunctDeps,
    ) -> bool {
        let Some(var) = self.get_primed_var(lhs, c, cutoff) else {
            return self.collect_primed_uses(
                node,
                c,
                cutoff,
                false,
                depth + 1,
                visited,
                &mut out.uses,
            );
        };
        let mut rhs_uses = HashSet::new();
        if !self.collect_primed_uses(rhs, c, cutoff, false, depth + 1, visited, &mut rhs_uses) {
            return false;
        }
        let self_ref = rhs_uses.contains(&var);
        out.uses.extend(rhs_uses);
        let non_enum = if is_member {
            match self.domain_kind(rhs, c, depth + 1) {
                crate::tool::conjunct_reorder_guard::DomKind::FiniteSet => false,
                crate::tool::conjunct_reorder_guard::DomKind::InfiniteSet => true,
                crate::tool::conjunct_reorder_guard::DomKind::NotSet
                | crate::tool::conjunct_reorder_guard::DomKind::Unknown => return false,
            }
        } else {
            false
        };
        if self_ref || non_enum {
            out.uses.insert(var);
        } else {
            out.defs.insert(var);
            out.may_defs.insert(var);
        }
        true
    }

    fn collect_unchanged_deps(
        &self,
        node: Nid,
        c: &Context,
        cutoff: bool,
        depth: usize,
        visited: &mut HashSet<Nid>,
        out: &mut ConjunctDeps,
    ) -> bool {
        if node == Nid::NULL || depth > MAX_WALK_DEPTH {
            return false;
        }
        if !matches!(self.sema.node(node).data, Data::OpAppl(_)) {
            return self.collect_primed_uses(
                node,
                c,
                cutoff,
                true,
                depth + 1,
                visited,
                &mut out.uses,
            );
        }
        let appl = self.sema.op_appl(node);
        let code = self.resolved_opcode(appl.operator, c, cutoff);
        let args = &appl.operands;
        match code {
            OPCODE_TUP => {
                let mut local_bound = HashSet::new();
                for &arg in args {
                    let mut step = ConjunctDeps::default();
                    if !self.collect_unchanged_deps(arg, c, cutoff, depth + 1, visited, &mut step) {
                        return false;
                    }
                    out.absorb_seq(&mut local_bound, step);
                }
                true
            }
            0 if args.is_empty() => {
                match self.resolve_var_or_expr(appl.operator, c, cutoff, depth + 1) {
                    Some(VarOrExpr::Var(var)) => {
                        out.defs.insert(var);
                        out.may_defs.insert(var);
                        true
                    }
                    Some(VarOrExpr::Expr(body, body_c)) => {
                        if !visited.insert(body) {
                            return false;
                        }
                        let ok = self.collect_unchanged_deps(
                            body,
                            &body_c,
                            cutoff,
                            depth + 1,
                            visited,
                            out,
                        );
                        visited.remove(&body);
                        ok
                    }
                    None => self.collect_primed_uses(
                        node,
                        c,
                        cutoff,
                        true,
                        depth + 1,
                        visited,
                        &mut out.uses,
                    ),
                }
            }
            _ => self.collect_primed_uses(node, c, cutoff, true, depth + 1, visited, &mut out.uses),
        }
    }
}
