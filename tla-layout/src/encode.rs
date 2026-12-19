use tla_value::Value;

use crate::error::{outside, outside_with, probing, unsupported, LayoutError};
use crate::types::{interval_len, member_index, Domain, FiniteType, Kind};

impl FiniteType {
    pub fn encode(&self, value: &Value, out: &mut [u64]) -> Result<(), LayoutError> {
        debug_assert_eq!(out.len(), self.slots());
        match self.kind() {
            Kind::Bool => match value {
                Value::Bool(flag) => {
                    out[0] = u64::from(*flag);
                    Ok(())
                }
                _ => Err(outside("BOOLEAN", value)),
            },
            Kind::Int { low, high } => match value {
                Value::Int(number) if number >= low && number <= high => {
                    out[0] = i64::from(*number) as u64;
                    Ok(())
                }
                _ => Err(outside_with(
                    || format!("an integer in {low}..{high}"),
                    value,
                )),
            },
            Kind::Enum(_) => match self.enum_index(value) {
                Some(position) => {
                    out[0] = position as u64;
                    Ok(())
                }
                None => Err(outside("a member of the enumerated universe", value)),
            },
            Kind::Fcn { domain, range } => encode_fcn(domain, range, value, out),
            Kind::Record(fields) => {
                let Value::Record(record) = value else {
                    return Err(outside("a record", value));
                };
                let (names, values) = record.normalized_parts()?;
                if names.len() != fields.len()
                    || names.iter().zip(fields).any(|(n, f)| *n != f.name)
                {
                    return Err(outside("a record with the declared field names", value));
                }
                let mut at = 0;
                for (field, element) in fields.iter().zip(values) {
                    let next = at + field.ty.slots();
                    field.ty.encode(element, &mut out[at..next])?;
                    at = next;
                }
                Ok(())
            }
            Kind::Tuple(elems) => {
                let items = tuple_items(value, elems.len())?;
                let mut at = 0;
                for (ty, element) in elems.iter().zip(&items) {
                    let next = at + ty.slots();
                    ty.encode(element, &mut out[at..next])?;
                    at = next;
                }
                Ok(())
            }
            Kind::Subset { members, .. } => encode_subset(members, value, out),
            Kind::Union(variants) => encode_union(variants, value, out),
            Kind::Seq { elem, cap } => encode_seq(elem, *cap, value, out),
        }
    }
}

fn seq_items(value: &Value) -> Result<Vec<Value>, LayoutError> {
    match value {
        Value::Tuple(tuple) => Ok(tuple.elems.clone()),
        Value::Fcn(fcn) => {
            let (listed, values) = fcn.normalized_parts()?;
            let one_to_n = match (listed, fcn.intv) {
                (None, Some(interval)) => interval.low == 1,
                (Some(keys), _) => keys
                    .iter()
                    .enumerate()
                    .all(|(at, key)| matches!(key, Value::Int(number) if i64::from(*number) == at as i64 + 1)),
                (None, None) => false,
            };
            if one_to_n {
                Ok(values.to_vec())
            } else {
                Err(outside("a sequence", value))
            }
        }
        _ => Err(outside("a sequence", value)),
    }
}

fn encode_seq(
    elem: &FiniteType,
    cap: usize,
    value: &Value,
    out: &mut [u64],
) -> Result<(), LayoutError> {
    let items = seq_items(value)?;
    if items.len() > cap {
        return Err(outside_with(
            || format!("a sequence of at most {cap} elements"),
            value,
        ));
    }
    out.fill(0);
    out[0] = items.len() as u64;
    let width = elem.slots();
    for (position, item) in items.iter().enumerate() {
        let from = 1 + position * width;
        elem.encode(item, &mut out[from..from + width])?;
    }
    Ok(())
}

