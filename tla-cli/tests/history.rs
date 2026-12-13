//! O histórico de execuções (card CD-TLARS-020) com o binário `tlc-rs` como processo: o que uma execução guarda (a saída byte a byte, o erro e o `meta.tsv`), o hash do trabalho, o comando `--tlcrs-runs`, a retenção, o limite de disco do card 019 (a primeira parada de disco em processo), a parada rígida e a limpeza ao lado de uma execução viva.
//!
//! Cada teste tem a sua pasta de trabalho e a sua pasta gerenciada sob a pasta temporária do cargo, apagadas no fim; nenhum toca a pasta padrão do usuário, e nenhuma variável `TLCRS_*` do ambiente de quem roda os testes chega ao binário.

use std::fs;

mod common;
use common::*;

#[test]
fn without_the_request_nothing_is_written_and_the_folder_is_not_even_created() {
    let world = World::new("off");
    let before = world.listing(&world.work);
    let output = world.run(&["-fp", "0", "-seed", "1", "Finite.tla"]);
    assert_eq!(code(&output), 0, "{}", text(&output));
    assert!(text(&output).contains(SUCCESS));
    assert!(!world.home.exists(), "a pasta gerenciada nem foi criada");
    // `FileUtil.makeMetaDir`: o jar cria a pasta `states` ao lado da spec e apaga o diretório do
    // carimbo no fim (medido: `ls -A` idêntico).
    let mut expected = before.clone();
    expected.push("states".to_string());
    expected.sort();
    assert_eq!(
        world.listing(&world.work),
        expected,
        "ao lado da spec fica só o metadir do jar"
    );
}

#[test]
fn a_run_with_history_keeps_the_exact_output_the_stderr_and_a_complete_meta() {
    let world = World::new("keep");
    let before = world.listing(&world.work);
    let output = world.run_checked(&[], "Finite.tla");
    assert_eq!(code(&output), 0, "{}", stderr(&output));
    assert_eq!(stderr(&output), "");
    let runs = world.saved_runs();
    assert_eq!(runs.len(), 1);
    let run = &runs[0];
    assert_eq!(
        fs::read(run.join("stdout.txt")).unwrap(),
        output.stdout,
        "byte a byte"
    );
    assert_eq!(fs::read(run.join("stderr.txt")).unwrap(), output.stderr);
    let hash = run
        .parent()
        .unwrap()
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    assert_eq!(hash.len(), 64);
    assert_eq!(field(run, "hash"), hash);
    for (key, value) in [
        ("exit", "0"),
        ("outcome", "verdict"),
        ("limit", "-"),
        ("spec", "Finite"),
        ("history", "complete"),
    ] {
        assert_eq!(field(run, key), value, "{key}");
    }
    assert_eq!(field(run, "hashed_options"), "-fp=0 -seed=1");
    assert_eq!(
        field(run, "tool"),
        concat!("tlc-rs ", env!("CARGO_PKG_VERSION"))
    );
    assert!(
        world.listing(&world.home.join("incoming")).is_empty(),
        "nada em andamento sobrou"
    );
    let mut expected = before.clone();
    expected.push("states".to_string());
    expected.sort();
    assert_eq!(
        world.listing(&world.work),
        expected,
        "ao lado da spec fica só o metadir do jar"
    );
}

#[test]
fn the_output_and_the_exit_code_are_the_same_with_and_without_history() {
    let world = World::new("same");
    for spec in ["Finite.tla", "Violation.tla"] {
        let config = spec.replace(".tla", ".cfg");
        let plain = world.run(&["-fp", "0", "-seed", "1", "-config", &config, spec]);
        let kept = world.run(&[
            "--tlcrs-history",
            "-fp",
            "0",
            "-seed",
            "1",
            "-config",
            &config,
            spec,
        ]);
        assert_eq!(code(&plain), code(&kept), "{spec}");
        assert_eq!(masked(&text(&plain)), masked(&text(&kept)), "{spec}");
        assert_eq!(stderr(&plain), stderr(&kept), "{spec}");
    }
}

#[test]
fn the_same_job_has_the_same_hash_and_what_changes_the_job_changes_it() {
    let world = World::new("hash");
    world.run_checked(&[], "Finite.tla");
    world.run_checked(&["--tlcrs-max-time", "1h"], "Finite.tla");
    let rows = world.list_rows();
    assert_eq!(rows.len(), 2);
    assert_eq!(
        rows[0][0], rows[1][0],
        "o mesmo trabalho tem o mesmo hash e os limites não entram"
    );
    // O .cfg com um byte a mais, uma opção explícita e uma spec diferente: três trabalhos novos.
    let cfg = world.work.join("Finite.cfg");
    let original = fs::read_to_string(&cfg).unwrap();
    fs::write(&cfg, format!("{original}\n")).unwrap();
    world.run_checked(&[], "Finite.tla");
    fs::write(&cfg, original).unwrap();
    world.run_checked(&["-nowarning"], "Finite.tla");
    world.run_checked(&["-config", "Ok.cfg"], "Ok.tla");
    let rows = world.list_rows();
    let mut hashes: Vec<&str> = rows.iter().map(|row| row[0].as_str()).collect();
    hashes.sort_unstable();
    hashes.dedup();
    assert_eq!(rows.len(), 5);
    assert_eq!(
        hashes.len(),
        4,
        "o mesmo, mais o do .cfg, o da opção e o da outra spec: {rows:?}"
    );
}

