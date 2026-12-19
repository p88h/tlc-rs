use std::sync::Arc;

use tla_intern::Tok;
use tla_value::Value;

use crate::error::{unsupported, LayoutError};
use crate::universe::Universe;

pub const MAX_SLOTS: usize = 1 << 22;
pub const MAX_SUBSET_BITS: usize = 1 << 16;
pub const MAX_UNION_VARIANTS: usize = 8;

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
            Domain::Keys(universe) => universe.value_at(position).cloned().unwrap_or(Value::Null),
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
    Int {
        low: i32,
        high: i32,
    },
    Enum(Arc<Universe>),
    Fcn {
        domain: Domain,
        range: Box<FiniteType>,
    },
    Record(Vec<Field>),
    Tuple(Vec<FiniteType>),
    Subset {
        elem: Box<FiniteType>,
        members: Arc<Vec<Value>>,
    },
    Union(Vec<FiniteType>),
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
        FiniteType {
            kind: Kind::Bool,
            slots: 1,
        }
    }

    pub fn int(low: i32, high: i32) -> FiniteType {
        FiniteType {
            kind: Kind::Int { low, high },
            slots: 1,
        }
    }

    pub fn enumeration(universe: Universe) -> FiniteType {
        FiniteType {
            kind: Kind::Enum(Arc::new(universe)),
            slots: 1,
        }
    }

    pub fn fcn(domain: Domain, range: FiniteType) -> Result<FiniteType, LayoutError> {
        let slots = check_slots(domain.len().checked_mul(range.slots))?;
        Ok(FiniteType {
            kind: Kind::Fcn {
                domain,
                range: Box::new(range),
            },
            slots,
        })
    }

    pub fn record(mut fields: Vec<Field>) -> Result<FiniteType, LayoutError> {
        fields.sort_by_key(|field| field.name.get());
        if fields.windows(2).any(|pair| pair[0].name == pair[1].name) {
            return Err(unsupported("a record repeats a field name"));
        }
        let slots = check_slots(
            fields
                .iter()
                .try_fold(0usize, |sum, f| sum.checked_add(f.ty.slots)),
        )?;
        Ok(FiniteType {
            kind: Kind::Record(fields),
            slots,
        })
    }

    pub fn tuple(elems: Vec<FiniteType>) -> Result<FiniteType, LayoutError> {
        let slots = check_slots(
            elems
                .iter()
                .try_fold(0usize, |sum, e| sum.checked_add(e.slots)),
        )?;
        Ok(FiniteType {
            kind: Kind::Tuple(elems),
            slots,
        })
    }

    pub fn subset(elem: FiniteType, members: Vec<Value>) -> Result<FiniteType, LayoutError> {
        let count = members.len();
        if count > MAX_SUBSET_BITS {
            return Err(unsupported(format!(
                "SUBSET of {count} elements exceeds {MAX_SUBSET_BITS}"
            )));
        }
        Ok(FiniteType {
            kind: Kind::Subset {
                elem: Box::new(elem),
                members: Arc::new(members),
            },
            slots: count.div_ceil(64),
        })
    }

    pub fn union(variants: Vec<FiniteType>) -> Result<FiniteType, LayoutError> {
        if variants.len() < 2 || variants.len() > MAX_UNION_VARIANTS {
            return Err(unsupported(format!(
                "a union needs 2 to {MAX_UNION_VARIANTS} variants"
            )));
        }
        let widest = variants
            .iter()
            .map(|variant| variant.slots)
            .max()
            .unwrap_or(0);
        let slots = check_slots(widest.checked_add(1))?;
        Ok(FiniteType {
            kind: Kind::Union(variants),
            slots,
        })
    }

    pub fn kind(&self) -> &Kind {
        &self.kind
    }

    pub fn slots(&self) -> usize {
        self.slots
    }

    pub fn enum_index(&self, value: &Value) -> Option<usize> {
        match &self.kind {
            Kind::Enum(universe) => universe.index_of(value),
            _ => None,
        }
    }
}

pub(crate) fn member_index(members: &[Value], value: &Value) -> Result<Option<usize>, LayoutError> {
    let (mut low, mut high) = (0usize, members.len());
    while low < high {
        let middle = low + (high - low) / 2;
        match members[middle].compare_to(value)? {
            0 => return Ok(Some(middle)),
            order if order < 0 => low = middle + 1,
            _ => high = middle,
        }
    }
    Ok(None)
}
