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
    let dir = std::env::temp_dir().join(format!("tlcrs-ext-r8-{label}-{}-{n}", std::process::id()));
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
fn round8_r8_1_short_circuit_and_lazy_params() {
    let cfg = "INIT Init\nNEXT Next\nINVARIANT Inv\nCHECK_DEADLOCK FALSE\n";
    let cases = [
        (
            "r8-1a-unch",
            "R8_1A",
            "---- MODULE R8_1A ----\nEXTENDS Naturals\nVARIABLES x, y\nInner == /\\ UNCHANGED <<x, y + 0>>\n         /\\ y' = 10 \\div x\nInit == x = 0 /\\ y = 0\nNext == /\\ x' = 1 /\\ Inner\nInv == y = 0\n====\n",
        ),
        (
            "r8-1b-op",
            "R8_1B_Op",
            "---- MODULE R8_1B_Op ----\nEXTENDS Naturals\nVARIABLES x, y\nFirst(a, b) == a\nInit == x = 0 /\\ y = 0\nNext == /\\ (First(x > 0, y' > 0) = TRUE)\n        /\\ y' = 10 \\div x\n        /\\ x' = x\nInv == y = 0\n====\n",
        ),
        (
            "r8-1b-let",
            "R8_1B_Let",
            "---- MODULE R8_1B_Let ----\nEXTENDS Naturals\nVARIABLES x, y\nInit == x = 0 /\\ y = 0\nNext == /\\ ((LET u == y' > 0 IN x > 0) = TRUE)\n        /\\ y' = 10 \\div x\n        /\\ x' = x\nInv == y = 0\n====\n",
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
fn round8_r8_2_may_def_rebind_and_enabled_tok_collision() {
    let cfg = "INIT Init\nNEXT Next\nINVARIANT Inv\nCHECK_DEADLOCK FALSE\n";
    let dir_a = temp_dir("r8-2a-guard");
    let tla_a = "---- MODULE R8_2A ----\nEXTENDS Naturals\nVARIABLES a, b, x\nInit == a = 0 /\\ b = 1 /\\ x = 0\nNext == /\\ (b = 1 => x' = 1)\n        /\\ (a = 1 /\\ x' > 0)\n        /\\ x' = \"hello\"\n        /\\ a' = a\n        /\\ b' = b\nInv == a = 0\n====\n";
    write_case(&dir_a, "R8_2A", tla_a, cfg);
    let ra = run_tlc_rs(&dir_a, "R8_2A.tla", "R8_2A.cfg", &["--tlcrs-ext"]);
    assert_eq!(
        ra.code, 0,
        "R8-2A guard stdout:\n{}\nstderr:\n{}",
        ra.stdout, ra.stderr
    );
    let _ = fs::remove_dir_all(&dir_a);

    let dir_a2 = temp_dir("r8-2a-nonguard");
    let tla_a2 = "---- MODULE R8_2A2 ----\nEXTENDS Naturals\nVARIABLES b, x\nInit == b = 1 /\\ x = 0\nNext == /\\ (b = 1 => x' = 1)\n        /\\ x' > 10\n        /\\ x' = \"hello\"\n        /\\ b' = b\nInv == x = 0\n====\n";
    write_case(&dir_a2, "R8_2A2", tla_a2, cfg);
    let ra2 = run_tlc_rs(&dir_a2, "R8_2A2.tla", "R8_2A2.cfg", &["--tlcrs-ext"]);
    assert_eq!(
        ra2.code, 0,
        "R8-2A non-guard stdout:\n{}\nstderr:\n{}",
        ra2.stdout, ra2.stderr
    );
    let _ = fs::remove_dir_all(&dir_a2);

    let dir_b = temp_dir("r8-2b-tok");
    fs::write(
        dir_b.join("Inner.tla"),
        "---- MODULE Inner ----\nEXTENDS Naturals\nVARIABLES a, x\nStep == /\\ (a = 1 /\\ x' > 0) /\\ x' = \"hello\"\n====\n",
    )
    .expect("write inner");
    let tla_b = "---- MODULE Outer ----\nEXTENDS Naturals\nVARIABLES a, x\nI == INSTANCE Inner\nInit == a = 0 /\\ x = 0\nNext == /\\ a' = a\n        /\\ x' = x\n        /\\ ~ENABLED (x' = 1 /\\ I!Step)\nInv == a = 0\n====\n";
    write_case(&dir_b, "Outer", tla_b, cfg);
    let cb = run_tlc_rs(&dir_b, "Outer.tla", "Outer.cfg", &[]);
    let rb = run_tlc_rs(&dir_b, "Outer.tla", "Outer.cfg", &["--tlcrs-ext"]);
    assert_eq!(
        cb.code, 0,
        "R8-2B classic stdout:\n{}\nstderr:\n{}",
        cb.stdout, cb.stderr
    );
    assert_eq!(
        rb.code, 0,
        "R8-2B ext stdout:\n{}\nstderr:\n{}",
        rb.stdout, rb.stderr
    );
    let _ = fs::remove_dir_all(&dir_b);
}

#[test]
fn round8_r8_4_domain_kind_and_quantifier_shadowing() {
    let cfg = "INIT Init\nNEXT Next\nINVARIANT Inv\nCHECK_DEADLOCK FALSE\n";

    let dir_4a = temp_dir("r8-4a-ite");
    let tla_4a = "---- MODULE R8_4A ----\nEXTENDS Naturals\nVARIABLES a, x, y\nInit == a = 0 /\\ x = 0 /\\ y = 0\nNext == /\\ x' \\in (IF a = 0 THEN {0, 1} ELSE Nat)\n        /\\ y' = 10 \\div x'\n        /\\ x' = 1\n        /\\ a' = a\nInv == x \\in {0, 1}\n====\n";
    write_case(&dir_4a, "R8_4A", tla_4a, cfg);
    let c4a = run_tlc_rs(&dir_4a, "R8_4A.tla", "R8_4A.cfg", &[]);
    let r4a = run_tlc_rs(&dir_4a, "R8_4A.tla", "R8_4A.cfg", &["--tlcrs-ext"]);
    assert_ne!(
        c4a.code, 0,
        "R8-4A classic stdout:\n{}\nstderr:\n{}",
        c4a.stdout, c4a.stderr
    );
    assert_eq!(
        r4a.code, c4a.code,
        "R8-4A ext stdout:\n{}\nstderr:\n{}",
        r4a.stdout, r4a.stderr
    );
    let _ = fs::remove_dir_all(&dir_4a);

    let dir_4b = temp_dir("r8-4b-cp");
    let tla_4b = "---- MODULE R8_4B ----\nEXTENDS Naturals\nVARIABLES x, y\nInit == x = <<0, 0>> /\\ y = 0\nNext == /\\ x' \\in ((1..y) \\X Nat)\n        /\\ x' = <<10 \\div y, 1>>\n        /\\ y' = y\nInv == y = 0\n====\n";
    write_case(&dir_4b, "R8_4B", tla_4b, cfg);
    let r4b = run_tlc_rs(&dir_4b, "R8_4B.tla", "R8_4B.cfg", &["--tlcrs-ext"]);
    assert_eq!(
        r4b.code, 0,
        "R8-4B stdout:\n{}\nstderr:\n{}",
        r4b.stdout, r4b.stderr
    );
    let _ = fs::remove_dir_all(&dir_4b);

    let dir_4c = temp_dir("r8-4c-shadow");
    let tla_4c = "---- MODULE R8_4C ----\nEXTENDS Naturals\nVARIABLE x\nRECURSIVE Wrap(_)\nWrap(n) ==\n    /\\ IF n = 1 THEN x' > 0 ELSE TRUE\n    /\\ \\E k \\in (IF n = 0 THEN {{1}} ELSE {Nat}) :\n         IF n = 0 THEN Wrap(1) ELSE x' \\in k\n    /\\ IF n = 1 THEN x' = 1 ELSE TRUE\nInit == x = 1\nNext == Wrap(0)\nInv == x = 1\n====\n";
    write_case(&dir_4c, "R8_4C", tla_4c, cfg);
    let c4c = run_tlc_rs(&dir_4c, "R8_4C.tla", "R8_4C.cfg", &[]);
    let r4c = run_tlc_rs(&dir_4c, "R8_4C.tla", "R8_4C.cfg", &["--tlcrs-ext"]);
    assert_eq!(
        r4c.code, c4c.code,
        "R8-4C ext stdout:\n{}\nclassic stdout:\n{}",
        r4c.stdout, c4c.stdout
    );
    assert!(
        !r4c.stdout.contains("non-enumerable"),
        "R8-4C unexpected non-enumerable error:\n{}",
        r4c.stdout
    );
    let _ = fs::remove_dir_all(&dir_4c);
}
