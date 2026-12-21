use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use tla_check::{
    last_report, process, EngineChoice, EngineFactory, EngineKind, Outcome, ProcessOptions,
    ProcessRequest,
};

static TEST_LOCK: Mutex<()> = Mutex::new(());
static SEQ: AtomicU64 = AtomicU64::new(0);

struct Run {
    outcome: Outcome,
    lines: Vec<String>,
    flat_states: u64,
    interpreted_states: u64,
    refusals: Vec<String>,
}

struct LevelMockEngine(tla_flat::Reference);

impl tla_flat::Engine for LevelMockEngine {
    fn name(&self) -> &'static str {
        "mock-level"
    }

    fn slots(&self) -> usize {
        self.0.slots()
    }

    fn successors(&mut self, state: &[u64], out: &mut Vec<u64>) -> Result<usize, tla_flat::Trap> {
        self.0.successors(state, out)
    }

    fn holds(&mut self, index: usize, state: &[u64]) -> Result<bool, tla_flat::Trap> {
        self.0.holds(index, state)
    }

    fn prefers_level(&self) -> bool {
        true
    }
}

struct VisitedMockEngine(tla_flat::Reference);

impl tla_flat::Engine for VisitedMockEngine {
    fn name(&self) -> &'static str {
        "mock-visited"
    }

    fn slots(&self) -> usize {
        self.0.slots()
    }

    fn successors(&mut self, state: &[u64], out: &mut Vec<u64>) -> Result<usize, tla_flat::Trap> {
        self.0.successors(state, out)
    }

    fn holds(&mut self, index: usize, state: &[u64]) -> Result<bool, tla_flat::Trap> {
        self.0.holds(index, state)
    }

    fn owns_visited(&self) -> bool {
        true
    }
}

fn mock_ref_factory(compiled: tla_flat::Compiled) -> Result<Box<dyn tla_flat::Engine>, String> {
    Ok(Box::new(tla_flat::Reference::new(compiled)))
}

fn mock_level_factory(compiled: tla_flat::Compiled) -> Result<Box<dyn tla_flat::Engine>, String> {
    Ok(Box::new(LevelMockEngine(tla_flat::Reference::new(
        compiled,
    ))))
}

fn mock_visited_factory(compiled: tla_flat::Compiled) -> Result<Box<dyn tla_flat::Engine>, String> {
    Ok(Box::new(VisitedMockEngine(tla_flat::Reference::new(
        compiled,
    ))))
}

fn run_spec(
    name: &str,
    tla: &str,
    cfg: &str,
    kind: EngineKind,
    pool: usize,
    factory: Option<EngineFactory>,
) -> Run {
    let id = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir: PathBuf =
        std::env::temp_dir().join(format!("tlcrs-flive-{name}-{}-{id}", std::process::id()));
    fs::create_dir_all(&dir).expect("mkdir");
    let tla_path = dir.join(format!("{name}.tla"));
    let cfg_path = dir.join(format!("{name}.cfg"));
    fs::write(&tla_path, tla).expect("write tla");
    fs::write(&cfg_path, cfg).expect("write cfg");
    tla_msg::sink::reset();
    let outcome = process(&ProcessRequest {
        tla: tla_path,
        cfg: cfg_path,
        cfg_display: format!("{name}.cfg"),
        standard_modules: None,
        options: ProcessOptions {
            engine: EngineChoice { kind, factory },
            pool,
            workers: pool,
            pool_explicit: pool > 1,
            fp_index: 0,
            seed: 1,
            ..ProcessOptions::default()
        },
    });
    let _ = fs::remove_dir_all(&dir);
    let lines = tla_msg::sink::take()
        .iter()
        .flat_map(|text| text.lines().map(str::to_string))
        .collect();
    let report = last_report().unwrap_or_default();
    Run {
        outcome,
        lines,
        flat_states: report.flat_states,
        interpreted_states: report.interpreted_states,
        refusals: report.refusals,
    }
}

fn state_summary(lines: &[String]) -> &str {
    lines
        .iter()
        .find(|line| line.contains("distinct states found"))
        .map(String::as_str)
        .expect("state summary line")
}

