//! A avaliação dos operadores de conjunto: `CHOOSE`, `\E`, `\A`, `CASE`, `\X`, `{a, b}`, `{e : x \in S}`, `[a : S]`, `[S -> T]`, `{x \in S : P}`, `SUBSET`, `UNION`, `\`, `\cap` e `\cup`.
//!
//! Derivado de `tlc2/tool/impl/Tool.java (evalAppl)` do TLA+ Tools, tag v1.7.4 (commit 5a47802b). Licença MIT do original: veja
//! NOTICE.

use tla_msg::ec;
use tla_msg::slow::Watch;
use tla_sema::graph::Nid;
use tla_value::error::{fail, fail_params, VResult};
use tla_value::set_enum::check_room;
use tla_value::Value;

use crate::callstack::set_source;
use crate::context::Context;
use crate::obj::Obj;
use crate::opcode::*;
use crate::state::State;
use crate::tool::ToolInner;

impl ToolInner {
    /// O valor booleano de uma avaliação, ou o erro "esperava um valor booleano".
    pub(super) fn expect_bool(&self, value: &Value, expr: Nid) -> VResult<bool> {
        match value {
            Value::Bool(flag) => Ok(*flag),
            _ => fail_params(
                ec::TLC_EXPECTED_VALUE,
                &["boolean".to_string(), self.node_text(expr)],
            ),
        }
    }

