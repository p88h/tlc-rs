//! A geração dos estados iniciais (`getInitStates`): percorre o predicado `Init` ligando as variáveis na ordem em que as igualdades e pertinências as definem, e entrega cada estado completo a quem pediu.
//!
//! Derivado de `tlc2/tool/impl/Tool.java (getInitStates, getInitStatesAppl)` do TLA+ Tools, tag v1.7.4 (commit 5a47802b). Licença MIT do original: veja
//! NOTICE.

use crate::lock::lock;
use std::sync::Arc;

use tla_msg::ec;
use tla_sema::ast::*;
use tla_sema::graph::{Data, Nid};
use tla_value::error::{fail, fail_params, VResult};
use tla_value::Value;

use crate::action::{item_kind, ActionItemList};
use crate::context::Context;
use crate::obj::Obj;
use crate::opcode::*;
use crate::state::{State, StateMut};
use crate::tool::{StateFunctor, ToolInner};
use crate::values::{FcnLambdaValue, LazyValue, MethodValue};
use crate::vars;

impl ToolInner {
    /// `getInitStates(functor)`: os estados que satisfazem os predicados iniciais.
    pub fn get_init_states(&self, functor: &mut dyn StateFunctor) -> VResult<()> {
        struct Counting<'a> {
            inner: &'a mut dyn StateFunctor,
        }
        impl StateFunctor for Counting<'_> {
            fn add_state(&mut self, state: Arc<StateMut>) -> VResult<()> {
                // `Tool.getInitStates:414-415`: uma transição por estado inicial.
                crate::coverage::init_invocation();
                self.inner.add_state(state)
            }
        }
        let init = lock(&self.spec).init_preds.clone();
        let mut acts = ActionItemList::empty();
        for elem in init.iter().skip(1).rev() {
            acts = acts.cons(elem.pred, self.action_context(elem, false), item_kind::PRED);
        }
        if let Some(elem) = init.first() {
            let entered = crate::coverage::enter(elem.pred);
            crate::coverage::descend(elem.pred);
            let mut ps = Arc::new(StateMut::empty());
            let con = self.action_context(elem, false);
            let mut counter = Counting { inner: functor };
            let _frames = crate::callstack::enter_substs(&elem.substs);
            let result = self.get_init_states_node(elem.pred, &acts, &con, &mut ps, &mut counter);
            crate::coverage::exit(entered);
            result?;
        }
        Ok(())
    }

    /// `getInitStates(init, acts, c, ps, states)`.
    pub(super) fn get_init_states_node(
        &self,
        init: Nid,
        acts: &ActionItemList,
        c: &Context,
        ps: &mut Arc<StateMut>,
        states: &mut dyn StateFunctor,
    ) -> VResult<()> {
        crate::callstack::guard()?;
        let _frame = crate::callstack::enter(init);
        let result = self.get_init_states_node_impl(init, acts, c, ps, states);
        if let Err(error) = &result {
            crate::callstack::note_error(error.class);
        }
        result
    }

    fn get_init_states_node_impl(
        &self,
        init: Nid,
        acts: &ActionItemList,
        c: &Context,
        ps: &mut Arc<StateMut>,
        states: &mut dyn StateFunctor,
    ) -> VResult<()> {
        match self.sema.kind(init) {
            OP_APPL_KIND => self.get_init_states_appl(init, acts, c, ps, states),
            LET_IN_KIND => {
                let body = self.sema.let_in_body(init);
                self.get_init_states_node(body, acts, c, ps, states)
            }
            SUBST_IN_KIND | AP_SUBST_IN_KIND => {
                let (substs, body) = match &self.sema.node(init).data {
                    Data::SubstIn(subst) | Data::ApSubstIn(subst) => (&subst.substs, subst.body),
                    _ => unreachable!("SubstInNode"),
                };
                let mut c1 = c.clone();
                for sub in substs {
                    c1 = c1.cons(sub.op, self.get_val(sub.expr, c, false));
                }
                self.get_init_states_node(body, acts, &c1, ps, states)
            }
            LABEL_KIND => {
                let body = self.sema.label_body(init);
                self.get_init_states_node(body, acts, c, ps, states)
            }
            _ => fail(format!(
                "The init state relation is not a boolean expression.\n{}",
                self.node_text(init)
            )),
        }
    }

    /// `getInitStates(acts, ps, states)`: o que falta fazer depois de uma ligação.
    pub(super) fn get_init_states_acts(
        &self,
        acts: &ActionItemList,
        ps: &mut Arc<StateMut>,
        states: &mut dyn StateFunctor,
    ) -> VResult<()> {
        if acts.is_empty() {
            return states.add_state(Arc::new(ps.copy()));
        }
        if ps.all_assigned() {
            // todas as variáveis têm valor: o que sobra só se avalia como booleano
            let empty = self.empty_state();
            let mut rest = acts.clone();
            while !rest.is_empty() {
                let pred = rest.car_pred();
                let bval = self.eval(
                    pred,
                    &rest.car_context(),
                    &State::Mut(Arc::clone(ps)),
                    Some(&empty),
                    eval_control::INIT,
                )?;
                let Value::Bool(flag) = bval else {
                    return fail_params(
                        ec::TLC_EXPECTED_EXPRESSION_IN_COMPUTING,
                        &[
                            "initial states".to_string(),
                            "boolean".to_string(),
                            bval.text()?,
                            self.node_text(pred),
                        ],
                    );
                };
                if !flag {
                    return Ok(());
                }
                rest = rest.cdr();
            }
            return states.add_state(Arc::new(ps.copy()));
        }
        let rest = acts.cdr();
        self.get_init_states_node(acts.car_pred(), &rest, &acts.car_context(), ps, states)
    }

    /// `(BoolValue) bval`: um valor que não é booleano é `ClassCastException`.
    fn cast_bool(value: &Value) -> bool {
        match value {
            Value::Bool(flag) => *flag,
            _ => panic!("ClassCastException: o valor não é um booleano"),
        }
    }

    fn get_init_states_appl(
        &self,
        init: Nid,
        acts: &ActionItemList,
        c: &Context,
        ps: &mut Arc<StateMut>,
        states: &mut dyn StateFunctor,
    ) -> VResult<()> {
        crate::callstack::guard()?;
        let _frame = crate::callstack::enter(init);
        let result = self.get_init_states_appl_impl(init, acts, c, ps, states);
        if let Err(error) = &result {
            crate::callstack::note_error(error.class);
        }
        result
    }

    fn get_init_states_appl_impl(
        &self,
        init: Nid,
        acts: &ActionItemList,
        c: &Context,
        ps: &mut Arc<StateMut>,
        states: &mut dyn StateFunctor,
    ) -> VResult<()> {
        let appl = self.sema.op_appl(init);
        let args = &appl.operands;
        let alen = args.len();
        let op_node = appl.operator;
        let mut opcode = self.op_code_of(op_node);
        let empty = self.empty_state();
        if opcode == 0 {
            let mut val = self.lookup_in_state(op_node, c, &State::Mut(Arc::clone(ps)), false);
            if let Obj::Node(node) = &val {
                if self.is_op_def(*node) {
                    opcode = self.op_code_of(*node);
                    if opcode == 0 {
                        let c1 = self.get_op_context(*node, args, c, true);
                        let body = self.op_body(*node);
                        return self.get_init_states_node(body, acts, &c1, ps, states);
                    }
                }
                if let Some(body) = self.thm_body(*node) {
                    let c1 = self.get_thm_op_context(*node, args, c, true);
                    return self.get_init_states_node(body, acts, &c1, ps, states);
                }
            }
            if let Obj::Value(value) = &val {
                if let Some(lazy) = LazyValue::of(value) {
                    match lazy.cached_for(&State::Mut(Arc::clone(ps)), None, eval_control::CLEAR) {
                        Some(stored) => val = Obj::Value(stored),
                        None => {
                            return self
                                .get_init_states_node(lazy.expr, acts, &lazy.con, ps, states)
                        }
                    }
                }
            }
            let mut bval = val.clone();
            if let Obj::Value(value) = &val {
                if alen == 0 {
                    if MethodValue::of(value).is_some() {
                        bval = Obj::Value(value.apply_args_with(&[], eval_control::INIT)?);
                    }
                } else if value.is_op_value() {
                    bval = Obj::Value(self.apply_op_value(
                        value,
                        args,
                        c,
                        &State::Mut(Arc::clone(ps)),
                        Some(&empty),
                        eval_control::INIT,
                    )?);
                }
            }
            if opcode == 0 {
                let flag = match &bval {
                    Obj::Value(Value::Bool(flag)) => *flag,
                    other => {
                        let shown = match other {
                            Obj::Value(value) => value.text()?,
                            Obj::Node(node) => self.node_text(*node),
                        };
                        return fail_params(
                            ec::TLC_EXPECTED_EXPRESSION_IN_COMPUTING,
                            &[
                                "initial states".to_string(),
                                "boolean".to_string(),
                                shown,
                                self.node_text(init),
                            ],
                        );
                    }
                };
                if flag {
                    self.get_init_states_acts(acts, ps, states)?;
                }
                return Ok(());
            }
        }
        match opcode {
            OPCODE_DL | OPCODE_LOR => {
                for arg in args {
                    self.get_init_states_node(*arg, acts, c, ps, states)?;
                }
                Ok(())
            }
            OPCODE_CL | OPCODE_LAND => {
                let mut acts1 = acts.clone();
                for i in (1..alen).rev() {
                    acts1 = acts1.cons(args[i], c.clone(), i as i32);
                }
                self.get_init_states_node(args[0], &acts1, c, ps, states)
            }
            OPCODE_BE => {
                let body = args[0];
                let mut contexts = self.contexts(
                    init,
                    c,
                    &State::Mut(Arc::clone(ps)),
                    Some(&empty),
                    eval_control::INIT,
                )?;
                while let Some(c1) = contexts.next_context()? {
                    self.get_init_states_node(body, acts, &c1, ps, states)?;
                }
                Ok(())
            }
            OPCODE_BF => {
                let body = args[0];
                let mut contexts = self.contexts(
                    init,
                    c,
                    &State::Mut(Arc::clone(ps)),
                    Some(&empty),
                    eval_control::INIT,
                )?;
                match contexts.next_context()? {
                    None => self.get_init_states_acts(acts, ps, states),
                    Some(c1) => {
                        let mut acts1 = acts.clone();
                        while let Some(c2) = contexts.next_context()? {
                            acts1 = acts1.cons(body, c2, item_kind::PRED);
                        }
                        self.get_init_states_node(body, &acts1, &c1, ps, states)
                    }
                }
            }
            OPCODE_ITE => {
                let guard = self.eval(
                    args[0],
                    c,
                    &State::Mut(Arc::clone(ps)),
                    Some(&empty),
                    eval_control::INIT,
                )?;
                let Value::Bool(flag) = guard else {
                    return fail(format!(
                        "In computing initial states, a non-boolean expression ({}) was used as the condition of an IF.\n{}",
                        guard.kind_string(),
                        self.node_text(init)
                    ));
                };
                let idx = if flag { 1 } else { 2 };
                self.get_init_states_node(args[idx], acts, c, ps, states)
            }
            OPCODE_CASE => {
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
                            Some(&empty),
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
            OPCODE_FA => {
                let mut fval = self.eval(
                    args[0],
                    c,
                    &State::Mut(Arc::clone(ps)),
                    Some(&empty),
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
                                Some(&empty),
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
                    Some(&empty),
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
            OPCODE_EQ => {
                let var = self.get_var(args[0], c, false);
                let slot = var
                    .and_then(|var| self.info(var)?.var_slot)
                    .map(|slot| slot as usize);
                let named =
                    var.filter(|v| slot.is_some() || vars::var_loc(self.name_tok(*v)).is_some());
                match named {
                    None => {
                        let bval = self.eval(
                            init,
                            c,
                            &State::Mut(Arc::clone(ps)),
                            Some(&empty),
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
                            Some(&empty),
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
            OPCODE_IN => {
                let var = self.get_var(args[0], c, false);
                let slot = var
                    .and_then(|var| self.info(var)?.var_slot)
                    .map(|slot| slot as usize);
                let named =
                    var.filter(|v| slot.is_some() || vars::var_loc(self.name_tok(*v)).is_some());
                match named {
                    None => {
                        let bval = self.eval(
                            init,
                            c,
                            &State::Mut(Arc::clone(ps)),
                            Some(&empty),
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
                            Some(&empty),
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
            OPCODE_IMPLIES => {
                let lval = self.eval(
                    args[0],
                    c,
                    &State::Mut(Arc::clone(ps)),
                    Some(&empty),
                    eval_control::INIT,
                )?;
                let Value::Bool(flag) = lval else {
                    return fail(format!(
                        "In computing initial states of a predicate of form P => Q, P was {}\n.{}",
                        lval.kind_string(),
                        self.node_text(init)
                    ));
                };
                if flag {
                    self.get_init_states_node(args[1], acts, c, ps, states)
                } else {
                    self.get_init_states_acts(acts, ps, states)
                }
            }
            OPCODE_NOP => self.get_init_states_node(args[0], acts, c, ps, states),
            _ => {
                let bval = self.eval(
                    init,
                    c,
                    &State::Mut(Arc::clone(ps)),
                    Some(&empty),
                    eval_control::INIT,
                )?;
                let Value::Bool(flag) = bval else {
                    return fail(format!(
                        "In computing initial states, TLC expected a boolean expression,\nbut instead found {}.\n{}",
                        bval.text()?,
                        self.node_text(init)
                    ));
                };
                if flag {
                    self.get_init_states_acts(acts, ps, states)?;
                }
                Ok(())
            }
        }
    }
}
