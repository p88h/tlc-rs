//! A ordem e a igualdade de funções, nas quatro combinações de domínio em intervalo ou em lista.
//!
//! Derivado de `tlc2/value/impl/FcnRcdValue.java (compareTo e equals)` do TLA+ Tools, tag v1.7.4 (commit 5a47802b). Licença MIT do original: veja
//! NOTICE.

use std::sync::Arc;

use crate::error::{fail, VResult};
use crate::value::Value;

impl Value {
    pub(crate) fn compare_fcn(&self, other: &Value) -> VResult<i32> {
        let Value::Fcn(this) = self else {
            unreachable!("compare_fcn de uma função")
        };
        let converted;
        let fcn = match other {
            Value::Fcn(f) => f,
            _ => {
                let Some(Value::Fcn(f)) = other.to_fcn_rcd()? else {
                    if matches!(other, Value::Model(_)) {
                        return Ok(1);
                    }
                    return fail(format!(
                        "Attempted to compare the function {} with the value:\n{}",
                        self.ppr()?,
                        other.ppr()?
                    ));
                };
                converted = f;
                &converted
            }
        };
        let (this_dom, this_vals) = this.normalized_parts()?;
        let (other_dom, other_vals) = fcn.normalized_parts()?;
        let result = this_vals.len() as i32 - other_vals.len() as i32;
        if result != 0 {
            return Ok(result);
        }
        if let Some(this_intv) = this.intv {
            if let Some(other_intv) = fcn.intv {
                let cmp = this_intv.low.wrapping_sub(other_intv.low);
                if cmp != 0 {
                    return Ok(cmp);
                }
                for (a, b) in this_vals.iter().zip(other_vals) {
                    let cmp = a.compare_to_fast(b)?;
                    if cmp != 0 {
                        return Ok(cmp);
                    }
                }
            } else {
                let o_dom = other_dom.unwrap_or_else(|| crate::value::npe());
                for (i, (d_elem, (a, b))) in o_dom
                    .iter()
                    .zip(this_vals.iter().zip(other_vals))
                    .enumerate()
                {
                    let cmp = match d_elem {
                        Value::Int(value) => {
                            this_intv.low.wrapping_add(i as i32).wrapping_sub(*value)
                        }
                        _ => {
                            return fail(format!(
                                "Attempted to compare integer with non-integer:\n{}.",
                                d_elem.ppr()?
                            ))
                        }
                    };
                    if cmp != 0 {
                        return Ok(cmp);
                    }
                    let cmp = a.compare_to_fast(b)?;
                    if cmp != 0 {
                        return Ok(cmp);
                    }
                }
            }
            return Ok(0);
        }
        let t_dom = this_dom.unwrap_or_else(|| crate::value::npe());
        if let Some(other_intv) = fcn.intv {
            for (i, (d_elem, (a, b))) in t_dom
                .iter()
                .zip(this_vals.iter().zip(other_vals))
                .enumerate()
            {
                let cmp = match d_elem {
                    Value::Int(value) => value.wrapping_sub(other_intv.low.wrapping_add(i as i32)),
                    _ => {
                        return fail(format!(
                            "Attempted to compare integer with non-integer\n{}.",
                            d_elem.ppr()?
                        ))
                    }
                };
                if cmp != 0 {
                    return Ok(cmp);
                }
                let cmp = a.compare_to_fast(b)?;
                if cmp != 0 {
                    return Ok(cmp);
                }
            }
        } else {
            let o_dom = other_dom.unwrap_or_else(|| crate::value::npe());
            let same_dom = !crate::source::is_recording()
                && match (this.shared_domain_arc(), fcn.shared_domain_arc()) {
                    (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                    _ => false,
                };
            for ((da, db), (va, vb)) in t_dom
                .iter()
                .zip(o_dom)
                .zip(this_vals.iter().zip(other_vals))
            {
                if !(same_dom
                    && matches!(
                        da,
                        Value::Int(_) | Value::Str(_) | Value::Bool(_) | Value::Model(_)
                    ))
                {
                    let cmp = da.compare_to_fast(db)?;
                    if cmp != 0 {
                        return Ok(cmp);
                    }
                }
                let cmp = va.compare_to_fast(vb)?;
                if cmp != 0 {
                    return Ok(cmp);
                }
            }
        }
        Ok(0)
    }

    pub(crate) fn equals_fcn(&self, other: &Value) -> VResult<bool> {
        let Value::Fcn(this) = self else {
            unreachable!("equals_fcn de uma função")
        };
        let converted;
        let fcn = match other {
            Value::Fcn(f) => f,
            _ => {
                let Some(Value::Fcn(f)) = other.to_fcn_rcd()? else {
                    if let Value::Model(model) = other {
                        return model.model_value_equals(self);
                    }
                    return fail(format!(
                        "Attempted to check equality of the function {} with the value:\n{}",
                        self.ppr()?,
                        other.ppr()?
                    ));
                };
                converted = f;
                &converted
            }
        };
        let (this_dom, this_vals) = this.normalized_parts()?;
        let (other_dom, other_vals) = fcn.normalized_parts()?;
        if let Some(this_intv) = this.intv {
            if let Some(other_intv) = fcn.intv {
                if !Value::Interval(this_intv).equals(&Value::Interval(other_intv))? {
                    return Ok(false);
                }
                for (a, b) in this_vals.iter().zip(other_vals) {
                    if !a.equals_fast(b)? {
                        return Ok(false);
                    }
                }
            } else {
                let o_dom = other_dom.unwrap_or_else(|| crate::value::npe());
                if o_dom.len() as i32 != this_intv.size()? {
                    return Ok(false);
                }
                for (i, (d_elem, (a, b))) in o_dom
                    .iter()
                    .zip(this_vals.iter().zip(other_vals))
                    .enumerate()
                {
                    let dom_eq = match d_elem {
                        Value::Int(value) => *value == this_intv.low.wrapping_add(i as i32),
                        _ => {
                            return fail(format!(
                                "Attempted to compare an integer with non-integer:\n{}.",
                                d_elem.ppr()?
                            ))
                        }
                    };
                    if !dom_eq || !a.equals_fast(b)? {
                        return Ok(false);
                    }
                }
            }
        } else {
            if this_vals.len() != other_vals.len() {
                return Ok(false);
            }
            let t_dom = this_dom.unwrap_or_else(|| crate::value::npe());
            if let Some(other_intv) = fcn.intv {
                for (i, (d_elem, (a, b))) in t_dom
                    .iter()
                    .zip(this_vals.iter().zip(other_vals))
                    .enumerate()
                {
                    let dom_eq = match d_elem {
                        Value::Int(value) => *value == other_intv.low.wrapping_add(i as i32),
                        _ => {
                            return fail(format!(
                                "Attempted to compare an integer with non-integer:\n{}.",
                                d_elem.ppr()?
                            ))
                        }
                    };
                    if !dom_eq || !a.equals_fast(b)? {
                        return Ok(false);
                    }
                }
            } else {
                let o_dom = other_dom.unwrap_or_else(|| crate::value::npe());
                let same_dom = !crate::source::is_recording()
                    && match (this.shared_domain_arc(), fcn.shared_domain_arc()) {
                        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                        _ => false,
                    };
                for ((da, db), (va, vb)) in t_dom
                    .iter()
                    .zip(o_dom)
                    .zip(this_vals.iter().zip(other_vals))
                {
                    if !(same_dom
                        && matches!(
                            da,
                            Value::Int(_) | Value::Str(_) | Value::Bool(_) | Value::Model(_)
                        ))
                        && !da.equals_fast(db)?
                    {
                        return Ok(false);
                    }
                    if !va.equals_fast(vb)? {
                        return Ok(false);
                    }
                }
            }
        }
        Ok(true)
    }
}
