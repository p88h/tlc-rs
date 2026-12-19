#![deny(unsafe_code)]

mod arith;
mod engine;
mod lower;
#[allow(unsafe_code)]
mod runtime;

#[cfg(test)]
mod tests;

pub use engine::Jit;
