//! O caso de uso do `fetch-oracle` (card CD-TLARS-054-T02): obtém o jar pinado e os dois corpus,
//! cada um no commit fixado. Cada artefato vai para um temporário no mesmo volume do destino e só
//! é renomeado depois de a medida bater com o pin; um artefato já correto não é baixado de novo.
//!
//! Política de substituição: o jar é um arquivo imutável pinado por SHA-256, então trocá-lo (por
//! rename atômico) é como se conserta um jar errado; os corpus são árvores git que podem ter
//! trabalho local, e por isso nunca são apagados — HEAD diferente é erro com o caminho na mensagem.

use std::path::{Path, PathBuf};

use crate::domain::doctor::matches_sha;
use crate::domain::errors::{Result, XtaskError};
use crate::domain::fetch_oracle::{
    human_bytes, is_pinned_bench_commit, is_pinned_commit, FetchReport, FetchStep, JarPin,
    StepState, BENCH_CORPUS_DIR, BENCH_CORPUS_URL, CORPUS_DIR, CORPUS_SPARSE_PATH, CORPUS_TAG,
    CORPUS_URL, PINNED_BENCH_COMMIT, PINNED_CORPUS_COMMIT, TLC174_JAR, TLC18_JAR,
};
use crate::domain::ports::{ArtifactFetcher, FetchStore, FileHasher};
#[cfg(test)]
use crate::domain::{fetch_oracle::JAR_FILE, run::PINNED_JAR_SHA256};

/// Onde gravar os artefatos: `into` leva o jar e o primeiro corpus, `bench_into` o segundo (a
/// `bench-check` e o `doctor` procuram esse corpus no caminho padrão `benchmark/tlaplus-examples`).
#[derive(Debug, Clone)]
pub struct FetchRequest {
    pub into: PathBuf,
    pub bench_into: PathBuf,
}

pub struct FetchOracle<'a> {
    pub fetcher: &'a dyn ArtifactFetcher,
    pub store: &'a dyn FetchStore,
    pub hasher: &'a dyn FileHasher,
}

