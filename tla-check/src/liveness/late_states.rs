use super::bt_graph::CheckBits;
use super::compact_graph::CompactBehaviorGraph;

pub(crate) struct LateSuccessor {
    pub(crate) fp: u64,
    pub(crate) actions: CheckBits,
    pub(crate) consistent: CheckBits,
    pub(crate) handle: u64,
}

pub(crate) struct LateProfile {
    pub(crate) state_bits: CheckBits,
    pub(crate) stutter_actions: CheckBits,
    pub(crate) successors: Vec<LateSuccessor>,
}

pub(crate) trait LateStates {
    fn edge_successor(
        &mut self,
        behavior: &CompactBehaviorGraph,
        from: usize,
        edge_idx: usize,
    ) -> Option<u64>;

    fn profile(
        &mut self,
        behavior: &CompactBehaviorGraph,
        branch: usize,
        handle: u64,
    ) -> Option<LateProfile>;

    fn hold(&mut self, _handle: u64) {}

    fn drop_handle(&mut self, _handle: u64) {}

    fn state_expanded(&mut self, _state: usize) {}

    fn release(&mut self) {}

    fn state_expanding(&mut self, _state: usize) {}

    fn unknown_successor(&mut self, _fp: u64) {}

    fn failed(&self) -> bool {
        false
    }
}

#[derive(Clone, Copy)]
pub(crate) enum LateOrigin {
    Representative,
    Edge { from: u32, edge_idx: usize },
    Concrete(u64),
}
