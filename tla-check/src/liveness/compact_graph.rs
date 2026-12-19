use std::collections::HashMap;

use super::bt_graph::{CheckBits, CheckMask};
use super::compact_bits::BitMatrix;
use super::solution::OrderOfSolution;

const EMPTY_SLOT: u32 = u32::MAX;
const NODE_DONE_BIT: u64 = 1u64 << 63;
const NODE_LEN_SHIFT: u32 = 40;
const NODE_LEN_MASK: u64 = (1u64 << 23) - 1;
const NODE_START_MASK: u64 = (1u64 << 40) - 1;

const GEN_U32_BIT: u64 = 1u64 << 63;
const GEN_IDENT_BIT: u64 = 1u64 << 62;
const GEN_LEN_SHIFT: u32 = 40;
const GEN_LEN_MASK: u64 = (1u64 << 22) - 1;
const GEN_START_MASK: u64 = (1u64 << 40) - 1;

#[inline]
fn hash_fp(fp: u64) -> usize {
    let mixed = (fp ^ (fp >> 32)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    (mixed ^ (mixed >> 32)) as usize
}

#[derive(Debug, Clone, Default)]
struct FpTable {
    slots: Vec<u32>,
    len: usize,
}

impl FpTable {
    fn get(&self, fp: u64, fps: &[u64]) -> Option<u32> {
        if self.slots.is_empty() {
            return None;
        }
        let mask = self.slots.len() - 1;
        let mut idx = hash_fp(fp) & mask;
        loop {
            let slot = self.slots[idx];
            if slot == EMPTY_SLOT {
                return None;
            }
            if fps[slot as usize] == fp {
                return Some(slot);
            }
            idx = (idx + 1) & mask;
        }
    }

    fn insert(&mut self, fp: u64, node: u32, fps: &[u64]) {
        if (self.len + 1) * 10 > self.slots.len() * 7 {
            let new_cap = (self.slots.len() * 2).max(16);
            self.rehash(new_cap, fps);
        }
        let mask = self.slots.len() - 1;
        let mut idx = hash_fp(fp) & mask;
        while self.slots[idx] != EMPTY_SLOT {
            idx = (idx + 1) & mask;
        }
        self.slots[idx] = node;
        self.len += 1;
    }

    fn rehash(&mut self, new_cap: usize, fps: &[u64]) {
        let mut next = vec![EMPTY_SLOT; new_cap];
        let mask = new_cap - 1;
        for &slot in &self.slots {
            if slot == EMPTY_SLOT {
                continue;
            }
            let fp = fps[slot as usize];
            let mut idx = hash_fp(fp) & mask;
            while next[idx] != EMPTY_SLOT {
                idx = (idx + 1) & mask;
            }
            next[idx] = slot;
        }
        self.slots = next;
    }
}

#[derive(Debug, Clone)]
struct BranchBits {
    state_checks: BitMatrix,
    action_checks: BitMatrix,
    tableau_consistent: BitMatrix,
}

impl BranchBits {
    fn new(state_width: usize, action_width: usize, tableau_width: usize) -> Self {
        Self {
            state_checks: BitMatrix::new(state_width),
            action_checks: BitMatrix::new(action_width),
            tableau_consistent: BitMatrix::new(tableau_width),
        }
    }
}

pub struct CompactStep<'a> {
    pub current_fp: u64,
    pub state_bits: &'a [CheckBits],
    pub target_fps: &'a [u64],
    pub per_solution_actions: &'a [Vec<CheckBits>],
    pub per_solution_consistent: &'a [Vec<CheckBits>],
    pub generation: &'a [u32],
    pub has_dup_fp: bool,
}

#[derive(Debug, Clone)]
pub struct CompactBehaviorGraph {
    fps: Vec<u64>,
    node_spans: Vec<u64>,
    fp_table: FpTable,
    init_nodes: Vec<u32>,
    edge_targets: Vec<u32>,
    any_tableau: bool,
    per_edge_tableau: bool,
    has_dup_edges: bool,
    expand_seq: Vec<u32>,
    expanded: u32,
    rerecords: Vec<(u32, u32, u32)>,
    gen_spans: Vec<u64>,
    gen_u8: Vec<u8>,
    gen_u32: Vec<u32>,
    branches: Vec<BranchBits>,
}

