use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

struct Folder {
    dir: PathBuf,
}

impl Folder {
    fn new(label: &str, module: &str) -> Folder {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("let-prime-{label}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create the test folder");
        fs::write(dir.join("Spec.tla"), module).expect("write Spec.tla");
        fs::write(
            dir.join("Spec.cfg"),
            "INIT Init\nNEXT Next\nINVARIANT Inv\n",
        )
        .expect("write Spec.cfg");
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

fn header(next: &str, inv: &str, init_y: u32) -> String {
    format!(
        "---- MODULE Spec ----\nEXTENDS Naturals\nVARIABLES x, y\nInit == x = 0 /\\ y = {init_y}\n{next}\n{inv}\n====\n"
    )
}

const READ_UNDER_PRIME: &str = "Next == /\\ x' = (x + 1) % 3\n        /\\ LET u == x IN y' = u'";

const STRICT_LET_UNDER_PRIME: &str = "Next == /\\ x < 10\n        /\\ LET u == x = 2 IN /\\ u \\in BOOLEAN\n                             /\\ x' = (x + 1) % 3\n                             /\\ y' = IF u' THEN 1 ELSE 0";

const STRICT_LET_UNDER_PRIME_ZERO: &str = "Next == /\\ x < 10\n        /\\ LET u == x = 0 IN /\\ u \\in BOOLEAN\n                             /\\ x' = (x + 1) % 3\n                             /\\ y' = IF u' THEN 1 ELSE 0";

fn assert_exit(label: &str, module: &str, expected: i32) {
    let folder = Folder::new(label, module);
    for action_ir in [true, false] {
        let (code, text) = folder.run(action_ir);
        assert_eq!(code, Some(expected), "action IR {action_ir}\n{text}");
        if expected == 12 {
            assert!(text.contains("Invariant Inv is violated."), "{text}");
        } else {
            assert!(text.contains("No error has been found."), "{text}");
        }
    }
}

#[test]
fn a_let_definition_read_under_a_prime_takes_the_next_state() {
    assert_exit(
        "b1",
        &header(READ_UNDER_PRIME, "Inv == ~(x = 2 /\\ y = 2)", 0),
        12,
    );
    assert_exit("b1-pass", &header(READ_UNDER_PRIME, "Inv == y = x", 0), 0);
}

#[test]
fn a_strict_let_definition_read_under_a_prime_stays_lazy() {
    assert_exit(
        "b2",
        &header(STRICT_LET_UNDER_PRIME, "Inv == ~(x = 2 /\\ y = 1)", 0),
        12,
    );
    assert_exit(
        "b2-pass",
        &header(
            STRICT_LET_UNDER_PRIME_ZERO,
            "Inv == y = IF x = 0 THEN 1 ELSE 0",
            1,
        ),
        0,
    );
}
