//! O binário `tlc-rs` como processo, sobre as fixtures de linha de comando do `xtask`
//! (`xtask/cli-fixtures`). A comparação inteira com o jar, por SHA-256, é o `cli-check` do `xtask`;
//! estes testes seguram, sem Java, os comportamentos principais: as linhas de abertura e de fim, os
//! códigos de saída, as recusas e o texto de ajuda.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const VERSION_LINE: &str = "TLC2 Version 2.19 of 08 August 2024 (rev: 5a47802)";
const SUCCESS: &str = "Model checking completed. No error has been found.";

/// Uma pasta nova com as fixtures `.tla` e `.cfg`, e as linhas de comando rodando nela.
struct Folder {
    dir: PathBuf,
}

impl Folder {
    fn new(label: &str) -> Folder {
        let dir =
            Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{label}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("criar a pasta do teste");
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../xtask/cli-fixtures");
        for entry in fs::read_dir(fixtures).expect("ler as fixtures") {
            let path = entry.expect("entrada").path();
            let spec = matches!(
                path.extension().and_then(|e| e.to_str()),
                Some("tla" | "cfg")
            );
            if path.is_file() && spec {
                fs::copy(&path, dir.join(path.file_name().expect("nome"))).expect("copiar");
            }
        }
        Folder { dir }
    }

    fn run(&self, args: &[&str]) -> Output {
        let mut command = Command::new(env!("CARGO_BIN_EXE_tlc-rs"));
        command.current_dir(&self.dir).args(args);
        // Nenhuma variável `TLCRS_*` de quem roda os testes chega ao binário (limites, histórico).
        for (name, _) in std::env::vars() {
            if name.starts_with("TLCRS_") {
                command.env_remove(name);
            }
        }
        command.output().expect("rodar o tlc-rs")
    }

