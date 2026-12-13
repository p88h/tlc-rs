use crate::error::{fail, VResult};
use crate::model::ModelValue;
use crate::value::Value;

use super::FcnRcd;

#[inline]
fn consecutive_model_index(items: &[Value], target: ModelValue) -> Option<usize> {
    if items.len() < 2 {
        return None;
    }
    let (Some(Value::Model(lo)), Some(Value::Model(hi))) = (items.first(), items.last()) else {
        return None;
    };
    if hi.index >= lo.index
        && usize::from(hi.index - lo.index) == items.len() - 1
        && target.index >= lo.index
        && target.index <= hi.index
    {
        let idx = usize::from(target.index - lo.index);
        if matches!(items[idx], Value::Model(m) if m.index == target.index) {
            return Some(idx);
        }
    }
    None
}

impl FcnRcd {
    #[inline]
    pub fn find_interval_index(&self, arg: &Value) -> Option<usize> {
        let intv = self.intv?;
        let Value::Int(idx) = arg else {
            return None;
        };
        if *idx >= intv.low && *idx <= intv.high {
            Some((*idx - intv.low) as usize)
        } else {
            None
        }
    }

    #[inline]
    fn search_frozen_items(items: &[Value], arg: &Value) -> VResult<Option<usize>> {
        match arg {
            Value::Int(target) => {
                if items.len() >= 2 {
                    if let (Some(Value::Int(lo)), Some(Value::Int(hi))) =
                        (items.first(), items.last())
                    {
                        if i64::from(*hi) - i64::from(*lo) == items.len() as i64 - 1
                            && *target >= *lo
                            && *target <= *hi
                        {
                            let idx = (i64::from(*target) - i64::from(*lo)) as usize;
                            if matches!(items[idx], Value::Int(v) if v == *target)
                                && items[..idx].iter().all(|e| matches!(e, Value::Int(_)))
                            {
                                return Ok(Some(idx));
                            }
                        }
                    }
                }
                for (i, element) in items.iter().enumerate() {
                    match element {
                        Value::Int(val) => {
                            if val == target {
                                return Ok(Some(i));
                            }
                        }
                        _ => {
                            if element.equals(arg)? {
                                return Ok(Some(i));
                            }
                        }
                    }
                }
                Ok(None)
            }
            Value::Model(target) if target.ty == 0 => {
                if let Some(idx) = consecutive_model_index(items, *target) {
                    return Ok(Some(idx));
                }
                for (i, element) in items.iter().enumerate() {
                    match element {
                        Value::Model(m) if m.ty == 0 => {
                            if m.index == target.index {
                                return Ok(Some(i));
                            }
                        }
                        _ => {
                            if element.equals(arg)? {
                                return Ok(Some(i));
                            }
                        }
                    }
                }
                Ok(None)
            }
            Value::Str(target) => {
                for (i, element) in items.iter().enumerate() {
                    match element {
                        Value::Str(tok) => {
                            if tok == target {
                                return Ok(Some(i));
                            }
                        }
                        _ => {
                            if element.equals(arg)? {
                                return Ok(Some(i));
                            }
                        }
                    }
                }
                Ok(None)
            }
            _ => {
                for (i, element) in items.iter().enumerate() {
                    if element.equals(arg)? {
                        return Ok(Some(i));
                    }
                }
                Ok(None)
            }
        }
    }

    #[inline]
    pub fn find_domain_index(&self, arg: &Value) -> VResult<Option<usize>> {
        let Some(domain) = &self.domain else {
            return Ok(None);
        };
        if let Some(items) = domain.frozen() {
            return Self::search_frozen_items(items, arg);
        }
        let len = domain.len();
        for i in 0..len {
            if domain.item(i).equals(arg)? {
                return Ok(Some(i));
            }
        }
        Ok(None)
    }

