//! As consultas de símbolo: o que um nome vale no contexto (`lookup`), qual variável uma expressão é (`getVar`), o valor preguiçoso de um argumento (`getVal`) e a estimativa do nível de uma expressão (`getLevelBound`).
//!
//! Derivado de `tlc2/tool/impl/Spec.java e SymbolNodeValueLookupProvider.java` do TLA+ Tools, tag v1.7.4 (commit 5a47802b). Licença MIT do original: veja
//! NOTICE.

use tla_sema::ast::*;
use tla_sema::graph::{Data, Nid};
use tla_value::Value;

use crate::action::Action;
use crate::context::Context;
use crate::obj::Obj;
use crate::opcode::*;
use crate::state::State;
use crate::tool::ToolInner;
use crate::values::{LazyValue, MethodValue};
use crate::vars;

/// O valor é dado concreto: nem um valor que o avaliador define (preguiçoso, função, operador ou
/// método de módulo), cuja avaliação faria algo, nem um valor indefinido.
fn is_concrete(value: &Value) -> bool {
    !matches!(value, Value::Ext(_) | Value::Undef | Value::Null)
}

impl ToolInner {
    /// `lookup(opNode, c, cutoff, toolId)`: o que o contexto diz do símbolo, senão o objeto de
    /// ferramenta dele (ou o do corpo da definição, entrando nas substituições), senão o próprio
    /// símbolo.
    pub fn lookup(&self, op_node: Nid, c: &Context, cutoff: bool) -> Obj {
        if let Some(info) = self.info(op_node) {
            if let Some(result) =
                c.lookup_cutoff(op_node, cutoff && info.kind == VARIABLE_DECL_KIND)
            {
                return result;
            }
            return match &info.tail {
                Some(obj) => obj.clone(),
                None => Obj::Node(op_node),
            };
        }
        let kind = self.sema.kind(op_node);
        let is_var_decl = kind == VARIABLE_DECL_KIND;
        if let Some(result) = c.lookup_cutoff(op_node, cutoff && is_var_decl) {
            return result;
        }
        if let Some(result) = self.tool_object(op_node) {
            return result;
        }
        if kind == USER_DEFINED_OP_KIND {
            let mut body = self.sema.op_def(op_node).body;
            let mut result = self.tool_object(body);
            while result.is_none() && self.sema.kind(body) == SUBST_IN_KIND {
                body = self.sema.subst_in_body(body);
                result = self.tool_object(body);
            }
            if let Some(result) = result {
                return result;
            }
        }
        Obj::Node(op_node)
    }

    /// `lookup(opNode, c, s, cutoff)`: como `lookup`, mas um símbolo que não é definição de
    /// usuário e que nada definiu vale o que o estado diz do nome dele.
    pub fn lookup_in_state(&self, op_node: Nid, c: &Context, s: &State, cutoff: bool) -> Obj {
        let result = self.lookup(op_node, c, cutoff);
        if !matches!(&result, Obj::Node(node) if *node == op_node) {
            return result;
        }
        let is_user_op = match self.info(op_node) {
            Some(info) => info.kind == USER_DEFINED_OP_KIND,
            None => self.sema.kind(op_node) == USER_DEFINED_OP_KIND,
        };
        if !is_user_op {
            if let Some(slot) = self.info(op_node).and_then(|info| info.var_slot) {
                if let Some(found) = s.value_at(slot as usize) {
                    return match found {
                        Some(value) => Obj::Value(value),
                        None => Obj::Node(op_node),
                    };
                }
            }
            if let Some(value) = s.lookup(self.name_tok(op_node)) {
                return Obj::Value(value);
            }
        }
        Obj::Node(op_node)
    }

    /// `getVar(expr, c, cutoff, toolId)`: a variável de estado que a expressão é, se é uma.
    pub fn get_var(&self, expr: Nid, c: &Context, cutoff: bool) -> Option<Nid> {
        // Uma aplicação de arity 0 sobre uma declaração de variável, com o símbolo fora de todos os
        // elos do contexto, é a variável — sem consultar o grafo nem a tabela de símbolos.
        if let Some(var) = self.info(expr).and_then(|info| info.appl_var) {
            if !c.may_bind(var) {
                return Some(var);
            }
        }
        if !matches!(self.sema.node(expr).data, Data::OpAppl(_)) {
            return None;
        }
        let op_node = self.sema.op_appl(expr).operator;
        if self.sema.arity(op_node) != 0 {
            return None;
        }
        let is_var_decl = self.sema.kind(op_node) == VARIABLE_DECL_KIND;
        let val = self.lookup(op_node, c, cutoff && is_var_decl);
        if let Obj::Value(value) = &val {
            if let Some(lazy) = LazyValue::of(value) {
                return self.get_var(lazy.expr, &lazy.con, cutoff);
            }
        }
        if let Obj::Node(node) = &val {
            if self.is_op_def(*node) {
                return self.get_var(self.op_body(*node), c, cutoff);
            }
        }
        is_var_decl.then_some(op_node)
    }

