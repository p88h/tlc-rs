use std::collections::HashSet;

use tla_sema::ast::{CONSTANT_DECL_KIND, FORMAL_PARAM_KIND};
use tla_sema::graph::{Data, Nid};

use crate::context::Context;
use crate::obj::Obj;
use crate::opcode::{is_action, is_temporal, OPCODE_ENABLED, OPCODE_EXC};

use super::ToolInner;

const MAX_DEPTH: usize = 128;
const MAX_VISITS: usize = 16_384;
const AT_SENTINEL: Nid = Nid(u32::MAX - 1);

#[derive(Clone, Default, PartialEq, Eq, Hash)]
struct DepEnv(Vec<(Nid, u64)>);

impl DepEnv {
    fn get(&self, id: Nid) -> u64 {
        self.0
            .binary_search_by_key(&id.0, |entry| entry.0 .0)
            .map(|idx| self.0[idx].1)
            .unwrap_or(0)
    }

    fn set(&mut self, id: Nid, mask: u64) {
        match self.0.binary_search_by_key(&id.0, |entry| entry.0 .0) {
            Ok(idx) if mask == 0 => {
                self.0.remove(idx);
            }
            Ok(idx) => {
                self.0[idx].1 = mask;
            }
            Err(idx) if mask != 0 => {
                self.0.insert(idx, (id, mask));
            }
            Err(_) => {}
        }
    }

    fn with_bindings(&self, bindings: &[(Nid, u64)]) -> DepEnv {
        let mut next = self.clone();
        for &(id, mask) in bindings {
            next.set(id, mask);
        }
        next
    }

    fn all_bits(&self) -> u64 {
        self.0.iter().fold(0u64, |acc, &(_, mask)| acc | mask)
    }
}

pub(super) fn primed_let_mask(tool: &ToolInner, body: Nid, defs: &[Nid]) -> u64 {
    let mut scan = PrimedRefs {
        tool,
        seen: HashSet::new(),
        dep_visiting: HashSet::new(),
        mask: 0,
        visits: 0,
        overflow: false,
    };
    let root_env = scan.extend_let_env(defs, &DepEnv::default(), true, 0);
    scan.walk(body, &root_env, false, 0);
    for &def in defs {
        if let Some((def_body, _)) = def_body_and_params(tool, def) {
            scan.walk(def_body, &root_env, false, 0);
        }
    }
    if scan.overflow {
        return u64::MAX;
    }
    scan.mask
}

fn def_body_and_params(tool: &ToolInner, def: Nid) -> Option<(Nid, &[Nid])> {
    if def.is_null() {
        return None;
    }
    match &tool.sema.node(def).data {
        Data::OpDef(op_def) => Some((op_def.body, op_def.params.as_deref().unwrap_or(&[]))),
        Data::ThmOrAssumpDef(thm) => Some((thm.body, thm.params.as_slice())),
        _ => None,
    }
}

fn resolve_target(tool: &ToolInner, op: Nid) -> Option<(Nid, Nid, &[Nid])> {
    let Obj::Node(target) = tool.lookup(op, &Context::empty(), false) else {
        return None;
    };
    let (body, params) = def_body_and_params(tool, target)?;
    Some((target, body, params))
}

fn opens_next_state(opcode: i32) -> bool {
    opcode == OPCODE_ENABLED || is_action(opcode) || is_temporal(opcode)
}

struct PrimedRefs<'a> {
    tool: &'a ToolInner,
    seen: HashSet<(Nid, bool, DepEnv)>,
    dep_visiting: HashSet<Nid>,
    mask: u64,
    visits: usize,
    overflow: bool,
}

