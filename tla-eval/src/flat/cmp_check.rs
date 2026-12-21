use tla_layout::{enumerate, Domain, FiniteType, Kind};
use tla_value::Value;

use super::convert::const_words;
use super::set_lit::is_set_value;
use super::value::{Place, Res, Sv};

pub(super) fn contains_subset(ty: &FiniteType) -> bool {
    match ty.kind() {
        Kind::Subset { .. } => true,
        Kind::Record(fields) => fields.iter().any(|field| contains_subset(&field.ty)),
        Kind::Tuple(elems) => elems.iter().any(contains_subset),
        Kind::Fcn { range, .. } => contains_subset(range),
        Kind::Seq { elem, .. } => contains_subset(elem),
        Kind::Union(variants) => variants.iter().any(contains_subset),
        Kind::Bool | Kind::Int { .. } | Kind::Enum(_) => false,
    }
}

fn value_kind_tag(value: &Value) -> u8 {
    match value {
        Value::Bool(_) => 0,
        Value::Int(_) => 1,
        Value::Str(_) => 2,
        Value::Model(m) if m.ty == 0 => 3,
        Value::Model(_) => 4,
        Value::Record(_) => 5,
        Value::Tuple(_) => 6,
        Value::Fcn(_) => 7,
        _ => 8,
    }
}

pub(super) fn slice_samples(items: &[Value]) -> Vec<Value> {
    let mut seen = [false; 9];
    let mut seen_str_len = std::collections::HashSet::new();
    let mut out = Vec::new();
    for elem in items {
        if let Value::Str(tok) = elem {
            let keep = tla_intern::text_of(*tok)
                .map(|s| s.encode_utf16().count())
                .is_none_or(|n| seen_str_len.insert(n));
            if keep {
                out.push(elem.clone());
            }
            continue;
        }
        let tag = value_kind_tag(elem) as usize;
        if matches!(elem, Value::Model(m) if m.ty != 0)
            || matches!(elem, Value::Record(_) | Value::Tuple(_) | Value::Fcn(_))
            || tag == 8
        {
            out.push(elem.clone());
        } else if !seen[tag] {
            seen[tag] = true;
            out.push(elem.clone());
        }
    }
    out
}

fn first_sample(ty: &FiniteType) -> Res<Value> {
    let samples = type_samples(ty)?;
    samples
        .into_iter()
        .next()
        .ok_or_else(|| "cannot sample empty type".to_string())
}

pub(super) fn type_samples(ty: &FiniteType) -> Res<Vec<Value>> {
    match ty.kind() {
        Kind::Bool => Ok(vec![Value::Bool(false)]),
        Kind::Int { low, .. } => Ok(vec![Value::Int(*low)]),
        Kind::Enum(u) => {
            let out = slice_samples(u.elems());
            if out.is_empty() {
                Err("empty enumeration type".to_string())
            } else {
                Ok(out)
            }
        }
        Kind::Subset { members, .. } => {
            if members.is_empty() {
                Ok(vec![Value::set(Vec::new(), true)])
            } else {
                Ok(vec![Value::set(vec![members[0].clone()], true)])
            }
        }
        Kind::Seq { elem, cap } => {
            if *cap == 0 {
                Ok(vec![Value::tuple(Vec::new())])
            } else {
                Ok(vec![Value::tuple(vec![first_sample(elem)?])])
            }
        }
        Kind::Record(fields) => {
            let mut names = Vec::with_capacity(fields.len());
            let mut values = Vec::with_capacity(fields.len());
            for field in fields {
                names.push(field.name);
                values.push(first_sample(&field.ty)?);
            }
            Ok(vec![Value::record(names, values, true)])
        }
        Kind::Tuple(elems) => {
            let mut values = Vec::with_capacity(elems.len());
            for elem in elems {
                values.push(first_sample(elem)?);
            }
            Ok(vec![Value::tuple(values)])
        }
        Kind::Fcn { domain, range } => {
            let val = first_sample(range)?;
            let values = vec![val; domain.len()];
            let fcn = match domain {
                Domain::Keys(u) => {
                    tla_value::fcn_rcd::FcnRcd::from_domain(u.elems().to_vec(), values, true)
                }
                Domain::Interval { low, high } if low <= high => {
                    tla_value::fcn_rcd::FcnRcd::with_shared_domain(
                        tla_value::fcn_rcd::FcnRcd::interval_domain_list(*low, *high),
                        values,
                        true,
                    )
                }
                Domain::Interval { .. } => {
                    tla_value::fcn_rcd::FcnRcd::from_domain(Vec::new(), Vec::new(), true)
                }
            };
            Ok(vec![Value::Fcn(std::sync::Arc::new(fcn))])
        }
        Kind::Union(variants) => {
            let mut out = Vec::new();
            for variant in variants {
                out.extend(type_samples(variant)?);
            }
            Ok(out)
        }
    }
}

