//! A função definida por uma expressão, `[x \in S |-> e]` (`FcnLambdaValue`): os parâmetros, o corpo, o contexto e os estados da avaliação, com a conversão para função enumerada guardada.
//!
//! Derivado de `tlc2/value/impl/FcnLambdaValue.java` do TLA+ Tools, tag v1.7.4 (commit 5a47802b). Licença MIT do original: veja
//! NOTICE.

use crate::lock::lock;
use std::any::Any;
use std::sync::atomic::{AtomicI32, AtomicU32, Ordering};
use std::sync::Arc;
use tla_value::spin::Spin;

use tla_sema::graph::Nid;
use tla_value::error::{catch_throwable, fail, VResult};
use tla_value::kind;
use tla_value::{ExtKind, ExtValue, Fp64, MVPerm, Value, ValueExcept};

use crate::context::Context;
use crate::obj::Obj;
use crate::opcode::eval_control;
use crate::state::State;
use crate::tool::Tool;
use crate::values::fcn_params::FcnParams;

/// `FcnLambdaValue`.
#[derive(Debug)]
pub struct FcnLambdaValue {
    pub params: Arc<FcnParams>,
    pub body: Nid,
    pub(super) excepts: Option<Vec<ValueExcept>>,
    pub(super) tool: Tool,
    pub(super) con: Context,
    pub(super) state: State,
    pub(super) pstate: Option<State>,
    pub(super) control: AtomicI32,
    pub(super) fcn_rcd: Spin<Option<Value>>,
    rec_name: AtomicU32,
}

impl FcnLambdaValue {
    /// `new FcnLambdaValue(params, body, tool, c, s0, s1, control)`: copia os estados.
    pub fn new(
        tool: &Tool,
        params: FcnParams,
        body: Nid,
        con: Context,
        s0: &State,
        s1: Option<&State>,
        control: i32,
    ) -> Value {
        Value::ext(FcnLambdaValue {
            params: Arc::new(params),
            body,
            excepts: None,
            tool: tool.clone(),
            con,
            state: s0.copy(),
            pstate: s1.map(State::copy),
            control: AtomicI32::new(control),
            fcn_rcd: Spin::new(None),
            rec_name: AtomicU32::new(Nid::NULL.0),
        })
    }

    /// `new FcnLambdaValue(fcn)`: a cópia, que compartilha os estados e a função enumerada.
    fn copy_with(&self, excepts: Option<Vec<ValueExcept>>) -> Value {
        self.copy_of(excepts, self.cached_rcd())
    }

    fn copy_of(&self, excepts: Option<Vec<ValueExcept>>, fcn_rcd: Option<Value>) -> Value {
        Value::ext(FcnLambdaValue {
            params: Arc::clone(&self.params),
            body: self.body,
            excepts,
            tool: self.tool.clone(),
            con: self.con.clone(),
            state: self.state.clone(),
            pstate: self.pstate.clone(),
            control: AtomicI32::new(self.control()),
            fcn_rcd: Spin::new(fcn_rcd),
            rec_name: AtomicU32::new(self.rec_name.load(Ordering::Relaxed)),
        })
    }

    /// O `FcnLambdaValue` que o valor é, se é.
    pub fn of(value: &Value) -> Option<&FcnLambdaValue> {
        match value {
            Value::Ext(ext) => ext.cast::<FcnLambdaValue>(),
            _ => None,
        }
    }

    /// `makeRecursive(fname)`: a função enxerga a si mesma e fica preguiçosa.
    pub fn make_recursive(&self, fname: Nid) {
        self.rec_name.store(fname.0, Ordering::Relaxed);
        self.control.store(
            eval_control::set_keep_lazy(self.control()),
            Ordering::Relaxed,
        );
    }

    /// `fcnRcd`: a função enumerada, se já foi calculada.
    pub fn cached_rcd(&self) -> Option<Value> {
        lock(&self.fcn_rcd).clone()
    }

    pub fn body_con(&self, me: Option<&Value>) -> Context {
        let name = Nid(self.rec_name.load(Ordering::Relaxed));
        if name.is_null() {
            return self.con.clone();
        }
        let original = match me {
            Some(me) if self.excepts.is_none() => me.clone(),
            _ => self.copy_of(None, None),
        };
        self.con.cons(name, Obj::Value(original))
    }

    /// O valor de `control`, que a avaliação lê a cada aplicação.
    pub fn control(&self) -> i32 {
        self.control.load(Ordering::Relaxed)
    }

    pub(super) fn text(&self, me: &Value) -> VResult<String> {
        me.ppr()
    }
}

