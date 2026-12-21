use std::sync::Arc;

use tla_layout::{enumerate, Domain, FiniteType, Kind, LayoutError};
use tla_value::Value;

use super::value::Res;

pub(super) const ABSENT: u64 = 1 << 40;
pub(super) const MAX_FLAT_SUBSET_BITS: usize = 65536;
pub(super) const MAX_COMPREHENSION_BITS: usize = 4096;
const MAX_TABLE: i64 = 65536;

pub(super) enum Conv {
    Id,
    Table(Vec<u64>),
    Shifted(i64, Vec<u64>),
    Range(i32, i32),
}

pub(super) fn int_lookup(
    low: i32,
    high: i32,
    mut find: impl FnMut(i32) -> Option<u64>,
) -> Option<Conv> {
    if i64::from(high) - i64::from(low) >= MAX_TABLE {
        return None;
    }
    let words: Vec<u64> = (low..=high)
        .map(|number| find(number).unwrap_or(ABSENT))
        .collect();
    Some(Conv::Shifted(i64::from(low), words))
}

pub(super) fn total(conv: &Conv) -> bool {
    match conv {
        Conv::Shifted(_, words) => words.iter().all(|word| *word != ABSENT),
        _ => true,
    }
}

pub(super) fn members_equal(a: &[Value], b: &[Value]) -> Res<bool> {
    if a.len() != b.len() {
        return Ok(false);
    }
    for (x, y) in a.iter().zip(b) {
        super::cmp_check::values_comparable(x, y)?;
        if !x.equals(y).map_err(|e| e.message.clone())? {
            return Ok(false);
        }
    }
    Ok(true)
}

pub(super) fn plan(from: &FiniteType, to: &FiniteType) -> Option<Conv> {
    if from.same_as(to) {
        return Some(Conv::Id);
    }
    match (from.kind(), to.kind()) {
        (Kind::Enum(a), Kind::Enum(b)) => {
            let table: Option<Vec<u64>> = a
                .elems()
                .iter()
                .map(|value| b.index_of(value).map(|at| at as u64))
                .collect();
            let table = table?;
            if table.iter().enumerate().all(|(i, at)| *at == i as u64) {
                Some(Conv::Id)
            } else {
                Some(Conv::Table(table))
            }
        }
        (Kind::Int { low, high }, Kind::Enum(universe)) => {
            let conv = int_lookup(*low, *high, |number| {
                universe.index_of(&Value::Int(number)).map(|at| at as u64)
            })?;
            total(&conv).then_some(conv)
        }
        (Kind::Int { low: a, high: b }, Kind::Int { low: c, high: d }) => {
            if c <= a && b <= d {
                Some(Conv::Id)
            } else {
                Some(Conv::Range(*c, *d))
            }
        }
        (Kind::Subset { members: a, .. }, Kind::Subset { members: b, .. }) => {
            members_equal(a, b).ok().filter(|&eq| eq).map(|_| Conv::Id)
        }
        _ => None,
    }
}

pub(super) fn partial(from: &FiniteType, to: &FiniteType) -> Option<Conv> {
    let Kind::Enum(target) = to.kind() else {
        return None;
    };
    let find = |value: &Value| target.index_of(value).map_or(ABSENT, |at| at as u64);
    match from.kind() {
        Kind::Enum(source) => Some(Conv::Table(source.elems().iter().map(find).collect())),
        Kind::Int { low, high } => {
            int_lookup(*low, *high, |number| Some(find(&Value::Int(number))))
        }
        _ => None,
    }
}

pub(super) fn encode_one(ty: &FiniteType, value: &Value) -> Res<Option<u64>> {
    if ty.slots() != 1 {
        return Err(format!("a constant cannot fill {} slots here", ty.slots()));
    }
    let mut out = [0u64; 1];
    match ty.encode(value, &mut out) {
        Ok(()) => {
            super::cmp_guard::check_encoded_subsets_comparable(ty, value)?;
            Ok(Some(out[0]))
        }
        Err(LayoutError::Outside(_)) => Ok(None),
        Err(other) => Err(other.to_string()),
    }
}

pub(super) fn encode_opt(ty: &FiniteType, value: &Value) -> Res<Option<Vec<u64>>> {
    let mut out = vec![0u64; ty.slots()];
    match ty.encode(value, &mut out) {
        Ok(()) => {
            super::cmp_guard::check_encoded_subsets_comparable(ty, value)?;
            Ok(Some(out))
        }
        Err(LayoutError::Outside(_)) => Ok(None),
        Err(other) => Err(other.to_string()),
    }
}

pub(super) fn encode_all(ty: &FiniteType, value: &Value) -> Res<Vec<u64>> {
    let mut out = vec![0u64; ty.slots()];
    ty.encode(value, &mut out)
        .map_err(|error| error.to_string())?;
    super::cmp_guard::check_encoded_subsets_comparable(ty, value)?;
    Ok(out)
}

