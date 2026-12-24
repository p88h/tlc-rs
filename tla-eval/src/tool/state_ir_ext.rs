use tla_sema::ast::*;
use tla_sema::graph::{Data, Nid};
use tla_value::Value;

use crate::context::Context;
use crate::obj::Obj;
use crate::opcode::*;
use crate::tool::bitset::{fuse_bool_list, BitSet64};
use crate::tool::direct_fcn::{detect_direct_fcn, DirectFcn};
use crate::tool::state_ir::{sym_bit, BoolIr, EvalEnv, QuantIr, ValIr};
use crate::tool::state_ir_compile::Compiler;
use crate::values::MethodValue;

type DirectFcnCall = (DirectFcn, Vec<(u8, ValIr)>, Vec<BoolIr>);

pub(super) fn eval_sso_empty(
    r: usize,
    bound: &QuantIr,
    body: &BoolIr,
    negate: bool,
    env: &mut EvalEnv<'_>,
) -> Option<bool> {
    let mut any = false;
    match bound {
        QuantIr::Range(lo_ir, hi_ir) => {
            let lo = lo_ir.eval_int(env)?;
            let hi = hi_ir.eval_int(env)?;
            if lo <= hi {
                let mut cur = lo;
                loop {
                    env.regs[r] = Value::Int(cur);
                    any |= body.eval(env)?;
                    if cur == hi {
                        break;
                    }
                    cur = cur.checked_add(1)?;
                }
                env.regs[r] = Value::Null;
            }
        }
        QuantIr::Set(set_ir) => {
            let bound_val = set_ir.eval_ref(env)?.into_owned();
            match &bound_val {
                Value::Interval(intv) => {
                    if intv.low <= intv.high {
                        let mut cur = intv.low;
                        loop {
                            env.regs[r] = Value::Int(cur);
                            any |= body.eval(env)?;
                            if cur == intv.high {
                                break;
                            }
                            cur = cur.checked_add(1)?;
                        }
                        env.regs[r] = Value::Null;
                    }
                }
                Value::Set(set) => {
                    let elems = set.normalized_elems().ok()?;
                    for elem in elems {
                        if matches!(elem, Value::Null) {
                            env.regs[r] = Value::Null;
                            return None;
                        }
                        env.regs[r] = elem.clone();
                        any |= body.eval(env)?;
                    }
                    env.regs[r] = Value::Null;
                }
                _ => return None,
            }
        }
        QuantIr::SetDiff(lhs_ir, rhs_ir) => {
            let lhs = lhs_ir.eval_ref(env)?.into_owned();
            let rhs = rhs_ir.eval_ref(env)?.into_owned();
            match &lhs {
                Value::Set(set) => {
                    let elems = set.normalized_elems().ok()?;
                    for elem in elems {
                        if matches!(elem, Value::Null) {
                            env.regs[r] = Value::Null;
                            return None;
                        }
                        if !rhs.member(elem).ok()? {
                            env.regs[r] = elem.clone();
                            any |= body.eval(env)?;
                        }
                    }
                    env.regs[r] = Value::Null;
                }
                Value::Interval(intv) => {
                    if intv.low <= intv.high {
                        let mut cur = intv.low;
                        loop {
                            let elem = Value::Int(cur);
                            if !rhs.member(&elem).ok()? {
                                env.regs[r] = elem;
                                any |= body.eval(env)?;
                            }
                            if cur == intv.high {
                                break;
                            }
                            cur = cur.checked_add(1)?;
                        }
                        env.regs[r] = Value::Null;
                    }
                }
                _ => return None,
            }
        }
    }
    Some(if negate { any } else { !any })
}

impl<'a> Compiler<'a> {
    pub(super) fn compile_bound(
        &mut self,
        dom_nid: Nid,
        primed: bool,
        depth: usize,
    ) -> Option<QuantIr> {
        if let Some((lo_nid, hi_nid)) = self.tool.standard_range(dom_nid) {
            return Some(QuantIr::Range(
                Box::new(self.compile_val(lo_nid, primed, depth + 1)?),
                Box::new(self.compile_val(hi_nid, primed, depth + 1)?),
            ));
        }
        if self.tool.tool_object(dom_nid).is_none() {
            if let Data::OpAppl(dom_appl) = &self.tool.sema.node(dom_nid).data {
                if self.tool.op_code_of(dom_appl.operator) == OPCODE_SETDIFF
                    && dom_appl.operands.len() == 2
                {
                    return Some(QuantIr::SetDiff(
                        Box::new(self.compile_val(dom_appl.operands[0], primed, depth + 1)?),
                        Box::new(self.compile_val(dom_appl.operands[1], primed, depth + 1)?),
                    ));
                }
            }
        }
        Some(QuantIr::Set(Box::new(self.compile_val(
            dom_nid,
            primed,
            depth + 1,
        )?)))
    }

