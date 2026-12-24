use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use tla_eval::action::Action;
use tla_eval::tool::Tool;

use crate::store::{
    AtomicFpShard, FingerprintSet, OutDegree, RamSlabBudget, SideTable, SlabQueue, TraceLog,
};

use super::fault::Fault;
use super::liveness::{EvalPlan, Liveness, PreparedLiveStep};
use super::worker_queues::{PendingWork, PoppedBatch, QueueCounters, WorkerQueues};
use super::Checker;

pub(super) type PeriodicFound = tla_value::error::VResult<(crate::liveness::Counterexample, u64)>;

pub(super) fn flush_worker_lines(
    sender: &std::sync::mpsc::Sender<(tla_msg::sink::Stream, String)>,
) {
    for (stream, text) in tla_msg::sink::take_records() {
        let _ = sender.send((stream, text));
    }
}

pub(super) const WORKER_STACK_BYTES: usize = 512 * 1024 * 1024;
pub(super) const BATCH: usize = 128;

#[repr(align(128))]
pub(super) struct CachePadded<T>(pub(super) T);

impl<T> std::ops::Deref for CachePadded<T> {
    type Target = T;

    #[inline]
    fn deref(&self) -> &T {
        &self.0
    }
}

#[repr(align(128))]
pub(super) struct WorkerQueue {
    pub(super) queue: Mutex<SlabQueue>,
    pub(super) front_level: AtomicU32,
    pub(super) prefer_encoded: AtomicBool,
}

impl WorkerQueue {
    pub(super) fn new(budget: Arc<RamSlabBudget>, side: Arc<SideTable>) -> WorkerQueue {
        WorkerQueue {
            queue: Mutex::new(SlabQueue::new(budget, side)),
            front_level: AtomicU32::new(u32::MAX),
            prefer_encoded: AtomicBool::new(false),
        }
    }

    #[inline]
    pub(super) fn refresh_state(&self, q: &SlabQueue) {
        let lvl = q.front_level().unwrap_or(u32::MAX);
        self.prefer_encoded
            .store(q.prefers_encoded(), Ordering::Relaxed);
        self.front_level.store(lvl, Ordering::SeqCst);
    }
}

pub(super) struct Shared {
    pub(super) tool: Tool,
    pub(super) invariants: Arc<Vec<(Action, String)>>,
    pub(super) implied_actions: Arc<Vec<(Action, String)>>,
    pub(super) check_deadlock: bool,
    pub(super) seed: i64,
    pub(super) variables: tla_eval::vars::Variables,
    pub(super) model: tla_value::model::Snapshot,
    pub(super) local_values: Vec<Option<tla_value::Value>>,
    pub(super) queues: WorkerQueues,
    pub(super) slab_budget: Arc<RamSlabBudget>,
    pub(super) slab_side: Arc<SideTable>,
    pub(super) inflight: CachePadded<AtomicUsize>,
    pub(super) activity: CachePadded<AtomicU64>,
    pub(super) waiting: CachePadded<AtomicUsize>,
    pub(super) wait_lock: Mutex<()>,
    pub(super) available: std::sync::Condvar,
    pub(super) fps: Vec<AtomicFpShard>,
    pub(super) trace: TraceLog,
    pub(super) generated: CachePadded<AtomicU64>,
    pub(super) initial_states: u64,
    pub(super) distinct: CachePadded<AtomicU64>,
    pub(super) queue_len: CachePadded<AtomicUsize>,
    pub(super) max_level: CachePadded<AtomicU32>,
    pub(super) outdegree: Mutex<OutDegree>,
    pub(super) coverage_fork: Option<tla_eval::coverage::Fork>,
    pub(super) coverage_merged: Mutex<Vec<tla_eval::coverage::Counts>>,
    pub(super) liveness: Option<Mutex<Liveness>>,
    pub(super) live_plan: Option<EvalPlan>,
    pub(super) periodic_found: Mutex<Option<PeriodicFound>>,
    pub(super) lncheck: crate::run::LnCheck,
    pub(super) search_started: std::time::Instant,
    pub(super) periodic_started: std::time::Instant,
    pub(super) fault: Mutex<Option<Fault>>,
    pub(super) stop: AtomicBool,
    pub(super) user_stop: AtomicBool,
    pub(super) warnings: bool,
    pub(super) level_exact: bool,
    pub(super) busy: Box<[CachePadded<AtomicU32>]>,
    pub(super) flat: Option<super::parallel_expand::FlatShared>,
}

