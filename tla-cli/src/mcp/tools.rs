use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use crate::llm::json::{json_escape, render_trace_json};
use crate::llm::mermaid::render_mermaid;
use crate::llm::parse::{self, RunContext};
use crate::llm::render::render_5w2h;
use crate::llm::Captured;
use crate::mcp::exec::{
    exec_sync, make_home_metadir, make_tmp_guard, poll_child_run_id, scrub_child_env, self_exe,
    snapshot_run_ids, AsyncSlot,
};
use crate::mcp::jsonrpc::{parse_json, JVal};
use crate::mcp::policy::{
    parse_max_memory, parse_max_time, parse_workers, resolve_checked_path, resolve_mcp_home,
    validate_run_id, verify_regular_spec_inputs, McpMode, McpPolicy, ToolError,
};

const FAST_SUBCMD_TIMEOUT: Duration = Duration::from_secs(15);

pub fn tools_list_json() -> &'static str {
    concat!(
        "{\"tools\":[",
        "{\"name\":\"tlcrs_sany_check\",",
        "\"description\":\"Validate TLA+ module and .cfg syntax and semantics in milliseconds without JVM (proof=no).\",",
        "\"inputSchema\":{\"type\":\"object\",\"properties\":{",
        "\"spec\":{\"type\":\"string\",\"description\":\"Path to <Spec>.tla\"},",
        "\"config\":{\"type\":\"string\",\"description\":\"Optional path to <Cfg>.cfg\"}",
        "},\"required\":[\"spec\"]}},",
        "{\"name\":\"tlcrs_pcal_translate\",",
        "\"description\":\"Translate PlusCal (--algorithm) to TLA+ or check CRC-32 drift without JVM.\",",
        "\"inputSchema\":{\"type\":\"object\",\"properties\":{",
        "\"spec\":{\"type\":\"string\",\"description\":\"Path to <Spec>.tla\"},",
        "\"check_only\":{\"type\":\"boolean\",\"description\":\"Check translation checksum without modifying disk\"}",
        "},\"required\":[\"spec\"]}},",
        "{\"name\":\"tlcrs_check_run\",",
        "\"description\":\"Run bounded TLC model checking returning ASD-STE100 5W2H, tlcrs.trace.v1 JSON, and Mermaid stateDiagram-v2.\",",
        "\"inputSchema\":{\"type\":\"object\",\"properties\":{",
        "\"spec\":{\"type\":\"string\",\"description\":\"Path to <Spec>.tla\"},",
        "\"config\":{\"type\":\"string\",\"description\":\"Optional path to <Cfg>.cfg\"},",
        "\"translate_pcal\":{\"type\":\"boolean\",\"description\":\"Translate PlusCal before checking\"},",
        "\"action_params\":{\"type\":\"boolean\",\"description\":\"Show action parameter values in trace headers (Step(p1))\"},",
        "\"workers\":{\"type\":\"integer\",\"description\":\"Worker count (1..64; omit for automatic multi-core CPU parallelism)\"},",
        "\"max_time\":{\"type\":\"string\",\"description\":\"Wall-clock limit (default 60s, max 300s sync / 24h async)\"},",
        "\"max_memory\":{\"type\":\"string\",\"description\":\"Memory limit (e.g. 2GiB)\"},",
        "\"coverage\":{\"type\":\"boolean\",\"description\":\"Enable dead-action vacuity detection (default true)\"},",
        "\"recover_from\":{\"type\":\"string\",\"description\":\"Checkpoint directory for lossless resume\"},",
        "\"async_run\":{\"type\":\"boolean\",\"description\":\"Launch in background and return run_id for tlcrs_runs_query\"},",
        "\"home\":{\"type\":\"string\",\"description\":\"Optional absolute --tlcrs-home directory\"}",
        "},\"required\":[\"spec\"]}},",
        "{\"name\":\"tlcrs_runs_query\",",
        "\"description\":\"Query 250ms live 5W2H telemetry and DECISION (KEEP|PAUSE|STOP|STOP_OR_PAUSE) for an active or saved run.\",",
        "\"inputSchema\":{\"type\":\"object\",\"properties\":{",
        "\"run_id\":{\"type\":\"string\",\"description\":\"Optional run ID\"},",
        "\"home\":{\"type\":\"string\",\"description\":\"Optional absolute --tlcrs-home directory\"}",
        "}}},",
        "{\"name\":\"tlcrs_runs_control\",",
        "\"description\":\"Send cooperative pause (atomic checkpoint) or stop, or list runs.\",",
        "\"inputSchema\":{\"type\":\"object\",\"properties\":{",
        "\"action\":{\"type\":\"string\",\"description\":\"pause, stop, or list\"},",
        "\"run_id\":{\"type\":\"string\",\"description\":\"Optional run ID\"},",
        "\"home\":{\"type\":\"string\",\"description\":\"Optional absolute --tlcrs-home directory\"}",
        "},\"required\":[\"action\"]}}",
        "]}"
    )
}

