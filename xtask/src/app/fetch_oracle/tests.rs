//! Os dublês e os testes do `fetch-oracle`: um mundo em memória com os arquivos (e o SHA-256 de
//! cada um), as pastas (e o HEAD de cada clone) e o que o download e o clone trariam. Sem rede e
//! sem disco: o que se mede é a ordem das operações e o que sobrou depois de cada falha.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use super::fakes::*;
use super::*;
use crate::domain::fetch_oracle::{
    jar_pins, JAR_FILE, PINNED_BENCH_COMMIT as PIN_BENCH, PINNED_CORPUS_COMMIT as PIN,
};
use crate::domain::run::PINNED_JAR_SHA256;

const OTHER_COMMIT: &str = "1111111111111111111111111111111111111111";

fn fetch(world: &Rc<RefCell<World>>) -> FetchReport {
    FetchOracle {
        fetcher: &FakeFetcher(Rc::clone(world)),
        store: &FakeStore(Rc::clone(world)),
        hasher: &FakeHasher(Rc::clone(world)),
    }
    .fetch(&request(), jar_pins(false))
}

fn temp_corpus() -> PathBuf {
    PathBuf::from(format!("/dest/.{CORPUS_DIR}.{}.tmp", std::process::id()))
}

fn temp_bench() -> PathBuf {
    PathBuf::from(format!(
        "/dest/benchmark/.tlaplus-examples.{}.tmp",
        std::process::id()
    ))
}

#[test]
fn a_new_directory_gets_all_three_artifacts_with_the_size_the_sha_and_the_heads() {
    let world = World::shared();
    let report = fetch(&world);
    let text = report.text();
    assert!(report.failure.is_none(), "{text}");
    assert_eq!(report.steps.len(), 3, "{text}");
    assert_eq!(report.steps[0].state, StepState::Fetched);
    assert_eq!(report.steps[0].name, "jar");
    assert!(text.contains("2274532 bytes"), "{text}");
    assert!(text.contains(PINNED_JAR_SHA256), "{text}");
    assert_eq!(report.steps[1].state, StepState::Fetched);
    assert!(text.contains(PIN), "{text}");
    assert!(text.contains("51.0 MiB"), "{text}");
    assert_eq!(report.steps[2].state, StepState::Fetched);
    assert_eq!(report.steps[2].name, "bench");
    assert!(text.contains(PIN_BENCH), "{text}");

    let world = world.borrow();
    assert!(world
        .files
        .contains_key(&PathBuf::from("/dest/tla2tools.jar")));
    assert!(world
        .dirs
        .contains_key(&PathBuf::from("/dest/tlaplus-v1.7.4")));
    assert!(world
        .dirs
        .contains_key(&PathBuf::from("/dest/benchmark/tlaplus-examples")));
    assert!(
        !world.files.contains_key(&temp_corpus()),
        "o temporário virou destino"
    );
    assert!(
        !world.dirs.contains_key(&temp_bench()),
        "o temporário do segundo corpus virou destino"
    );
    let calls = world.calls();
    assert!(calls[1].starts_with("download https://"), "{calls:?}");
    assert!(
        calls.iter().any(|c| c.contains(CORPUS_SPARSE_PATH)
            && c.contains(CORPUS_TAG)
            && c.contains(CORPUS_URL)),
        "{calls:?}"
    );
    assert!(
        calls
            .iter()
            .any(|c| c.starts_with("clone_commit") && c.contains(BENCH_CORPUS_URL)),
        "{calls:?}"
    );
    assert_eq!(
        calls.iter().filter(|c| c.starts_with("rename")).count(),
        3,
        "{calls:?}"
    );
}

#[test]
fn a_pinned_jar_and_the_two_corpus_at_the_pinned_commits_are_not_downloaded_again() {
    let world = World::shared();
    world.borrow_mut().put_jar(PINNED_JAR_SHA256);
    world.borrow_mut().put_corpus(PIN);
    world.borrow_mut().put_bench(PIN_BENCH);
    let report = fetch(&world);
    let text = report.text();
    assert!(report.failure.is_none(), "{text}");
    assert_eq!(report.steps.len(), 3, "{text}");
    assert!(report.steps.iter().all(|s| s.state == StepState::Ok));
    let calls = world.borrow().calls();
    assert!(
        !calls
            .iter()
            .any(|c| c.starts_with("download") || c.starts_with("clone")),
        "nada de rede: {calls:?}"
    );
}

