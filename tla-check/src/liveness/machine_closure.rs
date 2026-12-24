use std::collections::{HashMap, VecDeque};

use super::compact_bits::BitVec;
use super::compact_graph::CompactBehaviorGraph;
use super::compact_view::{DirectBehaviorView, ProductView};
use super::machine_closure_product::ExactTableauProduct;
use super::machine_closure_scc::compute_solution_good_nodes;
use super::solution::OrderOfSolution;

pub const MAX_SUBSET_STATES: usize = 250_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MachineClosureViolation {
    pub witness_path: Vec<u64>,
    pub dead_fp: u64,
    pub dead_state: usize,
    pub reachable_count: usize,
    pub fair_reachable_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MachineClosureResult {
    Closed,
    Violated(MachineClosureViolation),
    BudgetExceeded { visited: usize, limit: usize },
}

struct TableauBranch<'a> {
    product: ExactTableauProduct<'a>,
    good_prod: Vec<bool>,
    bit_offset: usize,
}

pub fn check_machine_closure(
    solutions: &[OrderOfSolution],
    behavior: &CompactBehaviorGraph,
) -> MachineClosureResult {
    check_machine_closure_with_budget(solutions, behavior, MAX_SUBSET_STATES)
}

pub fn check_machine_closure_with_budget(
    solutions: &[OrderOfSolution],
    behavior: &CompactBehaviorGraph,
    subset_budget: usize,
) -> MachineClosureResult {
    if behavior.init_nodes().is_empty() {
        return MachineClosureResult::Closed;
    }
    if solutions.is_empty() {
        let reachable_count = count_reachable(behavior);
        let init = behavior.init_nodes()[0] as usize;
        let init_fp = behavior.node_fp(init);
        return MachineClosureResult::Violated(MachineClosureViolation {
            witness_path: vec![init_fp],
            dead_fp: init_fp,
            dead_state: init,
            reachable_count,
            fair_reachable_count: 0,
        });
    }
    assert_eq!(
        behavior.branches_len(),
        solutions.len(),
        "behavior graph branch count must match solutions length"
    );

    let mut free_good = vec![false; behavior.node_count()];
    let mut tableau_branches: Vec<TableauBranch<'_>> = Vec::new();
    let mut total_bits = 0usize;

    for (sol_idx, solution) in solutions.iter().enumerate() {
        if let Some(tableau) = solution.tableau() {
            let product =
                ExactTableauProduct::build(behavior, sol_idx, tableau, solution.state_bin());
            let good_prod = compute_solution_good_nodes(&product, solution);
            let width = tableau.len();
            tableau_branches.push(TableauBranch {
                product,
                good_prod,
                bit_offset: total_bits,
            });
            total_bits += width;
        } else {
            let view = DirectBehaviorView::new(behavior, sol_idx);
            let good = compute_solution_good_nodes(&view, solution);
            for (dst, src) in free_good.iter_mut().zip(good) {
                *dst |= src;
            }
        }
    }

    if tableau_branches.is_empty() {
        return match find_shortest_dead_state(behavior, &free_good) {
            Some(violation) => MachineClosureResult::Violated(violation),
            None => MachineClosureResult::Closed,
        };
    }

    check_joint_tableau(
        behavior,
        &free_good,
        &tableau_branches,
        total_bits,
        subset_budget,
    )
}

#[inline]
fn set_bit(words: &mut [u64], bit: usize) {
    words[bit >> 6] |= 1u64 << (bit & 63);
}

#[inline]
fn get_bit(words: &[u64], bit: usize) -> bool {
    ((words[bit >> 6] >> (bit & 63)) & 1) != 0
}

#[inline]
fn intersects(a: &[u64], b: &[u64]) -> bool {
    a.iter().zip(b.iter()).any(|(&x, &y)| (x & y) != 0)
}

