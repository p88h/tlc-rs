use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::options::{canonical, positive, usage, Options};
use crate::app::jar::verify_tlc18_jar;
use crate::app::tlc18::{
    check_cases, describe_check, describe_record, parse_cases, parse_known, record_cases,
    Tlc18Case, Tlc18Ground,
};
use crate::domain::errors::{Result, XtaskError};
use crate::infra::fs_fixtures::FsFixtures;
use crate::infra::program_runner::ProgramRunner;
use crate::infra::sha256::{FsHasher, Sha256Text};

pub(super) const TLC18_ORACLE_FLAGS: &[&str] =
    &["jar", "java", "fixtures", "work", "out", "timeout-secs"];
pub(super) const TLC18_CHECK_FLAGS: &[&str] =
    &["binary", "fixtures", "work", "timeout-secs", "outputs"];

const DEFAULT_FIXTURES: &str = "xtask/tlc18-fixtures";
const DEFAULT_ORACLE_WORK: &str = ".oracle-out/tlc18-oracle";
const DEFAULT_CHECK_WORK: &str = ".oracle-out/tlc18-check";
const DEFAULT_TIMEOUT_SECS: u64 = 60;
const CASES_FILE: &str = "cases.tsv";
const KNOWN_FILE: &str = "known.tsv";
const EXPECTED_DIR: &str = "expected";

fn expected_name(id: &str) -> String {
    format!("{id}.out")
}

pub(super) fn tlc18_oracle(options: &Options) -> Result<()> {
    let jar = canonical(Path::new(options.required("jar")?))?;
    verify_tlc18_jar(&FsHasher, &jar)?;
    let fixtures = canonical(&options.path_or("fixtures", DEFAULT_FIXTURES))?;
    let cases = load_cases(&fixtures)?;
    let work = fresh_work(options, DEFAULT_ORACLE_WORK)?;
    let runner = ProgramRunner::for_jar(
        options.get("java").unwrap_or("java"),
        &jar,
        timeout(options)?,
    )?;
    let outputs = record_cases(&cases, &fixtures, &work, &FsFixtures, &runner)?;
    let out = options
        .get("out")
        .map(PathBuf::from)
        .unwrap_or_else(|| fixtures.clone())
        .join(EXPECTED_DIR);
    for (id, text) in &outputs {
        write(&out.join(expected_name(id)), text)?;
    }
    println!("{}", describe_record(&outputs));
    println!("{} gabaritos gravados em {}", outputs.len(), out.display());
    Ok(())
}

pub(super) fn tlc18_check(options: &Options) -> Result<()> {
    let binary = canonical(Path::new(options.required("binary")?))?;
    let fixtures = canonical(&options.path_or("fixtures", DEFAULT_FIXTURES))?;
    let cases = load_cases(&fixtures)?;
    let known = parse_known(&read(&fixtures.join(KNOWN_FILE))?)?;
    let expected = load_expected(&fixtures, &cases)?;
    let work = fresh_work(options, DEFAULT_CHECK_WORK)?;
    let runner = ProgramRunner::for_binary(&binary, timeout(options)?)?;
    let check = check_cases(
        &cases,
        &fixtures,
        &work,
        &FsFixtures,
        &runner,
        &Tlc18Ground {
            expected: &expected,
            known: &known,
            digest: &Sha256Text,
        },
    )?;
    if let Some(dir) = options.get("outputs") {
        for (id, text) in &check.outputs {
            write(&Path::new(dir).join(expected_name(id)), text)?;
        }
    }
    println!("{}", describe_check(&check));
    if !check.passes() {
        return Err(XtaskError::Process(format!(
            "a régua TLC 1.8 achou {} diferença(s) nova(s), {} caso(s) de known.tsv com texto mudado e {} linha(s) velha(s) em known.tsv; veja acima",
            check.new.len(),
            check.changed.len(),
            check.stale.len()
        )));
    }
    Ok(())
}

fn load_cases(fixtures: &Path) -> Result<Vec<Tlc18Case>> {
    parse_cases(&read(&fixtures.join(CASES_FILE))?)
}

fn load_expected(fixtures: &Path, cases: &[Tlc18Case]) -> Result<BTreeMap<String, String>> {
    let mut expected = BTreeMap::new();
    for case in cases {
        let path = fixtures.join(EXPECTED_DIR).join(expected_name(&case.id));
        if path.exists() {
            expected.insert(case.id.clone(), read(&path)?);
        }
    }
    Ok(expected)
}

