use tla_msg::slow::Watch;
use tla_sema::ast::OP_APPL_KIND;
use tla_sema::graph::Nid;
use tla_value::error::{fail, VResult};
use tla_value::set_enum::check_room;
use tla_value::Value;

use crate::callstack::set_source;
use crate::context::Context;
use crate::obj::Obj;
use crate::opcode::OPCODE_SSO;
use crate::state::State;
use crate::tool::ToolInner;
use crate::values::{PredVars, SetPredValue};

impl ToolInner {
    pub(super) fn eval_sso_op(
        &self,
        expr: Nid,
        c: &Context,
        s0: &State,
        s1: Option<&State>,
        control: i32,
    ) -> VResult<Value> {
        let appl = self.sema.op_appl(expr);
        let pred = appl.operands[0];
        let in_expr = appl.ranges[0];
        let is_tuple = appl.tuple_ors.as_ref().expect("filtro limitado")[0];
        let bvars = &appl
            .bounded_bound_symbols
            .as_ref()
            .expect("filtro limitado")[0];
        let in_owned;
        let in_val = match self.eval_borrowed(in_expr, c, s0, s1, control)? {
            Some(v) => v,
            None => {
                in_owned = self.eval(in_expr, c, s0, s1, control)?;
                &in_owned
            }
        };
        if in_val.is_reducible() {
            if !is_tuple {
                return self
                    .eval_sso_single_reducible(expr, pred, bvars[0], in_val, c, s0, s1, control)
                    .map(|value| set_source(expr, value));
            }
            let mut vals = Vec::new();
            let mut enum_set = in_val.elements()?.expect("enumerável");
            let mut watch = Watch::new("set filter");
            while let Some(elem) = enum_set.next_element()? {
                watch.tick(
                    || in_val.size_hint(),
                    || self.sema.location(expr).to_string(),
                );
                let mut c1 = c.clone();
                let Value::Tuple(tuple) = &elem else {
                    panic!("ClassCastException: o elemento não é uma tupla");
                };
                for (i, var) in bvars.iter().enumerate() {
                    let Some(value) = tuple.elems.get(i) else {
                        panic!(
                            "ArrayIndexOutOfBoundsException: Index {i} out of bounds for length {}",
                            tuple.elems.len()
                        );
                    };
                    c1 = c1.cons(*var, Obj::Value(value.clone()));
                }
                if self.eval_sso_pred(pred, &c1, s0, s1, control)? {
                    check_room(vals.len())?;
                    vals.push(elem);
                }
            }
            return Ok(set_source(expr, Value::set(vals, in_val.is_normalized())));
        }
        let vars = if is_tuple {
            PredVars::Tuple(bvars.clone())
        } else {
            PredVars::One(bvars[0])
        };
        Ok(set_source(
            expr,
            SetPredValue::new(
                &self.handle(),
                vars,
                in_val.clone(),
                pred,
                expr,
                c.clone(),
                s0,
                s1,
                control,
            ),
        ))
    }

