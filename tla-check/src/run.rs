//! O ponto de entrada de uma verificação: constrói o avaliador da especificação e do `.cfg`, roda a busca e devolve o código de saída e o texto que o TLC escreveria.
//!
//! Derivado de `tlc2/TLC.java` (`process`, o que ela faz com as exceções e com o código de saída) do TLA+ Tools, tag v1.7.4 (commit 5a47802b). Licença MIT do original: veja
//! NOTICE.

use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use tla_eval::lock::lock;

use tla_eval::spec::{construct, ConstructError, SpecSource};
use tla_msg::sink;

use tla_value::error::{java_class_of_panic, java_message, ErrorClass};
use tla_value::Fp64;

use crate::checker::Checker;
use crate::exit_status::exit_status;
use crate::report;

/// A pilha da thread da verificação: as expressões muito aninhadas recursam fundo, e os quadros do
/// Rust são maiores que os da JVM.
const STACK_BYTES: usize = 512 * 1024 * 1024;

/// O que verificar: a especificação e o `.cfg` dela.
pub struct CheckRequest {
    pub tla: PathBuf,
    pub cfg: PathBuf,
}

/// `-lncheck`: quando a checagem de liveness roda. O jar só distingue `final`/`seqfinal`
/// (desliga a periódica, `TLCGlobals.doLiveness`) de todo o resto; não há `none` nesta versão.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LnCheck {
    /// Qualquer valor que não desligue a periódica: durante a busca e no fim. O port ainda só faz
    /// a do fim, então um modelo com temporais é recusado em vez de verificar pela metade (L3.5).
    Default,
    /// `final`: só no fim da busca.
    Final,
}

/// `-dump [dot,opções] arquivo`: o arquivo dos estados, como o jar o abre e escreve.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DumpOptions {
    /// O nome final, já com o `.dot` ou o `.dump` que o jar acrescenta.
    pub file: String,
    /// `dot...`: o `DotStateWriter` em vez do `StateWriter`.
    pub dot: bool,
    pub colorize: bool,
    pub action_labels: bool,
    pub snapshot: bool,
}

/// O modo de execução: a busca em largura (o padrão) ou o simulador aleatório (`-simulate`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Mode {
    /// `-modelcheck` ou nenhuma opção de modo: a busca em largura.
    #[default]
    ModelCheck,
    /// `-simulate num=N`: traças sorteadas.
    Simulate {
        /// `num=N`: o número de traças; sem ele, o jar gera traças para sempre.
        trace_num: Option<i64>,
        trace_file: Option<String>,
    },
}

/// As opções da linha de comando que mudam o que a verificação faz.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessOptions {
    /// O modo de execução (`-simulate` ou a busca padrão).
    pub mode: Mode,
    /// `-depth N`: o comprimento máximo de uma traça do simulador (`-1` é sem limite).
    pub depth: Option<i32>,
    /// `-dfid N`: a busca em profundidade com aprofundamento iterativo até o nível `N`
    /// (`TLCGlobals.DFIDMax`); `None` é a busca em largura.
    pub dfid: Option<i32>,
    /// `-fp N`: o polinômio de `FP64` que calcula as impressões digitais.
    pub fp_index: usize,
    /// `-seed N`: a semente de `RandomEnumerableValues`.
    pub seed: i64,
    /// `false` com `-deadlock`: a opção desliga a checagem, sobrepondo-se ao `.cfg`.
    pub check_deadlock: bool,
    /// `-workers N`: o número que o resumo mostra, e o que o jar tem em voo quando um worker para
    /// a busca (CD-TLARS-064). É também o número de threads quando o DFID recusa mais de um.
    pub workers: usize,
    /// O tamanho do conjunto de threads da busca (CD-TLARS-092): resolvido da opção, de
    /// `TLARS_WORKERS` ou de uma fração dos núcleos, preso entre o piso e o teto.
    pub pool: usize,
    pub pool_explicit: bool,
    /// `-maxSetSize N`: o máximo de elementos de um conjunto construído; sem a opção vale o do jar.
    pub max_set_size: Option<usize>,
    /// `false` com `-nowarning`: nenhum aviso sai.
    pub warnings: bool,
    /// `-lncheck`: quando a checagem de liveness roda.
    pub lncheck: LnCheck,
    /// `-terse`: `TLCGlobals.expand = false`, os conjuntos preguiçosos não se enumeram ao imprimir.
    pub terse: bool,
    /// `-continue`: a violação de invariante ou de propriedade de ação imprime o traço e a busca segue.
    pub continuation: bool,
    /// `-view`: `TLCGlobals.useView`, o estado impresso é o valor do `VIEW` do `.cfg`.
    pub use_view: bool,
    /// `-difftrace`: a traça de erro mostra só as variáveis que mudaram.
    pub difftrace: bool,
    /// `-coverage N`: o intervalo pedido (o BFS imprime a tabela no fim).
    pub coverage: Option<i32>,
    /// `-dump ... arquivo`: o arquivo dos estados, se pedido.
    pub dump: Option<DumpOptions>,
    pub mermaid_dump: Option<crate::mermaid_dump::MermaidCollector>,
    /// `-tool`: o protocolo do Toolbox (`TLCGlobals.tool`).
    pub tool: bool,
    /// `-debug`: o rastro de cada chamada de `MP` e do model checker (`TLCGlobals.debug`).
    pub debug: bool,
    /// `-generateSpecTE`: o jar escreve a spec do traço quando o model checking acha um erro.
    pub generate_spec_te: bool,
    /// `-aril N`: só o `-simulate` usa; o model checking não lê.
    pub aril: Option<i64>,
    /// `-checkpoint N`: o diretório do ponto de checagem e o intervalo em minutos.
    pub checkpoint: Option<crate::checkpoint::Settings>,
    /// `-recover <dir>`: o diretório de onde retomar, como veio na linha.
    pub recover: Option<String>,
    /// O metadir da execução (`makeMetaDir`): criado antes da linha de início e apagado no fim da
    /// busca, como o jar. `None` quando a linha de comando não o preparou.
    pub metadir: Option<PathBuf>,
    pub engine: crate::engine::EngineChoice,
}

