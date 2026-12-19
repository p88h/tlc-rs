use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use super::FetchRequest;
use crate::domain::errors::{Result, XtaskError};
use crate::domain::fetch_oracle::{
    CORPUS_DIR, JAR_FILE, PINNED_BENCH_COMMIT as PIN_BENCH, PINNED_CORPUS_COMMIT as PIN,
};
use crate::domain::ports::{ArtifactFetcher, FetchStore, FileHasher};
use crate::domain::run::PINNED_JAR_SHA256;

pub(super) const OTHER_SHA: &str =
    "00ffeec0d6f1f6b7e0a1a1c2d3e4f5061728394a5b6c7d8e9f0a1b2c3d4e5f60";

#[derive(Default)]
pub(super) struct World {
    pub(super) files: BTreeMap<PathBuf, (String, u64)>,
    pub(super) dirs: BTreeMap<PathBuf, String>,
    pub(super) calls: Vec<String>,
    pub(super) download_sha: String,
    pub(super) download_bytes: u64,
    pub(super) downloads: BTreeMap<&'static str, (String, u64)>,
    pub(super) clone_head: String,
    pub(super) bench_head: String,
    pub(super) dir_bytes: u64,
    pub(super) download_error: Option<&'static str>,
    pub(super) clone_error: Option<&'static str>,
    pub(super) bench_clone_error: Option<&'static str>,
}

impl World {
    pub(super) fn new() -> Self {
        World {
            download_sha: PINNED_JAR_SHA256.to_string(),
            download_bytes: 2_274_532,
            clone_head: PIN.to_string(),
            bench_head: PIN_BENCH.to_string(),
            dir_bytes: 53_477_000,
            ..World::default()
        }
    }

    pub(super) fn shared() -> Rc<RefCell<World>> {
        let mut world = World::new();
        world
            .files
            .insert(PathBuf::from("/dest/outro.txt"), (OTHER_SHA.to_string(), 1));
        Rc::new(RefCell::new(world))
    }

    pub(super) fn put_jar(&mut self, sha: &str) {
        self.files.insert(
            PathBuf::from("/dest").join(JAR_FILE),
            (sha.to_string(), 2_274_532),
        );
    }

    pub(super) fn put_corpus(&mut self, head: &str) {
        self.dirs
            .insert(PathBuf::from("/dest").join(CORPUS_DIR), head.to_string());
    }

    pub(super) fn put_bench(&mut self, head: &str) {
        self.dirs.insert(
            PathBuf::from("/dest/benchmark/tlaplus-examples"),
            head.to_string(),
        );
    }

    pub(super) fn calls(&self) -> Vec<String> {
        self.calls.clone()
    }
}

pub(super) struct FakeFetcher(pub(super) Rc<RefCell<World>>);

impl ArtifactFetcher for FakeFetcher {
    fn download(&self, url: &str, dest: &Path) -> Result<u64> {
        let mut world = self.0.borrow_mut();
        world
            .calls
            .push(format!("download {url} -> {}", dest.display()));
        if let Some(message) = world.download_error {
            return Err(XtaskError::Process(message.to_string()));
        }
        let (sha, bytes) = match world.downloads.get(url) {
            Some(known) => known.clone(),
            None => (world.download_sha.clone(), world.download_bytes),
        };
        world.files.insert(dest.to_path_buf(), (sha, bytes));
        Ok(bytes)
    }

    fn clone_at_tag(&self, url: &str, tag: &str, sparse: &str, dest: &Path) -> Result<()> {
        let mut world = self.0.borrow_mut();
        world
            .calls
            .push(format!("clone {url} {tag} {sparse} -> {}", dest.display()));
        if let Some(message) = world.clone_error {
            return Err(XtaskError::Process(message.to_string()));
        }
        let head = world.clone_head.clone();
        world.dirs.insert(dest.to_path_buf(), head);
        Ok(())
    }

    fn clone_at_commit(&self, url: &str, commit: &str, dest: &Path) -> Result<()> {
        let mut world = self.0.borrow_mut();
        world
            .calls
            .push(format!("clone_commit {url} {commit} -> {}", dest.display()));
        if let Some(message) = world.bench_clone_error {
            return Err(XtaskError::Process(message.to_string()));
        }
        let head = world.bench_head.clone();
        world.dirs.insert(dest.to_path_buf(), head);
        Ok(())
    }

    fn head(&self, repo: &Path) -> Result<String> {
        let mut world = self.0.borrow_mut();
        world.calls.push(format!("head {}", repo.display()));
        world.dirs.get(repo).cloned().ok_or_else(|| {
            XtaskError::Process(format!("{} não é um repositório git", repo.display()))
        })
    }
}

pub(super) struct FakeStore(pub(super) Rc<RefCell<World>>);

impl FetchStore for FakeStore {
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
        if let Some(file) = world.files.remove(from) {
            world.files.insert(to.to_path_buf(), file);
        } else if let Some(head) = world.dirs.remove(from) {
            world.dirs.insert(to.to_path_buf(), head);
        } else {
            return Err(XtaskError::Process(format!(
                "{} não existe para renomear",
                from.display()
            )));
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
        world.files.retain(|known, _| !known.starts_with(path));
        Ok(())
    }

    fn dir_size(&self, path: &Path) -> Result<u64> {
        self.0
            .borrow_mut()
            .calls
            .push(format!("dir_size {}", path.display()));
        Ok(self.0.borrow().dir_bytes)
    }
}

pub(super) struct FakeHasher(pub(super) Rc<RefCell<World>>);

impl FileHasher for FakeHasher {
    fn sha256_hex(&self, path: &Path) -> Result<String> {
        let mut world = self.0.borrow_mut();
        world.calls.push(format!("sha256 {}", path.display()));
        world
            .files
            .get(path)
            .map(|(sha, _)| sha.clone())
            .ok_or_else(|| {
                XtaskError::io(
                    format!("calculando o SHA-256 de {}", path.display()),
                    std::io::Error::new(std::io::ErrorKind::NotFound, "não existe"),
                )
            })
    }
}

pub(super) fn request() -> FetchRequest {
    FetchRequest {
        into: PathBuf::from("/dest"),
        bench_into: PathBuf::from("/dest/benchmark/tlaplus-examples"),
    }
}
