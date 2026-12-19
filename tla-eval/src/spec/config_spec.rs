//! A leitura de `SPECIFICATION` e de `PROPERTY`: decompõe a fórmula temporal em predicado inicial, relação de próximo estado, condições de justiça, invariantes e propriedades a verificar.
//!
//! Derivado de `tlc2/tool/impl/SpecProcessor.java (processConfigSpec, processConfigProps)` e `tlc2/tool/Specs.java (addSubsts)` do TLA+ Tools, tag v1.7.4 (commit 5a47802b). Licença MIT do original: veja
//! NOTICE.

use crate::lock::lock;
use tla_msg::{ec, sink};
use tla_sema::ast::*;
use tla_sema::graph::{Data, Nid};
use tla_value::error::{catch_throwable, fail_code, fail_params, VResult};
use tla_value::Value;

use crate::action::Action;
use crate::context::Context;
use crate::obj::Obj;
use crate::opcode::*;
use crate::tool::ToolInner;
use crate::values::LazyValue;

impl ToolInner {
    /// `new Action(Specs.addSubsts(pred, subs), c, opDef)`: as substituições dos `INSTANCE` por
    /// onde a fórmula passou ficam na ação, do `INSTANCE` mais externo ao mais interno.
    fn pred_action(&self, pred: Nid, c: &Context, subs: &[Nid], op_def: Option<Nid>) -> Action {
        let action = match op_def {
            Some(def) => Action::named(pred, c.clone(), def, self.name_tok(def)),
            None => Action::unnamed(pred, c.clone()),
        };
        action.with_substs(subs.to_vec())
    }

    /// Um valor booleano `TRUE` (`IBoolValue` com `val`).
    fn is_true(obj: &Obj) -> Option<bool> {
        match obj {
            Obj::Value(Value::Bool(flag)) => Some(*flag),
            _ => None,
        }
    }

    /// `processConfigSpec(pred, c, subs)`.
    pub(super) fn process_config_spec(&self, pred: Nid, c: &Context, subs: &[Nid]) -> VResult<()> {
        if self.sema.kind(pred) == SUBST_IN_KIND {
            let mut deeper = subs.to_vec();
            deeper.push(pred);
            return self.process_config_spec(self.sema.subst_in_body(pred), c, &deeper);
        }
        if self.sema.kind(pred) == OP_APPL_KIND {
            let appl = self.sema.op_appl(pred).clone();
            let args = &appl.operands;
            if args.is_empty() {
                return self.process_config_spec_name(appl.operator, c, subs);
            }
            let opcode = op_code(&self.sema.name(appl.operator));
            if opcode == OPCODE_TE || opcode == OPCODE_TF {
                return fail_params(ec::TLC_SPECIFICATION_FEATURES_TEMPORAL_QUANTIFIER, &[]);
            }
            if opcode == OPCODE_CL || opcode == OPCODE_LAND {
                for arg in args {
                    self.process_config_spec(*arg, c, subs)?;
                }
                return Ok(());
            }
            if opcode == OPCODE_BOX {
                return self.process_config_spec_box(pred, args[0], c, subs);
            }
            if opcode == OPCODE_NOP {
                return self.process_config_spec(args[0], c, subs);
            }
        }
        let level = self.get_level_bound(pred, c);
        if level <= 1 {
            let action = self.pred_action(pred, c, subs, None);
            lock(&self.spec).init_preds.push(action);
        } else if level == 3 {
            let action = self.pred_action(pred, c, subs, None);
            lock(&self.spec)
                .temporals
                .push((action, self.node_text(pred)));
        } else {
            return fail_code(ec::TLC_CANT_HANDLE_CONJUNCT, self.node_text(pred));
        }
        Ok(())
    }

    /// Um nome sem argumentos dentro da fórmula: a definição dele, ou o valor `TRUE`.
    fn process_config_spec_name(&self, op_node: Nid, c: &Context, subs: &[Nid]) -> VResult<()> {
        let name = self.sema.name(op_node).to_string();
        let val = self.lookup(op_node, c, false);
        match &val {
            Obj::Node(def) if self.sema.is_op_def(*def) => {
                if self.sema.arity(*def) != 0 {
                    return fail_params(ec::TLC_CONFIG_OP_NO_ARGS, &[name]);
                }
                let body = self.sema.op_def(*def).body;
                if self.get_level_bound(body, c) == 1 {
                    let action = self.pred_action(body, c, subs, Some(*def));
                    lock(&self.spec).init_preds.push(action);
                    Ok(())
                } else {
                    self.process_config_spec(body, c, subs)
                }
            }
            other => match Self::is_true(other) {
                Some(true) => Ok(()),
                Some(false) => fail_code(ec::TLC_CONFIG_SPEC_IS_TRIVIAL, name),
                None => fail_params(
                    ec::TLC_CONFIG_OP_IS_EQUAL,
                    &[name, self.obj_text(other)?, "spec".to_string()],
                ),
            },
        }
    }

