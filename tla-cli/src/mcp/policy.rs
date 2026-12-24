use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use crate::history::home::{create_private_dir, Home};
use crate::limits::{parse_duration, parse_size};
use crate::mcp::exec::make_tmp_dir;
use crate::mcp::jsonrpc::JVal;

use std::sync::OnceLock;

const MAX_SPEC_FILE_BYTES: u64 = 16 * 1024 * 1024;
const MAX_DIR_ENTRIES: usize = 4096;
const MAX_SYNC_SECONDS: u64 = 300;
const MAX_ASYNC_SECONDS: u64 = 86_400;
const MAX_WORKERS: i64 = 64;

static FALLBACK_HOME: OnceLock<PathBuf> = OnceLock::new();

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum McpMode {
    Full,
    Stateless,
    Readonly,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpPolicy {
    pub root: Option<PathBuf>,
    pub mode: McpMode,
}

impl Default for McpPolicy {
    fn default() -> Self {
        Self {
            root: None,
            mode: McpMode::Full,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToolError {
    InvalidParams(String),
    Internal(String),
}

pub fn resolve_checked_path(
    raw: &str,
    field: &str,
    policy: &McpPolicy,
) -> Result<PathBuf, ToolError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.contains('\0') {
        return Err(ToolError::InvalidParams(format!(
            "invalid empty or NUL path in '{field}'"
        )));
    }
    if trimmed.starts_with('-') {
        return Err(ToolError::InvalidParams(format!(
            "argument '{field}' must not start with '-'"
        )));
    }
    let path = Path::new(trimmed);
    check_components(path, field)?;

    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else if let Some(root) = &policy.root {
        root.join(path)
    } else {
        let cwd = std::env::current_dir()
            .map_err(|e| ToolError::Internal(format!("cannot resolve current directory: {e}")))?;
        cwd.join(path)
    };
    check_components(&abs, field)?;

    if let Some(root_canon) = &policy.root {
        return constrain_within_root(&abs, root_canon, field);
    }
    Ok(abs)
}

fn check_components(path: &Path, field: &str) -> Result<(), ToolError> {
    for comp in path.components() {
        match comp {
            Component::ParentDir => {
                return Err(ToolError::InvalidParams(format!(
                    "parent traversal '..' is not allowed in '{field}'"
                )));
            }
            Component::Normal(seg) if seg.to_string_lossy().starts_with('-') => {
                return Err(ToolError::InvalidParams(format!(
                    "path component in '{field}' must not start with '-'"
                )));
            }
            _ => {}
        }
    }
    Ok(())
}

pub fn constrain_within_root(
    abs: &Path,
    root_canon: &Path,
    field: &str,
) -> Result<PathBuf, ToolError> {
    let mut cur = abs;
    let mut missing_tail: Vec<OsString> = Vec::new();
    loop {
        match fs::symlink_metadata(cur) {
            Ok(_) => break,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                let Some(name) = cur.file_name() else {
                    return Err(ToolError::InvalidParams(format!(
                        "cannot resolve root ancestor for '{field}'"
                    )));
                };
                if name.to_string_lossy().starts_with('-') {
                    return Err(ToolError::InvalidParams(format!(
                        "path component in '{field}' must not start with '-'"
                    )));
                }
                missing_tail.push(name.to_os_string());
                let Some(parent) = cur.parent() else {
                    return Err(ToolError::InvalidParams(format!(
                        "cannot resolve parent directory for '{field}'"
                    )));
                };
                cur = parent;
            }
            Err(e) => {
                return Err(ToolError::InvalidParams(format!(
                    "cannot inspect '{field}': {e}"
                )));
            }
        }
    }

    let cur_canon = fs::canonicalize(cur).map_err(|_| {
        ToolError::InvalidParams(format!(
            "cannot resolve symlink or path in '{field}' within --tlcrs-mcp-root"
        ))
    })?;
    if !cur_canon.starts_with(root_canon) {
        return Err(ToolError::InvalidParams(format!(
            "path in '{field}' escapes confined --tlcrs-mcp-root"
        )));
    }
    if !missing_tail.is_empty() && !cur_canon.is_dir() {
        return Err(ToolError::InvalidParams(format!(
            "parent of '{field}' is not a directory"
        )));
    }
    let mut resolved = cur_canon;
    for seg in missing_tail.into_iter().rev() {
        resolved.push(seg);
    }
    if !resolved.starts_with(root_canon) {
        return Err(ToolError::InvalidParams(format!(
            "path in '{field}' escapes confined --tlcrs-mcp-root"
        )));
    }
    check_components(&resolved, field)?;
    Ok(resolved)
}

pub fn verify_regular_spec_inputs(
    spec_abs: &Path,
    cfg_abs: Option<&Path>,
    policy: &McpPolicy,
) -> Result<(), ToolError> {
    let tla_path = if spec_abs.extension().and_then(|s| s.to_str()) == Some("tla") {
        spec_abs.to_path_buf()
    } else {
        PathBuf::from(format!("{}.tla", spec_abs.display()))
    };
    check_regular_file_if_exists(&tla_path, "spec", policy)?;
    if let Some(cfg) = cfg_abs {
        let cfg_file = if cfg.extension().and_then(|s| s.to_str()) == Some("cfg") {
            cfg.to_path_buf()
        } else {
            PathBuf::from(format!("{}.cfg", cfg.display()))
        };
        check_regular_file_if_exists(&cfg_file, "config", policy)?;
    }

    if let Some(root_canon) = &policy.root {
        if let Some(spec_dir) = tla_path.parent() {
            let dir_canon = constrain_within_root(spec_dir, root_canon, "spec_dir")?;
            if let Ok(rd) = fs::read_dir(&dir_canon) {
                for (idx, entry_res) in rd.enumerate() {
                    if idx >= MAX_DIR_ENTRIES {
                        return Err(ToolError::InvalidParams(
                            "spec directory exceeds maximum file count (4096)".to_string(),
                        ));
                    }
                    let Ok(entry) = entry_res else {
                        continue;
                    };
                    let p = entry.path();
                    let is_tla_or_cfg = p.extension().and_then(|s| s.to_str()).is_some_and(|e| {
                        e.eq_ignore_ascii_case("tla") || e.eq_ignore_ascii_case("cfg")
                    });
                    if is_tla_or_cfg {
                        let resolved = constrain_within_root(&p, root_canon, "spec_dir_entry")?;
                        ensure_regular_bounded(&resolved, "spec_dir_entry")?;
                    }
                }
            }
        }
    }
    Ok(())
}

fn check_regular_file_if_exists(
    path: &Path,
    field: &str,
    policy: &McpPolicy,
) -> Result<(), ToolError> {
    if let Some(root_canon) = &policy.root {
        let resolved = constrain_within_root(path, root_canon, field)?;
        if fs::symlink_metadata(&resolved).is_ok() {
            ensure_regular_bounded(&resolved, field)?;
        }
    } else if fs::symlink_metadata(path).is_ok() {
        ensure_regular_bounded(path, field)?;
    }
    Ok(())
}

fn ensure_regular_bounded(path: &Path, field: &str) -> Result<(), ToolError> {
    let meta = fs::metadata(path).map_err(|_| {
        ToolError::InvalidParams(format!("cannot read regular file metadata for '{field}'"))
    })?;
    if !meta.file_type().is_file() {
        return Err(ToolError::InvalidParams(format!(
            "'{field}' must be a regular file"
        )));
    }
    if meta.len() > MAX_SPEC_FILE_BYTES {
        return Err(ToolError::InvalidParams(format!(
            "'{field}' exceeds maximum file size (16 MiB)"
        )));
    }
    Ok(())
}

pub fn resolve_mcp_home(explicit: Option<&str>, policy: &McpPolicy) -> Result<PathBuf, ToolError> {
    if let Some(raw) = explicit {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.contains('\0') || trimmed.starts_with('-') {
            return Err(ToolError::InvalidParams(
                "argument 'home' must be a valid absolute path".to_string(),
            ));
        }
        check_components(Path::new(trimmed), "home")?;
        if !Path::new(trimmed).is_absolute() {
            return Err(ToolError::InvalidParams(
                "argument 'home' must be an absolute path".to_string(),
            ));
        }
        reject_if_symlink(Path::new(trimmed), "home")?;
        let checked = if let Some(root_canon) = &policy.root {
            constrain_within_root(Path::new(trimmed), root_canon, "home")?
        } else {
            PathBuf::from(trimmed)
        };
        let home = Home::resolve(Some(&checked.display().to_string()), &|_| None)
            .map_err(ToolError::InvalidParams)?;
        home.create().map_err(ToolError::Internal)?;
        verify_home_subdirs(home.root(), policy.root.as_deref())?;
        return Ok(home.root().to_path_buf());
    }
    if let Some(root_canon) = &policy.root {
        let scoped = root_canon.join(".tlcrs-mcp-home");
        reject_if_symlink(&scoped, "home")?;
        let checked = constrain_within_root(&scoped, root_canon, "home")?;
        create_private_dir(&checked).map_err(ToolError::Internal)?;
        let home = Home::resolve(Some(&checked.display().to_string()), &|_| None)
            .map_err(ToolError::Internal)?;
        home.create().map_err(ToolError::Internal)?;
        verify_home_subdirs(&checked, Some(root_canon))?;
        return Ok(checked);
    }
    if let Ok(home) = Home::resolve(None, &|k| std::env::var(k).ok()) {
        home.create().map_err(ToolError::Internal)?;
        return Ok(home.root().to_path_buf());
    }
    let root = match FALLBACK_HOME.get() {
        Some(existing) => existing.clone(),
        None => {
            let created = make_tmp_dir("home")?;
            let _ = FALLBACK_HOME.set(created.clone());
            FALLBACK_HOME.get().cloned().unwrap_or(created)
        }
    };
    let home =
        Home::resolve(Some(&root.display().to_string()), &|_| None).map_err(ToolError::Internal)?;
    home.create().map_err(ToolError::Internal)?;
    Ok(root)
}

fn reject_if_symlink(path: &Path, field: &str) -> Result<(), ToolError> {
    if let Ok(meta) = fs::symlink_metadata(path) {
        if meta.file_type().is_symlink() {
            return Err(ToolError::InvalidParams(format!(
                "'{field}' must not be a symbolic link"
            )));
        }
    }
    Ok(())
}

fn verify_home_subdirs(home_root: &Path, root_canon: Option<&Path>) -> Result<(), ToolError> {
    for sub in ["incoming", "runs"] {
        let p = home_root.join(sub);
        reject_if_symlink(&p, "home")?;
        if let Some(rc) = root_canon {
            let _ = constrain_within_root(&p, rc, "home")?;
        }
    }
    Ok(())
}

pub fn validate_run_id(raw: &str) -> Result<&str, ToolError> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.starts_with('-')
        || trimmed.starts_with('.')
        || trimmed.contains("..")
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains('\0')
        || !trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(ToolError::InvalidParams(format!(
            "invalid run_id '{trimmed}'"
        )));
    }
    Ok(trimmed)
}

