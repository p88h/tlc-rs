use std::collections::HashMap;
use std::sync::Arc;

use tla_eval::state::StateMut;

const CAPACITY: usize = 1 << 14;

struct Entry {
    state: Arc<StateMut>,
    level: u32,
    used: u64,
}

pub(super) struct Representatives {
    entries: HashMap<usize, Entry>,
    clock: u64,
    capacity: usize,
}

impl Default for Representatives {
    fn default() -> Self {
        Self::with_capacity(CAPACITY)
    }
}

impl Representatives {
    fn with_capacity(capacity: usize) -> Self {
        Self {
            entries: HashMap::new(),
            clock: 0,
            capacity,
        }
    }

    pub(super) fn get(&mut self, node: usize) -> Option<(Arc<StateMut>, u32)> {
        self.clock += 1;
        let entry = self.entries.get_mut(&node)?;
        entry.used = self.clock;
        Some((Arc::clone(&entry.state), entry.level))
    }

    pub(super) fn contains(&self, node: usize) -> bool {
        self.entries.contains_key(&node)
    }

    pub(super) fn insert(&mut self, node: usize, state: Arc<StateMut>, level: u32) {
        self.clock += 1;
        let used = self.clock;
        self.entries.insert(node, Entry { state, level, used });
    }

    pub(super) fn trim(&mut self) {
        if self.entries.len() <= self.capacity {
            return;
        }
        let oldest = self.clock.saturating_sub(self.capacity as u64 / 2);
        self.entries.retain(|_, entry| entry.used > oldest);
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.entries.len()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use tla_eval::state::StateMut;

    use super::Representatives;

    fn state() -> Arc<StateMut> {
        Arc::new(StateMut::empty())
    }

    #[test]
    fn the_cache_keeps_at_most_its_capacity_after_a_trim() {
        let mut cache = Representatives::with_capacity(8);
        for node in 0..100 {
            cache.insert(node, state(), 1);
            cache.trim();
            assert!(cache.len() <= 8, "{} entries", cache.len());
        }
    }

    #[test]
    fn a_trim_keeps_the_entries_used_last() {
        let mut cache = Representatives::with_capacity(4);
        for node in 0..5 {
            cache.insert(node, state(), node as u32);
        }
        assert_eq!(cache.get(0).map(|(_, level)| level), Some(0));
        cache.trim();
        assert!(cache.contains(0));
        assert!(cache.contains(4));
        assert!(!cache.contains(1));
        assert!(cache.len() <= 4);
    }

    #[test]
    fn a_cache_under_its_capacity_keeps_every_entry() {
        let mut cache = Representatives::with_capacity(4);
        for node in 0..4 {
            cache.insert(node, state(), 1);
        }
        cache.trim();
        assert_eq!(cache.len(), 4);
        assert!(cache.get(7).is_none());
    }
}