    pub(super) fn compile_const_lazy_set(
        &mut self,
        opcode: i32,
        args: &[Nid],
        primed: bool,
        depth: usize,
    ) -> Option<ValIr> {
        let val = match opcode {
            OPCODE_SUBSET if args.len() == 1 => {
                let ValIr::Const(inner) = self.compile_val(args[0], primed, depth + 1)? else {
                    return None;
                };
                Value::subset(inner)
            }
            OPCODE_SOF if args.len() == 2 => {
                let ValIr::Const(dom) = self.compile_val(args[0], primed, depth + 1)? else {
                    return None;
                };
                let ValIr::Const(rng) = self.compile_val(args[1], primed, depth + 1)? else {
                    return None;
                };
                Value::set_of_fcns(dom, rng)
            }
            OPCODE_SOR => {
                let mut names = Vec::with_capacity(args.len());
                let mut vals = Vec::with_capacity(args.len());
                for &pair_node in args {
                    if self.tool.sema.kind(pair_node) != OP_APPL_KIND {
                        return None;
                    }
                    let pair = &self.tool.sema.op_appl(pair_node).operands;
                    if pair.len() != 2 {
                        return None;
                    }
                    let Obj::Value(Value::Str(tok)) = self.tool.tool_object(pair[0])? else {
                        return None;
                    };
                    let ValIr::Const(v) = self.compile_val(pair[1], primed, depth + 1)? else {
                        return None;
                    };
                    names.push(tok);
                    vals.push(v);
                }
                Value::set_of_rcds(names, vals, false).ok()?
            }
            _ => return None,
        };
        if !val.is_defined() || val.normalize().is_err() {
            return None;
        }
        Some(ValIr::Const(val))
    }

    fn lookup_direct_fcn(&self, f_node: Nid) -> Option<(Nid, DirectFcn)> {
        if f_node.is_null() || self.tool.tool_object(f_node).is_some() {
            return None;
        }
        let Data::OpAppl(fappl) = &self.tool.sema.node(f_node).data else {
            return None;
        };
        if self.tool.op_code_of(fappl.operator) != 0 || !fappl.operands.is_empty() {
            return None;
        }
        let op = fappl.operator;
        if self.regs.contains(&op)
            || self.tool.sema.kind(op) != USER_DEFINED_OP_KIND
            || self.substituted.contains(&op)
        {
            return None;
        }
        let usable = matches!(
            self.tool.lookup(op, &Context::empty(), false),
            Obj::Node(n) if n == op
        ) || self.pre_evaluated.contains(&op);
        if !usable {
            return None;
        }
        let df = detect_direct_fcn(self.tool, op, self.substituted)?;
        Some((op, df))
    }

    fn prepare_direct_fcn_call(
        &mut self,
        args: &[Nid],
        primed: bool,
        depth: usize,
    ) -> Option<DirectFcnCall> {
        if args.len() != 2 {
            return None;
        }
        let (op, df) = self.lookup_direct_fcn(args[0])?;
        let arity = df.arity as usize;
        if self.regs.len() + arity > self.reg_limit {
            return None;
        }
        let mut arg_vals = Vec::with_capacity(arity);
        if arity == 1 {
            arg_vals.push(self.compile_any_val(args[1], primed, depth + 1)?);
        } else {
            if self.tool.tool_object(args[1]).is_some() {
                return None;
            }
            let Data::OpAppl(tup) = &self.tool.sema.node(args[1]).data else {
                return None;
            };
            if self.tool.op_code_of(tup.operator) != OPCODE_TUP || tup.operands.len() != arity {
                return None;
            }
            for &elem_nid in &tup.operands {
                arg_vals.push(self.compile_any_val(elem_nid, primed, depth + 1)?);
            }
        }
        let mut dom_vals = Vec::with_capacity(arity);
        for &dom_nid in &df.domains[..arity] {
            dom_vals.push(self.compile_val(dom_nid, primed, depth + 1)?);
        }
        let base = self.regs.len();
        if base + arity > self.reg_limit {
            return None;
        }
        let mut assigned = Vec::with_capacity(arity);
        let mut guards = Vec::with_capacity(arity);
        for (i, (val, dom_val)) in arg_vals.into_iter().zip(dom_vals).enumerate() {
            let ValIr::Const(ref cval) = dom_val else {
                return None;
            };
            let reg = (base + i) as u8;
            let guard = if let Some(bs) = BitSet64::from_value(cval) {
                BoolIr::InBitSet {
                    expr: Box::new(ValIr::Reg(reg)),
                    set: bs,
                    invert: false,
                }
            } else {
                BoolIr::In(Box::new(ValIr::Reg(reg)), Box::new(dom_val))
            };
            assigned.push((reg, val));
            guards.push(guard);
        }
        self.sym_mask |= sym_bit(op);
        Some((df, assigned, guards))
    }

