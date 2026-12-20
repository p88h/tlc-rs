//! O valor preguiçoso: uma expressão e o contexto dela, avaliada só quando preciso e guardada se o nível permite (`LazyValue`).
//!
//! Derivado de `tlc2/value/impl/LazyValue.java` do TLA+ Tools, tag v1.7.4 (commit 5a47802b). Licença MIT do original: veja
//! NOTICE.

use std::any::Any;

use tla_sema::graph::Nid;
use tla_value::error::{fail, VResult};
use tla_value::kind;
use tla_value::{ExtKind, ExtValue, Fp64, MVPerm, Value, ValueExcept};

use crate::context::Context;
use crate::state::State;
use crate::tool::Tool;
use crate::values::lazy_cache::LazyCache;

/// `LazyValue`.
#[derive(Debug)]
pub struct LazyValue {
    pub expr: Nid,
    pub con: Context,
    /// Só para imprimir o `<LAZY expr>`.
    tool: Tool,
    uncachable: bool,
    s1_free: bool,
    cache: LazyCache,
}

impl LazyValue {
    /// `new LazyValue(expr, con, cachable, cm)`.
    pub fn new(tool: &Tool, expr: Nid, con: Context, cachable: bool) -> Value {
        let s1_free = tool.info(expr).is_some_and(|info| info.is_closed_pure());
        Value::ext(LazyValue {
            expr,
            con,
            tool: tool.clone(),
            uncachable: !cachable,
            s1_free,
            cache: LazyCache::default(),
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
    #[inline]
    pub fn is_uncachable(&self) -> bool {
        self.uncachable
    }

    #[inline]
    pub fn has_cached_value(&self) -> bool {
        self.cache.has_value()
    }

    #[inline]
    pub fn cached_for(&self, s0: &State, s1: Option<&State>, control: i32) -> Option<Value> {
        if self.uncachable {
            return None;
        }
        self.cache.get(s0, s1, control)
    }

    #[inline]
    pub fn lend_for(&self, s0: &State, s1: Option<&State>, control: i32) -> Option<&Value> {
        if self.uncachable || s1.is_none() {
            return None;
        }
        self.cache.lend(s0, s1, control)
    }

    pub fn store(&self, value: Value, s0: &State, s1: &State, control: i32) {
        assert!(
            !self.is_uncachable(),
            "AssertionError: valor preguiçoso que não se guarda"
        );
        self.cache
            .store(value, s0, (!self.s1_free).then_some(s1), control);
    }

    pub fn get_value(&self) -> Option<Value> {
        self.cache.value()
    }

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
