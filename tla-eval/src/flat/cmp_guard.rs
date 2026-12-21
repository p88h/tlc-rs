use tla_layout::{enumerate, Domain, FiniteType, Kind};
use tla_value::Value;

use super::cmp_check::{
    fcn_normalized_kv, slice_samples, type_samples, types_comparable, values_comparable,
};
use super::convert::const_words;
use super::set_lit::is_set_value;
use super::value::Res;

pub(super) fn check_slice_self_comparable(items: &[Value]) -> Res<()> {
    let samples = slice_samples(items);
    for i in 0..samples.len() {
        for j in (i + 1)..samples.len() {
            values_comparable(&samples[i], &samples[j])?;
        }
    }
    Ok(())
}

fn domain_is_one_to_n(domain: &Domain, n: usize) -> bool {
    domain.len() == n
        && (0..n).all(|i| matches!(domain.key_at(i), Value::Int(v) if v == (i + 1) as i32))
}

fn variants_may_overlap(a: &FiniteType, b: &FiniteType) -> bool {
    match (a.kind(), b.kind()) {
        (Kind::Union(va), _) => va.iter().any(|v| variants_may_overlap(v, b)),
        (_, Kind::Union(vb)) => vb.iter().any(|v| variants_may_overlap(a, v)),
        (Kind::Subset { .. }, Kind::Subset { .. })
        | (Kind::Bool, Kind::Bool)
        | (Kind::Seq { .. }, Kind::Seq { .. }) => true,
        (Kind::Int { low: x, high: y }, Kind::Int { low: p, high: q }) => x <= q && p <= y,
        (Kind::Enum(x), Kind::Enum(y)) => x.elems().iter().any(|vx| {
            y.elems()
                .iter()
                .any(|vy| matches!(vx.equals(vy), Ok(true)) || matches!(vy.equals(vx), Ok(true)))
        }),
        (Kind::Enum(u), Kind::Int { low, high }) | (Kind::Int { low, high }, Kind::Enum(u)) => u
            .elems()
            .iter()
            .any(|v| matches!(v, Value::Int(n) if n >= low && n <= high)),
        (Kind::Enum(u), Kind::Bool) | (Kind::Bool, Kind::Enum(u)) => {
            u.elems().iter().any(|v| matches!(v, Value::Bool(_)))
        }
        (Kind::Enum(u), Kind::Tuple(_) | Kind::Seq { .. } | Kind::Fcn { .. })
        | (Kind::Tuple(_) | Kind::Seq { .. } | Kind::Fcn { .. }, Kind::Enum(u)) => {
            u.elems().iter().any(|e| {
                matches!(
                    e,
                    Value::Str(_) | Value::Tuple(_) | Value::Fcn(_) | Value::Record(_)
                )
            })
        }
        (Kind::Enum(u), Kind::Record(fields)) | (Kind::Record(fields), Kind::Enum(u)) => {
            u.elems().iter().any(|e| {
                matches!(e, Value::Record(_) | Value::Fcn(_))
                    || (fields.is_empty()
                        && (matches!(e, Value::Tuple(t) if t.elems.is_empty())
                            || matches!(e, Value::Str(s) if tla_intern::text_of(*s).as_deref() == Some(""))))
            })
        }
        (Kind::Enum(u), Kind::Subset { .. }) | (Kind::Subset { .. }, Kind::Enum(u)) => {
            u.elems().iter().any(is_set_value)
        }
        (Kind::Record(fa), Kind::Record(fb)) => {
            fa.len() == fb.len() && fa.iter().zip(fb).all(|(x, y)| x.name == y.name)
        }
        (Kind::Record(fields), Kind::Fcn { domain, .. })
        | (Kind::Fcn { domain, .. }, Kind::Record(fields)) => {
            domain.len() == fields.len()
                && fields
                    .iter()
                    .enumerate()
                    .all(|(i, f)| matches!(domain.key_at(i), Value::Str(t) if t == f.name))
        }
        (Kind::Record(fields), Kind::Tuple(tup)) | (Kind::Tuple(tup), Kind::Record(fields)) => {
            fields.is_empty() && tup.is_empty()
        }
        (Kind::Record(fields), Kind::Seq { .. }) | (Kind::Seq { .. }, Kind::Record(fields)) => {
            fields.is_empty()
        }
        (Kind::Tuple(ta), Kind::Tuple(tb)) => ta.len() == tb.len(),
        (Kind::Seq { cap, .. }, Kind::Tuple(tup)) | (Kind::Tuple(tup), Kind::Seq { cap, .. }) => {
            tup.len() <= *cap
        }
        (Kind::Fcn { domain: da, .. }, Kind::Fcn { domain: db, .. }) => {
            da.len() == db.len()
                && (0..da.len()).all(|i| matches!(da.key_at(i).equals(&db.key_at(i)), Ok(true)))
        }
        (Kind::Fcn { domain, .. }, Kind::Tuple(tup))
        | (Kind::Tuple(tup), Kind::Fcn { domain, .. }) => domain_is_one_to_n(domain, tup.len()),
        (Kind::Fcn { domain, .. }, Kind::Seq { cap, .. })
        | (Kind::Seq { cap, .. }, Kind::Fcn { domain, .. }) => {
            domain.len() <= *cap && domain_is_one_to_n(domain, domain.len())
        }
        _ => false,
    }
}

