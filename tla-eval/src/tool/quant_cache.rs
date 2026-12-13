use tla_sema::graph::Nid;
use tla_value::error::VResult;
use tla_value::set_enum::SetEnum;
use tla_value::{Elements, Value};

use crate::context::Context;
use crate::obj::Obj;

const MAX_LAZY_CACHE: usize = 8192;
const MAX_SET_SCAN: usize = 256;

pub(crate) fn is_pure_lazy_set(val: &Value, depth: u8) -> bool {
    if depth == 0 {
        return false;
    }
    match val {
        Value::Interval(_) | Value::Bool(_) | Value::Int(_) | Value::Str(_) | Value::Model(_) => {
            true
        }
        Value::Set(set) => set.with_raw_elems(|elems| {
            elems.len() <= MAX_SET_SCAN && elems.iter().all(|e| is_pure_lazy_set(e, depth - 1))
        }),
        Value::Cup(cup) => {
            is_pure_lazy_set(&cup.set1, depth - 1) && is_pure_lazy_set(&cup.set2, depth - 1)
        }
        Value::Cap(cap) => {
            is_pure_lazy_set(&cap.set1, depth - 1) && is_pure_lazy_set(&cap.set2, depth - 1)
        }
        Value::Diff(diff) => {
            is_pure_lazy_set(&diff.set1, depth - 1) && is_pure_lazy_set(&diff.set2, depth - 1)
        }
        Value::Union(u) => is_pure_lazy_set(&u.set, depth - 1),
        Value::Subset(s) => is_pure_lazy_set(&s.set, depth - 1),
        Value::SetOfFcns(sof) => {
            is_pure_lazy_set(&sof.domain, depth - 1) && is_pure_lazy_set(&sof.range, depth - 1)
        }
        Value::SetOfRcds(sor) => sor.values.iter().all(|v| is_pure_lazy_set(v, depth - 1)),
        Value::SetOfTuples(sot) => sot.sets.iter().all(|v| is_pure_lazy_set(v, depth - 1)),
        Value::Tuple(t) => t.elems.iter().all(|e| is_pure_lazy_set(e, depth - 1)),
        Value::Record(r) => {
            r.is_normalized()
                && r.normalized_parts()
                    .ok()
                    .is_some_and(|(_, vals)| vals.iter().all(|e| is_pure_lazy_set(e, depth - 1)))
        }
        Value::Fcn(_) | Value::Ext(_) | Value::Undef | Value::Null => false,
    }
}

pub(crate) struct LazyCacheVec {
    source: Value,
    iter: Elements,
    items: Vec<Value>,
    done: bool,
}

impl LazyCacheVec {
    pub(crate) fn new(source: Value) -> VResult<Self> {
        let iter = source.elements()?.expect("enumerável");
        Ok(Self {
            source,
            iter,
            items: Vec::with_capacity(8),
            done: false,
        })
    }

    pub(crate) fn is_done(&self) -> bool {
        self.done
    }

    pub(crate) fn into_items(self) -> Vec<Value> {
        self.items
    }

    pub(crate) fn is_empty(&mut self) -> VResult<bool> {
        Ok(self.get_cached(0)?.is_none())
    }

    fn get_cached(&mut self, index: usize) -> VResult<Option<Value>> {
        if index < self.items.len() {
            return Ok(Some(self.items[index].clone()));
        }
        if self.done {
            return Ok(None);
        }
        while self.items.len() <= index && self.items.len() < MAX_LAZY_CACHE {
            match self.iter.next_element()? {
                Some(val) => self.items.push(val),
                None => {
                    self.done = true;
                    return Ok(None);
                }
            }
        }
        if index < self.items.len() {
            Ok(Some(self.items[index].clone()))
        } else {
            Ok(None)
        }
    }

    fn overflowed(&self) -> bool {
        !self.done && self.items.len() >= MAX_LAZY_CACHE
    }

    fn make_overflow_iter(&self) -> VResult<Elements> {
        let mut iter = self.source.elements()?.expect("enumerável");
        for _ in 0..self.items.len() {
            if iter.next_element()?.is_none() {
                break;
            }
        }
        Ok(iter)
    }
}

