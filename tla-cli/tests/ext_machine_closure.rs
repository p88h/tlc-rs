use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

static SEQ: AtomicU64 = AtomicU64::new(0);

fn bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_tlc-rs"))
}

fn temp_dir(label: &str) -> PathBuf {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("tlcrs-ext-1b-{label}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("mkdir");
    dir
}

struct RunResult {
    code: i32,
    stdout: String,
    stderr: String,
}

fn run_tlc_rs(
    dir: &Path,
    spec: &str,
    cfg: &str,
    workers: &str,
    extra_args: &[&str],
    env: &[(&str, &str)],
) -> RunResult {
    let mut cmd = Command::new(bin());
    cmd.current_dir(dir).args(extra_args).args([
        "-workers", workers, "-fp", "0", "-seed", "1", "-config", cfg, spec,
    ]);
    cmd.env_remove("TLCRS_CHECK_MACHINE_CLOSURE");
    cmd.env_remove("TLCRS_EXT");
    for (k, v) in env {
        cmd.env(k, v);
    }
    let out = cmd.output().expect("run tlc-rs");
    RunResult {
        code: out.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    }
}

fn write_case(dir: &Path, name: &str, tla: &str, cfg: &str) {
    fs::write(dir.join(format!("{name}.tla")), tla).expect("write tla");
    fs::write(dir.join(format!("{name}.cfg")), cfg).expect("write cfg");
}

#[test]
fn classic_mode_ignores_non_machine_closed_spec() {
    let dir = temp_dir("classic-off");
    let tla = "---- MODULE NonMc ----\nEXTENDS Naturals\nVARIABLE x\nInit == x = 0\nNext == x = 0 /\\ x' = 1\nSpec == Init /\\ [][Next]_x /\\ <>(x = 99)\n====\n";
    let cfg = "SPECIFICATION Spec\nCHECK_DEADLOCK FALSE\n";
    write_case(&dir, "NonMc", tla, cfg);
    let r = run_tlc_rs(&dir, "NonMc.tla", "NonMc.cfg", "1", &[], &[]);
    assert_eq!(r.code, 0, "stdout:\n{}\nstderr:\n{}", r.stdout, r.stderr);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn machine_closed_wf_and_sf_pass_w1_and_w2() {
    let tla_wf = "---- MODULE ClosedWf ----\nEXTENDS Naturals\nVARIABLE x\nInit == x = 0\nInc == x < 2 /\\ x' = x + 1\nSpec == Init /\\ [][Inc]_x /\\ WF_x(Inc)\n====\n";
    let tla_sf = "---- MODULE ClosedSf ----\nEXTENDS Naturals\nVARIABLE x\nInit == x = 0\nToggle == x' = 1 - x\nSpec == Init /\\ [][Toggle]_x /\\ SF_x(Toggle)\n====\n";
    let cfg = "SPECIFICATION Spec\nCHECK_DEADLOCK FALSE\n";
    for (name, tla) in [("ClosedWf", tla_wf), ("ClosedSf", tla_sf)] {
        for workers in ["1", "2"] {
            let dir = temp_dir(&format!("{name}-w{workers}"));
            write_case(&dir, name, tla, cfg);
            let r = run_tlc_rs(
                &dir,
                &format!("{name}.tla"),
                &format!("{name}.cfg"),
                workers,
                &["--tlcrs-check-machine-closure"],
                &[],
            );
            assert_eq!(
                r.code, 0,
                "{name} w{workers} stdout:\n{}\nstderr:\n{}",
                r.stdout, r.stderr
            );
            let _ = fs::remove_dir_all(&dir);
        }
    }
}

#[test]
fn absorbing_trap_and_contradictory_fairness_fail_w1_and_w2() {
    let tla_trap = "---- MODULE Trap ----\nEXTENDS Naturals\nVARIABLE x\nInit == x = 0\nNext == x = 0 /\\ x' \\in {1, 2}\nSpec == Init /\\ [][Next]_x /\\ <>(x = 2)\n====\n";
    let cfg = "SPECIFICATION Spec\nCHECK_DEADLOCK FALSE\n";
    for workers in ["1", "2"] {
        let dir = temp_dir(&format!("trap-w{workers}"));
        write_case(&dir, "Trap", tla_trap, cfg);
        let r = run_tlc_rs(
            &dir,
            "Trap.tla",
            "Trap.cfg",
            workers,
            &["--tlcrs-check-machine-closure"],
            &[],
        );
        assert_eq!(
            r.code, 13,
            "trap w{workers} stdout:\n{}\nstderr:\n{}",
            r.stdout, r.stderr
        );
        assert!(
            r.stdout.contains("Machine closure violated"),
            "missing message:\n{}",
            r.stdout
        );
        assert!(
            r.stdout.contains("State 1:"),
            "missing State 1:\n{}",
            r.stdout
        );
        assert!(
            r.stdout.contains("State 2:"),
            "missing State 2:\n{}",
            r.stdout
        );
        let _ = fs::remove_dir_all(&dir);
    }

    let tla_contra = "---- MODULE Contra ----\nEXTENDS Naturals\nVARIABLE x\nInit == x = 0\nNext == x = 0 /\\ x' \\in {1, 2}\nSpec == Init /\\ [][Next]_x /\\ []<>(x = 1) /\\ []<>(x = 2)\n====\n";
    let dir = temp_dir("contra");
    write_case(&dir, "Contra", tla_contra, cfg);
    let r = run_tlc_rs(
        &dir,
        "Contra.tla",
        "Contra.cfg",
        "1",
        &["--tlcrs-check-machine-closure"],
        &[],
    );
    assert_eq!(r.code, 13, "stdout:\n{}\nstderr:\n{}", r.stdout, r.stderr);
    assert!(
        r.stdout.contains("Machine closure violated"),
        "missing message:\n{}",
        r.stdout
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn vacuous_property_trap_is_caught_only_with_flag() {
    let dir = temp_dir("vacuous");
    let tla = "---- MODULE Vacuous ----\nEXTENDS Naturals\nVARIABLE x\nInit == x = 0\nNext == x = 0 /\\ x' = 1\nSpec == Init /\\ [][Next]_x /\\ <>(x = 99)\nProp == <>(x = 123)\n====\n";
    let cfg = "SPECIFICATION Spec\nPROPERTY Prop\nCHECK_DEADLOCK FALSE\n";
    write_case(&dir, "Vacuous", tla, cfg);
    let off = run_tlc_rs(&dir, "Vacuous.tla", "Vacuous.cfg", "1", &[], &[]);
    assert_eq!(
        off.code, 0,
        "classic off stdout:\n{}\nstderr:\n{}",
        off.stdout, off.stderr
    );
    let on = run_tlc_rs(
        &dir,
        "Vacuous.tla",
        "Vacuous.cfg",
        "1",
        &["--tlcrs-check-machine-closure"],
        &[],
    );
    assert_eq!(
        on.code, 13,
        "mc on stdout:\n{}\nstderr:\n{}",
        on.stdout, on.stderr
    );
    assert!(
        on.stdout.contains("Machine closure violated"),
        "missing message:\n{}",
        on.stdout
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn llm_5w2h_and_trace_json_render_violation_witness() {
    let dir = temp_dir("telemetry");
    let tla = "---- MODULE Tel ----\nEXTENDS Naturals\nVARIABLE x\nInit == x = 0\nNext == x = 0 /\\ x' = 1\nSpec == Init /\\ [][Next]_x /\\ <>(x = 2)\n====\n";
    let cfg = "SPECIFICATION Spec\nCHECK_DEADLOCK FALSE\n";
    write_case(&dir, "Tel", tla, cfg);
    let llm = run_tlc_rs(
        &dir,
        "Tel.tla",
        "Tel.cfg",
        "1",
        &["--tlcrs-check-machine-closure", "--tlcrs-llm=stdout"],
        &[],
    );
    assert_eq!(
        llm.code, 13,
        "llm stdout:\n{}\nstderr:\n{}",
        llm.stdout, llm.stderr
    );
    assert!(
        llm.stdout
            .contains("WHAT\tTEMPORAL_VIOLATED\texit=13\tproof=no"),
        "llm stdout:\n{}",
        llm.stdout
    );
    assert!(
        llm.stdout.contains("WHY\tMachine closure violated:"),
        "llm stdout:\n{}",
        llm.stdout
    );
    assert!(
        llm.stdout.contains("STEP_DELTA"),
        "llm stdout:\n{}",
        llm.stdout
    );

    let json = run_tlc_rs(
        &dir,
        "Tel.tla",
        "Tel.cfg",
        "1",
        &["--tlcrs-check-machine-closure", "--tlcrs-trace-json=stdout"],
        &[],
    );
    assert_eq!(
        json.code, 13,
        "json stdout:\n{}\nstderr:\n{}",
        json.stdout, json.stderr
    );
    assert!(
        json.stdout.contains("\"schema\": \"tlcrs.trace.v1\""),
        "json stdout:\n{}",
        json.stdout
    );
    assert!(
        json.stdout.contains("\"steps\""),
        "json stdout:\n{}",
        json.stdout
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn env_var_and_cli_off_override_behave_cleanly() {
    let dir = temp_dir("env");
    let tla = "---- MODULE EnvMc ----\nEXTENDS Naturals\nVARIABLE x\nInit == x = 0\nNext == x = 0 /\\ x' = 1\nSpec == Init /\\ [][Next]_x /\\ <>(x = 2)\n====\n";
    let cfg = "SPECIFICATION Spec\nCHECK_DEADLOCK FALSE\n";
    write_case(&dir, "EnvMc", tla, cfg);
    let on = run_tlc_rs(
        &dir,
        "EnvMc.tla",
        "EnvMc.cfg",
        "1",
        &[],
        &[("TLCRS_CHECK_MACHINE_CLOSURE", "1")],
    );
    assert_eq!(on.code, 13, "stdout:\n{}", on.stdout);
    let off = run_tlc_rs(
        &dir,
        "EnvMc.tla",
        "EnvMc.cfg",
        "1",
        &["--tlcrs-check-machine-closure=off"],
        &[("TLCRS_CHECK_MACHINE_CLOSURE", "1")],
    );
    assert_eq!(off.code, 0, "stdout:\n{}", off.stdout);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn unsupported_modes_and_early_exit_and_rng_replay_f1_f2_f3() {
    let dir_f1 = temp_dir("f1-modes");
    let tla_f1 = "---- MODULE F1 ----\nEXTENDS Naturals\nVARIABLE x\nInit == x = 0\nNext == x = 0 /\\ x' = 1\nSpec == Init /\\ [][Next]_x /\\ <>(x = 99)\n====\n";
    let cfg_f1 = "SPECIFICATION Spec\nCHECK_DEADLOCK FALSE\n";
    write_case(&dir_f1, "F1", tla_f1, cfg_f1);
    for extra in [
        vec!["-simulate", "num=5", "--tlcrs-check-machine-closure"],
        vec!["-dfid", "2", "--tlcrs-check-machine-closure"],
        vec!["-recover", "missing-dir", "--tlcrs-check-machine-closure"],
    ] {
        let r = run_tlc_rs(&dir_f1, "F1.tla", "F1.cfg", "1", &extra, &[]);
        assert_ne!(r.code, 0, "{extra:?} should refuse:\n{}", r.stdout);
        assert!(
            r.stdout.contains("requires breadth-first model checking")
                || r.stdout
                    .contains("does not support checking liveness properties")
                || r.stdout.contains("vars.chkpt")
                || r.stderr.contains("requires breadth-first model checking"),
            "{extra:?} stdout:\n{}\nstderr:\n{}",
            r.stdout,
            r.stderr
        );
    }
    let _ = fs::remove_dir_all(&dir_f1);

    let dir_ckpt = temp_dir("f1-valid-ckpt");
    let tla_ckpt = "---- MODULE Ckpt ----\nEXTENDS Naturals\nVARIABLE x\nInit == x \\in 0..2\nNext == x < 4 /\\ x' = x + 1\nInv == x < 1\nSpec == Init /\\ [][Next]_x /\\ WF_x(Next)\n====\n";
    let cfg_ckpt = "SPECIFICATION Spec\nINVARIANT Inv\nCHECK_DEADLOCK FALSE\n";
    write_case(&dir_ckpt, "Ckpt", tla_ckpt, cfg_ckpt);
    let first = run_tlc_rs(
        &dir_ckpt,
        "Ckpt.tla",
        "Ckpt.cfg",
        "1",
        &["-checkpoint", "1"],
        &[],
    );
    assert_eq!(first.code, 12, "ckpt stdout:\n{}", first.stdout);
    let ckpt_dir = fs::read_dir(dir_ckpt.join("states"))
        .expect("states dir")
        .map(|entry| entry.expect("entry").path())
        .find(|path| path.is_dir())
        .expect("checkpoint dir");
    assert!(ckpt_dir.join("vars.chkpt").is_file());
    let ckpt_str = ckpt_dir.display().to_string();
    let refused = run_tlc_rs(
        &dir_ckpt,
        "Ckpt.tla",
        "Ckpt.cfg",
        "1",
        &["-recover", &ckpt_str, "--tlcrs-check-machine-closure"],
        &[],
    );
    assert_ne!(refused.code, 0, "valid ckpt stdout:\n{}", refused.stdout);
    assert!(
        refused
            .stderr
            .contains("requires breadth-first model checking"),
        "valid ckpt stderr:\n{}\nstdout:\n{}",
        refused.stderr,
        refused.stdout
    );
    let _ = fs::remove_dir_all(&dir_ckpt);

    let dir_f2 = temp_dir("f2-exit");
    let tla_f2 = "---- MODULE F2 ----\nEXTENDS Naturals, TLC\nVARIABLE x\nInit == x = 0 /\\ TLCSet(\"exit\", TRUE)\nNext == x' = 1 - x\nSpec == Init /\\ [][Next]_x /\\ WF_x(Next)\n====\n";
    write_case(&dir_f2, "F2", tla_f2, cfg_f1);
    let r2 = run_tlc_rs(
        &dir_f2,
        "F2.tla",
        "F2.cfg",
        "1",
        &["--tlcrs-check-machine-closure"],
        &[],
    );
    assert_eq!(
        r2.code, 255,
        "F2 stdout:\n{}\nstderr:\n{}",
        r2.stdout, r2.stderr
    );
    assert!(
        r2.stdout.contains("requires a complete state graph"),
        "F2 stdout:\n{}",
        r2.stdout
    );
    let _ = fs::remove_dir_all(&dir_f2);

    let dir_f2_next = temp_dir("f2-exit-next");
    let tla_f2_next = "---- MODULE F2Next ----\nEXTENDS Naturals, TLC\nVARIABLE x\nInit == x = 0\nNext == x = 0 /\\ x' = 0 /\\ TLCSet(\"exit\", TRUE)\nSpec == Init /\\ [][Next]_x /\\ WF_x(Next)\n====\n";
    write_case(&dir_f2_next, "F2Next", tla_f2_next, cfg_f1);
    for workers in ["1", "2"] {
        let r2_next = run_tlc_rs(
            &dir_f2_next,
            "F2Next.tla",
            "F2Next.cfg",
            workers,
            &["--tlcrs-check-machine-closure"],
            &[],
        );
        assert_eq!(
            r2_next.code, 255,
            "F2Next w{workers} stdout:\n{}\nstderr:\n{}",
            r2_next.stdout, r2_next.stderr
        );
        assert!(
            r2_next.stdout.contains("requires a complete state graph"),
            "F2Next w{workers} stdout:\n{}",
            r2_next.stdout
        );
    }
    let _ = fs::remove_dir_all(&dir_f2_next);

    let dir_f3 = temp_dir("f3-rng");
    let tla_f3 = "---- MODULE F3 ----\nEXTENDS Naturals, TLC\nVARIABLE x\nInit == x = RandomElement(1..100)\nNext == x \\in 1..100 /\\ x' = 101\nSpec == Init /\\ [][Next]_x /\\ <>(x = 999)\n====\n";
    write_case(&dir_f3, "F3", tla_f3, cfg_f1);
    for workers in ["1", "2"] {
        let r3 = run_tlc_rs(
            &dir_f3,
            "F3.tla",
            "F3.cfg",
            workers,
            &["--tlcrs-check-machine-closure"],
            &[],
        );
        assert_eq!(r3.code, 13, "F3 w{workers} stdout:\n{}", r3.stdout);
        assert!(
            r3.stdout.contains("State 1: <Initial predicate>"),
            "F3 w{workers} missing <Initial predicate>:\n{}",
            r3.stdout
        );
    }
    let _ = fs::remove_dir_all(&dir_f3);
}
