use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use crate::llm::json::json_escape;
use crate::mcp::exec::{scrub_child_env, self_exe};
use crate::mcp::jsonrpc::{parse_json, write_message, Framing, JVal};
use crate::mcp::policy::ToolError;

const MAX_CAPTURE_BYTES: usize = 2 * 1024 * 1024;
const MAX_SNAPSHOT_BYTES: usize = 2 * 1024 * 1024;
const MAX_FAILED_NAMES: usize = 8;
const POLL_INTERVAL: Duration = Duration::from_millis(50);

pub type SharedWriter = Arc<Mutex<Box<dyn Write + Send>>>;

pub struct StreamCtx {
    writer: SharedWriter,
    framing: Framing,
    progress_token_json: Option<String>,
    cancel: Arc<AtomicBool>,
}

impl StreamCtx {
    pub fn new(
        writer: SharedWriter,
        framing: Framing,
        progress_token_json: Option<String>,
        cancel: Arc<AtomicBool>,
    ) -> Self {
        Self {
            writer,
            framing,
            progress_token_json,
            cancel,
        }
    }

    pub fn has_progress_token(&self) -> bool {
        self.progress_token_json.is_some()
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::Acquire)
    }

    pub fn emit_progress(&self, seq: u64, message: &str) {
        let Some(token_json) = &self.progress_token_json else {
            return;
        };
        if self.is_cancelled() {
            return;
        }
        let note = format!(
            "{{\"jsonrpc\":\"2.0\",\"method\":\"notifications/progress\",\"params\":{{\"progressToken\":{token_json},\"progress\":{seq},\"message\":\"{}\"}}}}",
            json_escape(message)
        );
        if let Ok(mut w) = self.writer.lock() {
            if !self.is_cancelled() {
                let _ = write_message(&mut **w, self.framing, &note);
            }
        }
    }

    pub fn write_reply_if_active(&self, payload: &str) {
        if let Ok(mut w) = self.writer.lock() {
            if !self.is_cancelled() {
                let _ = write_message(&mut **w, self.framing, payload);
            }
        }
    }
}

pub enum ExecOutcome {
    Finished(i32, String, String),
    Cancelled,
}

struct ProgressSnapshotReader {
    last_seq: u64,
}

impl ProgressSnapshotReader {
    fn new() -> Self {
        Self { last_seq: 0 }
    }

    fn poll(&mut self, path: &Path, stream: &StreamCtx) {
        let Ok(file) = File::open(path) else {
            return;
        };
        let mut buf = Vec::new();
        if file
            .take(MAX_SNAPSHOT_BYTES as u64)
            .read_to_end(&mut buf)
            .is_err()
        {
            return;
        }
        let Ok(text) = String::from_utf8(buf) else {
            return;
        };
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return;
        }
        let Ok(doc) = parse_json(trimmed) else {
            return;
        };
        if doc.get("schema").and_then(JVal::as_str) != Some("tlcrs.progress.v1") {
            return;
        }
        let Some(seq) = doc
            .get("seq")
            .and_then(JVal::as_i64)
            .and_then(|v| u64::try_from(v).ok())
        else {
            return;
        };
        if seq <= self.last_seq {
            return;
        }
        self.last_seq = seq;
        let msg = format_progress_message(&doc);
        stream.emit_progress(seq, &msg);
    }
}

fn collect_failed_summary(counters: &JVal) -> String {
    let Some(JVal::Obj(kinds)) = counters.get("entities") else {
        return String::new();
    };
    let mut parts = Vec::new();
    for (_, group) in kinds {
        let JVal::Obj(items) = group else {
            continue;
        };
        for (name, stats) in items {
            let failures = stats.get("failures").and_then(JVal::as_i64).unwrap_or(0);
            let eval_errors = stats.get("eval_errors").and_then(JVal::as_i64).unwrap_or(0);
            let total = failures.saturating_add(eval_errors);
            if total > 0 {
                parts.push(format!("{name}:{total}"));
                if parts.len() >= MAX_FAILED_NAMES {
                    return parts.join(",");
                }
            }
        }
    }
    parts.join(",")
}

