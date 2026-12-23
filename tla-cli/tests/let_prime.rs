use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

struct Folder {
    dir: PathBuf,
}

impl Folder {
    fn new(label: &str, files: &[(&str, &str)], cfg: &str) -> Folder {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("let-prime-{label}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create the test folder");
        for &(name, body) in files {
            fs::write(dir.join(name), body).expect("write module file");
        }
        fs::write(dir.join("Spec.cfg"), cfg).expect("write Spec.cfg");
        Folder { dir }
    }

    fn run(&self, action_ir: bool) -> (Option<i32>, String) {
        let mut command = Command::new(env!("CARGO_BIN_EXE_tlc-rs"));
        command.current_dir(&self.dir).args([
            "-workers",
            "1",
            "-fp",
            "0",
            "-seed",
            "1",
            "-noGenerateSpecTE",
            "-config",
            "Spec.cfg",
            "Spec.tla",
        ]);
        for (name, _) in std::env::vars() {
            if name.starts_with("TLCRS_") || name.starts_with("TLARS_") {
                command.env_remove(name);
            }
        }
        if !action_ir {
            command.env("TLARS_ACT_IR", "0");
        }
        let out = command.output().expect("run tlc-rs");
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stdout).into_owned(),
        )
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

const CFG: &str = "INIT Init\nNEXT Next\nINVARIANT Inv\n";

fn header(next: &str, inv: &str, init_y: u32) -> String {
    format!(
        "---- MODULE Spec ----\nEXTENDS Naturals\nVARIABLES x, y\nInit == x = 0 /\\ y = {init_y}\n{next}\n{inv}\n====\n"
    )
}

fn assert_exit_files(label: &str, files: &[(&str, &str)], expected: i32) {
    let folder = Folder::new(label, files, CFG);
    for action_ir in [true, false] {
        let (code, text) = folder.run(action_ir);
        assert_eq!(
            code,
            Some(expected),
            "label {label} action IR {action_ir}\n{text}"
        );
        if expected == 12 {
            assert!(text.contains("Invariant Inv is violated."), "{text}");
        } else {
            assert!(text.contains("No error has been found."), "{text}");
        }
    }
}

fn assert_exit(label: &str, module: &str, expected: i32) {
    assert_exit_files(label, &[("Spec.tla", module)], expected);
}

#[test]
fn b1_let_read_under_prime() {
    let next = "Next == /\\ x' = (x + 1) % 3\n        /\\ LET u == x IN y' = u'";
    assert_exit("b1", &header(next, "Inv == ~(x = 2 /\\ y = 2)", 0), 12);
    assert_exit("b1-pass", &header(next, "Inv == y = x", 0), 0);
}

#[test]
fn b2_strict_let_read_under_prime() {
    let next = "Next == /\\ x < 10\n        /\\ LET u == x = 2 IN /\\ u \\in BOOLEAN\n                             /\\ x' = (x + 1) % 3\n                             /\\ y' = IF u' THEN 1 ELSE 0";
    let next_zero = "Next == /\\ x < 10\n        /\\ LET u == x = 0 IN /\\ u \\in BOOLEAN\n                             /\\ x' = (x + 1) % 3\n                             /\\ y' = IF u' THEN 1 ELSE 0";
    assert_exit("b2", &header(next, "Inv == ~(x = 2 /\\ y = 1)", 0), 12);
    assert_exit(
        "b2-pass",
        &header(next_zero, "Inv == y = IF x = 0 THEN 1 ELSE 0", 1),
        0,
    );
}

#[test]
fn f1_parameterized_and_higher_order_prime() {
    let param = "---- MODULE Spec ----\nEXTENDS Naturals\nVARIABLES x, y\nF(a) == a'\nInit == x = 0 /\\ y = 0\nNext == /\\ x < 10\n        /\\ LET u == x = 2 IN\n           /\\ u \\in BOOLEAN\n           /\\ x' = (x + 1) % 3\n           /\\ y' = IF F(u) THEN 1 ELSE 0\nInv == ~(x = 2 /\\ y = 1)\n====\n";
    let hof = "---- MODULE Spec ----\nEXTENDS Naturals\nVARIABLES x, y\nPrimeIt(z) == z'\nApplyPlain(Op(_), v) == Op(v)\nInit == x = 0 /\\ y = 0\nNext == /\\ x < 10\n        /\\ LET u == x = 2 IN\n           /\\ u \\in BOOLEAN\n           /\\ x' = (x + 1) % 3\n           /\\ y' = IF ApplyPlain(PrimeIt, u) THEN 1 ELSE 0\nInv == ~(x = 2 /\\ y = 1)\n====\n";
    let hof_cap = "---- MODULE Spec ----\nEXTENDS Naturals\nVARIABLES x, y\nApplyZero(Op(_)) == (Op(0))'\nInit == x = 0 /\\ y = 0\nNext == /\\ x < 10\n        /\\ LET u == x = 2\n               G(z) == u\n           IN /\\ u \\in BOOLEAN\n              /\\ x' = (x + 1) % 3\n              /\\ y' = IF ApplyZero(G) THEN 1 ELSE 0\nInv == ~(x = 2 /\\ y = 1)\n====\n";
    assert_exit("f1-param", param, 12);
    assert_exit("f1-hof", hof, 12);
    assert_exit("f1-hof-cap", hof_cap, 12);
}

