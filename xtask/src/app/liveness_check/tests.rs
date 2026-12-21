use std::cell::RefCell;
use std::collections::BTreeMap;
use std::time::Duration;

use super::*;
use crate::domain::run::{RawRun, Sandbox};

struct FakeSandboxer;

impl Sandboxer for FakeSandboxer {
    fn stage(&self, case: &SpecCase, attempt: u32) -> Result<Sandbox> {
        let dir = crate::infra::scratch_dir(&format!("liveness-{}-{attempt}", case.slug()));
        Ok(Sandbox {
            metadir: dir.join("meta"),
            dir,
        })
    }
}

/// Devolve as respostas na ordem em que a régua chama as duas vias: jar, depois binário.
struct FakeRunner {
    answers: RefCell<Vec<RawRun>>,
}

impl CommandRunner for FakeRunner {
    fn run(&self, _args: &[String], _dir: &Path) -> Result<RawRun> {
        Ok(self.answers.borrow_mut().remove(0))
    }
}

fn raw(status: RunStatus, stdout: &str) -> RawRun {
    RawRun {
        status,
        stdout: stdout.as_bytes().to_vec(),
        stderr: Vec::new(),
        elapsed: Duration::from_millis(1),
    }
}

fn case(id: &str) -> SpecCase {
    crate::app::test_support::case(id)
}

fn census(entries: &[(&str, &str)]) -> BTreeMap<String, String> {
    entries
        .iter()
        .map(|(id, class)| (id.to_string(), class.to_string()))
        .collect()
}

fn check(answers: Vec<RawRun>, ids: &[&str], classes: &[(&str, &str)]) -> LivenessReport {
    check_with_exclusions(answers, ids, classes, &[])
}

fn check_with_exclusions(
    answers: Vec<RawRun>,
    ids: &[&str],
    classes: &[(&str, &str)],
    excluded: &[(&str, &str)],
) -> LivenessReport {
    check_at(answers, ids, classes, excluded, &[0])
}

fn check_at(
    answers: Vec<RawRun>,
    ids: &[&str],
    classes: &[(&str, &str)],
    excluded: &[(&str, &str)],
    fps: &[u32],
) -> LivenessReport {
    let runner = FakeRunner {
        answers: RefCell::new(answers),
    };
    let checker = LivenessChecker {
        sandboxer: &FakeSandboxer,
        jar: &runner,
        binary: &runner,
        lncheck: Some("final"),
        fps,
    };
    let cases: Vec<SpecCase> = ids.iter().map(|id| case(id)).collect();
    checker
        .check(
            &cases,
            &census(classes),
            &excluded
                .iter()
                .map(|(id, reason)| (id.to_string(), reason.to_string()))
                .collect(),
            &mut |_| {},
        )
        .expect("medir")
}

const VIOLATED: &str = "Error: Temporal properties were violated.\n\n";

#[test]
fn identical_outputs_on_both_sides_are_equal() {
    let report = check(
        vec![
            raw(RunStatus::Exited(13), VIOLATED),
            raw(RunStatus::Exited(13), VIOLATED),
        ],
        &["A"],
        &[("A", LIVENESS_CLASS)],
    );
    assert_eq!(report.equal, ["A"]);
    assert!(report.different.is_empty() && report.incomplete.is_empty());
}

#[test]
fn a_different_verdict_is_reported_with_the_first_differing_line() {
    let report = check(
        vec![
            raw(RunStatus::Exited(13), VIOLATED),
            raw(
                RunStatus::Exited(0),
                "Model checking completed. No error has been found.\n",
            ),
        ],
        &["A"],
        &[("A", LIVENESS_CLASS)],
    );
    assert_eq!(report.different.len(), 1);
    assert_eq!(report.different[0].0, "A");
    assert!(
        report.different[0].1.contains("linha 1"),
        "{:?}",
        report.different
    );
    assert!(describe(&report).contains("diferentes 1"));
}

#[test]
fn a_timeout_on_either_side_is_incomplete_even_with_the_same_text() {
    for answers in [
        vec![
            raw(RunStatus::TimedOut, VIOLATED),
            raw(RunStatus::Exited(13), VIOLATED),
        ],
        vec![
            raw(RunStatus::Exited(13), VIOLATED),
            raw(RunStatus::Signaled, VIOLATED),
        ],
    ] {
        let report = check(answers, &["A"], &[("A", LIVENESS_CLASS)]);
        assert!(report.equal.is_empty(), "incompleto não é paridade");
        assert_eq!(report.incomplete.len(), 1);
        assert!(describe(&report).contains("incompletos 1"));
    }
}

