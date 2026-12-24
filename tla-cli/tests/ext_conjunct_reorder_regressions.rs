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
    let dir = std::env::temp_dir().join(format!("tlcrs-ext-r3-{label}-{}-{n}", std::process::id()));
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
fn round3_audit_regressions_r3_1_through_r3_5() {
    let cfg = "INIT Init\nNEXT Next\nINVARIANT Inv\nCHECK_DEADLOCK FALSE\n";

    let dir_1 = temp_dir("r3-1-implies");
    let tla_1 = "---- MODULE ImpliesCrash ----\nEXTENDS Naturals\nVARIABLES a, w, y\nInit == a = 1 /\\ w = 1 /\\ y = 1\nNext == /\\ ((a = 1 => y' = 1) /\\ (a = 1 => w' = 1))\n        /\\ (a' = a /\\ 10 \\div y' = 10)\n        /\\ y' \\in {0, 1}\n        /\\ w' = 1\nInv == y = 1\n====\n";
    write_case(&dir_1, "ImpliesCrash", tla_1, cfg);
    let r1 = run_tlc_rs(
        &dir_1,
        "ImpliesCrash.tla",
        "ImpliesCrash.cfg",
        &["--tlcrs-ext"],
    );
    assert_eq!(
        r1.code, 0,
        "R3-1 stdout:\n{}\nstderr:\n{}",
        r1.stdout, r1.stderr
    );
    let _ = fs::remove_dir_all(&dir_1);

    let dir_2 = temp_dir("r3-2-preeval");
    let tla_2 = "---- MODULE PreEvalMayDefCrash ----\nEXTENDS Naturals\nVARIABLES m, w, x\nMessages == [id : {1}]\nAllMsgs == {[id |-> 0], [id |-> 1]}\nInit == m = [id |-> 1] /\\ w = [id |-> 1] /\\ x = 10\nNext == /\\ (m' \\in Messages /\\ w' \\in Messages)\n        /\\ x' = 10 \\div m'.id\n        /\\ m' \\in AllMsgs\n        /\\ w' \\in AllMsgs\nInv == m.id = 1\n====\n";
    write_case(&dir_2, "PreEvalMayDefCrash", tla_2, cfg);
    let r2 = run_tlc_rs(
        &dir_2,
        "PreEvalMayDefCrash.tla",
        "PreEvalMayDefCrash.cfg",
        &["--tlcrs-ext"],
    );
    assert_eq!(
        r2.code, 0,
        "R3-2 stdout:\n{}\nstderr:\n{}",
        r2.stdout, r2.stderr
    );
    let _ = fs::remove_dir_all(&dir_2);

    let dir_3 = temp_dir("r3-3-enabled-inst");
    fs::write(
        dir_3.join("Inner.tla"),
        "---- MODULE Inner ----\nEXTENDS Naturals\nVARIABLES u, t, v, w, r\nStep == /\\ (u' = 1 /\\ t' = 1)\n        /\\ v' = 10 \\div u'\n        /\\ w' = 1\n        /\\ r' = 1\nEn == ENABLED Step\n====\n",
    )
    .expect("write inner");
    let tla_3 = "---- MODULE Outer ----\nEXTENDS Naturals\nVARIABLES y, q, z\nI == INSTANCE Inner WITH u <- y + 1, t <- q + 1, v <- z, w <- y, r <- q\nInit == y = 0 /\\ q = 0 /\\ z = 0\nNext == /\\ IF I!En THEN y' = 1 ELSE y' = 0\n        /\\ q' = q\n        /\\ z' = z\nInv == y \\in {0, 1}\n====\n";
    write_case(&dir_3, "Outer", tla_3, cfg);
    let r3 = run_tlc_rs(&dir_3, "Outer.tla", "Outer.cfg", &["--tlcrs-ext"]);
    assert_eq!(
        r3.code, 0,
        "R3-3 stdout:\n{}\nstderr:\n{}",
        r3.stdout, r3.stderr
    );
    let _ = fs::remove_dir_all(&dir_3);

    let dir_4 = temp_dir("r3-4-hof");
    let tla_4 = "---- MODULE HofCrash ----\nEXTENDS Naturals\nVARIABLES w, x, y\nBind(Op(_, _), a, b) == Op(a, b)\nInit == w = 0 /\\ x = 0 /\\ y = 1\nNext == /\\ (Bind(=, y', 1) /\\ Bind(=, w', 1))\n        /\\ x' = 10 \\div y'\n        /\\ y' \\in {0, 1}\n        /\\ w' = 1\nInv == y = 1\n====\n";
    write_case(&dir_4, "HofCrash", tla_4, cfg);
    let r4 = run_tlc_rs(&dir_4, "HofCrash.tla", "HofCrash.cfg", &["--tlcrs-ext"]);
    assert_eq!(
        r4.code, 0,
        "R3-4 stdout:\n{}\nstderr:\n{}",
        r4.stdout, r4.stderr
    );
    let _ = fs::remove_dir_all(&dir_4);

    let dir_5 = temp_dir("r3-5-guard");
    let tla_5 = "---- MODULE GuardDelayCrash ----\nEXTENDS Naturals\nVARIABLES x, y\nInit == x = 0 /\\ y = 0\nNext == /\\ (x > 0 /\\ y' > 0)\n        /\\ (10 \\div x = 5)\n        /\\ y' = 1\n        /\\ x' = x\nInv == y = 0\n====\n";
    write_case(&dir_5, "GuardDelayCrash", tla_5, cfg);
    let r5 = run_tlc_rs(
        &dir_5,
        "GuardDelayCrash.tla",
        "GuardDelayCrash.cfg",
        &["--tlcrs-ext"],
    );
    assert_eq!(
        r5.code, 0,
        "R3-5 stdout:\n{}\nstderr:\n{}",
        r5.stdout, r5.stderr
    );
    let _ = fs::remove_dir_all(&dir_5);
}

