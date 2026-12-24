use std::fs::{self, File, OpenOptions};
use std::io::{self, BufWriter, Write};
use std::path::PathBuf;

use crate::live::sampler::LiveMetrics;
use crate::llm::json::json_escape;

pub const PROGRESS_SCHEMA: &str = "tlcrs.progress.v1";

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum ProgressTarget {
    #[default]
    Off,
    Stderr,
    File(PathBuf),
}

pub fn parse_progress_target(value: Option<&str>, source: &str) -> Result<ProgressTarget, String> {
    match value {
        None | Some("1") | Some("on") | Some("stderr") => Ok(ProgressTarget::Stderr),
        Some("0") | Some("off") => Ok(ProgressTarget::Off),
        Some("stdout") | Some("-") => Err(format!(
            "Error: {source} cannot write to stdout (use 'stderr' or a file path)."
        )),
        Some("") => Err(format!(
            "Error: {source} requires 'stderr', 'off', or a file path."
        )),
        Some(path) => Ok(ProgressTarget::File(PathBuf::from(path))),
    }
}

pub enum ProgressSink {
    Stderr,
    File(BufWriter<File>),
}

impl ProgressSink {
    pub fn open(target: &ProgressTarget) -> Result<Option<Self>, String> {
        match target {
            ProgressTarget::Off => Ok(None),
            ProgressTarget::Stderr => Ok(Some(ProgressSink::Stderr)),
            ProgressTarget::File(path) => {
                if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
                    fs::create_dir_all(parent).map_err(|e| {
                        format!(
                            "Error: cannot create directory for --tlcrs-progress-json '{}': {e}",
                            path.display()
                        )
                    })?;
                }
                let file = OpenOptions::new()
                    .create(true)
                    .write(true)
                    .truncate(true)
                    .open(path)
                    .map_err(|e| {
                        format!(
                            "Error: cannot open --tlcrs-progress-json file '{}': {e}",
                            path.display()
                        )
                    })?;
                Ok(Some(ProgressSink::File(BufWriter::new(file))))
            }
        }
    }

    pub fn emit(&mut self, seq: u64, metrics: &LiveMetrics, final_tick: bool) {
        let line = render_progress_json(seq, metrics, final_tick);
        match self {
            ProgressSink::Stderr => {
                let mut err = io::stderr().lock();
                let _ = writeln!(err, "{line}");
                let _ = err.flush();
            }
            ProgressSink::File(writer) => {
                let _ = writeln!(writer, "{line}");
                let _ = writer.flush();
            }
        }
    }
}

fn opt_u64_json(val: Option<u64>) -> String {
    match val {
        Some(v) => v.to_string(),
        None => "null".to_string(),
    }
}

pub fn render_progress_json(seq: u64, m: &LiveMetrics, final_tick: bool) -> String {
    format!(
        concat!(
            "{{\"schema\":\"{}\",\"seq\":{},\"final\":{},\"what\":\"{}\",\"signal\":\"{}\",",
            "\"decision\":\"{}\",\"spec\":\"{}\",\"stage\":\"{}\",\"front_level\":{},\"max_level\":{},",
            "\"run_id\":\"{}\",\"elapsed_s\":{},\"stage_s\":{},\"generated\":{},\"distinct\":{},",
            "\"states_s\":{},\"queue\":{},\"d_queue_s\":{},\"novelty_pct\":{},",
            "\"workers_busy\":{},\"workers_total\":{},\"ram_mib\":{},\"ram_cap_mib\":{},",
            "\"b_per_state\":{},\"ram_eta_s\":{},\"queue_eta_s\":{},\"time_left_s\":{},",
            "\"why\":\"{}\"}}"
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
    )
}
