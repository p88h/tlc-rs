use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const SPEC: &str = "LivenessSymmetryOrder";
const RUNS: usize = 8;
const FIRST: &str = "Error: Temporal properties were violated.";
const TOTALS: &str = " distinct states found, ";

struct Folder {
    dir: PathBuf,
}

impl Folder {
    fn new(label: &str) -> Folder {
        let dir =
            Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{label}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create the test folder");
        for ext in ["tla", "cfg"] {
            let name = format!("{SPEC}.{ext}");
            fs::copy(fixtures().join(&name), dir.join(&name)).expect("copy the fixture");
        }
        Folder { dir }
    }

    fn run(&self, fp: u32) -> (String, i32) {
        let config = self.dir.join(format!("{SPEC}.cfg"));
        let output = Command::new(env!("CARGO_BIN_EXE_tlc-rs"))
            .current_dir(&self.dir)
            .args(["-seed", "1", "-workers", "1", "-fp", &fp.to_string()])
            .arg("-config")
            .arg(&config)
            .arg(format!("{SPEC}.tla"))
            .output()
            .expect("run tlc-rs");
        (
            String::from_utf8_lossy(&output.stdout).into_owned(),
            output.status.code().expect("exit code"),
        )
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../xtask/cli-fixtures")
}

fn verdict(text: &str) -> Vec<String> {
    let lines: Vec<&str> = text.lines().collect();
    let start = lines
        .iter()
        .position(|line| *line == FIRST)
        .expect("the run reports a temporal violation");
    let end = lines[start..]
        .iter()
        .position(|line| line.starts_with("Back to state "))
        .map(|at| start + at)
        .expect("the counterexample ends with a back-loop line");
    let mut region: Vec<String> = lines[start..=end].iter().map(|s| s.to_string()).collect();
    region.extend(
        lines
            .iter()
            .filter(|line| line.contains(TOTALS) && line.ends_with(" states left on queue."))
            .map(|line| line.to_string()),
    );
    region
}

fn expected(case: &str) -> (Vec<String>, i32) {
    let text = fs::read_to_string(fixtures().join("expected").join(format!("{case}.txt")))
        .expect("read the jar text");
    let code = text
        .lines()
        .find_map(|line| line.strip_prefix("status exit:"))
        .and_then(|code| code.parse().ok())
        .expect("the jar text ends with its exit code");
    (verdict(&text), code)
}

fn assert_stable_and_equal_to_the_jar(fp: u32, case: &str) {
    let folder = Folder::new(case);
    let (want, want_code) = expected(case);
    for run in 0..RUNS {
        let (text, code) = folder.run(fp);
        assert_eq!(code, want_code, "fp {fp}, run {run}: exit code");
        assert_eq!(verdict(&text), want, "fp {fp}, run {run}: counterexample");
    }
}

#[test]
fn the_symmetry_counterexample_at_fp_0_is_the_same_in_every_process_and_equals_the_jar() {
    assert_stable_and_equal_to_the_jar(0, "liveness-symmetry-trace-fp0");
}

#[test]
fn the_symmetry_counterexample_at_fp_3_is_the_same_in_every_process_and_equals_the_jar() {
    assert_stable_and_equal_to_the_jar(3, "liveness-symmetry-trace-fp3");
}

#[test]
fn the_two_fingerprint_indexes_give_the_two_counterexamples_of_the_jar() {
    assert_ne!(
        expected("liveness-symmetry-trace-fp0").0,
        expected("liveness-symmetry-trace-fp3").0
    );
}

#[test]
fn the_cli_fixture_is_byte_identical_to_the_checker_fixture() {
    let checker = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tla-check/tests/fixtures");
    for ext in ["tla", "cfg"] {
        let name = format!("{SPEC}.{ext}");
        let cli = fs::read(fixtures().join(&name)).expect("read the cli fixture");
        let check = fs::read(checker.join(&name)).expect("read the checker fixture");
        assert_eq!(cli, check, "{name} differs between the two fixture folders");
    }
}
