use std::collections::BTreeMap;
use std::path::Path;

use crate::app::cli_check::first_difference;
use crate::domain::errors::{Result, XtaskError};
use crate::domain::ports::{CommandRunner, FixtureStager, TextDigest};
use crate::domain::run::RunStatus;
use crate::domain::tlc18::canonical_text_tlc18;

pub const CASES_HEADER: &str = "id\tspec\tcfg\targs";
pub const KNOWN_HEADER: &str = "id\treason\tsha256";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnownRow {
    pub reason: String,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tlc18Case {
    pub id: String,
    pub spec: String,
    pub cfg: String,
    pub args: Vec<String>,
}

impl Tlc18Case {
    pub fn command(&self) -> Vec<String> {
        let mut command = self.args.clone();
        if !self.cfg.is_empty() {
            command.push("-config".to_string());
            command.push(self.cfg.clone());
        }
        if !self.spec.is_empty() {
            command.push(self.spec.clone());
        }
        command
    }
}

fn corpus(message: String) -> XtaskError {
    XtaskError::Corpus(message)
}

fn data_lines<'a>(text: &'a str, header: &str, file: &str) -> Result<Vec<&'a str>> {
    let mut lines = text.lines();
    if lines.next() != Some(header) {
        return Err(corpus(format!(
            "{file} precisa começar com o cabeçalho {header:?}"
        )));
    }
    Ok(lines.filter(|line| !line.trim().is_empty()).collect())
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

fn simple_name(name: &str) -> bool {
    !name.contains('/') && !name.contains('\\') && name != "." && name != ".."
}

pub fn parse_cases(text: &str) -> Result<Vec<Tlc18Case>> {
    let mut cases: Vec<Tlc18Case> = Vec::new();
    for line in data_lines(text, CASES_HEADER, "cases.tsv")? {
        let mut columns = line.splitn(4, '\t');
        let id = columns.next().unwrap_or("").trim();
        let spec = columns.next().unwrap_or("").trim();
        let cfg = columns.next().unwrap_or("").trim();
        let args = columns.next().unwrap_or("");
        if !valid_id(id) {
            return Err(corpus(format!(
                "id de caso inválido (só letras, dígitos e hífen): {id:?}"
            )));
        }
        if cases.iter().any(|case| case.id == id) {
            return Err(corpus(format!("caso repetido: {id}")));
        }
        if !simple_name(spec) || !simple_name(cfg) {
            return Err(corpus(format!(
                "caso {id}: a spec e o cfg precisam ser nomes simples de arquivo"
            )));
        }
        cases.push(Tlc18Case {
            id: id.to_string(),
            spec: spec.to_string(),
            cfg: cfg.to_string(),
            args: args.split_whitespace().map(String::from).collect(),
        });
    }
    Ok(cases)
}

fn is_sha256(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

pub fn parse_known(text: &str) -> Result<BTreeMap<String, KnownRow>> {
    let mut known = BTreeMap::new();
    for line in data_lines(text, KNOWN_HEADER, "known.tsv")? {
        let columns: Vec<&str> = line.split('\t').map(str::trim).collect();
        let [id, reason, sha256] = columns[..] else {
            return Err(corpus(format!(
                "known.tsv: cada linha precisa de id, motivo e sha256, e veio {line:?}"
            )));
        };
        if !valid_id(id) || reason.is_empty() || !is_sha256(sha256) {
            return Err(corpus(format!(
                "known.tsv: cada linha precisa de um id válido, um motivo e um sha256 em hexadecimal minúsculo, e veio {line:?}"
            )));
        }
        let row = KnownRow {
            reason: reason.to_string(),
            sha256: sha256.to_string(),
        };
        if known.insert(id.to_string(), row).is_some() {
            return Err(corpus(format!("known.tsv: caso repetido: {id}")));
        }
    }
    Ok(known)
}

pub fn run_case(
    case: &Tlc18Case,
    fixtures: &Path,
    work: &Path,
    attempt: u32,
    stager: &dyn FixtureStager,
    runner: &dyn CommandRunner,
) -> Result<(RunStatus, String)> {
    let dir = stager.stage(fixtures, work, &case.id, attempt)?;
    let raw = runner.run(&case.command(), &dir)?;
    let text = canonical_text_tlc18(
        &raw.status,
        &String::from_utf8_lossy(&raw.stdout),
        &String::from_utf8_lossy(&raw.stderr),
        &dir.display().to_string(),
    );
    Ok((raw.status, text))
}

pub fn record_cases(
    cases: &[Tlc18Case],
    fixtures: &Path,
    work: &Path,
    stager: &dyn FixtureStager,
    runner: &dyn CommandRunner,
) -> Result<Vec<(String, String)>> {
    let mut sorted: Vec<&Tlc18Case> = cases.iter().collect();
    sorted.sort_by(|a, b| a.id.cmp(&b.id));
    let mut outputs = Vec::new();
    let mut unstable = Vec::new();
    for case in sorted {
        let (status, first) = run_case(case, fixtures, work, 1, stager, runner)?;
        if matches!(status, RunStatus::TimedOut | RunStatus::Signaled) {
            return Err(XtaskError::Process(format!(
                "o caso {} terminou com {}: um caso do TLC 1.8 tem de terminar",
                case.id,
                status.label()
            )));
        }
        let (_, second) = run_case(case, fixtures, work, 2, stager, runner)?;
        if first != second {
            unstable.push(format!(
                "{} ({})",
                case.id,
                first_difference(&first, &second)
            ));
            continue;
        }
        outputs.push((case.id.clone(), first));
    }
    if !unstable.is_empty() {
        return Err(corpus(format!(
            "não se repetem (as duas execuções deram saídas diferentes), nenhum gabarito foi gravado: {}",
            unstable.join("; ")
        )));
    }
    Ok(outputs)
}

#[derive(Debug, Default)]
pub struct Tlc18Check {
    pub equal: Vec<String>,
    pub known: Vec<(String, String)>,
    pub changed: Vec<(String, String)>,
    pub new: Vec<(String, String)>,
    pub stale: Vec<(String, String)>,
    pub outputs: Vec<(String, String)>,
}

impl Tlc18Check {
    pub fn record(
        &mut self,
        id: &str,
        expected: &str,
        actual: &str,
        actual_sha256: &str,
        known: &BTreeMap<String, KnownRow>,
    ) {
        let id = id.to_string();
        match (expected == actual, known.get(&id)) {
            (true, None) => self.equal.push(id),
            (true, Some(row)) => self.stale.push((id, row.reason.clone())),
            (false, Some(row)) if row.sha256 == actual_sha256 => {
                self.known.push((id, row.reason.clone()))
            }
            (false, Some(_)) => self.changed.push((id, actual_sha256.to_string())),
            (false, None) => {
                let detail = first_difference(expected, actual);
                self.new.push((id, detail));
            }
        }
    }

    pub fn passes(&self) -> bool {
        self.new.is_empty() && self.stale.is_empty() && self.changed.is_empty()
    }
}

pub struct Tlc18Ground<'a> {
    pub expected: &'a BTreeMap<String, String>,
    pub known: &'a BTreeMap<String, KnownRow>,
    pub digest: &'a dyn TextDigest,
}

