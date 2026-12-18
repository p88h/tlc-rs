//! O comando `doctor`: diz o que falta para as réguas rodarem e o comando exato que resolve cada
//! falta (card CD-TLARS-054). Só diagnostica: não baixa nada e não toca em nenhuma régua.
//!
//! Caminhos padrão, sem arquivo de configuração: o jar é procurado em `.refs/tla2tools.jar` (onde
//! o `fetch-oracle` grava); o corpus é o mesmo padrão de `oracle-run`; o binário é o release.

use std::path::PathBuf;

use super::fetch_oracle::DEFAULT_INTO;
use super::options::Options;
use super::DEFAULT_CORPUS;
use crate::app::doctor::{Doctor, DoctorRequest};
use crate::domain::errors::{Result, XtaskError};
use crate::domain::fetch_oracle::{BENCH_CORPUS_DIR, TLC18_JAR_FILE};
use crate::infra::fs_corpus::FsCorpus;
use crate::infra::fs_probe::FsProbe;
use crate::infra::java_version::PathJava;
use crate::infra::sha256::FsHasher;

pub(super) const DOCTOR_FLAGS: &[&str] = &["jar", "java", "corpus", "bench-corpus", "binary"];

/// Onde o `fetch-oracle` grava o jar pinado, e o unico lugar que o `doctor` procura sem `--jar`.
const DEFAULT_JAR: &str = ".refs/tla2tools.jar";
/// O segundo corpus, o das specs de `tlaplus/Examples`, que a `bench-check` mede: o mesmo
/// caminho que o `fetch-oracle` grava (a constante é do domínio, não uma cópia).
/// O binário medido pelas réguas; ausente, só avisa: as réguas que dependem dele avisam sozinhas.
const DEFAULT_BINARY: &str = "target/release/tlc-rs";

pub(super) fn doctor(options: &Options) -> Result<()> {
    let request = DoctorRequest {
        java: options.get("java").unwrap_or("java").to_string(),
        jar_candidates: jar_candidates(options.get("jar")),
        corpus: options.path_or("corpus", DEFAULT_CORPUS),
        bench_corpus: options.path_or("bench-corpus", BENCH_CORPUS_DIR),
        binary: options.path_or("binary", DEFAULT_BINARY),
        tlc18_jar: tlc18_jar(),
    };
    let doctor = Doctor {
        hasher: &FsHasher,
        files: &FsProbe,
        java: &PathJava,
        corpus: &FsCorpus,
    };
    let report = doctor.diagnose(&request);
    print!("{}", report.text());
    if report.ok() {
        return Ok(());
    }
    let names: Vec<&str> = report.missing().iter().map(|item| item.name).collect();
    Err(XtaskError::Doctor(format!(
        "falta {}; o remédio de cada item está acima",
        names.join(", ")
    )))
}

fn tlc18_jar() -> PathBuf {
    PathBuf::from(DEFAULT_INTO).join(TLC18_JAR_FILE)
}

/// Com `--jar` é só o caminho dado; sem ele, os lugares padrão, na ordem em que são procurados.
fn jar_candidates(given: Option<&str>) -> Vec<PathBuf> {
    if let Some(jar) = given {
        return vec![PathBuf::from(jar)];
    }
    vec![PathBuf::from(DEFAULT_JAR)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_explicit_jar_is_the_only_candidate() {
        assert_eq!(
            jar_candidates(Some("/tmp/nota.txt")),
            vec![PathBuf::from("/tmp/nota.txt")]
        );
    }

    #[test]
    fn without_the_option_the_only_candidate_is_the_one_fetch_oracle_writes() {
        assert_eq!(
            jar_candidates(None),
            vec![PathBuf::from(".refs/tla2tools.jar")]
        );
    }

    #[test]
    fn the_default_tlc18_jar_is_the_one_fetch_oracle_with_tlc18_writes() {
        assert_eq!(tlc18_jar(), PathBuf::from(".refs/tla2tools-1.8.0.jar"));
        assert_ne!(tlc18_jar(), PathBuf::from(DEFAULT_JAR));
    }

    #[test]
    fn the_default_jar_is_the_one_the_fetch_oracle_will_write() {
        assert!(DEFAULT_JAR.starts_with(".refs/"));
        assert!(DEFAULT_BINARY.contains("release"));
    }
}
