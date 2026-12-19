use super::*;
use crate::app::test_support::{echo_runner, EchoRunner, FakeStager};

const BANNER: &str = "TLC2 Version 2026.12.16.022133 (rev: 7c00e6c)\n";
const SHA_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

struct SumDigest;

impl TextDigest for SumDigest {
    fn sha256_hex_of_text(&self, text: &str) -> String {
        let sum: u64 = text.bytes().map(u64::from).sum();
        format!("{:032x}{sum:032x}", text.len())
    }
}

fn runner(flaky: bool, status: RunStatus) -> EchoRunner {
    echo_runner(BANNER, flaky, status)
}

fn cases(rows: &str) -> Vec<Tlc18Case> {
    parse_cases(&format!("{CASES_HEADER}\n{rows}")).expect("case list")
}

fn known(rows: &[(&str, &str, &str)]) -> BTreeMap<String, KnownRow> {
    rows.iter()
        .map(|(id, reason, sha256)| {
            let row = KnownRow {
                reason: reason.to_string(),
                sha256: sha256.to_string(),
            };
            (id.to_string(), row)
        })
        .collect()
}

#[test]
fn the_case_list_gives_the_options_then_the_config_then_the_spec() {
    let list = cases("b\tOk.tla\tOk.cfg\t-workers 1 -noTE\na\tOk.tla\t\t-bogus\nc\t\t\t\n");
    assert_eq!(
        list[0].command(),
        ["-workers", "1", "-noTE", "-config", "Ok.cfg", "Ok.tla"]
    );
    assert_eq!(list[1].command(), ["-bogus", "Ok.tla"]);
    assert!(list[2].command().is_empty());
    assert!(parse_cases("id\texpect\targs\tfiles\n").is_err());
    assert!(parse_cases(&format!("{CASES_HEADER}\na\tA.tla\t\t\na\tB.tla\t\t\n")).is_err());
    assert!(parse_cases(&format!("{CASES_HEADER}\nbad id\tA.tla\t\t\n")).is_err());
    assert!(parse_cases(&format!("{CASES_HEADER}\na\t../A.tla\t\t\n")).is_err());
}

#[test]
fn the_ledger_needs_a_header_a_reason_a_digest_and_unique_ids() {
    let ledger = parse_known(&format!(
        "{KNOWN_HEADER}\na\t1.8 prints Linting of module\t{SHA_A}\n"
    ))
    .expect("ledger");
    assert_eq!(ledger["a"].reason, "1.8 prints Linting of module");
    assert_eq!(ledger["a"].sha256, SHA_A);
    assert!(parse_known(&format!("{KNOWN_HEADER}\n"))
        .expect("empty")
        .is_empty());
    assert!(parse_known("id\treason\n").is_err());
    for row in [
        format!("a\t\t{SHA_A}"),
        "a\treason".to_string(),
        "a\treason\tnot-a-digest".to_string(),
        format!("a\treason\t{}", SHA_A.to_uppercase()),
        format!("a\treason\t{SHA_A}\textra"),
        format!("a\tx\t{SHA_A}\na\ty\t{SHA_A}"),
    ] {
        assert!(
            parse_known(&format!("{KNOWN_HEADER}\n{row}\n")).is_err(),
            "{row}"
        );
    }
}

#[test]
fn the_ledger_sorts_each_case_into_equal_known_changed_new_or_stale() {
    let ledger = known(&[
        ("known", "1.8 prints Linting", SHA_A),
        ("changed", "1.8 prints Linting", SHA_A),
        ("stale", "old reason", SHA_A),
    ]);
    let mut check = Tlc18Check::default();
    check.record("equal", "x\n", "x\n", SHA_A, &ledger);
    check.record("known", "x\n", "y\n", SHA_A, &ledger);
    check.record("changed", "x\n", "z\n", "b", &ledger);
    check.record("new", "x\n", "y\n", SHA_A, &ledger);
    check.record("stale", "x\n", "x\n", "c", &ledger);
    assert_eq!(check.equal, ["equal"]);
    assert_eq!(check.known, [("known".into(), "1.8 prints Linting".into())]);
    assert_eq!(check.changed, [("changed".into(), "b".into())]);
    assert_eq!(check.new.len(), 1);
    assert!(check.new[0].1.contains("linha 1"), "{:?}", check.new);
    assert_eq!(check.stale, [("stale".into(), "old reason".into())]);
    assert!(!check.passes());
    let text = describe_check(&check);
    assert!(
        text.starts_with(
            "Casos TLC 1.8 conferidos: equal 1 | known 1 | changed 1 | new 1 | stale 1"
        ),
        "{text}"
    );
    assert!(text.contains("~ stale: igual agora"), "{text}");
    assert!(text.contains("! changed: está em known.tsv"), "{text}");
}

#[test]
fn only_equal_and_unchanged_known_cases_pass() {
    let ledger = known(&[("known", "reason", SHA_A)]);
    let mut check = Tlc18Check::default();
    check.record("equal", "x\n", "x\n", SHA_A, &ledger);
    check.record("known", "x\n", "y\n", SHA_A, &ledger);
    assert!(check.passes());
    let mut changed = Tlc18Check::default();
    changed.record("known", "x\n", "z\n", "other", &ledger);
    assert!(!changed.passes(), "a known case with another text fails");
    check.record(
        "stale",
        "x\n",
        "x\n",
        SHA_A,
        &known(&[("stale", "reason", SHA_A)]),
    );
    assert!(!check.passes(), "a stale row fails the check");
    let mut fresh = Tlc18Check::default();
    fresh.record("new", "x\n", "y\n", SHA_A, &ledger);
    assert!(!fresh.passes(), "a new difference fails the check");
}

