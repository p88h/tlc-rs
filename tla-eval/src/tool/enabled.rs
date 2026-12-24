use std::borrow::Cow;

use tla_msg::ec;
use tla_sema::ast::*;
use tla_sema::graph::{Data, Nid};
use tla_value::error::{fail, fail_params, VResult};
use tla_value::Value;

use crate::action::{item_kind, ActionItemList};
use crate::context::Context;
use crate::obj::Obj;
use crate::opcode::*;
use crate::state::{State, StateFun};
use crate::tool::ToolInner;
use crate::values::{LazyValue, MethodValue};

#[derive(Clone, Copy)]
pub(super) enum EnabledActs<'a> {
    Empty,
    Legacy(&'a ActionItemList),
    Single {
        pred: Nid,
        con: &'a Context,
        kind: i32,
        next: &'a EnabledActs<'a>,
    },
    Slice {
        preds: &'a [Nid],
        con: &'a Context,
        kind: i32,
        next: &'a EnabledActs<'a>,
    },
    Many {
        items: &'a [(Nid, Context)],
        next: &'a EnabledActs<'a>,
    },
}

impl<'a> EnabledActs<'a> {
    #[inline]
    fn split(&self) -> Option<(Nid, Cow<'a, Context>, i32, EnabledActs<'a>)> {
        match *self {
            EnabledActs::Empty => None,
            EnabledActs::Legacy(list) => {
                if list.is_empty() {
                    None
                } else {
                    Some((
                        list.car_pred(),
                        Cow::Borrowed(list.car_context_ref()),
                        list.car_kind(),
                        EnabledActs::Legacy(list.cdr_ref()),
                    ))
                }
            }
            EnabledActs::Single {
                pred,
                con,
                kind,
                next,
            } => Some((pred, Cow::Borrowed(con), kind, *next)),
            EnabledActs::Slice {
                preds,
                con,
                kind,
                next,
            } => {
                let (&first, rest) = preds.split_first()?;
                let tail = if rest.is_empty() {
                    *next
                } else {
                    EnabledActs::Slice {
                        preds: rest,
                        con,
                        kind: if kind > 0 { kind + 1 } else { kind },
                        next,
                    }
                };
                Some((first, Cow::Borrowed(con), kind, tail))
            }
            EnabledActs::Many { items, next } => {
                let ((pred, con), rest) = items.split_first()?;
                let tail = if rest.is_empty() {
                    *next
                } else {
                    EnabledActs::Many { items: rest, next }
                };
                Some((*pred, Cow::Borrowed(con), item_kind::PRED, tail))
            }
        }
    }
}

impl ToolInner {
    pub fn enabled(
        &self,
        pred: Nid,
        acts: &ActionItemList,
        c: &Context,
        s0: &State,
        s1: &StateFun,
    ) -> VResult<Option<StateFun>> {
        let wrapped = if acts.is_empty() {
            EnabledActs::Empty
        } else {
            EnabledActs::Legacy(acts)
        };
        self.enabled_node(pred, wrapped, c, s0, s1)
    }

    pub fn is_enabled_action(
        &self,
        pred: Nid,
        subscript: Option<Nid>,
        c: &Context,
        s0: &State,
    ) -> VResult<bool> {
        let empty = EnabledActs::Empty;
        let s1 = StateFun::empty();
        let res = match subscript {
            Some(sub) => {
                let acts = EnabledActs::Single {
                    pred: sub,
                    con: c,
                    kind: item_kind::CHANGED,
                    next: &empty,
                };
                self.enabled_node(pred, acts, c, s0, &s1)?
            }
            None => self.enabled_node(pred, empty, c, s0, &s1)?,
        };
        Ok(res.is_some())
    }

    pub(super) fn enabled_node(
        &self,
        pred: Nid,
        acts: EnabledActs<'_>,
        c: &Context,
        s0: &State,
        s1: &StateFun,
    ) -> VResult<Option<StateFun>> {
        crate::callstack::guard()?;
        if !crate::callstack::recording_threads() {
            return self.enabled_impl(pred, acts, c, s0, s1);
        }
        let _frame = crate::callstack::enter(pred);
        let result = self.enabled_impl(pred, acts, c, s0, s1);
        if let Err(error) = &result {
            crate::callstack::note_error(error.class);
        }
        result
    }

