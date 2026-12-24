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
        std::env::temp_dir().join(format!("tlcrs-ext-r11-{label}-{}-{n}", std::process::id()));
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
fn round11_r11_1_empty_domain_does_not_mask_errors() {
    let cases = [
        (
            "empty-set",
            "R11EmptySet",
            "---- MODULE R11EmptySet ----\nEXTENDS Naturals\nVARIABLES a, v\nInit == a = 0 /\\ v = 0\nNext == /\\ (IF a = 1 THEN v' > 0 ELSE a' = 10 \\div a)\n        /\\ v' \\in {}\nInv == a = 0\n====\n",
            "INIT Init\nNEXT Next\nINVARIANT Inv\nCHECK_DEADLOCK FALSE\n",
        ),
        (
            "empty-interval",
            "R11EmptyInt",
            "---- MODULE R11EmptyInt ----\nEXTENDS Naturals\nVARIABLES a, v\nInit == a = 0 /\\ v = 0\nNext == /\\ (IF a = 1 THEN v' > 0 ELSE a' = 10 \\div a)\n        /\\ v' \\in 1..0\nInv == a = 0\n====\n",
            "INIT Init\nNEXT Next\nINVARIANT Inv\nCHECK_DEADLOCK FALSE\n",
        ),
        (
            "empty-const",
            "R11EmptyConst",
            "---- MODULE R11EmptyConst ----\nEXTENDS Naturals\nCONSTANT Empty\nVARIABLES a, v\nInit == a = 0 /\\ v = 0\nNext == /\\ (IF a = 1 THEN v' > 0 ELSE a' = 10 \\div a)\n        /\\ v' \\in Empty\nInv == a = 0\n====\n",
            "CONSTANT Empty = {}\nINIT Init\nNEXT Next\nINVARIANT Inv\nCHECK_DEADLOCK FALSE\n",
        ),
        (
            "enabled-empty-set",
            "R11EnabledEmpty",
            "---- MODULE R11EnabledEmpty ----\nEXTENDS Naturals\nVARIABLES a, v\nAct == /\\ (IF a = 1 THEN v' > 0 ELSE a' = 10 \\div a)\n       /\\ v' \\in {}\nInit == a = 0 /\\ v = 0\nNext == /\\ ~ENABLED Act /\\ UNCHANGED <<a, v>>\nInv == a = 0\n====\n",
            "INIT Init\nNEXT Next\nINVARIANT Inv\nCHECK_DEADLOCK FALSE\n",
        ),
    ];

    for (label, name, tla, cfg) in cases {
        let dir = temp_dir(label);
        write_case(&dir, name, tla, cfg);
        let c = run_tlc_rs(&dir, &format!("{name}.tla"), &format!("{name}.cfg"), &[]);
        let e = run_tlc_rs(
            &dir,
            &format!("{name}.tla"),
            &format!("{name}.cfg"),
            &["--tlcrs-ext"],
        );
        assert_ne!(
            c.code, 0,
            "{label} classic should fail:\n{}\nstderr:\n{}",
            c.stdout, c.stderr
        );
        assert_eq!(
            e.code, c.code,
            "{label} ext stdout:\n{}\nclassic stdout:\n{}",
            e.stdout, c.stdout
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
