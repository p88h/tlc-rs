use tla_intern::Tok;
use tla_sema::ast::*;
use tla_sema::graph::{Data, Nid};
use tla_value::error::VResult;
use tla_value::Value;

use crate::context::Context;
use crate::obj::Obj;
use crate::state::State;
use crate::tool::bitset::BitSet64;
use crate::tool::{ir_stats, ToolInner};
use crate::values::LazyValue;

pub(super) const MAX_IR_ENV: usize = 24;

#[derive(Debug, Clone)]
pub(crate) struct CompiledOp {
    pub(super) ir: Ir,
    pub(super) sym_mask: u64,
    pub(super) deps: Box<[Nid]>,
}

#[derive(Debug, Clone)]
pub(crate) enum Ir {
    Param(usize),
    Int(i32),
    Str(Tok),
    Const(Value),
    Add(Box<Ir>, Box<Ir>),
    Sub(Box<Ir>, Box<Ir>),
    Mul(Box<Ir>, Box<Ir>),
    Mod(Box<Ir>, Box<Ir>),
    Div(Box<Ir>, Box<Ir>),
    Lt(Box<Ir>, Box<Ir>),
    Le(Box<Ir>, Box<Ir>),
    Gt(Box<Ir>, Box<Ir>),
    Geq(Box<Ir>, Box<Ir>),
    Eq(Box<Ir>, Box<Ir>),
    Neq(Box<Ir>, Box<Ir>),
    And(Box<Ir>, Box<Ir>),
    Or(Box<Ir>, Box<Ir>),
    AndList(Box<[Ir]>),
    OrList(Box<[Ir]>),
    Implies(Box<Ir>, Box<Ir>),
    Equiv(Box<Ir>, Box<Ir>),
    Not(Box<Ir>),
    If(Box<Ir>, Box<Ir>, Box<Ir>),
    Case {
        arms: Box<[(Ir, Ir)]>,
        other: Option<Box<Ir>>,
    },
    InBitSet {
        expr: Box<Ir>,
        set: BitSet64,
        invert: bool,
    },
    Let {
        rhs: Box<Ir>,
        body: Box<Ir>,
    },
    Forall {
        lo: Box<Ir>,
        hi: Box<Ir>,
        body: Box<Ir>,
    },
    Exists {
        lo: Box<Ir>,
        hi: Box<Ir>,
        body: Box<Ir>,
    },
}

pub(crate) struct EnvBuf {
    slots: [Value; MAX_IR_ENV],
    len: usize,
}

impl EnvBuf {
    #[inline]
    pub(crate) fn new() -> EnvBuf {
        EnvBuf {
            slots: [const { Value::Null }; MAX_IR_ENV],
            len: 0,
        }
    }

    #[inline]
    pub(crate) fn push(&mut self, val: Value) -> Option<()> {
        if self.len >= MAX_IR_ENV {
            return None;
        }
        self.slots[self.len] = val;
        self.len += 1;
        Some(())
    }

    #[inline]
    pub(crate) fn pop(&mut self) {
        if self.len > 0 {
            self.len -= 1;
            self.slots[self.len] = Value::Null;
        }
    }

    #[inline]
    pub(crate) fn truncate(&mut self, target: usize) {
        while self.len > target {
            self.len -= 1;
            self.slots[self.len] = Value::Null;
        }
    }

    #[inline]
    pub(crate) fn get(&self, index: usize) -> Option<&Value> {
        if index < self.len {
            Some(&self.slots[index])
        } else {
            None
        }
    }
}

#[inline]
pub(super) fn is_scalar_val(val: &Value) -> bool {
    matches!(
        val,
        Value::Int(_) | Value::Bool(_) | Value::Str(_) | Value::Model(_)
    )
}

