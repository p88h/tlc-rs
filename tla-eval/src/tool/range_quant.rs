use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use tla_sema::graph::{Data, Nid};
use tla_value::error::VResult;
use tla_value::set_enum::SetEnum;
use tla_value::{Elements, Value};

use crate::context::Context;
use crate::obj::Obj;
use crate::state::State;
use crate::values::MethodValue;

use super::quant_cache::{
    eval_three_int_range, eval_three_lazy, eval_three_set, eval_two_int_range, eval_two_lazy,
    eval_two_set, is_pure_lazy_set, next_at, LazyCacheVec,
};
use super::ToolInner;

const NATURALS_DOT_DOT: &str = "public static tlc2.value.impl.IntervalValue tlc2.module.Naturals.DotDot(tlc2.value.impl.IntValue,tlc2.value.impl.IntValue)";
const INTEGERS_DOT_DOT: &str = "public static tlc2.value.impl.IntervalValue tlc2.module.Integers.DotDot(tlc2.value.impl.IntValue,tlc2.value.impl.IntValue)";

enum VarDomain {
    IntRange(i32, i32),
    Set(Arc<SetEnum>),
    CachedLazy(Rc<RefCell<LazyCacheVec>>),
    Lazy {
        first: Option<Value>,
        iter: Elements,
    },
}

struct BoundSlot {
    symbol: Nid,
    domain: VarDomain,
}

impl ToolInner {
    pub(crate) fn standard_range(&self, expr: Nid) -> Option<(Nid, Nid)> {
        let Data::OpAppl(appl) = &self.sema.node(expr).data else {
            return None;
        };
        let [left, right] = appl.operands.as_slice() else {
            return None;
        };
        let Data::OpDef(definition) = &self.sema.node(appl.operator).data else {
            return None;
        };
        if definition.sym.name.as_ref() != ".." {
            return None;
        }
        let origin = definition.sym.originally_defined_in;
        if origin.is_null() {
            return None;
        }
        let Data::Module(module) = &self.sema.node(origin).data else {
            return None;
        };
        if module.name.as_ref() != "Naturals" {
            return None;
        }
        Some((*left, *right))
    }

    fn range_quantifier_parts(&self, domain: Nid, c: &Context) -> Option<(Nid, Nid)> {
        let (left, right) = self.standard_range(domain)?;
        let operator = self.sema.op_appl(domain).operator;
        let obj = c
            .lookup_ref(operator)
            .or_else(|| self.info(operator).and_then(|info| info.tail.as_ref()));
        match obj {
            Some(Obj::Value(method_value)) => {
                let method = MethodValue::of(method_value)?;
                if method.signature != NATURALS_DOT_DOT && method.signature != INTEGERS_DOT_DOT {
                    return None;
                }
                Some((left, right))
            }
            _ => {
                let Obj::Value(method_value) = self.lookup(operator, c, false) else {
                    return None;
                };
                let method = MethodValue::of(&method_value)?;
                if method.signature != NATURALS_DOT_DOT && method.signature != INTEGERS_DOT_DOT {
                    return None;
                }
                Some((left, right))
            }
        }
    }

    fn eval_int_range_or_val(
        &self,
        domain: Nid,
        c: &Context,
        s0: &State,
        s1: Option<&State>,
        control: i32,
    ) -> VResult<Result<(i32, i32), Value>> {
        if let Some((left_nid, right_nid)) = self.range_quantifier_parts(domain, c) {
            let left = self.eval(left_nid, c, s0, s1, control)?;
            let right = self.eval(right_nid, c, s0, s1, control)?;
            if let (Value::Int(lower), Value::Int(upper)) = (&left, &right) {
                return Ok(Ok((*lower, *upper)));
            }
            let operator = self.sema.op_appl(domain).operator;
            if let Obj::Value(method_value) = self.lookup(operator, c, false) {
                let val = method_value.apply_args_with(&[left, right], control)?;
                return Ok(Err(val));
            }
        }
        Ok(Err(self.eval(domain, c, s0, s1, control)?))
    }

