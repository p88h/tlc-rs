use std::collections::VecDeque;

use super::bt_graph::CheckMask;
use super::compact_bits::BitVec;
use super::compact_view::ProductView;
use super::pem::PossibleErrorModel;
use super::tb_graph::TBGraph;
use super::LiveExpr;

#[allow(clippy::too_many_arguments)]
pub(super) fn behavior_path_view<V: ProductView>(
    view: &V,
    component: &[usize],
    start: usize,
    prefix: &[u64],
    pem: &PossibleErrorModel,
    promises: &[LiveExpr],
    tableau: Option<&TBGraph>,
) -> (Vec<u64>, bool, usize) {
    let mut path: Vec<u64> = Vec::with_capacity(prefix.len());
    for &value in prefix {
        if path.last() != Some(&value) {
            path.push(value);
        }
    }
    let cycle_position = path.len();
    let cycle_start = view.state_fp(view.node_state(start));
    match jar_cycle(view, component, start, pem, promises, tableau) {
        Some(cycle) => {
            for value in cycle.into_iter().skip(1) {
                if path.last() != Some(&value) {
                    path.push(value);
                }
            }
        }
        None => {
            let cycle = cycle_covering(view, component, start, pem, promises, tableau);
            for &node in cycle.iter().skip(1).take(cycle.len().saturating_sub(2)) {
                let value = view.state_fp(view.node_state(node));
                if path.last() != Some(&value) {
                    path.push(value);
                }
            }
        }
    }
    let stuttering = path.last() == Some(&cycle_start);
    (path, stuttering, cycle_position)
}

pub(super) fn prefix_to<V: ProductView>(view: &V, start: usize) -> Vec<u64> {
    let fp = |node: usize| view.state_fp(view.node_state(node));
    if view.init_nodes().contains(&(start as u32)) {
        return vec![fp(start)];
    }
    let count = view.node_count();
    let mut parent = vec![u32::MAX; count];
    let mut seen = BitVec::new_zeroed(count);
    let mut queue: VecDeque<u32> = VecDeque::new();
    for &initial in view.init_nodes() {
        let init_usize = initial as usize;
        if seen.get(init_usize) || view.link_count(init_usize) == 0 {
            continue;
        }
        seen.set(init_usize);
        queue.push_back(initial);
    }
    while let Some(node_u32) = queue.pop_front() {
        let node = node_u32 as usize;
        for pos in 0..view.link_count(node) {
            let target = view.link_target(node, pos);
            if target == start {
                let mut path = vec![target];
                let mut current = node;
                loop {
                    path.push(current);
                    if parent[current] == u32::MAX {
                        break;
                    }
                    current = parent[current] as usize;
                }
                path.reverse();
                return path.iter().map(|&n| fp(n)).collect();
            }
            if !seen.get(target) {
                seen.set(target);
                parent[target] = node_u32;
                queue.push_back(target as u32);
            }
        }
    }
    vec![fp(start)]
}

