use tla_value::{Value, ValueExcept};

use crate::tool::eval_except::{fcn_copy_with, fcn_find_index, rcd_copy_with};
use crate::tool::state_ir::{EvalEnv, RefOrOwned, ValIr};
use crate::tool::state_ir_coll::CollIr;

#[derive(Debug, Clone)]
pub(super) enum ExtIr {
    Except {
        base: ValIr,
        keys: Box<[ValIr]>,
        at: Option<u8>,
        rhs: ValIr,
    },
    SetDiff(ValIr, ValIr),
    SetDiffSingleton(ValIr, ValIr),
    SetCup(ValIr, ValIr),
    SetCupSingleton(ValIr, ValIr),
    SetCap(ValIr, ValIr),
    SetEnum(Box<[ValIr]>),
    Tuple(Box<[ValIr]>),
    Coll(CollIr),
}

impl ExtIr {
    pub(super) fn eval(&self, env: &mut EvalEnv<'_>) -> Option<Value> {
        match self {
            ExtIr::Except {
                base,
                keys,
                at,
                rhs,
            } => eval_except(base, keys, *at, rhs, env),
            ExtIr::SetDiff(a, b) => {
                let va = a.eval_ref(env)?;
                let vb = b.eval_ref(env)?;
                if va.is_reducible() {
                    va.reducible_diff(&vb).ok()
                } else {
                    Some(Value::diff(va.into_owned(), vb.into_owned()))
                }
            }
            ExtIr::SetDiffSingleton(a, e) => {
                let va = a.eval_ref(env)?;
                let ve = e.eval_ref(env)?;
                if va.is_reducible() {
                    va.reducible_diff_singleton(&ve).ok()
                } else {
                    Some(Value::diff(
                        va.into_owned(),
                        Value::set(vec![ve.into_owned()], false),
                    ))
                }
            }
            ExtIr::SetCup(a, b) => {
                let va = a.eval_ref(env)?;
                let vb = b.eval_ref(env)?;
                if va.is_reducible() {
                    va.reducible_cup(&vb).ok()
                } else if vb.is_reducible() {
                    vb.reducible_cup(&va).ok()
                } else {
                    Some(Value::cup(va.into_owned(), vb.into_owned()))
                }
            }
            ExtIr::SetCupSingleton(a, e) => {
                let va = a.eval_ref(env)?;
                let ve = e.eval_ref(env)?;
                if va.is_reducible() {
                    va.reducible_cup_singleton(&ve).ok()
                } else {
                    let single = Value::set(vec![ve.into_owned()], false);
                    Some(Value::cup(va.into_owned(), single))
                }
            }
            ExtIr::SetCap(a, b) => {
                let va = a.eval_ref(env)?;
                let vb = b.eval_ref(env)?;
                if va.is_reducible() {
                    va.reducible_cap(&vb).ok()
                } else if vb.is_reducible() {
                    vb.reducible_cap(&va).ok()
                } else {
                    Some(Value::cap(va.into_owned(), vb.into_owned()))
                }
            }
            ExtIr::SetEnum(items) => {
                let mut vals = Vec::with_capacity(items.len());
                for item in items.iter() {
                    vals.push(item.eval_ref(env)?.into_owned());
                }
                Some(Value::set(vals, false))
            }
            ExtIr::Tuple(items) => {
                let mut vals = Vec::with_capacity(items.len());
                for item in items.iter() {
                    vals.push(item.eval_ref(env)?.into_owned());
                }
                Some(Value::tuple(vals))
            }
            ExtIr::Coll(coll) => coll.eval(env),
        }
    }
}

fn eval_except(
    base: &ValIr,
    keys: &[ValIr],
    at: Option<u8>,
    rhs: &ValIr,
    env: &mut EvalEnv<'_>,
) -> Option<Value> {
    let base_val = base.eval_ref(env)?;
    if keys.len() == 1 {
        let key = keys[0].eval_ref(env)?;
        match &*base_val {
            Value::Fcn(fcn) if fcn.intv.is_none() || matches!(&*key, Value::Int(_)) => {
                let i = fcn_find_index(fcn, &key).ok()??;
                if fcn.with_value(i, |v| Ok(matches!(v, Value::Null))).ok()? {
                    return None;
                }
                let at_val = at.map(|_| fcn.value_at(i));
                let new_val = eval_rhs(rhs, at, at_val, env)?;
                return Some(fcn_copy_with(fcn, i, new_val));
            }
            Value::Record(rcd) => {
                let Value::Str(tok) = &*key else {
                    return None;
                };
                let i = rcd.find_field_index(*tok)?;
                if rcd.with_value(i, |v| Ok(matches!(v, Value::Null))).ok()? {
                    return None;
                }
                let at_val = at.map(|_| rcd.value_at(i));
                let new_val = eval_rhs(rhs, at, at_val, env)?;
                return Some(rcd_copy_with(rcd, i, new_val));
            }
            _ => {}
        }
    }
    let mut path = Vec::with_capacity(keys.len());
    for key in keys {
        path.push(key.eval_ref(env)?.into_owned());
    }
    let owned_base = base_val.into_owned();
    let at_val = owned_base.select(&path).ok()??;
    let new_val = eval_rhs(rhs, at, Some(at_val), env)?;
    let vex = ValueExcept::new(path, new_val);
    owned_base.take_except(&vex).ok()
}

fn eval_rhs(
    rhs: &ValIr,
    at: Option<u8>,
    at_val: Option<Value>,
    env: &mut EvalEnv<'_>,
) -> Option<Value> {
    match at {
        Some(reg) => {
            env.regs[reg as usize] = at_val?;
            let res = rhs.eval_ref(env).map(RefOrOwned::into_owned);
            env.regs[reg as usize] = Value::Null;
            res
        }
        None => rhs.eval_ref(env).map(RefOrOwned::into_owned),
    }
}
