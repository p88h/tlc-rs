use std::collections::HashSet;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::history::id::{is_hash, is_run_id};
use crate::mcp::policy::ToolError;

const MAX_CAPTURE_BYTES: usize = 2 * 1024 * 1024;
const MAX_ASYNC_RUNS: usize = 8;

const SCRUBBED_ENV: &[&str] = &[
    "TLA_LIBRARY",
    "TLCRS_HISTORY",
    "TLCRS_HOME",
    "TLCRS_LLM",
    "TLCRS_EXPLAIN",
    "TLCRS_REPORT_HTML",
    "TLCRS_TRACE_JSON",
    "TLCRS_MERMAID",
    "TLCRS_DUMP_MERMAID",
    "TLCRS_DUMP_MERMAID_MAX",
    "TLCRS_TRANSLATE",
    "TLCRS_ACTION_PARAMS",
    "TLCRS_EXT",
    "TLCRS_CHECK_MACHINE_CLOSURE",
    "TLCRS_PROGRESS_JSON",
];

static MCP_TMP_SEQ: AtomicU64 = AtomicU64::new(0);
static ACTIVE_ASYNC: AtomicUsize = AtomicUsize::new(0);
static ACTIVE_CHECKS: AtomicUsize = AtomicUsize::new(0);

pub struct ActiveCheckGuard {
    load: usize,
}

impl ActiveCheckGuard {
    pub fn acquire() -> Self {
        let load = ACTIVE_CHECKS.fetch_add(1, Ordering::AcqRel) + 1;
        Self { load }
    }

    pub fn load(&self) -> usize {
        self.load
    }
}

impl Drop for ActiveCheckGuard {
    fn drop(&mut self) {
        ACTIVE_CHECKS.fetch_sub(1, Ordering::AcqRel);
    }
}

pub struct AsyncSlot;

impl AsyncSlot {
    pub fn acquire() -> Result<Self, ToolError> {
        loop {
            let cur = ACTIVE_ASYNC.load(Ordering::Relaxed);
            if cur >= MAX_ASYNC_RUNS {
                return Err(ToolError::InvalidParams(format!(
                    "too many concurrent async runs (max {MAX_ASYNC_RUNS}); pause or stop an active run first"
                )));
            }
            if ACTIVE_ASYNC
                .compare_exchange(cur, cur + 1, Ordering::AcqRel, Ordering::Relaxed)
                .is_ok()
            {
                return Ok(Self);
            }
        }
    }
}

impl Drop for AsyncSlot {
    fn drop(&mut self) {
        ACTIVE_ASYNC.fetch_sub(1, Ordering::AcqRel);
    }
}

pub fn self_exe() -> Result<PathBuf, ToolError> {
    std::env::current_exe()
        .map_err(|e| ToolError::Internal(format!("cannot resolve tlc-rs binary: {e}")))
}

pub fn scrub_child_env(cmd: &mut Command) {
    for key in SCRUBBED_ENV {
        cmd.env_remove(key);
    }
}

pub fn exec_sync(
    args: &[String],
    cwd: Option<&Path>,
    timeout: Duration,
) -> Result<(i32, String, String), ToolError> {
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

    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) => {
                if started.elapsed() >= timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(ToolError::Internal(format!(
                        "tlc-rs subprocess exceeded timeout ({}s)",
                        timeout.as_secs()
                    )));
                }
                thread::sleep(Duration::from_millis(10));
            }
            Err(e) => {
                return Err(ToolError::Internal(format!(
                    "failed waiting on tlc-rs: {e}"
                )))
            }
        }
    };

    let stdout_bytes = out_handle.join().unwrap_or_default();
    let stderr_bytes = err_handle.join().unwrap_or_default();
    let code = status.code().unwrap_or(255);
    let stdout = String::from_utf8_lossy(&stdout_bytes).into_owned();
    let stderr = String::from_utf8_lossy(&stderr_bytes).into_owned();
    Ok((code, stdout, stderr))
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

pub struct TempDirGuard(pub PathBuf);

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub fn make_tmp_guard(prefix: &str) -> Result<TempDirGuard, ToolError> {
    make_tmp_dir(prefix).map(TempDirGuard)
}

pub fn make_home_metadir(home: &Path) -> Result<PathBuf, ToolError> {
    let base = home.join("metadirs");
    fs::create_dir_all(&base)
        .map_err(|e| ToolError::Internal(format!("cannot create {}: {e}", base.display())))?;
    let pid = std::process::id();
    for attempt in 0..32u32 {
        let seq = MCP_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let nonce = random_u64() ^ ((attempt as u64) << 32);
        let dir = base.join(format!("meta-{pid}-{seq}-{nonce:016x}"));
        if fs::create_dir(&dir).is_ok() {
            return Ok(dir);
        }
    }
    Err(ToolError::Internal(
        "failed to create exclusive async metadir".to_string(),
    ))
}

pub fn make_tmp_dir(prefix: &str) -> Result<PathBuf, ToolError> {
    let base = std::env::temp_dir();
    let pid = std::process::id();
    for attempt in 0..32u32 {
        let seq = MCP_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let nonce = random_u64() ^ ((attempt as u64) << 32);
        let dir = base.join(format!("tlcrs-mcp-{prefix}-{pid}-{seq}-{nonce:016x}"));
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        if builder.create(&dir).is_ok() {
            return Ok(dir);
        }
    }
    Err(ToolError::Internal(
        "failed to create exclusive 0700 temporary directory".to_string(),
    ))
}

fn random_u64() -> u64 {
    if let Ok(mut f) = File::open("/dev/urandom") {
        let mut bytes = [0u8; 8];
        if f.read_exact(&mut bytes).is_ok() {
            return u64::from_ne_bytes(bytes);
        }
    }
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos() as u64);
    nanos.wrapping_mul(0x9E37_79B9_7F4A_7C15)
}

pub fn snapshot_run_ids(home: &Path) -> HashSet<String> {
    let mut set = HashSet::new();
    for name in list_dir_names(&home.join("incoming")) {
        if is_run_id(&name) {
            set.insert(name);
        }
    }
    for hash in list_dir_names(&home.join("runs")) {
        if is_hash(&hash) {
            for name in list_dir_names(&home.join("runs").join(&hash)) {
                if is_run_id(&name) {
                    set.insert(name);
                }
            }
        }
    }
    set
}

pub fn poll_child_run_id(home: &Path, pid: u32, before: &HashSet<String>) -> String {
    let pid_str = pid.to_string();
    let pid_prefix = format!("{pid_str}-");
    for _ in 0..50 {
        let current = snapshot_run_ids(home);
        for cand in current {
            if before.contains(&cand) {
                continue;
            }
            if let Some((_, rest)) = cand.split_once("Z-") {
                if rest == pid_str || rest.starts_with(&pid_prefix) {
                    return cand;
                }
            }
        }
        thread::sleep(Duration::from_millis(20));
    }
    String::new()
}

fn list_dir_names(dir: &Path) -> Vec<String> {
    let Ok(rd) = fs::read_dir(dir) else {
        return Vec::new();
    };
    rd.filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect()
}
