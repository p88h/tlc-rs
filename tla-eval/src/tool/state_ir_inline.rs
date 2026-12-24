use tla_intern::Tok;
use tla_sema::ast::*;
use tla_sema::graph::Nid;
use tla_value::Value;

use crate::context::Context;
use crate::obj::Obj;
use crate::tool::state_ir::{sym_bit, BoolIr, EvalEnv, QuantIr, ValIr};
use crate::tool::state_ir_compile::Compiler;

pub(super) fn eval_quant(
    forall: bool,
    r: usize,
    bound: &QuantIr,
    body: &BoolIr,
    env: &mut EvalEnv<'_>,
) -> Option<bool> {
    match bound {
        QuantIr::Range(lo_ir, hi_ir) => {
            let lo = lo_ir.eval_int(env)?;
            let hi = hi_ir.eval_int(env)?;
            if lo > hi {
                return Some(forall);
            }
            let mut cur = lo;
            loop {
                env.regs[r] = Value::Int(cur);
                let res = body.eval(env)?;
                if forall && !res {
                    env.regs[r] = Value::Null;
                    return Some(false);
                }
                if !forall && res {
                    env.regs[r] = Value::Null;
                    return Some(true);
                }
                if cur == hi {
                    break;
                }
                cur = cur.checked_add(1)?;
            }
            env.regs[r] = Value::Null;
            Some(forall)
        }
        QuantIr::Set(set_ir) => {
            let bound_val = set_ir.eval_ref(env)?.into_owned();
            match &bound_val {
                Value::Interval(intv) => {
                    if intv.low > intv.high {
                        return Some(forall);
                    }
                    let mut cur = intv.low;
                    loop {
                        env.regs[r] = Value::Int(cur);
                        let res = body.eval(env)?;
                        if forall && !res {
                            env.regs[r] = Value::Null;
                            return Some(false);
                        }
                        if !forall && res {
                            env.regs[r] = Value::Null;
                            return Some(true);
                        }
                        if cur == intv.high {
                            break;
                        }
                        cur = cur.checked_add(1)?;
                    }
                    env.regs[r] = Value::Null;
                    Some(forall)
                }
                Value::Set(set) => {
                    let elems = set.normalized_elems().ok()?;
                    for elem in elems {
                        if matches!(elem, Value::Null) {
                            env.regs[r] = Value::Null;
                            return None;
                        }
                        env.regs[r] = elem.clone();
                        let res = body.eval(env)?;
                        if forall && !res {
                            env.regs[r] = Value::Null;
                            return Some(false);
                        }
                        if !forall && res {
                            env.regs[r] = Value::Null;
                            return Some(true);
                        }
                    }
                    env.regs[r] = Value::Null;
                    Some(forall)
                }
                _ => None,
            }
        }
        QuantIr::SetDiff(lhs_ir, rhs_ir) => {
            let lhs = lhs_ir.eval_ref(env)?.into_owned();
            let rhs = rhs_ir.eval_ref(env)?.into_owned();
            match &lhs {
                Value::Set(set) => {
                    let elems = set.normalized_elems().ok()?;
                    let mut short: Option<bool> = None;
                    for elem in elems {
                        if matches!(elem, Value::Null) {
                            env.regs[r] = Value::Null;
                            return None;
                        }
                        if rhs.member(elem).ok()? || short.is_some() {
                            continue;
                        }
                        env.regs[r] = elem.clone();
                        let res = body.eval(env)?;
                        if forall && !res {
                            short = Some(false);
                        } else if !forall && res {
                            short = Some(true);
                        }
                    }
                    env.regs[r] = Value::Null;
                    Some(short.unwrap_or(forall))
                }
                Value::Interval(intv) => {
                    if intv.low > intv.high {
                        return Some(forall);
                    }
                    let mut short: Option<bool> = None;
                    let mut cur = intv.low;
                    loop {
                        let elem = Value::Int(cur);
                        if !rhs.member(&elem).ok()? && short.is_none() {
                            env.regs[r] = elem;
                            let res = body.eval(env)?;
                            if forall && !res {
                                short = Some(false);
                            } else if !forall && res {
                                short = Some(true);
                            }
                        }
                        if cur == intv.high {
                            break;
                        }
                        cur = cur.checked_add(1)?;
                    }
                    env.regs[r] = Value::Null;
                    Some(short.unwrap_or(forall))
                }
                _ => None,
            }
        }
    }
}

#[inline]
pub(super) fn slots_unchanged(env: &EvalEnv<'_>, slots: &[u16]) -> Option<bool> {
    let next = env.s1?;
    for &slot in slots {
        let loc = slot as usize;
        let v0 = env.s0.value_ref_at(loc)??;
        let v1 = next.value_ref_at(loc)??;
        if matches!(v0, Value::Ext(_)) || matches!(v1, Value::Ext(_)) {
            return None;
        }
        if !v0.same_object(v1) && !v0.equals(v1).ok()? {
            return Some(false);
        }
    }
    Some(true)
}

