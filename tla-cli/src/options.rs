//! A leitura da linha de comando, como `TLC.handleParameters` a lê: opção por opção, na ordem, com as mesmas mensagens de erro de uso. Depois de lida a linha inteira, o que o jar aceita e o binário não executa vira uma recusa, nunca um silêncio.
//!
//! Derivado de `tlc2/TLC.java` (`handleParameters`) do TLA+ Tools, tag v1.7.4 (commit 5a47802b). Licença MIT do original: veja
//! NOTICE.

use crate::history::request as history_request;
use crate::limits::{self, Requested};

mod artifacts;
mod checkpoint;
mod environment;
pub mod ext;
mod numbers;
mod numeric;
mod pool;
mod requests;
mod simulate;
mod spec_te;
mod tlcrs;

use environment::fill_priority;
#[cfg(test)]
use numbers::{parse_int, parse_long};
use requests::{help_llm_request, help_request};

/// Os polinômios de `FP64`: `-fp N` vai de 0 a esse número menos um.
pub const FP_POLYNOMIALS: usize = 131;
/// `MultiFPSet.MAX_FPBITS`.
const MAX_FPBITS: i64 = 30;

/// O que a linha de comando pede ao binário.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunOptions {
    /// O módulo, sem a extensão `.tla` (`mainFile`).
    pub main_file: String,
    /// `-config`, sem a extensão `.cfg`; sem a opção, o jar usa o nome do módulo.
    pub config_file: Option<String>,
    /// `-fp N`; sem a opção, o jar sorteia.
    pub fp_index: Option<usize>,
    /// `-seed N`; sem a opção, o jar sorteia.
    pub seed: Option<i64>,
    /// `false` com `-deadlock`: não checar deadlock.
    pub check_deadlock: bool,
    /// `-workers N` (ou `auto`, os núcleos da máquina); o padrão é 1. Este é o número que o resumo
    /// mostra, e o do jar: com vários workers a ordem de exploração do jar não é determinística.
    pub workers: usize,
    /// O tamanho do conjunto de threads da busca (card CD-TLARS-092): a opção, a variável
    /// `TLARS_WORKERS` ou um quarto dos núcleos, preso entre `-workers-min` e `-workers-max`.
    pub pool: usize,
    pub pool_explicit: bool,
    /// `-maxSetSize N`: o máximo de elementos de um conjunto construído.
    pub max_set_size: Option<usize>,
    /// `false` com `-nowarning`.
    pub warnings: bool,
    /// `-lncheck`: quando a checagem de liveness roda (`default` ou `final`).
    pub lncheck: tla_check::LnCheck,
    /// `-terse`: `TLCGlobals.expand = false`, os conjuntos preguiçosos não se enumeram ao imprimir.
    pub terse: bool,
    /// `-continue`: a violação imprime o traço e a busca segue (`TLCGlobals.continuation`).
    pub continuation: bool,
    /// `-view`: o estado impresso é o valor do `VIEW` do `.cfg` (`TLCGlobals.useView`).
    pub use_view: bool,
    /// `-depth N`: o jar só usa o valor no simulador; no model checking não muda nada.
    pub depth: Option<i32>,
    /// `-simulate`: as traças sorteadas em vez da busca em largura.
    pub simulate: bool,
    /// `-simulate num=N`: o número de traças.
    pub trace_num: Option<i64>,
    pub trace_file: Option<String>,
    /// `-dfid N`: a busca em profundidade com aprofundamento iterativo até o nível `N`
    /// (`TLCGlobals.DFIDMax`); sem a opção, a busca em largura.
    pub dfid: Option<i32>,
    /// `-cleanup`: o jar apaga a pasta `states`; o binário não guarda estado em disco.
    pub cleanup: bool,
    /// `-difftrace`: a traça de erro mostra só as variáveis que mudaram (`printDiffsOnly`).
    pub difftrace: bool,
    /// `-tool`: o protocolo `@!@!@STARTMSG ... @!@!@` do Toolbox (`TLCGlobals.tool`).
    pub tool: bool,
    /// `-debug`: o rastro das chamadas de `MP` e do model checker (`TLCGlobals.debug`).
    pub debug: bool,
    /// `-generateSpecTE`: liga o `-tool` e pede a spec de traço (`SpecTE.tla`) quando há erro.
    pub generate_spec_te: bool,
    /// `-aril N`: só o `-simulate` usa (`TLC.java:1042`); no model checking é um no-op.
    pub aril: Option<i64>,
    /// `-coverage N`: os minutos do intervalo (o BFS só imprime a tabela no fim).
    pub coverage: Option<i32>,
    /// `-checkpoint N`: o intervalo do ponto de checagem, em minutos (`0` desliga).
    pub checkpoint: Option<i32>,
    /// `-recover <dir>`: o diretório de onde retomar a busca.
    pub recover: Option<String>,
    /// `-metadir <dir>`: onde o ponto de checagem é gravado (sem a opção, `<pasta da spec>/states`).
    pub metadir: Option<String>,
    /// `-dump [dot,opções] arquivo`: o arquivo dos estados, como o `StateWriter`/`DotStateWriter`.
    pub dump: Option<tla_check::DumpOptions>,
    /// `-userFile <arquivo>`: o arquivo que recebe o `TLC.Print`/`TLC.PrintT` no lugar da saída
    /// padrão (`tlc2.module.TLC.OUTPUT`).
    pub user_file: Option<String>,
    /// O que o jar escreve enquanto lê a linha (a depreciação de `-fpmem` com valor absoluto),
    /// antes da linha de versão.
    pub notes: Vec<String>,
    /// Os limites de execução (`--tlcrs-max-*` e `TLCRS_MAX_*`, card 019): recurso do tla-rs, que
    /// o jar não tem; sem pedido, nenhum limite.
    pub limits: Requested,
    /// O histórico de execuções (`--tlcrs-history`, `--tlcrs-home`, `--tlcrs-history-keep`,
    /// `--tlcrs-history-max-size` e as variáveis `TLCRS_*`, card 020): desligado por padrão.
    pub history: history_request::Requested,
    /// A prioridade do processo (`--tlcrs-priority` e `TLCRS_PRIORITY`, card 026): sem pedido, a
    /// do sistema. Não muda a saída e por isso não entra no hash do trabalho.
    pub priority: Option<crate::priority::Level>,
    pub llm_ux: crate::llm::Requested,
    pub ext: ext::Requested,
    pub hashed: Vec<(String, String)>,
}

