use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use tla_sema::graph::Nid;
use tla_value::error::VResult;
use tla_value::set_enum::SetEnum;
use tla_value::{Elements, Value};

use crate::context::Context;
use crate::obj::Obj;
use crate::state::State;

use super::quant_cache::{
    eval_one_int_range, eval_one_slice, eval_three_int_range, eval_three_lazy, eval_three_set,
    eval_two_int_range, eval_two_lazy, eval_two_set, is_pure_lazy_set, next_at, LazyCacheVec,
};
use super::ToolInner;

pub(super) enum VarDomain {
    IntRange(i32, i32),
    Set(Arc<SetEnum>),
    CachedLazy(Rc<RefCell<LazyCacheVec>>),
    Lazy {
        first: Option<Value>,
        iter: Elements,
    },
}

pub(super) struct BoundSlot {
    pub(super) symbol: Nid,
    pub(super) domain: VarDomain,
}

pub(super) enum RangePlan {
    Empty,
    OneInt(Nid, i32, i32),
    OneSet(Nid, Arc<SetEnum>),
    OneLazy(Nid, Elements),
    TwoInt(Nid, Nid, i32, i32),
    TwoSet(Nid, Nid, Arc<SetEnum>),
    TwoLazy(Nid, Nid, Value),
    ThreeInt(Nid, Nid, Nid, i32, i32),
    ThreeSet(Nid, Nid, Nid, Arc<SetEnum>),
    ThreeLazy(Nid, Nid, Nid, Value),
    Multi(Vec<BoundSlot>),
}

impl RangePlan {
    pub(super) fn for_each(
        self,
        c: &Context,
        mut visit: impl FnMut(&Context) -> VResult<bool>,
    ) -> VResult<bool> {
        match self {
            RangePlan::Empty => Ok(false),
            RangePlan::OneInt(sym, lo, hi) => eval_one_int_range(sym, lo, hi, c, &mut visit),
            RangePlan::OneSet(sym, set) => {
                let elems = set.normalized_elems()?;
                eval_one_slice(sym, elems, c, &mut visit)
            }
            RangePlan::OneLazy(sym, mut elems) => {
                let mut c1 = Context::empty();
                while let Some(elem) = elems.next_element()? {
                    c1.rebind_top(sym, Obj::Value(elem), c);
                    if visit(&c1)? {
                        return Ok(true);
                    }
                }
                Ok(false)
            }
            RangePlan::TwoInt(v0, v1, lo, hi) => eval_two_int_range(v0, v1, lo, hi, c, &mut visit),
            RangePlan::TwoSet(v0, v1, set) => eval_two_set(v0, v1, &set, c, &mut visit),
            RangePlan::TwoLazy(v0, v1, val) => eval_two_lazy(v0, v1, val, c, &mut visit),
            RangePlan::ThreeInt(v0, v1, v2, lo, hi) => {
                eval_three_int_range(v0, v1, v2, lo, hi, c, &mut visit)
            }
            RangePlan::ThreeSet(v0, v1, v2, set) => eval_three_set(v0, v1, v2, &set, c, &mut visit),
            RangePlan::ThreeLazy(v0, v1, v2, val) => {
                eval_three_lazy(v0, v1, v2, val, c, &mut visit)
            }
            RangePlan::Multi(mut slots) => {
                let depth = slots.len();
                let mut ctxs = vec![Context::empty(); depth];
                step_multi_quant(&mut slots, &mut ctxs, depth - 1, c, &mut visit)
            }
        }
    }
}

impl ToolInner {
    fn non_enumerable_bound<T>(&self, bound_set: &Value, domain: Nid) -> VResult<T> {
        tla_value::error::fail(format!(
            "TLC encountered a non-enumerable quantifier bound\n{}.\n{}",
            bound_set.ppr()?,
            self.node_text(domain)
        ))
    }

    fn single_bound_multi_plan(
        &self,
        vars: &[Nid],
        domain_nid: Nid,
        bound_set: Value,
    ) -> VResult<RangePlan> {
        if !bound_set.is_enumerable() {
            return self.non_enumerable_bound(&bound_set, domain_nid);
        }
        let mut slots = Vec::with_capacity(vars.len());
        for &sym in vars {
            let iter = bound_set.elements()?.expect("enumerável");
            slots.push(BoundSlot {
                symbol: sym,
                domain: VarDomain::Lazy { first: None, iter },
            });
        }
        for slot in &mut slots {
            if let VarDomain::Lazy { first, iter } = &mut slot.domain {
                let next = iter.next_element()?;
                if next.is_none() {
                    return Ok(RangePlan::Empty);
                }
                *first = next;
            }
        }
        Ok(RangePlan::Multi(slots))
    }

