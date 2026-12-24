use std::collections::HashSet;

use tla_sema::ast::*;
use tla_sema::graph::{Data, Nid};

use crate::action::Action;
use crate::context::Context;
use crate::obj::Obj;
use crate::opcode::*;
use crate::tool::action_ir::{prefilter_of, ActProg, Step, ACT_MAX_REGS};
use crate::tool::state_ir::sym_bit;
use crate::tool::state_ir_compile::{Compiler, PrimeRegs};
use crate::tool::ToolInner;

pub(crate) fn compile_action(
    tool: &ToolInner,
    variables: &[Nid],
    substituted: &HashSet<Nid>,
    pre_evaluated: &HashSet<Nid>,
    action: &Action,
) -> Option<ActProg> {
    let nvars = variables.len();
    if !crate::tool::action_ir::enabled()
        || nvars == 0
        || nvars > 64
        || !action.substs.is_empty()
        || action.pred.is_null()
    {
        return None;
    }
    let mut ctx = Compiler {
        tool,
        variables,
        substituted,
        pre_evaluated,
        regs: vec![Nid::NULL; nvars],
        sym_mask: 0,
        uses_prime: false,
        con: Some(&action.con),
        reg_limit: ACT_MAX_REGS,
        keep_regs: true,
        prime: Some(PrimeRegs {
            base: 0,
            assigned: 0,
        }),
        at_regs: Vec::new(),
        at_used: false,
    };
    let mut steps = Vec::new();
    ctx.act_steps(action.pred, &mut steps, 0)?;
    let full = if nvars == 64 {
        u64::MAX
    } else {
        (1u64 << nvars) - 1
    };
    if ctx.mask() != full {
        return None;
    }
    let pre = prefilter_of(&steps);
    Some(ActProg {
        steps: steps.into_boxed_slice(),
        nvars,
        pre,
    })
}

impl<'a> Compiler<'a> {
    fn mask(&self) -> u64 {
        self.prime.map_or(0, |p| p.assigned)
    }

    fn full_mask(&self) -> u64 {
        match self.variables.len() {
            64 => u64::MAX,
            n => (1u64 << n) - 1,
        }
    }

    fn branchy(&self, node: Nid, depth: usize, seen: &mut HashSet<Nid>) -> bool {
        if node.is_null() || depth > 24 {
            return depth > 24;
        }
        match &self.tool.sema.node(node).data {
            Data::Label(lbl) => self.branchy(lbl.body, depth + 1, seen),
            Data::LetIn(let_in) => {
                let_in.op_defs.iter().any(|&d| {
                    self.tool.sema.kind(d) != USER_DEFINED_OP_KIND
                        || self.branchy(self.tool.sema.op_def(d).body, depth + 1, seen)
                }) || self.branchy(let_in.body, depth + 1, seen)
            }
            Data::OpAppl(appl) => {
                let opcode = self.tool.op_code_of(appl.operator);
                if matches!(
                    opcode,
                    OPCODE_DL | OPCODE_LOR | OPCODE_BE | OPCODE_BF | OPCODE_CASE | OPCODE_ENABLED
                ) {
                    return true;
                }
                if opcode == 0
                    && self.tool.sema.kind(appl.operator) == USER_DEFINED_OP_KIND
                    && seen.insert(appl.operator)
                {
                    let body = self.tool.sema.op_def(appl.operator).body;
                    if self.branchy(body, depth + 1, seen) {
                        return true;
                    }
                }
                appl.operands
                    .iter()
                    .any(|&a| self.branchy(a, depth + 1, seen))
            }
            _ => false,
        }
    }

    fn act_guard_checked(&mut self, node: Nid, out: &mut Vec<Step>, depth: usize) -> Option<()> {
        if self.branchy(node, 0, &mut HashSet::new()) {
            return None;
        }
        self.act_guard(node, out, depth)
    }

    fn act_guard_item(&mut self, node: Nid, out: &mut Vec<Step>, depth: usize) -> Option<()> {
        if let Data::OpAppl(appl) = &self.tool.sema.node(node).data {
            if self.tool.op_code_of(appl.operator) == OPCODE_UNCHANGED {
                return self.act_steps(node, out, depth + 1);
            }
        }
        self.act_guard(node, out, depth)
    }

    fn set_mask(&mut self, mask: u64) {
        if let Some(p) = self.prime.as_mut() {
            p.assigned = mask;
        }
    }

    fn assign_target(&mut self, lhs: Nid) -> Option<u16> {
        let Data::OpAppl(appl) = &self.tool.sema.node(lhs).data else {
            return None;
        };
        if self.tool.op_code_of(appl.operator) != OPCODE_PRIME || appl.operands.len() != 1 {
            return None;
        }
        let Data::OpAppl(inner) = &self.tool.sema.node(appl.operands[0]).data else {
            return None;
        };
        if !inner.operands.is_empty() || self.regs.contains(&inner.operator) {
            return None;
        }
        if self.tool.sema.kind(inner.operator) != VARIABLE_DECL_KIND {
            return None;
        }
        let slot = self.var_slot(inner.operator)?;
        if (self.mask() >> slot) & 1 != 0 {
            return None;
        }
        Some(slot)
    }

