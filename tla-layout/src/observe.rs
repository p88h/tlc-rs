use std::collections::{BTreeSet, HashSet};

use tla_intern::Tok;
use tla_value::Value;

use crate::error::{unsupported, LayoutError};
use crate::state::StateLayout;
use crate::types::{interval_len, member_index, Domain, Field, FiniteType, MAX_SUBSET_BITS};
use crate::universe::{key_of, Key, Universe};

#[derive(Debug, Clone)]
pub(crate) enum Keys {
    Interval { low: i32, high: i32 },
    Listed(Vec<Value>),
}

impl Keys {
    fn same(&self, other: &Keys) -> bool {
        match (self, other) {
            (Keys::Interval { low, high }, Keys::Interval { low: l, high: h }) => {
                low == l && high == h
            }
            (Keys::Listed(mine), Keys::Listed(theirs)) => {
                mine.len() == theirs.len()
                    && mine
                        .iter()
                        .zip(theirs)
                        .all(|(a, b)| a.equals(b).unwrap_or(false))
            }
            _ => false,
        }
    }
}

#[derive(Debug, Default, Clone)]
pub(crate) struct Scalars {
    bools: u8,
    ints: BTreeSet<i32>,
    range: Option<(i32, i32)>,
    overflow: bool,
    atoms: Vec<Value>,
    seen: HashSet<Key>,
}

#[derive(Debug, Clone)]
pub(crate) enum Shape {
    Empty,
    Scalar(Scalars),
    Fcn {
        keys: Keys,
        range: Box<Shape>,
    },
    Tuple(Vec<Shape>),
    Seq {
        elem: Box<Shape>,
        cap: usize,
    },
    Union(Vec<Shape>),
    Record {
        names: Vec<Tok>,
        fields: Vec<Shape>,
    },
    Set {
        members: Vec<Value>,
        elem: Box<Shape>,
    },
}

pub fn enumerate(value: &Value) -> Result<Vec<Value>, LayoutError> {
    match value {
        Value::Set(set) => Ok(set.normalized_elems()?.to_vec()),
        Value::Interval(interval) => Ok(interval.as_values()?),
        other => match other.to_set_enum()? {
            Some(Value::Set(set)) => Ok(set.normalized_elems()?.to_vec()),
            _ => Err(unsupported("a set that cannot be enumerated")),
        },
    }
}

fn conflict(what: &str) -> LayoutError {
    unsupported(format!("the sampled states disagree on {what}"))
}

fn keys_of(listed: Vec<Value>) -> Keys {
    let all_ints: Option<Vec<i32>> = listed
        .iter()
        .map(|key| match key {
            Value::Int(number) => Some(*number),
            _ => None,
        })
        .collect();
    if let Some(numbers) = all_ints {
        match (numbers.first(), numbers.last()) {
            (Some(&low), Some(&high)) if interval_len(low, high) == numbers.len() => {
                return Keys::Interval { low, high }
            }
            _ => {}
        }
    }
    if listed.is_empty() {
        return Keys::Interval { low: 1, high: 0 };
    }
    Keys::Listed(listed)
}

impl Shape {
    pub(crate) fn of(value: &Value) -> Result<Shape, LayoutError> {
        match value {
            Value::Bool(_) | Value::Int(_) | Value::Str(_) | Value::Model(_) => {
                let mut scalars = Scalars::default();
                scalars.add(value);
                Ok(Shape::Scalar(scalars))
            }
            Value::Fcn(fcn) => {
                let (listed, values) = fcn.normalized_parts()?;
                let keys = match (listed, fcn.intv) {
                    (Some(listed), _) => keys_of(listed.to_vec()),
                    (None, Some(found)) => Keys::Interval {
                        low: found.low,
                        high: found.high,
                    },
                    (None, None) => return Err(unsupported("a function without a domain")),
                };
                Ok(Shape::Fcn {
                    keys,
                    range: Box::new(joined(values)?),
                })
            }
            Value::Tuple(tuple) => Ok(Shape::Tuple(
                tuple
                    .elems
                    .iter()
                    .map(Shape::of)
                    .collect::<Result<Vec<_>, _>>()?,
            )),
            Value::Record(record) => {
                let (names, values) = record.normalized_parts()?;
                let fields = values
                    .iter()
                    .map(Shape::of)
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(Shape::Record {
                    names: names.to_vec(),
                    fields,
                })
            }
            Value::Set(_) | Value::Interval(_) => {
                let members = enumerate(value)?;
                let elem = joined(&members)?;
                Ok(Shape::Set {
                    members,
                    elem: Box::new(elem),
                })
            }
            other if other.to_set_enum().ok().flatten().is_some() => {
                let members = enumerate(other)?;
                let elem = joined(&members)?;
                Ok(Shape::Set {
                    members,
                    elem: Box::new(elem),
                })
            }
            other => Err(unsupported(format!(
                "a value of kind {other:?} has no flat layout"
            ))),
        }
    }

