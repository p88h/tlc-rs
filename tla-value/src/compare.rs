//! A ordem (`compareTo`) e a igualdade (`equals`) entre valores, com os erros que o TLC dá ao comparar tipos que não se comparam.
//!
//! Derivado de `tlc2/value/impl/*Value.java (compareTo e equals de cada tipo)` do TLA+ Tools, tag v1.7.4 (commit 5a47802b). Licença MIT do original: veja
//! NOTICE.

use crate::enumerate::lazy_variants;
use crate::error::{fail, VResult};
use crate::model::ModelValue;
use crate::value::Value;

#[inline(always)]
fn compare_inline(a: &Value, b: &Value) -> VResult<i32> {
    match (a, b) {
        (Value::Int(x), Value::Int(y)) => Ok(if x < y { -1 } else { i32::from(x > y) }),
        (Value::Model(x), Value::Model(y)) => Ok(x.val.compare(y.val)),
        (Value::Str(x), Value::Str(y)) => Ok(x.compare(*y)),
        (Value::Bool(x), Value::Bool(y)) => Ok(i32::from(*x) - i32::from(*y)),
        _ => a.compare_to_fast(b),
    }
}

#[inline(always)]
fn equals_inline(a: &Value, b: &Value) -> VResult<bool> {
    match (a, b) {
        (Value::Int(x), Value::Int(y)) => Ok(x == y),
        (Value::Model(x), Value::Model(y)) if x.ty == 0 || y.ty == 0 || x.ty == y.ty => {
            Ok(x.val == y.val)
        }
        (Value::Str(x), Value::Str(y)) => Ok(x == y),
        (Value::Bool(x), Value::Bool(y)) => Ok(x == y),
        _ => a.equals_fast(b),
    }
}

impl Value {
    #[inline]
    pub fn compare_to(&self, other: &Value) -> VResult<i32> {
        crate::source::guard(self, || self.compare_to_unguarded(other))
    }

    #[inline]
    pub(crate) fn compare_to_fast(&self, other: &Value) -> VResult<i32> {
        if crate::source::is_recording() {
            self.compare_to(other)
        } else {
            self.compare_to_unguarded(other)
        }
    }