    #[inline]
    fn eval_sso_pred(
        &self,
        pred: Nid,
        c1: &Context,
        s0: &State,
        s1: Option<&State>,
        control: i32,
    ) -> VResult<bool> {
        let bval = self.eval(pred, c1, s0, s1, control)?;
        match bval {
            Value::Bool(keep) => Ok(keep),
            _ => fail(format!(
                "Attempted to evaluate an expression of form {{x \\in S : P(x)}} when P was {}.\n{}",
                bval.kind_string(),
                self.node_text(pred)
            )),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn eval_sso_single_reducible(
        &self,
        expr: Nid,
        pred: Nid,
        var: Nid,
        in_val: &Value,
        c: &Context,
        s0: &State,
        s1: Option<&State>,
        control: i32,
    ) -> VResult<Value> {
        let mut vals = Vec::new();
        let mut watch = Watch::new("set filter");
        let mut c1 = Context::empty();
        match in_val {
            Value::Set(set) => {
                in_val.normalize()?;
                let elems = set.normalized_elems()?;
                for elem in elems {
                    if matches!(elem, Value::Null) {
                        break;
                    }
                    watch.tick(
                        || in_val.size_hint(),
                        || self.sema.location(expr).to_string(),
                    );
                    c1.rebind_top(var, Obj::Value(elem.clone()), c);
                    if self.eval_sso_pred(pred, &c1, s0, s1, control)? {
                        check_room(vals.len())?;
                        vals.push(elem.clone());
                    }
                }
            }
            Value::Interval(intv) => {
                for v in intv.low..=intv.high {
                    watch.tick(
                        || in_val.size_hint(),
                        || self.sema.location(expr).to_string(),
                    );
                    let val = Value::Int(v);
                    c1.rebind_top(var, Obj::Value(val.clone()), c);
                    if self.eval_sso_pred(pred, &c1, s0, s1, control)? {
                        check_room(vals.len())?;
                        vals.push(val);
                    }
                }
            }
            _ => unreachable!("conferido por is_reducible"),
        }
        Ok(Value::set(vals, true))
    }

    pub(super) fn try_eval_cardinality_sso(
        &self,
        method_val: &Value,
        expr: Nid,
        c: &Context,
        s0: &State,
        s1: Option<&State>,
        control: i32,
    ) -> VResult<Option<Value>> {
        if crate::callstack::recording_threads()
            || crate::coverage::enabled()
            || crate::tool::ir_stats::enabled()
        {
            return Ok(None);
        }
        let Some(info) = self.info(expr) else {
            return Ok(None);
        };
        if info.kind != OP_APPL_KIND || info.opcode() != OPCODE_SSO || info.literal.is_some() {
            return Ok(None);
        }
        let appl = self.sema.op_appl(expr);
        let is_tuple = appl.tuple_ors.as_ref().expect("filtro limitado")[0];
        if is_tuple {
            return Ok(None);
        }
        let var = appl
            .bounded_bound_symbols
            .as_ref()
            .expect("filtro limitado")[0][0];
        let pred = appl.operands[0];
        let in_expr = appl.ranges[0];
        if let Some(in_val) = self.eval_borrowed(in_expr, c, s0, s1, control)? {
            if !in_val.is_reducible() {
                return Ok(None);
            }
            let count = self.count_sso_reducible(expr, pred, var, in_val, c, s0, s1, control)?;
            return Ok(Some(Value::Int(count)));
        }
        let in_val = self.eval(in_expr, c, s0, s1, control)?;
        if in_val.is_reducible() {
            let count = self.count_sso_reducible(expr, pred, var, &in_val, c, s0, s1, control)?;
            return Ok(Some(Value::Int(count)));
        }
        let set_pred = SetPredValue::new(
            &self.handle(),
            PredVars::One(var),
            in_val,
            pred,
            expr,
            c.clone(),
            s0,
            s1,
            control,
        );
        method_val
            .apply_args_with(std::slice::from_ref(&set_pred), control)
            .map(Some)
    }

    #[allow(clippy::too_many_arguments)]
    fn count_sso_reducible(
        &self,
        expr: Nid,
        pred: Nid,
        var: Nid,
        in_val: &Value,
        c: &Context,
        s0: &State,
        s1: Option<&State>,
        control: i32,
    ) -> VResult<i32> {
        let mut count = 0usize;
        let mut watch = Watch::new("set filter");
        let mut c1 = Context::empty();
        match in_val {
            Value::Set(set) => {
                in_val.normalize()?;
                let elems = set.normalized_elems()?;
                for elem in elems {
                    if matches!(elem, Value::Null) {
                        break;
                    }
                    watch.tick(
                        || in_val.size_hint(),
                        || self.sema.location(expr).to_string(),
                    );
                    c1.rebind_top(var, Obj::Value(elem.clone()), c);
                    if self.eval_sso_pred(pred, &c1, s0, s1, control)? {
                        check_room(count)?;
                        count += 1;
                    }
                }
            }
            Value::Interval(intv) => {
                for v in intv.low..=intv.high {
                    watch.tick(
                        || in_val.size_hint(),
                        || self.sema.location(expr).to_string(),
                    );
                    c1.rebind_top(var, Obj::Value(Value::Int(v)), c);
                    if self.eval_sso_pred(pred, &c1, s0, s1, control)? {
                        check_room(count)?;
                        count += 1;
                    }
                }
            }
            _ => unreachable!("conferido por is_reducible"),
        }
        Ok(count as i32)
    }
}
