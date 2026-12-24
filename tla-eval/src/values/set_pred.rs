//! O conjunto definido por um filtro, `{x \in S : P(x)}` (`SetPredValue`), quando `S` não se reduz na hora: guarda o predicado e o contexto e filtra ao enumerar ou ao perguntar uma pertinência.
//!
//! Derivado de `tlc2/value/impl/SetPredValue.java` do TLA+ Tools, tag v1.7.4 (commit 5a47802b). Licença MIT do original: veja
//! NOTICE.

use std::any::Any;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tla_value::spin::Spin;

use tla_msg::slow::Watch;
use tla_sema::graph::Nid;
use tla_value::error::{catch_throwable, fail, rethrow, ErrorClass, VResult};
use tla_value::kind;
use tla_value::{Elements, ElementsSource, ExtKind, ExtValue, Fp64, MVPerm, Value, ValueExcept};

use crate::context::Context;
use crate::obj::Obj;
use crate::state::State;
use crate::tool::Tool;

/// As variáveis do filtro: uma (`x`) ou uma tupla (`<<x, y>>`).
#[derive(Debug, Clone)]
pub enum PredVars {
    One(Nid),
    Tuple(Vec<Nid>),
}

/// `SetPredValue`.
#[derive(Debug)]
pub struct SetPredValue {
    vars: PredVars,
    in_val: Spin<Value>,
    pred: Nid,
    site: Nid,
    tool: Tool,
    converted: AtomicBool,
    con: Context,
    state: State,
    pstate: Option<State>,
    control: i32,
}

impl SetPredValue {
    /// O `SetPredValue` que o valor é, se é.
    pub fn of(value: &Value) -> Option<&SetPredValue> {
        match value {
            Value::Ext(ext) => ext.cast::<SetPredValue>(),
            _ => None,
        }
    }

    /// `new SetPredValue(vars, inVal, pred, tool, con, s0, s1, control)`: copia os estados.
    pub fn new(
        tool: &Tool,
        vars: PredVars,
        in_val: Value,
        pred: Nid,
        site: Nid,
        con: Context,
        s0: &State,
        s1: Option<&State>,
        control: i32,
    ) -> Value {
        Value::ext(SetPredValue {
            vars,
            in_val: Spin::new(in_val),
            pred,
            site,
            tool: tool.clone(),
            converted: AtomicBool::new(false),
            con,
            state: s0.copy(),
            pstate: s1.map(State::copy),
            control,
        })
    }

    fn in_val(&self) -> Value {
        crate::lock::lock(&self.in_val).clone()
    }

    pub fn base_set(&self) -> Value {
        self.in_val()
    }

    pub fn pred_node(&self) -> Nid {
        self.pred
    }

    pub fn pred_context(&self) -> &Context {
        &self.con
    }

    /// O contexto do predicado para o elemento: liga a variável (ou as variáveis da tupla).
    fn bind_element(&self, elem: &Value) -> VResult<Context> {
        let mut con1 = self.con.clone();
        match &self.vars {
            PredVars::One(var) => con1.push(*var, Obj::Value(elem.clone())),
            PredVars::Tuple(ids) => match elem.to_tuple()? {
                Some(Value::Tuple(tuple)) if tuple.elems.len() == ids.len() => {
                    for (id, value) in ids.iter().zip(&tuple.elems) {
                        con1.push(*id, Obj::Value(value.clone()));
                    }
                }
                _ => {
                    return fail(format!(
                    "Attempted to check if the value:\n{}\nis an element of a set of {}-tuples.",
                    elem.ppr()?,
                    ids.len()
                ))
                }
            },
        }
        Ok(con1)
    }

    /// `toSetEnum()`: o conjunto enumerado, ou os elementos que satisfazem o predicado. A marca de
    /// normalizado é lida depois de enumerar.
    fn enumerated(&self, me: &Value) -> VResult<Value> {
        if self.converted.load(Ordering::Relaxed) {
            return Ok(self.in_val());
        }
        let mut elements = self.enumerate(me)?;
        let values = elements.collect_all(0)?;
        Ok(Value::set(values, self.in_val().is_normalized()))
    }

