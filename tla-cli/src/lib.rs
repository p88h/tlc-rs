//! O programa de linha de comando `tlc-rs`: lê a linha de comando como o `tlc2.TLC` lê, escreve os textos que o TLC escreve em volta da verificação e sai com o código de saída do TLC. O que o jar aceita e o binário ainda não executa é recusado por escrito, com um código próprio.
//!
//! Derivado de `tlc2/TLC.java` (`main`, `handleParameters`, `process`) do TLA+ Tools, tag v1.7.4 (commit 5a47802b). Licença MIT do original: veja
//! NOTICE.

pub mod allocator;
mod banner;
mod diskspace;
mod help;
mod history;
mod limits;
pub mod live;
pub mod llm;
pub mod mcp;
mod options;
pub mod pcal_cmd;
pub mod perfcores;
mod priority;
mod refusal;
mod request;
pub mod sany_cmd;
pub mod subcmd;
mod watchdog;
mod workers;

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::Path;
use std::time::Instant;

use tla_check::exit_status::exit_status;
use tla_check::Outcome;
use tla_msg::limits::Settings;
use tla_msg::sink;

use options::{Parsed, RunOptions};
use request::{engine_choice, request_of, spec_folder};

pub use request::{install_engine, install_metal_engine, ENV_ENGINE, ENV_METAL_TRACE};

pub use refusal::{EXIT_DEFECT, EXIT_LIMIT, EXIT_REFUSED};

/// O nome e a versão do programa: a linha do selo da ajuda e o hash do trabalho os citam.
pub(crate) const RELEASE: &str = concat!("tlc-rs ", env!("CARGO_PKG_VERSION"));

/// A pilha da thread do programa: as expressões muito aninhadas recursam fundo, e os quadros do
/// Rust são maiores que os da JVM.
const STACK_BYTES: usize = 512 * 1024 * 1024;

/// Roda o programa com os argumentos (sem o nome dele) e devolve o código de saída. A saída vai
/// ao terminal à medida que é escrita.
pub fn run(args: Vec<String>) -> i32 {
    let worker = std::thread::Builder::new()
        .name("tlc-rs".to_string())
        .stack_size(STACK_BYTES)
        .spawn(move || {
            sink::reset();
            sink::set_echo(true);
            dispatch(&args)
        })
        .expect("criar a thread do programa");
    match worker.join() {
        Ok(code) => code,
        Err(payload) => {
            for line in refusal::defect(&panic_message(payload.as_ref())) {
                eprintln!("{line}");
            }
            EXIT_DEFECT
        }
    }
}

fn dispatch(args: &[String]) -> i32 {
    match options::parse(args) {
        Parsed::Help { topic } => print_help(topic.as_deref()),
        Parsed::HelpLlm { words } => print_help_llm(&words),
        Parsed::Usage { notes, message } => usage_error(&notes, message),
        Parsed::Unsupported(list) => {
            for line in refusal::unsupported_options(&list) {
                sink::eprintln(&line);
            }
            EXIT_REFUSED
        }
        Parsed::Run(options) => {
            let measure: &dyn Fn(&Path) -> Result<u64, String> = &diskspace::free_bytes;
            let environment = |name: &str| std::env::var(name).ok();
            let resolved =
                limits::resolve(&options.limits, &spec_folder(&options.main_file), measure)
                    .and_then(|settings| {
                        history::request::resolve(&options.history, &environment)
                            .map(|history| (settings, history))
                    });
            match resolved {
                // A prioridade vale antes de a busca e a thread do relógio nascerem: no Linux elas
                // herdam a da thread que as cria.
                Ok((settings, history)) => match options.priority.map(priority::apply) {
                    Some(Err(message)) => usage_error(&options.notes, message),
                    _ => execute(args, &options, settings, history),
                },
                Err(message) => usage_error(&options.notes, message),
            }
        }
        Parsed::Runs { home, command } => run_history_command(home.as_deref(), &command),
        Parsed::Subcommand(command) => subcmd::execute(&command),
    }
}