#[test]
fn pairs_outside_the_liveness_class_are_skipped() {
    let report = check(
        vec![
            raw(RunStatus::Exited(13), VIOLATED),
            raw(RunStatus::Exited(13), VIOLATED),
        ],
        &["A", "B"],
        &[("A", "compare"), ("B", LIVENESS_CLASS)],
    );
    assert_eq!(report.skipped, 1);
    assert_eq!(report.equal.len(), 1);
    assert!(report.different.is_empty() && report.incomplete.is_empty());
}

#[test]
fn a_declared_exclusion_is_listed_with_its_reason_and_not_measured() {
    let report = check_with_exclusions(
        vec![],
        &["A"],
        &[("A", LIVENESS_CLASS)],
        &[(
            "A",
            "prazo: os dois lados passam do orçamento (ver CD-TLARS-043)",
        )],
    );
    assert!(report.equal.is_empty() && report.incomplete.is_empty());
    assert_eq!(report.excluded.len(), 1);
    let text = describe(&report);
    assert!(text.contains("excluídos 1"), "{text}");
    assert!(text.contains("CD-TLARS-043"), "{text}");
}

#[test]
fn the_call_is_deterministic_and_passes_the_config_and_the_spec() {
    let case = case("suite/Foo");
    let args = run_args(
        &case,
        Path::new("/sandbox"),
        Path::new("/meta"),
        Some("final"),
        0,
    )
    .expect("chamada");
    assert!(args.windows(2).any(|w| w == ["-lncheck", "final"]));
    assert!(args.windows(2).any(|w| w == ["-workers", "1"]));
    assert!(args.windows(2).any(|w| w == ["-fp", "0"]));
    assert!(args.windows(2).any(|w| w == ["-seed", "1"]));
    assert!(args.iter().any(|a| a == "/sandbox/Foo.cfg"));
    assert_eq!(args.last().map(String::as_str), Some(case.tla.as_str()));
}

#[test]
fn without_lncheck_the_call_is_the_one_the_asb_makes() {
    let case = case("suite/Foo");
    let args =
        run_args(&case, Path::new("/sandbox"), Path::new("/meta"), None, 0).expect("chamada");
    assert!(!args.iter().any(|arg| arg == "-lncheck"));
    assert!(args.windows(2).any(|w| w == ["-workers", "1"]));
}

#[test]
fn a_case_without_a_config_is_an_error() {
    let mut case = case("suite/Foo");
    case.cfg = String::new();
    assert!(run_args(&case, Path::new("/sandbox"), Path::new("/meta"), None, 0).is_err());
}

#[test]
fn every_fingerprint_index_is_measured_and_labelled() {
    let report = check_at(
        vec![
            raw(RunStatus::Exited(13), VIOLATED),
            raw(RunStatus::Exited(13), VIOLATED),
            raw(RunStatus::Exited(13), VIOLATED),
            raw(
                RunStatus::Exited(13),
                "Error: Temporal properties were violated.\nState 1\n",
            ),
        ],
        &["A"],
        &[("A", LIVENESS_CLASS)],
        &[],
        &[0, 3],
    );
    assert_eq!(report.equal, ["A"]);
    assert_eq!(report.different.len(), 1);
    assert_eq!(report.different[0].0, "A@fp3");
}

const TRACE_A: &str = "Error: Temporal properties were violated.\n\nx = 0\n";
const TRACE_B: &str = "Error: Temporal properties were violated.\n\nx = 1\n";

#[test]
fn an_exclusion_for_one_index_skips_only_that_index() {
    let report = check_at(
        vec![
            raw(RunStatus::Exited(13), VIOLATED),
            raw(RunStatus::Exited(13), VIOLATED),
            raw(RunStatus::Exited(13), TRACE_A),
            raw(RunStatus::Exited(13), TRACE_B),
        ],
        &["A"],
        &[("A", LIVENESS_CLASS)],
        &[("A@fp12", "known gap")],
        &[0, 12],
    );
    assert_eq!(report.equal, ["A"]);
    assert_eq!(
        report.excluded,
        [("A@fp12".to_string(), "known gap".to_string())]
    );
}

#[test]
fn an_exclusion_for_the_id_skips_every_index() {
    let report = check_at(
        vec![],
        &["A"],
        &[("A", LIVENESS_CLASS)],
        &[("A", "too slow")],
        &[0, 3, 12],
    );
    assert!(report.equal.is_empty() && report.different.is_empty());
    assert_eq!(report.excluded.len(), 1);
}