    fn enumerate(&self, _me: &Value) -> VResult<Elements> {
        if self.converted.load(Ordering::Relaxed) {
            return Ok(self
                .in_val()
                .elements()?
                .expect("um conjunto enumerado é enumerável"));
        }
        Ok(Elements::Lazy(Box::new(PredElements::new(self)?)))
    }

    /// `this.inVal = this.toSetEnum(); this.converted = true;`
    fn convert(&self, me: &Value) -> VResult<Value> {
        let set = self.enumerated(me)?;
        *crate::lock::lock(&self.in_val) = set.clone();
        self.converted.store(true, Ordering::Relaxed);
        Ok(set)
    }
}

impl ExtKind for SetPredValue {
    const KIND: u8 = kind::SETPREDVALUE;
}

impl ExtValue for SetPredValue {
    fn kind(&self) -> u8 {
        kind::SETPREDVALUE
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn compare_to(&self, me: &Value, other: &Value) -> VResult<i32> {
        self.convert(me)?.compare_to(other)
    }

    fn equals(&self, me: &Value, other: &Value) -> VResult<bool> {
        self.convert(me)?.equals(other)
    }

    fn member(&self, me: &Value, elem: &Value) -> VResult<bool> {
        if self.converted.load(Ordering::Relaxed) {
            return self.in_val().member(elem);
        }
        let outcome = (|| -> VResult<bool> {
            if self.in_val().member(elem)? {
                let con1 = self.bind_element(elem)?;
                let res = self.tool.eval(
                    self.pred,
                    &con1,
                    &self.state,
                    self.pstate.as_ref(),
                    self.control,
                )?;
                let Value::Bool(val) = res else {
                    return fail(format!(
                        "The evaluation of predicate {} yielded non-Boolean value.",
                        self.tool.node_text(self.pred)
                    ));
                };
                return Ok(val);
            }
            Ok(false)
        })();
        match outcome {
            Err(error) if error.class == ErrorClass::Eval => fail(format!(
                "Cannot decide if element:\n{}\n is element of:\n{}\nand satisfies the predicate {}",
                elem.ppr()?,
                self.in_val().ppr()?,
                self.tool.node_text(self.pred)
            )),
            other => {
                let _ = me;
                other
            }
        }
    }

    fn is_finite(&self, _me: &Value) -> VResult<bool> {
        if !self.in_val().is_finite()? {
            return fail(format!(
                "Attempted to check if expression of form {{x \\in S : p(x)}} is a finite set, but cannot check if S:\n{}\nis finite.",
                self.in_val().ppr()?
            ));
        }
        Ok(true)
    }

    fn size(&self, me: &Value) -> VResult<i32> {
        self.convert(me)?.size()
    }

    fn is_normalized(&self) -> bool {
        self.in_val().is_normalized()
    }

    fn normalize(&self) -> VResult<()> {
        self.in_val().normalize()
    }

    fn deep_normalize(&self) -> VResult<()> {
        self.in_val().deep_normalize()
    }

    fn is_defined(&self) -> bool {
        true
    }

    fn take_except(&self, me: &Value, ex: &ValueExcept) -> VResult<Value> {
        if ex.has_more() {
            return fail(format!(
                "Attempted to apply EXCEPT to the set {}.",
                me.ppr()?
            ));
        }
        Ok(ex.value.clone())
    }

    fn take_excepts(&self, me: &Value, exs: &[ValueExcept]) -> VResult<Value> {
        if !exs.is_empty() {
            return fail(format!(
                "Attempted to apply EXCEPT to the set {}.",
                me.ppr()?
            ));
        }
        Ok(me.clone())
    }

    fn fingerprint(&self, me: &Value, fp64: &Fp64, fp: u64) -> VResult<u64> {
        self.convert(me)?.fingerprint(fp64, fp)
    }

    fn permute(&self, me: &Value, perm: &MVPerm) -> VResult<Value> {
        self.convert(me)?.permute(perm)
    }

    fn print(&self, me: &Value, out: &mut String, offset: i32, swallow: bool) -> VResult<()> {
        let attempt = catch_throwable(|| {
            let set = self.enumerated(me)?;
            set.print(out, offset, swallow)
        });
        match attempt {
            Ok(()) => return Ok(()),
            Err(thrown) if !swallow => return rethrow(thrown),
            Err(_) => {}
        }
        out.push('{');
        match &self.vars {
            PredVars::One(var) => out.push_str(&self.tool.sema.name(*var)),
            PredVars::Tuple(ids) => {
                for (i, id) in ids.iter().enumerate() {
                    if i > 0 {
                        out.push_str(", ");
                    }
                    out.push_str(&self.tool.sema.name(*id));
                }
            }
        }
        out.push_str(&format!(" \\in {} : <expression ", self.in_val().text()?));
        out.push_str(&format!("{}> }}", self.tool.node_text(self.pred)));
        Ok(())
    }

    fn is_enumerable(&self) -> bool {
        true
    }

    fn elements(&self, me: &Value) -> VResult<Option<Elements>> {
        Ok(Some(self.enumerate(me)?))
    }

    fn to_set_enum(&self, me: &Value) -> VResult<Option<Value>> {
        Ok(Some(self.enumerated(me)?))
    }

    fn is_empty(&self, me: &Value) -> VResult<bool> {
        let mut elements = self.enumerate(me)?;
        Ok(elements.next_element()?.is_none())
    }
}

struct PredElements {
    inner: Elements,
    owner: Arc<PredEnv>,
    source: Value,
    watch: Watch,
    domain_cache: Option<crate::tool::pred_cache::PredCacheFrame>,
}

/// O que o enumerador precisa do filtro.
struct PredEnv {
    vars: PredVars,
    pred: Nid,
    site: Nid,
    tool: Tool,
    con: Context,
    state: State,
    pstate: Option<State>,
    control: i32,
}

impl std::fmt::Debug for PredElements {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("PredElements")
    }
}