#[test]
fn round4_audit_regressions_r4_1_through_r4_3() {
    let cfg = "INIT Init\nNEXT Next\nINVARIANT Inv\nCHECK_DEADLOCK FALSE\n";

    let dir_r41 = temp_dir("r4-1-assert");
    fs::write(
        dir_r41.join("Inner.tla"),
        "---- MODULE Inner ----\nEXTENDS Naturals\nVARIABLES u, v, w\nStep == /\\ ((1 = 1 => w' = 1) /\\ w' > 0 /\\ u = TRUE)\n        /\\ (v' = 1 /\\ v' > 10)\n        /\\ w' = 1\nEn == ENABLED Step\n====\n",
    )
    .expect("write inner");
    let tla_r41 = "---- MODULE Outer ----\nEXTENDS Naturals, TLC\nVARIABLES q, z\nI == INSTANCE Inner WITH u <- Assert(FALSE, \"boom\"), v <- z, w <- q\nInit == q = 0 /\\ z = 0\nNext == /\\ IF I!En THEN z' = 1 ELSE z' = 0\n        /\\ q' = q\nInv == z = 0\n====\n";
    write_case(&dir_r41, "Outer", tla_r41, cfg);
    let c_r41 = run_tlc_rs(&dir_r41, "Outer.tla", "Outer.cfg", &[]);
    let e_r41 = run_tlc_rs(&dir_r41, "Outer.tla", "Outer.cfg", &["--tlcrs-ext"]);
    assert_ne!(c_r41.code, 0, "classic should fail assert");
    assert_eq!(
        e_r41.code, c_r41.code,
        "R4-1 stdout:\n{}\nstderr:\n{}",
        e_r41.stdout, e_r41.stderr
    );
    let _ = fs::remove_dir_all(&dir_r41);

    let dir_r42a = temp_dir("r4-2a-union");
    let tla_r42a = "---- MODULE PreEvalUnionCrash ----\nEXTENDS Naturals\nVARIABLES m, w, x\nAllowed == UNION {1..1}\nInit == m = 1 /\\ w = 1 /\\ x = 10\nNext == /\\ (m' \\in Allowed /\\ w' \\in Allowed)\n        /\\ x' = 10 \\div m'\n        /\\ m' \\in {0, 1}\n        /\\ w' \\in {0, 1}\nInv == m = 1\n====\n";
    write_case(&dir_r42a, "PreEvalUnionCrash", tla_r42a, cfg);
    let e_r42a = run_tlc_rs(
        &dir_r42a,
        "PreEvalUnionCrash.tla",
        "PreEvalUnionCrash.cfg",
        &["--tlcrs-ext"],
    );
    assert_eq!(
        e_r42a.code, 0,
        "R4-2A stdout:\n{}\nstderr:\n{}",
        e_r42a.stdout, e_r42a.stderr
    );
    let _ = fs::remove_dir_all(&dir_r42a);

    let dir_r42b = temp_dir("r4-2b-sor");
    let tla_r42b = "---- MODULE SorCanonicalCrash ----\nEXTENDS Naturals\nVARIABLES a, m, y\nInit == a = 0 /\\ m = [id |-> 0] /\\ y = 0\nNext == /\\ (a = 1 /\\ y' > 0)\n        /\\ m' \\in [id : Nat]\n        /\\ y' = 1\n        /\\ a' = a\nInv == y = 0\n====\n";
    write_case(&dir_r42b, "SorCanonicalCrash", tla_r42b, cfg);
    let e_r42b = run_tlc_rs(
        &dir_r42b,
        "SorCanonicalCrash.tla",
        "SorCanonicalCrash.cfg",
        &["--tlcrs-ext"],
    );
    assert_eq!(
        e_r42b.code, 0,
        "R4-2B stdout:\n{}\nstderr:\n{}",
        e_r42b.stdout, e_r42b.stderr
    );
    let _ = fs::remove_dir_all(&dir_r42b);

    let dir_r43 = temp_dir("r4-3-divzero");
    let tla_r43 = "---- MODULE DefHoistDivZero ----\nEXTENDS Naturals\nVARIABLES x, y, z\nInit == x = 0 /\\ y = 0 /\\ z = 0\nNext == /\\ (x > 0 /\\ y' > 0)\n        /\\ z' = 10 \\div x\n        /\\ y' = 1\n        /\\ x' = x\nInv == z = 0\n====\n";
    write_case(&dir_r43, "DefHoistDivZero", tla_r43, cfg);
    let e_r43 = run_tlc_rs(
        &dir_r43,
        "DefHoistDivZero.tla",
        "DefHoistDivZero.cfg",
        &["--tlcrs-ext"],
    );
    assert_eq!(
        e_r43.code, 0,
        "R4-3 stdout:\n{}\nstderr:\n{}",
        e_r43.stdout, e_r43.stderr
    );
    let _ = fs::remove_dir_all(&dir_r43);
}

