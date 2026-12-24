use std::path::PathBuf;

use crate::llm::engine::EngineFacts;
use crate::llm::trace::{
    clean_field as sanitize, is_trace_terminator, parse_back_to_state, parse_state_header,
    parse_trace, shell_arg, truncate as clip,
};
use crate::llm::Captured;

pub use crate::llm::trace::{clean_field, truncate};

#[derive(Debug, Clone)]
pub struct RunContext {
    pub spec: String,
    pub cfg: String,
    pub fp_index: usize,
    pub seed: i64,
    pub workers: usize,
    pub simulate: bool,
    pub dfid: Option<i32>,
    pub elapsed_ms: u128,
    pub run_id: Option<String>,
    pub ram_bytes: u64,
    pub checkpoint_dir: Option<PathBuf>,
    pub stage: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepDelta {
    pub number: usize,
    pub action: String,
    pub span: String,
    pub before: Vec<(String, String)>,
    pub changes: Vec<(String, String)>,
}

#[derive(Debug, Clone)]
pub struct Digest {
    pub spec_dir: PathBuf,
    pub what_code: &'static str,
    pub exit: i32,
    pub proof: bool,
    pub what_text: &'static str,
    pub why_text: String,
    pub where_spec: String,
    pub where_cfg: String,
    pub stage: &'static str,
    pub run_id: String,
    pub elapsed_ms: u128,
    pub depth: u64,
    pub who_action: String,
    pub changed_vars: Vec<String>,
    pub dead_actions: Vec<String>,
    pub workers: usize,
    pub generated: u64,
    pub distinct: u64,
    pub queue: u64,
    pub ram_mib: u64,
    pub fp_collision: String,
    pub how_text: String,
    pub lasso_step: Option<usize>,
    pub steps: Vec<StepDelta>,
    pub spec_data: Vec<String>,
    pub engine: Option<EngineFacts>,
}

pub fn build(
    captured: &Captured,
    exit: i32,
    outcome: &str,
    limit: Option<&str>,
    ctx: &RunContext,
) -> Digest {
    let mut saw_success = false;
    let mut saw_totals = false;
    let mut error_line: Option<String> = None;
    let mut generated = 0u64;
    let mut distinct = 0u64;
    let mut queue = 0u64;
    let mut depth = 0u64;
    let mut fp_collision = "-".to_string();
    let mut dead_actions = Vec::new();
    let mut spec_data = Vec::new();
    let mut in_coverage = false;
    let mut in_trace = false;
    let mut in_tool_error = false;

    for line in &captured.stdout {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("@!@!@STARTMSG ") {
            in_tool_error = rest.contains(":1 ") || rest.contains(":2 ");
            continue;
        }
        if trimmed.starts_with("@!@!@ENDMSG") {
            in_tool_error = false;
            in_trace = false;
            continue;
        }
        if in_tool_error && !trimmed.is_empty() && error_line.is_none() {
            if !trimmed.starts_with("The behavior up to this point is:")
                && !trimmed.starts_with("The following behavior constitutes")
            {
                error_line = Some(sanitize(trimmed.trim_start_matches("Error: ")));
            }
            continue;
        }
        if parse_state_header(trimmed).is_some() {
            in_trace = true;
            continue;
        }
        if parse_back_to_state(trimmed).is_some() {
            in_trace = false;
            continue;
        }
        if in_trace && is_trace_terminator(trimmed) {
            in_trace = false;
        }
        if trimmed == "Model checking completed. No error has been found." {
            saw_success = true;
        } else if let Some(rest) = trimmed.strip_prefix("calculated (optimistic):  val = ") {
            fp_collision = rest.trim().to_string();
        } else if let Some((g, d, q)) = parse_totals(trimmed) {
            saw_totals = true;
            generated = g;
            distinct = d;
            queue = q;
        } else if let Some(d) = trimmed
            .strip_prefix("The depth of the complete state graph search is ")
            .and_then(|s| s.strip_suffix('.'))
            .and_then(|s| s.parse::<u64>().ok())
        {
            depth = d;
        } else if trimmed.starts_with("The coverage statistics at ") {
            in_coverage = true;
        } else if trimmed == "End of statistics." {
            in_coverage = false;
        } else if in_coverage {
            if !line.starts_with(' ') {
                if let Some(dead) = parse_dead_coverage_root(trimmed) {
                    dead_actions.push(dead);
                }
            }
        } else if trimmed.starts_with("Error: ") {
            if !trimmed.starts_with("Error: The behavior up to this point is:")
                && !trimmed.starts_with("Error: The following behavior constitutes")
                && error_line.is_none()
            {
                error_line = Some(sanitize(trimmed.trim_start_matches("Error: ")));
            }
        } else if !in_trace && is_untrusted_spec_line(trimmed) && spec_data.len() < 3 {
            spec_data.push(clip(&sanitize(trimmed), 120));
        }
    }
    for line in &captured.stderr {
        let trimmed = line.trim();
        if !trimmed.is_empty()
            && error_line.is_none()
            && !trimmed.starts_with(tla_msg::slow::NOTICE_PREFIX)
        {
            error_line = Some(sanitize(trimmed.trim_start_matches("Error: ")));
        }
    }

    let (steps, lasso_step, changed_vars) = parse_trace(&captured.stdout);
    if depth == 0 && !steps.is_empty() {
        depth = steps.len() as u64;
    }
    if depth == 0 {
        depth = u64::from(tla_msg::telemetry::state().snapshot().max_level);
    }

    let exhaustive_queue_ok = !saw_totals || queue == 0;
    let (what_code, proof, what_text) =
        classify(exit, outcome, limit, saw_success, exhaustive_queue_ok, ctx);
    let last_step = steps.last();
    let where_spec = last_step
        .map(|s| s.span.clone())
        .filter(|s| s != "-")
        .unwrap_or_else(|| format!("{}.tla", ctx.spec));
    let who_action = last_step
        .map(|s| s.action.clone())
        .unwrap_or_else(|| "-".to_string());

    let stuck = tla_msg::slow::stuck();
    let why_text = build_why(
        what_code,
        error_line.as_deref(),
        limit,
        &dead_actions,
        queue,
        stuck.as_deref(),
    );
    let how_text = build_how(what_code, ctx, &dead_actions, &where_spec, stuck.is_some());
    let spec_dir = std::path::Path::new(&ctx.spec)
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map_or_else(|| PathBuf::from("."), std::path::Path::to_path_buf);

    Digest {
        spec_dir,
        what_code,
        exit,
        proof,
        what_text,
        why_text,
        where_spec,
        where_cfg: ctx.cfg.clone(),
        stage: ctx.stage,
        run_id: ctx.run_id.clone().unwrap_or_else(|| "-".to_string()),
        elapsed_ms: ctx.elapsed_ms,
        depth,
        who_action,
        changed_vars,
        dead_actions,
        workers: ctx.workers,
        generated,
        distinct,
        queue,
        ram_mib: ctx.ram_bytes / (1024 * 1024),
        fp_collision,
        how_text,
        lasso_step,
        steps,
        spec_data,
        engine: EngineFacts::from_stderr(&captured.stderr),
    }
}

fn classify(
    exit: i32,
    outcome: &str,
    limit: Option<&str>,
    saw_success: bool,
    exhaustive_queue_ok: bool,
    ctx: &RunContext,
) -> (&'static str, bool, &'static str) {
    match (outcome, limit, exit) {
        ("refused", _, _) => (
            "REFUSED_UNSUPPORTED",
            false,
            "tlc-rs refused an unsupported option combination.",
        ),
        ("replay", _, _) => (
            "TRACE_REPLAY_FAILED",
            false,
            "A counterexample state did not replay, so the check stopped.",
        ),
        ("defect", _, _) => (
            "INTERNAL_DEFECT",
            false,
            "tlc-rs stopped on an internal defect.",
        ),
        ("stopped", Some("pause"), _) => (
            "PAUSED_CHECKPOINT",
            false,
            "Search paused and wrote a recovery checkpoint.",
        ),
        ("stopped", Some("client"), _) => (
            "CLIENT_STOPPED",
            false,
            "Client stopped the search before completion.",
        ),
        ("stopped", _, _) => (
            "LIMIT_STOPPED",
            false,
            "Resource limit stopped the search before completion.",
        ),
        (_, _, 0) if saw_success && ctx.simulate => (
            "SIMULATION_COMPLETED",
            false,
            "Random simulation completed with zero errors.",
        ),
        (_, _, 0) if saw_success && ctx.dfid.is_some() => (
            "DFID_BOUNDED_VALID",
            false,
            "Bounded depth-first search found zero errors.",
        ),
        (_, _, 0) if saw_success && !exhaustive_queue_ok => (
            "EARLY_EXIT_INCOMPLETE",
            false,
            "Model checking exited early with unexplored states on queue.",
        ),
        (_, _, 0) if saw_success => (
            "VALID_EXHAUSTIVE",
            true,
            "Model checking completed with zero errors.",
        ),
        (_, _, 1) => (
            "USAGE_OR_IO_ERROR",
            false,
            "Command-line or workspace I/O setup failed.",
        ),
        (_, _, 10) => (
            "ASSUME_VIOLATED",
            false,
            "Model checking failed an ASSUME statement.",
        ),
        (_, _, 11) => (
            "DEADLOCK_REACHED",
            false,
            "Model checking reached a deadlock state.",
        ),
        (_, _, 12) => (
            "INVARIANT_VIOLATED",
            false,
            "Model checking found a safety violation.",
        ),
        (_, _, 13) => (
            "TEMPORAL_VIOLATED",
            false,
            "Model checking found a temporal liveness violation.",
        ),
        (_, _, 14) => (
            "ASSERT_FAILED",
            false,
            "Model checking hit an Assert failure.",
        ),
        (_, _, 75..=77) => (
            "EVALUATION_ERROR",
            false,
            "Specification evaluation failed at runtime.",
        ),
        (_, _, 150) => (
            "SYNTAX_OR_SEMA_ERROR",
            false,
            "Specification parsing or semantic analysis failed.",
        ),
        (_, _, 151) => (
            "CONFIG_ERROR",
            false,
            "Configuration file parsing or binding failed.",
        ),
        _ => (
            "CHECK_FAILED",
            false,
            "Model checking ended without a validity proof.",
        ),
    }
}

fn build_why(
    what_code: &str,
    error_line: Option<&str>,
    limit: Option<&str>,
    dead_actions: &[String],
    queue: u64,
    stuck: Option<&str>,
) -> String {
    if let (true, Some(place)) = (what_code == "LIMIT_STOPPED", stuck) {
        return clip(&format!("Limit reached inside a {}.", sanitize(place)), 220);
    }
    if what_code == "EARLY_EXIT_INCOMPLETE" {
        return format!(
            "Search stopped early via TLCSet exit with {queue} unexplored state(s) remaining on queue."
        );
    }
    if what_code == "VALID_EXHAUSTIVE"
        || what_code == "SIMULATION_COMPLETED"
        || what_code == "DFID_BOUNDED_VALID"
    {
        if dead_actions.is_empty() {
            return "All configured properties hold across all explored states.".to_string();
        }
        return format!(
            "Configured properties hold. Warning: {} action(s) generated 0 states ({}).",
            dead_actions.len(),
            dead_actions.join(", ")
        );
    }
    if let Some(err) = error_line {
        return clip(err, 160);
    }
    if let Some(kind) = limit {
        return format!("Execution hit the {kind} limit.");
    }
    "Execution stopped before reaching a valid verdict.".to_string()
}

fn build_how(
    what_code: &str,
    ctx: &RunContext,
    dead_actions: &[String],
    where_spec: &str,
    slow_eval: bool,
) -> String {
    let q_cfg = shell_arg(&ctx.cfg);
    let q_spec = shell_arg(&ctx.spec);
    if what_code == "LIMIT_STOPPED" && slow_eval {
        return format!(
            "Reduce the constants or the set at the place in WHY. Or raise --tlcrs-max-time and replay with: tlc-rs -workers 1 -fp {} -seed {} -config {q_cfg} {q_spec}",
            ctx.fp_index, ctx.seed
        );
    }
    if what_code == "PAUSED_CHECKPOINT" {
        if let Some(dir) = &ctx.checkpoint_dir {
            let q_dir = shell_arg(&dir.display().to_string());
            return format!(
                "Resume with: tlc-rs -fp {} -seed {} -recover {q_dir} -config {q_cfg} {q_spec}",
                ctx.fp_index, ctx.seed
            );
        }
    }
    if what_code == "VALID_EXHAUSTIVE" && !dead_actions.is_empty() {
        return format!(
            "Inspect dead action guards ({}) before accepting this model.",
            dead_actions.join(", ")
        );
    }
    if what_code == "VALID_EXHAUSTIVE" {
        return "No action required. Model is valid for the configured constants.".to_string();
    }
    let q_where = shell_arg(where_spec);
    format!(
        "Inspect {q_where} and replay with: tlc-rs -workers 1 -fp {} -seed {} -config {q_cfg} {q_spec}",
        ctx.fp_index, ctx.seed
    )
}

fn parse_totals(line: &str) -> Option<(u64, u64, u64)> {
    let rest = line.strip_suffix(" states left on queue.")?;
    let (gen_part, mid) = rest.split_once(" states generated, ")?;
    let (dist_part, queue_part) = mid.split_once(" distinct states found, ")?;
    Some((
        gen_part.replace(',', "").parse().ok()?,
        dist_part.replace(',', "").parse().ok()?,
        queue_part.replace(',', "").parse().ok()?,
    ))
}

fn parse_dead_coverage_root(line: &str) -> Option<String> {
    let (head, counts) = line.rsplit_once(">: ")?;
    let (_primary, generated) = counts.split_once(':')?;
    if generated.trim() != "0" {
        return None;
    }
    let inner = head.strip_prefix('<')?;
    let name = inner.split_whitespace().next()?;
    Some(sanitize(name))
}

fn is_untrusted_spec_line(line: &str) -> bool {
    if line.is_empty() {
        return false;
    }
    let known = [
        "TLC2 Version",
        "Running ",
        "Parsing file ",
        "Semantic processing ",
        "Starting SANY",
        "SANY finished",
        "Starting...",
        "Stopped inside: ",
        "Computing initial states",
        "Computed ",
        "Finished ",
        "Checking temporal ",
        "Implied-temporal ",
        "Model checking completed",
        "Estimates of the probability",
        "because two distinct states",
        "calculated (optimistic)",
        "based on the actual",
        "The depth of the complete",
        "The average outdegree",
        "Checkpointing ",
        "Starting recovery ",
        "Recovery completed",
        "Progress(",
        "State ",
        "Back to state ",
        "Stuttering at state ",
        "The behavior up to this point",
        "The following behavior constitutes",
        "Error:",
        "/\\",
        "@!@!@",
        "Warning:",
    ];
    !known.iter().any(|prefix| line.starts_with(prefix))
}
