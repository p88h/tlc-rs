use tla_value::Value;

use crate::error::{unsupported, LayoutError};
use crate::observe::Shape;
use crate::types::{Domain, Field, FiniteType};
use crate::universe::{key_of, Universe};

impl FiniteType {
    pub fn from_set(set: &Value) -> Result<FiniteType, LayoutError> {
        match set {
            Value::SetOfFcns(lazy) => {
                FiniteType::fcn(domain_of(&lazy.domain)?, FiniteType::from_set(&lazy.range)?)
            }
            Value::SetOfRcds(lazy) => {
                let names = lazy.names.to_vec();
                let mut fields = Vec::with_capacity(names.len());
                for (name, member) in names.into_iter().zip(&lazy.values) {
                    fields.push(Field {
                        name,
                        ty: FiniteType::from_set(member)?,
                    });
                }
                FiniteType::record(fields)
            }
            Value::SetOfTuples(lazy) => {
                let mut elems = Vec::with_capacity(lazy.sets.len());
                for member in &lazy.sets {
                    elems.push(FiniteType::from_set(member)?);
                }
                FiniteType::tuple(elems)
            }
            Value::Subset(lazy) => {
                let elem = FiniteType::from_set(&lazy.set)?;
                FiniteType::subset(elem, members(&lazy.set)?)
            }
            _ => scalar_set(set),
        }
    }

    pub fn from_values(values: &[Value]) -> Result<FiniteType, LayoutError> {
        if values.is_empty() {
            return Err(unsupported("the type set is empty"));
        }
        let mut shape = Shape::Empty;
        for value in values {
            shape.join(Shape::of(value)?)?;
        }
        shape.into_type()
    }
}

fn members(set: &Value) -> Result<Vec<Value>, LayoutError> {
    match set.to_set_enum()? {
        Some(Value::Set(listed)) => Ok(listed.normalized_elems()?.to_vec()),
        _ => Err(unsupported("the type set is not an enumerable set")),
    }
}

fn scalar_set(set: &Value) -> Result<FiniteType, LayoutError> {
    let elems = members(set)?;
    match elems.first() {
        None => Err(unsupported("the type set is empty")),
        Some(Value::Bool(_)) if elems.iter().all(|e| matches!(e, Value::Bool(_))) => {
            Ok(FiniteType::bool())
        }
        Some(Value::Int(_)) if elems.iter().all(|e| matches!(e, Value::Int(_))) => {
            let numbers = ints(&elems);
            let low = numbers.iter().copied().min().unwrap_or(0);
            let high = numbers.iter().copied().max().unwrap_or(0);
            Ok(FiniteType::int(low, high))
        }
        Some(_) if elems.iter().all(|e| key_of(e).is_some()) => {
            Ok(FiniteType::enumeration(Universe::new(elems)?))
        }
        Some(_)
            if elems.iter().all(|e| {
                matches!(
                    e,
                    Value::Record(_)
                        | Value::Tuple(_)
                        | Value::Fcn(_)
                        | Value::Set(_)
                        | Value::Interval(_)
                )
            }) =>
        {
            FiniteType::from_values(&elems)
        }
        Some(_) => Err(unsupported("the type set is not a set of one scalar kind")),
    }
}

fn ints(elems: &[Value]) -> Vec<i32> {
    elems
        .iter()
        .filter_map(|e| match e {
            Value::Int(number) => Some(*number),
            _ => None,
        })
        .collect()
}

fn domain_of(set: &Value) -> Result<Domain, LayoutError> {
    if let Value::Interval(interval) = set {
        return Ok(Domain::Interval {
            low: interval.low,
            high: interval.high,
        });
    }
    let elems = members(set)?;
    if elems.is_empty() {
        return Ok(Domain::Interval { low: 1, high: 0 });
    }
    if elems.iter().all(|e| matches!(e, Value::Int(_))) {
        let numbers = ints(&elems);
        let (low, high) = (numbers[0], numbers[numbers.len() - 1]);
        let contiguous = (i64::from(high) - i64::from(low) + 1) as usize == numbers.len();
        if contiguous {
            return Ok(Domain::Interval { low, high });
        }
    }
    Ok(Domain::Keys(std::sync::Arc::new(Universe::new(elems)?)))
}