pub fn call_tool(
    name: &str,
    args: Option<&JVal>,
    policy: &McpPolicy,
) -> Result<(String, bool), ToolError> {
    let empty = JVal::Obj(Vec::new());
    let args = match args {
        None | Some(JVal::Null) => &empty,
        Some(obj) if obj.is_object() => obj,
        Some(_) => {
            return Err(ToolError::InvalidParams(
                "tools/call 'arguments' must be a JSON object".to_string(),
            ))
        }
    };
    match name {
        "tlcrs_sany_check" => run_sany(args, policy),
        "tlcrs_pcal_translate" => run_pcal(args, policy),
        "tlcrs_check_run" => run_check(args, policy),
        "tlcrs_runs_query" => run_query(args, policy),
        "tlcrs_runs_control" => run_control(args, policy),
        _ => Err(ToolError::InvalidParams(format!("unknown tool: {name}"))),
    }
}

fn req_str<'a>(args: &'a JVal, key: &str) -> Result<&'a str, ToolError> {
    args.get(key)
        .and_then(JVal::as_str)
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| {
            ToolError::InvalidParams(format!("missing required string argument '{key}'"))
        })
}

fn opt_str<'a>(args: &'a JVal, key: &str) -> Option<&'a str> {
    args.get(key)
        .and_then(JVal::as_str)
        .filter(|s| !s.trim().is_empty())
}

fn run_sany(args: &JVal, policy: &McpPolicy) -> Result<(String, bool), ToolError> {
    let spec_abs = resolve_checked_path(req_str(args, "spec")?, "spec", policy)?;
    let cfg_abs = match opt_str(args, "config") {
        Some(c) => Some(resolve_checked_path(c, "config", policy)?),
        None => None,
    };
    verify_regular_spec_inputs(&spec_abs, cfg_abs.as_deref(), policy)?;
    let mut cmd_args = vec!["--tlcrs-sany".to_string(), "--tlcrs-llm=stdout".to_string()];
    if let Some(cfg) = &cfg_abs {
        cmd_args.push("-config".to_string());
        cmd_args.push(cfg.display().to_string());
    }
    cmd_args.push(spec_abs.display().to_string());
    let (code, stdout, stderr) = exec_sync(&cmd_args, policy.root.as_deref(), FAST_SUBCMD_TIMEOUT)?;
    let deps_json = crate::sany_cmd::render::extract_deps_json(&stdout);
    let body = format!(
        "{{\"tool\":\"tlcrs_sany_check\",\"exit\":{code},\"ok\":{},{deps_json},\"report_5w2h\":\"{}\",\"stderr\":\"{}\"}}",
        if code == 0 { "true" } else { "false" },
        json_escape(stdout.trim_end()),
        json_escape(stderr.trim_end())
    );
    Ok((body, code != 0))
}

fn run_pcal(args: &JVal, policy: &McpPolicy) -> Result<(String, bool), ToolError> {
    let check_only = args
        .get("check_only")
        .and_then(JVal::as_bool)
        .unwrap_or(false);
    if policy.mode == McpMode::Readonly && !check_only {
        return Err(ToolError::InvalidParams(
            "in-place PlusCal translation is disabled in readonly MCP mode; set check_only=true"
                .to_string(),
        ));
    }
    let spec_abs = resolve_checked_path(req_str(args, "spec")?, "spec", policy)?;
    verify_regular_spec_inputs(&spec_abs, None, policy)?;
    let mut cmd_args = vec!["--tlcrs-pcal".to_string(), "--tlcrs-llm=stdout".to_string()];
    if check_only {
        cmd_args.push("--check".to_string());
    }
    cmd_args.push(spec_abs.display().to_string());
    let (code, stdout, stderr) = exec_sync(&cmd_args, policy.root.as_deref(), FAST_SUBCMD_TIMEOUT)?;
    let body = format!(
        "{{\"tool\":\"tlcrs_pcal_translate\",\"exit\":{code},\"ok\":{},\"report_5w2h\":\"{}\",\"stderr\":\"{}\"}}",
        if code == 0 { "true" } else { "false" },
        json_escape(stdout.trim_end()),
        json_escape(stderr.trim_end())
    );
    Ok((body, code != 0))
}

