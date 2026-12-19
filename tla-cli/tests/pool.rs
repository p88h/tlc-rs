//! The search with more than one worker (card CD-TLARS-108), with the `tlc-rs` binary as a process,
//! on the versioned fixtures of `xtask/check-fixtures`.
//!
//! - `the_pool_runs_the_requested_number_of_workers` must fail on the code before the card: the
//!   binary showed the number of workers and searched with one thread. The pool prints the line
//!   `tlc-rs lock stats: workers=N ...` on the error output when `TLARS_LOCK_STATS` is set.
//! - `a_search_with_more_workers_gives_the_verdict_totals_and_trace_of_one_worker` holds the
//!   parity: the exit code, the totals of a complete search, the depth, and the error with its
//!   trace are those of one worker. It passes before the card and must stay green after it.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// A new folder with the check fixtures.
struct Folder {
    dir: PathBuf,
}

impl Folder {
    fn new(label: &str) -> Folder {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("pool-{label}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create the test folder");
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../xtask/check-fixtures");
        for entry in fs::read_dir(fixtures).expect("read the fixtures") {
            let path = entry.expect("entry").path();
            let spec = matches!(
                path.extension().and_then(|e| e.to_str()),
                Some("tla" | "cfg")
            );
            if path.is_file() && spec {
                fs::copy(&path, dir.join(path.file_name().expect("name"))).expect("copy");
            }
        }
        Folder { dir }
    }

