use tla_sema::ast::*;
use tla_sema::graph::{Data, Nid};
use tla_value::Value;

use crate::context::Context;
use crate::obj::Obj;
use crate::opcode::*;
use crate::tool::bitset::BitSet64;
use crate::tool::compiled::{is_scalar_val, CompiledOp, Ir, MAX_IR_ENV};
use crate::tool::state_ir::sym_bit;
use crate::tool::ToolInner;
use crate::values::MethodValue;

struct OpBuilder<'a> {
    tool: &'a ToolInner,
    sym_mask: u64,
    deps: Vec<Nid>,
}

pub(super) fn compile_op(tool: &ToolInner, body: Nid, params: &[Nid]) -> Option<CompiledOp> {
    if body.is_null() || params.is_empty() || params.len() > 8 {
        return None;
    }
    if params.iter().any(|&p| tool.sema.arity(p) != 0) {
        return None;
    }
    let mut builder = OpBuilder {
        tool,
        sym_mask: 0,
        deps: Vec::new(),
    };
    let mut bindings = params.to_vec();
    let ir = builder.compile_node(body, &mut bindings, 0)?;
    Some(CompiledOp {
        ir,
        sym_mask: builder.sym_mask,
        deps: builder.deps.into_boxed_slice(),
    })
}

impl<'a> OpBuilder<'a> {
    fn note_dep(&mut self, nid: Nid) {
        self.sym_mask |= sym_bit(nid);
        if !self.deps.contains(&nid) {
            self.deps.push(nid);
        }
    }

