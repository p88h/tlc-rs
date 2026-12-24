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
    let dir = std::env::temp_dir().join(format!("tlcrs-ext-r7-{label}-{}-{n}", std::process::id()));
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
fn round7_audit_regressions_r7_1_short_circuit_guards() {
    let cfg = "INIT Init\nNEXT Next\nINVARIANT Inv\nCHECK_DEADLOCK FALSE\n";
    let cases = [
        (
            "r7-1a-param",
            "GuardParam",
            "---- MODULE GuardParam ----\nEXTENDS Naturals\nVARIABLES x, y\nGuard(u, v) == u > 0 /\\ v' > 0\nInit == x = 0 /\\ y = 0\nNext == /\\ Guard(x, y)\n        /\\ y' = 10 \\div x\n        /\\ x' = x\nInv == y = 0\n====\n",
        ),
        (
            "r7-1b-be",
            "GuardBE",
            "---- MODULE GuardBE ----\nEXTENDS Naturals\nVARIABLES x, y\nInit == x = 0 /\\ y = 0\nNext == /\\ (\\E k \\in 1..x : y' > k)\n        /\\ y' = 10 \\div x\n        /\\ x' = x\nInv == y = 0\n====\n",
        ),
        (
            "r7-1c-not",
            "GuardNot",
            "---- MODULE GuardNot ----\nEXTENDS Naturals\nVARIABLES x, y\nInit == x = 0 /\\ y = 0\nNext == /\\ ~(x = 0 \\/ y' = 0)\n        /\\ y' = 10 \\div x\n        /\\ x' = x\nInv == y = 0\n====\n",
        ),
        (
            "r7-1d-eq",
            "GuardEq",
            "---- MODULE GuardEq ----\nEXTENDS Naturals\nVARIABLES x, y\nInit == x = 0 /\\ y = 0\nNext == /\\ ((x > 0 /\\ y' > 0) = TRUE)\n        /\\ y' = 10 \\div x\n        /\\ x' = x\nInv == y = 0\n====\n",
        ),
    ];
    for (label, name, tla) in cases {
        let dir = temp_dir(label);
        write_case(&dir, name, tla, cfg);
        let r = run_tlc_rs(
            &dir,
            &format!("{name}.tla"),
            &format!("{name}.cfg"),
            &["--tlcrs-ext"],
        );
        assert_eq!(
            r.code, 0,
            "{label} stdout:\n{}\nstderr:\n{}",
            r.stdout, r.stderr
        );
        let _ = fs::remove_dir_all(&dir);
    }
}

#[test]
fn round7_audit_regressions_r7_2_partial_ops_and_sets() {
    let cfg = "INIT Init\nNEXT Next\nINVARIANT Inv\nCHECK_DEADLOCK FALSE\n";
    let cases = [
        (
            "r7-2a-eq",
            "PartialEq",
            "---- MODULE PartialEq ----\nEXTENDS Naturals\nVARIABLES tag, x, y\nInit == tag = \"int\" /\\ x = 0 /\\ y = FALSE\nNext == /\\ (tag = \"str\" /\\ (y' => TRUE))\n        /\\ y' = (x = \"hello\")\n        /\\ tag' = tag\n        /\\ x' = x\nInv == y = FALSE\n====\n",
        ),
        (
            "r7-2b-ite",
            "PartialIte",
            "---- MODULE PartialIte ----\nEXTENDS Naturals\nVARIABLES tag, x, y\nInit == tag = \"int\" /\\ x = 0 /\\ y = 0\nNext == /\\ (tag = \"bool\" /\\ y' > 0)\n        /\\ y' = IF x THEN 1 ELSE 2\n        /\\ tag' = tag\n        /\\ x' = x\nInv == y = 0\n====\n",
        ),
        (
            "r7-2c-cap",
            "PartialCap",
            "---- MODULE PartialCap ----\nEXTENDS Naturals\nVARIABLES a, m\nS == [k : {1}] \\cap [k : {\"a\"}]\nInit == a = 0 /\\ m = [k |-> 1]\nNext == /\\ (a = 1 /\\ m' /= m)\n        /\\ m' \\in S\n        /\\ a' = a\nInv == a = 0\n====\n",
        ),
        (
            "r7-2d-pred",
            "PartialPred",
            "---- MODULE PartialPred ----\nEXTENDS Naturals\nVARIABLES a, m\nS == {<<u, v>> \\in SUBSET {0} : TRUE}\nInit == a = 0 /\\ m = {}\nNext == /\\ (a = 1 /\\ m' /= m)\n        /\\ m' \\in S\n        /\\ a' = a\nInv == a = 0\n====\n",
        ),
    ];
    for (label, name, tla) in cases {
        let dir = temp_dir(label);
        write_case(&dir, name, tla, cfg);
        let r = run_tlc_rs(
            &dir,
            &format!("{name}.tla"),
            &format!("{name}.cfg"),
            &["--tlcrs-ext"],
        );
        assert_eq!(
            r.code, 0,
            "{label} stdout:\n{}\nstderr:\n{}",
            r.stdout, r.stderr
        );
        let _ = fs::remove_dir_all(&dir);
    }
}