    fn listing(&self) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(&self.dir)
            .expect("listar")
            .map(|e| {
                e.expect("entrada")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        names.sort();
        names
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn stdout_of(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr_of(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn code_of(output: &Output) -> i32 {
    output.status.code().expect("o processo saiu com um código")
}

#[test]
fn the_call_of_the_asb_writes_the_opening_lines_the_search_and_the_ending() {
    let folder = Folder::new("asb-call");
    let before = folder.listing();
    let cfg = folder.dir.join("Ok.cfg");
    let output = folder.run(&["-config", cfg.to_str().expect("utf8"), "Ok.tla"]);
    assert_eq!(code_of(&output), 0, "{}", stderr_of(&output));
    let text = stdout_of(&output);
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines[0], VERSION_LINE);
    assert!(lines[1].starts_with("Running breadth-first search Model-Checking with fp "));
    assert!(lines[1].contains(" with 1 worker on "), "{}", lines[1]);
    assert!(text.contains(SUCCESS));
    assert!(
        text.contains("4 states generated, 3 distinct states found, 0 states left on queue."),
        "{text}"
    );
    assert!(text.contains("The depth of the complete state graph search is 3."));
    assert!(text.contains("The average outdegree of the complete state graph is 1 (minimum is 0, the maximum 1 and the 95th percentile is 1)."), "{text}");
    assert!(lines
        .last()
        .expect("última linha")
        .starts_with("Finished in "));
    // `FileUtil.makeMetaDir`: o jar cria a pasta `states` ao lado da spec e apaga o diretório do
    // carimbo no fim da busca, deixando `states` vazio (medido: `ls -A` idêntico).
    let mut expected = before.clone();
    expected.push("states".to_string());
    expected.sort();
    assert_eq!(
        folder.listing(),
        expected,
        "ao lado da spec fica só o metadir do jar"
    );
    let states = folder.dir.join("states");
    assert!(states.is_dir(), "o metadir fica");
    assert_eq!(
        fs::read_dir(&states).expect("ler states").count(),
        0,
        "o diretório do carimbo é apagado no fim"
    );
}

#[test]
fn an_invariant_violation_exits_with_12_and_shows_the_trace() {
    let folder = Folder::new("violation");
    let output = folder.run(&["-workers", "1", "-fp", "0", "-seed", "1", "Violation.tla"]);
    assert_eq!(code_of(&output), 12);
    let text = stdout_of(&output);
    assert!(text.contains("Error: Invariant Inv is violated."), "{text}");
    assert!(
        text.contains("State 3: <Next line 5, col 9 to line 5, col 18 of module Violation>"),
        "{text}"
    );
    assert!(!text.contains(SUCCESS));
}

#[test]
fn a_temporal_property_is_checked_and_the_success_phrase_is_written() {
    let folder = Folder::new("temporal");
    let output = folder.run(&["Live.tla"]);
    assert_eq!(code_of(&output), 0, "{}", stderr_of(&output));
    let text = stdout_of(&output);
    assert!(
        text.contains("Checking temporal properties for the complete state space"),
        "{text}"
    );
    assert!(text.contains(SUCCESS), "{text}");
}

/// PlusCal deixou de ser recusa: o port traduz o algoritmo (o tradutor do `eval-check`) e
/// verifica o modelo traduzido.
#[test]
fn a_module_with_a_pluscal_algorithm_is_checked() {
    let folder = Folder::new("pluscal");
    fs::write(
        folder.dir.join("Algo.tla"),
        "---- MODULE Algo ----\nEXTENDS Naturals\n(*\n--algorithm Algo {\n  variable x = 0;\n  { x := 1 }\n}\n*)\nVARIABLE x\nInit == x = 0\nNext == x' = x\n====\n",
    )
    .expect("escrever");
    fs::write(folder.dir.join("Algo.cfg"), "INIT Init\nNEXT Next\n").expect("escrever");
    let output = folder.run(&["Algo.tla"]);
    assert_eq!(code_of(&output), 0, "{}", stderr_of(&output));
    assert!(stdout_of(&output).contains(SUCCESS));
    assert!(!stderr_of(&output).contains("does not support PlusCal"));
}

/// `-simulate` deixou de ser recusa (CD-TLARS-049): a traça sorteada roda como o jar a roda, e o
/// número de estados do fim conta cada sucessor gerado (um estado inicial mais as traças).
#[test]
fn the_simulator_runs_the_requested_traces() {
    let folder = Folder::new("simulate");
    let args = ["-simulate", "num=2", "-depth", "3", "-seed", "1", "Ok.tla"];
    let output = folder.run(&args[..]);
    assert_eq!(code_of(&output), 0, "{}", stderr_of(&output));
    let text = stdout_of(&output);
    assert!(
        text.contains("Running Random Simulation with seed 1 with 1 worker"),
        "{text}"
    );
    assert!(text.contains("Computed 1 initial states..."), "{text}");
    // 1 estado inicial + 2 traças de 3 passos.
    assert!(text.contains("Progress: 7 states checked."), "{text}");
    assert!(!text.contains("does not support"), "{text}");
}

#[test]
fn a_trace_file_that_cannot_be_created_is_reported() {
    let folder = Folder::new("simulate-file-error");
    let prefix = folder.dir.join("missing").join("trace");
    let arguments = format!("num=1,file={}", prefix.display());
    let output = folder.run(&[
        "-simulate",
        &arguments,
        "-depth",
        "3",
        "-seed",
        "1",
        "Ok.tla",
    ]);
    assert_eq!(code_of(&output), 255);
    let text = stdout_of(&output);
    assert!(
        text.contains(&format!(
            "Error: Unable to write to file {}_0_0",
            prefix.display()
        )),
        "{text}"
    );
    assert!(text.contains("java.io.FileNotFoundException"), "{text}");
    assert!(
        text.contains("Error: The behavior up to this point is:"),
        "{text}"
    );
}

#[test]
fn the_simulator_writes_tlc_trace_modules_for_successful_traces() {
    let folder = Folder::new("simulate-file");
    let prefix = folder.dir.join("trace");
    let arguments = format!("num=2,file={}", prefix.display());
    let output = folder.run(&[
        "-simulate",
        &arguments,
        "-depth",
        "3",
        "-seed",
        "1",
        "Ok.tla",
    ]);
    assert_eq!(code_of(&output), 0, "{}", stderr_of(&output));
    for index in 0..2 {
        let file = folder.dir.join(format!("trace_0_{index}"));
        let expected = format!(
            "---------------- MODULE {} -----------------\nSTATE_1 == \nx = 0\n\n\nSTATE_2 == \nx = 1\n\n\nSTATE_3 == \nx = 2\n\n\n=================================================\n",
            file.display()
        );
        assert_eq!(fs::read_to_string(&file).expect("ler traço"), expected);
    }
}

#[test]
fn the_simulator_checks_temporal_properties() {
    let folder = Folder::new("simulate-temporal");
    fs::write(
        folder.dir.join("Temporal.tla"),
        "---- MODULE Temporal ----\nEXTENDS Naturals\nVARIABLE x\nInit == x = 0\nNext == x' = (x + 1) % 3\nSpec == Init /\\ [][Next]_x /\\ WF_x(Next)\nEventually == <>(x = 3)\n====\n",
    )
    .expect("escrever spec");
    fs::write(
        folder.dir.join("Temporal.cfg"),
        "SPECIFICATION Spec\nPROPERTY Eventually\n",
    )
    .expect("escrever cfg");
    let output = folder.run(&[
        "-simulate",
        "num=1,file=trace",
        "-depth",
        "5",
        "-seed",
        "1",
        "Temporal.tla",
    ]);
    assert_eq!(code_of(&output), 13, "{}", stderr_of(&output));
    let text = stdout_of(&output);
    assert!(
        text.contains("Error: Temporal properties were violated."),
        "{text}"
    );
    assert!(text.contains("Back to state 1:"), "{text}");
    assert!(!folder.dir.join("trace_0_0").exists());
    let continued = folder.run(&[
        "-continue",
        "-simulate",
        "num=3",
        "-depth",
        "5",
        "-seed",
        "1",
        "Temporal.tla",
    ]);
    assert_eq!(code_of(&continued), 13, "{}", stderr_of(&continued));
    assert_eq!(
        stdout_of(&continued)
            .matches("Error: Temporal properties were violated.")
            .count(),
        1
    );
}

#[test]
fn the_simulator_accepts_a_satisfied_temporal_property() {
    let folder = Folder::new("simulate-temporal-ok");
    let output = folder.run(&[
        "-simulate",
        "num=1",
        "-depth",
        "5",
        "-seed",
        "1",
        "Live.tla",
    ]);
    assert_eq!(code_of(&output), 0, "{}", stderr_of(&output));
    let text = stdout_of(&output);
    assert!(
        text.contains("Implied-temporal checking--satisfiability problem has 1 branches."),
        "{text}"
    );
    assert!(!text.contains("does not support"), "{text}");
}

/// `-checkpoint` grava o ponto quando um erro para a busca e deixa estados na fila, e `-recover`
/// retoma de onde parou. A saída da retomada é a que o jar deu para o mesmo caso (medida com
/// `-fp 0 -seed 1`): 4 estados examinados, 1 na fila, e a busca termina sem erro porque o único
/// sucessor que faltava já estava no conjunto de impressões digitais.
#[test]
fn a_checkpoint_of_a_failed_search_is_recovered_and_continues() {
    let folder = Folder::new("recover");
    let first = folder.run(&["-checkpoint", "1", "-fp", "0", "-seed", "1", "Ckpt.tla"]);
    assert_eq!(code_of(&first), 12, "{}", stderr_of(&first));
    let text = stdout_of(&first);
    assert!(text.contains("Checkpointing of run states/"), "{text}");
    assert!(text.contains("Checkpointing completed at ("), "{text}");
    let states = folder.dir.join("states");
    let dir = fs::read_dir(&states)
        .expect("ler states")
        .map(|entry| entry.expect("entrada").path())
        .find(|path| path.is_dir())
        .expect("o diretório do ponto");
    assert!(dir.join("vars.chkpt").is_file());
    let recovered = folder.run(&[
        "-recover",
        &dir.display().to_string(),
        "-fp",
        "0",
        "-seed",
        "1",
        "Ckpt.tla",
    ]);
    assert_eq!(code_of(&recovered), 0, "{}", stderr_of(&recovered));
    let text = stdout_of(&recovered);
    assert!(
        text.contains("Starting recovery from checkpoint "),
        "{text}"
    );
    assert!(
        text.contains("Recovery completed. 4 states examined. 1 states on queue."),
        "{text}"
    );
    assert!(text.contains(SUCCESS), "{text}");
    assert!(
        text.contains("6 states generated, 4 distinct states found, 0 states left on queue."),
        "{text}"
    );
    assert!(
        text.contains("The depth of the complete state graph search is 1."),
        "{text}"
    );
    assert!(
        text.contains(
            "The average outdegree of the complete state graph is 0 (minimum is 0, the maximum 0 and the 95th percentile is 0)."
        ),
        "{text}"
    );
}

/// Uma spec que não analisa para antes do `try` do `ModelChecker` (o jar cria o metadir em
/// `handleParameters` e nunca chama o `cleanup`): a pasta do carimbo fica, vazia.
#[test]
fn a_spec_that_does_not_parse_leaves_the_stamped_metadir() {
    let folder = Folder::new("syntax-metadir");
    let output = folder.run(&["-config", "SyntaxError.cfg", "SyntaxError.tla"]);
    assert_eq!(code_of(&output), 150);
    let states = folder.dir.join("states");
    let stamped: Vec<_> = fs::read_dir(&states)
        .expect("ler states")
        .map(|entry| entry.expect("entrada").path())
        .collect();
    assert_eq!(stamped.len(), 1, "{stamped:?}");
    assert!(stamped[0].is_dir());
    assert_eq!(fs::read_dir(&stamped[0]).expect("ler o carimbo").count(), 0);
}

/// Um `-recover` de um diretório que não existe é o `FileNotFoundException` do jar, antes da linha
/// de início e com o código geral.
#[test]
fn a_recovery_from_a_missing_directory_is_the_exception_of_the_jar() {
    let folder = Folder::new("recover-missing");
    let output = folder.run(&["-recover", "nothing", "-config", "Ok.cfg", "Ok.tla"]);
    assert_eq!(code_of(&output), 255);
    let text = stdout_of(&output);
    assert!(
        text.contains("Error: TLC threw an unexpected exception."),
        "{text}"
    );
    assert!(
        text.contains("The exception was a java.io.FileNotFoundException"),
        "{text}"
    );
    assert!(text.contains(": nothing/vars.chkpt"), "{text}");
    assert!(!text.contains("Running breadth-first"), "{text}");
}

/// `-coverage N` imprime a tabela do jar no fim da execução (card CD-TLARS-049).
#[test]
fn the_coverage_option_prints_the_table_of_the_jar() {
    let folder = Folder::new("coverage");
    let output = folder.run(&["-coverage", "1", "Ok.tla", "-config", "Ok.cfg"]);
    assert_eq!(code_of(&output), 0, "{}", stderr_of(&output));
    let text = stdout_of(&output);
    assert!(text.contains("The coverage statistics at "), "{text}");
    assert!(
        text.contains("<Init line 4, col 1 to line 4, col 4 of module Ok>: 1:1"),
        "{text}"
    );
    assert!(
        text.contains("  line 4, col 9 to line 4, col 13 of module Ok: 1"),
        "{text}"
    );
    assert!(
        text.contains("<Next line 5, col 1 to line 5, col 4 of module Ok>: 2:3"),
        "{text}"
    );
    assert!(
        text.contains("  line 5, col 9 to line 5, col 24 of module Ok: 3"),
        "{text}"
    );
    assert!(
        text.contains("<Inv line 6, col 1 to line 6, col 3 of module Ok>"),
        "{text}"
    );
    assert!(
        text.contains("  line 6, col 8 to line 6, col 13 of module Ok: 3"),
        "{text}"
    );
    assert!(text.contains("End of statistics."), "{text}");
}

/// `-tool`: o protocolo do Toolbox embrulha as mensagens em `STARTMSG`/`ENDMSG` e acrescenta o
/// par do SANY e a linha de progresso (card CD-TLARS-049).
#[test]
fn the_tool_option_wraps_every_message_in_the_toolbox_protocol() {
    let folder = Folder::new("tool");
    let output = folder.run(&["-tool", "-config", "Ok.cfg", "Ok.tla"]);
    assert_eq!(code_of(&output), 0, "{}", stderr_of(&output));
    let text = stdout_of(&output);
    assert!(
        text.starts_with("@!@!@STARTMSG 2262:0 @!@!@\nTLC2 Version"),
        "{text}"
    );
    assert!(
        text.contains("@!@!@STARTMSG 2187:0 @!@!@\nRunning breadth-first"),
        "{text}"
    );
    assert!(
        text.contains("@!@!@STARTMSG 2220:0 @!@!@\nStarting SANY...\n@!@!@ENDMSG 2220 @!@!@"),
        "{text}"
    );
    assert!(
        text.contains("@!@!@STARTMSG 2219:0 @!@!@\nSANY finished.\n@!@!@ENDMSG 2219 @!@!@"),
        "{text}"
    );
    assert!(
        text.contains("@!@!@STARTMSG 2193:0 @!@!@\nModel checking completed."),
        "{text}"
    );
    assert!(
        text.contains("@!@!@STARTMSG 2200:0 @!@!@\nProgress("),
        "{text}"
    );
    assert!(text.contains("@!@!@ENDMSG 2200 @!@!@"), "{text}");
    // `TLC.java:1130`: no modo `-tool` o tempo sai em milissegundos.
    assert!(text.contains("Finished in "), "{text}");
}

#[test]
fn the_errors_of_use_have_the_native_tlcrs_usage_line_and_code_1() {
    let folder = Folder::new("usage");
    let output = folder.run(&["-bogus", "Ok.tla"]);
    assert_eq!(code_of(&output), 1);
    assert_eq!(
        stdout_of(&output),
        format!("{VERSION_LINE}\nError: unrecognized option: -bogus\nUsage: tlc-rs [options] <Spec>[.tla]   (run 'tlc-rs -h' for help)\n")
    );
    let output = folder.run(&[]);
    assert_eq!(code_of(&output), 1);
    assert_eq!(
        stdout_of(&output),
        format!("{VERSION_LINE}\nError: Missing input TLA+ module.\nUsage: tlc-rs [options] <Spec>[.tla]   (run 'tlc-rs -h' for help)\n")
    );
}

#[test]
fn the_help_is_the_sealed_text_for_agents_with_code_0_and_nothing_on_stderr() {
    let folder = Folder::new("help");
    for flag in ["-help", "-h", "--help"] {
        let output = folder.run(&[flag]);
        let text = stdout_of(&output);
        assert_eq!(code_of(&output), 0, "{flag}");
        assert_eq!(stderr_of(&output), "", "{flag}");
        assert!(text.starts_with("tlc-rs agent help\n"), "{flag}");
        let last = text.lines().last().expect("a linha do selo");
        assert!(
            last.starts_with("seal: sha256:") && last.contains(" topic:general "),
            "{last}"
        );
        assert!(!text.contains('\u{1b}'), "sem escapes de terminal");
        assert!(
            !text.contains(VERSION_LINE),
            "a ajuda não abre uma verificação"
        );
    }
}

#[test]
fn a_topic_before_the_help_flag_selects_the_topic_even_where_the_jar_reads_a_value() {
    let folder = Folder::new("help-topic");
    for (args, topic) in [
        (vec!["-workers", "-h"], "-workers"),
        (vec!["-config", "--help"], "-config"),
        (vec!["--tlcrs-max-time", "-h"], "--tlcrs-max-time"),
        (vec!["TLCRS_MAX_DISK", "-help"], "--tlcrs-max-disk"),
        (vec!["-simulate", "-h"], "general"),
        (vec!["exit-codes", "-h"], "exit-codes"),
    ] {
        let output = folder.run(&args);
        let text = stdout_of(&output);
        assert_eq!(code_of(&output), 0, "{args:?}");
        assert!(
            text.lines()
                .last()
                .expect("selo")
                .contains(&format!(" topic:{topic} ")),
            "{args:?}: {text}"
        );
    }
    let general = stdout_of(&folder.run(&["-h"]));
    assert_eq!(
        stdout_of(&folder.run(&["-bogus", "-h"])),
        general,
        "tópico desconhecido: o geral"
    );
    assert_eq!(
        stdout_of(&folder.run(&["-fp", "999", "-workers", "0", "-h"])),
        general
    );
}

#[test]
fn a_missing_config_and_a_missing_spec_end_like_in_the_jar() {
    let folder = Folder::new("missing");
    let output = folder.run(&["-config", "Nope.cfg", "Ok.tla"]);
    assert_eq!(code_of(&output), 255);
    let text = stdout_of(&output);
    assert!(
        text.contains("The exception was a tlc2.tool.ConfigFileException"),
        "{text}"
    );
    assert!(text.contains(": TLC encountered the following error when trying to read the configuration file Nope.cfg:\nFile not found."), "{text}");
    // A spec que falta usa uma pasta nova: o metadir da falha anterior fica (sem cleanup) e o nome
    // do diretório leva o segundo.
    let folder = Folder::new("missing-spec");
    let output = folder.run(&["-config", "Ok.cfg", "Nope.tla"]);
    assert_eq!(code_of(&output), 150);
    assert!(stdout_of(&output).contains("Error: Parsing or semantic analysis failed."));
    assert!(stderr_of(&output).contains("File does not exist:"));
    // A falha de análise não chega ao `cleanup` do jar, então o metadir do carimbo fica; uma
    // segunda execução na mesma pasta e no mesmo segundo bateria no diretório que já existe
    // (o `Assert.check` de `makeMetaDir`), como no jar.
}

#[test]
fn the_version_line_comes_first_and_the_fp_and_the_seed_are_the_given_ones() {
    let folder = Folder::new("fp-seed");
    let output = folder.run(&["-fp", "7", "-seed", "-3", "Ok.tla"]);
    assert_eq!(code_of(&output), 0);
    let text = stdout_of(&output);
    assert!(
        text.lines().nth(1).is_some_and(|line| line.starts_with(
            "Running breadth-first search Model-Checking with fp 7 and seed -3 with 1 worker"
        )),
        "{text}"
    );
}

#[test]
fn the_workers_asked_for_show_in_the_start_line_and_the_search_gives_the_same_verdict() {
    let folder = Folder::new("workers");
    for (flag, expected) in [("3", "with 3 workers on "), ("1", "with 1 worker on ")] {
        let output = folder.run(&["-workers", flag, "Ok.tla"]);
        assert_eq!(code_of(&output), 0);
        let text = stdout_of(&output);
        assert!(
            text.lines()
                .nth(1)
                .is_some_and(|line| line.contains(expected)),
            "{text}"
        );
        assert!(text.contains(SUCCESS));
    }
    let output = folder.run(&["-workers", "auto", "Ok.tla"]);
    assert_eq!(code_of(&output), 0);
}

#[test]
fn nowarning_silences_the_warnings_and_fpmem_with_an_absolute_value_warns_first() {
    let folder = Folder::new("fpmem");
    let output = folder.run(&["-fpmem", "100", "Ok.tla"]);
    assert_eq!(code_of(&output), 0);
    let text = stdout_of(&output);
    let mut lines = text.lines();
    assert!(
        lines.next().is_some_and(
            |l| l.starts_with("Using -fpmem with an abolute memory value has been deprecated.")
        ),
        "{text}"
    );
    assert_eq!(lines.next(), Some(VERSION_LINE));
    for flag in [["-nowarning"], ["-gzip"]] {
        let mut args = flag.to_vec();
        args.push("Ok.tla");
        assert_eq!(code_of(&folder.run(&args)), 0);
    }
}