fn jar_cycle<V: ProductView>(
    view: &V,
    component: &[usize],
    start: usize,
    pem: &PossibleErrorModel,
    promises: &[LiveExpr],
    tableau: Option<&TBGraph>,
) -> Option<Vec<u64>> {
    if !promises.is_empty() && tableau.is_none() {
        return None;
    }
    let count = view.node_count();
    let mut member = BitVec::new_zeroed(count);
    for &node in component {
        member.set(node);
    }
    let ea_mask = CheckMask::from_indices(&pem.ea_action);
    let mut ae_state = vec![false; pem.ae_state.len()];
    let mut ae_action = vec![false; pem.ae_action.len()];
    let mut promise_done = vec![false; promises.len()];
    let mut remaining = ae_state.len() + ae_action.len() + promise_done.len();

    let mut seen = BitVec::new_zeroed(count);
    let mut stack: Vec<usize> = Vec::new();
    let mut current = start;
    seen.set(start);

    while remaining > 0 {
        let before_state = remaining;
        for (index, &check) in pem.ae_state.iter().enumerate() {
            if !ae_state[index] && view.state_has_check(current, check) {
                ae_state[index] = true;
                remaining -= 1;
            }
        }
        if let Some(tableau) = tableau {
            for (index, promise) in promises.iter().enumerate() {
                if !promise_done[index]
                    && tableau
                        .get_node(view.node_tableau(current))
                        .get_par()
                        .is_fulfilling(promise)
                {
                    promise_done[index] = true;
                    remaining -= 1;
                }
            }
        }
        if remaining == 0 {
            break;
        }

        let before_edges = remaining;
        let mut chosen: Option<usize> = None;
        let mut last_eligible: Option<usize> = None;
        let mut unvisited: Option<usize> = None;
        for pos in 0..view.link_count(current) {
            let target = view.link_target(current, pos);
            if !member.get(target) || !view.link_passes_mask(current, pos, &ea_mask) {
                continue;
            }
            last_eligible = Some(target);
            for (index, &check) in pem.ae_action.iter().enumerate() {
                if !ae_action[index] && view.link_has_check(current, pos, check) {
                    ae_action[index] = true;
                    remaining -= 1;
                }
            }
            if remaining < before_edges {
                chosen = Some(target);
                break;
            }
            if !seen.get(target) {
                unvisited = Some(target);
            }
        }
        if let Some(target) = chosen {
            stack.push(current);
            current = target;
            seen.clear_all();
            continue;
        }
        if remaining < before_state {
            let target = last_eligible?;
            stack.push(current);
            current = target;
            seen.clear_all();
            continue;
        }
        if let Some(target) = unvisited {
            stack.push(current);
            current = target;
            seen.set(current);
            continue;
        }
        loop {
            let previous = stack.pop()?;
            let next = (0..view.link_count(previous)).find_map(|pos| {
                let target = view.link_target(previous, pos);
                (member.get(target)
                    && view.link_passes_mask(previous, pos, &ea_mask)
                    && !seen.get(target))
                .then_some(target)
            });
            if let Some(target) = next {
                stack.push(previous);
                current = target;
                seen.set(current);
                break;
            }
        }
    }

    let mut cycle: Vec<u64> = stack
        .iter()
        .map(|&node| view.state_fp(view.node_state(node)))
        .collect();
    if current != start {
        let closure = state_path(view, current, start, &member, &ea_mask)?;
        cycle.extend(closure);
    }
    Some(cycle)
}

fn state_path<V: ProductView>(
    view: &V,
    from: usize,
    to: usize,
    member: &BitVec,
    ea_mask: &CheckMask,
) -> Option<Vec<u64>> {
    let states = view.state_count();
    let from_state = view.node_state(from);
    let mut buckets: Vec<Vec<usize>> = vec![Vec::new(); states];
    for index in 0..view.node_count() {
        if member.get(index) {
            buckets[view.node_state(index)].push(index);
        }
    }
    let mut seen = BitVec::new_zeroed(states);
    let mut parent = vec![u32::MAX; states];
    let mut queue = VecDeque::new();
    seen.set(from_state);
    queue.push_back(from_state as u32);
    while let Some(state_u32) = queue.pop_front() {
        let state = state_u32 as usize;
        for &node in &buckets[state] {
            let node_tab = view.node_tableau(node);
            for pos in 0..view.link_count(node) {
                let target = view.link_target(node, pos);
                let target_state = view.node_state(target);
                if state == target_state && node_tab == view.node_tableau(target) {
                    continue;
                }
                if !view.link_passes_mask(node, pos, ea_mask) || !member.get(target) {
                    continue;
                }
                if target == to {
                    let mut path = vec![state];
                    let mut cursor = state;
                    while cursor != from_state {
                        let p = parent[cursor];
                        if p == u32::MAX {
                            return None;
                        }
                        cursor = p as usize;
                        path.push(cursor);
                    }
                    path.reverse();
                    return Some(path.iter().map(|&s| view.state_fp(s)).collect());
                }
                if !seen.get(target_state) {
                    seen.set(target_state);
                    parent[target_state] = state_u32;
                    queue.push_back(target_state as u32);
                }
            }
        }
    }
    None
}

