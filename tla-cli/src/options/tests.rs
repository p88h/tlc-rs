use super::numbers::parse_double;
use super::*;

pub(super) fn parse_line(line: &str) -> Parsed {
    let args: Vec<String> = line.split_whitespace().map(String::from).collect();
    parse_in(&args, &|_| None)
}

pub(super) fn run(line: &str) -> RunOptions {
    match parse_line(line) {
        Parsed::Run(options) => options,
        other => panic!("{line}: esperava Run, veio {other:?}"),
    }
}

pub(super) fn usage_text(line: &str) -> String {
    match parse_line(line) {
        Parsed::Usage { message, .. } => message,
        other => panic!("{line}: esperava Usage, veio {other:?}"),
    }
}

#[test]
fn the_asb_call_and_the_oracle_call_are_runs() {
    let asb = run("-config /w/Ok.cfg Ok.tla");
    assert_eq!(asb.main_file, "Ok");
    assert_eq!(asb.config_file.as_deref(), Some("/w/Ok"));
    assert!(asb.check_deadlock && asb.fp_index.is_none() && asb.seed.is_none());
    let harness = run("-workers 1 -fp 0 -seed 1 -metadir /w/meta -config /w/Ok.cfg Ok.tla");
    assert_eq!((harness.fp_index, harness.seed), (Some(0), Some(1)));
    assert!(!run("-deadlock Ok.tla").check_deadlock);
    assert_eq!(run("Ok").main_file, "Ok", "a extensão é opcional");
    assert_eq!(run("-modelcheck Ok.tla").main_file, "Ok");
}

#[test]
fn the_errors_of_use_have_the_texts_of_the_jar() {
    assert_eq!(parse_line("-help"), Parsed::Help { topic: None });
    assert_eq!(parse_line("Ok.tla -h"), help_of("Ok.tla"));
    assert_eq!(usage_text(""), "Error: Missing input TLA+ module.");
    assert_eq!(
        usage_text("-bogus Ok.tla"),
        "Error: unrecognized option: -bogus"
    );
    assert_eq!(
        usage_text("Ok.tla Ok.tla"),
        "Error: more than one input files: Ok and Ok.tla"
    );
    assert_eq!(
        usage_text("Ok.tla -config"),
        "Error: expect a file name for -config option."
    );
    assert_eq!(
        usage_text("-workers"),
        "Error: expect an integer or 'auto' for -workers option."
    );
    assert_eq!(
        usage_text("-workers 0 Ok.tla"),
        "Error: at least one worker required."
    );
    assert_eq!(
        usage_text("-workers -1 Ok.tla"),
        "Error: at least one worker required."
    );
    assert_eq!(
        usage_text("-workers abc Ok.tla"),
        "Error: worker number or 'auto' required. But encountered abc"
    );
    assert_eq!(
        usage_text("-fp"),
        "Error: expect an integer for -fp option."
    );
    assert_eq!(
        usage_text("-fp abc Ok.tla"),
        "Error: A number for -fp is required. But encountered abc"
    );
    assert_eq!(
        usage_text("-fp 131 Ok.tla"),
        "Error: The number for -fp must be between 0 and 130 (inclusive)."
    );
    assert_eq!(
        usage_text("-fp -1 Ok.tla"),
        "Error: The number for -fp must be between 0 and 130 (inclusive)."
    );
    assert_eq!(usage_text("-seed"), "Error: seed required.");
    assert_eq!(
        usage_text("-seed abc Ok.tla"),
        "Error: An integer for seed required. But encountered abc"
    );
    assert_eq!(
        usage_text("-metadir"),
        "Error: need to specify the metadata directory."
    );
}

#[test]
fn the_user_file_is_kept_and_hashed() {
    let user_file = run("-userFile /w/u.out Ok.tla");
    assert_eq!(user_file.user_file.as_deref(), Some("/w/u.out"));
    assert!(user_file
        .hashed
        .contains(&("-userFile".to_string(), "1".to_string())));
    assert_eq!(run("Ok.tla").user_file, None);
    assert_eq!(
        usage_text("-userFile"),
        "Error: need to specify the full qualified file."
    );
}

#[test]
fn the_debug_flag_is_kept_and_hashed() {
    assert!(run("-debug Ok.tla").debug);
    assert!(run("-debug Ok.tla")
        .hashed
        .contains(&("-debug".to_string(), "1".to_string())));
    assert!(!run("Ok.tla").debug);
}