    fn unifies(&self, other: &Shape) -> bool {
        let one_to_n = |high: i32, arity: usize| usize::try_from(high).is_ok_and(|n| n == arity);
        match (self, other) {
            (Shape::Scalar(_), Shape::Scalar(_)) | (Shape::Set { .. }, Shape::Set { .. }) => true,
            _ if self.growable_with(other) => true,
            (Shape::Tuple(a), Shape::Tuple(b)) => a.len() == b.len(),
            (
                Shape::Tuple(a),
                Shape::Fcn {
                    keys: Keys::Interval { low: 1, high },
                    ..
                },
            )
            | (
                Shape::Fcn {
                    keys: Keys::Interval { low: 1, high },
                    ..
                },
                Shape::Tuple(a),
            ) => one_to_n(*high, a.len()),
            (Shape::Fcn { keys: a, .. }, Shape::Fcn { keys: b, .. }) => a.same(b),
            (Shape::Record { names: a, .. }, Shape::Record { names: b, .. }) => a == b,
            _ => false,
        }
    }

    fn fixed_len(&self) -> Option<usize> {
        match self {
            Shape::Tuple(items) => Some(items.len()),
            Shape::Fcn {
                keys: Keys::Interval { low: 1, high },
                ..
            } => usize::try_from(*high).ok(),
            _ => None,
        }
    }

    fn is_seq_like(&self) -> bool {
        matches!(self, Shape::Seq { .. }) || self.fixed_len().is_some()
    }

    fn growable_with(&self, other: &Shape) -> bool {
        self.is_seq_like()
            && other.is_seq_like()
            && !(self.fixed_len().is_some() && self.fixed_len() == other.fixed_len())
    }

    fn into_seq(self) -> Result<(Shape, usize), LayoutError> {
        match self {
            Shape::Seq { elem, cap } => Ok((*elem, cap)),
            Shape::Tuple(items) => {
                let cap = items.len();
                let mut elem = Shape::Empty;
                for item in items {
                    elem.join(item)?;
                }
                Ok((elem, cap))
            }
            Shape::Fcn {
                keys: Keys::Interval { low: 1, high },
                range,
            } => Ok((*range, usize::try_from(high).unwrap_or(0))),
            _ => Err(conflict("the kind of a sequence")),
        }
    }

    pub(crate) fn join(&mut self, other: Shape) -> Result<(), LayoutError> {
        if matches!(other, Shape::Empty) {
            return Ok(());
        }
        if matches!(self, Shape::Empty) {
            *self = other;
            return Ok(());
        }
        let incoming = match other {
            Shape::Union(variants) => variants,
            single => vec![single],
        };
        let mut variants = match std::mem::replace(self, Shape::Empty) {
            Shape::Union(variants) => variants,
            single => vec![single],
        };
        for variant in incoming {
            match variants
                .iter_mut()
                .find(|existing| existing.unifies(&variant))
            {
                Some(existing) => existing.join_same(variant)?,
                None => variants.push(variant),
            }
        }
        *self = if variants.len() == 1 {
            variants.remove(0)
        } else {
            Shape::Union(variants)
        };
        Ok(())
    }

