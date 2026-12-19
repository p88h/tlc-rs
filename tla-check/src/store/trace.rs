use std::collections::HashMap;
use std::sync::atomic::{AtomicU16, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

const NO_PREDECESSOR: u32 = u32::MAX;
const PAGE_BITS: usize = 16;
const PAGE_LEN: usize = 1 << PAGE_BITS;
const PAGE_MASK: usize = PAGE_LEN - 1;
const MAX_PAGES: usize = 65_536;
const LEVEL_OVERFLOW: u16 = u16::MAX;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TraceRecord {
    pub fingerprint: u64,
    raw_pred: u32,
    pub level: u32,
}

impl TraceRecord {
    #[inline]
    pub fn new(fingerprint: u64, predecessor: Option<usize>, level: u32) -> TraceRecord {
        let raw_pred = match predecessor {
            None => NO_PREDECESSOR,
            Some(idx) => {
                assert!(idx < NO_PREDECESSOR as usize, "trace index overflow");
                idx as u32
            }
        };
        TraceRecord {
            fingerprint,
            raw_pred,
            level,
        }
    }

    #[inline]
    pub fn predecessor(&self) -> Option<usize> {
        if self.raw_pred == NO_PREDECESSOR {
            None
        } else {
            Some(self.raw_pred as usize)
        }
    }
}

struct TracePage {
    fps: Box<[AtomicU64]>,
    preds: Box<[AtomicU32]>,
    levels: Box<[AtomicU16]>,
}

impl std::fmt::Debug for TracePage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TracePage").finish()
    }
}

impl TracePage {
    fn new() -> TracePage {
        let fps = (0..PAGE_LEN)
            .map(|_| AtomicU64::new(0))
            .collect::<Vec<_>>()
            .into_boxed_slice();
        let preds = (0..PAGE_LEN)
            .map(|_| AtomicU32::new(NO_PREDECESSOR))
            .collect::<Vec<_>>()
            .into_boxed_slice();
        let levels = (0..PAGE_LEN)
            .map(|_| AtomicU16::new(0))
            .collect::<Vec<_>>()
            .into_boxed_slice();
        TracePage { fps, preds, levels }
    }

    #[inline]
    fn write(&self, slot: usize, fp: u64, raw_pred: u32, lvl16: u16) {
        self.fps[slot].store(fp, Ordering::Relaxed);
        self.preds[slot].store(raw_pred, Ordering::Relaxed);
        self.levels[slot].store(lvl16, Ordering::Release);
    }

    #[inline]
    fn read(&self, slot: usize) -> (u64, u32, u16) {
        let lvl16 = self.levels[slot].load(Ordering::Acquire);
        let fp = self.fps[slot].load(Ordering::Relaxed);
        let pred = self.preds[slot].load(Ordering::Relaxed);
        (fp, pred, lvl16)
    }
}

#[derive(Debug)]
pub struct TraceLog {
    pages: Box<[OnceLock<TracePage>]>,
    len: AtomicUsize,
    deepest: AtomicU32,
    high_levels: Mutex<HashMap<usize, u32>>,
}

impl Default for TraceLog {
    fn default() -> Self {
        Self::new()
    }
}

impl TraceLog {
    pub fn new() -> TraceLog {
        let pages = (0..MAX_PAGES)
            .map(|_| OnceLock::new())
            .collect::<Vec<_>>()
            .into_boxed_slice();
        TraceLog {
            pages,
            len: AtomicUsize::new(0),
            deepest: AtomicU32::new(0),
            high_levels: Mutex::new(HashMap::new()),
        }
    }

    #[inline]
    fn put_at(&self, idx: usize, fingerprint: u64, predecessor: Option<usize>, level: u32) {
        let raw_pred = match predecessor {
            None => NO_PREDECESSOR,
            Some(p) => {
                assert!(p < NO_PREDECESSOR as usize, "trace index overflow");
                p as u32
            }
        };
        let page_idx = idx >> PAGE_BITS;
        assert!(page_idx < MAX_PAGES, "trace page limit exceeded");
        let page = self.pages[page_idx].get_or_init(TracePage::new);
        let lvl16 = if level < u32::from(LEVEL_OVERFLOW) {
            level as u16
        } else {
            self.high_levels
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(idx, level);
            LEVEL_OVERFLOW
        };
        page.write(idx & PAGE_MASK, fingerprint, raw_pred, lvl16);
    }

    pub fn write_initial(&mut self, fingerprint: u64) -> usize {
        let idx = self.len.fetch_add(1, Ordering::Relaxed);
        self.deepest.fetch_max(1, Ordering::Relaxed);
        self.put_at(idx, fingerprint, None, 1);
        idx
    }

    pub fn write_successor(&mut self, predecessor: usize, fingerprint: u64) -> usize {
        let level = self.level(predecessor) + 1;
        self.write_known_successor(predecessor, fingerprint, level)
    }

    #[inline]
    pub fn write_known_successor(&self, predecessor: usize, fingerprint: u64, level: u32) -> usize {
        let idx = self.len.fetch_add(1, Ordering::Relaxed);
        self.deepest.fetch_max(level, Ordering::Relaxed);
        self.put_at(idx, fingerprint, Some(predecessor), level);
        idx
    }

    #[inline]
    pub fn reserve_batch(&self, count: usize) -> usize {
        self.len.fetch_add(count, Ordering::Relaxed)
    }

    #[inline]
    pub fn write_reserved(&self, idx: usize, predecessor: usize, fingerprint: u64, level: u32) {
        self.put_at(idx, fingerprint, Some(predecessor), level);
    }

    #[inline]
    pub fn note_max_level(&self, max_level: u32) {
        if max_level > self.deepest.load(Ordering::Relaxed) {
            self.deepest.fetch_max(max_level, Ordering::Relaxed);
        }
    }

