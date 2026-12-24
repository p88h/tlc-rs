use std::collections::{HashMap, VecDeque};

use tla_check::liveness::bt_graph::CheckBits;
use tla_check::liveness::compact_graph::{CompactBehaviorGraph, CompactStep};
use tla_check::liveness::machine_closure::{
    check_machine_closure, MachineClosureResult, MachineClosureViolation,
};
use tla_check::liveness::solution::OrderOfSolution;
use tla_check::liveness::tb_graph::TBGraph;
use tla_check::liveness::LiveExpr;
use tla_sema::graph::Nid;

#[derive(Clone)]
pub struct OracleEdge {
    pub from: usize,
    pub to: usize,
    pub actions: Vec<bool>,
    pub target_labels: Option<Vec<bool>>,
}

#[derive(Clone)]
pub struct OracleGraph {
    pub nodes: usize,
    pub fps: Vec<u64>,
    pub inits: Vec<usize>,
    pub state_labels: Vec<Vec<bool>>,
    pub edges: Vec<OracleEdge>,
}

fn eval_state(labels: &[bool], expr: &LiveExpr) -> bool {
    match expr {
        LiveExpr::State(Nid(id), _, _, _) => labels.get(*id as usize).copied().unwrap_or(false),
        LiveExpr::Bool(b) => *b,
        _ => false,
    }
}

fn eval_action(labels: &[bool], expr: &LiveExpr) -> bool {
    match expr {
        LiveExpr::Action(Nid(id), _, _, _) => labels.get(*id as usize).copied().unwrap_or(false),
        LiveExpr::Bool(b) => *b,
        _ => false,
    }
}

fn tableau_matches(labels: &[bool], tb: &TBGraph, tab_idx: usize) -> bool {
    tb.get_node(tab_idx)
        .state_preds()
        .iter()
        .all(|pred| match pred {
            LiveExpr::Neg(body) => !eval_state(labels, body),
            other => eval_state(labels, other),
        })
}

fn to_check_bits(exprs: &[LiveExpr], labels: &[bool], is_action: bool) -> CheckBits {
    let flags: Vec<bool> = exprs
        .iter()
        .map(|e| {
            if is_action {
                eval_action(labels, e)
            } else {
                eval_state(labels, e)
            }
        })
        .collect();
    CheckBits::from_bools(&flags)
}

impl OracleGraph {
    pub fn to_compact(&self, solutions: &[OrderOfSolution]) -> CompactBehaviorGraph {
        let per_edge = self.edges.iter().any(|e| e.target_labels.is_some());
        let mut graph = CompactBehaviorGraph::from_solutions(solutions, per_edge);
        let state_bits_for = |node: usize| -> Vec<CheckBits> {
            solutions
                .iter()
                .map(|sol| to_check_bits(sol.state_bin(), &self.state_labels[node], false))
                .collect()
        };
        for &init in &self.inits {
            graph.add_init(self.fps[init], &state_bits_for(init));
        }
        for node in 0..self.nodes {
            let out: Vec<&OracleEdge> = self.edges.iter().filter(|e| e.from == node).collect();
            if out.is_empty() {
                continue;
            }
            let target_fps: Vec<u64> = out.iter().map(|e| self.fps[e.to]).collect();
            let has_dup_fp = target_fps
                .iter()
                .enumerate()
                .any(|(i, fp)| target_fps[i + 1..].contains(fp));
            let per_solution_actions: Vec<Vec<CheckBits>> = solutions
                .iter()
                .map(|sol| {
                    out.iter()
                        .map(|e| to_check_bits(sol.check_action(), &e.actions, true))
                        .collect()
                })
                .collect();
            let per_solution_consistent: Vec<Vec<CheckBits>> = solutions
                .iter()
                .map(|sol| match sol.tableau() {
                    Some(tb) => out
                        .iter()
                        .map(|e| {
                            let labels = e
                                .target_labels
                                .as_deref()
                                .unwrap_or(&self.state_labels[e.to]);
                            let flags: Vec<bool> = (0..tb.len())
                                .map(|idx| tableau_matches(labels, tb, idx))
                                .collect();
                            CheckBits::from_bools(&flags)
                        })
                        .collect(),
                    None => Vec::new(),
                })
                .collect();
            let generation: Vec<u32> = (0..out.len() as u32).collect();
            let state_bits = state_bits_for(node);
            graph.record_step(CompactStep {
                current_fp: self.fps[node],
                state_bits: &state_bits,
                target_fps: &target_fps,
                per_solution_actions: &per_solution_actions,
                per_solution_consistent: &per_solution_consistent,
                generation: &generation,
                has_dup_fp,
            });
        }
        graph
    }
}

