use std::collections::HashSet;
use std::sync::Arc;

use tla_sema::ast::*;
use tla_sema::graph::{Data, Nid};
use tla_value::Value;

use crate::context::Context;
use crate::obj::Obj;
use crate::opcode::*;
use crate::tool::bitset::{fuse_bool_list, BitSet64};
use crate::tool::state_ir::{sym_bit, BoolIr, CompiledPred, QuantIr, ValIr, MAX_REGS};
use crate::tool::ToolInner;

pub(super) struct Compiler<'a> {
    pub(super) tool: &'a ToolInner,
    pub(super) variables: &'a [Nid],
    pub(super) substituted: &'a HashSet<Nid>,
    pub(super) pre_evaluated: &'a HashSet<Nid>,
    pub(super) regs: Vec<Nid>,
    pub(super) sym_mask: u64,
    pub(super) uses_prime: bool,
    pub(super) con: Option<&'a Context>,
    pub(super) reg_limit: usize,
    pub(super) keep_regs: bool,
    pub(super) prime: Option<PrimeRegs>,
    pub(super) at_regs: Vec<u8>,
    pub(super) at_used: bool,
}

fn normalize_const(val: &Value) {
    if matches!(
        val,
        Value::SetOfFcns(_) | Value::SetOfRcds(_) | Value::Subset(_)
    ) {
        let _ = val.normalize();
    } else {
        let _ = val.deep_normalize();
    }
}

#[derive(Clone, Copy)]
pub(super) struct PrimeRegs {
    pub(super) base: usize,
    pub(super) assigned: u64,
}

pub(crate) fn compile_nullary_pred(
    tool: &ToolInner,
    variables: &[Nid],
    substituted: &HashSet<Nid>,
    pre_evaluated: &HashSet<Nid>,
    body: Nid,
) -> Option<Arc<CompiledPred>> {
    if body.is_null() {
        return None;
    }
    let mut ctx = Compiler {
        tool,
        variables,
        substituted,
        pre_evaluated,
        regs: Vec::new(),
        sym_mask: 0,
        uses_prime: false,
        con: None,
        reg_limit: MAX_REGS,
        keep_regs: false,
        prime: None,
        at_regs: Vec::new(),
        at_used: false,
    };
    let root = ctx.compile_bool(body, false, 0)?;
    Some(Arc::new(CompiledPred {
        root,
        sym_mask: ctx.sym_mask,
        uses_prime: ctx.uses_prime,
    }))
}

impl<'a> Compiler<'a> {
    pub(super) fn pop_scope(&mut self, base: usize) {
        if self.keep_regs {
            for slot in &mut self.regs[base..] {
                *slot = Nid::NULL;
            }
        } else {
            self.regs.truncate(base);
        }
    }

    fn primed_val(&self, slot: u16) -> Option<ValIr> {
        match self.prime {
            None => Some(ValIr::PrimedVar(slot)),
            Some(p) if (p.assigned >> slot) & 1 == 1 => {
                Some(ValIr::Reg((p.base + slot as usize) as u8))
            }
            Some(_) => None,
        }
    }

    pub(super) fn var_slot(&mut self, op: Nid) -> Option<u16> {
        let pos = self.variables.iter().position(|&v| v == op)?;
        self.sym_mask |= sym_bit(op);
        u16::try_from(pos).ok()
    }

    pub(super) fn collect_var_slots(
        &mut self,
        expr: Nid,
        out: &mut Vec<u16>,
        depth: usize,
    ) -> bool {
        if expr.is_null() || depth > 8 {
            return false;
        }
        let Data::OpAppl(appl) = &self.tool.sema.node(expr).data else {
            return false;
        };
        let opcode = self.tool.op_code_of(appl.operator);
        if opcode == OPCODE_TUP {
            for &elem in &appl.operands {
                if !self.collect_var_slots(elem, out, depth + 1) {
                    return false;
                }
            }
            return true;
        }
        if opcode == 0 && appl.operands.is_empty() {
            if self.regs.contains(&appl.operator) {
                return false;
            }
            if let Some(slot) = self.var_slot(appl.operator) {
                out.push(slot);
                return true;
            }
            if self.tool.sema.kind(appl.operator) == USER_DEFINED_OP_KIND
                && matches!(
                    self.tool.lookup(appl.operator, &Context::empty(), false),
                    Obj::Node(n) if n == appl.operator
                )
            {
                let def = self.tool.sema.op_def(appl.operator);
                if def.params.as_ref().is_none_or(Vec::is_empty) && !def.body.is_null() {
                    self.sym_mask |= sym_bit(appl.operator);
                    return self.collect_var_slots(def.body, out, depth + 1);
                }
            }
        }
        false
    }

