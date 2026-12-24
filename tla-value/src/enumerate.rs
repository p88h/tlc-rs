//! A enumeração dos elementos de um conjunto (`Enumerable.elements()` e `ValueEnumeration`): conjuntos enumerados, intervalos e os conjuntos preguiçosos.
//!
//! Derivado de `tlc2/value/impl/SetEnumValue.java, IntervalValue.java (Enumerator) e Enumerable.java` do TLA+ Tools, tag v1.7.4 (commit 5a47802b). Licença MIT do original: veja
//! NOTICE.

use std::sync::Arc;

use crate::error::VResult;
use crate::set_enum::{check_room_in, SetEnum};
use crate::value::Value;

/// Um enumerador de um conjunto preguiçoso (cada classe do original tem o seu).
pub trait ElementsSource: std::fmt::Debug {
    /// `reset()`.
    fn reset(&mut self) -> VResult<()>;
    /// `nextElement()`: `None` no fim.
    fn next_element(&mut self) -> VResult<Option<Value>>;
}

/// `ValueEnumeration`: devolve os elementos de um conjunto, um a um, até acabar.
#[derive(Debug)]
pub enum Elements {
    Set {
        set: Arc<SetEnum>,
        index: usize,
    },
    Interval {
        low: i32,
        next: i32,
        high: i32,
        done: bool,
    },
    Lazy(Box<dyn ElementsSource>),
}

/// O padrão de um valor que é um conjunto preguiçoso de `tlc2.value.impl`.
macro_rules! lazy_variants {
    () => {
        $crate::value::Value::Cup(_)
            | $crate::value::Value::Cap(_)
            | $crate::value::Value::Diff(_)
            | $crate::value::Value::Union(_)
            | $crate::value::Value::Subset(_)
            | $crate::value::Value::SetOfFcns(_)
            | $crate::value::Value::SetOfRcds(_)
            | $crate::value::Value::SetOfTuples(_)
    };
}
pub(crate) use lazy_variants;

impl Value {
    /// `v instanceof Enumerable`.
    pub fn is_enumerable(&self) -> bool {
        match self {
            Value::Set(_) | Value::Interval(_) | lazy_variants!() => true,
            Value::Ext(ext) => ext.is_enumerable(),
            Value::Bool(_)
            | Value::Int(_)
            | Value::Str(_)
            | Value::Model(_)
            | Value::Undef
            | Value::Tuple(_)
            | Value::Record(_)
            | Value::Fcn(_)
            | Value::Null => false,
        }
    }

    /// `elements()` de um conjunto enumerado (que normaliza antes), de um intervalo ou de um
    /// conjunto preguiçoso; `None` se o valor não é enumerável (no original, o
    /// `ClassCastException` do `(Enumerable)`).
    pub fn elements(&self) -> VResult<Option<Elements>> {
        crate::source::guard(self, || self.elements_unguarded())
    }

    /// `elements` sem o embrulho da exceção (`source::guard`).
    fn elements_unguarded(&self) -> VResult<Option<Elements>> {
        match self {
            Value::Set(set) => {
                set.normalize()?;
                Ok(Some(Elements::Set {
                    set: Arc::clone(set),
                    index: 0,
                }))
            }
            Value::Interval(interval) => Ok(Some(Elements::Interval {
                low: interval.low,
                next: interval.low,
                high: interval.high,
                done: interval.low > interval.high,
            })),
            lazy_variants!() => {
                let lazy = self.lazy().expect("um conjunto preguiçoso");
                Ok(Some(lazy.elements(self)?))
            }
            Value::Ext(ext) => ext.elements(self),
            Value::Bool(_)
            | Value::Int(_)
            | Value::Str(_)
            | Value::Model(_)
            | Value::Undef
            | Value::Tuple(_)
            | Value::Record(_)
            | Value::Fcn(_) => Ok(None),
            Value::Null => crate::value::npe(),
        }
    }

    pub fn elements_ordered(&self, normalized: bool) -> VResult<Option<Elements>> {
        if matches!(self, Value::Subset(_)) {
            return self.elements();
        }
        if normalized && self.can_stream_normalized()? {
            return self.elements();
        }
        match self {
            Value::Set(_) | Value::Interval(_) | lazy_variants!() if normalized => {
                let enumerated = self
                    .to_set_enum()?
                    .expect("um conjunto enumerável vira conjunto enumerado");
                enumerated.normalize()?;
                enumerated.elements()
            }
            _ => self.elements(),
        }
    }

