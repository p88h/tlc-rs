use std::fmt::Write as _;

use super::parse::{clean_field, Digest};

const MAX_RENDERED_STEPS: usize = 24;

pub fn render_5w2h(digest: &Digest) -> String {
    let mut out = String::new();
    let proof = if digest.proof { "yes" } else { "no" };
    let _ = writeln!(
        out,
        "WHAT\t{}\texit={}\tproof={}\t{}",
        digest.what_code, digest.exit, proof, digest.what_text
    );
    let _ = writeln!(out, "WHY\t{}", clean_field(&digest.why_text));
    let _ = writeln!(
        out,
        "WHERE\tspec={}\tcfg={}\tstage={}",
        clean_field(&digest.where_spec),
        clean_field(&digest.where_cfg),
        digest.stage
    );
    let _ = writeln!(
        out,
        "WHEN\trun={}\telapsed_ms={}\tdepth={}",
        clean_field(&digest.run_id),
        digest.elapsed_ms,
        digest.depth
    );
    let changed = if digest.changed_vars.is_empty() {
        "-".to_string()
    } else {
        digest.changed_vars.join(",")
    };
    let dead = if digest.dead_actions.is_empty() {
        "-".to_string()
    } else {
        digest.dead_actions.join(",")
    };
    let _ = write!(
        out,
        "WHO\taction={}\tchanged_vars={}\tdead_actions={}\tworkers={}",
        clean_field(&digest.who_action),
        clean_field(&changed),
        clean_field(&dead),
        digest.workers
    );
    if let Some(engine) = &digest.engine {
        let _ = write!(
            out,
            "\tengine={}\tflat_states={}\tinterpreted_states={}\tengine_refused={}",
            clean_field(&engine.name),
            engine.flat_states,
            engine.interpreted_states,
            clean_field(&engine.refusal_text())
        );
    }
    out.push('\n');
    let _ = writeln!(
        out,
        "HOW_MUCH\tgen={}\tdist={}\tqueue={}\tram_mib={}\tdead_count={}\tfp_coll={}\ttrace_steps={}",
        digest.generated,
        digest.distinct,
        digest.queue,
        digest.ram_mib,
        digest.dead_actions.len(),
        clean_field(&digest.fp_collision),
        digest.steps.len()
    );
    let _ = writeln!(out, "HOW\t{}", clean_field(&digest.how_text));

    if let Some(lasso) = digest.lasso_step {
        let _ = writeln!(out, "LASSO_START_STEP\t{lasso}");
    }
    if !digest.steps.is_empty() {
        let _ = writeln!(out, "# STEP_DELTA\tstep\taction\tspan\tchanges");
        for step in digest.steps.iter().take(MAX_RENDERED_STEPS) {
            let pairs = if step.changes.is_empty() {
                "<stutter>".to_string()
            } else {
                step.changes
                    .iter()
                    .map(|(k, v)| format!("{k}={v}"))
                    .collect::<Vec<_>>()
                    .join("; ")
            };
            let _ = writeln!(
                out,
                "STEP_DELTA\t{}\t{}\t{}\t{}",
                step.number,
                clean_field(&step.action),
                clean_field(&step.span),
                clean_field(&pairs)
            );
        }
        if digest.steps.len() > MAX_RENDERED_STEPS {
            let _ = writeln!(
                out,
                "# {} additional trace steps omitted",
                digest.steps.len() - MAX_RENDERED_STEPS
            );
        }
    }
    for item in &digest.spec_data {
        let _ = writeln!(out, "SPEC_DATA\t{}", clean_field(item));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llm::parse::{build, RunContext};
    use crate::llm::Captured;

    fn sample_ctx() -> RunContext {
        RunContext {
            spec: "Mutex".to_string(),
            cfg: "Mutex.cfg".to_string(),
            fp_index: 20,
            seed: -5757937,
            workers: 1,
            simulate: false,
            dfid: None,
            elapsed_ms: 42,
            run_id: Some("20261205T201000Z-99".to_string()),
            ram_bytes: 8 * 1024 * 1024,
            checkpoint_dir: None,
            stage: "done",
        }
    }

    #[test]
    fn invariant_violation_renders_5w2h_and_step_deltas() {
        let captured = Captured {
            stdout: vec![
                "TLC2 Version 2.19 of 08 August 2024 (rev: 5a47802)".to_string(),
                "Error: Invariant MutualExclusion is violated.".to_string(),
                "Error: The behavior up to this point is:".to_string(),
                "State 1: <Initial predicate>".to_string(),
                "/\\ pc = [p1 |-> \"idle\", p2 |-> \"idle\"]".to_string(),
                "/\\ lock = TRUE".to_string(),
                "State 2: <Enter line 40, col 5 to line 44, col 12 of module Mutex>".to_string(),
                "/\\ pc = [p1 |-> \"cs\", p2 |-> \"cs\"]".to_string(),
                "/\\ lock = TRUE".to_string(),
                "12 states generated, 6 distinct states found, 2 states left on queue.".to_string(),
            ],
            stderr: Vec::new(),
        };
        let digest = build(&captured, 12, "verdict", None, &sample_ctx());
        let text = render_5w2h(&digest);
        assert!(text.contains("WHAT\tINVARIANT_VIOLATED\texit=12\tproof=no\t"));
        assert!(text.contains("WHERE\tspec=Mutex.tla:40:5\tcfg=Mutex.cfg\tstage=done\n"));
        assert!(text.contains("WHO\taction=Enter\tchanged_vars=pc\tdead_actions=-\tworkers=1\n"));
        assert!(text
            .contains("STEP_DELTA\t2\tEnter\tMutex.tla:40:5\tpc=[p1 |-> \"cs\", p2 |-> \"cs\"]\n"));
        assert!(!text.contains(
            "STEP_DELTA\t2\tEnter\tMutex.tla:40:5\tpc=[p1 |-> \"cs\", p2 |-> \"cs\"]; lock=TRUE"
        ));
    }

    #[test]
    fn valid_run_with_dead_coverage_action_flags_vacuity_warning() {
        let captured = Captured {
            stdout: vec![
                "Model checking completed. No error has been found.".to_string(),
                "  calculated (optimistic):  val = 2.6E-18".to_string(),
                "The coverage statistics at 2026-12-05 18:00:00".to_string(),
                "<AbortTimeout line 88, col 3 to line 92, col 10 of module Payment>: 0:0"
                    .to_string(),
                "End of statistics.".to_string(),
                "14 states generated, 8 distinct states found, 0 states left on queue.".to_string(),
                "The depth of the complete state graph search is 4.".to_string(),
            ],
            stderr: Vec::new(),
        };
        let digest = build(&captured, 0, "verdict", None, &sample_ctx());
        let text = render_5w2h(&digest);
        assert!(text.contains("WHAT\tVALID_EXHAUSTIVE\texit=0\tproof=yes\t"));
        assert!(text.contains("Warning: 1 action(s) generated 0 states (AbortTimeout)."));
        assert!(text.contains("dead_actions=AbortTimeout"));
    }

    #[test]
    fn the_engine_facts_reach_the_who_line_and_the_trace_json() {
        let captured = Captured {
            stdout: vec![
                "Model checking completed. No error has been found.".to_string(),
                "14 states generated, 8 distinct states found, 0 states left on queue.".to_string(),
                "The depth of the complete state graph search is 4.".to_string(),
            ],
            stderr: vec!["tlc-rs engine: flat-jit (requested Auto) flat-states=8 interpreted-states=0 outside-layout=0 trapped=0".to_string()],
        };
        let digest = build(&captured, 0, "verdict", None, &sample_ctx());
        let text = render_5w2h(&digest);
        assert!(text.contains(
            "\tengine=flat-jit\tflat_states=8\tinterpreted_states=0\tengine_refused=-\n"
        ));
        let json = crate::llm::json::render_trace_json(&digest);
        assert!(json.contains("\"engine\": {\"name\": \"flat-jit\", \"flat_states\": 8"));
    }
}