    /// `getPrimedVar(expr, c, cutoff)`: a variável, se a expressão é uma variável com linha.
    pub fn get_primed_var(&self, expr: Nid, c: &Context, cutoff: bool) -> Option<Nid> {
        if !matches!(self.sema.node(expr).data, Data::OpAppl(_)) {
            return None;
        }
        let op_node = self.sema.op_appl(expr).operator;
        if self.op_code_of(op_node) == OPCODE_PRIME {
            let arg = self.sema.op_appl(expr).operands[0];
            return self.get_var(arg, c, cutoff);
        }
        if self.sema.arity(op_node) == 0 {
            let is_var_decl = self.sema.kind(op_node) == VARIABLE_DECL_KIND;
            let val = self.lookup(op_node, c, cutoff && is_var_decl);
            if let Obj::Value(value) = &val {
                if let Some(lazy) = LazyValue::of(value) {
                    return self.get_primed_var(lazy.expr, &lazy.con, cutoff);
                }
            }
            if let Obj::Node(node) = &val {
                if self.is_op_def(*node) {
                    return self.get_primed_var(self.op_body(*node), c, cutoff);
                }
            }
        }
        None
    }

    /// `getVal(expr, c, cachable, toolId)`: o valor preguiçoso do argumento (ou o que já está no
    /// contexto, se o operador do argumento já é um valor preguiçoso); um argumento que é um
    /// operador vale o que o operador vale.
    pub fn get_val(&self, expr: Nid, c: &Context, cachable: bool) -> Obj {
        if let Some(info) = self.info(expr) {
            if let Some(lit) = info.literal.as_ref() {
                if info.kind != OP_APPL_KIND
                    || (!crate::callstack::recording_threads() && !crate::coverage::enabled())
                {
                    return Obj::Value(lit.clone());
                }
            }
        }
        if matches!(self.sema.node(expr).data, Data::OpAppl(_)) {
            let appl = self.sema.op_appl(expr);
            let operator = appl.operator;
            let op_info = self.info(operator);
            let found = c
                .lookup_ref(operator)
                .or_else(|| op_info.and_then(|info| info.tail.as_ref()));
            if let Some(Obj::Value(value)) = found {
                if LazyValue::of(value).is_some() {
                    return Obj::Value(value.clone());
                }
                let is_var = op_info.map_or_else(
                    || self.sema.kind(operator) == VARIABLE_DECL_KIND,
                    |info| info.kind == VARIABLE_DECL_KIND,
                );
                if appl.operands.is_empty() && !is_var && is_concrete(value) {
                    return Obj::Value(value.clone());
                }
            }
            return Obj::Value(LazyValue::new(&self.handle(), expr, c.clone(), cachable));
        }
        if self.sema.is_expr_node(expr) {
            return Obj::Value(LazyValue::new(&self.handle(), expr, c.clone(), cachable));
        }
        let op_node = self.sema.op_arg_target(expr);
        self.lookup(op_node, c, false)
    }

    /// `getOpContext(opDef, args, c, cachable, toolId)`: o contexto com os parâmetros formais
    /// ligados aos argumentos.
    pub fn get_op_context(
        &self,
        op_def: Nid,
        args: &[Nid],
        c: &Context,
        cachable: bool,
    ) -> Context {
        let formals = self.sema.op_def(op_def).params.as_deref().unwrap_or(&[]);
        self.bind_formals(formals, args, c, cachable)
    }

    /// `getOpContext(ThmOrAssumpDefNode, ...)`.
    pub fn get_thm_op_context(
        &self,
        thm_def: Nid,
        args: &[Nid],
        c: &Context,
        cachable: bool,
    ) -> Context {
        let formals = match &self.sema.node(thm_def).data {
            Data::ThmOrAssumpDef(def) => def.params.clone(),
            other => panic!("ClassCastException: {other:?} não é ThmOrAssumpDefNode"),
        };
        self.bind_formals(&formals, args, c, cachable)
    }

