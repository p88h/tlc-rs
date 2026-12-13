use crate::error::VResult;
use crate::fp64::Fp64;
use crate::kind;
use crate::perm::MVPerm;
use crate::value::Value;

use super::{consecutive_mv_base, sort_slice_indices, IndexOrder};

pub fn fingerprint_under_perm(value: &Value, fp64: &Fp64, fp: u64, perm: &MVPerm) -> VResult<u64> {
    if crate::source::is_recording() {
        fingerprint_under_perm_inner::<true>(value, fp64, fp, perm)
    } else {
        fingerprint_under_perm_inner::<false>(value, fp64, fp, perm)
    }
}

pub fn fingerprint_slots_under_perm(
    slots: &[Option<Value>],
    fp64: &Fp64,
    perm: &MVPerm,
) -> VResult<u64> {
    let mut fp = fp64.new_fp();
    if crate::source::is_recording() {
        for slot in slots {
            fp = fingerprint_under_perm_inner::<true>(
                slot.as_ref().expect("verified slot"),
                fp64,
                fp,
                perm,
            )?;
        }
    } else {
        for slot in slots {
            fp = fingerprint_under_perm_inner::<false>(
                slot.as_ref().expect("verified slot"),
                fp64,
                fp,
                perm,
            )?;
        }
    }
    Ok(fp)
}

fn fingerprint_under_perm_inner<const RECORDING: bool>(
    value: &Value,
    fp64: &Fp64,
    fp: u64,
    perm: &MVPerm,
) -> VResult<u64> {
    match value {
        Value::Bool(b) => {
            Ok(fp64.extend_byte_byte(fp, kind::BOOLVALUE, if *b { b't' } else { b'f' }))
        }
        Value::Int(n) => Ok(fp64.extend_byte_int(fp, kind::INTVALUE, *n)),
        Value::Str(tok) => Ok(fp64.extend_str_tok(fp, *tok)),
        Value::Interval(interval) => {
            let mut fp = fp64.extend_byte_int(fp, kind::SETENUMVALUE, interval.size()?);
            for i in interval.low..=interval.high {
                fp = fp64.extend_byte_int(fp, kind::INTVALUE, i);
            }
            Ok(fp)
        }
        Value::Model(model) => {
            let mapped = perm.map_model(*model);
            Ok(fp64.extend_byte_int(fp, kind::MODELVALUE, mapped.val.get() as i32))
        }
        Value::Tuple(tuple) => {
            let mut fp = fp64.extend_byte_int(fp, kind::FCNRCDVALUE, tuple.elems.len() as i32);
            for (i, elem) in tuple.elems.iter().enumerate() {
                fp = fp64.extend_byte_int(fp, kind::INTVALUE, i as i32 + 1);
                fp = fingerprint_under_perm_inner::<RECORDING>(elem, fp64, fp, perm)?;
            }
            Ok(fp)
        }
        Value::Record(record) => {
            let (names, values) = record.normalized_parts()?;
            let mut fp = fp64.extend_byte_int(fp, kind::FCNRCDVALUE, names.len() as i32);
            for (&name, item) in names.iter().zip(values) {
                fp = fp64.extend_str_tok(fp, name);
                fp = fingerprint_under_perm_inner::<RECORDING>(item, fp64, fp, perm)?;
            }
            Ok(fp)
        }
        Value::Fcn(fcn) => {
            let (dom_opt, values) = fcn.normalized_parts()?;
            let Some(dom) = dom_opt else {
                value.deep_normalize()?;
                return value
                    .permute(perm)?
                    .fingerprint_inner::<RECORDING>(fp64, fp);
            };
            let len = values.len();
            if let Some(base) = consecutive_mv_base(dom) {
                if perm.fixes_range(base, len) {
                    let mut fp = fp64.extend_byte_int(fp, kind::FCNRCDVALUE, len as i32);
                    for (key, val) in dom.iter().zip(values) {
                        let Value::Model(mv) = key else {
                            unreachable!()
                        };
                        fp = fp64.extend_byte_int(fp, kind::MODELVALUE, mv.val.get() as i32);
                        fp = fingerprint_under_perm_inner::<RECORDING>(val, fp64, fp, perm)?;
                    }
                    return Ok(fp);
                }
                if perm.stabilizes_range(base, len) {
                    let mut fp = fp64.extend_byte_int(fp, kind::FCNRCDVALUE, len as i32);
                    for (i, key) in dom.iter().enumerate() {
                        let Value::Model(mv) = key else {
                            unreachable!()
                        };
                        let idx = perm.inv_index(base + i) - base;
                        fp = fp64.extend_byte_int(fp, kind::MODELVALUE, mv.val.get() as i32);
                        fp = fingerprint_under_perm_inner::<RECORDING>(
                            &values[idx],
                            fp64,
                            fp,
                            perm,
                        )?;
                    }
                    return Ok(fp);
                }
            }
            let ord = sort_slice_indices(dom, Some(perm))?;
            let mut fp = fp64.extend_byte_int(fp, kind::FCNRCDVALUE, len as i32);
            for i in 0..len {
                let idx = ord.at(i);
                fp = fingerprint_under_perm_inner::<RECORDING>(&dom[idx], fp64, fp, perm)?;
                fp = fingerprint_under_perm_inner::<RECORDING>(&values[idx], fp64, fp, perm)?;
            }
            Ok(fp)
        }
        Value::Set(set) => {
            let elems = set.normalized_elems()?;
            let ord = sort_slice_indices(elems, Some(perm))?;
            let mut fp = fp64.extend_byte_int(fp, kind::SETENUMVALUE, elems.len() as i32);
            if matches!(ord, IndexOrder::Identity) {
                for elem in elems {
                    fp = fingerprint_under_perm_inner::<RECORDING>(elem, fp64, fp, perm)?;
                }
            } else {
                for i in 0..elems.len() {
                    fp = fingerprint_under_perm_inner::<RECORDING>(
                        &elems[ord.at(i)],
                        fp64,
                        fp,
                        perm,
                    )?;
                }
            }
            Ok(fp)
        }
        _ => {
            value.deep_normalize()?;
            value
                .permute(perm)?
                .fingerprint_inner::<RECORDING>(fp64, fp)
        }
    }
}