    fn enabled_impl(
        &self,
        pred: Nid,
        acts: EnabledActs<'_>,
        c: &Context,
        s0: &State,
        s1: &StateFun,
    ) -> VResult<Option<StateFun>> {
        let kind = match self.info(pred) {
            Some(info) => info.kind,
            None => self.sema.kind(pred),
        };
        match kind {
            OP_APPL_KIND => self.enabled_appl_impl(pred, acts, c, s0, s1),
            LET_IN_KIND => self.enabled_let(pred, acts, c, s0, s1),
            SUBST_IN_KIND | AP_SUBST_IN_KIND => {
                let (substs, body) = match &self.sema.node(pred).data {
                    Data::SubstIn(subst) | Data::ApSubstIn(subst) => (&subst.substs, subst.body),
                    _ => unreachable!("SubstInNode"),
                };
                let mut c1 = c.clone();
                for sub in substs {
                    c1.push(sub.op, self.get_val(sub.expr, c, false));
                }
                self.enabled_node(body, acts, &c1, s0, s1)
            }
            LABEL_KIND => {
                let body = self.sema.label_body(pred);
                self.enabled_node(body, acts, c, s0, s1)
            }
            _ => fail(format!(
                "Attempted to compute ENABLED on a non-boolean expression.\n{}",
                self.node_text(pred)
            )),
        }
    }

    pub(super) fn enabled_acts(
        &self,
        acts: EnabledActs<'_>,
        s0: &State,
        s1: &StateFun,
    ) -> VResult<Option<StateFun>> {
        let Some((pred, c, kind, acts1)) = acts.split() else {
            return Ok(Some(s1.clone()));
        };
        if kind > item_kind::CONJUNCT || kind == item_kind::PRED {
            return self.enabled_node(pred, acts1, &c, s0, s1);
        }
        if kind == item_kind::UNCHANGED {
            return self.enabled_unchanged(pred, acts1, &c, s0, s1);
        }
        let empty = self.empty_state();
        let v1 = self.eval(pred, &c, s0, Some(&empty), eval_control::ENABLED)?;
        let s1_state = State::Fun(s1.clone());
        let v2 = self.eval(pred, &c, &s1_state, None, eval_control::PRIMED)?;
        if v1.equals(&v2)? {
            return Ok(None);
        }
        self.enabled_acts(acts1, s0, s1)
    }

