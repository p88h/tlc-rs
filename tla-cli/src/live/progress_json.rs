use std::fs::{self, File, OpenOptions};
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};

use tla_msg::telemetry_entities::{EntityKind, EntitySnapshot};

use crate::live::sampler::LiveMetrics;
use crate::llm::json::json_escape;

pub const PROGRESS_SCHEMA: &str = "tlcrs.progress.v1";
pub const MAX_SEGMENT_BYTES: u64 = 2 * 1024 * 1024;
const FULL_SNAPSHOT_THRESHOLD: usize = 64;
const MAX_ENTITIES_JSON_BYTES: usize = 256 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum ProgressTarget {
    #[default]
    Off,
    Stderr,
    File(PathBuf),
    Snapshot(PathBuf),
}

pub fn adaptive_interval_ms(elapsed_ms: u128) -> u128 {
    if elapsed_ms < 30_000 {
        1_000
    } else if elapsed_ms < 300_000 {
        5_000
    } else if elapsed_ms < 3_600_000 {
        15_000
    } else {
        60_000
    }
}

pub fn parse_progress_target(value: Option<&str>, source: &str) -> Result<ProgressTarget, String> {
    match value {
        None | Some("1") | Some("on") | Some("stderr") => Ok(ProgressTarget::Stderr),
        Some("0") | Some("off") => Ok(ProgressTarget::Off),
        Some("stdout") | Some("-") => Err(format!(
            "Error: {source} cannot write to stdout (use 'stderr', '<file>', or 'snapshot:<file>')."
        )),
        Some("") => Err(format!(
            "Error: {source} requires 'stderr', 'off', '<file>', or 'snapshot:<file>'."
        )),
        Some(raw) => {
            if let Some(snap_path) = raw.strip_prefix("snapshot:") {
                if snap_path.is_empty() {
                    return Err(format!("Error: {source} snapshot: requires a file path."));
                }
                Ok(ProgressTarget::Snapshot(PathBuf::from(snap_path)))
            } else {
                Ok(ProgressTarget::File(PathBuf::from(raw)))
            }
        }
    }
}

pub enum ProgressSink {
    Stderr,
    File {
        path: PathBuf,
        writer: BufWriter<File>,
        written: u64,
        seg_bytes: u64,
    },
    Snapshot {
        path: PathBuf,
        seq_tmp: u64,
    },
}

impl ProgressSink {
    pub fn open(target: &ProgressTarget) -> Result<Option<Self>, String> {
        Self::open_with_segment_limit(target, MAX_SEGMENT_BYTES)
    }

    pub fn open_with_segment_limit(
        target: &ProgressTarget,
        seg_bytes: u64,
    ) -> Result<Option<Self>, String> {
        match target {
            ProgressTarget::Off => Ok(None),
            ProgressTarget::Stderr => Ok(Some(ProgressSink::Stderr)),
            ProgressTarget::File(path) => {
                ensure_parent_dir(path)?;
                if fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink()) {
                    return Err(format!(
                        "Error: refusing symlink target for --tlcrs-progress-json '{}'.",
                        path.display()
                    ));
                }
                let file = open_truncated(path)?;
                Ok(Some(ProgressSink::File {
                    path: path.clone(),
                    writer: BufWriter::new(file),
                    written: 0,
                    seg_bytes: seg_bytes.max(1024),
                }))
            }
            ProgressTarget::Snapshot(path) => {
                ensure_parent_dir(path)?;
                if fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink()) {
                    return Err(format!(
                        "Error: refusing symlink target for --tlcrs-progress-json '{}'.",
                        path.display()
                    ));
                }
                Ok(Some(ProgressSink::Snapshot {
                    path: path.clone(),
                    seq_tmp: 0,
                }))
            }
        }
    }

    pub fn emit(
        &mut self,
        seq: u64,
        metrics: &LiveMetrics,
        entities: &EntitySnapshot,
        final_tick: bool,
    ) {
        let line = render_progress_json(seq, metrics, entities, final_tick);
        let bytes = line.len() as u64 + 1;
        match self {
            ProgressSink::Stderr => {
                let mut err = io::stderr().lock();
                let _ = writeln!(err, "{line}");
                let _ = err.flush();
            }
            ProgressSink::File {
                path,
                writer,
                written,
                seg_bytes,
            } => {
                if *written > 0 && written.saturating_add(bytes) > *seg_bytes {
                    let _ = writer.flush();
                    let prev = prev_path(path);
                    let _ = fs::rename(path.as_path(), &prev);
                    if let Ok(file) = open_truncated(path) {
                        *writer = BufWriter::new(file);
                        *written = 0;
                    }
                }
                if writeln!(writer, "{line}").is_ok() {
                    *written = written.saturating_add(bytes);
                    let _ = writer.flush();
                }
            }
            ProgressSink::Snapshot { path, seq_tmp } => {
                *seq_tmp = seq_tmp.saturating_add(1);
                let _ = write_snapshot_no_fsync(path, &line, *seq_tmp);
            }
        }
    }
}

