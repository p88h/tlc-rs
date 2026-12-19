//! A ajuda do `tlc-rs` para agents LLM (card CD-TLARS-022): os textos embutidos no binário, o manifesto de hashes embutido ao lado deles e a conferência que o programa faz antes de imprimir. Um texto que não bate com o selo nunca é impresso.
//!
//! Código novo (não deriva do TLC): o texto do jar (`printUsage`) saiu do binário, e a saída dele fica só como evidência nos testes da régua. O selo cobre a edição simples do texto dentro do binário; quem troca o texto e o manifesto juntos só é pego por uma âncora de fora (veja o crate `tla-seal` e o tópico `trust`).

use tla_seal::Tamper;

mod query;
mod suggest;

/// Os textos da ajuda: `@topic` e `@alias`, ASCII puro e LF.
const TEXTS: &str = include_str!("help/agent-help.txt");
/// O manifesto de hashes, gerado por `xtask help-seal` e versionado em `golden/`.
const SEALS: &str = include_str!("../../golden/help-seals.tsv");
use crate::RELEASE;

/// O tópico que vale quando o pedido não nomeia um tópico conhecido.
const GENERAL: &str = "general";

/// O que a ajuda imprime para o tópico pedido: o texto, com a linha do selo, depois de conferir
/// os hashes. Um tópico que não existe imprime o geral.
pub fn render(topic: Option<&str>) -> Result<String, Tamper> {
    render_from(TEXTS, SEALS, topic)
}

/// O mesmo com os textos e o manifesto dados (os testes trocam um e outro).
pub fn render_from(texts: &str, seals: &str, topic: Option<&str>) -> Result<String, Tamper> {
    let verified = tla_seal::verify(texts, seals)?;
    let sealed = match topic.map(|name| verified.seal(name)).transpose()?.flatten() {
        Some(sealed) => sealed,
        None => verified
            .seal(GENERAL)?
            .ok_or_else(|| Tamper::MissingRow(GENERAL.to_string()))?,
    };
    Ok(sealed.output(RELEASE))
}

/// A resposta ao pedido por palavras (`--help-llm`, card 027).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
    /// O tópico selado que as palavras nomeiam (o geral, se não há palavras).
    Text(String),
    /// Nenhum tópico atende as palavras: a mensagem de erro de uso, já escrita.
    Refused(String),
}

/// Resolve as palavras do pedido (regra em `query`) e imprime o tópico, conferido como em
/// `render`. Ao contrário de `render`, uma palavra que não cabe é recusa, e não o texto geral.
pub fn render_words(words: &[String]) -> Result<Reply, Tamper> {
    render_words_from(TEXTS, SEALS, words)
}