    pub(super) fn compile_bool(&mut self, node: Nid, primed: bool, depth: usize) -> Option<BoolIr> {
        if node.is_null() || depth > 32 || self.tool.tool_object(node).is_some() {
            return None;
        }
        match &self.tool.sema.node(node).data {
            Data::Label(lbl) => self.compile_bool(lbl.body, primed, depth + 1),
            Data::LetIn(let_in) => {
                self.compile_let_bool(&let_in.op_defs, let_in.body, primed, depth + 1)
            }
            Data::OpAppl(appl) => {
                let op = appl.operator;
                let args = &appl.operands;
                let opcode = self.tool.op_code_of(op);
                match opcode {
                    OPCODE_CL | OPCODE_LAND => {
                        let mut list = Vec::with_capacity(args.len());
                        for &a in args {
                            list.push(self.compile_bool(a, primed, depth + 1)?);
                        }
                        Some(fuse_bool_list(true, list))
                    }
                    OPCODE_DL | OPCODE_LOR => {
                        let mut list = Vec::with_capacity(args.len());
                        for &a in args {
                            list.push(self.compile_bool(a, primed, depth + 1)?);
                        }
                        Some(fuse_bool_list(false, list))
                    }
                    OPCODE_IMPLIES if args.len() == 2 => Some(BoolIr::Implies(
                        Box::new(self.compile_bool(args[0], primed, depth + 1)?),
                        Box::new(self.compile_bool(args[1], primed, depth + 1)?),
                    )),
                    OPCODE_EQUIV if args.len() == 2 => Some(BoolIr::Equiv(
                        Box::new(self.compile_bool(args[0], primed, depth + 1)?),
                        Box::new(self.compile_bool(args[1], primed, depth + 1)?),
                    )),
                    OPCODE_LNOT if args.len() == 1 => Some(BoolIr::Not(Box::new(
                        self.compile_bool(args[0], primed, depth + 1)?,
                    ))),
                    OPCODE_ITE if args.len() == 3 => Some(BoolIr::If(
                        Box::new(self.compile_bool(args[0], primed, depth + 1)?),
                        Box::new(self.compile_bool(args[1], primed, depth + 1)?),
                        Box::new(self.compile_bool(args[2], primed, depth + 1)?),
                    )),
                    OPCODE_CASE => self.compile_case_bool(args, primed, depth + 1),
                    OPCODE_EQ if args.len() == 2 => {
                        if let Some(ir) =
                            self.compile_sso_empty_cmp(args[0], args[1], false, primed, depth + 1)
                        {
                            return Some(ir);
                        }
                        Some(BoolIr::Eq(
                            Box::new(self.compile_val(args[0], primed, depth + 1)?),
                            Box::new(self.compile_val(args[1], primed, depth + 1)?),
                        ))
                    }
                    OPCODE_NOTEQ if args.len() == 2 => {
                        if let Some(ir) =
                            self.compile_sso_empty_cmp(args[0], args[1], true, primed, depth + 1)
                        {
                            return Some(ir);
                        }
                        Some(BoolIr::Neq(
                            Box::new(self.compile_val(args[0], primed, depth + 1)?),
                            Box::new(self.compile_val(args[1], primed, depth + 1)?),
                        ))
                    }
                    OPCODE_SUBSETEQ if args.len() == 2 => Some(BoolIr::SubsetEq(
                        Box::new(self.compile_val(args[0], primed, depth + 1)?),
                        Box::new(self.compile_val(args[1], primed, depth + 1)?),
                    )),
                    OPCODE_IN | OPCODE_NOTIN if args.len() == 2 => {
                        let is_in = opcode == OPCODE_IN;
                        if is_in {
                            if let Data::OpAppl(rhs_appl) = &self.tool.sema.node(args[1]).data {
                                if self.tool.op_code_of(rhs_appl.operator) == OPCODE_SOF
                                    && rhs_appl.operands.len() == 2
                                {
                                    return Some(BoolIr::InSetOfFcns {
                                        elem: Box::new(self.compile_val(
                                            args[0],
                                            primed,
                                            depth + 1,
                                        )?),
                                        dom: Box::new(self.compile_val(
                                            rhs_appl.operands[0],
                                            primed,
                                            depth + 1,
                                        )?),
                                        rng: Box::new(self.compile_val(
                                            rhs_appl.operands[1],
                                            primed,
                                            depth + 1,
                                        )?),
                                    });
                                }
                            }
                        }
                        let lhs = Box::new(self.compile_val(args[0], primed, depth + 1)?);
                        let rhs = Box::new(self.compile_val(args[1], primed, depth + 1)?);
                        if let ValIr::Const(ref cval) = *rhs {
                            if let Some(bs) = BitSet64::from_value(cval) {
                                return Some(BoolIr::InBitSet {
                                    expr: lhs,
                                    set: bs,
                                    invert: !is_in,
                                });
                            }
                        }
                        Some(if is_in {
                            BoolIr::In(lhs, rhs)
                        } else {
                            BoolIr::NotIn(lhs, rhs)
                        })
                    }
                    OPCODE_PRIME if args.len() == 1 && !primed => {
                        self.uses_prime = true;
                        self.compile_bool(args[0], true, depth + 1)
                    }
                    OPCODE_UNCHANGED if args.len() == 1 && !primed && self.prime.is_none() => {
                        self.uses_prime = true;
                        let mut slots = Vec::new();
                        if !self.collect_var_slots(args[0], &mut slots, 0) {
                            return None;
                        }
                        Some(BoolIr::UnchangedSlots(slots.into_boxed_slice()))
                    }
                    OPCODE_SA | OPCODE_AA if args.len() == 2 && !primed && self.prime.is_none() => {
                        self.uses_prime = true;
                        let mut slots = Vec::new();
                        if !self.collect_var_slots(args[1], &mut slots, 0) {
                            return None;
                        }
                        let act = Box::new(self.compile_bool(args[0], false, depth + 1)?);
                        Some(if opcode == OPCODE_SA {
                            BoolIr::SquareAct {
                                act,
                                slots: slots.into_boxed_slice(),
                            }
                        } else {
                            BoolIr::AngleAct {
                                act,
                                slots: slots.into_boxed_slice(),
                            }
                        })
                    }
                    OPCODE_BF | OPCODE_BE if args.len() == 1 => {
                        self.compile_quant(opcode == OPCODE_BF, node, primed, depth + 1)
                    }
                    0 => {
                        if args.is_empty() {
                            if let Some(Obj::Value(Value::Bool(b))) = self.tool.tool_object(op) {
                                self.sym_mask |= sym_bit(op);
                                return Some(BoolIr::Const(b));
                            }
                            if !self.regs.contains(&op)
                                && self.tool.sema.kind(op) == USER_DEFINED_OP_KIND
                                && matches!(
                                    self.tool.lookup(op, &Context::empty(), false),
                                    Obj::Node(n) if n == op
                                )
                            {
                                let def = self.tool.sema.op_def(op);
                                if def.params.as_ref().is_none_or(Vec::is_empty)
                                    && !def.body.is_null()
                                {
                                    self.sym_mask |= sym_bit(op);
                                    return self.compile_bool(def.body, primed, depth + 1);
                                }
                            }
                            if let Some(body) = self.replaced_body(op) {
                                return self.compile_bool(body, primed, depth + 1);
                            }
                        } else if let Some(b_ir) =
                            self.compile_user_op_bool(op, args, primed, depth + 1)
                        {
                            return Some(b_ir);
                        }
                        if let Some(b_ir) = self.compile_method_bool(op, args, primed, depth + 1) {
                            return Some(b_ir);
                        }
                        Some(BoolIr::FromVal(Box::new(
                            self.compile_val(node, primed, depth)?,
                        )))
                    }
                    _ => Some(BoolIr::FromVal(Box::new(
                        self.compile_val(node, primed, depth)?,
                    ))),
                }
            }
            _ => None,
        }
    }

