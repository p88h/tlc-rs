//! O operador constante que a configuração define por linhas (`CONSTANT f(a, b) = v`): uma tabela de argumentos e valores (`OpRcdValue`).
//!
//! Derivado de `tlc2/value/impl/OpRcdValue.java` do TLA+ Tools, tag v1.7.4 (commit 5a47802b). Licença MIT do original: veja
//! NOTICE.

use std::any::Any;
use tla_value::spin::Spin;

use tla_value::error::{fail, VResult};
use tla_value::kind;
use tla_value::{ExtKind, ExtValue, Value, ValueError, ValueExcept};

/// `OpRcdValue`: cada linha tem os argumentos e o valor.
#[derive(Debug, Default)]
pub struct OpRcdValue {
    lines: Spin<Vec<(Vec<Value>, Value)>>,
}

impl OpRcdValue {
    /// `new OpRcdValue()`.
    pub fn new() -> Value {
        Value::ext(OpRcdValue::default())
    }

    /// O `OpRcdValue` que o valor é, se é.
    pub fn of(value: &Value) -> Option<&OpRcdValue> {
        match value {
            Value::Ext(ext) => ext.cast::<OpRcdValue>(),
            _ => None,
        }
    }

    /// `addLine(vs)`: os argumentos e o valor da linha.
    pub fn add_line(&self, args: Vec<Value>, value: Value) {
        crate::lock::lock(&self.lines).push((args, value));
    }

    /// A aridade da primeira linha (`((IValue[]) opVal.domain.elementAt(0)).length`).
    pub fn arity(&self) -> usize {
        crate::lock::lock(&self.lines)[0].0.len()
    }
}

impl ExtKind for OpRcdValue {
    const KIND: u8 = kind::OPRCDVALUE;
}

impl ExtValue for OpRcdValue {
    fn kind(&self) -> u8 {
        kind::OPRCDVALUE
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn compare_to(&self, me: &Value, other: &Value) -> VResult<i32> {
        fail(format!(
            "Attempted to compare operator {} with value:\n{}",
            me.ppr()?,
            other.ppr()?
        ))
    }

    fn equals(&self, me: &Value, other: &Value) -> VResult<bool> {
        fail(format!(
            "Attempted to check equality of operator {} with value:\n{}",
            me.ppr()?,
            other.ppr()?
        ))
    }

    fn member(&self, me: &Value, elem: &Value) -> VResult<bool> {
        fail(format!(
            "Attempted to check if the value:\n{}\nis an element of operator {}",
            elem.ppr()?,
            me.ppr()?
        ))
    }

    fn is_finite(&self, me: &Value) -> VResult<bool> {
        fail(format!(
            "Attempted to check if the operator {} is a finite set.",
            me.ppr()?
        ))
    }

    fn size(&self, me: &Value) -> VResult<i32> {
        fail(format!(
            "Attempted to compute the number of elements in the operator {}.",
            me.ppr()?
        ))
    }

    fn is_normalized(&self) -> bool {
        panic!("WrongInvocationException: Should not normalize an operator.")
    }

    fn normalize(&self) -> VResult<()> {
        Err(ValueError::wrong_invocation(
            "Should not normalize an operator.",
        ))
    }

    fn deep_normalize(&self) -> VResult<()> {
        Ok(())
    }

    fn is_defined(&self) -> bool {
        let mut defined = true;
        for (_, value) in crate::lock::lock(&self.lines).iter() {
            defined = defined && value.is_defined();
        }
        defined
    }

    fn take_except(&self, me: &Value, _ex: &ValueExcept) -> VResult<Value> {
        fail(format!(
            "Attempted to appy EXCEPT construct to the operator {}.",
            me.ppr()?
        ))
    }

    fn take_excepts(&self, me: &Value, _exs: &[ValueExcept]) -> VResult<Value> {
        fail(format!(
            "Attempted to apply EXCEPT construct to the operator {}.",
            me.ppr()?
        ))
    }

    fn print(&self, _me: &Value, out: &mut String, offset: i32, swallow: bool) -> VResult<()> {
        out.push_str("{ ");
        let lines = crate::lock::lock(&self.lines).clone();
        for (i, (args, value)) in lines.iter().enumerate() {
            if i > 0 {
                out.push_str(", ");
            }
            out.push('<');
            for arg in args {
                arg.print(out, offset, swallow)?;
                out.push_str(", ");
            }
            value.print(out, offset, swallow)?;
            out.push('>');
        }
        out.push('}');
        Ok(())
    }

    fn applicable(&self) -> bool {
        true
    }

    fn is_op_value(&self) -> bool {
        true
    }

    fn apply(&self, _me: &Value, _arg: &Value, _control: i32) -> Option<VResult<Value>> {
        Some(Err(ValueError::wrong_invocation(
            "Should use the other apply method.",
        )))
    }

    fn apply_args(&self, me: &Value, args: &[Value], _control: i32) -> Option<VResult<Value>> {
        Some(self.apply_line(me, args))
    }

    fn select(&self, _me: &Value, _arg: &Value) -> Option<VResult<Option<Value>>> {
        Some(fail(
            "Attempted to call OpRcdValue.select(). This is a TLC bug.",
        ))
    }

    fn get_domain(&self, me: &Value) -> Option<VResult<Value>> {
        Some(me.ppr().and_then(|shown| {
            fail(format!(
                "Attempted to compute the domain of the operator {shown}."
            ))
        }))
    }
}

impl OpRcdValue {
    fn apply_line(&self, me: &Value, args: &[Value]) -> VResult<Value> {
        let lines = crate::lock::lock(&self.lines).clone();
        for (vals, value) in &lines {
            if args.len() != vals.len() {
                return fail(format!(
                    "Attempted to apply the operator {}\nwith wrong number of arguments.",
                    me.ppr()?
                ));
            }
            let mut matched = true;
            for (expected, actual) in vals.iter().zip(args) {
                matched = expected.equals(actual)?;
                if !matched {
                    break;
                }
            }
            if matched {
                return Ok(value.clone());
            }
        }
        let mut message = format!(
            "Attempted to apply operator:\n{}\nto arguments (",
            me.ppr()?
        );
        if let Some(first) = args.first() {
            message.push_str(&first.text()?);
        }
        for arg in args.iter().skip(1) {
            message.push_str(&format!(", {}", arg.text()?));
        }
        fail(format!("{message}), which is undefined."))
    }
}
