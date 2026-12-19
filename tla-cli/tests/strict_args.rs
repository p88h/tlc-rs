use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::process::Output;

struct Folder {
    dir: PathBuf,
}

impl Folder {
    fn new(label: &str, defs: &str) -> Folder {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("strict-args-{label}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create the test folder");
        fs::write(dir.join("Spec.tla"), format!("{HEADER}{defs}====\n")).expect("write Spec.tla");
        fs::write(
            dir.join("Spec.cfg"),
            "INIT Init\nNEXT Next\nINVARIANT Inv\n",
        )
        .expect("write Spec.cfg");
        Folder { dir }
    }

    fn run(&self, workers: usize) -> Output {
        let mut command = Command::new(env!("CARGO_BIN_EXE_tlc-rs"));
        command.current_dir(&self.dir).args([
            "-workers",
            &workers.to_string(),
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

const HEADER: &str = r#"---- MODULE Spec ----
EXTENDS Naturals, TLC
VARIABLE f
Init == f = [k \in 1..3 |-> k]
Next == UNCHANGED f
"#;

const NOT_IN_DOMAIN: &str = "Attempted to apply function:\n<<1, 2, 3>>\nto argument";

fn stdout_of(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn assert_passes(label: &str, defs: &str) -> String {
    let folder = Folder::new(label, defs);
    let mut last = String::new();
    for workers in [1, 4] {
        let out = folder.run(workers);
        let text = stdout_of(&out);
        assert_eq!(out.status.code(), Some(0), "{text}");
        assert!(
            text.contains("Model checking completed. No error has been found."),
            "{text}"
        );
        assert!(!text.contains(NOT_IN_DOMAIN), "{text}");
        last = text;
    }
    last
}

fn assert_fails_on(label: &str, defs: &str, argument: u32) {
    let folder = Folder::new(label, defs);
    let expected = format!(
        "Error: {NOT_IN_DOMAIN} {argument}, which is not in the domain of the function.\nWhile working on the initial state:\nf = <<1, 2, 3>>\n"
    );
    for workers in [1, 4] {
        let out = folder.run(workers);
        let text = stdout_of(&out);
        assert_eq!(out.status.code(), Some(75), "{text}");
        let first = text.find("Error: ").expect("an error is reported");
        assert!(text[first..].starts_with(&expected), "{text}");
        assert_eq!(
            text.matches(NOT_IN_DOMAIN).count(),
            text.matches(&format!("{NOT_IN_DOMAIN} {argument},"))
                .count(),
            "{text}"
        );
        assert!(!text.contains("No error has been found"), "{text}");
    }
}

#[test]
fn an_unused_out_of_domain_argument_of_a_pure_operator_is_not_evaluated() {
    assert_passes(
        "nonrec",
        "P(x, n) == IF n = 0 THEN 0 ELSE x\nInv == P(f[99], 0) = 0\n",
    );
}

#[test]
fn an_argument_in_the_branch_that_is_not_taken_is_not_evaluated() {
    assert_passes(
        "branch",
        "Op(x, y) == IF x THEN 1 ELSE y\nInv == Op(TRUE, f[10]) = 1\n",
    );
}

#[test]
fn recursive_operators_do_not_evaluate_an_unused_argument() {
    assert_passes(
        "recursive",
        concat!(
            "g == [k \\in 1..3 |-> k]\n",
            "RECURSIVE Walk(_, _)\n",
            "Walk(i, cur) == IF i = 0 THEN TRUE ELSE Walk(i - 1, g[i - 1])\n",
            "RECURSIVE R(_, _)\n",
            "R(x, n) == IF n = 0 THEN 0 ELSE R(x, n - 1)\n",
            "Inv == Walk(1, 1) /\\ R(f[99], 2) = 0\n",
        ),
    );
}

#[test]
fn an_unused_argument_does_not_run_the_print_in_its_index() {
    let text = assert_passes(
        "print",
        "P(x, n) == IF n = 0 THEN 0 ELSE x\nInv == P(f[Print(7, 99)], 0) = 0\n",
    );
    assert!(!text.contains("7  99"), "{text}");
}

#[test]
fn an_argument_passed_on_to_another_operator_stays_lazy() {
    assert_passes(
        "chain",
        "P(x, n) == IF n = 0 THEN 0 ELSE x\nQ(x, n) == P(x, n) + 0\nInv == Q(f[99], 0) = 0\n",
    );
}

#[test]
fn a_used_out_of_domain_argument_fails_with_the_tlc_message() {
    assert_fails_on(
        "used",
        "P(x, n) == IF n = 0 THEN 0 ELSE x\nInv == P(f[99], 1) = 0\n",
        99,
    );
    assert_fails_on(
        "used-branch",
        "Op(x, y) == IF x THEN 1 ELSE y\nInv == Op(FALSE, f[10]) = 1\n",
        10,
    );
}

#[test]
fn the_first_argument_the_body_reads_is_the_one_that_fails() {
    assert_fails_on(
        "order",
        "P(x, y, n) == IF n = 0 THEN 0 ELSE y + x\nInv == P(f[99], f[50], 1) = 0\n",
        50,
    );
}

#[test]
fn tuple_set_and_record_arguments_fail_in_the_order_tlc_reads_them() {
    assert_fails_on(
        "tuple-order",
        "P(x, y, z) == <<z, y, x>> = <<>>\nInv == P(f[99], f[50], f[70])\n",
        70,
    );
    assert_fails_on(
        "set-order",
        "P(x, y, z) == {z, y, x} = {}\nInv == P(f[99], f[50], f[70])\n",
        70,
    );
    assert_fails_on(
        "record-order",
        "P(x, y, z) == [a |-> z, b |-> x].a = 0\nInv == P(f[99], f[50], f[70])\n",
        70,
    );
}

#[test]
fn an_infix_operator_reads_its_left_operand_first() {
    assert_fails_on(
        "method-order",
        "P(x, y, z) == z + x = 0\nInv == P(f[99], f[50], f[70])\n",
        70,
    );
}
