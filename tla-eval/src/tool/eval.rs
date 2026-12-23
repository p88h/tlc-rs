//! A avaliação de uma expressão do grafo semântico (`Tool.eval`): rótulos, `LET`, substituições, constantes literais, o `@` do `EXCEPT` e os operadores passados como argumento. As aplicações de operador estão em `eval_appl`.
//!
//! Derivado de `tlc2/tool/impl/Tool.java (eval, evalImpl)` do TLA+ Tools, tag v1.7.4 (commit 5a47802b). Licença MIT do original: veja
//! NOTICE.

use tla_sema::ast::*;
use tla_sema::graph::{Data, Nid};
use tla_value::error::{fail, VResult};
use tla_value::Value;

use crate::callstack::set_source;
use crate::context::Context;
use crate::obj::Obj;
use crate::state::State;
use crate::tool::eager_args::eager_is_unobservable;
use crate::tool::strict_cond::strict_mask_in;
use crate::tool::ToolInner;
use crate::values::{LazyValue, OpLambdaValue};

/// `ToolGlobals.EXCEPT_AT`: o símbolo com que o `@` de um `EXCEPT` entra no contexto.
pub const EXCEPT_AT: Nid = Nid(u32::MAX - 1);

impl ToolInner {
    /// `eval(expr, c, s0, s1, control)`.
    pub fn eval(
        &self,
        expr: Nid,
        c: &Context,
        s0: &State,
        s1: Option<&State>,
        control: i32,
    ) -> VResult<Value> {
        crate::callstack::guard()?;
        if crate::tool::ir_stats::enabled() {
            crate::tool::ir_stats::count_eval();
        }
        // Fora da reexecução `enter`, `note_error` e `refresh` não têm efeito (o contador é
        // zero): uma leitura por nó no lugar de três.
        if !crate::callstack::recording_threads() {
            return self.eval_impl(expr, c, s0, s1, control);
        }
        let _frame = crate::callstack::enter(expr);
        let result = self.eval_impl(expr, c, s0, s1, control);
        if let Err(error) = &result {
            crate::callstack::note_error(error.class);
        }
        crate::callstack::refresh(result)
    }

    fn eval_impl(
        &self,
        expr: Nid,
        c: &Context,
        s0: &State,
        s1: Option<&State>,
        control: i32,
    ) -> VResult<Value> {
        match self.sema.kind(expr) {
            LABEL_KIND => self.eval(self.sema.label_body(expr), c, s0, s1, control),
            OP_APPL_KIND => self.eval_appl(expr, c, s0, s1, control),
            LET_IN_KIND => self.eval_let_in(expr, c, s0, s1, control),
            SUBST_IN_KIND | AP_SUBST_IN_KIND => self.eval_subst_in(expr, c, s0, s1, control),
            NUMERAL_KIND | DECIMAL_KIND | STRING_KIND => {
                if let Some(value) = self.info(expr).and_then(|info| info.literal.as_ref()) {
                    return Ok(value.clone());
                }
                match self.tool_object(expr) {
                    Some(Obj::Value(value)) => Ok(value),
                    Some(Obj::Node(_)) => {
                        panic!("ClassCastException: o objeto de ferramenta não é um valor")
                    }
                    None => Ok(Value::Null),
                }
            }
            AT_NODE_KIND => match c.lookup(EXCEPT_AT) {
                Some(Obj::Value(value)) => Ok(value),
                Some(Obj::Node(_)) => panic!("ClassCastException: o `@` não é um valor"),
                None => Ok(Value::Null),
            },
            OP_ARG_KIND => self.eval_op_arg(expr, c, s0, s1),
            _ => self.eval_cannot_evaluate(expr),
        }
    }

    // Os braços raros ficam fora de `eval_impl`: cada nível da expressão passa por ela, e com os
    // braços dentro o quadro dela ficava com 400 bytes e todos os registradores salvos a cada nó.

    #[inline(never)]
    fn eval_let_in(
        &self,
        expr: Nid,
        c: &Context,
        s0: &State,
        s1: Option<&State>,
        control: i32,
    ) -> VResult<Value> {
        let Data::LetIn(let_in) = &self.sema.node(expr).data else {
            unreachable!("LetInNode")
        };
        let strict_mask = if eager_is_unobservable(s0, s1, control)
            && !crate::callstack::recording_threads()
            && !crate::coverage::enabled()
        {
            self.info(expr).map_or(0, |info| {
                strict_mask_in(info.strict_if_concrete.as_deref(), info.let_strict_mask, c)
            })
        } else {
            0
        };
        let mut c1 = c.clone();
        for (idx, op_def) in let_in.op_defs.iter().enumerate() {
            if self.sema.kind(*op_def) == USER_DEFINED_OP_KIND && self.sema.arity(*op_def) == 0 {
                let body = self.sema.op_def(*op_def).body;
                let rhs = if idx < 64 && (strict_mask & (1u64 << idx)) != 0 {
                    self.eval(body, &c1, s0, s1, control)?
                } else {
                    match self.get_val(body, &c1, true) {
                        Obj::Value(val) => val,
                        Obj::Node(_) => LazyValue::new(&self.handle(), body, c1.clone(), true),
                    }
                };
                c1.push(*op_def, Obj::Value(rhs));
            }
        }
        self.eval(let_in.body, &c1, s0, s1, control)
    }

    #[inline(never)]
    fn eval_subst_in(
        &self,
        expr: Nid,
        c: &Context,
        s0: &State,
        s1: Option<&State>,
        control: i32,
    ) -> VResult<Value> {
        let (substs, body) = match &self.sema.node(expr).data {
            Data::SubstIn(subst) | Data::ApSubstIn(subst) => (&subst.substs, subst.body),
            _ => unreachable!("SubstInNode"),
        };
        let mut c1 = c.clone();
        for sub in substs {
            c1.push(sub.op, self.get_val(sub.expr, c, true));
        }
        self.eval(body, &c1, s0, s1, control)
    }

    #[inline(never)]
    fn eval_op_arg(
        &self,
        expr: Nid,
        c: &Context,
        s0: &State,
        s1: Option<&State>,
    ) -> VResult<Value> {
        let op_node = self.sema.op_arg_target(expr);
        let val = self.lookup(op_node, c, false);
        match val {
            Obj::Node(node) if self.is_op_def(node) => Ok(set_source(
                expr,
                OpLambdaValue::new(&self.handle(), node, c.clone(), s0.clone(), s1.cloned()),
            )),
            Obj::Value(value) => Ok(value),
            Obj::Node(_) => panic!("ClassCastException: o operador não é um valor"),
        }
    }

    #[cold]
    #[inline(never)]
    fn eval_cannot_evaluate(&self, expr: Nid) -> VResult<Value> {
        fail(format!(
            "Attempted to evaluate an expression that cannot be evaluated.\n{}",
            self.node_text(expr)
        ))
    }
}