impl CompactBehaviorGraph {
    pub fn from_solutions(solutions: &[OrderOfSolution], per_edge_tableau: bool) -> Self {
        let mut any_tableau = false;
        let mut branches = Vec::with_capacity(solutions.len());
        for solution in solutions {
            let tab_width = solution.tableau().map_or(0, |tb| tb.len());
            if tab_width > 0 {
                any_tableau = true;
            }
            branches.push(BranchBits::new(
                solution.state_bin().len(),
                solution.check_action().len(),
                tab_width,
            ));
        }
        Self {
            fps: Vec::new(),
            node_spans: Vec::new(),
            fp_table: FpTable::default(),
            init_nodes: Vec::new(),
            edge_targets: Vec::new(),
            any_tableau,
            per_edge_tableau,
            has_dup_edges: false,
            expand_seq: Vec::new(),
            expanded: 0,
            rerecords: Vec::new(),
            gen_spans: Vec::new(),
            gen_u8: Vec::new(),
            gen_u32: Vec::new(),
            branches,
        }
    }

    pub fn clear(&mut self) {
        self.fps.clear();
        self.node_spans.clear();
        self.fp_table = FpTable::default();
        self.init_nodes.clear();
        self.edge_targets.clear();
        self.has_dup_edges = false;
        self.expand_seq.clear();
        self.expanded = 0;
        self.rerecords.clear();
        self.gen_spans.clear();
        self.gen_u8.clear();
        self.gen_u32.clear();
        for branch in &mut self.branches {
            let sw = branch.state_checks.width();
            let aw = branch.action_checks.width();
            let tw = branch.tableau_consistent.width();
            *branch = BranchBits::new(sw, aw, tw);
        }
    }

    #[inline]
    pub fn node_count(&self) -> usize {
        self.fps.len()
    }

    #[inline]
    pub fn branches_len(&self) -> usize {
        self.branches.len()
    }

    #[inline]
    pub fn any_tableau(&self) -> bool {
        self.any_tableau
    }

    #[inline]
    pub(crate) fn has_dup_edges(&self) -> bool {
        self.has_dup_edges
    }

    #[inline]
    pub fn init_nodes(&self) -> &[u32] {
        &self.init_nodes
    }

    #[inline]
    pub fn node_fp(&self, node: usize) -> u64 {
        self.fps[node]
    }

    #[inline]
    pub fn is_done(&self, node: usize) -> bool {
        (self.node_spans[node] & NODE_DONE_BIT) != 0
    }

    #[inline]
    pub(crate) fn expand_rank(&self, node: usize) -> u64 {
        match self.expand_seq[node] {
            EMPTY_SLOT => (1u64 << 32) | node as u64,
            seq => seq as u64,
        }
    }

    pub(crate) fn merge_limits(&self) -> HashMap<usize, Vec<(usize, u64)>> {
        let mut limits: HashMap<usize, Vec<(usize, u64)>> = HashMap::new();
        for &(node, offset, expanded) in &self.rerecords {
            limits
                .entry(node as usize)
                .or_default()
                .push((offset as usize, expanded as u64));
        }
        limits
    }

    pub(crate) fn expansion_order(&self) -> Vec<u32> {
        let mut order = vec![0u32; self.expanded as usize];
        let mut rest = Vec::new();
        for (node, &seq) in self.expand_seq.iter().enumerate() {
            if seq == EMPTY_SLOT {
                rest.push(node as u32);
            } else {
                order[seq as usize] = node as u32;
            }
        }
        order.extend(rest);
        order
    }

    #[inline]
    pub fn edge_range(&self, node: usize) -> (usize, usize) {
        let span = self.node_spans[node];
        let start = (span & NODE_START_MASK) as usize;
        let len = ((span >> NODE_LEN_SHIFT) & NODE_LEN_MASK) as usize;
        (start, len)
    }

    #[inline]
    pub fn edge_target(&self, edge_idx: usize) -> usize {
        self.edge_targets[edge_idx] as usize
    }

    #[inline]
    pub fn edge_targets_slice(&self, node: usize) -> &[u32] {
        let (start, len) = self.edge_range(node);
        &self.edge_targets[start..start + len]
    }

    #[inline]
    pub(crate) fn state_checks(&self, branch: usize) -> &BitMatrix {
        &self.branches[branch].state_checks
    }

    #[inline]
    pub(crate) fn action_checks(&self, branch: usize) -> &BitMatrix {
        &self.branches[branch].action_checks
    }