impl Default for ProcessOptions {
    /// O que o `oracle-run` do card 001 fixa (`-fp 0 -seed 1`) e a checagem de deadlock ligada.
    /// O `lncheck` vale `final` porque a checagem periódica do `default` ainda não existe (L3.5).
    fn default() -> Self {
        ProcessOptions {
            mode: Mode::ModelCheck,
            depth: None,
            dfid: None,
            fp_index: 0,
            seed: 1,
            check_deadlock: true,
            workers: 1,
            pool: 1,
            pool_explicit: false,
            max_set_size: None,
            warnings: true,
            lncheck: LnCheck::Final,
            terse: false,
            continuation: false,
            use_view: false,
            difftrace: false,
            coverage: None,
            dump: None,
            mermaid_dump: None,
            tool: false,
            debug: false,
            generate_spec_te: false,
            aril: None,
            checkpoint: None,
            recover: None,
            metadir: None,
            engine: crate::engine::EngineChoice::default(),
        }
    }
}

/// Como `process` terminou.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// A verificação rodou até o fim: o código de erro (`EC`), ou `NO_ERROR`.
    Finished(i32),
    /// Um limite de execução (card 019) parou a verificação: a mensagem e os totais parciais já
    /// foram escritos.
    Stopped(tla_msg::limits::Hit),
    /// O que foi pedido está fora do que o binário executa nesta combinação (o `-simulate` de um
    /// modelo com propriedade temporal, por exemplo): a mensagem vai ao erro padrão e o código é o
    /// de recusa. Nada do jar foi escrito.
    Refused(String),
}

/// O que `TLC.process` recebe da linha de comando: a especificação, o `.cfg`, como o `.cfg` se
/// chama nas mensagens, e as opções.
pub struct ProcessRequest {
    pub tla: PathBuf,
    pub cfg: PathBuf,
    /// O nome do `.cfg` que o jar escreve na mensagem de arquivo não encontrado: o que o usuário
    /// deu, com a extensão `.cfg`.
    pub cfg_display: String,
    /// Onde os módulos padrão aparecem nas mensagens do front-end. O jar os extrai do próprio
    /// arquivo `.jar` e mostra o caminho dele; o programa de linha de comando mostra o executável,
    /// onde eles estão embutidos. Sem isso valem os marcadores `<TMP>` e `<JAR>` da régua.
    pub standard_modules: Option<String>,
    pub options: ProcessOptions,
}

/// O resultado de uma verificação.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckRun {
    /// O código de erro do `modelCheck()` (`EC`), ou `NO_ERROR`.
    pub code: i32,
    /// O código de saída do processo do TLC para esse código.
    pub exit_status: i32,
    /// Tudo o que foi escrito na saída padrão, uma linha por item, na ordem.
    pub output: Vec<String>,
}

/// Um defeito da implementação nova: um pânico que não é uma exceção de Java do jar. Nunca se
/// confunde com um resultado: quem chama o mostra como defeito.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Defect(pub String);