impl Shared {
    pub(super) fn fail(&self, fault: Fault) {
        let _guard = self.wait_lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut slot = self.fault.lock().unwrap_or_else(|e| e.into_inner());
        if slot.is_none() {
            *slot = Some(fault);
        }
        self.stop.store(true, Ordering::SeqCst);
        self.available.notify_all();
    }

    pub(super) fn finish_worker(
        &self,
        local: &OutDegree,
        sender: &std::sync::mpsc::Sender<(tla_msg::sink::Stream, String)>,
    ) {
        self.outdegree
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .merge(local);
        if let Some(counts) = tla_eval::coverage::take_counts() {
            self.coverage_merged
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push(counts);
        }
        tla_eval::modules::set_current_state(None);
        flush_worker_lines(sender);
        tla_eval::modules::remove_checker();
    }

    #[inline]
    pub(super) fn blocked_below(&self, worker_id: usize, level: u32) -> bool {
        if !self.level_exact {
            return false;
        }
        self.busy
            .iter()
            .enumerate()
            .any(|(id, b)| id != worker_id && b.load(Ordering::SeqCst) < level)
    }

    #[inline]
    pub(super) fn ready_for(&self, worker_id: usize) -> bool {
        if !self.level_exact {
            return self.queues.any_ready(Ordering::SeqCst);
        }
        let min_lvl = self.queues.min_front_level(Ordering::SeqCst);
        min_lvl < u32::MAX && !self.blocked_below(worker_id, min_lvl)
    }

    #[inline]
    pub(super) fn release_level(&self, worker_id: usize) {
        if !self.level_exact {
            return;
        }
        let held = self.busy[worker_id].swap(u32::MAX, Ordering::SeqCst);
        if held != u32::MAX && self.waiting.load(Ordering::SeqCst) > 0 {
            let _guard = self.wait_lock.lock().unwrap_or_else(|e| e.into_inner());
            self.available.notify_all();
        }
    }

    pub(super) fn take(&self, worker_id: usize, n: usize) -> PoppedBatch {
        let count = self.queues.len();
        self.release_level(worker_id);
        loop {
            if self.stop.load(Ordering::Acquire) {
                return self.queues.empty_batch();
            }
            let min_lvl = self.queues.min_front_level(if self.level_exact {
                Ordering::SeqCst
            } else {
                Ordering::Acquire
            });
            if min_lvl < u32::MAX && !self.blocked_below(worker_id, min_lvl) {
                if self.level_exact {
                    self.busy[worker_id].store(min_lvl, Ordering::SeqCst);
                }
                let counters = QueueCounters {
                    inflight: &self.inflight,
                    activity: &self.activity,
                    queue_len: &self.queue_len,
                };
                let own = self
                    .queues
                    .try_pop_work_from(worker_id, n, min_lvl, false, &counters);
                if !own.is_empty() {
                    return own;
                }
                for offset in 1..count {
                    let peer = (worker_id + offset) % count;
                    let stolen = self
                        .queues
                        .try_pop_work_from(peer, n, min_lvl, true, &counters);
                    if !stolen.is_empty() {
                        return stolen;
                    }
                }
                self.release_level(worker_id);
                if self.level_exact
                    && self.queues.min_front_level(Ordering::Acquire) != min_lvl
                    && self.ready_for(worker_id)
                {
                    continue;
                }
            }
            let mut guard = self.wait_lock.lock().unwrap_or_else(|e| e.into_inner());
            if self.stop.load(Ordering::SeqCst) {
                return self.queues.empty_batch();
            }
            self.waiting.fetch_add(1, Ordering::SeqCst);
            let e1 = self.activity.load(Ordering::SeqCst);
            if self.ready_for(worker_id) {
                self.waiting.fetch_sub(1, Ordering::SeqCst);
                continue;
            }
            if self.inflight.load(Ordering::SeqCst) == 0
                && self.queue_len.load(Ordering::SeqCst) == 0
                && !self.queues.any_ready(Ordering::SeqCst)
                && self.activity.load(Ordering::SeqCst) == e1
            {
                self.waiting.fetch_sub(1, Ordering::SeqCst);
                self.stop.store(true, Ordering::SeqCst);
                self.available.notify_all();
                return self.queues.empty_batch();
            }
            guard = self
                .available
                .wait(guard)
                .unwrap_or_else(|e| e.into_inner());
            self.waiting.fetch_sub(1, Ordering::SeqCst);
            drop(guard);
        }
    }