/// O resultado da leitura. Um só valor por processo: a diferença de tamanho entre as variantes não
/// custa nada.
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(clippy::large_enum_variant)]
pub enum Parsed {
    /// A linha é válida e o binário sabe executá-la.
    Run(RunOptions),
    /// `-h`, `-help` ou `--help` em qualquer lugar da linha: a ajuda para agents (card 022) do
    /// tópico que vem antes do pedido, se houver, com a saída 0.
    Help {
        topic: Option<String>,
    },
    /// `--help-llm <palavras>` em qualquer lugar da linha (card 027): a ajuda para agents pedida
    /// por palavras (comando, opção, argumentos); tudo o que vem depois de `--help-llm` é o pedido.
    HelpLlm {
        words: Vec<String>,
    },
    /// `--tlcrs-runs ...` como primeiro argumento: o comando que lista, mostra e limpa o histórico
    /// (card 020), com a pasta pedida na linha, se foi.
    Runs {
        home: Option<String>,
        command: crate::history::command::Command,
    },
    Subcommand(crate::subcmd::Command),
    /// O jar recusa a linha: o que ele escreveu antes de recusar e a mensagem de erro de uso (já
    /// com o texto "Error: ...").
    Usage {
        notes: Vec<String>,
        message: String,
    },
    /// O jar aceita a linha, mas ela pede o que o binário não executa: cada pedido, em ordem.
    Unsupported(Vec<String>),
}

/// Lê a linha de comando (sem o nome do programa), com as variáveis de ambiente do processo.
pub fn parse(args: &[String]) -> Parsed {
    parse_in(args, &|name| std::env::var(name).ok())
}

