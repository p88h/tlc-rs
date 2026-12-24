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
    let dir = std::env::temp_dir().join(format!("tlcrs-ext-1c-{label}-{}-{n}", std::process::id()));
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
fn even_angle_action_rejected_without_ext_and_passes_with_ext() {
    let tla = "---- MODULE EvenActOk ----\nEXTENDS Naturals\nVARIABLE x\nInit == x = 0\nInc == x = 0 /\\ x' = 1\nLoop == x = 1 /\\ x' = 1\nNext == Inc \\/ Loop\nSpec == Init /\\ [][Next]_x /\\ WF_x(Inc)\nProp == <><<Inc>>_x\n====\n";
    let cfg = "SPECIFICATION Spec\nPROPERTY Prop\nCHECK_DEADLOCK FALSE\n";
    let dir = temp_dir("even-ok");
    write_case(&dir, "EvenActOk", tla, cfg);

    for args in [vec![], vec!["--tlcrs-ext=off"]] {
        let off = run_tlc_rs(&dir, "EvenActOk.tla", "EvenActOk.cfg", "1", &args, &[]);
        assert_ne!(off.code, 0, "{args:?} stdout:\n{}", off.stdout);
        assert!(
            off.stdout.contains("must be of forms <>[]A or []<>A"),
            "{args:?} stdout:\n{}",
            off.stdout
        );
    }

    for workers in ["1", "2"] {
        let on = run_tlc_rs(
            &dir,
            "EvenActOk.tla",
            "EvenActOk.cfg",
            workers,
            &["--tlcrs-ext"],
            &[],
        );
        assert_eq!(
            on.code, 0,
            "w{workers} stdout:\n{}\nstderr:\n{}",
            on.stdout, on.stderr
        );
        assert!(
            on.stdout
                .contains("Model checking completed. No error has been found."),
            "w{workers} stdout:\n{}",
            on.stdout
        );
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn even_angle_action_detects_stutter_and_fair_violations() {
    let tla_stutter = "---- MODULE EvenStutter ----\nEXTENDS Naturals\nVARIABLE x\nInit == x = 0\nInc == x = 0 /\\ x' = 1\nNext == Inc\nSpec == Init /\\ [][Next]_x\nProp == <><<Inc>>_x\n====\n";
    let tla_never = "---- MODULE EvenNever ----\nEXTENDS Naturals\nVARIABLE x\nInit == x = 0\nIdle == x' = x\nRare == x = 2 /\\ x' = 3\nNext == Idle \\/ Rare\nSpec == Init /\\ [][Next]_x /\\ WF_x(Idle)\nProp == <><<Rare>>_x\n====\n";
    let cfg = "SPECIFICATION Spec\nPROPERTY Prop\nCHECK_DEADLOCK FALSE\n";

    for (name, tla) in [("EvenStutter", tla_stutter), ("EvenNever", tla_never)] {
        let dir = temp_dir(name);
        write_case(&dir, name, tla, cfg);
        for workers in ["1", "2"] {
            let r = run_tlc_rs(
                &dir,
                &format!("{name}.tla"),
                &format!("{name}.cfg"),
                workers,
                &["--tlcrs-ext"],
                &[],
            );
            assert_eq!(
                r.code, 13,
                "{name} w{workers} stdout:\n{}\nstderr:\n{}",
                r.stdout, r.stderr
            );
            assert!(
                r.stdout
                    .contains("Error: Temporal properties were violated."),
                "{name} w{workers} stdout:\n{}",
                r.stdout
            );
            assert!(
                r.stdout.contains("State 1: <Initial predicate>"),
                "{name} w{workers} stdout:\n{}",
                r.stdout
            );
        }
        let _ = fs::remove_dir_all(&dir);
    }
}

#[test]
fn implies_always_square_action_rejected_off_and_checked_on() {
    let tla_ok = "---- MODULE ImpOk ----\nEXTENDS Naturals\nVARIABLE x\nInit == x = 0\nInc == x < 2 /\\ x' = x + 1\nSpec == Init /\\ [][Inc]_x\nP == x = 0\nProp == P => [][Inc]_x\n====\n";
    let tla_vacuous = "---- MODULE ImpVac ----\nEXTENDS Naturals\nVARIABLE x\nInit == x = 1\nBad == x < 3 /\\ x' = x + 1\nGood == x' = x\nSpec == Init /\\ [][Bad]_x\nP == x = 0\nProp == P => [][Good]_x\n====\n";
    let tla_fail = "---- MODULE ImpFail ----\nEXTENDS Naturals\nVARIABLE x\nInit == x = 0\nStep == x < 2 /\\ x' = x + 1\nSmall == x = 0 /\\ x' = 1\nSpec == Init /\\ [][Step]_x\nP == x = 0\nProp == P => [][Small]_x\n====\n";
    let cfg = "SPECIFICATION Spec\nPROPERTY Prop\nCHECK_DEADLOCK FALSE\n";

    let dir_ok = temp_dir("imp-ok");
    write_case(&dir_ok, "ImpOk", tla_ok, cfg);
    let off = run_tlc_rs(&dir_ok, "ImpOk.tla", "ImpOk.cfg", "1", &[], &[]);
    assert_ne!(off.code, 0, "off stdout:\n{}", off.stdout);
    assert!(
        off.stdout.contains("must be of forms <>[]A or []<>A"),
        "off stdout:\n{}",
        off.stdout
    );
    let on = run_tlc_rs(
        &dir_ok,
        "ImpOk.tla",
        "ImpOk.cfg",
        "1",
        &["--tlcrs-ext"],
        &[],
    );
    assert_eq!(
        on.code, 0,
        "on stdout:\n{}\nstderr:\n{}",
        on.stdout, on.stderr
    );
    assert!(
        on.stdout
            .contains("Model checking completed. No error has been found."),
        "on stdout:\n{}",
        on.stdout
    );
    let _ = fs::remove_dir_all(&dir_ok);

    let dir_vac = temp_dir("imp-vac");
    write_case(&dir_vac, "ImpVac", tla_vacuous, cfg);
    let vac = run_tlc_rs(
        &dir_vac,
        "ImpVac.tla",
        "ImpVac.cfg",
        "1",
        &["--tlcrs-ext"],
        &[],
    );
    assert_eq!(
        vac.code, 0,
        "vac stdout:\n{}\nstderr:\n{}",
        vac.stdout, vac.stderr
    );
    let _ = fs::remove_dir_all(&dir_vac);

    let dir_fail = temp_dir("imp-fail");
    write_case(&dir_fail, "ImpFail", tla_fail, cfg);
    for workers in ["1", "2"] {
        let fail = run_tlc_rs(
            &dir_fail,
            "ImpFail.tla",
            "ImpFail.cfg",
            workers,
            &["--tlcrs-ext"],
            &[],
        );
        assert_eq!(
            fail.code, 13,
            "fail w{workers} stdout:\n{}\nstderr:\n{}",
            fail.stdout, fail.stderr
        );
        assert!(
            fail.stdout
                .contains("Error: Temporal properties were violated."),
            "fail w{workers} stdout:\n{}",
            fail.stdout
        );
        assert!(
            fail.stdout.contains("State 1: <Initial predicate>"),
            "fail w{workers} stdout:\n{}",
            fail.stdout
        );
    }
    let _ = fs::remove_dir_all(&dir_fail);
}

#[test]
fn llm_5w2h_trace_json_env_override_and_machine_closure_combo() {
    let tla_fail = "---- MODULE ExtFmt ----\nEXTENDS Naturals\nVARIABLE x\nInit == x = 0\nNext == x = 0 /\\ x' = 1\nSpec == Init /\\ [][Next]_x\nProp == <><<Next>>_x\n====\n";
    let cfg = "SPECIFICATION Spec\nPROPERTY Prop\nCHECK_DEADLOCK FALSE\n";
    let dir = temp_dir("ext-fmt");
    write_case(&dir, "ExtFmt", tla_fail, cfg);

    let llm = run_tlc_rs(
        &dir,
        "ExtFmt.tla",
        "ExtFmt.cfg",
        "1",
        &["--tlcrs-ext", "--tlcrs-llm=stdout"],
        &[],
    );
    assert_eq!(llm.code, 13, "llm stdout:\n{}", llm.stdout);
    assert!(
        llm.stdout
            .contains("WHAT\tTEMPORAL_VIOLATED\texit=13\tproof=no"),
        "llm stdout:\n{}",
        llm.stdout
    );

    let json = run_tlc_rs(
        &dir,
        "ExtFmt.tla",
        "ExtFmt.cfg",
        "1",
        &["--tlcrs-ext", "--tlcrs-trace-json=stdout"],
        &[],
    );
    assert_eq!(json.code, 13, "json stdout:\n{}", json.stdout);
    assert!(
        json.stdout.contains("\"schema\": \"tlcrs.trace.v1\""),
        "json stdout:\n{}",
        json.stdout
    );

    let env_on = run_tlc_rs(
        &dir,
        "ExtFmt.tla",
        "ExtFmt.cfg",
        "1",
        &[],
        &[("TLCRS_EXT", "1")],
    );
    assert_eq!(env_on.code, 13, "env_on stdout:\n{}", env_on.stdout);

    let cli_off = run_tlc_rs(
        &dir,
        "ExtFmt.tla",
        "ExtFmt.cfg",
        "1",
        &["--tlcrs-ext=off"],
        &[("TLCRS_EXT", "1")],
    );
    assert_ne!(cli_off.code, 13, "cli_off stdout:\n{}", cli_off.stdout);
    assert!(
        cli_off.stdout.contains("must be of forms <>[]A or []<>A"),
        "cli_off stdout:\n{}",
        cli_off.stdout
    );
    let _ = fs::remove_dir_all(&dir);

    let dir_ok = temp_dir("combo-ok");
    let tla_ok = "---- MODULE ComboOk ----\nEXTENDS Naturals\nVARIABLE x\nInit == x = 0\nInc == x = 0 /\\ x' = 1\nLoop == x = 1 /\\ x' = 1\nNext == Inc \\/ Loop\nSpec == Init /\\ [][Next]_x /\\ WF_x(Inc)\nProp == <><<Inc>>_x\n====\n";
    write_case(&dir_ok, "ComboOk", tla_ok, cfg);
    let combo_ok = run_tlc_rs(
        &dir_ok,
        "ComboOk.tla",
        "ComboOk.cfg",
        "1",
        &["--tlcrs-ext", "--tlcrs-check-machine-closure"],
        &[],
    );
    assert_eq!(
        combo_ok.code, 0,
        "combo_ok stdout:\n{}\nstderr:\n{}",
        combo_ok.stdout, combo_ok.stderr
    );
    let _ = fs::remove_dir_all(&dir_ok);

    let dir_mc = temp_dir("combo-mc-bad");
    let tla_mc = "---- MODULE ComboMcBad ----\nEXTENDS Naturals\nVARIABLE x\nInit == x = 0\nNext == x = 0 /\\ x' = 1\nSpec == Init /\\ [][Next]_x /\\ <>(x = 99)\nProp == <><<Next>>_x\n====\n";
    write_case(&dir_mc, "ComboMcBad", tla_mc, cfg);
    let combo_mc = run_tlc_rs(
        &dir_mc,
        "ComboMcBad.tla",
        "ComboMcBad.cfg",
        "1",
        &["--tlcrs-ext", "--tlcrs-check-machine-closure"],
        &[],
    );
    assert_eq!(
        combo_mc.code, 13,
        "combo_mc stdout:\n{}\nstderr:\n{}",
        combo_mc.stdout, combo_mc.stderr
    );
    assert!(
        combo_mc
            .stdout
            .contains("Error: Temporal properties were violated."),
        "combo_mc stdout:\n{}",
        combo_mc.stdout
    );
    let _ = fs::remove_dir_all(&dir_mc);
}
