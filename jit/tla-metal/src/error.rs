use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MetalError {
    Unsupported(String),
    Compile(String),
    Device(String),
    Emit(String),
    Overflow,
    Hang { limit_ms: u64 },
}

impl fmt::Display for MetalError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MetalError::Unsupported(text)
            | MetalError::Compile(text)
            | MetalError::Device(text)
            | MetalError::Emit(text) => out.write_str(text),
            MetalError::Overflow => out.write_str("the Metal buffer capacity overflowed"),
            MetalError::Hang { limit_ms } => write!(
                out,
                "a Metal expand level did not finish within {limit_ms} ms"
            ),
        }
    }
}

impl std::error::Error for MetalError {}

pub type MetalResult<T> = Result<T, MetalError>;