#[test]
fn the_dfid_level_is_kept_and_hashed() {
    let dfid = run("-dfid 3 Ok.tla");
    assert_eq!(dfid.dfid, Some(3));
    assert!(dfid
        .hashed
        .contains(&("-dfid".to_string(), "3".to_string())));
    assert_eq!(run("-dfid 0 Ok.tla").dfid, Some(0), "0 desliga o laço");
    assert_eq!(run("Ok.tla").dfid, None);
}

#[test]
fn the_checkpoint_and_recover_options_are_parsed_and_kept() {
    let checkpoint = run("-checkpoint 5 -metadir /w/meta Ok.tla");
    assert_eq!(checkpoint.checkpoint, Some(5));
    assert_eq!(checkpoint.metadir.as_deref(), Some("/w/meta"));
    assert_eq!(run("-checkpoint 0 Ok.tla").checkpoint, Some(0), "0 desliga");
    assert_eq!(run("Ok.tla").checkpoint, None);
    assert_eq!(usage_text("-checkpoint -1 Ok.tla"), CHECKPOINT_NEGATIVE);
    assert_eq!(usage_text("-checkpoint abc Ok.tla"), CHECKPOINT_NOT_INT);
    let recover = run("-recover /w/ckpt Ok.tla");
    assert_eq!(recover.recover.as_deref(), Some("/w/ckpt"));
    assert_eq!(run("Ok.tla").recover, None);
    assert_eq!(
        usage_text("-recover"),
        "Error: need to specify the metadata directory for recovery."
    );
}

const CHECKPOINT_NEGATIVE: &str = "Error: expect a nonnegative integer for -checkpoint option.";
const CHECKPOINT_NOT_INT: &str =
    "Error: An integer for checkpoint interval is required. But encountered abc";

#[test]
fn generate_spec_te_turns_on_the_tool_protocol_like_the_jar() {
    let generated = run("-generateSpecTE nomonolith -config /w/Ok.cfg Ok.tla");
    assert!(generated.generate_spec_te && generated.tool);
    assert_eq!(generated.main_file, "Ok");
    assert!(!run("-tool Ok.tla").generate_spec_te);
    assert!(!run("Ok.tla").generate_spec_te);
}

#[test]
fn the_simulator_arguments_are_read_like_the_jar_does() {
    let simulate = run("-simulate num=3,file=/w/trace Ok.tla");
    assert!(simulate.simulate);
    assert_eq!(simulate.trace_num, Some(3));
    assert_eq!(simulate.trace_file.as_deref(), Some("/w/trace"));
    // Sem `num=`, o jar gera traças para sempre (`Long.MAX_VALUE`).
    let endless = run("-simulate Ok.tla");
    assert!(endless.simulate && endless.trace_num.is_none());
    assert_eq!(endless.trace_file, None);
    // Os argumentos só entram quando há mais um argumento depois, como no `handleParameters`:
    // no fim da linha, `num=3` vira um segundo arquivo de entrada.
    assert_eq!(
        usage_text("Ok.tla -simulate num=3"),
        "Error: more than one input files: Ok and num=3"
    );
    assert!(!run("-modelcheck Ok.tla").simulate);
    let file_first = run("-simulate file=/w/first,num=2 Ok.tla");
    assert_eq!(file_first.trace_num, Some(2));
    assert_eq!(file_first.trace_file.as_deref(), Some("/w/first"));
}

#[test]
fn the_dump_and_difftrace_artifacts_are_parsed_as_the_jar_does() {
    let dotted = run("-dump dot,colorize,actionlabels x.dot -difftrace Ok.tla");
    let dump = dotted.dump.expect("o -dump entra nas opções");
    assert_eq!(dump.file, "x.dot");
    assert!(dump.dot && dump.colorize && dump.action_labels);
    assert!(!dump.snapshot);
    assert!(dotted.difftrace);
    // O nome ganha o sufixo do formato quando não o traz (`getDumpFile`).
    let plain = run("-dump x Ok.tla");
    let dump = plain.dump.expect("o -dump entra nas opções");
    assert_eq!(dump.file, "x.dump");
    assert!(!dump.dot && !dump.colorize && !dump.action_labels);
    let snapshot = run("-dump dot,snapshot x.dot Ok.tla");
    assert!(snapshot.dump.expect("o -dump entra nas opções").snapshot);
    let quiet = run("Ok.tla");
    assert!(quiet.dump.is_none() && !quiet.difftrace);
    // `-coverage`: aceito, e `0` também liga a coleta (`isCoverageEnabled` é `>= 0`).
    assert_eq!(run("-coverage 1 Ok.tla").coverage, Some(1));
    assert_eq!(run("-coverage 0 Ok.tla").coverage, Some(0));
    assert_eq!(run("Ok.tla").coverage, None);
    // `-tool` e `-aril`: aceitos. O `-tool` muda a saída (protocolo do Toolbox) e o `-aril` é
    // no-op no model checking (só o `-simulate` o usa, `TLC.java:1042`).
    assert!(run("-tool Ok.tla").tool);
    assert_eq!(run("-aril 3 Ok.tla").aril, Some(3));
    assert!(!run("Ok.tla").tool);
    assert_eq!(run("Ok.tla").aril, None);
}

