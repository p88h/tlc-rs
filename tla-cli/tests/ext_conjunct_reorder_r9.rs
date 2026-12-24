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
    let dir = std::env::temp_dir().join(format!("tlcrs-ext-r9-{label}-{}-{n}", std::process::id()));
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
fn round9_audit_regressions_r9_1_through_r9_3() {
    let cfg = "INIT Init\nNEXT Next\nINVARIANT Inv\nCHECK_DEADLOCK FALSE\n";

    let dir_1 = temp_dir("r9-1-let-shadow");
    let tla_1 = "---- MODULE R9_1_LetShadow ----\nEXTENDS Naturals, TLC\nVARIABLES x, y\nDone(n, dom) == TRUE\nPureHook == TRUE\nImpureHook == RandomElement({1}) = 1\nStep(F(_, _), Hook, n, dom) ==\n    /\\ LET S == dom IN\n       /\\ (IF n = 0 THEN F(1, {0, 1}) ELSE TRUE)\n       /\\ x' \\in S\n    /\\ Hook\n    /\\ (IF n = 1 THEN y' = 10 \\div x' ELSE y' = 10)\n    /\\ x' = 1\nHelper(a, b) == Step(Done, PureHook, a, b)\nInit == x = 1 /\\ y = 10\nNext == /\\ x' = x\n        /\\ y' = y\n        /\\ ENABLED Step(Helper, ImpureHook, 0, Nat)\nInv == x = 1\n====\n";
    write_case(&dir_1, "R9_1_LetShadow", tla_1, cfg);
    let c1 = run_tlc_rs(&dir_1, "R9_1_LetShadow.tla", "R9_1_LetShadow.cfg", &[]);
    let r1 = run_tlc_rs(
        &dir_1,
        "R9_1_LetShadow.tla",
        "R9_1_LetShadow.cfg",
        &["--tlcrs-ext"],
    );
    assert_ne!(
        c1.code, 0,
        "R9-1 classic should fail:\n{}\nstderr:\n{}",
        c1.stdout, c1.stderr
    );
    assert_eq!(
        r1.code, c1.code,
        "R9-1 ext stdout:\n{}\nclassic stdout:\n{}",
        r1.stdout, c1.stdout
    );
    let _ = fs::remove_dir_all(&dir_1);

    let dir_2 = temp_dir("r9-2-init-enabled");
    let tla_2 = "---- MODULE R9_2_InitEnabled ----\nEXTENDS Naturals\nVARIABLES a, x, y\nAct == /\\ (a = 1 /\\ x' > 0)\n       /\\ x' = y\nInit == /\\ a = 0\n        /\\ ~ENABLED Act\n        /\\ x = 0\n        /\\ y = 0\nNext == UNCHANGED <<a, x, y>>\nInv == a = 0\n====\n";
    write_case(&dir_2, "R9_2_InitEnabled", tla_2, cfg);
    let r2 = run_tlc_rs(
        &dir_2,
        "R9_2_InitEnabled.tla",
        "R9_2_InitEnabled.cfg",
        &["--tlcrs-ext"],
    );
    assert_eq!(
        r2.code, 0,
        "R9-2 ext stdout:\n{}\nstderr:\n{}",
        r2.stdout, r2.stderr
    );
    let _ = fs::remove_dir_all(&dir_2);

    let dir_3 = temp_dir("r9-3-unch-nop");
    let tla_3 = "---- MODULE R9_3_UnchangedNop ----\nEXTENDS Naturals\nVARIABLES a, x\nPair == <<x, 0>>\nInit == a = 0 /\\ x = 0\nNext == /\\ (a = 1 /\\ x' > 0)\n        /\\ UNCHANGED (Pair!1)\n        /\\ a' = a\nInv == a = 0\n====\n";
    write_case(&dir_3, "R9_3_UnchangedNop", tla_3, cfg);
    let r3 = run_tlc_rs(
        &dir_3,
        "R9_3_UnchangedNop.tla",
        "R9_3_UnchangedNop.cfg",
        &["--tlcrs-ext"],
    );
    assert_eq!(
        r3.code, 0,
        "R9-3 ext stdout:\n{}\nstderr:\n{}",
        r3.stdout, r3.stderr
    );
    let _ = fs::remove_dir_all(&dir_3);
}