pub(super) fn domain_key_samples(domain: &Domain) -> Vec<Value> {
    match domain {
        Domain::Keys(u) => slice_samples(u.elems()),
        Domain::Interval { low, high } if low <= high => vec![Value::Int(*low)],
        Domain::Interval { .. } => Vec::new(),
    }
}

fn domain_key_at(domain: &Domain, idx: usize) -> Value {
    match domain {
        Domain::Keys(u) => u.elems()[idx].clone(),
        Domain::Interval { low, .. } => Value::Int(low + idx as i32),
    }
}

pub(super) fn fcn_normalized_kv(fcn: &tla_value::fcn_rcd::FcnRcd) -> Res<(Vec<Value>, Vec<Value>)> {
    let (dom, vals) = fcn.normalized_parts().map_err(|e| e.message.clone())?;
    let keys = match dom {
        Some(slice) => slice.to_vec(),
        None => match fcn.intv {
            Some(iv) => (iv.low..=iv.high).map(Value::Int).collect(),
            None => Vec::new(),
        },
    };
    Ok((keys, vals.to_vec()))
}

pub(super) fn values_comparable(a: &Value, b: &Value) -> Res<()> {
    match (a, b) {
        (Value::Tuple(ta), Value::Tuple(tb)) => {
            if ta.elems.len() == tb.elems.len() {
                for (ea, eb) in ta.elems.iter().zip(tb.elems.iter()) {
                    values_comparable(ea, eb)?;
                }
            }
            Ok(())
        }
        (Value::Record(ra), Value::Record(rb)) => {
            let (na, va) = ra.normalized_parts().map_err(|e| e.message.clone())?;
            let (nb, vb) = rb.normalized_parts().map_err(|e| e.message.clone())?;
            if na.len() == nb.len() {
                for ((ka, kb), (ea, eb)) in na.iter().zip(nb.iter()).zip(va.iter().zip(vb.iter())) {
                    if ka != kb {
                        break;
                    }
                    values_comparable(ea, eb)?;
                }
            }
            Ok(())
        }
        (Value::Fcn(fa), Value::Fcn(fb)) => {
            let (da, va) = fcn_normalized_kv(fa)?;
            let (db, vb) = fcn_normalized_kv(fb)?;
            for ka in &slice_samples(&da) {
                for kb in &slice_samples(&db) {
                    values_comparable(ka, kb)?;
                }
            }
            if da.len() == db.len() {
                for ((ka, kb), (ea, eb)) in da.iter().zip(db.iter()).zip(va.iter().zip(vb.iter())) {
                    values_comparable(ka, kb)?;
                    if !ka.equals(kb).map_err(|e| e.message.clone())? {
                        break;
                    }
                    values_comparable(ea, eb)?;
                }
            }
            Ok(())
        }
        (x, y) if is_set_value(x) && is_set_value(y) => {
            let xa = enumerate(x).map_err(|e| e.to_string())?;
            let yb = enumerate(y).map_err(|e| e.to_string())?;
            for ea in &slice_samples(&xa) {
                for eb in &slice_samples(&yb) {
                    values_comparable(ea, eb)?;
                }
            }
            Ok(())
        }
        _ => {
            let _ = a.equals(b).map_err(|e| e.message.clone())?;
            let _ = b.equals(a).map_err(|e| e.message.clone())?;
            let _ = a.compare_to(b).map_err(|e| e.message.clone())?;
            let _ = b.compare_to(a).map_err(|e| e.message.clone())?;
            Ok(())
        }
    }
}

