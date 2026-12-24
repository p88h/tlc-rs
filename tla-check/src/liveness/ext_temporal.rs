use std::collections::{HashMap, VecDeque};

use super::bt_graph::{CheckBits, CheckMask};
use super::compact_bits::BitVec;
use super::compact_check::first_counterexample_where;
use super::compact_trace::{behavior_path_view, prefix_to};
use super::compact_view::{ProductView, LINK_LEN_MASK, LINK_LEN_SHIFT, LINK_START_MASK};
use super::live_check::Counterexample;
use super::pem::{PossibleErrorModel, MAX_EVEN_ACTIONS};
use super::solution::OrderOfSolution;

pub(crate) struct ExtProductView<'a, V: ProductView> {
    base: &'a V,
    base_nodes: Vec<u32>,
    seen_masks: Vec<u8>,
    link_spans: Vec<u64>,
    link_targets: Vec<u32>,
    link_base_pos: Vec<u32>,
    init: Vec<u32>,
    full_mask: u8,
}

impl<'a, V: ProductView> ExtProductView<'a, V> {
    pub(crate) fn build(base: &'a V, pem: &PossibleErrorModel, partial: bool) -> Self {
        let even_count = pem.even_action.len();
        assert!(
            even_count <= MAX_EVEN_ACTIONS,
            "even_action exceeds MAX_EVEN_ACTIONS"
        );
        let full_mask = if even_count == 0 {
            0
        } else {
            ((1u16 << even_count) - 1) as u8
        };
        let always_mask = CheckMask::from_indices(&pem.always_action);
        let has_always = !pem.always_action.is_empty();

        let mut base_nodes: Vec<u32> = Vec::new();
        let mut seen_masks: Vec<u8> = Vec::new();
        let mut link_spans: Vec<u64> = Vec::new();
        let mut link_targets: Vec<u32> = Vec::new();
        let mut link_base_pos: Vec<u32> = Vec::new();
        let mut init: Vec<u32> = Vec::new();
        let mut index: HashMap<(u32, u8), u32> = HashMap::new();
        let mut queue: VecDeque<u32> = VecDeque::new();

        for &initial in base.init_nodes() {
            if let Some(&existing) = index.get(&(initial, 0)) {
                if !init.contains(&existing) {
                    init.push(existing);
                }
                continue;
            }
            let lifted = record_node(
                initial,
                0,
                &mut base_nodes,
                &mut seen_masks,
                &mut link_spans,
                &mut index,
                &mut queue,
            );
            init.push(lifted);
        }

        while let Some(lifted_u32) = queue.pop_front() {
            let lifted = lifted_u32 as usize;
            let base_node = base_nodes[lifted] as usize;
            let seen = seen_masks[lifted];
            let start = link_targets.len();
            if !partial || base.is_ready(base_node, true) {
                let link_len = base.link_count(base_node);
                for pos in 0..link_len {
                    if has_always && !base.link_passes_mask(base_node, pos, &always_mask) {
                        continue;
                    }
                    let mut next_seen = seen;
                    for (bit, &check) in pem.even_action.iter().enumerate() {
                        if base.link_has_check(base_node, pos, check) {
                            next_seen |= 1u8 << bit;
                        }
                    }
                    let base_target = base.link_target(base_node, pos) as u32;
                    let target_lifted = match index.get(&(base_target, next_seen)) {
                        Some(&existing) => existing,
                        None => record_node(
                            base_target,
                            next_seen,
                            &mut base_nodes,
                            &mut seen_masks,
                            &mut link_spans,
                            &mut index,
                            &mut queue,
                        ),
                    };
                    link_targets.push(target_lifted);
                    link_base_pos.push(u32::try_from(pos).expect("base link pos overflow"));
                }
            }
            link_spans[lifted] = pack_link_span(start, link_targets.len() - start);
        }

        Self {
            base,
            base_nodes,
            seen_masks,
            link_spans,
            link_targets,
            link_base_pos,
            init,
            full_mask,
        }
    }

    pub(crate) fn accepts_component(&self, component: &[usize]) -> bool {
        !component.is_empty()
            && component
                .iter()
                .all(|&node| self.seen_masks[node] == self.full_mask)
    }

    pub(crate) fn has_eligible_self_loop(&self, node: usize, ea_mask: &CheckMask) -> bool {
        if self.seen_masks[node] != self.full_mask {
            return false;
        }
        (0..self.link_count(node)).any(|pos| {
            self.link_target(node, pos) == node && self.link_passes_mask(node, pos, ea_mask)
        })
    }
}