#[inline]
pub(super) fn select_compound_ref<'a>(f_val: &'a Value, k: &Value) -> Option<&'a Value> {
    let sel = match f_val {
        Value::Fcn(fcn) => fcn.select_ref(k).ok()???,
        Value::Tuple(tup) => {
            let Value::Int(idx) = k else {
                return None;
            };
            if *idx < 1 || (*idx as usize) > tup.elems.len() {
                return None;
            }
            &tup.elems[(*idx - 1) as usize]
        }
        Value::Record(rcd) => {
            let Value::Str(tok) = k else {
                return None;
            };
            rcd.select_ref(*tok)?
        }
        _ => return None,
    };
    if matches!(sel, Value::Null | Value::Ext(_)) {
        None
    } else {
        Some(sel)
    }
}

#[inline]
pub(super) fn select_record_ref(r_val: &Value, tok: Tok) -> Option<&Value> {
    let Value::Record(rcd) = r_val else {
        return None;
    };
    let sel = rcd.select_ref(tok)?;
    if matches!(sel, Value::Null | Value::Ext(_)) {
        None
    } else {
        Some(sel)
    }
}

impl<'a> Compiler<'a> {
    pub(super) fn compile_any_val(
        &mut self,
        node: Nid,
        primed: bool,
        depth: usize,
    ) -> Option<ValIr> {
        if let Some(v) = self.compile_val(node, primed, depth) {
            return Some(v);
        }
        self.compile_bool(node, primed, depth)
            .map(|b| ValIr::FromBool(Box::new(b)))
    }

    pub(super) fn compile_let_bool(
        &mut self,
        op_defs: &[Nid],
        body: Nid,
        primed: bool,
        depth: usize,
    ) -> Option<BoolIr> {
        if op_defs.is_empty() || self.regs.len() + op_defs.len() > self.reg_limit {
            return None;
        }
        let base_len = self.regs.len();
        let mut bound_regs = Vec::with_capacity(op_defs.len());
        for &op_def in op_defs {
            if self.tool.sema.kind(op_def) != USER_DEFINED_OP_KIND
                || self.tool.sema.arity(op_def) != 0
            {
                self.pop_scope(base_len);
                return None;
            }
            let d_body = self.tool.sema.op_def(op_def).body;
            let Some(val_ir) = self.compile_any_val(d_body, primed, depth + 1) else {
                self.pop_scope(base_len);
                return None;
            };
            let Some(reg) = self.push_reg(op_def) else {
                self.pop_scope(base_len);
                return None;
            };
            bound_regs.push((reg, val_ir));
        }
        let inner = self.compile_bool(body, primed, depth + 1);
        self.pop_scope(base_len);
        let mut acc = inner?;
        for (reg, val) in bound_regs.into_iter().rev() {
            acc = BoolIr::Let {
                reg,
                val: Box::new(val),
                body: Box::new(acc),
            };
        }
        Some(acc)
    }

    pub(super) fn compile_let_val(
        &mut self,
        op_defs: &[Nid],
        body: Nid,
        primed: bool,
        depth: usize,
    ) -> Option<ValIr> {
        if op_defs.is_empty() || self.regs.len() + op_defs.len() > self.reg_limit {
            return None;
        }
        let base_len = self.regs.len();
        let mut bound_regs = Vec::with_capacity(op_defs.len());
        for &op_def in op_defs {
            if self.tool.sema.kind(op_def) != USER_DEFINED_OP_KIND
                || self.tool.sema.arity(op_def) != 0
            {
                self.pop_scope(base_len);
                return None;
            }
            let d_body = self.tool.sema.op_def(op_def).body;
            let Some(val_ir) = self.compile_any_val(d_body, primed, depth + 1) else {
                self.pop_scope(base_len);
                return None;
            };
            let Some(reg) = self.push_reg(op_def) else {
                self.pop_scope(base_len);
                return None;
            };
            bound_regs.push((reg, val_ir));
        }
        let inner = self.compile_val(body, primed, depth + 1);
        self.pop_scope(base_len);
        let mut acc = inner?;
        for (reg, val) in bound_regs.into_iter().rev() {
            acc = ValIr::Let {
                reg,
                val: Box::new(val),
                body: Box::new(acc),
            };
        }
        Some(acc)
    }

