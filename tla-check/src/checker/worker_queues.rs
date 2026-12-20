use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;

use crate::store::{
    encode_raw_batch_buf, PoppedWork, RamSlabBudget, SideTable, SlabQueue, TraceLog,
};

use super::flat_queue::{AbortedItem, FlatBatch, FlatRowQueue, FlatWorkerQueue};
use super::pool::WorkerQueue;
use super::{Entry, EntryQueue};

pub(super) enum PendingWork {
    Entries(Vec<Entry>),
    Flat(FlatBatch),
}

impl PendingWork {
    pub(super) fn new_entries() -> PendingWork {
        PendingWork::Entries(Vec::new())
    }

    pub(super) fn new_flat(width: usize) -> PendingWork {
        PendingWork::Flat(FlatBatch::new(width))
    }

    #[inline]
    pub(super) fn len(&self) -> usize {
        match self {
            PendingWork::Entries(items) => items.len(),
            PendingWork::Flat(batch) => batch.len(),
        }
    }

    #[inline]
    pub(super) fn is_empty(&self) -> bool {
        self.len() == 0
    }

    #[inline]
    pub(super) fn push_state(&mut self, entry: Entry) {
        match self {
            PendingWork::Entries(items) => items.push(entry),
            PendingWork::Flat(batch) => batch.push_state(entry),
        }
    }

    #[inline]
    pub(super) fn push_row(&mut self, loc: usize, fingerprint: u64, level: u32, row: &[u64]) {
        match self {
            PendingWork::Flat(batch) => batch.push_row(loc, fingerprint, level, row),
            PendingWork::Entries(_) => panic!("slot rows require a flat pending batch"),
        }
    }

    #[inline]
    pub(super) fn push_aborted(&mut self, item: AbortedItem) {
        match (self, item) {
            (PendingWork::Flat(batch), item) => batch.push_aborted(item),
            (PendingWork::Entries(items), AbortedItem::State(entry)) => items.push(entry),
            (PendingWork::Entries(_), AbortedItem::Row { .. }) => {
                panic!("aborted slot row requires a flat pending batch")
            }
        }
    }

    pub(super) fn extend(&mut self, other: PendingWork) {
        match (self, other) {
            (PendingWork::Entries(dst), PendingWork::Entries(src)) => dst.extend(src),
            (PendingWork::Flat(dst), PendingWork::Flat(src)) => dst.extend_from(src),
            _ => panic!("mismatched pending work variants"),
        }
    }

    #[inline]
    pub(super) fn take_empty(&mut self) -> PendingWork {
        match self {
            PendingWork::Entries(items) => PendingWork::Entries(std::mem::take(items)),
            PendingWork::Flat(batch) => PendingWork::Flat(batch.take_preserving_width()),
        }
    }

    pub(super) fn write_reserved_trace(&mut self, trace: &TraceLog, base: usize) -> u32 {
        match self {
            PendingWork::Entries(entries) => {
                let mut batch_max_lvl = 0u32;
                for (offset, item) in entries.iter_mut().enumerate() {
                    let idx = base + offset;
                    trace.write_reserved(idx, item.loc, item.fingerprint, item.level);
                    item.loc = idx;
                    if item.level > batch_max_lvl {
                        batch_max_lvl = item.level;
                    }
                }
                batch_max_lvl
            }
            PendingWork::Flat(batch) => batch.write_reserved_trace(trace, base),
        }
    }

    pub(super) fn pop_last(&mut self) {
        match self {
            PendingWork::Entries(items) => {
                let _ = items.pop();
            }
            PendingWork::Flat(batch) => {
                let _ = batch.pop_last();
            }
        }
    }
}

pub(super) enum PoppedBatch {
    Entries(Vec<Entry>),
    Flat(FlatBatch),
}

impl PoppedBatch {
    #[inline]
    pub(super) fn is_empty(&self) -> bool {
        match self {
            PoppedBatch::Entries(items) => items.is_empty(),
            PoppedBatch::Flat(batch) => batch.is_empty(),
        }
    }
}

pub(super) struct QueueCounters<'a> {
    pub(super) inflight: &'a AtomicUsize,
    pub(super) activity: &'a AtomicU64,
    pub(super) queue_len: &'a AtomicUsize,
}

pub(super) enum WorkerQueues {
    Slab(Vec<WorkerQueue>),
    Flat {
        width: usize,
        queues: Vec<FlatWorkerQueue>,
    },
}