pub(super) fn const_comparable(ty: &FiniteType, value: &Value) -> Res<()> {
    if matches!(value, Value::Model(m) if m.ty == 0) {
        return Ok(());
    }
    match ty.kind() {
        Kind::Subset { members, .. } => {
            let _ = const_words(members, value)?;
            let elems = enumerate(value).map_err(|e| e.to_string())?;
            for ms in &slice_samples(members) {
                for ev in &slice_samples(&elems) {
                    values_comparable(ms, ev)?;
                }
            }
            Ok(())
        }
        Kind::Bool | Kind::Int { .. } | Kind::Enum(_) => {
            for sample in type_samples(ty)? {
                values_comparable(&sample, value)?;
            }
            Ok(())
        }
        Kind::Record(fields) => match value {
            Value::Record(rcd) => {
                let (names, vals) = rcd.normalized_parts().map_err(|e| e.message.clone())?;
                if names.len() != fields.len() {
                    return Ok(());
                }
                for ((field, name), val) in fields.iter().zip(names).zip(vals) {
                    if field.name != *name {
                        break;
                    }
                    const_comparable(&field.ty, val)?;
                }
                Ok(())
            }
            _ => Err("incomparable or cross-form record constant".to_string()),
        },
        Kind::Tuple(elems) => match value {
            Value::Tuple(tup) => {
                if tup.elems.len() != elems.len() {
                    return Ok(());
                }
                for (elem_ty, elem_val) in elems.iter().zip(tup.elems.iter()) {
                    const_comparable(elem_ty, elem_val)?;
                }
                Ok(())
            }
            _ => Err("incomparable or cross-form tuple constant".to_string()),
        },
        Kind::Fcn { domain, range } => match value {
            Value::Fcn(fcn) => {
                let (dom_vec, vals) = fcn_normalized_kv(fcn)?;
                for sample_key in domain_key_samples(domain) {
                    for key in &slice_samples(&dom_vec) {
                        values_comparable(&sample_key, key)?;
                    }
                }
                if dom_vec.len() == domain.len() {
                    for i in 0..domain.len() {
                        let key = domain_key_at(domain, i);
                        values_comparable(&key, &dom_vec[i])?;
                        if !key.equals(&dom_vec[i]).map_err(|e| e.message.clone())? {
                            break;
                        }
                        const_comparable(range, &vals[i])?;
                    }
                }
                Ok(())
            }
            _ => Err("incomparable or cross-form function constant".to_string()),
        },
        Kind::Seq { elem, .. } => match value {
            Value::Tuple(tup) => {
                for ev in tup.elems.iter() {
                    const_comparable(elem, ev)?;
                }
                Ok(())
            }
            _ => Err("incomparable or cross-form sequence constant".to_string()),
        },
        Kind::Union(variants) => {
            for variant in variants {
                const_comparable(variant, value)?;
            }
            Ok(())
        }
    }
}