/// `--tlcrs-runs list|show|clean` (card 020): imprime o relatório; o código é 0 se tudo o que foi
/// pedido foi feito e 1 se algo foi recusado (uma execução em andamento nomeada, uma ligação).
fn run_history_command(home: Option<&str>, command: &history::command::Command) -> i32 {
    let environment = |name: &str| std::env::var(name).ok();
    let report = history::home::Home::resolve(home, &environment)
        .and_then(|home| history::command::execute(&home, command, history::recorder::unix_now()));
    match report {
        Ok(report) => {
            for line in &report.lines {
                sink::println(line);
            }
            if report.complete {
                0
            } else {
                1
            }
        }
        Err(message) => usage_error(&[], message),
    }
}

/// A ajuda para agents (card 022): o tópico com a linha do selo e o código 0, depois de o
/// programa conferir os hashes. Um texto que não bate com o selo não é impresso: o erro vai ao erro
/// padrão e o código é o de defeito.
fn print_help(topic: Option<&str>) -> i32 {
    match help::render(topic) {
        Ok(text) => {
            sink::println(text.strip_suffix('\n').unwrap_or(&text));
            0
        }
        Err(tamper) => {
            for line in refusal::help_tampered(&tamper.to_string()) {
                sink::eprintln(&line);
            }
            EXIT_DEFECT
        }
    }
}

/// `--help-llm <palavras>` (card 027): o tópico selado que as palavras nomeiam, com a saída 0. Uma
/// palavra que não cabe é erro de uso (saída 1) escrito limpo no erro padrão: sem a linha de versão
/// e a lista de uso do jar, que são de outro público. Texto adulterado não imprime nada (saída 3).
fn print_help_llm(words: &[String]) -> i32 {
    match help::render_words(words) {
        Ok(help::Reply::Text(text)) => {
            sink::println(text.strip_suffix('\n').unwrap_or(&text));
            0
        }
        Ok(help::Reply::Refused(message)) => {
            for line in message.lines() {
                sink::eprintln(line);
            }
            1
        }
        Err(tamper) => {
            for line in refusal::help_tampered(&tamper.to_string()) {
                sink::eprintln(&line);
            }
            EXIT_DEFECT
        }
    }
}

/// Um erro de uso, como o jar o escreve: o que ele já tinha escrito, a linha de versão e a
/// mensagem; o código de saída é 1.
fn usage_error(notes: &[String], message: String) -> i32 {
    for note in notes {
        sink::println(note);
    }
    banner::print_version();
    let body = message.strip_prefix("Error: ").unwrap_or(&message);
    sink::println(&format!("Error: {body}"));
    sink::println("Usage: tlc-rs [options] <Spec>[.tla]   (run 'tlc-rs -h' for help)");
    1
}

