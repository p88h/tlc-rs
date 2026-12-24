use super::bt_graph::{CheckBits, CheckMask};
use super::compact_bits::BitMatrix;
use super::compact_graph::CompactBehaviorGraph;

pub(crate) const LINK_LEN_SHIFT: u32 = 40;
pub(crate) const LINK_LEN_MASK: u64 = (1u64 << 24) - 1;
pub(crate) const LINK_START_MASK: u64 = (1u64 << 40) - 1;

pub(crate) trait ProductView {
    fn node_count(&self) -> usize;
    fn init_nodes(&self) -> &[u32];
    fn node_state(&self, node: usize) -> usize;
    fn node_tableau(&self, node: usize) -> usize;
    fn is_ready(&self, node: usize, partial: bool) -> bool;
    fn state_fp(&self, state: usize) -> u64;
    fn state_count(&self) -> usize;
    fn state_has_check(&self, node: usize, check: usize) -> bool;
    fn state_matches_mask(&self, node: usize, mask: &CheckMask) -> bool;
    fn or_state_checks_into(&self, node: usize, dst: &mut CheckBits);
    fn link_count(&self, node: usize) -> usize;
    fn link_target(&self, node: usize, pos: usize) -> usize;
    fn link_passes_mask(&self, node: usize, pos: usize, mask: &CheckMask) -> bool;
    fn link_has_check(&self, node: usize, pos: usize, check: usize) -> bool;
    fn or_link_checks_into(&self, node: usize, pos: usize, dst: &mut CheckBits);
}

pub(crate) struct DirectBehaviorView<'a> {
    graph: &'a CompactBehaviorGraph,
    branch: usize,
}

impl<'a> DirectBehaviorView<'a> {
    pub(crate) fn new(graph: &'a CompactBehaviorGraph, branch: usize) -> Self {
        Self { graph, branch }
    }
}

impl ProductView for DirectBehaviorView<'_> {
    #[inline]
    fn node_count(&self) -> usize {
        self.graph.node_count()
    }

    #[inline]
    fn init_nodes(&self) -> &[u32] {
        self.graph.init_nodes()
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
        !partial || self.graph.is_done(node)
    }

    #[inline]
    fn state_fp(&self, state: usize) -> u64 {
        self.graph.node_fp(state)
    }

    #[inline]
    fn state_count(&self) -> usize {
        self.graph.node_count()
    }

    #[inline]
    fn state_has_check(&self, node: usize, check: usize) -> bool {
        self.graph.state_checks(self.branch).bit(node, check)
    }

    #[inline]
    fn state_matches_mask(&self, node: usize, mask: &CheckMask) -> bool {
        self.graph.state_matches_mask(self.branch, node, mask)
    }

    #[inline]
    fn or_state_checks_into(&self, node: usize, dst: &mut CheckBits) {
        self.graph.state_checks(self.branch).or_into_bits(node, dst);
    }

    #[inline]
    fn link_count(&self, node: usize) -> usize {
        self.graph.edge_range(node).1
    }

    #[inline]
    fn link_target(&self, node: usize, pos: usize) -> usize {
        let (start, _) = self.graph.edge_range(node);
        self.graph.edge_target(start + pos)
    }

    #[inline]
    fn link_passes_mask(&self, node: usize, pos: usize, mask: &CheckMask) -> bool {
        let (start, _) = self.graph.edge_range(node);
        self.graph
            .action_matches_mask(self.branch, start + pos, mask)
    }

    #[inline]
    fn link_has_check(&self, node: usize, pos: usize, check: usize) -> bool {
        let (start, _) = self.graph.edge_range(node);
        self.graph
            .action_checks(self.branch)
            .bit(start + pos, check)
    }

    #[inline]
    fn or_link_checks_into(&self, node: usize, pos: usize, dst: &mut CheckBits) {
        let (start, _) = self.graph.edge_range(node);
        self.graph
            .action_checks(self.branch)
            .or_into_bits(start + pos, dst);
    }
}