    fn compile_quant(
        &mut self,
        forall: bool,
        quant_node: Nid,
        primed: bool,
        depth: usize,
    ) -> Option<BoolIr> {
        let appl = self.tool.sema.op_appl(quant_node);
        let symbols = appl.bounded_bound_symbols.as_ref()?;
        let tuple_ors = appl.tuple_ors.as_ref()?;
        if symbols.len() != appl.ranges.len()
            || tuple_ors.len() != appl.ranges.len()
            || tuple_ors.iter().any(|&t| t)
        {
            return None;
        }
        let mut pairs: Vec<(Nid, QuantIr)> = Vec::new();
        for (r_idx, &dom_nid) in appl.ranges.iter().enumerate() {
            let bound = self.compile_bound(dom_nid, primed, depth)?;
            for &sym in &symbols[r_idx] {
                pairs.push((sym, bound.clone()));
            }
        }
        if pairs.is_empty() || self.regs.len() + pairs.len() > self.reg_limit {
            return None;
        }
        let base_len = self.regs.len();
        let mut assigned = Vec::with_capacity(pairs.len());
        for (sym, bound) in pairs {
            let reg = self.regs.len() as u8;
            self.regs.push(sym);
            assigned.push((reg, bound));
        }
        let inner_body = self.compile_bool(appl.operands[0], primed, depth + 1);
        self.pop_scope(base_len);
        let mut current = inner_body?;
        for (reg, bound) in assigned {
            current = BoolIr::Quant {
                forall,
                reg,
                bound,
                body: Box::new(current),
            };
        }
        Some(current)
    }

