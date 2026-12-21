//! Régua da liveness: roda o jar pinado e o binário novo sobre a mesma spec, cada um no seu
//! sandbox, com a mesma chamada determinística (`-workers 1 -fp 0 -seed 1 -lncheck final`), e
//! compara a saída normalizada inteira e o término (card CD-TLARS-009, cardtask T07).
//!
//! Só entram os pares que o censo classifica como liveness. A comparação é viva (as duas vias
//! rodam agora), então não depende de um golden que possa envelhecer; a única coisa que precisa
//! estar certa é a chamada, que é a mesma dos outros regueses.

use std::collections::BTreeMap;
use std::path::Path;

use crate::app::cli_check::first_difference;
use crate::domain::cli_census::canonical_text;
use crate::domain::errors::{Result, XtaskError};
use crate::domain::ports::{CommandRunner, Sandboxer};
use crate::domain::run::RunStatus;
use crate::domain::search_summary::{summarize, SearchSummary};
use crate::domain::spec_case::SpecCase;

/// A classe do censo cujos pares esta régua mede.
pub const LIVENESS_CLASS: &str = "excluded:liveness-violation";

/// O que a régua viu em cada par.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct LivenessReport {
    /// Pares com a mesma saída normalizada e o mesmo término nas duas vias.
    pub equal: Vec<String>,
    /// Pares com saída diferente: o id e a primeira linha diferente.
    pub different: Vec<(String, String)>,
    /// Pares em que alguma das vias não terminou (timeout ou sinal): nunca contam como iguais.
    pub incomplete: Vec<(String, String)>,
    /// Pares do corpus que não são desta classe e ficaram de fora.
    pub skipped: usize,
    /// Pares da classe com exclusão declarada (id + motivo), fora da comparação.
    pub excluded: Vec<(String, String)>,
    pub absent: Vec<String>,
    pub stale: Vec<String>,
}

struct Side {
    status: RunStatus,
    text: String,
    totals: SearchSummary,
}

pub struct LivenessChecker<'a> {
    pub sandboxer: &'a dyn Sandboxer,
    pub jar: &'a dyn CommandRunner,
    pub binary: &'a dyn CommandRunner,
    /// `None` imita a chamada do ASB (sem `-lncheck`, a checagem periódica do padrão);
    /// `Some("final")` mede o verificador sem depender do tempo.
    pub lncheck: Option<&'a str>,
    pub fps: &'a [u32],
}

pub const DEFAULT_FPS: &[u32] = &[0, 3, 12, 46];

pub fn case_label(id: &str, fp: u32) -> String {
    if fp == 0 {
        id.to_string()
    } else {
        format!("{id}@fp{fp}")
    }
}

pub fn parse_fps(text: &str) -> Result<Vec<u32>> {
    let mut fps: Vec<u32> = Vec::new();
    for part in text.split(',') {
        let fp: u32 = part.trim().parse().map_err(|_| {
            XtaskError::Corpus(format!(
                "--fps espera índices de 0 a 130 separados por vírgula; recebeu {part:?}"
            ))
        })?;
        if fp > 130 {
            return Err(XtaskError::Corpus(format!(
                "--fps: o índice {fp} passa de 130, o último polinômio do FP64"
            )));
        }
        if !fps.contains(&fp) {
            fps.push(fp);
        }
    }
    Ok(fps)
}

pub fn absent_from(census: &BTreeMap<String, String>, discovered: &[SpecCase]) -> Vec<String> {
    census
        .iter()
        .filter(|(id, class)| {
            class.as_str() == LIVENESS_CLASS && !discovered.iter().any(|case| &case.id == *id)
        })
        .map(|(id, _)| id.clone())
        .collect()
}

