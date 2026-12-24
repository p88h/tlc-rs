use std::collections::{HashMap, VecDeque};

use super::bt_graph::{CheckBits, CheckMask};
use super::compact_bits::BitVec;
use super::compact_graph::CompactBehaviorGraph;
use super::compact_view::ProductView;
use super::tb_graph::TBGraph;
use super::LiveExpr;

struct TableauMasks {
    positive: CheckMask,
    negative: CheckMask,
}

impl TableauMasks {
    fn compile(tableau: &TBGraph, state_bin: &[LiveExpr]) -> Vec<Self> {
        let mut out = Vec::with_capacity(tableau.len());
        for index in 0..tableau.len() {
            let mut pos = Vec::new();
            let mut neg = Vec::new();
            for predicate in tableau.get_node(index).state_preds() {
                match predicate {
                    LiveExpr::State(..) | LiveExpr::StateEnabled(..) => {
                        pos.push(bin_index(state_bin, predicate));
                    }
                    LiveExpr::Neg(body) => {
                        neg.push(bin_index(state_bin, body));
                    }
                    _ => unreachable!(),
                }
            }
            out.push(Self {
                positive: CheckMask::from_indices(&pos),
                negative: CheckMask::from_indices(&neg),
            });
        }
        out
    }

    fn matches(&self, behavior: &CompactBehaviorGraph, branch: usize, state: usize) -> bool {
        behavior.state_matches_mask(branch, state, &self.positive)
            && behavior.state_matches_none_mask(branch, state, &self.negative)
    }
}

fn bin_index(state_bin: &[LiveExpr], leaf: &LiveExpr) -> usize {
    state_bin
        .iter()
        .position(|candidate| candidate == leaf)
        .expect("predicate missing from solution state bin")
}

pub(crate) struct ExactTableauProduct<'a> {
    behavior: &'a CompactBehaviorGraph,
    branch: usize,
    node_state: Vec<u32>,
    node_tableau: Vec<u32>,
    link_offsets: Vec<usize>,
    link_targets: Vec<u32>,
    link_edges: Vec<u32>,
    init: Vec<u32>,
}

impl<'a> ExactTableauProduct<'a> {
    pub(crate) fn build(
        behavior: &'a CompactBehaviorGraph,
        branch: usize,
        tableau: &TBGraph,
        state_bin: &[LiveExpr],
    ) -> Self {
        let mut node_state: Vec<u32> = Vec::new();
        let mut node_tableau: Vec<u32> = Vec::new();
        let mut link_offsets: Vec<usize> = vec![0];
        let mut link_targets: Vec<u32> = Vec::new();
        let mut link_edges: Vec<u32> = Vec::new();
        let mut init: Vec<u32> = Vec::new();
        let mut index: HashMap<(u32, u32), u32> = HashMap::new();
        let mut queue: VecDeque<u32> = VecDeque::new();

        if !tableau.is_empty() {
            let masks = TableauMasks::compile(tableau, state_bin);
            let mut seen_init = BitVec::new_zeroed(behavior.node_count());
            for &init_u32 in behavior.init_nodes() {
                let state = init_u32 as usize;
                if seen_init.get(state) {
                    continue;
                }
                seen_init.set(state);
                for (tab, mask) in masks.iter().enumerate().take(tableau.get_init_cnt()) {
                    if !mask.matches(behavior, branch, state) {
                        continue;
                    }
                    let id = node_state.len() as u32;
                    node_state.push(init_u32);
                    node_tableau.push(tab as u32);
                    index.insert((init_u32, tab as u32), id);
                    init.push(id);
                    queue.push_back(id);
                }
            }
        }

        while let Some(node_u32) = queue.pop_front() {
            let node = node_u32 as usize;
            let state = node_state[node] as usize;
            let tab = node_tableau[node] as usize;
            let tb_node = tableau.get_node(tab);
            let next_count = tb_node.next_size();
            let (edge_start, edge_len) = behavior.edge_range(state);
            for pos in 0..edge_len {
                let edge_idx = edge_start + pos;
                let next_state = behavior.edge_target(edge_idx);
                let next_state_u32 = next_state as u32;
                for next_pos in 0..next_count {
                    let next_tab = tb_node.next_at(next_pos);
                    if !behavior.tableau_consistent(branch, edge_idx, next_state, next_tab) {
                        continue;
                    }
                    let key = (next_state_u32, next_tab as u32);
                    let target = if let Some(&existing) = index.get(&key) {
                        existing
                    } else {
                        let id = node_state.len();
                        assert!(id < u32::MAX as usize, "machine closure product overflow");
                        let id_u32 = id as u32;
                        node_state.push(next_state_u32);
                        node_tableau.push(next_tab as u32);
                        index.insert(key, id_u32);
                        queue.push_back(id_u32);
                        id_u32
                    };
                    link_targets.push(target);
                    link_edges.push(edge_idx as u32);
                }
            }
            link_offsets.push(link_targets.len());
        }

        Self {
            behavior,
            branch,
            node_state,
            node_tableau,
            link_offsets,
            link_targets,
            link_edges,
            init,
        }
    }

    #[inline]
    pub(crate) fn link_edge(&self, node: usize, pos: usize) -> usize {
        self.link_edges[self.link_offsets[node] + pos] as usize
    }
}

impl ProductView for ExactTableauProduct<'_> {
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
        !partial || self.behavior.is_done(self.node_state[node] as usize)
    }

    #[inline]
    fn state_fp(&self, state: usize) -> u64 {
        self.behavior.node_fp(state)
    }

    #[inline]
    fn state_count(&self) -> usize {
        self.behavior.node_count()
    }

    #[inline]
    fn state_has_check(&self, node: usize, check: usize) -> bool {
        let state = self.node_state[node] as usize;
        self.behavior.state_checks(self.branch).bit(state, check)
    }

    #[inline]
    fn state_matches_mask(&self, node: usize, mask: &CheckMask) -> bool {
        let state = self.node_state[node] as usize;
        self.behavior.state_matches_mask(self.branch, state, mask)
    }

    #[inline]
    fn or_state_checks_into(&self, node: usize, dst: &mut CheckBits) {
        let state = self.node_state[node] as usize;
        self.behavior
            .state_checks(self.branch)
            .or_into_bits(state, dst);
    }

    #[inline]
    fn link_count(&self, node: usize) -> usize {
        self.link_offsets[node + 1] - self.link_offsets[node]
    }

    #[inline]
    fn link_target(&self, node: usize, pos: usize) -> usize {
        self.link_targets[self.link_offsets[node] + pos] as usize
    }

    #[inline]
    fn link_passes_mask(&self, node: usize, pos: usize, mask: &CheckMask) -> bool {
        let edge_idx = self.link_edges[self.link_offsets[node] + pos] as usize;
        self.behavior
            .action_matches_mask(self.branch, edge_idx, mask)
    }

    #[inline]
    fn link_has_check(&self, node: usize, pos: usize, check: usize) -> bool {
        let edge_idx = self.link_edges[self.link_offsets[node] + pos] as usize;
        self.behavior
            .action_checks(self.branch)
            .bit(edge_idx, check)
    }

    #[inline]
    fn or_link_checks_into(&self, node: usize, pos: usize, dst: &mut CheckBits) {
        let edge_idx = self.link_edges[self.link_offsets[node] + pos] as usize;
        self.behavior
            .action_checks(self.branch)
            .or_into_bits(edge_idx, dst);
    }
}
