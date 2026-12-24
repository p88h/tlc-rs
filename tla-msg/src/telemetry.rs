use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, AtomicU64, AtomicU8, Ordering};
use std::sync::Mutex;

use crate::telemetry_entities::{EntityKind, EntitySnapshot, EntityTable};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Idle,
    Parse,
    Init,
    Bfs,
    Dfid,
    Simulate,
    Liveness,
    Replay,
    Checkpoint,
    Done,
}

impl Stage {
    pub fn as_str(self) -> &'static str {
        match self {
            Stage::Idle => "idle",
            Stage::Parse => "parse",
            Stage::Init => "init",
            Stage::Bfs => "bfs",
            Stage::Dfid => "dfid",
            Stage::Simulate => "simulate",
            Stage::Liveness => "liveness_scc",
            Stage::Replay => "replay",
            Stage::Checkpoint => "checkpoint",
            Stage::Done => "done",
        }
    }

    fn code(self) -> u8 {
        match self {
            Stage::Idle => 0,
            Stage::Parse => 1,
            Stage::Init => 2,
            Stage::Bfs => 3,
            Stage::Dfid => 4,
            Stage::Simulate => 5,
            Stage::Liveness => 6,
            Stage::Replay => 7,
            Stage::Checkpoint => 8,
            Stage::Done => 9,
        }
    }

    fn from_code(code: u8) -> Stage {
        match code {
            1 => Stage::Parse,
            2 => Stage::Init,
            3 => Stage::Bfs,
            4 => Stage::Dfid,
            5 => Stage::Simulate,
            6 => Stage::Liveness,
            7 => Stage::Replay,
            8 => Stage::Checkpoint,
            9 => Stage::Done,
            _ => Stage::Idle,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Control {
    None,
    Stop,
    Pause,
}

impl Control {
    fn code(self) -> u8 {
        match self {
            Control::None => 0,
            Control::Stop => 1,
            Control::Pause => 2,
        }
    }

    fn from_code(code: u8) -> Control {
        match code {
            1 => Control::Stop,
            2 => Control::Pause,
            _ => Control::None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Snapshot {
    pub stage: Stage,
    pub generated: u64,
    pub distinct: u64,
    pub queue: u64,
    pub front_level: u32,
    pub max_level: u32,
    pub workers_busy: u32,
    pub workers_total: u32,
    pub control: Control,
    pub total_failures: u64,
    pub total_eval_errors: u64,
}

pub struct TelemetryState {
    seq: AtomicU64,
    stage: AtomicU8,
    last_active_stage: AtomicU8,
    generated: AtomicU64,
    distinct: AtomicU64,
    queue: AtomicU64,
    front_level: AtomicU32,
    max_level: AtomicU32,
    workers_busy: AtomicU32,
    workers_total: AtomicU32,
    peak_ram_bytes: AtomicU64,
    total_failures: AtomicU64,
    total_eval_errors: AtomicU64,
    entities: Mutex<EntityTable>,
    control: AtomicU8,
    pause_dir: Mutex<Option<PathBuf>>,
    saved_checkpoint: Mutex<Option<PathBuf>>,
}

impl Default for TelemetryState {
    fn default() -> Self {
        Self::new()
    }
}

impl TelemetryState {
    pub const fn new() -> TelemetryState {
        TelemetryState {
            seq: AtomicU64::new(0),
            stage: AtomicU8::new(0),
            last_active_stage: AtomicU8::new(0),
            generated: AtomicU64::new(0),
            distinct: AtomicU64::new(0),
            queue: AtomicU64::new(0),
            front_level: AtomicU32::new(0),
            max_level: AtomicU32::new(0),
            workers_busy: AtomicU32::new(0),
            workers_total: AtomicU32::new(1),
            peak_ram_bytes: AtomicU64::new(0),
            total_failures: AtomicU64::new(0),
            total_eval_errors: AtomicU64::new(0),
            entities: Mutex::new(EntityTable::new()),
            control: AtomicU8::new(0),
            pause_dir: Mutex::new(None),
            saved_checkpoint: Mutex::new(None),
        }
    }

    pub fn reset(&self) {
        self.seq.fetch_add(1, Ordering::AcqRel);
        self.stage.store(Stage::Idle.code(), Ordering::Relaxed);
        self.last_active_stage
            .store(Stage::Idle.code(), Ordering::Relaxed);
        self.generated.store(0, Ordering::Relaxed);
        self.distinct.store(0, Ordering::Relaxed);
        self.queue.store(0, Ordering::Relaxed);
        self.front_level.store(0, Ordering::Relaxed);
        self.max_level.store(0, Ordering::Relaxed);
        self.workers_busy.store(0, Ordering::Relaxed);
        self.workers_total.store(1, Ordering::Relaxed);
        self.peak_ram_bytes.store(0, Ordering::Relaxed);
        self.control.store(Control::None.code(), Ordering::SeqCst);
        self.seq.fetch_add(1, Ordering::Release);
        {
            let mut guard = self
                .entities
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            guard.clear();
            self.total_failures.store(0, Ordering::Release);
            self.total_eval_errors.store(0, Ordering::Release);
        }
        *self
            .pause_dir
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
        *self
            .saved_checkpoint
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
    }

    pub fn set_stage(&self, stage: Stage) {
        let code = stage.code();
        if stage != Stage::Done && stage != Stage::Idle {
            self.last_active_stage.store(code, Ordering::Release);
        }
        self.stage.store(code, Ordering::Release);
    }

    pub fn last_active_stage(&self) -> Stage {
        Stage::from_code(self.last_active_stage.load(Ordering::Acquire))
    }

    pub fn record_ram(&self, bytes: u64) {
        let _ = self.peak_ram_bytes.fetch_max(bytes, Ordering::Relaxed);
    }

    pub fn peak_ram_bytes(&self) -> u64 {
        self.peak_ram_bytes.load(Ordering::Acquire)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn publish(
        &self,
        generated: u64,
        distinct: u64,
        queue: u64,
        front_level: u32,
        max_level: u32,
        workers_busy: u32,
        workers_total: u32,
    ) {
        self.seq.fetch_add(1, Ordering::AcqRel);
        self.generated.store(generated, Ordering::Relaxed);
        self.distinct.store(distinct, Ordering::Relaxed);
        self.queue.store(queue, Ordering::Relaxed);
        self.front_level.store(front_level, Ordering::Relaxed);
        self.max_level.store(max_level, Ordering::Relaxed);
        self.workers_busy.store(workers_busy, Ordering::Relaxed);
        self.workers_total
            .store(workers_total.max(1), Ordering::Relaxed);
        self.seq.fetch_add(1, Ordering::Release);
    }

    pub fn set_pause_dir(&self, dir: Option<PathBuf>) {
        *self
            .pause_dir
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = dir;
    }

    pub fn take_pause_dir(&self) -> Option<PathBuf> {
        self.pause_dir
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take()
    }

    pub fn record_saved_checkpoint(&self, dir: PathBuf) {
        *self
            .saved_checkpoint
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(dir);
    }

    pub fn saved_checkpoint(&self) -> Option<PathBuf> {
        self.saved_checkpoint
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    pub fn request(&self, control: Control) -> bool {
        self.control
            .compare_exchange(
                Control::None.code(),
                control.code(),
                Ordering::SeqCst,
                Ordering::SeqCst,
            )
            .is_ok()
    }

    pub fn pause_requested(&self) -> bool {
        Control::from_code(self.control.load(Ordering::Acquire)) == Control::Pause
    }

    pub fn snapshot(&self) -> Snapshot {
        for _ in 0..8 {
            let s1 = self.seq.load(Ordering::Acquire);
            if s1 & 1 != 0 {
                std::hint::spin_loop();
                continue;
            }
            let snap = self.read_raw();
            let s2 = self.seq.load(Ordering::Acquire);
            if s1 == s2 {
                return snap;
            }
        }
        self.read_raw()
    }

    fn read_raw(&self) -> Snapshot {
        let total = self.workers_total.load(Ordering::Relaxed).max(1);
        let busy = self.workers_busy.load(Ordering::Relaxed).min(total);
        let gen = self.generated.load(Ordering::Relaxed);
        let dist = self.distinct.load(Ordering::Relaxed).min(gen.max(1));
        let max_lvl = self.max_level.load(Ordering::Relaxed);
        let front_lvl = self.front_level.load(Ordering::Relaxed).min(max_lvl);
        Snapshot {
            stage: Stage::from_code(self.stage.load(Ordering::Acquire)),
            generated: gen,
            distinct: dist,
            queue: self.queue.load(Ordering::Relaxed),
            front_level: front_lvl,
            max_level: max_lvl,
            workers_busy: busy,
            workers_total: total,
            control: Control::from_code(self.control.load(Ordering::Acquire)),
            total_failures: self.total_failures.load(Ordering::Acquire),
            total_eval_errors: self.total_eval_errors.load(Ordering::Acquire),
        }
    }

    pub fn register_entity(&self, kind: EntityKind, name: &str) {
        self.entities
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .register(kind, name);
    }

    pub fn record_entity_violation(&self, kind: EntityKind, name: &str, level: Option<u32>) {
        let mut guard = self
            .entities
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.record_violation(kind, name, level);
        self.total_failures.fetch_add(1, Ordering::Release);
    }

    pub fn record_entity_eval_error(&self, kind: EntityKind, name: &str, level: Option<u32>) {
        let mut guard = self
            .entities
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.record_eval_error(kind, name, level);
        self.total_eval_errors.fetch_add(1, Ordering::Release);
    }

    pub fn total_failures(&self) -> u64 {
        self.total_failures.load(Ordering::Acquire)
    }

    pub fn total_eval_errors(&self) -> u64 {
        self.total_eval_errors.load(Ordering::Acquire)
    }

    pub fn entities_snapshot(&self) -> EntitySnapshot {
        let guard = self
            .entities
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let failures = self.total_failures.load(Ordering::Acquire);
        let eval_errors = self.total_eval_errors.load(Ordering::Acquire);
        guard.snapshot(failures, eval_errors)
    }
}

static STATE: TelemetryState = TelemetryState::new();

pub fn state() -> &'static TelemetryState {
    &STATE
}