/// Roda a verificação numa thread nova: cada thread tem as tabelas de nomes, de variáveis e de
/// valores de modelo vazias, como uma JVM nova.
pub fn check_spec(request: CheckRequest) -> Result<CheckRun, Defect> {
    let outcome = std::thread::Builder::new()
        .name("tla-check".to_string())
        .stack_size(STACK_BYTES)
        .spawn(move || run(&request))
        .expect("criar a thread da verificação")
        .join();
    outcome.map_err(|payload| {
        let text = payload
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| payload.downcast_ref::<&str>().copied())
            .unwrap_or("pânico sem mensagem");
        Defect(text.to_string())
    })
}

fn run(request: &CheckRequest) -> CheckRun {
    sink::reset();
    let code = match process(&ProcessRequest {
        tla: request.tla.clone(),
        cfg: request.cfg.clone(),
        cfg_display: request.cfg.display().to_string(),
        standard_modules: None,
        options: ProcessOptions::default(),
    }) {
        Outcome::Finished(code) => code,
        Outcome::Stopped(_) | Outcome::Refused(_) => {
            panic!("check_spec não recusa nem para por limite")
        }
    };
    CheckRun {
        code,
        exit_status: exit_status(code),
        output: output_lines(),
    }
}

/// `TLC.process()` depois da linha de início: constrói o avaliador da especificação e do `.cfg`,
/// roda a busca e devolve como terminou. Escreve no buffer de saída da thread que
/// chama, que precisa ter a pilha grande que a busca pede (`check_spec` cria uma).
///
/// Se algum limite de execução (card 019) levantou a bandeira antes do fim, a execução foi cortada
/// por ele, mesmo que a busca tenha terminado por outro caminho: a mensagem do limite sai e o
/// resultado é `Stopped`.
pub fn process(request: &ProcessRequest) -> Outcome {
    let alone = tla_intern::exclusive();
    if alone.is_outermost() {
        tla_intern::reset();
    }
    tla_msg::telemetry::state().set_stage(tla_msg::telemetry::Stage::Parse);
    let outcome = process_unlimited(request);
    tla_msg::telemetry::state().set_stage(tla_msg::telemetry::Stage::Done);
    tla_eval::tool::ir_stats::report();
    match (&outcome, tla_msg::limits::state().hit()) {
        (Outcome::Finished(_), Some(hit)) => {
            report::limit_reached(&hit);
            Outcome::Stopped(hit)
        }
        _ => outcome,
    }
}

