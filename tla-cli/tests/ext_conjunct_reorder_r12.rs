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
        std::env::temp_dir().join(format!("tlcrs-ext-r12-{label}-{}-{n}", std::process::id()));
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
fn round12_r12_1_interval_max_does_not_hang_or_wrap() {
    let cfg = "INIT Init\nNEXT Next\nINVARIANT Inv\nCHECK_DEADLOCK FALSE\n";

    let cases = [
        (
            "hang-next",
            "R12IntervalHang",
            "---- MODULE R12IntervalHang ----\nEXTENDS Naturals\nVARIABLES a, v\nInit == a = 0 /\\ v = 0\nNext == /\\ (a = 1 /\\ v' > 0)\n        /\\ v' \\in 2147483647..2147483647\n        /\\ a' = a\nInv == a = 0\n====\n",
        ),
        (
            "hang-enabled",
            "R12IntervalHangEn",
            "---- MODULE R12IntervalHangEn ----\nEXTENDS Naturals\nVARIABLES a, v\nAct == /\\ (a = 1 /\\ v' > 0)\n       /\\ v' \\in 2147483647..2147483647\nInit == a = 0 /\\ v = 0\nNext == /\\ ~ENABLED Act /\\ UNCHANGED <<a, v>>\nInv == a = 0\n====\n",
        ),
        (
            "unsound-enabled",
            "R12IntervalUnsound",
            "---- MODULE R12IntervalUnsound ----\nEXTENDS Naturals\nVARIABLE v\nAct == /\\ v' + 0 = 0\n       /\\ v' \\in 2147483647..2147483647\nInit == v = 1\nNext == IF ENABLED Act THEN v' = 0 ELSE v' = 1\nInv == v = 1\n====\n",
        ),
    ];

    for (label, name, tla) in cases {
        let dir = temp_dir(label);
        write_case(&dir, name, tla, cfg);
        let e = run_tlc_rs(
            &dir,
            &format!("{name}.tla"),
            &format!("{name}.cfg"),
            &["--tlcrs-ext"],
        );
        assert_eq!(
            e.code, 0,
            "{label} ext stdout:\n{}\nstderr:\n{}",
            e.stdout, e.stderr
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
