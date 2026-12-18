use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use super::*;
use crate::domain::fetch_oracle::{JAR_URL, TLC18_JAR_FILE, TLC18_JAR_URL, TLC18_STEP};
use crate::domain::run::PINNED_TLC18_JAR_SHA256;

const OTHER_SHA: &str = "00ffeec0d6f1f6b7e0a1a1c2d3e4f5061728394a5b6c7d8e9f0a1b2c3d4e5f60";

#[derive(Default)]
struct World {
    files: BTreeMap<PathBuf, String>,
    dirs: BTreeMap<PathBuf, String>,
    downloads: BTreeMap<&'static str, String>,
    calls: Vec<String>,
}

type Shared = Rc<RefCell<World>>;

fn world() -> Shared {
    let mut world = World::default();
    world
        .downloads
        .insert(JAR_URL, PINNED_JAR_SHA256.to_string());
    world
        .downloads
        .insert(TLC18_JAR_URL, PINNED_TLC18_JAR_SHA256.to_string());
    Rc::new(RefCell::new(world))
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

struct Fetcher(Shared);

impl ArtifactFetcher for Fetcher {
    fn download(&self, url: &str, dest: &Path) -> Result<u64> {
        let mut world = self.0.borrow_mut();
        world
            .calls
            .push(format!("download {url} -> {}", dest.display()));
        let sha = world
            .downloads
            .get(url)
            .cloned()
            .ok_or_else(|| XtaskError::Process(format!("404 {url}")))?;
        world.files.insert(dest.to_path_buf(), sha);
        Ok(4_515_105)
    }

    fn clone_at_tag(&self, url: &str, tag: &str, _sparse: &str, dest: &Path) -> Result<()> {
        let mut world = self.0.borrow_mut();
        world
            .calls
            .push(format!("clone {url} {tag} -> {}", dest.display()));
        world
            .dirs
            .insert(dest.to_path_buf(), PINNED_CORPUS_COMMIT.to_string());
        Ok(())
    }

    fn clone_at_commit(&self, url: &str, commit: &str, dest: &Path) -> Result<()> {
        let mut world = self.0.borrow_mut();
        world
            .calls
            .push(format!("clone_commit {url} {commit} -> {}", dest.display()));
        world.dirs.insert(dest.to_path_buf(), commit.to_string());
        Ok(())
    }

    fn head(&self, repo: &Path) -> Result<String> {
        let mut world = self.0.borrow_mut();
        world.calls.push(format!("head {}", repo.display()));
        world
            .dirs
            .get(repo)
            .cloned()
            .ok_or_else(|| XtaskError::Process(format!("{} sem git", repo.display())))
    }
}

struct Store(Shared);

impl FetchStore for Store {
    fn create_dir_all(&self, path: &Path) -> Result<()> {
        self.0
            .borrow_mut()
            .calls
            .push(format!("create_dir_all {}", path.display()));
        Ok(())
    }

    fn exists(&self, path: &Path) -> bool {
        let world = self.0.borrow();
        world.files.contains_key(path) || world.dirs.contains_key(path)
    }

    fn is_dir(&self, path: &Path) -> bool {
        self.0.borrow().dirs.contains_key(path)
    }

    fn rename(&self, from: &Path, to: &Path) -> Result<()> {
        let mut world = self.0.borrow_mut();
        world
            .calls
            .push(format!("rename {} -> {}", from.display(), to.display()));
        if let Some(sha) = world.files.remove(from) {
            world.files.insert(to.to_path_buf(), sha);
        } else if let Some(head) = world.dirs.remove(from) {
            world.dirs.insert(to.to_path_buf(), head);
        }
        Ok(())
    }

    fn remove_file(&self, path: &Path) -> Result<()> {
        let mut world = self.0.borrow_mut();
        world.calls.push(format!("remove_file {}", path.display()));
        world.files.remove(path);
        Ok(())
    }

    fn remove_dir_all(&self, path: &Path) -> Result<()> {
        let mut world = self.0.borrow_mut();
        world
            .calls
            .push(format!("remove_dir_all {}", path.display()));
        world.dirs.remove(path);
        Ok(())
    }

    fn dir_size(&self, _path: &Path) -> Result<u64> {
        Ok(53_477_000)
    }
}

struct Hasher(Shared);

impl FileHasher for Hasher {
    fn sha256_hex(&self, path: &Path) -> Result<String> {
        let mut world = self.0.borrow_mut();
        world.calls.push(format!("sha256 {}", path.display()));
        world
            .files
            .get(path)
            .cloned()
            .ok_or_else(|| XtaskError::Process(format!("{} não existe", path.display())))
    }
}

fn request() -> FetchRequest {
    FetchRequest {
        into: PathBuf::from("/dest"),
        bench_into: PathBuf::from("/dest/benchmark/tlaplus-examples"),
    }
}

fn run(world: &Shared, with_tlc18: bool) -> FetchReport {
    let oracle = FetchOracle {
        fetcher: &Fetcher(Rc::clone(world)),
        store: &Store(Rc::clone(world)),
        hasher: &Hasher(Rc::clone(world)),
    };
    if with_tlc18 {
        oracle.fetch_with_tlc18(&request())
    } else {
        oracle.fetch(&request())
    }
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
    let world = world.borrow();
    assert_eq!(
        world.files.get(&jar_18()),
        Some(&PINNED_TLC18_JAR_SHA256.to_string())
    );
    assert_eq!(
        world.files.get(&jar_174()),
        Some(&PINNED_JAR_SHA256.to_string())
    );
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
        .insert(TLC18_JAR_URL, OTHER_SHA.to_string());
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
    world
        .borrow_mut()
        .files
        .insert(jar_18(), PINNED_TLC18_JAR_SHA256.to_uppercase());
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
        .insert(jar_18(), PINNED_JAR_SHA256.to_string());
    let report = run(&world, true);
    assert!(report.failure.is_none(), "{}", report.text());
    assert_eq!(report.steps[1].state, StepState::Replaced);
    let world = world.borrow();
    assert_eq!(
        world.files.get(&jar_18()),
        Some(&PINNED_TLC18_JAR_SHA256.to_string())
    );
    assert_eq!(
        world.files.get(&jar_174()),
        Some(&PINNED_JAR_SHA256.to_string())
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
