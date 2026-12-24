use std::collections::{HashSet, VecDeque};

use super::compact_graph::CompactBehaviorGraph;
use super::compact_view::ProductView;
use super::live_check::Counterexample;
use super::machine_closure_product::ExactTableauProduct;
use super::machine_closure_scc::compute_solution_good_nodes;
use super::solution::OrderOfSolution;

pub const MAX_SAFETY_NODES: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SafetyProp {
    True,
    Init(usize),
    AlwaysState(usize),
    AlwaysAction(usize),
    Conj(Vec<SafetyProp>),
    WhilePlus(Box<SafetyProp>, Box<SafetyProp>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NodeOp {
    True,
    Init(usize),
    AlwaysState(usize),
    AlwaysAction(usize),
    Conj { start: u8, len: u8 },
    WhilePlus { env: u8, sys: u8 },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompiledSafetyProp {
    nodes: Vec<NodeOp>,
    conj_args: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WhilePlusObligation {
    pub branch: usize,
    pub prop: CompiledSafetyProp,
    pub init_guard: Option<usize>,
    pub always_suffix: bool,
}

impl CompiledSafetyProp {
    pub fn compile(prop: &SafetyProp) -> Option<Self> {
        let mut nodes = Vec::new();
        let mut conj_args = Vec::new();
        compile_node(prop, &mut nodes, &mut conj_args)?;
        Some(Self { nodes, conj_args })
    }

    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    pub fn eval_init(&self, state_bits: impl Fn(usize) -> bool) -> u64 {
        let mut mask = 0u64;
        for (idx, op) in self.nodes.iter().enumerate() {
            let ok = match *op {
                NodeOp::True | NodeOp::AlwaysAction(_) => true,
                NodeOp::Init(atom) | NodeOp::AlwaysState(atom) => state_bits(atom),
                NodeOp::Conj { start, len } => {
                    let s = start as usize;
                    let e = s + len as usize;
                    self.conj_args[s..e]
                        .iter()
                        .all(|&child| ((mask >> child) & 1) != 0)
                }
                NodeOp::WhilePlus { sys, .. } => ((mask >> sys) & 1) != 0,
            };
            if ok {
                mask |= 1u64 << idx;
            }
        }
        mask
    }

    pub fn eval_step(
        &self,
        prev_mask: u64,
        state_bits: impl Fn(usize) -> bool,
        edge_bits: impl Fn(usize) -> bool,
    ) -> u64 {
        let mut mask = 0u64;
        for (idx, op) in self.nodes.iter().enumerate() {
            let prev = ((prev_mask >> idx) & 1) != 0;
            let ok = match *op {
                NodeOp::True => true,
                NodeOp::Init(_) => prev,
                NodeOp::AlwaysState(atom) => prev && state_bits(atom),
                NodeOp::AlwaysAction(atom) => prev && edge_bits(atom),
                NodeOp::Conj { start, len } => {
                    let s = start as usize;
                    let e = s + len as usize;
                    self.conj_args[s..e]
                        .iter()
                        .all(|&child| ((mask >> child) & 1) != 0)
                }
                NodeOp::WhilePlus { env, sys } => {
                    let prev_env = ((prev_mask >> env) & 1) != 0;
                    let cur_sys = ((mask >> sys) & 1) != 0;
                    prev && (!prev_env || cur_sys)
                }
            };
            if ok {
                mask |= 1u64 << idx;
            }
        }
        mask
    }

    pub fn root_ok(&self, mask: u64) -> bool {
        let root = self.nodes.len() - 1;
        ((mask >> root) & 1) != 0
    }
}

fn compile_node(prop: &SafetyProp, nodes: &mut Vec<NodeOp>, conj_args: &mut Vec<u8>) -> Option<u8> {
    let op = match prop {
        SafetyProp::True => NodeOp::True,
        SafetyProp::Init(atom) => NodeOp::Init(*atom),
        SafetyProp::AlwaysState(atom) => NodeOp::AlwaysState(*atom),
        SafetyProp::AlwaysAction(atom) => NodeOp::AlwaysAction(*atom),
        SafetyProp::Conj(items) => {
            if items.is_empty() {
                NodeOp::True
            } else {
                let mut children = Vec::with_capacity(items.len());
                for item in items {
                    children.push(compile_node(item, nodes, conj_args)?);
                }
                let start = u8::try_from(conj_args.len()).ok()?;
                let len = u8::try_from(children.len()).ok()?;
                conj_args.extend(children);
                NodeOp::Conj { start, len }
            }
        }
        SafetyProp::WhilePlus(env, sys) => {
            let env_idx = compile_node(env, nodes, conj_args)?;
            let sys_idx = compile_node(sys, nodes, conj_args)?;
            NodeOp::WhilePlus {
                env: env_idx,
                sys: sys_idx,
            }
        }
    };
    if nodes.len() >= MAX_SAFETY_NODES {
        return None;
    }
    let idx = nodes.len() as u8;
    nodes.push(op);
    Some(idx)
}

pub fn fair_reachable_fps(
    solutions: &[OrderOfSolution],
    behavior: &CompactBehaviorGraph,
) -> HashSet<u64> {
    let count = behavior.node_count();
    let mut good = vec![false; count];
    if solutions.is_empty() {
        return HashSet::new();
    }
    for (sol_idx, solution) in solutions.iter().enumerate() {
        if let Some(tableau) = solution.tableau() {
            let product =
                ExactTableauProduct::build(behavior, sol_idx, tableau, solution.state_bin());
            let prod_good = compute_solution_good_nodes(&product, solution);
            for (prod_node, &is_good) in prod_good.iter().enumerate() {
                if is_good {
                    good[product.node_state(prod_node)] = true;
                }
            }
        } else {
            let view = super::compact_view::DirectBehaviorView::new(behavior, sol_idx);
            let node_good = compute_solution_good_nodes(&view, solution);
            for (dst, src) in good.iter_mut().zip(node_good) {
                *dst |= src;
            }
        }
    }
    good.into_iter()
        .enumerate()
        .filter(|&(_, is_good)| is_good)
        .map(|(idx, _)| behavior.node_fp(idx))
        .collect()
}

pub fn check_while_plus_graph(
    obligations: &[WhilePlusObligation],
    graph: &CompactBehaviorGraph,
    fair_reachable: Option<&[bool]>,
) -> Option<Counterexample> {
    if graph.init_nodes().is_empty() || obligations.is_empty() {
        return None;
    }
    let reach_parents = compute_reach_parents(graph);
    for obligation in obligations {
        if let Some(cex) =
            check_single_obligation(obligation, graph, fair_reachable, &reach_parents)
        {
            return Some(cex);
        }
    }
    None
}

fn compute_reach_parents(graph: &CompactBehaviorGraph) -> Vec<Option<u32>> {
    let count = graph.node_count();
    let mut parent = vec![None; count];
    let mut visited = vec![false; count];
    let mut queue = VecDeque::new();
    for &init in graph.init_nodes() {
        let idx = init as usize;
        if !visited[idx] {
            visited[idx] = true;
            queue.push_back(idx);
        }
    }
    while let Some(node) = queue.pop_front() {
        let (start, len) = graph.edge_range(node);
        for offset in 0..len {
            let target = graph.edge_target(start + offset);
            if !visited[target] {
                visited[target] = true;
                parent[target] = Some(node as u32);
                queue.push_back(target);
            }
        }
    }
    parent
}

fn reconstruct_prefix(state: usize, reach_parents: &[Option<u32>], inits: &[u32]) -> Vec<usize> {
    let mut path = Vec::new();
    let mut cur = state;
    loop {
        path.push(cur);
        match reach_parents[cur] {
            Some(p) => cur = p as usize,
            None => break,
        }
    }
    path.reverse();
    if path.is_empty() && !inits.is_empty() {
        path.push(inits[0] as usize);
    }
    path
}

fn check_single_obligation(
    ob: &WhilePlusObligation,
    graph: &CompactBehaviorGraph,
    fair_reachable: Option<&[bool]>,
    reach_parents: &[Option<u32>],
) -> Option<Counterexample> {
    let state_bits = graph.state_checks(ob.branch);
    let action_bits = graph.action_checks(ob.branch);
    let mut seeds = Vec::new();
    if ob.always_suffix {
        let reach_visited = compute_visited(graph);
        for (state, &is_reach) in reach_visited.iter().enumerate() {
            if is_reach {
                seeds.push(state);
            }
        }
    } else {
        for &init in graph.init_nodes() {
            let state = init as usize;
            if let Some(guard) = ob.init_guard {
                if !state_bits.bit(state, guard) {
                    continue;
                }
            }
            seeds.push(state);
        }
    }
    let mut visited: HashSet<(usize, u64)> = HashSet::new();
    let mut entries: Vec<(usize, Option<usize>)> = Vec::new();
    let mut queue: VecDeque<(usize, usize, u64)> = VecDeque::new();
    for seed in seeds {
        let mask = ob.prop.eval_init(|atom| state_bits.bit(seed, atom));
        let is_fair = fair_reachable.is_none_or(|fr| fr[seed]);
        if !ob.prop.root_ok(mask) && is_fair {
            return Some(build_counterexample(
                ob.branch,
                seed,
                &[(seed, None)],
                0,
                ob.always_suffix,
                reach_parents,
                graph,
            ));
        }
        if visited.insert((seed, mask)) {
            let id = entries.len();
            entries.push((seed, None));
            queue.push_back((id, seed, mask));
        }
    }
    while let Some((entry_id, state, mask)) = queue.pop_front() {
        let (start, len) = graph.edge_range(state);
        for offset in 0..len {
            let edge_idx = start + offset;
            let target = graph.edge_target(edge_idx);
            let next_mask = ob.prop.eval_step(
                mask,
                |atom| state_bits.bit(target, atom),
                |atom| action_bits.bit(edge_idx, atom),
            );
            let next_id = entries.len();
            let is_fair = fair_reachable.is_none_or(|fr| fr[target]);
            if !ob.prop.root_ok(next_mask) && is_fair {
                entries.push((target, Some(entry_id)));
                return Some(build_counterexample(
                    ob.branch,
                    target,
                    &entries,
                    next_id,
                    ob.always_suffix,
                    reach_parents,
                    graph,
                ));
            }
            if visited.insert((target, next_mask)) {
                entries.push((target, Some(entry_id)));
                queue.push_back((next_id, target, next_mask));
            }
        }
    }
    None
}

fn compute_visited(graph: &CompactBehaviorGraph) -> Vec<bool> {
    let mut visited = vec![false; graph.node_count()];
    let mut queue = VecDeque::new();
    for &init in graph.init_nodes() {
        let idx = init as usize;
        if !visited[idx] {
            visited[idx] = true;
            queue.push_back(idx);
        }
    }
    while let Some(node) = queue.pop_front() {
        let (start, len) = graph.edge_range(node);
        for offset in 0..len {
            let target = graph.edge_target(start + offset);
            if !visited[target] {
                visited[target] = true;
                queue.push_back(target);
            }
        }
    }
    visited
}

fn build_counterexample(
    solution: usize,
    _violating_state: usize,
    entries: &[(usize, Option<usize>)],
    end_entry: usize,
    always_suffix: bool,
    reach_parents: &[Option<u32>],
    graph: &CompactBehaviorGraph,
) -> Counterexample {
    let mut suffix = Vec::new();
    let mut cur = end_entry;
    loop {
        let (state, parent) = entries[cur];
        suffix.push(state);
        match parent {
            Some(p) => cur = p,
            None => break,
        }
    }
    suffix.reverse();
    let mut states = if always_suffix && !suffix.is_empty() {
        let mut prefix = reconstruct_prefix(suffix[0], reach_parents, graph.init_nodes());
        prefix.extend_from_slice(&suffix[1..]);
        prefix
    } else {
        suffix
    };
    if states.is_empty() && !graph.init_nodes().is_empty() {
        states.push(graph.init_nodes()[0] as usize);
    }
    let path: Vec<u64> = states.iter().map(|&s| graph.node_fp(s)).collect();
    let last_fp = *path.last().unwrap_or(&0);
    let cycle_position = path.len();
    Counterexample {
        solution,
        component: vec![*states.last().unwrap_or(&0)],
        states,
        path,
        cycle_start: last_fp,
        stuttering: true,
        cycle_position,
    }
}