#[test]
fn the_options_of_search_and_printing_are_executed_not_refused() {
    let options = run("-depth 3 -terse -continue -view -cleanup Ok.tla");
    assert_eq!(options.depth, Some(3));
    assert!(options.terse && options.continuation && options.use_view && options.cleanup);
    let plain = run("Ok.tla");
    assert_eq!(plain.depth, None);
    assert!(!(plain.terse || plain.continuation || plain.use_view || plain.cleanup));
    // Só as três que mudam a saída entram no hash do trabalho.
    let hashed: Vec<&str> = options
        .hashed
        .iter()
        .map(|(name, _)| name.as_str())
        .collect();
    assert_eq!(hashed, ["-terse", "-continue", "-view"]);
}

#[test]
fn the_options_whose_effect_the_binary_reproduces_are_executed_not_refused() {
    let options = run("-workers 4 -nowarning -maxSetSize 50 -gzip -fpbits 3 -fpmem 0.5 Ok.tla");
    assert_eq!(options.workers, 4);
    assert!(!options.warnings);
    assert_eq!(options.max_set_size, Some(50));
    assert!(options.notes.is_empty(), "a fração de memória não avisa");
    let auto = run("-workers auto Ok.tla");
    assert!(auto.workers >= 1);
    assert_eq!(run("Ok.tla").workers, 1);
    assert!(run("Ok.tla").warnings);
}

#[test]
fn the_pool_size_comes_from_the_option_then_the_environment_then_a_quarter_of_the_cores() {
    // O teto padrao e o numero de nucleos da maquina, entao a assercao usa o menor dos dois:
    // o runner do CI tem menos nucleos que esta maquina (falhou em 2026-12-03 por isso).
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    // A opção é a do jar; o conjunto tem o tamanho dela ou o teto da máquina.
    assert_eq!(run("-workers 4 Ok.tla").pool, 4.min(cores));
    assert_eq!(run("-workers 1 Ok.tla").pool, 1, "a régua passa -workers 1");
    let environment = [("TLARS_WORKERS", "6")];
    let Parsed::Run(options) = with_environment("Ok.tla", &environment) else {
        panic!("esperava Run");
    };
    assert_eq!(
        (options.workers, options.pool),
        (1, 6.min(cores)),
        "o resumo fica em 1"
    );
    let Parsed::Run(options) = with_environment("-workers 2 Ok.tla", &environment) else {
        panic!("esperava Run");
    };
    assert_eq!(
        options.pool,
        2.min(cores),
        "a opção vale mais que a variável"
    );
    // Sem opção nem variável, um quarto dos núcleos; com o piso padrão de 1.
    let default = run("Ok.tla");
    assert!(default.pool >= 1);
    assert_eq!(default.pool, ((cores * 25 + 50) / 100).max(1));
}

#[test]
fn the_floor_and_the_ceiling_clamp_the_pool_and_a_crossed_pair_is_an_error_of_use() {
    let clamped = run("-workers 1 -workers-min 3 -workers-max 9 Ok.tla");
    assert_eq!(clamped.pool, 3);
    let capped = run("-workers 64 -workers-max 5 Ok.tla");
    assert_eq!(capped.pool, 5);
    let message = usage_text("-workers-min 8 -workers-max 2 Ok.tla");
    assert!(
        message.contains("floor (8) is above the worker ceiling (2)"),
        "{message}"
    );
    let environment = [("TLARS_WORKERS_MAX", "0")];
    match with_environment("Ok.tla", &environment) {
        Parsed::Usage { message, .. } => {
            assert!(message.contains("TLARS_WORKERS_MAX"), "{message}")
        }
        other => panic!("esperava Usage, veio {other:?}"),
    }
}