    fn can_stream_normalized(&self) -> VResult<bool> {
        let bound = crate::set_enum::set_bound();
        match self {
            Value::Set(_) => Ok(true),
            Value::Interval(intv) => match intv.size() {
                Ok(sz) => Ok((sz as usize) <= bound),
                Err(_) => Ok(false),
            },
            Value::SetOfFcns(fcns) => {
                if self.cached_set_enum().is_some() {
                    return Ok(true);
                }
                if exact_size_within_bound(self, bound)?.is_none() {
                    return Ok(false);
                }
                elements_yield_strictly_sorted(&fcns.range)
            }
            Value::SetOfRcds(rcds) => {
                if self.cached_set_enum().is_some() {
                    return Ok(true);
                }
                if exact_size_within_bound(self, bound)?.is_none() {
                    return Ok(false);
                }
                for val in &rcds.values {
                    if !elements_yield_strictly_sorted(val)? {
                        return Ok(false);
                    }
                }
                Ok(true)
            }
            Value::SetOfTuples(tups) => {
                if self.cached_set_enum().is_some() {
                    return Ok(true);
                }
                if tups.sets.is_empty() || exact_size_within_bound(self, bound)?.is_none() {
                    return Ok(false);
                }
                for val in &tups.sets {
                    if !elements_yield_strictly_sorted(val)? {
                        return Ok(false);
                    }
                }
                Ok(true)
            }
            _ => Ok(false),
        }
    }
}

pub(crate) fn exact_size_within_bound(val: &Value, bound: usize) -> VResult<Option<usize>> {
    let limit = (bound as u64).min(i32::MAX as u64);
    if let Some(ready) = val.cached_set_enum() {
        let len = ready.normalized_elems()?.len();
        return Ok(((len as u64) <= limit).then_some(len));
    }
    match val {
        Value::Set(set) => {
            let len = set.normalized_elems()?.len();
            Ok(((len as u64) <= limit).then_some(len))
        }
        Value::Interval(intv) => match intv.size() {
            Ok(sz) if sz >= 0 && (sz as u64) <= limit => Ok(Some(sz as usize)),
            _ => Ok(None),
        },
        Value::Subset(sub) => {
            let Some(n) = exact_size_within_bound(&sub.set, 30)? else {
                return Ok(None);
            };
            let sz = 1u64 << n;
            Ok((sz <= limit).then_some(sz as usize))
        }
        Value::SetOfFcns(fcns) => {
            let Some(dsz) = exact_size_within_bound(&fcns.domain, bound)? else {
                return Ok(None);
            };
            if dsz == 0 {
                return Ok((fcns.range.is_enumerable() && 1 <= limit).then_some(1));
            }
            let Some(rsz) = exact_size_within_bound(&fcns.range, bound)? else {
                return Ok(None);
            };
            if rsz == 0 {
                return Ok(Some(0));
            }
            if rsz == 1 {
                return Ok((1 <= limit).then_some(1));
            }
            let mut acc = 1u64;
            for _ in 0..dsz {
                acc = acc.saturating_mul(rsz as u64);
                if acc > limit {
                    return Ok(None);
                }
            }
            Ok(Some(acc as usize))
        }
        Value::SetOfRcds(rcds) => {
            let mut acc = 1u64;
            for v in &rcds.values {
                let Some(sz) = exact_size_within_bound(v, bound)? else {
                    return Ok(None);
                };
                acc = acc.saturating_mul(sz as u64);
                if acc > limit {
                    return Ok(None);
                }
            }
            Ok((acc <= limit).then_some(acc as usize))
        }
        Value::SetOfTuples(tups) => {
            if tups.sets.is_empty() {
                return Ok(None);
            }
            let mut acc = 1u64;
            for s in &tups.sets {
                let Some(sz) = exact_size_within_bound(s, bound)? else {
                    return Ok(None);
                };
                acc = acc.saturating_mul(sz as u64);
                if acc > limit {
                    return Ok(None);
                }
            }
            Ok((acc <= limit).then_some(acc as usize))
        }
        _ => Ok(None),
    }
}

