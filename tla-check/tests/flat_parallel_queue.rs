use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Mutex;

use tla_check::{
    last_report, process, EngineChoice, EngineKind, Outcome, ProcessOptions, ProcessRequest,
};
use tla_msg::limits::{self, Kind as LimitKind, Settings as LimitSettings};
use tla_msg::telemetry::{self, Control};

static TEST_LOCK: Mutex<()> = Mutex::new(());
static SEQ: AtomicU64 = AtomicU64::new(0);
static PAUSE_CALLS: AtomicUsize = AtomicUsize::new(0);
static PAUSE_TARGET: Mutex<Option<PathBuf>> = Mutex::new(None);

struct PausingRefEngine(tla_flat::Reference);

impl tla_flat::Engine for PausingRefEngine {
    fn name(&self) -> &str {
        "pausing-ref"
    }

    fn slots(&self) -> usize {
        self.0.slots()
    }

    fn successors(&mut self, state: &[u64], out: &mut Vec<u64>) -> Result<usize, tla_flat::Trap> {
        let count = self.0.successors(state, out)?;
        if PAUSE_CALLS.fetch_add(1, Ordering::SeqCst) == 40 {
            if let Some(dir) = PAUSE_TARGET
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone()
            {
                telemetry::state().set_pause_dir(Some(dir));
                telemetry::state().request(Control::Pause);
            }
        }
        Ok(count)
    }

    fn holds(&mut self, index: usize, state: &[u64]) -> Result<bool, tla_flat::Trap> {
        self.0.holds(index, state)
    }
}

fn pausing_ref_factory(compiled: tla_flat::Compiled) -> Result<Box<dyn tla_flat::Engine>, String> {
    Ok(Box::new(PausingRefEngine(tla_flat::Reference::new(
        compiled,
    ))))
}

struct Run {
    outcome: Outcome,
    lines: Vec<String>,
    flat_states: u64,
    interpreted_states: u64,
    trapped: u64,
}

struct GlobalReset;

impl Drop for GlobalReset {
    fn drop(&mut self) {
        telemetry::state().reset();
        limits::state().configure(LimitSettings::default());
    }
}

fn temp_dir(name: &str) -> PathBuf {
    let id = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("tlcrs-fpq-{name}-{}-{id}", std::process::id()));
    fs::create_dir_all(&dir).expect("mkdir");
    dir
}

fn run_spec(
    name: &str,
    tla: &str,
    cfg: &str,
    kind: EngineKind,
    pool: usize,
    recover: Option<String>,
) -> Run {
    let dir = temp_dir(name);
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
            engine: EngineChoice {
                kind,
                factory: None,
            },
            pool,
            workers: pool,
            pool_explicit: pool > 1,
            fp_index: 0,
            seed: 1,
            recover,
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
        trapped: report.trapped,
    }
}

fn state_summary(lines: &[String]) -> &str {
    lines
        .iter()
        .find(|line| line.contains("distinct states found"))
        .map(String::as_str)
        .expect("state summary line")
}

fn distinct_count(lines: &[String]) -> u64 {
    let line = state_summary(lines);
    let marker = " states generated, ";
    let after = line.split_once(marker).expect("generated marker").1;
    after
        .split_whitespace()
        .next()
        .expect("distinct token")
        .parse()
        .expect("distinct u64")
}