    #[inline]
    pub(crate) fn tableau_consistent(
        &self,
        branch: usize,
        edge_idx: usize,
        target_node: usize,
        tab_idx: usize,
    ) -> bool {
        let row = if self.per_edge_tableau {
            edge_idx
        } else {
            target_node
        };
        self.branches[branch].tableau_consistent.bit(row, tab_idx)
    }

    #[inline]
    pub(crate) fn state_matches_mask(&self, branch: usize, node: usize, mask: &CheckMask) -> bool {
        self.branches[branch].state_checks.matches_mask(node, mask)
    }

    #[inline]
    pub(crate) fn state_matches_none_mask(
        &self,
        branch: usize,
        node: usize,
        mask: &CheckMask,
    ) -> bool {
        self.branches[branch]
            .state_checks
            .matches_none_mask(node, mask)
    }

    #[inline]
    pub(crate) fn action_matches_mask(
        &self,
        branch: usize,
        edge_idx: usize,
        mask: &CheckMask,
    ) -> bool {
        self.branches[branch]
            .action_checks
            .matches_mask(edge_idx, mask)
    }

    pub(crate) fn for_each_generation_pos(&self, node: usize, mut f: impl FnMut(usize)) {
        if !self.any_tableau {
            let (_, len) = self.edge_range(node);
            for pos in 0..len {
                f(pos);
            }
            return;
        }
        let span = self.gen_spans[node];
        let len = ((span >> GEN_LEN_SHIFT) & GEN_LEN_MASK) as usize;
        if (span & GEN_IDENT_BIT) != 0 {
            for pos in 0..len {
                f(pos);
            }
        } else {
            let start = (span & GEN_START_MASK) as usize;
            if (span & GEN_U32_BIT) != 0 {
                for &pos in &self.gen_u32[start..start + len] {
                    f(pos as usize);
                }
            } else {
                for &pos in &self.gen_u8[start..start + len] {
                    f(pos as usize);
                }
            }
        }
    }

    pub(crate) fn stutter_edge(&self, node: usize) -> Option<usize> {
        let mut last = None;
        self.for_each_generation_pos(node, |pos| last = Some(pos));
        let (start, len) = self.edge_range(node);
        last.filter(|&pos| pos < len && self.edge_target(start + pos) == node)
            .map(|pos| start + pos)
    }

    fn find_or_add(&mut self, fp: u64) -> usize {
        if let Some(existing) = self.fp_table.get(fp, &self.fps) {
            return existing as usize;
        }
        let idx = self.fps.len();
        assert!(idx < EMPTY_SLOT as usize, "liveness node count overflow");
        self.fps.push(fp);
        self.node_spans.push(0);
        self.expand_seq.push(EMPTY_SLOT);
        if self.any_tableau {
            self.gen_spans.push(0);
        }
        let new_len = idx + 1;
        for branch in &mut self.branches {
            branch.state_checks.ensure_rows(new_len);
            if !self.per_edge_tableau {
                branch.tableau_consistent.ensure_rows(new_len);
            }
        }
        self.fp_table.insert(fp, idx as u32, &self.fps);
        idx
    }

    pub fn add_init(&mut self, fp: u64, state_bits: &[CheckBits]) {
        let node = self.find_or_add(fp);
        for (branch, bits) in self.branches.iter_mut().zip(state_bits.iter()) {
            branch.state_checks.or_row_bits(node, bits);
        }
        self.init_nodes.push(node as u32);
    }

