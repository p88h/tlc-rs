const EMPTY_SLOT: u32 = u32::MAX;

#[inline]
fn hash_fp(fp: u64) -> usize {
    let mixed = (fp ^ (fp >> 32)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    (mixed ^ (mixed >> 32)) as usize
}

#[derive(Debug, Clone, Default)]
pub(super) struct FpTable {
    slots: Vec<u32>,
    len: usize,
}

impl FpTable {
    pub(super) fn get(&self, fp: u64, fps: &[u64]) -> Option<u32> {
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

    pub(super) fn insert(&mut self, fp: u64, node: u32, fps: &[u64]) {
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