pub(crate) struct CompactBTGraph {
    pub(crate) node_state: Vec<u32>,
    pub(crate) node_tableau: Vec<u16>,
    pub(crate) link_spans: Vec<u64>,
    pub(crate) link_targets: Vec<u32>,
    pub(crate) link_checks: BitMatrix,
    pub(crate) init: Vec<u32>,
    pub(crate) late: Option<LateChecks>,
}

pub(crate) struct LateChecks {
    pub(crate) rows: Vec<u32>,
    pub(crate) bits: BitMatrix,
}

impl LateChecks {
    #[inline]
    fn row(&self, node: usize) -> Option<usize> {
        match self.rows[node] {
            u32::MAX => None,
            row => Some(row as usize),
        }
    }
}

pub(crate) struct CompactProductView<'a> {
    behavior: &'a CompactBehaviorGraph,
    branch: usize,
    product: &'a CompactBTGraph,
}

impl<'a> CompactProductView<'a> {
    pub(crate) fn new(
        behavior: &'a CompactBehaviorGraph,
        branch: usize,
        product: &'a CompactBTGraph,
    ) -> Self {
        Self {
            behavior,
            branch,
            product,
        }
    }
}

impl CompactProductView<'_> {
    #[inline]
    fn late_row(&self, node: usize) -> Option<(&LateChecks, usize)> {
        let late = self.product.late.as_ref()?;
        late.row(node).map(|row| (late, row))
    }
}

impl ProductView for CompactProductView<'_> {
    #[inline]
    fn node_count(&self) -> usize {
        self.product.node_state.len()
    }

    #[inline]
    fn init_nodes(&self) -> &[u32] {
        &self.product.init
    }

    #[inline]
    fn node_state(&self, node: usize) -> usize {
        self.product.node_state[node] as usize
    }

    #[inline]
    fn node_tableau(&self, node: usize) -> usize {
        self.product.node_tableau[node] as usize
    }

    #[inline]
    fn is_ready(&self, node: usize, partial: bool) -> bool {
        !partial
            || self
                .behavior
                .is_done(self.product.node_state[node] as usize)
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
        if let Some((late, row)) = self.late_row(node) {
            return late.bits.bit(row, check);
        }
        let state = self.product.node_state[node] as usize;
        self.behavior.state_checks(self.branch).bit(state, check)
    }

    #[inline]
    fn state_matches_mask(&self, node: usize, mask: &CheckMask) -> bool {
        if let Some((late, row)) = self.late_row(node) {
            return late.bits.matches_mask(row, mask);
        }
        let state = self.product.node_state[node] as usize;
        self.behavior.state_matches_mask(self.branch, state, mask)
    }

    #[inline]
    fn or_state_checks_into(&self, node: usize, dst: &mut CheckBits) {
        if let Some((late, row)) = self.late_row(node) {
            late.bits.or_into_bits(row, dst);
            return;
        }
        let state = self.product.node_state[node] as usize;
        self.behavior
            .state_checks(self.branch)
            .or_into_bits(state, dst);
    }

    #[inline]
    fn link_count(&self, node: usize) -> usize {
        ((self.product.link_spans[node] >> LINK_LEN_SHIFT) & LINK_LEN_MASK) as usize
    }

    #[inline]
    fn link_target(&self, node: usize, pos: usize) -> usize {
        let start = (self.product.link_spans[node] & LINK_START_MASK) as usize;
        self.product.link_targets[start + pos] as usize
    }

    #[inline]
    fn link_passes_mask(&self, node: usize, pos: usize, mask: &CheckMask) -> bool {
        let start = (self.product.link_spans[node] & LINK_START_MASK) as usize;
        self.product.link_checks.matches_mask(start + pos, mask)
    }

    #[inline]
    fn link_has_check(&self, node: usize, pos: usize, check: usize) -> bool {
        let start = (self.product.link_spans[node] & LINK_START_MASK) as usize;
        self.product.link_checks.bit(start + pos, check)
    }

    #[inline]
    fn or_link_checks_into(&self, node: usize, pos: usize, dst: &mut CheckBits) {
        let start = (self.product.link_spans[node] & LINK_START_MASK) as usize;
        self.product.link_checks.or_into_bits(start + pos, dst);
    }
}
