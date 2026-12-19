//! A conferência do jar: nenhuma medição vale se o jar não for o pinado.

use std::path::Path;

use crate::domain::errors::{Result, XtaskError};
use crate::domain::ports::FileHasher;
use crate::domain::run::{PINNED_JAR_SHA256, PINNED_TLC18_JAR_SHA256};

/// Confere o SHA-256 do jar contra o pinado e devolve o hash.
pub fn verify_pinned_jar(hasher: &dyn FileHasher, jar: &Path) -> Result<String> {
    verify_jar(hasher, jar, PINNED_JAR_SHA256)
}

pub fn verify_tlc18_jar(hasher: &dyn FileHasher, jar: &Path) -> Result<String> {
    verify_jar(hasher, jar, PINNED_TLC18_JAR_SHA256)
}

pub fn verify_jar(hasher: &dyn FileHasher, jar: &Path, expected: &str) -> Result<String> {
    let actual = hasher.sha256_hex(jar)?;
    if actual != expected {
        return Err(XtaskError::JarHashMismatch {
            path: jar.to_path_buf(),
            expected: expected.to_string(),
            actual,
        });
    }
    Ok(actual)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::test_support::FixedHasher;

    #[test]
    fn the_pinned_hash_passes_and_any_other_is_refused_with_both_hashes() {
        let jar = Path::new("/jar/tla2tools.jar");
        assert_eq!(
            verify_pinned_jar(&FixedHasher(PINNED_JAR_SHA256), jar).expect("o pinado passa"),
            PINNED_JAR_SHA256
        );
        let error = verify_pinned_jar(&FixedHasher("00ff"), jar).expect_err("outro hash");
        let message = error.to_string();
        assert!(
            message.contains("00ff") && message.contains(PINNED_JAR_SHA256),
            "{message}"
        );
    }

    #[test]
    fn an_explicit_hash_is_the_one_checked_and_the_174_pin_is_not_implied() {
        let jar = Path::new("/jar/tla2tools-1.8.0.jar");
        assert_eq!(
            verify_jar(
                &FixedHasher(PINNED_TLC18_JAR_SHA256),
                jar,
                PINNED_TLC18_JAR_SHA256
            )
            .expect("o hash dado passa"),
            PINNED_TLC18_JAR_SHA256
        );
        let error = verify_jar(
            &FixedHasher(PINNED_JAR_SHA256),
            jar,
            PINNED_TLC18_JAR_SHA256,
        )
        .expect_err("o pin 1.7.4 não serve para o 1.8");
        let message = error.to_string();
        assert!(
            message.contains(PINNED_TLC18_JAR_SHA256) && message.contains(PINNED_JAR_SHA256),
            "{message}"
        );
        assert!(verify_pinned_jar(&FixedHasher(PINNED_TLC18_JAR_SHA256), jar).is_err());
    }

    #[test]
    fn the_tlc18_check_takes_only_the_18_pin() {
        let jar = Path::new("/jar/tla2tools-1.8.0.jar");
        assert_eq!(
            verify_tlc18_jar(&FixedHasher(PINNED_TLC18_JAR_SHA256), jar).expect("the 1.8 pin"),
            PINNED_TLC18_JAR_SHA256
        );
        let error =
            verify_tlc18_jar(&FixedHasher(PINNED_JAR_SHA256), jar).expect_err("the 1.7.4 pin");
        assert!(
            error.to_string().contains(PINNED_TLC18_JAR_SHA256),
            "{error}"
        );
    }
}