fn check_joint_tableau(
    behavior: &CompactBehaviorGraph,
    free_good: &[bool],
    branches: &[TableauBranch<'_>],
    total_bits: usize,
    subset_budget: usize,
) -> MachineClosureResult {
    let state_count = behavior.node_count();
    let words = total_bits.div_ceil(64);
    let mut state_prod_nodes: Vec<Vec<Vec<u32>>> =
        vec![vec![Vec::new(); state_count]; branches.len()];
    let mut good_masks: Vec<Box<[u64]>> = vec![vec![0u64; words].into_boxed_slice(); state_count];
    let mut init_masks: Vec<Box<[u64]>> = vec![vec![0u64; words].into_boxed_slice(); state_count];

    for (b_idx, branch) in branches.iter().enumerate() {
        for (node, &is_good) in branch.good_prod.iter().enumerate() {
            let state = branch.product.node_state(node);
            state_prod_nodes[b_idx][state].push(node as u32);
            if is_good {
                set_bit(
                    &mut good_masks[state],
                    branch.bit_offset + branch.product.node_tableau(node),
                );
            }
        }
        for &init_u32 in branch.product.init_nodes() {
            let node = init_u32 as usize;
            let state = branch.product.node_state(node);
            set_bit(
                &mut init_masks[state],
                branch.bit_offset + branch.product.node_tableau(node),
            );
        }
    }

    let mut has_good = vec![false; state_count];
    let mut has_dead = vec![false; state_count];
    let mut visited: HashMap<(usize, Box<[u64]>), u32> = HashMap::new();
    let mut entry_state: Vec<u32> = Vec::new();
    let mut entry_parent: Vec<u32> = Vec::new();
    let mut queue: VecDeque<(u32, usize, Box<[u64]>)> = VecDeque::new();
    let mut seen_init = BitVec::new_zeroed(state_count);
    let mut first_dead: Option<u32> = None;

    for &init_u32 in behavior.init_nodes() {
        let state = init_u32 as usize;
        if seen_init.get(state) {
            continue;
        }
        seen_init.set(state);
        if visited.len() >= subset_budget {
            return MachineClosureResult::BudgetExceeded {
                visited: visited.len(),
                limit: subset_budget,
            };
        }
        let mask = init_masks[state].clone();
        let entry_id = entry_state.len() as u32;
        entry_state.push(init_u32);
        entry_parent.push(u32::MAX);
        visited.insert((state, mask.clone()), entry_id);
        queue.push_back((entry_id, state, mask));
    }

    let mut truncated = false;

    'bfs: while let Some((entry_id, state, mask)) = queue.pop_front() {
        let is_good = free_good[state] || intersects(&mask, &good_masks[state]);
        if is_good {
            has_good[state] = true;
        } else {
            has_dead[state] = true;
            if first_dead.is_none() {
                first_dead = Some(entry_id);
            }
        }
        let (edge_start, edge_len) = behavior.edge_range(state);
        if edge_len == 0 {
            continue;
        }
        let mut edge_masks: Vec<Box<[u64]>> = vec![vec![0u64; words].into_boxed_slice(); edge_len];
        for (b_idx, branch) in branches.iter().enumerate() {
            for &node_u32 in &state_prod_nodes[b_idx][state] {
                let node = node_u32 as usize;
                let src_bit = branch.bit_offset + branch.product.node_tableau(node);
                if !get_bit(&mask, src_bit) {
                    continue;
                }
                for pos in 0..branch.product.link_count(node) {
                    let edge_idx = branch.product.link_edge(node, pos);
                    let target = branch.product.link_target(node, pos);
                    let dst_bit = branch.bit_offset + branch.product.node_tableau(target);
                    set_bit(&mut edge_masks[edge_idx - edge_start], dst_bit);
                }
            }
        }
        for (offset, next_mask) in edge_masks.into_iter().enumerate() {
            let next_state = behavior.edge_target(edge_start + offset);
            let key = (next_state, next_mask.clone());
            if visited.contains_key(&key) {
                continue;
            }
            if visited.len() >= subset_budget {
                if first_dead.is_none() {
                    return MachineClosureResult::BudgetExceeded {
                        visited: visited.len(),
                        limit: subset_budget,
                    };
                }
                truncated = true;
                break 'bfs;
            }
            let next_id = entry_state.len() as u32;
            entry_state.push(next_state as u32);
            entry_parent.push(entry_id);
            visited.insert(key, next_id);
            queue.push_back((next_id, next_state, next_mask));
        }
    }

    let Some(dead_entry) = first_dead else {
        return MachineClosureResult::Closed;
    };
    let mut witness_path = Vec::new();
    let mut cur = dead_entry as usize;
    loop {
        witness_path.push(behavior.node_fp(entry_state[cur] as usize));
        if entry_parent[cur] == u32::MAX {
            break;
        }
        cur = entry_parent[cur] as usize;
    }
    witness_path.reverse();
    let dead_state = entry_state[dead_entry as usize] as usize;
    let reachable_count = count_reachable(behavior);
    let fair_reachable_count = if truncated {
        0
    } else {
        (0..state_count)
            .filter(|&s| has_good[s] && !has_dead[s])
            .count()
    };
    MachineClosureResult::Violated(MachineClosureViolation {
        witness_path,
        dead_fp: behavior.node_fp(dead_state),
        dead_state,
        reachable_count,
        fair_reachable_count,
    })
}