fn run_check(args: &JVal, policy: &McpPolicy) -> Result<(String, bool), ToolError> {
    let async_run = args
        .get("async_run")
        .and_then(JVal::as_bool)
        .unwrap_or(false);
    let translate_pcal = args
        .get("translate_pcal")
        .and_then(JVal::as_bool)
        .unwrap_or(false);
    if policy.mode != McpMode::Full
        && (async_run || opt_str(args, "home").is_some() || opt_str(args, "recover_from").is_some())
    {
        return Err(ToolError::InvalidParams(
            "async_run, home, and recover_from are disabled in stateless/readonly MCP mode"
                .to_string(),
        ));
    }
    if policy.mode == McpMode::Readonly && translate_pcal {
        return Err(ToolError::InvalidParams(
            "translate_pcal modifies disk and is disabled in readonly MCP mode".to_string(),
        ));
    }

    let spec_abs = resolve_checked_path(req_str(args, "spec")?, "spec", policy)?;
    let cfg_abs = match opt_str(args, "config") {
        Some(c) => Some(resolve_checked_path(c, "config", policy)?),
        None => None,
    };
    let rec_abs = match opt_str(args, "recover_from") {
        Some(r) => Some(resolve_checked_path(r, "recover_from", policy)?),
        None => None,
    };
    verify_regular_spec_inputs(&spec_abs, cfg_abs.as_deref(), policy)?;

    let coverage = args.get("coverage").and_then(JVal::as_bool).unwrap_or(true);
    let workers = parse_workers(args)?;
    let (max_time, max_secs) = parse_max_time(args, async_run)?;
    let max_mem = match opt_str(args, "max_memory") {
        Some(m) => Some(parse_max_memory(m)?),
        None => None,
    };

    if async_run {
        return spawn_async_check(
            args,
            policy,
            &spec_abs,
            cfg_abs.as_deref(),
            rec_abs.as_deref(),
            translate_pcal,
            coverage,
            workers,
            max_time,
            max_mem,
        );
    }

    let explicit_home = match opt_str(args, "home") {
        Some(h) => Some(resolve_mcp_home(Some(h), policy)?),
        None => None,
    };

    let mut cmd_args = vec![
        "--tlcrs-max-time".to_string(),
        max_time.to_string(),
        "-workers".to_string(),
        workers.to_string(),
    ];
    if let Some(home) = &explicit_home {
        cmd_args.push("--tlcrs-history".to_string());
        cmd_args.push("--tlcrs-home".to_string());
        cmd_args.push(home.display().to_string());
    } else {
        cmd_args.push("--tlcrs-history=off".to_string());
    }
    if let Some(mem) = max_mem {
        cmd_args.push("--tlcrs-max-memory".to_string());
        cmd_args.push(mem.to_string());
    }
    if translate_pcal {
        cmd_args.push("--tlcrs-translate".to_string());
    }
    if args.get("action_params").and_then(JVal::as_bool) == Some(true) {
        cmd_args.push("--tlcrs-action-params".to_string());
    }
    if coverage && rec_abs.is_none() {
        cmd_args.push("-coverage".to_string());
        cmd_args.push("1".to_string());
    }
    let tmp_meta = if rec_abs.is_none() {
        Some(make_tmp_guard("meta")?)
    } else {
        None
    };
    if let Some(rec) = &rec_abs {
        cmd_args.push("-recover".to_string());
        cmd_args.push(rec.display().to_string());
    } else if let Some(guard) = &tmp_meta {
        cmd_args.push("-metadir".to_string());
        cmd_args.push(guard.0.display().to_string());
    }
    if let Some(cfg) = &cfg_abs {
        cmd_args.push("-config".to_string());
        cmd_args.push(cfg.display().to_string());
    }
    cmd_args.push(spec_abs.display().to_string());

    let started = Instant::now();
    let (code, stdout, stderr) = exec_sync(
        &cmd_args,
        policy.root.as_deref(),
        Duration::from_secs(max_secs + 15),
    )?;
    let elapsed_ms = started.elapsed().as_millis();
    let digest = build_in_memory_digest(
        &spec_abs,
        cfg_abs.as_deref(),
        workers as usize,
        elapsed_ms,
        code,
        &stdout,
        &stderr,
    );
    let tsv = render_5w2h(&digest);
    let trace_raw = render_trace_json(&digest);
    let trace_trimmed = trace_raw.trim();
    let trace_embed = if parse_json(trace_trimmed).is_ok() {
        trace_trimmed
    } else {
        "null"
    };
    let proof = code == 0
        && digest.proof
        && digest.what_code == "VALID_EXHAUSTIVE"
        && digest.queue == 0
        && digest.dead_actions.is_empty();
    let mmd = render_mermaid(&digest);
    let is_fatal_err = !matches!(code, 0 | 4 | 10..=15 | 75..=77);
    let body = format!(
        "{{\"tool\":\"tlcrs_check_run\",\"exit\":{code},\"proof\":{},\"report_5w2h\":\"{}\",\"mermaid\":\"{}\",\"trace\":{trace_embed},\"stderr\":\"{}\"}}",
        if proof { "true" } else { "false" },
        json_escape(tsv.trim_end()),
        json_escape(mmd.trim_end()),
        json_escape(stderr.trim_end())
    );
    Ok((body, is_fatal_err))
}

