use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

struct Folder {
    dir: PathBuf,
}

impl Folder {
    fn new(label: &str, spec: &str) -> Folder {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("ir-reg-limit-{label}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create the test folder");
        fs::write(dir.join("Spec.tla"), spec).expect("write Spec.tla");
        fs::write(
            dir.join("Spec.cfg"),
            "INIT Init\nNEXT Next\nINVARIANT Inv\nCHECK_DEADLOCK FALSE\n",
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
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        let totals = stdout
            .lines()
            .filter(|line| line.contains("distinct states") || line.contains("panicked"))
            .map(|line| line.split(" (").next().unwrap_or(line).to_string())
            .collect::<Vec<_>>()
            .join("\n");
        let diag = if out.status.code() == Some(0) && !totals.contains("panicked") {
            totals
        } else {
            format!("stdout:\n{stdout}\nstderr:\n{stderr}")
        };
        (out.status.code(), diag)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn spec(pad: usize, chain: usize, except: bool) -> String {
    let mut text = String::from("---- MODULE Spec ----\nEXTENDS Integers\nVARIABLE x\n");
    text.push_str("C0(a) == a \\cup {1}\n");
    for k in 1..=chain {
        text.push_str(&format!("C{k}(a) == C{}(a)\n", k - 1));
    }
    text.push_str(&format!("Lead(a) == {{y + 1 : y \\in C{chain}(a)}}\n"));
    let (init, update) = if except {
        (
            "[k \\in {1} |-> {0}]",
            "[x EXCEPT ![1] = @ \\cup Lead(x[1])]",
        )
    } else {
        ("{0}", "Lead(x)")
    };
    let names: Vec<String> = (0..pad).map(|k| format!("b{k} \\in {{1}}")).collect();
    let binders = format!(" \\E {} :", names.join(", "));
    text.push_str(&format!(
        "Init == x = {init}\nNext == x = {init} /\\{binders} x' = {update}\n"
    ));
    text.push_str("Inv == TRUE\n====\n");
    text
}

fn boundary_spec(pad: usize, body: &str, defs: &str, init: &str) -> String {
    let names: Vec<String> = (0..pad).map(|k| format!("b{k} \\in {{1}}")).collect();
    let binders = format!("\\E {} :", names.join(", "));
    format!(
        "---- MODULE Spec ----\nEXTENDS Integers\nVARIABLE x\n{defs}\nInit == x = {init}\nNext == x = {init} /\\ {binders} {body}\nInv == TRUE\n====\n"
    )
}

fn check_parity(label: &str, spec_text: &str) {
    let folder = Folder::new(label, spec_text);
    let with_ir = folder.run(true);
    let without_ir = folder.run(false);
    assert_eq!(with_ir.0, Some(0), "{label}: {}", with_ir.1);
    assert_eq!(with_ir, without_ir, "{label}");
}

#[test]
fn a_set_map_under_many_bound_variables_stays_inside_the_register_file() {
    for except in [false, true] {
        for pad in 56..=64 {
            for chain in 0..=2 {
                let label = format!("{except}-{pad}-{chain}");
                check_parity(&label, &spec(pad, chain, except));
            }
        }
    }
}

#[test]
fn let_bindings_stay_inside_the_register_file() {
    for pad in 58..=64 {
        let label = format!("let-{pad}");
        let body = "LET u == (LET w == x IN w) IN x' = u";
        check_parity(&label, &boundary_spec(pad, body, "", "0"));
    }
}

#[test]
fn direct_fcn_stays_inside_the_register_file() {
    let defs = "F == [a \\in {0, 1}, b \\in {0, 1} |-> a + b]";
    for pad in 58..=64 {
        let label = format!("direct-fcn-{pad}");
        let body = "x' = F[LET u == x IN u, 1]";
        check_parity(&label, &boundary_spec(pad, body, defs, "0"));
    }
}

#[test]
fn sso_empty_with_nested_quantifier_pops_full_scope() {
    let defs = "SsoF == [a \\in {0, 1} |-> {s \\in {0, 1} : \\E q \\in {0, 1} : s = a /\\ q = x}]";
    for pad in 56..=64 {
        let label = format!("sso-nested-{pad}");
        let body = "({s \\in {0, 1} : \\E q \\in {0, 1} : s = q /\\ q = x} # {}) /\\ (SsoF[x] # {}) /\\ x' = 1";
        check_parity(&label, &boundary_spec(pad, body, defs, "0"));
    }
}

#[test]
fn multi_param_act_user_op_rolls_back_at_register_limit() {
    let defs = "Assign(a, b, c) == (a = b) /\\ (b = c) /\\ x' = a + 1";
    for pad in 58..=64 {
        let label = format!("act-user-op-{pad}");
        let body = "Assign(LET u == x IN u, LET v == x IN v, x)";
        check_parity(&label, &boundary_spec(pad, body, defs, "0"));
    }
}

#[test]
fn exists_bound_growth_stays_inside_the_register_file() {
    for pad in 56..=64 {
        let label = format!("exists-bound-{pad}");
        let body = "\\E a \\in {y + 1 : y \\in {0}} : x' = a";
        check_parity(&label, &boundary_spec(pad, body, "", "0"));
    }
}
