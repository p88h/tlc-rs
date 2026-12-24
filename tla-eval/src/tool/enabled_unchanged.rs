use crate::tool::strict_cond::strict_mask_in;
use tla_msg::ec;
use tla_sema::ast::USER_DEFINED_OP_KIND;
use tla_sema::graph::{Data, Nid};
use tla_value::error::{fail, fail_params, VResult};
use tla_value::Value;

use crate::action::item_kind;
use crate::context::Context;
use crate::obj::Obj;
use crate::opcode::*;
use crate::state::{State, StateFun};
use crate::tool::eager_args::fully_assigned;
use crate::tool::enabled::EnabledActs;
use crate::tool::ToolInner;
use crate::values::{FcnLambdaValue, LazyValue};

impl ToolInner {
    pub(super) fn enabled_let(
        &self,
        pred: Nid,
        acts: EnabledActs<'_>,
        c: &Context,
        s0: &State,
        s1: &StateFun,
    ) -> VResult<Option<StateFun>> {
        let Data::LetIn(let_in) = &self.sema.node(pred).data else {
            unreachable!("LetInNode")
        };
        if fully_assigned(s0)
            && !crate::callstack::recording_threads()
            && !crate::coverage::enabled()
            && !self.ext_mode()
        {
            if let Some(info) = self.info(pred) {
                let strict =
                    strict_mask_in(info.strict_if_concrete.as_deref(), info.let_strict_mask, c);
                if let Some(plan) = info.let_plan {
                    if plan.all_zero_arg_pure {
                        let s1_state = State::Fun(s1.clone());
                        let mut c1 = c.clone();
                        if plan.prefix_len > 0 {
                            if strict != 0 {
                                self.bind_let_mask(
                                    &let_in.op_defs,
                                    strict,
                                    strict,
                                    0,
                                    &mut c1,
                                    s0,
                                    Some(&s1_state),
                                    eval_control::ENABLED,
                                )?;
                            }
                            let body_args = &self.sema.op_appl(let_in.body).operands;
                            let prefix = plan.prefix_len as usize;
                            let rem_mask = info.let_pure_mask & !strict;
                            for &guard_node in body_args.iter().take(prefix) {
                                let bval = self.eval_bool_fast(
                                    guard_node,
                                    &c1,
                                    s0,
                                    Some(&s1_state),
                                    eval_control::ENABLED,
                                )?;
                                match bval {
                                    Value::Bool(true) => {}
                                    Value::Bool(false) => return Ok(None),
                                    _ => {
                                        return fail_params(
                                            ec::TLC_EXPECTED_EXPRESSION_IN_COMPUTING,
                                            &[
                                                "ENABLED".to_string(),
                                                "boolean".to_string(),
                                                bval.text()?,
                                                self.node_text(guard_node),
                                            ],
                                        );
                                    }
                                }
                            }
                            if prefix == body_args.len() {
                                return self.enabled_acts(acts, s0, s1);
                            }
                            if rem_mask != 0 {
                                self.bind_let_mask(
                                    &let_in.op_defs,
                                    rem_mask,
                                    plan.post_strict_mask,
                                    plan.skip_lazy_mask,
                                    &mut c1,
                                    s0,
                                    Some(&s1_state),
                                    eval_control::ENABLED,
                                )?;
                            }
                            if prefix + 1 == body_args.len() {
                                return self.enabled_node(body_args[prefix], acts, &c1, s0, s1);
                            }
                            let acts1 = EnabledActs::Slice {
                                preds: &body_args[prefix + 1..],
                                con: &c1,
                                kind: 1,
                                next: &acts,
                            };
                            return self.enabled_node(body_args[prefix], acts1, &c1, s0, s1);
                        }
                        self.bind_let_mask(
                            &let_in.op_defs,
                            info.let_pure_mask,
                            strict,
                            plan.skip_lazy_mask,
                            &mut c1,
                            s0,
                            Some(&s1_state),
                            eval_control::ENABLED,
                        )?;
                        return self.enabled_node(let_in.body, acts, &c1, s0, s1);
                    }
                }
            }
        }
        let mut c1 = c.clone();
        for op_def in &let_in.op_defs {
            if self.sema.kind(*op_def) == USER_DEFINED_OP_KIND && self.sema.arity(*op_def) == 0 {
                let body = self.sema.op_def(*op_def).body;
                let rhs = LazyValue::new(&self.handle(), body, c1.clone(), true);
                c1.push(*op_def, Obj::Value(rhs));
            }
        }
        self.enabled_node(let_in.body, acts, &c1, s0, s1)
    }