    fn join_same(&mut self, other: Shape) -> Result<(), LayoutError> {
        match (&mut *self, other) {
            (_, Shape::Empty) => Ok(()),
            (Shape::Empty, other) => {
                *self = other;
                Ok(())
            }
            (Shape::Scalar(mine), Shape::Scalar(theirs)) => mine.absorb(theirs),
            (mine, theirs) if mine.growable_with(&theirs) => {
                let (mut elem, cap) = std::mem::replace(mine, Shape::Empty).into_seq()?;
                let (more, longer) = theirs.into_seq()?;
                elem.join(more)?;
                *mine = Shape::Seq {
                    elem: Box::new(elem),
                    cap: cap.max(longer),
                };
                Ok(())
            }
            (Shape::Tuple(mine), Shape::Tuple(theirs)) => join_tuples(mine, theirs),
            (
                Shape::Tuple(mine),
                Shape::Fcn {
                    keys: Keys::Interval { low: 1, high },
                    range,
                },
            ) if usize::try_from(high).is_ok_and(|n| n == mine.len()) => {
                let theirs = vec![*range; mine.len()];
                join_tuples(mine, theirs)
            }
            (
                Shape::Fcn {
                    keys: Keys::Interval { low: 1, high },
                    range,
                },
                Shape::Tuple(theirs),
            ) if usize::try_from(*high).is_ok_and(|n| n == theirs.len()) => {
                let mut mine = vec![(**range).clone(); theirs.len()];
                join_tuples(&mut mine, theirs)?;
                *self = Shape::Tuple(mine);
                Ok(())
            }
            (
                Shape::Fcn { keys, range },
                Shape::Fcn {
                    keys: other_keys,
                    range: other_range,
                },
            ) => {
                if !keys.same(&other_keys) {
                    return Err(conflict("the domain of a function"));
                }
                range.join(*other_range)
            }
            (
                Shape::Record { names, fields },
                Shape::Record {
                    names: other_names,
                    fields: other_fields,
                },
            ) => {
                if *names != other_names {
                    return Err(conflict("the field names of a record"));
                }
                for (mine, theirs) in fields.iter_mut().zip(other_fields) {
                    mine.join(theirs)?;
                }
                Ok(())
            }
            (
                Shape::Set { members, elem },
                Shape::Set {
                    members: more,
                    elem: other_elem,
                },
            ) => {
                for member in more {
                    if member_index(members, &member)?.is_none() {
                        let at =
                            members.partition_point(|m| m.compare_to(&member).is_ok_and(|o| o < 0));
                        members.insert(at, member);
                    }
                }
                elem.join(*other_elem)
            }
            (a, b) => Err(conflict(&format!("the kind of a value: {a:?} vs {b:?}"))),
        }
    }

    pub(crate) fn into_type(self) -> Result<FiniteType, LayoutError> {
        match self {
            Shape::Empty => Ok(FiniteType::int(0, 0)),
            Shape::Scalar(scalars) => scalars.into_type(),
            Shape::Fcn { keys, range } => {
                let domain = match keys {
                    Keys::Interval { low, high } => Domain::Interval { low, high },
                    Keys::Listed(listed) => {
                        Domain::Keys(std::sync::Arc::new(Universe::new(listed)?))
                    }
                };
                FiniteType::fcn(domain, range.into_type()?)
            }
            Shape::Union(variants) => FiniteType::union(
                variants
                    .into_iter()
                    .map(Shape::into_type)
                    .collect::<Result<Vec<_>, _>>()?,
            ),
            Shape::Seq { elem, cap } => FiniteType::seq(elem.into_type()?, cap),
            Shape::Tuple(elems) => FiniteType::tuple(
                elems
                    .into_iter()
                    .map(Shape::into_type)
                    .collect::<Result<Vec<_>, _>>()?,
            ),
            Shape::Record { names, fields } => {
                let typed = names
                    .into_iter()
                    .zip(fields)
                    .map(|(name, shape)| {
                        Ok(Field {
                            name,
                            ty: shape.into_type()?,
                        })
                    })
                    .collect::<Result<Vec<_>, LayoutError>>()?;
                FiniteType::record(typed)
            }
            Shape::Set { members, elem } => {
                if members.len() > MAX_SUBSET_BITS {
                    return Err(unsupported(format!(
                        "the sampled sets use {} distinct members",
                        members.len()
                    )));
                }
                FiniteType::subset(elem.into_type()?, members)
            }
        }
    }
}

