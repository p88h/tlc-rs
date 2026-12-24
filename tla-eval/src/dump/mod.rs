//! O dump da avaliação: roda o avaliador sobre uma especificação e o `.cfg` dela e escreve, num texto, o que ele produz (as ações, as invariantes, os `ASSUME`, os estados e os sucessores, na ordem em que o avaliador os gera) para comparar com o do jar pinado.
//!
//! O formato e a sequência de checagens são os de `xtask/oracle-tools/EvalDump.java`: a busca em largura aqui é régua, limitada a um número de estados, e não o verificador de modelos (o cartão CD-TLARS-006).
//!
//! Derivado de `tlc2/tool/ModelChecker.java e Worker.java` do TLA+ Tools, tag v1.7.4 (commit 5a47802b), pela sequência de checagens. Licença MIT do original: veja
//! NOTICE.

mod flat_bench;
mod flat_check;
mod layout;
mod walk;

pub use flat_bench::BenchReport;
pub use flat_check::{EngineFactory, FlatReport};
pub use layout::{layout_probe, LayoutProbe, LayoutProbeRequest, Refusal};

pub use walk::{action_location, trace_location};

use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};

use tla_msg::sink::{self, Stream};
use tla_syntax::config::FailureKind;
use tla_value::error::{java_message, ErrorClass};
use tla_value::{Fp64, ValueError};

use crate::spec::{construct, ConstructError, SpecSource};
use crate::tool::Tool;

/// A pilha da thread da avaliação: as expressões muito aninhadas recursam fundo, e os quadros do
/// Rust são maiores que os da JVM.
pub(super) const STACK_BYTES: usize = 512 * 1024 * 1024;

/// Os parâmetros de um dump.
pub struct EvalDumpRequest {
    pub tla: PathBuf,
    pub cfg: PathBuf,
    pub max_states: usize,
}

/// Roda a avaliação numa thread nova (cada thread tem as tabelas de nomes, de variáveis e de
/// valores de modelo vazias, como uma JVM nova) e devolve o dump.
pub fn eval_dump(request: EvalDumpRequest) -> String {
    let outcome = std::thread::Builder::new()
        .name("tla-eval".to_string())
        .stack_size(STACK_BYTES)
        .spawn(move || run(&request))
        .expect("criar a thread da avaliação")
        .join();
    match outcome {
        Ok(text) => text,
        Err(payload) => {
            let message = payload
                .downcast_ref::<String>()
                .map(String::as_str)
                .or_else(|| payload.downcast_ref::<&str>().copied())
                .unwrap_or("pânico sem mensagem");
            format!("#defect\t{}\n", escape(message))
        }
    }
}

/// O texto do dump enquanto se escreve: as linhas que o avaliador imprime entram na ordem em que
/// saem, entre os registros.
pub(crate) struct Dump {
    text: String,
    spec_dirs: Vec<String>,
}

impl Dump {
    fn new(spec_dir: &Path) -> Dump {
        let mut spec_dirs = vec![spec_dir.display().to_string()];
        if let Ok(real) = std::fs::canonicalize(spec_dir) {
            spec_dirs.push(real.display().to_string());
        }
        spec_dirs.sort_by_key(|dir| std::cmp::Reverse(dir.len()));
        spec_dirs.dedup();
        Dump {
            text: String::new(),
            spec_dirs,
        }
    }

    /// Escreve um registro, antes do que o avaliador imprimiu até agora.
    pub(crate) fn record(&mut self, line: &str) {
        self.drain();
        self.text.push_str(line);
        self.text.push('\n');
    }

    /// Passa para o dump as linhas impressas (`#out` e `#err`), sem as que o SANY e o início do
    /// TLC escrevem ao carregar a especificação.
    pub(crate) fn drain(&mut self) {
        for (stream, text) in sink::take_records() {
            for line in text.split('\n') {
                if line.starts_with("Parsing file ")
                    || line.starts_with("Semantic processing of module ")
                    || line.starts_with("Starting... (")
                {
                    continue;
                }
                let tag = if stream == Stream::Out {
                    "#out"
                } else {
                    "#err"
                };
                let shown = escape(&self.normalize(line));
                self.text.push_str(&format!("{tag}\t{shown}\n"));
            }
        }
    }

    /// A pasta da especificação vira `<SPECDIR>`: cada execução tem a sua.
    pub(crate) fn normalize(&self, text: &str) -> String {
        let mut normalized = text.to_string();
        for dir in &self.spec_dirs {
            normalized = normalized.replace(dir, "<SPECDIR>");
        }
        normalized
    }

    /// `classe TAB código TAB mensagem` de um erro.
    pub(crate) fn describe(&self, error: &ValueError) -> String {
        let code = match error.class {
            ErrorClass::TlcRuntime | ErrorClass::Eval => error.code.to_string(),
            ErrorClass::WrongInvocation
            | ErrorClass::Stop
            | ErrorClass::LimitReached
            | ErrorClass::Fingerprint
            | ErrorClass::JavaPanic => "-".to_string(),
        };
        format!(
            "{}\t{}\t{}",
            error.class.java_name(),
            code,
            escape(&self.normalize(&error.message))
        )
    }