impl PrimedRefs<'_> {
    fn bump(&mut self, depth: usize) -> bool {
        if self.overflow {
            return false;
        }
        self.visits += 1;
        if depth > MAX_DEPTH || self.visits > MAX_VISITS {
            self.overflow = true;
            return false;
        }
        true
    }

    fn extend_let_env(
        &mut self,
        op_defs: &[Nid],
        parent: &DepEnv,
        is_root: bool,
        depth: usize,
    ) -> DepEnv {
        let mut env = parent.clone();
        if is_root {
            for (idx, &def) in op_defs.iter().enumerate().take(64) {
                env.set(def, 1u64 << idx);
            }
        }
        let max_iters = op_defs.len().clamp(1, 64) + 1;
        let mut converged = false;
        for _ in 0..max_iters {
            if self.overflow {
                return env;
            }
            let mut changed = false;
            for &def in op_defs {
                let Some((body, params)) = def_body_and_params(self.tool, def) else {
                    continue;
                };
                if !params.is_empty() || body.is_null() {
                    continue;
                }
                let prev = env.get(def);
                let next = prev | self.expr_deps(body, &env, depth + 1);
                if next != prev {
                    env.set(def, next);
                    changed = true;
                }
            }
            if !changed {
                converged = true;
                break;
            }
        }
        if !converged {
            self.overflow = true;
        }
        env
    }

    fn expr_deps(&mut self, node: Nid, env: &DepEnv, depth: usize) -> u64 {
        if node.is_null() || !self.bump(depth) {
            return if self.overflow { u64::MAX } else { 0 };
        }
        match &self.tool.sema.node(node).data {
            Data::Numeral(_) | Data::Decimal(_) | Data::Str { .. } => 0,
            Data::At { .. } => env.get(AT_SENTINEL),
            Data::Label(label) => self.expr_deps(label.body, env, depth + 1),
            Data::SubstIn(subst) | Data::ApSubstIn(subst) => {
                let mut deps = 0u64;
                let mut sub_env = env.clone();
                for sub in &subst.substs {
                    let sub_dep = self.expr_deps(sub.expr, env, depth + 1);
                    deps |= sub_dep;
                    sub_env.set(sub.op, sub_dep);
                }
                deps | self.expr_deps(subst.body, &sub_env, depth + 1)
            }
            Data::LetIn(let_in) => {
                let child = self.extend_let_env(&let_in.op_defs, env, false, depth + 1);
                let mut deps = self.expr_deps(let_in.body, &child, depth + 1);
                for &def in &let_in.op_defs {
                    if let Some((body, _)) = def_body_and_params(self.tool, def) {
                        deps |= self.expr_deps(body, &child, depth + 1);
                    }
                }
                deps
            }
            Data::OpArg(arg) => {
                let mut deps = env.get(arg.op);
                if let Some((target, body, params)) = resolve_target(self.tool, arg.op) {
                    if !body.is_null() && self.dep_visiting.insert(target) {
                        let shadowed: Vec<(Nid, u64)> = params.iter().map(|&p| (p, 0)).collect();
                        let inner_env = env.with_bindings(&shadowed);
                        deps |= self.expr_deps(body, &inner_env, depth + 1);
                        self.dep_visiting.remove(&target);
                    }
                }
                deps
            }
            Data::OpAppl(appl) => {
                let op = appl.operator;
                let opcode = self.tool.op_code_of(op);
                let mut deps = env.get(op);
                for &range in &appl.ranges {
                    deps |= self.expr_deps(range, env, depth + 1);
                }
                let inner_env = if opcode == OPCODE_EXC && !appl.operands.is_empty() {
                    let base = self.expr_deps(appl.operands[0], env, depth + 1);
                    deps |= base;
                    env.with_bindings(&[(AT_SENTINEL, base)])
                } else {
                    env.clone()
                };
                let start = usize::from(opcode == OPCODE_EXC && !appl.operands.is_empty());
                for &operand in &appl.operands[start..] {
                    deps |= self.expr_deps(operand, &inner_env, depth + 1);
                }
                if opcode == 0 {
                    if let Some((target, body, params)) = resolve_target(self.tool, op) {
                        if !body.is_null() && self.dep_visiting.insert(target) {
                            let shadowed: Vec<(Nid, u64)> =
                                params.iter().map(|&p| (p, 0)).collect();
                            let callee_env = env.with_bindings(&shadowed);
                            deps |= self.expr_deps(body, &callee_env, depth + 1);
                            self.dep_visiting.remove(&target);
                        }
                    }
                }
                deps
            }
            _ => env.all_bits(),
        }
    }

    fn walk(&mut self, node: Nid, env: &DepEnv, primed: bool, depth: usize) {
        if node.is_null() || !self.bump(depth) {
            return;
        }
        match &self.tool.sema.node(node).data {
            Data::Numeral(_) | Data::Decimal(_) | Data::Str { .. } => {}
            Data::At { .. } => {
                if primed {
                    self.mask |= env.get(AT_SENTINEL);
                }
            }
            Data::Label(label) => self.walk(label.body, env, primed, depth + 1),
            Data::SubstIn(subst) | Data::ApSubstIn(subst) => {
                let mut sub_env = env.clone();
                for sub in &subst.substs {
                    self.walk(sub.expr, env, primed, depth + 1);
                    let dep = self.expr_deps(sub.expr, env, depth + 1);
                    sub_env.set(sub.op, dep);
                }
                self.walk(subst.body, &sub_env, primed, depth + 1);
            }
            Data::LetIn(let_in) => {
                let child = self.extend_let_env(&let_in.op_defs, env, false, depth + 1);
                for &def in &let_in.op_defs {
                    if let Some((body, _)) = def_body_and_params(self.tool, def) {
                        self.walk(body, &child, primed, depth + 1);
                    }
                }
                self.walk(let_in.body, &child, primed, depth + 1);
            }
            Data::OpArg(arg) => {
                if primed {
                    self.mask |= env.get(arg.op);
                }
                if let Some((target, body, _)) = resolve_target(self.tool, arg.op) {
                    if !body.is_null() && self.seen.insert((target, primed, env.clone())) {
                        self.walk(body, env, primed, depth + 1);
                    }
                }
            }
            Data::OpAppl(appl) => self.walk_appl(appl, env, primed, depth),
            _ => {
                if primed {
                    self.mask |= env.all_bits();
                }
            }
        }
    }

    fn walk_appl(
        &mut self,
        appl: &tla_sema::graph::OpAppl,
        env: &DepEnv,
        primed: bool,
        depth: usize,
    ) {
        let op = appl.operator;
        if primed {
            self.mask |= env.get(op);
        }
        let opcode = self.tool.op_code_of(op);
        if opcode != 0 {
            let inner = primed || opens_next_state(opcode);
            for &range in &appl.ranges {
                self.walk(range, env, inner, depth + 1);
            }
            let inner_env = if opcode == OPCODE_EXC && !appl.operands.is_empty() {
                self.walk(appl.operands[0], env, inner, depth + 1);
                let base = self.expr_deps(appl.operands[0], env, depth + 1);
                env.with_bindings(&[(AT_SENTINEL, base)])
            } else {
                env.clone()
            };
            let start = usize::from(opcode == OPCODE_EXC && !appl.operands.is_empty());
            for &operand in &appl.operands[start..] {
                self.walk(operand, &inner_env, inner, depth + 1);
            }
            return;
        }
        if let Some((target, body, params)) = resolve_target(self.tool, op) {
            let arity_mismatch = params.len() != appl.operands.len();
            for &range in &appl.ranges {
                self.walk(range, env, primed, depth + 1);
            }
            for &operand in &appl.operands {
                self.walk(operand, env, primed || arity_mismatch, depth + 1);
            }
            let mut bindings = Vec::with_capacity(params.len());
            for (idx, &param) in params.iter().enumerate() {
                let dep = appl
                    .operands
                    .get(idx)
                    .map(|&arg| self.expr_deps(arg, env, depth + 1))
                    .unwrap_or(0);
                bindings.push((param, dep));
            }
            let callee_env = env.with_bindings(&bindings);
            if !body.is_null() && self.seen.insert((target, primed, callee_env.clone())) {
                self.walk(body, &callee_env, primed, depth + 1);
            }
            return;
        }
        let kind = self.tool.sema.kind(op);
        let unknown_hof = matches!(kind, FORMAL_PARAM_KIND | CONSTANT_DECL_KIND)
            && (!appl.operands.is_empty() || self.tool.sema.arity(op) > 0);
        let method_with_oparg = !appl.operands.is_empty()
            && appl
                .operands
                .iter()
                .any(|&o| matches!(self.tool.sema.node(o).data, Data::OpArg(_)));
        let inner = primed || unknown_hof || method_with_oparg;
        for &range in &appl.ranges {
            self.walk(range, env, inner, depth + 1);
        }
        for &operand in &appl.operands {
            self.walk(operand, env, inner, depth + 1);
        }
    }
}
