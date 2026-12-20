use std::collections::VecDeque;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use tla_eval::state::StateMut;

use crate::store::TraceLog;

use super::Entry;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RowMeta {
    pub(crate) loc: usize,
    pub(crate) fingerprint: u64,
    pub(crate) level: u32,
    pub(crate) is_slots: bool,
}

pub(crate) enum PoppedItem {
    Row {
        loc: usize,
        fingerprint: u64,
        level: u32,
    },
    State(Entry),
}

pub(crate) enum AbortedItem {
    Row {
        loc: usize,
        fingerprint: u64,
        level: u32,
        row: Vec<u64>,
    },
    State(Entry),
}

pub(crate) struct FlatBatch {
    width: usize,
    meta: Vec<RowMeta>,
    slots: Vec<u64>,
    states: Vec<Arc<StateMut>>,
}

impl FlatBatch {
    pub(crate) fn new(width: usize) -> FlatBatch {
        FlatBatch {
            width,
            meta: Vec::new(),
            slots: Vec::new(),
            states: Vec::new(),
        }
    }

    #[inline]
    pub(crate) fn len(&self) -> usize {
        self.meta.len()
    }

    #[inline]
    pub(crate) fn is_empty(&self) -> bool {
        self.meta.is_empty()
    }

    #[inline]
    pub(crate) fn first_level(&self) -> Option<u32> {
        self.meta.first().map(|m| m.level)
    }

    #[inline]
    pub(crate) fn push_row(&mut self, loc: usize, fingerprint: u64, level: u32, row: &[u64]) {
        assert_eq!(row.len(), self.width);
        self.meta.push(RowMeta {
            loc,
            fingerprint,
            level,
            is_slots: true,
        });
        self.slots.extend_from_slice(row);
    }

    #[inline]
    pub(crate) fn push_state(&mut self, entry: Entry) {
        self.meta.push(RowMeta {
            loc: entry.loc,
            fingerprint: entry.fingerprint,
            level: entry.level,
            is_slots: false,
        });
        self.states.push(entry.state);
    }

    #[inline]
    pub(crate) fn push_aborted(&mut self, item: AbortedItem) {
        match item {
            AbortedItem::Row {
                loc,
                fingerprint,
                level,
                row,
            } => self.push_row(loc, fingerprint, level, &row),
            AbortedItem::State(entry) => self.push_state(entry),
        }
    }

    pub(crate) fn pop_last(&mut self) -> Option<RowMeta> {
        let meta = self.meta.pop()?;
        if meta.is_slots {
            let new_len = self.slots.len() - self.width;
            self.slots.truncate(new_len);
        } else {
            let _ = self.states.pop();
        }
        Some(meta)
    }

    pub(crate) fn extend_from(&mut self, other: FlatBatch) {
        assert_eq!(self.width, other.width);
        if other.meta.is_empty() {
            return;
        }
        self.meta.extend(other.meta);
        self.slots.extend(other.slots);
        self.states.extend(other.states);
    }

    #[inline]
    pub(crate) fn take_preserving_width(&mut self) -> FlatBatch {
        let width = self.width;
        std::mem::replace(self, FlatBatch::new(width))
    }

    pub(crate) fn write_reserved_trace(&mut self, trace: &TraceLog, base: usize) -> u32 {
        let mut batch_max_lvl = 0u32;
        for (offset, meta) in self.meta.iter_mut().enumerate() {
            let idx = base + offset;
            trace.write_reserved(idx, meta.loc, meta.fingerprint, meta.level);
            meta.loc = idx;
            if meta.level > batch_max_lvl {
                batch_max_lvl = meta.level;
            }
        }
        batch_max_lvl
    }

    pub(crate) fn into_cursor(self) -> FlatBatchCursor {
        FlatBatchCursor {
            batch: self,
            meta_pos: 0,
            slot_pos: 0,
            state_pos: 0,
        }
    }
}

pub(crate) struct FlatBatchCursor {
    batch: FlatBatch,
    meta_pos: usize,
    slot_pos: usize,
    state_pos: usize,
}

impl FlatBatchCursor {
    #[inline]
    pub(crate) fn remaining(&self) -> usize {
        self.batch.meta.len() - self.meta_pos
    }

    pub(crate) fn next_into(&mut self, row_buf: &mut Vec<u64>) -> Option<PoppedItem> {
        let meta = *self.batch.meta.get(self.meta_pos)?;
        self.meta_pos += 1;
        if meta.is_slots {
            let end = self.slot_pos + self.batch.width;
            row_buf.clear();
            row_buf.extend_from_slice(&self.batch.slots[self.slot_pos..end]);
            self.slot_pos = end;
            Some(PoppedItem::Row {
                loc: meta.loc,
                fingerprint: meta.fingerprint,
                level: meta.level,
            })
        } else {
            let state = Arc::clone(&self.batch.states[self.state_pos]);
            self.state_pos += 1;
            Some(PoppedItem::State(Entry {
                state,
                loc: meta.loc,
                fingerprint: meta.fingerprint,
                level: meta.level,
            }))
        }
    }