impl PredElements {
    fn new(set: &SetPredValue) -> VResult<PredElements> {
        let in_val = set.in_val();
        if !in_val.is_enumerable() {
            return fail(format!(
                "Attempted to enumerate {{ x \\in S : p(x) }} when S:\n{}\nis not enumerable",
                in_val.ppr()?
            ));
        }
        Ok(PredElements {
            inner: in_val.elements()?.expect("enumerável"),
            source: in_val.clone(),
            watch: Watch::new("set filter"),
            domain_cache: Some(crate::tool::pred_cache::PredCacheFrame::new()),
            owner: Arc::new(PredEnv {
                vars: set.vars.clone(),
                pred: set.pred,
                site: set.site,
                tool: set.tool.clone(),
                con: set.con.clone(),
                state: set.state.clone(),
                pstate: set.pstate.clone(),
                control: set.control,
            }),
        })
    }
}

impl ElementsSource for PredElements {
    fn reset(&mut self) -> VResult<()> {
        if let Some(cache) = self.domain_cache.as_mut() {
            cache.clear();
        }
        self.inner.reset()
    }

    fn next_element(&mut self) -> VResult<Option<Value>> {
        let env = Arc::clone(&self.owner);
        let _cache_guard = crate::tool::pred_cache::PredCacheGuard::activate(
            &mut self.domain_cache,
            &env.state,
            env.pstate.as_ref(),
            env.control,
        );
        let mut con1 = Context::empty();
        while let Some(elem) = self.inner.next_element()? {
            self.watch.tick(
                || self.source.size_hint(),
                || env.tool.sema.location(env.site).to_string(),
            );
            match &env.vars {
                PredVars::One(var) => con1.rebind_top(*var, Obj::Value(elem.clone()), &env.con),
                PredVars::Tuple(ids) => match elem.to_tuple()? {
                    Some(Value::Tuple(tuple)) if tuple.elems.len() == ids.len() => {
                        let mut bound = env.con.clone();
                        for (id, value) in ids.iter().zip(&tuple.elems) {
                            bound.push(*id, Obj::Value(value.clone()));
                        }
                        con1 = bound;
                    }
                    _ => {
                        return fail(format!(
                            "Attempted to check if the value:\n{}\nis an element of a set of {}-tuples.",
                            elem.ppr()?,
                            ids.len()
                        ))
                    }
                },
            }
            let res = env.tool.eval(
                env.pred,
                &con1,
                &env.state,
                env.pstate.as_ref(),
                env.control,
            )?;
            let Value::Bool(keep) = res else {
                return fail(format!(
                    "Evaluating predicate {} yielded non-Boolean value.",
                    env.tool.node_text(env.pred)
                ));
            };
            if keep {
                return Ok(Some(elem));
            }
        }
        Ok(None)
    }
}