fn elements_yield_strictly_sorted(val: &Value) -> VResult<bool> {
    if val.cached_set_enum().is_some() {
        return Ok(true);
    }
    match val {
        Value::Set(_) | Value::Interval(_) => Ok(true),
        Value::Subset(sub) => match &sub.set {
            Value::Interval(_) => Ok(true),
            Value::Set(s) => {
                let elems = s.normalized_elems()?;
                Ok(elems.len() != 1 || elems[0].is_normalized())
            }
            _ => Ok(false),
        },
        Value::SetOfFcns(fcns) => elements_yield_strictly_sorted(&fcns.range),
        Value::SetOfRcds(rcds) => {
            for v in &rcds.values {
                if !elements_yield_strictly_sorted(v)? {
                    return Ok(false);
                }
            }
            Ok(true)
        }
        Value::SetOfTuples(tups) => {
            if tups.sets.is_empty() {
                return Ok(false);
            }
            for s in &tups.sets {
                if !elements_yield_strictly_sorted(s)? {
                    return Ok(false);
                }
            }
            Ok(true)
        }
        _ => Ok(false),
    }
}

impl Elements {
    /// `reset()`.
    pub fn reset(&mut self) -> VResult<()> {
        match self {
            Elements::Set { index, .. } => *index = 0,
            Elements::Interval {
                low,
                next,
                high,
                done,
            } => {
                *next = *low;
                *done = *low > *high;
            }
            Elements::Lazy(source) => return source.reset(),
        }
        Ok(())
    }

    /// `nextElement()`: `None` no fim. Um elemento nulo (um conjunto de `null`, que um `EXCEPT` de
    /// tupla fora do domínio pode deixar) acaba a enumeração, porque no original o `null` é o
    /// sinal de fim.
    pub fn next_element(&mut self) -> VResult<Option<Value>> {
        match self {
            Elements::Set { set, index } => {
                if *index < set.raw_len() {
                    let element = set.raw_at(*index);
                    *index += 1;
                    Ok(Some(element).filter(|value| !matches!(value, Value::Null)))
                } else {
                    Ok(None)
                }
            }
            Elements::Interval {
                next, high, done, ..
            } => {
                if *done {
                    return Ok(None);
                }
                let element = Value::Int(*next);
                if *next == *high {
                    *done = true;
                } else {
                    *next += 1;
                }
                Ok(Some(element))
            }
            Elements::Lazy(source) => source.next_element(),
        }
    }

    /// `all()`: os elementos que restam, no vetor que o original usa (que tem o limite de
    /// elementos de um conjunto).
    pub fn collect_all(&mut self, capacity: usize) -> VResult<Vec<Value>> {
        let mut values = Vec::new();
        while let Some(element) = self.next_element()? {
            check_room_in(values.len(), capacity)?;
            values.push(element);
        }
        Ok(values)
    }
}

#[cfg(test)]
mod tests {
    use crate::interval::Interval;
    use crate::value::Value;

    #[test]
    fn interval_elements_stop_at_i32_max_and_reset_cleanly() {
        let mut singleton = Value::Interval(Interval::new(i32::MAX, i32::MAX))
            .elements()
            .expect("elements")
            .expect("enumerable");
        assert!(matches!(
            singleton.next_element().expect("first"),
            Some(Value::Int(i32::MAX))
        ));
        assert!(singleton.next_element().expect("done").is_none());
        singleton.reset().expect("reset");
        assert!(matches!(
            singleton.next_element().expect("first after reset"),
            Some(Value::Int(i32::MAX))
        ));
        assert!(singleton
            .next_element()
            .expect("done after reset")
            .is_none());

        let mut empty = Value::Interval(Interval::new(1, 0))
            .elements()
            .expect("elements")
            .expect("enumerable");
        assert!(empty.next_element().expect("empty").is_none());
        empty.reset().expect("reset");
        assert!(empty.next_element().expect("empty after reset").is_none());

        let mut pair = Value::Interval(Interval::new(i32::MAX - 1, i32::MAX))
            .elements()
            .expect("elements")
            .expect("enumerable");
        assert!(matches!(
            pair.next_element().expect("p0"),
            Some(Value::Int(v)) if v == i32::MAX - 1
        ));
        assert!(matches!(
            pair.next_element().expect("p1"),
            Some(Value::Int(i32::MAX))
        ));
        assert!(pair.next_element().expect("p2").is_none());
    }
}