    pub(super) fn compile_direct_fcn_val(
        &mut self,
        args: &[Nid],
        primed: bool,
        depth: usize,
    ) -> Option<ValIr> {
        let (df, assigned, guards) = self.prepare_direct_fcn_call(args, primed, depth)?;
        let base_len = self.regs.len();
        let arity = df.arity as usize;
        for &sym in &df.formals[..arity] {
            if self.push_reg(sym).is_none() {
                self.pop_scope(base_len);
                return None;
            }
        }
        let inner = self.compile_val(df.body, primed, depth + 1);
        self.pop_scope(base_len);
        let mut acc = ValIr::Guard(Box::new(fuse_bool_list(true, guards)), Box::new(inner?));
        for (reg, val) in assigned.into_iter().rev() {
            acc = ValIr::Let {
                reg,
                val: Box::new(val),
                body: Box::new(acc),
            };
        }
        Some(acc)
    }

    fn is_empty_set_enum(&self, node: Nid) -> bool {
        if node.is_null() || self.tool.tool_object(node).is_some() {
            return false;
        }
        let Data::OpAppl(appl) = &self.tool.sema.node(node).data else {
            return false;
        };
        self.tool.op_code_of(appl.operator) == OPCODE_SE && appl.operands.is_empty()
    }

    fn compile_sso_node(
        &mut self,
        sso_node: Nid,
        negate: bool,
        primed: bool,
        depth: usize,
    ) -> Option<BoolIr> {
        if sso_node.is_null() || self.tool.tool_object(sso_node).is_some() {
            return None;
        }
        let Data::OpAppl(appl) = &self.tool.sema.node(sso_node).data else {
            return None;
        };
        if self.tool.op_code_of(appl.operator) != OPCODE_SSO
            || appl.operands.len() != 1
            || appl.ranges.len() != 1
        {
            return None;
        }
        let symbols = appl.bounded_bound_symbols.as_ref()?;
        let tuple_ors = appl.tuple_ors.as_ref()?;
        if symbols.len() != 1
            || symbols[0].len() != 1
            || tuple_ors.len() != 1
            || tuple_ors[0]
            || self.regs.len() >= self.reg_limit
        {
            return None;
        }
        let bound = self.compile_bound(appl.ranges[0], primed, depth + 1)?;
        let reg = self.push_reg(symbols[0][0])?;
        let body = self.compile_bool(appl.operands[0], primed, depth + 1);
        self.pop_scope(reg as usize);
        Some(BoolIr::SsoEmpty {
            reg,
            bound,
            body: Box::new(body?),
            negate,
        })
    }

    pub(super) fn compile_sso_empty_cmp(
        &mut self,
        lhs: Nid,
        rhs: Nid,
        negate: bool,
        primed: bool,
        depth: usize,
    ) -> Option<BoolIr> {
        let target = if self.is_empty_set_enum(rhs) {
            lhs
        } else if self.is_empty_set_enum(lhs) {
            rhs
        } else {
            return None;
        };
        if let Some(ir) = self.compile_sso_node(target, negate, primed, depth) {
            return Some(ir);
        }
        if target.is_null() || self.tool.tool_object(target).is_some() {
            return None;
        }
        let Data::OpAppl(appl) = &self.tool.sema.node(target).data else {
            return None;
        };
        if self.tool.op_code_of(appl.operator) != OPCODE_FA || appl.operands.len() != 2 {
            return None;
        }
        let (df, assigned, guards) = self.prepare_direct_fcn_call(&appl.operands, primed, depth)?;
        let base_len = self.regs.len();
        let arity = df.arity as usize;
        for &sym in &df.formals[..arity] {
            if self.push_reg(sym).is_none() {
                self.pop_scope(base_len);
                return None;
            }
        }
        let inner = self.compile_sso_node(df.body, negate, primed, depth + 1);
        self.pop_scope(base_len);
        let mut acc = BoolIr::Guard(Box::new(fuse_bool_list(true, guards)), Box::new(inner?));
        for (reg, val) in assigned.into_iter().rev() {
            acc = BoolIr::Let {
                reg,
                val: Box::new(val),
                body: Box::new(acc),
            };
        }
        Some(acc)
    }

