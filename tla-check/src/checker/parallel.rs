use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Weak};

use tla_eval::action::Action;

use crate::store::{AtomicFpShard, OutDegree, RamSlabBudget, SideTable, PARALLEL_FP_SHARDS};

use super::fault::{self, Fault};
use super::liveness::{EvalPlan, EvalScratch, Liveness, PreparedLiveStep};
use super::parallel_expand::{expand, Checks, FlatCounters, FlatShared, FlatWorker};
use super::pool::{
    flush_worker_lines, CachePadded, Shared, WorkerQueue, BATCH, WORKER_STACK_BYTES,
};
use super::{Checker, Entry};

impl Checker {
    pub(super) fn live_threads(&self) -> usize {
        if self.pool > 1 && (self.workers > 1 || self.pool_explicit) {
            crate::threads::clamp_to(self.pool, self.thread_cap)
        } else {
            1
        }
    }

    pub(super) fn search_parallel(&mut self) {
        let threads = crate::threads::clamp_to(self.pool, self.thread_cap);
        let fps: Vec<AtomicFpShard> = (0..PARALLEL_FP_SHARDS)
            .map(|_| AtomicFpShard::new())
            .collect();
        let initial = std::mem::take(&mut self.fps).fingerprints();
        for fingerprint in &initial {
            let _ = fps[AtomicFpShard::shard_index(*fingerprint)].put(*fingerprint);
        }
        let initial_items = self.queue.take_all();
        let initial_level = self.trace.max_level();
        let queue_len = initial_items.len();
        let slab_budget = RamSlabBudget::shared_from_env();
        let slab_side = SideTable::new();
        let queues: Vec<WorkerQueue> = (0..threads)
            .map(|_| WorkerQueue::new(Arc::clone(&slab_budget), Arc::clone(&slab_side)))
            .collect();
        for (i, mut item) in initial_items.into_iter().enumerate() {
            item.state = Arc::new(item.state.unshared_copy());
            let wq = &queues[i % threads];
            let mut q = wq.queue.lock().unwrap_or_else(|e| e.into_inner());
            q.enqueue(item.into_raw());
            wq.refresh_state(&q);
        }
        let flat_counters = Arc::new(FlatCounters::default());
        let flat_plan = self.flat.take();
        let flat_shared = flat_plan
            .as_ref()
            .map(|plan| FlatShared::new(plan, Arc::clone(&flat_counters)));
        let live_plan = self.liveness.as_ref().map(Liveness::plan_unshared_copy);
        let liveness = self.liveness.take().map(Mutex::new);
        let shared = Arc::new(Shared {
            tool: Arc::clone(&self.tool),
            invariants: Arc::clone(&self.invariants),
            implied_actions: Arc::clone(&self.implied_actions),
            check_deadlock: self.check_deadlock,
            seed: self.seed,
            variables: tla_eval::vars::snapshot(),
            model: tla_value::model::snapshot(),
            local_values: tla_eval::modules::snapshot_local_values(),
            queues,
            slab_budget,
            slab_side,
            inflight: CachePadded(AtomicUsize::new(0)),
            waiting: CachePadded(AtomicUsize::new(0)),
            wait_lock: Mutex::new(()),
            available: std::sync::Condvar::new(),
            fps,
            trace: std::mem::take(&mut self.trace),
            generated: CachePadded(AtomicU64::new(0)),
            initial_states: self.initial_states,
            distinct: CachePadded(AtomicU64::new(initial.len() as u64)),
            queue_len: CachePadded(AtomicUsize::new(queue_len)),
            max_level: CachePadded(AtomicU32::new(initial_level)),
            outdegree: Mutex::new(OutDegree::new()),
            coverage_fork: tla_eval::coverage::fork_zeroed(),
            coverage_merged: Mutex::new(Vec::new()),
            liveness,
            live_plan,
            periodic_found: Mutex::new(None),
            lncheck: self.lncheck,
            search_started: self.search_started,
            periodic_started: self.periodic_started,
            fault: Mutex::new(None),
            stop: AtomicBool::new(false),
            warnings: self.warnings,
            flat: flat_shared,
        });
        if std::env::var_os("TLARS_LOCK_STATS").is_some() {
            tla_value::spin::reset_contended();
        }
        let (sender, receiver) = std::sync::mpsc::channel();
        let mut handles = Vec::with_capacity(threads);
        for index in 0..threads {
            let shared_ref = Arc::clone(&shared);
            let weak_shared = Arc::downgrade(&shared);
            let sender = sender.clone();
            let handle = std::thread::Builder::new()
                .name(format!("tla-worker-{index}"))
                .stack_size(WORKER_STACK_BYTES)
                .spawn(move || worker(index, &shared_ref, weak_shared, &sender))
                .expect("criar a thread da busca");
            handles.push(handle);
        }
        drop(sender);
        let mut progress =
            super::summary::ProgressTracker::new(self.initial_states, initial.len() as u64);
        let mut ticks = 0u32;
        let mut msg_ticks = 0u32;
        loop {
            match receiver.recv_timeout(std::time::Duration::from_millis(1)) {
                Ok((stream, text)) => {
                    tla_msg::sink::push_record(stream, &text);
                    msg_ticks = msg_ticks.wrapping_add(1);
                    if msg_ticks.is_multiple_of(256) {
                        shared.tick_main(self.initial_states, threads, &mut progress);
                    }
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                    ticks = ticks.wrapping_add(1);
                    if ticks.is_multiple_of(50) {
                        shared.tick_main(self.initial_states, threads, &mut progress);
                    }
                    if handles.iter().all(|handle| handle.is_finished()) {
                        break;
                    }
                }
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
        for (stream, text) in receiver.try_iter() {
            tla_msg::sink::push_record(stream, &text);
        }
        for handle in handles {
            if let Err(payload) = handle.join() {
                std::panic::resume_unwind(payload);
            }
        }
        if std::env::var_os("TLARS_LOCK_STATS").is_some() {
            eprintln!(
                "tlc-rs lock stats: workers={threads} spin_waits={}",
                tla_value::spin::contended()
            );
        }
        let (fault, periodic_found) = Shared::adopt_into_checker(shared, self, threads);
        if let Some(mut plan) = flat_plan {
            plan.report.flat_states += flat_counters.flat.load(Ordering::Relaxed);
            plan.report.interpreted_states += flat_counters.interpreted.load(Ordering::Relaxed);
            plan.report.outside_layout += flat_counters.outside.load(Ordering::Relaxed);
            plan.report.trapped += flat_counters.trapped.load(Ordering::Relaxed);
            self.flat = Some(plan);
        }
        self.publish();
        if let Some(fault) = fault {
            fault::replay(self, fault);
        } else if let Some((found, elapsed)) = periodic_found {
            if let Err(error) = self.emit_liveness(found, elapsed) {
                self.error_code = crate::report::escaped(&error);
            }
            self.done = true;
        }
    }
}

fn worker(
    worker_id: usize,
    shared: &Shared,
    weak_shared: Weak<Shared>,
    sender: &std::sync::mpsc::Sender<(tla_msg::sink::Stream, String)>,
) {
    tla_eval::vars::install(shared.variables.clone());
    tla_value::model::install(shared.model.clone());
    tla_eval::coverage::install_fork(shared.coverage_fork.clone());
    let tool = shared.tool.worker_copy();
    let invariants: Vec<(Action, String)> = shared
        .invariants
        .iter()
        .map(|(act, name)| (act.unshared_copy(), name.clone()))
        .collect();
    let implied_actions: Vec<(Action, String)> = shared
        .implied_actions
        .iter()
        .map(|(act, name)| (act.unshared_copy(), name.clone()))
        .collect();
    tla_eval::modules::set_fp64(Arc::clone(&tool.fp64));
    tla_msg::sink::set_warnings(shared.warnings);
    tla_eval::modules::install_checker();
    tla_eval::modules::install_local_values(shared.local_values.clone());
    let stop_shared = weak_shared.clone();
    tla_eval::modules::install_stop_provider(Arc::new(move || {
        if let Some(shared) = stop_shared.upgrade() {
            shared.stop.store(true, Ordering::SeqCst);
            let _guard = shared.wait_lock.lock().unwrap_or_else(|e| e.into_inner());
            shared.available.notify_all();
        }
    }));
    tla_eval::modules::install_counts_provider(Arc::new(move || {
        weak_shared
            .upgrade()
            .map(|s| s.snapshot_counts())
            .unwrap_or_default()
    }));
    tla_eval::modules::set_random_seed(shared.seed);
    tla_eval::modules::set_random_worker(true);
    let live_plan = shared.live_plan.as_ref().map(EvalPlan::unshared_copy);
    let mut live_scratch = EvalScratch::default();
    let mut live_multiplier = 1usize;
    let mut local = OutDegree::new();
    let mut flat = shared
        .flat
        .as_ref()
        .map(|template| FlatWorker::new(template, invariants.len()));
    'search: loop {
        if shared.stop.load(Ordering::Acquire) {
            break;
        }
        if tla_msg::limits::stopped() || tla_msg::telemetry::state().pause_requested() {
            if tla_msg::telemetry::state().pause_requested() {
                tla_msg::limits::state().trip(tla_msg::limits::Kind::Pause, 0, 0);
            }
            shared.fail(Fault::Limit);
            break;
        }
        let batch = shared.take(worker_id, BATCH);
        if batch.is_empty() {
            break;
        }
        let mut rest = batch.into_iter();
        let mut local_pending = Vec::new();
        let mut local_live_steps: Vec<PreparedLiveStep> = Vec::new();
        let mut done_since_commit = 0usize;
        let mut generated_since_commit = 0u64;
        while let Some(entry) = rest.next() {
            let live_ctx = live_plan
                .as_ref()
                .map(|plan| (plan, &mut live_scratch, &mut live_multiplier));
            let (pending, added, drop_last_pending, aborted, live_step) = expand(
                shared,
                &tool,
                Checks {
                    invariants: &invariants,
                    implied_actions: &implied_actions,
                },
                entry,
                &mut local,
                flat.as_mut(),
                live_ctx,
            );
            done_since_commit += 1;
            generated_since_commit += added as u64;
            local_pending.extend(pending);
            if let Some(step) = live_step {
                local_live_steps.push(step);
            }
            flush_worker_lines(sender);
            let pause_req = tla_msg::telemetry::state().pause_requested();
            if shared.stop.load(Ordering::Acquire) || pause_req {
                if pause_req {
                    tla_msg::limits::state().trip(tla_msg::limits::Kind::Pause, 0, 0);
                    shared.fail(Fault::Limit);
                }
                let is_pause = Shared::is_pause_stop(pause_req);
                let mut leftover: Vec<Entry> = Vec::new();
                if is_pause {
                    if let Some(unexpanded) = aborted {
                        done_since_commit -= 1;
                        leftover.push(unexpanded);
                    }
                }
                leftover.extend(rest);
                let extra_done = if is_pause { 0 } else { leftover.len() };
                shared.commit_batch(
                    worker_id,
                    local_pending,
                    local_live_steps,
                    done_since_commit + extra_done,
                    generated_since_commit,
                    drop_last_pending,
                );
                if is_pause {
                    shared.requeue_unexpanded(worker_id, leftover);
                }
                break 'search;
            }
            if tla_eval::modules::stop_requested() {
                let _guard = shared.wait_lock.lock().unwrap_or_else(|e| e.into_inner());
                shared.stop.store(true, Ordering::SeqCst);
                shared.available.notify_all();
                drop(_guard);
                shared.commit_batch(
                    worker_id,
                    local_pending,
                    local_live_steps,
                    done_since_commit + rest.len(),
                    generated_since_commit,
                    drop_last_pending,
                );
                break 'search;
            }
            let remaining = rest.len();
            if remaining == 0
                || drop_last_pending
                || local_pending.len() >= BATCH
                || local_live_steps.len() >= BATCH
                || (!local_pending.is_empty()
                    && (shared.waiting.load(Ordering::Relaxed) > 0
                        || shared.queue_len.load(Ordering::Relaxed) < 256))
            {
                shared.commit_batch(
                    worker_id,
                    std::mem::take(&mut local_pending),
                    std::mem::take(&mut local_live_steps),
                    done_since_commit,
                    generated_since_commit,
                    drop_last_pending,
                );
                done_since_commit = 0;
                generated_since_commit = 0;
            }
        }
    }
    if let Some(worker) = flat.as_ref() {
        worker.flush();
    }
    shared.finish_worker(&local, sender);
}
