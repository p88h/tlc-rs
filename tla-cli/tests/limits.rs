//! Os limites de execução (`--tlcrs-max-*` e `TLCRS_MAX_*`, card CD-TLARS-019) com o binário
//! `tlc-rs` como processo, sobre as fixtures de `xtask/limit-fixtures`: cada limite para a execução
//! com a mensagem dele, o código de saída 4, os totais parciais e sem a frase de sucesso, dentro do
//! prazo; a parada rígida cobre o caso em que quem lê a saída para de ler.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

const SUCCESS: &str = "Model checking completed. No error has been found.";
const EXIT_LIMIT: i32 = 4;
/// A tolerância da parada limpa (3 s), a espera da mensagem da parada rígida (0,5 s) e uma folga
/// para a máquina carregada.
const SLACK: Duration = Duration::from_secs(10);

/// Uma pasta nova com as fixtures de limites.
struct Folder {
    dir: PathBuf,
}

impl Folder {
    fn new(label: &str) -> Folder {
        let dir =
            Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{label}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("criar a pasta do teste");
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../xtask/limit-fixtures");
        for entry in fs::read_dir(fixtures).expect("ler as fixtures") {
            let path = entry.expect("entrada").path();
            if path.is_file() {
                fs::copy(&path, dir.join(path.file_name().expect("nome"))).expect("copiar");
            }
        }
        Folder { dir }
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_tlc-rs"));
        command.current_dir(&self.dir).args(args);
        // Nenhuma variável `TLCRS_*` de quem roda os testes chega ao binário (limites, histórico).
        for (name, _) in std::env::vars() {
            if name.starts_with("TLCRS_") {
                command.env_remove(name);
            }
        }
        command
    }