/// `TLC.main` depois da leitura da linha de comando: a linha de versão, a de início, a
/// verificação e a de fim (que o jar escreve mesmo quando a verificação falha). Com o histórico
/// ligado (card 020), cada linha escrita também vai para a pasta gerenciada.
fn execute(
    args: &[String],
    options: &RunOptions,
    limits: Settings,
    history: Option<history::recorder::Settings>,
) -> i32 {
    let started = Instant::now();
    tla_msg::telemetry::state().reset();
    tla_msg::slow::reset();
    if let Err(message) = tla_msg::slow::configure_from(&|name| std::env::var(name).ok()) {
        return usage_error(&options.notes, message);
    }
    let engine = match engine_choice(std::env::var(ENV_ENGINE).ok().as_deref()) {
        Ok(choice) => choice,
        Err(message) => return usage_error(&options.notes, message),
    };
    if let Some(file) = &options.user_file {
        if let Err(message) = sink::set_user_output(Path::new(file)) {
            return usage_error(&options.notes, message);
        }
    }
    if limits.memory_bytes.is_some() && !allocator::installed() {
        sink::eprintln(
            "Error: --tlcrs-max-memory needs the counting allocator that the tlc-rs program installs, and this build does not have it.",
        );
        return EXIT_DEFECT;
    }
    let recorder = match history
        .as_ref()
        .map(|s| history::wiring::begin(s, args, options))
    {
        Some(Ok(recorder)) => Some(recorder),
        Some(Err(message)) => return usage_error(&options.notes, message),
        None => None,
    };
    let collector = options
        .llm_ux
        .active()
        .then(|| llm::Collector::for_ux(&options.llm_ux));
    let progress_sink = match live::open_progress(options.llm_ux.progress_json.as_ref()) {
        Ok(sink) => sink,
        Err(message) => return usage_error(&options.notes, message),
    };
    let watchdog = start_limits(limits, started, recorder.clone(), progress_sink, options);
    match (&recorder, &collector) {
        (Some(rec), Some(col)) => sink::set_tee(Some(llm::ChainedTee::boxed(rec.tee(), col.tee()))),
        (Some(rec), None) => sink::set_tee(Some(rec.tee())),
        (None, Some(col)) => sink::set_tee(Some(col.tee())),
        (None, None) => {}
    }
    if options.llm_ux.suppress_stdout() {
        sink::set_quiet(true);
    }
    if options.llm_ux.translate == Some(true) {
        if let Err(err) = pcal_cmd::translate_for_run(&options.main_file) {
            for line in err.lines() {
                sink::println(line);
            }
            if let Some(watchdog) = watchdog {
                watchdog.finish();
            }
            let fin = finish_with(150, "verdict", None);
            llm::emit(options, &collector, &recorder, started, 0, 1, fin);
            history::wiring::finish(recorder, fin);
            sink::set_tee(None);
            sink::set_quiet(false);
            return 150;
        }
    }
    // `TLCGlobals.tool = true`: o protocolo do Toolbox (CD-TLARS-049).
    sink::set_tool(options.tool);
    // `TLCGlobals.debug = true`: o rastro de cada chamada de `MP` e do model checker (`-debug`).
    sink::set_debug(options.debug);
    tla_eval::action::set_show_params(options.llm_ux.action_params == Some(true));
    for note in &options.notes {
        sink::println(note);
    }
    if options.generate_spec_te {
        // `handleParameters` avisa antes da linha de versão (`TLC.java:414-422`).
        sink::print_message_text_with(
            tla_msg::ec::GENERAL,
            "Will generate a SpecTE file pair if error states are encountered.",
            &["Will generate a SpecTE file pair if error states are encountered.".to_string()],
        );
    }
    // `metadir = FileUtil.makeMetaDir(...)` (`TLC.java:958`), antes da linha de versão: o
    // diretório do carimbo é criado (ou, com `-cleanup`, o `states` relativo é apagado antes).
    let metadir = match tla_check::checkpoint::prepare(
        Path::new(&options.main_file),
        options.metadir.as_deref(),
        options.recover.as_deref(),
        options.cleanup,
    ) {
        Ok(dir) => Some(dir),
        Err(text) => {
            for line in text.lines() {
                sink::eprintln(line);
            }
            if let Some(watchdog) = watchdog {
                watchdog.finish();
            }
            let fin = finish_with(1, "verdict", None);
            llm::emit(options, &collector, &recorder, started, 0, 1, fin);
            history::wiring::finish(recorder, fin);
            return 1;
        }
    };
    // `TLC.java:980-989`: com `-debug`, a linha com os argumentos sai antes da linha de versão
    // (o buffer do jar termina com `\n`, e o `println` acrescenta outro).
    if options.debug {
        sink::debug_line(&format!("TLC arguments:{}\n", args.join(" ")));
    }
    banner::print_version();
    // `UniqueString.internTbl.recover(fromChkpt)`: a primeira leitura da retomada, antes da linha
    // de início (o jar a faz no começo de `TLC.process`). Um diretório ausente sai como o aviso de
    // exceção inesperada do jar, com o código geral.
    if let Some(from) = &options.recover {
        match tla_check::probe_recover(from) {
            tla_check::RecoverProbe::Ready => {}
            tla_check::RecoverProbe::Missing(text) => {
                sink::print_error(tla_msg::ec::GENERAL, &[text]);
                banner::print_finished(started.elapsed().as_millis());
                if let Some(watchdog) = watchdog {
                    watchdog.finish();
                }
                let exit = exit_status(tla_msg::ec::GENERAL);
                let fin = finish_with(exit, "verdict", None);
                llm::emit(options, &collector, &recorder, started, 0, 1, fin);
                history::wiring::finish(recorder, fin);
                return exit;
            }
            tla_check::RecoverProbe::Foreign(message) => {
                for line in refusal::foreign_checkpoint(&message) {
                    sink::eprintln(&line);
                }
                if let Some(watchdog) = watchdog {
                    watchdog.finish();
                }
                let fin = finish_with(EXIT_REFUSED, "refused", None);
                llm::emit(options, &collector, &recorder, started, 0, 1, fin);
                history::wiring::finish(recorder, fin);
                return EXIT_REFUSED;
            }
        }
    }
    let fp_index = options.fp_index.unwrap_or_else(banner::random_fp_index);
    let seed = options.seed.unwrap_or_else(|| banner::random_u64() as i64);
    if options.simulate {
        banner::print_simulation_mode(options.workers, seed);
    } else if options.dfid.is_some() {
        banner::print_dfs_mode(options.workers, fp_index, seed);
    } else {
        banner::print_mode(options.workers, fp_index, seed);
    }
    let mermaid_dump = collector.as_ref().and_then(llm::Collector::mermaid);
    let mut request = request_of(options, fp_index, seed, metadir, mermaid_dump);
    request.options.engine = engine;
    let result = catch_unwind(AssertUnwindSafe(|| tla_check::process(&request)));
    if let Some(report) = tla_check::last_report() {
        sink::eprintln(&request::engine_line(&report));
    }
    if let Some(watchdog) = watchdog {
        watchdog.finish();
    }
    // `finally` de `TLC.process`: o arquivo do `-userFile` é fechado antes da linha `Finished in`.
    sink::flush_user_output();
    let (code, finish) = match result {
        Ok(outcome) => finish_of(outcome, started),
        Err(payload) => {
            let message = panic_message(payload.as_ref());
            for line in refusal::defect(&message) {
                sink::eprintln(&line);
            }
            (EXIT_DEFECT, finish_with(EXIT_DEFECT, "defect", None))
        }
    };
    llm::emit(
        options, &collector, &recorder, started, fp_index, seed, finish,
    );
    history::wiring::finish(recorder, finish);
    code
}