fn tuple_items(value: &Value, arity: usize) -> Result<Vec<Value>, LayoutError> {
    match value {
        Value::Tuple(tuple) if tuple.elems.len() == arity => Ok(tuple.elems.clone()),
        Value::Fcn(fcn) => {
            let (domain, values) = fcn.normalized_parts()?;
            let one_to_n = match (domain, fcn.intv) {
                (None, Some(interval)) => interval.low == 1 && values.len() == arity,
                _ => false,
            };
            if one_to_n {
                Ok(values.to_vec())
            } else {
                Err(outside("a tuple of the declared arity", value))
            }
        }
        _ => Err(outside("a tuple of the declared arity", value)),
    }
}

fn encode_fcn(
    domain: &Domain,
    range: &FiniteType,
    value: &Value,
    out: &mut [u64],
) -> Result<(), LayoutError> {
    let items: Vec<Value> = match value {
        Value::Fcn(fcn) => {
            let (listed, values) = fcn.normalized_parts()?;
            check_domain(domain, listed, fcn.intv, values.len(), value)?;
            values.to_vec()
        }
        Value::Tuple(tuple) => match domain {
            Domain::Interval { low: 1, high } if interval_len(1, *high) == tuple.elems.len() => {
                tuple.elems.clone()
            }
            _ => return Err(outside("a function over the declared domain", value)),
        },
        _ => return Err(outside("a function", value)),
    };
    let width = range.slots();
    for (position, element) in items.iter().enumerate() {
        range.encode(element, &mut out[position * width..(position + 1) * width])?;
    }
    Ok(())
}

fn check_domain(
    domain: &Domain,
    listed: Option<&[Value]>,
    interval: Option<tla_value::interval::Interval>,
    count: usize,
    value: &Value,
) -> Result<(), LayoutError> {
    if count != domain.len() {
        return Err(outside("a function over the declared domain", value));
    }
    let same = match (listed, interval) {
        (None, Some(found)) => match domain {
            Domain::Interval { low, high } => found.low == *low && found.high == *high,
            Domain::Keys(_) => (0..count).all(|i| {
                domain
                    .key_at(i)
                    .equals(&Value::Int(found.low.wrapping_add(i as i32)))
                    .unwrap_or(false)
            }),
        },
        (Some(keys), _) => keys
            .iter()
            .enumerate()
            .all(|(i, key)| key.equals(&domain.key_at(i)).unwrap_or(false)),
        (None, None) => return Err(unsupported("a function without a domain")),
    };
    if same {
        Ok(())
    } else {
        Err(outside("a function over the declared domain", value))
    }
}

fn encode_subset(members: &[Value], value: &Value, out: &mut [u64]) -> Result<(), LayoutError> {
    out.fill(0);
    let elems = crate::observe::enumerate(value).map_err(|error| match error {
        LayoutError::Unsupported(_) => outside("an enumerated set", value),
        other => other,
    })?;
    for member in &elems {
        let Some(position) = member_index(members, member)? else {
            return Err(outside("a subset of the declared universe", member));
        };
        out[position / 64] |= 1u64 << (position % 64);
    }
    Ok(())
}

fn encode_union(
    variants: &[FiniteType],
    value: &Value,
    out: &mut [u64],
) -> Result<(), LayoutError> {
    let widest = variants.iter().map(FiniteType::slots).max().unwrap_or(0);
    let mut scratch = vec![0u64; widest];
    for (tag, variant) in variants.iter().enumerate() {
        let width = variant.slots();
        match probing(|| variant.encode(value, &mut scratch[..width])) {
            Ok(()) => {
                out.fill(0);
                out[0] = tag as u64;
                out[1..=width].copy_from_slice(&scratch[..width]);
                return Ok(());
            }
            Err(LayoutError::Outside(_)) => {}
            Err(other) => return Err(other),
        }
    }
    let mut refusals: Vec<String> = Vec::new();
    for variant in variants {
        let mut again = vec![0u64; variant.slots()];
        if let Err(error) = variant.encode(value, &mut again) {
            refusals.push(error.detail().to_string());
        }
    }
    Err(LayoutError::Outside(format!(
        "no variant of the union holds the value: {}",
        refusals.join("; ")
    )))
}