    pub(super) fn prepare_range_plan(
        &self,
        expr: Nid,
        c: &Context,
        s0: &State,
        s1: Option<&State>,
        control: i32,
    ) -> VResult<Option<RangePlan>> {
        let quantifier = self.sema.op_appl(expr);
        if quantifier.ranges.is_empty() {
            return Ok(None);
        }
        let Some(symbols) = quantifier.bounded_bound_symbols.as_ref() else {
            return Ok(None);
        };
        let Some(tuple_ors) = quantifier.tuple_ors.as_ref() else {
            return Ok(None);
        };
        if symbols.len() != quantifier.ranges.len()
            || tuple_ors.len() != quantifier.ranges.len()
            || tuple_ors.iter().any(|&is_tup| is_tup)
        {
            return Ok(None);
        }
        if quantifier.ranges.len() == 1 && symbols[0].len() == 1 {
            let symbol = symbols[0][0];
            let domain = quantifier.ranges[0];
            if let Some(borrowed) = self.eval_borrowed(domain, c, s0, s1, control)? {
                match borrowed {
                    Value::Interval(intv) => {
                        return Ok(Some(if intv.low > intv.high {
                            RangePlan::Empty
                        } else {
                            RangePlan::OneInt(symbol, intv.low, intv.high)
                        }));
                    }
                    Value::Set(set) => {
                        let elems = set.normalized_elems()?;
                        return Ok(Some(
                            if elems.is_empty() || matches!(elems[0], Value::Null) {
                                RangePlan::Empty
                            } else {
                                RangePlan::OneSet(symbol, Arc::clone(set))
                            },
                        ));
                    }
                    Value::SetOfRcds(sor) => {
                        if let Some(set) = sor.cached_set() {
                            let elems = set.normalized_elems()?;
                            return Ok(Some(
                                if elems.is_empty() || matches!(elems[0], Value::Null) {
                                    RangePlan::Empty
                                } else {
                                    RangePlan::OneSet(symbol, set)
                                },
                            ));
                        }
                    }
                    _ => {}
                }
            }
            return match self.eval_int_range_or_val(domain, c, s0, s1, control)? {
                Ok((lo, hi)) => Ok(Some(if lo > hi {
                    RangePlan::Empty
                } else {
                    RangePlan::OneInt(symbol, lo, hi)
                })),
                Err(Value::Interval(intv)) => Ok(Some(if intv.low > intv.high {
                    RangePlan::Empty
                } else {
                    RangePlan::OneInt(symbol, intv.low, intv.high)
                })),
                Err(Value::Set(set)) => {
                    let elems = set.normalized_elems()?;
                    Ok(Some(
                        if elems.is_empty() || matches!(elems[0], Value::Null) {
                            RangePlan::Empty
                        } else {
                            RangePlan::OneSet(symbol, set)
                        },
                    ))
                }
                Err(bound_set) => {
                    if !bound_set.is_enumerable() {
                        return self.non_enumerable_bound(&bound_set, domain);
                    }
                    let elems = bound_set.elements()?.expect("enumerável");
                    Ok(Some(RangePlan::OneLazy(symbol, elems)))
                }
            };
        }
        if quantifier.ranges.len() == 1 && symbols[0].len() == 2 {
            let (var0, var1) = (symbols[0][0], symbols[0][1]);
            let domain = quantifier.ranges[0];
            return match self.eval_int_range_or_val(domain, c, s0, s1, control)? {
                Ok((lo, hi)) => Ok(Some(RangePlan::TwoInt(var0, var1, lo, hi))),
                Err(Value::Interval(intv)) => {
                    Ok(Some(RangePlan::TwoInt(var0, var1, intv.low, intv.high)))
                }
                Err(Value::Set(set)) => Ok(Some(RangePlan::TwoSet(var0, var1, set))),
                Err(bound_set) => {
                    if !bound_set.is_enumerable() {
                        return self.non_enumerable_bound(&bound_set, domain);
                    }
                    if is_pure_lazy_set(&bound_set, 16) {
                        return Ok(Some(RangePlan::TwoLazy(var0, var1, bound_set)));
                    }
                    self.single_bound_multi_plan(&symbols[0], domain, bound_set)
                        .map(Some)
                }
            };
        }
        if quantifier.ranges.len() == 1 && symbols[0].len() == 3 {
            let (var0, var1, var2) = (symbols[0][0], symbols[0][1], symbols[0][2]);
            let domain = quantifier.ranges[0];
            return match self.eval_int_range_or_val(domain, c, s0, s1, control)? {
                Ok((lo, hi)) => Ok(Some(RangePlan::ThreeInt(var0, var1, var2, lo, hi))),
                Err(Value::Interval(intv)) => Ok(Some(RangePlan::ThreeInt(
                    var0, var1, var2, intv.low, intv.high,
                ))),
                Err(Value::Set(set)) => Ok(Some(RangePlan::ThreeSet(var0, var1, var2, set))),
                Err(bound_set) => {
                    if !bound_set.is_enumerable() {
                        return self.non_enumerable_bound(&bound_set, domain);
                    }
                    if is_pure_lazy_set(&bound_set, 16) {
                        return Ok(Some(RangePlan::ThreeLazy(var0, var1, var2, bound_set)));
                    }
                    self.single_bound_multi_plan(&symbols[0], domain, bound_set)
                        .map(Some)
                }
            };
        }
        let total_vars: usize = symbols.iter().map(Vec::len).sum();
        if total_vars == 0 {
            return Ok(None);
        }
        let mut slots = Vec::with_capacity(total_vars);
        for (r_idx, &domain_nid) in quantifier.ranges.iter().enumerate() {
            let group = &symbols[r_idx];
            match self.eval_int_range_or_val(domain_nid, c, s0, s1, control)? {
                Ok((low, high)) => {
                    for &sym in group {
                        slots.push(BoundSlot {
                            symbol: sym,
                            domain: VarDomain::IntRange(low, high),
                        });
                    }
                }
                Err(Value::Interval(intv)) => {
                    for &sym in group {
                        slots.push(BoundSlot {
                            symbol: sym,
                            domain: VarDomain::IntRange(intv.low, intv.high),
                        });
                    }
                }
                Err(Value::Set(set)) => {
                    let _ = set.normalized_elems()?;
                    for &sym in group {
                        slots.push(BoundSlot {
                            symbol: sym,
                            domain: VarDomain::Set(Arc::clone(&set)),
                        });
                    }
                }
                Err(bound_set) => {
                    if !bound_set.is_enumerable() {
                        return self.non_enumerable_bound(&bound_set, domain_nid);
                    }
                    if is_pure_lazy_set(&bound_set, 16) {
                        let shared = Rc::new(RefCell::new(LazyCacheVec::new(bound_set)?));
                        for &sym in group {
                            slots.push(BoundSlot {
                                symbol: sym,
                                domain: VarDomain::CachedLazy(Rc::clone(&shared)),
                            });
                        }
                    } else {
                        for &sym in group {
                            let iter = bound_set.elements()?.expect("enumerável");
                            slots.push(BoundSlot {
                                symbol: sym,
                                domain: VarDomain::Lazy { first: None, iter },
                            });
                        }
                    }
                }
            }
        }
        for slot in &mut slots {
            match &mut slot.domain {
                VarDomain::IntRange(low, high) => {
                    if *low > *high {
                        return Ok(Some(RangePlan::Empty));
                    }
                }
                VarDomain::Set(set) => {
                    let elems = set.normalized_elems()?;
                    if elems.is_empty() || matches!(elems[0], Value::Null) {
                        return Ok(Some(RangePlan::Empty));
                    }
                }
                VarDomain::CachedLazy(cache) => {
                    if cache.borrow_mut().is_empty()? {
                        return Ok(Some(RangePlan::Empty));
                    }
                }
                VarDomain::Lazy { first, iter } => {
                    let next = iter.next_element()?;
                    if next.is_none() {
                        return Ok(Some(RangePlan::Empty));
                    }
                    *first = next;
                }
            }
        }
        Ok(Some(RangePlan::Multi(slots)))
    }