fn build_in_memory_digest(
    spec_abs: &Path,
    cfg_abs: Option<&Path>,
    workers: usize,
    elapsed_ms: u128,
    code: i32,
    stdout: &str,
    stderr: &str,
) -> parse::Digest {
    let (fp_index, seed) = parse_banner_fp_seed(stdout);
    let spec_str = spec_abs.display().to_string();
    let main_stem = spec_str.strip_suffix(".tla").unwrap_or(&spec_str);
    let cfg_display = match cfg_abs {
        Some(c) => {
            let cs = c.display().to_string();
            format!("{}.cfg", cs.strip_suffix(".cfg").unwrap_or(&cs))
        }
        None => format!("{main_stem}.cfg"),
    };
    let (outcome, limit) = if code == 4 {
        ("stopped", infer_stop_limit(stdout, stderr))
    } else if code == 1 && stdout.contains("Failed to recover the") {
        ("replay", None)
    } else if matches!(code, 1 | 2) {
        ("refused", None)
    } else if code == 3 {
        ("defect", None)
    } else {
        ("verdict", None)
    };
    let captured = Captured {
        stdout: stdout.lines().map(str::to_string).collect(),
        stderr: stderr.lines().map(str::to_string).collect(),
    };
    let ctx = RunContext {
        spec: main_stem.to_string(),
        cfg: cfg_display,
        fp_index,
        seed,
        workers,
        simulate: false,
        dfid: None,
        elapsed_ms,
        run_id: None,
        ram_bytes: 0,
        checkpoint_dir: None,
        stage: "done",
    };
    parse::build(&captured, code, outcome, limit, &ctx)
}

fn parse_banner_fp_seed(stdout: &str) -> (usize, i64) {
    for line in stdout.lines().take(16) {
        if let Some((_, rest)) = line.split_once(" with fp ") {
            if let Some((fp_str, after_fp)) = rest.split_once(" and seed ") {
                let seed_str = after_fp.split_whitespace().next().unwrap_or("1");
                if let (Ok(fp), Ok(seed)) = (fp_str.trim().parse(), seed_str.parse()) {
                    return (fp, seed);
                }
            }
        }
    }
    (0, 1)
}

fn infer_stop_limit(stdout: &str, stderr: &str) -> Option<&'static str> {
    for line in stderr.lines().chain(stdout.lines()) {
        if line.contains("time limit") {
            return Some("time");
        }
        if line.contains("memory limit") {
            return Some("memory");
        }
        if line.contains("output limit") {
            return Some("output");
        }
        if line.contains("disk limit") {
            return Some("disk");
        }
        if line.contains("paused") {
            return Some("pause");
        }
    }
    Some("client")
}