    pub(super) fn enabled_be(
        &self,
        pred: Nid,
        body: Nid,
        acts: EnabledActs<'_>,
        c: &Context,
        s0: &State,
        s1: &StateFun,
    ) -> VResult<Option<StateFun>> {
        let s1_state = State::Fun(s1.clone());
        if let Some(plan) =
            self.prepare_range_plan(pred, c, s0, Some(&s1_state), eval_control::ENABLED)?
        {
            let mut found = None;
            plan.for_each(c, |c1| {
                if let Some(s2) = self.enabled_node(body, acts, c1, s0, s1)? {
                    found = Some(s2);
                    return Ok(true);
                }
                Ok(false)
            })?;
            return Ok(found);
        }
        let mut contexts = self.contexts(pred, c, s0, Some(&s1_state), eval_control::ENABLED)?;
        while let Some(c1) = contexts.next_context()? {
            if let Some(s2) = self.enabled_node(body, acts, &c1, s0, s1)? {
                return Ok(Some(s2));
            }
        }
        Ok(None)
    }

    pub(super) fn enabled_fa(
        &self,
        pred: Nid,
        args: &[Nid],
        acts: EnabledActs<'_>,
        c: &Context,
        s0: &State,
        s1: &StateFun,
    ) -> VResult<Option<StateFun>> {
        let s1_state = State::Fun(s1.clone());
        if let Some((body, c1)) =
            self.try_direct_fcn_context(args, c, s0, Some(&s1_state), eval_control::ENABLED)?
        {
            return self.enabled_node(body, acts, &c1, s0, s1);
        }
        let mut fval = self.eval(
            args[0],
            c,
            s0,
            Some(&s1_state),
            eval_control::set_keep_lazy(eval_control::ENABLED),
        )?;
        if let Some(fcn) = FcnLambdaValue::of(&fval) {
            match fcn.cached_rcd() {
                None => {
                    let c1 = self.get_fcn_context(
                        fcn,
                        &fval,
                        args,
                        c,
                        s0,
                        Some(&s1_state),
                        eval_control::ENABLED,
                    )?;
                    return self.enabled_node(fcn.body, acts, &c1, s0, s1);
                }
                Some(rcd) => fval = rcd,
            }
        }
        if fval.is_applicable() {
            let arg_val = self.eval(args[1], c, s0, Some(&s1_state), eval_control::ENABLED)?;
            let bval = fval.apply_with(&arg_val, eval_control::ENABLED)?;
            let Value::Bool(flag) = bval else {
                return fail_params(
                    ec::TLC_EXPECTED_EXPRESSION_IN_COMPUTING2,
                    &[
                        "ENABLED".to_string(),
                        "boolean".to_string(),
                        self.node_text(pred),
                    ],
                );
            };
            if !flag {
                return Ok(None);
            }
        } else {
            return fail(format!(
                "In computing ENABLED, a non-function ({}) was applied as a function.\n{}",
                fval.kind_string(),
                self.node_text(pred)
            ));
        }
        self.enabled_acts(acts, s0, s1)
    }

    pub(super) fn enabled_bool_fallback(
        &self,
        pred: Nid,
        acts: EnabledActs<'_>,
        c: &Context,
        s0: &State,
        s1: &StateFun,
    ) -> VResult<Option<StateFun>> {
        let s1_state = State::Fun(s1.clone());
        let bval = self.eval_bool_fast(pred, c, s0, Some(&s1_state), eval_control::ENABLED)?;
        let Value::Bool(flag) = bval else {
            return fail_params(
                ec::TLC_EXPECTED_EXPRESSION_IN_COMPUTING,
                &[
                    "ENABLED".to_string(),
                    "boolean".to_string(),
                    bval.text()?,
                    self.node_text(pred),
                ],
            );
        };
        if flag {
            return self.enabled_acts(acts, s0, s1);
        }
        Ok(None)
    }

    pub(super) fn enabled_eq(
        &self,
        pred: Nid,
        args: &[Nid],
        acts: EnabledActs<'_>,
        c: &Context,
        s0: &State,
        s1: &StateFun,
    ) -> VResult<Option<StateFun>> {
        let s1_state = State::Fun(s1.clone());
        let var = self
            .info(args[0])
            .and_then(|info| info.primed_var_slot)
            .filter(|(v, _)| !c.may_bind(*v))
            .map(|(v, _)| v)
            .or_else(|| self.get_primed_var(args[0], c, true));
        match var {
            None => {
                let bval =
                    self.eval_bool_fast(pred, c, s0, Some(&s1_state), eval_control::ENABLED)?;
                if !Self::bool_cast(&bval) {
                    return Ok(None);
                }
            }
            Some(var) => {
                let var_name = self.name_tok(var);
                let lval = s1.lookup(var_name);
                let rval = self.eval(args[1], c, s0, Some(&s1_state), eval_control::ENABLED)?;
                match lval {
                    None => {
                        let s2 = s1.bind(var, var_name, rval);
                        return self.enabled_acts(acts, s0, &s2);
                    }
                    Some(lval) => {
                        if !lval.equals(&rval)? {
                            return Ok(None);
                        }
                    }
                }
            }
        }
        self.enabled_acts(acts, s0, s1)
    }

