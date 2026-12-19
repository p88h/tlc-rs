use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trap {
    Overflow,
    DivisionByZero,
    BadModulus(i64),
    BadAddress { region: &'static str, slot: i64 },
    BadShift(i64),
    Program { code: u32, message: String },
    Budget,
    Hang { limit_ms: u64 },
}

impl fmt::Display for Trap {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Trap::Overflow => write!(f, "Integer overflow"),
            Trap::DivisionByZero => write!(f, "Division by zero"),
            Trap::BadModulus(found) => write!(f, "the modulus {found} is not a positive number"),
            Trap::BadAddress { region, slot } => {
                write!(f, "slot {slot} is outside the {region} region")
            }
            Trap::BadShift(amount) => write!(f, "shift amount {amount} is outside 0..63"),
            Trap::Program { code, message } => write!(f, "trap {code}: {message}"),
            Trap::Budget => write!(f, "the step budget of the program ran out"),
            Trap::Hang { limit_ms } => write!(
                f,
                "a Metal expand level did not finish within {limit_ms} ms"
            ),
        }
    }
}

impl std::error::Error for Trap {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Invalid(pub String);

impl fmt::Display for Invalid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid flat program: {}", self.0)
    }
}

impl std::error::Error for Invalid {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub what: String,
    pub reason: String,
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.what, self.reason)
    }
}