#[test]
fn a_download_with_another_hash_aborts_with_expected_and_obtained_and_keeps_the_old_jar() {
    let world = World::shared();
    world.borrow_mut().put_jar(OTHER_SHA);
    world.borrow_mut().download_sha = OTHER_SHA.to_string();
    let report = fetch(&world);
    let text = report.text();
    assert!(report.failure.is_some(), "{text}");
    assert!(text.contains("erro"), "{text}");
    assert!(
        matches!(
            report.failure,
            Some(XtaskError::JarHashMismatch { ref expected, ref actual, .. })
                if expected == PINNED_JAR_SHA256 && actual == OTHER_SHA
        ),
        "{text}"
    );
    let world = world.borrow();
    let (sha, _) = world
        .files
        .get(&PathBuf::from("/dest/tla2tools.jar"))
        .expect("o jar antigo continua lá");
    assert_eq!(sha, OTHER_SHA, "o jar que existia não foi tocado");
    assert!(
        !world.calls().iter().any(|c| c.starts_with("rename")),
        "sha errado não renomeia: {:?}",
        world.calls()
    );
    assert!(
        !world.files.contains_key(&PathBuf::from(format!(
            "/dest/.{JAR_FILE}.{}.tmp",
            std::process::id()
        ))),
        "o temporário é apagado"
    );
}

#[test]
fn a_wrong_jar_in_place_is_replaced_only_after_the_download_matches_the_pin() {
    let world = World::shared();
    world.borrow_mut().put_jar(OTHER_SHA);
    let report = fetch(&world);
    let text = report.text();
    assert!(report.failure.is_none(), "{text}");
    assert_eq!(report.steps[0].state, StepState::Replaced, "{text}");
    let world = world.borrow();
    let (sha, _) = world
        .files
        .get(&PathBuf::from("/dest/tla2tools.jar"))
        .expect("o jar foi trocado");
    assert_eq!(sha, PINNED_JAR_SHA256);
}

#[test]
fn a_failed_download_reports_the_process_error_and_leaves_the_old_jar_alone() {
    let world = World::shared();
    world.borrow_mut().put_jar(OTHER_SHA);
    world.borrow_mut().download_error = Some("curl: (22) 404");
    let report = fetch(&world);
    assert!(report.failure.is_some(), "{}", report.text());
    assert!(report.text().contains("404"), "{}", report.text());
    let world = world.borrow();
    let (sha, _) = world
        .files
        .get(&PathBuf::from("/dest/tla2tools.jar"))
        .expect("o jar antigo continua lá");
    assert_eq!(sha, OTHER_SHA);
    assert!(!world.calls().iter().any(|c| c.starts_with("rename")));
}

#[test]
fn a_clone_that_lands_on_another_commit_is_discarded_and_nothing_is_renamed() {
    let world = World::shared();
    world.borrow_mut().clone_head = OTHER_COMMIT.to_string();
    let report = fetch(&world);
    let text = report.text();
    assert!(report.failure.is_some(), "{text}");
    assert!(text.contains(OTHER_COMMIT), "{text}");
    assert!(text.contains(PIN), "{text}");
    assert!(
        matches!(report.failure, Some(XtaskError::Corpus(_))),
        "{text}"
    );
    let world = world.borrow();
    assert!(!world
        .dirs
        .contains_key(&PathBuf::from("/dest/tlaplus-v1.7.4")));
    assert!(
        !world.dirs.contains_key(&temp_corpus()),
        "o clone errado foi apagado"
    );
    assert!(
        !world
            .calls()
            .iter()
            .any(|c| c.starts_with("rename") && c.contains(CORPUS_DIR)),
        "{:?}",
        world.calls()
    );
}

#[test]
fn an_existing_corpus_at_another_commit_is_an_error_and_the_clone_is_not_even_tried() {
    let world = World::shared();
    world.borrow_mut().put_corpus(OTHER_COMMIT);
    let report = fetch(&world);
    let text = report.text();
    assert!(report.failure.is_some(), "{text}");
    assert!(text.contains("/dest/tlaplus-v1.7.4"), "{text}");
    assert!(text.contains("nada foi tocado"), "{text}");
    let world = world.borrow();
    assert!(
        !world.calls().iter().any(|c| c.starts_with("clone")),
        "{:?}",
        world.calls()
    );
    assert_eq!(
        world.dirs.get(&PathBuf::from("/dest/tlaplus-v1.7.4")),
        Some(&OTHER_COMMIT.to_string()),
        "a árvore que existia continua igual"
    );
}

#[test]
fn an_existing_corpus_path_that_is_not_a_folder_is_an_error() {
    let world = World::shared();
    world.borrow_mut().files.insert(
        PathBuf::from("/dest/tlaplus-v1.7.4"),
        (OTHER_SHA.to_string(), 3),
    );
    let report = fetch(&world);
    assert!(report.failure.is_some(), "{}", report.text());
    assert!(
        report.text().contains("não é uma pasta"),
        "{}",
        report.text()
    );
    assert!(!world
        .borrow()
        .calls()
        .iter()
        .any(|c| c.starts_with("clone")));
}

