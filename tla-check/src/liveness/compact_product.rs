use super::bt_graph::CheckMask;
use super::compact_bits::{BitMatrix, BitVec};
use super::compact_graph::CompactBehaviorGraph;
use super::compact_view::{CompactBTGraph, LINK_LEN_MASK, LINK_LEN_SHIFT, LINK_START_MASK};
use super::tb_graph::TBGraph;
use super::LiveExpr;

const EMPTY_SLOT: u32 = u32::MAX;

#[inline]
fn hash_pair(state: u32, tab: u16) -> usize {
    let key = ((state as u64) << 16) | (tab as u64);
    let mixed = (key ^ (key >> 32)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    (mixed ^ (mixed >> 32)) as usize
}

#[derive(Default)]
struct ProductNodeTable {
    slots: Vec<u32>,
    len: usize,
}

impl ProductNodeTable {
    fn get(&self, state: u32, tab: u16, states: &[u32], tabs: &[u16]) -> Option<u32> {
        if self.slots.is_empty() {
            return None;
        }
        let mask = self.slots.len() - 1;
        let mut idx = hash_pair(state, tab) & mask;
        loop {
            let slot = self.slots[idx];
            if slot == EMPTY_SLOT {
                return None;
            }
            if states[slot as usize] == state && tabs[slot as usize] == tab {
                return Some(slot);
            }
            idx = (idx + 1) & mask;
        }
    }

    fn insert(&mut self, state: u32, tab: u16, node: u32, states: &[u32], tabs: &[u16]) {
        if (self.len + 1) * 10 > self.slots.len() * 7 {
            let new_cap = (self.slots.len() * 2).max(16);
            self.rehash(new_cap, states, tabs);
        }
        let mask = self.slots.len() - 1;
        let mut idx = hash_pair(state, tab) & mask;
        while self.slots[idx] != EMPTY_SLOT {
            idx = (idx + 1) & mask;
        }
        self.slots[idx] = node;
        self.len += 1;
    }

    fn rehash(&mut self, new_cap: usize, states: &[u32], tabs: &[u16]) {
        let mut next = vec![EMPTY_SLOT; new_cap];
        let mask = new_cap - 1;
        for &slot in &self.slots {
            if slot == EMPTY_SLOT {
                continue;
            }
            let mut idx = hash_pair(states[slot as usize], tabs[slot as usize]) & mask;
            while next[idx] != EMPTY_SLOT {
                idx = (idx + 1) & mask;
            }
            next[idx] = slot;
        }
        self.slots = next;
    }
}

struct TableauMasks {
    positive: CheckMask,
    negative: CheckMask,
}

impl TableauMasks {
    fn compile(tableau: &TBGraph, state_bin: &[LiveExpr]) -> Vec<TableauMasks> {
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
            out.push(TableauMasks {
                positive: CheckMask::from_indices(&pos),
                negative: CheckMask::from_indices(&neg),
            });
        }
        out
    }

    #[inline]
    fn matches(&self, behavior: &CompactBehaviorGraph, branch: usize, state: usize) -> bool {
        behavior.state_matches_mask(branch, state, &self.positive)
            && behavior.state_matches_none_mask(branch, state, &self.negative)
    }
}

fn bin_index(state_bin: &[LiveExpr], leaf: &LiveExpr) -> usize {
    state_bin
        .iter()
        .position(|candidate| candidate == leaf)
        .expect("predicado fora do bin de estado da solução")
}

#[inline]
fn pack_link_span(start: usize, len: usize) -> u64 {
    assert!(
        (start as u64) <= LINK_START_MASK,
        "product link arena overflow"
    );
    assert!(
        (len as u64) <= LINK_LEN_MASK,
        "product node out-degree overflow"
    );
    ((len as u64) << LINK_LEN_SHIFT) | (start as u64)
}

struct CompactProductBuilder<'a> {
    behavior: &'a CompactBehaviorGraph,
    branch: usize,
    tableau: &'a TBGraph,
    tableau_masks: Vec<TableauMasks>,
    node_state: Vec<u32>,
    node_tableau: Vec<u16>,
    link_spans: Vec<u64>,
    link_targets: Vec<u32>,
    link_checks: BitMatrix,
    index: ProductNodeTable,
    private: BitVec,
    epoch: Vec<u32>,
    state_head: Vec<u32>,
    state_tail: Vec<u32>,
    next_for_state: Vec<u32>,
    pending: Vec<u32>,
    init: Vec<u32>,
    scratch_links: Vec<(u32, Option<usize>)>,
    scratch_gen: Vec<u32>,
}