/// O mesmo com os textos e o manifesto dados (os testes trocam um e outro).
pub fn render_words_from(texts: &str, seals: &str, words: &[String]) -> Result<Reply, Tamper> {
    let verified = tla_seal::verify(texts, seals)?;
    match query::resolve(verified.corpus(), words) {
        Ok(topic) => {
            let sealed = verified
                .seal(&topic)?
                .ok_or_else(|| Tamper::MissingRow(topic.clone()))?;
            Ok(Reply::Text(sealed.output(RELEASE)))
        }
        Err(message) => Ok(Reply::Refused(message)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tla_seal::sha256_hex;

    fn words(line: &str) -> Vec<String> {
        line.split_whitespace().map(str::to_string).collect()
    }

    #[test]
    fn a_request_by_words_prints_the_same_sealed_text_as_the_topic_request() {
        assert_eq!(
            render_words(&[]).unwrap(),
            Reply::Text(render(None).unwrap())
        );
        for (line, topic) in [
            ("-workers", "-workers"),
            ("-workers 4", "-workers"),
            ("TLCRS_MAX_TIME", "TLCRS_MAX_TIME"),
            ("-simulate", "-simulate"),
            ("--tlcrs-priority low", "--tlcrs-priority"),
            ("--tlcrs-runs", "--tlcrs-runs"),
            ("--tlcrs-runs show", "show"),
            ("--tlcrs-runs show --stdout", "show"),
            ("--tlcrs-runs list --limit 3", "list"),
            ("--tlcrs-runs clean --dry-run", "clean"),
            ("-h", "-h"),
        ] {
            assert_eq!(
                render_words(&words(line)).unwrap(),
                Reply::Text(render(Some(topic)).unwrap()),
                "{line}"
            );
        }
    }

    #[test]
    fn a_request_by_words_that_names_nothing_is_a_refusal_and_not_the_general_help() {
        for line in ["-bogus", "Spec.tla", "-workers -bogus", "show --nothing"] {
            let Reply::Refused(message) = render_words(&words(line)).unwrap() else {
                panic!("{line}: esperava recusa");
            };
            assert!(message.starts_with("Error: --help-llm: "), "{message}");
        }
        // O pedido de um tópico só com `-h` continua como no card 022.
        assert_eq!(render(Some("-bogus")).unwrap(), render(None).unwrap());
    }

    /// Os sinônimos do texto real agrupados por termo, na ordem do arquivo.
    fn synonym_groups() -> Vec<(String, Vec<String>)> {
        let verified = tla_seal::verify(TEXTS, SEALS).unwrap();
        let mut groups: Vec<(String, Vec<String>)> = Vec::new();
        for (term, topic) in verified.corpus().synonyms() {
            match groups.iter_mut().find(|(known, _)| known == term) {
                Some((_, topics)) => topics.push(topic.clone()),
                None => groups.push((term.clone(), vec![topic.clone()])),
            }
        }
        groups
    }

    #[test]
    fn no_synonym_is_dead_because_the_name_it_stands_for_already_resolves() {
        let verified = tla_seal::verify(TEXTS, SEALS).unwrap();
        let corpus = verified.corpus();
        let normalized: Vec<String> = corpus
            .topics()
            .iter()
            .map(|topic| topic.name.as_str())
            .chain(corpus.aliases().iter().map(|(alias, _)| alias.as_str()))
            .map(suggest::normalize)
            .collect();
        assert!(corpus.synonyms().len() > 50, "o vocabulário inicial");
        for (term, topic) in corpus.synonyms() {
            assert!(
                !normalized.contains(term),
                "o sinonimo {term} ({topic}) e o nome normalizado de um topico ou apelido"
            );
        }
    }

    #[test]
    fn every_synonym_asks_for_its_topic_or_is_ambiguous_on_purpose() {
        let groups = synonym_groups();
        assert!(
            groups.iter().any(|(_, topics)| topics.len() > 1),
            "cpu e memory"
        );
        for (term, topics) in groups {
            for word in [term.clone(), format!("--{}", term.to_uppercase())] {
                match (
                    topics.as_slice(),
                    render_words(std::slice::from_ref(&word)).unwrap(),
                ) {
                    ([topic], Reply::Text(text)) => {
                        assert_eq!(text, render(Some(topic)).unwrap(), "{word}");
                    }
                    (several, Reply::Refused(message)) if several.len() > 1 => {
                        assert!(
                            message
                                .contains(&format!("fits several topics: {}.", several.join(", "))),
                            "{word}: {message}"
                        );
                    }
                    (topics, reply) => panic!("{word}: {topics:?} deu {reply:?}"),
                }
            }
        }
    }

    #[test]
    fn a_request_by_words_over_tampered_texts_prints_nothing() {
        let edited = TEXTS.replacen("tlc-rs agent help", "tlc-rs agent hxlp", 1);
        assert!(matches!(
            render_words_from(&edited, SEALS, &words("-workers")),
            Err(Tamper::Corpus { .. })
        ));
        assert!(render_words_from(TEXTS, "", &[]).is_err());
    }

    #[test]
    fn the_embedded_texts_match_the_embedded_manifest_for_every_topic_and_alias() {
        let verified = tla_seal::verify(TEXTS, SEALS).expect("o manifesto é do texto");
        let corpus = verified.corpus();
        assert!(corpus.topic(GENERAL).is_some());
        for topic in corpus.topics() {
            let output = render(Some(&topic.name)).expect("selado");
            assert!(output.starts_with(&topic.text), "{}", topic.name);
        }
        for (alias, target) in corpus.aliases() {
            let output = render(Some(alias)).expect("selado");
            assert!(
                output.contains(&format!(" topic:{target} ")),
                "o apelido {alias} imprime o tópico {target}"
            );
        }
    }

    #[test]
    fn a_topic_is_followed_by_one_seal_line_that_hashes_the_text_above_it() {
        let output = render(Some("-workers")).expect("selado");
        let last = output.lines().last().expect("linha do selo");
        let text = &output[..output.len() - last.len() - 1];
        assert!(last.starts_with(&format!(
            "seal: sha256:{} topic:-workers ",
            sha256_hex(text.as_bytes())
        )));
        assert!(last.ends_with(&format!("release:{RELEASE}")));
        assert!(text.starts_with("-workers <N|auto>\n"));
    }

    #[test]
    fn an_unknown_or_missing_topic_prints_the_general_help() {
        let general = render(None).expect("selado");
        assert!(general.starts_with("tlc-rs agent help\n"));
        assert_eq!(render(Some("-bogus")).unwrap(), general);
        assert_eq!(render(Some("Spec.tla")).unwrap(), general);
        assert_eq!(render(Some("general")).unwrap(), general);
    }

    #[test]
    fn the_help_is_plain_ascii_with_no_terminal_escapes_and_no_carriage_returns() {
        for name in [
            "general",
            "exit-codes",
            "limits",
            "refused-options",
            "--tlcrs-max-disk",
        ] {
            let output = render(Some(name)).unwrap();
            assert!(
                output
                    .bytes()
                    .all(|b| b == b'\n' || (0x20..=0x7e).contains(&b)),
                "{name}"
            );
        }
        assert!(!TEXTS.contains('\r') && !TEXTS.contains('\u{1b}'));
    }

    #[test]
    fn the_general_help_says_what_an_agent_needs_to_read_a_result() {
        let general = render(None).unwrap();
        for part in [
            "Model checking completed. No error has been found.",
            "Exit code 2",
            "Exit code 3",
            "Exit code 4",
            "tlc-rs <topic> -h",
            "--help-llm",
            "--tlcrs-max-time",
            "TLCRS_MAX_DISK",
            "refused-options",
            "--tlcrs-history",
            "--tlcrs-runs",
        ] {
            assert!(general.contains(part), "faltou `{part}` na ajuda geral");
        }
        let codes = render(Some("exit-codes")).unwrap();
        for code in [
            "0 ", "1 ", "2 ", "3 ", "4 ", "10 ", "11 ", "12 ", "13 ", "14 ", "75 ", "76 ", "77 ",
            "150 ", "151 ", "255 ",
        ] {
            assert!(
                codes.lines().any(|line| line.starts_with(code)),
                "faltou o código {code}"
            );
        }
    }

    #[test]
    fn every_option_the_program_reads_has_a_topic() {
        let verified = tla_seal::verify(TEXTS, SEALS).unwrap();
        let corpus = verified.corpus();
        for option in [
            "-config",
            "-deadlock",
            "-fp",
            "-seed",
            "-workers",
            "-maxSetSize",
            "-nowarning",
            "-modelcheck",
            "-gzip",
            "-metadir",
            "-fpbits",
            "-fpmem",
            "-continue",
            "-terse",
            "-view",
            "-cleanup",
            "-depth",
            "-h",
            "-help",
            "--help",
            "--help-llm",
            "verdict",
            "exit-codes",
            "output",
            "trust",
            "limits",
            "refused-options",
            "refused-models",
            "-aril",
            "-checkpoint",
            "-cleanup",
            "-continue",
            "-coverage",
            "-debug",
            "-depth",
            "-dfid",
            "-difftrace",
            "-dump",
            "-generateSpecTE",
            "-noGenerateSpecTE",
            "-noTE",
            "-noGenerateSpecTEBin",
            "-noTEBin",
            "-lncheck",
            "-recover",
            "-simulate",
            "-terse",
            "-tool",
            "-userFile",
            "-view",
            "--tlcrs-max-time",
            "--tlcrs-max-output",
            "--tlcrs-max-memory",
            "--tlcrs-max-disk",
            "TLCRS_MAX_TIME",
            "TLCRS_MAX_OUTPUT",
            "TLCRS_MAX_MEMORY",
            "TLCRS_MAX_DISK",
            "--tlcrs-history",
            "--tlcrs-home",
            "--tlcrs-history-keep",
            "--tlcrs-history-max-size",
            "--tlcrs-runs",
            "list",
            "show",
            "clean",
            "history",
            "TLCRS_HISTORY",
            "TLCRS_HOME",
            "TLCRS_HISTORY_KEEP",
            "TLCRS_HISTORY_MAX_SIZE",
            "--tlcrs-llm",
            "--tlcrs-explain",
            "--tlcrs-report-html",
            "TLCRS_LLM",
            "TLCRS_EXPLAIN",
            "TLCRS_REPORT_HTML",
            "summary",
            "query",
            "stop",
            "pause",
            "watch",
        ] {
            assert!(corpus.topic(option).is_some(), "sem tópico para {option}");
        }
    }

    #[test]
    fn one_changed_byte_in_the_texts_is_refused_and_nothing_of_it_is_printed() {
        let edited = TEXTS.replacen("tlc-rs agent help", "tlc-rs agent hxlp", 1);
        match render_from(&edited, SEALS, None) {
            Err(Tamper::Corpus { .. }) => {}
            other => panic!("esperava Tamper::Corpus, veio {other:?}"),
        }
        // Trocar também a linha do conjunto no manifesto não basta se o tópico não bate.
        let new_corpus = sha256_hex(edited.as_bytes());
        let forged = SEALS.replace(&sha256_hex(TEXTS.as_bytes()), &new_corpus);
        assert!(matches!(
            render_from(&edited, &forged, None),
            Err(Tamper::Topic { .. })
        ));
    }

    #[test]
    fn a_malformed_or_missing_manifest_prints_nothing() {
        assert!(render_from(TEXTS, "", None).is_err());
        assert!(render_from(TEXTS, "topic\tbytes\tsha256\n", None).is_err());
    }
}
