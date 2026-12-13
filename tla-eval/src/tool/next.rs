//! A geração dos sucessores (`getNextStates`): percorre a ação ligando as variáveis com linha, na ordem em que as igualdades e pertinências as definem, e entrega cada estado completo; o `UNCHANGED` copia os valores do estado de origem.
//!
//! Derivado de `tlc2/tool/impl/Tool.java (getNextStates, getNextStatesAppl, processUnchanged)` do TLA+ Tools, tag v1.7.4 (commit 5a47802b). Licença MIT do original: veja
//! NOTICE.

use crate::lock::lock;
use std::sync::Arc;

use tla_msg::ec;
use tla_sema::ast::*;
use tla_sema::graph::{Data, Nid};
use tla_value::error::{fail, fail_params, VResult};
use tla_value::Value;

use crate::action::{item_kind, Action};
use crate::context::Context;
use crate::opcode::*;
use crate::state::{State, StateMut};
use crate::tool::{NextStateFunctor, ToolInner};

type Next<'a> = &'a mut dyn NextStateFunctor;

/// A pilha de itens de ação na geração de sucessores: vive na pilha de chamadas, sem alocar `Arc`
/// nem clonar `Context` a cada conjunção ou `UNCHANGED <<...>>`.
#[derive(Clone, Copy)]
pub(super) enum NextActs<'a> {
    Empty,
    Slice {
        preds: &'a [Nid],
        con: &'a Context,
        kind: i32,
        next: &'a NextActs<'a>,
    },
    Many {
        items: &'a [(Nid, Context)],
        next: &'a NextActs<'a>,
    },
}

impl<'a> NextActs<'a> {
    #[inline]
    pub const fn empty() -> NextActs<'a> {
        NextActs::Empty
    }

    #[inline]
    pub fn split(&self) -> Option<(Nid, &'a Context, i32, NextActs<'a>)> {
        match *self {
            NextActs::Empty => None,
            NextActs::Slice {
                preds,
                con,
                kind,
                next,
            } => {
                let (&first, rest) = preds.split_first()?;
                let tail = if rest.is_empty() {
                    *next
                } else {
                    NextActs::Slice {
                        preds: rest,
                        con,
                        kind: if kind > 0 { kind + 1 } else { kind },
                        next,
                    }
                };
                Some((first, con, kind, tail))
            }
            NextActs::Many { items, next } => {
                let ((first_pred, first_con), rest) = items.split_first()?;
                let tail = if rest.is_empty() {
                    *next
                } else {
                    NextActs::Many { items: rest, next }
                };
                Some((*first_pred, first_con, item_kind::PRED, tail))
            }
        }
    }
}

impl ToolInner {
    /// `getNextStates(functor, state)`: os sucessores de `state` por cada ação do `Next`.
    pub fn get_next_states(&self, functor: Next, state: &State) -> VResult<()> {
        // Depois de `freeze` as ações ficam na tabela congelada e a expansão não toma a trava nem
        // clona o vetor a cada estado (CD-TLARS-091).
        if let Some(frozen) = self.frozen() {
            return self.get_next_states_all(&frozen.actions, functor, state);
        }
        let actions = lock(&self.spec).actions.clone();
        self.get_next_states_all(&actions, functor, state)
    }

