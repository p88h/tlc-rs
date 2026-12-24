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
    let dir =
        std::env::temp_dir().join(format!("tlcrs-ext-r10-{label}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("mkdir");
    dir
}

struct RunResult {
    code: i32,
    stdout: String,
    stderr: String,
}

fn run_tlc_rs(dir: &Path, spec: &str, cfg: &str, extra_args: &[&str]) -> RunResult {
    let mut cmd = Command::new(bin());
    cmd.current_dir(dir).args(extra_args).args([
        "-workers", "1", "-fp", "0", "-seed", "1", "-config", cfg, spec,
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
fn round10_r10_1_may_def_guard_bypass_next_and_enabled() {
    let cfg = "INIT Init\nNEXT Next\nINVARIANT Inv\nCHECK_DEADLOCK FALSE\n";

    let dir_next = temp_dir("next");
    let tla_next = "---- MODULE R10_MayDefGuardBypass ----\nEXTENDS Naturals\nVARIABLES a, x, y\nInit == a = 0 /\\ x = 0 /\\ y = 0\nNext ==\n    /\\ (IF a = 0 THEN y' = 0 ELSE a = 1)\n    /\\ y' > 0\n    /\\ y' = x'\n    /\\ x' = 10 \\div a\n    /\\ a' = a\nInv == a = 0\n====\n";
    write_case(&dir_next, "R10_MayDefGuardBypass", tla_next, cfg);
    let r_next = run_tlc_rs(
        &dir_next,
        "R10_MayDefGuardBypass.tla",
        "R10_MayDefGuardBypass.cfg",
        &["--tlcrs-ext"],
    );
    assert_eq!(
        r_next.code, 0,
        "R10-1 Next stdout:\n{}\nstderr:\n{}",
        r_next.stdout, r_next.stderr
    );
    let _ = fs::remove_dir_all(&dir_next);

    let dir_en = temp_dir("enabled");
    let tla_en = "---- MODULE R10_Enabled ----\nEXTENDS Naturals\nVARIABLES a, x, y\nAct ==\n    /\\ (IF a = 0 THEN y' = 0 ELSE a = 1)\n    /\\ y' > 0\n    /\\ y' = x'\n    /\\ x' = 10 \\div a\n    /\\ a' = a\nInit == a = 0 /\\ x = 0 /\\ y = 0\nNext == /\\ ~ENABLED Act /\\ UNCHANGED <<a, x, y>>\nInv == a = 0\n====\n";
    write_case(&dir_en, "R10_Enabled", tla_en, cfg);
    let r_en = run_tlc_rs(
        &dir_en,
        "R10_Enabled.tla",
        "R10_Enabled.cfg",
        &["--tlcrs-ext"],
    );
    assert_eq!(
        r_en.code, 0,
        "R10-1 ENABLED stdout:\n{}\nstderr:\n{}",
        r_en.stdout, r_en.stderr
    );
    let _ = fs::remove_dir_all(&dir_en);
}