    fn compare_to_unguarded(&self, other: &Value) -> VResult<i32> {
        match self {
            Value::Null => crate::value::npe(),
            Value::Bool(x) => match other {
                Value::Bool(y) => Ok(i32::from(*x) - i32::from(*y)),
                Value::Model(_) => Ok(1),
                _ => fail(format!(
                    "Attempted to compare boolean {} with non-boolean:\n{}",
                    self.ppr()?,
                    other.ppr()?
                )),
            },
            Value::Int(x) => match other {
                Value::Int(y) => Ok(match x.cmp(y) {
                    std::cmp::Ordering::Less => -1,
                    std::cmp::Ordering::Equal => 0,
                    std::cmp::Ordering::Greater => 1,
                }),
                Value::Model(_) => Ok(1),
                _ => fail(format!(
                    "Attempted to compare integer {} with non-integer:\n{}",
                    self.ppr()?,
                    other.ppr()?
                )),
            },
            Value::Str(x) => match other {
                Value::Str(y) => Ok(x.compare(*y)),
                Value::Model(_) => Ok(1),
                _ => fail(format!(
                    "Attempted to compare string {} with non-string:\n{}",
                    self.ppr()?,
                    other.ppr()?
                )),
            },
            Value::Model(x) => Ok(match other {
                Value::Model(y) => x.val.compare(y.val),
                _ => -1,
            }),
            Value::Undef => Ok(if matches!(other, Value::Undef) { 0 } else { 1 }),
            Value::Set(set) => {
                let converted;
                let other_set = match other {
                    Value::Set(s) => s,
                    _ => {
                        if let Value::SetOfFcns(other_fcns) = other {
                            if let Some(other_len) = other_fcns.fast_size_if_materializable()? {
                                let elems = set.normalized_elems()?;
                                let cmp = elems.len() as i32 - other_len as i32;
                                if cmp != 0 {
                                    return Ok(cmp);
                                }
                            }
                        }
                        let Some(other_val) = other.to_set_enum()? else {
                            if matches!(other, Value::Model(_)) {
                                return Ok(1);
                            }
                            return fail(format!(
                                "Attempted to compare the set {} with the value:\n{}",
                                self.ppr()?,
                                other.ppr()?
                            ));
                        };
                        let Value::Set(s) = other_val else {
                            unreachable!("toSetEnum devolve um conjunto")
                        };
                        converted = s;
                        &converted
                    }
                };
                let elems = set.normalized_elems()?;
                let other_elems = other_set.normalized_elems()?;
                let cmp = elems.len() as i32 - other_elems.len() as i32;
                if cmp != 0 {
                    return Ok(cmp);
                }
                for (a, b) in elems.iter().zip(other_elems) {
                    let cmp = compare_inline(a, b)?;
                    if cmp != 0 {
                        return Ok(cmp);
                    }
                }
                Ok(0)
            }
            Value::Interval(interval) => {
                if let Value::Interval(other_interval) = other {
                    let cmp = interval.size()? - other_interval.size()?;
                    if cmp != 0 {
                        return Ok(cmp);
                    }
                    if interval.size()? == 0 {
                        return Ok(0);
                    }
                    return Ok(match interval.low.cmp(&other_interval.low) {
                        std::cmp::Ordering::Less => -1,
                        std::cmp::Ordering::Equal => 0,
                        std::cmp::Ordering::Greater => 1,
                    });
                }
                if let Value::SetOfFcns(other_fcns) = other {
                    let own_len = interval.size()? as usize;
                    if own_len <= crate::set_enum::set_bound() {
                        if let Some(other_len) = other_fcns.fast_size_if_materializable()? {
                            let cmp = own_len as i32 - other_len as i32;
                            if cmp != 0 {
                                return Ok(cmp);
                            }
                        }
                    }
                }
                let as_set = self.to_set_enum()?.expect("um intervalo vira conjunto");
                as_set.compare_to(other)
            }
            Value::Tuple(tuple) => {
                let converted;
                let other_tuple = match other {
                    Value::Tuple(t) => t,
                    _ => match other.to_tuple()? {
                        Some(Value::Tuple(t)) => {
                            converted = t;
                            &converted
                        }
                        _ => {
                            let as_fcn = self.to_fcn_rcd()?.expect("uma tupla vira função");
                            return as_fcn.compare_to(other);
                        }
                    },
                };
                let len = tuple.elems.len();
                let mut cmp = len as i32 - other_tuple.elems.len() as i32;
                if cmp == 0 {
                    for i in 0..len {
                        cmp = compare_inline(&tuple.elems[i], &other_tuple.elems[i])?;
                        if cmp != 0 {
                            break;
                        }
                    }
                }
                Ok(cmp)
            }
            Value::Record(record) => {
                let converted;
                let other_record = match other {
                    Value::Record(r) => r,
                    _ => match other.to_rcd()? {
                        Some(Value::Record(r)) => {
                            converted = r;
                            &converted
                        }
                        _ => {
                            if matches!(other, Value::Model(_)) {
                                return Ok(1);
                            }
                            return fail(format!(
                                "Attempted to compare record:\n{}\nwith non-record\n{}",
                                self.ppr()?,
                                other.ppr()?
                            ));
                        }
                    },
                };
                let (names, values) = record.normalized_parts()?;
                let (other_names, other_values) = other_record.normalized_parts()?;
                if std::sync::Arc::ptr_eq(
                    record.shared_names_arc(),
                    other_record.shared_names_arc(),
                ) {
                    for (va, vb) in values.iter().zip(other_values) {
                        let cmp = compare_inline(va, vb)?;
                        if cmp != 0 {
                            return Ok(cmp);
                        }
                    }
                    return Ok(0);
                }
                let mut cmp = names.len() as i32 - other_names.len() as i32;
                if cmp == 0 {
                    for ((&na, &nb), (va, vb)) in names
                        .iter()
                        .zip(other_names)
                        .zip(values.iter().zip(other_values))
                    {
                        cmp = na.compare(nb);
                        if cmp != 0 {
                            break;
                        }
                        cmp = compare_inline(va, vb)?;
                        if cmp != 0 {
                            break;
                        }
                    }
                }
                Ok(cmp)
            }
            Value::Fcn(_) => self.compare_fcn(other),
            lazy_variants!() => self
                .lazy()
                .expect("um conjunto preguiçoso")
                .compare_to(self, other),
            Value::Ext(ext) => ext.compare_to(self, other),
        }
    }

    #[inline]
    pub fn equals(&self, other: &Value) -> VResult<bool> {
        crate::source::guard(self, || self.equals_unguarded(other))
    }

    #[inline]
    pub(crate) fn equals_fast(&self, other: &Value) -> VResult<bool> {
        if crate::source::is_recording() {
            self.equals(other)
        } else {
            self.equals_unguarded(other)
        }
    }

