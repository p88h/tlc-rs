use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

static SEQ: AtomicU64 = AtomicU64::new(0);

fn bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_tlc-rs"))
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("repo root")
        .to_path_buf()
}

fn temp_dir(label: &str) -> PathBuf {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("tlcrs-ext-1a-{label}-{}-{n}", std::process::id()));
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

fn extract_counts(stdout: &str) -> Option<(u64, u64)> {
    for line in stdout.lines() {
        if let Some(idx) = line.find(" states generated, ") {
            let gen = line[..idx].trim().parse::<u64>().ok()?;
            let rest = &line[idx + " states generated, ".len()..];
            let dist = rest
                .split(" distinct states")
                .next()?
                .trim()
                .parse::<u64>()
                .ok()?;
            return Some((gen, dist));
        }
    }
    None
}

fn write_case(dir: &Path, name: &str, tla: &str, cfg: &str) {
    fs::write(dir.join(format!("{name}.tla")), tla).expect("write tla");
    fs::write(dir.join(format!("{name}.cfg")), cfg).expect("write cfg");
}

#[test]
fn classic_mode_preserves_tlc_error_on_reversed_conjuncts() {
    let dir = temp_dir("classic-err");
    let tla = "---- MODULE Rev ----\nEXTENDS Naturals\nVARIABLE x\nInit == x = 0\nNext == /\\ x' > x\n        /\\ x' = (x + 1) % 3\nInv == x \\in 0..2\n====\n";
    let cfg = "INIT Init\nNEXT Next\nINVARIANT Inv\nCHECK_DEADLOCK FALSE\n";
    write_case(&dir, "Rev", tla, cfg);
    let res = run_tlc_rs(&dir, "Rev.tla", "Rev.cfg", "1", &[], &[]);
    assert_eq!(
        res.code, 75,
        "stdout:\n{}\nstderr:\n{}",
        res.stdout, res.stderr
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn metamorphic_oracle_matches_canonical_order_w1_and_w2() {
    let cases = [
        (
            "BulletGuardBeforeDef",
            "---- MODULE M ----\nEXTENDS Naturals\nVARIABLE x\nInit == x = 0\nNext == /\\ x' = (x + 1) % 4\n        /\\ x' > x\nInv == x \\in 0..3\n====\n",
            "---- MODULE M ----\nEXTENDS Naturals\nVARIABLE x\nInit == x = 0\nNext == /\\ x' > x\n        /\\ x' = (x + 1) % 4\nInv == x \\in 0..3\n====\n",
            "INIT Init\nNEXT Next\nINVARIANT Inv\nCHECK_DEADLOCK FALSE\n",
            0,
        ),
        (
            "InlineLandTwoVars",
            "---- MODULE M ----\nEXTENDS Naturals\nVARIABLES x, y\nInit == x = 0 /\\ y = 0\nNext == x' = (x + 1) % 3 /\\ y' = (y + 1) % 3 /\\ x' > x /\\ y' > y\nInv == x = y\n====\n",
            "---- MODULE M ----\nEXTENDS Naturals\nVARIABLES x, y\nInit == x = 0 /\\ y = 0\nNext == x' > x /\\ y' > y /\\ x' = (x + 1) % 3 /\\ y' = (y + 1) % 3\nInv == x = y\n====\n",
            "INIT Init\nNEXT Next\nINVARIANT Inv\nCHECK_DEADLOCK FALSE\n",
            0,
        ),
        (
            "ThreeStageChain",
            "---- MODULE M ----\nEXTENDS Naturals\nVARIABLES x, y, z\nInit == x = 0 /\\ y = 0 /\\ z = 0\nNext == x' = (x + 1) % 3 /\\ y' = x' + 1 /\\ z' = y' + 1\nInv == z = y + 1 \\/ (x = 0 /\\ y = 0 /\\ z = 0)\n====\n",
            "---- MODULE M ----\nEXTENDS Naturals\nVARIABLES x, y, z\nInit == x = 0 /\\ y = 0 /\\ z = 0\nNext == z' = y' + 1 /\\ y' = x' + 1 /\\ x' = (x + 1) % 3\nInv == z = y + 1 \\/ (x = 0 /\\ y = 0 /\\ z = 0)\n====\n",
            "INIT Init\nNEXT Next\nINVARIANT Inv\nCHECK_DEADLOCK FALSE\n",
            0,
        ),
        (
            "MembershipGuardBeforeIn",
            "---- MODULE M ----\nEXTENDS Naturals\nVARIABLE x\nInit == x = 0\nNext == /\\ x' \\in {0, 1, 2}\n        /\\ x' > 0\nInv == x \\in {0, 1, 2}\n====\n",
            "---- MODULE M ----\nEXTENDS Naturals\nVARIABLE x\nInit == x = 0\nNext == /\\ x' > 0\n        /\\ x' \\in {0, 1, 2}\nInv == x \\in {0, 1, 2}\n====\n",
            "INIT Init\nNEXT Next\nINVARIANT Inv\nCHECK_DEADLOCK FALSE\n",
            0,
        ),
        (
            "UnchangedVarsBeforeUse",
            "---- MODULE M ----\nEXTENDS Naturals\nVARIABLES x, y, z\nvars == <<y, z>>\nInit == x = 0 /\\ y = 1 /\\ z = 2\nNext == /\\ UNCHANGED vars\n        /\\ x' = (x + y' + z') % 5\nInv == x \\in 0..4\n====\n",
            "---- MODULE M ----\nEXTENDS Naturals\nVARIABLES x, y, z\nvars == <<y, z>>\nInit == x = 0 /\\ y = 1 /\\ z = 2\nNext == /\\ x' = (x + y' + z') % 5\n        /\\ UNCHANGED vars\nInv == x \\in 0..4\n====\n",
            "INIT Init\nNEXT Next\nINVARIANT Inv\nCHECK_DEADLOCK FALSE\n",
            0,
        ),
        (
            "LetGuardPlanReversed",
            "---- MODULE M ----\nEXTENDS Naturals\nVARIABLE x\nInit == x = 0\nNext == LET step == (x + 1) % 3 IN /\\ x \\in 0..2 /\\ x' = step /\\ x' > x\nInv == x \\in 0..2\n====\n",
            "---- MODULE M ----\nEXTENDS Naturals\nVARIABLE x\nInit == x = 0\nNext == LET step == (x + 1) % 3 IN /\\ x \\in 0..2 /\\ x' > x /\\ x' = step\nInv == x \\in 0..2\n====\n",
            "INIT Init\nNEXT Next\nINVARIANT Inv\nCHECK_DEADLOCK FALSE\n",
            0,
        ),
        (
            "ParameterizedOpPrimedUse",
            "---- MODULE M ----\nEXTENDS Naturals\nVARIABLES x, y\nGtNext(v) == v' > v\nInit == x = 0 /\\ y = 0\nNext == /\\ y' = 1 /\\ x' = y' + 1 /\\ GtNext(x)\nInv == x \\in 0..3\n====\n",
            "---- MODULE M ----\nEXTENDS Naturals\nVARIABLES x, y\nGtNext(v) == v' > v\nInit == x = 0 /\\ y = 0\nNext == /\\ x' = y' + 1 /\\ GtNext(x) /\\ y' = 1\nInv == x \\in 0..3\n====\n",
            "INIT Init\nNEXT Next\nINVARIANT Inv\nCHECK_DEADLOCK FALSE\n",
            0,
        ),
        (
            "InvariantViolationReversed",
            "---- MODULE M ----\nEXTENDS Naturals\nVARIABLE x\nInit == x = 0\nNext == /\\ x' = x + 1\n        /\\ x' > x\nInv == x < 3\n====\n",
            "---- MODULE M ----\nEXTENDS Naturals\nVARIABLE x\nInit == x = 0\nNext == /\\ x' > x\n        /\\ x' = x + 1\nInv == x < 3\n====\n",
            "INIT Init\nNEXT Next\nINVARIANT Inv\nCHECK_DEADLOCK FALSE\n",
            12,
        ),
    ];

    for (name, canon_tla, rev_tla, cfg, expected_code) in cases {
        for workers in ["1", "2"] {
            let dir_a = temp_dir(&format!("{name}-w{workers}-a"));
            let dir_b = temp_dir(&format!("{name}-w{workers}-b"));
            write_case(&dir_a, "M", canon_tla, cfg);
            write_case(&dir_b, "M", rev_tla, cfg);
            let a = run_tlc_rs(&dir_a, "M.tla", "M.cfg", workers, &[], &[]);
            let b = run_tlc_rs(&dir_b, "M.tla", "M.cfg", workers, &["--tlcrs-ext"], &[]);
            assert_eq!(
                a.code, expected_code,
                "{name} w{workers} canon:\n{}",
                a.stdout
            );
            assert_eq!(
                b.code, expected_code,
                "{name} w{workers} ext:\n{}",
                b.stdout
            );
            assert_eq!(
                extract_counts(&a.stdout),
                extract_counts(&b.stdout),
                "{name} w{workers}: counts mismatch"
            );
            if name == "ThreeStageChain" && workers == "1" {
                let jar = repo_root().join(".refs/tla2tools.jar");
                if jar.is_file() {
                    let j = Command::new("java")
                        .current_dir(&dir_a)
                        .args([
                            "-XX:+UseParallelGC",
                            "-cp",
                            jar.to_str().expect("jar utf8"),
                            "tlc2.TLC",
                            "-workers",
                            "1",
                            "-fp",
                            "0",
                            "-seed",
                            "1",
                            "-config",
                            "M.cfg",
                            "M.tla",
                        ])
                        .output()
                        .expect("run java tlc");
                    let j_out = String::from_utf8_lossy(&j.stdout);
                    assert_eq!(j.status.code(), Some(0), "java stdout:\n{j_out}");
                    assert_eq!(extract_counts(&j_out), extract_counts(&b.stdout));
                }
            }
            let _ = fs::remove_dir_all(&dir_a);
            let _ = fs::remove_dir_all(&dir_b);
        }
    }
}

#[test]
fn canonical_non_enum_in_and_unchanged_expr_stay_sound() {
    let dir1 = temp_dir("f1-nat");
    let tla1 = "---- MODULE NatGuard ----\nEXTENDS Naturals\nVARIABLE x\nInit == x = 0\nNext == /\\ (IF x = 0 THEN x' = 1 ELSE x' = 0)\n        /\\ x' \\in Nat\nInv == x \\in {0, 1}\n====\n";
    let cfg = "INIT Init\nNEXT Next\nINVARIANT Inv\nCHECK_DEADLOCK FALSE\n";
    write_case(&dir1, "NatGuard", tla1, cfg);
    let r1 = run_tlc_rs(
        &dir1,
        "NatGuard.tla",
        "NatGuard.cfg",
        "1",
        &["--tlcrs-ext"],
        &[],
    );
    assert_eq!(r1.code, 0, "NatGuard stdout:\n{}", r1.stdout);
    let _ = fs::remove_dir_all(&dir1);

    let dir2 = temp_dir("f1-unch");
    let tla2 = "---- MODULE UnchExpr ----\nEXTENDS Naturals, Sequences\nVARIABLES x, f\nInit == x = 0 /\\ f = <<10, 20>>\nNext == /\\ (IF x = 0 THEN f' = <<10, 99>> ELSE f' = <<10, 20>>)\n        /\\ UNCHANGED <<x, f[1]>>\nInv == f[1] = 10\n====\n";
    write_case(&dir2, "UnchExpr", tla2, cfg);
    let r2 = run_tlc_rs(
        &dir2,
        "UnchExpr.tla",
        "UnchExpr.cfg",
        "1",
        &["--tlcrs-ext"],
        &[],
    );
    assert_eq!(r2.code, 0, "UnchExpr stdout:\n{}", r2.stdout);
    let _ = fs::remove_dir_all(&dir2);
}

#[test]
fn parallel_worker_prebound_var_and_enabled_work() {
    let dir = temp_dir("f2-w2");
    let tla = "---- MODULE W2 ----\nEXTENDS Naturals\nVARIABLES x, y\nInner == /\\ x' > 0 /\\ y' = 10 \\div x\nInit == x = 0 /\\ y = 0\nNext == /\\ x' = x /\\ Inner\nInv == y = 0\n====\n";
    let cfg = "INIT Init\nNEXT Next\nINVARIANT Inv\nCHECK_DEADLOCK FALSE\n";
    write_case(&dir, "W2", tla, cfg);
    let r = run_tlc_rs(&dir, "W2.tla", "W2.cfg", "2", &["--tlcrs-ext"], &[]);
    assert_eq!(r.code, 0, "W2 stdout:\n{}", r.stdout);
    let _ = fs::remove_dir_all(&dir);

    let dir_e = temp_dir("f6-en");
    let tla_e = "---- MODULE En ----\nEXTENDS Naturals\nVARIABLE x\nInit == x = 0\nStep == /\\ x' > x /\\ x' = 1\nNext == Step /\\ ENABLED Step\nInv == x \\in {0, 1}\n====\n";
    write_case(&dir_e, "En", tla_e, cfg);
    let re = run_tlc_rs(&dir_e, "En.tla", "En.cfg", "1", &["--tlcrs-ext"], &[]);
    assert_eq!(re.code, 0, "En stdout:\n{}", re.stdout);
    let _ = fs::remove_dir_all(&dir_e);
}

#[test]
fn instance_and_ranges_and_side_effects_stay_sound() {
    let dir_i = temp_dir("f3-inst");
    fs::write(
        dir_i.join("Inner.tla"),
        "---- MODULE Inner ----\nEXTENDS Naturals\nVARIABLE u\nStep == /\\ u' > u /\\ u' = u + 1\n====\n",
    )
    .expect("write inner");
    let tla_i = "---- MODULE Outer ----\nEXTENDS Naturals\nVARIABLE x\nI == INSTANCE Inner WITH u <- x\nInit == x = 0\nNext == I!Step /\\ x < 2\nInv == x \\in 0..2\n====\n";
    let cfg_i = "INIT Init\nNEXT Next\nINVARIANT Inv\nCHECK_DEADLOCK FALSE\n";
    write_case(&dir_i, "Outer", tla_i, cfg_i);
    let ri = run_tlc_rs(&dir_i, "Outer.tla", "Outer.cfg", "1", &["--tlcrs-ext"], &[]);
    assert_eq!(ri.code, 0, "Outer stdout:\n{}", ri.stdout);
    let _ = fs::remove_dir_all(&dir_i);

    let dir_r = temp_dir("f5-range");
    let tla_r = "---- MODULE Rng ----\nEXTENDS Naturals\nVARIABLES x, y\nInit == x = 0 /\\ y = 0\nNext == /\\ (\\E k \\in 1..x' : y' = k) /\\ x' = 2\nInv == x \\in {0, 2}\n====\n";
    write_case(&dir_r, "Rng", tla_r, cfg_i);
    let rr = run_tlc_rs(&dir_r, "Rng.tla", "Rng.cfg", "1", &["--tlcrs-ext"], &[]);
    assert_eq!(rr.code, 0, "Rng stdout:\n{}", rr.stdout);
    let _ = fs::remove_dir_all(&dir_r);

    for (tag, body) in [
        (
            "Helper",
            "H(v) == v\nInit == x = 0\nNext == /\\ H(PrintT(\"s\")) /\\ x' > x /\\ x' = 1\n",
        ),
        (
            "Label",
            "Init == x = 0\nNext == /\\ Lbl :: PrintT(\"s\") /\\ x' > x /\\ x' = 1\n",
        ),
        (
            "SelectSeq",
            "Init == x = 0\nNext == /\\ SelectSeq(<<1>>, PrintT) = <<1>> /\\ x' > x /\\ x' = 1\n",
        ),
    ] {
        let dir_s = temp_dir(&format!("f4-{tag}"));
        let tla_s = format!(
            "---- MODULE Se ----\nEXTENDS Naturals, Sequences, TLC\nVARIABLE x\n{body}Inv == x \\in 0..1\n====\n"
        );
        write_case(&dir_s, "Se", &tla_s, cfg_i);
        let rs = run_tlc_rs(&dir_s, "Se.tla", "Se.cfg", "1", &["--tlcrs-ext"], &[]);
        assert_eq!(
            rs.code, 75,
            "{tag} should NOT reorder past side effect:\n{}",
            rs.stdout
        );
        let _ = fs::remove_dir_all(&dir_s);
    }
}

#[test]
fn cyclic_defs_and_env_override_behave_cleanly() {
    let dir_c = temp_dir("cycle");
    let tla_c = "---- MODULE Cyc ----\nEXTENDS Naturals\nVARIABLES x, y\nInit == x = 0 /\\ y = 0\nNext == /\\ x' = y'\n        /\\ y' = x'\nInv == x = y\n====\n";
    let cfg = "INIT Init\nNEXT Next\nINVARIANT Inv\nCHECK_DEADLOCK FALSE\n";
    write_case(&dir_c, "Cyc", tla_c, cfg);
    let rc = run_tlc_rs(&dir_c, "Cyc.tla", "Cyc.cfg", "1", &["--tlcrs-ext"], &[]);
    assert_eq!(rc.code, 75, "stdout:\n{}", rc.stdout);
    let _ = fs::remove_dir_all(&dir_c);

    let dir_e = temp_dir("env");
    let tla_e = "---- MODULE Env ----\nEXTENDS Naturals\nVARIABLE x\nInit == x = 0\nNext == /\\ x' > x\n        /\\ x' = (x + 1) % 3\nInv == x \\in 0..2\n====\n";
    write_case(&dir_e, "Env", tla_e, cfg);
    let on = run_tlc_rs(
        &dir_e,
        "Env.tla",
        "Env.cfg",
        "1",
        &[],
        &[("TLCRS_EXT", "1")],
    );
    assert_eq!(on.code, 0, "stdout:\n{}", on.stdout);
    let off = run_tlc_rs(
        &dir_e,
        "Env.tla",
        "Env.cfg",
        "1",
        &["--tlcrs-ext=off"],
        &[("TLCRS_EXT", "1")],
    );
    assert_eq!(off.code, 75, "stdout:\n{}", off.stdout);
    let _ = fs::remove_dir_all(&dir_e);
}

#[test]
fn round2_audit_regressions_n1_through_n5() {
    let cfg = "INIT Init\nNEXT Next\nINVARIANT Inv\nCHECK_DEADLOCK FALSE\n";

    let dir_n1 = temp_dir("n1-inst");
    fs::write(
        dir_n1.join("Inner.tla"),
        "---- MODULE Inner ----\nEXTENDS Naturals\nVARIABLES u, v\nStep == /\\ v' > 1 /\\ v' = u' + 1 /\\ u' = 1\n====\n",
    )
    .expect("write inner");
    let tla_n1 = "---- MODULE Outer ----\nEXTENDS Naturals\nVARIABLES x, y\nI == INSTANCE Inner WITH u <- x, v <- y\nInit == x = 0 /\\ y = 0\nNext == I!Step\nInv == y \\in {0, 2}\n====\n";
    write_case(&dir_n1, "Outer", tla_n1, cfg);
    let r_n1 = run_tlc_rs(
        &dir_n1,
        "Outer.tla",
        "Outer.cfg",
        "1",
        &["--tlcrs-ext"],
        &[],
    );
    assert_eq!(r_n1.code, 0, "N1 stdout:\n{}", r_n1.stdout);
    let _ = fs::remove_dir_all(&dir_n1);

    let dir_n2a = temp_dir("n2-let");
    let tla_n2a = "---- MODULE N2Let ----\nEXTENDS Naturals\nVARIABLES x, y, z\nInit == x = 0 /\\ y = 1 /\\ z = 0\nNext == /\\ LET k == 1 IN (y' = k /\\ z' = 2)\n        /\\ x' = 10 \\div y'\n        /\\ y' \\in {0, 1}\nInv == y = 1\n====\n";
    write_case(&dir_n2a, "N2Let", tla_n2a, cfg);
    let r_n2a = run_tlc_rs(
        &dir_n2a,
        "N2Let.tla",
        "N2Let.cfg",
        "1",
        &["--tlcrs-ext"],
        &[],
    );
    assert_eq!(r_n2a.code, 0, "N2Let stdout:\n{}", r_n2a.stdout);
    let _ = fs::remove_dir_all(&dir_n2a);

    let dir_n2b = temp_dir("n2-disj");
    let tla_n2b = "---- MODULE N2Disj ----\nEXTENDS Naturals\nVARIABLES a, y, z\nInit == a = 1 /\\ y = 1 /\\ z = 0\nNext == /\\ ((a = 1 /\\ y' = 1 /\\ z' = 0) \\/ (a = 2 /\\ y' = 1 /\\ z' = 2))\n        /\\ a' = a\n        /\\ y' \\in {0, 1}\nInv == y = 1\n====\n";
    write_case(&dir_n2b, "N2Disj", tla_n2b, cfg);
    let r_n2b = run_tlc_rs(
        &dir_n2b,
        "N2Disj.tla",
        "N2Disj.cfg",
        "1",
        &["--tlcrs-ext"],
        &[],
    );
    assert_eq!(r_n2b.code, 0, "N2Disj stdout:\n{}", r_n2b.stdout);
    let _ = fs::remove_dir_all(&dir_n2b);

    let dir_n3 = temp_dir("n3-diff");
    let tla_n3 = "---- MODULE N3Diff ----\nEXTENDS Naturals\nVARIABLE x\nInit == x = 1\nNext == /\\ (x' = 1 \\/ x' = 2)\n        /\\ x' \\in (Nat \\ {0})\nInv == x \\in {1, 2}\n====\n";
    write_case(&dir_n3, "N3Diff", tla_n3, cfg);
    let r_n3 = run_tlc_rs(
        &dir_n3,
        "N3Diff.tla",
        "N3Diff.cfg",
        "1",
        &["--tlcrs-ext"],
        &[],
    );
    assert_eq!(r_n3.code, 0, "N3Diff stdout:\n{}", r_n3.stdout);
    let _ = fs::remove_dir_all(&dir_n3);

    let dir_n4 = temp_dir("n4-unch");
    let tla_n4 = "---- MODULE N4Unch ----\nEXTENDS Naturals\nVARIABLES x, y\nInit == x = 0 /\\ y = 0\nNext == /\\ (IF y' = 1 THEN x' = 1 ELSE x' = 2)\n        /\\ ~(UNCHANGED x)\n        /\\ y' = 1\nInv == x \\in {0, 1}\n====\n";
    write_case(&dir_n4, "N4Unch", tla_n4, cfg);
    let r_n4 = run_tlc_rs(
        &dir_n4,
        "N4Unch.tla",
        "N4Unch.cfg",
        "1",
        &["--tlcrs-ext"],
        &[],
    );
    assert_eq!(r_n4.code, 0, "N4Unch stdout:\n{}", r_n4.stdout);
    let _ = fs::remove_dir_all(&dir_n4);

    let dir_n5a = temp_dir("n5-enlet");
    let tla_n5a = "---- MODULE N5EnLet ----\nEXTENDS Naturals\nVARIABLE x\nInit == x = 0\nStep == LET step == (x + 1) % 3 IN /\\ x \\in 0..2 /\\ x' > x /\\ x' = step\nNext == Step /\\ ENABLED Step\nInv == x \\in 0..2\n====\n";
    write_case(&dir_n5a, "N5EnLet", tla_n5a, cfg);
    let r_n5a = run_tlc_rs(
        &dir_n5a,
        "N5EnLet.tla",
        "N5EnLet.cfg",
        "1",
        &["--tlcrs-ext"],
        &[],
    );
    assert_eq!(r_n5a.code, 0, "N5EnLet stdout:\n{}", r_n5a.stdout);
    let _ = fs::remove_dir_all(&dir_n5a);

    let dir_n5b = temp_dir("n5-strict");
    let tla_n5b = "---- MODULE N5Strict ----\nEXTENDS Naturals\nVARIABLES x, y\nInit == x = 0 /\\ y = 0\nNext == LET bad == 10 \\div x IN\n        /\\ (y' > 1 /\\ bad = 1)\n        /\\ y' = 1\n        /\\ x' = x\nInv == y = 0\n====\n";
    write_case(&dir_n5b, "N5Strict", tla_n5b, cfg);
    let r_n5b = run_tlc_rs(
        &dir_n5b,
        "N5Strict.tla",
        "N5Strict.cfg",
        "1",
        &["--tlcrs-ext"],
        &[],
    );
    assert_eq!(r_n5b.code, 0, "N5Strict stdout:\n{}", r_n5b.stdout);
    let _ = fs::remove_dir_all(&dir_n5b);
}