fn format_progress_message(doc: &JVal) -> String {
    let stage = doc.get("stage").and_then(JVal::as_str).unwrap_or("idle");
    let signal = doc.get("signal").and_then(JVal::as_str).unwrap_or("INIT");
    let decision = doc.get("decision").and_then(JVal::as_str).unwrap_or("KEEP");
    let gen = doc.get("generated").and_then(JVal::as_i64).unwrap_or(0);
    let dist = doc.get("distinct").and_then(JVal::as_i64).unwrap_or(0);
    let queue = doc.get("queue").and_then(JVal::as_i64).unwrap_or(0);
    let rate = doc.get("states_s").and_then(JVal::as_i64).unwrap_or(0);
    let ram = doc.get("ram_mib").and_then(JVal::as_i64).unwrap_or(0);
    let (failures, eval_errors, failed) = match doc.get("counters") {
        Some(c) => (
            c.get("total_failures").and_then(JVal::as_i64).unwrap_or(0),
            c.get("total_eval_errors")
                .and_then(JVal::as_i64)
                .unwrap_or(0),
            collect_failed_summary(c),
        ),
        None => (0, 0, String::new()),
    };
    let mut msg = format!(
        "stage={stage} signal={signal} DECISION={decision} gen={gen} dist={dist} queue={queue} states_s={rate} ram_mib={ram} failures={failures} eval_errors={eval_errors}"
    );
    if !failed.is_empty() {
        msg.push_str(&format!(" failed=[{failed}]"));
    }
    if let Some(why) = doc
        .get("why")
        .and_then(JVal::as_str)
        .filter(|s| !s.is_empty())
    {
        msg.push_str(&format!(" why={why}"));
    }
    msg
}

pub fn exec_sync_streaming(
    args: &[String],
    cwd: Option<&Path>,
    timeout: Duration,
    progress_file: Option<&Path>,
    stream: Option<&StreamCtx>,
) -> Result<ExecOutcome, ToolError> {
    let exe = self_exe()?;
    let mut cmd = Command::new(exe);
    scrub_child_env(&mut cmd);
    if let Some(dir) = cwd {
        if dir.is_dir() {
            cmd.current_dir(dir);
        }
    }
    let mut child = cmd
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| ToolError::Internal(format!("failed to spawn tlc-rs: {e}")))?;

    let mut out_pipe = child
        .stdout
        .take()
        .ok_or_else(|| ToolError::Internal("missing child stdout".to_string()))?;
    let mut err_pipe = child
        .stderr
        .take()
        .ok_or_else(|| ToolError::Internal("missing child stderr".to_string()))?;

    let out_handle = thread::spawn(move || read_capped(&mut out_pipe, MAX_CAPTURE_BYTES));
    let err_handle = thread::spawn(move || read_capped(&mut err_pipe, MAX_CAPTURE_BYTES));
    let mut reader = ProgressSnapshotReader::new();

    let started = Instant::now();
    let status = loop {
        if let Some(ctx) = stream {
            if ctx.is_cancelled() {
                let _ = child.kill();
                let _ = child.wait();
                let _ = out_handle.join();
                let _ = err_handle.join();
                return Ok(ExecOutcome::Cancelled);
            }
            if let Some(path) = progress_file {
                reader.poll(path, ctx);
            }
        }
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) => {
                if started.elapsed() >= timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = out_handle.join();
                    let _ = err_handle.join();
                    return Err(ToolError::Internal(format!(
                        "tlc-rs subprocess exceeded timeout ({}s)",
                        timeout.as_secs()
                    )));
                }
                thread::sleep(POLL_INTERVAL);
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = out_handle.join();
                let _ = err_handle.join();
                return Err(ToolError::Internal(format!(
                    "failed waiting on tlc-rs: {e}"
                )));
            }
        }
    };

    if let (Some(ctx), Some(path)) = (stream, progress_file) {
        if !ctx.is_cancelled() {
            reader.poll(path, ctx);
        }
    }
    let stdout_bytes = out_handle.join().unwrap_or_default();
    let stderr_bytes = err_handle.join().unwrap_or_default();
    let code = status.code().unwrap_or(255);
    let stdout = String::from_utf8_lossy(&stdout_bytes).into_owned();
    let stderr = String::from_utf8_lossy(&stderr_bytes).into_owned();
    Ok(ExecOutcome::Finished(code, stdout, stderr))
}

fn read_capped(pipe: &mut dyn Read, max_bytes: usize) -> Vec<u8> {
    let mut buf = Vec::new();
    let _ = pipe.take(max_bytes as u64).read_to_end(&mut buf);
    let mut sink = [0u8; 4096];
    while let Ok(n) = pipe.read(&mut sink) {
        if n == 0 {
            break;
        }
    }
    buf
}

pub fn extract_decision(tsv: &str) -> Option<&str> {
    for line in tsv.lines() {
        if !line.starts_with("HOW\t") {
            continue;
        }
        if let Some((_, rest)) = line.split_once("DECISION=") {
            let tok = rest.split_whitespace().next().unwrap_or("");
            if !tok.is_empty() {
                return Some(tok);
            }
        }
    }
    None
}