    pub(super) fn compile_case_bool(
        &mut self,
        args: &[Nid],
        primed: bool,
        depth: usize,
    ) -> Option<BoolIr> {
        let mut arms = Vec::with_capacity(args.len());
        let mut other: Option<Box<BoolIr>> = None;
        for &pair_node in args {
            if self.tool.sema.kind(pair_node) != OP_APPL_KIND {
                return None;
            }
            let pair_args = &self.tool.sema.op_appl(pair_node).operands;
            if pair_args.len() != 2 {
                return None;
            }
            if pair_args[0].is_null() {
                other = Some(Box::new(self.compile_bool(
                    pair_args[1],
                    primed,
                    depth + 1,
                )?));
            } else {
                arms.push((
                    self.compile_bool(pair_args[0], primed, depth + 1)?,
                    self.compile_bool(pair_args[1], primed, depth + 1)?,
                ));
            }
        }
        Some(BoolIr::Case {
            arms: arms.into_boxed_slice(),
            other,
        })
    }

    pub(super) fn compile_case_val(
        &mut self,
        args: &[Nid],
        primed: bool,
        depth: usize,
    ) -> Option<ValIr> {
        let mut arms = Vec::with_capacity(args.len());
        let mut other: Option<Box<ValIr>> = None;
        for &pair_node in args {
            if self.tool.sema.kind(pair_node) != OP_APPL_KIND {
                return None;
            }
            let pair_args = &self.tool.sema.op_appl(pair_node).operands;
            if pair_args.len() != 2 {
                return None;
            }
            if pair_args[0].is_null() {
                other = Some(Box::new(self.compile_val(
                    pair_args[1],
                    primed,
                    depth + 1,
                )?));
            } else {
                arms.push((
                    self.compile_bool(pair_args[0], primed, depth + 1)?,
                    self.compile_val(pair_args[1], primed, depth + 1)?,
                ));
            }
        }
        Some(ValIr::Case {
            arms: arms.into_boxed_slice(),
            other,
        })
    }

    pub(super) fn prepare_user_op_args(
        &mut self,
        op: Nid,
        args: &[Nid],
        primed: bool,
        depth: usize,
    ) -> Option<(Nid, Vec<Nid>, Vec<ValIr>)> {
        if args.is_empty()
            || args.len() > 8
            || self.regs.contains(&op)
            || self.tool.sema.kind(op) != USER_DEFINED_OP_KIND
        {
            return None;
        }
        if !matches!(
            self.tool.lookup(op, &Context::empty(), false),
            Obj::Node(n) if n == op
        ) {
            return None;
        }
        let def = self.tool.sema.op_def(op);
        let params = def.params.as_deref()?;
        if params.len() != args.len()
            || def.body.is_null()
            || params.iter().any(|&p| self.tool.sema.arity(p) != 0)
            || self.regs.len() + params.len() > self.reg_limit
        {
            return None;
        }
        let mut arg_vals = Vec::with_capacity(args.len());
        for &arg_nid in args {
            arg_vals.push(self.compile_any_val(arg_nid, primed, depth + 1)?);
        }
        self.sym_mask |= sym_bit(op);
        Some((def.body, params.to_vec(), arg_vals))
    }

    pub(super) fn compile_user_op_bool(
        &mut self,
        op: Nid,
        args: &[Nid],
        primed: bool,
        depth: usize,
    ) -> Option<BoolIr> {
        let (body, params, arg_vals) = self.prepare_user_op_args(op, args, primed, depth)?;
        let base_len = self.regs.len();
        let mut assigned = Vec::with_capacity(params.len());
        for (p, val) in params.into_iter().zip(arg_vals) {
            let Some(reg) = self.push_reg(p) else {
                self.pop_scope(base_len);
                return None;
            };
            assigned.push((reg, val));
        }
        let inner = self.compile_bool(body, primed, depth + 1);
        self.pop_scope(base_len);
        let mut acc = inner?;
        for (reg, val) in assigned.into_iter().rev() {
            acc = BoolIr::Let {
                reg,
                val: Box::new(val),
                body: Box::new(acc),
            };
        }
        Some(acc)
    }

    pub(super) fn compile_user_op_val(
        &mut self,
        op: Nid,
        args: &[Nid],
        primed: bool,
        depth: usize,
    ) -> Option<ValIr> {
        let (body, params, arg_vals) = self.prepare_user_op_args(op, args, primed, depth)?;
        let base_len = self.regs.len();
        let mut assigned = Vec::with_capacity(params.len());
        for (p, val) in params.into_iter().zip(arg_vals) {
            let Some(reg) = self.push_reg(p) else {
                self.pop_scope(base_len);
                return None;
            };
            assigned.push((reg, val));
        }
        let inner = self.compile_val(body, primed, depth + 1);
        self.pop_scope(base_len);
        let mut acc = inner?;
        for (reg, val) in assigned.into_iter().rev() {
            acc = ValIr::Let {
                reg,
                val: Box::new(val),
                body: Box::new(acc),
            };
        }
        Some(acc)
    }
}