pub(super) fn check_nested_unions_comparable(ty: &FiniteType) -> Res<()> {
    match ty.kind() {
        Kind::Bool | Kind::Int { .. } | Kind::Enum(_) => Ok(()),
        Kind::Subset { elem, .. } => check_nested_unions_comparable(elem),
        Kind::Record(fields) => {
            for field in fields {
                check_nested_unions_comparable(&field.ty)?;
            }
            Ok(())
        }
        Kind::Tuple(elems) => {
            for elem in elems {
                check_nested_unions_comparable(elem)?;
            }
            Ok(())
        }
        Kind::Seq { elem, .. } => check_nested_unions_comparable(elem),
        Kind::Fcn { range, .. } => check_nested_unions_comparable(range),
        Kind::Union(variants) => {
            for variant in variants {
                check_nested_unions_comparable(variant)?;
            }
            for i in 0..variants.len() {
                for j in (i + 1)..variants.len() {
                    types_comparable(&variants[i], &variants[j])?;
                }
            }
            Ok(())
        }
    }
}

fn type_family(ty: &FiniteType) -> Option<u8> {
    match ty.kind() {
        Kind::Bool => Some(0),
        Kind::Int { .. } => Some(1),
        Kind::Subset { .. } => Some(2),
        Kind::Record(_) | Kind::Tuple(_) | Kind::Seq { .. } | Kind::Fcn { .. } => Some(3),
        Kind::Enum(u)
            if !u.elems().is_empty() && u.elems().iter().all(|v| matches!(v, Value::Str(_))) =>
        {
            Some(3)
        }
        _ => None,
    }
}

fn value_family(value: &Value) -> Option<u8> {
    match value {
        Value::Bool(_) => Some(0),
        Value::Int(_) => Some(1),
        v if is_set_value(v) => Some(2),
        Value::Record(_) | Value::Tuple(_) | Value::Fcn(_) | Value::Str(_) => Some(3),
        _ => None,
    }
}

pub(super) fn guaranteed_incomparable_const(ty: &FiniteType, value: &Value) -> bool {
    let (Some(fa), Some(fb)) = (type_family(ty), value_family(value)) else {
        return false;
    };
    if fa == fb {
        return false;
    }
    let Ok(samples) = type_samples(ty) else {
        return false;
    };
    !samples.is_empty()
        && samples
            .iter()
            .all(|va| va.equals(value).is_err() && value.equals(va).is_err())
}

pub(super) fn guaranteed_incomparable_types(a: &FiniteType, b: &FiniteType) -> bool {
    let (Some(fa), Some(fb)) = (type_family(a), type_family(b)) else {
        return false;
    };
    if fa == fb {
        return false;
    }
    let (Ok(sa), Ok(sb)) = (type_samples(a), type_samples(b)) else {
        return false;
    };
    !sa.is_empty()
        && !sb.is_empty()
        && sa.iter().all(|va| {
            sb.iter()
                .all(|vb| va.equals(vb).is_err() && vb.equals(va).is_err())
        })
}

