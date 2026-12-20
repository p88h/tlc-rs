use std::collections::VecDeque;
use std::sync::Arc;

use tla_eval::state::StateMut;

use super::flat_queue::{FlatRowQueue, RowMeta};
use crate::store::{RamSlabBudget, RawQueueEntry, SideTable, SlabQueue};

#[derive(Clone)]
pub(crate) struct Entry {
    pub state: Arc<StateMut>,
    pub loc: usize,
    pub fingerprint: u64,
    pub level: u32,
}

impl Entry {
    #[inline]
    pub(crate) fn into_raw(self) -> RawQueueEntry {
        (self.loc, self.fingerprint, self.level, self.state)
    }

    #[inline]
    pub(crate) fn from_raw(raw: RawQueueEntry) -> Entry {
        Entry {
            loc: raw.0,
            fingerprint: raw.1,
            level: raw.2,
            state: raw.3,
        }
    }
}

struct FlatRows {
    width: usize,
    meta: VecDeque<RowMeta>,
    slots: VecDeque<u64>,
    states: VecDeque<Arc<StateMut>>,
}

pub(crate) struct EntryQueue {
    inner: SlabQueue,
    rows: Option<FlatRows>,
}

pub(crate) enum Taken {
    State(Entry),
    Row {
        loc: usize,
        fingerprint: u64,
        level: u32,
    },
}

impl EntryQueue {
    pub(crate) fn new() -> EntryQueue {
        EntryQueue {
            inner: SlabQueue::default(),
            rows: None,
        }
    }

    pub(crate) fn from_worker_queues(
        queues: Vec<SlabQueue>,
        budget: Arc<RamSlabBudget>,
        side: Arc<SideTable>,
    ) -> EntryQueue {
        let mut combined = SlabQueue::new(budget, side);
        for q in queues {
            combined.absorb(q);
        }
        EntryQueue {
            inner: combined,
            rows: None,
        }
    }

    pub(crate) fn from_flat_queues(width: usize, queues: Vec<FlatRowQueue>) -> EntryQueue {
        let mut parts = Vec::new();
        for q in queues {
            parts.extend(q.into_level_parts());
        }
        parts.sort_by_key(|(level, _, _, _)| *level);
        let mut meta = VecDeque::new();
        let mut slots = VecDeque::new();
        let mut states = VecDeque::new();
        for (_, qm, qs, qst) in parts {
            meta.extend(qm);
            slots.extend(qs);
            states.extend(qst);
        }
        EntryQueue {
            inner: SlabQueue::default(),
            rows: Some(FlatRows {
                width,
                meta,
                slots,
                states,
            }),
        }
    }

    pub(crate) fn adopt_rows(&mut self, width: usize) {
        let mut rows = FlatRows {
            width,
            meta: VecDeque::new(),
            slots: VecDeque::new(),
            states: VecDeque::new(),
        };
        for entry in self.take_all() {
            rows.meta.push_back(RowMeta {
                loc: entry.loc,
                fingerprint: entry.fingerprint,
                level: entry.level,
                is_slots: false,
            });
            rows.states.push_back(entry.state);
        }
        self.rows = Some(rows);
    }

    #[inline]
    pub(crate) fn enqueue_slots(&mut self, loc: usize, fingerprint: u64, level: u32, row: &[u64]) {
        let rows = self.rows.as_mut().expect("the flat rows are adopted");
        debug_assert_eq!(row.len(), rows.width);
        rows.meta.push_back(RowMeta {
            loc,
            fingerprint,
            level,
            is_slots: true,
        });
        rows.slots.extend(row.iter().copied());
    }

    #[inline]
    pub(crate) fn push_front_slots(
        &mut self,
        loc: usize,
        fingerprint: u64,
        level: u32,
        row: &[u64],
    ) {
        let rows = self.rows.as_mut().expect("the flat rows are adopted");
        debug_assert_eq!(row.len(), rows.width);
        rows.meta.push_front(RowMeta {
            loc,
            fingerprint,
            level,
            is_slots: true,
        });
        for &word in row.iter().rev() {
            rows.slots.push_front(word);
        }
    }

    #[inline]
    pub(crate) fn push_front_state(&mut self, entry: Entry) {
        let rows = self.rows.as_mut().expect("the flat rows are adopted");
        rows.meta.push_front(RowMeta {
            loc: entry.loc,
            fingerprint: entry.fingerprint,
            level: entry.level,
            is_slots: false,
        });
        rows.states.push_front(entry.state);
    }

