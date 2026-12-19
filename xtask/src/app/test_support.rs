//! Dublês das portas, compartilhados pelos testes dos casos de uso.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::app::build_report::{Report, SpecReport};
use crate::domain::errors::Result;
use crate::domain::ports::{
    ArtifactStore, CommandRunner, CorpusSource, DiskProbe, FileHasher, FixtureStager, Sandboxer,
    SpecRunner, TextReader,
};
use crate::domain::run::{RawRun, RunRecord, RunSettings, RunStatus, Sandbox, Tool};
use crate::domain::spec_case::{Corpus, Pairing, SpecCase, UnpairedCfg};
use crate::domain::verdict::Verdict;

pub fn case(id: &str) -> SpecCase {
    let base = id.rsplit('/').next().unwrap_or(id);
    SpecCase {
        id: id.to_string(),
        dir: PathBuf::from("/corpus"),
        tla: format!("{base}.tla"),
        cfg: format!("{base}.cfg"),
        pairing: Pairing::SameName,
    }
}

pub struct FakeCorpus {
    pub ids: Vec<&'static str>,
    pub unpaired: Vec<&'static str>,
}

impl CorpusSource for FakeCorpus {
    fn discover(&self, _root: &Path) -> Result<Corpus> {
        Ok(Corpus {
            skipped: Vec::new(),
            cases: self.ids.iter().map(|id| case(id)).collect(),
            unpaired: self
                .unpaired
                .iter()
                .map(|id| UnpairedCfg { id: id.to_string() })
                .collect(),
        })
    }

    /// Para o SANY: um caso por id, sem `.cfg`, e nunca um `.cfg` sem par.
    fn discover_tla(&self, _root: &Path) -> Result<Corpus> {
        let cases = self
            .ids
            .iter()
            .map(|id| {
                let mut tla_only = case(id);
                tla_only.cfg = String::new();
                tla_only
            })
            .collect();
        Ok(Corpus {
            skipped: Vec::new(),
            cases,
            unpaired: Vec::new(),
        })
    }

    /// Para a régua de valores: um caso por id, sem `.cfg`.
    fn discover_scripts(&self, root: &Path) -> Result<Corpus> {
        self.discover_tla(root)
    }

    /// Para o leitor de configuração: um caso por id, só com o `.cfg`.
    fn discover_cfg_files(&self, _root: &Path) -> Result<Corpus> {
        let cases = self
            .ids
            .iter()
            .map(|id| {
                let mut cfg_only = case(id);
                cfg_only.tla = String::new();
                cfg_only
            })
            .collect();
        Ok(Corpus {
            skipped: Vec::new(),
            cases,
            unpaired: Vec::new(),
        })
    }
}

pub struct FakeSandboxer;

impl Sandboxer for FakeSandboxer {
    fn stage(&self, case: &SpecCase, attempt: u32) -> Result<Sandbox> {
        let leaf = format!("{}/attempt-{attempt}", case.slug());
        Ok(Sandbox {
            dir: PathBuf::from(format!("/sb/sandbox/{leaf}")),
            metadir: PathBuf::from(format!("/sb/metadir/{leaf}")),
        })
    }
}

/// Devolve, em ordem, as saídas combinadas de antemão e registra quais casos foram executados.
pub struct ScriptedRunner {
    outputs: RefCell<VecDeque<(RunStatus, String)>>,
    pub calls: RefCell<Vec<String>>,
}

impl ScriptedRunner {
    pub fn new(outputs: Vec<(RunStatus, &str)>) -> Self {
        ScriptedRunner {
            outputs: RefCell::new(
                outputs
                    .into_iter()
                    .map(|(s, t)| (s, t.to_string()))
                    .collect(),
            ),
            calls: RefCell::new(Vec::new()),
        }
    }
}

impl SpecRunner for ScriptedRunner {
    fn run(&self, case: &SpecCase, _sandbox: &Sandbox, _settings: &RunSettings) -> Result<RawRun> {
        self.calls.borrow_mut().push(case.id.clone());
        let (status, text) = self
            .outputs
            .borrow_mut()
            .pop_front()
            .expect("saída combinada esgotada");
        Ok(RawRun {
            status,
            stdout: text.into_bytes(),
            stderr: Vec::new(),
            elapsed: Duration::from_millis(5),
        })
    }
}

