//! A avaliação de uma aplicação de operador (`Tool.evalAppl`): resolve o operador (definido pelo usuário, valor, método de módulo) e despacha os operadores embutidos aos grupos de `eval_sets`, `eval_funcs` e `eval_logic`.
//!
//! Derivado de `tlc2/tool/impl/Tool.java (evalAppl, evalApplImpl)` do TLA+ Tools, tag v1.7.4 (commit 5a47802b). Licença MIT do original: veja
//! NOTICE.

use tla_msg::ec;
use tla_sema::ast::*;
use tla_sema::graph::Nid;
use tla_value::error::{fail_params, VResult};
use tla_value::Value;

use crate::context::Context;
use crate::obj::Obj;
use crate::opcode::*;
use crate::state::State;
use crate::tool::eager_args::eager_is_unobservable;
use crate::tool::strict_cond::strict_mask_in;
use crate::tool::ToolInner;
use crate::values::{LazyValue, MethodValue};

impl ToolInner {
    /// `evalAppl(expr, c, s0, s1, control)`. Quem chama (`eval_impl`) já fez a guarda, empilhou a
    /// expressão e trata o erro; repetir aqui custava dois atômicos e um quadro por nó de aplicação.
    pub(super) fn eval_appl(
        &self,
        expr: Nid,
        c: &Context,
        s0: &State,
        s1: Option<&State>,
        control: i32,
    ) -> VResult<Value> {
        // `cm = cm.getAndIncrement(expr)`: a cobertura conta a avaliação deste nó (CD-TLARS-049).
        let counted = crate::coverage::count(expr);
        let result = self.eval_appl_impl(expr, c, s0, s1, control);
        crate::coverage::leave(counted);
        result
    }