    fn eval_const_set(&mut self, node: Nid, depth: usize) -> Option<Value> {
        if node.is_null() || depth > 12 {
            return None;
        }
        if self.tool.sema.kind(node) == STRING_KIND {
            return match self.tool.tool_object(node) {
                Some(Obj::Value(v @ Value::Str(_))) => Some(v),
                _ => None,
            };
        }
        if self.tool.tool_object(node).is_some() && self.tool.sema.kind(node) != NUMERAL_KIND {
            return None;
        }
        match &self.tool.sema.node(node).data {
            Data::Label(lbl) => self.eval_const_set(lbl.body, depth + 1),
            Data::Numeral(num) => num.image.parse::<i32>().ok().map(Value::Int),
            Data::OpAppl(appl) => {
                let op = appl.operator;
                let args = &appl.operands;
                let opcode = self.tool.op_code_of(op);
                if opcode == 0 && args.is_empty() {
                    if let Obj::Value(val) = self.tool.lookup(op, &Context::empty(), false) {
                        if !matches!(val, Value::Ext(_) | Value::Undef | Value::Null) {
                            let _ = val.deep_normalize();
                            self.note_dep(op);
                            return Some(val);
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
                            self.note_dep(op);
                            return self.eval_const_set(def.body, depth + 1);
                        }
                    }
                    return None;
                }
                match opcode {
                    OPCODE_SE if args.len() <= 64 => {
                        let mut vals = Vec::with_capacity(args.len());
                        for &elem in args {
                            vals.push(self.eval_const_set(elem, depth + 1)?);
                        }
                        let set = Value::set(vals, false);
                        set.normalize().ok()?;
                        Some(set)
                    }
                    OPCODE_CUP if args.len() == 2 => {
                        let a = self.eval_const_set(args[0], depth + 1)?;
                        let b = self.eval_const_set(args[1], depth + 1)?;
                        let cup = if a.is_reducible() {
                            a.reducible_cup(&b).ok()?
                        } else if b.is_reducible() {
                            b.reducible_cup(&a).ok()?
                        } else {
                            Value::cup(a, b).to_set_enum().ok()??
                        };
                        cup.normalize().ok()?;
                        Some(cup)
                    }
                    0 if args.len() == 2 => {
                        let (lo_nid, hi_nid) = self.tool.standard_range(node)?;
                        let Value::Int(lo) = self.eval_const_set(lo_nid, depth + 1)? else {
                            return None;
                        };
                        let Value::Int(hi) = self.eval_const_set(hi_nid, depth + 1)? else {
                            return None;
                        };
                        self.note_dep(op);
                        Some(Value::interval(lo, hi))
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }

    fn compile_node(&mut self, node: Nid, bindings: &mut Vec<Nid>, depth: usize) -> Option<Ir> {
        if node.is_null() || depth > 20 {
            return None;
        }
        if self.tool.sema.kind(node) == STRING_KIND {
            return match self.tool.tool_object(node) {
                Some(Obj::Value(Value::Str(tok))) => Some(Ir::Str(tok)),
                _ => None,
            };
        }
        if self.tool.tool_object(node).is_some() && self.tool.sema.kind(node) != NUMERAL_KIND {
            return None;
        }
        match &self.tool.sema.node(node).data {
            Data::Label(lbl) => self.compile_node(lbl.body, bindings, depth + 1),
            Data::Numeral(numeral) => numeral.image.parse::<i32>().ok().map(Ir::Int),
            Data::LetIn(let_in) => {
                if let_in.op_defs.is_empty() || bindings.len() + let_in.op_defs.len() > MAX_IR_ENV {
                    return None;
                }
                let base = bindings.len();
                let mut let_rhs = Vec::with_capacity(let_in.op_defs.len());
                for &op_def in &let_in.op_defs {
                    if self.tool.sema.kind(op_def) != USER_DEFINED_OP_KIND
                        || self.tool.sema.arity(op_def) != 0
                    {
                        bindings.truncate(base);
                        return None;
                    }
                    let d_body = self.tool.sema.op_def(op_def).body;
                    let Some(rhs_ir) = self.compile_node(d_body, bindings, depth + 1) else {
                        bindings.truncate(base);
                        return None;
                    };
                    bindings.push(op_def);
                    let_rhs.push(rhs_ir);
                }
                let body_ir = self.compile_node(let_in.body, bindings, depth + 1);
                bindings.truncate(base);
                let mut acc = body_ir?;
                for rhs in let_rhs.into_iter().rev() {
                    acc = Ir::Let {
                        rhs: Box::new(rhs),
                        body: Box::new(acc),
                    };
                }
                Some(acc)
            }
            Data::OpAppl(appl) => {
                let args = &appl.operands;
                let operator = appl.operator;
                if args.is_empty() {
                    if let Some(index) = bindings.iter().rposition(|param| *param == operator) {
                        return Some(Ir::Param(index));
                    }
                }
                let opcode = self.tool.op_code_of(operator);
                match opcode {
                    OPCODE_LAND if args.len() == 2 => Some(Ir::And(
                        Box::new(self.compile_node(args[0], bindings, depth + 1)?),
                        Box::new(self.compile_node(args[1], bindings, depth + 1)?),
                    )),
                    OPCODE_LOR if args.len() == 2 => Some(Ir::Or(
                        Box::new(self.compile_node(args[0], bindings, depth + 1)?),
                        Box::new(self.compile_node(args[1], bindings, depth + 1)?),
                    )),
                    OPCODE_CL => {
                        let mut list = Vec::with_capacity(args.len());
                        for &a in args {
                            list.push(self.compile_node(a, bindings, depth + 1)?);
                        }
                        Some(Ir::AndList(list.into_boxed_slice()))
                    }
                    OPCODE_DL => {
                        let mut list = Vec::with_capacity(args.len());
                        for &a in args {
                            list.push(self.compile_node(a, bindings, depth + 1)?);
                        }
                        Some(Ir::OrList(list.into_boxed_slice()))
                    }
                    OPCODE_IMPLIES if args.len() == 2 => Some(Ir::Implies(
                        Box::new(self.compile_node(args[0], bindings, depth + 1)?),
                        Box::new(self.compile_node(args[1], bindings, depth + 1)?),
                    )),
                    OPCODE_EQUIV if args.len() == 2 => Some(Ir::Equiv(
                        Box::new(self.compile_node(args[0], bindings, depth + 1)?),
                        Box::new(self.compile_node(args[1], bindings, depth + 1)?),
                    )),
                    OPCODE_EQ if args.len() == 2 => Some(Ir::Eq(
                        Box::new(self.compile_node(args[0], bindings, depth + 1)?),
                        Box::new(self.compile_node(args[1], bindings, depth + 1)?),
                    )),
                    OPCODE_NOTEQ if args.len() == 2 => Some(Ir::Neq(
                        Box::new(self.compile_node(args[0], bindings, depth + 1)?),
                        Box::new(self.compile_node(args[1], bindings, depth + 1)?),
                    )),
                    OPCODE_LNOT if args.len() == 1 => Some(Ir::Not(Box::new(self.compile_node(
                        args[0],
                        bindings,
                        depth + 1,
                    )?))),
                    OPCODE_NEG if args.len() == 1 => Some(Ir::Sub(
                        Box::new(Ir::Int(0)),
                        Box::new(self.compile_node(args[0], bindings, depth + 1)?),
                    )),
                    OPCODE_ITE if args.len() == 3 => Some(Ir::If(
                        Box::new(self.compile_node(args[0], bindings, depth + 1)?),
                        Box::new(self.compile_node(args[1], bindings, depth + 1)?),
                        Box::new(self.compile_node(args[2], bindings, depth + 1)?),
                    )),
                    OPCODE_CASE => {
                        let mut arms = Vec::with_capacity(args.len());
                        let mut other: Option<Box<Ir>> = None;
                        for &pair_node in args {
                            if self.tool.sema.kind(pair_node) != OP_APPL_KIND {
                                return None;
                            }
                            let pair_args = &self.tool.sema.op_appl(pair_node).operands;
                            if pair_args.len() != 2 {
                                return None;
                            }
                            if pair_args[0].is_null() {
                                other = Some(Box::new(self.compile_node(
                                    pair_args[1],
                                    bindings,
                                    depth + 1,
                                )?));
                            } else {
                                arms.push((
                                    self.compile_node(pair_args[0], bindings, depth + 1)?,
                                    self.compile_node(pair_args[1], bindings, depth + 1)?,
                                ));
                            }
                        }
                        Some(Ir::Case {
                            arms: arms.into_boxed_slice(),
                            other,
                        })
                    }
                    OPCODE_IN | OPCODE_NOTIN if args.len() == 2 => {
                        let lhs = self.compile_node(args[0], bindings, depth + 1)?;
                        let cset = self.eval_const_set(args[1], 0)?;
                        let bs = BitSet64::from_value(&cset)?;
                        Some(Ir::InBitSet {
                            expr: Box::new(lhs),
                            set: bs,
                            invert: opcode == OPCODE_NOTIN,
                        })
                    }
                    OPCODE_BF | OPCODE_BE if args.len() == 1 => {
                        if bindings.len() + 1 > MAX_IR_ENV {
                            return None;
                        }
                        let (lo, hi) = self.tool.standard_range(*appl.ranges.first()?)?;
                        let symbols = appl.bounded_bound_symbols.as_ref()?;
                        let tuple_ors = appl.tuple_ors.as_ref()?;
                        if symbols.len() != 1
                            || symbols[0].len() != 1
                            || tuple_ors.len() != 1
                            || tuple_ors[0]
                        {
                            return None;
                        }
                        let lo = self.compile_node(lo, bindings, depth + 1)?;
                        let hi = self.compile_node(hi, bindings, depth + 1)?;
                        bindings.push(symbols[0][0]);
                        let body = self.compile_node(args[0], bindings, depth + 1);
                        bindings.pop();
                        let body = body?;
                        Some(if opcode == OPCODE_BF {
                            Ir::Forall {
                                lo: Box::new(lo),
                                hi: Box::new(hi),
                                body: Box::new(body),
                            }
                        } else {
                            Ir::Exists {
                                lo: Box::new(lo),
                                hi: Box::new(hi),
                                body: Box::new(body),
                            }
                        })
                    }
                    0 => self.compile_zero_opcode(operator, args, bindings, depth + 1),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    fn compile_zero_opcode(
        &mut self,
        operator: Nid,
        args: &[Nid],
        bindings: &mut Vec<Nid>,
        depth: usize,
    ) -> Option<Ir> {
        match self.tool.lookup(operator, &Context::empty(), false) {
            Obj::Value(value) => {
                if args.is_empty() && is_scalar_val(&value) {
                    self.note_dep(operator);
                    return Some(Ir::Const(value));
                }
                if args.len() == 2 {
                    let method = MethodValue::of(&value)?;
                    self.note_dep(operator);
                    let a = Box::new(self.compile_node(args[0], bindings, depth)?);
                    let b = Box::new(self.compile_node(args[1], bindings, depth)?);
                    let rest = &method.signature[method.signature.find("tlc2.module.")? + 12..];
                    let (module, mpart) = rest.split_once('.')?;
                    if module != "Naturals" && module != "Integers" {
                        return None;
                    }
                    return match mpart.split('(').next()? {
                        "Plus" => Some(Ir::Add(a, b)),
                        "Minus" => Some(Ir::Sub(a, b)),
                        "Times" => Some(Ir::Mul(a, b)),
                        "Mod" => Some(Ir::Mod(a, b)),
                        "Divide" => Some(Ir::Div(a, b)),
                        "LT" => Some(Ir::Lt(a, b)),
                        "LE" => Some(Ir::Le(a, b)),
                        "GT" => Some(Ir::Gt(a, b)),
                        "GEQ" => Some(Ir::Geq(a, b)),
                        _ => None,
                    };
                }
                None
            }
            Obj::Node(n)
                if n == operator && self.tool.sema.kind(operator) == USER_DEFINED_OP_KIND =>
            {
                let def = self.tool.sema.op_def(operator);
                if def.body.is_null() {
                    return None;
                }
                let params = def.params.as_deref().unwrap_or(&[]);
                if params.len() != args.len() || params.len() > 8 {
                    return None;
                }
                if params.iter().any(|&p| self.tool.sema.arity(p) != 0) {
                    return None;
                }
                if bindings.len() + params.len() > MAX_IR_ENV {
                    return None;
                }
                self.note_dep(operator);
                if params.is_empty() {
                    return self.compile_node(def.body, bindings, depth);
                }
                let mut arg_irs = Vec::with_capacity(args.len());
                for &arg_nid in args {
                    arg_irs.push(self.compile_node(arg_nid, bindings, depth)?);
                }
                let base = bindings.len();
                for &p in params {
                    bindings.push(p);
                }
                let body_ir = self.compile_node(def.body, bindings, depth);
                bindings.truncate(base);
                let mut acc = body_ir?;
                for rhs in arg_irs.into_iter().rev() {
                    acc = Ir::Let {
                        rhs: Box::new(rhs),
                        body: Box::new(acc),
                    };
                }
                Some(acc)
            }
            _ => None,
        }
    }
}