impl ExtKind for FcnLambdaValue {
    const KIND: u8 = kind::FCNLAMBDAVALUE;
}

impl ExtValue for FcnLambdaValue {
    fn deep_copy(&self, _me: &Value) -> VResult<Value> {
        let copy = self.copy_with(self.excepts.clone());
        if let Some(stored) = self.cached_rcd() {
            let copied = stored.deep_copy()?;
            if let Some(lambda) = FcnLambdaValue::of(&copy) {
                *lock(&lambda.fcn_rcd) = Some(copied);
            }
        }
        Ok(copy)
    }

    fn kind(&self) -> u8 {
        kind::FCNLAMBDAVALUE
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn compare_to(&self, _me: &Value, other: &Value) -> VResult<i32> {
        self.to_fcn_rcd_value()?.compare_to(other)
    }

    fn equals(&self, _me: &Value, other: &Value) -> VResult<bool> {
        self.to_fcn_rcd_value()?.equals(other)
    }

    fn member(&self, me: &Value, elem: &Value) -> VResult<bool> {
        fail(format!(
            "Attempted to check if the value:\n{}\nis an element of the function {}",
            elem.ppr()?,
            me.ppr()?
        ))
    }

    fn is_finite(&self, me: &Value) -> VResult<bool> {
        fail(format!(
            "Attempted to check if the function:\n{}\nis a finite set.",
            me.ppr()?
        ))
    }

    fn size(&self, _me: &Value) -> VResult<i32> {
        match self.cached_rcd() {
            None => self.params.size(&self.tool),
            Some(rcd) => rcd.size(),
        }
    }

    fn is_normalized(&self) -> bool {
        match self.cached_rcd() {
            None => false,
            Some(rcd) => rcd.is_normalized(),
        }
    }

    fn normalize(&self) -> VResult<()> {
        match self.cached_rcd() {
            Some(rcd) => rcd.normalize(),
            None => Ok(()),
        }
    }

    fn deep_normalize(&self) -> VResult<()> {
        match self.cached_rcd() {
            None => {
                if let Some(excepts) = &self.excepts {
                    for ex in excepts {
                        ex.value.deep_normalize()?;
                        for step in &ex.path {
                            step.deep_normalize()?;
                        }
                    }
                }
                for domain in &self.params.domains {
                    domain.deep_normalize()?;
                }
                Ok(())
            }
            Some(rcd) => rcd.deep_normalize(),
        }
    }

    fn is_defined(&self) -> bool {
        true
    }

    fn take_except(&self, _me: &Value, ex: &ValueExcept) -> VResult<Value> {
        if ex.index() >= ex.path.len() {
            return Ok(ex.value.clone());
        }
        if let Some(rcd) = self.cached_rcd() {
            return rcd.take_except(ex);
        }
        let mut excepts = self.excepts.clone().unwrap_or_default();
        excepts.push(ex.clone());
        Ok(self.copy_with(Some(excepts)))
    }

    fn take_excepts(&self, me: &Value, exs: &[ValueExcept]) -> VResult<Value> {
        if let Some(rcd) = self.cached_rcd() {
            return rcd.take_excepts(exs);
        }
        let _ = me;
        let mut excepts = self.excepts.clone();
        if !exs.is_empty() {
            let mut i = exs.len() as isize - 1;
            while i >= 0 {
                if exs[i as usize].index() >= exs[i as usize].path.len() {
                    break;
                }
                i -= 1;
            }
            if i >= 0 {
                excepts = Some(exs[(i as usize + 1)..].to_vec());
            } else {
                let mut all = self.excepts.clone().unwrap_or_default();
                all.extend(exs.iter().cloned());
                excepts = Some(all);
            }
        }
        Ok(self.copy_with(excepts))
    }

    fn fingerprint(&self, _me: &Value, fp64: &Fp64, fp: u64) -> VResult<u64> {
        self.to_fcn_rcd_value()?.fingerprint(fp64, fp)
    }

    fn permute(&self, _me: &Value, perm: &MVPerm) -> VResult<Value> {
        self.to_fcn_rcd_value()?.permute(perm)
    }

    fn print(&self, _me: &Value, out: &mut String, offset: i32, _swallow: bool) -> VResult<()> {
        // TLCGlobals.expand: tenta a função enumerada, e se falha imprime a forma preguiçosa
        let attempt = catch_throwable(|| {
            let rcd = self.to_fcn_rcd_value()?;
            rcd.print(out, offset, true)
        });
        if attempt.is_ok() {
            return Ok(());
        }
        out.push_str(&format!("[{}", self.params.text(&self.tool)?));
        out.push_str(&format!(
            " |-> <expression {}>]",
            self.tool.node_text(self.body)
        ));
        Ok(())
    }

    fn to_tuple(&self, me: &Value) -> VResult<Option<Value>> {
        if self.params.length() != 1 {
            return Ok(None);
        }
        let dom = self.params.domains[0].clone();
        let var = self.params.formals[0][0];
        let base = self.body_con(Some(me));
        let eval = |c1: Context| -> VResult<Value> {
            self.tool.eval(
                self.body,
                &c1,
                &self.state,
                self.pstate.as_ref(),
                self.control(),
            )
        };
        if let Value::Interval(intv) = &dom {
            if intv.low != 1 {
                return Ok(None);
            }
            let mut elems = Vec::with_capacity(intv.high.max(0) as usize);
            for i in 1..=intv.high {
                let c1 = base.cons(var, Obj::Value(Value::Int(i)));
                elems.push(eval(c1)?);
            }
            return Ok(Some(Value::tuple(elems)));
        }
        let Some(Value::Set(set)) = dom.to_set_enum()? else {
            return fail(
                "To convert a function of form [x \\in S |-> f(x)] to a tuple, the set S must be enumerable.",
            );
        };
        set.normalize()?;
        let len = set.raw_len();
        let mut elems = Vec::with_capacity(len);
        for i in 0..len {
            let arg = set.raw_at(i);
            match &arg {
                Value::Int(n) if *n == i as i32 + 1 => {}
                _ => return Ok(None),
            }
            let c1 = base.cons(var, Obj::Value(arg));
            elems.push(eval(c1)?);
        }
        Ok(Some(Value::tuple(elems)))
    }

    fn to_rcd(&self, _me: &Value) -> VResult<Option<Value>> {
        let Value::Fcn(fcn) = self.to_fcn_rcd_value()? else {
            return Ok(None);
        };
        if !fcn.has_domain_list() {
            return Ok(None);
        }
        fcn.normalize()?;
        let mut names = Vec::with_capacity(fcn.domain_len());
        for i in 0..fcn.domain_len() {
            match fcn.domain_at(i) {
                Value::Str(tok) => names.push(tok),
                _ => return Ok(None),
            }
        }
        let values = lock(&fcn.values).clone();
        Ok(Some(Value::record(names, values, fcn.is_normalized())))
    }

    fn to_fcn_rcd(&self, _me: &Value) -> VResult<Option<Value>> {
        Ok(Some(self.to_fcn_rcd_value()?))
    }

    fn cached_fcn_rcd(&self) -> Option<Value> {
        self.cached_rcd()
    }

    fn applicable(&self) -> bool {
        true
    }

    fn apply(&self, me: &Value, arg: &Value, control: i32) -> Option<VResult<Value>> {
        Some(self.apply_arg(me, arg, control))
    }

    fn apply_args(&self, me: &Value, args: &[Value], control: i32) -> Option<VResult<Value>> {
        Some(self.apply_arg(me, &Value::tuple(args.to_vec()), control))
    }

    fn select(&self, me: &Value, arg: &Value) -> Option<VResult<Option<Value>>> {
        Some(self.select_arg(me, arg))
    }

    fn get_domain(&self, _me: &Value) -> Option<VResult<Value>> {
        Some(self.domain_value())
    }
}

impl FcnLambdaValue {
    /// `select(arg)`.
    fn select_arg(&self, me: &Value, arg: &Value) -> VResult<Option<Value>> {
        if let Some(rcd) = self.cached_rcd() {
            return rcd.select_one(arg);
        }
        let (found, pending) = self.find_excepts(arg)?;
        let res = match found {
            Some(res) => res,
            None => match self.bind_args(me, arg, false)? {
                Some(c1) => self.tool.eval(
                    self.body,
                    &c1,
                    &self.state,
                    self.pstate.as_ref(),
                    self.control(),
                )?,
                None => return Ok(None),
            },
        };
        Ok(Some(Self::finish_excepts(res, pending)?))
    }

    /// `getDomain()`.
    fn domain_value(&self) -> VResult<Value> {
        if let Some(rcd) = self.cached_rcd() {
            return rcd.get_domain();
        }
        let len = self.params.length();
        if len == 1 {
            return Ok(self.params.domains[0].clone());
        }
        let mut sets = Vec::with_capacity(len);
        for (i, formal) in self.params.formals.iter().enumerate() {
            let domain = self.params.domains[i].clone();
            if self.params.is_tuples[i] {
                sets.push(domain);
            } else {
                for _ in formal {
                    sets.push(domain.clone());
                }
            }
        }
        Ok(Value::set_of_tuples(sets))
    }
}
