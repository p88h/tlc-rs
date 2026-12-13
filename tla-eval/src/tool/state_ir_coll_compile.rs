use tla_sema::graph::Nid;

use crate::opcode::*;
use crate::tool::state_ir::ValIr;
use crate::tool::state_ir_coll::CollIr;
use crate::tool::state_ir_compile::Compiler;
use crate::tool::state_ir_val::ExtIr;

fn coll(ir: CollIr) -> Option<ValIr> {
    Some(ValIr::Ext(Box::new(ExtIr::Coll(ir))))
}

impl<'a> Compiler<'a> {
    pub(super) fn compile_coll(
        &mut self,
        opcode: i32,
        node: Nid,
        primed: bool,
        depth: usize,
    ) -> Option<ValIr> {
        let tool = self.tool;
        let appl = tool.sema.op_appl(node);
        match opcode {
            OPCODE_DOMAIN if appl.operands.len() == 1 => {
                return coll(CollIr::Domain(self.compile_val(
                    appl.operands[0],
                    primed,
                    depth + 1,
                )?));
            }
            OPCODE_UNION if appl.operands.len() == 1 => {
                return coll(CollIr::Union(self.compile_val(
                    appl.operands[0],
                    primed,
                    depth + 1,
                )?));
            }
            OPCODE_CP => {
                let mut sets = Vec::with_capacity(appl.operands.len());
                for &arg in &appl.operands {
                    sets.push(self.compile_val(arg, primed, depth + 1)?);
                }
                return coll(CollIr::Product(sets.into_boxed_slice()));
            }
            _ => {}
        }
        if opcode == OPCODE_RC {
            let mut names = Vec::with_capacity(appl.operands.len());
            let mut vals = Vec::with_capacity(appl.operands.len());
            for &pair_node in &appl.operands {
                let pair = &tool.sema.op_appl(pair_node).operands;
                names.push(tool.field_name_of(pair[0]));
                vals.push(self.compile_val(pair[1], primed, depth + 1)?);
            }
            return coll(CollIr::Record(
                names.into_boxed_slice(),
                vals.into_boxed_slice(),
            ));
        }
        let symbols = appl.bounded_bound_symbols.as_ref()?;
        let tuple_ors = appl.tuple_ors.as_ref()?;
        if appl.ranges.len() != 1
            || symbols.len() != 1
            || symbols[0].len() != 1
            || tuple_ors.len() != 1
            || tuple_ors[0]
            || self.regs.len() >= self.reg_limit
        {
            return None;
        }
        let dom = self.compile_val(appl.ranges[0], primed, depth + 1)?;
        let base = self.regs.len();
        let reg = base as u8;
        self.regs.push(symbols[0][0]);
        let body = appl.operands[0];
        let ir = match opcode {
            OPCODE_FC | OPCODE_NRFS => self
                .compile_val(body, primed, depth + 1)
                .map(|body| CollIr::FcnCons { reg, dom, body }),
            OPCODE_SOA => self
                .compile_val(body, primed, depth + 1)
                .map(|body| CollIr::SetMap { reg, dom, body }),
            OPCODE_SSO => self
                .compile_bool(body, primed, depth + 1)
                .map(|pred| CollIr::SetFilter { reg, dom, pred }),
            OPCODE_BC => self
                .compile_bool(body, primed, depth + 1)
                .map(|pred| CollIr::Choose { reg, dom, pred }),
            _ => None,
        };
        self.pop_scope(base);
        coll(ir?)
    }
}
