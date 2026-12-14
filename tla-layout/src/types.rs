use std::sync::Arc;

use tla_intern::Tok;
use tla_value::Value;

use crate::error::{unsupported, LayoutError};
use crate::universe::{ScalarKind, Universe};

pub const MAX_SLOTS: usize = 1 << 22;
pub const MAX_SUBSET_BITS: usize = 1 << 16;

#[derive(Debug, Clone)]
pub enum Domain {
    Interval { low: i32, high: i32 },
    Keys(Arc<Universe>),
}

impl Domain {
    pub fn len(&self) -> usize {
        match self {
            Domain::Interval { low, high } => interval_len(*low, *high),
            Domain::Keys(universe) => universe.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn key_at(&self, position: usize) -> Value {
        match self {
            Domain::Interval { low, .. } => Value::Int(low.wrapping_add(position as i32)),
            Domain::Keys(universe) => universe
                .value_at(position)
                .cloned()
                .unwrap_or(Value::Null),
        }
    }
}

pub(crate) fn interval_len(low: i32, high: i32) -> usize {
    if low > high {
        0
    } else {
        (i64::from(high) - i64::from(low) + 1) as usize
    }
}

#[derive(Debug, Clone)]
pub struct Field {
    pub name: Tok,
    pub ty: FiniteType,
}

#[derive(Debug, Clone)]
pub enum Kind {
    Bool,
    Int { low: i32, high: i32 },
    Str(Arc<Universe>),
    Model(Arc<Universe>),
    Fcn { domain: Domain, range: Box<FiniteType> },
    Record(Vec<Field>),
    Tuple(Vec<FiniteType>),
    Subset { elem: Box<FiniteType>, count: usize },
}

#[derive(Debug, Clone)]
pub struct FiniteType {
    kind: Kind,
    slots: usize,
}

fn check_slots(slots: Option<usize>) -> Result<usize, LayoutError> {
    match slots {
        Some(slots) if slots <= MAX_SLOTS => Ok(slots),
        _ => Err(unsupported(format!("the layout exceeds {MAX_SLOTS} slots"))),
    }
}

impl FiniteType {
    pub fn bool() -> FiniteType {
        FiniteType { kind: Kind::Bool, slots: 1 }
    }

    pub fn int(low: i32, high: i32) -> FiniteType {
        FiniteType { kind: Kind::Int { low, high }, slots: 1 }
    }

    pub fn strings(universe: Universe) -> Result<FiniteType, LayoutError> {
        if universe.kind() != ScalarKind::Str {
            return Err(unsupported("a string type needs a universe of strings"));
        }
        Ok(FiniteType { kind: Kind::Str(Arc::new(universe)), slots: 1 })
    }

    pub fn models(universe: Universe) -> Result<FiniteType, LayoutError> {
        if universe.kind() != ScalarKind::Model {
            return Err(unsupported("a model type needs a universe of model values"));
        }
        Ok(FiniteType { kind: Kind::Model(Arc::new(universe)), slots: 1 })
    }

    pub fn fcn(domain: Domain, range: FiniteType) -> Result<FiniteType, LayoutError> {
        let slots = check_slots(domain.len().checked_mul(range.slots))?;
        Ok(FiniteType { kind: Kind::Fcn { domain, range: Box::new(range) }, slots })
    }

    pub fn record(mut fields: Vec<Field>) -> Result<FiniteType, LayoutError> {
        fields.sort_by_key(|field| field.name.get());
        if fields.windows(2).any(|pair| pair[0].name == pair[1].name) {
            return Err(unsupported("a record repeats a field name"));
        }
        let slots = check_slots(fields.iter().try_fold(0usize, |sum, f| sum.checked_add(f.ty.slots)))?;
        Ok(FiniteType { kind: Kind::Record(fields), slots })
    }

    pub fn tuple(elems: Vec<FiniteType>) -> Result<FiniteType, LayoutError> {
        let slots = check_slots(elems.iter().try_fold(0usize, |sum, e| sum.checked_add(e.slots)))?;
        Ok(FiniteType { kind: Kind::Tuple(elems), slots })
    }

    pub fn subset(elem: FiniteType) -> Result<FiniteType, LayoutError> {
        let count = elem
            .scalar_count()
            .ok_or_else(|| unsupported("SUBSET needs a scalar element type"))?;
        if count > MAX_SUBSET_BITS {
            return Err(unsupported(format!("SUBSET of {count} elements exceeds {MAX_SUBSET_BITS}")));
        }
        Ok(FiniteType {
            kind: Kind::Subset { elem: Box::new(elem), count },
            slots: count.div_ceil(64),
        })
    }

    pub fn kind(&self) -> &Kind {
        &self.kind
    }

    pub fn slots(&self) -> usize {
        self.slots
    }

    pub fn scalar_count(&self) -> Option<usize> {
        match &self.kind {
            Kind::Bool => Some(2),
            Kind::Int { low, high } => Some(interval_len(*low, *high)),
            Kind::Str(universe) | Kind::Model(universe) => Some(universe.len()),
            _ => None,
        }
    }

    pub fn scalar_value(&self, position: usize) -> Option<Value> {
        match &self.kind {
            Kind::Bool if position < 2 => Some(Value::Bool(position == 1)),
            Kind::Int { low, high } if position < interval_len(*low, *high) => {
                Some(Value::Int(low.wrapping_add(position as i32)))
            }
            Kind::Str(universe) | Kind::Model(universe) => universe.value_at(position).cloned(),
            _ => None,
        }
    }

    pub fn scalar_index(&self, value: &Value) -> Option<usize> {
        match (&self.kind, value) {
            (Kind::Bool, Value::Bool(flag)) => Some(usize::from(*flag)),
            (Kind::Int { low, high }, Value::Int(number)) if number >= low && number <= high => {
                Some((i64::from(*number) - i64::from(*low)) as usize)
            }
            (Kind::Str(universe), Value::Str(_)) | (Kind::Model(universe), Value::Model(_)) => {
                universe.index_of(value)
            }
            _ => None,
        }
    }
}