fn process_unlimited(request: &ProcessRequest) -> Outcome {
    // `TLCGlobals.warn`, `TLCGlobals.debug` e `TLCGlobals.setBound`.
    sink::set_warnings(request.options.warnings);
    sink::set_debug(request.options.debug);
    tla_value::lazy::set_expand(!request.options.terse);
    if let Some(bound) = request.options.max_set_size {
        tla_value::set_enum::set_set_bound(bound);
    }
    let spec_dir = absolute_dir(request.tla.parent().unwrap_or(Path::new("")));
    let config_text = match std::fs::read_to_string(&request.cfg) {
        Ok(text) => {
            // O hash do trabalho do histórico de execuções (card 020) cobre o que foi lido.
            tla_msg::reads::record(&request.cfg, text.as_bytes());
            text
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Outcome::Finished(report_missing_config(&request.cfg_display))
        }
        Err(error) => panic!("não foi possível ler {}: {error}", request.cfg.display()),
    };
    let root_name = request
        .tla
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    let source = SpecSource {
        spec_dir,
        root_name,
        config_text,
        standard_modules: request.standard_modules.clone(),
    };
    let fp64 = Fp64::from_index(request.options.fp_index).unwrap_or_else(|| {
        panic!(
            "-fp {} fora da tabela de polinômios",
            request.options.fp_index
        )
    });
    // `RandomEnumerableValues.setSeed(seed)`.
    tla_eval::modules::set_random_seed(request.options.seed);
    match catch_unwind(AssertUnwindSafe(|| construct(&source, fp64))) {
        Ok(Ok(tool)) => {
            let deadlock = request.options.check_deadlock && lock(&tool.spec).config.check_deadlock;

            // `DFIDModelChecker` recusa na construção, depois da linha de início e antes de
            // qualquer estado inicial (`DFIDModelChecker.java:60-70`), com o código geral.
            if request.options.dfid.is_some() {
                if request.options.workers != 1 {
                    return Outcome::Finished(sink::print_error(
                        tla_msg::ec::GENERAL,
                        &["Depth-First Iterative Deepening mode does not support multiple workers (https://github.com/tlaplus/tlaplus/issues/548).  Please run TLC with a single worker.".to_string()],
                    ));
                }
                if !lock(&tool.spec).temporals.is_empty() {
                    return Outcome::Finished(sink::print_error(
                        tla_msg::ec::GENERAL,
                        &["Depth-First Iterative Deepening mode does not support checking liveness properties (https://github.com/tlaplus/tlaplus/issues/548).  Please check liveness properties in Breadth-First-Search mode.".to_string()],
                    ));
                }
                // O que a busca em profundidade do binário ainda não reproduz: retomar de um ponto
                // de checagem gravado (`DFIDModelChecker.recover` lê o conjunto do disco) tem
                // caminho próprio no jar, e recusar é melhor que ignorar. O `-dump`, a `-coverage`,
                // o `-checkpoint` (que no DFID não grava ponto no fim), o `-continue` e o `-tool`
                // seguem o caminho do jar, medidos nos casos dirigidos.
                if request.options.recover.is_some() {
                    return Outcome::Refused(
                        "Error: tlc-rs does not support -dfid with -recover (TLC 2.19 accepts it)."
                            .to_string(),
                    );
                }
            }

            if request.options.mermaid_dump.is_some()
                && (request.options.dfid.is_some()
                    || matches!(request.options.mode, Mode::Simulate { .. }))
            {
                return Outcome::Refused(
                    "Error: --tlcrs-dump-mermaid requires breadth-first model checking (do not combine with -simulate or -dfid)."
                        .to_string(),
                );
            }

            if request.options.coverage.is_some() {
                tool.install_coverage();
            }
            if let Mode::Simulate {
                trace_num,
                trace_file,
            } = &request.options.mode
            {
                let liveness = match crate::checker::Liveness::new(&tool) {
                    Ok(liveness) => liveness,
                    Err(error) => return Outcome::Finished(report::escaped(&error)),
                };
                tla_msg::telemetry::state().set_stage(tla_msg::telemetry::Stage::Simulate);
                let mut settings = crate::simulator::Settings::from_options(
                    *trace_num,
                    request.options.depth,
                    request.options.aril,
                );
                settings.trace_file = trace_file.clone();
                let code = crate::simulator::simulate_with_liveness(
                    &tool,
                    deadlock,
                    request.options.continuation,
                    request.options.use_view,
                    request.options.difftrace,
                    settings,
                    request.options.seed,
                    liveness,
                );
                return Outcome::Finished(code);
            }
            let outcome = match Checker::new(&tool, deadlock, request.options.clone()) {
                Ok(mut checker) => {
                    match request
                        .options
                        .dump
                        .as_ref()
                        .map(crate::writer::StateWriter::open)
                    {
                        Some(Ok(writer)) => checker.dump = Some(writer),
                        Some(Err(message)) => {
                            sink::println(&message);
                            return Outcome::Finished(tla_msg::ec::GENERAL);
                        }
                        None => {}
                    }
                    if let Err(message) = checker.arm_flat(request.options.engine) {
                        tla_eval::modules::remove_checker();
                        return Outcome::Refused(message);
                    }
                    checker.run()
                }
                // Um erro de forma da fórmula temporal é erro do modelo, não defeito interno.
                Err(error) => return Outcome::Finished(report::escaped(&error)),
            };
            match outcome.limit {
                Some(hit) => Outcome::Stopped(hit),
                None if request.options.generate_spec_te
                    && outcome.code != tla_msg::ec::NO_ERROR =>
                {
                    // O jar só escreve o par `SpecTE.tla`/`SpecTE.cfg` quando o model checking acha
                    // um erro. O identificador que ele gera leva `System.currentTimeMillis()`
                    // (`SpecWriterUtilities.getValidIdentifier`), então o arquivo não se repete
                    // nem entre duas execuções do próprio jar: o binário não escreve o par e diz
                    // por quê, em vez de deixar a spec faltando em silêncio.
                    Outcome::Refused(
                        "Error: tlc-rs does not write the SpecTE spec that -generateSpecTE asks for (its generated identifiers embed the wall clock, so the jar does not reproduce the file either).".to_string(),
                    )
                }
                None => Outcome::Finished(outcome.code),
            }
        }
        Ok(Err(ConstructError::Value(error))) if error.class == ErrorClass::LimitReached => {
            stopped_while_constructing()
        }
        Ok(Err(error)) => Outcome::Finished(report_construction_failure(error)),
        Err(payload) => Outcome::Finished(report_java_panic(payload)),
    }
}