    pub(super) fn enabled_in(
        &self,
        pred: Nid,
        args: &[Nid],
        acts: EnabledActs<'_>,
        c: &Context,
        s0: &State,
        s1: &StateFun,
    ) -> VResult<Option<StateFun>> {
        let s1_state = State::Fun(s1.clone());
        let var = self
            .info(args[0])
            .and_then(|info| info.primed_var_slot)
            .filter(|(v, _)| !c.may_bind(*v))
            .map(|(v, _)| v)
            .or_else(|| self.get_primed_var(args[0], c, true));
        match var {
            None => {
                let bval =
                    self.eval_bool_fast(pred, c, s0, Some(&s1_state), eval_control::ENABLED)?;
                if !Self::bool_cast(&bval) {
                    return Ok(None);
                }
            }
            Some(var) => {
                let var_name = self.name_tok(var);
                let lval = s1.lookup(var_name);
                let rval = self.eval(args[1], c, s0, Some(&s1_state), eval_control::ENABLED)?;
                match lval {
                    None => {
                        if !rval.is_enumerable() {
                            return fail(format!(
                                "The right side of \\IN is not enumerable.\n{}",
                                self.node_text(pred)
                            ));
                        }
                        let mut elements = rval.elements()?.expect("enumerável");
                        while let Some(val) = elements.next_element()? {
                            let s2 = s1.bind(var, var_name, val);
                            if let Some(found) = self.enabled_acts(acts, s0, &s2)? {
                                return Ok(Some(found));
                            }
                        }
                        return Ok(None);
                    }
                    Some(lval) => {
                        if !rval.member(&lval)? {
                            return Ok(None);
                        }
                    }
                }
            }
        }
        self.enabled_acts(acts, s0, s1)
    }

    pub(super) fn enabled_unchanged(
        &self,
        expr: Nid,
        acts: EnabledActs<'_>,
        c: &Context,
        s0: &State,
        s1: &StateFun,
    ) -> VResult<Option<StateFun>> {
        crate::callstack::guard()?;
        if !crate::callstack::recording_threads() {
            return self.enabled_unchanged_impl(expr, acts, c, s0, s1);
        }
        let _frame = crate::callstack::enter(expr);
        let result = self.enabled_unchanged_impl(expr, acts, c, s0, s1);
        if let Err(error) = &result {
            crate::callstack::note_error(error.class);
        }
        result
    }

    fn enabled_unchanged_impl(
        &self,
        expr: Nid,
        acts: EnabledActs<'_>,
        c: &Context,
        s0: &State,
        s1: &StateFun,
    ) -> VResult<Option<StateFun>> {
        if let Some(var) = self.get_var(expr, c, true) {
            let var_name = self.name_tok(var);
            let s1_state = State::Fun(s1.clone());
            let v0 = self.eval(expr, c, s0, Some(&s1_state), eval_control::ENABLED)?;
            return match s1.lookup(var_name) {
                None => {
                    let s2 = s1.bind(var, var_name, v0);
                    self.enabled_acts(acts, s0, &s2)
                }
                Some(v1) => {
                    if v1.equals(&v0)? {
                        return self.enabled_acts(acts, s0, s1);
                    }
                    tla_msg::sink::print_warning(
                        ec::TLC_UNCHANGED_VARIABLE_CHANGED,
                        &[var_name_text(self, var), self.node_text(expr)],
                    );
                    Ok(None)
                }
            };
        }
        if matches!(self.sema.node(expr).data, Data::OpAppl(_)) {
            let appl = self.sema.op_appl(expr);
            let args = &appl.operands;
            let alen = args.len();
            let op_node = appl.operator;
            let opcode = self.op_code_of(op_node);
            if opcode == OPCODE_TUP {
                if alen == 0 {
                    return self.enabled_acts(acts, s0, s1);
                }
                if alen == 1 {
                    return self.enabled_unchanged(args[0], acts, c, s0, s1);
                }
                let acts1 = EnabledActs::Slice {
                    preds: &args[1..],
                    con: c,
                    kind: item_kind::UNCHANGED,
                    next: &acts,
                };
                return self.enabled_unchanged(args[0], acts1, c, s0, s1);
            }
            if opcode == 0 && alen == 0 {
                let val = self.lookup(op_node, c, false);
                match &val {
                    Obj::Value(value) => {
                        if let Some(lazy) = LazyValue::of(value) {
                            return self.enabled_unchanged(lazy.expr, acts, &lazy.con, s0, s1);
                        }
                    }
                    Obj::Node(node) if self.is_op_def(*node) => {
                        let body = self.op_body(*node);
                        return self.enabled_unchanged(body, acts, c, s0, s1);
                    }
                    Obj::Node(_) => {}
                }
                return self.enabled_acts(acts, s0, s1);
            }
        }
        let empty = self.empty_state();
        let s1_state = State::Fun(s1.clone());
        let v0 = self.eval(expr, c, s0, Some(&empty), eval_control::ENABLED)?;
        let v1 = self.eval(expr, c, &s1_state, Some(&empty), eval_control::PRIMED)?;
        if !v0.equals(&v1)? {
            return Ok(None);
        }
        self.enabled_acts(acts, s0, s1)
    }
}

fn var_name_text(tool: &ToolInner, var: Nid) -> String {
    tool.sema.name(var).to_string()
}