fn join_tuples(mine: &mut [Shape], theirs: Vec<Shape>) -> Result<(), LayoutError> {
    if mine.len() != theirs.len() {
        return Err(conflict("the length of a tuple"));
    }
    for (left, right) in mine.iter_mut().zip(theirs) {
        left.join(right)?;
    }
    Ok(())
}

fn joined(values: &[Value]) -> Result<Shape, LayoutError> {
    let mut shape = Shape::Empty;
    for value in values {
        shape.join(Shape::of(value)?)?;
    }
    Ok(shape)
}

impl Scalars {
    fn add(&mut self, value: &Value) {
        match value {
            Value::Bool(flag) => self.bools |= 1 << u8::from(*flag),
            Value::Int(number) => {
                self.range = Some(match self.range {
                    Some((low, high)) => (low.min(*number), high.max(*number)),
                    None => (*number, *number),
                });
                if self.ints.len() < MAX_SUBSET_BITS {
                    self.ints.insert(*number);
                } else if !self.ints.contains(number) {
                    self.overflow = true;
                }
            }
            other => {
                if let Some(key) = key_of(other) {
                    if self.seen.insert(key) {
                        self.atoms.push(other.clone());
                    }
                }
            }
        }
    }

    fn absorb(&mut self, other: Scalars) -> Result<(), LayoutError> {
        self.bools |= other.bools;
        self.overflow |= other.overflow;
        for number in other.ints {
            self.add(&Value::Int(number));
        }
        if let Some((low, high)) = other.range {
            self.add(&Value::Int(low));
            self.add(&Value::Int(high));
        }
        for atom in other.atoms {
            self.add(&atom);
        }
        Ok(())
    }

    fn into_type(self) -> Result<FiniteType, LayoutError> {
        let kinds = usize::from(self.bools != 0)
            + usize::from(self.range.is_some())
            + usize::from(!self.atoms.is_empty());
        match (kinds, self.range) {
            (1, _) if self.bools != 0 => Ok(FiniteType::bool()),
            (1, Some((low, high))) => Ok(FiniteType::int(low, high)),
            _ => {
                if self.overflow {
                    return Err(unsupported(
                        "a mixed universe with too many distinct integers",
                    ));
                }
                let mut members: Vec<Value> = Vec::new();
                for bit in 0..2u8 {
                    if self.bools >> bit & 1 == 1 {
                        members.push(Value::Bool(bit == 1));
                    }
                }
                members.extend(self.ints.into_iter().map(Value::Int));
                members.extend(self.atoms);
                Ok(FiniteType::enumeration(Universe::new(members)?))
            }
        }
    }
}

fn named(name: Tok, error: &LayoutError) -> LayoutError {
    let label = tla_intern::text_of(name)
        .map(|text| text.to_string())
        .unwrap_or_default();
    unsupported(format!("variable {label}: {}", error.detail()))
}

#[derive(Debug, Clone)]
pub struct StateShape {
    names: Vec<Tok>,
    shapes: Vec<Shape>,
}

impl StateShape {
    pub fn new(names: Vec<Tok>) -> StateShape {
        let shapes = names.iter().map(|_| Shape::Empty).collect();
        StateShape { names, shapes }
    }

    pub fn observe(&mut self, values: &[Value]) -> Result<(), LayoutError> {
        if values.len() != self.shapes.len() {
            return Err(unsupported("the state does not match the variables"));
        }
        for ((shape, value), name) in self.shapes.iter_mut().zip(values).zip(&self.names) {
            shape
                .join(Shape::of(value)?)
                .map_err(|error| named(*name, &error))?;
        }
        Ok(())
    }

    pub fn into_layout(self) -> Result<StateLayout, LayoutError> {
        let mut typed = Vec::with_capacity(self.names.len());
        for (name, shape) in self.names.into_iter().zip(self.shapes) {
            let ty = shape.into_type().map_err(|error| named(name, &error))?;
            typed.push((name, ty));
        }
        StateLayout::new(typed)
    }
}
