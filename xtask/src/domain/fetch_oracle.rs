//! Os artefatos do oráculo (card CD-TLARS-054-T02): de onde vêm o jar e o corpus, qual é o pin de
//! cada um e como o `fetch-oracle` relata cada etapa. Sem E/S: a aplicação mede pelas portas.

use super::errors::{Result, XtaskError};
use super::run::{PINNED_JAR_SHA256, PINNED_TLC18_JAR_SHA256};

/// O asset do jar na release oficial, o mesmo que o ASB usa.
pub const JAR_URL: &str =
    "https://github.com/tlaplus/tlaplus/releases/download/v1.7.4/tla2tools.jar";
/// O repositório do corpus; a tag abaixo é a que aponta para o commit pinado.
pub const CORPUS_URL: &str = "https://github.com/tlaplus/tlaplus";
pub const CORPUS_TAG: &str = "v1.7.4";
/// O commit de `CORPUS_TAG`, conferido com `git ls-remote` e com o HEAD do `.refs` desta máquina.
pub const PINNED_CORPUS_COMMIT: &str = "5a47802b5c391f59ecdd44117981f4ff8c0656ba";
/// O que o corpus precisa de verdade: o resto do repositório só engorda o clone (205 MiB → 51 MiB).
pub const CORPUS_SPARSE_PATH: &str = "tlatools/org.lamport.tlatools";
/// O nome do jar dentro do destino, o mesmo que o `doctor` procura.
pub const JAR_FILE: &str = "tla2tools.jar";
pub const TLC18_TAG: &str = "v1.8.0";
pub const TLC18_JAR_URL: &str =
    "https://github.com/tlaplus/tlaplus/releases/download/v1.8.0/tla2tools.jar";
pub const TLC18_JAR_FILE: &str = "tla2tools-1.8.0.jar";
pub const TLC18_JAR_BYTES: u64 = 4_515_105;
pub const TLC18_GIT_REV: &str = "7c00e6c4f31e587b17fdd8a9a619ddd150d2bd6e";
pub const TLC18_STEP: &str = "jar-1.8";
/// A pasta do corpus dentro do destino, a mesma que `oracle-run` usa como padrão.
pub const CORPUS_DIR: &str = "tlaplus-v1.7.4";
/// O segundo corpus: as specs reais de `tlaplus/Examples`, que a `bench-check` mede.
pub const BENCH_CORPUS_URL: &str = "https://github.com/tlaplus/Examples.git";
/// O commit de `BENCH_CORPUS_URL` que o `bench-check` mede (o mesmo de `corpus/README.md`).
pub const PINNED_BENCH_COMMIT: &str = "334c3983a2f44ac78fce89d1d20aa79ceb3e6987";
/// A pasta do segundo corpus, a mesma que `bench-check` e o `doctor` procuram.
pub const BENCH_CORPUS_DIR: &str = "benchmark/tlaplus-examples";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JarPin {
    pub step: &'static str,
    pub url: &'static str,
    pub file: &'static str,
    pub sha256: &'static str,
}

pub const TLC174_JAR: JarPin = JarPin {
    step: "jar",
    url: JAR_URL,
    file: JAR_FILE,
    sha256: PINNED_JAR_SHA256,
};

pub const TLC18_JAR: JarPin = JarPin {
    step: TLC18_STEP,
    url: TLC18_JAR_URL,
    file: TLC18_JAR_FILE,
    sha256: PINNED_TLC18_JAR_SHA256,
};

const ONLY_TLC174: &[JarPin] = &[TLC174_JAR];
const WITH_TLC18: &[JarPin] = &[TLC174_JAR, TLC18_JAR];

pub fn jar_pins(with_tlc18: bool) -> &'static [JarPin] {
    if with_tlc18 {
        WITH_TLC18
    } else {
        ONLY_TLC174
    }
}

pub fn tlc18_provenance() -> String {
    format!(
        "TLC {} rev {TLC18_GIT_REV}, {TLC18_JAR_BYTES} bytes",
        TLC18_TAG.trim_start_matches('v')
    )
}

