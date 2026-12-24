//! As verificações de um estado e de uma ação contra o modelo: estado completo, restrições de estado e de ação, validade de um predicado e os `ASSUME`.
//!
//! Derivado de `tlc2/tool/impl/Tool.java (isGoodState, isInModel, isInActions, isValid, checkAssumptions)` do TLA+ Tools, tag v1.7.4 (commit 5a47802b). Licença MIT do original: veja
//! NOTICE.

use crate::lock::lock;
use tla_msg::{ec, sink};
use tla_sema::graph::Nid;
use tla_value::error::{catch_throwable, fail_params, java_message, Thrown, VResult};
use tla_value::Value;

use crate::action::Action;
use crate::context::Context;
use crate::obj::Obj;
use crate::opcode::eval_control;
use crate::state::State;
use crate::tool::ToolInner;

impl ToolInner {
    /// `isGoodState(state)`: um estado é bom se atribui valor a todas as variáveis.
    pub fn is_good_state(&self, state: &State) -> bool {
        state.all_assigned()
    }

    /// `isInModel(state)`: o estado satisfaz as restrições de estado do modelo.
    pub fn is_in_model(&self, state: &State) -> VResult<bool> {
        match self.frozen() {
            Some(frozen) => self.in_model(&frozen.model_constraints, state, &frozen.empty_state),
            None => {
                let constraints = lock(&self.spec).model_constraints.clone();
                let empty = self.empty_state();
                self.in_model(&constraints, state, &empty)
            }
        }
    }

    pub fn is_in_model_at(&self, state: &State, level: u32) -> VResult<bool> {
        crate::modules::with_checked_level(level, || self.is_in_model(state))
    }

    pub fn is_valid_in_at(&self, act: &Action, state: &State, level: u32) -> VResult<bool> {
        crate::modules::with_checked_level(level, || self.is_valid_in(act, state))
    }

