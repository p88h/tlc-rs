//! O valor preguiçoso: uma expressão e o contexto dela, avaliada só quando preciso e guardada se o nível permite (`LazyValue`).
//!
//! Derivado de `tlc2/value/impl/LazyValue.java` do TLA+ Tools, tag v1.7.4 (commit 5a47802b). Licença MIT do original: veja
//! NOTICE.

use std::any::Any;
use tla_value::spin::Spin;

use crate::lock::lock;

use tla_sema::graph::Nid;
use tla_value::error::{fail, VResult};
use tla_value::kind;
use tla_value::{ExtKind, ExtValue, Fp64, MVPerm, Value, ValueExcept};

use crate::context::Context;
use crate::tool::Tool;

#[derive(Debug, Clone)]
enum Cell {
    /// `null`: ainda não foi avaliado.
    Null,
    /// `UndefValue.ValUndef`: nunca se guarda o resultado.
    Uncachable,
    Value(Value),
}

/// `LazyValue`.
#[derive(Debug)]
pub struct LazyValue {
    pub expr: Nid,
    pub con: Context,
    /// Só para imprimir o `<LAZY expr>`.
    tool: Tool,
    val: Spin<Cell>,
}

impl LazyValue {
    /// `new LazyValue(expr, con, cachable, cm)`.
    pub fn new(tool: &Tool, expr: Nid, con: Context, cachable: bool) -> Value {
        Value::ext(LazyValue {
            expr,
            con,
            tool: tool.clone(),
            val: Spin::new(if cachable {
                Cell::Null
            } else {
                Cell::Uncachable
            }),
        })
    }

    /// O `LazyValue` que o valor é, se é.
    pub fn of(value: &Value) -> Option<&LazyValue> {
        match value {
            Value::Ext(ext) => ext.cast::<LazyValue>(),
            _ => None,
        }
    }

    /// `isUncachable()`.
    pub fn is_uncachable(&self) -> bool {
        matches!(&*lock(&self.val), Cell::Uncachable)
    }

    #[inline]
    pub fn has_cached_value(&self) -> bool {
        matches!(&*lock(&self.val), Cell::Value(_))
    }

    /// `setValue(aValue)`.
    pub fn set_value(&self, value: Value) {
        assert!(
            !self.is_uncachable(),
            "AssertionError: valor preguiçoso que não se guarda"
        );
        *lock(&self.val) = Cell::Value(value);
    }

    /// `getValue()`: o valor guardado, se há (o original devolve `null` ou `ValUndef` senão).
    pub fn get_value(&self) -> Option<Value> {
        match &*lock(&self.val) {
            Cell::Value(value) => Some(value.clone()),
            Cell::Null | Cell::Uncachable => None,
        }
    }

    /// O valor guardado, ou o erro que o original lança quando se usa um valor ainda não avaliado.
    fn stored(&self, what: &str) -> VResult<Value> {
        match self.get_value() {
            Some(value) => Ok(value),
            None => fail(format!("Error(TLC): {what}")),
        }
    }
}

impl ExtKind for LazyValue {
    const KIND: u8 = kind::LAZYVALUE;
}

impl ExtValue for LazyValue {
    fn deep_copy(&self, me: &Value) -> VResult<Value> {
        match self.get_value() {
            Some(Value::Undef) | None => Ok(me.clone()),
            Some(value) => value.deep_copy(),
        }
    }

    fn kind(&self) -> u8 {
        kind::LAZYVALUE
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn compare_to(&self, _me: &Value, other: &Value) -> VResult<i32> {
        self.stored("Attempted to compare lazy values.")?
            .compare_to(other)
    }

    fn equals(&self, _me: &Value, other: &Value) -> VResult<bool> {
        self.stored("Attempted to check equality of lazy values.")?
            .equals(other)
    }

    fn member(&self, _me: &Value, elem: &Value) -> VResult<bool> {
        self.stored("Attempted to check set membership of lazy values.")?
            .member(elem)
    }

    fn is_finite(&self, _me: &Value) -> VResult<bool> {
        self.stored("Attempted to check if a lazy value is a finite set.")?
            .is_finite()
    }

    fn size(&self, _me: &Value) -> VResult<i32> {
        self.stored("Attempted to compute size of lazy value.")?
            .size()
    }

    fn is_normalized(&self) -> bool {
        match self.get_value() {
            Some(value) => value.is_normalized(),
            None => panic!(
                "util.Assert$TLCRuntimeException: Error(TLC): Attempted to normalize lazy value."
            ),
        }
    }

    fn normalize(&self) -> VResult<()> {
        self.stored("Attempted to normalize lazy value.")?
            .normalize()
    }

    fn deep_normalize(&self) -> VResult<()> {
        Ok(())
    }

    fn is_defined(&self) -> bool {
        true
    }

    fn take_except(&self, _me: &Value, ex: &ValueExcept) -> VResult<Value> {
        self.stored("Attempted to apply EXCEPT construct to lazy value.")?
            .take_except(ex)
    }

    fn take_excepts(&self, _me: &Value, exs: &[ValueExcept]) -> VResult<Value> {
        self.stored("Attempted to apply EXCEPT construct to lazy value.")?
            .take_excepts(exs)
    }

    fn fingerprint(&self, _me: &Value, fp64: &Fp64, fp: u64) -> VResult<u64> {
        self.stored("Attempted to fingerprint a lazy value.")?
            .fingerprint(fp64, fp)
    }

    fn permute(&self, _me: &Value, perm: &MVPerm) -> VResult<Value> {
        self.stored("Attempted to apply permutation to lazy value.")?
            .permute(perm)
    }

    fn print(&self, _me: &Value, out: &mut String, offset: i32, swallow: bool) -> VResult<()> {
        match self.get_value() {
            Some(value) => value.print(out, offset, swallow),
            None => {
                out.push_str(&format!("<LAZY {}>", self.tool.node_text(self.expr)));
                Ok(())
            }
        }
    }
}
