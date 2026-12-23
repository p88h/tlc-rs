use tla_sema::ast::{BOUND_SYMBOL_KIND, USER_DEFINED_OP_KIND};
use tla_sema::graph::{Data, Nid};
use tla_value::Value;

use crate::context::Context;
use crate::obj::Obj;
use crate::opcode::*;
use crate::tool::state_ir::{sym_bit, ValIr};
use crate::tool::state_ir_compile::Compiler;
use crate::tool::state_ir_val::ExtIr;

fn ext(ir: ExtIr) -> Option<ValIr> {
    Some(ValIr::Ext(Box::new(ir)))
}

fn const_cup(a: &Value, b: &Value) -> Option<ValIr> {
    let cup = if a.is_reducible() {
        a.reducible_cup(b).ok()?
    } else if b.is_reducible() {
        b.reducible_cup(a).ok()?
    } else {
        Value::cup(a.clone(), b.clone()).to_set_enum().ok()??
    };
    Some(ValIr::Const(cup))
}

impl<'a> Compiler<'a> {
    pub(super) fn replaced_body(&mut self, op: Nid) -> Option<Nid> {
        if self.regs.contains(&op) {
            return None;
        }
        let Obj::Node(n) = self.tool.lookup(op, &Context::empty(), false) else {
            return None;
        };
        if n == op || self.tool.sema.kind(n) != USER_DEFINED_OP_KIND {
            return None;
        }
        let def = self.tool.sema.op_def(n);
        if def.params.as_ref().is_none_or(Vec::is_empty) && !def.body.is_null() {
            self.sym_mask |= sym_bit(op) | sym_bit(n);
            return Some(def.body);
        }
        None
    }

    pub(super) fn push_reg(&mut self, sym: Nid) -> Option<u8> {
        if self.regs.len() >= self.reg_limit {
            return None;
        }
        let reg = self.regs.len() as u8;
        self.regs.push(sym);
        Some(reg)
    }

    pub(super) fn compile_reg(&self, op: Nid, pos: usize, primed: bool) -> Option<ValIr> {
        let fresh = !primed || self.tool.sema.kind(op) == BOUND_SYMBOL_KIND;
        fresh.then_some(ValIr::Reg(pos as u8))
    }

    pub(super) fn compile_at(&mut self) -> Option<ValIr> {
        let reg = *self.at_regs.last()?;
        self.at_used = true;
        Some(ValIr::Reg(reg))
    }

    pub(super) fn compile_ext_val(
        &mut self,
        opcode: i32,
        args: &[Nid],
        primed: bool,
        depth: usize,
    ) -> Option<ValIr> {
        match opcode {
            OPCODE_EXC if args.len() >= 2 => self.compile_except(args, primed, depth),
            OPCODE_SETDIFF if args.len() == 2 => {
                let a = self.compile_val(args[0], primed, depth + 1)?;
                if let Some(elem) = self.single_elem(args[1], primed, depth + 1) {
                    return ext(ExtIr::SetDiffSingleton(a, elem?));
                }
                let b = self.compile_val(args[1], primed, depth + 1)?;
                ext(ExtIr::SetDiff(a, b))
            }
            OPCODE_CUP if args.len() == 2 => {
                let a = self.compile_val(args[0], primed, depth + 1)?;
                if let Some(elem) = self.single_elem(args[1], primed, depth + 1) {
                    let elem = elem?;
                    if let (ValIr::Const(x), ValIr::Const(e)) = (&a, &elem) {
                        if x.is_reducible() {
                            return Some(ValIr::Const(x.reducible_cup_singleton(e).ok()?));
                        }
                        return const_cup(x, &Value::set(vec![e.clone()], false));
                    }
                    return ext(ExtIr::SetCupSingleton(a, elem));
                }
                let b = self.compile_val(args[1], primed, depth + 1)?;
                if let (ValIr::Const(x), ValIr::Const(y)) = (&a, &b) {
                    return const_cup(x, y);
                }
                ext(ExtIr::SetCup(a, b))
            }
            OPCODE_CAP if args.len() == 2 => {
                let a = self.compile_val(args[0], primed, depth + 1)?;
                let b = self.compile_val(args[1], primed, depth + 1)?;
                ext(ExtIr::SetCap(a, b))
            }
            OPCODE_SE if args.len() <= 64 => {
                let items = self.compile_list(args, primed, depth)?;
                if items.iter().all(|i| matches!(i, ValIr::Const(_))) {
                    let vals: Vec<Value> = items
                        .iter()
                        .filter_map(|i| match i {
                            ValIr::Const(v) => Some(v.clone()),
                            _ => None,
                        })
                        .collect();
                    let set = Value::set(vals, false);
                    set.normalize().ok()?;
                    return Some(ValIr::Const(set));
                }
                ext(ExtIr::SetEnum(items))
            }
            OPCODE_TUP if args.len() <= 64 => {
                let items = self.compile_list(args, primed, depth)?;
                ext(ExtIr::Tuple(items))
            }
            _ => None,
        }
    }

    fn compile_list(&mut self, args: &[Nid], primed: bool, depth: usize) -> Option<Box<[ValIr]>> {
        let mut items = Vec::with_capacity(args.len());
        for &a in args {
            items.push(self.compile_val(a, primed, depth + 1)?);
        }
        Some(items.into_boxed_slice())
    }

    fn single_elem(&mut self, node: Nid, primed: bool, depth: usize) -> Option<Option<ValIr>> {
        let Data::OpAppl(appl) = &self.tool.sema.node(node).data else {
            return None;
        };
        if self.tool.op_code_of(appl.operator) != OPCODE_SE || appl.operands.len() != 1 {
            return None;
        }
        let elem = appl.operands[0];
        Some(self.compile_val(elem, primed, depth))
    }

    fn compile_except(&mut self, args: &[Nid], primed: bool, depth: usize) -> Option<ValIr> {
        let mut cur = self.compile_val(args[0], primed, depth + 1)?;
        for &pair_node in &args[1..] {
            let pair = &self.tool.sema.op_appl(pair_node).operands;
            let cmpts = &self.tool.sema.op_appl(pair[0]).operands;
            let rhs_node = pair[1];
            if cmpts.is_empty() || cmpts.len() > 4 {
                return None;
            }
            let mut keys = Vec::with_capacity(cmpts.len());
            for &k in cmpts {
                keys.push(self.compile_val(k, primed, depth + 1)?);
            }
            let reg = self.push_reg(Nid::NULL)?;
            self.at_regs.push(reg);
            let saved = std::mem::replace(&mut self.at_used, false);
            let rhs = self.compile_val(rhs_node, primed, depth + 1);
            let used = std::mem::replace(&mut self.at_used, saved);
            self.at_regs.pop();
            self.pop_scope(reg as usize);
            let rhs = rhs?;
            cur = ValIr::Ext(Box::new(ExtIr::Except {
                base: cur,
                keys: keys.into_boxed_slice(),
                at: used.then_some(reg),
                rhs,
            }));
        }
        Some(cur)
    }
}