    fn equals_unguarded(&self, other: &Value) -> VResult<bool> {
        match self {
            Value::Null => crate::value::npe(),
            Value::Bool(x) => match other {
                Value::Bool(y) => Ok(x == y),
                Value::Model(model) => model_equals(model, self, other),
                _ => fail(format!(
                    "Attempted to compare equality of boolean {} with non-boolean:\n{}",
                    self.ppr()?,
                    other.ppr()?
                )),
            },
            Value::Int(x) => match other {
                Value::Int(y) => Ok(x == y),
                Value::Model(model) => model_equals(model, self, other),
                _ => fail(format!(
                    "Attempted to check equality of integer {} with non-integer:\n{}",
                    self.ppr()?,
                    other.ppr()?
                )),
            },
            Value::Str(x) => match other {
                Value::Str(y) => Ok(x == y),
                Value::Model(model) => model_equals(model, self, other),
                _ => fail(format!(
                    "Attempted to check equality of string {} with non-string:\n{}",
                    self.ppr()?,
                    other.ppr()?
                )),
            },
            Value::Model(model) => model_equals_model(model, self, other),
            Value::Undef => Ok(matches!(other, Value::Undef)),
            Value::Set(set) => {
                let converted;
                let other_set = match other {
                    Value::Set(s) => s,
                    _ => {
                        if let Value::SetOfFcns(other_fcns) = other {
                            if let Some(other_len) = other_fcns.fast_size_if_materializable()? {
                                let elems = set.normalized_elems()?;
                                if elems.len() != other_len {
                                    return Ok(false);
                                }
                            }
                        }
                        let Some(other_val) = other.to_set_enum()? else {
                            if let Value::Model(model) = other {
                                return model_equals(model, self, other);
                            }
                            return fail(format!(
                                "Attempted to check equality of the set {} with the value:\n{}",
                                self.ppr()?,
                                other.ppr()?
                            ));
                        };
                        let Value::Set(s) = other_val else {
                            unreachable!("toSetEnum devolve um conjunto")
                        };
                        converted = s;
                        &converted
                    }
                };
                let elems = set.normalized_elems()?;
                let other_elems = other_set.normalized_elems()?;
                if elems.len() != other_elems.len() {
                    return Ok(false);
                }
                for (a, b) in elems.iter().zip(other_elems) {
                    if !equals_inline(a, b)? {
                        return Ok(false);
                    }
                }
                Ok(true)
            }
            Value::Interval(interval) => {
                if let Value::Interval(other_interval) = other {
                    if interval.size()? == 0 {
                        return Ok(other_interval.size()? == 0);
                    }
                    return Ok(
                        interval.low == other_interval.low && interval.high == other_interval.high
                    );
                }
                let as_set = self.to_set_enum()?.expect("um intervalo vira conjunto");
                as_set.equals(other)
            }
            Value::Tuple(tuple) => {
                let converted;
                let other_tuple = match other {
                    Value::Tuple(t) => t,
                    _ => match other.to_tuple()? {
                        Some(Value::Tuple(t)) => {
                            converted = t;
                            &converted
                        }
                        _ => {
                            let as_fcn = self.to_fcn_rcd()?.expect("uma tupla vira função");
                            return as_fcn.equals(other);
                        }
                    },
                };
                let len = tuple.elems.len();
                if len != other_tuple.elems.len() {
                    return Ok(false);
                }
                for i in 0..len {
                    if !equals_inline(&tuple.elems[i], &other_tuple.elems[i])? {
                        return Ok(false);
                    }
                }
                Ok(true)
            }
            Value::Record(record) => {
                let converted;
                let other_record = match other {
                    Value::Record(r) => r,
                    _ => match other.to_rcd()? {
                        Some(Value::Record(r)) => {
                            converted = r;
                            &converted
                        }
                        _ => {
                            if let Value::Model(model) = other {
                                return model_equals(model, self, other);
                            }
                            return fail(format!(
                                "Attempted to check equality of record:\n{}\nwith non-record\n{}",
                                self.ppr()?,
                                other.ppr()?
                            ));
                        }
                    },
                };
                let (names, values) = record.normalized_parts()?;
                let (other_names, other_values) = other_record.normalized_parts()?;
                if !std::sync::Arc::ptr_eq(
                    record.shared_names_arc(),
                    other_record.shared_names_arc(),
                ) && names != other_names
                {
                    return Ok(false);
                }
                for (a, b) in values.iter().zip(other_values) {
                    if !equals_inline(a, b)? {
                        return Ok(false);
                    }
                }
                Ok(true)
            }
            Value::Fcn(_) => self.equals_fcn(other),
            lazy_variants!() => self
                .lazy()
                .expect("um conjunto preguiçoso")
                .equals(self, other),
            Value::Ext(ext) => ext.equals(self, other),
        }
    }
}

/// `((ModelValue) obj).modelValueEquals(this)`: `this` é o valor que não é de modelo.
fn model_equals(model: &ModelValue, this: &Value, _other: &Value) -> VResult<bool> {
    model.model_value_equals(this)
}

/// `ModelValue.equals(obj)`: igualdade de valores de modelo, com as regras dos tipados.
fn model_equals_model(model: &ModelValue, this: &Value, other: &Value) -> VResult<bool> {
    if model.ty == 0 {
        return Ok(matches!(other, Value::Model(o) if model.val == o.val));
    }
    if let Value::Model(other_model) = other {
        if other_model.ty == model.ty || other_model.ty == 0 {
            return Ok(other_model.val == model.val);
        }
        return fail(format!(
            "Attempted to check equality of the differently-typed model values {} and {}",
            this.ppr()?,
            other.ppr()?
        ));
    }
    fail(format!(
        "Attempted to check equality of typed model value {} and non-model value\n{}",
        this.ppr()?,
        other.ppr()?
    ))
}
