use std::sync::Arc;

use tla_intern::Tok;
use tla_value::fcn_rcd::FcnRcd;
use tla_value::set_enum::check_room;
use tla_value::Value;

use crate::tool::state_ir::{BoolIr, EvalEnv, ValIr};

#[derive(Debug, Clone)]
pub(super) enum CollIr {
    Domain(ValIr),
    Union(ValIr),
    Product(Box<[ValIr]>),
    Record(Box<[Tok]>, Box<[ValIr]>),
    FcnCons { reg: u8, dom: ValIr, body: ValIr },
    SetFilter { reg: u8, dom: ValIr, pred: BoolIr },
    SetMap { reg: u8, dom: ValIr, body: ValIr },
    Choose { reg: u8, dom: ValIr, pred: BoolIr },
}

fn for_each(
    dom: &Value,
    reg: usize,
    env: &mut EvalEnv<'_>,
    f: &mut dyn FnMut(&mut EvalEnv<'_>, &Value) -> Option<bool>,
) -> Option<()> {
    match dom {
        Value::Interval(intv) => {
            if intv.low > intv.high {
                return Some(());
            }
            let mut cur = intv.low;
            loop {
                let val = Value::Int(cur);
                env.regs[reg] = val.clone();
                if f(env, &val)? || cur == intv.high {
                    break;
                }
                cur = cur.checked_add(1)?;
            }
        }
        Value::Set(set) => {
            for elem in set.normalized_elems().ok()? {
                if matches!(elem, Value::Null) {
                    return None;
                }
                env.regs[reg] = elem.clone();
                if f(env, elem)? {
                    break;
                }
            }
        }
        _ => return None,
    }
    env.regs[reg] = Value::Null;
    Some(())
}

impl CollIr {
    pub(super) fn eval(&self, env: &mut EvalEnv<'_>) -> Option<Value> {
        match self {
            CollIr::Domain(arg) => {
                let val = arg.eval_ref(env)?;
                if !val.is_applicable() {
                    return None;
                }
                val.get_domain().ok()
            }
            CollIr::Union(arg) => Value::union_of(arg.eval_ref(env)?.into_owned()).ok(),
            CollIr::Product(items) => {
                let mut sets = Vec::with_capacity(items.len());
                for item in items.iter() {
                    sets.push(item.eval_ref(env)?.into_owned());
                }
                Some(Value::set_of_tuples(sets))
            }
            CollIr::Record(names, items) => {
                let mut vals = Vec::with_capacity(items.len());
                for item in items.iter() {
                    vals.push(item.eval_ref(env)?.into_owned());
                }
                Some(Value::record(names.to_vec(), vals, false))
            }
            CollIr::FcnCons { reg, dom, body } => {
                let dom_val = dom.eval_ref(env)?.into_owned();
                let mut vals = Vec::new();
                let mut elems = Vec::new();
                let keep = matches!(dom_val, Value::Set(_));
                for_each(&dom_val, *reg as usize, env, &mut |env, elem| {
                    if keep {
                        elems.push(elem.clone());
                    }
                    vals.push(body.eval_ref(env)?.into_owned());
                    Some(false)
                })?;
                match &dom_val {
                    Value::Interval(intv) if vals.is_empty() => {
                        let _ = intv;
                        Some(Value::fcn(Vec::new(), Vec::new(), true))
                    }
                    Value::Interval(intv) => {
                        Some(Value::Fcn(Arc::new(FcnRcd::with_shared_domain(
                            FcnRcd::interval_domain_list(intv.low, intv.high),
                            vals,
                            true,
                        ))))
                    }
                    _ => Some(Value::fcn(elems, vals, true)),
                }
            }
            CollIr::SetFilter { reg, dom, pred } => {
                let dom_val = dom.eval_ref(env)?.into_owned();
                let mut vals = Vec::new();
                for_each(&dom_val, *reg as usize, env, &mut |env, elem| {
                    if pred.eval(env)? {
                        check_room(vals.len()).ok()?;
                        vals.push(elem.clone());
                    }
                    Some(false)
                })?;
                Some(Value::set(vals, true))
            }
            CollIr::SetMap { reg, dom, body } => {
                let dom_val = dom.eval_ref(env)?.into_owned();
                let mut vals = Vec::new();
                for_each(&dom_val, *reg as usize, env, &mut |env, _| {
                    let val = body.eval_ref(env)?.into_owned();
                    check_room(vals.len()).ok()?;
                    vals.push(val);
                    Some(false)
                })?;
                Some(Value::set(vals, false))
            }
            CollIr::Choose { reg, dom, pred } => {
                let dom_val = dom.eval_ref(env)?.into_owned();
                let mut found = None;
                for_each(&dom_val, *reg as usize, env, &mut |env, elem| {
                    if pred.eval(env)? {
                        found = Some(elem.clone());
                        return Some(true);
                    }
                    Some(false)
                })?;
                found
            }
        }
    }
}
