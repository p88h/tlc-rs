//! A porta para os valores que o avaliador define (`LazyValue`, `FcnLambdaValue`, `OpLambdaValue`, `SetPredValue`, `MethodValue`, `OpRcdValue`, `UserValue`): eles guardam o contexto de avaliação e por isso não vivem neste crate, mas atravessam o mesmo protocolo de `Value`.
//!
//! Derivado de `tlc2/value/impl/Value.java` do TLA+ Tools, tag v1.7.4 (commit 5a47802b), como o protocolo que cada subclasse implementa. Licença MIT do original: veja
//! NOTICE.

use std::any::Any;
use std::ops::Deref;

use crate::enumerate::Elements;
use crate::error::{fail, VResult};
use crate::except::ValueExcept;
use crate::fp64::Fp64;
use crate::perm::MVPerm;
use crate::value::Value;

/// O protocolo de um valor definido fora deste crate. Cada método recebe também `me`, o valor
/// que embrulha o objeto, porque as mensagens de erro imprimem o valor. Os métodos que a classe
/// do original herda de `Value` sem mudar têm o padrão do original.
pub trait ExtValue: std::fmt::Debug + Send + Sync {
    /// `getKind()`.
    fn kind(&self) -> u8;

    fn as_any(&self) -> &dyn Any;

    fn compare_to(&self, me: &Value, other: &Value) -> VResult<i32>;

    fn equals(&self, me: &Value, other: &Value) -> VResult<bool>;

    fn member(&self, me: &Value, elem: &Value) -> VResult<bool>;

    fn is_finite(&self, me: &Value) -> VResult<bool>;

    fn size(&self, me: &Value) -> VResult<i32>;

    fn is_normalized(&self) -> bool;

    fn normalize(&self) -> VResult<()>;

    fn deep_normalize(&self) -> VResult<()>;

    fn is_defined(&self) -> bool;

    fn take_except(&self, me: &Value, ex: &ValueExcept) -> VResult<Value>;

    fn take_excepts(&self, me: &Value, exs: &[ValueExcept]) -> VResult<Value>;

    fn print(&self, me: &Value, out: &mut String, offset: i32, swallow: bool) -> VResult<()>;

    /// `fingerPrint(fp)`: o padrão de `Value` é um erro.
    fn fingerprint(&self, me: &Value, _fp64: &Fp64, _fp: u64) -> VResult<u64> {
        fail(format!(
            "TLC has found a state in which the value of a variable contains {}",
            me.ppr()?
        ))
    }

    /// `permute(perm)`: o padrão de `Value` é um erro.
    fn permute(&self, me: &Value, _perm: &MVPerm) -> VResult<Value> {
        fail(format!(
            "TLC has found a state in which the value of a variable contains {}",
            me.ppr()?
        ))
    }

    /// `deepCopy()`: o padrão é o próprio valor.
    fn deep_copy(&self, me: &Value) -> VResult<Value> {
        Ok(me.clone())
    }

    /// `v instanceof Enumerable`.
    fn is_enumerable(&self) -> bool {
        false
    }

    /// `v instanceof OpValue`: um operador, que o avaliador chama avaliando os argumentos.
    fn is_op_value(&self) -> bool {
        false
    }

    /// `v instanceof Applicable`.
    fn applicable(&self) -> bool {
        false
    }

    /// `elements()`; `None` se o valor não é `Enumerable`.
    fn elements(&self, _me: &Value) -> VResult<Option<Elements>> {
        Ok(None)
    }

    /// `toSetEnum()`; `None` se o valor não vira conjunto enumerado.
    fn to_set_enum(&self, _me: &Value) -> VResult<Option<Value>> {
        Ok(None)
    }

    fn to_tuple(&self, _me: &Value) -> VResult<Option<Value>> {
        Ok(None)
    }

    fn to_rcd(&self, _me: &Value) -> VResult<Option<Value>> {
        Ok(None)
    }

    fn to_fcn_rcd(&self, _me: &Value) -> VResult<Option<Value>> {
        Ok(None)
    }

    fn cached_fcn_rcd(&self) -> Option<Value> {
        None
    }

    /// Se o valor é `Applicable` (função, operador): `apply(arg, control)`. `None` se não é.
    fn apply(&self, _me: &Value, _arg: &Value, _control: i32) -> Option<VResult<Value>> {
        None
    }

    /// `apply(args, control)`.
    fn apply_args(&self, _me: &Value, _args: &[Value], _control: i32) -> Option<VResult<Value>> {
        None
    }

    /// `select(arg)`.
    fn select(&self, _me: &Value, _arg: &Value) -> Option<VResult<Option<Value>>> {
        None
    }

    /// `getDomain()`.
    fn get_domain(&self, _me: &Value) -> Option<VResult<Value>> {
        None
    }

    /// `isEmpty()` quando o valor é um conjunto que o avaliador define.
    fn is_empty(&self, me: &Value) -> VResult<bool> {
        fail(format!("Shouldn't call isEmpty() on value {}", me.ppr()?))
    }
}

pub trait ExtKind: ExtValue + Sized + 'static {
    const KIND: u8;
}

pub struct ExtCell {
    kind: u8,
    obj: Box<dyn ExtValue>,
}

impl ExtCell {
    pub fn new<T: ExtKind>(object: T) -> ExtCell {
        debug_assert_eq!(object.kind(), T::KIND);
        debug_assert_eq!(object.is_op_value(), crate::kind::is_op_kind(T::KIND));
        ExtCell {
            kind: T::KIND,
            obj: Box::new(object),
        }
    }

    #[inline]
    pub fn kind(&self) -> u8 {
        self.kind
    }

    #[inline]
    pub fn cast<T: ExtKind>(&self) -> Option<&T> {
        if self.kind == T::KIND {
            self.obj.as_any().downcast_ref::<T>()
        } else {
            None
        }
    }

    #[inline]
    pub fn is_op_value(&self) -> bool {
        crate::kind::is_op_kind(self.kind)
    }
}

impl Deref for ExtCell {
    type Target = dyn ExtValue;

    #[inline]
    fn deref(&self) -> &Self::Target {
        &*self.obj
    }
}

impl std::fmt::Debug for ExtCell {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.obj.fmt(f)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_value_with_an_ext_cell_stays_sixteen_bytes() {
        assert_eq!(std::mem::size_of::<crate::Value>(), 16);
    }
}