/// O desfecho de uma etapa: já estava, veio agora, substituiu o que havia, ou falhou.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepState {
    Ok,
    Fetched,
    Replaced,
    Error,
}

impl StepState {
    pub fn label(self) -> &'static str {
        match self {
            StepState::Ok => "ok",
            StepState::Fetched => "baixado",
            StepState::Replaced => "trocado",
            StepState::Error => "erro",
        }
    }
}

/// Uma etapa do fetch: o artefato, o desfecho e a medida que a prova.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FetchStep {
    pub name: &'static str,
    pub state: StepState,
    pub detail: String,
}

impl FetchStep {
    pub fn new(name: &'static str, state: StepState, detail: impl Into<String>) -> Self {
        FetchStep {
            name,
            state,
            detail: detail.into(),
        }
    }

    pub fn text(&self) -> String {
        format!("{:<8} {:<8} {}", self.state.label(), self.name, self.detail)
    }
}

/// O relatório do fetch: as etapas na ordem em que rodaram e, quando algo falhou, o erro que
/// reprova o comando (o que já deu certo continua no relatório).
#[derive(Debug, Default)]
pub struct FetchReport {
    pub steps: Vec<FetchStep>,
    pub failure: Option<XtaskError>,
}

impl FetchReport {
    pub fn push(&mut self, step: FetchStep) {
        self.steps.push(step);
    }

    /// Registra a etapa que falhou e guarda o erro para o código de saída.
    pub fn fail(mut self, name: &'static str, error: XtaskError) -> Self {
        let detail = error.to_string();
        self.push(FetchStep::new(name, StepState::Error, detail));
        self.failure = Some(error);
        self
    }