pub fn check_cases(
    cases: &[Tlc18Case],
    fixtures: &Path,
    work: &Path,
    stager: &dyn FixtureStager,
    runner: &dyn CommandRunner,
    ground: &Tlc18Ground<'_>,
) -> Result<Tlc18Check> {
    let orphans: Vec<&str> = ground
        .known
        .keys()
        .filter(|id| !cases.iter().any(|case| &case.id == *id))
        .map(String::as_str)
        .collect();
    if !orphans.is_empty() {
        return Err(corpus(format!(
            "known.tsv lista casos que não estão em cases.tsv: {}",
            orphans.join(", ")
        )));
    }
    let mut check = Tlc18Check::default();
    for case in cases {
        let expected = ground.expected.get(&case.id).ok_or_else(|| {
            corpus(format!(
                "o caso {} não tem gabarito; rode tlc18-oracle",
                case.id
            ))
        })?;
        let (status, actual) = run_case(case, fixtures, work, 1, stager, runner)?;
        if matches!(status, RunStatus::TimedOut | RunStatus::Signaled) {
            return Err(XtaskError::Process(format!(
                "o caso {} terminou com {} no tlc-rs: um caso do TLC 1.8 tem de terminar, mesmo em known.tsv",
                case.id,
                status.label()
            )));
        }
        let sha256 = ground.digest.sha256_hex_of_text(&actual);
        check.record(&case.id, expected, &actual, &sha256, ground.known);
        check.outputs.push((case.id.clone(), actual));
    }
    Ok(check)
}

pub fn describe_check(check: &Tlc18Check) -> String {
    let mut lines = vec![format!(
        "Casos TLC 1.8 conferidos: equal {} | known {} | changed {} | new {} | stale {}",
        check.equal.len(),
        check.known.len(),
        check.changed.len(),
        check.new.len(),
        check.stale.len()
    )];
    for (id, detail) in &check.new {
        lines.push(format!("- {id}: diferença nova: {detail}"));
    }
    for (id, sha256) in &check.changed {
        lines.push(format!(
            "! {id}: está em known.tsv, mas o texto do tlc-rs mudou (sha256 {sha256}); confira com --outputs e atualize a linha"
        ));
    }
    for (id, reason) in &check.stale {
        lines.push(format!(
            "~ {id}: igual agora, mas known.tsv o lista ({reason}); remova a linha"
        ));
    }
    for (id, reason) in &check.known {
        lines.push(format!("  {id}: known: {reason}"));
    }
    lines.join("\n")
}

pub fn describe_record(outputs: &[(String, String)]) -> String {
    let mut lines = vec![format!("Casos TLC 1.8 gravados: {}", outputs.len())];
    for (id, text) in outputs {
        let status = text
            .lines()
            .last()
            .and_then(|line| line.strip_prefix("status "))
            .unwrap_or("?");
        lines.push(format!("  {id}: {status}"));
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests;
