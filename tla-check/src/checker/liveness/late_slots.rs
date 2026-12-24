use std::collections::HashMap;
use std::sync::Arc;

use tla_eval::state::StateMut;

use super::scratch::PreparedLiveStep;

pub(super) struct Expansion {
    pub(super) step: PreparedLiveStep,
    pub(super) successors: Vec<u64>,
}

struct Slot {
    state: Arc<StateMut>,
    fp: u64,
    holders: u32,
    owners: u32,
    expansion: Option<Expansion>,
}

#[derive(Default)]
pub(super) struct LateSlots {
    slots: HashMap<u64, Slot>,
    next: u64,
}

impl LateSlots {
    pub(super) fn insert(&mut self, state: Arc<StateMut>, fp: u64, holders: u32) -> u64 {
        let handle = self.next;
        self.next += 1;
        self.slots.insert(
            handle,
            Slot {
                state,
                fp,
                holders,
                owners: 0,
                expansion: None,
            },
        );
        handle
    }

    pub(super) fn state(&self, handle: u64) -> Option<(Arc<StateMut>, u64)> {
        self.slots
            .get(&handle)
            .map(|slot| (Arc::clone(&slot.state), slot.fp))
    }

    pub(super) fn fp(&self, handle: u64) -> Option<u64> {
        self.slots.get(&handle).map(|slot| slot.fp)
    }

    pub(super) fn expansion(&self, handle: u64) -> Option<&Expansion> {
        self.slots.get(&handle)?.expansion.as_ref()
    }

    pub(super) fn set_expansion(&mut self, handle: u64, expansion: Expansion) {
        if self
            .slots
            .get(&handle)
            .is_none_or(|slot| slot.expansion.is_some())
        {
            return;
        }
        for successor in &expansion.successors {
            if let Some(slot) = self.slots.get_mut(successor) {
                slot.owners += 1;
            }
        }
        if let Some(slot) = self.slots.get_mut(&handle) {
            slot.expansion = Some(expansion);
        }
    }

    pub(super) fn hold(&mut self, handle: u64) {
        if let Some(slot) = self.slots.get_mut(&handle) {
            slot.holders += 1;
        }
    }

    pub(super) fn release(&mut self, handle: u64) {
        let Some(slot) = self.slots.get_mut(&handle) else {
            return;
        };
        slot.holders = slot.holders.saturating_sub(1);
        self.collect(handle);
    }

    fn collect(&mut self, handle: u64) {
        let mut unused = vec![handle];
        while let Some(handle) = unused.pop() {
            let free = self
                .slots
                .get(&handle)
                .is_some_and(|slot| slot.holders == 0 && slot.owners == 0);
            if !free {
                continue;
            }
            let Some(slot) = self.slots.remove(&handle) else {
                continue;
            };
            for successor in slot.expansion.map(|e| e.successors).unwrap_or_default() {
                if let Some(child) = self.slots.get_mut(&successor) {
                    child.owners = child.owners.saturating_sub(1);
                    unused.push(successor);
                }
            }
        }
    }

    #[cfg(test)]
    fn live(&self) -> usize {
        self.slots.len()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use tla_eval::state::StateMut;

    use super::{Expansion, LateSlots};
    use crate::checker::liveness::PreparedLiveStep;

    fn state() -> Arc<StateMut> {
        Arc::new(StateMut::empty())
    }

    fn step() -> PreparedLiveStep {
        PreparedLiveStep {
            current_fp: 0,
            state_bits: Vec::new(),
            target_fps: Vec::new(),
            per_solution_actions: Vec::new(),
            per_solution_consistent: Vec::new(),
            generation: Box::new([]),
            has_dup_fp: false,
            mc_step: None,
            wp_step: None,
        }
    }

    #[test]
    fn releasing_a_parent_frees_the_successors_that_no_node_holds() {
        let mut slots = LateSlots::default();
        let parent = slots.insert(state(), 1, 1);
        let kept = slots.insert(state(), 2, 0);
        let dropped = slots.insert(state(), 3, 0);
        slots.set_expansion(
            parent,
            Expansion {
                step: step(),
                successors: vec![kept, dropped],
            },
        );
        slots.hold(kept);
        slots.release(parent);
        assert_eq!(slots.live(), 1);
        assert_eq!(slots.fp(kept), Some(2));
        assert_eq!(slots.fp(dropped), None);
        slots.release(kept);
        assert_eq!(slots.live(), 0);
    }

    #[test]
    fn a_successor_stays_while_the_expansion_that_lists_it_is_alive() {
        let mut slots = LateSlots::default();
        let parent = slots.insert(state(), 1, 1);
        let child = slots.insert(state(), 2, 0);
        slots.set_expansion(
            parent,
            Expansion {
                step: step(),
                successors: vec![child],
            },
        );
        slots.hold(child);
        slots.hold(parent);
        slots.release(child);
        assert_eq!(slots.fp(child), Some(2));
        slots.release(parent);
        assert_eq!(slots.fp(child), Some(2));
        slots.release(parent);
        assert_eq!(slots.live(), 0);
    }

    #[test]
    fn a_held_slot_stays_until_its_last_holder_releases_it() {
        let mut slots = LateSlots::default();
        let handle = slots.insert(state(), 5, 1);
        slots.hold(handle);
        slots.release(handle);
        assert_eq!(slots.state(handle).map(|(_, fp)| fp), Some(5));
        slots.release(handle);
        assert!(slots.state(handle).is_none());
        assert!(slots.expansion(handle).is_none());
    }

    #[test]
    fn setting_an_expansion_twice_ignores_the_second_expansion() {
        let mut slots = LateSlots::default();
        let parent = slots.insert(state(), 1, 1);
        let first = slots.insert(state(), 2, 0);
        let second = slots.insert(state(), 3, 0);
        slots.set_expansion(
            parent,
            Expansion {
                step: step(),
                successors: vec![first],
            },
        );
        slots.set_expansion(
            parent,
            Expansion {
                step: step(),
                successors: vec![second],
            },
        );
        assert_eq!(
            slots
                .expansion(parent)
                .map(|expansion| expansion.successors.as_slice()),
            Some([first].as_slice())
        );
        slots.release(parent);
        assert_eq!(slots.live(), 1);
        assert_eq!(slots.fp(second), Some(3));
    }
}
