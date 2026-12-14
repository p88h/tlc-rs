mod decode;
mod encode;
mod error;
mod fingerprint;
mod infer;
mod state;
mod types;
mod universe;

#[cfg(test)]
mod tests;

pub use error::LayoutError;
pub use state::{StateLayout, VarLayout};
pub use types::{Domain, Field, FiniteType, Kind, MAX_SLOTS, MAX_SUBSET_BITS};
pub use universe::{ScalarKind, Universe};