pub(super) fn subset_parts(ty: &FiniteType) -> Option<(&FiniteType, &Arc<Vec<Value>>)> {
    match ty.kind() {
        Kind::Subset { elem, members } if ty.slots() == 1 => Some((elem, members)),
        _ => None,
    }
}

pub(super) fn subset_parts_any(ty: &FiniteType) -> Option<(&FiniteType, &Arc<Vec<Value>>)> {
    match ty.kind() {
        Kind::Subset { elem, members }
            if ty.slots() >= 1 && members.len() <= MAX_FLAT_SUBSET_BITS =>
        {
            Some((elem, members))
        }
        _ => None,
    }
}

pub(super) fn const_words(members: &[Value], value: &Value) -> Res<(Vec<u64>, bool)> {
    let elems = enumerate(value).map_err(|error| error.to_string())?;
    let mut words = vec![0u64; members.len().div_ceil(64)];
    let mut hits = 0usize;
    for (bit, member) in members.iter().enumerate() {
        let mut present = false;
        for elem in &elems {
            super::cmp_check::values_comparable(elem, member)?;
            if elem.equals(member).map_err(|e| e.message.clone())? {
                present = true;
                break;
            }
        }
        if present {
            words[bit / 64] |= 1u64 << (bit % 64);
            hits += 1;
        }
    }
    Ok((words, hits == elems.len()))
}

pub(super) fn const_mask(members: &[Value], value: &Value) -> Res<(u64, bool)> {
    let elems = enumerate(value).map_err(|error| error.to_string())?;
    let mut mask = 0u64;
    let mut hits = 0usize;
    for (bit, member) in members.iter().enumerate() {
        let mut present = false;
        for elem in &elems {
            super::cmp_check::values_comparable(elem, member)?;
            if elem.equals(member).map_err(|e| e.message.clone())? {
                present = true;
                break;
            }
        }
        if present {
            mask |= 1u64 << bit;
            hits += 1;
        }
    }
    Ok((mask, hits == elems.len()))
}

pub(super) fn bit_to_elem(elem: &FiniteType, members: &[Value]) -> Option<Conv> {
    match elem.kind() {
        Kind::Enum(universe) => {
            let table: Option<Vec<u64>> = members
                .iter()
                .map(|value| universe.index_of(value).map(|at| at as u64))
                .collect();
            let table = table?;
            if table.iter().enumerate().all(|(i, at)| *at == i as u64) {
                Some(Conv::Id)
            } else {
                Some(Conv::Table(table))
            }
        }
        Kind::Int { .. } => {
            let table: Option<Vec<u64>> = members
                .iter()
                .map(|value| match value {
                    Value::Int(number) => Some(i64::from(*number) as u64),
                    _ => None,
                })
                .collect();
            Some(Conv::Table(table?))
        }
        _ => None,
    }
}

pub(super) fn domain_position(domain: &Domain, value: &Value) -> Option<usize> {
    match domain {
        Domain::Keys(universe) => universe.index_of(value),
        Domain::Interval { low, high } => match value {
            Value::Int(number) if number >= low && number <= high => {
                Some((i64::from(*number) - i64::from(*low)) as usize)
            }
            _ => None,
        },
    }
}

pub(super) fn domain_matches(domain: &Domain, set: &Value) -> bool {
    let Ok(elems) = enumerate(set) else {
        return false;
    };
    elems.len() == domain.len()
        && elems
            .iter()
            .enumerate()
            .all(|(at, value)| domain_position(domain, value) == Some(at))
}

pub(super) fn canonical_words(ty: &FiniteType) -> Vec<u64> {
    let out = match ty.kind() {
        Kind::Bool | Kind::Enum(_) => vec![0u64],
        Kind::Int { low, .. } => vec![i64::from(*low) as u64],
        Kind::Subset { .. } | Kind::Seq { .. } => vec![0u64; ty.slots()],
        Kind::Record(fields) => {
            let mut words = Vec::with_capacity(ty.slots());
            for field in fields {
                words.extend(canonical_words(&field.ty));
            }
            words
        }
        Kind::Tuple(elems) => {
            let mut words = Vec::with_capacity(ty.slots());
            for elem in elems {
                words.extend(canonical_words(elem));
            }
            words
        }
        Kind::Fcn { domain, range } => {
            let elem = canonical_words(range);
            let mut words = Vec::with_capacity(ty.slots());
            for _ in 0..domain.len() {
                words.extend_from_slice(&elem);
            }
            words
        }
        Kind::Union(variants) => {
            let mut words = vec![0u64; ty.slots()];
            if let Some(first) = variants.first() {
                let inner = canonical_words(first);
                words[1..1 + inner.len()].copy_from_slice(&inner);
            }
            words
        }
    };
    debug_assert_eq!(out.len(), ty.slots());
    out
}

pub(super) fn canonical_scalar(ty: &FiniteType) -> i64 {
    canonical_words(ty).first().copied().unwrap_or(0) as i64
}