#[test]
fn parallel_flat_invariant_violation_at_depth_matches_interpreter() {
    let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _reset = GlobalReset;
    let tla = r#"---- MODULE ParInv ----
EXTENDS Naturals
VARIABLES a, b, c
TypeOK == a \in 0..5 /\ b \in 0..5 /\ c \in 0..5
Init == a = 0 /\ b = 0 /\ c = 0
Next ==
    \/ (a < 5 /\ a' = a + 1 /\ UNCHANGED <<b, c>>)
    \/ (b < 5 /\ b' = b + 1 /\ UNCHANGED <<a, c>>)
    \/ (c < 5 /\ c' = c + 1 /\ UNCHANGED <<a, b>>)
Inv == a + b + c < 4
===="#;
    let cfg = "INIT Init\nNEXT Next\nINVARIANT TypeOK\nINVARIANT Inv\nCHECK_DEADLOCK FALSE\n";
    let interp = run_spec("ParInv", tla, cfg, EngineKind::Interp, 4, None);
    let flat = run_spec("ParInv", tla, cfg, EngineKind::Flat, 4, None);
    assert_eq!(flat.outcome, interp.outcome);
    assert!(flat
        .lines
        .iter()
        .any(|l| l.contains("Invariant Inv is violated")));
    assert!(flat.flat_states > 0);
    assert_eq!(flat.interpreted_states, 0);
    assert_eq!(flat.trapped, 0);
    assert!(flat.lines.iter().any(|l| l.contains("State 4:")));
}

#[test]
fn parallel_flat_deadlock_at_depth_matches_interpreter() {
    let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _reset = GlobalReset;
    let tla = r#"---- MODULE ParDead ----
EXTENDS Naturals
VARIABLES x, y
TypeOK == x \in 0..3 /\ y \in 0..3
Init == x = 0 /\ y = 0
Next ==
    \/ (x < 3 /\ x' = x + 1 /\ y' = y)
    \/ (y < 2 /\ x' = x /\ y' = y + 1)
===="#;
    let cfg = "INIT Init\nNEXT Next\nINVARIANT TypeOK\nCHECK_DEADLOCK TRUE\n";
    let interp = run_spec("ParDead", tla, cfg, EngineKind::Interp, 4, None);
    let flat = run_spec("ParDead", tla, cfg, EngineKind::Flat, 4, None);
    assert_eq!(flat.outcome, interp.outcome);
    assert!(flat.lines.iter().any(|l| l.contains("Deadlock reached.")));
    assert!(flat.lines.iter().any(|l| l.contains("State 6:")));
    assert!(flat.flat_states > 0);
    assert_eq!(flat.interpreted_states, 0);
    assert_eq!(flat.trapped, 0);
}

#[test]
fn parallel_flat_trap_in_next_and_inv_error_materialize_and_match() {
    let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _reset = GlobalReset;
    let tla_next = r#"---- MODULE ParTrapNext ----
EXTENDS Naturals
VARIABLE x
TypeOK == x \in 0..4
Init == x = 0
Next ==
    \/ (x < 3 /\ x' = x + 1)
    \/ (x = 3 /\ x' = 1 \div 0)
===="#;
    let cfg = "INIT Init\nNEXT Next\nINVARIANT TypeOK\nCHECK_DEADLOCK FALSE\n";
    let interp = run_spec("ParTrapNext", tla_next, cfg, EngineKind::Interp, 4, None);
    let flat = run_spec("ParTrapNext", tla_next, cfg, EngineKind::Flat, 4, None);
    assert_eq!(flat.outcome, interp.outcome);
    assert!(flat.flat_states > 0);
    assert!(flat.trapped > 0);
    assert!(flat.interpreted_states > 0);

    let tla_inv = r#"---- MODULE ParInvErr ----
EXTENDS Naturals
VARIABLE x
TypeOK == x \in 0..4
Init == x = 0
Next == x < 4 /\ x' = x + 1
Inv == IF x = 3 THEN (1 \div (x - 3)) = 0 ELSE TRUE
===="#;
    let cfg_inv = "INIT Init\nNEXT Next\nINVARIANT TypeOK\nINVARIANT Inv\nCHECK_DEADLOCK FALSE\n";
    let interp_inv = run_spec("ParInvErr", tla_inv, cfg_inv, EngineKind::Interp, 4, None);
    let flat_inv = run_spec("ParInvErr", tla_inv, cfg_inv, EngineKind::Flat, 4, None);
    assert_eq!(flat_inv.outcome, interp_inv.outcome);
    assert!(flat_inv.flat_states > 0);
    assert!(flat_inv.trapped > 0);
}

#[test]
fn parallel_flat_symmetry_matches_interpreter_without_fallbacks() {
    let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _reset = GlobalReset;
    let tla = r#"---- MODULE ParSym ----
EXTENDS Naturals, TLC
CONSTANT Nodes
VARIABLES active, counts
Sym == Permutations(Nodes)
TypeOK == active \subseteq Nodes /\ counts \in [Nodes -> 0..2]
Init == active = {} /\ counts = [n \in Nodes |-> 0]
Next ==
    \E n \in Nodes :
        \/ (n \notin active /\ active' = active \cup {n} /\ UNCHANGED counts)
        \/ (counts[n] < 2 /\ counts' = [counts EXCEPT ![n] = @ + 1] /\ UNCHANGED active)
===="#;
    let cfg = "CONSTANT Nodes = {n1, n2, n3}\nSYMMETRY Sym\nINIT Init\nNEXT Next\nINVARIANT TypeOK\nCHECK_DEADLOCK FALSE\n";
    let interp = run_spec("ParSym", tla, cfg, EngineKind::Interp, 4, None);
    let flat = run_spec("ParSym", tla, cfg, EngineKind::Flat, 4, None);
    assert_eq!(flat.outcome, interp.outcome);
    assert_eq!(state_summary(&flat.lines), state_summary(&interp.lines));
    assert!(flat.flat_states > 0);
    assert_eq!(flat.interpreted_states, 0);
    assert_eq!(flat.trapped, 0);
}

#[test]
fn parallel_flat_pause_saves_nonempty_queue_and_recovers_exact_distinct() {
    let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _reset = GlobalReset;
    let tla = r#"---- MODULE ParPause ----
EXTENDS Naturals
VARIABLE f
TypeOK == f \in [1..4 -> 0..5]
Init == f = [i \in 1..4 |-> 0]
Next == \E i \in 1..4 : f[i] < 5 /\ f' = [f EXCEPT ![i] = @ + 1]
===="#;
    let cfg = "INIT Init\nNEXT Next\nINVARIANT TypeOK\nCHECK_DEADLOCK FALSE\n";
    let expected = run_spec("ParPause", tla, cfg, EngineKind::Flat, 4, None);
    assert_eq!(expected.outcome, Outcome::Finished(0));
    let expected_distinct = distinct_count(&expected.lines);
    assert_eq!(expected_distinct, 1296);
    assert_eq!(expected.interpreted_states, 0);
    assert_eq!(expected.trapped, 0);

    let pause_dir = temp_dir("ParPauseCkpt");
    let tla_dir = temp_dir("ParPauseSpec");
    let tla_path = tla_dir.join("ParPause.tla");
    let cfg_path = tla_dir.join("ParPause.cfg");
    fs::write(&tla_path, tla).expect("write tla");
    fs::write(&cfg_path, cfg).expect("write cfg");

    telemetry::state().reset();
    limits::state().configure(LimitSettings::default());
    tla_msg::sink::reset();
    PAUSE_CALLS.store(0, Ordering::SeqCst);
    *PAUSE_TARGET.lock().unwrap_or_else(|e| e.into_inner()) = Some(pause_dir.clone());

    let paused_outcome = process(&ProcessRequest {
        tla: tla_path,
        cfg: cfg_path,
        cfg_display: "ParPause.cfg".to_string(),
        standard_modules: None,
        options: ProcessOptions {
            engine: EngineChoice {
                kind: EngineKind::Flat,
                factory: Some(pausing_ref_factory),
            },
            pool: 4,
            workers: 4,
            pool_explicit: true,
            fp_index: 0,
            seed: 1,
            ..ProcessOptions::default()
        },
    });
    *PAUSE_TARGET.lock().unwrap_or_else(|e| e.into_inner()) = None;
    let saved = telemetry::state().saved_checkpoint();
    telemetry::state().reset();
    limits::state().configure(LimitSettings::default());

    assert!(
        matches!(paused_outcome, Outcome::Stopped(hit) if hit.kind == LimitKind::Pause),
        "expected pause stop, got {paused_outcome:?}"
    );
    let saved_dir = saved.expect("saved checkpoint path");
    assert!(saved_dir.exists());

    let recovered = run_spec(
        "ParPause",
        tla,
        cfg,
        EngineKind::Interp,
        1,
        Some(saved_dir.to_string_lossy().into_owned()),
    );
    let _ = fs::remove_dir_all(&pause_dir);
    let _ = fs::remove_dir_all(&tla_dir);
    let rec_line = recovered
        .lines
        .iter()
        .find(|line| line.starts_with("Recovery completed. "))
        .expect("recovery summary line");
    let after_prefix = rec_line
        .strip_prefix("Recovery completed. ")
        .expect("prefix");
    let (examined_str, rest) = after_prefix
        .split_once(" states examined. ")
        .expect("examined");
    let queue_str = rest.split_once(" states on queue.").expect("queue").0;
    let examined: u64 = examined_str.parse().expect("examined u64");
    let queued: u64 = queue_str.parse().expect("queued u64");
    assert!(examined > 0 && examined < 1296, "examined={examined}");
    assert!(queued > 0, "queued={queued}");
    assert_eq!(recovered.outcome, Outcome::Finished(0));
    assert_eq!(distinct_count(&recovered.lines), expected_distinct);
}
