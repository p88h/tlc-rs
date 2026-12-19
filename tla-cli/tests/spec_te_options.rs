use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

struct Folder {
    dir: PathBuf,
}

impl Folder {
    fn new(label: &str) -> Folder {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("spec-te-{label}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create the test folder");
        fs::write(dir.join("Counter.tla"), SPEC).expect("write Counter.tla");
        fs::write(dir.join("Counter.cfg"), CFG).expect("write Counter.cfg");
        Folder { dir }
    }

    fn run(&self, flags: &[&str]) -> Output {
        let mut command = Command::new(env!("CARGO_BIN_EXE_tlc-rs"));
        command
            .current_dir(&self.dir)
            .args(["-workers", "1", "-fp", "0", "-seed", "1"])
            .args(flags)
            .args(["-config", "Counter.cfg", "Counter.tla"]);
        for (name, _) in std::env::vars() {
            if name.starts_with("TLCRS_") {
                command.env_remove(name);
            }
        }
        command.output().expect("run tlc-rs")
    }

    fn trace_files(&self) -> Vec<String> {
        fs::read_dir(&self.dir)
            .expect("list the test folder")
            .map(|entry| entry.expect("read an entry").file_name())
            .map(|name| name.to_string_lossy().into_owned())
            .filter(|name| name.contains("TE") || name.contains("TTrace") || name.ends_with(".bin"))
            .collect()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

const SPEC: &str = r#"---- MODULE Counter ----
EXTENDS Naturals
VARIABLE x
Init == x = 0
Next == x < 4 /\ x' = x + 1
Spec == Init /\ [][Next]_x
Small == x < 2
====
"#;

const CFG: &str = "SPECIFICATION Spec\nINVARIANT Small\n";

fn stable_stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter(|line| {
            !line.starts_with("Running ")
                && !line.starts_with("Starting...")
                && !line.starts_with("Finished")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn no_te_in_any_case_runs_like_no_generate_spec_te() {
    let folder = Folder::new("no-te");
    let reference = folder.run(&["-noGenerateSpecTE"]);
    let expected = stable_stdout(&reference);
    assert_eq!(reference.status.code(), Some(12), "{expected}");
    assert!(
        expected.contains("Invariant Small is violated."),
        "{expected}"
    );
    for flag in ["-noTE", "-note", "-NOTE", "-NoTe"] {
        let out = folder.run(&[flag]);
        assert_eq!(out.status.code(), Some(12), "{flag}");
        assert_eq!(stable_stdout(&out), expected, "{flag}");
        assert!(out.stderr.is_empty(), "{flag}");
    }
    assert!(
        folder.trace_files().is_empty(),
        "{:?}",
        folder.trace_files()
    );
}

#[test]
fn no_te_cancels_an_earlier_generate_spec_te() {
    let folder = Folder::new("generate-then-no-te");
    let expected = stable_stdout(&folder.run(&["-noGenerateSpecTE"]));
    let out = folder.run(&["-generateSpecTE", "-noTE"]);
    let text = stable_stdout(&out);
    assert_eq!(out.status.code(), Some(12), "{text}");
    assert_eq!(text, expected);
    assert!(!text.contains("Will generate a SpecTE"), "{text}");
    assert!(!text.contains("@!@!@STARTMSG"), "{text}");
    assert!(
        folder.trace_files().is_empty(),
        "{:?}",
        folder.trace_files()
    );
}

#[test]
fn generate_spec_te_after_no_te_still_asks_for_the_spec() {
    let folder = Folder::new("no-te-then-generate");
    let out = folder.run(&["-noTE", "-generateSpecTE"]);
    let text = stable_stdout(&out);
    assert!(text.contains("Will generate a SpecTE"), "{text}");
    assert!(text.contains("@!@!@STARTMSG"), "{text}");
}

#[test]
fn the_binary_trace_options_change_nothing_in_the_output() {
    let folder = Folder::new("no-te-bin");
    let plain = folder.run(&[]);
    let expected = stable_stdout(&plain);
    for flag in ["-noGenerateSpecTEBin", "-noTEBin", "-notebin", "-NOTEBIN"] {
        let out = folder.run(&[flag]);
        assert_eq!(out.status.code(), plain.status.code(), "{flag}");
        assert_eq!(stable_stdout(&out), expected, "{flag}");
        assert_eq!(out.stderr, plain.stderr, "{flag}");
    }
    assert!(
        folder.trace_files().is_empty(),
        "{:?}",
        folder.trace_files()
    );
}

#[test]
fn the_exact_long_forms_keep_their_case() {
    let folder = Folder::new("exact-case");
    for flag in ["-nogeneratespecte", "-NOGENERATESPECTEBIN"] {
        let out = folder.run(&[flag]);
        let text = String::from_utf8_lossy(&out.stdout).into_owned()
            + &String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(1), "{text}");
        assert!(
            text.contains(&format!("Error: unrecognized option: {flag}")),
            "{text}"
        );
    }
}