fn ensure_parent_dir(path: &Path) -> Result<(), String> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent).map_err(|e| {
            format!(
                "Error: cannot create directory for --tlcrs-progress-json '{}': {e}",
                path.display()
            )
        })?;
    }
    Ok(())
}

fn open_truncated(path: &Path) -> Result<File, String> {
    OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(path)
        .map_err(|e| {
            format!(
                "Error: cannot open --tlcrs-progress-json file '{}': {e}",
                path.display()
            )
        })
}

fn prev_path(path: &Path) -> PathBuf {
    PathBuf::from(format!("{}.prev.{}", path.display(), std::process::id()))
}

fn write_snapshot_no_fsync(path: &Path, line: &str, seq: u64) -> Result<(), String> {
    if fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink()) {
        return Err(format!("refusing symlink target {}", path.display()));
    }
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let fname = path.file_name().map_or_else(
        || "progress.json".to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    let tmp = parent.join(format!(".{fname}.{}.{seq}.tmp", std::process::id()));
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)
        .map_err(|e| format!("cannot create temp {}: {e}", tmp.display()))?;
    let res = writeln!(f, "{line}").and_then(|()| {
        drop(f);
        fs::rename(&tmp, path)
    });
    res.map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("cannot write {}: {e}", path.display())
    })
}

fn opt_u64_json(val: Option<u64>) -> String {
    match val {
        Some(v) => v.to_string(),
        None => "null".to_string(),
    }
}

fn render_entities_json(seq: u64, entities: &EntitySnapshot, final_tick: bool) -> String {
    let want_all = seq == 1 || final_tick || entities.total_entities <= FULL_SNAPSHOT_THRESHOLD;
    let kinds = [
        EntityKind::Invariant,
        EntityKind::ActionProperty,
        EntityKind::Temporal,
        EntityKind::Deadlock,
        EntityKind::Eval,
    ];
    let mut out = String::from("{");
    let mut first_kind = true;
    let mut omitted_ok = 0usize;
    for kind in kinds {
        let mut group = String::new();
        let mut first_item = true;
        for (k, name, counter) in &entities.entries {
            if *k != kind {
                continue;
            }
            let is_clean = counter.failures == 0 && counter.eval_errors == 0;
            if is_clean && (!want_all || out.len() + group.len() >= MAX_ENTITIES_JSON_BYTES) {
                omitted_ok += 1;
                continue;
            }
            if !first_item {
                group.push(',');
            }
            first_item = false;
            group.push_str(&format!(
                "\"{}\":{{\"status\":\"{}\",\"failures\":{},\"eval_errors\":{},\"first_level\":{},\"last_level\":{}}}",
                json_escape(name),
                counter.status(),
                counter.failures,
                counter.eval_errors,
                opt_u64_json(counter.first_level.map(u64::from)),
                opt_u64_json(counter.last_level.map(u64::from)),
            ));
        }
        if !first_item {
            if !first_kind {
                out.push(',');
            }
            first_kind = false;
            out.push_str(&format!("\"{}\":{{{group}}}", kind.as_str()));
        }
    }
    out.push('}');
    format!(
        "{{\"total_entities\":{},\"total_failures\":{},\"total_eval_errors\":{},\"omitted_ok_entities\":{omitted_ok},\"entities\":{out}}}",
        entities.total_entities, entities.total_failures, entities.total_eval_errors
    )
}

