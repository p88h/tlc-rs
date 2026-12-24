use std::collections::{HashMap, VecDeque};

use super::be_graph::BEGraph;
use super::bt_graph::{CheckBits, CheckMask};
use super::compact_bits::BitMatrix;
use super::compact_graph::CompactBehaviorGraph;
use super::compact_view::ProductView;
use super::compact_view::{CompactBTGraph, LINK_LEN_MASK, LINK_LEN_SHIFT, LINK_START_MASK};
use super::tb_graph::TBGraph;
use super::LiveExpr;

pub(crate) struct ExtBEProductView<'a> {
    behavior: &'a BEGraph,
    node_state: Vec<u32>,
    node_tableau: Vec<u16>,
    link_spans: Vec<u64>,
    link_targets: Vec<u32>,
    link_checks: Vec<CheckBits>,
    init: Vec<u32>,
}

impl ProductView for ExtBEProductView<'_> {
    #[inline]
    fn node_count(&self) -> usize {
        self.node_state.len()
    }

    #[inline]
    fn init_nodes(&self) -> &[u32] {
        &self.init
    }

    #[inline]
    fn node_state(&self, node: usize) -> usize {
        self.node_state[node] as usize
    }

    #[inline]
    fn node_tableau(&self, node: usize) -> usize {
        self.node_tableau[node] as usize
    }

    #[inline]
    fn is_ready(&self, node: usize, partial: bool) -> bool {
        !partial || self.behavior.node(self.node_state[node] as usize).is_done()
    }

    #[inline]
    fn state_fp(&self, state: usize) -> u64 {
        self.behavior.node(state).fp
    }

    #[inline]
    fn state_count(&self) -> usize {
        self.behavior.nodes().len()
    }

    #[inline]
    fn state_has_check(&self, node: usize, check: usize) -> bool {
        self.behavior
            .node(self.node_state[node] as usize)
            .checks_bits()
            .at(check)
    }

    #[inline]
    fn state_matches_mask(&self, node: usize, mask: &CheckMask) -> bool {
        mask.passes(
            self.behavior
                .node(self.node_state[node] as usize)
                .checks_bits(),
        )
    }

    #[inline]
    fn or_state_checks_into(&self, node: usize, dst: &mut CheckBits) {
        dst.or_assign(
            self.behavior
                .node(self.node_state[node] as usize)
                .checks_bits(),
        );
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
        mask.passes(&self.link_checks[start + pos])
    }

    #[inline]
    fn link_has_check(&self, node: usize, pos: usize, check: usize) -> bool {
        let start = (self.link_spans[node] & LINK_START_MASK) as usize;
        self.link_checks[start + pos].at(check)
    }

    #[inline]
    fn or_link_checks_into(&self, node: usize, pos: usize, dst: &mut CheckBits) {
        let start = (self.link_spans[node] & LINK_START_MASK) as usize;
        dst.or_assign(&self.link_checks[start + pos]);
    }
}

pub(crate) fn build_ext_be_product<'a>(
    behavior: &'a BEGraph,
    tableau: &TBGraph,
    state_bin: &[LiveExpr],
) -> ExtBEProductView<'a> {
    assert!(tableau.len() <= u16::MAX as usize, "tableau node overflow");
    let masks = TabMask::compile(tableau, state_bin);
    let mut node_state: Vec<u32> = Vec::new();
    let mut node_tableau: Vec<u16> = Vec::new();
    let mut link_spans: Vec<u64> = Vec::new();
    let mut link_targets: Vec<u32> = Vec::new();
    let mut link_checks: Vec<CheckBits> = Vec::new();
    let mut init: Vec<u32> = Vec::new();
    let mut index: HashMap<(u32, u16), u32> = HashMap::new();
    let mut queue: VecDeque<u32> = VecDeque::new();

    for init_pos in 0..behavior.init_size() {
        let state = behavior.init_node(init_pos);
        let state_bits = behavior.node(state).checks_bits();
        for (tab, mask) in masks.iter().enumerate().take(tableau.get_init_cnt()) {
            if !mask.matches_bits(state_bits) {
                continue;
            }
            let key = (state as u32, tab as u16);
            let node = record_tab_node(
                key,
                &mut node_state,
                &mut node_tableau,
                &mut link_spans,
                &mut index,
                &mut queue,
            );
            if !init.contains(&node) {
                init.push(node);
            }
        }
    }

    let mut seen_edges: Vec<(u32, CheckBits)> = Vec::new();
    while let Some(node_u32) = queue.pop_front() {
        let node = node_u32 as usize;
        let state = node_state[node] as usize;
        let tab = node_tableau[node] as usize;
        let tab_node = tableau.get_node(tab);
        let next_count = tab_node.next_size();
        let start = link_targets.len();
        seen_edges.clear();
        for succ in behavior.node(state).successors() {
            let next_state = behavior.target_of(succ);
            let bits = succ.checks_bits();
            for next_pos in 0..next_count {
                let next_tab = tab_node.next_at(next_pos);
                if !succ.consistent(next_tab) {
                    continue;
                }
                let key = (next_state as u32, next_tab as u16);
                let target = record_tab_node(
                    key,
                    &mut node_state,
                    &mut node_tableau,
                    &mut link_spans,
                    &mut index,
                    &mut queue,
                );
                if seen_edges.iter().any(|(t, b)| *t == target && b == bits) {
                    continue;
                }
                seen_edges.push((target, bits.clone()));
                link_targets.push(target);
                link_checks.push(bits.clone());
            }
        }
        link_spans[node] = pack_span(start, link_targets.len() - start);
    }

    ExtBEProductView {
        behavior,
        node_state,
        node_tableau,
        link_spans,
        link_targets,
        link_checks,
        init,
    }
}