    /// O mesmo para uma exceção de Java representada como pânico.
    pub(crate) fn describe_panic(&self, payload: &(dyn std::any::Any + Send)) -> Option<String> {
        let class = tla_value::error::java_class_of_panic(payload);
        let full = match class.as_str() {
            "NullPointerException"
            | "ClassCastException"
            | "ArrayIndexOutOfBoundsException"
            | "IllegalArgumentException" => format!("java.lang.{class}"),
            _ => return None,
        };
        Some(format!(
            "{full}\t-\t{}",
            escape(&self.normalize(&java_message(payload)))
        ))
    }

    fn finish(mut self) -> String {
        self.drain();
        self.text
    }
}

/// O texto escapado com `\\`, `\n`, `\r` e `\t`.
pub(crate) fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            other => out.push(other),
        }
    }
    out
}

fn run(request: &EvalDumpRequest) -> String {
    // Uma avaliação do dump é uma JVM do jar: começa com a tabela de nomes vazia (decisão D20), e a
    // trava separa duas avaliações do mesmo processo.
    let alone = tla_intern::exclusive();
    if alone.is_outermost() {
        tla_intern::reset();
    }
    let spec_dir = request
        .tla
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_default();
    let mut dump = Dump::new(&spec_dir);
    let file_name = |path: &Path| {
        path.file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default()
    };
    dump.record(&format!("#limits\tmax-states={}", request.max_states));
    dump.record(&format!(
        "#spec\t{}\t{}",
        escape(&file_name(&request.tla)),
        escape(&file_name(&request.cfg))
    ));
    let outcome = catch_unwind(AssertUnwindSafe(|| explore(&mut dump, request, &spec_dir)));
    if let Err(payload) = outcome {
        match dump.describe_panic(payload.as_ref()) {
            Some(described) => dump.record(&format!("#error\trun\t{described}")),
            None => resume_unwind(payload),
        }
    }
    intern_table(&mut dump);
    dump.record("#end");
    dump.finish()
}

/// Os nomes de métodos de `tlc2.module.Sequences` que nenhum módulo .tla declara: o jar os
/// interna na ordem de `getDeclaredMethods()`, que muda de uma execução para outra; o dump os
/// escreve sempre na ordem de declaração (como o `EvalDump.java`).
const METHOD_NAMES: [&str; 3] = ["Cons", "SelectInSeq", "Insert"];

fn canonicalize_method_names(names: &mut [String]) {
    let is_method = |name: &String| METHOD_NAMES.contains(&name.as_str());
    let mut start = 0;
    while start < names.len() {
        if !is_method(&names[start]) {
            start += 1;
            continue;
        }
        let mut end = start;
        while end < names.len() && is_method(&names[end]) {
            end += 1;
        }
        names[start..end].sort_by_key(|name| METHOD_NAMES.iter().position(|known| known == name));
        start = end;
    }
}

/// A tabela de nomes ao fim da execução: o número de cada nome é a ordem da primeira internação.
fn intern_table(dump: &mut Dump) {
    let snapshot = tla_intern::snapshot();
    let mut names: Vec<String> = snapshot
        .iter()
        .map(|(_, name)| dump.normalize(name))
        .collect();
    canonicalize_method_names(&mut names);
    let mut rows = String::new();
    for ((tok, _), name) in snapshot.iter().zip(&names) {
        rows.push_str(&format!("{}\t{}\n", tok.get(), escape(name)));
    }
    dump.record(&format!("#intern\t{}", names.len()));
    dump.text.push_str(&rows);
}

fn explore(dump: &mut Dump, request: &EvalDumpRequest, spec_dir: &Path) {
    let config_text = match std::fs::read_to_string(&request.cfg) {
        Ok(text) => text,
        Err(error) => panic!("não foi possível ler {}: {error}", request.cfg.display()),
    };
    let root_name = request
        .tla
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    let source = SpecSource {
        spec_dir: spec_dir.to_path_buf(),
        root_name,
        config_text,
        standard_modules: None,
    };
    let fp64 = Fp64::from_index(0).expect("o polinômio 0 existe");
    // `RandomEnumerableValues.setSeed(1)`.
    crate::modules::set_random_seed(1);
    let tool = match construct_catching(&source, fp64) {
        Ok(tool) => tool,
        Err(described) => {
            dump.record(&format!("#construct-error\t{described}"));
            return;
        }
    };
    walk::explore(dump, &tool, request.max_states);
}

/// `new FastTool(...)`: a ferramenta, ou o texto `classe TAB código TAB mensagem` do erro.
pub(super) fn construct_catching(source: &SpecSource, fp64: Fp64) -> Result<Tool, String> {
    let probe = Dump::new(&source.spec_dir);
    let built = catch_unwind(AssertUnwindSafe(|| construct(source, fp64)));
    match built {
        Ok(Ok(tool)) => Ok(tool),
        Ok(Err(ConstructError::Value(error))) => Err(probe.describe(&error)),
        Ok(Err(ConstructError::Config(failure))) => {
            let class = match failure.kind {
                FailureKind::ConfigFile | FailureKind::NullPointer | FailureKind::NumberFormat => {
                    failure.kind.class_name()
                }
            };
            Err(format!(
                "{class}\t-\t{}",
                escape(&probe.normalize(&failure.message))
            ))
        }
        Ok(Err(ConstructError::Java { class, message })) => Err(format!(
            "{class}\t-\t{}",
            escape(&probe.normalize(&message))
        )),
        Ok(Err(ConstructError::Defect(message))) => Err(format!("defect\t-\t{}", escape(&message))),
        Err(payload) => match probe.describe_panic(payload.as_ref()) {
            Some(described) => Err(described),
            None => resume_unwind(payload),
        },
    }
}
