use std::collections::VecDeque;

use super::bt_graph::{CheckBits, CheckMask};
use super::compact_bits::BitVec;
use super::compact_graph::CompactBehaviorGraph;
use super::compact_product::{build_compact_from_behavior, build_compact_product_with};
use super::compact_trace::{behavior_path_view, prefix_to};
use super::compact_view::{CompactProductView, DirectBehaviorView, ProductView};
use super::ext_temporal::check_ext_pem;
use super::ext_views::build_ext_compact_product;
use super::late_states::LateStates;
use super::live_check::Counterexample;
use super::pem::PossibleErrorModel;
use super::solution::OrderOfSolution;
use super::tb_graph::TBGraph;
use super::LiveExpr;

pub(crate) fn check_compact_solution(
    index: usize,
    solution: &OrderOfSolution,
    behavior: &CompactBehaviorGraph,
    final_check: bool,
    late: Option<&mut dyn LateStates>,
) -> Option<Counterexample> {
    let has_ext = solution
        .pems()
        .iter()
        .any(|pem| !pem.always_action.is_empty() || !pem.even_action.is_empty());
    if let Some(tableau) = solution.tableau() {
        let state_bin = solution.state_bin();
        if has_ext {
            let ext_product = build_ext_compact_product(behavior, index, tableau, state_bin);
            let ext_view = CompactProductView::new(behavior, index, &ext_product);
            let has_classic = solution
                .pems()
                .iter()
                .any(|pem| pem.always_action.is_empty() && pem.even_action.is_empty());
            if !has_classic {
                return check_view_pems(index, solution, &ext_view, final_check);
            }
            let mut late = late;
            let reborrowed = late.as_mut().map(|late| &mut **late as &mut dyn LateStates);
            let product =
                build_compact_product_with(behavior, index, tableau, state_bin, reborrowed);
            if late.is_some_and(|late| late.failed()) {
                return None;
            }
            let view = CompactProductView::new(behavior, index, &product);
            return check_view_pems_with_ext(index, solution, &view, Some(&ext_view), final_check);
        }
        let mut late = late;
        let reborrowed = late.as_mut().map(|late| &mut **late as &mut dyn LateStates);
        let product = build_compact_product_with(behavior, index, tableau, state_bin, reborrowed);
        if late.is_some_and(|late| late.failed()) {
            return None;
        }
        let view = CompactProductView::new(behavior, index, &product);
        return check_view_pems(index, solution, &view, final_check);
    }
    if behavior.has_dup_edges() {
        let product = build_compact_from_behavior(behavior, index);
        let view = CompactProductView::new(behavior, index, &product);
        let direct = DirectBehaviorView::new(behavior, index);
        return check_view_pems_with_ext(index, solution, &view, Some(&direct), final_check);
    }
    let view = DirectBehaviorView::new(behavior, index);
    check_view_pems(index, solution, &view, final_check)
}

fn check_view_pems<V: ProductView>(
    index: usize,
    solution: &OrderOfSolution,
    view: &V,
    final_check: bool,
) -> Option<Counterexample> {
    check_view_pems_with_ext(index, solution, view, None::<&V>, final_check)
}

fn check_view_pems_with_ext<V: ProductView, E: ProductView>(
    index: usize,
    solution: &OrderOfSolution,
    view: &V,
    ext_view: Option<&E>,
    final_check: bool,
) -> Option<Counterexample> {
    for pem in solution.pems() {
        if !pem.always_action.is_empty() || !pem.even_action.is_empty() {
            let found = match ext_view {
                Some(direct) => check_ext_pem(index, solution, direct, pem, final_check),
                None => check_ext_pem(index, solution, view, pem, final_check),
            };
            if let Some(cex) = found {
                return Some(cex);
            }
            continue;
        }
        let Some((component, start)) = first_counterexample(
            view,
            pem,
            solution.tableau(),
            solution.promises(),
            !final_check,
        ) else {
            continue;
        };
        let prefix = prefix_to(view, start);
        let (path, stuttering, cycle_position) = behavior_path_view(
            view,
            &component,
            start,
            &prefix,
            pem,
            solution.promises(),
            solution.tableau(),
        );
        return Some(Counterexample {
            solution: index,
            component: component.clone(),
            states: component.iter().map(|&n| view.node_state(n)).collect(),
            path,
            cycle_start: view.state_fp(view.node_state(start)),
            stuttering,
            cycle_position,
        });
    }
    None
}

fn first_counterexample<V: ProductView>(
    view: &V,
    pem: &PossibleErrorModel,
    tableau: Option<&TBGraph>,
    promises: &[LiveExpr],
    partial: bool,
) -> Option<(Vec<usize>, usize)> {
    first_counterexample_where(view, pem, tableau, promises, partial, |_| true)
}