impl LivenessChecker<'_> {
    /// Mede cada par da classe de liveness: jar no sandbox 1, binário no sandbox 2.
    pub fn check(
        &self,
        cases: &[SpecCase],
        census: &BTreeMap<String, String>,
        exclusions: &BTreeMap<String, String>,
        progress: &mut dyn FnMut(&str),
    ) -> Result<LivenessReport> {
        let mut report = LivenessReport::default();
        for case in cases {
            if census.get(&case.id).map(String::as_str) != Some(LIVENESS_CLASS) {
                report.skipped += 1;
                continue;
            }
            if let Some(reason) = exclusions.get(&case.id) {
                report.excluded.push((case.id.clone(), reason.clone()));
                continue;
            }
            for (index, &fp) in self.fps.iter().enumerate() {
                let label = case_label(&case.id, fp);
                let gap = exclusions.get(&format!("{}@fp{fp}", case.id));
                progress(&label);
                let attempt = 2 * index as u32;
                let jar = self.run_side(self.jar, case, fp, attempt + 1)?;
                let binary = self.run_side(self.binary, case, fp, attempt + 2)?;
                record(&mut report, label, &jar, &binary, gap);
            }
        }
        Ok(report)
    }

    /// Uma via: sandbox próprio, a chamada determinística da régua, o texto canônico.
    fn run_side(
        &self,
        runner: &dyn CommandRunner,
        case: &SpecCase,
        fp: u32,
        attempt: u32,
    ) -> Result<Side> {
        let sandbox = self.sandboxer.stage(case, attempt)?;
        let args = run_args(case, &sandbox.dir, &sandbox.metadir, self.lncheck, fp)?;
        let raw = runner.run(&args, &sandbox.dir)?;
        let stdout = String::from_utf8_lossy(&raw.stdout);
        let dir = sandbox.dir.display().to_string();
        let text = canonical_text(
            &raw.status,
            &stdout,
            &String::from_utf8_lossy(&raw.stderr),
            &dir,
        );
        let totals = SearchSummary {
            trace: Vec::new(),
            ..summarize(&raw.status, &stdout, &dir)
        };
        Ok(Side {
            status: raw.status,
            text,
            totals,
        })
    }
}

fn record(
    report: &mut LivenessReport,
    label: String,
    jar: &Side,
    binary: &Side,
    gap: Option<&String>,
) {
    if !matches!(
        (&jar.status, &binary.status),
        (RunStatus::Exited(_), RunStatus::Exited(_))
    ) {
        let detail = format!(
            "jar {} e binário {}",
            jar.status.label(),
            binary.status.label()
        );
        report.incomplete.push((label, detail));
        return;
    }
    match gap {
        None if jar.text == binary.text => report.equal.push(label),
        None => {
            let detail = first_difference(&jar.text, &binary.text);
            report.different.push((label, detail));
        }
        Some(_) if jar.text == binary.text => report.stale.push(label),
        Some(reason) if jar.totals == binary.totals => {
            report.excluded.push((label, reason.clone()))
        }
        Some(_) => {
            let detail = first_difference(&jar.totals.render(), &binary.totals.render());
            report.different.push((label, detail));
        }
    }
}

pub fn unmeasured(report: &LivenessReport, filtered: bool) -> Option<String> {
    if !report.absent.is_empty() {
        return Some(format!(
            "{} spec(s) de liveness do censo fora do corpus; veja acima",
            report.absent.len()
        ));
    }
    if !filtered && report.equal.is_empty() {
        return Some(
            "nenhuma spec de liveness igual: o corpus está vazio ou incompleto".to_string(),
        );
    }
    None
}

/// A chamada da régua de liveness, idêntica à do `cli-check` mais com `-lncheck final`: a
/// checagem periódica depende do tempo e não serve para comparar duas execuções.
pub fn run_args(
    case: &SpecCase,
    dir: &Path,
    metadir: &Path,
    lncheck: Option<&str>,
    fp: u32,
) -> Result<Vec<String>> {
    if case.cfg.is_empty() {
        return Err(XtaskError::Corpus(format!(
            "o caso {} não tem .cfg: a régua de liveness precisa do par spec e configuração",
            case.id
        )));
    }
    let mut args: Vec<String> = vec![
        "-workers".to_string(),
        "1".into(),
        "-fp".into(),
        fp.to_string(),
        "-seed".into(),
        "1".into(),
    ];
    if let Some(mode) = lncheck {
        args.push("-lncheck".into());
        args.push(mode.into());
    }
    args.push("-metadir".into());
    args.push(metadir.display().to_string());
    args.push("-config".into());
    args.push(dir.join(&case.cfg).display().to_string());
    args.push(case.tla.clone());
    Ok(args)
}

/// O resumo para o terminal.
pub fn describe(report: &LivenessReport) -> String {
    let mut lines = vec![format!(
        "Liveness: iguais {} | diferentes {} | incompletos {} | excluídos {} | exclusões vencidas {} | ausentes do corpus {} | fora da classe {}",
        report.equal.len(),
        report.different.len(),
        report.incomplete.len(),
        report.excluded.len(),
        report.stale.len(),
        report.absent.len(),
        report.skipped
    )];
    for (id, detail) in &report.different {
        lines.push(format!("- {id}: {detail}"));
    }
    for (id, detail) in &report.incomplete {
        lines.push(format!("! {id}: execução incompleta ({detail})"));
    }
    for (id, reason) in &report.excluded {
        lines.push(format!("~ {id}: excluído ({reason})"));
    }
    for id in &report.stale {
        lines.push(format!(
            "x {id}: exclusão vencida (o traço já é igual ao do jar); apague a linha"
        ));
    }
    for id in &report.absent {
        lines.push(format!(
            "? {id}: no censo, mas fora do corpus (corpus parcial?)"
        ));
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests;