pub(super) fn types_comparable(a: &FiniteType, b: &FiniteType) -> Res<()> {
    if let Kind::Union(variants) = a.kind() {
        for variant in variants {
            types_comparable(variant, b)?;
        }
        return Ok(());
    }
    if let Kind::Union(variants) = b.kind() {
        for variant in variants {
            types_comparable(a, variant)?;
        }
        return Ok(());
    }
    match (a.kind(), b.kind()) {
        (Kind::Bool, Kind::Bool) | (Kind::Int { .. }, Kind::Int { .. }) => Ok(()),
        (Kind::Subset { members: ma, .. }, Kind::Subset { members: mb, .. }) => {
            for va in &slice_samples(ma) {
                for vb in &slice_samples(mb) {
                    values_comparable(va, vb)?;
                }
            }
            Ok(())
        }
        (Kind::Seq { elem: ea, .. }, Kind::Seq { elem: eb, .. }) => types_comparable(ea, eb),
        (Kind::Tuple(ea), Kind::Tuple(eb)) => {
            if ea.len() == eb.len() {
                for (xa, xb) in ea.iter().zip(eb.iter()) {
                    types_comparable(xa, xb)?;
                }
            }
            Ok(())
        }
        (Kind::Seq { elem, .. }, Kind::Tuple(tup)) | (Kind::Tuple(tup), Kind::Seq { elem, .. }) => {
            for item in tup {
                types_comparable(elem, item)?;
            }
            Ok(())
        }
        (Kind::Record(fa), Kind::Record(fb)) => {
            if fa.len() == fb.len() {
                for (x, y) in fa.iter().zip(fb.iter()) {
                    if x.name != y.name {
                        break;
                    }
                    types_comparable(&x.ty, &y.ty)?;
                }
            }
            Ok(())
        }
        (
            Kind::Fcn {
                domain: da,
                range: ra,
            },
            Kind::Fcn {
                domain: db,
                range: rb,
            },
        ) => {
            for ka in domain_key_samples(da) {
                for kb in domain_key_samples(db) {
                    values_comparable(&ka, &kb)?;
                }
            }
            if da.len() == db.len() {
                for i in 0..da.len() {
                    let ka = domain_key_at(da, i);
                    let kb = domain_key_at(db, i);
                    values_comparable(&ka, &kb)?;
                    if !ka.equals(&kb).map_err(|e| e.message.clone())? {
                        break;
                    }
                    types_comparable(ra, rb)?;
                }
            }
            Ok(())
        }
        (Kind::Enum(u), _) => {
            for sample in slice_samples(u.elems()) {
                const_comparable(b, &sample)?;
            }
            Ok(())
        }
        (_, Kind::Enum(u)) => {
            for sample in slice_samples(u.elems()) {
                const_comparable(a, &sample)?;
            }
            Ok(())
        }
        _ => {
            for va in type_samples(a)? {
                const_comparable(b, &va)?;
            }
            for vb in type_samples(b)? {
                const_comparable(a, &vb)?;
            }
            Ok(())
        }
    }
}

pub(super) fn sv_comparable(a: &Sv, b: &Sv) -> Res<()> {
    match (a, b) {
        (Sv::Const(va), Sv::Const(vb)) => values_comparable(va, vb),
        (Sv::Const(v), Sv::Reg(_, ty))
        | (Sv::Const(v), Sv::Place(Place { ty, .. }))
        | (Sv::Reg(_, ty), Sv::Const(v))
        | (Sv::Place(Place { ty, .. }), Sv::Const(v)) => const_comparable(ty, v),
        (Sv::Reg(_, ta), Sv::Reg(_, tb))
        | (Sv::Reg(_, ta), Sv::Place(Place { ty: tb, .. }))
        | (Sv::Place(Place { ty: ta, .. }), Sv::Reg(_, tb))
        | (Sv::Place(Place { ty: ta, .. }), Sv::Place(Place { ty: tb, .. })) => {
            types_comparable(ta, tb)
        }
    }
}

pub(super) fn check_elems_comparable(elems: &[Sv]) -> Res<()> {
    for i in 0..elems.len() {
        for j in (i + 1)..elems.len() {
            sv_comparable(&elems[i], &elems[j])?;
        }
    }
    Ok(())
}