fn floyd_warshall(n: usize, edges: &[(usize, usize)]) -> Vec<Vec<bool>> {
    let mut reach = vec![vec![false; n]; n];
    for &(u, v) in edges {
        reach[u][v] = true;
    }
    for k in 0..n {
        let row_k = reach[k].clone();
        for row_i in &mut reach {
            if !row_i[k] {
                continue;
            }
            for (cell, &rk) in row_i.iter_mut().zip(&row_k) {
                *cell |= rk;
            }
        }
    }
    reach
}

struct SolOracle {
    has_tableau: bool,
    tab_len: usize,
    offset: usize,
    init_tabs: Vec<Vec<usize>>,
    good_prod: Vec<bool>,
}

fn edge_tab_ok(graph: &OracleGraph, edge: &OracleEdge, tb: Option<&TBGraph>, nt: usize) -> bool {
    let labels = edge
        .target_labels
        .as_deref()
        .unwrap_or(&graph.state_labels[edge.to]);
    tb.is_none_or(|t| tableau_matches(labels, t, nt))
}

fn build_sol_oracle(graph: &OracleGraph, sol: &OrderOfSolution, offset: usize) -> SolOracle {
    let tab = sol.tableau();
    let tab_len = tab.map_or(1, |t| t.len());
    let prod_n = graph.nodes * tab_len;
    let pid = |s: usize, t: usize| s * tab_len + t;
    let mut init_tabs = vec![Vec::new(); graph.nodes];
    for (s, init_tab) in init_tabs.iter_mut().enumerate().take(graph.nodes) {
        for t in 0..tab_len {
            let ok = tab.is_none_or(|tb| tableau_matches(&graph.state_labels[s], tb, t));
            if ok && tab.is_none_or(|tb| t < tb.get_init_cnt()) {
                init_tab.push(t);
            }
        }
    }
    let mut reach_tabs = vec![false; prod_n];
    for &init in &graph.inits {
        for &t in &init_tabs[init] {
            reach_tabs[pid(init, t)] = true;
        }
    }
    let mut changed = true;
    while changed {
        changed = false;
        for edge in &graph.edges {
            for t in 0..tab_len {
                if !reach_tabs[pid(edge.from, t)] {
                    continue;
                }
                let next_len = tab.map_or(1, |tb| tb.get_node(t).next_size());
                for k in 0..next_len {
                    let nt = tab.map_or(0, |tb| tb.get_node(t).next_at(k));
                    if edge_tab_ok(graph, edge, tab, nt) && !reach_tabs[pid(edge.to, nt)] {
                        reach_tabs[pid(edge.to, nt)] = true;
                        changed = true;
                    }
                }
            }
        }
    }
    let mut union_good = vec![false; prod_n];
    for pem in sol.pems() {
        let mut all_edges = Vec::new();
        let mut ea_edges = Vec::new();
        for edge in &graph.edges {
            let passes_ea = pem
                .ea_action
                .iter()
                .all(|&idx| eval_action(&edge.actions, &sol.check_action()[idx]));
            let aflags: Vec<bool> = sol
                .check_action()
                .iter()
                .map(|e| eval_action(&edge.actions, e))
                .collect();
            for t in 0..tab_len {
                if !reach_tabs[pid(edge.from, t)] {
                    continue;
                }
                let next_len = tab.map_or(1, |tb| tb.get_node(t).next_size());
                for k in 0..next_len {
                    let nt = tab.map_or(0, |tb| tb.get_node(t).next_at(k));
                    if !edge_tab_ok(graph, edge, tab, nt) {
                        continue;
                    }
                    let (u, v) = (pid(edge.from, t), pid(edge.to, nt));
                    all_edges.push((u, v));
                    if passes_ea {
                        ea_edges.push((u, v, aflags.clone()));
                    }
                }
            }
        }
        let ea_pairs: Vec<(usize, usize)> = ea_edges.iter().map(|&(u, v, _)| (u, v)).collect();
        let reach_ea = floyd_warshall(prod_n, &ea_pairs);
        let reach_all = floyd_warshall(prod_n, &all_edges);
        let accepting: Vec<bool> = (0..prod_n)
            .map(|u| {
                if !reach_ea[u][u] {
                    return false;
                }
                let cyc: Vec<usize> = (0..prod_n)
                    .filter(|&x| reach_ea[u][x] && reach_ea[x][u])
                    .collect();
                let ae_s = pem.ae_state.iter().all(|&c| {
                    cyc.iter().any(|&x| {
                        eval_state(&graph.state_labels[x / tab_len], &sol.check_state()[c])
                    })
                });
                let prom = sol.promises().iter().all(|p| {
                    let tb = tab.expect("promise needs tableau");
                    cyc.iter()
                        .any(|&x| tb.get_node(x % tab_len).get_par().is_fulfilling(p))
                });
                let ae_a = pem.ae_action.iter().all(|&c| {
                    ea_edges
                        .iter()
                        .any(|(a, b, f)| cyc.contains(a) && cyc.contains(b) && f[c])
                });
                ae_s && prom && ae_a
            })
            .collect();
        for (p, slot) in union_good.iter_mut().enumerate() {
            *slot |= accepting[p] || (0..prod_n).any(|q| accepting[q] && reach_all[p][q]);
        }
    }
    SolOracle {
        has_tableau: tab.is_some(),
        tab_len,
        offset,
        init_tabs,
        good_prod: union_good,
    }
}