#[test]
fn an_absolute_fpmem_value_prints_the_deprecation_before_the_version_line() {
    let options = run("-fpmem 100 Ok.tla");
    assert_eq!(options.notes.len(), 1);
    assert!(options.notes[0]
        .starts_with("Using -fpmem with an abolute memory value has been deprecated."));
    match parse_line("-fpmem 100 -bogus Ok.tla") {
        Parsed::Usage { notes, message } => {
            assert_eq!(notes.len(), 1, "o jar já tinha escrito a depreciação");
            assert_eq!(message, "Error: unrecognized option: -bogus");
        }
        other => panic!("esperava Usage, veio {other:?}"),
    }
}

#[test]
fn an_error_of_use_comes_before_an_unsupported_option() {
    // O jar lê a linha inteira: o erro vem do que ele recusa, não do que o binário não faz.
    assert_eq!(
        usage_text("-workers 2 -bogus Ok.tla"),
        "Error: unrecognized option: -bogus"
    );
    assert_eq!(usage_text("-continue"), "Error: Missing input TLA+ module.");
}

#[test]
fn the_numeric_checks_follow_the_jar_including_the_overflow_of_the_minutes() {
    assert_eq!(
        usage_text("-coverage"),
        "Error: coverage report interval required."
    );
    assert_eq!(
        usage_text("-coverage x Ok.tla"),
        "Error: An integer for coverage report interval required. But encountered x"
    );
    assert_eq!(
        usage_text("-coverage -1 Ok.tla"),
        "Error: expect a nonnegative integer for -coverage option."
    );
    assert_eq!(
        usage_text("-checkpoint -1 Ok.tla"),
        "Error: expect a nonnegative integer for -checkpoint option."
    );
    assert_eq!(
        usage_text("-checkpoint x Ok.tla"),
        "Error: An integer for checkpoint interval is required. But encountered x"
    );
    assert_eq!(
        usage_text("-checkpoint"),
        "Error: checkpoint interval required."
    );
    assert_eq!(
        usage_text("-depth x Ok.tla"),
        "Error: An integer for trace length required. But encountered x"
    );
    assert_eq!(
        usage_text("-maxSetSize 0 Ok.tla"),
        "Error: Value in interval [0, 2147483647] for maxSetSize required. But encountered 0"
    );
    assert_eq!(
        usage_text("-dfid -1 Ok.tla"),
        "Error: expect a nonnegative integer for -dfid option."
    );
    assert_eq!(
        usage_text("-dfid x Ok.tla"),
        "Errorexpect a nonnegative integer for -dfid option. But encountered x"
    );
    assert_eq!(
        usage_text("-fpbits 31 Ok.tla"),
        "Error: Value in interval [0, 30] for fpbits required. But encountered 31"
    );
    assert_eq!(
        usage_text("-fpmem -1 Ok.tla"),
        "Error: An positive integer or a fraction for fpset memory size/percentage required. But encountered -1"
    );
    // 40000000 minutos em milissegundos estouram `int` e viram negativos no Java.
    assert_eq!(
        usage_text("-coverage 40000000 Ok.tla"),
        "Error: expect a nonnegative integer for -coverage option."
    );
}

#[test]
fn the_java_number_formats_are_respected() {
    assert_eq!(parse_int("+5"), Some(5));
    assert_eq!(parse_int("-5"), Some(-5));
    assert_eq!(parse_int("5.0"), None);
    assert_eq!(parse_int(" 5"), None);
    assert_eq!(parse_int("2147483648"), None);
    assert_eq!(parse_long("9223372036854775807"), Some(i64::MAX));
    assert_eq!(parse_long("1e3"), None);
    assert_eq!(parse_double(" 0.5 "), Some(0.5));
    assert_eq!(parse_double("1e-2"), Some(0.01));
    assert_eq!(parse_double("2d"), Some(2.0));
    assert_eq!(parse_double("inf"), None);
    assert_eq!(parse_double("nan"), None);
    assert!(parse_double("NaN").is_some_and(f64::is_nan));
    assert_eq!(parse_double("Infinity"), Some(f64::INFINITY));
}

pub(super) fn with_environment(line: &str, variables: &[(&str, &str)]) -> Parsed {
    let args: Vec<String> = line.split_whitespace().map(String::from).collect();
    let variables: Vec<(String, String)> = variables
        .iter()
        .map(|(name, value)| (name.to_string(), value.to_string()))
        .collect();
    parse_in(&args, &|name| {
        variables
            .iter()
            .find(|(candidate, _)| candidate == name)
            .map(|(_, value)| value.clone())
    })
}