    fn enabled_appl_impl(
        &self,
        pred: Nid,
        acts: EnabledActs<'_>,
        c: &Context,
        s0: &State,
        s1: &StateFun,
    ) -> VResult<Option<StateFun>> {
        let appl = self.sema.op_appl(pred);
        let args = &appl.operands;
        let alen = args.len();
        let op_node = appl.operator;
        let mut opcode = match self.info(pred) {
            Some(info) => info.opcode(),
            None => self.op_code_of(op_node),
        };
        if opcode == 0 {
            if !c.may_bind(op_node) {
                if let Some(op_info) = self.info(op_node) {
                    if op_info.kind == USER_DEFINED_OP_KIND
                        && op_info.tail.is_none()
                        && self.op_code_of(op_node) == 0
                    {
                        if let Some(found) =
                            self.try_enabled_closure(op_node, args, acts, c, s0, s1)?
                        {
                            return Ok(found);
                        }
                        let c1 = self.get_op_context(op_node, args, c, true);
                        return self.enabled_node(op_info.op_body, acts, &c1, s0, s1);
                    }
                }
            }
            let val = self.lookup_in_state(op_node, c, s0, false);
            if let Obj::Node(node) = &val {
                if self.is_op_def(*node) {
                    opcode = self.op_code_of(*node);
                    if opcode == 0 {
                        if let Some(found) =
                            self.try_enabled_closure(*node, args, acts, c, s0, s1)?
                        {
                            return Ok(found);
                        }
                        let c1 = self.get_op_context(*node, args, c, true);
                        let body = self.op_body(*node);
                        return self.enabled_node(body, acts, &c1, s0, s1);
                    }
                }
                if let Some(body) = self.thm_body(*node) {
                    let c1 = self.get_thm_op_context(*node, args, c, true);
                    return self.enabled_node(body, acts, &c1, s0, s1);
                }
            }
            if let Obj::Value(value) = &val {
                if let Some(lazy) = LazyValue::of(value) {
                    return self.enabled_node(lazy.expr, acts, &lazy.con, s0, s1);
                }
            }
            let mut bval = val.clone();
            if let Obj::Value(value) = &val {
                if alen == 0 {
                    if MethodValue::of(value).is_some() {
                        bval = Obj::Value(value.apply_args_with(&[], eval_control::CLEAR)?);
                    }
                } else if value.is_op_value() {
                    let s1_state = State::Fun(s1.clone());
                    bval = Obj::Value(self.apply_op_value(
                        value,
                        args,
                        c,
                        s0,
                        Some(&s1_state),
                        eval_control::ENABLED,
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
                                "ENABLED".to_string(),
                                "boolean".to_string(),
                                shown,
                                self.node_text(pred),
                            ],
                        );
                    }
                };
                if flag {
                    return self.enabled_acts(acts, s0, s1);
                }
                return Ok(None);
            }
        }
        match opcode {
            OPCODE_AA => {
                let acts1 = EnabledActs::Single {
                    pred: args[1],
                    con: c,
                    kind: item_kind::CHANGED,
                    next: &acts,
                };
                self.enabled_node(args[0], acts1, c, s0, s1)
            }
            OPCODE_BE => self.enabled_be(pred, args[0], acts, c, s0, s1),
            OPCODE_BF => {
                let body = args[0];
                let s1_state = State::Fun(s1.clone());
                let mut contexts =
                    self.contexts(pred, c, s0, Some(&s1_state), eval_control::ENABLED)?;
                let Some(c1) = contexts.next_context()? else {
                    return self.enabled_acts(acts, s0, s1);
                };
                let mut pairs = Vec::new();
                while let Some(c2) = contexts.next_context()? {
                    pairs.push((body, c2));
                }
                if pairs.is_empty() {
                    return self.enabled_node(body, acts, &c1, s0, s1);
                }
                pairs.reverse();
                let acts1 = EnabledActs::Many {
                    items: &pairs,
                    next: &acts,
                };
                self.enabled_node(body, acts1, &c1, s0, s1)
            }
            OPCODE_CASE => {
                let s1_state = State::Fun(s1.clone());
                let mut other: Option<Nid> = None;
                for pair_node in args {
                    let pair_args = &self.sema.op_appl(*pair_node).operands;
                    if pair_args[0].is_null() {
                        other = Some(pair_args[1]);
                    } else {
                        let bval = self.eval(
                            pair_args[0],
                            c,
                            s0,
                            Some(&s1_state),
                            eval_control::ENABLED,
                        )?;
                        let Value::Bool(flag) = bval else {
                            return fail(format!(
                                "In computing ENABLED, a non-boolean expression({}) was used as a guard condition of a CASE.\n{}",
                                bval.kind_string(),
                                self.node_text(pair_args[1])
                            ));
                        };
                        if flag {
                            return self.enabled_node(pair_args[1], acts, c, s0, s1);
                        }
                    }
                }
                let Some(other) = other else {
                    return fail(format!(
                        "In computing ENABLED, TLC encountered a CASE with no conditions true.\n{}",
                        self.node_text(pred)
                    ));
                };
                self.enabled_node(other, acts, c, s0, s1)
            }
            OPCODE_CL | OPCODE_LAND => {
                if crate::tool::eager_args::fully_assigned(s0) {
                    if let Some(ordered) = self.reorder_conjuncts_fun(pred, c, s1) {
                        let acts1 = if ordered.len() > 1 {
                            EnabledActs::Slice {
                                preds: &ordered[1..],
                                con: c,
                                kind: 1,
                                next: &acts,
                            }
                        } else {
                            acts
                        };
                        return self.enabled_node(ordered[0], acts1, c, s0, s1);
                    }
                }
                if alen <= 1 {
                    return self.enabled_node(args[0], acts, c, s0, s1);
                }
                let acts1 = EnabledActs::Slice {
                    preds: &args[1..],
                    con: c,
                    kind: 1,
                    next: &acts,
                };
                self.enabled_node(args[0], acts1, c, s0, s1)
            }
            OPCODE_DL | OPCODE_LOR => {
                for arg in args {
                    if let Some(s2) = self.enabled_node(*arg, acts, c, s0, s1)? {
                        return Ok(Some(s2));
                    }
                }
                Ok(None)
            }
            OPCODE_FA => self.enabled_fa(pred, args, acts, c, s0, s1),
            OPCODE_ITE => {
                let s1_state = State::Fun(s1.clone());
                let guard = self.eval(args[0], c, s0, Some(&s1_state), eval_control::ENABLED)?;
                let Value::Bool(flag) = guard else {
                    return fail(format!(
                        "In computing ENABLED, a non-boolean expression({}) was used as the guard condition of an IF.\n{}",
                        guard.kind_string(),
                        self.node_text(pred)
                    ));
                };
                let idx = if flag { 1 } else { 2 };
                self.enabled_node(args[idx], acts, c, s0, s1)
            }
            OPCODE_SA => {
                if let Some(s2) = self.enabled_node(args[0], acts, c, s0, s1)? {
                    return Ok(Some(s2));
                }
                self.enabled_unchanged(args[1], acts, c, s0, s1)
            }
            OPCODE_TE | OPCODE_TF => fail(format!(
                "In computing ENABLED, TLC encountered temporal quantifier.\n{}",
                self.node_text(pred)
            )),
            OPCODE_UC => fail(format!(
                "In computing ENABLED, TLC encountered unbounded CHOOSE. Make sure that the expression is of form CHOOSE x \\in S: P(x).\n{}",
                self.node_text(pred)
            )),
            OPCODE_UE => fail(format!(
                "In computing ENABLED, TLC encountered unbounded quantifier. Make sure that the expression is of form \\E x \\in S: P(x).\n{}",
                self.node_text(pred)
            )),
            OPCODE_UF => fail(format!(
                "In computing ENABLED, TLC encountered unbounded quantifier. Make sure that the expression is of form \\A x \\in S: P(x).\n{}",
                self.node_text(pred)
            )),
            OPCODE_SF | OPCODE_WF | OPCODE_BOX | OPCODE_DIAMOND => {
                let what = match opcode {
                    OPCODE_SF => "SF",
                    OPCODE_WF => "WF",
                    OPCODE_BOX => "[]",
                    _ => "<>",
                };
                fail_params(
                    ec::TLC_ENABLED_WRONG_FORMULA,
                    &[what.to_string(), self.node_text(pred)],
                )
            }
            OPCODE_UNCHANGED => self.enabled_unchanged(args[0], acts, c, s0, s1),
            OPCODE_EQ => self.enabled_eq(pred, args, acts, c, s0, s1),
            OPCODE_IMPLIES => {
                let s1_state = State::Fun(s1.clone());
                let bval = self.eval(args[0], c, s0, Some(&s1_state), eval_control::ENABLED)?;
                let Value::Bool(flag) = bval else {
                    return fail(format!(
                        "While computing ENABLED of an expression of the form P => Q, P was {}.\n{}",
                        bval.kind_string(),
                        self.node_text(pred)
                    ));
                };
                if flag {
                    return self.enabled_node(args[1], acts, c, s0, s1);
                }
                self.enabled_acts(acts, s0, s1)
            }
            OPCODE_CDOT => self.enabled_cdot(pred, acts, c, s0, s1),
            OPCODE_LEADTO => fail(format!(
                "In computing ENABLED, TLC encountered a temporal formula (a ~> b).\n{}",
                self.node_text(pred)
            )),
            OPCODE_ARROW => fail(format!(
                "In computing ENABLED, TLC encountered a temporal formula (a -+-> formula).\n{}",
                self.node_text(pred)
            )),
            OPCODE_IN => self.enabled_in(pred, args, acts, c, s0, s1),
            OPCODE_NOP => self.enabled_node(args[0], acts, c, s0, s1),
            _ => self.enabled_bool_fallback(pred, acts, c, s0, s1),
        }
    }
}
