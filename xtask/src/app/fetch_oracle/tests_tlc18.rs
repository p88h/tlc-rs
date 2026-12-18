use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use super::fakes::*;
use super::*;
use crate::domain::fetch_oracle::{
    jar_pins, JAR_FILE, TLC18_JAR_BYTES, TLC18_JAR_FILE, TLC18_JAR_URL, TLC18_STEP,
};
use crate::domain::run::{PINNED_JAR_SHA256, PINNED_TLC18_JAR_SHA256};

type Shared = Rc<RefCell<World>>;

fn world() -> Shared {
    let world = World::shared();
    world.borrow_mut().downloads.insert(
        TLC18_JAR_URL,
        (PINNED_TLC18_JAR_SHA256.to_string(), TLC18_JAR_BYTES),
    );
    world
}

fn jar_174() -> PathBuf {
    PathBuf::from("/dest").join(JAR_FILE)
}

fn jar_18() -> PathBuf {
    PathBuf::from("/dest").join(TLC18_JAR_FILE)
}

fn temp_18() -> PathBuf {
    PathBuf::from(format!(
        "/dest/.{TLC18_JAR_FILE}.{}.tmp",
        std::process::id()
    ))
}

fn sha_of(world: &Shared, path: &Path) -> Option<String> {
    world.borrow().files.get(path).map(|(sha, _)| sha.clone())
}

fn run(world: &Shared, with_tlc18: bool) -> FetchReport {
    FetchOracle {
        fetcher: &FakeFetcher(Rc::clone(world)),
        store: &FakeStore(Rc::clone(world)),
        hasher: &FakeHasher(Rc::clone(world)),
    }
    .fetch(&request(), jar_pins(with_tlc18))
}

fn names(report: &FetchReport) -> Vec<&'static str> {
    report.steps.iter().map(|step| step.name).collect()
}

#[test]
fn the_tlc18_jar_is_fetched_beside_the_174_jar_and_renamed_after_the_hash_matches() {
    let world = world();
    let report = run(&world, true);
    let text = report.text();
    assert!(report.failure.is_none(), "{text}");
    assert_eq!(names(&report), vec!["jar", TLC18_STEP, "corpus", "bench"]);
    assert_eq!(report.steps[1].state, StepState::Fetched, "{text}");
    assert!(text.contains(PINNED_TLC18_JAR_SHA256), "{text}");
    assert!(text.contains("4515105 bytes"), "{text}");
    assert_eq!(
        sha_of(&world, &jar_18()).as_deref(),
        Some(PINNED_TLC18_JAR_SHA256)
    );
    assert_eq!(
        sha_of(&world, &jar_174()).as_deref(),
        Some(PINNED_JAR_SHA256)
    );
    let world = world.borrow();
    assert!(
        !world.files.contains_key(&temp_18()),
        "o temporário virou destino"
    );
    let rename = format!("rename {} -> {}", temp_18().display(), jar_18().display());
    assert!(world.calls.contains(&rename), "{:?}", world.calls);
    assert!(
        world.calls.contains(&format!(
            "download {TLC18_JAR_URL} -> {}",
            temp_18().display()
        )),
        "{:?}",
        world.calls
    );
}

#[test]
fn a_tlc18_download_with_another_hash_is_refused_and_its_temporary_is_removed() {
    let world = world();
    world
        .borrow_mut()
        .downloads
        .insert(TLC18_JAR_URL, (OTHER_SHA.to_string(), TLC18_JAR_BYTES));
    let report = run(&world, true);
    let text = report.text();
    assert!(
        matches!(
            report.failure,
            Some(XtaskError::JarHashMismatch { ref expected, ref actual, ref path })
                if expected == PINNED_TLC18_JAR_SHA256 && actual == OTHER_SHA && path == &jar_18()
        ),
        "{text}"
    );
    assert_eq!(names(&report), vec!["jar", TLC18_STEP], "{text}");
    assert_eq!(report.steps[1].state, StepState::Error, "{text}");
    let world = world.borrow();
    assert!(
        !world.files.contains_key(&temp_18()),
        "o temporário é apagado"
    );
    assert!(!world.files.contains_key(&jar_18()), "nada foi renomeado");
    assert!(
        world
            .calls
            .contains(&format!("remove_file {}", temp_18().display())),
        "{:?}",
        world.calls
    );
    assert!(
        !world.calls.iter().any(|c| c.starts_with("clone")),
        "o fetch para na primeira falha: {:?}",
        world.calls
    );
}

#[test]
fn a_tlc18_jar_already_pinned_is_not_downloaded_again() {
    let world = world();
    world.borrow_mut().files.insert(
        jar_18(),
        (PINNED_TLC18_JAR_SHA256.to_uppercase(), TLC18_JAR_BYTES),
    );
    let report = run(&world, true);
    let text = report.text();
    assert!(report.failure.is_none(), "{text}");
    assert_eq!(report.steps[1].name, TLC18_STEP);
    assert_eq!(report.steps[1].state, StepState::Ok, "{text}");
    assert!(text.contains("o pinado"), "{text}");
    let calls = world.borrow().calls.clone();
    assert!(
        !calls.iter().any(|c| c.contains(TLC18_JAR_URL)),
        "{calls:?}"
    );
}

#[test]
fn a_tlc18_jar_with_the_174_hash_is_replaced_and_the_174_jar_is_left_alone() {
    let world = world();
    world
        .borrow_mut()
        .files
        .insert(jar_18(), (PINNED_JAR_SHA256.to_string(), TLC18_JAR_BYTES));
    let report = run(&world, true);
    assert!(report.failure.is_none(), "{}", report.text());
    assert_eq!(report.steps[1].state, StepState::Replaced);
    assert_eq!(
        sha_of(&world, &jar_18()).as_deref(),
        Some(PINNED_TLC18_JAR_SHA256)
    );
    assert_eq!(
        sha_of(&world, &jar_174()).as_deref(),
        Some(PINNED_JAR_SHA256)
    );
}

#[test]
fn without_the_flag_the_fetch_is_the_174_fetch_and_never_touches_the_tlc18_jar() {
    let plain = world();
    let report = run(&plain, false);
    assert!(report.failure.is_none(), "{}", report.text());
    assert_eq!(names(&report), vec!["jar", "corpus", "bench"]);
    let calls = plain.borrow().calls.clone();
    assert!(
        !calls
            .iter()
            .any(|c| c.contains(TLC18_JAR_FILE) || c.contains(TLC18_JAR_URL)),
        "{calls:?}"
    );

    let extended = world();
    let with = run(&extended, true);
    let kept: String = with
        .text()
        .lines()
        .filter(|line| !line.contains(TLC18_STEP))
        .map(|line| format!("{line}\n"))
        .collect();
    assert_eq!(kept, report.text(), "a flag só acrescenta a etapa do 1.8");
    let extra: Vec<String> = extended
        .borrow()
        .calls
        .iter()
        .filter(|c| !c.contains(TLC18_JAR_FILE) && !c.contains(TLC18_JAR_URL))
        .cloned()
        .collect();
    assert_eq!(
        extra, calls,
        "as outras operações são as mesmas, na mesma ordem"
    );
}