impl WorkerQueues {
    pub(super) fn new_slab(
        threads: usize,
        budget: &Arc<RamSlabBudget>,
        side: &Arc<SideTable>,
    ) -> WorkerQueues {
        WorkerQueues::Slab(
            (0..threads)
                .map(|_| WorkerQueue::new(Arc::clone(budget), Arc::clone(side)))
                .collect(),
        )
    }

    pub(super) fn new_flat(threads: usize, width: usize) -> WorkerQueues {
        WorkerQueues::Flat {
            width,
            queues: (0..threads).map(|_| FlatWorkerQueue::new(width)).collect(),
        }
    }

    pub(super) fn enqueue_initial(&self, idx: usize, entry: Entry) {
        match self {
            WorkerQueues::Slab(queues) => {
                let wq = &queues[idx];
                let mut q = wq.queue.lock().unwrap_or_else(|e| e.into_inner());
                q.enqueue(entry.into_raw());
                wq.refresh_state(&q);
            }
            WorkerQueues::Flat { queues, .. } => {
                let wq = &queues[idx];
                let mut q = wq.queue.lock().unwrap_or_else(|e| e.into_inner());
                q.enqueue_state(entry);
                wq.refresh_state(&q);
            }
        }
    }

    #[inline]
    pub(super) fn len(&self) -> usize {
        match self {
            WorkerQueues::Slab(queues) => queues.len(),
            WorkerQueues::Flat { queues, .. } => queues.len(),
        }
    }

    pub(super) fn min_front_level(&self, order: Ordering) -> u32 {
        let mut min_lvl = u32::MAX;
        match self {
            WorkerQueues::Slab(queues) => {
                for wq in queues {
                    let lvl = wq.front_level.load(order);
                    if lvl < min_lvl {
                        min_lvl = lvl;
                    }
                }
            }
            WorkerQueues::Flat { queues, .. } => {
                for wq in queues {
                    let lvl = wq.front_level.load(order);
                    if lvl < min_lvl {
                        min_lvl = lvl;
                    }
                }
            }
        }
        min_lvl
    }

    pub(super) fn any_ready(&self, order: Ordering) -> bool {
        self.min_front_level(order) < u32::MAX
    }

    pub(super) fn min_active_level(&self, order: Ordering) -> Option<u32> {
        let lvl = self.min_front_level(order);
        (lvl != u32::MAX).then_some(lvl)
    }

    pub(super) fn empty_batch(&self) -> PoppedBatch {
        match self {
            WorkerQueues::Slab(_) => PoppedBatch::Entries(Vec::new()),
            WorkerQueues::Flat { width, .. } => PoppedBatch::Flat(FlatBatch::new(*width)),
        }
    }

    pub(super) fn try_pop_work_from(
        &self,
        idx: usize,
        n: usize,
        max_lvl: u32,
        unshare_direct: bool,
        counters: &QueueCounters<'_>,
    ) -> PoppedBatch {
        match self {
            WorkerQueues::Slab(queues) => {
                let wq = &queues[idx];
                if wq.front_level.load(Ordering::Acquire) > max_lvl {
                    return PoppedBatch::Entries(Vec::new());
                }
                let mut q = wq.queue.lock().unwrap_or_else(|e| e.into_inner());
                let work = q.pop_work(n, max_lvl);
                let count = match &work {
                    PoppedWork::Empty => 0,
                    PoppedWork::Direct(v) => v.len(),
                    PoppedWork::Slab(s, _) => s.count,
                };
                if count > 0 {
                    counters.inflight.fetch_add(count, Ordering::SeqCst);
                    counters.activity.fetch_add(1, Ordering::SeqCst);
                    counters.queue_len.fetch_sub(count, Ordering::SeqCst);
                }
                wq.refresh_state(&q);
                drop(q);
                PoppedBatch::Entries(
                    work.into_entries(unshare_direct)
                        .into_iter()
                        .map(Entry::from_raw)
                        .collect(),
                )
            }
            WorkerQueues::Flat { width, queues } => {
                let wq = &queues[idx];
                if wq.front_level.load(Ordering::Acquire) > max_lvl {
                    return PoppedBatch::Flat(FlatBatch::new(*width));
                }
                let mut q = wq.queue.lock().unwrap_or_else(|e| e.into_inner());
                let batch = q.pop_batch(n, max_lvl);
                let count = batch.len();
                if count > 0 {
                    counters.inflight.fetch_add(count, Ordering::SeqCst);
                    counters.activity.fetch_add(1, Ordering::SeqCst);
                    counters.queue_len.fetch_sub(count, Ordering::SeqCst);
                }
                wq.refresh_state(&q);
                drop(q);
                PoppedBatch::Flat(batch)
            }
        }
    }

