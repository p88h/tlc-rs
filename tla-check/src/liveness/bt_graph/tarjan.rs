use std::collections::VecDeque;

use crate::liveness::be_graph::BEGraph;
use crate::liveness::pem::PossibleErrorModel;
use crate::liveness::tb_graph::TBGraph;
use crate::liveness::LiveExpr;

use super::bits::{CheckBits, CheckMask};
use super::{BTGraph, BtLink, BtNode};

impl BTGraph {
    pub fn first_counterexample(
        &self,
        pem: &PossibleErrorModel,
        behavior: &BEGraph,
        tableau: Option<&TBGraph>,
        promises: &[LiveExpr],
        partial: bool,
    ) -> Option<(Vec<usize>, usize)> {
        let count = self.nodes.len();
        assert!(count < u32::MAX as usize, "bt_graph node count overflow");
        let ea_mask = CheckMask::from_indices(&pem.ea_action);
        let ae_state_mask = CheckMask::from_indices(&pem.ae_state);
        let ae_action_mask = CheckMask::from_indices(&pem.ae_action);
        let has_ae_state = !pem.ae_state.is_empty();
        let has_ae_action = !pem.ae_action.is_empty();
        let ready = |node: usize| !partial || behavior.node(self.nodes[node].state).is_done();
        let mut index: Vec<u32> = vec![u32::MAX; count];
        let mut low: Vec<u32> = vec![0; count];
        let mut on_stack = vec![false; count];
        let mut component_stack: Vec<usize> = Vec::new();
        let mut component: Vec<usize> = Vec::new();
        let mut members: Vec<bool> = Vec::new();
        let mut frames: Vec<(usize, usize)> = Vec::new();
        let mut discovered = 0u32;
        let mut roots: VecDeque<usize> = VecDeque::new();
        for &initial in &self.init {
            if ready(initial) {
                roots.push_back(initial);
            }
        }
        while let Some(root) = roots.pop_front() {
            if index[root] != u32::MAX {
                continue;
            }
            index[root] = discovered;
            low[root] = discovered;
            discovered += 1;
            on_stack[root] = true;
            component_stack.push(root);
            enqueue_failing_roots(&self.nodes[root], &ea_mask, &ready, &index, &mut roots);
            frames.push((root, 0));
            while let Some(&(node, visited)) = frames.last() {
                let links = &self.nodes[node].links;
                if visited < links.len() {
                    frames.last_mut().expect("moldura do DFS").1 += 1;
                    let link = &links[links.len() - 1 - visited];
                    let target = link.target;
                    if !ea_mask.passes(&link.checks) || !ready(target) {
                        continue;
                    }
                    let target_index = index[target];
                    if target_index == u32::MAX {
                        index[target] = discovered;
                        low[target] = discovered;
                        discovered += 1;
                        on_stack[target] = true;
                        component_stack.push(target);
                        enqueue_failing_roots(
                            &self.nodes[target],
                            &ea_mask,
                            &ready,
                            &index,
                            &mut roots,
                        );
                        frames.push((target, 0));
                    } else if on_stack[target] {
                        low[node] = low[node].min(target_index);
                    }
                    continue;
                }
                frames.pop();
                if low[node] == index[node] {
                    component.clear();
                    loop {
                        let member = component_stack.pop().expect("pilha do componente");
                        on_stack[member] = false;
                        component.push(member);
                        if member == node {
                            break;
                        }
                    }
                    if is_counterexample_with_masks(
                        tableau,
                        self,
                        &component,
                        &ea_mask,
                        &ae_state_mask,
                        &ae_action_mask,
                        has_ae_state,
                        has_ae_action,
                        promises,
                        &mut members,
                    ) {
                        return Some((component, node));
                    }
                }
                if let Some(&(parent, _)) = frames.last() {
                    low[parent] = low[parent].min(low[node]);
                }
            }
        }
        None
    }

