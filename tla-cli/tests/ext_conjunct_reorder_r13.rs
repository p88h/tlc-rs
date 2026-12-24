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
        std::env::temp_dir().join(format!("tlcrs-ext-r13-{label}-{}-{n}", std::process::id()));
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
fn round13_r13_1_composite_exists_choose_interval_max() {
    let cfg = "INIT Init\nNEXT Next\nINVARIANT Inv\nCHECK_DEADLOCK FALSE\n";

    let cases = [
        (
            "tuple-false-proof",
            "R13TupleFalseProof",
            "---- MODULE R13TupleFalseProof ----\nEXTENDS Naturals\nVARIABLE v\nAct == /\\ v'[1] + 0 = 0\n       /\\ v' \\in (2147483647..2147483647) \\X {1}\nInit == v = <<1, 1>>\nNext == IF ENABLED Act THEN v' = <<1, 1>> ELSE v' = <<0, 1>>\nInv == v = <<1, 1>>\n====\n",
            12,
        ),
        (
            "tuple-hang-bullets",
            "R13TupleHangBullets",
            "---- MODULE R13TupleHangBullets ----\nEXTENDS Naturals\nVARIABLE v\nInit == v = <<1, 1>>\nNext == /\\ v'[1] = 0\n        /\\ v'[2] = 0\n        /\\ v' \\in (2147483647..2147483647) \\X {1}\nInv == v = <<1, 1>>\n====\n",
            0,
        ),
        (
            "tuple-hang-land",
            "R13TupleHang",
            "---- MODULE R13TupleHang ----\nEXTENDS Naturals\nVARIABLE v\nInit == v = <<1, 1>>\nNext == /\\ v'[1] = 0 /\\ v'[2] = 0\n        /\\ v' \\in (2147483647..2147483647) \\X {1}\nInv == v = <<1, 1>>\n====\n",
            75,
        ),
        (
            "exists-and-choose",
            "R13ExistsAndChooseUnsound",
            "---- MODULE R13ExistsAndChooseUnsound ----\nEXTENDS Naturals\nVARIABLE v\nActExists == /\\ v' + 0 = 0\n             /\\ \\E <<x, y>> \\in (2147483647..2147483647) \\X {1} : v' = x\nActChoose == /\\ v' + 0 = 0\n             /\\ v' = (CHOOSE x \\in 2147483647..2147483647 : x = 0)\nInit == v = 1\nNext == IF (ENABLED ActExists \\/ ENABLED ActChoose) THEN v' = 0 ELSE v' = 1\nInv == v = 1\n====\n",
            75,
        ),
    ];

    for (label, name, tla, expected) in cases {
        let dir = temp_dir(label);
        write_case(&dir, name, tla, cfg);
        let e = run_tlc_rs(
            &dir,
            &format!("{name}.tla"),
            &format!("{name}.cfg"),
            &["--tlcrs-ext"],
        );
        assert_eq!(
            e.code, expected,
            "{label} ext stdout:\n{}\nstderr:\n{}",
            e.stdout, e.stderr
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
