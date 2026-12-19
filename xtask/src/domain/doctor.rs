//! O diagnóstico do ambiente (card CD-TLARS-054): o que cada régua exige, o que foi medido e o
//! remédio exato de cada falta. Sem E/S: a aplicação mede pelas portas e o domínio formata.

use std::path::Path;

use super::run::PINNED_JAR_SHA256;

/// O estado de um item do diagnóstico.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemState {
    /// No lugar.
    Ok,
    /// Falta o essencial: reprova o ambiente.
    Missing,
    /// Opcional: avisa, mas não reprova.
    Advisory,
}

impl ItemState {
    pub fn label(self) -> &'static str {
        match self {
            ItemState::Ok => "ok",
            ItemState::Missing => "falta",
            ItemState::Advisory => "aviso",
        }
    }
}

/// Um item conferido: o nome curto, o que foi medido e, quando falta, o comando que resolve.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DoctorItem {
    pub name: &'static str,
    pub state: ItemState,
    pub detail: String,
    pub remedy: Option<String>,
}

impl DoctorItem {
    fn new(
        name: &'static str,
        state: ItemState,
        detail: impl Into<String>,
        remedy: Option<&str>,
    ) -> Self {
        DoctorItem {
            name,
            state,
            detail: detail.into(),
            remedy: remedy.map(str::to_string),
        }
    }

    pub fn ok(name: &'static str, detail: impl Into<String>) -> Self {
        Self::new(name, ItemState::Ok, detail, None)
    }

    /// Falta essencial: o remédio é o comando que o usuário copia, nunca uma sugestão vaga.
    pub fn missing(name: &'static str, detail: impl Into<String>, remedy: &str) -> Self {
        Self::new(name, ItemState::Missing, detail, Some(remedy))
    }

    pub fn advisory(name: &'static str, detail: impl Into<String>, remedy: &str) -> Self {
        Self::new(name, ItemState::Advisory, detail, Some(remedy))
    }

    /// A linha do item; quando há remédio, ele vem indentado na linha de baixo.
    pub fn text(&self) -> String {
        let mut text = format!(
            "{:<6} {:<20} {}",
            self.state.label(),
            self.name,
            self.detail
        );
        if let Some(remedy) = &self.remedy {
            text.push_str("\n      remedio: ");
            text.push_str(remedy);
        }
        text
    }
}

/// O veredito do diagnóstico: um item por linha, na ordem em que foram conferidos.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct DoctorReport {
    pub items: Vec<DoctorItem>,
}

impl DoctorReport {
    /// O ambiente serve às réguas: nenhum item essencial falta (aviso não reprova).
    pub fn ok(&self) -> bool {
        self.missing().is_empty()
    }

    /// Os itens essenciais que faltam, na ordem do diagnóstico.
    pub fn missing(&self) -> Vec<&DoctorItem> {
        self.items
            .iter()
            .filter(|item| item.state == ItemState::Missing)
            .collect()
    }

    pub fn text(&self) -> String {
        let mut text = String::new();
        for item in &self.items {
            text.push_str(&item.text());
            text.push('\n');
        }
        text
    }
}

/// O SHA-256 medido é o pinado? Espaço em volta e caixa não contam: o `shasum` imprime minúsculo,
/// outras ferramentas imprimem maiúsculo.
pub fn is_pinned_sha(actual: &str) -> bool {
    matches_sha(actual, PINNED_JAR_SHA256)
}

pub fn matches_sha(actual: &str, expected: &str) -> bool {
    actual.trim().eq_ignore_ascii_case(expected)
}

/// A linha do jar: o caminho e o SHA-256 medido; quando difere do pinado, os dois hashes, para a
/// diferença ser lida sem rodar outro comando.
pub fn jar_detail(path: &Path, actual: &str, expected: &str) -> String {
    if matches_sha(actual, expected) {
        format!("{} (sha256 {actual}, o pinado)", path.display())
    } else {
        format!(
            "{} não é o pinado: sha256 esperado {expected}, obtido {}",
            path.display(),
            actual.trim()
        )
    }
}

/// O corpus: a pasta e as contagens que provam que ela não está vazia.
pub fn corpus_detail(root: &Path, tla: usize, cfg: usize) -> String {
    format!("{} com {tla} .tla e {cfg} .cfg", root.display())
}

#[cfg(test)]
mod tests {
    use super::*;

