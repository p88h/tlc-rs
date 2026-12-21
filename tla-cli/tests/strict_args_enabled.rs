use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

struct Folder {
    dir: PathBuf,
}

impl Folder {
    fn new(label: &str, module: &str, cfg: &str) -> Folder {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("strict-enabled-{label}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create the test folder");
        fs::write(dir.join("Spec.tla"), module).expect("write Spec.tla");
        fs::write(dir.join("Spec.cfg"), cfg).expect("write Spec.cfg");
        Folder { dir }
    }

    fn run(&self, extra: &[&str]) -> (Option<i32>, String) {
        let mut command = Command::new(env!("CARGO_BIN_EXE_tlc-rs"));
        command
            .current_dir(&self.dir)
            .args(["-workers", "1", "-noGenerateSpecTE"])
            .args(extra)
            .args(["-config", "Spec.cfg", "Spec.tla"]);
        for (name, _) in std::env::vars() {
            if name.starts_with("TLCRS_") {
                command.env_remove(name);
            }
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

const REREAD: &str = r#"---- MODULE Spec ----
EXTENDS Integers, TLC
VARIABLE x
Bump == TLCSet(1, TLCGet(1) + 1)
Pair(b) == <<b, b>>
Init == x = 0 /\ TLCSet(1, 0)
Next == x = 0 /\ ENABLED (x' = 1 /\ Pair(IF Bump THEN x' ELSE 0) = <<1, 1>>) /\ x' = 1
Inv == x = 0 \/ PrintT(<<"count", TLCGet(1)>>)
====
"#;

#[test]
fn under_enabled_a_strict_argument_is_evaluated_at_each_read() {
    let folder = Folder::new(
        "reread",
        REREAD,
        "INIT Init\nNEXT Next\nINVARIANT Inv\nCHECK_DEADLOCK FALSE\n",
    );
    for extra in [&[][..], &["-coverage", "1"][..]] {
        let (code, text) = folder.run(extra);
        assert_eq!(code, Some(0), "{text}");
        assert!(text.contains(r#"<<"count", 2>>"#), "{extra:?}\n{text}");
    }
}

const APPLY: &str = r#"---- MODULE Spec ----
EXTENDS Integers, TLC
VARIABLE x
Op(a) == x[a]
Init == x = 0
Next == UNCHANGED x
Inv == Op(Assert(FALSE, "wrong-error")) = 1
====
"#;

#[test]
fn a_function_application_checks_the_function_before_its_argument() {
    let folder = Folder::new("apply", APPLY, "INIT Init\nNEXT Next\nINVARIANT Inv\n");
    let (code, text) = folder.run(&[]);
    assert_eq!(code, Some(75), "{text}");
    assert!(
        text.contains("A non-function (an integer) was applied as a function."),
        "{text}"
    );
    assert!(!text.contains("wrong-error"), "{text}");
}