    pub(crate) fn into_remaining(self) -> FlatBatch {
        FlatBatch {
            width: self.batch.width,
            meta: self.batch.meta[self.meta_pos..].to_vec(),
            slots: self.batch.slots[self.slot_pos..].to_vec(),
            states: self.batch.states[self.state_pos..].to_vec(),
        }
    }
}

struct LevelBucket {
    level: u32,
    meta: VecDeque<RowMeta>,
    slots: VecDeque<u64>,
    states: VecDeque<Arc<StateMut>>,
}

impl LevelBucket {
    fn new(level: u32) -> LevelBucket {
        LevelBucket {
            level,
            meta: VecDeque::new(),
            slots: VecDeque::new(),
            states: VecDeque::new(),
        }
    }

    #[inline]
    fn is_empty(&self) -> bool {
        self.meta.is_empty()
    }

    #[inline]
    fn push_back_state(&mut self, entry: Entry) {
        self.meta.push_back(RowMeta {
            loc: entry.loc,
            fingerprint: entry.fingerprint,
            level: entry.level,
            is_slots: false,
        });
        self.states.push_back(entry.state);
    }

    #[inline]
    fn push_back_row(&mut self, meta: RowMeta, row: &[u64]) {
        self.meta.push_back(meta);
        self.slots.extend(row.iter().copied());
    }

    #[inline]
    fn push_front_state(&mut self, meta: RowMeta, state: Arc<StateMut>) {
        self.meta.push_front(meta);
        self.states.push_front(state);
    }

    #[inline]
    fn push_front_row(&mut self, meta: RowMeta, row: &[u64]) {
        self.meta.push_front(meta);
        for &word in row.iter().rev() {
            self.slots.push_front(word);
        }
    }

    fn extend_batch(&mut self, batch: FlatBatch) {
        self.meta.extend(batch.meta);
        self.slots.extend(batch.slots);
        self.states.extend(batch.states);
    }

    fn push_front_batch(&mut self, batch: FlatBatch) {
        for meta in batch.meta.into_iter().rev() {
            self.meta.push_front(meta);
        }
        for word in batch.slots.into_iter().rev() {
            self.slots.push_front(word);
        }
        for state in batch.states.into_iter().rev() {
            self.states.push_front(state);
        }
    }

    fn pop_batch(&mut self, width: usize, max: usize) -> FlatBatch {
        let mut out = FlatBatch::new(width);
        let mut take_meta = 0usize;
        let mut take_slot_rows = 0usize;
        let mut take_states = 0usize;
        for meta in &self.meta {
            if take_meta >= max {
                break;
            }
            if meta.is_slots {
                take_slot_rows += 1;
            } else {
                take_states += 1;
            }
            take_meta += 1;
        }
        out.meta.extend(self.meta.drain(..take_meta));
        let words = take_slot_rows * width;
        if words > 0 {
            out.slots.reserve(words);
            let (head, tail) = self.slots.as_slices();
            let from_head = words.min(head.len());
            out.slots.extend_from_slice(&head[..from_head]);
            if words > from_head {
                out.slots.extend_from_slice(&tail[..words - from_head]);
            }
            self.slots.drain(..words);
        }
        if take_states > 0 {
            out.states.extend(self.states.drain(..take_states));
        }
        out
    }
}

pub(crate) type FlatLevelPart = (
    u32,
    VecDeque<RowMeta>,
    VecDeque<u64>,
    VecDeque<Arc<StateMut>>,
);

pub(crate) struct FlatRowQueue {
    width: usize,
    buckets: VecDeque<LevelBucket>,
    total_len: usize,
}

impl FlatRowQueue {
    pub(crate) fn new(width: usize) -> FlatRowQueue {
        FlatRowQueue {
            width,
            buckets: VecDeque::new(),
            total_len: 0,
        }
    }

    #[cfg(test)]
    #[inline]
    pub(crate) fn len(&self) -> usize {
        self.total_len
    }

    #[cfg(test)]
    #[inline]
    pub(crate) fn is_empty(&self) -> bool {
        self.total_len == 0
    }

    #[inline]
    pub(crate) fn front_level(&self) -> Option<u32> {
        self.buckets.front().map(|b| b.level)
    }

