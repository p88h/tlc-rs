//! Os braços de operador de `getNextStatesAppl`: disjunção, quantificadores, aplicação de função, ações, `IF`, `CASE`, igualdade, pertinência, implicação e a expressão booleana comum.
//!
//! Derivado de `tlc2/tool/impl/Tool.java (getNextStatesAppl)` do TLA+ Tools, tag v1.7.4 (commit 5a47802b). Licença MIT do original: veja
//! NOTICE. Separado de `next_appl` só para respeitar o limite de tamanho por arquivo; o despacho continua lá.

use crate::action::{item_kind, Action};
use crate::context::Context;
use crate::opcode::*;
use crate::state::State;
use crate::tool::next::NextActs;
use crate::tool::{NextStateFunctor, ToolInner};
use crate::values::FcnLambdaValue;
use tla_msg::ec;
use tla_sema::graph::Nid;
use tla_value::error::{fail, fail_params, VResult};
use tla_value::Value;

type Next<'a> = &'a mut dyn NextStateFunctor;

impl ToolInner {
    pub(super) fn next_disjunction(
        &self,
        action: &Action,
        pred: Nid,
        acts: &NextActs<'_>,
        c: &Context,
        s0: &State,
        s1: &mut State,
        nss: Next,
    ) -> VResult<()> {
        for arg in &self.sema.op_appl(pred).operands {
            self.get_next_states_node(action, *arg, acts, c, s0, s1, nss)?;
        }
        Ok(())
    }

    pub(super) fn next_exists(
        &self,
        action: &Action,
        pred: Nid,
        acts: &NextActs<'_>,
        c: &Context,
        s0: &State,
        s1: &mut State,
        nss: Next,
    ) -> VResult<()> {
        let body = self.sema.op_appl(pred).operands[0];
        if let Some(plan) = self.prepare_range_plan(pred, c, s0, Some(s1), eval_control::CLEAR)? {
            plan.for_each(c, |c1| {
                self.get_next_states_node(action, body, acts, c1, s0, s1, nss)?;
                Ok(false)
            })?;
            return Ok(());
        }
        let mut contexts = self.contexts(pred, c, s0, Some(s1), eval_control::CLEAR)?;
        while let Some(c1) = contexts.next_context()? {
            self.get_next_states_node(action, body, acts, &c1, s0, s1, nss)?;
        }
        Ok(())
    }

    pub(super) fn next_forall(
        &self,
        action: &Action,
        pred: Nid,
        acts: &NextActs<'_>,
        c: &Context,
        s0: &State,
        s1: &mut State,
        nss: Next,
    ) -> VResult<()> {
        let body = self.sema.op_appl(pred).operands[0];
        let mut items: Vec<(Nid, Context)> = Vec::new();
        let visited =
            self.for_each_range_value(pred, c, s0, Some(s1), eval_control::CLEAR, |c1| {
                items.push((body, c1.clone()));
                Ok(false)
            })?;
        if visited.is_some() {
            if items.is_empty() {
                return self.get_next_states_acts(action, acts, s0, s1, nss);
            }
            items[1..].reverse();
            let first = &items[0].1;
            let rest = &items[1..];
            let acts1 = if rest.is_empty() {
                *acts
            } else {
                NextActs::Many {
                    items: rest,
                    next: acts,
                }
            };
            return self.get_next_states_node(action, body, &acts1, first, s0, s1, nss);
        }
        let mut contexts = self.contexts(pred, c, s0, Some(s1), eval_control::CLEAR)?;
        match contexts.next_context()? {
            None => self.get_next_states_acts(action, acts, s0, s1, nss),
            Some(c1) => {
                while let Some(c2) = contexts.next_context()? {
                    items.push((body, c2));
                }
                items.reverse();
                let acts1 = if items.is_empty() {
                    *acts
                } else {
                    NextActs::Many {
                        items: &items,
                        next: acts,
                    }
                };
                self.get_next_states_node(action, body, &acts1, &c1, s0, s1, nss)
            }
        }
    }

