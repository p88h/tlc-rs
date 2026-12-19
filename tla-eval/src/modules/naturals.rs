//! O módulo `Naturals`: a aritmética de inteiros de 32 bits com erro de estouro, as comparações e o conjunto `Nat`.
//!
//! Derivado de `tlc2/module/Naturals.java` do TLA+ Tools, tag v1.7.4 (commit 5a47802b). Licença MIT do original: veja
//! NOTICE.

use std::any::Any;

use tla_msg::ec;
use tla_value::error::VResult;
use tla_value::Value;

use super::integers::IntSet;
use super::support::{eval_error, int_arg, ppr};
use crate::values::{UserObj, UserValue};

/// `Naturals` como `UserObj`: o conjunto `Nat`.
#[derive(Debug)]
pub struct NatSet;

impl UserObj for NatSet {
    fn compare_to(&self, val: &Value) -> VResult<i32> {
        if UserValue::obj_of::<NatSet>(val).is_some() {
            return Ok(0);
        }
        if UserValue::obj_of::<IntSet>(val).is_some() {
            return Ok(-1);
        }
        if matches!(val, Value::Model(_)) {
            return Ok(1);
        }
        Err(eval_error(
            ec::TLC_MODULE_COMPARE_VALUE,
            &["Nat", &ppr(val)?],
        ))
    }

    fn member(&self, val: &Value) -> VResult<bool> {
        match val {
            Value::Int(number) => Ok(*number >= 0),
            Value::Model(model) => model.model_value_member_of("Nat"),
            _ => Err(eval_error(
                ec::TLC_MODULE_CHECK_MEMBER_OF,
                &[&ppr(val)?, "Nat"],
            )),
        }
    }

    fn is_finite(&self) -> bool {
        false
    }

    fn print(&self, out: &mut String, _offset: i32, _swallow: bool) -> VResult<()> {
        out.push_str("Nat");
        Ok(())
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// `Nat()`: o mesmo conjunto cada vez que se pede (`SetNat` é um campo estático).
pub fn nat(_args: &[Value]) -> VResult<Value> {
    Ok(super::nat_value())
}

pub fn plus(args: &[Value]) -> VResult<Value> {
    let (n1, n2) = (int_arg(args, 0)?, int_arg(args, 1)?);
    let res = n1.wrapping_add(n2);
    if (n1 < 0) == (n2 < 0) && (n2 < 0) != (res < 0) {
        return Err(eval_error(
            ec::TLC_MODULE_OVERFLOW,
            &[&format!("{n1}+{n2}")],
        ));
    }
    Ok(Value::Int(res))
}

pub fn minus(args: &[Value]) -> VResult<Value> {
    let (n1, n2) = (int_arg(args, 0)?, int_arg(args, 1)?);
    let res = n1.wrapping_sub(n2);
    if (n1 < 0) != (n2 < 0) && (n1 < 0) != (res < 0) {
        return Err(eval_error(
            ec::TLC_MODULE_OVERFLOW,
            &[&format!("{n1}-{n2}")],
        ));
    }
    Ok(Value::Int(res))
}

pub fn times(args: &[Value]) -> VResult<Value> {
    let (n1, n2) = (int_arg(args, 0)?, int_arg(args, 1)?);
    let res = i64::from(n1) * i64::from(n2);
    if res < i64::from(i32::MIN) || res > i64::from(i32::MAX) {
        return Err(eval_error(
            ec::TLC_MODULE_OVERFLOW,
            &[&format!("{n1}*{n2}")],
        ));
    }
    Ok(Value::Int(res as i32))
}

/// A comparação de dois argumentos que não precisam ser inteiros no tipo, mas têm de ser no valor.
pub(super) fn compare(args: &[Value], symbol: &str, test: fn(i32, i32) -> bool) -> VResult<Value> {
    let x = int_value(&args[0], "first", symbol)?;
    let y = int_value(&args[1], "second", symbol)?;
    Ok(Value::Bool(test(x, y)))
}

fn int_value(value: &Value, position: &str, symbol: &str) -> VResult<i32> {
    match value {
        Value::Int(number) => Ok(*number),
        _ => Err(eval_error(
            ec::TLC_MODULE_ARGUMENT_ERROR_AN,
            &[position, symbol, "integer", &ppr(value)?],
        )),
    }
}

pub fn lt(args: &[Value]) -> VResult<Value> {
    compare(args, "<", |x, y| x < y)
}

pub fn le(args: &[Value]) -> VResult<Value> {
    compare(args, "<=", |x, y| x <= y)
}

pub fn gt(args: &[Value]) -> VResult<Value> {
    compare(args, ">", |x, y| x > y)
}

/// `GEQ` de `Naturals` mostra `>` nas mensagens (o original copiou o texto de `GT`).
pub fn geq(args: &[Value]) -> VResult<Value> {
    compare(args, ">", |x, y| x >= y)
}

pub fn dot_dot(args: &[Value]) -> VResult<Value> {
    Ok(Value::interval(int_arg(args, 0)?, int_arg(args, 1)?))
}

pub fn divide(args: &[Value]) -> VResult<Value> {
    let (n1, n2) = (int_arg(args, 0)?, int_arg(args, 1)?);
    if n2 == 0 {
        return Err(eval_error(ec::TLC_MODULE_DIVISION_BY_ZERO, &[]));
    }
    if n1 == i32::MIN && n2 == -1 {
        return Err(eval_error(
            ec::TLC_MODULE_OVERFLOW,
            &["-2147483648 \\div -1"],
        ));
    }
    let mut q = n1.wrapping_div(n2);
    if ((n1 < 0) != (n2 < 0)) && q.wrapping_mul(n2) != n1 {
        q -= 1;
    }
    Ok(Value::Int(q))
}

pub fn modulo(args: &[Value]) -> VResult<Value> {
    let (n1, n2) = (int_arg(args, 0)?, int_arg(args, 1)?);
    if n2 <= 0 {
        return Err(eval_error(
            ec::TLC_MODULE_ARGUMENT_ERROR,
            &["second", "%", "positive number", &n2.to_string()],
        ));
    }
    let r = n1.wrapping_rem(n2);
    Ok(Value::Int(if r < 0 { r + n2 } else { r }))
}

pub fn expt(args: &[Value]) -> VResult<Value> {
    power(args, "natural number")
}

/// `x ^ y`, igual nos dois módulos fora o texto do expoente nas mensagens.
pub(super) fn power(args: &[Value], _what: &str) -> VResult<Value> {
    let (n1, n2) = (int_arg(args, 0)?, int_arg(args, 1)?);
    if n2 < 0 {
        return Err(eval_error(
            ec::TLC_MODULE_ARGUMENT_ERROR,
            &["second", "^", "natural number", &n2.to_string()],
        ));
    }
    if n2 == 0 {
        if n1 == 0 {
            return Err(eval_error(ec::TLC_MODULE_NULL_POWER_NULL, &[]));
        }
        return Ok(Value::Int(1));
    }
    let mut res = i64::from(n1);
    for _ in 1..n2 {
        res = res.wrapping_mul(i64::from(n1));
        if res < i64::from(i32::MIN) || res > i64::from(i32::MAX) {
            return Err(eval_error(
                ec::TLC_MODULE_OVERFLOW,
                &[&format!("{n1}^{n2}")],
            ));
        }
    }
    Ok(Value::Int(res as i32))
}