pub(super) fn validate_type_self_comparable(ty: &FiniteType) -> Res<()> {
    match ty.kind() {
        Kind::Bool | Kind::Int { .. } => Ok(()),
        Kind::Enum(u) => check_slice_self_comparable(u.elems()),
        Kind::Subset { elem, members } => {
            validate_type_self_comparable(elem)?;
            check_slice_self_comparable(members)
        }
        Kind::Record(fields) => {
            for field in fields {
                validate_type_self_comparable(&field.ty)?;
            }
            Ok(())
        }
        Kind::Tuple(elems) => {
            for elem in elems {
                validate_type_self_comparable(elem)?;
            }
            Ok(())
        }
        Kind::Seq { elem, .. } => validate_type_self_comparable(elem),
        Kind::Fcn { domain, range } => {
            if let Domain::Keys(u) = domain {
                check_slice_self_comparable(u.elems())?;
            }
            validate_type_self_comparable(range)
        }
        Kind::Union(variants) => {
            for variant in variants {
                validate_type_self_comparable(variant)?;
            }
            for i in 0..variants.len() {
                for j in (i + 1)..variants.len() {
                    if variants_may_overlap(&variants[i], &variants[j]) {
                        return Err("union type has overlapping variants".to_string());
                    }
                }
            }
            Ok(())
        }
    }
}

pub(super) fn checked_from_values(values: &[Value]) -> Res<FiniteType> {
    let ty = FiniteType::from_values(values).map_err(|e| e.to_string())?;
    validate_type_self_comparable(&ty)?;
    Ok(ty)
}

pub(super) fn check_encoded_subsets_comparable(ty: &FiniteType, value: &Value) -> Res<()> {
    match ty.kind() {
        Kind::Bool | Kind::Int { .. } => Ok(()),
        Kind::Subset { members, .. } => {
            let _ = const_words(members, value)?;
            Ok(())
        }
        Kind::Enum(u) => {
            for sample in slice_samples(u.elems()) {
                values_comparable(&sample, value)?;
            }
            Ok(())
        }
        Kind::Record(fields) => {
            match value {
                Value::Record(rcd) => {
                    let (_, vals) = rcd.normalized_parts().map_err(|e| e.message.clone())?;
                    for (field, val) in fields.iter().zip(vals) {
                        check_encoded_subsets_comparable(&field.ty, val)?;
                    }
                }
                Value::Fcn(fcn) => {
                    let (_, vals) = fcn_normalized_kv(fcn)?;
                    for (field, val) in fields.iter().zip(&vals) {
                        check_encoded_subsets_comparable(&field.ty, val)?;
                    }
                }
                _ => {}
            }
            Ok(())
        }
        Kind::Tuple(elems) => {
            match value {
                Value::Tuple(tup) => {
                    for (elem_ty, ev) in elems.iter().zip(tup.elems.iter()) {
                        check_encoded_subsets_comparable(elem_ty, ev)?;
                    }
                }
                Value::Fcn(fcn) => {
                    let (_, vals) = fcn_normalized_kv(fcn)?;
                    for (elem_ty, ev) in elems.iter().zip(&vals) {
                        check_encoded_subsets_comparable(elem_ty, ev)?;
                    }
                }
                _ => {}
            }
            Ok(())
        }
        Kind::Seq { elem, .. } => {
            match value {
                Value::Tuple(tup) => {
                    for ev in tup.elems.iter() {
                        check_encoded_subsets_comparable(elem, ev)?;
                    }
                }
                Value::Fcn(fcn) => {
                    let (_, vals) = fcn_normalized_kv(fcn)?;
                    for ev in &vals {
                        check_encoded_subsets_comparable(elem, ev)?;
                    }
                }
                _ => {}
            }
            Ok(())
        }
        Kind::Fcn { domain, range } => {
            match value {
                Value::Fcn(fcn) => {
                    let (keys, vals) = fcn_normalized_kv(fcn)?;
                    for (i, key) in keys.iter().enumerate() {
                        if i < domain.len() {
                            values_comparable(key, &domain.key_at(i))?;
                        }
                    }
                    for val in &vals {
                        check_encoded_subsets_comparable(range, val)?;
                    }
                }
                Value::Tuple(tup) => {
                    for (i, ev) in tup.elems.iter().enumerate() {
                        if i < domain.len() {
                            values_comparable(&Value::Int((i + 1) as i32), &domain.key_at(i))?;
                        }
                        check_encoded_subsets_comparable(range, ev)?;
                    }
                }
                Value::Record(rcd) => {
                    let (names, vals) = rcd.normalized_parts().map_err(|e| e.message.clone())?;
                    for (i, (name, val)) in names.iter().zip(vals).enumerate() {
                        if i < domain.len() {
                            values_comparable(&Value::Str(*name), &domain.key_at(i))?;
                        }
                        check_encoded_subsets_comparable(range, val)?;
                    }
                }
                _ => {}
            }
            Ok(())
        }
        Kind::Union(variants) => {
            for variant in variants {
                let mut scratch = vec![0u64; variant.slots()];
                if variant.encode(value, &mut scratch).is_ok() {
                    check_encoded_subsets_comparable(variant, value)?;
                    break;
                }
            }
            Ok(())
        }
    }
}

