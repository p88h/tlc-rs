mod emit;
mod error;

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
mod engine;
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
mod expand;
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
mod fingerprint;
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
mod hash;
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
mod predicates;
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
mod runtime;
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
mod visited;

pub use emit::{emit_predicate, emit_program};
pub use error::{MetalError, MetalResult};

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub use engine::Metal;
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub use expand::{DeviceLevel, ExpandKernel};
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub use fingerprint::FingerprintKernel;
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub use hash::HashKernel;
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub use runtime::{available, compile_source, prelude, Device};
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub use visited::VisitedTable;

#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
pub fn available() -> bool {
    false
}

#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
pub fn compile_source(_source: &str) -> MetalResult<()> {
    Err(MetalError::Unsupported(
        "the Metal backend needs macOS aarch64".into(),
    ))
}

#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
pub fn prelude() -> &'static str {
    ""
}

pub fn refuse_reason() -> Option<&'static str> {
    if available() {
        None
    } else {
        Some("no Metal device on this host")
    }
}