    #[inline]
    pub(super) fn put(&self, fingerprint: u64) -> bool {
        let shard = AtomicFpShard::shard_index(fingerprint);
        self.fps[shard].put(fingerprint)
    }

    pub(super) fn commit_batch(
        &self,
        worker_id: usize,
        mut pending: PendingWork,
        live_steps: Vec<PreparedLiveStep>,
        done: usize,
        generated: u64,
        drop_last: bool,
    ) {
        if generated > 0 {
            self.generated.fetch_add(generated, Ordering::Relaxed);
        }
        if pending.is_empty() && done == 0 && live_steps.is_empty() {
            return;
        }
        if !live_steps.is_empty() {
            if let Some(live) = &self.liveness {
                live.lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .record_prepared_batch(live_steps);
            }
        }
        let unseen_total = pending.len();
        if unseen_total > 0 {
            self.distinct
                .fetch_add(unseen_total as u64, Ordering::Relaxed);
            let base = self.trace.reserve_batch(unseen_total);
            let batch_max_lvl = pending.write_reserved_trace(&self.trace, base);
            self.trace.note_max_level(batch_max_lvl);
            if drop_last {
                pending.pop_last();
            }
        }
        let count = self.queues.enqueue_committed(
            worker_id,
            pending,
            &self.slab_side,
            &self.activity,
            &self.queue_len,
        );
        let prev_inflight = if done > 0 {
            self.inflight.fetch_sub(done, Ordering::SeqCst)
        } else {
            self.inflight.load(Ordering::SeqCst)
        };
        let now_zero = done > 0 && prev_inflight == done;
        let blocked_by_self = self.level_exact
            && !now_zero
            && self.busy[worker_id].load(Ordering::Relaxed) != u32::MAX;
        if now_zero || (count > 0 && !blocked_by_self && self.waiting.load(Ordering::SeqCst) > 0) {
            let _guard = self.wait_lock.lock().unwrap_or_else(|e| e.into_inner());
            self.available.notify_all();
        }
    }

    pub(super) fn requeue_unexpanded(&self, worker_id: usize, leftover: PendingWork) {
        let count =
            self.queues
                .requeue_unexpanded(worker_id, leftover, &self.activity, &self.queue_len);
        if count == 0 {
            return;
        }
        let prev = self.inflight.fetch_sub(count, Ordering::SeqCst);
        if prev == count || self.waiting.load(Ordering::SeqCst) > 0 {
            let _guard = self.wait_lock.lock().unwrap_or_else(|e| e.into_inner());
            self.available.notify_all();
        }
    }

    #[inline]
    pub(super) fn snapshot_counts(&self) -> tla_eval::modules::Counts {
        tla_eval::modules::Counts {
            diameter: i64::from(self.max_level.load(Ordering::Relaxed)),
            distinct: self.distinct.load(Ordering::Relaxed) as i64,
            queue: self.queue_len.load(Ordering::Relaxed) as i64,
            initial: self.initial_states as i64,
            generated: (self.initial_states + self.generated.load(Ordering::Relaxed)) as i64,
        }
    }

    pub(super) fn is_pause_stop(pause_req: bool) -> bool {
        pause_req
            || tla_msg::limits::state()
                .hit()
                .is_some_and(|h| h.kind == tla_msg::limits::Kind::Pause)
    }

    pub(super) fn tick_main(
        &self,
        initial_states: u64,
        threads: usize,
        progress: &mut super::summary::ProgressTracker,
    ) {
        self.publish_telemetry(initial_states, threads);
        let depth = self.max_level.load(Ordering::Relaxed).max(1);
        let gen = initial_states + self.generated.load(Ordering::Relaxed);
        let dist = self.distinct.load(Ordering::Relaxed);
        let queue = self.queue_len.load(Ordering::Relaxed) as u64;
        progress.maybe_report(depth, gen, dist, queue);
        if self.lncheck == crate::run::LnCheck::Default && !self.stop.load(Ordering::Relaxed) {
            if let Some(live_mutex) = &self.liveness {
                let mut live = live_mutex.lock().unwrap_or_else(|e| e.into_inner());
                if live.is_periodic_due(self.periodic_started) {
                    let checked = live.maybe_check(
                        &self.tool,
                        self.search_started,
                        self.periodic_started,
                        threads,
                    );
                    if let Some(found) = checked.transpose() {
                        drop(live);
                        let _guard = self.wait_lock.lock().unwrap_or_else(|e| e.into_inner());
                        let mut slot = self
                            .periodic_found
                            .lock()
                            .unwrap_or_else(|e| e.into_inner());
                        if slot.is_none() {
                            *slot = Some(found);
                        }
                        self.stop.store(true, Ordering::SeqCst);
                        self.available.notify_all();
                    }
                }
            }
        }
    }