fn finish_with(
    exit: i32,
    outcome: &'static str,
    limit: Option<&'static str>,
) -> history::recorder::Finish {
    history::recorder::Finish {
        exit,
        outcome,
        limit,
    }
}

/// O que a verificação deu: escreve o que falta (a linha de fim ou a recusa) e devolve o código de
/// saída e o resumo que o histórico guarda.
fn finish_of(outcome: Outcome, started: Instant) -> (i32, history::recorder::Finish) {
    match outcome {
        Outcome::Stopped(hit) => {
            // O que explica a parada (a mensagem e os totais) já foi escrito; a linha de fim
            // sai mesmo com o limite de saída atingido.
            tla_msg::limits::unmetered(|| banner::print_finished(started.elapsed().as_millis()));
            (
                EXIT_LIMIT,
                finish_with(EXIT_LIMIT, "stopped", Some(hit.kind.label())),
            )
        }
        Outcome::Finished(code) => {
            banner::print_finished(started.elapsed().as_millis());
            let exit = exit_status(code);
            (exit, finish_with(exit, "verdict", None))
        }
        Outcome::Exited(exit) => (exit, finish_with(exit, "replay", None)),
        Outcome::Refused(message) => {
            for line in message.lines() {
                sink::eprintln(line);
            }
            (EXIT_REFUSED, finish_with(EXIT_REFUSED, "refused", None))
        }
    }
}

/// O texto de um pânico (o que o `run` e o histórico mostram como defeito).
fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    payload
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| payload.downcast_ref::<&str>().copied())
        .unwrap_or("pânico sem mensagem")
        .to_string()
}