    fn bind_formals(&self, formals: &[Nid], args: &[Nid], c: &Context, cachable: bool) -> Context {
        let mut c1 = c.clone();
        for (i, arg) in args.iter().enumerate() {
            let value = self.get_val(*arg, c, cachable);
            let formal = match formals.get(i) {
                Some(formal) => *formal,
                None => panic!(
                    "ArrayIndexOutOfBoundsException: Index {i} out of bounds for length {}",
                    formals.len()
                ),
            };
            c1.push(formal, value);
        }
        c1
    }

    /// O contexto em que o predicado de uma ação se avalia: o contexto dela com as substituições
    /// dos `INSTANCE` por onde a fórmula passou, da mais externa à mais interna. Cada ponto de
    /// entrada pede o contexto de novo, com valores preguiçosos novos e a sua própria marca de
    /// cache (`false` ao gerar estados, `true` ao avaliar), como o `SubstInNode` faz.
    pub fn action_context(&self, action: &Action, cachable: bool) -> Context {
        let mut c = action.con.clone();
        for sn in &action.substs {
            let outer = c.clone();
            for sub in self.sema.subst_in_substs(*sn) {
                c.push(sub.op, self.get_val(sub.expr, &outer, cachable));
            }
        }
        c
    }

    /// `getLevelBound(expr, c, toolId)`: uma estimativa por cima do nível da expressão.
    pub fn get_level_bound(&self, expr: Nid, c: &Context) -> i32 {
        match self.sema.kind(expr) {
            OP_APPL_KIND => self.get_level_bound_appl(expr, c),
            LET_IN_KIND => {
                let Data::LetIn(let_in) = &self.sema.node(expr).data else {
                    unreachable!("LetInNode")
                };
                let mut c1 = c.clone();
                let mut level = 0;
                for op_def in &let_in.op_defs {
                    if self.sema.kind(*op_def) == USER_DEFINED_OP_KIND {
                        level =
                            level.max(self.get_level_bound(self.sema.op_def(*op_def).body, &c1));
                        c1.push(*op_def, Obj::Value(Value::Int(1)));
                    }
                }
                level.max(self.get_level_bound(let_in.body, &c1))
            }
            SUBST_IN_KIND | AP_SUBST_IN_KIND => {
                let (substs, body) = match &self.sema.node(expr).data {
                    Data::SubstIn(subst) | Data::ApSubstIn(subst) => {
                        (subst.substs.clone(), subst.body)
                    }
                    _ => unreachable!("SubstInNode"),
                };
                let mut c1 = c.clone();
                for sub in &substs {
                    c1.push(sub.op, self.get_val(sub.expr, c, true));
                }
                self.get_level_bound(body, &c1)
            }
            LABEL_KIND => self.get_level_bound(self.sema.label_body(expr), c),
            _ => 0,
        }
    }

    /// `getLevelBoundAppl(expr, c, toolId)`.
    fn get_level_bound_appl(&self, expr: Nid, c: &Context) -> i32 {
        let appl = self.sema.op_appl(expr);
        let op_node = appl.operator;
        let opcode = self.op_code_of(op_node);
        if is_temporal(opcode) {
            return 3;
        }
        if is_action(opcode) {
            return 2;
        }
        if opcode == OPCODE_ENABLED {
            return 1;
        }
        let mut level = 0;
        for bound in &appl.ranges {
            level = level.max(self.get_level_bound(*bound, c));
        }
        let mut c = c.clone();
        if opcode == OPCODE_RFS {
            let fname = appl
                .unbounded_bound_symbols
                .as_ref()
                .expect("RecursiveFcnSpec tem o nome da função")[0];
            c.push(fname, Obj::Value(Value::Int(1)));
        }
        for arg in &appl.operands {
            if !arg.is_null() {
                level = level.max(self.get_level_bound(*arg, &c));
            }
        }
        if opcode == 0 {
            if vars::var_loc(self.name_tok(op_node)).is_some() {
                return 1;
            }
            let val = self.lookup(op_node, &c, false);
            match &val {
                Obj::Node(node) if self.sema.is_op_def(*node) => {
                    let c1 = c.cons(op_node, Obj::Value(Value::Int(1)));
                    level = level.max(self.get_level_bound(self.sema.op_def(*node).body, &c1));
                }
                Obj::Value(value) => {
                    if let Some(lazy) = LazyValue::of(value) {
                        level = level.max(self.get_level_bound(lazy.expr, &lazy.con));
                    } else if let Some(method) = MethodValue::of(value) {
                        level = level.max(method.min_level());
                    }
                }
                Obj::Node(_) => {}
            }
        }
        level
    }
}
