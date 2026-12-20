use super::bt_graph::{CheckBits, CheckMask};
use super::compact_graph::CompactBehaviorGraph;
use super::compact_view::{LINK_LEN_MASK, LINK_LEN_SHIFT, LINK_START_MASK};
use super::tb_graph::TBGraph;
use super::LiveExpr;

pub(super) const EMPTY_SLOT: u32 = u32::MAX;

#[inline]
fn hash_pair(state: u32, tab: u16) -> usize {
    let key = ((state as u64) << 16) | (tab as u64);
    let mixed = (key ^ (key >> 32)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    (mixed ^ (mixed >> 32)) as usize
}

#[derive(Default)]
pub(super) struct ProductNodeTable {
    slots: Vec<u32>,
    len: usize,
}

impl ProductNodeTable {
    pub(super) fn get(&self, state: u32, tab: u16, states: &[u32], tabs: &[u16]) -> Option<u32> {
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

    pub(super) fn insert(&mut self, state: u32, tab: u16, node: u32, states: &[u32], tabs: &[u16]) {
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

pub(super) struct TableauMasks {
    positive: CheckMask,
    negative: CheckMask,
}

impl TableauMasks {
    pub(super) fn compile(tableau: &TBGraph, state_bin: &[LiveExpr]) -> Vec<TableauMasks> {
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
    pub(super) fn matches(
        &self,
        behavior: &CompactBehaviorGraph,
        branch: usize,
        state: usize,
    ) -> bool {
        behavior.state_matches_mask(branch, state, &self.positive)
            && behavior.state_matches_none_mask(branch, state, &self.negative)
    }

    #[inline]
    pub(super) fn matches_bits(&self, bits: &CheckBits) -> bool {
        self.positive.passes(bits) && self.negative.passes_none(bits)
    }
}

fn bin_index(state_bin: &[LiveExpr], leaf: &LiveExpr) -> usize {
    state_bin
        .iter()
        .position(|candidate| candidate == leaf)
        .expect("predicado fora do bin de estado da solução")
}

#[inline]
pub(super) fn pack_link_span(start: usize, len: usize) -> u64 {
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
