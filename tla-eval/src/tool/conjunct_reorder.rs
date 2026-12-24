use std::collections::{HashMap, HashSet};

use tla_sema::graph::{Data, Nid};

use crate::context::Context;
use crate::opcode::{OPCODE_CL, OPCODE_LAND};
use crate::state::{State, StateFun};
use crate::tool::ToolInner;

pub(super) const MAX_WALK_DEPTH: usize = 16;

#[derive(Clone, Default)]
pub(super) struct ConjunctDeps {
    pub(super) defs: HashSet<Nid>,
    pub(super) may_defs: HashSet<Nid>,
    pub(super) uses: HashSet<Nid>,
    pub(super) has_partial: bool,
    pub(super) has_guard: bool,
}

impl ConjunctDeps {
    pub(super) fn absorb_branch(&mut self, branch: ConjunctDeps) {
        self.uses.extend(branch.uses);
        self.may_defs.extend(branch.may_defs);
    }

    pub(super) fn absorb_seq(&mut self, local_bound: &mut HashSet<Nid>, step: ConjunctDeps) {
        for v in step.uses {
            if !local_bound.contains(&v) {
                self.uses.insert(v);
            }
        }
        local_bound.extend(step.defs.iter().copied());
        self.defs.extend(step.defs);
        self.may_defs.extend(step.may_defs);
    }
}

impl ToolInner {
    pub(super) fn reorder_conjuncts(&self, pred: Nid, c: &Context, s1: &State) -> Option<Vec<Nid>> {
        if !self.ext_mode() {
            return None;
        }
        let initial_bound = self.bound_state_vars(s1);
        self.reorder_conjuncts_with_bound(pred, c, false, &initial_bound)
    }

    pub(super) fn reorder_conjuncts_fun(
        &self,
        pred: Nid,
        c: &Context,
        s1: &StateFun,
    ) -> Option<Vec<Nid>> {
        if !self.ext_mode() {
            return None;
        }
        let mut initial_bound = HashSet::new();
        s1.for_each_node(|node| {
            initial_bound.insert(node);
        });
        self.reorder_conjuncts_with_bound(pred, c, true, &initial_bound)
    }

    fn reorder_conjuncts_with_bound(
        &self,
        pred: Nid,
        c: &Context,
        cutoff: bool,
        initial_bound: &HashSet<Nid>,
    ) -> Option<Vec<Nid>> {
        let mut flat = Vec::new();
        let root_code = self.conj_opcode(pred, c, cutoff);
        if root_code == OPCODE_CL {
            flat.extend_from_slice(&self.sema.op_appl(pred).operands);
        } else {
            self.flatten_land_conjuncts(pred, c, cutoff, &mut flat);
        }
        if flat.len() <= 1 {
            return None;
        }
        let mut deps = Vec::with_capacity(flat.len());
        for &node in &flat {
            let mut visited = HashSet::new();
            if self.has_observable_side_effect(node, c, 0, &mut visited) {
                return None;
            }
            let mut item = self.collect_conjunct_deps(node, c, cutoff)?;
            item.has_partial = self.has_partial_conjunct(node, c, initial_bound);
            item.has_guard = self.has_short_circuit_guard(node, c, 0);
            deps.push(item);
        }
        if cutoff && self.has_enabled_tok_collision(initial_bound, &deps) {
            return None;
        }
        let order = schedule_def_use(&deps, initial_bound)?;
        Some(order.into_iter().map(|idx| flat[idx]).collect())
    }

    fn has_enabled_tok_collision(
        &self,
        initial_bound: &HashSet<Nid>,
        deps: &[ConjunctDeps],
    ) -> bool {
        let mut seen: HashMap<_, Nid> = HashMap::new();
        for &nid in initial_bound {
            if let Some(&prev) = seen.get(&self.name_tok(nid)) {
                if prev != nid {
                    return true;
                }
            } else {
                seen.insert(self.name_tok(nid), nid);
            }
        }
        for dep in deps {
            for &nid in dep.defs.iter().chain(&dep.may_defs).chain(&dep.uses) {
                let tok = self.name_tok(nid);
                if let Some(&prev) = seen.get(&tok) {
                    if prev != nid {
                        return true;
                    }
                } else {
                    seen.insert(tok, nid);
                }
            }
        }
        false
    }

    fn conj_opcode(&self, node: Nid, c: &Context, cutoff: bool) -> i32 {
        if node == Nid::NULL || !matches!(self.sema.node(node).data, Data::OpAppl(_)) {
            return 0;
        }
        let op = self.sema.op_appl(node).operator;
        self.info(node)
            .map(|i| i.opcode())
            .filter(|&k| k != 0)
            .unwrap_or_else(|| self.resolved_opcode(op, c, cutoff))
    }