impl Ir {
    pub(crate) fn eval(&self, env: &mut EnvBuf) -> Option<Value> {
        match self {
            Ir::Param(index) => {
                let val = env.get(*index)?;
                if is_scalar_val(val) {
                    Some(val.clone())
                } else {
                    None
                }
            }
            Ir::Int(value) => Some(Value::Int(*value)),
            Ir::Str(tok) => Some(Value::Str(*tok)),
            Ir::Const(val) => Some(val.clone()),
            Ir::Add(a, b) => ints(a, b, env, |x, y| x.checked_add(y).map(Value::Int)),
            Ir::Sub(a, b) => ints(a, b, env, |x, y| x.checked_sub(y).map(Value::Int)),
            Ir::Mul(a, b) => ints(a, b, env, |x, y| x.checked_mul(y).map(Value::Int)),
            Ir::Mod(a, b) => {
                let (x, y) = (int(a, env)?, int(b, env)?);
                if y <= 0 {
                    return None;
                }
                let remainder = x.wrapping_rem(y);
                Some(Value::Int(if remainder < 0 {
                    remainder + y
                } else {
                    remainder
                }))
            }
            Ir::Div(a, b) => {
                let (x, y) = (int(a, env)?, int(b, env)?);
                if y == 0 || (x == i32::MIN && y == -1) {
                    return None;
                }
                let mut quotient = x.wrapping_div(y);
                if ((x < 0) != (y < 0)) && quotient.wrapping_mul(y) != x {
                    quotient -= 1;
                }
                Some(Value::Int(quotient))
            }
            Ir::Lt(a, b) => ints(a, b, env, |x, y| Some(Value::Bool(x < y))),
            Ir::Le(a, b) => ints(a, b, env, |x, y| Some(Value::Bool(x <= y))),
            Ir::Gt(a, b) => ints(a, b, env, |x, y| Some(Value::Bool(x > y))),
            Ir::Geq(a, b) => ints(a, b, env, |x, y| Some(Value::Bool(x >= y))),
            Ir::Eq(a, b) => bool_of(a.eval(env)?.equals(&b.eval(env)?).ok()?),
            Ir::Neq(a, b) => bool_of(!a.eval(env)?.equals(&b.eval(env)?).ok()?),
            Ir::And(a, b) => match bools(a, env)? {
                false => Some(Value::Bool(false)),
                true => Some(Value::Bool(bools(b, env)?)),
            },
            Ir::Or(a, b) => match bools(a, env)? {
                true => Some(Value::Bool(true)),
                false => Some(Value::Bool(bools(b, env)?)),
            },
            Ir::AndList(items) => {
                for item in items.iter() {
                    if !bools(item, env)? {
                        return Some(Value::Bool(false));
                    }
                }
                Some(Value::Bool(true))
            }
            Ir::OrList(items) => {
                for item in items.iter() {
                    if bools(item, env)? {
                        return Some(Value::Bool(true));
                    }
                }
                Some(Value::Bool(false))
            }
            Ir::Implies(a, b) => match bools(a, env)? {
                false => Some(Value::Bool(true)),
                true => Some(Value::Bool(bools(b, env)?)),
            },
            Ir::Equiv(a, b) => bool_of(bools(a, env)? == bools(b, env)?),
            Ir::Not(a) => bool_of(!bools(a, env)?),
            Ir::If(cond, then, otherwise) => {
                if bools(cond, env)? {
                    then.eval(env)
                } else {
                    otherwise.eval(env)
                }
            }
            Ir::Case { arms, other } => {
                for (guard, body) in arms.iter() {
                    if bools(guard, env)? {
                        return body.eval(env);
                    }
                }
                other.as_ref()?.eval(env)
            }
            Ir::InBitSet { expr, set, invert } => {
                let v = expr.eval(env)?;
                set.contains(&v).map(|hit| Value::Bool(hit ^ *invert))
            }
            Ir::Let { rhs, body } => {
                let val = rhs.eval(env)?;
                let base = env.len;
                env.push(val)?;
                let res = body.eval(env);
                env.truncate(base);
                res
            }
            Ir::Forall { lo, hi, body } => {
                let (low, high) = (int(lo, env)?, int(hi, env)?);
                let mut value = low;
                while value <= high {
                    env.push(Value::Int(value))?;
                    let holds = bools(body, env);
                    env.pop();
                    if !holds? {
                        return Some(Value::Bool(false));
                    }
                    value = value.checked_add(1)?;
                }
                Some(Value::Bool(true))
            }
            Ir::Exists { lo, hi, body } => {
                let (low, high) = (int(lo, env)?, int(hi, env)?);
                let mut value = low;
                while value <= high {
                    env.push(Value::Int(value))?;
                    let holds = bools(body, env);
                    env.pop();
                    if holds? {
                        return Some(Value::Bool(true));
                    }
                    value = value.checked_add(1)?;
                }
                Some(Value::Bool(false))
            }
        }
    }
}

