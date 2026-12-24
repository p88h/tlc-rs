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
    let dir = std::env::temp_dir().join(format!("tlcrs-wp-{label}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("mkdir");
    dir
}

struct RunResult {
    code: i32,
    stdout: String,
    stderr: String,
}

fn run_tlc_rs(dir: &Path, spec: &str, cfg: &str, workers: &str, extra_args: &[&str]) -> RunResult {
    let mut cmd = Command::new(bin());
    cmd.current_dir(dir).args(extra_args).args([
        "-workers", workers, "-fp", "0", "-seed", "1", "-config", cfg, spec,
    ]);
    cmd.env_remove("TLCRS_CHECK_MACHINE_CLOSURE");
    cmd.env_remove("TLCRS_EXT");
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
fn arrow_rejected_without_ext_and_evaluates_with_ext() {
    let tla = concat!(
        "---- MODULE WpBasic ----\n",
        "EXTENDS Naturals\n",
        "VARIABLE x\n",
        "Init == x = 0\n",
        "Next == (x < 3 /\\ x' = x + 1) \\/ (x = 3 /\\ x' = 3)\n",
        "Prop == [](x < 2) -+-> [](x < 3)\n",
        "====\n",
    );
    let cfg = "INIT Init\nNEXT Next\nPROPERTY Prop\nCHECK_DEADLOCK FALSE\n";
    let dir = temp_dir("basic");
    write_case(&dir, "WpBasic", tla, cfg);

    let off = run_tlc_rs(&dir, "WpBasic.tla", "WpBasic.cfg", "1", &[]);
    assert_ne!(off.code, 0, "stdout:\n{}", off.stdout);
    assert!(
        off.stdout.contains("cannot handle the temporal formula")
            || off.stderr.contains("cannot handle the temporal formula"),
        "stdout:\n{}\nstderr:\n{}",
        off.stdout,
        off.stderr
    );

    for workers in ["1", "2"] {
        let on = run_tlc_rs(
            &dir,
            "WpBasic.tla",
            "WpBasic.cfg",
            workers,
            &["--tlcrs-ext"],
        );
        assert_eq!(
            on.code, 0,
            "w{workers} stdout:\n{}\nstderr:\n{}",
            on.stdout, on.stderr
        );
    }
}

#[test]
fn same_step_violation_fails_with_ext() {
    let tla = concat!(
        "---- MODULE WpSameStep ----\n",
        "EXTENDS Naturals\n",
        "VARIABLE x\n",
        "Init == x = 0\n",
        "Next == (x < 3 /\\ x' = x + 1) \\/ (x = 3 /\\ x' = 3)\n",
        "Prop == [](x < 2) -+-> [](x < 2)\n",
        "====\n",
    );
    let cfg = "INIT Init\nNEXT Next\nPROPERTY Prop\nCHECK_DEADLOCK FALSE\n";
    let dir = temp_dir("same-step");
    write_case(&dir, "WpSameStep", tla, cfg);

    let on = run_tlc_rs(
        &dir,
        "WpSameStep.tla",
        "WpSameStep.cfg",
        "1",
        &["--tlcrs-ext"],
    );
    assert_eq!(
        on.code, 13,
        "stdout:\n{}\nstderr:\n{}",
        on.stdout, on.stderr
    );
}

#[test]
fn open_system_ch10_env_guarantee_pass_and_fail() {
    let pass_tla = concat!(
        "---- MODULE WpOpenPass ----\n",
        "EXTENDS Naturals\n",
        "VARIABLES e, m\n",
        "Init == e = 0 /\\ m = 0\n",
        "Next == (e < 2 /\\ e' = e + 1 /\\ m' = m + 1) \\/ (e = 2 /\\ e' = 2 /\\ m' = m)\n",
        "Env == (e = 0) /\\ [][e' <= e + 1 /\\ e' <= 1]_<<e, m>>\n",
        "Sys == (m = 0) /\\ [][m' <= m + 1 /\\ m' <= 2]_<<e, m>>\n",
        "Prop == Env -+-> Sys\n",
        "====\n",
    );
    let fail_tla = concat!(
        "---- MODULE WpOpenFail ----\n",
        "EXTENDS Naturals\n",
        "VARIABLES e, m\n",
        "Init == e = 0 /\\ m = 0\n",
        "Next == (e < 2 /\\ e' = e + 1 /\\ m' = m + 2) \\/ (e = 2 /\\ e' = 2 /\\ m' = m)\n",
        "Env == (e = 0) /\\ [][e' <= e + 1 /\\ e' <= 1]_<<e, m>>\n",
        "Sys == (m = 0) /\\ [][m' <= m + 1 /\\ m' <= 2]_<<e, m>>\n",
        "Prop == Env -+-> Sys\n",
        "====\n",
    );
    let cfg = "INIT Init\nNEXT Next\nPROPERTY Prop\nCHECK_DEADLOCK FALSE\n";
    let dir = temp_dir("open");
    write_case(&dir, "WpOpenPass", pass_tla, cfg);
    write_case(&dir, "WpOpenFail", fail_tla, cfg);

    let pass = run_tlc_rs(
        &dir,
        "WpOpenPass.tla",
        "WpOpenPass.cfg",
        "1",
        &["--tlcrs-ext"],
    );
    assert_eq!(
        pass.code, 0,
        "stdout:\n{}\nstderr:\n{}",
        pass.stdout, pass.stderr
    );

    let fail = run_tlc_rs(
        &dir,
        "WpOpenFail.tla",
        "WpOpenFail.cfg",
        "1",
        &["--tlcrs-ext"],
    );
    assert_eq!(
        fail.code, 13,
        "stdout:\n{}\nstderr:\n{}",
        fail.stdout, fail.stderr
    );
}

#[test]
fn liveness_conjunct_inside_while_plus_checked() {
    let pass_tla = concat!(
        "---- MODULE WpLivePass ----\n",
        "EXTENDS Naturals\n",
        "VARIABLE x\n",
        "Init == x = 0\n",
        "Step == x = 0 /\\ x' = 1\n",
        "Next == Step \\/ (x = 1 /\\ x' = 1)\n",
        "Spec == Init /\\ [][Next]_x /\\ WF_x(Step)\n",
        "Prop == ([](x \\in 0..1) /\\ WF_x(Step)) -+-> ([](x \\in 0..1) /\\ []<>(x = 1))\n",
        "====\n",
    );
    let fail_tla = concat!(
        "---- MODULE WpLiveFail ----\n",
        "EXTENDS Naturals\n",
        "VARIABLE x\n",
        "Init == x = 0\n",
        "Step == x = 0 /\\ x' = 1\n",
        "Next == Step \\/ (x = 1 /\\ x' = 1)\n",
        "Spec == Init /\\ [][Next]_x /\\ WF_x(Step)\n",
        "Prop == ([](x \\in 0..1) /\\ WF_x(Step)) -+-> ([](x \\in 0..1) /\\ []<>(x = 0))\n",
        "====\n",
    );
    let cfg = "SPECIFICATION Spec\nPROPERTY Prop\nCHECK_DEADLOCK FALSE\n";
    let dir = temp_dir("live");
    write_case(&dir, "WpLivePass", pass_tla, cfg);
    write_case(&dir, "WpLiveFail", fail_tla, cfg);

    let pass = run_tlc_rs(
        &dir,
        "WpLivePass.tla",
        "WpLivePass.cfg",
        "1",
        &["--tlcrs-ext"],
    );
    assert_eq!(
        pass.code, 0,
        "stdout:\n{}\nstderr:\n{}",
        pass.stdout, pass.stderr
    );

    let fail = run_tlc_rs(
        &dir,
        "WpLiveFail.tla",
        "WpLiveFail.cfg",
        "1",
        &["--tlcrs-ext"],
    );
    assert_eq!(
        fail.code, 13,
        "stdout:\n{}\nstderr:\n{}",
        fail.stdout, fail.stderr
    );
}

#[test]
fn nested_and_always_suffix_and_negated_arrow() {
    let nested_tla = concat!(
        "---- MODULE WpNested ----\n",
        "EXTENDS Naturals\n",
        "VARIABLE x\n",
        "Init == x = 0\n",
        "Next == (x < 3 /\\ x' = x + 1) \\/ (x = 3 /\\ x' = 3)\n",
        "Prop == [](x < 1) -+-> ([](x < 2) -+-> [](x < 3))\n",
        "====\n",
    );
    let suffix_tla = concat!(
        "---- MODULE WpSuffix ----\n",
        "EXTENDS Naturals\n",
        "VARIABLE x\n",
        "Init == x = 0\n",
        "Next == (x < 3 /\\ x' = x + 1) \\/ (x = 3 /\\ x' = 3)\n",
        "Prop == [](([](x < 2)) -+-> ([](x < 2)))\n",
        "====\n",
    );
    let neg_tla = concat!(
        "---- MODULE WpNeg ----\n",
        "EXTENDS Naturals\n",
        "VARIABLE x\n",
        "Init == x = 0\n",
        "Next == x' = 1 - x\n",
        "Prop == ~((x = 0) -+-> (x = 0))\n",
        "====\n",
    );
    let cfg = "INIT Init\nNEXT Next\nPROPERTY Prop\nCHECK_DEADLOCK FALSE\n";
    let dir = temp_dir("nested");
    write_case(&dir, "WpNested", nested_tla, cfg);
    write_case(&dir, "WpSuffix", suffix_tla, cfg);
    write_case(&dir, "WpNeg", neg_tla, cfg);

    let nested = run_tlc_rs(&dir, "WpNested.tla", "WpNested.cfg", "1", &["--tlcrs-ext"]);
    assert_eq!(
        nested.code, 0,
        "stdout:\n{}\nstderr:\n{}",
        nested.stdout, nested.stderr
    );

    let suffix = run_tlc_rs(&dir, "WpSuffix.tla", "WpSuffix.cfg", "1", &["--tlcrs-ext"]);
    assert_eq!(
        suffix.code, 13,
        "stdout:\n{}\nstderr:\n{}",
        suffix.stdout, suffix.stderr
    );

    let neg = run_tlc_rs(&dir, "WpNeg.tla", "WpNeg.cfg", "1", &["--tlcrs-ext"]);
    assert_ne!(neg.code, 0, "stdout:\n{}", neg.stdout);
    assert!(
        neg.stdout.contains("cannot handle the temporal formula")
            || neg.stderr.contains("cannot handle the temporal formula"),
        "stdout:\n{}\nstderr:\n{}",
        neg.stdout,
        neg.stderr
    );
}
