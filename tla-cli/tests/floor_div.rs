use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

struct Folder {
    dir: PathBuf,
}

impl Folder {
    fn new(label: &str, body: &str) -> Folder {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("floor-div-{label}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create test folder");
        fs::write(
            dir.join("Spec.tla"),
            format!("---- MODULE Spec ----\nEXTENDS Integers\n{body}\n====\n"),
        )
        .expect("write Spec.tla");
        fs::write(
            dir.join("Spec.cfg"),
            "INIT Init\nNEXT Next\nINVARIANT Inv\n",
        )
        .expect("write Spec.cfg");
        Folder { dir }
    }

    fn run(&self) -> Output {
        let mut command = Command::new(env!("CARGO_BIN_EXE_tlc-rs"));
        command.current_dir(&self.dir).args([
            "-workers",
            "1",
            "-noGenerateSpecTE",
            "-config",
            "Spec.cfg",
            "Spec.tla",
        ]);
        for (name, _) in std::env::vars() {
            if name.starts_with("TLCRS_") {
                command.env_remove(name);
            }
        }
        command.output().expect("run tlc-rs")
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn sub_unit_opposite_sign_division_rounds_toward_minus_infinity() {
    let body = r#"VARIABLE x
Init == x = -1
Next == x' = IF x = -1 THEN 1 ELSE x
Inv == /\ ((-1) \div 2 = -1)
       /\ (1 \div (-2) = -1)
       /\ ((-2) \div 3 = -1)
       /\ (2 \div (-3) = -1)
       /\ (0 \div (-2) = 0)
       /\ (x \div 2 = IF x < 0 THEN -1 ELSE 0)
       /\ (x \div (-2) = IF x > 0 THEN -1 ELSE 0)"#;
    let folder = Folder::new("sub-unit", body);
    let output = folder.run();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(output.status.code(), Some(0), "{stdout}");
    assert!(stdout.contains("No error has been found."), "{stdout}");
}

#[test]
fn min_i32_divided_by_minus_one_reports_overflow() {
    let body = r#"VARIABLE x
Init == x = (-2147483647) - 1
Next == UNCHANGED x
Inv == (x \div (-1)) = 0"#;
    let folder = Folder::new("overflow", body);
    let output = folder.run();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_ne!(output.status.code(), Some(0), "{stdout}");
    assert!(
        stdout.contains("Overflow when computing -2147483648 \\div -1"),
        "{stdout}"
    );
}