    /// `[]` na fórmula: `[][A]_v` dá a relação de próximo estado, e qualquer outra coisa é uma
    /// condição temporal.
    fn process_config_spec_box(
        &self,
        pred: Nid,
        box_arg: Nid,
        c: &Context,
        subs: &[Nid],
    ) -> VResult<()> {
        if self.is_square_action(box_arg) {
            let inner = self.sema.op_appl(box_arg).operands.clone();
            let (arg, subscript) = (inner[0], inner[1]);
            self.check_subscript(subscript, c, subs);
            if lock(&self.spec).next_pred.is_some() {
                return fail_params(ec::TLC_CANT_HANDLE_TOO_MANY_NEXT_STATE_RELS, &[]);
            }
            let action = self.pred_action(arg, c, subs, None);
            lock(&self.spec).next_pred = Some(action);
        } else {
            let action = self.pred_action(pred, c, subs, None);
            lock(&self.spec)
                .temporals
                .push((action, self.node_text(pred)));
        }
        Ok(())
    }

    /// `boxArg instanceof OpApplNode` com o operador `[A]_v`.
    fn is_square_action(&self, node: Nid) -> bool {
        self.sema.kind(node) == OP_APPL_KIND
            && op_code(&self.sema.name(self.sema.op_appl(node).operator)) == OPCODE_SA
    }

    /// O subscrito de `[A]_v` tem de conter todas as variáveis de estado; senão o TLC avisa.
    fn check_subscript(&self, subscript: Nid, c: &Context, subs: &[Nid]) {
        let mut c1 = c.clone();
        for sn in subs.iter().rev() {
            for sub in self.sema.subst_in_substs(*sn) {
                c1.push(sub.op, self.get_val(sub.expr, c, false));
            }
        }
        let mut found: Vec<Nid> = Vec::new();
        let collected = catch_throwable(|| self.collect_subscript_vars(subscript, &c1, &mut found));
        if collected.is_err() {
            sink::print_warning(ec::TLC_COULD_NOT_DETERMINE_SUBSCRIPT, &[]);
            return;
        }
        let variables = lock(&self.spec).variables.clone();
        for variable in variables {
            if !found.contains(&variable) {
                sink::print_warning(
                    ec::TLC_SUBSCRIPT_CONTAIN_NO_STATE_VAR,
                    &[self.sema.name(variable).to_string()],
                );
            }
        }
    }

    /// `SubscriptCollector.enter(subscript, c)`: as variáveis que aparecem (em tuplas aninhadas)
    /// no subscrito; as que aparecem em outras expressões são ignoradas.
    fn collect_subscript_vars(
        &self,
        subscript: Nid,
        c: &Context,
        found: &mut Vec<Nid>,
    ) -> VResult<()> {
        if let Some(var) = self.get_var(subscript, c, false) {
            found.push(var);
            return Ok(());
        }
        match self.sema.kind(subscript) {
            OP_APPL_KIND => {
                let appl = self.sema.op_appl(subscript).clone();
                let opcode = op_code(&self.sema.name(appl.operator));
                if opcode == OPCODE_TUP {
                    for arg in &appl.operands {
                        self.collect_subscript_vars(*arg, c, found)?;
                    }
                    return Ok(());
                }
                if opcode != 0 {
                    return Ok(());
                }
                match self.lookup(appl.operator, c, false) {
                    Obj::Node(def) if self.sema.is_op_def(def) => {
                        let c1 = self.get_op_context(def, &appl.operands, c, false);
                        self.collect_subscript_vars(self.sema.op_def(def).body, &c1, found)
                    }
                    Obj::Value(value) => match LazyValue::of(&value) {
                        Some(lazy) => self.collect_subscript_vars(lazy.expr, &lazy.con, found),
                        None => Ok(()),
                    },
                    Obj::Node(_) => Ok(()),
                }
            }
            SUBST_IN_KIND => {
                let Data::SubstIn(subst) = &self.sema.node(subscript).data else {
                    unreachable!("SubstInNode")
                };
                let mut c1 = c.clone();
                for sub in &subst.substs {
                    c1.push(sub.op, self.get_val(sub.expr, c, false));
                }
                self.collect_subscript_vars(subst.body, &c1, found)
            }
            LET_IN_KIND => self.collect_subscript_vars(self.sema.let_in_body(subscript), c, found),
            LABEL_KIND => self.collect_subscript_vars(self.sema.label_body(subscript), c, found),
            _ => fail_code(ec::TLC_CANT_HANDLE_SUBSCRIPT, self.node_text(subscript)),
        }
    }

