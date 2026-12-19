use std::fmt;

use tla_value::ValueError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LayoutError {
    Outside(String),
    Unsupported(String),
    Value(String),
}

impl fmt::Display for LayoutError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LayoutError::Outside(detail) => write!(f, "value outside the finite type: {detail}"),
            LayoutError::Unsupported(detail) => {
                write!(f, "unsupported by the flat layout: {detail}")
            }
            LayoutError::Value(detail) => write!(f, "value error: {detail}"),
        }
    }
}

impl LayoutError {
    pub fn detail(&self) -> &str {
        match self {
            LayoutError::Outside(detail)
            | LayoutError::Unsupported(detail)
            | LayoutError::Value(detail) => detail,
        }
    }
}

impl std::error::Error for LayoutError {}

impl From<ValueError> for LayoutError {
    fn from(error: ValueError) -> Self {
        LayoutError::Value(error.message.clone())
    }
}

pub(crate) fn outside(expected: &str, value: &tla_value::Value) -> LayoutError {
    let mut text = format!("{value:?}");
    if text.len() > 96 {
        text.truncate(96);
        text.push_str("...");
    }
    LayoutError::Outside(format!("expected {expected}, found {text}"))
}

pub(crate) fn unsupported(detail: impl Into<String>) -> LayoutError {
    LayoutError::Unsupported(detail.into())
}