    fn act_guard(&mut self, node: Nid, out: &mut Vec<Step>, depth: usize) -> Option<()> {
        out.push(Step::Guard(self.compile_bool(node, false, depth + 1)?));
        Some(())
    }

    fn act_branch(&mut self, node: Nid, depth: usize) -> Option<(Box<[Step]>, u64)> {
        let mut steps = Vec::new();
        self.act_steps(node, &mut steps, depth + 1)?;
        Some((steps.into_boxed_slice(), self.mask()))
    }

    pub(super) fn act_steps(&mut self, node: Nid, out: &mut Vec<Step>, depth: usize) -> Option<()> {
        if node.is_null() || depth > 40 || self.tool.tool_object(node).is_some() {
            return None;
        }
        match &self.tool.sema.node(node).data {
            Data::Label(lbl) => self.act_steps(lbl.body, out, depth + 1),
            Data::LetIn(let_in) => self.act_let(&let_in.op_defs, let_in.body, out, depth + 1),
            Data::OpAppl(appl) => {
                let op = appl.operator;
                let args = &appl.operands;
                let opcode = self.tool.op_code_of(op);
                match opcode {
                    OPCODE_CL | OPCODE_LAND => {
                        for &a in args {
                            if self.mask() == self.full_mask() {
                                self.act_guard_item(a, out, depth)?;
                            } else {
                                self.act_steps(a, out, depth + 1)?;
                            }
                        }
                        Some(())
                    }
                    OPCODE_DL | OPCODE_LOR if !args.is_empty() => {
                        let start = self.mask();
                        let mut branches = Vec::with_capacity(args.len());
                        let mut end = None;
                        for &a in args {
                            self.set_mask(start);
                            let (branch, mask) = self.act_branch(a, depth)?;
                            if *end.get_or_insert(mask) != mask {
                                return None;
                            }
                            branches.push(branch);
                        }
                        out.push(Step::Disj(branches.into_boxed_slice()));
                        Some(())
                    }
                    OPCODE_BE if args.len() == 1 => self.act_quant(node, false, out, depth + 1),
                    OPCODE_BF if args.len() == 1 => self.act_quant(node, true, out, depth + 1),
                    OPCODE_CASE => None,
                    OPCODE_ITE if args.len() == 3 => {
                        let cond = self.compile_bool(args[0], false, depth + 1)?;
                        let start = self.mask();
                        let (then_, m1) = self.act_branch(args[1], depth)?;
                        self.set_mask(start);
                        let (else_, m2) = self.act_branch(args[2], depth)?;
                        if m1 != m2 {
                            return None;
                        }
                        out.push(Step::If { cond, then_, else_ });
                        Some(())
                    }
                    OPCODE_IMPLIES if args.len() == 2 => {
                        let cond = self.compile_bool(args[0], false, depth + 1)?;
                        let start = self.mask();
                        let (then_, m1) = self.act_branch(args[1], depth)?;
                        if m1 != start {
                            return None;
                        }
                        out.push(Step::If {
                            cond,
                            then_,
                            else_: Box::new([]),
                        });
                        Some(())
                    }
                    OPCODE_NOP if args.len() == 1 => self.act_steps(args[0], out, depth + 1),
                    OPCODE_EQ if args.len() == 2 => {
                        if let Some(slot) = self.assign_target(args[0]) {
                            let val = self.compile_any_val(args[1], false, depth + 1)?;
                            out.push(Step::Assign { slot, val });
                            let mask = self.mask() | (1u64 << slot);
                            self.set_mask(mask);
                            return Some(());
                        }
                        self.act_guard(node, out, depth)
                    }
                    OPCODE_IN if args.len() == 2 => {
                        if let Some(slot) = self.assign_target(args[0]) {
                            let set = self.compile_val(args[1], false, depth + 1)?;
                            out.push(Step::AssignIn { slot, set });
                            let mask = self.mask() | (1u64 << slot);
                            self.set_mask(mask);
                            return Some(());
                        }
                        self.act_guard(node, out, depth)
                    }
                    OPCODE_UNCHANGED if args.len() == 1 => {
                        let mut slots = Vec::new();
                        if !self.collect_var_slots(args[0], &mut slots, 0) {
                            return None;
                        }
                        let mut mask = self.mask();
                        let mut items = Vec::with_capacity(slots.len());
                        for slot in slots {
                            items.push((slot, (mask >> slot) & 1 == 1));
                            mask |= 1u64 << slot;
                        }
                        self.set_mask(mask);
                        out.push(Step::Unchanged(items.into_boxed_slice()));
                        Some(())
                    }
                    0 => self.act_user_op(node, op, args, out, depth),
                    _ => self.act_guard(node, out, depth),
                }
            }
            _ => None,
        }
    }