pub fn render_progress_json(
    seq: u64,
    m: &LiveMetrics,
    entities: &EntitySnapshot,
    final_tick: bool,
) -> String {
    let counters = render_entities_json(seq, entities, final_tick);
    format!(
        concat!(
            "{{\"schema\":\"{}\",\"seq\":{},\"final\":{},\"what\":\"{}\",\"signal\":\"{}\",",
            "\"decision\":\"{}\",\"spec\":\"{}\",\"stage\":\"{}\",\"front_level\":{},\"max_level\":{},",
            "\"run_id\":\"{}\",\"elapsed_s\":{},\"stage_s\":{},\"generated\":{},\"distinct\":{},",
            "\"states_s\":{},\"queue\":{},\"d_queue_s\":{},\"novelty_pct\":{},",
            "\"workers_busy\":{},\"workers_total\":{},\"ram_mib\":{},\"ram_cap_mib\":{},",
            "\"b_per_state\":{},\"ram_eta_s\":{},\"queue_eta_s\":{},\"time_left_s\":{},",
            "\"why\":\"{}\",\"counters\":{}}}"
        ),
        PROGRESS_SCHEMA,
        seq,
        if final_tick { "true" } else { "false" },
        json_escape(m.what_code),
        json_escape(m.signal),
        json_escape(m.decision),
        json_escape(&m.spec),
        json_escape(m.stage),
        m.front_level,
        m.max_level,
        json_escape(&m.run_id),
        m.elapsed_s,
        m.stage_s,
        m.generated,
        m.distinct,
        m.states_s,
        m.queue,
        m.d_queue_s,
        m.novelty_pct,
        m.workers_busy,
        m.workers_total,
        m.ram_mib,
        opt_u64_json(m.ram_cap_mib),
        m.b_per_state,
        opt_u64_json(m.ram_eta_s),
        opt_u64_json(m.queue_eta_s),
        opt_u64_json(m.time_left_s),
        json_escape(&m.why_text),
        counters,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use tla_msg::telemetry_entities::EntityTable;

    fn sample_metrics() -> LiveMetrics {
        LiveMetrics {
            what_code: "RUNNING_BFS",
            signal: "STEADY_BOUNDED",
            decision: "KEEP",
            what_text: "running",
            why_text: "ok".to_string(),
            spec: "S".to_string(),
            stage: "bfs",
            front_level: 1,
            max_level: 2,
            run_id: "r1".to_string(),
            elapsed_s: 1,
            stage_s: 1,
            ram_eta_s: None,
            queue_eta_s: None,
            time_left_s: None,
            workers_busy: 1,
            workers_total: 1,
            generated: 10,
            distinct: 5,
            states_s: 10,
            queue: 2,
            d_queue_s: 0,
            novelty_pct: 50,
            ram_mib: 1,
            ram_cap_mib: None,
            b_per_state: 10,
        }
    }

    #[test]
    fn adaptive_intervals_scale_with_elapsed_time() {
        assert_eq!(adaptive_interval_ms(0), 1_000);
        assert_eq!(adaptive_interval_ms(29_999), 1_000);
        assert_eq!(adaptive_interval_ms(30_000), 5_000);
        assert_eq!(adaptive_interval_ms(300_000), 15_000);
        assert_eq!(adaptive_interval_ms(3_600_000), 60_000);
    }

    #[test]
    fn file_sink_rotates_with_per_pid_prev_and_caps_disk() {
        let dir = std::env::temp_dir().join(format!("tlcrs-rot-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("prog.ndjson");
        let mut sink =
            ProgressSink::open_with_segment_limit(&ProgressTarget::File(path.clone()), 1024)
                .unwrap()
                .unwrap();
        let m = sample_metrics();
        let empty = EntityTable::new().snapshot(0, 0);
        for seq in 1..=20 {
            sink.emit(seq, &m, &empty, seq == 20);
        }
        let active_len = fs::metadata(&path).unwrap().len();
        let prev = prev_path(&path);
        let prev_len = fs::metadata(&prev).unwrap().len();
        assert!(active_len <= 1024);
        assert!(prev_len <= 1024);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn intermediate_frames_filter_clean_entities_when_large_and_final_keeps_all() {
        let mut table = EntityTable::new();
        for i in 0..80 {
            table.register(EntityKind::Invariant, &format!("Inv{i:03}"));
        }
        table.record_violation(EntityKind::Invariant, "Inv079", Some(3));
        let snap = table.snapshot(1, 0);
        let mid = render_progress_json(2, &sample_metrics(), &snap, false);
        assert!(mid.contains("\"Inv079\""));
        assert!(!mid.contains("\"Inv000\""));
        let fin = render_progress_json(3, &sample_metrics(), &snap, true);
        assert!(fin.contains("\"Inv000\""));
        assert!(fin.contains("\"Inv079\""));
        assert!(fin.contains("\"total_entities\":80"));
    }
}