    /// `processConfigProps(name, pred, c, subs)`.
    pub(super) fn process_config_props(
        &self,
        name: &str,
        pred: Nid,
        c: &Context,
        subs: &[Nid],
    ) -> VResult<()> {
        if self.sema.kind(pred) == SUBST_IN_KIND {
            let mut deeper = subs.to_vec();
            deeper.push(pred);
            return self.process_config_props(name, self.sema.subst_in_body(pred), c, &deeper);
        }
        if self.sema.kind(pred) == OP_APPL_KIND {
            let appl = self.sema.op_appl(pred).clone();
            let args = &appl.operands;
            if args.is_empty() {
                return self.process_config_props_name(appl.operator, c, subs);
            }
            let opcode = op_code(&self.sema.name(appl.operator));
            if opcode == OPCODE_CL || opcode == OPCODE_LAND {
                for conj in args {
                    self.process_config_props(&self.node_text(*conj), *conj, c, subs)?;
                }
                return Ok(());
            }
            if opcode == OPCODE_BOX {
                return self.process_config_props_box(name, pred, args[0], c, subs);
            }
            if opcode == OPCODE_NOP {
                return self.process_config_props(name, args[0], c, subs);
            }
        }
        let level = self.get_level_bound(pred, c);
        let action = self.pred_action(pred, c, subs, None);
        let mut spec = lock(&self.spec);
        if level <= 1 {
            spec.implied_inits.push((action, name.to_string()));
        } else if level == 3 {
            spec.implied_temporals.push((action, name.to_string()));
        } else {
            drop(spec);
            return fail_code(
                ec::TLC_CONFIG_PROPERTY_NOT_CORRECTLY_DEFINED,
                name.to_string(),
            );
        }
        Ok(())
    }

    /// Um nome sem argumentos dentro de uma propriedade.
    fn process_config_props_name(&self, op_node: Nid, c: &Context, subs: &[Nid]) -> VResult<()> {
        let name = self.sema.name(op_node).to_string();
        let val = self.lookup(op_node, c, false);
        match &val {
            Obj::Node(def) if self.sema.is_op_def(*def) => {
                if self.sema.arity(*def) != 0 {
                    return fail_code(ec::TLC_CONFIG_OP_NO_ARGS, name);
                }
                self.process_config_props(&name, self.sema.op_def(*def).body, c, subs)
            }
            other => match Self::is_true(other) {
                Some(true) => Ok(()),
                Some(false) => fail_code(ec::TLC_CONFIG_SPEC_IS_TRIVIAL, name),
                None => fail_params(
                    ec::TLC_CONFIG_OP_IS_EQUAL,
                    &[name, self.obj_text(other)?, "property".to_string()],
                ),
            },
        }
    }

    /// `[]` numa propriedade: ação `[][A]_v`, invariante `[]P` ou propriedade temporal.
    fn process_config_props_box(
        &self,
        name: &str,
        pred: Nid,
        box_arg: Nid,
        c: &Context,
        subs: &[Nid],
    ) -> VResult<()> {
        let mut name = name.to_string();
        if self.is_square_action(box_arg) {
            let appl = self.sema.op_appl(box_arg);
            if appl.operands.is_empty() {
                name = self.sema.name(appl.operator).to_string();
            }
            let action = self.pred_action(box_arg, c, subs, None);
            lock(&self.spec).implied_actions.push((action, name));
        } else if self.get_level_bound(box_arg, c) < 2 {
            let action = self.pred_action(box_arg, c, subs, None);
            if self.sema.kind(box_arg) == OP_APPL_KIND
                && self.sema.op_appl(box_arg).operands.is_empty()
            {
                name = self
                    .sema
                    .name(self.sema.op_appl(box_arg).operator)
                    .to_string();
            }
            lock(&self.spec).invariants.push((action, name));
        } else {
            let action = self.pred_action(pred, c, subs, None);
            lock(&self.spec).implied_temporals.push((action, name));
        }
        Ok(())
    }
}