    #[inline]
    pub fn find_domain_index_for_except(&self, arg: &Value) -> VResult<Option<usize>> {
        let Some(domain) = &self.domain else {
            return Ok(None);
        };
        if let Some(items) = domain.frozen() {
            match arg {
                Value::Int(target) => {
                    for (i, element) in items.iter().enumerate() {
                        match element {
                            Value::Int(val) => {
                                if val == target {
                                    return Ok(Some(i));
                                }
                            }
                            _ => {
                                if arg.equals(element)? {
                                    return Ok(Some(i));
                                }
                            }
                        }
                    }
                    return Ok(None);
                }
                Value::Model(target) if target.ty == 0 => {
                    if let Some(idx) = consecutive_model_index(items, *target) {
                        return Ok(Some(idx));
                    }
                    for (i, element) in items.iter().enumerate() {
                        match element {
                            Value::Model(m) if m.ty == 0 => {
                                if m.index == target.index {
                                    return Ok(Some(i));
                                }
                            }
                            _ => {
                                if arg.equals(element)? {
                                    return Ok(Some(i));
                                }
                            }
                        }
                    }
                    return Ok(None);
                }
                _ => {
                    for (i, element) in items.iter().enumerate() {
                        if arg.equals(element)? {
                            return Ok(Some(i));
                        }
                    }
                    return Ok(None);
                }
            }
        }
        let len = domain.len();
        for i in 0..len {
            if arg.equals(&domain.item(i))? {
                return Ok(Some(i));
            }
        }
        Ok(None)
    }

    #[inline]
    pub fn select_ref(&self, arg: &Value) -> VResult<Option<Option<&Value>>> {
        if !self.is_normalized() {
            return Ok(None);
        }
        let values = unsafe { self.values.peek_unlocked() };
        if let Some(intv) = self.intv {
            let Value::Int(idx) = arg else {
                return fail(format!(
                    "Attempted to apply function with integer domain to the non-integer argument {}",
                    arg.ppr()?
                ));
            };
            if *idx >= intv.low && *idx <= intv.high {
                return Ok(Some(Some(&values[(*idx - intv.low) as usize])));
            }
            return Ok(Some(None));
        }
        let Some(domain) = &self.domain else {
            return Ok(Some(None));
        };
        let Some(items) = domain.frozen() else {
            return Ok(None);
        };
        Ok(Some(
            Self::search_frozen_items(items, arg)?.map(|i| &values[i]),
        ))
    }

    #[inline]
    pub fn select_tuple_ref(&self, elems: &[Value]) -> VResult<Option<Option<&Value>>> {
        if !self.is_normalized() || self.intv.is_some() {
            return Ok(None);
        }
        let Some(domain) = &self.domain else {
            return Ok(None);
        };
        let Some(items) = domain.frozen() else {
            return Ok(None);
        };
        let values = unsafe { self.values.peek_unlocked() };
        let mut lo = 0usize;
        let mut hi = items.len();
        while lo < hi {
            let mid = lo + ((hi - lo) >> 1);
            let Value::Tuple(tup) = &items[mid] else {
                return Ok(None);
            };
            let mut cmp = tup.elems.len().cmp(&elems.len());
            if cmp == std::cmp::Ordering::Equal {
                for (a, b) in tup.elems.iter().zip(elems.iter()) {
                    let ord = match (a, b) {
                        (Value::Int(x), Value::Int(y)) => x.cmp(y),
                        (Value::Str(x), Value::Str(y)) => x.compare(*y).cmp(&0),
                        (Value::Bool(x), Value::Bool(y)) => x.cmp(y),
                        (Value::Model(x), Value::Model(y)) if x.ty == 0 && y.ty == 0 => {
                            x.val.compare(y.val).cmp(&0)
                        }
                        _ => match a.compare_to(b) {
                            Ok(0) if matches!(a.equals(b), Ok(true)) => std::cmp::Ordering::Equal,
                            Ok(c) if c != 0 => c.cmp(&0),
                            _ => return Ok(None),
                        },
                    };
                    if ord != std::cmp::Ordering::Equal {
                        cmp = ord;
                        break;
                    }
                }
            }
            match cmp {
                std::cmp::Ordering::Less => lo = mid + 1,
                std::cmp::Ordering::Greater => hi = mid,
                std::cmp::Ordering::Equal => return Ok(Some(Some(&values[mid]))),
            }
        }
        Ok(None)
    }
}