fn step_joint_mask(
    graph: &OracleGraph,
    solutions: &[OrderOfSolution],
    oracles: &[SolOracle],
    edge: &OracleEdge,
    mask: &[u64],
    words: usize,
) -> Box<[u64]> {
    let mut nm = vec![0u64; words].into_boxed_slice();
    for (sol, o) in solutions.iter().zip(oracles.iter()) {
        let Some(tb) = sol.tableau() else { continue };
        for t in 0..o.tab_len {
            let bit = o.offset + t;
            if ((mask[bit >> 6] >> (bit & 63)) & 1) == 0 {
                continue;
            }
            for k in 0..tb.get_node(t).next_size() {
                let nt = tb.get_node(t).next_at(k);
                if edge_tab_ok(graph, edge, Some(tb), nt) {
                    let nbit = o.offset + nt;
                    nm[nbit >> 6] |= 1u64 << (nbit & 63);
                }
            }
        }
    }
    nm
}

fn oracle_check(
    graph: &OracleGraph,
    solutions: &[OrderOfSolution],
) -> (Option<(usize, usize, usize)>, Vec<SolOracle>) {
    let mut oracles = Vec::new();
    let mut total_bits = 0usize;
    for sol in solutions {
        let off = total_bits;
        let o = build_sol_oracle(graph, sol, off);
        if o.has_tableau {
            total_bits += o.tab_len;
        }
        oracles.push(o);
    }
    if graph.inits.is_empty() {
        return (None, oracles);
    }
    let reachable = count_oracle_reachable(graph);
    if solutions.is_empty() {
        return (Some((0, reachable, 0)), oracles);
    }
    let words = total_bits.div_ceil(64);
    let mut free_good = vec![false; graph.nodes];
    let mut good_masks = vec![vec![0u64; words].into_boxed_slice(); graph.nodes];
    let mut init_masks = vec![vec![0u64; words].into_boxed_slice(); graph.nodes];
    for o in &oracles {
        if !o.has_tableau {
            for (s, slot) in free_good.iter_mut().enumerate() {
                *slot |= o.good_prod[s];
            }
            continue;
        }
        for s in 0..graph.nodes {
            for t in 0..o.tab_len {
                if o.good_prod[s * o.tab_len + t] {
                    let bit = o.offset + t;
                    good_masks[s][bit >> 6] |= 1u64 << (bit & 63);
                }
            }
            for &t in &o.init_tabs[s] {
                let bit = o.offset + t;
                init_masks[s][bit >> 6] |= 1u64 << (bit & 63);
            }
        }
    }
    let mut visited: HashMap<(usize, Box<[u64]>), usize> = HashMap::new();
    let mut queue: VecDeque<(usize, Box<[u64]>, usize)> = VecDeque::new();
    let mut has_good = vec![false; graph.nodes];
    let mut has_dead = vec![false; graph.nodes];
    let mut first_dist: Option<usize> = None;
    for &init in &graph.inits {
        let key = (init, init_masks[init].clone());
        if visited.contains_key(&key) {
            continue;
        }
        visited.insert(key.clone(), 0);
        queue.push_back((init, key.1, 0));
    }
    while let Some((s, mask, dist)) = queue.pop_front() {
        let ok = free_good[s]
            || mask
                .iter()
                .zip(good_masks[s].iter())
                .any(|(&a, &b)| (a & b) != 0);
        if ok {
            has_good[s] = true;
        } else {
            has_dead[s] = true;
            if first_dist.is_none() {
                first_dist = Some(dist);
            }
        }
        for edge in graph.edges.iter().filter(|e| e.from == s) {
            let nm = step_joint_mask(graph, solutions, &oracles, edge, &mask, words);
            let key = (edge.to, nm.clone());
            if let std::collections::hash_map::Entry::Vacant(e) = visited.entry(key) {
                e.insert(dist + 1);
                queue.push_back((edge.to, nm, dist + 1));
            }
        }
    }
    let fair = (0..graph.nodes)
        .filter(|&s| has_good[s] && !has_dead[s])
        .count();
    (first_dist.map(|d| (d, reachable, fair)), oracles)
}