    pub(crate) fn enqueue_slots_batch(
        &mut self,
        base_loc: usize,
        level: u32,
        fps: &[u64],
        flat_rows: &[u64],
    ) {
        let rows = self.rows.as_mut().expect("the flat rows are adopted");
        debug_assert_eq!(flat_rows.len(), fps.len() * rows.width);
        rows.meta.reserve(fps.len());
        for (offset, &fingerprint) in fps.iter().enumerate() {
            rows.meta.push_back(RowMeta {
                loc: base_loc + offset,
                fingerprint,
                level,
                is_slots: true,
            });
        }
        rows.slots.extend(flat_rows.iter().copied());
    }

    pub(crate) fn take_level_batch(
        &mut self,
        max: usize,
        frontier: &mut Vec<u64>,
        parents: &mut Vec<(usize, u64, u32)>,
        encode: impl FnMut(&Entry, &mut Vec<u64>) -> bool,
    ) -> usize {
        frontier.clear();
        parents.clear();
        let Some(level) = self.front_level() else {
            return 0;
        };
        if let Some(rows) = self.rows.as_mut() {
            let mut bulk = 0usize;
            for meta in rows.meta.iter() {
                if bulk >= max || !meta.is_slots || meta.level != level {
                    break;
                }
                parents.push((meta.loc, meta.fingerprint, meta.level));
                bulk += 1;
            }
            if bulk > 0 {
                let words = bulk * rows.width;
                frontier.reserve(words);
                let (head, tail) = rows.slots.as_slices();
                let from_head = words.min(head.len());
                frontier.extend_from_slice(&head[..from_head]);
                if words > from_head {
                    frontier.extend_from_slice(&tail[..words - from_head]);
                }
                rows.meta.drain(..bulk);
                rows.slots.drain(..words);
                if parents.len() >= max || self.front_level() != Some(level) {
                    return parents.len();
                }
            }
        }
        let mut row = Vec::new();
        let mut encode = encode;
        while parents.len() < max && self.front_level() == Some(level) {
            let Some(taken) = self.dequeue_row(&mut row) else {
                break;
            };
            match taken {
                Taken::Row {
                    loc,
                    fingerprint,
                    level,
                } => {
                    frontier.extend_from_slice(&row);
                    parents.push((loc, fingerprint, level));
                }
                Taken::State(entry) => {
                    let start = frontier.len();
                    if !encode(&entry, frontier) {
                        frontier.truncate(start);
                        self.push_front_state(entry);
                        break;
                    }
                    parents.push((entry.loc, entry.fingerprint, entry.level));
                }
            }
        }
        parents.len()
    }

    pub(crate) fn dequeue_row(&mut self, row: &mut Vec<u64>) -> Option<Taken> {
        let Some(rows) = self.rows.as_mut() else {
            return self.dequeue().map(Taken::State);
        };
        let meta = rows.meta.pop_front()?;
        if meta.is_slots {
            row.clear();
            row.extend(rows.slots.drain(..rows.width));
            return Some(Taken::Row {
                loc: meta.loc,
                fingerprint: meta.fingerprint,
                level: meta.level,
            });
        }
        let state = rows.states.pop_front().expect("a state for the state row");
        Some(Taken::State(Entry {
            state,
            loc: meta.loc,
            fingerprint: meta.fingerprint,
            level: meta.level,
        }))
    }

    #[inline]
    pub(crate) fn enqueue(&mut self, entry: Entry) {
        match self.rows.as_mut() {
            Some(rows) => {
                rows.meta.push_back(RowMeta {
                    loc: entry.loc,
                    fingerprint: entry.fingerprint,
                    level: entry.level,
                    is_slots: false,
                });
                rows.states.push_back(entry.state);
            }
            None => self.inner.enqueue(entry.into_raw()),
        }
    }

    #[inline]
    pub(crate) fn dequeue(&mut self) -> Option<Entry> {
        assert!(
            self.rows.is_none(),
            "a flat queue is read through dequeue_row"
        );
        self.inner.dequeue().map(Entry::from_raw)
    }

    #[inline]
    pub(crate) fn len(&self) -> usize {
        match self.rows.as_ref() {
            Some(rows) => rows.meta.len(),
            None => self.inner.len(),
        }
    }

    #[inline]
    pub(crate) fn is_empty(&self) -> bool {
        self.len() == 0
    }

    #[inline]
    pub(crate) fn front_level(&self) -> Option<u32> {
        match self.rows.as_ref() {
            Some(rows) => rows.meta.front().map(|meta| meta.level),
            None => self.inner.front_level(),
        }
    }

    pub(crate) fn collect_locs(&self) -> Vec<usize> {
        match self.rows.as_ref() {
            Some(rows) => rows.meta.iter().map(|meta| meta.loc).collect(),
            None => self.inner.collect_locs(),
        }
    }

    pub(crate) fn take_all(&mut self) -> VecDeque<Entry> {
        assert!(
            self.rows.is_none(),
            "a flat queue is read through dequeue_row"
        );
        self.inner
            .take_all_entries()
            .into_iter()
            .map(Entry::from_raw)
            .collect()
    }
}