    pub fn record(&self, location: usize) -> TraceRecord {
        let current_len = self.len.load(Ordering::Acquire);
        if location >= current_len {
            panic!("posição {location} fora do traço, que tem {current_len} registros");
        }
        let Some(page) = self.pages[location >> PAGE_BITS].get() else {
            panic!("posição {location} fora do traço, que tem {current_len} registros");
        };
        let (fingerprint, raw_pred, lvl16) = page.read(location & PAGE_MASK);
        let level = if lvl16 == LEVEL_OVERFLOW {
            self.high_levels
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get(&location)
                .copied()
                .unwrap_or(u32::from(LEVEL_OVERFLOW))
        } else {
            u32::from(lvl16)
        };
        TraceRecord {
            fingerprint,
            raw_pred,
            level,
        }
    }

    pub fn level(&self, location: usize) -> u32 {
        self.record(location).level
    }

    pub fn max_level(&self) -> u32 {
        self.deepest.load(Ordering::Relaxed).max(1)
    }

    pub fn ancestors(&self, location: usize) -> Vec<u64> {
        let mut chain = Vec::new();
        let mut current = self.record(location).predecessor();
        while let Some(parent) = current {
            let record = self.record(parent);
            chain.push(record.fingerprint);
            current = record.predecessor();
        }
        chain.reverse();
        chain
    }

    pub fn len(&self) -> usize {
        self.len.load(Ordering::Acquire)
    }

    pub fn collect_fp_shards(&self, shards: usize, shift: u32) -> Vec<Vec<u64>> {
        let total = self.len();
        let mut buckets: Vec<Vec<u64>> = (0..shards).map(|_| Vec::new()).collect();
        let mut idx = 0usize;
        while idx < total {
            let page_idx = idx >> PAGE_BITS;
            let take = PAGE_LEN.min(total - idx);
            if let Some(page) = self.pages[page_idx].get() {
                for slot in 0..take {
                    let fp = page.fps[slot].load(Ordering::Relaxed);
                    buckets[(fp >> shift) as usize].push(fp);
                }
            }
            idx += take;
        }
        buckets
    }

    pub(crate) fn fingerprints_since(&self, start: usize) -> Vec<u64> {
        let total = self.len();
        if start >= total {
            return Vec::new();
        }
        let mut out = Vec::with_capacity(total - start);
        let mut idx = start;
        while idx < total {
            let page_idx = idx >> PAGE_BITS;
            let offset = idx & PAGE_MASK;
            let take = (PAGE_LEN - offset).min(total - idx);
            if let Some(page) = self.pages[page_idx].get() {
                for slot in offset..offset + take {
                    out.push(page.fps[slot].load(Ordering::Relaxed));
                }
            }
            idx += take;
        }
        out
    }

    pub fn restore(records: Vec<TraceRecord>) -> TraceLog {
        let log = TraceLog::new();
        let count = records.len();
        log.len.store(count, Ordering::Release);
        let mut deepest = 0u32;
        for (idx, record) in records.into_iter().enumerate() {
            if record.level > deepest {
                deepest = record.level;
            }
            log.put_at(idx, record.fingerprint, record.predecessor(), record.level);
        }
        log.deepest.store(deepest, Ordering::Release);
        log
    }

    pub fn records_vec(&self) -> Vec<TraceRecord> {
        let count = self.len();
        let mut out = Vec::with_capacity(count);
        for idx in 0..count {
            out.push(self.record(idx));
        }
        out
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> (TraceLog, [usize; 5]) {
        let mut log = TraceLog::new();
        let a = log.write_initial(10);
        let b = log.write_initial(20);
        let c = log.write_successor(a, 11);
        let d = log.write_successor(a, 12);
        let e = log.write_successor(c, 111);
        (log, [a, b, c, d, e])
    }

    #[test]
    fn positions_follow_the_order_of_writing_and_levels_follow_the_predecessor() {
        let (log, [a, b, c, d, e]) = sample();
        assert_eq!([a, b, c, d, e], [0, 1, 2, 3, 4]);
        assert_eq!([a, b, c, d, e].map(|at| log.level(at)), [1, 1, 2, 2, 3]);
        assert_eq!(std::mem::size_of::<TraceRecord>(), 16);
        assert_eq!(log.len(), 5);
        assert_eq!(log.record(c).predecessor(), Some(a));
        assert_eq!(log.record(b).predecessor(), None);
    }

    #[test]
    fn the_maximum_level_is_one_without_successors_and_the_deepest_otherwise() {
        let mut log = TraceLog::new();
        assert_eq!(log.max_level(), 1);
        let first = log.write_initial(1);
        assert_eq!(log.max_level(), 1);
        let second = log.write_successor(first, 2);
        log.write_successor(second, 3);
        assert_eq!(log.max_level(), 3);
        let (log, _) = sample();
        assert_eq!(log.max_level(), 3);
    }

    #[test]
    fn ancestors_run_from_the_initial_state_to_the_direct_predecessor_without_the_state_itself() {
        let (log, [a, b, c, d, e]) = sample();
        assert_eq!(log.ancestors(e), [10, 11]);
        assert_eq!(log.ancestors(c), [10]);
        assert_eq!(log.ancestors(d), [10]);
        assert_eq!(log.ancestors(a), Vec::<u64>::new());
        assert_eq!(log.ancestors(b), Vec::<u64>::new());
    }

    #[test]
    #[should_panic(expected = "fora do traço")]
    fn a_position_that_was_never_written_is_a_defect_of_the_caller() {
        let (log, _) = sample();
        let _ = log.record(99);
    }
}
