//! O comando `fetch-oracle` (card CD-TLARS-054-T02): obtém o jar pinado e o corpus no commit
//! fixado, conferindo o SHA-256 e o HEAD antes de renomear, e não baixa de novo o que já está no
//! lugar. É o remédio que o `doctor` aponta quando falta o oráculo.

use super::options::{usage, Options};
use crate::app::fetch_oracle::{FetchOracle, FetchRequest};
use crate::domain::errors::Result;
use crate::domain::fetch_oracle::BENCH_CORPUS_DIR;
use crate::infra::fs_fetch::FsFetchStore;
use crate::infra::process_fetch::ShellFetcher;
use crate::infra::sha256::FsHasher;

pub(super) const FETCH_ORACLE_FLAGS: &[&str] = &["into", "bench-into"];
pub(super) const TLC18_SWITCH: &str = "--with-tlc18";

/// O destino padrão do jar e do primeiro corpus: a pasta ignorada pelo git onde o `doctor`
/// procura os dois artefatos.
pub(super) const DEFAULT_INTO: &str = ".refs";

pub(super) fn fetch_oracle(args: impl Iterator<Item = String>) -> Result<()> {
    let (with_tlc18, rest) = take_switch(args, TLC18_SWITCH)?;
    let options = Options::parse(rest.into_iter(), FETCH_ORACLE_FLAGS)?;
    let request = FetchRequest {
        into: options.path_or("into", DEFAULT_INTO),
        bench_into: options.path_or("bench-into", BENCH_CORPUS_DIR),
    };
    let oracle = FetchOracle {
        fetcher: &ShellFetcher::default(),
        store: &FsFetchStore,
        hasher: &FsHasher,
    };
    let report = if with_tlc18 {
        oracle.fetch_with_tlc18(&request)
    } else {
        oracle.fetch(&request)
    };
    print!("{}", report.text());
    report.into_result()
}

fn take_switch(args: impl Iterator<Item = String>, switch: &str) -> Result<(bool, Vec<String>)> {
    let (found, rest): (Vec<String>, Vec<String>) = args.partition(|arg| arg == switch);
    if found.len() > 1 {
        return Err(usage(format!("{switch} foi repetida")));
    }
    Ok((found.len() == 1, rest))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::domain::fetch_oracle::{CORPUS_DIR, JAR_FILE};

    #[test]
    fn the_default_destination_is_where_the_doctor_looks_for_the_jar() {
        let default = PathBuf::from(DEFAULT_INTO);
        assert_eq!(default.join(JAR_FILE), PathBuf::from(".refs/tla2tools.jar"));
        assert_eq!(
            default.join(CORPUS_DIR),
            PathBuf::from(".refs/tlaplus-v1.7.4")
        );
    }

    fn args(list: &[&str]) -> impl Iterator<Item = String> {
        list.iter()
            .map(|arg| arg.to_string())
            .collect::<Vec<_>>()
            .into_iter()
    }

    #[test]
    fn the_tlc18_switch_takes_no_value_and_leaves_the_other_options_in_order() {
        let (on, rest) = take_switch(
            args(&["--into", "/t", TLC18_SWITCH, "--bench-into", "/b"]),
            TLC18_SWITCH,
        )
        .expect("a flag é aceita");
        assert!(on);
        assert_eq!(rest, vec!["--into", "/t", "--bench-into", "/b"]);
        let options = Options::parse(rest.into_iter(), FETCH_ORACLE_FLAGS).expect("parse");
        assert_eq!(options.path_or("into", DEFAULT_INTO), PathBuf::from("/t"));
    }

    #[test]
    fn without_the_switch_the_arguments_are_untouched_and_a_repeat_is_refused() {
        let (on, rest) = take_switch(args(&["--into", "/t"]), TLC18_SWITCH).expect("sem flag");
        assert!(!on);
        assert_eq!(rest, vec!["--into", "/t"]);
        let error =
            take_switch(args(&[TLC18_SWITCH, TLC18_SWITCH]), TLC18_SWITCH).expect_err("repetida");
        assert_eq!(error.exit_code(), 2);
        assert!(Options::parse(args(&[TLC18_SWITCH]), FETCH_ORACLE_FLAGS).is_err());
    }

    #[test]
    fn the_bench_default_is_the_path_bench_check_and_the_doctor_use() {
        assert_eq!(
            PathBuf::from(BENCH_CORPUS_DIR),
            PathBuf::from("benchmark/tlaplus-examples")
        );
        assert!(
            FETCH_ORACLE_FLAGS.contains(&"bench-into"),
            "o destino do segundo corpus é configurável"
        );
    }
}
