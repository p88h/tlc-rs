//! Modelo de uma execução do oráculo (o jar pinado) sobre um caso do corpus.

use std::path::PathBuf;
use std::time::Duration;

use super::spec_case::Pairing;

/// SHA-256 do `tla2tools.jar` v1.7.4 pinado pelo ASB (TLC 2.19, rev 5a47802).
pub const PINNED_JAR_SHA256: &str =
    "936a262061c914694dfd669a543be24573c45d5aa0ff20a8b96b23d01e050e88";
pub const PINNED_TLC18_JAR_SHA256: &str =
    "146093074e502bcb04763af8c32bb70d29f7ce7bc1a0f1107b139725385dcf89";

/// Qual programa do jar é o oráculo: o verificador de modelo ou só o parser e a análise
/// semântica (`tla2sany.SANY`), que mede L1 sem precisar de `.cfg`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Tlc,
    Sany,
}

impl Tool {
    pub fn label(self) -> &'static str {
        match self {
            Tool::Tlc => "tlc",
            Tool::Sany => "sany",
        }
    }

    pub fn parse(label: &str) -> Option<Self> {
        match label {
            "tlc" => Some(Tool::Tlc),
            "sany" => Some(Tool::Sany),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct RunSettings {
    pub tool: Tool,
    pub jar: PathBuf,
    pub java: String,
    pub timeout: Duration,
    pub workers: u32,
    /// `-fp N`: o N-ésimo polinômio irredutível de `FP64` (tlc2/TLC.java:793-817). Fixá-lo tira
    /// a aleatoriedade do fingerprint; sem isso o TLC sorteia um a cada execução.
    pub fp: u32,
    /// `-seed N` (tlc2/TLC.java:634-653): semente do gerador aleatório do TLC.
    pub seed: i64,
    /// `-lncheck <modo>` (tlc2/TLC.java:515-526): com `final` a liveness só é checada no fim
    /// (tlc2/TLCGlobals.java:55). `None` imita o ASB, que não passa a opção.
    pub lncheck: Option<String>,
    /// A chamada exata do ASB (`scripts/tlc.sh`): só `-config <cfg> <Spec>.tla`, sem `-workers`,
    /// `-fp`, `-seed`, `-lncheck` nem `-metadir`. O jar sorteia o fp e a semente e cria a pasta de
    /// estados ao lado da spec; a rodada serve para medir a decisão do ASB, não a saída.
    pub asb_call: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunStatus {
    Exited(i32),
    Signaled,
    TimedOut,
}

impl RunStatus {
    pub fn label(&self) -> String {
        match self {
            RunStatus::Exited(code) => format!("exit:{code}"),
            RunStatus::Signaled => "signal".to_string(),
            RunStatus::TimedOut => "timeout".to_string(),
        }
    }

    pub fn parse(label: &str) -> Option<Self> {
        match label {
            "signal" => Some(RunStatus::Signaled),
            "timeout" => Some(RunStatus::TimedOut),
            _ => label
                .strip_prefix("exit:")?
                .parse()
                .ok()
                .map(RunStatus::Exited),
        }
    }

    pub fn exit_code(&self) -> Option<i32> {
        match self {
            RunStatus::Exited(code) => Some(*code),
            _ => None,
        }
    }
}

/// Resultado bruto de uma execução, exatamente como o processo produziu.
#[derive(Debug, Clone)]
pub struct RawRun {
    pub status: RunStatus,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub elapsed: Duration,
}

impl RawRun {
    pub fn stdout_text(&self) -> String {
        String::from_utf8_lossy(&self.stdout).into_owned()
    }
}

/// Pasta isolada de uma execução, mais a pasta de estados do TLC (fora dela).
#[derive(Debug, Clone)]
pub struct Sandbox {
    pub dir: PathBuf,
    pub metadir: PathBuf,
}

/// O metadir de uma execução isolada. O TLC cria `<metadir>/<carimbo de segundo>` e aborta se o
/// carimbo já existe (`FileUtil.makeMetaDir`): dois processos no mesmo sandbox e no mesmo segundo
/// colidem. O pid, um contador e o lado (jar ou port) dão um diretório por execução, e o carimbo
/// continua sendo criado pelo TLC — o assert não é silenciado, só deixa de ser uma corrida.
pub fn metadir_for_run(base: &std::path::Path, side: &str) -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let seq = NEXT.fetch_add(1, Ordering::Relaxed);
    let leaf = base
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "metadir".to_string());
    base.with_file_name(format!("{leaf}-{side}-{}-{seq}", std::process::id()))
}

/// Uma execução gravada: tudo o que o relatório precisa, sem reabrir o corpus.
/// `stdout` e `stderr` são cópias em texto; os bytes originais ficam em disco.
#[derive(Debug, Clone)]
pub struct RunRecord {
    pub tool: Tool,
    pub id: String,
    pub dir: String,
    pub tla: String,
    /// Vazio quando a ferramenta não usa `.cfg` (o SANY).
    pub cfg: String,
    pub pairing: Pairing,
    pub attempt: u32,
    pub status: RunStatus,
    pub elapsed_ms: u128,
    pub sandbox_dir: String,
    pub stdout: String,
    pub stderr: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_label_round_trips() {
        for status in [
            RunStatus::Exited(0),
            RunStatus::Exited(255),
            RunStatus::Signaled,
            RunStatus::TimedOut,
        ] {
            assert_eq!(RunStatus::parse(&status.label()), Some(status));
        }
    }

    #[test]
    fn unknown_status_label_is_rejected() {
        assert_eq!(RunStatus::parse("exit:abc"), None);
        assert_eq!(RunStatus::parse("whatever"), None);
    }

    #[test]
    fn tool_label_round_trips_and_rejects_unknown_names() {
        for tool in [Tool::Tlc, Tool::Sany] {
            assert_eq!(Tool::parse(tool.label()), Some(tool));
        }
        assert_eq!(Tool::parse("javac"), None);
    }
}
