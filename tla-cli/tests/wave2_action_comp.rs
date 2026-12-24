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
    let dir = std::env::temp_dir().join(format!("tlcrs-acomp-{label}-{}-{n}", std::process::id()));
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
fn cdot_rejected_without_ext_and_runs_chained_with_ext() {
    let tla = concat!(
        "---- MODULE CdotChain ----\n",
        "EXTENDS Naturals\n",
        "VARIABLE x\n",
        "Init == x = 0\n",
        "Step == x' = (x + 1) % 6\n",
        "Next == Step \\cdot Step \\cdot Step\n",
        "Inv == x \\in {0, 3}\n",
        "====\n",
    );
    let cfg = "INIT Init\nNEXT Next\nINVARIANT Inv\nCHECK_DEADLOCK FALSE\n";
    let dir = temp_dir("chain");
    write_case(&dir, "CdotChain", tla, cfg);

    let off = run_tlc_rs(&dir, "CdotChain.tla", "CdotChain.cfg", "1", &[]);
    assert_ne!(off.code, 0, "stdout:\n{}", off.stdout);
    assert!(
        off.stdout
            .contains("The current version of TLC does not support action composition.")
            || off
                .stderr
                .contains("The current version of TLC does not support action composition."),
        "stdout:\n{}\nstderr:\n{}",
        off.stdout,
        off.stderr
    );

    for workers in ["1", "2"] {
        let on = run_tlc_rs(
            &dir,
            "CdotChain.tla",
            "CdotChain.cfg",
            workers,
            &["--tlcrs-ext"],
        );
        assert_eq!(
            on.code, 0,
            "w{workers} stdout:\n{}\nstderr:\n{}",
            on.stdout, on.stderr
        );
        assert!(
            on.stdout.contains("2 distinct states found"),
            "{}",
            on.stdout
        );
    }
}

#[test]
fn cdot_continuation_sees_s0_and_preserves_existing_s1_bindings() {
    let tla = concat!(
        "---- MODULE CdotCont ----\n",
        "EXTENDS Naturals\n",
        "VARIABLES x, y\n",
        "Init == x = 0 /\\ y = 0\n",
        "Inc == x < 4 /\\ x' = x + 1\n",
        "Reset == x = 4 /\\ x' = 0 /\\ UNCHANGED y\n",
        "Next == (y' = 5 /\\ ((Inc \\cdot Inc) /\\ (x' = x + 2))) \\/ Reset\n",
        "Inv == y \\in {0, 5} /\\ x \\in {0, 2, 4}\n",
        "====\n",
    );
    let cfg = "INIT Init\nNEXT Next\nINVARIANT Inv\nCHECK_DEADLOCK FALSE\n";
    let dir = temp_dir("cont");
    write_case(&dir, "CdotCont", tla, cfg);

    let on = run_tlc_rs(&dir, "CdotCont.tla", "CdotCont.cfg", "1", &["--tlcrs-ext"]);
    assert_eq!(on.code, 0, "stdout:\n{}\nstderr:\n{}", on.stdout, on.stderr);
    assert!(
        on.stdout.contains("4 distinct states found"),
        "{}",
        on.stdout
    );
}

#[test]
fn enabled_transitive_closure_handles_cycles_pass_and_trap_fail() {
    let pass_tla = concat!(
        "---- MODULE ClosurePass ----\n",
        "EXTENDS Naturals\n",
        "VARIABLE x\n",
        "Init == x = 0\n",
        "Next == x' = (x + 1) % 4\n",
        "RECURSIVE _^+\n",
        "A^+ == A \\/ (A \\cdot A^+)\n",
        "RECURSIVE NextPlus\n",
        "NextPlus == Next \\/ (Next \\cdot NextPlus)\n",
        "Reach3 == ENABLED (NextPlus /\\ x' = 3)\n",
        "====\n",
    );
    let fail_tla = concat!(
        "---- MODULE ClosureFail ----\n",
        "EXTENDS Naturals\n",
        "VARIABLE x\n",
        "Init == x = 0\n",
        "Next == (x < 2 /\\ x' = x + 1) \\/ (x = 2 /\\ x' = 2) \\/ (x = 3 /\\ x' = 3)\n",
        "RECURSIVE NextPlus\n",
        "NextPlus == Next \\/ (NextPlus \\cdot Next)\n",
        "Reach3 == ENABLED (NextPlus /\\ x' = 3)\n",
        "====\n",
    );
    let cfg = "INIT Init\nNEXT Next\nINVARIANT Reach3\nCHECK_DEADLOCK FALSE\n";
    let dir = temp_dir("closure");
    write_case(&dir, "ClosurePass", pass_tla, cfg);
    write_case(&dir, "ClosureFail", fail_tla, cfg);

    let pass = run_tlc_rs(
        &dir,
        "ClosurePass.tla",
        "ClosurePass.cfg",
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
        "ClosureFail.tla",
        "ClosureFail.cfg",
        "1",
        &["--tlcrs-ext"],
    );
    assert_eq!(
        fail.code, 12,
        "stdout:\n{}\nstderr:\n{}",
        fail.stdout, fail.stderr
    );
}

#[test]
fn property_always_composed_action_exercises_eval_cdot() {
    let tla = concat!(
        "---- MODULE CdotProp ----\n",
        "EXTENDS Naturals\n",
        "VARIABLE x\n",
        "Init == x = 0\n",
        "Step == x' = (x + 1) % 4\n",
        "Next == Step \\cdot Step\n",
        "Prop == [][Step \\cdot Step]_x\n",
        "====\n",
    );
    let cfg = "INIT Init\nNEXT Next\nPROPERTY Prop\nCHECK_DEADLOCK FALSE\n";
    let dir = temp_dir("prop");
    write_case(&dir, "CdotProp", tla, cfg);

    let on = run_tlc_rs(&dir, "CdotProp.tla", "CdotProp.cfg", "1", &["--tlcrs-ext"]);
    assert_eq!(on.code, 0, "stdout:\n{}\nstderr:\n{}", on.stdout, on.stderr);
}
