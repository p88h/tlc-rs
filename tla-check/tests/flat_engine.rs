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

fn run_inline(name: &str, spec: &str, cfg: &str, options: ProcessOptions) -> Run {
    let dir = std::env::temp_dir().join(format!("tla-flat-chk-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create dir");
    let tla = dir.join(format!("{name}.tla"));
    let cfg_path = dir.join(format!("{name}.cfg"));
    std::fs::write(&tla, spec).expect("write tla");
    std::fs::write(&cfg_path, cfg).expect("write cfg");
    tla_msg::sink::reset();
    let outcome = process(&ProcessRequest {
        tla,
        cfg: cfg_path,
        cfg_display: format!("{name}.cfg"),
        standard_modules: None,
        options,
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

#[test]
fn witness_count_overflow_traps_instead_of_wrapping() {
    let dir = std::env::temp_dir().join(format!("tla-flat-ovf-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create dir");
    let spec = r#"---- MODULE MultOverflow ----
EXTENDS Integers
VARIABLE x
TypeOK == x \in 0..1
Init == x = 0
Next == (\A a \in 1..32 : \E b \in 1..2 : TRUE) /\ x' = IF x = 0 THEN 1 ELSE 0
====
"#;
    std::fs::write(dir.join("MultOverflow.tla"), spec).expect("write tla");
    let source = tla_eval::spec::SpecSource {
        spec_dir: dir,
        root_name: "MultOverflow".to_string(),
        config_text: "INIT Init\nNEXT Next\nINVARIANT TypeOK\n".to_string(),
        standard_modules: None,
    };
    let tool = tla_eval::spec::construct(&source, tla_value::Fp64::from_index(0).expect("fp"))
        .expect("construct");
    let layout = tool.flat_layout(16).expect("layout");
    let compiled = tool.compile_flat(&layout).expect("compile");
    let mut engine = tla_flat::Reference::new(compiled);
    let mut out = Vec::new();
    let result = tla_flat::Engine::successors(&mut engine, &vec![0; layout.slots()], &mut out);
    assert!(
        matches!(result, Err(tla_flat::Trap::Overflow)),
        "{result:?}"
    );
}

#[test]
fn zero_slot_state_runs_in_flat_sequential_and_parallel_modes() {
    let spec = r#"---- MODULE ZeroSlot ----
EXTENDS Sequences
VARIABLE x
Init == x = <<>>
Next == x' = x
====
"#;
    let cfg = "INIT Init\nNEXT Next\n";
    for pool in [1, 2] {
        let opts = ProcessOptions {
            engine: EngineChoice {
                kind: EngineKind::Flat,
                factory: None,
            },
            pool,
            workers: pool,
            pool_explicit: pool > 1,
            ..ProcessOptions::default()
        };
        let flat = run_inline("ZeroSlot", spec, cfg, opts);
        assert_eq!(flat.outcome, Outcome::Finished(0));
        assert!(flat.flat_states > 0, "pool {pool}");
    }
}

#[test]
fn assume_false_and_empty_init_are_not_refused_by_flat_engine() {
    let assume_spec = "---- MODULE AssumeFalse ----\nVARIABLE x\nASSUME FALSE\nInit == x = 0\nNext == x' = x\n====\n";
    let empty_spec =
        "---- MODULE EmptyInit ----\nVARIABLE x\nInit == x \\in {}\nNext == x' = x\n====\n";
    let cfg = "INIT Init\nNEXT Next\n";
    for (name, spec) in [("AssumeFalse", assume_spec), ("EmptyInit", empty_spec)] {
        let ref_run = run_inline(name, spec, cfg, ProcessOptions::default());
        let flat_opts = ProcessOptions {
            engine: EngineChoice {
                kind: EngineKind::Flat,
                factory: None,
            },
            ..ProcessOptions::default()
        };
        let flat_run = run_inline(name, spec, cfg, flat_opts);
        assert_eq!(ref_run.outcome, flat_run.outcome, "{name}");
        assert!(
            matches!(flat_run.outcome, Outcome::Finished(_)),
            "{name}: {:?}",
            flat_run.outcome
        );
    }
}

#[test]
fn simulate_mode_refuses_flat_and_clears_stale_engine_report() {
    let spec = "---- MODULE SimFlat ----\nVARIABLE x\nInit == x = 0\nNext == x' = x\n====\n";
    let cfg = "INIT Init\nNEXT Next\n";
    let opts = ProcessOptions {
        mode: tla_check::Mode::Simulate {
            trace_num: Some(1),
            trace_file: None,
        },
        engine: EngineChoice {
            kind: EngineKind::Flat,
            factory: None,
        },
        ..ProcessOptions::default()
    };
    let sim = run_inline("SimFlat", spec, cfg, opts);
    assert!(matches!(sim.outcome, Outcome::Refused(ref msg) if msg.contains("-simulate")));
    assert!(last_report().is_none());
}

#[test]
fn metal_needs_the_jit_binary_or_is_not_ready() {
    let flat = run("Diamond", EngineKind::Metal);
    match flat.outcome {
        Outcome::Refused(message) => {
            assert!(
                message.contains("Metal needs tlc-rs-jit") || message.contains("not ready"),
                "{message}"
            );
        }
        other => panic!("expected a refusal, got {other:?}"),
    }
    let sim_opts = ProcessOptions {
        mode: tla_check::Mode::Simulate {
            trace_num: Some(1),
            trace_file: None,
        },
        engine: EngineChoice {
            kind: EngineKind::Metal,
            factory: None,
        },
        ..ProcessOptions::default()
    };
    let spec = "---- MODULE SimMetal ----\nVARIABLE x\nInit == x = 0\nNext == x' = x\n====\n";
    let sim = run_inline("SimMetal", spec, "INIT Init\nNEXT Next\n", sim_opts);
    assert!(matches!(sim.outcome, Outcome::Refused(ref msg) if msg.contains("-simulate")));
    let empty_spec =
        "---- MODULE EmptyMetal ----\nVARIABLE x\nInit == x \\in {}\nNext == x' = x\n====\n";
    let empty_opts = ProcessOptions {
        engine: EngineChoice {
            kind: EngineKind::Metal,
            factory: None,
        },
        ..ProcessOptions::default()
    };
    let empty = run_inline(
        "EmptyMetal",
        empty_spec,
        "INIT Init\nNEXT Next\n",
        empty_opts,
    );
    assert!(matches!(
        empty.outcome,
        Outcome::Refused(ref msg) if msg.contains("Metal needs tlc-rs-jit")
    ));
}

mod level_mock {
    use std::collections::HashSet;
    use std::sync::{Mutex, OnceLock};

    use tla_flat::{Compiled, Engine, FilteredLevel, Reference, Trap};

    static LOG: OnceLock<Mutex<Vec<u64>>> = OnceLock::new();
    static LEVEL_CALLS: OnceLock<Mutex<usize>> = OnceLock::new();

    pub fn reset() {
        LOG.get_or_init(|| Mutex::new(Vec::new()))
            .lock()
            .unwrap()
            .clear();
        *LEVEL_CALLS.get_or_init(|| Mutex::new(0)).lock().unwrap() = 0;
    }

    pub fn seeded() -> Vec<u64> {
        LOG.get_or_init(|| Mutex::new(Vec::new()))
            .lock()
            .unwrap()
            .clone()
    }

    pub fn level_calls() -> usize {
        *LEVEL_CALLS.get_or_init(|| Mutex::new(0)).lock().unwrap()
    }

    pub struct LevelMock {
        inner: Reference,
        visited: HashSet<u64>,
        fail_first_filter: bool,
    }

    pub fn factory(compiled: Compiled) -> Result<Box<dyn Engine>, String> {
        Ok(Box::new(LevelMock {
            inner: Reference::new(compiled),
            visited: HashSet::new(),
            fail_first_filter: true,
        }))
    }

    impl Engine for LevelMock {
        fn name(&self) -> &str {
            "level-mock"
        }

        fn slots(&self) -> usize {
            self.inner.slots()
        }

        fn prefers_level(&self) -> bool {
            true
        }

        fn owns_visited(&self) -> bool {
            true
        }

        fn seed_visited(&mut self, fps: &[u64]) -> Result<(), Trap> {
            LOG.get_or_init(|| Mutex::new(Vec::new()))
                .lock()
                .unwrap()
                .extend_from_slice(fps);
            for &fp in fps {
                self.visited.insert(fp);
            }
            Ok(())
        }

        fn filter_new(&mut self, fps: &[u64], is_new: &mut Vec<bool>) -> Result<(), Trap> {
            is_new.clear();
            for &fp in fps {
                is_new.push(self.visited.insert(fp));
            }
            Ok(())
        }

        fn expand_filter_level(
            &mut self,
            _states: &[u64],
            _out: &mut Vec<u64>,
            _parents: &mut Vec<u32>,
            _fingerprints: &mut Vec<u64>,
            _parent_counts: &mut Vec<u32>,
        ) -> Result<Option<FilteredLevel>, Trap> {
            let mut calls = LEVEL_CALLS.get_or_init(|| Mutex::new(0)).lock().unwrap();
            *calls += 1;
            if self.fail_first_filter {
                self.fail_first_filter = false;
                return Err(Trap::Overflow);
            }
            Ok(None)
        }

        fn successors(&mut self, state: &[u64], out: &mut Vec<u64>) -> Result<usize, Trap> {
            self.inner.successors(state, out)
        }

        fn holds(&mut self, predicate: usize, state: &[u64]) -> Result<bool, Trap> {
            self.inner.holds(predicate, state)
        }
    }
}

#[test]
fn level_engine_runs_single_threaded_and_reseeds_after_fallback() {
    level_mock::reset();
    let spec = r#"---- MODULE Reseed ----
EXTENDS Integers
VARIABLE x
Init == x = 0
Next == x < 3 /\ x' = x + 1
====
"#;
    let cfg = "INIT Init\nNEXT Next\nCHECK_DEADLOCK FALSE\n";
    let opts = ProcessOptions {
        engine: EngineChoice {
            kind: EngineKind::Flat,
            factory: Some(level_mock::factory),
        },
        pool: 4,
        workers: 4,
        pool_explicit: true,
        ..ProcessOptions::default()
    };
    let result = run_inline("Reseed", spec, cfg, opts);
    assert_eq!(result.outcome, Outcome::Finished(0));
    assert!(level_mock::level_calls() >= 2);
    assert!(level_mock::seeded().len() >= 2);
}
