//! O fim da travessia dos sucessores: o item `<<A>>_v`, a guarda não booleana e o ramo em que todas as variáveis já têm valor.
//!
//! Derivado de `tlc2/tool/impl/Tool.java (getNextStates0)` do TLA+ Tools, tag v1.7.4 (commit 5a47802b). Licença MIT do original: veja
//! NOTICE.

use std::sync::Arc;

use tla_msg::ec;
use tla_sema::graph::Nid;
use tla_value::error::{fail_params, VResult};
use tla_value::Value;

use crate::action::{item_kind, Action};
use crate::context::Context;
use crate::opcode::eval_control;
use crate::state::State;
use crate::tool::next::NextActs;
use crate::tool::{NextStateFunctor, ToolInner};

type Next<'a> = &'a mut dyn NextStateFunctor;

impl ToolInner {
    /// O item `<<A>>_v` da lista: o passo só vale se `v` mudou. Raro, e fora de
    /// `get_next_states_acts` para o quadro dessa função, que a travessia da lista paga a cada
    /// conjunto, não carregar as duas avaliações.
    #[inline(never)]
    pub(super) fn get_next_states_changed(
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

    pub(super) fn get_next_states_all_assigned(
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