#[test]
fn each_case_runs_twice_and_the_text_is_masked_for_18() {
    let list = cases("b\tOk.tla\tOk.cfg\t-noTE\na\tOk.tla\t\t\n");
    let outputs = record_cases(
        &list,
        Path::new("/fixtures"),
        Path::new("/work"),
        &FakeStager,
        &runner(false, RunStatus::Exited(12)),
    )
    .expect("record");
    let ids: Vec<&str> = outputs.iter().map(|(id, _)| id.as_str()).collect();
    assert_eq!(ids, ["a", "b"]);
    assert_eq!(
        outputs[1].1,
        "TLC2 Version <VERSION>\nargs -noTE -config Ok.cfg Ok.tla em <SPECDIR> #0\nstatus exit:12\n"
    );
    assert!(describe_record(&outputs).contains("b: exit:12"));
}

#[test]
fn an_unstable_case_is_refused_and_no_text_is_given() {
    let list = cases("a\tOk.tla\t\t\n");
    let error = record_cases(
        &list,
        Path::new("/fixtures"),
        Path::new("/work"),
        &FakeStager,
        &runner(true, RunStatus::Exited(0)),
    )
    .expect_err("unstable");
    let message = error.to_string();
    assert!(
        message.contains("saídas diferentes") && message.contains("a ("),
        "{message}"
    );
}

#[test]
fn a_case_that_does_not_end_is_refused_by_the_oracle() {
    let list = cases("a\tOk.tla\t\t\n");
    let error = record_cases(
        &list,
        Path::new("/fixtures"),
        Path::new("/work"),
        &FakeStager,
        &runner(false, RunStatus::TimedOut),
    )
    .expect_err("timeout");
    assert!(error.to_string().contains("tem de terminar"), "{error}");
}

fn check_with(
    list: &[Tlc18Case],
    runner: &EchoRunner,
    expected: &BTreeMap<String, String>,
    ledger: &BTreeMap<String, KnownRow>,
) -> Result<Tlc18Check> {
    check_cases(
        list,
        Path::new("/fixtures"),
        Path::new("/work"),
        &FakeStager,
        runner,
        &Tlc18Ground {
            expected,
            known: ledger,
            digest: &SumDigest,
        },
    )
}

#[test]
fn the_check_compares_with_the_expected_text_and_the_pinned_ledger_digest() {
    let list = cases("a\tOk.tla\t\t\nb\tOk.tla\t\t-noTE\n");
    let expected_a = "TLC2 Version <VERSION>\nargs Ok.tla em <SPECDIR> #0\nstatus exit:0\n";
    let actual_b = "TLC2 Version <VERSION>\nargs -noTE Ok.tla em <SPECDIR> #0\nstatus exit:0\n";
    let expected = BTreeMap::from([
        ("a".to_string(), expected_a.to_string()),
        ("b".to_string(), "other\nstatus exit:0\n".to_string()),
    ]);
    let pinned = SumDigest.sha256_hex_of_text(actual_b);
    let ledger = known(&[("b", "tlc-rs refuses -noTE", &pinned)]);
    let ok = runner(false, RunStatus::Exited(0));
    let check = check_with(&list, &ok, &expected, &ledger).expect("check");
    assert_eq!(check.equal, ["a"]);
    assert_eq!(check.known.len(), 1);
    assert!(check.passes());
    assert_eq!(check.outputs.len(), 2);
    let other_exit = runner(false, RunStatus::Exited(1));
    let check = check_with(&list, &other_exit, &expected, &ledger).expect("check");
    assert_eq!(check.changed.len(), 1, "{check:?}");
    assert!(!check.passes(), "a changed exit code of a known case fails");
}

#[test]
fn the_check_refuses_a_signal_or_a_timeout_even_for_a_known_case() {
    let list = cases("b\tOk.tla\t\t-noTE\n");
    let expected = BTreeMap::from([("b".to_string(), "other\nstatus exit:0\n".to_string())]);
    for status in [RunStatus::Signaled, RunStatus::TimedOut] {
        let text = canonical_text_tlc18(
            &status,
            "TLC2 Version <VERSION>\nargs -noTE Ok.tla em <SPECDIR> #0\n",
            "",
            "",
        );
        let pinned = SumDigest.sha256_hex_of_text(&text);
        let ledger = known(&[("b", "tlc-rs refuses -noTE", &pinned)]);
        let bad = runner(false, status.clone());
        let error = check_with(&list, &bad, &expected, &ledger).expect_err("no end");
        assert!(error.to_string().contains("tem de terminar"), "{error}");
        assert!(error.to_string().contains(&status.label()), "{error}");
    }
}

#[test]
fn the_check_refuses_a_ledger_row_without_a_case_and_a_case_without_a_text() {
    let list = cases("a\tOk.tla\t\t\n");
    let ok = runner(false, RunStatus::Exited(0));
    let expected = BTreeMap::from([("a".to_string(), "x\n".to_string())]);
    let error = check_with(&list, &ok, &expected, &known(&[("gone", "reason", SHA_A)]))
        .expect_err("orphan");
    assert!(error.to_string().contains("gone"), "{error}");
    let error = check_with(&list, &ok, &BTreeMap::new(), &BTreeMap::new()).expect_err("no text");
    assert!(error.to_string().contains("tlc18-oracle"), "{error}");
}