pub(crate) fn next_at(
    cache: &mut LazyCacheVec,
    index: &mut usize,
    overflow: &mut Option<Elements>,
) -> VResult<Option<Value>> {
    if let Some(ov) = overflow.as_mut() {
        return ov.next_element();
    }
    if *index < MAX_LAZY_CACHE {
        if let Some(val) = cache.get_cached(*index)? {
            *index += 1;
            return Ok(Some(val));
        }
        if !cache.overflowed() {
            return Ok(None);
        }
    }
    if cache.done {
        return Ok(None);
    }
    let mut ov = cache.make_overflow_iter()?;
    let first = ov.next_element()?;
    if first.is_none() {
        cache.done = true;
        return Ok(None);
    }
    *overflow = Some(ov);
    Ok(first)
}

pub(crate) fn eval_one_int_range(
    var0: Nid,
    low: i32,
    high: i32,
    c: &Context,
    visit: &mut impl FnMut(&Context) -> VResult<bool>,
) -> VResult<bool> {
    if low > high {
        return Ok(false);
    }
    let mut c1 = Context::empty();
    for val in low..=high {
        c1.rebind_top(var0, Obj::Value(Value::Int(val)), c);
        if visit(&c1)? {
            return Ok(true);
        }
    }
    Ok(false)
}

pub(crate) fn eval_one_slice(
    var0: Nid,
    elems: &[Value],
    c: &Context,
    visit: &mut impl FnMut(&Context) -> VResult<bool>,
) -> VResult<bool> {
    let mut c1 = Context::empty();
    for elem in elems {
        if matches!(elem, Value::Null) {
            break;
        }
        c1.rebind_top(var0, Obj::Value(elem.clone()), c);
        if visit(&c1)? {
            return Ok(true);
        }
    }
    Ok(false)
}

pub(crate) fn eval_one_lazy_with_cache(
    var0: Nid,
    cache: &mut LazyCacheVec,
    c: &Context,
    visit: &mut impl FnMut(&Context) -> VResult<bool>,
) -> VResult<bool> {
    let mut c1 = Context::empty();
    let mut idx = 0usize;
    let mut ov = None;
    while let Some(v0) = next_at(cache, &mut idx, &mut ov)? {
        c1.rebind_top(var0, Obj::Value(v0), c);
        if visit(&c1)? {
            return Ok(true);
        }
    }
    Ok(false)
}