#[inline]
fn int(node: &Ir, env: &mut EnvBuf) -> Option<i32> {
    match node.eval(env)? {
        Value::Int(value) => Some(value),
        _ => None,
    }
}

#[inline]
fn bools(node: &Ir, env: &mut EnvBuf) -> Option<bool> {
    match node.eval(env)? {
        Value::Bool(value) => Some(value),
        _ => None,
    }
}

#[inline]
fn bool_of(value: bool) -> Option<Value> {
    Some(Value::Bool(value))
}

#[inline]
fn ints(a: &Ir, b: &Ir, env: &mut EnvBuf, op: impl Fn(i32, i32) -> Option<Value>) -> Option<Value> {
    op(int(a, env)?, int(b, env)?)
}

pub(crate) fn compile(tool: &ToolInner, body: Nid, params: &[Nid]) -> Option<CompiledOp> {
    super::compiled_build::compile_op(tool, body, params)
}

impl ToolInner {
    pub(crate) fn eval_compiled_predicate(
        &self,
        op: Nid,
        args: &[Nid],
        c: &Context,
        s0: &State,
        s1: Option<&State>,
        control: i32,
    ) -> VResult<Option<bool>> {
        let stats = ir_stats::enabled();
        if stats {
            ir_stats::count_predicate();
        }
        let Some(info) = self.info(op) else {
            if stats {
                ir_stats::attempt();
                ir_stats::miss(op, ir_stats::MISS_NO_INFO);
            }
            return Ok(None);
        };
        if info.compiled.is_none() {
            if stats {
                ir_stats::attempt();
                ir_stats::miss(op, not_compiled_reason(self, op));
            }
            return Ok(None);
        }
        if self.sema.node(info.op_body).lvl.level > 1 {
            if stats {
                ir_stats::attempt();
                ir_stats::miss(op, ir_stats::MISS_LEVEL);
            }
            return Ok(None);
        }
        for &arg in args {
            if self.sema.node(arg).lvl.level > VARIABLE_LEVEL || !pure_s0_pred_arg(self, arg, c) {
                if stats {
                    ir_stats::attempt();
                    ir_stats::miss(op, ir_stats::MISS_IMPURE_ARG);
                }
                return Ok(None);
            }
        }
        match self.eval_compiled(op, args, c, s0, s1, control)? {
            Some(Value::Bool(flag)) => Ok(Some(flag)),
            _ => Ok(None),
        }
    }