#[test]
fn the_hash_does_not_depend_on_where_the_spec_folder_is() {
    let world = World::new("hash-folder");
    world.run_checked(&[], "Finite.tla");
    let copy = world.root.join("elsewhere");
    fs::create_dir_all(&copy).unwrap();
    for name in ["Finite.tla", "Finite.cfg"] {
        fs::copy(world.work.join(name), copy.join(name)).unwrap();
    }
    let mut command = world.command(&["--tlcrs-history", "-fp", "0", "-seed", "1", "Finite.tla"]);
    command.current_dir(&copy);
    assert_eq!(code(&command.output().unwrap()), 0);
    let rows = world.list_rows();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0][0], rows[1][0]);
}

#[test]
fn list_show_and_clean_work_on_what_the_runs_left() {
    let world = World::new("commands");
    world.run_checked(&[], "Finite.tla");
    world.run_checked(&[], "Finite.tla");
    world.run_checked(&["-config", "Ok.cfg"], "Ok.tla");
    let rows = world.list_rows();
    assert_eq!(rows.len(), 3);
    let finite_hash = rows.iter().find(|row| row[7] == "Finite").unwrap()[0].clone();
    let shown = world.run(&["--tlcrs-runs", "show", &finite_hash[..6], "--stdout"]);
    assert_eq!(code(&shown), 0);
    assert!(text(&shown).contains(SUCCESS));
    let meta_lines = text(&world.run(&["--tlcrs-runs", "show", &finite_hash]));
    assert!(meta_lines.starts_with("dir\t"), "{meta_lines}");
    assert!(meta_lines.contains("\nexit\t0\n"));
    let dry = world.run(&["--tlcrs-runs", "clean", "--hash", &finite_hash, "--dry-run"]);
    assert_eq!(code(&dry), 0);
    assert!(
        text(&dry).contains("# would remove 2 runs"),
        "{}",
        text(&dry)
    );
    assert_eq!(world.list_rows().len(), 3, "o ensaio não apagou nada");
    let cleaned = world.run(&["--tlcrs-runs", "clean", "--hash", &finite_hash]);
    assert_eq!(code(&cleaned), 0);
    assert!(
        text(&cleaned).contains("# removed 2 runs"),
        "{}",
        text(&cleaned)
    );
    let left = world.list_rows();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0][7], "Ok");
    let all = world.run(&["--tlcrs-runs", "clean", "--all"]);
    assert_eq!(code(&all), 0);
    assert!(world.list_rows().is_empty());
    assert!(world.saved_runs().is_empty());
}

#[test]
fn the_runs_command_reports_usage_errors_with_exit_1_and_an_empty_history_as_a_header() {
    let world = World::new("commands-errors");
    let empty = world.run(&["--tlcrs-runs", "list"]);
    assert_eq!(code(&empty), 0);
    assert_eq!(text(&empty).lines().count(), 1, "só o cabeçalho");
    for args in [
        vec!["--tlcrs-runs"],
        vec!["--tlcrs-runs", "frob"],
        vec!["--tlcrs-runs", "clean"],
        vec!["--tlcrs-runs", "show", "zz"],
        vec!["--tlcrs-runs", "show", "abcd"],
    ] {
        let output = world.run(&args);
        assert_eq!(code(&output), 1, "{args:?}: {}", text(&output));
        assert!(text(&output).contains("Error: "), "{args:?}");
    }
}

#[test]
fn a_history_folder_that_cannot_open_is_an_error_of_use_before_any_run() {
    let world = World::new("blocked");
    let blocked = world.root.join("a-file");
    fs::write(&blocked, "x").unwrap();
    let before = world.listing(&world.work);
    let mut command = world.command(&["--tlcrs-history", "Finite.tla"]);
    command.env("TLCRS_HOME", blocked.join("home"));
    let output = command.output().unwrap();
    assert_eq!(code(&output), 1, "{}", text(&output));
    assert!(
        text(&output).contains("Error: cannot open the history in "),
        "{}",
        text(&output)
    );
    assert!(
        !text(&output).contains("Running breadth-first search"),
        "a verificação não começou"
    );
    assert_eq!(world.listing(&world.work), before);
}

#[test]
fn usage_errors_help_and_the_runs_command_are_not_recorded() {
    let world = World::new("not-recorded");
    for args in [
        vec!["--tlcrs-history", "-bogus", "Finite.tla"],
        vec!["--tlcrs-history", "-h"],
        vec!["--tlcrs-history", "-simulate", "num=abc", "Finite.tla"],
    ] {
        world.run(&args);
    }
    world.run(&["--tlcrs-runs", "list"]);
    assert!(world.saved_runs().is_empty());
    assert!(world.listing(&world.home.join("incoming")).is_empty());
}

#[test]
fn a_temporal_run_is_recorded_as_a_verdict_with_its_output() {
    let world = World::new("temporal");
    let output = world.run_checked(&["-config", "Live.cfg"], "Live.tla");
    assert_eq!(code(&output), 0, "{}", stderr(&output));
    let runs = world.saved_runs();
    assert_eq!(runs.len(), 1);
    assert_eq!(field(&runs[0], "outcome"), "verdict");
    assert_eq!(field(&runs[0], "exit"), "0");
    let kept = fs::read_to_string(runs[0].join("stdout.txt")).unwrap();
    assert!(
        kept.contains("Checking temporal properties for the complete state space"),
        "{kept}"
    );
}

#[test]
fn retention_keeps_only_the_most_recent_runs_and_never_the_one_just_saved() {
    let world = World::new("retention");
    for _ in 0..3 {
        let output = world.run_checked(&["--tlcrs-history-keep", "1"], "Finite.tla");
        assert_eq!(code(&output), 0, "{}", stderr(&output));
    }
    assert_eq!(world.saved_runs().len(), 1);
    let output = world.run(&["--tlcrs-history-keep", "2", "Finite.tla"]);
    assert_eq!(
        code(&output),
        1,
        "sem o histórico ligado a retenção na linha é erro de uso"
    );
    assert!(text(&output).contains("only apply with the history on"));
}