pub(crate) fn eval_two_int_range(
    var0: Nid,
    var1: Nid,
    low: i32,
    high: i32,
    c: &Context,
    visit: &mut impl FnMut(&Context) -> VResult<bool>,
) -> VResult<bool> {
    if low > high {
        return Ok(false);
    }
    let mut ctx = Context::empty();
    let mut has_chain = false;
    for v1 in low..=high {
        if has_chain && ctx.try_rebind_slot(1, Obj::Value(Value::Int(v1))).is_err() {
            has_chain = false;
        }
        for v0 in low..=high {
            if has_chain {
                if let Err(obj0) = ctx.try_rebind_slot(0, Obj::Value(Value::Int(v0))) {
                    ctx = c.cons(var1, Obj::Value(Value::Int(v1))).cons(var0, obj0);
                }
            } else {
                ctx = c
                    .cons(var1, Obj::Value(Value::Int(v1)))
                    .cons(var0, Obj::Value(Value::Int(v0)));
                has_chain = true;
            }
            if visit(&ctx)? {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

pub(crate) fn eval_two_slice(
    var0: Nid,
    var1: Nid,
    elems: &[Value],
    c: &Context,
    visit: &mut impl FnMut(&Context) -> VResult<bool>,
) -> VResult<bool> {
    let mut ctx = Context::empty();
    let mut has_chain = false;
    for elem1 in elems {
        if matches!(elem1, Value::Null) {
            break;
        }
        if has_chain && ctx.try_rebind_slot(1, Obj::Value(elem1.clone())).is_err() {
            has_chain = false;
        }
        for elem0 in elems {
            if matches!(elem0, Value::Null) {
                break;
            }
            if has_chain {
                if let Err(obj0) = ctx.try_rebind_slot(0, Obj::Value(elem0.clone())) {
                    ctx = c.cons(var1, Obj::Value(elem1.clone())).cons(var0, obj0);
                }
            } else {
                ctx = c
                    .cons(var1, Obj::Value(elem1.clone()))
                    .cons(var0, Obj::Value(elem0.clone()));
                has_chain = true;
            }
            if visit(&ctx)? {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

pub(crate) fn eval_two_set(
    var0: Nid,
    var1: Nid,
    set: &SetEnum,
    c: &Context,
    visit: &mut impl FnMut(&Context) -> VResult<bool>,
) -> VResult<bool> {
    let elems = set.normalized_elems()?;
    eval_two_slice(var0, var1, elems, c, visit)
}

pub(crate) fn eval_two_lazy_with_cache(
    var0: Nid,
    var1: Nid,
    cache: &mut LazyCacheVec,
    c: &Context,
    visit: &mut impl FnMut(&Context) -> VResult<bool>,
) -> VResult<bool> {
    if cache.is_empty()? {
        return Ok(false);
    }
    let mut ctx = Context::empty();
    let mut has_chain = false;
    let mut idx1 = 0usize;
    let mut ov1 = None;
    while let Some(v1) = next_at(cache, &mut idx1, &mut ov1)? {
        if has_chain && ctx.try_rebind_slot(1, Obj::Value(v1.clone())).is_err() {
            has_chain = false;
        }
        let mut idx0 = 0usize;
        let mut ov0 = None;
        while let Some(v0) = next_at(cache, &mut idx0, &mut ov0)? {
            if has_chain {
                if let Err(obj0) = ctx.try_rebind_slot(0, Obj::Value(v0)) {
                    ctx = c.cons(var1, Obj::Value(v1.clone())).cons(var0, obj0);
                }
            } else {
                ctx = c
                    .cons(var1, Obj::Value(v1.clone()))
                    .cons(var0, Obj::Value(v0));
                has_chain = true;
            }
            if visit(&ctx)? {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

pub(crate) fn eval_two_lazy(
    var0: Nid,
    var1: Nid,
    bound_set: Value,
    c: &Context,
    visit: &mut impl FnMut(&Context) -> VResult<bool>,
) -> VResult<bool> {
    let mut cache = LazyCacheVec::new(bound_set)?;
    eval_two_lazy_with_cache(var0, var1, &mut cache, c, visit)
}

pub(crate) fn eval_three_int_range(
    var0: Nid,
    var1: Nid,
    var2: Nid,
    low: i32,
    high: i32,
    c: &Context,
    visit: &mut impl FnMut(&Context) -> VResult<bool>,
) -> VResult<bool> {
    if low > high {
        return Ok(false);
    }
    let mut ctx = Context::empty();
    let mut has_chain = false;
    for v2 in low..=high {
        if has_chain && ctx.try_rebind_slot(2, Obj::Value(Value::Int(v2))).is_err() {
            has_chain = false;
        }
        for v1 in low..=high {
            if has_chain && ctx.try_rebind_slot(1, Obj::Value(Value::Int(v1))).is_err() {
                has_chain = false;
            }
            for v0 in low..=high {
                if has_chain {
                    if let Err(obj0) = ctx.try_rebind_slot(0, Obj::Value(Value::Int(v0))) {
                        ctx = c
                            .cons(var2, Obj::Value(Value::Int(v2)))
                            .cons(var1, Obj::Value(Value::Int(v1)))
                            .cons(var0, obj0);
                    }
                } else {
                    ctx = c
                        .cons(var2, Obj::Value(Value::Int(v2)))
                        .cons(var1, Obj::Value(Value::Int(v1)))
                        .cons(var0, Obj::Value(Value::Int(v0)));
                    has_chain = true;
                }
                if visit(&ctx)? {
                    return Ok(true);
                }
            }
        }
    }
    Ok(false)
}

pub(crate) fn eval_three_slice(
    var0: Nid,
    var1: Nid,
    var2: Nid,
    elems: &[Value],
    c: &Context,
    visit: &mut impl FnMut(&Context) -> VResult<bool>,
) -> VResult<bool> {
    let mut ctx = Context::empty();
    let mut has_chain = false;
    for elem2 in elems {
        if matches!(elem2, Value::Null) {
            break;
        }
        if has_chain && ctx.try_rebind_slot(2, Obj::Value(elem2.clone())).is_err() {
            has_chain = false;
        }
        for elem1 in elems {
            if matches!(elem1, Value::Null) {
                break;
            }
            if has_chain && ctx.try_rebind_slot(1, Obj::Value(elem1.clone())).is_err() {
                has_chain = false;
            }
            for elem0 in elems {
                if matches!(elem0, Value::Null) {
                    break;
                }
                if has_chain {
                    if let Err(obj0) = ctx.try_rebind_slot(0, Obj::Value(elem0.clone())) {
                        ctx = c
                            .cons(var2, Obj::Value(elem2.clone()))
                            .cons(var1, Obj::Value(elem1.clone()))
                            .cons(var0, obj0);
                    }
                } else {
                    ctx = c
                        .cons(var2, Obj::Value(elem2.clone()))
                        .cons(var1, Obj::Value(elem1.clone()))
                        .cons(var0, Obj::Value(elem0.clone()));
                    has_chain = true;
                }
                if visit(&ctx)? {
                    return Ok(true);
                }
            }
        }
    }
    Ok(false)
}

pub(crate) fn eval_three_set(
    var0: Nid,
    var1: Nid,
    var2: Nid,
    set: &SetEnum,
    c: &Context,
    visit: &mut impl FnMut(&Context) -> VResult<bool>,
) -> VResult<bool> {
    let elems = set.normalized_elems()?;
    eval_three_slice(var0, var1, var2, elems, c, visit)
}

pub(crate) fn eval_three_lazy_with_cache(
    var0: Nid,
    var1: Nid,
    var2: Nid,
    cache: &mut LazyCacheVec,
    c: &Context,
    visit: &mut impl FnMut(&Context) -> VResult<bool>,
) -> VResult<bool> {
    if cache.is_empty()? {
        return Ok(false);
    }
    let mut ctx = Context::empty();
    let mut has_chain = false;
    let mut idx2 = 0usize;
    let mut ov2 = None;
    while let Some(v2) = next_at(cache, &mut idx2, &mut ov2)? {
        if has_chain && ctx.try_rebind_slot(2, Obj::Value(v2.clone())).is_err() {
            has_chain = false;
        }
        let mut idx1 = 0usize;
        let mut ov1 = None;
        while let Some(v1) = next_at(cache, &mut idx1, &mut ov1)? {
            if has_chain && ctx.try_rebind_slot(1, Obj::Value(v1.clone())).is_err() {
                has_chain = false;
            }
            let mut idx0 = 0usize;
            let mut ov0 = None;
            while let Some(v0) = next_at(cache, &mut idx0, &mut ov0)? {
                if has_chain {
                    if let Err(obj0) = ctx.try_rebind_slot(0, Obj::Value(v0)) {
                        ctx = c
                            .cons(var2, Obj::Value(v2.clone()))
                            .cons(var1, Obj::Value(v1.clone()))
                            .cons(var0, obj0);
                    }
                } else {
                    ctx = c
                        .cons(var2, Obj::Value(v2.clone()))
                        .cons(var1, Obj::Value(v1.clone()))
                        .cons(var0, Obj::Value(v0));
                    has_chain = true;
                }
                if visit(&ctx)? {
                    return Ok(true);
                }
            }
        }
    }
    Ok(false)
}

pub(crate) fn eval_three_lazy(
    var0: Nid,
    var1: Nid,
    var2: Nid,
    bound_set: Value,
    c: &Context,
    visit: &mut impl FnMut(&Context) -> VResult<bool>,
) -> VResult<bool> {
    let mut cache = LazyCacheVec::new(bound_set)?;
    eval_three_lazy_with_cache(var0, var1, var2, &mut cache, c, visit)
}