    /// Roda e devolve a saída com o tempo que levou.
    fn run(&self, args: &[&str]) -> (Output, Duration) {
        let started = Instant::now();
        let output = self.command(args).output().expect("rodar o tlc-rs");
        (output, started.elapsed())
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

fn code_of(output: &Output) -> i32 {
    output.status.code().expect("o processo saiu com um código")
}

/// A parada limpa de um limite: o código, a mensagem, os totais parciais, a linha de fim e nada da
/// frase de sucesso.
fn assert_clean_stop(output: &Output, elapsed: Duration, message: &str, limit: Duration) {
    let text = stdout_of(output);
    assert_eq!(code_of(output), EXIT_LIMIT, "{text}");
    assert!(text.contains(message), "faltou `{message}`:\n{text}");
    assert!(
        text.contains(" states generated, "),
        "sem os totais:\n{text}"
    );
    assert!(text.contains("Finished in "), "sem a linha de fim:\n{text}");
    assert!(
        !text.contains(SUCCESS),
        "a frase de sucesso não pode sair:\n{text}"
    );
    assert!(
        elapsed < limit + SLACK,
        "a parada levou {elapsed:?} para um limite de {limit:?}"
    );
}

#[test]
fn without_a_limit_a_finite_model_finishes_as_always() {
    let folder = Folder::new("limits-none");
    let (output, _) = folder.run(&["Finite.tla"]);
    let text = stdout_of(&output);
    assert_eq!(code_of(&output), 0, "{text}");
    assert!(text.contains(SUCCESS), "{text}");
    assert!(!text.contains("tlc-rs stopped"), "{text}");
}

#[test]
fn limits_that_are_not_reached_change_nothing() {
    let folder = Folder::new("limits-unreached");
    let (output, _) = folder.run(&[
        "--tlcrs-max-time=1h",
        "--tlcrs-max-output",
        "1GiB",
        "--tlcrs-max-memory",
        "64GiB",
        "--tlcrs-max-disk=1TiB",
        "Finite.tla",
    ]);
    let text = stdout_of(&output);
    assert_eq!(code_of(&output), 0, "{text}");
    assert!(text.contains(SUCCESS), "{text}");
}

#[test]
fn the_time_limit_stops_an_infinite_state_space() {
    let folder = Folder::new("limits-time-states");
    let (output, elapsed) = folder.run(&["--tlcrs-max-time", "2s", "InfiniteStates.tla"]);
    assert_clean_stop(
        &output,
        elapsed,
        "Error: tlc-rs stopped: the time limit of 2 seconds was reached (",
        Duration::from_secs(2),
    );
}

#[test]
fn the_time_limit_stops_an_endless_expression_inside_one_state() {
    let folder = Folder::new("limits-time-expression");
    let (output, elapsed) = folder.run(&["--tlcrs-max-time=2s", "EndlessExpression.tla"]);
    assert_clean_stop(
        &output,
        elapsed,
        "the time limit of 2 seconds was reached",
        Duration::from_secs(2),
    );
    assert!(stdout_of(&output).contains("0 states generated, 0 distinct states found"));
}

#[test]
fn the_output_limit_cuts_the_output_and_still_explains_the_stop() {
    let folder = Folder::new("limits-output");
    let (output, elapsed) = folder.run(&["--tlcrs-max-output", "4KiB", "EndlessPrint.tla"]);
    assert_clean_stop(
        &output,
        elapsed,
        "the output limit of 4096 bytes was reached (",
        Duration::ZERO,
    );
    let size = output.stdout.len();
    assert!(
        size < 4096 + 1000,
        "a saída passou muito do limite: {size} bytes"
    );
}

#[test]
fn the_memory_limit_stops_the_growth_of_the_queue() {
    let folder = Folder::new("limits-memory");
    let (output, elapsed) = folder.run(&["--tlcrs-max-memory", "64MiB", "MemoryGrowth.tla"]);
    assert_clean_stop(
        &output,
        elapsed,
        "the memory limit of 67108864 bytes was reached (",
        Duration::from_secs(5),
    );
}

#[test]
fn the_memory_limit_stops_a_huge_value_built_inside_one_state() {
    let folder = Folder::new("limits-huge-value");
    let (output, elapsed) = folder.run(&["--tlcrs-max-memory=64MiB", "HugeValue.tla"]);
    assert_clean_stop(
        &output,
        elapsed,
        "the memory limit of 67108864 bytes was reached (",
        Duration::from_secs(5),
    );
    assert!(stdout_of(&output).contains("0 states generated, 0 distinct states found"));
}

#[test]
fn the_variables_ask_for_the_same_limits_and_the_option_wins() {
    let folder = Folder::new("limits-environment");
    let started = Instant::now();
    let output = folder
        .command(&["InfiniteStates.tla"])
        .env("TLCRS_MAX_TIME", "2s")
        .output()
        .expect("rodar o tlc-rs");
    assert_clean_stop(
        &output,
        started.elapsed(),
        "the time limit of 2 seconds was reached",
        Duration::from_secs(2),
    );
    let started = Instant::now();
    let output = folder
        .command(&["--tlcrs-max-time", "2s", "InfiniteStates.tla"])
        .env("TLCRS_MAX_TIME", "1h")
        .output()
        .expect("rodar o tlc-rs");
    assert_clean_stop(
        &output,
        started.elapsed(),
        "the time limit of 2 seconds was reached",
        Duration::from_secs(2),
    );
}

#[test]
fn a_bad_value_is_an_error_of_use_with_exit_1_and_no_search() {
    let folder = Folder::new("limits-usage");
    let (output, _) = folder.run(&["--tlcrs-max-time", "abc", "Finite.tla"]);
    let text = stdout_of(&output);
    assert_eq!(code_of(&output), 1, "{text}");
    assert!(
        text.contains("Error: a duration (from 1 second to 365 days, such as 90s, 10m, 2h or 1d) required for --tlcrs-max-time. But encountered abc"),
        "{text}"
    );
    assert!(!text.contains("Running breadth-first search"), "{text}");
    let (output, _) = folder.run(&["Finite.tla", "--tlcrs-max-memory"]);
    assert_eq!(code_of(&output), 1);
    assert!(stdout_of(&output).contains(
        "Error: expect a size such as 512MiB, 2GiB or a number of bytes for --tlcrs-max-memory option."
    ));
    let output = folder
        .command(&["Finite.tla"])
        .env("TLCRS_MAX_OUTPUT", "0")
        .output()
        .expect("rodar o tlc-rs");
    assert_eq!(code_of(&output), 1);
    assert!(stdout_of(&output).contains("required for TLCRS_MAX_OUTPUT. But encountered 0"));
}

#[test]
fn a_percentage_of_the_free_disk_space_is_accepted_by_the_option_and_the_variable() {
    let folder = Folder::new("limits-disk-percent");
    let (output, _) = folder.run(&["--tlcrs-max-disk=50%", "Finite.tla"]);
    let text = stdout_of(&output);
    assert_eq!(code_of(&output), 0, "{text}");
    assert!(text.contains(SUCCESS), "{text}");
    let output = folder
        .command(&["Finite.tla"])
        .env("TLCRS_MAX_DISK", "100%")
        .output()
        .expect("rodar o tlc-rs");
    assert_eq!(code_of(&output), 0, "{}", stdout_of(&output));
    assert!(stdout_of(&output).contains(SUCCESS));
}

#[test]
fn a_bad_percentage_is_an_error_of_use_with_exit_1_and_no_search() {
    let folder = Folder::new("limits-disk-percent-usage");
    for text in ["0%", "101%", "12.5%", "%"] {
        let (output, _) = folder.run(&["--tlcrs-max-disk", text, "Finite.tla"]);
        let out = stdout_of(&output);
        assert_eq!(code_of(&output), 1, "{text}: {out}");
        assert!(
            out.contains(&format!(
                "or a percentage of the free disk space (from 1% to 100%, such as 20%) required for --tlcrs-max-disk. But encountered {text}"
            )),
            "{out}"
        );
        assert!(!out.contains("Running breadth-first search"), "{out}");
    }
    let output = folder
        .command(&["Finite.tla"])
        .env("TLCRS_MAX_DISK", "101%")
        .output()
        .expect("rodar o tlc-rs");
    assert_eq!(code_of(&output), 1);
    assert!(stdout_of(&output).contains("required for TLCRS_MAX_DISK. But encountered 101%"));
    let (output, _) = folder.run(&["Finite.tla", "--tlcrs-max-disk"]);
    assert_eq!(code_of(&output), 1);
    assert!(stdout_of(&output).contains(
        "Error: expect a size such as 512MiB, 2GiB or a number of bytes, or a percentage of the free disk space such as 20%, for --tlcrs-max-disk option."
    ));
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn a_folder_whose_free_space_cannot_be_read_is_an_error_of_use_not_a_silent_no_limit() {
    let folder = Folder::new("limits-disk-percent-missing");
    let (output, _) = folder.run(&["--tlcrs-max-disk", "10%", "no-such-folder/Finite.tla"]);
    let text = stdout_of(&output);
    assert_eq!(code_of(&output), 1, "{text}");
    assert!(
        text.contains("Error: cannot read the free disk space of no-such-folder to apply 10% as the disk limit: No such file or directory"),
        "{text}"
    );
    assert!(!text.contains("Running breadth-first search"), "{text}");
    // Sem o percentual o mesmo pedido segue o caminho do jar (spec ausente), sem ler o disco.
    let (output, _) = folder.run(&["no-such-folder/Finite.tla"]);
    assert!(!stdout_of(&output).contains("cannot read the free disk space"));
}

#[test]
fn the_hard_stop_ends_the_program_even_when_nobody_reads_its_output() {
    let folder = Folder::new("limits-hard");
    let started = Instant::now();
    let mut child = folder
        .command(&["--tlcrs-max-time", "2s", "EndlessPrint.tla"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("rodar o tlc-rs");
    // Ninguém lê a saída: o cano enche, a busca fica presa na escrita e nunca volta a um ponto de
    // parada; só a parada rígida, depois da tolerância, encerra o processo.
    let deadline = Duration::from_secs(2) + SLACK;
    let status = loop {
        if let Some(status) = child.try_wait().expect("esperar o tlc-rs") {
            break status;
        }
        if started.elapsed() > deadline {
            let _ = child.kill();
            panic!("o tlc-rs não saiu em {deadline:?}: a parada rígida não funcionou");
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(status.code(), Some(EXIT_LIMIT));
    // A bandeira sobe aos 2 s e a parada rígida espera 3 s por uma parada limpa que não vem.
    assert!(
        started.elapsed() >= Duration::from_millis(4800),
        "saiu antes da tolerância: {:?}",
        started.elapsed()
    );
}

#[test]
fn a_slow_filter_is_named_in_the_notice_and_in_the_stop() {
    let folder = Folder::new("limits-slow-filter");
    let (output, elapsed) = folder.run(&["--tlcrs-max-time=2s", "SlowFilter.tla"]);
    assert_clean_stop(
        &output,
        elapsed,
        "the time limit of 2 seconds was reached",
        Duration::from_secs(2),
    );
    let text = stdout_of(&output);
    assert!(
        text.contains(
            "Stopped inside: set filter at line 4, col 8 to line 4, col 45 of module SlowFilter: "
        ),
        "{text}"
    );
    assert!(text.contains(" of 25,937,424,601 candidates ("), "{text}");
    let notices = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(
        notices.contains("tlc-rs notice: large evaluation. A set filter at line 4"),
        "{notices}"
    );
}

#[test]
fn the_notice_can_be_turned_off_and_a_bad_value_is_refused() {
    let folder = Folder::new("limits-slow-filter-off");
    let mut command = folder.command(&["--tlcrs-max-time=1s", "SlowFilter.tla"]);
    let output = command
        .env("TLCRS_EVAL_NOTICE", "off")
        .output()
        .expect("rodar o tlc-rs");
    let notices = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(!notices.contains("tlc-rs notice:"), "{notices}");
    assert!(stdout_of(&output).contains("Stopped inside: set filter"));
    let refused = folder
        .command(&["SlowFilter.tla"])
        .env("TLCRS_EVAL_NOTICE", "soon")
        .output()
        .expect("rodar o tlc-rs");
    assert_ne!(code_of(&refused), 0);
    let text = format!(
        "{}{}",
        stdout_of(&refused),
        String::from_utf8_lossy(&refused.stderr)
    );
    assert!(
        text.contains("TLCRS_EVAL_NOTICE requires a number of seconds or 'off'."),
        "{text}"
    );
}