#[test]
fn f2_nested_let_prime() {
    let spec = "---- MODULE Spec ----\nEXTENDS Naturals\nVARIABLES x, y\nInit == x = 0 /\\ y = 0\nNext == /\\ x < 10\n        /\\ LET u == x = 2 IN\n           /\\ u \\in BOOLEAN\n           /\\ x' = (x + 1) % 3\n           /\\ LET v == u IN y' = IF v' THEN 1 ELSE 0\nInv == ~(x = 2 /\\ y = 1)\n====\n";
    assert_exit("f2-nested", spec, 12);
}

#[test]
fn f3_subst_in_prime() {
    let inner = "---- MODULE Inner ----\nVARIABLE v\nReadCur == v\nReadNext == v'\n====\n";
    let spec_cur = "---- MODULE Spec ----\nEXTENDS Naturals\nVARIABLES x, y\nInit == x = 0 /\\ y = 0\nNext == /\\ x < 10\n        /\\ LET u == x = 2\n               M == INSTANCE Inner WITH v <- u\n           IN /\\ u \\in BOOLEAN\n              /\\ x' = (x + 1) % 3\n              /\\ y' = IF (M!ReadCur)' THEN 1 ELSE 0\nInv == ~(x = 2 /\\ y = 1)\n====\n";
    let spec_next = "---- MODULE Spec ----\nEXTENDS Naturals\nVARIABLES x, y\nInit == x = 0 /\\ y = 0\nNext == /\\ x < 10\n        /\\ LET u == x = 2\n               M == INSTANCE Inner WITH v <- u\n           IN /\\ u \\in BOOLEAN\n              /\\ x' = (x + 1) % 3\n              /\\ y' = IF M!ReadNext THEN 1 ELSE 0\nInv == ~(x = 2 /\\ y = 1)\n====\n";
    assert_exit_files(
        "f3-cur",
        &[("Inner.tla", inner), ("Spec.tla", spec_cur)],
        12,
    );
    assert_exit_files(
        "f3-next",
        &[("Inner.tla", inner), ("Spec.tla", spec_next)],
        12,
    );
}

#[test]
fn f4_over_64_let_defs_prime() {
    let mut defs = String::from("d0 == x = 2\n");
    for i in 1..64 {
        defs.push_str(&format!("               d{i} == 0\n"));
    }
    defs.push_str("               d64 == d0\n");
    let spec = format!(
        "---- MODULE Spec ----\nEXTENDS Naturals\nVARIABLES x, y\nInit == x = 0 /\\ y = 0\nNext == /\\ x < 10\n        /\\ LET {defs}           IN /\\ d0 \\in BOOLEAN\n              /\\ x' = (x + 1) % 3\n              /\\ y' = IF d64' THEN 1 ELSE 0\nInv == ~(x = 2 /\\ y = 1)\n====\n"
    );
    assert_exit("f4-over64", &spec, 12);
}

#[test]
fn f5_let_instance_theorem_no_panic() {
    let inner = "---- MODULE Inner ----\nTHEOREM T == \\A z : z = z\nTHEOREM T0 == 1 = 1\nASSUME A0 == 1 = 1\nOp == 1\n====\n";
    let spec = "---- MODULE Spec ----\nEXTENDS Naturals\nVARIABLE x\nInit == x = 0\nNext == LET u == x  M == INSTANCE Inner IN x' = (u + M!Op) % 3\nInv == x >= 0\n====\n";
    assert_exit_files("f5-thm", &[("Inner.tla", inner), ("Spec.tla", spec)], 0);
}

#[test]
fn f5_let_nested_instance_no_panic() {
    let sub = "---- MODULE Sub ----\nVal == 1\n====\n";
    let inner = "---- MODULE Inner ----\nS == INSTANCE Sub\nOp == S!Val\n====\n";
    let spec = "---- MODULE Spec ----\nEXTENDS Naturals\nVARIABLE x\nInit == x = 0\nNext == LET M == INSTANCE Inner IN x' = (x + M!Op) % 3\nInv == x >= 0\n====\n";
    assert_exit_files(
        "f5-nested-inst",
        &[("Sub.tla", sub), ("Inner.tla", inner), ("Spec.tla", spec)],
        0,
    );
}