    fn run(&self, spec: &str, workers: usize, stats: bool) -> Output {
        let mut command = Command::new(env!("CARGO_BIN_EXE_tlc-rs"));
        command
            .current_dir(&self.dir)
            .args(["-workers", &workers.to_string(), "-fp", "0", "-seed", "1"])
            .args(["-config", &format!("{spec}.cfg"), &format!("{spec}.tla")]);
        for (name, _) in std::env::vars() {
            if name.starts_with("TLCRS_") || name == "TLARS_LOCK_STATS" {
                command.env_remove(name);
            }
        }
        if stats {
            command.env("TLARS_LOCK_STATS", "1");
        }
        command.output().expect("run tlc-rs")
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn stdout_of(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// What must not change with the number of workers: the exit code, the error text, the depth and,
/// for a search that completes, the totals. For an error, the trace keeps its length (a search
/// with BFS levels finds a shortest trace) but not its steps: when two violations are at the same
/// level, the jar with more than one worker reports the one that a worker met first. A search that
/// stops on an error has totals that depend on when it stopped, so they are left out there.
fn verdict_of(output: &Output) -> (i32, Vec<String>) {
    let code = output
        .status
        .code()
        .expect("the process exited with a code");
    let text = stdout_of(output);
    let completed = code == 0;
    let mut lines: Vec<String> = text
        .lines()
        .filter(|line| {
            line.starts_with("Error:")
                || line.starts_with("The depth of the complete state graph search")
                || (completed && line.contains(" states generated, "))
        })
        .map(str::to_string)
        .collect();
    let trace_states = text
        .lines()
        .filter(|line| line.starts_with("State "))
        .count();
    lines.push(format!("trace states: {trace_states}"));
    (code, lines)
}

#[test]
fn the_pool_runs_the_requested_number_of_workers() {
    let folder = Folder::new("workers");
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    let cap = tla_cli::perfcores::thread_cap();
    for workers in [2, 4, 12, 16] {
        let output = folder.run("Diamond", workers, true);
        let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
        let expected = workers.min(cap).min(cores);
        assert!(
            stderr.contains(&format!("tlc-rs lock stats: workers={expected} ")),
            "no pool line for -workers {workers} (expected {expected}); the error output was:\n{stderr}"
        );
    }
    if cores >= 2 {
        let mut env_cmd = Command::new(env!("CARGO_BIN_EXE_tlc-rs"));
        env_cmd
            .current_dir(&folder.dir)
            .args([
                "-coverage",
                "1",
                "-fp",
                "0",
                "-seed",
                "1",
                "-config",
                "Diamond.cfg",
                "Diamond.tla",
            ])
            .env("TLARS_WORKERS", "auto")
            .env("TLARS_LOCK_STATS", "1");
        let env_out = env_cmd
            .output()
            .expect("run with TLARS_WORKERS=auto and -coverage 1");
        assert_eq!(env_out.status.code(), Some(0));
        let env_err = String::from_utf8_lossy(&env_out.stderr);
        let expected_auto = cores.min(cap);
        assert!(
            env_err.contains(&format!("tlc-rs lock stats: workers={expected_auto} ")),
            "expected multi-core pool with TLARS_WORKERS=auto + -coverage 1:\n{env_err}"
        );
        let env_stdout = stdout_of(&env_out);
        assert!(
            env_stdout.contains("The coverage statistics at "),
            "{env_stdout}"
        );
    }
}

#[test]
fn a_search_with_more_workers_gives_the_verdict_totals_and_trace_of_one_worker() {
    let folder = Folder::new("parity");
    for spec in [
        "Diamond",
        "ManyActions",
        "SharedSuccessor",
        "Structured",
        "InvariantLater",
        "Deadlock",
    ] {
        let single = verdict_of(&folder.run(spec, 1, false));
        for workers in [2, 4, 8] {
            let many = verdict_of(&folder.run(spec, workers, false));
            assert_eq!(many, single, "{spec} with -workers {workers}");
        }
    }
}

#[test]
fn a_random_successor_trace_is_replayed_with_the_worker_generator() {
    let folder = Folder::new("random-replay");
    let spec = r#"---- MODULE RandomElement ----
EXTENDS Integers, TLC
VARIABLES x, y
Init == /\ x = RandomElement(1..1000)
        /\ y = 0
Next == /\ \/ x' = RandomElement(1..1000)
           \/ x' = x
        /\ y' = y + 1
Spec == Init /\ [][Next]_<<x, y>>
Inv == y < 10
====
"#;
    let cfg = "SPECIFICATION Spec\nINVARIANT Inv\n";
    fs::write(folder.dir.join("RandomElement.tla"), spec).expect("write RandomElement.tla");
    fs::write(folder.dir.join("RandomElement.cfg"), cfg).expect("write RandomElement.cfg");
    let single = folder.run("RandomElement", 1, false);
    assert_eq!(single.status.code(), Some(12), "{}", stdout_of(&single));
    assert!(stdout_of(&single).contains("State 2: <Next"));
    for workers in [2, 4] {
        let many = folder.run("RandomElement", workers, false);
        assert_eq!(many.status.code(), Some(12), "{}", stdout_of(&many));
        assert!(stdout_of(&many).contains("State 2: <Next"));
        assert!(!String::from_utf8_lossy(&many.stderr).contains("panicked"));
    }
}

#[test]
fn tlcset_exit_stops_all_workers_without_a_false_deadlock() {
    let folder = Folder::new("tlcset-stop");
    let spec = r#"---- MODULE TlcSetStop ----
EXTENDS Integers, TLC
VARIABLES x
Init == /\ x = 0
        /\ TLCGet("diameter") = 1
        /\ TLCGet("queue") = 0
        /\ TLCGet("distinct") = 0
Next == /\ x' = x + 1
        /\ TLCGet("distinct") = x + 1
        /\ TLCGet("diameter") = x + 1
        /\ TLCGet("queue") = 0
        /\ TLCSet("exit", x = 4999)
Spec == Init /\ [][Next]_x
====
"#;
    fs::write(folder.dir.join("TlcSetStop.tla"), spec).expect("write TlcSetStop.tla");
    fs::write(folder.dir.join("TlcSetStop.cfg"), "SPECIFICATION Spec\n")
        .expect("write TlcSetStop.cfg");
    for _ in 0..5 {
        let out = folder.run("TlcSetStop", 4, false);
        assert_eq!(
            out.status.code(),
            Some(0),
            "{}{}",
            stdout_of(&out),
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(stdout_of(&out).contains(
            "5001 states generated, 5001 distinct states found, 1 states left on queue."
        ));
    }
}

#[test]
fn liveness_models_scale_on_worker_pool_with_identical_verdicts() {
    let folder = Folder::new("liveness-pool");
    let valid_tla = r#"---- MODULE LiveOk ----
EXTENDS Naturals
VARIABLES a, b
vars == <<a, b>>
Init == a = 0 /\ b = 0
StepA == a < 4 /\ a' = a + 1 /\ b' = b
StepB == b < 4 /\ b' = b + 1 /\ a' = a
Done == a = 4 /\ b = 4 /\ UNCHANGED vars
Next == StepA \/ StepB \/ Done
Spec == Init /\ [][Next]_vars /\ WF_vars(StepA) /\ WF_vars(StepB)
Prop == ((a < 4) ~> (a = 4)) /\ <>[](a = 4 /\ b = 4)
===="#;
    let valid_cfg = "SPECIFICATION Spec\nPROPERTY Prop\n";
    fs::write(folder.dir.join("LiveOk.tla"), valid_tla).expect("write LiveOk.tla");
    fs::write(folder.dir.join("LiveOk.cfg"), valid_cfg).expect("write LiveOk.cfg");

    let bad_tla = r#"---- MODULE LiveFail ----
EXTENDS Naturals
VARIABLES a, b
vars == <<a, b>>
Init == a = 0 /\ b = 0
StepA == a < 3 /\ a' = a + 1 /\ b' = b
LoopB == a < 3 /\ b' = 1 - b /\ a' = a
Done == a = 3 /\ UNCHANGED vars
Next == StepA \/ LoopB \/ Done
Spec == Init /\ [][Next]_vars /\ WF_vars(LoopB)
Prop == <>(a = 3)
===="#;
    let bad_cfg = "SPECIFICATION Spec\nPROPERTY Prop\n";
    fs::write(folder.dir.join("LiveFail.tla"), bad_tla).expect("write LiveFail.tla");
    fs::write(folder.dir.join("LiveFail.cfg"), bad_cfg).expect("write LiveFail.cfg");

    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    let cap = tla_cli::perfcores::thread_cap();
    let single_ok = verdict_of(&folder.run("LiveOk", 1, false));
    assert_eq!(single_ok.0, 0);
    for workers in [2, 4, 12, 16] {
        let out = folder.run("LiveOk", workers, true);
        let stderr = String::from_utf8_lossy(&out.stderr);
        let expected = workers.min(cap).min(cores);
        if expected > 1 {
            assert!(
                stderr.contains(&format!("tlc-rs lock stats: workers={expected} ")),
                "expected parallel pool on LiveOk with -workers {workers}, got:\n{stderr}"
            );
            assert!(
                stderr.contains(&format!("tlc-rs lock stats: liveness_threads={expected}\n")),
                "expected {expected} liveness threads on LiveOk with -workers {workers}, got:\n{stderr}"
            );
        }
        assert_eq!(verdict_of(&out), single_ok, "LiveOk -workers {workers}");
    }

    let single_fail = folder.run("LiveFail", 1, false);
    assert_eq!(single_fail.status.code(), Some(13));
    for workers in [2, 4, 12, 16] {
        let out = folder.run("LiveFail", workers, false);
        assert_eq!(out.status.code(), Some(13), "LiveFail -workers {workers}");
        assert!(
            stdout_of(&out).contains("Temporal properties were violated."),
            "missing temporal violation message"
        );
    }
}
