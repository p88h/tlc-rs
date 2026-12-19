use super::*;
use crate::app::test_support::{echo_runner, EchoRunner, FakeStager};
use crate::domain::run::RawRun;
use std::time::Duration;

struct FakeDigest;

impl TextDigest for FakeDigest {
    fn sha256_hex_of_text(&self, text: &str) -> String {
        format!("sha:{}", text.len())
    }
}

fn runner(flaky: bool, status: RunStatus) -> EchoRunner {
    echo_runner("", flaky, status)
}

#[test]
fn the_case_list_has_a_header_unique_ids_and_possibly_empty_arguments() {
    let cases = parse_cases(
        "id\texpect\targs\tfiles\nno-arguments\tsame\t\t\nconfig-missing\trefuse\t-config {dir}/Nope.cfg Ok.tla\t\n",
    )
    .expect("lista");
    assert_eq!(cases.len(), 2);
    assert!(cases[0].args.is_empty());
    assert_eq!(cases[0].expect, Expect::Same);
    assert_eq!(cases[1].expect, Expect::Refuse);
    let dir = Path::new("/work/c");
    assert_eq!(
        cases[1].expanded_args(dir),
        ["-config", "/work/c/Nope.cfg", "Ok.tla"]
    );
    assert!(parse_cases("sem cabeçalho\n").is_err());
    assert!(parse_cases("id\texpect\targs\tfiles\na\tsame\t\t\na\tsame\t\t\n").is_err());
    assert!(parse_cases("id\texpect\targs\tfiles\nid inválido\tsame\t\t\n").is_err());
    assert!(
        parse_cases("id\texpect\targs\tfiles\na\tmaybe\t\t\n").is_err(),
        "expectativa desconhecida"
    );
}

#[test]
fn each_case_runs_twice_in_fresh_folders_and_the_manifest_hashes_the_canonical_text() {
    let cases = parse_cases("id\texpect\targs\tfiles\nb\tsame\t-help\t\na\tsame\tOk.tla\t\n")
        .expect("lista");
    let report = run_cases(
        &cases,
        Path::new("/fixtures"),
        Path::new("/work"),
        &FakeStager,
        &runner(false, RunStatus::Exited(1)),
        &FakeDigest,
    )
    .expect("rodar");
    let ids: Vec<&str> = report.outputs.iter().map(|(id, _)| id.as_str()).collect();
    assert_eq!(ids, ["a", "b"], "em ordem de id");
    assert!(report.outputs[0].1.contains("args Ok.tla em <SPECDIR> #0"));
    assert!(report.outputs[0].1.ends_with("status exit:1\n"));
    assert!(report.manifest.starts_with("id\tlines\tsha256\na\t2\tsha:"));
    assert!(describe(&report).contains("a: exit:1"));
}

#[test]
fn same_cases_are_compared_whole_and_refuse_cases_by_the_refusal() {
    let cases = parse_cases("id\texpect\targs\tfiles\na\tsame\t-help\t\nb\trefuse\t-workers 2\t\n")
        .expect("lista");
    let sha_of = |text: &str| format!("sha:{}", text.len());
    let canonical = "args -help em <SPECDIR> #0\nstatus exit:1\n";
    let manifest = BTreeMap::from([(
        "a".to_string(),
        ManifestRow {
            lines: 2,
            sha256: sha_of(canonical),
        },
    )]);
    struct Router;
    impl CommandRunner for Router {
        fn run(&self, args: &[String], dir: &Path) -> Result<RawRun> {
            let refused = args.first().map(String::as_str) == Some("-workers");
            Ok(RawRun {
                status: RunStatus::Exited(if refused { 2 } else { 1 }),
                stdout: if refused {
                    Vec::new()
                } else {
                    format!("args {} em {} #0\n", args.join(" "), dir.display()).into_bytes()
                },
                stderr: if refused {
                    b"Error: not supported\n".to_vec()
                } else {
                    Vec::new()
                },
                elapsed: Duration::from_millis(1),
            })
        }
    }
    let check = check_cases(
        &cases,
        Path::new("/fixtures"),
        Path::new("/work"),
        &FakeStager,
        &Router,
        &FakeDigest,
        &UsageGround {
            manifest: &manifest,
            expected_texts: &BTreeMap::new(),
            help: None,
        },
    )
    .expect("conferir");
    assert_eq!(check.equal, ["a"]);
    assert_eq!(check.refused, ["b"]);
    assert!(check.different.is_empty() && check.refusal_violations.is_empty());
    assert!(describe_check(&check).contains("iguais 1 | diferentes 0 | recusados 1"));
}

#[test]
fn agent_help_cases_are_checked_against_the_sealed_texts_and_not_against_the_jar() {
    let source = "@topic general\nhello\n@topic -x\nx text\n";
    let help = HelpGround {
        source: source.to_string(),
        manifest: help_seal::seal(source).expect("selar"),
    };
    let general = help_seal::verified(&help)
        .expect("conferido")
        .seal("general")
        .expect("selo")
        .expect("tópico")
        .output("tlc-rs 0.1.0");
    struct Printer(String);
    impl CommandRunner for Printer {
        fn run(&self, _: &[String], _: &Path) -> Result<RawRun> {
            Ok(RawRun {
                status: RunStatus::Exited(0),
                stdout: self.0.clone().into_bytes(),
                stderr: Vec::new(),
                elapsed: Duration::from_millis(1),
            })
        }
    }
    let cases =
        parse_cases("id\texpect\targs\tfiles\na\tagent-help\t-h\t\nb\tagent-help\t-x -help\t\n")
            .expect("lista");
    assert_eq!(cases[0].expect, Expect::AgentHelp);
    let manifest = BTreeMap::new();
    let expected = BTreeMap::new();
    let ground = |help| UsageGround {
        manifest: &manifest,
        expected_texts: &expected,
        help,
    };
    let check = check_cases(
        &cases,
        Path::new("/fixtures"),
        Path::new("/work"),
        &FakeStager,
        &Printer(general),
        &FakeDigest,
        &ground(Some(&help)),
    )
    .expect("conferir");
    assert_eq!(check.agent_help, ["a"], "o geral bate com o texto selado");
    assert_eq!(
        check.agent_help_problems.len(),
        1,
        "o tópico -x imprimiu o geral"
    );
    assert_eq!(check.agent_help_problems[0].0, "b");
    assert!(check.equal.is_empty() && check.different.is_empty());
    assert!(describe_check(&check).contains("ajuda para agents 1 | ajuda com problema 1"));
    let missing = check_cases(
        &cases,
        Path::new("/fixtures"),
        Path::new("/work"),
        &FakeStager,
        &Printer(String::new()),
        &FakeDigest,
        &ground(None),
    );
    assert!(
        missing.is_err(),
        "sem os textos selados o caso não se confere"
    );
}

#[test]
fn a_case_that_does_not_repeat_or_does_not_finish_is_refused() {
    let cases = parse_cases("id\texpect\targs\tfiles\na\tsame\t-help\t\n").expect("lista");
    let run = |runner: &EchoRunner| {
        run_cases(
            &cases,
            Path::new("/fixtures"),
            Path::new("/work"),
            &FakeStager,
            runner,
            &FakeDigest,
        )
    };
    let flaky = run(&runner(true, RunStatus::Exited(0))).expect_err("instável");
    assert!(flaky.to_string().contains("não se repetem"), "{flaky}");
    assert!(flaky.to_string().contains(": a"), "diz qual caso: {flaky}");
    let hung = run(&runner(false, RunStatus::TimedOut)).expect_err("sem terminar");
    assert!(hung.to_string().contains("tem de terminar"), "{hung}");
}
