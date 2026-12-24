//! A geração dos sucessores por aplicação de operador (`getNextStatesAppl`): cada operador do TLA+ liga as variáveis e segue a travessia do seu jeito.
//!
//! Derivado de `tlc2/tool/impl/Tool.java (getNextStatesAppl)` do TLA+ Tools, tag v1.7.4 (commit 5a47802b). Licença MIT do original: veja
//! NOTICE.

use crate::action::Action;
use crate::context::Context;
use crate::obj::Obj;
use crate::opcode::*;
use crate::state::State;
use crate::tool::next::NextActs;
use crate::tool::{NextStateFunctor, ToolInner};
use crate::values::{LazyValue, MethodValue};
use tla_msg::ec;
use tla_sema::ast::*;
use tla_sema::graph::Nid;
use tla_value::error::{fail_params, VResult};
use tla_value::Value;

type Next<'a> = &'a mut dyn NextStateFunctor;

impl ToolInner {
    /// `getNextStatesAppl(...)`. Quem chama (`get_next_states_node`) já fez a parada dos limites e
    /// já empilhou este mesmo nó, e a pilha de chamadas não repete a mesma expressão em seguida:
    /// registrar o nó de novo aqui só custava, a cada nível da fórmula.
    pub(super) fn get_next_states_appl(
        &self,
        action: &Action,
        pred: Nid,
        acts: &NextActs<'_>,
        c: &Context,
        s0: &State,
        s1: &mut State,
        nss: Next,
    ) -> VResult<()> {
        let appl = self.sema.op_appl(pred);
        let args = &appl.operands;
        let alen = args.len();
        let op_node = appl.operator;
        let mut opcode = match self.info(pred) {
            Some(info) => info.opcode(),
            None => self.op_code_of(op_node),
        };
        if opcode == 0 {
            if let Some(info) = self.info(op_node) {
                let borrowed = c.lookup_cutoff_ref(op_node, false).or(info.tail.as_ref());
                match borrowed {
                    None if info.kind == USER_DEFINED_OP_KIND => {
                        opcode = self.op_code_of(op_node);
                        if opcode == 0 {
                            if let Some(flag) = self.eval_compiled_predicate(
                                op_node,
                                args,
                                c,
                                s0,
                                Some(s1),
                                eval_control::CLEAR,
                            )? {
                                return if flag {
                                    self.get_next_states_acts(action, acts, s0, s1, nss)
                                } else {
                                    Ok(())
                                };
                            }
                            if self.try_next_closure(action, op_node, args, acts, c, s0, s1, nss)? {
                                return Ok(());
                            }
                            let c1 = self.get_op_context(op_node, args, c, true);
                            return self.get_next_states_node(
                                action,
                                info.op_body,
                                acts,
                                &c1,
                                s0,
                                s1,
                                nss,
                            );
                        }
                    }
                    Some(Obj::Value(value)) => {
                        if let Some(lazy) = LazyValue::of(value) {
                            match lazy.get_value() {
                                Some(stored) if !lazy.is_uncachable() => {
                                    return self.finish_next_value_appl(
                                        stored, pred, args, acts, action, c, s0, s1, nss,
                                    );
                                }
                                _ => {
                                    return self.get_next_states_node(
                                        action, lazy.expr, acts, &lazy.con, s0, s1, nss,
                                    );
                                }
                            }
                        }
                        if alen > 0 && value.is_op_value() {
                            let res = self.apply_op_value(
                                value,
                                args,
                                c,
                                s0,
                                Some(s1),
                                eval_control::CLEAR,
                            )?;
                            let Value::Bool(flag) = res else {
                                return self.next_not_boolean_operator(pred, &Obj::Value(res));
                            };
                            if flag {
                                return self.get_next_states_acts(action, acts, s0, s1, nss);
                            }
                            return Ok(());
                        }
                    }
                    _ => {}
                }
            }
            if opcode == 0 {
                let mut val = self.lookup_in_state(op_node, c, s0, false);
                if let Obj::Node(node) = &val {
                    if self.is_op_def(*node) {
                        opcode = self.op_code_of(*node);
                        if opcode == 0 {
                            if let Some(flag) = self.eval_compiled_predicate(
                                *node,
                                args,
                                c,
                                s0,
                                Some(s1),
                                eval_control::CLEAR,
                            )? {
                                return if flag {
                                    self.get_next_states_acts(action, acts, s0, s1, nss)
                                } else {
                                    Ok(())
                                };
                            }
                            if self.try_next_closure(action, *node, args, acts, c, s0, s1, nss)? {
                                return Ok(());
                            }
                            let c1 = self.get_op_context(*node, args, c, true);
                            let body = self.op_body(*node);
                            return self.get_next_states_node(action, body, acts, &c1, s0, s1, nss);
                        }
                    }
                    if let Some(body) = self.thm_body(*node) {
                        let c1 = self.get_thm_op_context(*node, args, c, true);
                        return self.get_next_states_node(action, body, acts, &c1, s0, s1, nss);
                    }
                }
                if let Obj::Value(value) = &val {
                    if let Some(lazy) = LazyValue::of(value) {
                        match lazy.get_value() {
                            Some(stored) if !lazy.is_uncachable() => val = Obj::Value(stored),
                            _ => {
                                return self.get_next_states_node(
                                    action, lazy.expr, acts, &lazy.con, s0, s1, nss,
                                )
                            }
                        }
                    }
                }
                if opcode == 0 {
                    return match val {
                        Obj::Value(value) => self.finish_next_value_appl(
                            value, pred, args, acts, action, c, s0, s1, nss,
                        ),
                        other => self.next_not_boolean_operator(pred, &other),
                    };
                }
            }
        }
        self.get_next_states_switch(action, pred, acts, c, s0, s1, nss, opcode)
    }