pub fn auto_workers_for_load(active_runs: usize) -> i64 {
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get()) as i64;
    let share = (cores / active_runs.max(1) as i64).max(1);
    share.clamp(1, MAX_WORKERS)
}

pub fn parse_workers(args: &JVal) -> Result<i64, ToolError> {
    parse_workers_for_load(args, 1)
}

pub fn parse_workers_for_load(args: &JVal, active_runs: usize) -> Result<i64, ToolError> {
    let Some(val) = args.get("workers") else {
        return Ok(auto_workers_for_load(active_runs));
    };
    if matches!(val, JVal::Null) {
        return Ok(auto_workers_for_load(active_runs));
    }
    if let Some(s) = val.as_str() {
        if s.trim().eq_ignore_ascii_case("auto") {
            return Ok(auto_workers_for_load(active_runs));
        }
        return Err(ToolError::InvalidParams(
            "workers must be an integer between 1 and 64 or 'auto'".to_string(),
        ));
    }
    let w = val.as_i64().ok_or_else(|| {
        ToolError::InvalidParams("workers must be an integer between 1 and 64".to_string())
    })?;
    if !(1..=MAX_WORKERS).contains(&w) {
        return Err(ToolError::InvalidParams(format!(
            "workers must be between 1 and {MAX_WORKERS} (got {w})"
        )));
    }
    Ok(w)
}

