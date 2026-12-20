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
    let (stdout, code) = output_of(spec, modules, options, case);
    (verdict(&stdout), code)
}

fn output_of(spec: &str, modules: &[&str], options: &[&str], case: &str) -> (String, i32) {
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
        String::from_utf8_lossy(&output.stdout).into_owned(),
        output.status.code().expect("exit code"),
    )
}

fn final_run(spec: &str, case: &str) -> (String, i32) {
    let modules = [format!("{spec}.tla"), format!("{spec}.cfg")];
    let modules: Vec<&str> = modules.iter().map(String::as_str).collect();
    let options = [
        "-workers",
        "1",
        "-fp",
        "0",
        "-lncheck",
        "final",
        "-deadlock",
    ];
    output_of(spec, &modules, &options, case)
}

fn lines_after(text: &str, first: &str) -> Vec<String> {
    text.lines()
        .skip_while(|line| *line != first)
        .filter(|line| !line.starts_with("Finished in ") && !line.starts_with("Finished checking"))
        .map(str::to_string)
        .collect()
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

#[test]
fn an_evaluation_error_in_a_late_expansion_is_the_unexpected_exception_of_the_jar() {
    let (stdout, code) = final_run("LateEvaluationError", "liveness-late-evaluation-error");
    let error = "Error: TLC threw an unexpected exception.";
    let got = lines_after(&stdout, error);
    assert_eq!(code, 255, "{stdout}");
    assert_eq!(
        got[..6],
        [
            error,
            "This was probably caused by an error in the spec or model.",
            "See the User Output or TLC Console for clues to what happened.",
            "The exception was a tlc2.tool.EvalException",
            ": The first argument of Assert evaluated to FALSE; the second argument was:",
            "\"boom\"",
        ]
    );
    assert!(got[6].ends_with(" states left on queue."), "{stdout}");
    assert!(!stdout.contains(FIRST), "{stdout}");
    assert!(!stdout.contains("Checking 2 branches"), "{stdout}");
}

#[test]
fn a_counterexample_state_that_does_not_replay_ends_like_the_jar_with_exit_one() {
    let case = "liveness-view-unrecoverable-fp0";
    let (stdout, code) = final_run("LateViewUnrecoverable", case);
    let jar = fs::read_to_string(fixtures().join("expected").join(format!("{case}.txt")))
        .expect("read the jar text");
    assert_eq!(code, 1);
    let jar: Vec<String> = lines_after(&jar, FIRST)
        .into_iter()
        .filter(|line| !line.starts_with("status exit:"))
        .collect();
    assert_eq!(lines_after(&stdout, FIRST), jar);
    assert!(!stdout.contains("Finished in "), "{stdout}");
}

#[test]
fn the_count_line_includes_a_late_successor_that_the_search_never_reached() {
    let (stdout, code) = final_run("LateUnknownSuccessor", "liveness-late-unknown-successor");
    assert_eq!(code, 13);
    assert!(
        stdout.contains("Checking 2 branches of temporal properties for the complete state space with 9 total distinct states"),
        "{stdout}"
    );
}

#[test]
fn a_cycle_back_to_its_start_stutters_at_the_number_of_the_start_state() {
    let (stdout, code) = final_run("StutteringCycleState", "liveness-stuttering-cycle-state");
    assert_eq!(code, 13);
    let states = stdout
        .lines()
        .filter(|line| line.starts_with("State "))
        .count();
    assert!(states > 3, "{stdout}");
    let stutter = stdout
        .lines()
        .find(|line| line.ends_with(": Stuttering"))
        .expect("the trace ends with a stuttering step");
    assert_eq!(stutter, "State 3: Stuttering");
}