    pub(super) fn publish_telemetry(&self, initial_states: u64, threads: usize) {
        let max_level = self.max_level.load(Ordering::Relaxed);
        let front_level = self
            .queues
            .min_active_level(Ordering::Relaxed)
            .unwrap_or(max_level);
        let waiting = self.waiting.load(Ordering::Relaxed).min(threads);
        tla_msg::telemetry::state().publish(
            initial_states + self.generated.load(Ordering::Relaxed),
            self.distinct.load(Ordering::Relaxed),
            self.queue_len.load(Ordering::Relaxed) as u64,
            front_level,
            max_level,
            (threads - waiting) as u32,
            threads as u32,
        );
    }

    pub(super) fn merge_fps_owned(mut fps: Vec<AtomicFpShard>, threads: usize) -> FingerprintSet {
        let workers = threads.max(1);
        let chunk_len = fps.len().div_ceil(workers).max(1);
        let mut partial: Vec<Vec<(Vec<u64>, i64)>> = Vec::with_capacity(workers);
        std::thread::scope(|scope| {
            let mut handles = Vec::new();
            for chunk in fps.chunks_mut(chunk_len) {
                handles.push(scope.spawn(move || {
                    let mut out = Vec::with_capacity(chunk.len());
                    for shard in chunk {
                        out.push(shard.finalize_and_free());
                    }
                    out
                }));
            }
            for h in handles {
                partial.push(h.join().expect("finalize fp shards"));
            }
        });
        drop(fps);
        let mut shards = Vec::with_capacity(partial.iter().map(Vec::len).sum());
        let mut min_dist = i64::MAX;
        let mut total_len = 0usize;
        let mut prev_high: Option<(u64, u64)> = None;
        for group in partial {
            for (vec, shard_min) in group {
                if shard_min < min_dist {
                    min_dist = shard_min;
                }
                if let (Some(&first), Some(&last)) = (vec.first(), vec.last()) {
                    let half = first >> 63;
                    if let Some((p_half, p_last)) = prev_high {
                        if p_half == half {
                            let gap = (first - p_last) as i64;
                            if gap < min_dist {
                                min_dist = gap;
                            }
                        }
                    }
                    prev_high = Some((half, last));
                }
                total_len += vec.len();
                shards.push(vec);
            }
        }
        FingerprintSet::from_sorted_shards(shards, min_dist, total_len)
    }

    pub(super) fn adopt_into_checker(
        shared: Arc<Shared>,
        checker: &mut Checker,
        threads: usize,
    ) -> (Option<Fault>, Option<PeriodicFound>) {
        let mut owned = Arc::into_inner(shared).expect("worker threads joined");
        checker.queue = owned
            .queues
            .into_entry_queue(owned.slab_budget, owned.slab_side);
        checker.trace = owned.trace;
        checker.fps = Shared::merge_fps_owned(owned.fps, threads);
        checker.generated = owned.generated.load(Ordering::Acquire);
        checker.run_max_level = owned.max_level.load(Ordering::Acquire);
        checker.outdegree = owned
            .outdegree
            .into_inner()
            .unwrap_or_else(|e| e.into_inner());
        checker.liveness = owned
            .liveness
            .map(|m| m.into_inner().unwrap_or_else(|e| e.into_inner()));
        let cov_batches = owned
            .coverage_merged
            .into_inner()
            .unwrap_or_else(|e| e.into_inner());
        tla_eval::coverage::merge_counts(&cov_batches);
        let fault = owned
            .fault
            .get_mut()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        let periodic = owned
            .periodic_found
            .get_mut()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        if owned.user_stop.load(Ordering::Acquire) {
            tla_eval::modules::request_stop();
        }
        (fault, periodic)
    }
}