    fn eval_appl_impl(
        &self,
        expr: Nid,
        c: &Context,
        s0: &State,
        s1: Option<&State>,
        control: i32,
    ) -> VResult<Value> {
        if crate::tool::ir_stats::enabled() {
            crate::tool::ir_stats::count_op_appl();
        }
        // Leitura de variável de estado (card CD-TLARS-025, item 5): com o símbolo fora de todos os
        // elos do contexto, o valor é o do estado e não há operador a aplicar; valores definidos
        // pelo avaliador (`Value::Ext`) continuam no caminho geral.
        let expr_info = self.info(expr);
        if let Some((var, slot)) = expr_info.and_then(|info| info.appl_var_slot) {
            if !c.may_bind(var) {
                if let Some(Some(value)) = s0.value_at(slot as usize) {
                    match &value {
                        Value::Ext(_) => {}
                        _ => return Ok(value),
                    }
                }
            }
        }
        let appl = self.sema.op_appl(expr);
        let args = &appl.operands;
        let op_node = appl.operator;
        let mut opcode = match expr_info {
            Some(info) => info.opcode(),
            None => self.op_code_of(op_node),
        };
        if opcode == 0 {
            let cutoff = eval_control::is_primed(control);
            if let Some(info) = self.info(op_node) {
                if info.tail_is_method()
                    && !c.may_bind(op_node)
                    && !crate::callstack::recording_threads()
                    && !crate::coverage::enabled()
                {
                    if let Some(Obj::Value(value)) = info.tail.as_ref() {
                        if args.is_empty() {
                            return value.apply_args_with(&[], eval_control::CLEAR);
                        }
                        return self.apply_op_value(value, args, c, s0, s1, control);
                    }
                }
                let borrowed = c
                    .lookup_cutoff_ref(op_node, cutoff && info.kind == VARIABLE_DECL_KIND)
                    .or(info.tail.as_ref());
                match borrowed {
                    Some(Obj::Value(value)) => {
                        if let Some(lazy) = LazyValue::of(value) {
                            let evaluated = self.eval_lazy(lazy, s0, s1, control)?;
                            return self.finish_value_appl(evaluated, args, c, s0, s1, control);
                        }
                        if args.is_empty() {
                            if MethodValue::of(value).is_some() {
                                return value.apply_args_with(&[], eval_control::CLEAR);
                            }
                            return Ok(value.clone());
                        }
                        if value.is_op_value() {
                            return self.apply_op_value(value, args, c, s0, s1, control);
                        }
                        return Ok(value.clone());
                    }
                    None if info.kind == USER_DEFINED_OP_KIND => {
                        if args.is_empty() {
                            if let Some(pred) = info.state_pred.as_ref() {
                                if !crate::callstack::recording_threads()
                                    && !crate::coverage::enabled()
                                    && !crate::tool::ir_stats::enabled()
                                    && !eval_control::is_enabled(control)
                                    && !eval_control::is_primed(control)
                                    && (c.raw_mask() & pred.sym_mask) == 0
                                {
                                    if let Some(flag) = pred.eval(s0, s1) {
                                        return Ok(Value::Bool(flag));
                                    }
                                }
                            }
                        }
                        if let Some(value) =
                            self.eval_compiled(op_node, args, c, s0, s1, control)?
                        {
                            return Ok(value);
                        }
                        if let Some((pcount, params, strict_mask)) = info.strict_params {
                            if args.len() == pcount as usize
                                && !crate::callstack::recording_threads()
                                && !crate::coverage::enabled()
                            {
                                let eager = if eager_is_unobservable(s0, s1, control) {
                                    let mask = strict_mask_in(
                                        info.strict_if_concrete.as_deref(),
                                        u64::from(strict_mask),
                                        c,
                                    ) as u8;
                                    self.eager_prefix(mask, args, c, control)
                                } else {
                                    0
                                };
                                let mut c1 = c.clone();
                                for (k, &arg_nid) in args.iter().enumerate() {
                                    let obj = if (eager & (1u8 << k)) != 0 {
                                        Obj::Value(self.eval(arg_nid, c, s0, s1, control)?)
                                    } else if let Some(borrowed) =
                                        self.try_borrow_arg(arg_nid, c, s0, s1, control)
                                    {
                                        Obj::Value(borrowed.clone())
                                    } else {
                                        self.get_val(arg_nid, c, true)
                                    };
                                    c1.push(params[k], obj);
                                }
                                return self.eval(info.op_body, &c1, s0, s1, control);
                            }
                        }
                        opcode = self.op_code_of(op_node);
                        if opcode == 0 {
                            if let Some(value) =
                                self.try_eval_closure(op_node, args, c, s0, s1, control)?
                            {
                                return Ok(value);
                            }
                            let c1 = self.get_op_context(op_node, args, c, true);
                            return self.eval(info.op_body, &c1, s0, s1, control);
                        }
                    }
                    _ => {}
                }
            }
            if opcode == 0 {
                let mut val = self.lookup_in_state(op_node, c, s0, cutoff);
                if let Obj::Value(value) = &val {
                    if let Some(lazy) = LazyValue::of(value) {
                        let evaluated = self.eval_lazy(lazy, s0, s1, control)?;
                        val = Obj::Value(evaluated);
                    }
                }
                let mut res: Option<Value> = None;
                match val {
                    Obj::Node(node) if self.is_op_def(node) => {
                        if let Some(value) = self.eval_compiled(node, args, c, s0, s1, control)? {
                            return Ok(value);
                        }
                        opcode = self.op_code_of(node);
                        if opcode == 0 {
                            if let Some(value) =
                                self.try_eval_closure(node, args, c, s0, s1, control)?
                            {
                                return Ok(value);
                            }
                            let c1 = self.get_op_context(node, args, c, true);
                            let body = self.op_body(node);
                            res = Some(self.eval(body, &c1, s0, s1, control)?);
                        }
                    }
                    Obj::Value(value) => {
                        res = Some(self.finish_value_appl(value, args, c, s0, s1, control)?);
                    }
                    Obj::Node(node) if self.thm_body(node).is_some() => {
                        let c1 = self.get_thm_op_context(node, args, c, true);
                        let body = self.thm_body(node).expect("ThmOrAssumpDefNode");
                        return self.eval(body, &c1, s0, s1, control);
                    }
                    Obj::Node(_) => {
                        return fail_params(
                            ec::TLC_CONFIG_UNDEFINED_OR_NO_OPERATOR,
                            &[self.sema.name(op_node).to_string(), self.node_text(expr)],
                        )
                    }
                }
                if opcode == 0 {
                    return Ok(res.expect("o operador resolvido tem resultado"));
                }
            }
        }
        self.eval_builtin(opcode, expr, c, s0, s1, control)
    }

    #[inline]
    fn eval_lazy(
        &self,
        lazy: &LazyValue,
        s0: &State,
        s1: Option<&State>,
        control: i32,
    ) -> VResult<Value> {
        let lexpr = lazy.expr;
        let lcon = &lazy.con;
        match s1 {
            None => self.eval(lexpr, lcon, s0, None, control),
            Some(next) => {
                if lazy.is_uncachable() || eval_control::is_enabled(control) {
                    self.eval(lexpr, lcon, s0, Some(next), control)
                } else {
                    match lazy.get_value() {
                        Some(stored) => Ok(stored),
                        None => {
                            let res = self.eval(lexpr, lcon, s0, Some(next), control)?;
                            let level = self.sema.node(lexpr).lvl.level;
                            if (eval_control::is_init(control) && level <= CONSTANT_LEVEL)
                                || (!eval_control::is_init(control) && level <= VARIABLE_LEVEL)
                            {
                                lazy.set_value(res.clone());
                            }
                            Ok(res)
                        }
                    }
                }
            }
        }
    }