    pub(super) fn compile_method_bool(
        &mut self,
        op: Nid,
        args: &[Nid],
        primed: bool,
        depth: usize,
    ) -> Option<BoolIr> {
        let Obj::Value(val) = self.tool.lookup(op, &Context::empty(), false) else {
            return None;
        };
        let method = MethodValue::of(&val)?;
        self.sym_mask |= sym_bit(op);
        let rest = &method.signature[method.signature.find("tlc2.module.")? + 12..];
        let (module, name_part) = rest.split_once('.')?;
        let mname = name_part.split('(').next()?;
        match (module, mname, args.len()) {
            ("Naturals" | "Integers", "LT", 2) => Some(BoolIr::Lt(
                Box::new(self.compile_val(args[0], primed, depth)?),
                Box::new(self.compile_val(args[1], primed, depth)?),
            )),
            ("Naturals" | "Integers", "LE", 2) => Some(BoolIr::Le(
                Box::new(self.compile_val(args[0], primed, depth)?),
                Box::new(self.compile_val(args[1], primed, depth)?),
            )),
            ("Naturals" | "Integers", "GT", 2) => Some(BoolIr::Gt(
                Box::new(self.compile_val(args[0], primed, depth)?),
                Box::new(self.compile_val(args[1], primed, depth)?),
            )),
            ("Naturals" | "Integers", "GEQ", 2) => Some(BoolIr::Geq(
                Box::new(self.compile_val(args[0], primed, depth)?),
                Box::new(self.compile_val(args[1], primed, depth)?),
            )),
            ("FiniteSets", "IsFiniteSet", 1) => Some(BoolIr::IsFinite(Box::new(
                self.compile_val(args[0], primed, depth)?,
            ))),
            _ => None,
        }
    }

    pub(super) fn compile_method_val(
        &mut self,
        op: Nid,
        args: &[Nid],
        primed: bool,
        depth: usize,
    ) -> Option<ValIr> {
        let Obj::Value(val) = self.tool.lookup(op, &Context::empty(), false) else {
            return None;
        };
        let method = MethodValue::of(&val)?;
        self.sym_mask |= sym_bit(op);
        let rest = &method.signature[method.signature.find("tlc2.module.")? + 12..];
        let (module, name_part) = rest.split_once('.')?;
        let mname = name_part.split('(').next()?;
        match (module, mname, args.len()) {
            ("Naturals" | "Integers", "Plus", 2) => Some(ValIr::Add(
                Box::new(self.compile_val(args[0], primed, depth)?),
                Box::new(self.compile_val(args[1], primed, depth)?),
            )),
            ("Naturals" | "Integers", "Minus", 2) => Some(ValIr::Sub(
                Box::new(self.compile_val(args[0], primed, depth)?),
                Box::new(self.compile_val(args[1], primed, depth)?),
            )),
            ("Naturals" | "Integers", "Times", 2) => Some(ValIr::Mul(
                Box::new(self.compile_val(args[0], primed, depth)?),
                Box::new(self.compile_val(args[1], primed, depth)?),
            )),
            ("Naturals" | "Integers", "Divide", 2) => Some(ValIr::Div(
                Box::new(self.compile_val(args[0], primed, depth)?),
                Box::new(self.compile_val(args[1], primed, depth)?),
            )),
            ("Naturals" | "Integers", "Mod", 2) => Some(ValIr::Mod(
                Box::new(self.compile_val(args[0], primed, depth)?),
                Box::new(self.compile_val(args[1], primed, depth)?),
            )),
            ("Naturals" | "Integers", "Neg", 1) => Some(ValIr::Neg(Box::new(
                self.compile_val(args[0], primed, depth)?,
            ))),
            ("FiniteSets", "Cardinality", 1) => Some(ValIr::Cardinality(Box::new(
                self.compile_val(args[0], primed, depth)?,
            ))),
            ("Sequences", "Len", 1) => Some(ValIr::SeqLen(Box::new(
                self.compile_val(args[0], primed, depth)?,
            ))),
            ("Naturals" | "Integers", "DotDot", 2) => {
                let lo = self.compile_val(args[0], primed, depth)?;
                let hi = self.compile_val(args[1], primed, depth)?;
                if let (ValIr::Const(Value::Int(a)), ValIr::Const(Value::Int(b))) = (&lo, &hi) {
                    return Some(ValIr::Const(Value::interval(*a, *b)));
                }
                Some(ValIr::Interval(Box::new(lo), Box::new(hi)))
            }
            _ => None,
        }
    }
}
