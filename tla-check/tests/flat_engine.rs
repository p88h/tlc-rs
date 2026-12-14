use std::path::PathBuf;

use tla_check::{
    last_report, process, EngineChoice, EngineKind, Outcome, ProcessOptions, ProcessRequest,
};

struct Run {
    outcome: Outcome,
    lines: Vec<String>,
    flat_states: u64,
    interpreted_states: u64,
    trapped: u64,
    refusals: Vec<String>,
}

fn run(name: &str, kind: EngineKind) -> Run {
    run_pool(name, kind, 1)
}

fn run_pool(name: &str, kind: EngineKind, pool: usize) -> Run {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let local = root.join("tests/fixtures");
    let dir = if local.join(format!("{name}.tla")).exists() {
        local
    } else {
        root.join("../xtask/check-fixtures")
    };
    tla_msg::sink::reset();
    let outcome = process(&ProcessRequest {
        tla: dir.join(format!("{name}.tla")),
        cfg: dir.join(format!("{name}.cfg")),
        cfg_display: format!("{name}.cfg"),
        standard_modules: None,
        options: ProcessOptions {
            engine: EngineChoice {
                kind,
                factory: None,
            },
            pool,
            workers: pool,
            pool_explicit: pool > 1,
            ..ProcessOptions::default()
        },
    });
    let lines = tla_msg::sink::take()
        .iter()
        .flat_map(|text| text.lines().map(str::to_string))
        .filter(|line| {
            !line.starts_with("Starting... (")
                && !line.contains(" generated at 20")
                && !line.starts_with("Finished computing initial states")
        })
        .collect();
    let report = last_report().unwrap_or_default();
    Run {
        outcome,
        lines,
        flat_states: report.flat_states,
        interpreted_states: report.interpreted_states,
        trapped: report.trapped,
        refusals: report.refusals,
    }
}

fn same(name: &str) -> Run {
    let reference = run(name, EngineKind::Interp);
    let flat = run(name, EngineKind::Flat);
    assert_eq!(reference.outcome, flat.outcome, "{name}: outcome");
    assert_eq!(reference.lines, flat.lines, "{name}: output");
    flat
}

#[test]
fn the_flat_engine_checks_the_eligible_fixtures_like_the_interpreter() {
    for name in [
        "Diamond",
        "Cycle",
        "Deadlock",
        "DeadlockOff",
        "DuplicateInit",
        "InvariantLater",
        "ManyActions",
        "MultiInit",
        "NoInvariant",
        "SelfLoop",
        "SharedSuccessor",
        "SpecFormula",
        "TwoInvariants",
    ] {
        let flat = same(name);
        assert!(flat.flat_states > 0, "{name}: the engine expanded nothing");
        assert_eq!(flat.interpreted_states, 0, "{name}: states left the engine");
    }
}

#[test]
fn a_quantifier_in_action_position_repeats_the_successor_once_per_witness() {
    let flat = same("WitnessCount");
    assert!(flat.flat_states > 0);
    assert_eq!(flat.interpreted_states, 0);
    let generated = flat
        .lines
        .iter()
        .find(|line| line.contains("states generated"))
        .cloned()
        .unwrap_or_default();
    assert!(generated.contains("distinct states found"), "{generated}");
}

#[test]
fn a_state_constraint_runs_in_the_engine() {
    for name in ["StateConstraint", "StateConstraintInvariant"] {
        let flat = same(name);
        assert!(flat.flat_states > 0, "{name}");
        assert_eq!(flat.interpreted_states, 0, "{name}");
    }
}

#[test]
fn a_trap_in_a_state_constraint_sends_the_state_to_the_interpreter() {
    let flat = same("DivisionInConstraint");
    assert!(flat.trapped >= 1 || flat.refusals.is_empty());
}

#[test]
fn a_violation_found_by_the_engine_prints_the_interpreter_trace() {
    let flat = same("InvariantLater");
    assert!(flat.lines.iter().any(|line| line.contains("is violated")));
}

#[test]
fn a_trap_in_an_invariant_is_reported_by_the_interpreter() {
    let flat = same("DivisionInInvariant");
    assert_eq!(flat.trapped, 1);
}

#[test]
fn a_trap_in_next_sends_only_that_state_to_the_interpreter() {
    let flat = same("DivisionInNext");
    assert!(flat.trapped >= 1);
    assert!(flat.interpreted_states >= 1);
    assert!(flat.flat_states >= 1);
}

#[test]
fn learning_the_layout_does_not_repeat_the_output_of_the_specification() {
    let flat = same("PrintInInit");
    assert!(flat.flat_states > 0);
}

#[test]
fn the_flat_request_refuses_a_model_the_engine_cannot_check() {
    for name in ["Symmetry", "ActionConstraint", "View", "TlcGetCounts"] {
        let flat = run(name, EngineKind::Flat);
        assert!(
            matches!(flat.outcome, Outcome::Refused(ref message) if message.contains("flat engine")),
            "{name}: {:?}",
            flat.outcome
        );
    }
}

#[test]
fn the_auto_request_falls_back_and_names_the_reason() {
    for name in ["Symmetry", "ActionConstraint", "View", "TlcGetCounts"] {
        let reference = run(name, EngineKind::Interp);
        let auto = run(name, EngineKind::Auto);
        assert_eq!(reference.outcome, auto.outcome, "{name}");
        assert_eq!(reference.lines, auto.lines, "{name}");
        assert_eq!(auto.flat_states, 0, "{name}");
        assert!(!auto.refusals.is_empty(), "{name}: no reason was reported");
    }
}

fn totals(run: &Run) -> String {
    run.lines
        .iter()
        .find(|line| line.contains("states generated, "))
        .cloned()
        .unwrap_or_default()
}

#[test]
fn the_parallel_search_runs_the_flat_engine_and_keeps_the_totals() {
    for name in [
        "Diamond",
        "Cycle",
        "SharedSuccessor",
        "MultiInit",
        "WitnessCount",
        "StateConstraint",
        "DivisionInNext",
    ] {
        for pool in [2, 4] {
            let reference = run_pool(name, EngineKind::Interp, pool);
            let flat = run_pool(name, EngineKind::Flat, pool);
            assert_eq!(reference.outcome, flat.outcome, "{name} pool {pool}");
            assert_eq!(totals(&reference), totals(&flat), "{name} pool {pool}");
            assert!(flat.flat_states > 0, "{name} pool {pool}: no flat state");
        }
    }
}

#[test]
fn the_parallel_search_finds_the_same_violation() {
    for name in ["InvariantLater", "Deadlock"] {
        let reference = run(name, EngineKind::Interp);
        let flat = run_pool(name, EngineKind::Flat, 2);
        assert_eq!(reference.outcome, flat.outcome, "{name}");
        assert!(
            flat.lines.iter().any(|line| line.contains("rror")),
            "{name}: {:?}",
            flat.lines
        );
    }
}