    pub fn jar_cycle(
        &self,
        component: &[usize],
        start: usize,
        pem: &PossibleErrorModel,
        promises: &[LiveExpr],
        tableau: Option<&TBGraph>,
        behavior: &BEGraph,
    ) -> Option<Vec<u64>> {
        if !promises.is_empty() && tableau.is_none() {
            return None;
        }
        let mut member = vec![false; self.nodes.len()];
        for &node in component {
            member[node] = true;
        }
        let ea_mask = CheckMask::from_indices(&pem.ea_action);
        let passes = |link: &BtLink| ea_mask.passes(&link.checks);
        let fingerprint = |node: usize| behavior.node(self.nodes[node].state).fp;

        let mut ae_state = vec![false; pem.ae_state.len()];
        let mut ae_action = vec![false; pem.ae_action.len()];
        let mut promise_done = vec![false; promises.len()];
        let mut remaining = ae_state.len() + ae_action.len() + promise_done.len();

        let mut seen = vec![false; self.nodes.len()];
        let mut stack: Vec<usize> = Vec::new();
        let mut current = start;
        seen[start] = true;

        while remaining > 0 {
            let before_state = remaining;
            for (index, &check) in pem.ae_state.iter().enumerate() {
                if !ae_state[index] && self.nodes[current].checks.at(check) {
                    ae_state[index] = true;
                    remaining -= 1;
                }
            }
            if let Some(tableau) = tableau {
                for (index, promise) in promises.iter().enumerate() {
                    if !promise_done[index]
                        && tableau
                            .get_node(self.nodes[current].tableau)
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
            for link in &self.nodes[current].links {
                if !member[link.target] || !passes(link) {
                    continue;
                }
                last_eligible = Some(link.target);
                for (index, &check) in pem.ae_action.iter().enumerate() {
                    if !ae_action[index] && link.checks.at(check) {
                        ae_action[index] = true;
                        remaining -= 1;
                    }
                }
                if remaining < before_edges {
                    chosen = Some(link.target);
                    break;
                }
                if !seen[link.target] {
                    unvisited = Some(link.target);
                }
            }
            if let Some(target) = chosen {
                stack.push(current);
                current = target;
                seen.fill(false);
                continue;
            }
            if remaining < before_state {
                let target = last_eligible?;
                stack.push(current);
                current = target;
                seen.fill(false);
                continue;
            }
            if let Some(target) = unvisited {
                stack.push(current);
                current = target;
                seen[current] = true;
                continue;
            }
            loop {
                let previous = stack.pop()?;
                let next = self.nodes[previous]
                    .links
                    .iter()
                    .find(|link| member[link.target] && passes(link) && !seen[link.target])
                    .map(|link| link.target);
                if let Some(target) = next {
                    stack.push(previous);
                    current = target;
                    seen[current] = true;
                    break;
                }
            }
        }

        let mut cycle: Vec<u64> = stack.iter().map(|&node| fingerprint(node)).collect();
        if current != start {
            let closure = self.state_path(current, start, &member, &passes, behavior)?;
            cycle.extend(closure);
        }
        Some(cycle)
    }

    fn state_path(
        &self,
        from: usize,
        to: usize,
        member: &[bool],
        passes: &dyn Fn(&BtLink) -> bool,
        behavior: &BEGraph,
    ) -> Option<Vec<u64>> {
        let states = behavior.nodes().len();
        let from_state = self.nodes[from].state;
        let mut buckets: Vec<Vec<usize>> = vec![Vec::new(); states];
        for (index, node) in self.nodes.iter().enumerate() {
            if member[index] {
                buckets[node.state].push(index);
            }
        }
        let mut seen = vec![false; states];
        let mut parent = vec![usize::MAX; states];
        let mut queue = VecDeque::new();
        seen[from_state] = true;
        queue.push_back(from_state);
        while let Some(state) = queue.pop_front() {
            for &node in &buckets[state] {
                for link in &self.nodes[node].links {
                    let target_state = self.nodes[link.target].state;
                    if state == target_state
                        && self.nodes[node].tableau == self.nodes[link.target].tableau
                    {
                        continue;
                    }
                    if !passes(link) || !member[link.target] {
                        continue;
                    }
                    if link.target == to {
                        let mut path = vec![state];
                        let mut cursor = state;
                        while cursor != from_state {
                            cursor = parent[cursor];
                            if cursor == usize::MAX {
                                return None;
                            }
                            path.push(cursor);
                        }
                        path.reverse();
                        return Some(path.iter().map(|&state| behavior.node(state).fp).collect());
                    }
                    if !seen[target_state] {
                        seen[target_state] = true;
                        parent[target_state] = state;
                        queue.push_back(target_state);
                    }
                }
            }
        }
        None
    }
}

pub fn is_counterexample(
    _behavior: &BEGraph,
    tableau: Option<&TBGraph>,
    product: &BTGraph,
    component: &[usize],
    pem: &PossibleErrorModel,
    promises: &[LiveExpr],
) -> bool {
    let ea_mask = CheckMask::from_indices(&pem.ea_action);
    let ae_state_mask = CheckMask::from_indices(&pem.ae_state);
    let ae_action_mask = CheckMask::from_indices(&pem.ae_action);
    let mut members = Vec::new();
    is_counterexample_with_masks(
        tableau,
        product,
        component,
        &ea_mask,
        &ae_state_mask,
        &ae_action_mask,
        !pem.ae_state.is_empty(),
        !pem.ae_action.is_empty(),
        promises,
        &mut members,
    )
}

#[allow(clippy::too_many_arguments)]
fn is_counterexample_with_masks(
    tableau: Option<&TBGraph>,
    product: &BTGraph,
    component: &[usize],
    ea_mask: &CheckMask,
    ae_state_mask: &CheckMask,
    ae_action_mask: &CheckMask,
    has_ae_state: bool,
    has_ae_action: bool,
    promises: &[LiveExpr],
    members: &mut Vec<bool>,
) -> bool {
    if component.is_empty() {
        return false;
    }
    if component.len() == 1 {
        let node = component[0];
        let stutters = product
            .node(node)
            .links
            .iter()
            .any(|link| link.target == node && ea_mask.passes(&link.checks));
        if !stutters {
            return false;
        }
    }

    if has_ae_state {
        if component.len() == 1 {
            if !ae_state_mask.passes(&product.node(component[0]).checks) {
                return false;
            }
        } else {
            let mut seen = CheckBits::empty();
            let mut satisfied = false;
            for &node_index in component {
                seen.or_assign(&product.node(node_index).checks);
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
        let tableau = tableau.expect("promessa só existe em ordem de solução com tableau");
        component.iter().any(|&node_index| {
            let tableau_index = product.node(node_index).tableau;
            tableau
                .get_node(tableau_index)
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
        for link in &product.node(node).links {
            if link.target == node && ea_mask.passes(&link.checks) {
                seen.or_assign(&link.checks);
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
            for link in &product.node(node_index).links {
                if component.contains(&link.target) && ea_mask.passes(&link.checks) {
                    seen.or_assign(&link.checks);
                    if ae_action_mask.passes(&seen) {
                        return true;
                    }
                }
            }
        }
        return false;
    }

    if members.len() < product.nodes().len() {
        members.resize(product.nodes().len(), false);
    }
    for &node in component {
        members[node] = true;
    }
    let mut seen = CheckBits::empty();
    let mut found = false;
    'outer: for &node_index in component {
        for link in &product.node(node_index).links {
            if members[link.target] && ea_mask.passes(&link.checks) {
                seen.or_assign(&link.checks);
                if ae_action_mask.passes(&seen) {
                    found = true;
                    break 'outer;
                }
            }
        }
    }
    for &node in component {
        members[node] = false;
    }
    found
}

fn enqueue_failing_roots(
    node: &BtNode,
    ea_mask: &CheckMask,
    ready: &dyn Fn(usize) -> bool,
    index: &[u32],
    roots: &mut VecDeque<usize>,
) {
    for link in &node.links {
        if !ea_mask.passes(&link.checks) && index[link.target] == u32::MAX && ready(link.target) {
            roots.push_back(link.target);
        }
    }
}
