//! O valor que uma classe de módulo Java define (`UserValue` e `UserObj`): os conjuntos infinitos `Nat`, `Int`, `STRING`, `Seq(S)` e `ANY`, que só sabem se comparar, dizer se um valor é membro e se imprimir.
//!
//! Derivado de `tlc2/value/impl/UserValue.java e UserObj.java` do TLA+ Tools, tag v1.7.4 (commit 5a47802b). Licença MIT do original: veja
//! NOTICE.

use std::any::Any;

use tla_value::error::{fail, VResult};
use tla_value::kind;
use tla_value::{ExtKind, ExtValue, Value, ValueExcept};

/// `UserObj`: o que a classe do módulo implementa.
pub trait UserObj: std::fmt::Debug + Send + Sync {
    fn compare_to(&self, val: &Value) -> VResult<i32>;

    fn member(&self, val: &Value) -> VResult<bool>;

    fn is_finite(&self) -> bool;

    fn print(&self, out: &mut String, offset: i32, swallow: bool) -> VResult<()>;

    fn as_any(&self) -> &dyn Any;
}

/// `UserValue`.
#[derive(Debug)]
pub struct UserValue {
    pub obj: Box<dyn UserObj>,
}

impl UserValue {
    pub fn new(obj: Box<dyn UserObj>) -> Value {
        Value::ext(UserValue { obj })
    }

    /// O `UserValue` que o valor é, se é.
    pub fn of(value: &Value) -> Option<&UserValue> {
        match value {
            Value::Ext(ext) => ext.cast::<UserValue>(),
            _ => None,
        }
    }

    /// O `UserObj` do tipo `T` que o valor guarda, se guarda.
    pub fn obj_of<T: 'static>(value: &Value) -> Option<&T> {
        UserValue::of(value).and_then(|user| user.obj.as_any().downcast_ref::<T>())
    }
}

impl ExtKind for UserValue {
    const KIND: u8 = kind::USERVALUE;
}

impl ExtValue for UserValue {
    fn kind(&self) -> u8 {
        kind::USERVALUE
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn compare_to(&self, me: &Value, other: &Value) -> VResult<i32> {
        if UserValue::of(other).is_some() {
            return self.obj.compare_to(other);
        }
        if !matches!(other, Value::Model(_)) {
            return fail(format!(
                "Attempted to compare overridden value {} with non-overridden value:\n{}",
                me.ppr()?,
                other.ppr()?
            ));
        }
        Ok(1)
    }

    fn equals(&self, me: &Value, other: &Value) -> VResult<bool> {
        Ok(self.compare_to(me, other)? == 0)
    }

    fn member(&self, _me: &Value, elem: &Value) -> VResult<bool> {
        self.obj.member(elem)
    }

    fn is_finite(&self, _me: &Value) -> VResult<bool> {
        Ok(self.obj.is_finite())
    }

    fn size(&self, me: &Value) -> VResult<i32> {
        fail(format!(
            "Attempted to compute the number of elements in the overridden value {}.",
            me.ppr()?
        ))
    }

    fn is_normalized(&self) -> bool {
        true
    }

    fn normalize(&self) -> VResult<()> {
        Ok(())
    }

    fn deep_normalize(&self) -> VResult<()> {
        Ok(())
    }

    fn is_defined(&self) -> bool {
        true
    }

    fn take_except(&self, me: &Value, ex: &ValueExcept) -> VResult<Value> {
        if ex.has_more() {
            return fail(format!(
                "Attempted to apply EXCEPT to the overridden value {}.",
                me.ppr()?
            ));
        }
        Ok(ex.value.clone())
    }

    fn take_excepts(&self, me: &Value, exs: &[ValueExcept]) -> VResult<Value> {
        if !exs.is_empty() {
            return fail(format!(
                "Attempted to apply EXCEPT to the overridden value {}.",
                me.ppr()?
            ));
        }
        Ok(me.clone())
    }

    fn print(&self, _me: &Value, out: &mut String, offset: i32, swallow: bool) -> VResult<()> {
        self.obj.print(out, offset, swallow)
    }
}
