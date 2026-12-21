//! O comando `liveness-check`: roda o jar pinado e o binário novo sobre as specs de liveness do
//! censo, cada um no seu sandbox, e compara a saída normalizada inteira e o término
//! (card CD-TLARS-009, cardtask T07).

use std::fs;
use std::path::Path;
use std::time::Duration;

use super::options::{canonical, positive, usage, Options};
use super::{DEFAULT_CORPUS, DEFAULT_OUT};
use crate::app::cli_check::parse_labels;
use crate::app::jar::verify_pinned_jar;
use crate::app::liveness_check::{
    absent_from, describe, parse_fps, unmeasured, LivenessChecker, DEFAULT_FPS,
};
use crate::app::selection::select;
use crate::domain::errors::{Result, XtaskError};
use crate::domain::ports::CorpusSource;
use crate::infra::fs_corpus::FsCorpus;
use crate::infra::fs_sandbox::FsSandboxer;
use crate::infra::program_runner::ProgramRunner;
use crate::infra::sha256::FsHasher;

pub(super) const LIVENESS_CHECK_FLAGS: &[&str] = &[
    "jar",
    "java",
    "binary",
    "corpus",
    "census",
    "exclusions",
    "lncheck",
    "work",
    "timeout-secs",
    "filter",
    "limit",
    "fps",
];

const DEFAULT_CENSUS: &str = "golden/check-census.tsv";
const DEFAULT_EXCLUSIONS: &str = "golden/liveness-excluded.tsv";
const DEFAULT_TIMEOUT_SECS: u64 = 300;

pub(super) fn liveness_check(options: &Options) -> Result<()> {
    let jar = canonical(Path::new(options.required("jar")?))?;
    verify_pinned_jar(&FsHasher, &jar)?;
    let binary = canonical(Path::new(options.required("binary")?))?;
    let java = options.get("java").unwrap_or("java");
    let timeout = Duration::from_secs(positive(
        "timeout-secs",
        options.number("timeout-secs")?,
        DEFAULT_TIMEOUT_SECS,
    )?);
    let work = options.path_or("work", &format!("{DEFAULT_OUT}/liveness-check"));
    if work.exists() {
        return Err(usage(format!(
            "a pasta de trabalho {} já existe; apague-a ou use outra em --work",
            work.display()
        )));
    }
    fs::create_dir_all(&work)
        .map_err(|e| XtaskError::io(format!("criando {}", work.display()), e))?;
    let work = canonical(&work)?;
    let jar_runner = ProgramRunner::for_jar(java, &jar, timeout)?;
    let binary_runner = ProgramRunner::for_binary(&binary, timeout)?;
    let corpus_root = canonical(&options.path_or("corpus", DEFAULT_CORPUS))?;
    let census = parse_labels(&read(&options.path_or("census", DEFAULT_CENSUS))?);
    let exclusions = parse_labels(&read(&options.path_or("exclusions", DEFAULT_EXCLUSIONS))?);
    let fps = match options.get("fps") {
        None => DEFAULT_FPS.to_vec(),
        Some(text) => parse_fps(text).map_err(|e| usage(e.to_string()))?,
    };
    let discovered = FsCorpus.discover(&corpus_root)?.cases;
    let absent = absent_from(&census, &discovered);
    let limit = options.number("limit")?;
    let filtered = options.get("filter").is_some() || limit.is_some();
    let cases = select(discovered, options.get("filter"), limit);
    let sandboxer = FsSandboxer::new(work);
    let lncheck = match options.get("lncheck") {
        None => "final",
        Some("final") => "final",
        Some("default") => "",
        Some(other) => {
            return Err(usage(format!(
                "--lncheck desconhecido: {other} (use final, que mede o verificador sem depender \
                 do tempo, ou default, que imita a chamada do ASB sem a opção)"
            )))
        }
    };
    let checker = LivenessChecker {
        sandboxer: &sandboxer,
        jar: &jar_runner,
        binary: &binary_runner,
        lncheck: if lncheck.is_empty() {
            None
        } else {
            Some(lncheck)
        },
        fps: &fps,
    };
    let verbose = std::env::var_os("TLARS_PROGRESS").is_some();
    let mut progress = |id: &str| {
        if verbose {
            eprintln!("{id}");
        }
    };
    let mut report = checker.check(&cases, &census, &exclusions, &mut progress)?;
    report.absent = absent;
    println!("{}", describe(&report));
    if !report.different.is_empty() || !report.incomplete.is_empty() || !report.stale.is_empty() {
        return Err(XtaskError::Process(format!(
            "o binário difere do jar em {} spec(s) de liveness, não termina em {} e tem {} exclusão(ões) vencida(s); veja acima",
            report.different.len(),
            report.incomplete.len(),
            report.stale.len()
        )));
    }
    match unmeasured(&report, filtered) {
        Some(message) => Err(XtaskError::Process(message)),
        None => Ok(()),
    }
}

fn read(path: &Path) -> Result<String> {
    fs::read_to_string(path).map_err(|e| XtaskError::io(format!("lendo {}", path.display()), e))
}