#[test]
fn the_call_passes_the_fingerprint_index() {
    let args = run_args(
        &case("suite/Foo"),
        Path::new("/sandbox"),
        Path::new("/meta"),
        Some("final"),
        46,
    )
    .expect("chamada");
    assert!(args.windows(2).any(|w| w == ["-fp", "46"]));
}

#[test]
fn the_fingerprint_list_is_parsed_without_repeats_and_bounded() {
    assert_eq!(parse_fps("0, 3,12,3").expect("lista"), [0, 3, 12]);
    assert!(parse_fps("131").is_err());
    assert!(parse_fps("a").is_err());
    assert!(parse_fps("").is_err());
    assert_eq!(case_label("x/Y", 0), "x/Y");
    assert_eq!(case_label("x/Y", 3), "x/Y@fp3");
}

#[test]
fn census_cases_missing_from_the_corpus_are_named() {
    let census = census(&[
        ("A", LIVENESS_CLASS),
        ("B", LIVENESS_CLASS),
        ("C", "compare"),
    ]);
    assert_eq!(absent_from(&census, &[case("A")]), ["B"]);
    let report = LivenessReport {
        absent: vec!["B".to_string()],
        ..LivenessReport::default()
    };
    let text = describe(&report);
    assert!(text.contains("ausentes do corpus 1"), "{text}");
    assert!(text.contains("? B:"), "{text}");
}

#[test]
fn a_trace_gap_with_an_identical_text_is_stale() {
    let report = check_at(
        vec![
            raw(RunStatus::Exited(13), VIOLATED),
            raw(RunStatus::Exited(13), VIOLATED),
        ],
        &["A"],
        &[("A", LIVENESS_CLASS)],
        &[("A@fp12", "known gap")],
        &[12],
    );
    assert_eq!(report.stale, ["A@fp12"]);
    assert!(report.excluded.is_empty() && report.equal.is_empty());
    assert!(describe(&report).contains("x A@fp12:"));
}

#[test]
fn a_trace_gap_with_other_totals_is_different() {
    let report = check_at(
        vec![
            raw(
                RunStatus::Exited(13),
                "Error: Temporal properties were violated.\n\n9 states generated, 4 distinct states found, 0 states left on queue.\n",
            ),
            raw(
                RunStatus::Exited(13),
                "Error: Temporal properties were violated.\n\n9 states generated, 5 distinct states found, 0 states left on queue.\n",
            ),
        ],
        &["A"],
        &[("A", LIVENESS_CLASS)],
        &[("A@fp3", "known gap")],
        &[3],
    );
    assert_eq!(report.different.len(), 1, "{report:?}");
    assert_eq!(report.different[0].0, "A@fp3");
    assert!(report.excluded.is_empty());
}

#[test]
fn a_trace_gap_with_another_exit_is_different() {
    let report = check_at(
        vec![
            raw(RunStatus::Exited(13), TRACE_A),
            raw(RunStatus::Exited(12), TRACE_B),
        ],
        &["A"],
        &[("A", LIVENESS_CLASS)],
        &[("A@fp3", "known gap")],
        &[3],
    );
    assert_eq!(report.different.len(), 1, "{report:?}");
}

#[test]
fn an_exclusion_for_index_zero_uses_the_fp0_key() {
    let report = check_at(
        vec![
            raw(RunStatus::Exited(13), TRACE_A),
            raw(RunStatus::Exited(13), TRACE_B),
            raw(RunStatus::Exited(13), VIOLATED),
            raw(RunStatus::Exited(13), VIOLATED),
        ],
        &["A"],
        &[("A", LIVENESS_CLASS)],
        &[("A@fp0", "known gap")],
        &[0, 12],
    );
    assert_eq!(
        report.excluded,
        [("A".to_string(), "known gap".to_string())]
    );
    assert_eq!(report.equal, ["A@fp12"]);
}

#[test]
fn a_partial_or_empty_corpus_is_an_error() {
    let partial = LivenessReport {
        equal: vec!["A".to_string()],
        absent: vec!["B".to_string()],
        ..LivenessReport::default()
    };
    assert!(unmeasured(&partial, false).is_some());
    assert!(unmeasured(&partial, true).is_some());
    let empty = LivenessReport::default();
    assert!(unmeasured(&empty, false).is_some());
    assert!(unmeasured(&empty, true).is_none());
    let full = LivenessReport {
        equal: vec!["A".to_string()],
        ..LivenessReport::default()
    };
    assert!(unmeasured(&full, false).is_none());
}