#[test]
fn round5_audit_regressions_r5_1_through_r5_3() {
    let cfg = "INIT Init\nNEXT Next\nINVARIANT Inv\nCHECK_DEADLOCK FALSE\n";

    let dir_r51 = temp_dir("r5-1-nonset");
    let tla_r51 = "---- MODULE NonSetDom ----\nEXTENDS Naturals, Bags\nVARIABLES a, m\nInit == a = 0 /\\ m = EmptyBag\nNext == /\\ (a = 1 /\\ m' /= m)\n        /\\ m' \\in EmptyBag\n        /\\ a' = a\nInv == a = 0\n====\n";
    write_case(&dir_r51, "NonSetDom", tla_r51, cfg);
    let e_r51 = run_tlc_rs(&dir_r51, "NonSetDom.tla", "NonSetDom.cfg", &["--tlcrs-ext"]);
    assert_eq!(
        e_r51.code, 0,
        "R5-1 stdout:\n{}\nstderr:\n{}",
        e_r51.stdout, e_r51.stderr
    );
    let _ = fs::remove_dir_all(&dir_r51);

    let dir_r52a = temp_dir("r5-2a-hofdiv");
    let tla_r52a = "---- MODULE HofDiv ----\nEXTENDS Naturals\nVARIABLES x, y\nApply(Op(_, _), a, b) == Op(a, b)\nInit == x = 0 /\\ y = 0\nNext == /\\ (x = 1 /\\ y' > 0)\n        /\\ y' = Apply(\\div, 10, x)\n        /\\ x' = x\nInv == y = 0\n====\n";
    write_case(&dir_r52a, "HofDiv", tla_r52a, cfg);
    let e_r52a = run_tlc_rs(&dir_r52a, "HofDiv.tla", "HofDiv.cfg", &["--tlcrs-ext"]);
    assert_eq!(
        e_r52a.code, 0,
        "R5-2A stdout:\n{}\nstderr:\n{}",
        e_r52a.stdout, e_r52a.stderr
    );
    let _ = fs::remove_dir_all(&dir_r52a);

    let dir_r52b = temp_dir("r5-2b-case");
    let tla_r52b = "---- MODULE CasePartial ----\nEXTENDS Naturals\nVARIABLES x, y\nInit == x = 0 /\\ y = 0\nNext == /\\ (x = 1 /\\ y' > 0)\n        /\\ y' = CASE x = 1 -> 10 [] x = 2 -> 20\n        /\\ x' = x\nInv == y = 0\n====\n";
    write_case(&dir_r52b, "CasePartial", tla_r52b, cfg);
    let e_r52b = run_tlc_rs(
        &dir_r52b,
        "CasePartial.tla",
        "CasePartial.cfg",
        &["--tlcrs-ext"],
    );
    assert_eq!(
        e_r52b.code, 0,
        "R5-2B stdout:\n{}\nstderr:\n{}",
        e_r52b.stdout, e_r52b.stderr
    );
    let _ = fs::remove_dir_all(&dir_r52b);

    let dir_r52c = temp_dir("r5-2c-expt");
    let tla_r52c = "---- MODULE ExptPartial ----\nEXTENDS Naturals\nVARIABLES x, y\nInit == x = 0 /\\ y = 0\nNext == /\\ (x = 1 /\\ y' > 0)\n        /\\ y' = x ^ x\n        /\\ x' = x\nInv == y = 0\n====\n";
    write_case(&dir_r52c, "ExptPartial", tla_r52c, cfg);
    let e_r52c = run_tlc_rs(
        &dir_r52c,
        "ExptPartial.tla",
        "ExptPartial.cfg",
        &["--tlcrs-ext"],
    );
    assert_eq!(
        e_r52c.code, 0,
        "R5-2C stdout:\n{}\nstderr:\n{}",
        e_r52c.stdout, e_r52c.stderr
    );
    let _ = fs::remove_dir_all(&dir_r52c);

    let dir_r53 = temp_dir("r5-3-posnat");
    let tla_r53 = "---- MODULE PosNatReorder ----\nEXTENDS Naturals\nVARIABLE x\nPosNat == {n \\in Nat : n > 0}\nInit == x = 1\nNext == /\\ x' \\in PosNat\n        /\\ x' = 1\nInv == x = 1\n====\n";
    write_case(&dir_r53, "PosNatReorder", tla_r53, cfg);
    let e_r53 = run_tlc_rs(
        &dir_r53,
        "PosNatReorder.tla",
        "PosNatReorder.cfg",
        &["--tlcrs-ext"],
    );
    assert_eq!(
        e_r53.code, 0,
        "R5-3 stdout:\n{}\nstderr:\n{}",
        e_r53.stdout, e_r53.stderr
    );
    let _ = fs::remove_dir_all(&dir_r53);
}

