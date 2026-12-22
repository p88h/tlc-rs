use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

struct Folder {
    dir: PathBuf,
}

impl Folder {
    fn new(label: &str, module: &str, cfg: &str) -> Folder {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("nested-fcn-domain-{label}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create test folder");
        fs::write(dir.join("Nested.tla"), module).expect("write Nested.tla");
        fs::write(dir.join("Nested.cfg"), cfg).expect("write Nested.cfg");
        Folder { dir }
    }

    fn run(&self, workers: &str) -> (Option<i32>, String, String) {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_tlc-rs"));
        cmd.current_dir(&self.dir).args([
            "-workers",
            workers,
            "-deadlock",
            "-noGenerateSpecTE",
            "-config",
            "Nested.cfg",
            "Nested.tla",
        ]);
        for (name, _) in std::env::vars() {
            if name.starts_with("TLCRS_") {
                cmd.env_remove(name);
            }
        }
        let out = cmd.output().expect("run tlc-rs");
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stdout).into_owned(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

const NESTED_TWO_LEVEL: &str = r#"---- MODULE Nested ----
EXTENDS Integers
VARIABLE x
Init == x = {[f \in {[i \in {1} |-> i]} |-> 1]}
Next == UNCHANGED x
Inv == TRUE
====
"#;

const NESTED_THREE_LEVEL: &str = r#"---- MODULE Nested ----
EXTENDS Integers
VARIABLE x
Inner == {[i \in {1, 2} |-> i + 1]}
Mid == {[f \in Inner |-> f[1]]}
Init == x = {[g \in Mid |-> g[CHOOSE f \in Inner : TRUE]]}
Next == x' = x
Inv == x # {}
====
"#;

#[test]
fn nested_function_domains_do_not_panic_on_unshared_copy() {
    let cfg = "INIT Init\nNEXT Next\nINVARIANT Inv\n";
    for (label, spec) in [
        ("two-level", NESTED_TWO_LEVEL),
        ("three-level", NESTED_THREE_LEVEL),
    ] {
        let folder = Folder::new(label, spec, cfg);
        for workers in ["1", "4"] {
            let (code, stdout, stderr) = folder.run(workers);
            assert_eq!(code, Some(0), "{label} w={workers}\n{stdout}\n{stderr}");
            assert!(
                stdout.contains("Model checking completed. No error has been found."),
                "{label} w={workers}\n{stdout}\n{stderr}"
            );
            assert!(
                !stderr.contains("RefCell already borrowed"),
                "{label} w={workers}\n{stderr}"
            );
        }
    }
}
