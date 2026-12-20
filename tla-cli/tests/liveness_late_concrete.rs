use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const FIRST: &str = "Error: Temporal properties were violated.";
const TOTALS: &str = " distinct states found, ";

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

fn run(spec: &str, modules: &[&str], fp: u32, case: &str) -> (Vec<String>, i32) {
    run_with(
        spec,
        modules,
        &["-workers", "1", "-fp", &fp.to_string()],
        case,
    )
}

fn run_with(spec: &str, modules: &[&str], options: &[&str], case: &str) -> (Vec<String>, i32) {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{case}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create the test folder");
    for name in modules {
        fs::copy(fixtures().join(name), dir.join(name)).expect("copy the fixture");
    }
    let output = Command::new(env!("CARGO_BIN_EXE_tlc-rs"))
        .current_dir(&dir)
        .args(["-seed", "1"])
        .args(options)
        .arg("-config")
        .arg(dir.join(format!("{spec}.cfg")))
        .arg(format!("{spec}.tla"))
        .output()
        .expect("run tlc-rs");
    let _ = fs::remove_dir_all(&dir);
    (
        verdict(&String::from_utf8_lossy(&output.stdout)),
        output.status.code().expect("exit code"),
    )
}

#[test]
fn a_late_tableau_node_follows_the_concrete_successor_like_the_jar_in_the_tableau_spec() {
    let modules = [
        "SymmetryLivenessTableau.tla",
        "SymmetryLivenessTableauMC.tla",
        "SymmetryLivenessTableauMC.cfg",
    ];
    let case = "liveness-symmetry-tableau-trace-fp3";
    let got = run("SymmetryLivenessTableauMC", &modules, 3, case);
    assert_eq!(got, expected(case));
}

#[test]
fn a_late_tableau_node_follows_the_concrete_successor_like_the_jar_in_the_mutex_spec() {
    let modules = ["OneBitMutex.tla", "OneBitMutexMC.tla", "OneBitMutexMC.cfg"];
    let case = "liveness-onebitmutex-trace-fp12";
    let got = run("OneBitMutexMC", &modules, 12, case);
    assert_eq!(got, expected(case));
}

#[test]
fn a_late_tableau_node_with_four_workers_ends_in_the_jar_verdict() {
    let modules = [
        "SymmetryLivenessTableau.tla",
        "SymmetryLivenessTableauMC.tla",
        "SymmetryLivenessTableauMC.cfg",
    ];
    let options = ["-workers", "4", "-fp", "3"];
    let case = "liveness-symmetry-tableau-trace-workers4";
    let (verdict, code) = run_with("SymmetryLivenessTableauMC", &modules, &options, case);
    assert_eq!(code, expected("liveness-symmetry-tableau-trace-fp3").1);
    assert_eq!(verdict.first().map(String::as_str), Some(FIRST));
}