/// Lê a linha de comando com `lookup` no lugar do ambiente: uma opção `--tlcrs-max-*` vale mais
/// que a variável `TLCRS_MAX_*` do mesmo limite.
pub fn parse_in(args: &[String], lookup: &dyn Fn(&str) -> Option<String>) -> Parsed {
    // A ajuda vale antes de qualquer outra leitura: nunca falha por causa do resto da linha.
    if let Some(words) = help_llm_request(args) {
        return Parsed::HelpLlm { words };
    }
    if let Some(topic) = help_request(args) {
        return Parsed::Help { topic };
    }
    // O comando do histórico não tem módulo nem verificação: é lido à parte.
    if args.first().map(String::as_str) == Some("--tlcrs-runs") {
        return match crate::history::command::parse(&args[1..]) {
            Ok(parsed) => Parsed::Runs {
                home: parsed.home,
                command: parsed.command,
            },
            Err(message) => Parsed::Usage {
                notes: Vec::new(),
                message,
            },
        };
    }
    if let Some(sub) = crate::subcmd::try_parse(args, lookup) {
        return match sub {
            Ok(cmd) => Parsed::Subcommand(cmd),
            Err(message) => Parsed::Usage {
                notes: Vec::new(),
                message,
            },
        };
    }
    let mut reader = Reader {
        args,
        index: 0,
        main_file: None,
        config_file: None,
        fp_index: None,
        seed: None,
        check_deadlock: true,
        workers: 1,
        workers_asked: None,
        workers_min: None,
        workers_max: None,
        max_set_size: None,
        warnings: true,
        lncheck: tla_check::LnCheck::Default,
        terse: false,
        continuation: false,
        use_view: false,
        depth: None,
        simulate: false,
        trace_num: None,
        trace_file: None,
        dfid: None,
        cleanup: false,
        difftrace: false,
        tool: false,
        debug: false,
        generate_spec_te: false,
        aril: None,
        coverage: None,
        checkpoint: None,
        recover: None,
        metadir: None,
        dump: None,
        user_file: None,
        notes: Vec::new(),
        unsupported: Vec::new(),
        limits: Requested::default(),
        history: history_request::Requested::default(),
        priority: None,
        llm_ux: crate::llm::Requested::default(),
        ext: ext::Requested::default(),
        hashed: Vec::new(),
    };
    match reader.read() {
        Ok(()) => reader.finish(lookup),
        Err(Stop::Usage(message)) => Parsed::Usage {
            notes: reader.notes,
            message,
        },
    }
}

enum Stop {
    Usage(String),
}

fn usage<T>(message: impl Into<String>) -> Result<T, Stop> {
    Err(Stop::Usage(message.into()))
}

struct Reader<'a> {
    args: &'a [String],
    index: usize,
    main_file: Option<String>,
    config_file: Option<String>,
    fp_index: Option<usize>,
    seed: Option<i64>,
    check_deadlock: bool,
    workers: usize,
    /// `-workers` quando apareceu: `Some` é o valor que vale sobre o ambiente e o percentual.
    workers_asked: Option<usize>,
    /// `-workers-min`.
    workers_min: Option<usize>,
    /// `-workers-max`.
    workers_max: Option<usize>,
    max_set_size: Option<usize>,
    warnings: bool,
    lncheck: tla_check::LnCheck,
    terse: bool,
    continuation: bool,
    use_view: bool,
    depth: Option<i32>,
    simulate: bool,
    trace_num: Option<i64>,
    trace_file: Option<String>,
    dfid: Option<i32>,
    cleanup: bool,
    difftrace: bool,
    tool: bool,
    debug: bool,
    generate_spec_te: bool,
    aril: Option<i64>,
    coverage: Option<i32>,
    checkpoint: Option<i32>,
    recover: Option<String>,
    metadir: Option<String>,
    dump: Option<tla_check::DumpOptions>,
    user_file: Option<String>,
    notes: Vec<String>,
    unsupported: Vec<String>,
    limits: Requested,
    history: history_request::Requested,
    priority: Option<crate::priority::Level>,
    llm_ux: crate::llm::Requested,
    ext: ext::Requested,
    hashed: Vec<(String, String)>,
}

