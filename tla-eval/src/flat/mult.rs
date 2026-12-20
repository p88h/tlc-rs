use tla_flat::{BinOp, Op, Reg};
use tla_sema::graph::{Data, Nid};

use super::cx::{Cx, Resolved};
use super::value::{Env, Res};
use crate::opcode::*;

impl Cx<'_> {
    pub(super) fn ways_guard(&mut self, node: Nid, env: &Env) -> Res<()> {
        let (count, multi) =
            self.with_scratch_scope(|cx| cx.capture_flag(|cx| cx.ways(node, env)))?;
        let zero = self.b.konst(0);
        let live = self.b.bin(BinOp::Ne, count, zero);
        self.b.push(Op::Skip { cond: live });
        if multi {
            self.mult = Some(match self.mult {
                Some(old) => self.b.bin(BinOp::MulI32, old, count),
                None => count,
            });
        }
        Ok(())
    }

    fn ways(&mut self, node: Nid, env: &Env) -> Res<(Reg, bool)> {
        self.deeper()?;
        let out = self.with_scratch_scope(|cx| cx.ways_node(node, env));
        self.shallower();
        out
    }

    fn ways_atom(&mut self, node: Nid, env: &Env) -> Res<(Reg, bool)> {
        Ok((self.boolean(node, env)?, false))
    }

    fn ways_node(&mut self, node: Nid, env: &Env) -> Res<(Reg, bool)> {
        let tool = self.tool;
        match &tool.sema.node(node).data {
            Data::Label(label) => self.ways(label.body, env),
            Data::LetIn(let_in) => {
                let inner = self.bind_lets(&let_in.op_defs, env)?;
                self.ways(let_in.body, &inner)
            }
            Data::OpAppl(appl) => {
                let args = &appl.operands;
                match tool.op_code_of(appl.operator) {
                    OPCODE_CL | OPCODE_LAND if !args.is_empty() => self.ways_all(args, env),
                    OPCODE_DL | OPCODE_LOR if !args.is_empty() => self.ways_any(args, env),
                    OPCODE_BE if args.len() == 1 => self.ways_quant(false, node, env),
                    OPCODE_BF if args.len() == 1 => self.ways_quant(true, node, env),
                    OPCODE_IMPLIES if args.len() == 2 => self.ways_implies(args, env),
                    OPCODE_ITE if args.len() == 3 => self.ways_ite(args, env),
                    OPCODE_NOP if args.len() == 1 => self.ways(args[0], env),
                    0 if args.is_empty() => match self.resolve(appl.operator, env, false)? {
                        Resolved::Body(body, inner) => self.ways(body, &inner),
                        Resolved::Value(_) => self.ways_atom(node, env),
                    },
                    0 if self.std_method(appl.operator).is_some() => self.ways_atom(node, env),
                    0 => {
                        let (body, callee) = self.user_op_body(appl.operator, args, env)?;
                        self.ways(body, &callee)
                    }
                    _ => self.ways_atom(node, env),
                }
            }
            _ => self.ways_atom(node, env),
        }
    }

    fn ways_all(&mut self, args: &[Nid], env: &Env) -> Res<(Reg, bool)> {
        let out = self.b.reg();
        let (first, mut multi) = self.ways(args[0], env)?;
        self.b.assign(out, first);
        for &arg in &args[1..] {
            let zero = self.b.konst(0);
            let gate = self.b.bin(BinOp::Ne, out, zero);
            let (ops, inner) = self.capture_into(|cx| {
                let (count, inner) = cx.ways(arg, env)?;
                let product = cx.b.bin(BinOp::MulI32, out, count);
                cx.b.assign(out, product);
                Ok(inner)
            })?;
            multi |= inner;
            self.push_if(gate, ops, Vec::new());
        }
        Ok((out, multi))
    }

    fn ways_any(&mut self, args: &[Nid], env: &Env) -> Res<(Reg, bool)> {
        let out = self.b.konst(0);
        let mut multi = args.len() > 1;
        for &arg in args {
            let (count, inner) = self.ways(arg, env)?;
            multi |= inner;
            let total = self.b.bin(BinOp::AddI32, out, count);
            self.b.assign(out, total);
        }
        Ok((out, multi))
    }

    fn ways_implies(&mut self, args: &[Nid], env: &Env) -> Res<(Reg, bool)> {
        let out = self.b.konst(1);
        let cond = self.boolean(args[0], env)?;
        let (ops, multi) = self.capture_into(|cx| {
            let (count, multi) = cx.ways(args[1], env)?;
            cx.b.assign(out, count);
            Ok(multi)
        })?;
        self.push_if(cond, ops, Vec::new());
        Ok((out, multi))
    }

    fn ways_ite(&mut self, args: &[Nid], env: &Env) -> Res<(Reg, bool)> {
        let out = self.b.reg();
        let cond = self.boolean(args[0], env)?;
        let arm = |cx: &mut Self, node: Nid| {
            cx.capture_into(|cx| {
                let (count, multi) = cx.ways(node, env)?;
                cx.b.assign(out, count);
                Ok(multi)
            })
        };
        let (then_ops, then_multi) = arm(self, args[1])?;
        let (else_ops, else_multi) = arm(self, args[2])?;
        self.push_if(cond, then_ops, else_ops);
        Ok((out, then_multi || else_multi))
    }

    fn ways_quant(&mut self, forall: bool, node: Nid, env: &Env) -> Res<(Reg, bool)> {
        let (pairs, body) = self.bound_pairs(node)?;
        let out = self.b.konst(i64::from(forall));
        let mut multi = !forall;
        self.ways_level(forall, &pairs, 0, body, env, out, &mut multi)?;
        Ok((out, multi))
    }

    #[allow(clippy::too_many_arguments)]
    fn ways_level(
        &mut self,
        forall: bool,
        pairs: &[(Nid, Nid)],
        at: usize,
        body: Nid,
        env: &Env,
        out: Reg,
        multi: &mut bool,
    ) -> Res<()> {
        if at == pairs.len() {
            let (count, inner) = self.ways(body, env)?;
            *multi |= inner;
            let op = if forall { BinOp::MulI32 } else { BinOp::AddI32 };
            let next = self.b.bin(op, out, count);
            self.b.assign(out, next);
            return Ok(());
        }
        let (sym, range) = pairs[at];
        let bound = self.bound_of(range, env)?;
        self.looped(&bound, sym, env, |cx, inner, _| {
            cx.ways_level(forall, pairs, at + 1, body, inner, out, multi)?;
            if forall {
                let zero = cx.b.konst(0);
                let dead = cx.b.bin(BinOp::Eq, out, zero);
                cx.b.push(Op::Break { cond: dead });
            }
            Ok(())
        })
    }
}
