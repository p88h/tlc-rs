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

#[inline]
pub(crate) fn eager_is_unobservable(s0: &State, s1: Option<&State>) -> bool {
    s1.is_some() && s0.all_assigned()
}

pub(super) struct EagerBail<'a> {
    pub op: Nid,
    pub params: &'a [Nid],
    pub args: &'a [Nid],
    pub strict_mask: u8,
}

fn decl_is_pure(tool: &ToolInner, op: Nid, okind: i32, s0: &State) -> bool {
    match okind {
        VARIABLE_DECL_KIND => s0.all_assigned(),
        CONSTANT_DECL_KIND => tool
            .info(op)
            .and_then(|i| i.tail.as_ref())
            .is_some_and(|obj| matches!(obj, Obj::Value(v) if !matches!(v, Value::Ext(_)))),
        _ => false,
    }
}

fn lazy_reads_cached(val: &Value) -> Option<bool> {
    LazyValue::of(val).map(LazyValue::has_cached_value)
}

pub(super) fn pure_s0_pred_arg(tool: &ToolInner, node: Nid, c: &Context, s0: &State) -> bool {
    if tool.info(node).and_then(|i| i.literal.as_ref()).is_some() {
        return true;
    }
    match &tool.sema.node(node).data {
        Data::Numeral(_) => true,
        Data::OpAppl(appl) if appl.operands.is_empty() => {
            let op = appl.operator;
            let okind = tool.sema.kind(op);
            if let Some(Obj::Value(val)) = c.lookup_ref(op) {
                if let Some(cached) = lazy_reads_cached(val) {
                    return cached;
                }
                return !matches!(val, Value::Ext(_));
            }
            okind == BOUND_SYMBOL_KIND
                || decl_is_pure(tool, op, okind, s0)
                || (okind == USER_DEFINED_OP_KIND
                    && tool.info(op).and_then(|i| i.tail.as_ref()).is_some_and(
                        |obj| matches!(obj, Obj::Value(v) if !matches!(v, Value::Ext(_))),
                    ))
        }
        _ => false,
    }
}

pub(super) fn pure_argument(tool: &ToolInner, node: Nid, c: &Context, s0: &State) -> bool {
    if tool.info(node).and_then(|i| i.literal.as_ref()).is_some() {
        return true;
    }
    match &tool.sema.node(node).data {
        Data::Numeral(_) => true,
        Data::OpAppl(appl) if appl.operands.is_empty() => {
            let okind = tool.sema.kind(appl.operator);
            if matches!(okind, VARIABLE_DECL_KIND | CONSTANT_DECL_KIND) {
                return match c.lookup_ref(appl.operator) {
                    Some(Obj::Value(val)) => {
                        lazy_reads_cached(val).unwrap_or(!matches!(val, Value::Ext(_)))
                    }
                    Some(Obj::Node(_)) => false,
                    None => decl_is_pure(tool, appl.operator, okind, s0),
                };
            }
            if matches!(okind, FORMAL_PARAM_KIND | BOUND_SYMBOL_KIND) {
                return match c.lookup_ref(appl.operator) {
                    Some(Obj::Value(val)) => lazy_reads_cached(val).unwrap_or(true),
                    _ => true,
                };
            }
            if okind == USER_DEFINED_OP_KIND {
                if let Some(Obj::Value(val)) = c
                    .lookup_ref(appl.operator)
                    .or_else(|| tool.info(appl.operator).and_then(|i| i.tail.as_ref()))
                {
                    if !matches!(val, Value::Ext(_)) {
                        return true;
                    }
                    if let Some(cached) = lazy_reads_cached(val) {
                        return cached;
                    }
                }
            }
            false
        }
        _ => false,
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
            return true;
        }
        let bound = if eval_control::is_init(control) {
            CONSTANT_LEVEL
        } else {
            VARIABLE_LEVEL
        };
        let node = self.sema.node(arg);
        if let Data::OpAppl(appl) = &node.data {
            if appl.operands.is_empty() {
                let found = c
                    .lookup_ref(appl.operator)
                    .or_else(|| self.info(appl.operator).and_then(|info| info.tail.as_ref()));
                if let Some(Obj::Value(value)) = found {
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