/// O que `TLC.process` descobre sobre o `-recover` antes de imprimir a linha de início.
pub enum RecoverProbe {
    /// O ponto está lá e é deste programa.
    Ready,
    /// A primeira leitura da retomada falhou: o texto do aviso geral do jar (classe e mensagem).
    Missing(String),
    /// O arquivo existe e não é um ponto deste programa.
    Foreign(String),
}

/// `UniqueString.internTbl.recover(fromChkpt)`: a primeira leitura da retomada, que o jar faz antes
/// da linha de início. Um diretório ausente vira o aviso de exceção inesperada com o caminho do
/// primeiro arquivo e o motivo, como o `FileNotFoundException` do jar.
pub fn probe_recover(dir: &str) -> RecoverProbe {
    match crate::checkpoint::read(dir) {
        crate::checkpoint::Found::Ready(_) => RecoverProbe::Ready,
        crate::checkpoint::Found::Missing(message) => {
            let mut text = String::from("TLC threw an unexpected exception.");
            text.push_str("\nThis was probably caused by an error in the spec or model.");
            text.push_str("\nSee the User Output or TLC Console for clues to what happened.");
            text.push_str("\nThe exception was a java.io.FileNotFoundException\n");
            text.push_str(&format!(": {message}"));
            RecoverProbe::Missing(text)
        }
        crate::checkpoint::Found::Foreign(message) => RecoverProbe::Foreign(message),
    }
}

/// Um limite de execução parou a leitura da especificação (antes de haver busca): só a mensagem.
fn stopped_while_constructing() -> Outcome {
    match tla_msg::limits::state().hit() {
        Some(hit) => {
            report::limit_reached(&hit);
            Outcome::Stopped(hit)
        }
        None => panic!("o avaliador parou por um limite que ninguém levantou"),
    }
}

/// A pasta como o jar a enxerga: relativa à pasta atual (`ToolIO.getUserDir()`), em caminho
/// absoluto, porque as mensagens dele (arquivo não encontrado, módulo lido) mostram esse caminho.
fn absolute_dir(dir: &Path) -> PathBuf {
    if dir.is_absolute() {
        return dir.to_path_buf();
    }
    match std::env::current_dir() {
        Ok(current) => current.join(dir),
        Err(error) => panic!("não foi possível ler a pasta atual: {error}"),
    }
}

/// O `ConfigFileException` do arquivo que não existe: o aviso de exceção inesperada com a mensagem
/// do `ModelConfig`.
fn report_missing_config(display: &str) -> i32 {
    report::unexpected_exception(
        "tlc2.tool.ConfigFileException",
        Some(&format!(
            "TLC encountered the following error when trying to read the configuration file {display}:\nFile not found."
        )),
    )
}

/// As linhas da saída padrão, sem o que o SANY e o início do TLC escrevem ao carregar a
/// especificação.
fn output_lines() -> Vec<String> {
    sink::take()
        .into_iter()
        .flat_map(|text| text.split('\n').map(str::to_string).collect::<Vec<_>>())
        .filter(|line| {
            !(line.starts_with("Parsing file ")
                || line.starts_with("Semantic processing of module ")
                || line.starts_with("Starting... ("))
        })
        .collect()
}

/// O que `TLC.process` faz com a exceção que o construtor do avaliador lançou: um
/// `TLCRuntimeException` com parâmetros imprime a mensagem e devolve o código dele; qualquer outra
/// exceção é o aviso geral e o código geral.
fn report_construction_failure(error: ConstructError) -> i32 {
    match error {
        ConstructError::Value(error) => report::escaped(&error),

        ConstructError::Config(failure) => {
            report::unexpected_exception(failure.kind.class_name(), Some(&failure.message))
        }
        ConstructError::Java { class, message } => {
            report::unexpected_exception(&class, Some(&message))
        }
        ConstructError::Defect(message) => panic!("defeito na construção do avaliador: {message}"),
    }
}

/// Uma exceção de Java que escapou da construção, representada como pânico.
fn report_java_panic(payload: Box<dyn std::any::Any + Send>) -> i32 {
    let class = java_class_of_panic(payload.as_ref());
    match class.as_str() {
        "NullPointerException"
        | "ClassCastException"
        | "ArrayIndexOutOfBoundsException"
        | "IllegalArgumentException" => report::unexpected_exception(
            &format!("java.lang.{class}"),
            Some(&java_message(payload.as_ref())),
        ),
        _ => resume_unwind(payload),
    }
}