#[test]
fn flat_liveness_pass_specs_match_interpreter_single_and_parallel() {
    let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let tla = r#"---- MODULE LivePass ----
EXTENDS Naturals
VARIABLE x
TypeOK == x \in 0..2
Init == x = 0
Step == x' = (x + 1) % 3
Next == Step
Spec == Init /\ [][Next]_x /\ WF_x(Step)
AlwaysZero == []<>(x = 0)
LeadsToTwo == (x = 0) ~> (x = 2)
====
"#;
    let cfg = "SPECIFICATION Spec\nINVARIANT TypeOK\nPROPERTY AlwaysZero LeadsToTwo\n";
    let interp = run_spec("LivePass", tla, cfg, EngineKind::Interp, 1, None);
    assert_eq!(interp.outcome, Outcome::Finished(0));
    for kind in [EngineKind::Flat, EngineKind::Auto] {
        for pool in [1, 4] {
            let got = run_spec("LivePass", tla, cfg, kind, pool, None);
            assert_eq!(got.outcome, interp.outcome, "{kind:?} pool={pool}");
            assert_eq!(
                state_summary(&got.lines),
                state_summary(&interp.lines),
                "{kind:?} pool={pool}"
            );
            assert!(got.flat_states > 0, "{kind:?} pool={pool}");
            assert_eq!(got.interpreted_states, 0, "{kind:?} pool={pool}");
        }
    }
}