fn cycle_covering<V: ProductView>(
    view: &V,
    component: &[usize],
    start: usize,
    pem: &PossibleErrorModel,
    promises: &[LiveExpr],
    tableau: Option<&TBGraph>,
) -> Vec<usize> {
    let count = view.node_count();
    let mut member = BitVec::new_zeroed(count);
    for &node in component {
        member.set(node);
    }
    let ea_mask = CheckMask::from_indices(&pem.ea_action);
    let mut required_nodes: Vec<usize> = Vec::new();
    for &check in &pem.ae_state {
        if let Some(&node) = component
            .iter()
            .find(|&&node| view.state_has_check(node, check))
        {
            required_nodes.push(node);
        }
    }
    if let Some(tableau) = tableau {
        for promise in promises {
            if let Some(&node) = component.iter().find(|&&node| {
                tableau
                    .get_node(view.node_tableau(node))
                    .get_par()
                    .is_fulfilling(promise)
            }) {
                required_nodes.push(node);
            }
        }
    }
    let mut required_edges: Vec<(usize, usize)> = Vec::new();
    for &check in &pem.ae_action {
        if let Some((source, target)) = component.iter().find_map(|&node| {
            (0..view.link_count(node)).find_map(|pos| {
                let target = view.link_target(node, pos);
                (member.get(target)
                    && view.link_passes_mask(node, pos, &ea_mask)
                    && view.link_has_check(node, pos, check))
                .then_some((node, target))
            })
        }) {
            required_edges.push((source, target));
        }
    }
    let mut path = vec![start];
    let mut current = start;
    for target in required_nodes {
        let hop = path_within(view, &member, current, target, &ea_mask);
        extend_path(&mut path, &mut current, hop);
    }
    for (source, target) in required_edges {
        let hop = path_within(view, &member, current, source, &ea_mask);
        extend_path(&mut path, &mut current, hop);
        path.push(target);
        current = target;
    }
    let hop = path_within(view, &member, current, start, &ea_mask);
    extend_path(&mut path, &mut current, hop);
    if path.len() == 1 {
        return cycle_through(view, component, start);
    }
    path
}

fn cycle_through<V: ProductView>(view: &V, component: &[usize], start: usize) -> Vec<usize> {
    let count = view.node_count();
    let mut member = BitVec::new_zeroed(count);
    for &node in component {
        member.set(node);
    }
    let mut parent = vec![u32::MAX; count];
    let mut queue = VecDeque::new();
    for pos in 0..view.link_count(start) {
        let target = view.link_target(start, pos);
        if target == start {
            return vec![start, start];
        }
        if member.get(target) && parent[target] == u32::MAX {
            parent[target] = start as u32;
            queue.push_back(target as u32);
        }
    }
    while let Some(node_u32) = queue.pop_front() {
        let node = node_u32 as usize;
        for pos in 0..view.link_count(node) {
            let target = view.link_target(node, pos);
            if !member.get(target) {
                continue;
            }
            if target == start {
                let mut path = vec![node];
                let mut current = node;
                while current != start {
                    current = parent[current] as usize;
                    path.push(current);
                }
                path.reverse();
                path.push(start);
                return path;
            }
            if parent[target] == u32::MAX {
                parent[target] = node_u32;
                queue.push_back(target as u32);
            }
        }
    }
    vec![start, start]
}

fn path_within<V: ProductView>(
    view: &V,
    member: &BitVec,
    from: usize,
    to: usize,
    ea_mask: &CheckMask,
) -> Option<Vec<usize>> {
    if from == to {
        return Some(Vec::new());
    }
    let mut parent = vec![u32::MAX; view.node_count()];
    let mut queue = VecDeque::new();
    parent[from] = from as u32;
    queue.push_back(from as u32);
    while let Some(node_u32) = queue.pop_front() {
        let node = node_u32 as usize;
        for pos in 0..view.link_count(node) {
            let target = view.link_target(node, pos);
            if !member.get(target)
                || !view.link_passes_mask(node, pos, ea_mask)
                || parent[target] != u32::MAX
            {
                continue;
            }
            parent[target] = node_u32;
            if target == to {
                let mut path = vec![to];
                let mut current = to;
                while current != from {
                    current = parent[current] as usize;
                    path.push(current);
                }
                path.reverse();
                return Some(path);
            }
            queue.push_back(target as u32);
        }
    }
    None
}

fn extend_path(path: &mut Vec<usize>, current: &mut usize, next: Option<Vec<usize>>) {
    if let Some(next) = next {
        if let Some(&last) = next.last() {
            path.extend(next.iter().skip(1).copied());
            *current = last;
        }
    }
}