pub fn parse_max_time(args: &JVal, async_run: bool) -> Result<(&str, u64), ToolError> {
    let raw = args
        .get("max_time")
        .and_then(JVal::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("60s");
    if raw.starts_with('-') {
        return Err(ToolError::InvalidParams(
            "max_time must not start with '-'".to_string(),
        ));
    }
    let secs = parse_duration(raw).ok_or_else(|| {
        ToolError::InvalidParams(format!(
            "invalid max_time '{raw}' (expected e.g. 30s, 2m, 1h)"
        ))
    })?;
    let cap = if async_run {
        MAX_ASYNC_SECONDS
    } else {
        MAX_SYNC_SECONDS
    };
    if secs > cap {
        return Err(ToolError::InvalidParams(format!(
            "max_time '{raw}' exceeds maximum allowed ({cap}s) for this execution mode"
        )));
    }
    Ok((raw, secs))
}

pub fn parse_max_memory(raw: &str) -> Result<&str, ToolError> {
    let trimmed = raw.trim();
    if trimmed.starts_with('-') || parse_size(trimmed).is_none() {
        return Err(ToolError::InvalidParams(format!(
            "invalid max_memory '{trimmed}' (expected e.g. 512MiB, 2GiB)"
        )));
    }
    Ok(trimmed)
}
