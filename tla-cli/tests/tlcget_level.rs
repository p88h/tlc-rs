use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const SPEC: &str = r#"---- MODULE Lvl ----
EXTENDS Naturals, TLC
VARIABLES x, seen
Init == x = 0 /\ seen = TLCGet("level") /\ PrintT(<<"init", TLCGet("level")>>)
Next == x < 3 /\ PrintT(<<"next", x, TLCGet("level")>>) /\ x' = x + 1 /\ seen' = TLCGet("level")
Inv == PrintT(<<"inv", x, seen, TLCGet("level")>>)
Con == PrintT(<<"con", x, TLCGet("level")>>)
ACon == PrintT(<<"acon", x, x', TLCGet("level")>>)
Bounded == TLCGet("level") <= 2
Shallow == TLCGet("level") <= 3
====
"#;

const PROBE: &str = "INIT Init\nNEXT Next\nINVARIANT Inv\nCONSTRAINT Con\nACTION_CONSTRAINT ACon\nCHECK_DEADLOCK FALSE\n";

const JAR_LINES: [&str; 15] = [
    "<<\"init\", 0>>",
    "<<\"con\", 0, 1>>",
    "<<\"inv\", 0, 0, 1>>",
    "<<\"next\", 0, 1>>",
    "<<\"con\", 1, 2>>",
    "<<\"acon\", 0, 1, 1>>",
    "<<\"inv\", 1, 1, 2>>",
    "<<\"next\", 1, 2>>",
    "<<\"con\", 2, 3>>",
    "<<\"acon\", 1, 2, 2>>",
    "<<\"inv\", 2, 2, 3>>",
    "<<\"next\", 2, 3>>",
    "<<\"con\", 3, 4>>",
    "<<\"acon\", 2, 3, 3>>",
    "<<\"inv\", 3, 3, 4>>",
];

struct Folder {
    dir: PathBuf,
}

impl Folder {
    fn new(label: &str, cfg: &str) -> Folder {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("tlcget-level-{label}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create the test folder");
        fs::write(dir.join("Lvl.tla"), SPEC).expect("write Lvl.tla");
        fs::write(dir.join("Lvl.cfg"), cfg).expect("write Lvl.cfg");
        Folder { dir }
    }

    fn run(&self, workers: &str) -> (Option<i32>, String) {
        let mut command = Command::new(env!("CARGO_BIN_EXE_tlc-rs"));
        command.current_dir(&self.dir).args([
            "-workers",
            workers,
            "-noGenerateSpecTE",
            "-config",
            "Lvl.cfg",
            "Lvl.tla",
        ]);
        for (name, _) in std::env::vars() {
            if name.starts_with("TLCRS_") || name.starts_with("TLARS_") {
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

fn printed(stdout: &str) -> Vec<String> {
    stdout
        .lines()
        .filter(|line| line.starts_with("<<"))
        .map(str::to_string)
        .collect()
}

fn distinct(stdout: &str) -> String {
    stdout
        .lines()
        .find(|line| line.contains("distinct states found"))
        .unwrap_or_default()
        .to_string()
}

#[test]
fn each_checked_state_reads_its_own_level_as_the_jar_does() {
    let folder = Folder::new("probe", PROBE);
    let (code, stdout) = folder.run("1");
    assert_eq!(code, Some(0), "{stdout}");
    assert_eq!(printed(&stdout), JAR_LINES.map(str::to_string).to_vec());
    let (code, stdout) = folder.run("4");
    assert_eq!(code, Some(0), "{stdout}");
    let mut lines = printed(&stdout);
    lines.sort();
    let mut expected = JAR_LINES.map(str::to_string).to_vec();
    expected.sort();
    assert_eq!(lines, expected);
}

#[test]
fn a_level_constraint_bounds_the_search_as_the_jar_does() {
    let folder = Folder::new(
        "bound",
        "INIT Init\nNEXT Next\nCONSTRAINT Bounded\nCHECK_DEADLOCK FALSE\n",
    );
    for workers in ["1", "4"] {
        let (code, stdout) = folder.run(workers);
        assert_eq!(code, Some(0), "{stdout}");
        assert!(
            distinct(&stdout).starts_with("3 states generated, 2 distinct states found"),
            "{stdout}"
        );
    }
}

#[test]
fn a_level_invariant_fails_at_the_level_the_jar_reports() {
    let folder = Folder::new(
        "inv",
        "INIT Init\nNEXT Next\nINVARIANT Shallow\nCHECK_DEADLOCK FALSE\n",
    );
    for workers in ["1", "4"] {
        let (code, stdout) = folder.run(workers);
        assert_eq!(code, Some(12), "{stdout}");
        assert!(
            stdout.contains("Invariant Shallow is violated."),
            "{stdout}"
        );
    }
}