impl<'a> CompactProductBuilder<'a> {
    fn new(
        behavior: &'a CompactBehaviorGraph,
        branch: usize,
        tableau: &'a TBGraph,
        state_bin: &[LiveExpr],
    ) -> Self {
        assert!(tableau.len() <= u16::MAX as usize, "tableau node overflow");
        let state_count = behavior.node_count();
        let action_width = behavior.action_checks(branch).width();
        Self {
            behavior,
            branch,
            tableau,
            tableau_masks: TableauMasks::compile(tableau, state_bin),
            node_state: Vec::with_capacity(state_count),
            node_tableau: Vec::with_capacity(state_count),
            link_spans: Vec::with_capacity(state_count),
            link_targets: Vec::new(),
            link_checks: BitMatrix::new(action_width),
            index: ProductNodeTable::default(),
            private: BitVec::with_capacity(state_count),
            epoch: Vec::with_capacity(state_count),
            state_head: vec![EMPTY_SLOT; state_count],
            state_tail: vec![EMPTY_SLOT; state_count],
            next_for_state: Vec::with_capacity(state_count),
            pending: Vec::new(),
            init: Vec::new(),
            scratch_links: Vec::new(),
            scratch_gen: Vec::new(),
        }
    }

    fn record(&mut self, state: usize, tab: usize, epoch: u32, init: bool) -> u32 {
        let state_u32 = state as u32;
        let tab_u16 = tab as u16;
        if let Some(existing) =
            self.index
                .get(state_u32, tab_u16, &self.node_state, &self.node_tableau)
        {
            return existing;
        }
        let idx = self.node_state.len();
        assert!(idx < EMPTY_SLOT as usize, "product node count overflow");
        let idx_u32 = idx as u32;
        self.node_state.push(state_u32);
        self.node_tableau.push(tab_u16);
        self.link_spans.push(0);
        self.index.insert(
            state_u32,
            tab_u16,
            idx_u32,
            &self.node_state,
            &self.node_tableau,
        );
        self.next_for_state.push(EMPTY_SLOT);
        if self.state_head[state] == EMPTY_SLOT {
            self.state_head[state] = idx_u32;
            self.state_tail[state] = idx_u32;
        } else {
            let tail = self.state_tail[state] as usize;
            self.next_for_state[tail] = idx_u32;
            self.state_tail[state] = idx_u32;
        }
        let is_private = !init && self.behavior.expand_rank(state) <= epoch as u64;
        self.private.push(is_private);
        self.epoch.push(epoch);
        if init {
            self.init.push(idx_u32);
        }
        if is_private {
            self.pending.push(idx_u32);
        }
        idx_u32
    }

    fn fill_private(&mut self, node: usize) {
        let state = self.node_state[node] as usize;
        let tab = self.node_tableau[node] as usize;
        let epoch = self.epoch[node];
        let tableau_node = self.tableau.get_node(tab);
        let next_count = tableau_node.next_size();
        let (edge_start, edge_len) = self.behavior.edge_range(state);
        let self_edge = self.behavior.stutter_edge(state).or_else(|| {
            (0..edge_len)
                .rev()
                .find(|&pos| self.behavior.edge_target(edge_start + pos) == state)
                .map(|pos| edge_start + pos)
        });

        self.scratch_links.clear();
        for next_pos in 0..next_count {
            let next = tableau_node.next_at(next_pos);
            if !self.tableau_masks[next].matches(self.behavior, self.branch, state) {
                continue;
            }
            let target = self.record(state, next, epoch, false);
            if !self.scratch_links.iter().any(|&(t, _)| t == target) {
                self.scratch_links.push((target, self_edge));
            }
        }
        self.scratch_gen.clear();
        self.behavior
            .for_each_generation_pos(state, |pos| self.scratch_gen.push(pos as u32));
        for gen_idx in 0..self.scratch_gen.len() {
            let pos = self.scratch_gen[gen_idx] as usize;
            let edge_idx = edge_start + pos;
            let next_state = self.behavior.edge_target(edge_idx);
            for next_pos in 0..next_count {
                let next = tableau_node.next_at(next_pos);
                if !self
                    .behavior
                    .tableau_consistent(self.branch, edge_idx, next_state, next)
                {
                    continue;
                }
                let target = self.record(next_state, next, epoch, false);
                if !self.scratch_links.iter().any(|&(t, _)| t == target) {
                    self.scratch_links.push((target, Some(edge_idx)));
                }
            }
        }
        let start = self.link_targets.len();
        let action_checks = self.behavior.action_checks(self.branch);
        for &(target, edge_opt) in &self.scratch_links {
            self.link_targets.push(target);
            match edge_opt {
                Some(edge_idx) => self.link_checks.push_row_from(action_checks, edge_idx),
                None => self.link_checks.push_u64(0),
            }
        }
        self.link_spans[node] = pack_link_span(start, self.scratch_links.len());
    }

