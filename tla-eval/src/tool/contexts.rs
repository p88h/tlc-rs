//! A enumeração dos contextos de uma quantificação (`\E x \in S, y \in T`): cada variável anda pelo seu conjunto, a primeira mais depressa (`ContextEnumerator` e `Tool.contexts`), e o contexto do corpo de uma função para um argumento (`getFcnContext`).
//!
//! Derivado de `tlc2/tool/impl/ContextEnumerator.java e Tool.java (contexts, getFcnContext)` do TLA+ Tools, tag v1.7.4 (commit 5a47802b). Licença MIT do original: veja
//! NOTICE.

use tla_msg::ec;
use tla_sema::graph::Nid;
use tla_value::error::{fail, fail_code, VResult};
use tla_value::{Elements, Value};

use crate::context::Context;
use crate::obj::Obj;
use crate::state::State;
use crate::tool::ToolInner;
use crate::values::FcnLambdaValue;

/// Uma variável de quantificação: um nome ou uma tupla de nomes (`<<x, y>> \in S`).
#[derive(Debug, Clone)]
pub enum QuantVar {
    One(Nid),
    Tuple(Vec<Nid>),
}

/// `ContextEnumerator`.
pub struct ContextEnumerator {
    tool_text: Box<dyn Fn(Nid) -> String>,
    con: Context,
    vars: Vec<QuantVar>,
    enums: Vec<Elements>,
    current: Vec<Option<Value>>,
    is_done: bool,
    /// `chains[i]` é o contexto-base com as variáveis `i..` ligadas (da última à `i`), enquanto
    /// o valor delas não muda. A primeira variável anda a cada passo e as seguintes de vez em
    /// quando, então só a ligação da primeira se refaz na maioria dos passos, em vez de todas.
    chains: Vec<Option<Context>>,
}

impl ContextEnumerator {
    fn new(
        tool_text: Box<dyn Fn(Nid) -> String>,
        vars: Vec<QuantVar>,
        mut enums: Vec<Elements>,
        con: Context,
    ) -> VResult<ContextEnumerator> {
        let mut current: Vec<Option<Value>> = vec![None; enums.len()];
        let mut is_done = false;
        for i in 0..enums.len() {
            current[i] = enums[i].next_element()?;
            if current[i].is_none() {
                is_done = true;
                break;
            }
        }
        let chains = vec![None; vars.len() + 1];
        Ok(ContextEnumerator {
            tool_text,
            con,
            vars,
            enums,
            current,
            is_done,
            chains,
        })
    }

    /// `nextElement()`: o próximo contexto, ou `None` no fim.
    pub fn next_context(&mut self) -> VResult<Option<Context>> {
        if self.is_done {
            return Ok(None);
        }
        let count = self.enums.len();
        // O contexto com todas as variáveis, montado da última à primeira sobre as cadeias que
        // ainda valem (o `lookup` não depende da ordem: os símbolos são distintos).
        let mut level = 0;
        while level < count && self.chains[level].is_none() {
            level += 1;
        }
        let mut con1 = match self.chains.get(level) {
            Some(Some(chain)) if level < count => chain.clone(),
            _ => self.con.clone(),
        };
        for i in (0..level).rev() {
            let value = self.current[i].clone().unwrap_or(Value::Null);
            match &self.vars[i] {
                QuantVar::One(var) => con1 = con1.cons(*var, Obj::Value(value)),
                QuantVar::Tuple(var_list) => {
                    let Value::Tuple(tuple) = &value else {
                        return fail_code(ec::TLC_ARGUMENT_MISMATCH, (self.tool_text)(var_list[0]));
                    };
                    if var_list.len() != tuple.elems.len() {
                        return fail_code(ec::TLC_ARGUMENT_MISMATCH, (self.tool_text)(var_list[0]));
                    }
                    for (var, elem) in var_list.iter().zip(&tuple.elems) {
                        con1 = con1.cons(*var, Obj::Value(elem.clone()));
                    }
                }
            }
            self.chains[i] = Some(con1.clone());
        }
        for i in 0..count {
            self.current[i] = self.enums[i].next_element()?;
            // O valor da variável `i` mudou (ou voltou ao começo): a cadeia que a inclui vale
            // de novo só depois de refeita.
            self.chains[i] = None;
            if self.current[i].is_some() {
                break;
            }
            if i == count - 1 {
                self.is_done = true;
                break;
            }
            self.enums[i].reset()?;
            self.current[i] = self.enums[i].next_element()?;
        }
        Ok(Some(con1))
    }
}