    fn get_next_states_all(&self, actions: &[Action], functor: Next, state: &State) -> VResult<()> {
        struct Counting<'a> {
            inner: &'a mut dyn NextStateFunctor,
            n: u64,
        }
        impl NextStateFunctor for Counting<'_> {
            fn add_next(
                &mut self,
                current: &State,
                action: &Action,
                successor: Arc<StateMut>,
            ) -> VResult<()> {
                self.n += 1;
                self.inner.add_next(current, action, successor)
            }
        }
        let mut s1 = State::Mut(Arc::new(StateMut::empty()));
        for action in actions {
            let entered = crate::coverage::enter(action.pred);
            crate::coverage::descend(action.pred);
            let mut counter = Counting {
                inner: functor,
                n: 0,
            };
            let _frames = crate::callstack::enter_substs(&action.substs);
            let result = if action.substs.is_empty() {
                self.get_next_states_node(
                    action,
                    action.pred,
                    &NextActs::empty(),
                    &action.con,
                    state,
                    &mut s1,
                    &mut counter,
                )
            } else {
                let con = self.action_context(action, false);
                self.get_next_states_node(
                    action,
                    action.pred,
                    &NextActs::empty(),
                    &con,
                    state,
                    &mut s1,
                    &mut counter,
                )
            };
            // `Tool.getNextStates:846` e `Worker.addElement:332`: uma por sucessor produzido.
            crate::coverage::next_invocations(counter.n);
            crate::coverage::exit(entered);
            result?;
        }
        Ok(())
    }

    /// `getNextStates(action, state)`: todos os sucessores de `state` por essa ação, num vetor,
    /// na ordem em que são gerados. É o que o jar usa para refazer um estado do traço e para
    /// reexecutar uma expansão com a pilha de chamadas.
    pub fn get_next_states_of_action(
        &self,
        action: &Action,
        state: &State,
    ) -> VResult<Vec<Arc<StateMut>>> {
        struct Collect(Vec<Arc<StateMut>>);
        impl NextStateFunctor for Collect {
            fn add_next(
                &mut self,
                _current: &State,
                _action: &Action,
                successor: Arc<StateMut>,
            ) -> VResult<()> {
                self.0.push(successor);
                Ok(())
            }
        }
        let entered = crate::coverage::enter(action.pred);
        crate::coverage::descend(action.pred);
        let mut collected = Collect(Vec::new());
        let mut s1 = State::Mut(Arc::new(StateMut::empty()));
        let con = self.action_context(action, false);
        let _frames = crate::callstack::enter_substs(&action.substs);
        let result = self.get_next_states_node(
            action,
            action.pred,
            &NextActs::empty(),
            &con,
            state,
            &mut s1,
            &mut collected,
        );
        // `Tool.getNextStates(action, state)` (`Tool.java:763`): a raiz conta os sucessores.
        crate::coverage::root_invocations(collected.0.len() as u64);
        crate::coverage::exit(entered);
        result?;
        Ok(collected.0)
    }

    /// `getNextStates(action, pred, acts, c, s0, s1, nss)`.
    pub(super) fn get_next_states_node(
        &self,
        action: &Action,
        pred: Nid,
        acts: &NextActs<'_>,
        c: &Context,
        s0: &State,
        s1: &mut State,
        nss: Next,
    ) -> VResult<()> {
        crate::callstack::guard()?;
        if !crate::callstack::recording_threads() {
            return self.get_next_states_node_impl(action, pred, acts, c, s0, s1, nss);
        }
        let _frame = crate::callstack::enter(pred);
        let result = self.get_next_states_node_impl(action, pred, acts, c, s0, s1, nss);
        if let Err(error) = &result {
            crate::callstack::note_error(error.class);
        }
        result
    }

    fn get_next_states_node_impl(
        &self,
        action: &Action,
        pred: Nid,
        acts: &NextActs<'_>,
        c: &Context,
        s0: &State,
        s1: &mut State,
        nss: Next,
    ) -> VResult<()> {
        match self.sema.kind(pred) {
            OP_APPL_KIND => self.get_next_states_appl(action, pred, acts, c, s0, s1, nss),
            LET_IN_KIND => self.get_next_states_let(action, pred, acts, c, s0, s1, nss),
            SUBST_IN_KIND | AP_SUBST_IN_KIND => {
                self.get_next_states_subst(action, pred, acts, c, s0, s1, nss)
            }
            LABEL_KIND => {
                let body = self.sema.label_body(pred);
                self.get_next_states_node(action, body, acts, c, s0, s1, nss)
            }
            _ => self.next_not_boolean_relation(pred),
        }
    }

    /// `SubstInNode`: as substituições do `INSTANCE` ligam os parâmetros antes do corpo. Fora da
    /// função do nó para não inchar o quadro dela, que cada nível da fórmula paga.
    #[inline(never)]
    fn get_next_states_let(
        &self,
        action: &Action,
        pred: Nid,
        acts: &NextActs<'_>,
        c: &Context,
        s0: &State,
        s1: &mut State,
        nss: Next,
    ) -> VResult<()> {
        let Data::LetIn(let_in) = &self.sema.node(pred).data else {
            unreachable!("LetInNode")
        };
        if crate::callstack::recording_threads() || crate::coverage::enabled() {
            return self.get_next_states_node(action, let_in.body, acts, c, s0, s1, nss);
        }
        let (pure_mask, strict_mask, plan) = self.info(pred).map_or((0, 0, None), |info| {
            (info.let_pure_mask, info.let_strict_mask, info.let_plan)
        });
        if pure_mask == 0 {
            return self.get_next_states_node(action, let_in.body, acts, c, s0, s1, nss);
        }
        let mut c1 = c.clone();
        if let Some(plan) = plan {
            if plan.prefix_len > 0 {
                if strict_mask != 0 {
                    self.bind_let_mask(
                        &let_in.op_defs,
                        strict_mask,
                        strict_mask,
                        0,
                        &mut c1,
                        s0,
                        Some(s1),
                        eval_control::CLEAR,
                    )?;
                }
                let body_args = &self.sema.op_appl(let_in.body).operands;
                let prefix = plan.prefix_len as usize;
                let rem_mask = pure_mask & !strict_mask;
                for &guard_node in body_args.iter().take(prefix) {
                    let bval =
                        self.eval_bool_fast(guard_node, &c1, s0, Some(s1), eval_control::CLEAR)?;
                    match bval {
                        Value::Bool(true) => {}
                        Value::Bool(false) => return Ok(()),
                        _ => {
                            return fail_params(
                                ec::TLC_EXPECTED_EXPRESSION_IN_COMPUTING,
                                &[
                                    "next states".to_string(),
                                    "boolean".to_string(),
                                    bval.text()?,
                                    self.node_text(guard_node),
                                ],
                            );
                        }
                    }
                }
                if prefix == body_args.len() {
                    return self.get_next_states_acts(action, acts, s0, s1, nss);
                }
                if rem_mask != 0 {
                    self.bind_let_mask(
                        &let_in.op_defs,
                        rem_mask,
                        plan.post_strict_mask,
                        plan.skip_lazy_mask,
                        &mut c1,
                        s0,
                        Some(s1),
                        eval_control::CLEAR,
                    )?;
                }
                if prefix + 1 == body_args.len() {
                    return self.get_next_states_node(
                        action,
                        body_args[prefix],
                        acts,
                        &c1,
                        s0,
                        s1,
                        nss,
                    );
                }
                let acts1 = NextActs::Slice {
                    preds: &body_args[prefix + 1..],
                    con: &c1,
                    kind: 1,
                    next: acts,
                };
                return self.get_next_states_node(
                    action,
                    body_args[prefix],
                    &acts1,
                    &c1,
                    s0,
                    s1,
                    nss,
                );
            }
            self.bind_let_mask(
                &let_in.op_defs,
                pure_mask,
                strict_mask,
                plan.skip_lazy_mask,
                &mut c1,
                s0,
                Some(s1),
                eval_control::CLEAR,
            )?;
            return self.get_next_states_node(action, let_in.body, acts, &c1, s0, s1, nss);
        }
        self.bind_let_mask(
            &let_in.op_defs,
            pure_mask,
            strict_mask,
            0,
            &mut c1,
            s0,
            Some(s1),
            eval_control::CLEAR,
        )?;
        self.get_next_states_node(action, let_in.body, acts, &c1, s0, s1, nss)
    }

    #[inline(never)]
    fn get_next_states_subst(
        &self,
        action: &Action,
        pred: Nid,
        acts: &NextActs<'_>,
        c: &Context,
        s0: &State,
        s1: &mut State,
        nss: Next,
    ) -> VResult<()> {
        let (substs, body) = match &self.sema.node(pred).data {
            Data::SubstIn(subst) | Data::ApSubstIn(subst) => (&subst.substs, subst.body),
            _ => unreachable!("SubstInNode"),
        };
        let mut c1 = c.clone();
        for sub in substs {
            c1 = c1.cons(sub.op, self.get_val(sub.expr, c, false));
        }
        self.get_next_states_node(action, body, acts, &c1, s0, s1, nss)
    }

    /// O nó não é uma fórmula booleana.
    #[cold]
    #[inline(never)]
    fn next_not_boolean_relation(&self, pred: Nid) -> VResult<()> {
        fail(format!(
            "The next state relation is not a boolean expression.\n{}",
            self.node_text(pred)
        ))
    }

    /// `getNextStates(action, acts, s0, s1, nss)` (`getNextStates0`): o que falta fazer depois de
    /// uma ligação. Um sucessor completo vai a `nss`; a travessia segue no mesmo estado e a
    /// fotografia que o sucessor guardou diverge na primeira escrita (`Arc::make_mut`), como a
    /// cópia do original.
    pub(super) fn get_next_states_acts(
        &self,
        action: &Action,
        acts: &NextActs<'_>,
        s0: &State,
        s1: &mut State,
        nss: Next,
    ) -> VResult<()> {
        let Some((pred, c, kind, acts1)) = acts.split() else {
            // O sucessor fica com a fotografia; a próxima escrita da travessia copia-a
            // (`Arc::make_mut`), que é a cópia que o original faz ao entregar o estado.
            nss.add_next(s0, action, Arc::clone(s1.as_mut_arc()))?;
            return Ok(());
        };
        if s1.all_assigned() {
            return self.get_next_states_all_assigned(action, acts, s0, s1, nss);
        }
        if kind > 0 || kind == item_kind::PRED {
            return self.get_next_states_node(action, pred, &acts1, c, s0, s1, nss);
        }
        if kind == item_kind::UNCHANGED {
            return self.process_unchanged(action, pred, &acts1, c, s0, s1, nss);
        }
        self.get_next_states_changed(action, pred, &acts1, c, s0, s1, nss)
    }

    /// O item `<<A>>_v` da lista: o passo só vale se `v` mudou. Raro, e fora de
    /// `get_next_states_acts` para o quadro dessa função, que a travessia da lista paga a cada
    /// conjunto, não carregar as duas avaliações.
    #[inline(never)]
    fn get_next_states_changed(
        &self,
        action: &Action,
        pred: Nid,
        acts1: &NextActs<'_>,
        c: &Context,
        s0: &State,
        s1: &mut State,
        nss: Next,
    ) -> VResult<()> {
        let empty = self.empty_state();
        let v1 = self.eval(pred, c, s0, Some(&empty), eval_control::CLEAR)?;
        let v2 = self.eval(pred, c, s1, Some(&empty), eval_control::CLEAR)?;
        if !v1.equals(&v2)? {
            return self.get_next_states_acts(action, acts1, s0, s1, nss);
        }
        Ok(())
    }

    /// A guarda que não é booleana, depois que todas as variáveis foram ligadas.
    #[cold]
    #[inline(never)]
    pub(super) fn next_not_boolean_guard<T>(&self, pred: Nid, bval: &Value) -> VResult<T> {
        fail_params(
            ec::TLC_EXPECTED_EXPRESSION_IN_COMPUTING,
            &[
                "next states".to_string(),
                "boolean".to_string(),
                bval.text()?,
                self.node_text(pred),
            ],
        )
    }

    fn get_next_states_all_assigned(
        &self,
        action: &Action,
        acts: &NextActs<'_>,
        s0: &State,
        s1: &mut State,
        nss: Next,
    ) -> VResult<()> {
        let mut rest = *acts;
        while let Some((pred, c, kind, next_rest)) = rest.split() {
            if kind > 0 || kind == item_kind::PRED {
                let bval = self.eval(pred, c, s0, Some(s1), eval_control::CLEAR)?;
                let Value::Bool(flag) = bval else {
                    return self.next_not_boolean_guard(pred, &bval);
                };
                if !flag {
                    return Ok(());
                }
            } else if kind == item_kind::UNCHANGED {
                return self.process_unchanged(action, pred, &next_rest, c, s0, s1, nss);
            } else {
                let empty = self.empty_state();
                let v1 = self.eval(pred, c, s0, Some(&empty), eval_control::CLEAR)?;
                let v2 = self.eval(pred, c, s1, Some(&empty), eval_control::CLEAR)?;
                if v1.equals(&v2)? {
                    return Ok(());
                }
            }
            rest = next_rest;
        }
        nss.add_next(s0, action, Arc::clone(s1.as_mut_arc()))?;
        Ok(())
    }

    /// `(BoolValue) bval`: um valor que não é booleano é `ClassCastException`.
    pub(super) fn bool_cast(value: &Value) -> bool {
        match value {
            Value::Bool(flag) => *flag,
            _ => panic!("ClassCastException: o valor não é um booleano"),
        }
    }
}