#[allow(clippy::too_many_arguments)]
fn spawn_async_check(
    args: &JVal,
    policy: &McpPolicy,
    spec_abs: &Path,
    cfg_abs: Option<&Path>,
    rec_abs: Option<&Path>,
    translate_pcal: bool,
    coverage: bool,
    workers: i64,
    max_time: &str,
    max_mem: Option<&str>,
) -> Result<(String, bool), ToolError> {
    let slot = AsyncSlot::acquire()?;
    let exe = self_exe()?;
    let home = resolve_mcp_home(opt_str(args, "home"), policy)?;
    let before = snapshot_run_ids(&home);

    let mut cmd = Command::new(exe);
    scrub_child_env(&mut cmd);
    cmd.current_dir(&home);
    cmd.args([
        "--tlcrs-history",
        "--tlcrs-home",
        &home.display().to_string(),
        "--tlcrs-max-time",
        max_time,
        "-workers",
        &workers.to_string(),
    ]);
    if let Some(mem) = max_mem {
        cmd.args(["--tlcrs-max-memory", mem]);
    }
    if translate_pcal {
        cmd.arg("--tlcrs-translate");
    }
    if args.get("action_params").and_then(JVal::as_bool) == Some(true) {
        cmd.arg("--tlcrs-action-params");
    }
    if coverage && rec_abs.is_none() {
        cmd.args(["-coverage", "1"]);
    }
    if let Some(rec) = rec_abs {
        cmd.arg("-recover").arg(rec);
    } else {
        let async_meta = make_home_metadir(&home)?;
        cmd.arg("-metadir").arg(async_meta);
    }
    if let Some(cfg) = cfg_abs {
        cmd.arg("-config").arg(cfg);
    }
    cmd.arg(spec_abs);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());

    let mut child = cmd
        .spawn()
        .map_err(|e| ToolError::Internal(format!("spawn failed: {e}")))?;
    let pid = child.id();
    thread::spawn(move || {
        let _keep_slot = slot;
        let _ = child.wait();
    });

    let run_id = poll_child_run_id(&home, pid, &before);
    let body = format!(
        "{{\"tool\":\"tlcrs_check_run\",\"status\":\"running\",\"pid\":{pid},\"run_id\":\"{}\",\"home\":\"{}\",\"next\":\"Poll tlcrs_runs_query to inspect live DECISION.\"}}",
        json_escape(&run_id),
        json_escape(&home.display().to_string())
    );
    Ok((body, false))
}

fn run_query(args: &JVal, policy: &McpPolicy) -> Result<(String, bool), ToolError> {
    if policy.mode != McpMode::Full {
        return Err(ToolError::InvalidParams(
            "tlcrs_runs_query is disabled in stateless/readonly MCP mode".to_string(),
        ));
    }
    let home = resolve_mcp_home(opt_str(args, "home"), policy)?;
    let mut cmd_args = vec!["--tlcrs-runs".to_string(), "query".to_string()];
    if let Some(raw_id) = opt_str(args, "run_id") {
        cmd_args.push(validate_run_id(raw_id)?.to_string());
    }
    cmd_args.push("--tlcrs-home".to_string());
    cmd_args.push(home.display().to_string());
    let (code, stdout, stderr) = exec_sync(&cmd_args, policy.root.as_deref(), FAST_SUBCMD_TIMEOUT)?;
    let decision = extract_decision(&stdout).unwrap_or("-");
    let body = format!(
        "{{\"tool\":\"tlcrs_runs_query\",\"exit\":{code},\"decision\":\"{}\",\"report_5w2h\":\"{}\",\"stderr\":\"{}\"}}",
        json_escape(decision),
        json_escape(stdout.trim_end()),
        json_escape(stderr.trim_end())
    );
    Ok((body, code != 0))
}

fn run_control(args: &JVal, policy: &McpPolicy) -> Result<(String, bool), ToolError> {
    if policy.mode != McpMode::Full {
        return Err(ToolError::InvalidParams(
            "tlcrs_runs_control is disabled in stateless/readonly MCP mode".to_string(),
        ));
    }
    let action = req_str(args, "action")?;
    if !matches!(action, "pause" | "stop" | "list") {
        return Err(ToolError::InvalidParams(
            "action must be 'pause', 'stop', or 'list'".to_string(),
        ));
    }
    let home = resolve_mcp_home(opt_str(args, "home"), policy)?;
    let mut cmd_args = vec!["--tlcrs-runs".to_string(), action.to_string()];
    if action != "list" {
        if let Some(raw_id) = opt_str(args, "run_id") {
            cmd_args.push(validate_run_id(raw_id)?.to_string());
        }
    }
    cmd_args.push("--tlcrs-home".to_string());
    cmd_args.push(home.display().to_string());
    let (code, stdout, stderr) = exec_sync(&cmd_args, policy.root.as_deref(), FAST_SUBCMD_TIMEOUT)?;
    let body = format!(
        "{{\"tool\":\"tlcrs_runs_control\",\"action\":\"{}\",\"exit\":{code},\"output\":\"{}\",\"stderr\":\"{}\"}}",
        json_escape(action),
        json_escape(stdout.trim_end()),
        json_escape(stderr.trim_end())
    );
    Ok((body, code != 0))
}

fn extract_decision(tsv: &str) -> Option<&str> {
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
