#[cfg(feature = "fp-stats")]
mod on;

#[cfg(feature = "fp-stats")]
pub use on::*;

#[cfg(not(feature = "fp-stats"))]
mod off;

#[cfg(not(feature = "fp-stats"))]
pub use off::*;
