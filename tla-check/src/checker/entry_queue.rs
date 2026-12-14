use std::collections::VecDeque;
use std::sync::Arc;

use tla_eval::state::StateMut;

use crate::store::{RamSlabBudget, RawQueueEntry, SideTable, SlabQueue};

/// Um estado na fila: o estado e a posição dele no traço (o `uid` do `TLCState`).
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

struct RowMeta {
    loc: usize,
    fingerprint: u64,
    level: u32,
    slots: bool,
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
                slots: false,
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
            slots: true,
        });
        rows.slots.extend(row.iter().copied());
    }

    pub(crate) fn dequeue_row(&mut self, row: &mut Vec<u64>) -> Option<Taken> {
        let Some(rows) = self.rows.as_mut() else {
            return self.dequeue().map(Taken::State);
        };
        let meta = rows.meta.pop_front()?;
        if meta.slots {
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
                    slots: false,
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