    fn bucket_mut(&mut self, level: u32) -> &mut LevelBucket {
        if self.buckets.is_empty() {
            self.buckets.push_back(LevelBucket::new(level));
            return self.buckets.back_mut().expect("pushed bucket");
        }
        let back_lvl = self.buckets.back().expect("non-empty").level;
        if level > back_lvl {
            self.buckets.push_back(LevelBucket::new(level));
            return self.buckets.back_mut().expect("pushed bucket");
        }
        if level == back_lvl {
            return self.buckets.back_mut().expect("non-empty");
        }
        let front_lvl = self.buckets.front().expect("non-empty").level;
        if level < front_lvl {
            self.buckets.push_front(LevelBucket::new(level));
            return self.buckets.front_mut().expect("pushed bucket");
        }
        if level == front_lvl {
            return self.buckets.front_mut().expect("non-empty");
        }
        match self.buckets.binary_search_by_key(&level, |b| b.level) {
            Ok(idx) => &mut self.buckets[idx],
            Err(idx) => {
                self.buckets.insert(idx, LevelBucket::new(level));
                &mut self.buckets[idx]
            }
        }
    }

    #[inline]
    pub(crate) fn enqueue_state(&mut self, entry: Entry) {
        let level = entry.level;
        self.bucket_mut(level).push_back_state(entry);
        self.total_len += 1;
    }

    pub(crate) fn enqueue_batch(&mut self, batch: FlatBatch) {
        assert_eq!(batch.width, self.width);
        let Some(first) = batch.first_level() else {
            return;
        };
        self.total_len += batch.len();
        if batch.meta.iter().all(|m| m.level == first) {
            self.bucket_mut(first).extend_batch(batch);
            return;
        }
        let width = self.width;
        let mut slot_pos = 0usize;
        let mut state_pos = 0usize;
        for meta in batch.meta {
            if meta.is_slots {
                let end = slot_pos + width;
                let row = &batch.slots[slot_pos..end];
                self.bucket_mut(meta.level).push_back_row(meta, row);
                slot_pos = end;
            } else {
                let state = Arc::clone(&batch.states[state_pos]);
                state_pos += 1;
                self.bucket_mut(meta.level).push_back_state(Entry {
                    state,
                    loc: meta.loc,
                    fingerprint: meta.fingerprint,
                    level: meta.level,
                });
            }
        }
    }

    pub(crate) fn push_front_batch(&mut self, batch: FlatBatch) {
        assert_eq!(batch.width, self.width);
        let Some(first) = batch.first_level() else {
            return;
        };
        self.total_len += batch.len();
        if batch.meta.iter().all(|m| m.level == first) {
            self.bucket_mut(first).push_front_batch(batch);
            return;
        }
        let width = self.width;
        let mut slot_end = batch.slots.len();
        let mut state_end = batch.states.len();
        for meta in batch.meta.into_iter().rev() {
            if meta.is_slots {
                let start = slot_end - width;
                let row = &batch.slots[start..slot_end];
                self.bucket_mut(meta.level).push_front_row(meta, row);
                slot_end = start;
            } else {
                state_end -= 1;
                let state = Arc::clone(&batch.states[state_end]);
                self.bucket_mut(meta.level).push_front_state(meta, state);
            }
        }
    }

    pub(crate) fn pop_batch(&mut self, max: usize, max_lvl: u32) -> FlatBatch {
        let Some(front) = self.buckets.front_mut() else {
            return FlatBatch::new(self.width);
        };
        if front.level > max_lvl {
            return FlatBatch::new(self.width);
        }
        let out = front.pop_batch(self.width, max);
        self.total_len -= out.len();
        if front.is_empty() {
            let _ = self.buckets.pop_front();
        }
        out
    }

    pub(crate) fn into_level_parts(self) -> Vec<FlatLevelPart> {
        self.buckets
            .into_iter()
            .map(|b| (b.level, b.meta, b.slots, b.states))
            .collect()
    }
}

#[repr(align(128))]
pub(super) struct FlatWorkerQueue {
    pub(super) queue: Mutex<FlatRowQueue>,
    pub(super) front_level: AtomicU32,
}

impl FlatWorkerQueue {
    pub(super) fn new(width: usize) -> FlatWorkerQueue {
        FlatWorkerQueue {
            queue: Mutex::new(FlatRowQueue::new(width)),
            front_level: AtomicU32::new(u32::MAX),
        }
    }

    #[inline]
    pub(super) fn refresh_state(&self, q: &FlatRowQueue) {
        let lvl = q.front_level().unwrap_or(u32::MAX);
        self.front_level.store(lvl, Ordering::SeqCst);
    }
}

#[cfg(test)]
#[path = "flat_queue_tests.rs"]
mod tests;