impl Reader<'_> {
    fn read(&mut self) -> Result<(), Stop> {
        while self.index < self.args.len() {
            let option = self.args[self.index].clone();
            self.index += 1;
            self.option(&option)?;
        }
        Ok(())
    }

    fn finish(mut self, lookup: &dyn Fn(&str) -> Option<String>) -> Parsed {
        let Some(main_file) = self.main_file.clone() else {
            return Parsed::Usage {
                notes: self.notes,
                message: "Error: Missing input TLA+ module.".to_string(),
            };
        };
        let filled = limits::fill_from_environment(&mut self.limits, lookup)
            .and_then(|()| history_request::fill_from_environment(&mut self.history, lookup))
            .and_then(|()| fill_priority(&mut self.priority, lookup))
            .and_then(|()| self.llm_ux.fill_from_environment(lookup))
            .and_then(|()| self.ext.fill_env(lookup, &mut self.hashed));
        if let Err(message) = filled {
            return Parsed::Usage {
                notes: self.notes,
                message,
            };
        }
        // O conjunto de threads (card CD-TLARS-092): a opção, o ambiente ou um quarto dos núcleos.
        let (pool, pool_explicit) = match self.resolve_pool(lookup) {
            Ok(pair) => pair,
            Err(message) => {
                return Parsed::Usage {
                    notes: self.notes,
                    message,
                }
            }
        };
        if !self.unsupported.is_empty() {
            return Parsed::Unsupported(self.unsupported);
        }
        Parsed::Run(RunOptions {
            main_file,
            config_file: self.config_file,
            fp_index: self.fp_index,
            seed: self.seed,
            check_deadlock: self.check_deadlock,
            workers: self.workers,
            pool,
            pool_explicit,
            max_set_size: self.max_set_size,
            warnings: self.warnings,
            lncheck: self.lncheck,
            terse: self.terse,
            continuation: self.continuation,
            use_view: self.use_view,
            depth: self.depth,
            simulate: self.simulate,
            trace_num: self.trace_num,
            trace_file: self.trace_file,
            dfid: self.dfid,
            cleanup: self.cleanup,
            difftrace: self.difftrace,
            tool: self.tool || self.generate_spec_te,
            debug: self.debug,
            generate_spec_te: self.generate_spec_te,
            aril: self.aril,
            coverage: self.coverage,
            checkpoint: self.checkpoint,
            recover: self.recover,
            metadir: self.metadir,
            dump: self.dump,
            user_file: self.user_file,
            notes: self.notes,
            limits: self.limits,
            history: self.history,
            priority: self.priority,
            llm_ux: self.llm_ux,
            ext: self.ext,
            hashed: self.hashed,
        })
    }

    /// O argumento seguinte, se houver (consome-o).
    fn value(&mut self) -> Option<String> {
        let value = self.args.get(self.index).cloned();
        if value.is_some() {
            self.index += 1;
        }
        value
    }

    fn option(&mut self, option: &str) -> Result<(), Stop> {
        if option.starts_with("--tlcrs-") {
            return self.tlcrs(option);
        }
        match option {
            "-simulate" => {
                self.simulate = true;
                self.hashed.push(("-simulate".to_string(), "1".to_string()));
                // Os argumentos `num=` e `file=` só entram se houver mais um argumento depois.
                let takes_arguments = self.index + 1 < self.args.len()
                    && (self.args[self.index].contains("file=")
                        || self.args[self.index].contains("num="));
                if takes_arguments {
                    let arguments = self.args[self.index].clone();
                    self.index += 1;
                    self.simulate_arguments(&arguments)?;
                }
            }
            "-modelcheck" => {}
            "-debug" => {
                self.debug = true;
                self.hashed.push(("-debug".to_string(), "1".to_string()));
            }
            "-tool" => {
                self.tool = true;
                self.hashed.push(("-tool".to_string(), "1".to_string()));
            }
            "-difftrace" => {
                self.difftrace = true;
                self.hashed
                    .push(("-difftrace".to_string(), "1".to_string()));
            }
            // O binário não guarda estado em disco: não há a pasta `states` que o jar apaga.
            "-cleanup" => self.cleanup = true,
            "-terse" => {
                self.terse = true;
                self.hashed.push(("-terse".to_string(), "1".to_string()));
            }
            "-continue" => {
                self.continuation = true;
                self.hashed.push(("-continue".to_string(), "1".to_string()));
            }
            "-view" => {
                self.use_view = true;
                self.hashed.push(("-view".to_string(), "1".to_string()));
            }
            "-nowarning" => {
                self.warnings = false;
                self.hashed
                    .push(("-nowarning".to_string(), "1".to_string()));
            }
            // O controle do gzip dos fluxos de valores só vale para o disco, que o binário não usa.
            "-gzip" => {}
            "-deadlock" => {
                self.check_deadlock = false;
                self.hashed.push(("-deadlock".to_string(), "1".to_string()));
            }
            "-generateSpecTE" => {
                self.generate_spec_te = true;
                self.hashed
                    .push(("-generateSpecTE".to_string(), "1".to_string()));
                if self.args.get(self.index).map(String::as_str) == Some("nomonolith") {
                    self.index += 1;
                }
            }
            "-lncheck" => match self.value() {
                // O jar desliga a periódica em `final` e em `seqfinal` (`TLCGlobals.doLiveness`);
                // qualquer outro texto mantém a checagem periódica.
                Some(value) => {
                    self.lncheck = if value.eq_ignore_ascii_case("final")
                        || value.eq_ignore_ascii_case("seqfinal")
                    {
                        tla_check::LnCheck::Final
                    } else {
                        tla_check::LnCheck::Default
                    };
                }
                None => {
                    return usage("Error: expect a strategy such as final for -lncheck option.")
                }
            },
            "-config" => match self.value() {
                Some(file) => {
                    self.config_file = Some(file.strip_suffix(".cfg").unwrap_or(&file).to_string());
                }
                None => return usage("Error: expect a file name for -config option."),
            },
            "-dump" => self.dump()?,
            "-coverage" => self.coverage()?,
            "-checkpoint" => self.checkpoint()?,
            "-depth" => self.depth_opt()?,
            "-seed" => self.seed_opt()?,
            "-aril" => self.aril_opt()?,
            "-maxSetSize" => self.max_set_size()?,
            "-recover" => match self.value() {
                Some(dir) => {
                    self.recover = Some(dir);
                    self.hashed.push(("-recover".to_string(), "1".to_string()));
                }
                None => {
                    return usage("Error: need to specify the metadata directory for recovery.")
                }
            },
            "-metadir" => match self.value() {
                Some(dir) => self.metadir = Some(dir),
                None => return usage("Error: need to specify the metadata directory."),
            },
            "-userFile" => self.user_file()?,
            "-workers" => self.workers()?,
            // Só do tla-rs (card CD-TLARS-092): o piso e o teto do conjunto de threads. Ficam fora
            // do texto selado da ajuda, que é o do jar.
            "-workers-min" => self.workers_bound(true)?,
            "-workers-max" => self.workers_bound(false)?,
            "-dfid" => self.dfid()?,
            "-fp" => self.fp()?,
            "-fpmem" => self.fpmem()?,
            "-fpbits" => self.fpbits()?,
            _ if spec_te::turns_off_spec(option) => {
                self.generate_spec_te = false;
                self.hashed.retain(|(name, _)| name != "-generateSpecTE");
            }
            _ if spec_te::turns_off_binary_trace(option) => {}
            _ => self.positional(option)?,
        }
        Ok(())
    }

    /// Uma opção que o jar não conhece, ou o nome do módulo.
    fn positional(&mut self, argument: &str) -> Result<(), Stop> {
        if argument.starts_with('-') {
            return usage(format!("Error: unrecognized option: {argument}"));
        }
        if let Some(first) = &self.main_file {
            return usage(format!(
                "Error: more than one input files: {first} and {argument}"
            ));
        }
        self.main_file = Some(
            argument
                .strip_suffix(".tla")
                .unwrap_or(argument)
                .to_string(),
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tlcrs_tests;