    pub(super) fn next_function_application(
        &self,
        action: &Action,
        pred: Nid,
        acts: &NextActs<'_>,
        c: &Context,
        s0: &State,
        s1: &mut State,
        nss: Next,
    ) -> VResult<()> {
        let args = &self.sema.op_appl(pred).operands;
        if let Some((body, c1)) =
            self.try_direct_fcn_context(args, c, s0, Some(s1), eval_control::CLEAR)?
        {
            return self.get_next_states_node(action, body, acts, &c1, s0, s1, nss);
        }
        let mut fval = self.eval(args[0], c, s0, Some(s1), eval_control::KEEP_LAZY)?;
        if let Some(fcn) = FcnLambdaValue::of(&fval) {
            match fcn.cached_rcd() {
                None => {
                    let c1 = self.get_fcn_context(
                        fcn,
                        &fval,
                        args,
                        c,
                        s0,
                        Some(s1),
                        eval_control::CLEAR,
                    )?;
                    return self.get_next_states_node(action, fcn.body, acts, &c1, s0, s1, nss);
                }
                Some(rcd) => fval = rcd,
            }
        }
        if !fval.is_applicable() {
            return fail(format!(
                "In computing next states, a non-function ({}) was applied as a function.\n{}",
                fval.kind_string(),
                self.node_text(pred)
            ));
        }
        let arg_val = self.eval(args[1], c, s0, Some(s1), eval_control::CLEAR)?;
        let bval = fval.apply_with(&arg_val, eval_control::CLEAR)?;
        let Value::Bool(flag) = bval else {
            return fail_params(
                ec::TLC_EXPECTED_EXPRESSION_IN_COMPUTING2,
                &[
                    "next states".to_string(),
                    "boolean".to_string(),
                    self.node_text(pred),
                ],
            );
        };
        if flag {
            return self.get_next_states_acts(action, acts, s0, s1, nss);
        }
        Ok(())
    }

    pub(super) fn next_angle_action(
        &self,
        action: &Action,
        pred: Nid,
        acts: &NextActs<'_>,
        c: &Context,
        s0: &State,
        s1: &mut State,
        nss: Next,
    ) -> VResult<()> {
        let args = &self.sema.op_appl(pred).operands;
        let acts1 = NextActs::Slice {
            preds: &args[1..2],
            con: c,
            kind: item_kind::CHANGED,
            next: acts,
        };
        self.get_next_states_node(action, args[0], &acts1, c, s0, s1, nss)
    }

    pub(super) fn next_square_action(
        &self,
        action: &Action,
        pred: Nid,
        acts: &NextActs<'_>,
        c: &Context,
        s0: &State,
        s1: &mut State,
        nss: Next,
    ) -> VResult<()> {
        let args = &self.sema.op_appl(pred).operands;
        self.get_next_states_node(action, args[0], acts, c, s0, s1, nss)?;
        self.process_unchanged(action, args[1], acts, c, s0, s1, nss)
    }

    pub(super) fn next_if_then_else(
        &self,
        action: &Action,
        pred: Nid,
        acts: &NextActs<'_>,
        c: &Context,
        s0: &State,
        s1: &mut State,
        nss: Next,
    ) -> VResult<()> {
        let args = &self.sema.op_appl(pred).operands;
        let guard = self.eval(args[0], c, s0, Some(s1), eval_control::CLEAR)?;
        let Value::Bool(flag) = guard else {
            return fail(format!(
                "In computing next states, a non-boolean expression ({}) was used as the condition of an IF.{}",
                guard.kind_string(),
                self.node_text(pred)
            ));
        };
        let branch = if flag { args[1] } else { args[2] };
        self.get_next_states_node(action, branch, acts, c, s0, s1, nss)
    }

