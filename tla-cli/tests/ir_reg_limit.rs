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
        let totals = String::from_utf8_lossy(&out.stdout)
            .lines()
            .filter(|line| line.contains("distinct states") || line.contains("panicked"))
            .map(|line| line.split(" (").next().unwrap_or(line).to_string())
            .collect::<Vec<_>>()
            .join("\n");
        (out.status.code(), totals)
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

#[test]
fn a_set_map_under_many_bound_variables_stays_inside_the_register_file() {
    for except in [false, true] {
        for pad in 56..=64 {
            for chain in 0..=2 {
                let label = format!("{except}-{pad}-{chain}");
                let folder = Folder::new(&label, &spec(pad, chain, except));
                let with_ir = folder.run(true);
                let without_ir = folder.run(false);
                assert_eq!(with_ir.0, Some(0), "{label}: {}", with_ir.1);
                assert_eq!(with_ir, without_ir, "{label}");
            }
        }
    }
}