    /// O erro que reprova o comando, para o código de saída; o relatório já foi impresso.
    pub fn into_result(self) -> Result<()> {
        match self.failure {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    pub fn text(&self) -> String {
        let mut text = String::new();
        for step in &self.steps {
            text.push_str(&step.text());
            text.push('\n');
        }
        text
    }
}

/// O HEAD medido é o commit pinado? Espaço em volta e caixa não contam.
pub fn is_pinned_commit(actual: &str) -> bool {
    actual.trim().eq_ignore_ascii_case(PINNED_CORPUS_COMMIT)
}

/// O mesmo para o segundo corpus, que tem pin próprio: um HEAD igual ao do primeiro não serve.
pub fn is_pinned_bench_commit(actual: &str) -> bool {
    actual.trim().eq_ignore_ascii_case(PINNED_BENCH_COMMIT)
}

/// O tamanho em bytes como se lê num `du -sh`: o relatório não obriga ninguém a dividir por 1024.
pub fn human_bytes(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KiB", "MiB", "GiB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OTHER: &str = "0000000000000000000000000000000000000000";

    #[test]
    fn the_pin_is_a_full_commit_and_every_url_is_https() {
        assert_eq!(
            PINNED_CORPUS_COMMIT.len(),
            40,
            "um commit tem 40 dígitos hex"
        );
        assert!(PINNED_CORPUS_COMMIT.chars().all(|c| c.is_ascii_hexdigit()));
        assert!(JAR_URL.starts_with("https://"));
        assert!(CORPUS_URL.starts_with("https://"));
        assert!(BENCH_CORPUS_URL.starts_with("https://"));
        assert!(JAR_URL.ends_with(JAR_FILE), "{JAR_URL}");
        assert!(JAR_URL.contains(CORPUS_TAG), "{JAR_URL}");
        assert!(CORPUS_SPARSE_PATH.starts_with("tlatools/"));
        assert_eq!(CORPUS_DIR, format!("tlaplus-{CORPUS_TAG}"));
    }

    #[test]
    fn the_tlc18_pin_sits_beside_the_174_pin_and_does_not_collide_with_it() {
        assert!(TLC18_JAR_URL.starts_with("https://"), "{TLC18_JAR_URL}");
        assert!(TLC18_JAR_URL.contains(TLC18_TAG), "{TLC18_JAR_URL}");
        assert!(TLC18_JAR_URL.ends_with(JAR_FILE), "{TLC18_JAR_URL}");
        assert_ne!(TLC18_JAR_FILE, JAR_FILE);
        assert_ne!(TLC18_JAR.sha256, TLC174_JAR.sha256);
        assert_ne!(TLC18_JAR.step, TLC174_JAR.step);
        assert_eq!(TLC18_JAR.sha256.len(), 64);
        assert!(TLC18_JAR.sha256.chars().all(|c| c.is_ascii_hexdigit()));
        assert_eq!(TLC18_GIT_REV.len(), 40);
        assert!(TLC18_GIT_REV.chars().all(|c| c.is_ascii_hexdigit()));
        assert_eq!(TLC18_JAR_BYTES, 4_515_105);
        assert_eq!(TLC174_JAR.step, "jar");
        assert_eq!(TLC174_JAR.url, JAR_URL);
        assert_eq!(TLC174_JAR.file, JAR_FILE);
        let provenance = tlc18_provenance();
        assert!(
            provenance.starts_with("TLC 1.8.0 rev 7c00e6c4"),
            "{provenance}"
        );
        assert!(provenance.contains("4515105 bytes"), "{provenance}");
    }

    #[test]
    fn without_the_switch_only_the_174_jar_is_selected() {
        assert_eq!(jar_pins(false), &[TLC174_JAR]);
        assert_eq!(jar_pins(true), &[TLC174_JAR, TLC18_JAR]);
    }

    #[test]
    fn the_bench_pin_is_a_full_commit_of_the_examples_repository() {
        assert_eq!(PINNED_BENCH_COMMIT.len(), 40);
        assert!(PINNED_BENCH_COMMIT.chars().all(|c| c.is_ascii_hexdigit()));
        assert!(
            BENCH_CORPUS_URL.ends_with("/Examples.git"),
            "{BENCH_CORPUS_URL}"
        );
        assert!(is_pinned_bench_commit(PINNED_BENCH_COMMIT));
        assert!(is_pinned_bench_commit(&format!(
            "  {}\n",
            PINNED_BENCH_COMMIT.to_uppercase()
        )));
        assert!(!is_pinned_bench_commit(OTHER));
        assert!(
            !is_pinned_bench_commit(PINNED_CORPUS_COMMIT),
            "os dois pins são de repositórios diferentes"
        );
    }

    #[test]
    fn the_pinned_commit_is_recognised_whatever_the_case_and_the_padding() {
        assert!(is_pinned_commit(PINNED_CORPUS_COMMIT));
        assert!(is_pinned_commit(&format!(
            "  {}\n",
            PINNED_CORPUS_COMMIT.to_uppercase()
        )));
        assert!(!is_pinned_commit(OTHER));
        assert!(!is_pinned_commit(""));
    }

    #[test]
    fn sizes_read_like_du() {
        assert_eq!(human_bytes(0), "0 B");
        assert_eq!(human_bytes(1023), "1023 B");
        assert_eq!(human_bytes(2_274_532), "2.2 MiB");
        assert_eq!(human_bytes(53_477_000), "51.0 MiB");
    }

    #[test]
    fn a_step_line_starts_with_its_label_and_names_the_artifact() {
        let step = FetchStep::new("jar", StepState::Fetched, "2.2 MiB");
        let text = step.text();
        assert!(text.starts_with("baixado"), "{text}");
        assert!(text.contains(" jar "), "{text}");
        assert!(text.ends_with("2.2 MiB"), "{text}");
    }

    #[test]
    fn a_failure_keeps_the_steps_that_succeeded_and_carries_the_error() {
        let report =
            FetchReport::default().fail("corpus", XtaskError::Corpus("HEAD errado".to_string()));
        assert!(report.failure.is_some());
        let text = report.text();
        assert_eq!(text.lines().count(), 1, "{text}");
        assert!(text.starts_with("erro"), "{text}");
        assert!(text.contains("HEAD errado"), "{text}");
        assert_eq!(report.steps[0].name, "corpus");
    }
}