    const OTHER: &str = "00ffeec0d6f1f6b7e0a1a1c2d3e4f5061728394a5b6c7d8e9f0a1b2c3d4e5f60";

    #[test]
    fn the_pinned_hash_is_recognised_whatever_the_case_and_the_padding() {
        assert!(is_pinned_sha(PINNED_JAR_SHA256));
        assert!(is_pinned_sha(&format!(
            "  {}  ",
            PINNED_JAR_SHA256.to_uppercase()
        )));
        assert!(!is_pinned_sha(OTHER));
        assert!(!is_pinned_sha(""));
        assert_eq!(PINNED_JAR_SHA256.len(), 64, "um SHA-256 tem 64 dígitos hex");
    }

    #[test]
    fn an_explicit_hash_is_matched_whatever_the_case_and_the_padding() {
        use crate::domain::run::PINNED_TLC18_JAR_SHA256;
        let padded = format!(" {}\n", PINNED_TLC18_JAR_SHA256.to_uppercase());
        assert!(matches_sha(&padded, PINNED_TLC18_JAR_SHA256));
        assert!(!matches_sha(PINNED_JAR_SHA256, PINNED_TLC18_JAR_SHA256));
        assert!(!matches_sha("", PINNED_TLC18_JAR_SHA256));
        assert!(!is_pinned_sha(PINNED_TLC18_JAR_SHA256));
    }

    #[test]
    fn a_jar_that_is_not_pinned_names_the_expected_and_the_obtained_hash() {
        let detail = jar_detail(Path::new("/tmp/nota.txt"), OTHER, PINNED_JAR_SHA256);
        assert!(detail.contains("/tmp/nota.txt"), "{detail}");
        assert!(detail.contains(PINNED_JAR_SHA256), "{detail}");
        assert!(detail.contains(OTHER), "{detail}");
        assert!(
            detail.contains("esperado") && detail.contains("obtido"),
            "{detail}"
        );
    }

    #[test]
    fn a_pinned_jar_names_the_path_and_says_it_is_the_pinned_one() {
        let path = Path::new(".refs/tla2tools.jar");
        let detail = jar_detail(path, PINNED_JAR_SHA256, PINNED_JAR_SHA256);
        assert!(detail.contains(".refs/tla2tools.jar"), "{detail}");
        assert!(detail.contains(PINNED_JAR_SHA256), "{detail}");
        assert!(detail.contains("o pinado"), "{detail}");
        assert!(!detail.contains("esperado"), "{detail}");
    }

    #[test]
    fn the_corpus_detail_counts_both_extensions() {
        let detail = corpus_detail(Path::new("corpus"), 312, 274);
        assert_eq!(detail, "corpus com 312 .tla e 274 .cfg");
    }

    #[test]
    fn a_missing_item_says_its_label_and_carries_the_remedy_on_the_next_line() {
        let item = DoctorItem::missing("jar", "não existe", "cargo xtask fetch-oracle");
        assert_eq!(item.state.label(), "falta");
        let text = item.text();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2, "{text}");
        assert!(lines[0].starts_with("falta"), "{text}");
        assert!(lines[0].contains("não existe"), "{text}");
        assert!(
            lines[1].contains("remedio: cargo xtask fetch-oracle"),
            "{text}"
        );
    }

    #[test]
    fn an_ok_item_has_a_single_line_and_no_remedy() {
        let item = DoctorItem::ok("java", "openjdk 27.0.1.1");
        assert_eq!(item.text().lines().count(), 1, "{}", item.text());
        assert!(!item.text().contains("remedio"), "{}", item.text());
    }

    #[test]
    fn only_the_missing_essential_items_reprove_the_report() {
        let report = DoctorReport {
            items: vec![
                DoctorItem::ok("java", "openjdk 27"),
                DoctorItem::advisory("binario", "ausente", "cargo build --release"),
            ],
        };
        assert!(report.ok(), "{}", report.text());
        assert!(report.missing().is_empty());

        let report = DoctorReport {
            items: vec![
                DoctorItem::ok("java", "openjdk 27"),
                DoctorItem::missing("jar", "não existe", "cargo xtask fetch-oracle"),
                DoctorItem::advisory("binario", "ausente", "cargo build --release"),
            ],
        };
        assert_eq!(
            report.text().lines().count(),
            5,
            "três itens, o que falta e o aviso com remédio"
        );
    }
}