fn record_tab_node(
    key: (u32, u16),
    node_state: &mut Vec<u32>,
    node_tableau: &mut Vec<u16>,
    link_spans: &mut Vec<u64>,
    index: &mut HashMap<(u32, u16), u32>,
    queue: &mut VecDeque<u32>,
) -> u32 {
    if let Some(&existing) = index.get(&key) {
        return existing;
    }
    let id = u32::try_from(node_state.len()).expect("ext tableau node overflow");
    node_state.push(key.0);
    node_tableau.push(key.1);
    link_spans.push(0);
    index.insert(key, id);
    queue.push_back(id);
    id
}

pub(crate) struct BEGraphView<'a> {
    behavior: &'a BEGraph,
    init: Vec<u32>,
}

impl<'a> BEGraphView<'a> {
    pub(crate) fn new(behavior: &'a BEGraph) -> Self {
        let init = (0..behavior.init_size())
            .map(|idx| u32::try_from(behavior.init_node(idx)).expect("be init node overflow"))
            .collect();
        Self { behavior, init }
    }
}

impl ProductView for BEGraphView<'_> {
    #[inline]
    fn node_count(&self) -> usize {
        self.behavior.nodes().len()
    }

    #[inline]
    fn init_nodes(&self) -> &[u32] {
        &self.init
    }

    #[inline]
    fn node_state(&self, node: usize) -> usize {
        node
    }

    #[inline]
    fn node_tableau(&self, _node: usize) -> usize {
        0
    }

    #[inline]
    fn is_ready(&self, node: usize, partial: bool) -> bool {
        !partial || self.behavior.node(node).is_done()
    }

    #[inline]
    fn state_fp(&self, state: usize) -> u64 {
        self.behavior.node(state).fp
    }

    #[inline]
    fn state_count(&self) -> usize {
        self.behavior.nodes().len()
    }

    #[inline]
    fn state_has_check(&self, node: usize, check: usize) -> bool {
        self.behavior.node(node).checks_bits().at(check)
    }

    #[inline]
    fn state_matches_mask(&self, node: usize, mask: &CheckMask) -> bool {
        mask.passes(self.behavior.node(node).checks_bits())
    }

    #[inline]
    fn or_state_checks_into(&self, node: usize, dst: &mut CheckBits) {
        dst.or_assign(self.behavior.node(node).checks_bits());
    }

    #[inline]
    fn link_count(&self, node: usize) -> usize {
        self.behavior.node(node).successors().len()
    }

    #[inline]
    fn link_target(&self, node: usize, pos: usize) -> usize {
        let succ = &self.behavior.node(node).successors()[pos];
        self.behavior.target_of(succ)
    }

    #[inline]
    fn link_passes_mask(&self, node: usize, pos: usize, mask: &CheckMask) -> bool {
        mask.passes(self.behavior.node(node).successors()[pos].checks_bits())
    }

    #[inline]
    fn link_has_check(&self, node: usize, pos: usize, check: usize) -> bool {
        self.behavior.node(node).successors()[pos]
            .checks_bits()
            .at(check)
    }

    #[inline]
    fn or_link_checks_into(&self, node: usize, pos: usize, dst: &mut CheckBits) {
        dst.or_assign(self.behavior.node(node).successors()[pos].checks_bits());
    }
}

struct TabMask {
    positive: CheckMask,
    negative: CheckMask,
}