#[test]
fn flat_liveness_violation_stuttering_and_lasso_match_interpreter() {
    let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let stutter_tla = r#"---- MODULE LiveStutter ----
EXTENDS Naturals
VARIABLE x
TypeOK == x \in 0..1
Init == x = 0
Next == x = 0 /\ x' = 1
Spec == Init /\ [][Next]_x
Prop == <>(x = 0) /\ [](x = 0 => <> (x = 1)) /\ []<>(x = 0)
====
"#;
    let stutter_cfg = "SPECIFICATION Spec\nINVARIANT TypeOK\nPROPERTY Prop\nCHECK_DEADLOCK FALSE\n";
    let lasso_tla = r#"---- MODULE LiveLasso ----
EXTENDS Naturals
VARIABLE x
TypeOK == x \in 0..2
Init == x = 0
Next ==
    \/ (x = 0 /\ x' = 1)
    \/ (x = 1 /\ x' = 2)
    \/ (x = 2 /\ x' = 1)
Spec == Init /\ [][Next]_x
Prop == []<>(x = 0)
====
"#;
    let lasso_cfg = "SPECIFICATION Spec\nINVARIANT TypeOK\nPROPERTY Prop\n";
    for (name, tla, cfg) in [
        ("LiveStutter", stutter_tla, stutter_cfg),
        ("LiveLasso", lasso_tla, lasso_cfg),
    ] {
        let interp = run_spec(name, tla, cfg, EngineKind::Interp, 1, None);
        assert_eq!(
            interp.outcome,
            Outcome::Finished(tla_msg::ec::TLC_TEMPORAL_PROPERTY_VIOLATED),
            "{name} interp"
        );
        for pool in [1, 4] {
            let flat = run_spec(name, tla, cfg, EngineKind::Flat, pool, None);
            assert_eq!(flat.outcome, interp.outcome, "{name} pool={pool}");
            assert!(
                flat.lines
                    .iter()
                    .any(|line| line.contains("Temporal properties were violated")),
                "{name} pool={pool}: {:?}",
                flat.lines
            );
            assert!(flat.flat_states > 0, "{name} pool={pool}");
            assert_eq!(flat.interpreted_states, 0, "{name} pool={pool}");
        }
    }
}

#[test]
fn flat_liveness_constraint_excludes_out_of_model_successors() {
    let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let tla = r#"---- MODULE LiveConstraint ----
EXTENDS Naturals
VARIABLE x
TypeOK == x \in 0..3
Init == x = 0
Next == x' = (x + 1) % 4
Bound == x <= 1
Spec == Init /\ [][Next]_x
Prop == []<>(x = 2)
====
"#;
    let cfg = "SPECIFICATION Spec\nCONSTRAINT Bound\nINVARIANT TypeOK\nPROPERTY Prop\n";
    let interp = run_spec("LiveConstraint", tla, cfg, EngineKind::Interp, 1, None);
    assert_eq!(
        interp.outcome,
        Outcome::Finished(tla_msg::ec::TLC_TEMPORAL_PROPERTY_VIOLATED)
    );
    for pool in [1, 4] {
        let flat = run_spec("LiveConstraint", tla, cfg, EngineKind::Flat, pool, None);
        assert_eq!(flat.outcome, interp.outcome, "pool={pool}");
        assert_eq!(
            state_summary(&flat.lines),
            state_summary(&interp.lines),
            "pool={pool}"
        );
        assert!(flat.flat_states > 0, "pool={pool}");
        assert_eq!(flat.interpreted_states, 0, "pool={pool}");
    }
}

#[test]
fn flat_liveness_symmetry_matches_interpreter_single_and_parallel() {
    let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let tla = r#"---- MODULE LiveSym ----
EXTENDS TLC
CONSTANT Nodes
VARIABLE cur
Sym == Permutations(Nodes)
TypeOK == cur \in Nodes
Init == cur \in Nodes
Next == \E n \in Nodes : cur' = n
Spec == Init /\ [][Next]_cur /\ WF_cur(Next)
Pass == \A n \in Nodes : [](cur = n => <>(cur # n))
Fail == \A n \in Nodes : []<>(cur = n)
====
"#;
    for (label, prop) in [("pass", "Pass"), ("fail", "Fail")] {
        let cfg = format!(
            "CONSTANT Nodes = {{n1, n2}}\nSYMMETRY Sym\nSPECIFICATION Spec\nINVARIANT TypeOK\nPROPERTY {prop}\n"
        );
        let interp = run_spec("LiveSym", tla, &cfg, EngineKind::Interp, 1, None);
        for pool in [1, 4] {
            let flat = run_spec("LiveSym", tla, &cfg, EngineKind::Flat, pool, None);
            assert_eq!(flat.outcome, interp.outcome, "{label} pool={pool}");
            assert!(flat.flat_states > 0, "{label} pool={pool}");
            assert_eq!(flat.interpreted_states, 0, "{label} pool={pool}");
        }
    }
}

struct TrapOnOneEngine(tla_flat::Reference);

impl tla_flat::Engine for TrapOnOneEngine {
    fn name(&self) -> &'static str {
        "mock-trap-on-one"
    }

    fn slots(&self) -> usize {
        self.0.slots()
    }

    fn successors(&mut self, state: &[u64], out: &mut Vec<u64>) -> Result<usize, tla_flat::Trap> {
        if state.first() == Some(&1) {
            return Err(tla_flat::Trap::Program {
                code: 1,
                message: "fallback on 1".to_string(),
            });
        }
        self.0.successors(state, out)
    }

    fn holds(&mut self, index: usize, state: &[u64]) -> Result<bool, tla_flat::Trap> {
        self.0.holds(index, state)
    }
}

fn mock_trap_factory(compiled: tla_flat::Compiled) -> Result<Box<dyn tla_flat::Engine>, String> {
    Ok(Box::new(TrapOnOneEngine(tla_flat::Reference::new(
        compiled,
    ))))
}

#[test]
fn flat_liveness_hybrid_fallback_preserves_edges_and_verdict() {
    let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let tla = r#"---- MODULE LiveHybrid ----
EXTENDS Naturals
VARIABLE x
TypeOK == x \in 0..2
Init == x = 0
Next ==
    \/ (x = 0 /\ x' = 1)
    \/ (x = 1 /\ x' = 2)
    \/ (x = 2 /\ x' = 1)
Spec == Init /\ [][Next]_x
Prop == []<>(x = 0)
====
"#;
    let cfg = "SPECIFICATION Spec\nINVARIANT TypeOK\nPROPERTY Prop\n";
    let interp = run_spec("LiveHybrid", tla, cfg, EngineKind::Interp, 1, None);
    assert_eq!(
        interp.outcome,
        Outcome::Finished(tla_msg::ec::TLC_TEMPORAL_PROPERTY_VIOLATED)
    );
    for pool in [1, 4] {
        let flat = run_spec(
            "LiveHybrid",
            tla,
            cfg,
            EngineKind::Flat,
            pool,
            Some(mock_trap_factory),
        );
        assert_eq!(flat.outcome, interp.outcome, "pool={pool}");
        assert_eq!(
            state_summary(&flat.lines),
            state_summary(&interp.lines),
            "pool={pool}"
        );
        assert!(flat.flat_states > 0, "pool={pool}");
        assert!(flat.interpreted_states > 0, "pool={pool}");
    }
}

#[test]
fn flat_liveness_deadlock_and_invariant_stop_before_liveness() {
    let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dl_tla = r#"---- MODULE LiveDeadlock ----
EXTENDS Naturals
VARIABLE x
TypeOK == x \in 0..1
Init == x = 0
Next == x = 0 /\ x' = 1
Spec == Init /\ [][Next]_x
Prop == []<>(x = 0)
====
"#;
    let dl_cfg = "SPECIFICATION Spec\nINVARIANT TypeOK\nPROPERTY Prop\nCHECK_DEADLOCK TRUE\n";
    let inv_tla = r#"---- MODULE LiveInvFail ----
EXTENDS Naturals
VARIABLE x
TypeOK == x \in 0..1
Safe == x = 0
Init == x = 0
Next == x' = 1 - x
Spec == Init /\ [][Next]_x
Prop == []<>(x = 0)
====
"#;
    let inv_cfg = "SPECIFICATION Spec\nINVARIANT TypeOK Safe\nPROPERTY Prop\n";
    for (name, tla, cfg, expected) in [
        (
            "LiveDeadlock",
            dl_tla,
            dl_cfg,
            Outcome::Finished(tla_msg::ec::TLC_DEADLOCK_REACHED),
        ),
        (
            "LiveInvFail",
            inv_tla,
            inv_cfg,
            Outcome::Finished(tla_msg::ec::TLC_INVARIANT_VIOLATED_BEHAVIOR),
        ),
    ] {
        for pool in [1, 4] {
            let flat = run_spec(name, tla, cfg, EngineKind::Flat, pool, None);
            assert_eq!(flat.outcome, expected, "{name} pool={pool}");
            assert!(
                !flat
                    .lines
                    .iter()
                    .any(|line| line.contains("Temporal properties were violated")),
                "{name} pool={pool}: {:?}",
                flat.lines
            );
        }
    }
}

#[test]
fn metal_and_level_batch_gpu_refuse_liveness_cleanly() {
    let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let tla = "---- MODULE LiveGpuPolicy ----\nEXTENDS Naturals\nVARIABLE x\nTypeOK == x \\in 0..1\nInit == x = 0\nNext == x' = 1 - x\nSpec == Init /\\ [][Next]_x /\\ WF_x(Next)\nProp == []<>(x = 0)\n====\n";
    let cfg = "SPECIFICATION Spec\nINVARIANT TypeOK\nPROPERTY Prop\n";
    let m = run_spec(
        "LiveGpuPolicy",
        tla,
        cfg,
        EngineKind::Metal,
        1,
        Some(mock_ref_factory),
    );
    assert!(
        matches!(m.outcome, Outcome::Refused(ref msg) if msg.contains("Metal GPU are not supported"))
    );
    for factory in [mock_level_factory as EngineFactory, mock_visited_factory] {
        let gf = run_spec(
            "LiveGpuPolicy",
            tla,
            cfg,
            EngineKind::Flat,
            1,
            Some(factory),
        );
        assert!(
            matches!(gf.outcome, Outcome::Refused(ref msg) if msg.contains("level-batch GPU engines"))
        );
        let ga = run_spec(
            "LiveGpuPolicy",
            tla,
            cfg,
            EngineKind::Auto,
            1,
            Some(factory),
        );
        assert_eq!(ga.outcome, Outcome::Finished(0));
        assert_eq!(ga.flat_states, 0);
        assert!(ga
            .refusals
            .iter()
            .any(|msg| msg.contains("level-batch GPU engines")));
    }
}

#[test]
fn flat_liveness_random_and_seen_stats_match_interpreter() {
    let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let rand_tla = "---- MODULE LiveRandomAba ----\nEXTENDS Naturals, TLC\nVARIABLE x\nTypeOK == x \\in 0..5\nInit == x = 0\nNext == x' = (x + 1) % 6\nSpec == Init /\\ [][Next]_x /\\ WF_x(Next)\nProp == []<>(PrintT(<<x, RandomElement(0..999999)>>) /\\ x >= 0)\n====\n";
    let cfg = "SPECIFICATION Spec\nINVARIANT TypeOK\nPROPERTY Prop\n";
    let draws = |lines: &[String]| -> Vec<String> {
        let mut v: Vec<_> = lines
            .iter()
            .filter(|l| l.starts_with("<<"))
            .cloned()
            .collect();
        v.sort();
        v
    };
    let ri = run_spec("LiveRandomAba", rand_tla, cfg, EngineKind::Interp, 1, None);
    assert_eq!(ri.outcome, Outcome::Finished(0));
    let expected = draws(&ri.lines);
    assert!(expected.len() >= 6, "{expected:?}");
    for kind in [EngineKind::Flat, EngineKind::Auto] {
        for pool in [1, 4] {
            let got = run_spec("LiveRandomAba", rand_tla, cfg, kind, pool, None);
            assert_eq!(got.outcome, ri.outcome, "{kind:?} pool={pool}");
            assert_eq!(draws(&got.lines), expected, "{kind:?} pool={pool}");
            assert!(got.flat_states > 0 && got.interpreted_states == 0);
        }
    }
    let stats_tla = "---- MODULE LiveSeenStats ----\nEXTENDS Naturals, TLC\nVARIABLE x\nTypeOK == x \\in 0..1\nInit == x = 0\nNext == x' = 1 - x\nSpec == Init /\\ [][Next]_x /\\ WF_x(Next)\nProp == (x = 1) ~> (x = 1 /\\ PrintT(<<x, TLCGet(\"stats\").generated>>) /\\ TLCGet(\"stats\").generated = 3)\n====\n";
    let si = run_spec("LiveSeenStats", stats_tla, cfg, EngineKind::Interp, 1, None);
    let expected_stats = draws(&si.lines);
    assert!(
        expected_stats.iter().any(|l| l == "<<1, 3>>"),
        "{expected_stats:?}"
    );
    for kind in [EngineKind::Flat, EngineKind::Auto] {
        let got = run_spec("LiveSeenStats", stats_tla, cfg, kind, 1, None);
        assert_eq!(got.outcome, si.outcome, "{kind:?}");
        assert_eq!(draws(&got.lines), expected_stats, "{kind:?}");
        assert!(got.flat_states > 0 && got.interpreted_states == 0);
    }
}