    fn flatten_land_conjuncts(&self, node: Nid, c: &Context, cutoff: bool, out: &mut Vec<Nid>) {
        if node == Nid::NULL {
            return;
        }
        if self.conj_opcode(node, c, cutoff) == OPCODE_LAND {
            for &arg in &self.sema.op_appl(node).operands {
                self.flatten_land_conjuncts(arg, c, cutoff, out);
            }
            return;
        }
        out.push(node);
    }

    fn state_variables(&self) -> Vec<Nid> {
        if let Some(frozen) = self.frozen() {
            return frozen.variables.clone();
        }
        crate::lock::lock(&self.spec).variables.clone()
    }

    fn bound_state_vars(&self, s1: &State) -> HashSet<Nid> {
        let mut bound = HashSet::new();
        for var in self.state_variables() {
            let is_bound = match self.info(var).and_then(|info| info.var_slot) {
                Some(slot) => s1.value_ref_at(slot as usize).flatten().is_some(),
                None => s1.lookup(self.name_tok(var)).is_some(),
            };
            if is_bound {
                bound.insert(var);
            }
        }
        bound
    }
}

pub(super) fn schedule_def_use(
    deps: &[ConjunctDeps],
    initial_bound: &HashSet<Nid>,
) -> Option<Vec<usize>> {
    let n = deps.len();
    let mut sim_bound = initial_bound.clone();
    let mut already_ok = true;
    for dep in deps {
        if !dep.uses.is_subset(&sim_bound) {
            already_ok = false;
            break;
        }
        sim_bound.extend(dep.defs.iter().copied());
    }
    if already_ok {
        return None;
    }
    let mut scheduled = vec![false; n];
    let mut bound = initial_bound.clone();
    let mut may_bound = initial_bound.clone();
    let mut order = Vec::with_capacity(n);
    while order.len() < n {
        let first = (0..n).find(|&i| !scheduled[i]);
        let needed = first.map(|f| needed_vars(deps, &scheduled, &bound, &may_bound, f));
        let next = (0..n).find(|&j| {
            if scheduled[j] || !deps[j].uses.is_subset(&bound) {
                return false;
            }
            let earlier_unscheduled = (0..j).any(|i| !scheduled[i]);
            if earlier_unscheduled {
                let skipped_guard = (0..j).any(|i| {
                    !scheduled[i] && (deps[i].has_guard || deps[i].uses.is_subset(&may_bound))
                });
                let rebinds_may_bound = deps[j].defs.iter().any(|v| may_bound.contains(v))
                    || deps[j].may_defs.iter().any(|v| may_bound.contains(v));
                if deps[j].defs.is_empty()
                    || rebinds_may_bound
                    || (skipped_guard && deps[j].has_partial)
                {
                    return false;
                }
                if let Some(ref need) = needed {
                    if !deps[j].defs.iter().any(|v| need.contains(v)) {
                        return false;
                    }
                }
            }
            !(0..j).any(|i| {
                !scheduled[i]
                    && deps[j]
                        .may_defs
                        .iter()
                        .any(|v| deps[i].may_defs.contains(v))
            })
        });
        match next {
            Some(i) => {
                scheduled[i] = true;
                order.push(i);
                bound.extend(deps[i].defs.iter().copied());
                may_bound.extend(deps[i].may_defs.iter().copied());
            }
            None => {
                for (i, &done) in scheduled.iter().enumerate() {
                    if !done {
                        order.push(i);
                    }
                }
                break;
            }
        }
    }
    order
        .iter()
        .enumerate()
        .any(|(pos, &idx)| pos != idx)
        .then_some(order)
}

fn needed_vars(
    deps: &[ConjunctDeps],
    scheduled: &[bool],
    bound: &HashSet<Nid>,
    may_bound: &HashSet<Nid>,
    first: usize,
) -> HashSet<Nid> {
    let mut need: HashSet<Nid> = deps[first]
        .uses
        .iter()
        .copied()
        .filter(|v| !bound.contains(v))
        .collect();
    loop {
        let before = need.len();
        for (i, dep) in deps.iter().enumerate() {
            if scheduled[i] || dep.defs.is_empty() {
                continue;
            }
            let rebinds_may_bound = dep.defs.iter().any(|v| may_bound.contains(v))
                || dep.may_defs.iter().any(|v| may_bound.contains(v));
            let conflicts_may_def = (0..i).any(|k| {
                !scheduled[k] && dep.may_defs.iter().any(|v| deps[k].may_defs.contains(v))
            });
            let behind_guard = dep.has_partial
                && (0..i).any(|k| {
                    !scheduled[k] && (deps[k].has_guard || deps[k].uses.is_subset(may_bound))
                });
            if rebinds_may_bound || conflicts_may_def || behind_guard {
                continue;
            }
            if dep.defs.iter().any(|v| need.contains(v)) {
                for &u in &dep.uses {
                    if !bound.contains(&u) {
                        need.insert(u);
                    }
                }
            }
        }
        if need.len() == before {
            break;
        }
    }
    need
}