    pub(super) fn compile_val(&mut self, node: Nid, primed: bool, depth: usize) -> Option<ValIr> {
        if node.is_null() || depth > 32 {
            return None;
        }
        if self.tool.sema.kind(node) == STRING_KIND {
            return match self.tool.tool_object(node) {
                Some(Obj::Value(v @ Value::Str(_))) => Some(ValIr::Const(v)),
                _ => None,
            };
        }
        if self.tool.tool_object(node).is_some() && self.tool.sema.kind(node) != NUMERAL_KIND {
            return None;
        }
        match &self.tool.sema.node(node).data {
            Data::Label(lbl) => self.compile_val(lbl.body, primed, depth + 1),
            Data::LetIn(let_in) => {
                self.compile_let_val(&let_in.op_defs, let_in.body, primed, depth + 1)
            }
            Data::Numeral(num) => num
                .image
                .parse::<i32>()
                .ok()
                .map(|v| ValIr::Const(Value::Int(v))),
            Data::OpAppl(appl) => {
                let op = appl.operator;
                let args = &appl.operands;
                let opcode = self.tool.op_code_of(op);
                if opcode == 0 && args.is_empty() {
                    if let Some(r_pos) = self.regs.iter().rposition(|&r| r == op) {
                        return self.compile_reg(op, r_pos, primed);
                    }
                    if let Some(con) = self.con {
                        if let Some(obj) = con.lookup_ref(op) {
                            return match obj {
                                Obj::Value(val)
                                    if !matches!(
                                        val,
                                        Value::Ext(_) | Value::Undef | Value::Null
                                    ) =>
                                {
                                    normalize_const(val);
                                    Some(ValIr::Const(val.clone()))
                                }
                                _ => None,
                            };
                        }
                    }
                    if let Some(slot) = self.var_slot(op) {
                        return if primed {
                            self.primed_val(slot)
                        } else {
                            Some(ValIr::StateVar(slot))
                        };
                    }
                    if let Obj::Value(val) = self.tool.lookup(op, &Context::empty(), false) {
                        if !matches!(val, Value::Ext(_) | Value::Undef | Value::Null) {
                            if matches!(
                                val,
                                Value::SetOfFcns(_) | Value::SetOfRcds(_) | Value::Subset(_)
                            ) {
                                let _ = val.normalize();
                            } else {
                                let _ = val.deep_normalize();
                            }
                            self.sym_mask |= sym_bit(op);
                            return Some(ValIr::Const(val));
                        }
                    }
                    if self.tool.sema.kind(op) == USER_DEFINED_OP_KIND
                        && matches!(
                            self.tool.lookup(op, &Context::empty(), false),
                            Obj::Node(n) if n == op
                        )
                    {
                        let def = self.tool.sema.op_def(op);
                        if def.params.as_ref().is_none_or(Vec::is_empty) && !def.body.is_null() {
                            self.sym_mask |= sym_bit(op);
                            return self.compile_val(def.body, primed, depth + 1);
                        }
                    }
                    if let Some(body) = self.replaced_body(op) {
                        return self.compile_val(body, primed, depth + 1);
                    }
                    return None;
                }
                match opcode {
                    OPCODE_PRIME if args.len() == 1 && !primed => {
                        self.uses_prime = true;
                        self.compile_val(args[0], true, depth + 1)
                    }
                    OPCODE_FA if args.len() == 2 => {
                        if let Some(ir) = self.compile_direct_fcn_val(args, primed, depth) {
                            return Some(ir);
                        }
                        Some(ValIr::FcnApply(
                            Box::new(self.compile_val(args[0], primed, depth + 1)?),
                            Box::new(self.compile_val(args[1], primed, depth + 1)?),
                        ))
                    }
                    OPCODE_RS if args.len() == 2 => {
                        let Obj::Value(Value::Str(tok)) = self.tool.tool_object(args[1])? else {
                            return None;
                        };
                        Some(ValIr::RcdSelect(
                            Box::new(self.compile_val(args[0], primed, depth + 1)?),
                            tok,
                        ))
                    }
                    OPCODE_ITE if args.len() == 3 => Some(ValIr::If(
                        Box::new(self.compile_bool(args[0], primed, depth + 1)?),
                        Box::new(self.compile_val(args[1], primed, depth + 1)?),
                        Box::new(self.compile_val(args[2], primed, depth + 1)?),
                    )),
                    OPCODE_CASE => self.compile_case_val(args, primed, depth + 1),
                    OPCODE_NEG if args.len() == 1 => Some(ValIr::Neg(Box::new(self.compile_val(
                        args[0],
                        primed,
                        depth + 1,
                    )?))),
                    OPCODE_SE | OPCODE_CUP | OPCODE_EXC | OPCODE_SETDIFF | OPCODE_CAP
                    | OPCODE_TUP => self.compile_ext_val(opcode, args, primed, depth),
                    OPCODE_CL | OPCODE_LAND | OPCODE_DL | OPCODE_LOR | OPCODE_IMPLIES
                    | OPCODE_EQUIV | OPCODE_LNOT | OPCODE_EQ | OPCODE_NOTEQ | OPCODE_SUBSETEQ
                    | OPCODE_IN | OPCODE_NOTIN | OPCODE_BF | OPCODE_BE => Some(ValIr::FromBool(
                        Box::new(self.compile_bool(node, primed, depth + 1)?),
                    )),
                    OPCODE_RC | OPCODE_FC | OPCODE_NRFS | OPCODE_SOA | OPCODE_SSO | OPCODE_BC
                    | OPCODE_DOMAIN | OPCODE_UNION | OPCODE_CP => {
                        self.compile_coll(opcode, node, primed, depth)
                    }
                    OPCODE_SOR | OPCODE_SOF | OPCODE_SUBSET => {
                        self.compile_const_lazy_set(opcode, args, primed, depth)
                    }
                    0 => {
                        if let Some(v_ir) = self.compile_user_op_val(op, args, primed, depth + 1) {
                            return Some(v_ir);
                        }
                        self.compile_method_val(op, args, primed, depth + 1)
                    }
                    _ => None,
                }
            }
            Data::At { .. } => self.compile_at(),
            _ => None,
        }
    }
}