    pub fn record_step(&mut self, step: CompactStep<'_>) {
        let from = self.find_or_add(step.current_fp);
        let mut target_ids: Vec<u32> = Vec::with_capacity(step.target_fps.len());
        for &fp in step.target_fps {
            target_ids.push(self.find_or_add(fp) as u32);
        }
        if self.expand_seq[from] == EMPTY_SLOT {
            self.expand_seq[from] = self.expanded;
            self.expanded += 1;
        }
        for (sol_idx, branch) in self.branches.iter_mut().enumerate() {
            branch
                .state_checks
                .or_row_bits(from, &step.state_bits[sol_idx]);
            if !self.per_edge_tableau && branch.tableau_consistent.width() > 0 {
                let consistent = &step.per_solution_consistent[sol_idx];
                for (&target, bits) in target_ids.iter().zip(consistent.iter()) {
                    branch.tableau_consistent.or_row_bits(target as usize, bits);
                }
            }
        }
        let (old_start, old_len) = self.edge_range(from);
        if old_len > 0 || step.has_dup_fp {
            self.has_dup_edges = true;
        }
        if old_len > 0 {
            self.rerecords
                .push((from as u32, old_len as u32, self.expanded));
        }
        let new_start = self.edge_targets.len();
        let total_len = old_len + target_ids.len();
        assert!(
            (new_start as u64) <= NODE_START_MASK,
            "liveness edge count overflow"
        );
        assert!(
            (total_len as u64) <= NODE_LEN_MASK,
            "liveness out-degree overflow"
        );
        if old_len == 0 {
            self.edge_targets.extend_from_slice(&target_ids);
            for (sol_idx, branch) in self.branches.iter_mut().enumerate() {
                if branch.action_checks.width() > 0 {
                    for bits in &step.per_solution_actions[sol_idx] {
                        branch.action_checks.push_bits(bits);
                    }
                } else {
                    branch.action_checks.ensure_rows(self.edge_targets.len());
                }
                if self.per_edge_tableau {
                    if branch.tableau_consistent.width() > 0 {
                        for bits in &step.per_solution_consistent[sol_idx] {
                            branch.tableau_consistent.push_bits(bits);
                        }
                    } else {
                        branch
                            .tableau_consistent
                            .ensure_rows(self.edge_targets.len());
                    }
                }
            }
        } else {
            self.edge_targets.reserve(total_len);
            for pos in old_start..old_start + old_len {
                let target = self.edge_targets[pos];
                self.edge_targets.push(target);
            }
            self.edge_targets.extend_from_slice(&target_ids);
            for (sol_idx, branch) in self.branches.iter_mut().enumerate() {
                if branch.action_checks.width() > 0 {
                    for pos in old_start..old_start + old_len {
                        branch.action_checks.push_row_from_self(pos);
                    }
                    for bits in &step.per_solution_actions[sol_idx] {
                        branch.action_checks.push_bits(bits);
                    }
                } else {
                    branch.action_checks.ensure_rows(self.edge_targets.len());
                }
                if self.per_edge_tableau {
                    if branch.tableau_consistent.width() > 0 {
                        for pos in old_start..old_start + old_len {
                            branch.tableau_consistent.push_row_from_self(pos);
                        }
                        for bits in &step.per_solution_consistent[sol_idx] {
                            branch.tableau_consistent.push_bits(bits);
                        }
                    } else {
                        branch
                            .tableau_consistent
                            .ensure_rows(self.edge_targets.len());
                    }
                }
            }
        }
        let merged_generation = if self.any_tableau && old_len > 0 {
            let mut merged = Vec::new();
            self.for_each_generation_pos(from, |pos| merged.push(pos as u32));
            merged.extend(step.generation.iter().map(|&pos| pos + old_len as u32));
            Some(merged)
        } else {
            None
        };
        self.node_spans[from] =
            NODE_DONE_BIT | ((total_len as u64) << NODE_LEN_SHIFT) | (new_start as u64);
        if self.any_tableau {
            if let Some(merged) = merged_generation {
                self.store_generation(from, total_len, &merged);
            } else {
                self.store_generation(from, target_ids.len(), step.generation);
            }
        }
    }

    fn store_generation(&mut self, from: usize, edge_len: usize, generation: &[u32]) {
        let gen_len = generation.len();
        assert!(
            (gen_len as u64) <= GEN_LEN_MASK,
            "liveness generation length overflow"
        );
        let is_identity = gen_len == edge_len
            && generation
                .iter()
                .enumerate()
                .all(|(idx, &pos)| pos as usize == idx);
        if is_identity {
            self.gen_spans[from] = GEN_IDENT_BIT | ((gen_len as u64) << GEN_LEN_SHIFT);
            return;
        }
        if generation.iter().all(|&p| p <= u8::MAX as u32) {
            let start = self.gen_u8.len();
            assert!(
                (start as u64) <= GEN_START_MASK,
                "liveness generation arena overflow"
            );
            self.gen_u8.extend(generation.iter().map(|&p| p as u8));
            self.gen_spans[from] = ((gen_len as u64) << GEN_LEN_SHIFT) | (start as u64);
        } else {
            let start = self.gen_u32.len();
            assert!(
                (start as u64) <= GEN_START_MASK,
                "liveness generation arena overflow"
            );
            self.gen_u32.extend_from_slice(generation);
            self.gen_spans[from] =
                GEN_U32_BIT | ((gen_len as u64) << GEN_LEN_SHIFT) | (start as u64);
        }
    }
}