#[test]
fn round7_audit_regressions_r7_3_and_r7_4() {
    let cfg = "INIT Init\nNEXT Next\nINVARIANT Inv\nCHECK_DEADLOCK FALSE\n";

    let dir_3a = temp_dir("r7-3a-fcn-dom");
    let tla_3a = "---- MODULE FcnDomAssert ----\nEXTENDS Naturals, TLC\nVARIABLES a, m\nF == [x \\in {{t \\in SUBSET {0} : Assert(FALSE, \"boom\")}} |-> 1]\nG == [x \\in {{0}} |-> 1]\nS == [k : {F}] \\cap [k : {G}]\nInit == a = 0 /\\ m = [k |-> G]\nNext == /\\ (a = 1 /\\ m' /= m)\n        /\\ m' \\in S\n        /\\ a' = a\nInv == a = 0\n====\n";
    write_case(&dir_3a, "FcnDomAssert", tla_3a, cfg);
    let r3a = run_tlc_rs(
        &dir_3a,
        "FcnDomAssert.tla",
        "FcnDomAssert.cfg",
        &["--tlcrs-ext"],
    );
    assert_eq!(
        r3a.code, 0,
        "R7-3a stdout:\n{}\nstderr:\n{}",
        r3a.stdout, r3a.stderr
    );
    let _ = fs::remove_dir_all(&dir_3a);

    let dir_3b = temp_dir("r7-3b-seq-side");
    let tla_3b = "---- MODULE SeqSide ----\nEXTENDS Naturals, Sequences, TLC\nVARIABLE x\nS == Seq({t \\in SUBSET {0} : PrintT(\"side\")})\nInit == x = 0\nNext == /\\ (<<>> \\in S)\n        /\\ x' > x\n        /\\ x' = 1\nInv == x \\in 0..1\n====\n";
    write_case(&dir_3b, "SeqSide", tla_3b, cfg);
    let c3b = run_tlc_rs(&dir_3b, "SeqSide.tla", "SeqSide.cfg", &[]);
    let r3b = run_tlc_rs(&dir_3b, "SeqSide.tla", "SeqSide.cfg", &["--tlcrs-ext"]);
    assert_eq!(
        c3b.code, 75,
        "R7-3b classic stdout:\n{}\nstderr:\n{}",
        c3b.stdout, c3b.stderr
    );
    assert_eq!(
        r3b.code, c3b.code,
        "R7-3b ext stdout:\n{}\nstderr:\n{}",
        r3b.stdout, r3b.stderr
    );
    let _ = fs::remove_dir_all(&dir_3b);

    let dir_4 = temp_dir("r7-4-override");
    fs::write(
        dir_4.join("Inner.tla"),
        "---- MODULE Inner ----\nEXTENDS Naturals\nVARIABLES x, a\nStep == /\\ x' \\in Nat\n        /\\ (x' = x /\\ a = 1)\n        /\\ a' = a\n====\n",
    )
    .expect("write inner");
    let tla_4 = "---- MODULE Outer ----\nEXTENDS Naturals, Bags\nVARIABLES x, a\nI == INSTANCE Inner WITH Nat <- EmptyBag\nInit == a = 0 /\\ x = EmptyBag\nNext == I!Step\nInv == a = 0\n====\n";
    write_case(&dir_4, "Outer", tla_4, cfg);
    let c4 = run_tlc_rs(&dir_4, "Outer.tla", "Outer.cfg", &[]);
    let r4 = run_tlc_rs(&dir_4, "Outer.tla", "Outer.cfg", &["--tlcrs-ext"]);
    assert_ne!(
        c4.code, 0,
        "R7-4 classic should fail:\n{}\nstderr:\n{}",
        c4.stdout, c4.stderr
    );
    assert_eq!(
        r4.code, c4.code,
        "R7-4 ext stdout:\n{}\nstderr:\n{}",
        r4.stdout, r4.stderr
    );
    let _ = fs::remove_dir_all(&dir_4);
}
