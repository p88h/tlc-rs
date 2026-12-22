use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

struct CaseDir {
    dir: PathBuf,
}

impl CaseDir {
    fn new(label: &str, tla: &str, cfg: &str) -> CaseDir {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("flat-auto-precheck-{label}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create test folder");
        fs::write(dir.join("Spec.tla"), tla).expect("write tla");
        fs::write(dir.join("Spec.cfg"), cfg).expect("write cfg");
        CaseDir { dir }
    }

    fn run(&self, engine: &str) -> (Option<i32>, String, String) {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_tlc-rs"));
        cmd.current_dir(&self.dir).args([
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
            if name.starts_with("TLCRS_") {
                cmd.env_remove(name);
            }
        }
        cmd.env("TLCRS_ENGINE", engine);
        let out = cmd.output().expect("run tlc-rs");
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stdout).into_owned(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    }
}

impl Drop for CaseDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

const NONCONST_DOMAIN_UNLAYOUTABLE: &str = r#"---- MODULE Spec ----
EXTENDS Integers
VARIABLE x, f
Init == /\ (x = 0 \/ x = "str")
        /\ f = [i \in 1..2 |-> i]
Next == /\ x' = x
        /\ f' = f
        /\ DOMAIN f # {}
Inv == TRUE
====
"#;

const CONST_SOF_TYPE_OK: &str = r#"---- MODULE Spec ----
EXTENDS Integers
VARIABLE f
TypeOK == f \in [1..2 -> {0, 1}]
Init == f = [i \in 1..2 |-> 0]
Next == f' = [f EXCEPT ![1] = 1 - @]
Inv == TypeOK
====
"#;

const DYNAMIC_EXCEPT: &str = r#"---- MODULE Spec ----
EXTENDS Integers
VARIABLE x, f
TypeOK == x \in 1..2 /\ f \in [1..2 -> {0, 1}]
Init == x = 1 /\ f = [i \in 1..2 |-> 0]
Next == x' = 3 - x /\ f' = [f EXCEPT ![x] = 1]
Inv == TypeOK
====
"#;

const CONST_IF_EXPR: &str = r#"---- MODULE Spec ----
EXTENDS Integers, FiniteSets
CONSTANT UseUnion
VARIABLE x
Init == x = 0
Next == x' = IF UseUnion THEN Cardinality(UNION {{1}}) ELSE x
Inv == x = 0
====
"#;

const LABEL_NONCONST_DOMAIN: &str = r#"---- MODULE Spec ----
EXTENDS Integers
VARIABLE x, f
Init == /\ (x = 0 \/ x = "str")
        /\ f = [i \in 1..2 |-> i]
Next == /\ x' = x
        /\ f' = f
        /\ L :: (DOMAIN f # {})
Inv == TRUE
====
"#;

#[test]
fn static_precheck_refuses_nonconst_domain_before_layout_learning() {
    let cfg = "INIT Init\nNEXT Next\nINVARIANT Inv\nCHECK_DEADLOCK FALSE\n";
    let case = CaseDir::new("nonconst-domain", NONCONST_DOMAIN_UNLAYOUTABLE, cfg);
    let (code, stdout, stderr) = case.run("auto");
    assert_eq!(code, Some(0), "{stdout}\n{stderr}");
    assert!(
        stderr.contains("refused:") && stderr.contains("code 31"),
        "{stderr}"
    );
    assert!(
        !stderr.contains("learned layout:"),
        "layout sampler ran before static precheck:\n{stderr}"
    );
}

#[test]
fn static_precheck_refuses_labeled_nonconst_domain_before_layout_learning() {
    let cfg = "INIT Init\nNEXT Next\nINVARIANT Inv\nCHECK_DEADLOCK FALSE\n";
    let case = CaseDir::new("label-domain", LABEL_NONCONST_DOMAIN, cfg);
    let (code, stdout, stderr) = case.run("auto");
    assert_eq!(code, Some(0), "{stdout}\n{stderr}");
    assert!(
        stderr.contains("refused:") && stderr.contains("code 31"),
        "{stderr}"
    );
    assert!(
        !stderr.contains("learned layout:"),
        "labeled non-const domain bypassed static precheck:\n{stderr}"
    );
}

#[test]
fn static_precheck_allows_constant_sof_in_type_invariant() {
    let cfg = "INIT Init\nNEXT Next\nINVARIANT Inv\nCHECK_DEADLOCK FALSE\n";
    let case = CaseDir::new("const-sof", CONST_SOF_TYPE_OK, cfg);
    let (code, stdout, stderr) = case.run("flat");
    assert_eq!(code, Some(0), "{stdout}\n{stderr}");
    assert!(
        stderr.contains("interpreted-states=0") && stderr.contains("trapped=0"),
        "{stderr}"
    );
}

#[test]
fn static_precheck_allows_dynamic_except_selector() {
    let cfg = "INIT Init\nNEXT Next\nINVARIANT Inv\nCHECK_DEADLOCK FALSE\n";
    let case = CaseDir::new("dynamic-except", DYNAMIC_EXCEPT, cfg);
    let (code, stdout, stderr) = case.run("flat");
    assert_eq!(code, Some(0), "{stdout}\n{stderr}");
    assert!(
        stderr.contains("interpreted-states=0") && stderr.contains("trapped=0"),
        "{stderr}"
    );
}

#[test]
fn static_precheck_allows_constant_level_if_with_union() {
    let cfg =
        "CONSTANT UseUnion = FALSE\nINIT Init\nNEXT Next\nINVARIANT Inv\nCHECK_DEADLOCK FALSE\n";
    let case = CaseDir::new("const-if", CONST_IF_EXPR, cfg);
    let (code, stdout, stderr) = case.run("flat");
    assert_eq!(code, Some(0), "{stdout}\n{stderr}");
    assert!(
        stderr.contains("interpreted-states=0") && stderr.contains("trapped=0"),
        "{stderr}"
    );
}
