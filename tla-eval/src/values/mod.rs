//! Os valores que o avaliador define e que atravessam o protocolo de `Value` pela porta `ExtValue`.

#[cfg(test)]
mod ext_kind_bench;
pub mod fcn_lambda;
mod fcn_lambda_apply;
#[cfg(test)]
mod fcn_lambda_tests;
pub mod fcn_params;
mod lazy_cache;
#[cfg(test)]
mod lazy_shape_bench;
pub mod lazy_value;
#[cfg(test)]
mod lazy_value_tests;
pub mod method;
pub mod op_lambda;
pub mod op_rcd;
pub mod set_pred;
pub mod user_value;

pub use fcn_lambda::FcnLambdaValue;
pub use fcn_params::FcnParams;
pub use lazy_value::LazyValue;
pub use method::{MethodValue, NativeFn};
pub use op_lambda::OpLambdaValue;
pub use op_rcd::OpRcdValue;
pub use set_pred::{PredVars, SetPredValue};
pub use user_value::{UserObj, UserValue};