    pub(super) fn eval_multi_slots_single_bound(
        &self,
        vars: &[Nid],
        domain_nid: Nid,
        bound_set: Value,
        c: &Context,
        visit: &mut impl FnMut(&Context) -> VResult<bool>,
    ) -> VResult<Option<bool>> {
        let plan = self.single_bound_multi_plan(vars, domain_nid, bound_set)?;
        plan.for_each(c, visit).map(Some)
    }
}

pub(super) fn step_multi_quant(
    slots: &mut [BoundSlot],
    ctxs: &mut [Context],
    idx: usize,
    base: &Context,
    visit: &mut impl FnMut(&Context) -> VResult<bool>,
) -> VResult<bool> {
    let (lower_slots, tail) = slots.split_at_mut(idx);
    let slot = &mut tail[0];
    let (lower_ctxs, ctx_tail) = ctxs.split_at_mut(idx);
    let local_ctx = &mut ctx_tail[0];
    let symbol = slot.symbol;
    let mut step_val = |val: Value| -> VResult<bool> {
        local_ctx.rebind_top(symbol, Obj::Value(val), base);
        if idx == 0 {
            visit(local_ctx)
        } else {
            step_multi_quant(lower_slots, lower_ctxs, idx - 1, local_ctx, visit)
        }
    };
    match &mut slot.domain {
        VarDomain::IntRange(low, high) => {
            for val in *low..=*high {
                if step_val(Value::Int(val))? {
                    return Ok(true);
                }
            }
        }
        VarDomain::Set(set) => {
            for elem in set.normalized_elems()? {
                if matches!(elem, Value::Null) {
                    break;
                }
                if step_val(elem.clone())? {
                    return Ok(true);
                }
            }
        }
        VarDomain::CachedLazy(cache) => {
            let mut pos = 0usize;
            let mut overflow = None;
            while let Some(val) = next_at(&mut cache.borrow_mut(), &mut pos, &mut overflow)? {
                if step_val(val)? {
                    return Ok(true);
                }
            }
        }
        VarDomain::Lazy { first, iter } => {
            let mut cur = match first.take() {
                Some(v) => Some(v),
                None => {
                    iter.reset()?;
                    iter.next_element()?
                }
            };
            while let Some(val) = cur {
                if step_val(val)? {
                    return Ok(true);
                }
                cur = iter.next_element()?;
            }
        }
    }
    Ok(false)
}
