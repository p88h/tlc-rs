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

fn first_error(text: &str) -> Option<&str> {
    text.lines().find(|line| line.starts_with("Error: "))
}

fn assert_eager_matches_lazy(label: &str, module: &str, cfg: &str) -> (Option<i32>, String) {
    let folder = Folder::new(label, module, cfg);
    let (code, text) = folder.run(&[]);
    let (lazy_code, lazy_text) = folder.run(&["-coverage", "1"]);
    assert_eq!(code, lazy_code, "{text}\n{lazy_text}");
    assert_eq!(
        first_error(&text),
        first_error(&lazy_text),
        "{text}\n{lazy_text}"
    );
    (code, text)
}

const ENABLED_LET_INIT: &str = r#"---- MODULE Spec ----
EXTENDS Integers
VARIABLES x, y
Op(p) == ENABLED (LET v == 10 \div y IN <<p, x, v, v>> = <<1, 0, 1, 1>> /\ x' = 0)
Init == y = 0 /\ x = IF Op(1) THEN 1 ELSE 2
Next == UNCHANGED <<x, y>>
====
"#;

#[test]
fn an_enabled_let_in_a_partial_initial_state_stays_lazy() {
    let (code, text) = assert_eager_matches_lazy(
        "enabled-let-init",
        ENABLED_LET_INIT,
        "INIT Init\nNEXT Next\n",
    );
    assert_eq!(code, Some(75), "{text}");
    assert!(
        text.contains(
            "Error: In evaluation, the identifier x is either undefined or not an operator."
        ),
        "{text}"
    );
}

const PRIMED_FORWARD: &str = r#"---- MODULE Spec ----
EXTENDS Integers, TLC
VARIABLE x
Use(a, b) == b + 1
Outer(p) == p = 10 /\ (Use(p, 1))' = 2
Init == x = 1
Next == x = 1 /\ x' = 0 /\ Outer(10 \div x) /\ PrintT(x')
====
"#;

const ENABLED_PRIMED_CALL: &str = r#"---- MODULE Spec ----
EXTENDS Integers, TLC
VARIABLE x
Use(a, b) == b + 1
Init == x = 1
Next == x = 1 /\ ENABLED ((Use(x, 1))' = 2) /\ x' = 2
====
"#;

#[test]
fn primed_calls_give_the_result_of_the_lazy_path() {
    let cfg = "INIT Init\nNEXT Next\nCHECK_DEADLOCK FALSE\n";
    assert_eager_matches_lazy("primed-forward", PRIMED_FORWARD, cfg);
    assert_eager_matches_lazy("enabled-primed-call", ENABLED_PRIMED_CALL, cfg);
}

const UNUSED_STATE_FUN_UNCHANGED: &str = r#"---- MODULE Spec ----
EXTENDS Integers
VARIABLES x, y
Use(a, b) == b + 1
Init == x = 0 /\ y = 0
Next == x = 0 /\ ENABLED (x' = 1 /\ UNCHANGED (ENABLED (Use(y, 1) = 2 /\ x' = 2)) /\ y' = 1) /\ x' = 1 /\ y' = 1
====
"#;

const UNUSED_FAILING_ARG_IN_ENABLED: &str = r#"---- MODULE Spec ----
EXTENDS Integers
VARIABLE x
Use(a, b) == b + 1
Init == x = 0
Next == x = 0 /\ ENABLED (Use(10 \div x, 1) = 2 /\ x' = 1) /\ x' = 1
====
"#;

#[test]
fn unused_arguments_in_enabled_and_partial_state_fun_succeed() {
    let cfg = "INIT Init\nNEXT Next\nCHECK_DEADLOCK FALSE\n";
    let expected_counts = "2 states generated, 2 distinct states found, 0 states left on queue.";
    for (label, spec) in [
        ("unused-state-fun-unchanged", UNUSED_STATE_FUN_UNCHANGED),
        ("unused-failing-arg-enabled", UNUSED_FAILING_ARG_IN_ENABLED),
    ] {
        let folder = Folder::new(label, spec, cfg);
        let (code, text) = folder.run(&[]);
        let (lazy_code, lazy_text) = folder.run(&["-coverage", "1"]);
        assert_eq!(code, Some(0), "{label}\n{text}");
        assert_eq!(lazy_code, Some(0), "{label} -coverage 1\n{lazy_text}");
        assert_eq!(
            first_error(&text),
            first_error(&lazy_text),
            "{label}\n{text}\n{lazy_text}"
        );
        for (mode, out) in [("default", &text), ("-coverage 1", &lazy_text)] {
            assert!(
                out.contains("Model checking completed. No error has been found."),
                "{label} {mode}\n{out}"
            );
            assert!(out.contains(expected_counts), "{label} {mode}\n{out}");
        }
    }
}
