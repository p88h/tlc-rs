use super::compact_bits::{BitMatrix, BitVec};
use super::compact_graph::CompactBehaviorGraph;
use super::compact_view::{CompactBTGraph, LateChecks};
use super::late_states::{LateOrigin, LateProfile, LateStates};
use super::product_parts::{pack_link_span, ProductNodeTable, TableauMasks, EMPTY_SLOT};
use super::tb_graph::TBGraph;
use super::LiveExpr;

struct CompactProductBuilder<'a, 'l> {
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
    pending: Vec<(u32, LateOrigin)>,
    init: Vec<u32>,
    scratch_links: Vec<(u32, Option<usize>)>,
    scratch_gen: Vec<u32>,
    late: Option<&'l mut dyn LateStates>,
    late_rows: Vec<u32>,
    late_state: BitMatrix,
}

impl<'a, 'l> CompactProductBuilder<'a, 'l> {
    fn new(
        behavior: &'a CompactBehaviorGraph,
        branch: usize,
        tableau: &'a TBGraph,
        state_bin: &[LiveExpr],
        late: Option<&'l mut dyn LateStates>,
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
            late,
            late_rows: Vec::new(),
            late_state: BitMatrix::new(behavior.state_checks(branch).width()),
        }
    }

    fn record(
        &mut self,
        state: usize,
        tab: usize,
        epoch: u32,
        init: bool,
        origin: LateOrigin,
    ) -> u32 {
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
            if let (Some(late), LateOrigin::Concrete(handle)) = (self.late.as_deref_mut(), origin) {
                late.hold(handle);
            }
            self.pending.push((idx_u32, origin));
        }
        idx_u32
    }

    fn fill_private(&mut self, node: usize, origin: LateOrigin) {
        let behavior = self.behavior;
        let branch = self.branch;
        let handle = match (self.late.as_deref_mut(), origin) {
            (Some(late), LateOrigin::Edge { from, edge_idx }) => {
                late.edge_successor(behavior, from as usize, edge_idx)
            }
            (Some(_), LateOrigin::Concrete(handle)) => Some(handle),
            _ => None,
        };
        let profile = match (self.late.as_deref_mut(), handle) {
            (Some(late), Some(handle)) => late.profile(behavior, branch, handle),
            _ => None,
        };
        match (handle, profile) {
            (Some(handle), Some(profile)) => self.fill_concrete(node, handle, &profile),
            _ => self.fill_stored(node),
        }
        if let (Some(late), Some(handle)) = (self.late.as_deref_mut(), handle) {
            late.drop_handle(handle);
        }
    }

    fn fill_concrete(&mut self, node: usize, handle: u64, profile: &LateProfile) {
        let state = self.node_state[node] as usize;
        let tab = self.node_tableau[node] as usize;
        let epoch = self.epoch[node];
        if self.late_rows.len() < self.node_state.len() {
            self.late_rows.resize(self.node_state.len(), EMPTY_SLOT);
        }
        self.late_rows[node] = self.late_state.rows() as u32;
        self.late_state.push_bits(&profile.state_bits);
        let tableau_node = self.tableau.get_node(tab);
        let next_count = tableau_node.next_size();
        let mut links = std::mem::take(&mut self.scratch_links);
        links.clear();
        for next_pos in 0..next_count {
            let next = tableau_node.next_at(next_pos);
            if !self.tableau_masks[next].matches_bits(&profile.state_bits) {
                continue;
            }
            let target = self.record(state, next, epoch, false, LateOrigin::Concrete(handle));
            if !links.iter().any(|&(t, _)| t == target) {
                links.push((target, None));
            }
        }
        for (pos, successor) in profile.successors.iter().enumerate() {
            let next_state = self.behavior.node_of_fp(successor.fp);
            for next_pos in 0..next_count {
                let next = tableau_node.next_at(next_pos);
                if !successor.consistent.at(next) {
                    continue;
                }
                let Some(next_state) = next_state else {
                    if let Some(late) = self.late.as_deref_mut() {
                        late.unknown_successor(successor.fp);
                    }
                    break;
                };
                let origin = LateOrigin::Concrete(successor.handle);
                let target = self.record(next_state, next, epoch, false, origin);
                if !links.iter().any(|&(t, _)| t == target) {
                    links.push((target, Some(pos)));
                }
            }
        }
        let start = self.link_targets.len();
        for &(target, pos) in &links {
            self.link_targets.push(target);
            match pos {
                Some(pos) => self.link_checks.push_bits(&profile.successors[pos].actions),
                None => self.link_checks.push_bits(&profile.stutter_actions),
            }
        }
        self.link_spans[node] = pack_link_span(start, links.len());
        self.scratch_links = links;
    }

    fn fill_stored(&mut self, node: usize) {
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
            let target = self.record(state, next, epoch, false, LateOrigin::Representative);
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
                let origin = LateOrigin::Edge {
                    from: state as u32,
                    edge_idx,
                };
                let target = self.record(next_state, next, epoch, false, origin);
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
        if let Some(late) = self.late.as_deref_mut() {
            late.state_expanding(state);
        }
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
                        let origin = LateOrigin::Edge {
                            from: state as u32,
                            edge_idx,
                        };
                        self.record(next_state, next_tab, epoch, false, origin);
                    }
                }
            }
            if cursor == stop_after {
                break;
            }
            cursor = next_cursor;
        }
        while let Some((node, origin)) = self.pending.pop() {
            self.fill_private(node as usize, origin);
        }
        if let Some(late) = self.late.as_deref_mut() {
            late.state_expanded(state);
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
            late: _,
            mut late_rows,
            late_state,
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
        let late = (!late_rows.is_empty()).then(|| {
            late_rows.resize(node_state.len(), EMPTY_SLOT);
            LateChecks {
                rows: late_rows,
                bits: late_state,
            }
        });
        CompactBTGraph {
            node_state,
            node_tableau,
            link_spans,
            link_targets,
            link_checks,
            init,
            late,
        }
    }
}