#[derive(Default)]
pub struct MemoryStore {
    pub saved: RefCell<Vec<RunRecord>>,
    pub rewritten: RefCell<Vec<(String, u32, String)>>,
    pub reports: RefCell<Vec<(String, String)>>,
}

impl ArtifactStore for MemoryStore {
    fn save(&self, record: &RunRecord, _raw: &RawRun, _normalized: &str) -> Result<()> {
        self.saved.borrow_mut().push(record.clone());
        Ok(())
    }

    fn load_all(&self) -> Result<Vec<RunRecord>> {
        Ok(self.saved.borrow().clone())
    }

    fn rewrite_normalized(&self, record: &RunRecord, normalized: &str) -> Result<()> {
        self.rewritten.borrow_mut().push((
            record.id.clone(),
            record.attempt,
            normalized.to_string(),
        ));
        Ok(())
    }

    fn write_report(&self, name: &str, content: &str) -> Result<()> {
        self.reports
            .borrow_mut()
            .push((name.to_string(), content.to_string()));
        Ok(())
    }
}

pub struct FixedHasher(pub &'static str);

impl FileHasher for FixedHasher {
    fn sha256_hex(&self, _path: &Path) -> Result<String> {
        Ok(self.0.to_string())
    }
}

pub struct FixedDisk(pub u64);

impl DiskProbe for FixedDisk {
    fn free_bytes(&self, _path: &Path) -> Result<u64> {
        Ok(self.0)
    }
}

pub struct FixedText(pub &'static str);

impl TextReader for FixedText {
    fn read_text(&self, _path: &Path) -> Result<String> {
        Ok(self.0.to_string())
    }
}

/// Uma spec do relatório com os campos que os testes de renderização não variam já preenchidos.
pub fn spec_report(
    id: &str,
    verdict: Verdict,
    status: RunStatus,
    deterministic: Option<bool>,
) -> SpecReport {
    SpecReport {
        id: id.to_string(),
        pairing: Pairing::SameName,
        verdict,
        asb_valid: verdict == Verdict::Success,
        status,
        elapsed_ms: 7,
        deterministic,
        periodic_liveness: false,
        verdict_stable: deterministic.map(|_| true),
        scope: "L1+L2",
        features: vec!["cfg:INVARIANT".to_string(), "dir:suite".to_string()],
        first_error: None,
        stderr_bytes: 0,
    }
}

pub fn report_of(tool: Tool, specs: Vec<SpecReport>) -> Report {
    Report {
        tool,
        specs,
        unpaired: Vec::new(),
        not_run: Vec::new(),
    }
}

pub struct FakeStager;

impl FixtureStager for FakeStager {
    fn stage(&self, _: &Path, work: &Path, id: &str, attempt: u32) -> Result<PathBuf> {
        Ok(work.join(id).join(format!("attempt-{attempt}")))
    }
}

pub struct EchoRunner {
    calls: RefCell<u32>,
    flaky: bool,
    status: RunStatus,
    prefix: &'static str,
}

impl CommandRunner for EchoRunner {
    fn run(&self, args: &[String], dir: &Path) -> Result<RawRun> {
        *self.calls.borrow_mut() += 1;
        let n = if self.flaky { *self.calls.borrow() } else { 0 };
        Ok(RawRun {
            status: self.status.clone(),
            stdout: format!(
                "{}args {} em {} #{n}\n",
                self.prefix,
                args.join(" "),
                dir.display()
            )
            .into_bytes(),
            stderr: Vec::new(),
            elapsed: Duration::from_millis(1),
        })
    }
}

pub fn echo_runner(prefix: &'static str, flaky: bool, status: RunStatus) -> EchoRunner {
    EchoRunner {
        calls: RefCell::new(0),
        flaky,
        status,
        prefix,
    }
}