    #[allow(clippy::too_many_arguments)]
    #[inline]
    fn finish_next_value_appl(
        &self,
        mut value: Value,
        pred: Nid,
        args: &[Nid],
        acts: &NextActs<'_>,
        action: &Action,
        c: &Context,
        s0: &State,
        s1: &mut State,
        nss: Next,
    ) -> VResult<()> {
        if args.is_empty() {
            if MethodValue::of(&value).is_some() {
                value = value.apply_args_with(&[], eval_control::CLEAR)?;
            }
        } else if value.is_op_value() {
            value = self.apply_op_value(&value, args, c, s0, Some(s1), eval_control::CLEAR)?;
        }
        let Value::Bool(flag) = value else {
            return self.next_not_boolean_operator(pred, &Obj::Value(value));
        };
        if flag {
            return self.get_next_states_acts(action, acts, s0, s1, nss);
        }
        Ok(())
    }

    /// O operador que o contexto define não deu um booleano.
    #[cold]
    #[inline(never)]
    fn next_not_boolean_operator(&self, pred: Nid, other: &Obj) -> VResult<()> {
        let shown = match other {
            Obj::Value(value) => value.text()?,
            Obj::Node(node) => self.node_text(*node),
        };
        fail_params(
            ec::TLC_EXPECTED_EXPRESSION_IN_COMPUTING,
            &[
                "next states".to_string(),
                "boolean".to_string(),
                shown,
                self.node_text(pred),
            ],
        )
    }

    /// O despacho por código de operador: cada operador está numa função própria, e as mensagens de
    /// erro ficam fora do caminho quente. Com tudo num só corpo o quadro passava de 700 bytes e
    /// cada nível da fórmula salvava e restaurava todos os registradores.
    #[allow(clippy::too_many_arguments)]
    fn get_next_states_switch(
        &self,
        action: &Action,
        pred: Nid,
        acts: &NextActs<'_>,
        c: &Context,
        s0: &State,
        s1: &mut State,
        nss: Next,
        opcode: i32,
    ) -> VResult<()> {
        match opcode {
            OPCODE_CL | OPCODE_LAND => self.next_conjunction(action, pred, acts, c, s0, s1, nss),
            OPCODE_DL | OPCODE_LOR => self.next_disjunction(action, pred, acts, c, s0, s1, nss),
            OPCODE_BE => self.next_exists(action, pred, acts, c, s0, s1, nss),
            OPCODE_BF => self.next_forall(action, pred, acts, c, s0, s1, nss),
            OPCODE_FA => self.next_function_application(action, pred, acts, c, s0, s1, nss),
            OPCODE_AA => self.next_angle_action(action, pred, acts, c, s0, s1, nss),
            OPCODE_SA => self.next_square_action(action, pred, acts, c, s0, s1, nss),
            OPCODE_ITE => self.next_if_then_else(action, pred, acts, c, s0, s1, nss),
            OPCODE_CASE => self.next_case(action, pred, acts, c, s0, s1, nss),
            OPCODE_EQ => self.next_equals(action, pred, acts, c, s0, s1, nss),
            OPCODE_IN => self.next_member(action, pred, acts, c, s0, s1, nss),
            OPCODE_IMPLIES => self.next_implies(action, pred, acts, c, s0, s1, nss),
            OPCODE_UNCHANGED => {
                let args = &self.sema.op_appl(pred).operands;
                self.process_unchanged(action, args[0], acts, c, s0, s1, nss)
            }
            OPCODE_CDOT => self.next_cdot(action, pred, acts, c, s0, s1, nss),
            OPCODE_NOP => {
                let args = &self.sema.op_appl(pred).operands;
                self.get_next_states_node(action, args[0], acts, c, s0, s1, nss)
            }
            _ => self.next_boolean_expression(action, pred, acts, c, s0, s1, nss),
        }
    }

    fn next_conjunction(
        &self,
        action: &Action,
        pred: Nid,
        acts: &NextActs<'_>,
        c: &Context,
        s0: &State,
        s1: &mut State,
        nss: Next,
    ) -> VResult<()> {
        if let Some(ordered) = self.reorder_conjuncts(pred, c, s1) {
            let acts1 = if ordered.len() > 1 {
                NextActs::Slice {
                    preds: &ordered[1..],
                    con: c,
                    kind: 1,
                    next: acts,
                }
            } else {
                *acts
            };
            return self.get_next_states_node(action, ordered[0], &acts1, c, s0, s1, nss);
        }
        let args = &self.sema.op_appl(pred).operands;
        let acts1 = if args.len() > 1 {
            NextActs::Slice {
                preds: &args[1..],
                con: c,
                kind: 1,
                next: acts,
            }
        } else {
            *acts
        };
        self.get_next_states_node(action, args[0], &acts1, c, s0, s1, nss)
    }
}