#[test]
fn the_three_help_flags_ask_for_the_help_wherever_they_are_on_the_line() {
    for flag in ["-h", "-help", "--help"] {
        assert_eq!(parse_line(flag), Parsed::Help { topic: None });
        assert_eq!(parse_line(&format!("Ok.tla {flag}")), help_of("Ok.tla"));
        assert_eq!(parse_line(&format!("-workers {flag}")), help_of("-workers"));
        assert_eq!(
            parse_line(&format!("{flag} Ok.tla")),
            Parsed::Help { topic: None }
        );
    }
}

fn help_llm_of(words: &[&str]) -> Parsed {
    Parsed::HelpLlm {
        words: words.iter().map(|word| word.to_string()).collect(),
    }
}

#[test]
fn help_llm_takes_everything_after_it_as_the_request_wherever_it_is_on_the_line() {
    assert_eq!(parse_line("--help-llm"), help_llm_of(&[]));
    assert_eq!(
        parse_line("--help-llm -workers"),
        help_llm_of(&["-workers"])
    );
    assert_eq!(
        parse_line("--help-llm --tlcrs-runs show --stdout"),
        help_llm_of(&["--tlcrs-runs", "show", "--stdout"])
    );
    // Antes dele a linha não conta, nem mesmo uma opção que o jar recusaria.
    assert_eq!(
        parse_line("Ok.tla -bogus --help-llm -workers 4"),
        help_llm_of(&["-workers", "4"])
    );
    // Valor da opção que vem antes: o pedido de ajuda vale como o `-h`.
    assert_eq!(
        parse_line("-config --help-llm show"),
        help_llm_of(&["show"])
    );
}

#[test]
fn help_llm_is_worth_more_than_the_other_help_flags_and_reads_them_as_topics() {
    assert_eq!(
        parse_line("-h --help-llm -workers"),
        help_llm_of(&["-workers"])
    );
    assert_eq!(parse_line("--help-llm -h"), help_llm_of(&["-h"]));
    assert_eq!(
        parse_line("--help-llm -workers --help"),
        help_llm_of(&["-workers", "--help"])
    );
    // A primeira ocorrência vale; o resto, inclusive outro `--help-llm`, é palavra do pedido.
    assert_eq!(
        parse_line("--help-llm --help-llm"),
        help_llm_of(&["--help-llm"])
    );
}

#[test]
fn help_llm_is_an_exact_argument_and_does_not_change_the_other_help_flags() {
    for line in ["--help-llmx Ok.tla", "-help-llm Ok.tla", "--help-ll Ok.tla"] {
        assert!(
            !matches!(parse_line(line), Parsed::HelpLlm { .. }),
            "{line}"
        );
    }
    assert_eq!(parse_line("-workers -h"), help_of("-workers"));
}

#[test]
fn the_help_is_read_before_anything_else_so_it_never_fails_for_the_rest_of_the_line() {
    // O jar leria `-h` como o valor da opção que vem antes e daria o erro de uso.
    for (line, topic) in [
        ("-config -h", "-config"),
        ("-fp -h", "-fp"),
        ("-seed --help", "-seed"),
        ("-workers -help", "-workers"),
        ("--tlcrs-max-time -h", "--tlcrs-max-time"),
        ("-metadir -h", "-metadir"),
        ("-bogus -h", "-bogus"),
        ("-fp 999 -workers 0 -h", "0"),
        ("Ok.tla Ok.tla -h", "Ok.tla"),
    ] {
        assert_eq!(parse_line(line), help_of(topic), "{line}");
    }
    // O último pedido manda: `-h -h` é a ajuda do tópico `-h`.
    assert_eq!(parse_line("-h -h"), help_of("-h"));
    assert_eq!(parse_line("-help --help"), help_of("-help"));
    assert_eq!(parse_line("-h Ok.tla"), Parsed::Help { topic: None });
}

#[test]
fn the_help_flags_are_exact_arguments_not_prefixes() {
    assert_eq!(
        usage_text("-helpme Ok.tla"),
        "Error: unrecognized option: -helpme"
    );
    assert_eq!(usage_text("-hh Ok.tla"), "Error: unrecognized option: -hh");
    assert_eq!(
        usage_text("--helper Ok.tla"),
        "Error: unrecognized option: --helper"
    );
}

pub(super) fn help_of(topic: &str) -> Parsed {
    Parsed::Help {
        topic: Some(topic.to_string()),
    }
}