impl TabMask {
    fn compile(tableau: &TBGraph, state_bin: &[LiveExpr]) -> Vec<Self> {
        (0..tableau.len())
            .map(|idx| {
                let mut pos = Vec::new();
                let mut neg = Vec::new();
                for pred in tableau.get_node(idx).state_preds() {
                    match pred {
                        LiveExpr::State(..) | LiveExpr::StateEnabled(..) => {
                            pos.push(bin_index(state_bin, pred));
                        }
                        LiveExpr::Neg(body) => {
                            neg.push(bin_index(state_bin, body));
                        }
                        _ => unreachable!(),
                    }
                }
                Self {
                    positive: CheckMask::from_indices(&pos),
                    negative: CheckMask::from_indices(&neg),
                }
            })
            .collect()
    }

    #[inline]
    fn matches(&self, behavior: &CompactBehaviorGraph, branch: usize, state: usize) -> bool {
        behavior.state_matches_mask(branch, state, &self.positive)
            && behavior.state_matches_none_mask(branch, state, &self.negative)
    }

    #[inline]
    fn matches_bits(&self, bits: &CheckBits) -> bool {
        self.positive.passes(bits) && self.negative.passes_none(bits)
    }
}

fn bin_index(state_bin: &[LiveExpr], leaf: &LiveExpr) -> usize {
    state_bin
        .iter()
        .position(|candidate| candidate == leaf)
        .expect("predicate missing from state bin")
}

#[inline]
fn pack_span(start: usize, len: usize) -> u64 {
    assert!((start as u64) <= LINK_START_MASK, "ext link arena overflow");
    assert!((len as u64) <= LINK_LEN_MASK, "ext out-degree overflow");
    ((len as u64) << LINK_LEN_SHIFT) | (start as u64)
}

pub(crate) fn build_ext_compact_product(
    behavior: &CompactBehaviorGraph,
    branch: usize,
    tableau: &TBGraph,
    state_bin: &[LiveExpr],
) -> CompactBTGraph {
    assert!(tableau.len() <= u16::MAX as usize, "tableau node overflow");
    let masks = TabMask::compile(tableau, state_bin);
    let action_checks = behavior.action_checks(branch);
    let mut node_state: Vec<u32> = Vec::new();
    let mut node_tableau: Vec<u16> = Vec::new();
    let mut link_spans: Vec<u64> = Vec::new();
    let mut link_targets: Vec<u32> = Vec::new();
    let mut link_checks = BitMatrix::new(action_checks.width());
    let mut init: Vec<u32> = Vec::new();
    let mut index: HashMap<(u32, u16), u32> = HashMap::new();
    let mut queue: VecDeque<u32> = VecDeque::new();

    for &initial in behavior.init_nodes() {
        let state = initial as usize;
        for (tab, mask) in masks.iter().enumerate().take(tableau.get_init_cnt()) {
            if !mask.matches(behavior, branch, state) {
                continue;
            }
            let key = (initial, tab as u16);
            let node = match index.get(&key) {
                Some(&existing) => existing,
                None => {
                    let id = node_state.len() as u32;
                    node_state.push(key.0);
                    node_tableau.push(key.1);
                    link_spans.push(0);
                    index.insert(key, id);
                    queue.push_back(id);
                    id
                }
            };
            if !init.contains(&node) {
                init.push(node);
            }
        }
    }

    let mut seen_edges: Vec<(u32, CheckBits)> = Vec::new();
    while let Some(node_u32) = queue.pop_front() {
        let node = node_u32 as usize;
        let state = node_state[node] as usize;
        let tab = node_tableau[node] as usize;
        let tab_node = tableau.get_node(tab);
        let next_count = tab_node.next_size();
        let (edge_start, edge_len) = behavior.edge_range(state);
        let start = link_targets.len();
        seen_edges.clear();
        for pos in 0..edge_len {
            let edge_idx = edge_start + pos;
            let next_state = behavior.edge_target(edge_idx);
            let mut bits = CheckBits::empty();
            action_checks.or_into_bits(edge_idx, &mut bits);
            for next_pos in 0..next_count {
                let next_tab = tab_node.next_at(next_pos);
                if !behavior.tableau_consistent(branch, edge_idx, next_state, next_tab) {
                    continue;
                }
                let key = (next_state as u32, next_tab as u16);
                let target = match index.get(&key) {
                    Some(&existing) => existing,
                    None => {
                        let id = node_state.len() as u32;
                        node_state.push(key.0);
                        node_tableau.push(key.1);
                        link_spans.push(0);
                        index.insert(key, id);
                        queue.push_back(id);
                        id
                    }
                };
                if seen_edges.iter().any(|(t, b)| *t == target && *b == bits) {
                    continue;
                }
                seen_edges.push((target, bits.clone()));
                link_targets.push(target);
                link_checks.push_row_from(action_checks, edge_idx);
            }
        }
        link_spans[node] = pack_span(start, link_targets.len() - start);
    }

    CompactBTGraph {
        node_state,
        node_tableau,
        link_spans,
        link_targets,
        link_checks,
        init,
        late: None,
    }
}