impl ToolInner {
    /// `contexts(appl, c, s0, s1, control)`: os contextos das variáveis ligadas de `appl`.
    pub fn contexts(
        &self,
        appl: Nid,
        c: &Context,
        s0: &State,
        s1: Option<&State>,
        control: i32,
    ) -> VResult<ContextEnumerator> {
        let node = self.sema.op_appl(appl);
        let formals = node.bounded_bound_symbols.clone().unwrap_or_default();
        let is_tuples = node.tuple_ors.clone().unwrap_or_default();
        let domains = node.ranges.clone();
        let mut vars = Vec::new();
        let mut enums = Vec::new();
        for i in 0..formals.len() {
            let bound_set = self.eval(domains[i], c, s0, s1, control)?;
            if !bound_set.is_enumerable() {
                return fail(format!(
                    "TLC encountered a non-enumerable quantifier bound\n{}.\n{}",
                    bound_set.ppr()?,
                    self.node_text(domains[i])
                ));
            }
            if is_tuples[i] {
                vars.push(QuantVar::Tuple(formals[i].clone()));
                enums.push(bound_set.elements()?.expect("enumerável"));
            } else {
                for formal in &formals[i] {
                    vars.push(QuantVar::One(*formal));
                    enums.push(bound_set.elements()?.expect("enumerável"));
                }
            }
        }
        let tool = self.handle();
        ContextEnumerator::new(
            Box::new(move |node| tool.node_text(node)),
            vars,
            enums,
            c.clone(),
        )
    }

    /// `getFcnContext(fcn, args, c, s0, s1, control)`: o contexto do corpo de uma função definida
    /// por expressão, aplicada ao argumento `args[1]`.
    pub fn get_fcn_context(
        &self,
        fcn: &FcnLambdaValue,
        fcn_value: &Value,
        args: &[Nid],
        c: &Context,
        s0: &State,
        s1: Option<&State>,
        control: i32,
    ) -> VResult<Context> {
        let mut fcon = fcn.body_con(Some(fcn_value));
        let params = &fcn.params;
        let plen = params.length();
        let arg_val = self.eval(args[1], c, s0, s1, control)?;
        if plen == 1 {
            if !params.domains[0].member(&arg_val)? {
                return fail(format!(
                    "In applying the function\n{},\nthe first argument is:\n{}which is not in its domain.\n{}",
                    fcn_value.ppr()?,
                    arg_val.ppr()?,
                    self.node_text(args[0])
                ));
            }
            if params.is_tuples[0] {
                let ids = &params.formals[0];
                match arg_val.to_tuple()? {
                    Some(Value::Tuple(tuple)) if arg_val.size()? as usize == ids.len() => {
                        for (id, elem) in ids.iter().zip(&tuple.elems) {
                            fcon = fcon.cons(*id, Obj::Value(elem.clone()));
                        }
                    }
                    _ => {
                        return fail(format!(
                            "In applying the function\n{},\nthe argument is:\n{}which does not match its formal parameter.\n{}",
                            // `this.toString()` é o do `Tool` (`Object.toString`, com o número de identidade)
                            tla_value::ppr("tlc2.tool.impl.FastTool@"),
                            arg_val.ppr()?,
                            self.node_text(args[0])
                        ));
                    }
                }
            } else {
                fcon = fcon.cons(params.formals[0][0], Obj::Value(arg_val));
            }
        } else {
            let Some(Value::Tuple(tv)) = arg_val.to_tuple()? else {
                return fail(format!(
                    "Attempted to apply a function to an argument not in its domain.\n{}",
                    self.node_text(args[0])
                ));
            };
            let elems = &tv.elems;
            let mut argn = 0;
            for (i, ids) in params.formals.iter().enumerate() {
                let domain = &params.domains[i];
                if params.is_tuples[i] {
                    if !domain.member(&elems[argn])? {
                        return fail(format!(
                            "In applying the function\n{},\nthe argument number {} is:\n{}\nwhich is not in its domain.\n{}",
                            fcn_value.ppr()?,
                            argn + 1,
                            elems[argn].ppr()?,
                            self.node_text(args[0])
                        ));
                    }
                    let current = elems[argn].clone();
                    argn += 1;
                    match current.to_tuple()? {
                        Some(Value::Tuple(tv1)) if tv1.elems.len() == ids.len() => {
                            for (id, elem) in ids.iter().zip(&tv1.elems) {
                                fcon = fcon.cons(*id, Obj::Value(elem.clone()));
                            }
                        }
                        _ => {
                            return fail(format!(
                                "In applying the function\n{},\nthe argument number {} is:\n{}which does not match its formal parameter.\n{}",
                                fcn_value.ppr()?,
                                argn,
                                elems[argn - 1].ppr()?,
                                self.node_text(args[0])
                            ))
                        }
                    }
                } else {
                    for id in ids {
                        if !domain.member(&elems[argn])? {
                            return fail(format!(
                                "In applying the function\n{},\nthe argument number {} is:\n{}which is not in its domain.\n{}",
                                fcn_value.ppr()?,
                                argn + 1,
                                elems[argn].ppr()?,
                                self.node_text(args[0])
                            ));
                        }
                        fcon = fcon.cons(*id, Obj::Value(elems[argn].clone()));
                        argn += 1;
                    }
                }
            }
        }
        Ok(fcon)
    }
}