#[test]
fn a_leftover_temporary_clone_is_removed_before_cloning() {
    let world = World::shared();
    world
        .borrow_mut()
        .dirs
        .insert(temp_corpus(), OTHER_COMMIT.to_string());
    let report = fetch(&world);
    assert!(report.failure.is_none(), "{}", report.text());
    let calls = world.borrow().calls();
    let removed = calls
        .iter()
        .position(|c| c == &format!("remove_dir_all {}", temp_corpus().display()))
        .expect("a sobra é removida");
    let cloned = calls
        .iter()
        .position(|c| c.starts_with("clone"))
        .expect("o clone roda");
    assert!(removed < cloned, "{calls:?}");
}

#[test]
fn a_failed_clone_reports_the_process_error_and_leaves_no_temporary() {
    let world = World::shared();
    world.borrow_mut().clone_error = Some("git: could not resolve host");
    let report = fetch(&world);
    assert!(report.failure.is_some(), "{}", report.text());
    assert!(
        report.text().contains("could not resolve host"),
        "{}",
        report.text()
    );
    assert!(!world.borrow().dirs.contains_key(&temp_corpus()));
    assert!(!world
        .borrow()
        .dirs
        .contains_key(&PathBuf::from("/dest/tlaplus-v1.7.4")));
}

#[test]
fn a_bench_clone_that_lands_on_another_commit_is_discarded_and_nothing_is_renamed() {
    let world = World::shared();
    world.borrow_mut().bench_head = OTHER_COMMIT.to_string();
    let report = fetch(&world);
    let text = report.text();
    assert!(report.failure.is_some(), "{text}");
    assert!(text.contains(OTHER_COMMIT), "{text}");
    assert!(text.contains(PIN_BENCH), "{text}");
    assert!(
        matches!(report.failure, Some(XtaskError::Corpus(_))),
        "{text}"
    );
    let world = world.borrow();
    assert!(!world
        .dirs
        .contains_key(&PathBuf::from("/dest/benchmark/tlaplus-examples")));
    assert!(
        !world.dirs.contains_key(&temp_bench()),
        "o clone errado do segundo corpus foi apagado"
    );
    assert!(
        !world
            .calls()
            .iter()
            .any(|c| c.starts_with("rename") && c.contains("tlaplus-examples")),
        "{:?}",
        world.calls()
    );
}

#[test]
fn an_existing_bench_corpus_at_another_commit_is_an_error_and_the_clone_is_not_even_tried() {
    let world = World::shared();
    world.borrow_mut().put_bench(OTHER_COMMIT);
    let report = fetch(&world);
    let text = report.text();
    assert!(report.failure.is_some(), "{text}");
    assert!(text.contains("benchmark/tlaplus-examples"), "{text}");
    assert!(text.contains("nada foi tocado"), "{text}");
    let world = world.borrow();
    assert!(
        !world.calls().iter().any(|c| c.starts_with("clone_commit")),
        "{:?}",
        world.calls()
    );
    assert_eq!(
        world
            .dirs
            .get(&PathBuf::from("/dest/benchmark/tlaplus-examples")),
        Some(&OTHER_COMMIT.to_string()),
        "a árvore que existia continua igual"
    );
}

#[test]
fn an_existing_bench_corpus_path_that_is_not_a_folder_is_an_error() {
    let world = World::shared();
    world.borrow_mut().files.insert(
        PathBuf::from("/dest/benchmark/tlaplus-examples"),
        (OTHER_SHA.to_string(), 3),
    );
    let report = fetch(&world);
    assert!(report.failure.is_some(), "{}", report.text());
    assert!(
        report.text().contains("não é uma pasta"),
        "{}",
        report.text()
    );
    assert!(!world
        .borrow()
        .calls()
        .iter()
        .any(|c| c.starts_with("clone_commit")));
}

#[test]
fn a_failed_bench_clone_reports_the_process_error_and_leaves_no_temporary() {
    let world = World::shared();
    world.borrow_mut().bench_clone_error = Some("git: not our ref");
    let report = fetch(&world);
    assert!(report.failure.is_some(), "{}", report.text());
    assert!(report.text().contains("not our ref"), "{}", report.text());
    assert!(!world.borrow().dirs.contains_key(&temp_bench()));
    assert!(!world
        .borrow()
        .dirs
        .contains_key(&PathBuf::from("/dest/benchmark/tlaplus-examples")));
}

#[test]
fn a_leftover_temporary_bench_clone_is_removed_before_cloning() {
    let world = World::shared();
    world
        .borrow_mut()
        .dirs
        .insert(temp_bench(), OTHER_COMMIT.to_string());
    let report = fetch(&world);
    assert!(report.failure.is_none(), "{}", report.text());
    let calls = world.borrow().calls();
    let removed = calls
        .iter()
        .position(|c| c == &format!("remove_dir_all {}", temp_bench().display()))
        .expect("a sobra é removida");
    let cloned = calls
        .iter()
        .position(|c| c.starts_with("clone_commit"))
        .expect("o clone roda");
    assert!(removed < cloned, "{calls:?}");
}
