//! Os valores do TLC: o modelo de valores, a comparação, a impressão e a impressão digital.
//!
//! Derivado de `tlc2.value`, `tlc2.pprint` e `util` do TLA+ Tools, tag v1.7.4 (commit 5a47802b).
//! Licença MIT do original: veja NOTICE.

mod apply;
mod compare;
mod convert;
mod deep_copy;
mod enumerate;
pub mod error;
pub mod except;
pub mod ext;
pub mod fcn_cmp;
pub mod fcn_rcd;
mod fingerprint;
pub mod fp64;
pub mod fp64_term;
pub mod fp_bytes;
mod generated;
mod hint;
pub mod interval;
pub mod kind;
pub mod lazy;
pub mod model;
mod ops;
pub mod perm;
mod permute;
#[cfg(test)]
mod pool_tests;
pub mod pprint;
mod print;
#[cfg(test)]
mod read_tests;
pub mod record;
mod reducible;
#[cfg(test)]
mod reducible_tests;
pub mod set_enum;
pub mod shared;
pub mod source;
pub mod spin;
pub mod symmetry_fp;
#[cfg(test)]
mod test_support;
pub mod tuple;
pub mod value;

pub use enumerate::{Elements, ElementsSource};
pub use error::{ErrorClass, VResult, ValueError};
pub use except::ValueExcept;
pub use ext::ExtValue;
pub use fingerprint::{state_fingerprint, state_fingerprint_opt};
pub use fp64::Fp64;
pub use fp64_term::Fp64Term;
pub use perm::{permutation_subgroup, MVPerm};
pub use pprint::{mypp, ppr};
pub use print::print_version;
pub use value::Value;