pub(crate) fn first_counterexample_where<V: ProductView>(
    view: &V,
    pem: &PossibleErrorModel,
    tableau: Option<&TBGraph>,
    promises: &[LiveExpr],
    partial: bool,
    accept_component: impl Fn(&[usize]) -> bool,
) -> Option<(Vec<usize>, usize)> {
    let count = view.node_count();
    assert!(count < u32::MAX as usize, "compact product node overflow");
    let ea_mask = CheckMask::from_indices(&pem.ea_action);
    let ae_state_mask = CheckMask::from_indices(&pem.ae_state);
    let ae_action_mask = CheckMask::from_indices(&pem.ae_action);
    let has_ae_state = !pem.ae_state.is_empty();
    let has_ae_action = !pem.ae_action.is_empty();

    let mut index: Vec<u32> = vec![u32::MAX; count];
    let mut low: Vec<u32> = vec![0; count];
    let mut on_stack = BitVec::new_zeroed(count);
    let mut component_stack: Vec<u32> = Vec::new();
    let mut component: Vec<usize> = Vec::new();
    let mut members: Option<BitVec> = None;
    let mut frames: Vec<(u32, u32)> = Vec::new();
    let mut discovered = 0u32;
    let mut roots: VecDeque<u32> = VecDeque::new();

    for &initial in view.init_nodes() {
        if view.is_ready(initial as usize, partial) {
            roots.push_back(initial);
        }
    }

    while let Some(root_u32) = roots.pop_front() {
        let root = root_u32 as usize;
        if index[root] != u32::MAX {
            continue;
        }
        index[root] = discovered;
        low[root] = discovered;
        discovered += 1;
        on_stack.set(root);
        component_stack.push(root_u32);
        enqueue_failing_roots(view, root, &ea_mask, partial, &index, &mut roots);
        frames.push((root_u32, 0));

        while let Some(&(node_u32, visited_u32)) = frames.last() {
            let node = node_u32 as usize;
            let visited = visited_u32 as usize;
            let link_len = view.link_count(node);
            if visited < link_len {
                frames.last_mut().expect("dfs frame").1 += 1;
                let pos = link_len - 1 - visited;
                let target = view.link_target(node, pos);
                if !view.link_passes_mask(node, pos, &ea_mask) || !view.is_ready(target, partial) {
                    continue;
                }
                let target_index = index[target];
                if target_index == u32::MAX {
                    index[target] = discovered;
                    low[target] = discovered;
                    discovered += 1;
                    on_stack.set(target);
                    component_stack.push(target as u32);
                    enqueue_failing_roots(view, target, &ea_mask, partial, &index, &mut roots);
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
                if accept_component(&component)
                    && is_counterexample_view(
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
                    )
                {
                    return Some((component, node));
                }
            }
            if let Some(&(parent_u32, _)) = frames.last() {
                let parent = parent_u32 as usize;
                low[parent] = low[parent].min(low[node]);
            }
        }
    }
    None
}

fn enqueue_failing_roots<V: ProductView>(
    view: &V,
    node: usize,
    ea_mask: &CheckMask,
    partial: bool,
    index: &[u32],
    roots: &mut VecDeque<u32>,
) {
    let link_len = view.link_count(node);
    for pos in 0..link_len {
        if !view.link_passes_mask(node, pos, ea_mask) {
            let target = view.link_target(node, pos);
            if index[target] == u32::MAX && view.is_ready(target, partial) {
                roots.push_back(target as u32);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn is_counterexample_view<V: ProductView>(
    tableau: Option<&TBGraph>,
    view: &V,
    component: &[usize],
    ea_mask: &CheckMask,
    ae_state_mask: &CheckMask,
    ae_action_mask: &CheckMask,
    has_ae_state: bool,
    has_ae_action: bool,
    promises: &[LiveExpr],
    members: &mut Option<BitVec>,
) -> bool {
    if component.is_empty() {
        return false;
    }
    if component.len() == 1 {
        let node = component[0];
        let link_len = view.link_count(node);
        let stutters = (0..link_len).any(|pos| {
            view.link_target(node, pos) == node && view.link_passes_mask(node, pos, ea_mask)
        });
        if !stutters {
            return false;
        }
    }

    if has_ae_state {
        if component.len() == 1 {
            if !view.state_matches_mask(component[0], ae_state_mask) {
                return false;
            }
        } else {
            let mut seen = CheckBits::empty();
            let mut satisfied = false;
            for &node_index in component {
                view.or_state_checks_into(node_index, &mut seen);
                if ae_state_mask.passes(&seen) {
                    satisfied = true;
                    break;
                }
            }
            if !satisfied {
                return false;
            }
        }
    }

    let promises_hold = promises.iter().all(|promise| {
        let tableau = tableau.expect("promise requires tableau");
        component.iter().any(|&node_index| {
            tableau
                .get_node(view.node_tableau(node_index))
                .get_par()
                .is_fulfilling(promise)
        })
    });
    if !promises_hold {
        return false;
    }

    if !has_ae_action {
        return true;
    }

    if component.len() == 1 {
        let node = component[0];
        let mut seen = CheckBits::empty();
        for pos in 0..view.link_count(node) {
            if view.link_target(node, pos) == node && view.link_passes_mask(node, pos, ea_mask) {
                view.or_link_checks_into(node, pos, &mut seen);
                if ae_action_mask.passes(&seen) {
                    return true;
                }
            }
        }
        return false;
    }

    if component.len() <= 16 {
        let mut seen = CheckBits::empty();
        for &node_index in component {
            for pos in 0..view.link_count(node_index) {
                let target = view.link_target(node_index, pos);
                if component.contains(&target) && view.link_passes_mask(node_index, pos, ea_mask) {
                    view.or_link_checks_into(node_index, pos, &mut seen);
                    if ae_action_mask.passes(&seen) {
                        return true;
                    }
                }
            }
        }
        return false;
    }

    let mem = members.get_or_insert_with(|| BitVec::new_zeroed(view.node_count()));
    for &node in component {
        mem.set(node);
    }
    let mut seen = CheckBits::empty();
    let mut found = false;
    'outer: for &node_index in component {
        for pos in 0..view.link_count(node_index) {
            let target = view.link_target(node_index, pos);
            if mem.get(target) && view.link_passes_mask(node_index, pos, ea_mask) {
                view.or_link_checks_into(node_index, pos, &mut seen);
                if ae_action_mask.passes(&seen) {
                    found = true;
                    break 'outer;
                }
            }
        }
    }
    for &node in component {
        mem.clear(node);
    }
    found
}