    #[inline]
    fn finish_value_appl(
        &self,
        value: Value,
        args: &[Nid],
        c: &Context,
        s0: &State,
        s1: Option<&State>,
        control: i32,
    ) -> VResult<Value> {
        if args.is_empty() {
            if MethodValue::of(&value).is_some() {
                return value.apply_args_with(&[], eval_control::CLEAR);
            }
            return Ok(value);
        }
        if value.is_op_value() {
            return self.apply_op_value(&value, args, c, s0, s1, control);
        }
        Ok(value)
    }

    /// `OpValue.eval(tool, args, c, s0, s1, control)`: avalia os argumentos e aplica o operador.
    pub(super) fn apply_op_value(
        &self,
        value: &Value,
        args: &[Nid],
        c: &Context,
        s0: &State,
        s1: Option<&State>,
        control: i32,
    ) -> VResult<Value> {
        match args {
            [only] => {
                let maybe_method = MethodValue::of(value);
                if let Some(method) = maybe_method {
                    if method.is_cardinality() {
                        if let Some(res) =
                            self.try_eval_cardinality_sso(value, *only, c, s0, s1, control)?
                        {
                            return Ok(res);
                        }
                    }
                    if let Some(arg_ref) = self.eval_borrowed(*only, c, s0, s1, control)? {
                        if let Some(result) = method.fast_unary(arg_ref) {
                            return Ok(result);
                        }
                    }
                }
                let arg = self.eval(*only, c, s0, s1, control)?;
                if let Some(method) = maybe_method {
                    if let Some(result) = method.fast_unary(&arg) {
                        return Ok(result);
                    }
                }
                value.apply_args_with(std::slice::from_ref(&arg), control)
            }
            [first, second] => {
                let maybe_method = MethodValue::of(value);
                if let Some(method) = maybe_method {
                    if let Some(l_ref) = self.eval_borrowed(*first, c, s0, s1, control)? {
                        if let Some(r_ref) = self.eval_borrowed(*second, c, s0, s1, control)? {
                            if let Some(result) = method.fast_binary(l_ref, r_ref) {
                                return Ok(result);
                            }
                        }
                        let right = self.eval(*second, c, s0, s1, control)?;
                        if let Some(result) = method.fast_binary(l_ref, &right) {
                            return Ok(result);
                        }
                        return value.apply_args_with(&[l_ref.clone(), right], control);
                    }
                }
                let left = self.eval(*first, c, s0, s1, control)?;
                let right = self.eval(*second, c, s0, s1, control)?;
                if let Some(method) = maybe_method {
                    if let Some(result) = method.fast_binary(&left, &right) {
                        return Ok(result);
                    }
                }
                value.apply_args_with(&[left, right], control)
            }
            _ => {
                let mut arg_vals = Vec::with_capacity(args.len());
                for arg in args {
                    arg_vals.push(self.eval(*arg, c, s0, s1, control)?);
                }
                value.apply_args_with(&arg_vals, control)
            }
        }
    }

    /// O `switch (opcode)` de `evalAppl`: os operadores embutidos.
    fn eval_builtin(
        &self,
        opcode: i32,
        expr: Nid,
        c: &Context,
        s0: &State,
        s1: Option<&State>,
        control: i32,
    ) -> VResult<Value> {
        match opcode {
            OPCODE_BC | OPCODE_BE | OPCODE_BF | OPCODE_CASE | OPCODE_CP | OPCODE_SE
            | OPCODE_SOA | OPCODE_SOR | OPCODE_SOF | OPCODE_SSO | OPCODE_SUBSET | OPCODE_UNION
            | OPCODE_SETDIFF | OPCODE_CAP | OPCODE_CUP => {
                self.eval_set_op(opcode, expr, c, s0, s1, control)
            }
            OPCODE_EXC | OPCODE_FA | OPCODE_FC | OPCODE_NRFS | OPCODE_RFS | OPCODE_RC
            | OPCODE_RS | OPCODE_TUP | OPCODE_DOMAIN => {
                self.eval_function_op(opcode, expr, c, s0, s1, control)
            }
            _ => self.eval_logic_op(opcode, expr, c, s0, s1, control),
        }
    }
}