fn non_empty_cycle<V: ProductView>(
    view: &V,
    component: &[usize],
    start: usize,
    ea_mask: &CheckMask,
) -> Vec<usize> {
    let count = view.node_count();
    let mut member = BitVec::new_zeroed(count);
    for &node in component {
        member.set(node);
    }
    let mut parent = vec![u32::MAX; count];
    let mut queue = VecDeque::new();
    for pos in 0..view.link_count(start) {
        if !view.link_passes_mask(start, pos, ea_mask) {
            continue;
        }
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
            if !view.link_passes_mask(node, pos, ea_mask) {
                continue;
            }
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

fn record_node(
    base_node: u32,
    seen: u8,
    base_nodes: &mut Vec<u32>,
    seen_masks: &mut Vec<u8>,
    link_spans: &mut Vec<u64>,
    index: &mut HashMap<(u32, u8), u32>,
    queue: &mut VecDeque<u32>,
) -> u32 {
    let idx = base_nodes.len();
    assert!(idx < u32::MAX as usize, "ext product node overflow");
    let idx_u32 = idx as u32;
    base_nodes.push(base_node);
    seen_masks.push(seen);
    link_spans.push(0);
    index.insert((base_node, seen), idx_u32);
    queue.push_back(idx_u32);
    idx_u32
}

#[inline]
fn pack_link_span(start: usize, len: usize) -> u64 {
    assert!(
        (start as u64) <= LINK_START_MASK,
        "ext product link arena overflow"
    );
    assert!(
        (len as u64) <= LINK_LEN_MASK,
        "ext product node out-degree overflow"
    );
    ((len as u64) << LINK_LEN_SHIFT) | (start as u64)
}

impl<V: ProductView> ProductView for ExtProductView<'_, V> {
    #[inline]
    fn node_count(&self) -> usize {
        self.base_nodes.len()
    }

    #[inline]
    fn init_nodes(&self) -> &[u32] {
        &self.init
    }

    #[inline]
    fn node_state(&self, node: usize) -> usize {
        self.base.node_state(self.base_nodes[node] as usize)
    }

    #[inline]
    fn node_tableau(&self, node: usize) -> usize {
        self.base.node_tableau(self.base_nodes[node] as usize)
    }

    #[inline]
    fn is_ready(&self, node: usize, partial: bool) -> bool {
        self.base.is_ready(self.base_nodes[node] as usize, partial)
    }

    #[inline]
    fn state_fp(&self, state: usize) -> u64 {
        self.base.state_fp(state)
    }

    #[inline]
    fn state_count(&self) -> usize {
        self.base.state_count()
    }

    #[inline]
    fn state_has_check(&self, node: usize, check: usize) -> bool {
        self.base
            .state_has_check(self.base_nodes[node] as usize, check)
    }

    #[inline]
    fn state_matches_mask(&self, node: usize, mask: &CheckMask) -> bool {
        self.base
            .state_matches_mask(self.base_nodes[node] as usize, mask)
    }

    #[inline]
    fn or_state_checks_into(&self, node: usize, dst: &mut CheckBits) {
        self.base
            .or_state_checks_into(self.base_nodes[node] as usize, dst);
    }

    #[inline]
    fn link_count(&self, node: usize) -> usize {
        ((self.link_spans[node] >> LINK_LEN_SHIFT) & LINK_LEN_MASK) as usize
    }

    #[inline]
    fn link_target(&self, node: usize, pos: usize) -> usize {
        let start = (self.link_spans[node] & LINK_START_MASK) as usize;
        self.link_targets[start + pos] as usize
    }

    #[inline]
    fn link_passes_mask(&self, node: usize, pos: usize, mask: &CheckMask) -> bool {
        let start = (self.link_spans[node] & LINK_START_MASK) as usize;
        let base_node = self.base_nodes[node] as usize;
        let base_pos = self.link_base_pos[start + pos] as usize;
        self.base.link_passes_mask(base_node, base_pos, mask)
    }

    #[inline]
    fn link_has_check(&self, node: usize, pos: usize, check: usize) -> bool {
        let start = (self.link_spans[node] & LINK_START_MASK) as usize;
        let base_node = self.base_nodes[node] as usize;
        let base_pos = self.link_base_pos[start + pos] as usize;
        self.base.link_has_check(base_node, base_pos, check)
    }

    #[inline]
    fn or_link_checks_into(&self, node: usize, pos: usize, dst: &mut CheckBits) {
        let start = (self.link_spans[node] & LINK_START_MASK) as usize;
        let base_node = self.base_nodes[node] as usize;
        let base_pos = self.link_base_pos[start + pos] as usize;
        self.base.or_link_checks_into(base_node, base_pos, dst);
    }
}

pub(crate) fn check_ext_pem<V: ProductView>(
    index: usize,
    solution: &OrderOfSolution,
    base: &V,
    pem: &PossibleErrorModel,
    final_check: bool,
) -> Option<Counterexample> {
    let view = ExtProductView::build(base, pem, !final_check);
    let (component, start) = first_counterexample_where(
        &view,
        pem,
        solution.tableau(),
        solution.promises(),
        !final_check,
        |comp| view.accepts_component(comp),
    )?;
    let prefix = prefix_to(&view, start);
    let (mut path, mut stuttering, cycle_position) = behavior_path_view(
        &view,
        &component,
        start,
        &prefix,
        pem,
        solution.promises(),
        solution.tableau(),
    );
    let ea_mask = CheckMask::from_indices(&pem.ea_action);
    if stuttering && !view.has_eligible_self_loop(start, &ea_mask) {
        let cycle_start = view.state_fp(view.node_state(start));
        let cycle = non_empty_cycle(&view, &component, start, &ea_mask);
        for &node in cycle.iter().skip(1).take(cycle.len().saturating_sub(2)) {
            let value = view.state_fp(view.node_state(node));
            if path.last() != Some(&value) {
                path.push(value);
            }
        }
        stuttering = path.last() == Some(&cycle_start);
    }
    Some(Counterexample {
        solution: index,
        component: component.clone(),
        states: component.iter().map(|&n| view.node_state(n)).collect(),
        path,
        cycle_start: view.state_fp(view.node_state(start)),
        stuttering,
        cycle_position,
    })
}
