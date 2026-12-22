use std::collections::HashSet;

use tla_sema::graph::{Data, Nid};

use crate::context::Context;
use crate::lock::lock;
use crate::obj::Obj;
use crate::opcode::*;
use crate::tool::ToolInner;

const MAX_DEPTH: usize = 64;

fn is_always_uncompiled_opcode(opcode: i32) -> bool {
    matches!(
        opcode,
        OPCODE_CASE
            | OPCODE_CP
            | OPCODE_SOR
            | OPCODE_SOF
            | OPCODE_UC
            | OPCODE_UE
            | OPCODE_UF
            | OPCODE_UNION
            | OPCODE_DOMAIN
            | OPCODE_AA
            | OPCODE_SA
            | OPCODE_CDOT
            | OPCODE_SF
            | OPCODE_WF
            | OPCODE_TE
            | OPCODE_TF
            | OPCODE_LEADTO
            | OPCODE_ARROW
            | OPCODE_BOX
            | OPCODE_DIAMOND
    )
}

fn binds_runtime_symbols(opcode: i32) -> bool {
    matches!(
        opcode,
        OPCODE_BE | OPCODE_BF | OPCODE_BC | OPCODE_SSO | OPCODE_SOA | OPCODE_FC | OPCODE_RFS
    )
}

struct Prechecker<'a> {
    tool: &'a ToolInner,
    vars: HashSet<Nid>,
    substituted: HashSet<Nid>,
    visited: HashSet<(Nid, Vec<Nid>)>,
    refusals: Vec<String>,
}

impl<'a> Prechecker<'a> {
    fn new(tool: &'a ToolInner, vars: &[Nid]) -> Self {
        Self {
            tool,
            vars: vars.iter().copied().collect(),
            substituted: crate::tool::collect_substituted_ops(&tool.sema),
            visited: HashSet::new(),
            refusals: Vec::new(),
        }
    }

    fn is_non_const(&self, node: Nid, non_const_params: &[Nid]) -> bool {
        if node.is_null() {
            return false;
        }
        if self.tool.sema.get_level(node) > 0 {
            return true;
        }
        let params = self.tool.sema.get_all_params(node);
        params.iter().any(|p| non_const_params.contains(p))
    }

    fn walk(&mut self, owner: &str, node: Nid, non_const_params: &[Nid], depth: usize) {
        if node.is_null() || depth > MAX_DEPTH {
            return;
        }
        if !self.is_non_const(node, non_const_params) {
            return;
        }
        let live_params = self.tool.sema.get_all_params(node);
        let mut key_params: Vec<Nid> = non_const_params
            .iter()
            .copied()
            .filter(|p| live_params.contains(p))
            .collect();
        key_params.sort_by_key(|nid| nid.0);
        key_params.dedup();
        if !self.visited.insert((node, key_params.clone())) {
            return;
        }
        match &self.tool.sema.node(node).data {
            Data::Label(label) => self.walk(owner, label.body, &key_params, depth + 1),
            Data::LetIn(let_in) => self.walk(owner, let_in.body, &key_params, depth + 1),
            Data::SubstIn(_) | Data::ApSubstIn(_) => {
                self.refusals.push(format!(
                    "{owner}: the operator sits under an INSTANCE substitution"
                ));
            }
            Data::OpAppl(appl) => {
                let opcode = self.tool.op_code_of(appl.operator);
                if is_always_uncompiled_opcode(opcode) {
                    self.refusals.push(format!(
                        "{owner}: the operator with code {opcode} is not compiled yet"
                    ));
                    return;
                }
                if opcode == 0 {
                    if appl.operands.is_empty() && self.vars.contains(&appl.operator) {
                        return;
                    }
                    if self.substituted.contains(&appl.operator) {
                        self.refusals.push(format!(
                            "{owner}: the operator sits under an INSTANCE substitution"
                        ));
                        return;
                    }
                    for &arg in &appl.operands {
                        self.walk(owner, arg, &key_params, depth + 1);
                    }
                    for &range in &appl.ranges {
                        self.walk(owner, range, &key_params, depth + 1);
                    }
                    self.walk_user_op(owner, appl.operator, &appl.operands, &key_params, depth);
                    return;
                }
                for &range in &appl.ranges {
                    self.walk(owner, range, &key_params, depth + 1);
                }
                let mut body_params = key_params;
                if binds_runtime_symbols(opcode) {
                    if let Some(groups) = &appl.bounded_bound_symbols {
                        for group in groups {
                            for &sym in group {
                                body_params.push(sym);
                            }
                        }
                    }
                }
                for &arg in &appl.operands {
                    self.walk(owner, arg, &body_params, depth + 1);
                }
            }
            _ => {}
        }
    }

    fn walk_user_op(
        &mut self,
        owner: &str,
        op: Nid,
        operands: &[Nid],
        non_const_params: &[Nid],
        depth: usize,
    ) {
        let Obj::Node(target) = self.tool.lookup(op, &Context::empty(), false) else {
            return;
        };
        if self.tool.sema.kind(target) != tla_sema::ast::USER_DEFINED_OP_KIND {
            return;
        }
        if !operands.is_empty() && target != op {
            return;
        }
        let def = self.tool.sema.op_def(target);
        if def.body.is_null() {
            return;
        }
        let mut callee_non_const = non_const_params.to_vec();
        if let Some(params) = &def.params {
            for (&param, &arg) in params.iter().zip(operands) {
                if self.is_non_const(arg, non_const_params) {
                    callee_non_const.push(param);
                }
            }
        }
        self.walk(owner, def.body, &callee_non_const, depth + 1);
    }
}

impl ToolInner {
    pub fn flat_static_precheck(&self) -> Vec<String> {
        let (vars, actions, invariants, constraints) = {
            let spec = lock(&self.spec);
            (
                spec.variables.clone(),
                spec.actions.clone(),
                spec.invariants.clone(),
                spec.model_constraints.clone(),
            )
        };
        if vars.len() > 64 {
            return vec!["layout: the specification has more than 64 variables".to_string()];
        }
        let mut checker = Prechecker::new(self, &vars);
        for action in &actions {
            let name = tla_intern::text_of(action.name)
                .map(|text| text.to_string())
                .unwrap_or_default();
            if !action.substs.is_empty() {
                checker
                    .refusals
                    .push(format!("{name}: an action under an INSTANCE substitution"));
                continue;
            }
            checker.walk(&name, action.pred, &[], 0);
        }
        for (action, name) in &invariants {
            if !action.substs.is_empty() {
                checker.refusals.push(format!(
                    "{name}: an invariant under an INSTANCE substitution"
                ));
                continue;
            }
            checker.walk(name, action.pred, &[], 0);
        }
        for constraint in &constraints {
            checker.walk("a state constraint", *constraint, &[], 0);
        }
        checker.refusals
    }
}
