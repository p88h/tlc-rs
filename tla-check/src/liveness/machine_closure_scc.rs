use std::collections::VecDeque;

use super::bt_graph::CheckMask;
use super::compact_bits::BitVec;
use super::compact_check::is_counterexample_view;
use super::compact_view::ProductView;
use super::pem::PossibleErrorModel;
use super::solution::OrderOfSolution;
use super::tb_graph::TBGraph;
use super::LiveExpr;

pub(crate) fn compute_solution_good_nodes<V: ProductView>(
    view: &V,
    solution: &OrderOfSolution,
) -> Vec<bool> {
    let count = view.node_count();
    let mut union_good = vec![false; count];
    if count == 0 {
        return union_good;
    }
    let reachable = compute_reachable_product(view);
    for pem in solution.pems() {
        let good = compute_good_for_pem(
            view,
            &reachable,
            pem,
            solution.tableau(),
            solution.promises(),
        );
        for (dst, src) in union_good.iter_mut().zip(good) {
            *dst |= src;
        }
    }
    union_good
}

fn compute_good_for_pem<V: ProductView>(
    view: &V,
    reachable: &BitVec,
    pem: &PossibleErrorModel,
    tableau: Option<&TBGraph>,
    promises: &[LiveExpr],
) -> Vec<bool> {
    let count = view.node_count();
    assert!(count < u32::MAX as usize, "compact product node overflow");
    let ea_mask = CheckMask::from_indices(&pem.ea_action);
    let ae_state_mask = CheckMask::from_indices(&pem.ae_state);
    let ae_action_mask = CheckMask::from_indices(&pem.ae_action);
    let has_ae_state = !pem.ae_state.is_empty();
    let has_ae_action = !pem.ae_action.is_empty();

    let mut good_prod = vec![false; count];
    let mut index = vec![u32::MAX; count];
    let mut low = vec![0u32; count];
    let mut on_stack = BitVec::new_zeroed(count);
    let mut component_stack: Vec<u32> = Vec::new();
    let mut component: Vec<usize> = Vec::new();
    let mut members: Option<BitVec> = None;
    let mut frames: Vec<(u32, u32)> = Vec::new();
    let mut discovered = 0u32;

    for root in 0..count {
        if !reachable.get(root) || index[root] != u32::MAX {
            continue;
        }
        index[root] = discovered;
        low[root] = discovered;
        discovered += 1;
        on_stack.set(root);
        component_stack.push(root as u32);
        frames.push((root as u32, 0));

        while let Some(&(node_u32, visited_u32)) = frames.last() {
            let node = node_u32 as usize;
            let visited = visited_u32 as usize;
            let link_len = view.link_count(node);
            if visited < link_len {
                frames.last_mut().expect("dfs frame").1 += 1;
                let pos = link_len - 1 - visited;
                let target = view.link_target(node, pos);
                if !reachable.get(target) || !view.link_passes_mask(node, pos, &ea_mask) {
                    continue;
                }
                let target_index = index[target];
                if target_index == u32::MAX {
                    index[target] = discovered;
                    low[target] = discovered;
                    discovered += 1;
                    on_stack.set(target);
                    component_stack.push(target as u32);
                    frames.push((target as u32, 0));
                } else if on_stack.get(target) {
                    low[node] = low[node].min(target_index);
                }
                continue;
            }
            frames.pop();
            if low[node] == index[node] {
                component.clear();
                loop {
                    let member = component_stack.pop().expect("component stack") as usize;
                    on_stack.clear(member);
                    component.push(member);
                    if member == node {
                        break;
                    }
                }
                if is_counterexample_view(
                    tableau,
                    view,
                    &component,
                    &ea_mask,
                    &ae_state_mask,
                    &ae_action_mask,
                    has_ae_state,
                    has_ae_action,
                    promises,
                    &mut members,
                ) {
                    for &member in &component {
                        good_prod[member] = true;
                    }
                }
            }
            if let Some(&(parent_u32, _)) = frames.last() {
                let parent = parent_u32 as usize;
                low[parent] = low[parent].min(low[node]);
            }
        }
    }

    propagate_backward(view, reachable, &mut good_prod);
    good_prod
}

fn compute_reachable_product<V: ProductView>(view: &V) -> BitVec {
    let count = view.node_count();
    let mut reachable = BitVec::new_zeroed(count);
    let mut queue = VecDeque::new();
    for &init in view.init_nodes() {
        let idx = init as usize;
        if !reachable.get(idx) {
            reachable.set(idx);
            queue.push_back(idx);
        }
    }
    while let Some(node) = queue.pop_front() {
        for pos in 0..view.link_count(node) {
            let target = view.link_target(node, pos);
            if !reachable.get(target) {
                reachable.set(target);
                queue.push_back(target);
            }
        }
    }
    reachable
}

fn propagate_backward<V: ProductView>(view: &V, reachable: &BitVec, good_prod: &mut [bool]) {
    let count = view.node_count();
    let mut in_deg = vec![0usize; count];
    for node in 0..count {
        if !reachable.get(node) {
            continue;
        }
        for pos in 0..view.link_count(node) {
            let target = view.link_target(node, pos);
            if reachable.get(target) {
                in_deg[target] += 1;
            }
        }
    }
    let mut offsets = vec![0usize; count + 1];
    for node in 0..count {
        offsets[node + 1] = offsets[node] + in_deg[node];
    }
    let mut cursor = offsets[..count].to_vec();
    let mut rev_targets = vec![0u32; offsets[count]];
    for node in 0..count {
        if !reachable.get(node) {
            continue;
        }
        for pos in 0..view.link_count(node) {
            let target = view.link_target(node, pos);
            if reachable.get(target) {
                rev_targets[cursor[target]] = node as u32;
                cursor[target] += 1;
            }
        }
    }
    let mut queue = VecDeque::new();
    for (node, &is_good) in good_prod.iter().enumerate() {
        if is_good && reachable.get(node) {
            queue.push_back(node);
        }
    }
    while let Some(node) = queue.pop_front() {
        for &prev_u32 in &rev_targets[offsets[node]..offsets[node + 1]] {
            let prev = prev_u32 as usize;
            if !good_prod[prev] {
                good_prod[prev] = true;
                queue.push_back(prev);
            }
        }
    }
}