    pub(crate) fn eval_compiled(
        &self,
        op: Nid,
        args: &[Nid],
        c: &Context,
        s0: &State,
        s1: Option<&State>,
        control: i32,
    ) -> VResult<Option<Value>> {
        let stats = ir_stats::enabled();
        if stats {
            ir_stats::attempt();
        }
        let Some(info) = self.info(op) else {
            if stats {
                ir_stats::miss(op, ir_stats::MISS_NO_INFO);
            }
            return Ok(None);
        };
        let Some(compiled) = info.compiled.as_ref() else {
            if stats {
                ir_stats::miss(op, not_compiled_reason(self, op));
            }
            return Ok(None);
        };
        if args.len() > 8 {
            if stats {
                ir_stats::miss(op, ir_stats::MISS_ARITY);
            }
            return Ok(None);
        }
        let params = self.sema.op_def(op).params.as_deref().unwrap_or(&[]);
        if args.len() != params.len() {
            if stats {
                ir_stats::miss(op, ir_stats::MISS_ARITY);
            }
            return Ok(None);
        }
        if (c.raw_mask() & compiled.sym_mask) != 0
            && compiled.deps.iter().any(|&d| c.lookup_ref(d).is_some())
        {
            if stats {
                ir_stats::miss(op, ir_stats::MISS_BAIL);
            }
            return Ok(None);
        }
        let strict_mask = if !crate::callstack::recording_threads() && !crate::coverage::enabled() {
            info.strict_params.map_or(0, |(_, _, m)| m)
        } else {
            0
        };
        for (k, &arg) in args.iter().enumerate() {
            if (strict_mask & (1u8 << k)) == 0 && !pure_argument(self, arg, c) {
                if stats {
                    ir_stats::miss(op, ir_stats::MISS_IMPURE_ARG);
                }
                return Ok(None);
            }
        }
        let mut env = EnvBuf::new();
        for &arg in args {
            let val = match self.eval_borrowed(arg, c, s0, s1, control)? {
                Some(borrowed) => borrowed.clone(),
                None => self.eval(arg, c, s0, s1, control)?,
            };
            if is_scalar_val(&val) && env.push(val).is_some() {
                continue;
            }
            if stats {
                ir_stats::miss(op, ir_stats::MISS_NON_SCALAR_ARG);
            }
            return Ok(None);
        }
        match compiled.ir.eval(&mut env) {
            Some(value) => {
                if stats {
                    ir_stats::hit();
                }
                Ok(Some(value))
            }
            None => {
                if stats {
                    ir_stats::miss(op, ir_stats::MISS_BAIL);
                }
                Ok(None)
            }
        }
    }
}

fn not_compiled_reason(tool: &ToolInner, op: Nid) -> usize {
    if tool.sema.kind(op) == USER_DEFINED_OP_KIND && tool.sema.op_def(op).params.is_none() {
        ir_stats::MISS_NULLARY
    } else {
        ir_stats::MISS_BODY
    }
}

fn pure_s0_pred_arg(tool: &ToolInner, node: Nid, c: &Context) -> bool {
    if tool.info(node).and_then(|i| i.literal.as_ref()).is_some() {
        return true;
    }
    match &tool.sema.node(node).data {
        Data::Numeral(_) => true,
        Data::OpAppl(appl) if appl.operands.is_empty() => {
            let op = appl.operator;
            let okind = tool.sema.kind(op);
            if let Some(Obj::Value(val)) = c.lookup_ref(op) {
                if let Some(lazy) = LazyValue::of(val) {
                    return tool.sema.node(lazy.expr).lvl.level <= VARIABLE_LEVEL
                        && lazy.has_cached_value();
                }
                return !matches!(val, Value::Ext(_));
            }
            matches!(
                okind,
                VARIABLE_DECL_KIND | CONSTANT_DECL_KIND | BOUND_SYMBOL_KIND
            ) || (okind == USER_DEFINED_OP_KIND
                && tool
                    .info(op)
                    .and_then(|i| i.tail.as_ref())
                    .is_some_and(|obj| matches!(obj, Obj::Value(v) if !matches!(v, Value::Ext(_)))))
        }
        _ => false,
    }
}

fn pure_argument(tool: &ToolInner, node: Nid, c: &Context) -> bool {
    if tool.info(node).and_then(|i| i.literal.as_ref()).is_some() {
        return true;
    }
    match &tool.sema.node(node).data {
        Data::Numeral(_) => true,
        Data::OpAppl(appl) if appl.operands.is_empty() => {
            let okind = tool.sema.kind(appl.operator);
            if matches!(okind, VARIABLE_DECL_KIND | CONSTANT_DECL_KIND) {
                return true;
            }
            if matches!(okind, FORMAL_PARAM_KIND | BOUND_SYMBOL_KIND) {
                return match c.lookup_ref(appl.operator).and_then(|obj| match obj {
                    Obj::Value(val) => LazyValue::of(val),
                    _ => None,
                }) {
                    Some(lazy) => lazy.has_cached_value(),
                    None => true,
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
                    if let Some(lazy) = LazyValue::of(val) {
                        return lazy.has_cached_value();
                    }
                }
            }
            false
        }
        _ => false,
    }
}