#[cfg(test)]
pub(crate) fn build_compact_product(
    behavior: &CompactBehaviorGraph,
    branch: usize,
    tableau: &TBGraph,
    state_bin: &[LiveExpr],
) -> CompactBTGraph {
    build_compact_product_with(behavior, branch, tableau, state_bin, None)
}

pub(crate) fn build_compact_product_with(
    behavior: &CompactBehaviorGraph,
    branch: usize,
    tableau: &TBGraph,
    state_bin: &[LiveExpr],
    late: Option<&mut dyn LateStates>,
) -> CompactBTGraph {
    explore(behavior, branch, tableau, state_bin, late).finish()
}

pub(crate) fn walk_compact_product(
    behavior: &CompactBehaviorGraph,
    branch: usize,
    tableau: &TBGraph,
    state_bin: &[LiveExpr],
    late: &mut dyn LateStates,
) {
    explore(behavior, branch, tableau, state_bin, Some(late));
}

fn explore<'a, 'l>(
    behavior: &'a CompactBehaviorGraph,
    branch: usize,
    tableau: &'a TBGraph,
    state_bin: &[LiveExpr],
    late: Option<&'l mut dyn LateStates>,
) -> CompactProductBuilder<'a, 'l> {
    let mut builder = CompactProductBuilder::new(behavior, branch, tableau, state_bin, late);
    for &initial in behavior.init_nodes() {
        let state = initial as usize;
        for tableau_index in 0..tableau.get_init_cnt() {
            if builder.tableau_masks[tableau_index].matches(behavior, branch, state) {
                builder.record(state, tableau_index, 0, true, LateOrigin::Representative);
            }
        }
    }
    for state in behavior.expansion_order() {
        if builder.late.as_deref().is_some_and(|late| late.failed()) {
            break;
        }
        let epoch = u32::try_from(behavior.expand_rank(state as usize)).unwrap_or(u32::MAX);
        builder.expand(state as usize, epoch);
    }
    if let Some(late) = builder.late.as_deref_mut() {
        late.release();
    }
    builder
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
        late: None,
    }
}