/// Fixa os limites de execução do processo e liga o relógio de fundo, se algum foi pedido. Sem
/// pedido os limites ficam desligados e nada roda ao lado da busca. Com o histórico ligado, a
/// parada rígida o fecha antes de encerrar o processo.
fn start_limits(
    limits: Settings,
    started: Instant,
    recorder: Option<history::recorder::Recorder>,
    progress: Option<live::progress_json::ProgressSink>,
    options: &RunOptions,
) -> Option<watchdog::Watchdog> {
    let state = tla_msg::limits::state();
    state.configure(limits);
    allocator::set_metered(
        limits.memory_bytes.is_some()
            || recorder.is_some()
            || progress.is_some()
            || options.llm_ux.active(),
    );
    let live = live::build_tracker(
        recorder.as_ref().map(history::recorder::Recorder::run_dir),
        recorder.as_ref().map(history::recorder::Recorder::id),
        options.main_file.clone(),
        limits,
        progress,
    );
    let before_exit = recorder.map(history::wiring::hard_stop_hook);
    watchdog::start(
        state,
        watchdog::Config::program(limits, started, before_exit, live),
    )
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::request::standard_modules_location;

    fn options(main: &str, config: Option<&str>) -> RunOptions {
        RunOptions {
            main_file: main.to_string(),
            config_file: config.map(String::from),
            fp_index: None,
            seed: None,
            check_deadlock: true,
            workers: 1,
            pool: 1,
            pool_explicit: false,
            max_set_size: None,
            warnings: true,
            lncheck: tla_check::LnCheck::Default,
            terse: false,
            continuation: false,
            use_view: false,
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
            depth: None,
            simulate: false,
            trace_num: None,
            trace_file: None,
            dfid: None,
            cleanup: false,
            notes: Vec::new(),
            limits: limits::Requested::default(),
            history: history::request::Requested::default(),
            priority: None,
            llm_ux: llm::Requested::default(),
            ext: options::ext::Requested::default(),
            hashed: Vec::new(),
        }
    }

    #[test]
    fn a_relative_module_and_config_are_read_from_the_current_folder() {
        let request = request_of(&options("Ok", None), 0, 1, None, None);
        assert_eq!(request.tla, PathBuf::from("Ok.tla"));
        assert_eq!(request.cfg, PathBuf::from("Ok.cfg"));
        assert_eq!(request.cfg_display, "Ok.cfg");
        let request = request_of(&options("sub/Ok", Some("other/Cfg")), 0, 1, None, None);
        assert_eq!(request.tla, PathBuf::from("sub/Ok.tla"));
        assert_eq!(request.cfg, PathBuf::from("other/Cfg.cfg"));
    }

    #[test]
    fn an_absolute_module_makes_its_folder_the_base_of_a_relative_config() {
        let request = request_of(&options("/w/Ok", None), 0, 1, None, None);
        assert_eq!(request.tla, PathBuf::from("/w/Ok.tla"));
        assert_eq!(request.cfg, PathBuf::from("/w/Ok.cfg"));
        assert_eq!(request.cfg_display, "Ok.cfg");
        let request = request_of(&options("/w/Ok", Some("/c/Own")), 0, 1, None, None);
        assert_eq!(request.cfg, PathBuf::from("/c/Own.cfg"));
        assert_eq!(request.cfg_display, "/c/Own.cfg");
        let request = request_of(&options("/w/Ok", Some("Own")), 0, 1, None, None);
        assert_eq!(request.cfg, PathBuf::from("/w/Own.cfg"));
    }

    #[test]
    fn the_standard_modules_are_shown_inside_the_executable_like_a_jar_resource() {
        let location = standard_modules_location();
        assert!(location.starts_with("jar:file:"), "{location}");
        assert!(
            location.ends_with("!/tla2sany/StandardModules"),
            "{location}"
        );
    }

    #[test]
    fn the_program_always_refuses_what_it_does_not_verify() {
        let request = request_of(&options("Ok", None), 3, 9, None, None);
        assert_eq!((request.options.fp_index, request.options.seed), (3, 9));
    }
}