    fn expand(&mut self, state: usize, epoch: u32) {
        let mut cursor = self.state_head[state];
        let stop_after = self.state_tail[state];
        if cursor == EMPTY_SLOT {
            return;
        }
        let (edge_start, edge_len) = self.behavior.edge_range(state);
        loop {
            let node = cursor as usize;
            let next_cursor = self.next_for_state[node];
            let tab = self.node_tableau[node] as usize;
            let tableau_node = self.tableau.get_node(tab);
            let next_count = tableau_node.next_size();
            for pos in 0..edge_len {
                let edge_idx = edge_start + pos;
                let next_state = self.behavior.edge_target(edge_idx);
                for next_pos in 0..next_count {
                    let next_tab = tableau_node.next_at(next_pos);
                    if self
                        .behavior
                        .tableau_consistent(self.branch, edge_idx, next_state, next_tab)
                    {
                        self.record(next_state, next_tab, epoch, false);
                    }
                }
            }
            if cursor == stop_after {
                break;
            }
            cursor = next_cursor;
        }
        while let Some(node) = self.pending.pop() {
            self.fill_private(node as usize);
        }
    }

    fn finish(self) -> CompactBTGraph {
        let CompactProductBuilder {
            behavior,
            branch,
            tableau,
            tableau_masks,
            node_state,
            node_tableau,
            mut link_spans,
            mut link_targets,
            mut link_checks,
            index,
            private,
            epoch,
            state_head,
            state_tail,
            next_for_state,
            pending,
            init,
            scratch_links,
            scratch_gen,
        } = self;
        drop(tableau_masks);
        drop(epoch);
        drop(state_head);
        drop(state_tail);
        drop(next_for_state);
        drop(pending);
        drop(scratch_links);
        drop(scratch_gen);

        let action_checks = behavior.action_checks(branch);
        for node in 0..node_state.len() {
            if private.get(node) {
                continue;
            }
            let state = node_state[node] as usize;
            let tab = node_tableau[node] as usize;
            let tableau_node = tableau.get_node(tab);
            let next_count = tableau_node.next_size();
            let (edge_start, edge_len) = behavior.edge_range(state);
            let start = link_targets.len();
            for pos in 0..edge_len {
                let edge_idx = edge_start + pos;
                let next_state = behavior.edge_target(edge_idx);
                for next_pos in 0..next_count {
                    let next_tab = tableau_node.next_at(next_pos);
                    if !behavior.tableau_consistent(branch, edge_idx, next_state, next_tab) {
                        continue;
                    }
                    let Some(target) = index.get(
                        next_state as u32,
                        next_tab as u16,
                        &node_state,
                        &node_tableau,
                    ) else {
                        continue;
                    };
                    if link_targets[start..].contains(&target) {
                        continue;
                    }
                    link_targets.push(target);
                    link_checks.push_row_from(action_checks, edge_idx);
                }
            }
            link_spans[node] = pack_link_span(start, link_targets.len() - start);
        }
        CompactBTGraph {
            node_state,
            node_tableau,
            link_spans,
            link_targets,
            link_checks,
            init,
        }
    }
}

pub(crate) fn build_compact_product(
    behavior: &CompactBehaviorGraph,
    branch: usize,
    tableau: &TBGraph,
    state_bin: &[LiveExpr],
) -> CompactBTGraph {
    let mut builder = CompactProductBuilder::new(behavior, branch, tableau, state_bin);
    for &initial in behavior.init_nodes() {
        let state = initial as usize;
        for tableau_index in 0..tableau.get_init_cnt() {
            if builder.tableau_masks[tableau_index].matches(behavior, branch, state) {
                builder.record(state, tableau_index, 0, true);
            }
        }
    }
    for state in behavior.expansion_order() {
        let epoch = u32::try_from(behavior.expand_rank(state as usize)).unwrap_or(u32::MAX);
        builder.expand(state as usize, epoch);
    }
    builder.finish()
}

pub(crate) fn build_compact_from_behavior(
    behavior: &CompactBehaviorGraph,
    branch: usize,
) -> CompactBTGraph {
    let state_count = behavior.node_count();
    let action_checks = behavior.action_checks(branch);
    let node_state: Vec<u32> = (0..state_count as u32).collect();
    let node_tableau = vec![0u16; state_count];
    let mut link_spans = Vec::with_capacity(state_count);
    let mut link_targets = Vec::new();
    let mut link_checks = BitMatrix::new(action_checks.width());
    let limits = behavior.merge_limits();
    for state in 0..state_count {
        let (edge_start, edge_len) = behavior.edge_range(state);
        let start = link_targets.len();
        let rank = behavior.expand_rank(state);
        let marks = limits.get(&state).map_or(&[][..], Vec::as_slice);
        for pos in 0..edge_len {
            let edge_idx = edge_start + pos;
            let target = behavior.edge_target(edge_idx) as u32;
            let limit = marks
                .iter()
                .rev()
                .find(|&&(offset, _)| offset <= pos)
                .map_or(rank, |&(_, expanded)| expanded);
            if behavior.expand_rank(target as usize) < limit
                && link_targets[start..].contains(&target)
            {
                continue;
            }
            link_targets.push(target);
            link_checks.push_row_from(action_checks, edge_idx);
        }
        link_spans.push(pack_link_span(start, link_targets.len() - start));
    }
    CompactBTGraph {
        node_state,
        node_tableau,
        link_spans,
        link_targets,
        link_checks,
        init: behavior.init_nodes().to_vec(),
    }
}