    pub(crate) fn for_each_range_value(
        &self,
        expr: Nid,
        c: &Context,
        s0: &State,
        s1: Option<&State>,
        control: i32,
        mut visit: impl FnMut(&Context) -> VResult<bool>,
    ) -> VResult<Option<bool>> {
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
        if quantifier.ranges.len() == 1 && symbols[0].len() <= 3 && !symbols[0].is_empty() {
            if let Some(hit) = self.try_eval_pred_cached_quant(
                &symbols[0],
                quantifier.ranges[0],
                c,
                s0,
                s1,
                control,
                &mut visit,
            )? {
                return Ok(Some(hit));
            }
        }
        if quantifier.ranges.len() == 1 && symbols[0].len() == 1 {
            let symbol = symbols[0][0];
            let domain = quantifier.ranges[0];
            if let Some(borrowed) = self.eval_borrowed(domain, c, s0, s1, control)? {
                match borrowed {
                    Value::Interval(intv) => {
                        if intv.low > intv.high {
                            return Ok(Some(false));
                        }
                        let mut c1 = Context::empty();
                        for value in intv.low..=intv.high {
                            c1.rebind_top(symbol, Obj::Value(Value::Int(value)), c);
                            if visit(&c1)? {
                                return Ok(Some(true));
                            }
                        }
                        return Ok(Some(false));
                    }
                    Value::Set(set) => {
                        let elems = set.normalized_elems()?;
                        let mut c1 = Context::empty();
                        for elem in elems {
                            if matches!(elem, Value::Null) {
                                break;
                            }
                            c1.rebind_top(symbol, Obj::Value(elem.clone()), c);
                            if visit(&c1)? {
                                return Ok(Some(true));
                            }
                        }
                        return Ok(Some(false));
                    }
                    _ => {}
                }
            }
            match self.eval_int_range_or_val(domain, c, s0, s1, control)? {
                Ok((lower, upper)) => {
                    if lower > upper {
                        return Ok(Some(false));
                    }
                    let mut c1 = Context::empty();
                    for value in lower..=upper {
                        c1.rebind_top(symbol, Obj::Value(Value::Int(value)), c);
                        if visit(&c1)? {
                            return Ok(Some(true));
                        }
                    }
                    return Ok(Some(false));
                }
                Err(Value::Interval(intv)) => {
                    if intv.low > intv.high {
                        return Ok(Some(false));
                    }
                    let mut c1 = Context::empty();
                    for value in intv.low..=intv.high {
                        c1.rebind_top(symbol, Obj::Value(Value::Int(value)), c);
                        if visit(&c1)? {
                            return Ok(Some(true));
                        }
                    }
                    return Ok(Some(false));
                }
                Err(Value::Set(set)) => {
                    let elems = set.normalized_elems()?;
                    let mut c1 = Context::empty();
                    for elem in elems {
                        if matches!(elem, Value::Null) {
                            break;
                        }
                        c1.rebind_top(symbol, Obj::Value(elem.clone()), c);
                        if visit(&c1)? {
                            return Ok(Some(true));
                        }
                    }
                    return Ok(Some(false));
                }
                Err(bound_set) => {
                    if !bound_set.is_enumerable() {
                        return tla_value::error::fail(format!(
                            "TLC encountered a non-enumerable quantifier bound\n{}.\n{}",
                            bound_set.ppr()?,
                            self.node_text(domain)
                        ));
                    }
                    let mut elems = bound_set.elements()?.expect("enumerável");
                    let mut c1 = Context::empty();
                    while let Some(elem) = elems.next_element()? {
                        c1.rebind_top(symbol, Obj::Value(elem), c);
                        if visit(&c1)? {
                            return Ok(Some(true));
                        }
                    }
                    return Ok(Some(false));
                }
            }
        }
        if quantifier.ranges.len() == 1 && symbols[0].len() == 2 {
            let (var0, var1) = (symbols[0][0], symbols[0][1]);
            let domain = quantifier.ranges[0];
            match self.eval_int_range_or_val(domain, c, s0, s1, control)? {
                Ok((low, high)) => {
                    return eval_two_int_range(var0, var1, low, high, c, &mut visit).map(Some);
                }
                Err(Value::Interval(intv)) => {
                    return eval_two_int_range(var0, var1, intv.low, intv.high, c, &mut visit)
                        .map(Some);
                }
                Err(Value::Set(set)) => {
                    return eval_two_set(var0, var1, &set, c, &mut visit).map(Some);
                }
                Err(bound_set) => {
                    if !bound_set.is_enumerable() {
                        return tla_value::error::fail(format!(
                            "TLC encountered a non-enumerable quantifier bound\n{}.\n{}",
                            bound_set.ppr()?,
                            self.node_text(domain)
                        ));
                    }
                    if is_pure_lazy_set(&bound_set, 16) {
                        return eval_two_lazy(var0, var1, bound_set, c, &mut visit).map(Some);
                    }
                    return self.eval_multi_slots_single_bound(
                        &symbols[0],
                        domain,
                        bound_set,
                        c,
                        &mut visit,
                    );
                }
            }
        }
        if quantifier.ranges.len() == 1 && symbols[0].len() == 3 {
            let (var0, var1, var2) = (symbols[0][0], symbols[0][1], symbols[0][2]);
            let domain = quantifier.ranges[0];
            match self.eval_int_range_or_val(domain, c, s0, s1, control)? {
                Ok((low, high)) => {
                    return eval_three_int_range(var0, var1, var2, low, high, c, &mut visit)
                        .map(Some);
                }
                Err(Value::Interval(intv)) => {
                    return eval_three_int_range(
                        var0, var1, var2, intv.low, intv.high, c, &mut visit,
                    )
                    .map(Some);
                }
                Err(Value::Set(set)) => {
                    return eval_three_set(var0, var1, var2, &set, c, &mut visit).map(Some);
                }
                Err(bound_set) => {
                    if !bound_set.is_enumerable() {
                        return tla_value::error::fail(format!(
                            "TLC encountered a non-enumerable quantifier bound\n{}.\n{}",
                            bound_set.ppr()?,
                            self.node_text(domain)
                        ));
                    }
                    if is_pure_lazy_set(&bound_set, 16) {
                        return eval_three_lazy(var0, var1, var2, bound_set, c, &mut visit)
                            .map(Some);
                    }
                    return self.eval_multi_slots_single_bound(
                        &symbols[0],
                        domain,
                        bound_set,
                        c,
                        &mut visit,
                    );
                }
            }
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
                        return tla_value::error::fail(format!(
                            "TLC encountered a non-enumerable quantifier bound\n{}.\n{}",
                            bound_set.ppr()?,
                            self.node_text(domain_nid)
                        ));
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
                        return Ok(Some(false));
                    }
                }
                VarDomain::Set(set) => {
                    let elems = set.normalized_elems()?;
                    if elems.is_empty() || matches!(elems[0], Value::Null) {
                        return Ok(Some(false));
                    }
                }
                VarDomain::CachedLazy(cache) => {
                    if cache.borrow_mut().is_empty()? {
                        return Ok(Some(false));
                    }
                }
                VarDomain::Lazy { first, iter } => {
                    let next = iter.next_element()?;
                    if next.is_none() {
                        return Ok(Some(false));
                    }
                    *first = next;
                }
            }
        }
        let depth = slots.len();
        let mut ctxs = vec![Context::empty(); depth];
        let stopped = step_multi_quant(&mut slots, &mut ctxs, depth - 1, c, &mut visit)?;
        Ok(Some(stopped))
    }

    pub(super) fn eval_multi_slots_single_bound(
        &self,
        vars: &[Nid],
        domain_nid: Nid,
        bound_set: Value,
        c: &Context,
        visit: &mut impl FnMut(&Context) -> VResult<bool>,
    ) -> VResult<Option<bool>> {
        if !bound_set.is_enumerable() {
            return tla_value::error::fail(format!(
                "TLC encountered a non-enumerable quantifier bound\n{}.\n{}",
                bound_set.ppr()?,
                self.node_text(domain_nid)
            ));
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
                    return Ok(Some(false));
                }
                *first = next;
            }
        }
        let depth = slots.len();
        let mut ctxs = vec![Context::empty(); depth];
        let stopped = step_multi_quant(&mut slots, &mut ctxs, depth - 1, c, visit)?;
        Ok(Some(stopped))
    }
}

fn step_multi_quant(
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

#[cfg(test)]
#[path = "range_quant_tests.rs"]
mod tests;