    fn in_model(&self, constraints: &[Nid], state: &State, empty: &State) -> VResult<bool> {
        let fast = !crate::callstack::recording_threads()
            && !crate::coverage::enabled()
            && !crate::tool::ir_stats::enabled();
        for constraint in constraints {
            if fast {
                if let Some(pred) = self.info(*constraint).and_then(|i| i.state_pred.as_ref()) {
                    crate::callstack::guard()?;
                    if let Some(flag) = pred.eval(state, Some(empty)) {
                        if !flag {
                            return Ok(false);
                        }
                        continue;
                    }
                }
            }
            let bval = self.eval(
                *constraint,
                &Context::empty(),
                state,
                Some(empty),
                eval_control::CLEAR,
            )?;
            if !self.boolean_or_fail(bval, *constraint)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// `isInActions(s1, s2)`: o par de estados satisfaz as restrições de ação.
    pub fn is_in_actions(&self, s1: &State, s2: &State) -> VResult<bool> {
        match self.frozen() {
            Some(frozen) => self.in_actions(&frozen.action_constraints, s1, s2),
            None => {
                let constraints = lock(&self.spec).action_constraints.clone();
                self.in_actions(&constraints, s1, s2)
            }
        }
    }

    fn in_actions(&self, constraints: &[Nid], s1: &State, s2: &State) -> VResult<bool> {
        let fast = !crate::callstack::recording_threads()
            && !crate::coverage::enabled()
            && !crate::tool::ir_stats::enabled();
        for constraint in constraints {
            if fast {
                if let Some(pred) = self.info(*constraint).and_then(|i| i.state_pred.as_ref()) {
                    crate::callstack::guard()?;
                    if let Some(flag) = pred.eval(s1, Some(s2)) {
                        if !flag {
                            return Ok(false);
                        }
                        continue;
                    }
                }
            }
            let bval = self.eval(
                *constraint,
                &Context::empty(),
                s1,
                Some(s2),
                eval_control::CLEAR,
            )?;
            if !self.boolean_or_fail(bval, *constraint)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// `hasStateOrActionConstraints()`.
    pub fn has_state_or_action_constraints(&self) -> bool {
        if let Some(frozen) = self.frozen() {
            return !frozen.model_constraints.is_empty() || !frozen.action_constraints.is_empty();
        }
        let spec = lock(&self.spec);
        !spec.model_constraints.is_empty() || !spec.action_constraints.is_empty()
    }

    /// `isValid(act, s0, s1)`: o predicado da ação vale no par de estados.
    pub fn is_valid(&self, act: &Action, s0: &State, s1: &State) -> VResult<bool> {
        if act.substs.is_empty()
            && !crate::callstack::recording_threads()
            && !crate::coverage::enabled()
            && !crate::tool::ir_stats::enabled()
        {
            if let Some(pred) = self.info(act.pred).and_then(|i| i.state_pred.as_ref()) {
                if (act.con.raw_mask() & pred.sym_mask) == 0 {
                    crate::callstack::guard()?;
                    if let Some(flag) = pred.eval(s0, Some(s1)) {
                        return Ok(flag);
                    }
                }
            }
        }
        let entered = crate::coverage::enter(act.pred);
        let val = if act.substs.is_empty() {
            self.eval(act.pred, &act.con, s0, Some(s1), eval_control::CLEAR)
        } else {
            let con = self.action_context(act, true);
            self.eval(act.pred, &con, s0, Some(s1), eval_control::CLEAR)
        };
        crate::coverage::exit(entered);
        let val = val?;
        self.boolean_or_fail(val, act.display_node())
    }

    /// `isValid(act, state)`: o predicado vale no estado.
    pub fn is_valid_in(&self, act: &Action, state: &State) -> VResult<bool> {
        match self.frozen() {
            Some(frozen) => self.is_valid(act, state, &frozen.empty_state),
            None => self.is_valid(act, state, &self.empty_state()),
        }
    }

    /// `isValid(expr)`: a expressão vale sem estado algum.
    pub fn is_valid_expr(&self, expr: Nid) -> VResult<bool> {
        let empty = self.empty_state();
        let val = self.eval(
            expr,
            &Context::empty(),
            &empty,
            Some(&empty),
            eval_control::CLEAR,
        )?;
        self.boolean_or_fail(val, expr)
    }

    /// `checkAssumptions()`: o código do primeiro `ASSUME` que falha ou não pôde ser avaliado, ou
    /// `NO_ERROR`.
    pub fn check_assumptions(&self) -> i32 {
        let (assumptions, is_axiom) = {
            let spec = lock(&self.spec);
            (spec.assumptions.clone(), spec.assumption_is_axiom.clone())
        };
        for (index, assumption) in assumptions.iter().enumerate() {
            if is_axiom[index] {
                continue;
            }
            // `catch (Exception e)`: um erro do TLC e uma exceção de Java (`NullPointerException`,
            // `ClassCastException`, ...) caem no mesmo aviso, com a mensagem da exceção.
            match catch_throwable(|| self.is_valid_expr(*assumption)) {
                Ok(true) => {}
                Ok(false) => {
                    return sink::print_error(
                        ec::TLC_ASSUMPTION_FALSE,
                        &[self.node_text(*assumption)],
                    );
                }
                Err(Thrown::Error(error)) => {
                    return sink::print_error(
                        ec::TLC_ASSUMPTION_EVALUATION_ERROR,
                        &[self.node_text(*assumption), error.message.clone()],
                    );
                }
                Err(Thrown::Panic(payload)) => {
                    return sink::print_error(
                        ec::TLC_ASSUMPTION_EVALUATION_ERROR,
                        &[self.node_text(*assumption), java_message(payload.as_ref())],
                    );
                }
            }
        }
        ec::NO_ERROR
    }

    pub fn check_postconditions(&self) -> i32 {
        let names = lock(&self.spec).config.postconditions.clone();
        for name in names {
            let def = match self.defn(tla_intern::intern(&name)) {
                None => {
                    return sink::print_error(
                        ec::TLC_CONFIG_SPECIFIED_NOT_DEFINED,
                        &["post condition".to_string(), name.clone()],
                    )
                }
                Some(Obj::Node(def)) if self.sema.is_op_def(def) => def,
                Some(_) => {
                    return sink::print_error(
                        ec::TLC_CONFIG_ID_MUST_NOT_BE_CONSTANT,
                        &["post condition".to_string(), name.clone()],
                    )
                }
            };
            if self.sema.arity(def) != 0 {
                return sink::print_error(
                    ec::TLC_CONFIG_ID_REQUIRES_NO_ARG,
                    &["post condition".to_string(), name.clone()],
                );
            }
            let body = self.sema.op_def(def).body;
            match catch_throwable(|| self.is_valid_expr(body)) {
                Ok(true) => {}
                Ok(false) => {
                    return sink::print_error(
                        tla_msg::tlc18::TLC_POSTCONDITION_FALSE,
                        &[name.clone(), self.node_text(body)],
                    );
                }
                Err(Thrown::Error(error)) => {
                    return sink::print_error(
                        tla_msg::tlc18::TLC_POSTCONDITION_EVALUATION_ERROR,
                        &[name.clone(), self.node_text(body), error.message.clone()],
                    );
                }
                Err(Thrown::Panic(payload)) => {
                    return sink::print_error(
                        tla_msg::tlc18::TLC_POSTCONDITION_EVALUATION_ERROR,
                        &[
                            name.clone(),
                            self.node_text(body),
                            java_message(payload.as_ref()),
                        ],
                    );
                }
            }
        }
        ec::NO_ERROR
    }

    /// `(BoolValue) val` depois de `Assert.fail(TLC_EXPECTED_VALUE, {"boolean", expr})`.
    fn boolean_or_fail(&self, value: Value, expr: Nid) -> VResult<bool> {
        match value {
            Value::Bool(flag) => Ok(flag),
            _ => fail_params(
                ec::TLC_EXPECTED_VALUE,
                &["boolean".to_string(), self.node_text(expr)],
            ),
        }
    }
}
