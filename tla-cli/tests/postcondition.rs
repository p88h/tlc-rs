use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

struct Folder {
    dir: PathBuf,
}

impl Folder {
    fn new(label: &str) -> Folder {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("postcondition-{label}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create the test folder");
        fs::write(dir.join("Counter.tla"), SPEC).expect("write Counter.tla");
        Folder { dir }
    }

    fn run(&self, cfg: &str, workers: usize) -> Output {
        self.run_with(
            cfg,
            &["-workers", &workers.to_string(), "-noGenerateSpecTE"],
        )
    }

    fn run_with(&self, cfg: &str, flags: &[&str]) -> Output {
        fs::write(self.dir.join("Counter.cfg"), cfg).expect("write Counter.cfg");
        let mut command = Command::new(env!("CARGO_BIN_EXE_tlc-rs"));
        command
            .current_dir(&self.dir)
            .args(flags)
            .args(["-config", "Counter.cfg", "Counter.tla"]);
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

const SPEC: &str = r#"---- MODULE Counter ----
EXTENDS Naturals, TLC
VARIABLE x
Init == x = 0
Next == x < 4 /\ x' = x + 1
Spec == Init /\ [][Next]_x
Counted == LET s == TLCGet("stats") IN
    /\ s.distinct = 5 /\ s.diameter = 5 /\ s.initial = 1 /\ s.generated = 5 /\ s.queue = 0
    /\ DOMAIN s = {"queue", "distinct", "initial", "generated", "diameter", "duration", "worker"}
Miscounted == TLCGet("stats").distinct = 4
Small == x < 2
NotBoolean == 7
====
"#;

fn stdout_of(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn a_true_postcondition_reads_the_final_counts_and_the_run_succeeds() {
    let folder = Folder::new("true");
    for workers in [1, 4] {
        let out = folder.run(
            "SPECIFICATION Spec\nCHECK_DEADLOCK FALSE\nPOSTCONDITION Counted\n",
            workers,
        );
        let text = stdout_of(&out);
        assert_eq!(out.status.code(), Some(0), "{text}");
        assert!(
            text.contains("Model checking completed. No error has been found."),
            "{text}"
        );
    }
}

#[test]
fn a_false_postcondition_ends_the_run_as_a_violated_assumption() {
    let folder = Folder::new("false");
    for workers in [1, 4] {
        let out = folder.run(
            "SPECIFICATION Spec\nCHECK_DEADLOCK FALSE\nPOSTCONDITIONS Counted Miscounted\n",
            workers,
        );
        let text = stdout_of(&out);
        assert_eq!(out.status.code(), Some(10), "{text}");
        assert!(text.contains("Postcondition Miscounted at "), "{text}");
        assert!(text.contains(" is false."), "{text}");
        assert!(!text.contains("No error has been found"), "{text}");
    }
}

#[test]
fn a_postcondition_that_is_not_a_boolean_fails_its_evaluation() {
    let folder = Folder::new("not-boolean");
    let out = folder.run(
        "SPECIFICATION Spec\nCHECK_DEADLOCK FALSE\nPOSTCONDITION NotBoolean\n",
        1,
    );
    let text = stdout_of(&out);
    assert_eq!(out.status.code(), Some(10), "{text}");
    assert!(
        text.contains("Evaluating postcondition NotBoolean at "),
        "{text}"
    );
}

#[test]
fn an_undefined_postcondition_is_refused() {
    let folder = Folder::new("undefined");
    let out = folder.run(
        "SPECIFICATION Spec\nCHECK_DEADLOCK FALSE\nPOSTCONDITION Nowhere\n",
        1,
    );
    let text = stdout_of(&out);
    assert_ne!(out.status.code(), Some(0), "{text}");
    assert!(
        text.contains("post condition") && text.contains("Nowhere"),
        "{text}"
    );
    assert!(!text.contains("No error has been found"), "{text}");
}

#[test]
fn no_generate_spec_te_cancels_an_earlier_generate_spec_te() {
    let folder = Folder::new("no-generate-specte");
    let out = folder.run_with(
        "SPECIFICATION Spec\nINVARIANT Small\n",
        &["-workers", "1", "-generateSpecTE", "-noGenerateSpecTE"],
    );
    let text = stdout_of(&out);
    assert_eq!(out.status.code(), Some(12), "{text}");
    assert!(!text.contains("Will generate a SpecTE"), "{text}");
    assert!(!text.contains("@!@!@STARTMSG"), "{text}");
}

#[test]
fn postcondition_runs_after_an_invariant_violation_keeping_exit_12() {
    let folder = Folder::new("post-after-inv");
    let out = folder.run_with(
        "SPECIFICATION Spec\nCHECK_DEADLOCK FALSE\nINVARIANT Small\nPOSTCONDITION Miscounted\n",
        &["-workers", "1", "-noGenerateSpecTE"],
    );
    let text = stdout_of(&out);
    assert_eq!(out.status.code(), Some(12), "{text}");
    assert!(text.contains("Postcondition Miscounted at "), "{text}");
    assert!(text.contains(" is false."), "{text}");
}

#[test]
fn postcondition_runs_after_a_deadlock_keeping_exit_11() {
    let folder = Folder::new("post-after-deadlock");
    let out = folder.run_with(
        "SPECIFICATION Spec\nPOSTCONDITION Miscounted\n",
        &["-workers", "1", "-noGenerateSpecTE"],
    );
    let text = stdout_of(&out);
    assert_eq!(out.status.code(), Some(11), "{text}");
    assert!(text.contains("Postcondition Miscounted at "), "{text}");
    assert!(text.contains(" is false."), "{text}");
}