    fn act_user_op(
        &mut self,
        node: Nid,
        op: Nid,
        args: &[Nid],
        out: &mut Vec<Step>,
        depth: usize,
    ) -> Option<()> {
        if self.regs.contains(&op) || self.tool.sema.kind(op) != USER_DEFINED_OP_KIND {
            return self.act_guard_checked(node, out, depth);
        }
        if !matches!(
            self.tool.lookup(op, &Context::empty(), false),
            Obj::Node(n) if n == op
        ) {
            return self.act_guard_checked(node, out, depth);
        }
        let def = self.tool.sema.op_def(op);
        if args.is_empty() {
            if def.params.as_ref().is_none_or(Vec::is_empty) && !def.body.is_null() {
                self.sym_mask |= sym_bit(op);
                return self.act_steps(def.body, out, depth + 1);
            }
            return self.act_guard_checked(node, out, depth);
        }
        let Some((body, params, arg_vals)) = self.prepare_user_op_args(op, args, false, depth + 1)
        else {
            return self.act_guard_checked(node, out, depth);
        };
        let base = self.regs.len();
        let start = out.len();
        for (p, val) in params.into_iter().zip(arg_vals) {
            let Some(reg) = self.push_reg(p) else {
                self.pop_scope(base);
                out.truncate(start);
                return self.act_guard_checked(node, out, depth);
            };
            out.push(Step::Let { reg, val });
        }
        let res = self.act_steps(body, out, depth + 1);
        self.pop_scope(base);
        res
    }

    fn act_let(
        &mut self,
        op_defs: &[Nid],
        body: Nid,
        out: &mut Vec<Step>,
        depth: usize,
    ) -> Option<()> {
        if op_defs.is_empty() || self.regs.len() + op_defs.len() > self.reg_limit {
            return None;
        }
        let base = self.regs.len();
        let mut res = Some(());
        for &op_def in op_defs {
            if self.tool.sema.kind(op_def) != USER_DEFINED_OP_KIND
                || self.tool.sema.arity(op_def) != 0
            {
                res = None;
                break;
            }
            let d_body = self.tool.sema.op_def(op_def).body;
            if self.branchy(d_body, 0, &mut HashSet::new()) {
                res = None;
                break;
            }
            let Some(val) = self.compile_any_val(d_body, false, depth + 1) else {
                res = None;
                break;
            };
            let Some(reg) = self.push_reg(op_def) else {
                res = None;
                break;
            };
            out.push(Step::Let { reg, val });
        }
        if res.is_some() {
            res = self.act_steps(body, out, depth + 1);
        }
        self.pop_scope(base);
        res
    }

    fn act_quant(
        &mut self,
        node: Nid,
        forall: bool,
        out: &mut Vec<Step>,
        depth: usize,
    ) -> Option<()> {
        let appl = self.tool.sema.op_appl(node);
        let symbols = appl.bounded_bound_symbols.as_ref()?;
        let tuple_ors = appl.tuple_ors.as_ref()?;
        if symbols.len() != appl.ranges.len()
            || tuple_ors.len() != appl.ranges.len()
            || tuple_ors.iter().any(|&t| t)
        {
            return None;
        }
        let base = self.regs.len();
        let mut bounds = Vec::new();
        let mut failed = false;
        let mut syms = Vec::new();
        'outer: for (r_idx, &dom_nid) in appl.ranges.iter().enumerate() {
            for &sym in &symbols[r_idx] {
                let Some(bound) = self.compile_bound(dom_nid, false, depth + 1) else {
                    failed = true;
                    break 'outer;
                };
                if self.regs.len() + syms.len() >= self.reg_limit {
                    failed = true;
                    break 'outer;
                }
                bounds.push(bound);
                syms.push(sym);
            }
        }
        let mut regs_of = Vec::new();
        failed = failed || self.regs.len() + syms.len() > self.reg_limit;
        if !failed {
            for sym in syms {
                let Some(reg) = self.push_reg(sym) else {
                    failed = true;
                    break;
                };
                regs_of.push(reg);
            }
        }
        let mut body = Vec::new();
        let start = self.mask();
        let res = if failed {
            None
        } else {
            self.act_steps(appl.operands[0], &mut body, depth + 1)
                .filter(|_| !forall || self.mask() == start)
        };
        self.pop_scope(base);
        res?;
        let hi = self.regs.len() as u8;
        let mut acc = body.into_boxed_slice();
        for (reg, bound) in regs_of.into_iter().zip(bounds) {
            acc = Box::new([if forall {
                Step::Forall {
                    reg,
                    hi,
                    bound,
                    body: acc,
                }
            } else {
                Step::Exists {
                    reg,
                    bound,
                    body: acc,
                }
            }]);
        }
        out.extend(acc.into_vec());
        Some(())
    }
}