fn check_set_elem_comparable(set: &Value, elem: &Value) -> Res<()> {
    match set {
        Value::Set(se) => {
            let elems = se.normalized_elems().map_err(|e| e.message.clone())?;
            for sample in slice_samples(elems) {
                values_comparable(&sample, elem)?;
            }
            Ok(())
        }
        Value::Interval(iv) => {
            if iv.low <= iv.high {
                values_comparable(&Value::Int(iv.low), elem)?;
            }
            Ok(())
        }
        Value::Cup(c) => {
            check_set_elem_comparable(&c.set1, elem)?;
            check_set_elem_comparable(&c.set2, elem)
        }
        Value::Cap(c) => {
            check_set_elem_comparable(&c.set1, elem)?;
            check_set_elem_comparable(&c.set2, elem)
        }
        Value::Diff(d) => {
            check_set_elem_comparable(&d.set1, elem)?;
            check_set_elem_comparable(&d.set2, elem)
        }
        Value::Subset(sub) => {
            if is_set_value(elem) {
                if let Ok(xs) = enumerate(elem) {
                    for sample in slice_samples(&xs) {
                        check_set_elem_comparable(&sub.set, &sample)?;
                    }
                    return Ok(());
                }
            }
            values_comparable(&Value::set(Vec::new(), true), elem)
        }
        Value::SetOfFcns(lazy) => {
            if let Some(Value::Fcn(fcn)) = elem.to_fcn_rcd().map_err(|e| e.message.clone())? {
                let (dom_vec, vals) = fcn_normalized_kv(&fcn)?;
                for key in &slice_samples(&dom_vec) {
                    check_set_elem_comparable(&lazy.domain, key)?;
                }
                let same_len = match enumerate(&lazy.domain) {
                    Ok(dom_elems) => dom_elems.len() == dom_vec.len(),
                    Err(_) => true,
                };
                if same_len {
                    for val in &slice_samples(&vals) {
                        check_set_elem_comparable(&lazy.range, val)?;
                    }
                }
            }
            Ok(())
        }
        Value::SetOfRcds(lazy) => {
            if let Some(Value::Record(rcd)) = elem.to_rcd().map_err(|e| e.message.clone())? {
                let (rcd_names, rcd_vals) =
                    rcd.normalized_parts().map_err(|e| e.message.clone())?;
                let mut pairs: Vec<_> = lazy
                    .names
                    .to_vec()
                    .into_iter()
                    .zip(lazy.values.iter())
                    .collect();
                pairs.sort_by_key(|(name, _)| name.get());
                if rcd_names.len() == pairs.len() {
                    for ((rcd_name, rcd_val), (lazy_name, lazy_set)) in
                        rcd_names.iter().zip(rcd_vals).zip(pairs)
                    {
                        if *rcd_name != lazy_name {
                            break;
                        }
                        check_set_elem_comparable(lazy_set, rcd_val)?;
                    }
                }
            }
            Ok(())
        }
        Value::SetOfTuples(lazy) => {
            if let Some(Value::Tuple(tup)) = elem.to_tuple().map_err(|e| e.message.clone())? {
                if tup.elems.len() == lazy.sets.len() {
                    for (set_item, ev) in lazy.sets.iter().zip(tup.elems.iter()) {
                        check_set_elem_comparable(set_item, ev)?;
                    }
                }
            }
            Ok(())
        }
        Value::Union(u) => {
            let outer = enumerate(&u.set).map_err(|e| e.to_string())?;
            for inner in &outer {
                check_set_elem_comparable(inner, elem)?;
            }
            Ok(())
        }
        _ => {
            let elems = enumerate(set).map_err(|e| e.to_string())?;
            for sample in slice_samples(&elems) {
                values_comparable(&sample, elem)?;
            }
            Ok(())
        }
    }
}

pub(super) fn checked_set_member(set: &Value, elem: &Value) -> Res<bool> {
    check_set_elem_comparable(set, elem)?;
    set.member(elem).map_err(|e| e.message.clone())
}
