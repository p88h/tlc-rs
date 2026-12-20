mod decode;
mod encode;
mod error;
mod fingerprint;
mod fp_plan;
mod fp_value;
mod infer;
mod observe;
mod state;
mod symmetry;
mod symmetry_ops;
mod types;
mod universe;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_observe;
#[cfg(test)]
mod tests_seq;

pub use error::LayoutError;
pub use observe::{enumerate, StateShape};
pub use state::{StateLayout, VarLayout};
pub use symmetry::SymmetryPlan;
pub use types::{Domain, Field, FiniteType, Kind, MAX_SLOTS, MAX_SUBSET_BITS, MAX_UNION_VARIANTS};
pub use universe::Universe;
