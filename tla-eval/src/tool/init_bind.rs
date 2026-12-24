use std::sync::Arc;

use tla_msg::ec;
use tla_sema::graph::Nid;
use tla_value::error::{fail, fail_params, VResult};
use tla_value::Value;

use crate::action::ActionItemList;
use crate::context::Context;
use crate::opcode::eval_control;
use crate::state::{State, StateMut};
use crate::tool::{StateFunctor, ToolInner};
use crate::values::FcnLambdaValue;
use crate::vars;

impl ToolInner {
    fn cast_bool(value: &Value) -> bool {
        match value {
            Value::Bool(flag) => *flag,
            _ => panic!("ClassCastException: o valor não é um booleano"),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn init_case(
        &self,
        init: Nid,
        args: &[Nid],
        acts: &ActionItemList,
        c: &Context,
        ps: &mut Arc<StateMut>,
        empty: &State,
        states: &mut dyn StateFunctor,
    ) -> VResult<()> {
        let mut other: Option<Nid> = None;
        for pair_node in args {
            let pair_args = &self.sema.op_appl(*pair_node).operands;
            if pair_args[0].is_null() {
                other = Some(pair_args[1]);
            } else {
                let bval = self.eval(
                    pair_args[0],
                    c,
                    &State::Mut(Arc::clone(ps)),
                    Some(empty),
                    eval_control::INIT,
                )?;
                let Value::Bool(flag) = bval else {
                    return fail(format!(
                        "In computing initial states, a non-boolean expression ({}) was used as a guard condition of a CASE.\n{}",
                        bval.kind_string(),
                        self.node_text(pair_args[1])
                    ));
                };
                if flag {
                    return self.get_init_states_node(pair_args[1], acts, c, ps, states);
                }
            }
        }
        let Some(other) = other else {
            return fail(format!(
                "In computing initial states, TLC encountered a CASE with no conditions true.\n{}",
                self.node_text(init)
            ));
        };
        self.get_init_states_node(other, acts, c, ps, states)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn init_fa(
        &self,
        init: Nid,
        args: &[Nid],
        acts: &ActionItemList,
        c: &Context,
        ps: &mut Arc<StateMut>,
        empty: &State,
        states: &mut dyn StateFunctor,
    ) -> VResult<()> {
        let mut fval = self.eval(
            args[0],
            c,
            &State::Mut(Arc::clone(ps)),
            Some(empty),
            eval_control::INIT,
        )?;
        if let Some(fcn) = FcnLambdaValue::of(&fval) {
            match fcn.cached_rcd() {
                None => {
                    let c1 = self.get_fcn_context(
                        fcn,
                        &fval,
                        args,
                        c,
                        &State::Mut(Arc::clone(ps)),
                        Some(empty),
                        eval_control::INIT,
                    )?;
                    return self.get_init_states_node(fcn.body, acts, &c1, ps, states);
                }
                Some(rcd) => fval = rcd,
            }
        } else if !fval.is_applicable() {
            return fail(format!(
                "In computing initial states, a non-function ({}) was applied as a function.\n{}",
                fval.kind_string(),
                self.node_text(init)
            ));
        }
        let arg_val = self.eval(
            args[1],
            c,
            &State::Mut(Arc::clone(ps)),
            Some(empty),
            eval_control::INIT,
        )?;
        let bval = fval.apply_with(&arg_val, eval_control::INIT)?;
        let Value::Bool(flag) = bval else {
            return fail_params(
                ec::TLC_EXPECTED_EXPRESSION_IN_COMPUTING2,
                &[
                    "initial states".to_string(),
                    "boolean".to_string(),
                    self.node_text(init),
                ],
            );
        };
        if flag {
            self.get_init_states_acts(acts, ps, states)?;
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn init_eq(
        &self,
        init: Nid,
        args: &[Nid],
        acts: &ActionItemList,
        c: &Context,
        ps: &mut Arc<StateMut>,
        empty: &State,
        states: &mut dyn StateFunctor,
    ) -> VResult<()> {
        let var = self.get_var(args[0], c, false);
        let slot = var
            .and_then(|var| self.info(var)?.var_slot)
            .map(|slot| slot as usize);
        let named = var.filter(|v| slot.is_some() || vars::var_loc(self.name_tok(*v)).is_some());
        match named {
            None => {
                let bval = self.eval(
                    init,
                    c,
                    &State::Mut(Arc::clone(ps)),
                    Some(empty),
                    eval_control::INIT,
                )?;
                if !Self::cast_bool(&bval) {
                    return Ok(());
                }
            }
            Some(var) => {
                let var_name = self.name_tok(var);
                let lval = match slot {
                    Some(loc) => ps.value_at_owned(loc),
                    None => ps.lookup_owned(var_name),
                };
                let rval = self.eval(
                    args[1],
                    c,
                    &State::Mut(Arc::clone(ps)),
                    Some(empty),
                    eval_control::INIT,
                )?;
                match lval {
                    None => {
                        match slot {
                            Some(loc) => Arc::make_mut(ps).bind_at(loc, rval),
                            None => Arc::make_mut(ps).bind(var_name, rval),
                        }
                        self.get_init_states_acts(acts, ps, states)?;
                        match slot {
                            Some(loc) => Arc::make_mut(ps).unbind_at(loc),
                            None => Arc::make_mut(ps).unbind(var_name),
                        }
                        return Ok(());
                    }
                    Some(lval) => {
                        if !lval.equals(&rval)? {
                            return Ok(());
                        }
                    }
                }
            }
        }
        self.get_init_states_acts(acts, ps, states)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn init_in(
        &self,
        init: Nid,
        args: &[Nid],
        acts: &ActionItemList,
        c: &Context,
        ps: &mut Arc<StateMut>,
        empty: &State,
        states: &mut dyn StateFunctor,
    ) -> VResult<()> {
        let var = self.get_var(args[0], c, false);
        let slot = var
            .and_then(|var| self.info(var)?.var_slot)
            .map(|slot| slot as usize);
        let named = var.filter(|v| slot.is_some() || vars::var_loc(self.name_tok(*v)).is_some());
        match named {
            None => {
                let bval = self.eval(
                    init,
                    c,
                    &State::Mut(Arc::clone(ps)),
                    Some(empty),
                    eval_control::INIT,
                )?;
                if !Self::cast_bool(&bval) {
                    return Ok(());
                }
            }
            Some(var) => {
                let var_name = self.name_tok(var);
                let lval = match slot {
                    Some(loc) => ps.value_at_owned(loc),
                    None => ps.lookup_owned(var_name),
                };
                let rval = self.eval(
                    args[1],
                    c,
                    &State::Mut(Arc::clone(ps)),
                    Some(empty),
                    eval_control::INIT,
                )?;
                match lval {
                    None => {
                        if !rval.is_enumerable() {
                            return fail(format!(
                                "In computing initial states, the right side of \\IN is not enumerable.\n{}",
                                self.node_text(init)
                            ));
                        }
                        let mut elements = rval.elements()?.expect("enumerável");
                        while let Some(elem) = elements.next_element()? {
                            match slot {
                                Some(loc) => Arc::make_mut(ps).bind_at(loc, elem),
                                None => Arc::make_mut(ps).bind(var_name, elem),
                            }
                            self.get_init_states_acts(acts, ps, states)?;
                            match slot {
                                Some(loc) => Arc::make_mut(ps).unbind_at(loc),
                                None => Arc::make_mut(ps).unbind(var_name),
                            }
                        }
                        return Ok(());
                    }
                    Some(lval) => {
                        if !rval.member(&lval)? {
                            return Ok(());
                        }
                    }
                }
            }
        }
        self.get_init_states_acts(acts, ps, states)
    }
}
