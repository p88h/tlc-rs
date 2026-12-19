//! A divisão do `Next` em ações: o maior prefixo de disjunções e de quantificações existenciais vira uma lista de ações, que o gerador de sucessores percorre uma a uma.
//!
//! Derivado de `tlc2/tool/impl/Tool.java (getActions, getActionsAppl)` do TLA+ Tools, tag v1.7.4 (commit 5a47802b). Licença MIT do original: veja
//! NOTICE.

use crate::lock::lock;
use tla_sema::ast::*;
use tla_sema::graph::{Data, Nid};
use tla_value::error::{catch_throwable, fail, VResult};

use crate::action::Action;
use crate::context::Context;
use crate::obj::Obj;
use crate::opcode::*;
use crate::tool::ToolInner;

impl ToolInner {
    /// O construtor de `Tool`: as ações em que o `Next` se divide (nenhuma se não há `Next`).
    pub(super) fn split_actions(&self) -> VResult<()> {
        let next = lock(&self.spec).next_pred.clone();
        let mut found: Vec<Action> = Vec::new();
        if let Some(next) = next {
            self.actions_of_next(&next, &mut found)?;
        }
        for (index, action) in found.iter_mut().enumerate() {
            action.id = index;
        }
        lock(&self.spec).actions = found;
        Ok(())
    }

    /// `getActions(next)`: um `SubstInNode` sem substituições passa para o corpo; o primeiro com
    /// substituições faz da fórmula inteira (dali para dentro) uma ação só.
    fn actions_of_next(&self, next: &Action, out: &mut Vec<Action>) -> VResult<()> {
        for (index, sn) in next.substs.iter().enumerate() {
            if !self.sema.subst_in_substs(*sn).is_empty() {
                let mut single = next.clone();
                single.substs = next.substs[index..].to_vec();
                out.push(single);
                return Ok(());
            }
        }
        self.get_actions(next.pred, &next.con, next.op_def, out)
    }

    /// `getActions(next, con, opDefNode)`.
    fn get_actions(
        &self,
        node: Nid,
        con: &Context,
        op_def: Option<Nid>,
        out: &mut Vec<Action>,
    ) -> VResult<()> {
        match self.sema.kind(node) {
            OP_APPL_KIND => self.get_actions_appl(node, con, op_def, out),
            LET_IN_KIND => self.get_actions(self.sema.let_in_body(node), con, op_def, out),
            SUBST_IN_KIND | AP_SUBST_IN_KIND => {
                let (substs, body) = match &self.sema.node(node).data {
                    Data::SubstIn(subst) | Data::ApSubstIn(subst) => {
                        (subst.substs.len(), subst.body)
                    }
                    _ => unreachable!("SubstInNode"),
                };
                if substs == 0 {
                    self.get_actions(body, con, op_def, out)
                } else {
                    out.push(self.make_action(node, con, op_def));
                    Ok(())
                }
            }
            LABEL_KIND => self.get_actions(self.sema.label_body(node), con, op_def, out),
            _ => fail(format!(
                "The next state relation is not a boolean expression.\n{}",
                self.node_text(node)
            )),
        }
    }

    fn make_action(&self, pred: Nid, con: &Context, op_def: Option<Nid>) -> Action {
        match op_def {
            Some(def) => Action::named(pred, con.clone(), def, self.name_tok(def)),
            None => Action::unnamed(pred, con.clone()),
        }
    }

    /// `getActionsAppl(next, con, actionName)`.
    fn get_actions_appl(
        &self,
        node: Nid,
        con: &Context,
        action_name: Option<Nid>,
        out: &mut Vec<Action>,
    ) -> VResult<()> {
        let appl = self.sema.op_appl(node).clone();
        let args = &appl.operands;
        let op_node = appl.operator;
        let mut opcode = op_code(&self.sema.name(op_node));
        if opcode == 0 {
            if let Obj::Node(def) = self.lookup(op_node, con, false) {
                if self.sema.is_op_def(def) {
                    opcode = op_code(&self.sema.name(def));
                    if opcode == 0 && self.expand_user_operator(def, args, con, out) {
                        return Ok(());
                    }
                }
            }
            if opcode == 0 {
                if !self.sema.is_op_def(op_node) {
                    panic!("ClassCastException: o operador não é um OpDefNode");
                }
                out.push(self.make_action(node, con, Some(op_node)));
                return Ok(());
            }
        }
        match opcode {
            OPCODE_BE => {
                let count = out.len();
                let contexts_result = catch_throwable(|| {
                    let empty = self.empty_state();
                    let mut contexts =
                        self.contexts(node, con, &empty, Some(&empty), eval_control::CLEAR)?;
                    while let Some(econ) = contexts.next_context()? {
                        self.get_actions(args[0], &econ, action_name, out)?;
                    }
                    Ok(())
                });
                if contexts_result.is_err() {
                    out.truncate(count);
                    out.push(self.make_action(node, con, action_name));
                }
                Ok(())
            }
            OPCODE_DL | OPCODE_LOR => {
                for arg in args {
                    self.get_actions(*arg, con, action_name, out)?;
                }
                Ok(())
            }
            _ => {
                out.push(self.make_action(node, con, action_name));
                Ok(())
            }
        }
    }

    /// Um operador definido pelo usuário, chamado com argumentos constantes: o corpo dele é
    /// dividido no contexto com os argumentos avaliados. Qualquer exceção é engolida (e o que o
    /// corpo já tinha acrescentado fica). Devolve `true` se o corpo foi dividido.
    fn expand_user_operator(
        &self,
        def: Nid,
        args: &[Nid],
        con: &Context,
        out: &mut Vec<Action>,
    ) -> bool {
        let attempt = catch_throwable(|| {
            let formals = self.sema.op_def(def).params.clone().unwrap_or_default();
            let mut arg_level = 0;
            for arg in args {
                arg_level = self.sema.node(*arg).lvl.level;
                if arg_level != 0 {
                    break;
                }
            }
            if arg_level != 0 {
                return Ok(false);
            }
            let empty = self.empty_state();
            let mut con1 = con.clone();
            for (index, arg) in args.iter().enumerate() {
                let aval = self.eval(*arg, con, &empty, Some(&empty), eval_control::CLEAR)?;
                let Some(formal) = formals.get(index) else {
                    panic!(
                        "ArrayIndexOutOfBoundsException: Index {index} out of bounds for length {}",
                        formals.len()
                    )
                };
                con1.push(*formal, Obj::Value(aval));
            }
            self.get_actions(self.sema.op_def(def).body, &con1, Some(def), out)?;
            Ok(true)
        });
        matches!(attempt, Ok(true))
    }
}