    pub(super) fn eval_set_op(
        &self,
        opcode: i32,
        expr: Nid,
        c: &Context,
        s0: &State,
        s1: Option<&State>,
        control: i32,
    ) -> VResult<Value> {
        if !crate::callstack::recording_threads() && !crate::coverage::enabled() {
            if let Some(lit) = self.info(expr).and_then(|info| info.literal.as_ref()) {
                return Ok(lit.clone());
            }
        }
        let appl = self.sema.op_appl(expr);
        let args = &appl.operands;
        match opcode {
            OPCODE_BC => {
                let pred = args[0];
                let in_expr = appl.ranges[0];
                let in_val = self.eval(in_expr, c, s0, s1, control)?;
                if !in_val.is_enumerable() {
                    return fail(format!(
                        "Attempted to compute the value of an expression of\nform CHOOSE x \\in S: P, but S was not enumerable.\n{}",
                        self.node_text(expr)
                    ));
                }
                in_val.normalize()?;
                let mut enum_set = in_val.elements_ordered(true)?.expect("enumerável");
                let bvars = &appl
                    .bounded_bound_symbols
                    .as_ref()
                    .expect("CHOOSE limitado")[0];
                let is_tuple = appl.tuple_ors.as_ref().expect("CHOOSE limitado")[0];
                if is_tuple {
                    let count = bvars.len();
                    while let Some(val) = enum_set.next_element()? {
                        let tv = match val.to_tuple()? {
                            Some(Value::Tuple(tv)) if tv.elems.len() == count => tv,
                            _ => {
                                return fail(format!(
                                    "Attempted to compute the value of an expression of form\nCHOOSE <<x1, ... , xN>> \\in S: P, but S was not a set\nof N-tuples.\n{}",
                                    self.node_text(expr)
                                ))
                            }
                        };
                        let mut c1 = c.clone();
                        for (var, elem) in bvars.iter().zip(&tv.elems) {
                            c1 = c1.cons(*var, Obj::Value(elem.clone()));
                        }
                        let bval = self.eval(pred, &c1, s0, s1, control)?;
                        if self.expect_bool(&bval, expr)? {
                            return Ok(val);
                        }
                    }
                } else {
                    let name = bvars[0];
                    while let Some(val) = enum_set.next_element()? {
                        let c1 = c.cons(name, Obj::Value(val.clone()));
                        let bval = self.eval(pred, &c1, s0, s1, control)?;
                        if self.expect_bool(&bval, expr)? {
                            return Ok(val);
                        }
                    }
                }
                fail(format!(
                    "Attempted to compute the value of an expression of form\nCHOOSE x \\in S: P, but no element of S satisfied P.\n{}",
                    self.node_text(expr)
                ))
            }
            OPCODE_BE => {
                let body = args[0];
                let mut watch = Watch::new("exists quantifier");
                if let Some(found) = self.for_each_range_value(expr, c, s0, s1, control, |c1| {
                    watch.tick(|| None, || self.sema.location(expr).to_string());
                    let bval = self.eval(body, c1, s0, s1, control)?;
                    self.expect_bool(&bval, expr)
                })? {
                    return Ok(Value::Bool(found));
                }
                let mut contexts = self.contexts(expr, c, s0, s1, control)?;
                while let Some(c1) = contexts.next_context()? {
                    watch.tick(|| None, || self.sema.location(expr).to_string());
                    let bval = self.eval(body, &c1, s0, s1, control)?;
                    if self.expect_bool(&bval, expr)? {
                        return Ok(Value::Bool(true));
                    }
                }
                Ok(Value::Bool(false))
            }
            OPCODE_BF => {
                let body = args[0];
                let mut watch = Watch::new("forall quantifier");
                if let Some(stopped) =
                    self.for_each_range_value(expr, c, s0, s1, control, |c1| {
                        watch.tick(|| None, || self.sema.location(expr).to_string());
                        let bval = self.eval(body, c1, s0, s1, control)?;
                        Ok(!self.expect_bool(&bval, expr)?)
                    })?
                {
                    return Ok(Value::Bool(!stopped));
                }
                let mut contexts = self.contexts(expr, c, s0, s1, control)?;
                while let Some(c1) = contexts.next_context()? {
                    watch.tick(|| None, || self.sema.location(expr).to_string());
                    let bval = self.eval(body, &c1, s0, s1, control)?;
                    if !self.expect_bool(&bval, expr)? {
                        return Ok(Value::Bool(false));
                    }
                }
                Ok(Value::Bool(true))
            }
            OPCODE_CASE => {
                let mut other: Option<Nid> = None;
                for pair_node in args {
                    let pair_args = &self.sema.op_appl(*pair_node).operands;
                    if pair_args[0].is_null() {
                        other = Some(pair_args[1]);
                    } else {
                        let bval = self.eval(pair_args[0], c, s0, s1, control)?;
                        let Value::Bool(flag) = bval else {
                            return fail(format!(
                                "A non-boolean expression ({}) was used as a condition of a CASE. {}",
                                bval.kind_string(),
                                self.node_text(pair_args[0])
                            ));
                        };
                        if flag {
                            return self.eval(pair_args[1], c, s0, s1, control);
                        }
                    }
                }
                let Some(other) = other else {
                    return fail(format!(
                        "Attempted to evaluate a CASE with no conditions true.\n{}",
                        self.node_text(expr)
                    ));
                };
                self.eval(other, c, s0, s1, control)
            }
            OPCODE_CP => {
                let mut sets = Vec::with_capacity(args.len());
                for arg in args {
                    sets.push(self.eval(*arg, c, s0, s1, control)?);
                }
                Ok(set_source(expr, Value::set_of_tuples(sets)))
            }
            OPCODE_SE => {
                let mut vals = Vec::with_capacity(args.len());
                for arg in args {
                    let value = self.eval(*arg, c, s0, s1, control)?;
                    check_room_with_capacity(vals.len(), args.len())?;
                    vals.push(value);
                }
                Ok(set_source(expr, Value::set(vals, false)))
            }
            OPCODE_SOA => {
                let mut vals = Vec::new();
                let body = args[0];
                let mut watch = Watch::new("set map");
                if self
                    .for_each_range_value(expr, c, s0, s1, control, |c1| {
                        watch.tick(|| None, || self.sema.location(expr).to_string());
                        let val = self.eval(body, c1, s0, s1, control)?;
                        check_room(vals.len())?;
                        vals.push(val);
                        Ok(false)
                    })?
                    .is_some()
                {
                    return Ok(set_source(expr, Value::set(vals, false)));
                }
                let mut contexts = self.contexts(expr, c, s0, s1, control)?;
                while let Some(c1) = contexts.next_context()? {
                    watch.tick(|| None, || self.sema.location(expr).to_string());
                    let val = self.eval(body, &c1, s0, s1, control)?;
                    check_room(vals.len())?;
                    vals.push(val);
                }
                Ok(set_source(expr, Value::set(vals, false)))
            }
            OPCODE_SOR => {
                let mut names = Vec::with_capacity(args.len());
                let mut vals = Vec::with_capacity(args.len());
                for pair_node in args {
                    let pair = &self.sema.op_appl(*pair_node).operands;
                    names.push(self.field_name_of(pair[0]));
                    vals.push(self.eval(pair[1], c, s0, s1, control)?);
                }
                Value::set_of_rcds(names, vals, false).map(|value| set_source(expr, value))
            }
            OPCODE_SOF => {
                let lhs = self.eval(args[0], c, s0, s1, control)?;
                let rhs = self.eval(args[1], c, s0, s1, control)?;
                Ok(set_source(expr, Value::set_of_fcns(lhs, rhs)))
            }
            OPCODE_SSO => self.eval_sso_op(expr, c, s0, s1, control),
            OPCODE_SUBSET => {
                let arg = self.eval(args[0], c, s0, s1, control)?;
                Ok(set_source(expr, Value::subset(arg)))
            }
            OPCODE_UNION => {
                let arg = self.eval(args[0], c, s0, s1, control)?;
                Value::union_of(arg).map(|value| set_source(expr, value))
            }
            OPCODE_SETDIFF => {
                let arg1_owned;
                let arg1 = match self.eval_borrowed(args[0], c, s0, s1, control)? {
                    Some(v) => v,
                    None => {
                        arg1_owned = self.eval(args[0], c, s0, s1, control)?;
                        &arg1_owned
                    }
                };
                if arg1.is_reducible()
                    && !crate::callstack::recording_threads()
                    && !crate::coverage::enabled()
                    && self
                        .info(args[1])
                        .is_some_and(|info| info.opcode() == OPCODE_SE)
                {
                    let rhs_ops = &self.sema.op_appl(args[1]).operands;
                    if rhs_ops.len() == 1 {
                        let elem_owned;
                        let elem = match self.eval_borrowed(rhs_ops[0], c, s0, s1, control)? {
                            Some(v) => v,
                            None => {
                                elem_owned = self.eval(rhs_ops[0], c, s0, s1, control)?;
                                &elem_owned
                            }
                        };
                        return arg1
                            .reducible_diff_singleton(elem)
                            .map(|value| set_source(expr, value));
                    }
                }
                let arg2_owned;
                let arg2 = match self.eval_borrowed(args[1], c, s0, s1, control)? {
                    Some(v) => v,
                    None => {
                        arg2_owned = self.eval(args[1], c, s0, s1, control)?;
                        &arg2_owned
                    }
                };
                if arg1.is_reducible() {
                    return arg1
                        .reducible_diff(arg2)
                        .map(|value| set_source(expr, value));
                }
                Ok(set_source(expr, Value::diff(arg1.clone(), arg2.clone())))
            }
            OPCODE_CAP => {
                let arg1_owned;
                let arg1 = match self.eval_borrowed(args[0], c, s0, s1, control)? {
                    Some(v) => v,
                    None => {
                        arg1_owned = self.eval(args[0], c, s0, s1, control)?;
                        &arg1_owned
                    }
                };
                let arg2_owned;
                let arg2 = match self.eval_borrowed(args[1], c, s0, s1, control)? {
                    Some(v) => v,
                    None => {
                        arg2_owned = self.eval(args[1], c, s0, s1, control)?;
                        &arg2_owned
                    }
                };
                if arg1.is_reducible() {
                    return arg1
                        .reducible_cap(arg2)
                        .map(|value| set_source(expr, value));
                }
                if arg2.is_reducible() {
                    return arg2
                        .reducible_cap(arg1)
                        .map(|value| set_source(expr, value));
                }
                Ok(set_source(expr, Value::cap(arg1.clone(), arg2.clone())))
            }
            OPCODE_CUP => {
                let arg1_owned;
                let arg1 = match self.eval_borrowed(args[0], c, s0, s1, control)? {
                    Some(v) => v,
                    None => {
                        arg1_owned = self.eval(args[0], c, s0, s1, control)?;
                        &arg1_owned
                    }
                };
                if arg1.is_reducible()
                    && !crate::callstack::recording_threads()
                    && !crate::coverage::enabled()
                    && self
                        .info(args[1])
                        .is_some_and(|info| info.opcode() == OPCODE_SE)
                {
                    let rhs_ops = &self.sema.op_appl(args[1]).operands;
                    if rhs_ops.len() == 1 {
                        let elem_owned;
                        let elem = match self.eval_borrowed(rhs_ops[0], c, s0, s1, control)? {
                            Some(v) => v,
                            None => {
                                elem_owned = self.eval(rhs_ops[0], c, s0, s1, control)?;
                                &elem_owned
                            }
                        };
                        return arg1
                            .reducible_cup_singleton(elem)
                            .map(|value| set_source(expr, value));
                    }
                }
                let arg2_owned;
                let arg2 = match self.eval_borrowed(args[1], c, s0, s1, control)? {
                    Some(v) => v,
                    None => {
                        arg2_owned = self.eval(args[1], c, s0, s1, control)?;
                        &arg2_owned
                    }
                };
                if arg1.is_reducible() {
                    return arg1
                        .reducible_cup(arg2)
                        .map(|value| set_source(expr, value));
                }
                if arg2.is_reducible() {
                    return arg2
                        .reducible_cup(arg1)
                        .map(|value| set_source(expr, value));
                }
                Ok(set_source(expr, Value::cup(arg1.clone(), arg2.clone())))
            }
            _ => unreachable!("o despachante só manda operadores de conjunto"),
        }
    }
}

/// `ValueVec.addElement` num vetor de capacidade inicial `capacity` (`new ValueVec(n)`).
fn check_room_with_capacity(len: usize, capacity: usize) -> VResult<()> {
    tla_value::set_enum::check_room_in(len, capacity)
}