impl FetchOracle<'_> {
    /// Roda as etapas em ordem e para na primeira que falhar; o relatório leva o que já deu certo.
    pub fn fetch(&self, request: &FetchRequest) -> FetchReport {
        self.fetch_jars(request, &[TLC174_JAR])
    }

    pub fn fetch_with_tlc18(&self, request: &FetchRequest) -> FetchReport {
        self.fetch_jars(request, &[TLC174_JAR, TLC18_JAR])
    }

    fn fetch_jars(&self, request: &FetchRequest, jars: &[JarPin]) -> FetchReport {
        let into = &request.into;
        let mut report = FetchReport::default();
        if let Err(error) = self.store.create_dir_all(into) {
            return report.fail("destino", error);
        }
        for pin in jars {
            match self.jar(into, pin) {
                Ok(step) => report.push(step),
                Err(error) => return report.fail(pin.step, error),
            }
        }
        match self.corpus(into) {
            Ok(step) => report.push(step),
            Err(error) => return report.fail("corpus", error),
        }
        match self.bench_corpus(&request.bench_into) {
            Ok(step) => report.push(step),
            Err(error) => return report.fail("bench", error),
        }
        report
    }

    /// O jar: já no lugar com o SHA-256 pinado não desce de novo; senão desce para um temporário e
    /// só o rename o torna o jar — um download corrompido não toca no que existia.
    fn jar(&self, into: &Path, pin: &JarPin) -> Result<FetchStep> {
        let jar = into.join(pin.file);
        if self.store.exists(&jar) {
            let actual = self.hasher.sha256_hex(&jar)?;
            if matches_sha(&actual, pin.sha256) {
                return Ok(FetchStep::new(
                    pin.step,
                    StepState::Ok,
                    format!("{} (sha256 {actual}, o pinado)", jar.display()),
                ));
            }
        }
        let temp = into.join(format!(".{}.{}.tmp", pin.file, std::process::id()));
        let bytes = self.fetcher.download(pin.url, &temp)?;
        let actual = match self.hasher.sha256_hex(&temp) {
            Ok(actual) => actual,
            Err(error) => {
                let _ = self.store.remove_file(&temp);
                return Err(error);
            }
        };
        if !matches_sha(&actual, pin.sha256) {
            let _ = self.store.remove_file(&temp);
            return Err(XtaskError::JarHashMismatch {
                path: jar,
                expected: pin.sha256.to_string(),
                actual: actual.trim().to_string(),
            });
        }
        let replaced = self.store.exists(&jar);
        self.store.rename(&temp, &jar)?;
        let state = if replaced {
            StepState::Replaced
        } else {
            StepState::Fetched
        };
        Ok(FetchStep::new(
            pin.step,
            state,
            format!(
                "{} ({bytes} bytes, sha256 {})",
                jar.display(),
                actual.trim()
            ),
        ))
    }

    /// O corpus: HEAD pinado não clona de novo; outro HEAD num clone existente é erro sem tocar em
    /// nada. O clone novo também é conferido antes do rename, e o temporário só é apagado por nós.
    fn corpus(&self, into: &Path) -> Result<FetchStep> {
        let corpus = into.join(CORPUS_DIR);
        if self.store.is_dir(&corpus) {
            let head = self.fetcher.head(&corpus)?;
            if is_pinned_commit(&head) {
                return Ok(FetchStep::new(
                    "corpus",
                    StepState::Ok,
                    format!("{} (HEAD {}, o pinado)", corpus.display(), head.trim()),
                ));
            }
            return Err(XtaskError::Corpus(format!(
                "{} já existe com HEAD {}, não o pinado {PINNED_CORPUS_COMMIT}: nada foi tocado; \
                 mova ou remova a pasta e rode de novo",
                corpus.display(),
                head.trim()
            )));
        }
        if self.store.exists(&corpus) {
            return Err(XtaskError::Corpus(format!(
                "{} existe e não é uma pasta: nada foi tocado",
                corpus.display()
            )));
        }
        let temp = into.join(format!(".{CORPUS_DIR}.{}.tmp", std::process::id()));
        if self.store.exists(&temp) {
            self.store.remove_dir_all(&temp)?;
        }
        if let Err(error) =
            self.fetcher
                .clone_at_tag(CORPUS_URL, CORPUS_TAG, CORPUS_SPARSE_PATH, &temp)
        {
            let _ = self.store.remove_dir_all(&temp);
            return Err(error);
        }
        let head = self.fetcher.head(&temp)?;
        if !is_pinned_commit(&head) {
            self.store.remove_dir_all(&temp)?;
            return Err(XtaskError::Corpus(format!(
                "o clone de {CORPUS_URL} veio com HEAD {}, não o pinado {PINNED_CORPUS_COMMIT}: \
                 o temporário foi apagado e nada foi tocado",
                head.trim()
            )));
        }
        let bytes = self.store.dir_size(&temp)?;
        self.store.rename(&temp, &corpus)?;
        Ok(FetchStep::new(
            "corpus",
            StepState::Fetched,
            format!(
                "{} (HEAD {}, {} com .git)",
                corpus.display(),
                head.trim(),
                human_bytes(bytes)
            ),
        ))
    }

    /// O segundo corpus: mesma disciplina do primeiro, mas o pin é um commit e não uma tag, então o
    /// clone é init + fetch raso do SHA + checkout. A pasta pai (`benchmark/`) ainda não existe no
    /// runner: é criada antes do temporário, no mesmo volume do destino.
    fn bench_corpus(&self, dest: &Path) -> Result<FetchStep> {
        if self.store.is_dir(dest) {
            let head = self.fetcher.head(dest)?;
            if is_pinned_bench_commit(&head) {
                return Ok(FetchStep::new(
                    "bench",
                    StepState::Ok,
                    format!("{} (HEAD {}, o pinado)", dest.display(), head.trim()),
                ));
            }
            return Err(XtaskError::Corpus(format!(
                "{} já existe com HEAD {}, não o pinado {PINNED_BENCH_COMMIT}: nada foi tocado; \
                 mova ou remova a pasta e rode de novo",
                dest.display(),
                head.trim()
            )));
        }
        if self.store.exists(dest) {
            return Err(XtaskError::Corpus(format!(
                "{} existe e não é uma pasta: nada foi tocado",
                dest.display()
            )));
        }
        let parent = dest.parent().filter(|path| !path.as_os_str().is_empty());
        if let Some(parent) = parent {
            self.store.create_dir_all(parent)?;
        }
        let temp = temp_sibling(dest, BENCH_CORPUS_DIR)?;
        if self.store.exists(&temp) {
            self.store.remove_dir_all(&temp)?;
        }
        if let Err(error) =
            self.fetcher
                .clone_at_commit(BENCH_CORPUS_URL, PINNED_BENCH_COMMIT, &temp)
        {
            let _ = self.store.remove_dir_all(&temp);
            return Err(error);
        }
        let head = self.fetcher.head(&temp)?;
        if !is_pinned_bench_commit(&head) {
            self.store.remove_dir_all(&temp)?;
            return Err(XtaskError::Corpus(format!(
                "o clone de {BENCH_CORPUS_URL} veio com HEAD {}, não o pinado {PINNED_BENCH_COMMIT}: \
                 o temporário foi apagado e nada foi tocado",
                head.trim()
            )));
        }
        let bytes = self.store.dir_size(&temp)?;
        self.store.rename(&temp, dest)?;
        Ok(FetchStep::new(
            "bench",
            StepState::Fetched,
            format!(
                "{} (HEAD {}, {} com .git)",
                dest.display(),
                head.trim(),
                human_bytes(bytes)
            ),
        ))
    }
}

/// O temporário ao lado do destino, no mesmo volume: `<pai>/.<nome>.<pid>.tmp`. O nome do corpus
/// tem uma pasta (`benchmark/tlaplus-examples`) e o temporário não pode herdá-la.
fn temp_sibling(dest: &Path, name: &str) -> Result<PathBuf> {
    let file = name
        .rsplit('/')
        .next()
        .ok_or_else(|| XtaskError::Corpus(format!("nome de corpus vazio em {name}")))?;
    let parent = dest
        .parent()
        .ok_or_else(|| XtaskError::Corpus(format!("{} não tem pasta pai", dest.display())))?;
    Ok(parent.join(format!(".{file}.{}.tmp", std::process::id())))
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_tlc18;