fn count_reachable(behavior: &CompactBehaviorGraph) -> usize {
    let count = behavior.node_count();
    let mut seen = BitVec::new_zeroed(count);
    let mut queue = VecDeque::new();
    let mut reachable_count = 0usize;
    for &init_u32 in behavior.init_nodes() {
        let init = init_u32 as usize;
        if !seen.get(init) {
            seen.set(init);
            queue.push_back(init);
            reachable_count += 1;
        }
    }
    while let Some(state) = queue.pop_front() {
        for &target_u32 in behavior.edge_targets_slice(state) {
            let target = target_u32 as usize;
            if !seen.get(target) {
                seen.set(target);
                queue.push_back(target);
                reachable_count += 1;
            }
        }
    }
    reachable_count
}

fn find_shortest_dead_state(
    behavior: &CompactBehaviorGraph,
    fair_reachable: &[bool],
) -> Option<MachineClosureViolation> {
    let count = behavior.node_count();
    let mut seen = BitVec::new_zeroed(count);
    let mut parent = vec![u32::MAX; count];
    let mut queue = VecDeque::new();
    let mut reachable_count = 0usize;
    let mut fair_reachable_count = 0usize;
    let mut first_dead: Option<usize> = None;

    for &init_u32 in behavior.init_nodes() {
        let init = init_u32 as usize;
        if !seen.get(init) {
            seen.set(init);
            queue.push_back(init);
            reachable_count += 1;
            if fair_reachable[init] {
                fair_reachable_count += 1;
            } else if first_dead.is_none() {
                first_dead = Some(init);
            }
        }
    }
    while let Some(state) = queue.pop_front() {
        for &target_u32 in behavior.edge_targets_slice(state) {
            let target = target_u32 as usize;
            if !seen.get(target) {
                seen.set(target);
                parent[target] = state as u32;
                queue.push_back(target);
                reachable_count += 1;
                if fair_reachable[target] {
                    fair_reachable_count += 1;
                } else if first_dead.is_none() {
                    first_dead = Some(target);
                }
            }
        }
    }
    let dead_state = first_dead?;
    let mut witness_path = Vec::new();
    let mut cur = dead_state;
    loop {
        witness_path.push(behavior.node_fp(cur));
        if parent[cur] == u32::MAX {
            break;
        }
        cur = parent[cur] as usize;
    }
    witness_path.reverse();
    Some(MachineClosureViolation {
        witness_path,
        dead_fp: behavior.node_fp(dead_state),
        dead_state,
        reachable_count,
        fair_reachable_count,
    })
}
