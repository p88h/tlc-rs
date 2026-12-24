pub mod hud;
pub mod progress_json;
pub mod sampler;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use tla_msg::limits::{Kind, LimitState, Settings};
use tla_msg::telemetry::{self, Control};

use crate::llm::write_atomic;
use progress_json::{ProgressSink, ProgressTarget};
use sampler::{render_live_5w2h, Sampler};

pub const LIVE_FILE: &str = "live.tsv";
pub const SUMMARY_FILE: &str = "summary.tsv";
pub const CONTROL_FILE: &str = "control.cmd";
pub const CHECKPOINT_DIR: &str = "checkpoint";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlAction {
    Stop,
    Pause,
}

impl ControlAction {
    pub fn as_str(self) -> &'static str {
        match self {
            ControlAction::Stop => "stop",
            ControlAction::Pause => "pause",
        }
    }

    pub fn parse(text: &str) -> Option<ControlAction> {
        match text.trim() {
            "stop" => Some(ControlAction::Stop),
            "pause" => Some(ControlAction::Pause),
            _ => None,
        }
    }
}

pub fn send_control(run_dir: &Path, action: ControlAction) -> Result<(), String> {
    write_atomic(
        &run_dir.join(CONTROL_FILE),
        &format!("{}\n", action.as_str()),
    )
}

pub fn poll_control(run_dir: &Path) -> Option<ControlAction> {
    let path = run_dir.join(CONTROL_FILE);
    let text = fs::read_to_string(&path).ok()?;
    let _ = fs::remove_file(&path);
    ControlAction::parse(&text)
}

pub fn open_progress(target: Option<&ProgressTarget>) -> Result<Option<ProgressSink>, String> {
    match target {
        Some(t) => ProgressSink::open(t),
        None => Ok(None),
    }
}

pub fn build_tracker(
    run_dir: Option<PathBuf>,
    run_id: Option<String>,
    spec: String,
    limits: Settings,
    progress: Option<ProgressSink>,
) -> Option<LiveTracker> {
    if run_dir.is_none() && progress.is_none() {
        return None;
    }
    Some(LiveTracker::new_with_progress(
        run_dir,
        spec,
        run_id.unwrap_or_else(|| "live".to_string()),
        limits,
        progress,
    ))
}

pub struct LiveTracker {
    run_dir: Option<PathBuf>,
    progress: Option<ProgressSink>,
    progress_seq: u64,
    sampler: Sampler,
    last_written_ms: Option<u128>,
    last_progress_ms: Option<u128>,
    last_progress_sig: Option<(&'static str, &'static str, &'static str, u64, u64)>,
}

impl LiveTracker {
    pub fn new(run_dir: PathBuf, spec: String, run_id: String, limits: Settings) -> Self {
        Self::new_with_progress(Some(run_dir), spec, run_id, limits, None)
    }

    pub fn new_with_progress(
        run_dir: Option<PathBuf>,
        spec: String,
        run_id: String,
        limits: Settings,
        progress: Option<ProgressSink>,
    ) -> Self {
        Self {
            run_dir,
            progress,
            progress_seq: 0,
            sampler: Sampler::new(spec, run_id, limits),
            last_written_ms: None,
            last_progress_ms: None,
            last_progress_sig: None,
        }
    }

    pub fn tick(&mut self, state: &LimitState, started: Instant, ram_bytes: u64) {
        let elapsed_ms = started.elapsed().as_millis();
        if let Some(run_dir) = &self.run_dir {
            if let Some(action) = poll_control(run_dir) {
                let elapsed_s = (elapsed_ms / 1_000) as u64;
                match action {
                    ControlAction::Stop => {
                        telemetry::state().request(Control::Stop);
                        state.trip(Kind::Client, 0, elapsed_s);
                    }
                    ControlAction::Pause => {
                        if !state.stopped() {
                            telemetry::state().set_pause_dir(Some(run_dir.join(CHECKPOINT_DIR)));
                            telemetry::state().request(Control::Pause);
                        }
                    }
                }
            }
        }
        let due = self
            .last_written_ms
            .is_none_or(|prev| elapsed_ms.saturating_sub(prev) >= 250);
        if due {
            let snap = telemetry::state().snapshot();
            let metrics = self.sampler.observe(elapsed_ms, snap, ram_bytes);
            if let Some(run_dir) = &self.run_dir {
                let _ = write_atomic(&run_dir.join(LIVE_FILE), &render_live_5w2h(&metrics));
            }
            if let Some(progress) = self.progress.as_mut() {
                let sig = (
                    metrics.stage,
                    metrics.signal,
                    metrics.decision,
                    snap.total_failures,
                    snap.total_eval_errors,
                );
                let interval = progress_json::adaptive_interval_ms(elapsed_ms);
                let emit_due = self.last_progress_sig != Some(sig)
                    || self
                        .last_progress_ms
                        .is_none_or(|prev| elapsed_ms.saturating_sub(prev) >= interval);
                if emit_due {
                    let entities = telemetry::state().entities_snapshot();
                    self.progress_seq = self.progress_seq.saturating_add(1);
                    progress.emit(self.progress_seq, &metrics, &entities, false);
                    self.last_progress_ms = Some(elapsed_ms);
                    self.last_progress_sig = Some(sig);
                }
            }
            self.last_written_ms = Some(elapsed_ms);
        }
    }

    pub fn finish(&mut self, started: Instant, ram_bytes: u64) {
        let Some(progress) = self.progress.as_mut() else {
            return;
        };
        let elapsed_ms = started.elapsed().as_millis();
        let snap = telemetry::state().snapshot();
        let metrics = self.sampler.observe(elapsed_ms, snap, ram_bytes);
        let entities = telemetry::state().entities_snapshot();
        self.progress_seq = self.progress_seq.saturating_add(1);
        progress.emit(self.progress_seq, &metrics, &entities, true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tla_msg::telemetry::{Snapshot, Stage};

    #[test]
    fn sampler_classifies_converging_and_renders_5w2h() {
        let mut sampler = Sampler::new(
            "Mutex".to_string(),
            "20261205T201000Z-77".to_string(),
            Settings::default(),
        );
        let _ = sampler.observe(
            0,
            Snapshot {
                stage: Stage::Bfs,
                generated: 1_000,
                distinct: 800,
                queue: 500,
                front_level: 4,
                max_level: 5,
                workers_busy: 4,
                workers_total: 4,
                control: Control::None,
                total_failures: 0,
                total_eval_errors: 0,
            },
            16 * 1024 * 1024,
        );
        let m = sampler.observe(
            5_000,
            Snapshot {
                stage: Stage::Bfs,
                generated: 11_000,
                distinct: 1_000,
                queue: 100,
                front_level: 8,
                max_level: 9,
                workers_busy: 4,
                workers_total: 4,
                control: Control::None,
                total_failures: 0,
                total_eval_errors: 0,
            },
            18 * 1024 * 1024,
        );
        assert_eq!(m.signal, "CONVERGING");
        assert_eq!(m.decision, "KEEP");
        let text = render_live_5w2h(&m);
        assert!(text.contains("WHAT\tRUNNING_BFS\tsignal=CONVERGING\tproof=no\t"));
        assert!(text.contains("HOW\tDECISION=KEEP\t"));
        let hud_text = hud::render_hud(&text);
        assert!(hud_text.contains("DECISION=KEEP"));
    }
}