    pub(super) fn next_case(
        &self,
        action: &Action,
        pred: Nid,
        acts: &NextActs<'_>,
        c: &Context,
        s0: &State,
        s1: &mut State,
        nss: Next,
    ) -> VResult<()> {
        let mut other: Option<Nid> = None;
        for pair_node in &self.sema.op_appl(pred).operands {
            let pair_args = &self.sema.op_appl(*pair_node).operands;
            if pair_args[0].is_null() {
                other = Some(pair_args[1]);
            } else {
                let bval = self.eval(pair_args[0], c, s0, Some(s1), eval_control::CLEAR)?;
                let Value::Bool(flag) = bval else {
                    return fail(format!(
                        "In computing next states, a non-boolean expression ({}) was used as a guard condition of a CASE.\n{}",
                        bval.kind_string(),
                        self.node_text(pair_args[1])
                    ));
                };
                if flag {
                    return self.get_next_states_node(action, pair_args[1], acts, c, s0, s1, nss);
                }
            }
        }
        let Some(other) = other else {
            return fail(format!(
                "In computing next states, TLC encountered a CASE with no conditions true.\n{}",
                self.node_text(pred)
            ));
        };
        self.get_next_states_node(action, other, acts, c, s0, s1, nss)
    }

    pub(super) fn next_equals(
        &self,
        action: &Action,
        pred: Nid,
        acts: &NextActs<'_>,
        c: &Context,
        s0: &State,
        s1: &mut State,
        nss: Next,
    ) -> VResult<()> {
        let args = &self.sema.op_appl(pred).operands;
        if let Some(lhs_ref) = self.eval_borrowed(args[0], c, s0, Some(s1), eval_control::CLEAR)? {
            let eq = match self.eval_borrowed(args[1], c, s0, Some(s1), eval_control::CLEAR)? {
                Some(rhs_ref) => lhs_ref.equals(rhs_ref)?,
                None => {
                    let rval = self.eval(args[1], c, s0, Some(s1), eval_control::CLEAR)?;
                    lhs_ref.equals(&rval)?
                }
            };
            return if eq {
                self.get_next_states_acts(action, acts, s0, s1, nss)
            } else {
                Ok(())
            };
        }
        let fast_var = self
            .info(args[0])
            .and_then(|info| info.primed_var_slot)
            .filter(|(v, _)| !c.may_bind(*v));
        let (var, pre_slot) = match fast_var {
            Some((v, s)) => (Some(v), Some(s as usize)),
            None => (self.get_primed_var(args[0], c, false), None),
        };
        match var {
            None => {
                let bval = self.eval(pred, c, s0, Some(s1), eval_control::CLEAR)?;
                if !Self::bool_cast(&bval) {
                    return Ok(());
                }
            }
            Some(var) => {
                let slot = pre_slot.or_else(|| {
                    self.info(var)
                        .and_then(|info| info.var_slot)
                        .map(|slot| slot as usize)
                });
                let lval = match slot {
                    Some(loc) => s1.as_mut_arc().value_at_owned(loc),
                    None => s1.as_mut_arc().lookup_owned(self.name_tok(var)),
                };
                let rval = self.eval(args[1], c, s0, Some(s1), eval_control::CLEAR)?;
                match lval {
                    None => {
                        match slot {
                            Some(loc) => {
                                s1.make_mut().bind_at(loc, rval);
                                self.get_next_states_acts(action, acts, s0, s1, nss)?;
                                s1.make_mut().unbind_at(loc);
                            }
                            None => {
                                let var_name = self.name_tok(var);
                                s1.make_mut().bind(var_name, rval);
                                self.get_next_states_acts(action, acts, s0, s1, nss)?;
                                s1.make_mut().unbind(var_name);
                            }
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
        self.get_next_states_acts(action, acts, s0, s1, nss)
    }

    pub(super) fn next_member(
        &self,
        action: &Action,
        pred: Nid,
        acts: &NextActs<'_>,
        c: &Context,
        s0: &State,
        s1: &mut State,
        nss: Next,
    ) -> VResult<()> {
        let args = &self.sema.op_appl(pred).operands;
        if let Some(lhs_ref) = self.eval_borrowed(args[0], c, s0, Some(s1), eval_control::CLEAR)? {
            if let Some(bs) = self.rhs_bit_set(args[1], c) {
                if let Some(hit) = bs.contains(lhs_ref) {
                    return if hit {
                        self.get_next_states_acts(action, acts, s0, s1, nss)
                    } else {
                        Ok(())
                    };
                }
            }
            let member = match self.eval_borrowed(args[1], c, s0, Some(s1), eval_control::CLEAR)? {
                Some(rhs_ref) => rhs_ref.member(lhs_ref)?,
                None => {
                    let rval = self.eval(args[1], c, s0, Some(s1), eval_control::CLEAR)?;
                    rval.member(lhs_ref)?
                }
            };
            return if member {
                self.get_next_states_acts(action, acts, s0, s1, nss)
            } else {
                Ok(())
            };
        }
        let fast_var = self
            .info(args[0])
            .and_then(|info| info.primed_var_slot)
            .filter(|(v, _)| !c.may_bind(*v));
        let (var, pre_slot) = match fast_var {
            Some((v, s)) => (Some(v), Some(s as usize)),
            None => (self.get_primed_var(args[0], c, false), None),
        };
        match var {
            None => {
                let bval = self.eval(pred, c, s0, Some(s1), eval_control::CLEAR)?;
                if !Self::bool_cast(&bval) {
                    return Ok(());
                }
            }
            Some(var) => {
                let slot = pre_slot.or_else(|| {
                    self.info(var)
                        .and_then(|info| info.var_slot)
                        .map(|slot| slot as usize)
                });
                let lval = match slot {
                    Some(loc) => s1.as_mut_arc().value_at_owned(loc),
                    None => s1.as_mut_arc().lookup_owned(self.name_tok(var)),
                };
                let rval = self.eval(args[1], c, s0, Some(s1), eval_control::CLEAR)?;
                match lval {
                    None => {
                        if !rval.is_enumerable() {
                            return self.next_not_enumerable(pred);
                        }
                        let mut elements = rval.elements()?.expect("enumerável");
                        match slot {
                            Some(loc) => {
                                while let Some(elem) = elements.next_element()? {
                                    s1.make_mut().bind_at(loc, elem);
                                    self.get_next_states_acts(action, acts, s0, s1, nss)?;
                                    s1.make_mut().unbind_at(loc);
                                }
                            }
                            None => {
                                let var_name = self.name_tok(var);
                                while let Some(elem) = elements.next_element()? {
                                    s1.make_mut().bind(var_name, elem);
                                    self.get_next_states_acts(action, acts, s0, s1, nss)?;
                                    s1.make_mut().unbind(var_name);
                                }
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
        self.get_next_states_acts(action, acts, s0, s1, nss)
    }

    #[cold]
    #[inline(never)]
    fn next_not_enumerable(&self, pred: Nid) -> VResult<()> {
        fail(format!(
            "In computing next states, the right side of \\IN is not enumerable.\n{}",
            self.node_text(pred)
        ))
    }

    pub(super) fn next_implies(
        &self,
        action: &Action,
        pred: Nid,
        acts: &NextActs<'_>,
        c: &Context,
        s0: &State,
        s1: &mut State,
        nss: Next,
    ) -> VResult<()> {
        let args = &self.sema.op_appl(pred).operands;
        let bval = self.eval(args[0], c, s0, Some(s1), eval_control::CLEAR)?;
        let Value::Bool(flag) = bval else {
            return fail(format!(
                "In computing next states of a predicate of the form P => Q, P was\n{}.\n{}",
                bval.kind_string(),
                self.node_text(pred)
            ));
        };
        if flag {
            self.get_next_states_node(action, args[1], acts, c, s0, s1, nss)
        } else {
            self.get_next_states_acts(action, acts, s0, s1, nss)
        }
    }

    /// Qualquer outro operador: a fórmula inteira é um booleano que se avalia.
    pub(super) fn next_boolean_expression(
        &self,
        action: &Action,
        pred: Nid,
        acts: &NextActs<'_>,
        c: &Context,
        s0: &State,
        s1: &mut State,
        nss: Next,
    ) -> VResult<()> {
        let bval = self.eval_bool_fast(pred, c, s0, Some(s1), eval_control::CLEAR)?;
        let Value::Bool(flag) = bval else {
            return fail_params(
                ec::TLC_EXPECTED_EXPRESSION_IN_COMPUTING,
                &[
                    "next states".to_string(),
                    "boolean".to_string(),
                    bval.text()?,
                    self.node_text(pred),
                ],
            );
        };
        if flag {
            return self.get_next_states_acts(action, acts, s0, s1, nss);
        }
        Ok(())
    }
}