fn count_oracle_reachable(graph: &OracleGraph) -> usize {
    let mut seen = vec![false; graph.nodes];
    let mut q = VecDeque::new();
    for &init in &graph.inits {
        if !seen[init] {
            seen[init] = true;
            q.push_back(init);
        }
    }
    while let Some(s) = q.pop_front() {
        for edge in &graph.edges {
            if edge.from == s && !seen[edge.to] {
                seen[edge.to] = true;
                q.push_back(edge.to);
            }
        }
    }
    seen.into_iter().filter(|&v| v).count()
}

fn assert_prefix_is_dead(
    graph: &OracleGraph,
    solutions: &[OrderOfSolution],
    oracles: &[SolOracle],
    witness_path: &[u64],
) {
    let path: Vec<usize> = witness_path
        .iter()
        .map(|&fp| graph.fps.iter().position(|&x| x == fp).expect("fp"))
        .collect();
    let total_bits: usize = oracles
        .iter()
        .filter(|o| o.has_tableau)
        .map(|o| o.tab_len)
        .sum();
    let words = total_bits.div_ceil(64);
    let mut init_mask = vec![0u64; words].into_boxed_slice();
    for o in oracles.iter().filter(|o| o.has_tableau) {
        for &t in &o.init_tabs[path[0]] {
            let bit = o.offset + t;
            init_mask[bit >> 6] |= 1u64 << (bit & 63);
        }
    }
    let mut masks = vec![init_mask];
    for pair in path.windows(2) {
        let mut next_masks = Vec::new();
        for edge in graph
            .edges
            .iter()
            .filter(|e| e.from == pair[0] && e.to == pair[1])
        {
            for mask in &masks {
                let nm = step_joint_mask(graph, solutions, oracles, edge, mask, words);
                if !next_masks.contains(&nm) {
                    next_masks.push(nm);
                }
            }
        }
        masks = next_masks;
    }
    let end = *path.last().expect("non-empty");
    let any_dead = masks.iter().any(|mask| {
        solutions.iter().zip(oracles.iter()).all(|(_, o)| {
            if !o.has_tableau {
                return !o.good_prod[end];
            }
            !(0..o.tab_len).any(|t| {
                let bit = o.offset + t;
                ((mask[bit >> 6] >> (bit & 63)) & 1) != 0 && o.good_prod[end * o.tab_len + t]
            })
        })
    });
    assert!(
        any_dead,
        "prefix {witness_path:?} has no dead concrete edge chain"
    );
}

pub fn assert_matches_oracle(
    graph: &OracleGraph,
    solutions: &[OrderOfSolution],
    name: &str,
) -> Option<MachineClosureViolation> {
    let compact = graph.to_compact(solutions);
    let got = check_machine_closure(solutions, &compact);
    let (expected, oracles) = oracle_check(graph, solutions);
    match (got, expected) {
        (MachineClosureResult::Closed, None) => None,
        (MachineClosureResult::Violated(v), Some((exp_dist, exp_reach, exp_fair))) => {
            assert!(!v.witness_path.is_empty());
            let init_fps: Vec<u64> = graph.inits.iter().map(|&s| graph.fps[s]).collect();
            assert!(init_fps.contains(&v.witness_path[0]), "{name}: init fp");
            assert_eq!(v.witness_path.last(), Some(&v.dead_fp), "{name}: last fp");
            assert_eq!(compact.node_fp(v.dead_state), v.dead_fp, "{name}: dead_fp");
            for pair in v.witness_path.windows(2) {
                let has_edge = graph
                    .edges
                    .iter()
                    .any(|e| graph.fps[e.from] == pair[0] && graph.fps[e.to] == pair[1]);
                assert!(has_edge, "{name}: witness step {pair:?} not a real edge");
            }
            assert_eq!(v.reachable_count, exp_reach, "{name}: reachable_count");
            assert_eq!(v.fair_reachable_count, exp_fair, "{name}: fair_count");
            assert_eq!(v.witness_path.len() - 1, exp_dist, "{name}: witness dist");
            assert_prefix_is_dead(graph, solutions, &oracles, &v.witness_path);
            Some(v)
        }
        (g, e) => panic!("{name}: verdict mismatch: got={g:?} expected={e:?}"),
    }
}
