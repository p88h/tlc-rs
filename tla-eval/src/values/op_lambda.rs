//! O operador passado como argumento (`OpLambdaValue`): a definição, o contexto e os estados da avaliação.
//!
//! Derivado de `tlc2/value/impl/OpLambdaValue.java` do TLA+ Tools, tag v1.7.4 (commit 5a47802b). Licença MIT do original: veja
//! NOTICE.

use std::any::Any;

use tla_sema::graph::Nid;
use tla_value::error::{fail, VResult};
use tla_value::kind;
use tla_value::{ExtKind, ExtValue, Value, ValueError, ValueExcept};

use crate::context::Context;
use crate::obj::Obj;
use crate::state::State;
use crate::tool::Tool;

/// `OpLambdaValue`.
#[derive(Debug)]
pub struct OpLambdaValue {
    pub op_def: Nid,
    tool: Tool,
    con: Context,
    state: State,
    pstate: Option<State>,
}

impl OpLambdaValue {
    pub fn new(
        tool: &Tool,
        op_def: Nid,
        con: Context,
        state: State,
        pstate: Option<State>,
    ) -> Value {
        Value::ext(OpLambdaValue {
            op_def,
            tool: tool.clone(),
            con,
            state,
            pstate,
        })
    }

    /// O `OpLambdaValue` que o valor é, se é.
    pub fn of(value: &Value) -> Option<&OpLambdaValue> {
        match value {
            Value::Ext(ext) => ext.cast::<OpLambdaValue>(),
            _ => None,
        }
    }
}

impl ExtKind for OpLambdaValue {
    const KIND: u8 = kind::OPLAMBDAVALUE;
}

impl ExtValue for OpLambdaValue {
    fn kind(&self) -> u8 {
        kind::OPLAMBDAVALUE
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn compare_to(&self, me: &Value, other: &Value) -> VResult<i32> {
        fail(format!(
            "Attempted to compare operator {} with value:\n{}",
            me.ppr()?,
            other.ppr()?
        ))
    }

    fn equals(&self, me: &Value, other: &Value) -> VResult<bool> {
        fail(format!(
            "Attempted to check equality of operator {} with value:\n{}",
            me.ppr()?,
            other.ppr()?
        ))
    }

    fn member(&self, me: &Value, elem: &Value) -> VResult<bool> {
        fail(format!(
            "Attempted to check if the value:\n{}\nis an element of operator {}",
            elem.ppr()?,
            me.ppr()?
        ))
    }

    fn is_finite(&self, me: &Value) -> VResult<bool> {
        fail(format!(
            "Attempted to check if the operator {} is a finite set.",
            me.ppr()?
        ))
    }

    fn size(&self, me: &Value) -> VResult<i32> {
        fail(format!(
            "Attempted to compute the number of elements in the operator {}.",
            me.ppr()?
        ))
    }

    fn is_normalized(&self) -> bool {
        panic!("WrongInvocationException: Should not normalize an operator.")
    }

    fn normalize(&self) -> VResult<()> {
        Err(ValueError::wrong_invocation(
            "Should not normalize an operator.",
        ))
    }

    fn deep_normalize(&self) -> VResult<()> {
        Ok(())
    }

    fn is_defined(&self) -> bool {
        true
    }

    fn take_except(&self, me: &Value, _ex: &ValueExcept) -> VResult<Value> {
        fail(format!(
            "Attempted to appy EXCEPT construct to the operator {}.",
            me.ppr()?
        ))
    }

    fn take_excepts(&self, me: &Value, _exs: &[ValueExcept]) -> VResult<Value> {
        fail(format!(
            "Attempted to apply EXCEPT construct to the operator {}.",
            me.ppr()?
        ))
    }

    fn print(&self, _me: &Value, out: &mut String, _offset: i32, _swallow: bool) -> VResult<()> {
        let name = self.tool.sema.name(self.op_def);
        out.push_str(&format!("<Operator {name}>"));
        Ok(())
    }

    fn applicable(&self) -> bool {
        true
    }

    fn is_op_value(&self) -> bool {
        true
    }

    fn apply(&self, _me: &Value, _arg: &Value, _control: i32) -> Option<VResult<Value>> {
        Some(Err(ValueError::wrong_invocation(
            "Should use the other apply method.",
        )))
    }

    fn apply_args(&self, me: &Value, args: &[Value], control: i32) -> Option<VResult<Value>> {
        Some(self.apply_operator(me, args, control))
    }

    fn select(&self, _me: &Value, _arg: &Value) -> Option<VResult<Option<Value>>> {
        Some(Err(ValueError::wrong_invocation(
            "Error(TLC): attempted to call OpLambdaValue.select().",
        )))
    }

    fn get_domain(&self, me: &Value) -> Option<VResult<Value>> {
        Some(me.ppr().and_then(|shown| {
            fail(format!(
                "Attempted to compute the domain of the operator {shown}."
            ))
        }))
    }
}

impl OpLambdaValue {
    fn apply_operator(&self, me: &Value, args: &[Value], control: i32) -> VResult<Value> {
        let arity = self.tool.sema.arity(self.op_def) as usize;
        if arity != args.len() {
            return fail(format!(
                "Applying the operator {} with wrong number of arguments.",
                me.ppr()?
            ));
        }
        let mut c1 = self.con.clone();
        let formals = self
            .tool
            .sema
            .op_def(self.op_def)
            .params
            .clone()
            .unwrap_or_default();
        for (i, arg) in args.iter().enumerate() {
            c1 = c1.cons(formals[i], Obj::Value(arg.clone()));
        }
        let body = self.tool.sema.op_def(self.op_def).body;
        self.tool
            .eval(body, &c1, &self.state, self.pstate.as_ref(), control)
    }
}
