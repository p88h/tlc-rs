use tla_sema::ast::*;
use tla_sema::graph::{Data, Nid};
use tla_value::error::VResult;
use tla_value::Value;

use crate::context::Context;
use crate::obj::Obj;
use crate::opcode::eval_control;
use crate::state::State;
use crate::tool::compiled::EnvBuf;
use crate::tool::ToolInner;
use crate::values::LazyValue;

pub(super) fn fully_assigned(state: &State) -> bool {
    matches!(state, State::Mut(_)) && state.all_assigned()
}

#[inline]
pub(crate) fn eager_is_unobservable(s0: &State, s1: Option<&State>, control: i32) -> bool {
    match s1 {
        Some(next) => {
            fully_assigned(s0) && (!eval_control::is_primed(control) || fully_assigned(next))
        }
        None => false,
    }
}

pub(super) struct EagerBail<'a> {
    pub op: Nid,
    pub params: &'a [Nid],
    pub args: &'a [Nid],
    pub strict_mask: u8,
}

fn concrete(val: &Value) -> bool {
    !matches!(val, Value::Ext(_) | Value::Undef | Value::Null)
}

fn bound_value_is_pure(val: &Value, s1: Option<&State>, control: i32) -> bool {
    match LazyValue::of(val) {
        Some(lazy) => {
            s1.is_some()
                && !lazy.is_uncachable()
                && !eval_control::is_enabled(control)
                && lazy.cached().is_some_and(concrete)
        }
        None => concrete(val),
    }
}

fn bound_obj<'a>(tool: &'a ToolInner, op: Nid, c: &'a Context, control: i32) -> Option<&'a Obj> {
    if tool.sema.kind(op) == VARIABLE_DECL_KIND {
        return c.lookup_cutoff_ref(op, eval_control::is_primed(control));
    }
    c.lookup_ref(op)
        .or_else(|| tool.info(op).and_then(|i| i.tail.as_ref()))
}

fn decl_is_pure(okind: i32, s0: &State, control: i32) -> bool {
    okind == VARIABLE_DECL_KIND && !eval_control::is_primed(control) && fully_assigned(s0)
}

fn is_literal(tool: &ToolInner, node: Nid) -> bool {
    tool.info(node).and_then(|i| i.literal.as_ref()).is_some()
        || matches!(tool.sema.node(node).data, Data::Numeral(_))
}

pub(super) fn pure_argument(
    tool: &ToolInner,
    node: Nid,
    c: &Context,
    s0: &State,
    s1: Option<&State>,
    control: i32,
) -> bool {
    if is_literal(tool, node) {
        return true;
    }
    let Data::OpAppl(appl) = &tool.sema.node(node).data else {
        return false;
    };
    if !appl.operands.is_empty() {
        return false;
    }
    let op = appl.operator;
    let okind = tool.sema.kind(op);
    if !matches!(
        okind,
        VARIABLE_DECL_KIND
            | CONSTANT_DECL_KIND
            | FORMAL_PARAM_KIND
            | BOUND_SYMBOL_KIND
            | USER_DEFINED_OP_KIND
    ) {
        return false;
    }
    match bound_obj(tool, op, c, control) {
        Some(Obj::Value(val)) => bound_value_is_pure(val, s1, control),
        Some(Obj::Node(_)) => false,
        None => decl_is_pure(okind, s0, control),
    }
}

impl ToolInner {
    pub(super) fn eager_prefix(&self, mask: u8, args: &[Nid], c: &Context, control: i32) -> u8 {
        for (k, &arg) in args.iter().enumerate().take(8) {
            let bit = 1u8 << k;
            if (mask & bit) != 0 && !self.reread_is_unobservable(arg, c, control) {
                return mask & (bit - 1);
            }
        }
        mask
    }

    #[inline]
    pub(super) fn reread_is_unobservable(&self, arg: Nid, c: &Context, control: i32) -> bool {
        if eval_control::is_enabled(control) {
            return self.yields_concrete(arg, c, control);
        }
        let bound = if eval_control::is_init(control) {
            CONSTANT_LEVEL
        } else {
            VARIABLE_LEVEL
        };
        let node = self.sema.node(arg);
        if let Data::OpAppl(appl) = &node.data {
            if appl.operands.is_empty() {
                if let Some(Obj::Value(value)) = bound_obj(self, appl.operator, c, control) {
                    if let Some(lazy) = LazyValue::of(value) {
                        return !lazy.is_uncachable()
                            && (lazy.has_cached_value()
                                || self.sema.node(lazy.expr).lvl.level <= bound);
                    }
                }
            }
        }
        node.lvl.level <= bound
    }

    fn yields_concrete(&self, arg: Nid, c: &Context, control: i32) -> bool {
        if is_literal(self, arg) {
            return true;
        }
        match &self.sema.node(arg).data {
            Data::OpAppl(appl) if appl.operands.is_empty() => matches!(
                bound_obj(self, appl.operator, c, control),
                Some(Obj::Value(val)) if concrete(val)
            ),
            _ => false,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn finish_eager_bail(
        &self,
        bail: &EagerBail<'_>,
        env: &EnvBuf,
        failed: Option<Value>,
        c: &Context,
        s0: &State,
        s1: Option<&State>,
        control: i32,
    ) -> VResult<Value> {
        let mut c1 = c.clone();
        let mut failed = failed;
        for (k, &arg) in bail.args.iter().enumerate() {
            let obj = match env.get(k) {
                Some(val) => Obj::Value(val.clone()),
                None => match failed.take() {
                    Some(val) => Obj::Value(val),
                    None if (bail.strict_mask & (1u8 << k)) != 0 => {
                        Obj::Value(self.eval(arg, c, s0, s1, control)?)
                    }
                    None => self.get_val(arg, c, true),
                },
            };
            c1.push(bail.params[k], obj);
        }
        self.eval(self.op_body(bail.op), &c1, s0, s1, control)
    }
}