fn timeout(options: &Options) -> Result<Duration> {
    Ok(Duration::from_secs(positive(
        "timeout-secs",
        options.number("timeout-secs")?,
        DEFAULT_TIMEOUT_SECS,
    )?))
}

fn fresh_work(options: &Options, default: &str) -> Result<PathBuf> {
    let work = options.path_or("work", default);
    if work.exists() {
        return Err(usage(format!(
            "a pasta de trabalho {} já existe; apague-a ou dê outra com --work",
            work.display()
        )));
    }
    fs::create_dir_all(&work)
        .map_err(|e| XtaskError::io(format!("criando {}", work.display()), e))?;
    canonical(&work)
}

fn read(path: &Path) -> Result<String> {
    fs::read_to_string(path).map_err(|e| XtaskError::io(format!("lendo {}", path.display()), e))
}

fn write(path: &Path, text: &str) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| XtaskError::io(format!("criando {}", parent.display()), e))?;
    }
    fs::write(path, text).map_err(|e| XtaskError::io(format!("gravando {}", path.display()), e))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::domain::run::PINNED_TLC18_JAR_SHA256;

    fn committed() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tlc18-fixtures")
    }

    fn parse(args: &[&str], flags: &[&str]) -> Options {
        Options::parse(args.iter().map(|a| a.to_string()), flags).expect("parse")
    }

    #[test]
    fn the_committed_cases_expected_texts_and_ledger_agree() {
        let dir = committed();
        let cases = load_cases(&dir).expect("cases");
        let ids: BTreeSet<String> = cases.iter().map(|c| c.id.clone()).collect();
        let expected = load_expected(&dir, &cases).expect("expected");
        assert_eq!(expected.keys().cloned().collect::<BTreeSet<_>>(), ids);
        let files: BTreeSet<String> = fs::read_dir(dir.join(EXPECTED_DIR))
            .expect("expected folder")
            .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
            .collect();
        let names: BTreeSet<String> = ids.iter().map(|id| expected_name(id)).collect();
        assert_eq!(files, names, "one expected text for each case, no more");
        for (id, text) in &expected {
            assert!(
                text.lines()
                    .last()
                    .is_some_and(|l| l.starts_with("status ")),
                "{id}: no end line"
            );
            assert!(
                text.lines()
                    .filter(|l| l.starts_with("TLC2 Version "))
                    .all(|l| l == crate::domain::tlc18::VERSION_MASK),
                "{id}: the banner is not masked"
            );
        }
        let known = parse_known(&read(&dir.join(KNOWN_FILE)).expect("ledger")).expect("ledger");
        assert!(known.keys().all(|id| ids.contains(id)), "{known:?}");
        for case in &cases {
            for name in [&case.spec, &case.cfg] {
                let exists = name.is_empty() || dir.join(name).is_file();
                assert!(exists || case.id == "spec-missing", "{}: {name}", case.id);
            }
        }
    }

    #[test]
    fn the_oracle_refuses_a_jar_that_is_not_the_18_pin_before_it_runs() {
        let root = crate::infra::scratch_dir("tlc18-oracle-pin");
        let jar = root.join("tla2tools-1.8.0.jar");
        fs::write(&jar, "not the jar").expect("jar");
        let work = root.join("work");
        let options = parse(
            &[
                "--jar",
                jar.to_str().unwrap(),
                "--work",
                work.to_str().unwrap(),
                "--java",
                "/nowhere/java",
            ],
            TLC18_ORACLE_FLAGS,
        );
        let error = tlc18_oracle(&options).expect_err("wrong jar");
        assert!(
            error.to_string().contains(PINNED_TLC18_JAR_SHA256),
            "{error}"
        );
        assert!(!work.exists(), "nothing runs before the pin check");
    }

    #[test]
    fn a_missing_binary_or_jar_is_a_usage_error() {
        let error = tlc18_check(&parse(&[], TLC18_CHECK_FLAGS)).expect_err("binary");
        assert_eq!(error.exit_code(), 2);
        let error = tlc18_oracle(&parse(&[], TLC18_ORACLE_FLAGS)).expect_err("jar");
        assert_eq!(error.exit_code(), 2);
    }
}