    pub(super) fn enqueue_committed(
        &self,
        worker_id: usize,
        pending: PendingWork,
        side: &Arc<SideTable>,
        activity: &AtomicU64,
        queue_len: &AtomicUsize,
    ) -> usize {
        let count = pending.len();
        if count == 0 {
            return 0;
        }
        match (self, pending) {
            (WorkerQueues::Slab(queues), PendingWork::Entries(entries)) => {
                let raw_items: Vec<_> = entries.into_iter().map(Entry::into_raw).collect();
                let wq = &queues[worker_id];
                let first_lvl = raw_items[0].2;
                let cur_front = wq.front_level.load(Ordering::Acquire);
                let can_pre_encode = wq.prefer_encoded.load(Ordering::Relaxed)
                    && (cur_front == u32::MAX || first_lvl >= cur_front)
                    && raw_items.iter().all(|it| it.2 == first_lvl);
                if can_pre_encode {
                    let encoded = encode_raw_batch_buf(&raw_items, side);
                    drop(raw_items);
                    let mut q = wq.queue.lock().unwrap_or_else(|e| e.into_inner());
                    q.enqueue_pre_encoded(first_lvl, count, encoded);
                    queue_len.fetch_add(count, Ordering::SeqCst);
                    activity.fetch_add(1, Ordering::SeqCst);
                    wq.refresh_state(&q);
                } else {
                    let mut q = wq.queue.lock().unwrap_or_else(|e| e.into_inner());
                    q.enqueue_batch(raw_items);
                    queue_len.fetch_add(count, Ordering::SeqCst);
                    activity.fetch_add(1, Ordering::SeqCst);
                    wq.refresh_state(&q);
                }
            }
            (WorkerQueues::Flat { queues, .. }, PendingWork::Flat(batch)) => {
                let wq = &queues[worker_id];
                let mut q = wq.queue.lock().unwrap_or_else(|e| e.into_inner());
                q.enqueue_batch(batch);
                queue_len.fetch_add(count, Ordering::SeqCst);
                activity.fetch_add(1, Ordering::SeqCst);
                wq.refresh_state(&q);
            }
            _ => panic!("mismatched worker queue and pending work"),
        }
        count
    }

    pub(super) fn requeue_unexpanded(
        &self,
        worker_id: usize,
        leftover: PendingWork,
        activity: &AtomicU64,
        queue_len: &AtomicUsize,
    ) -> usize {
        let count = leftover.len();
        if count == 0 {
            return 0;
        }
        match (self, leftover) {
            (WorkerQueues::Slab(queues), PendingWork::Entries(entries)) => {
                let raw_items: Vec<_> = entries.into_iter().map(Entry::into_raw).collect();
                let wq = &queues[worker_id];
                let mut q = wq.queue.lock().unwrap_or_else(|e| e.into_inner());
                q.push_front_batch(raw_items);
                queue_len.fetch_add(count, Ordering::SeqCst);
                activity.fetch_add(1, Ordering::SeqCst);
                wq.refresh_state(&q);
            }
            (WorkerQueues::Flat { queues, .. }, PendingWork::Flat(batch)) => {
                let wq = &queues[worker_id];
                let mut q = wq.queue.lock().unwrap_or_else(|e| e.into_inner());
                q.push_front_batch(batch);
                queue_len.fetch_add(count, Ordering::SeqCst);
                activity.fetch_add(1, Ordering::SeqCst);
                wq.refresh_state(&q);
            }
            _ => panic!("mismatched worker queue and leftover work"),
        }
        count
    }

    pub(super) fn into_entry_queue(
        self,
        budget: Arc<RamSlabBudget>,
        side: Arc<SideTable>,
    ) -> EntryQueue {
        match self {
            WorkerQueues::Slab(queues) => {
                let worker_queues: Vec<SlabQueue> = queues
                    .into_iter()
                    .map(|wq| wq.queue.into_inner().unwrap_or_else(|e| e.into_inner()))
                    .collect();
                EntryQueue::from_worker_queues(worker_queues, budget, side)
            }
            WorkerQueues::Flat { width, queues } => {
                let flat_queues: Vec<FlatRowQueue> = queues
                    .into_iter()
                    .map(|wq| wq.queue.into_inner().unwrap_or_else(|e| e.into_inner()))
                    .collect();
                EntryQueue::from_flat_queues(width, flat_queues)
            }
        }
    }
}