#[test]
fn round6_audit_regressions_r6_1_through_r6_3() {
    let cfg = "INIT Init\nNEXT Next\nINVARIANT Inv\nCHECK_DEADLOCK FALSE\n";

    let dir_1 = temp_dir("r6-1-cap");
    let tla_1 = "---- MODULE CapNonSet ----\nEXTENDS Naturals, Bags\nVARIABLES a, m\nInit == a = 0 /\\ m = 0\nNext == /\\ (a = 1 /\\ m' /= m)\n        /\\ m' \\in ({1} \\cap EmptyBag)\n        /\\ a' = a\nInv == a = 0\n====\n";
    write_case(&dir_1, "CapNonSet", tla_1, cfg);
    let r1 = run_tlc_rs(&dir_1, "CapNonSet.tla", "CapNonSet.cfg", &["--tlcrs-ext"]);
    assert_eq!(
        r1.code, 0,
        "R6-1 cap stdout:\n{}\nstderr:\n{}",
        r1.stdout, r1.stderr
    );
    let _ = fs::remove_dir_all(&dir_1);

    let dir_1b = temp_dir("r6-1-diff");
    let tla_1b = "---- MODULE DiffNonSet ----\nEXTENDS Naturals, Bags\nVARIABLES a, m\nInit == a = 0 /\\ m = 0\nNext == /\\ (a = 1 /\\ m' /= m)\n        /\\ m' \\in ({1} \\ EmptyBag)\n        /\\ a' = a\nInv == a = 0\n====\n";
    write_case(&dir_1b, "DiffNonSet", tla_1b, cfg);
    let r1b = run_tlc_rs(
        &dir_1b,
        "DiffNonSet.tla",
        "DiffNonSet.cfg",
        &["--tlcrs-ext"],
    );
    assert_eq!(
        r1b.code, 0,
        "R6-1 diff stdout:\n{}\nstderr:\n{}",
        r1b.stdout, r1b.stderr
    );
    let _ = fs::remove_dir_all(&dir_1b);

    let dir_2 = temp_dir("r6-2-nested");
    let tla_2 = "---- MODULE NestedPredAssert ----\nEXTENDS Naturals, TLC\nVARIABLES a, m\nS == [k : {t \\in SUBSET {0} : Assert(FALSE, \"boom\")}]\nInit == a = 0 /\\ m = [k |-> {}]\nNext == /\\ (a = 1 /\\ m' /= m)\n        /\\ m' \\in S\n        /\\ a' = a\nInv == a = 0\n====\n";
    write_case(&dir_2, "NestedPredAssert", tla_2, cfg);
    let r2 = run_tlc_rs(
        &dir_2,
        "NestedPredAssert.tla",
        "NestedPredAssert.cfg",
        &["--tlcrs-ext"],
    );
    assert_eq!(
        r2.code, 0,
        "R6-2 stdout:\n{}\nstderr:\n{}",
        r2.stdout, r2.stderr
    );
    let _ = fs::remove_dir_all(&dir_2);

    let dir_3 = temp_dir("r6-3-ovf");
    let tla_3 = "---- MODULE MulOverflow ----\nEXTENDS Naturals\nVARIABLES x, y\nInit == x = 100000 /\\ y = 0\nNext == /\\ (x = 1 /\\ y' > 0)\n        /\\ y' = x * x\n        /\\ x' = x\nInv == y = 0\n====\n";
    write_case(&dir_3, "MulOverflow", tla_3, cfg);
    let r3 = run_tlc_rs(
        &dir_3,
        "MulOverflow.tla",
        "MulOverflow.cfg",
        &["--tlcrs-ext"],
    );
    assert_eq!(
        r3.code, 0,
        "R6-3 stdout:\n{}\nstderr:\n{}",
        r3.stdout, r3.stderr
    );
    let _ = fs::remove_dir_all(&dir_3);
}
