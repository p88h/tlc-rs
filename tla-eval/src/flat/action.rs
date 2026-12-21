use tla_flat::Op;
use tla_sema::graph::{Data, Nid};

use super::cx::{Cx, Resolved};
use super::value::{Env, Res};
use crate::action::Action;
use crate::opcode::*;

#[derive(Clone)]
pub(super) struct Pend {
    pub node: Nid,
    pub env: Env,
}

impl Cx<'_> {
    pub fn compile_action(&mut self, action: &Action) -> Res<()> {
        self.con = action.con.clone();
        self.assigned = 0;
        self.mult = None;
        self.var_flags.fill(None);
        self.active_var = None;
        self.in_action = true;
        self.label = tla_intern::text_of(action.name)
            .map(|text| text.to_string())
            .unwrap_or_default();
        let start = vec![Pend {
            node: action.pred,
            env: Env::default(),
        }];
        let (ops, ()) = self.capture_path(|cx| cx.with_scratch_scope(|cx| cx.run(start)))?;
        self.b.push(Op::Branch { body: ops });
        Ok(())
    }

    pub(super) fn run(&mut self, work: Vec<Pend>) -> Res<()> {
        self.deeper()?;
        let out = self.run_inner(work);
        self.shallower();
        out
    }

    fn run_inner(&mut self, mut work: Vec<Pend>) -> Res<()> {
        loop {
            if self.assigned == self.full_mask() {
                return self.check_rest(work);
            }
            let Some(Pend { node, env }) = work.pop() else {
                return self.finish();
            };
            let tool = self.tool;
            match &tool.sema.node(node).data {
                Data::Label(label) => work.push(Pend {
                    node: label.body,
                    env,
                }),
                Data::LetIn(let_in) => {
                    let inner = self.bind_lets(let_in, &env)?;
                    work.push(Pend {
                        node: let_in.body,
                        env: inner,
                    });
                }
                Data::OpAppl(appl) => {
                    let args = &appl.operands;
                    let opcode = tool.op_code_of(appl.operator);
                    match opcode {
                        OPCODE_CL | OPCODE_LAND => {
                            for &arg in args.iter().rev() {
                                work.push(Pend {
                                    node: arg,
                                    env: env.clone(),
                                });
                            }
                        }
                        OPCODE_DL | OPCODE_LOR if !args.is_empty() => {
                            return self.disjoin(args, work, &env)
                        }
                        OPCODE_BE if args.len() == 1 => {
                            let (pairs, body) = self.bound_pairs(node)?;
                            return self.exists(&pairs, 0, body, work, &env);
                        }
                        OPCODE_BF if args.len() == 1 => self.ways_guard(node, &env)?,
                        OPCODE_IMPLIES if args.len() == 2 => self.ways_guard(node, &env)?,
                        OPCODE_ITE if args.len() == 3 => return self.split(args, work, &env),
                        OPCODE_NOP if args.len() == 1 => work.push(Pend { node: args[0], env }),
                        OPCODE_EQ if args.len() == 2 => match self.target(args[0], &env) {
                            Some(index) => {
                                let dst = self.var_place(index, true);
                                self.with_var_flag(index, |cx| cx.write_into(args[1], &env, &dst))?;
                                self.assigned |= 1u64 << index;
                            }
                            None => self.guard(node, &env)?,
                        },
                        OPCODE_IN if args.len() == 2 => match self.target(args[0], &env) {
                            Some(index) => return self.assign_from(index, args[1], work, &env),
                            None => self.guard(node, &env)?,
                        },
                        OPCODE_UNCHANGED if args.len() == 1 => {
                            let mut vars = Vec::new();
                            self.collect_vars(args[0], &env, &mut vars, 0)?;
                            for index in vars {
                                self.keep(index)?;
                            }
                        }
                        0 if args.is_empty() => {
                            if self.is_state_level(node, &env) && !env.has(appl.operator) {
                                self.guard(node, &env)?;
                            } else {
                                match self.resolve(appl.operator, &env, false)? {
                                    Resolved::Body(body, inner) => work.push(Pend {
                                        node: body,
                                        env: inner,
                                    }),
                                    Resolved::Value(_) => self.guard(node, &env)?,
                                }
                            }
                        }
                        0 if self.std_method(appl.operator).is_some() => self.guard(node, &env)?,
                        0 => {
                            if self.is_state_level(node, &env) && !env.has(appl.operator) {
                                self.guard(node, &env)?;
                            } else {
                                let (body, callee) =
                                    self.user_op_body(appl.operator, args, &env)?;
                                work.push(Pend {
                                    node: body,
                                    env: callee,
                                });
                            }
                        }
                        _ => self.guard(node, &env)?,
                    }
                }
                _ => self.guard(node, &env)?,
            }
        }
    }

    fn check_rest(&mut self, mut work: Vec<Pend>) -> Res<()> {
        while let Some(Pend { node, env }) = work.pop() {
            self.guard(node, &env)?;
        }
        self.finish()
    }

    fn guard(&mut self, node: Nid, env: &Env) -> Res<()> {
        let cond = self.with_scratch_scope(|cx| cx.capture_flag(|cx| cx.boolean(node, env)))?;
        self.b.push(Op::Skip { cond });
        Ok(())
    }

    fn finish(&mut self) -> Res<()> {
        self.check_flags();
        if let Some((found, _)) = self.sink {
            let one = self.b.konst(1);
            self.b.assign(found, one);
            return Ok(());
        }
        if self.assigned != self.full_mask() {
            let missing: Vec<String> = (0..self.vars.len())
                .filter(|index| (self.assigned >> index) & 1 == 0)
                .map(|index| self.var_name(index))
                .collect();
            return Err(format!("a path leaves {} unassigned", missing.join(", ")));
        }
        match self.mult {
            Some(count) => {
                let var = self.b.reg();
                let one = self.b.konst(1);
                self.b.push(Op::ForRange {
                    var,
                    low: one,
                    high: count,
                    body: vec![Op::Emit],
                });
            }
            None => self.b.push(Op::Emit),
        }
        Ok(())
    }

    fn target(&self, lhs: Nid, env: &Env) -> Option<usize> {
        let Data::OpAppl(prime) = &self.tool.sema.node(lhs).data else {
            return None;
        };
        if self.tool.op_code_of(prime.operator) != OPCODE_PRIME || prime.operands.len() != 1 {
            return None;
        }
        let Data::OpAppl(inner) = &self.tool.sema.node(prime.operands[0]).data else {
            return None;
        };
        if !inner.operands.is_empty() || env.has(inner.operator) {
            return None;
        }
        let index = self.var_index(inner.operator)?;
        ((self.assigned >> index) & 1 == 0).then_some(index)
    }

    fn keep(&mut self, index: usize) -> Res<()> {
        if (self.assigned >> index) & 1 == 1 {
            return Err(format!(
                "UNCHANGED over {}, which the action already assigned",
                self.var_name(index)
            ));
        }
        let to = self.var_place(index, true);
        let from = self.var_place(index, false);
        self.b.copy(to.addr(), from.addr(), to.ty.slots() as u32);
        self.var_flags[index] = None;
        self.assigned |= 1u64 << index;
        Ok(())
    }

    fn collect_vars(
        &mut self,
        node: Nid,
        env: &Env,
        out: &mut Vec<usize>,
        depth: usize,
    ) -> Res<()> {
        if depth > 16 {
            return Err("UNCHANGED nests too deep".to_string());
        }
        let tool = self.tool;
        match &tool.sema.node(node).data {
            Data::Label(label) => self.collect_vars(label.body, env, out, depth + 1),
            Data::OpAppl(appl) => {
                if tool.op_code_of(appl.operator) == OPCODE_TUP {
                    for &elem in &appl.operands {
                        self.collect_vars(elem, env, out, depth + 1)?;
                    }
                    return Ok(());
                }
                if !appl.operands.is_empty() || env.has(appl.operator) {
                    return Err("UNCHANGED over something that is not a variable".to_string());
                }
                if let Some(index) = self.var_index(appl.operator) {
                    out.push(index);
                    return Ok(());
                }
                match self.resolve(appl.operator, env, false)? {
                    Resolved::Body(body, inner) => self.collect_vars(body, &inner, out, depth + 1),
                    Resolved::Value(_) => {
                        Err("UNCHANGED over something that is not a variable".to_string())
                    }
                }
            }
            _ => Err("UNCHANGED over something that is not a variable".to_string()),
        }
    }

    fn disjoin(&mut self, branches: &[Nid], work: Vec<Pend>, env: &Env) -> Res<()> {
        let saved = self.assigned;
        let kept = self.mult;
        let saved_vf = self.var_flags.clone();
        for &branch in branches {
            self.assigned = saved;
            self.mult = kept;
            self.var_flags = saved_vf.clone();
            let mut next = work.clone();
            next.push(Pend {
                node: branch,
                env: env.clone(),
            });
            let (ops, ()) = self.capture_path(|cx| cx.with_scratch_scope(|cx| cx.run(next)))?;
            self.b.push(Op::Branch { body: ops });
        }
        self.assigned = saved;
        self.mult = kept;
        self.var_flags = saved_vf;
        Ok(())
    }

    fn split(&mut self, args: &[Nid], work: Vec<Pend>, env: &Env) -> Res<()> {
        let cond = self.capture_flag(|cx| cx.boolean(args[0], env))?;
        let saved = self.assigned;
        let kept = self.mult;
        let saved_vf = self.var_flags.clone();
        let mut arms = Vec::new();
        for &arm in &args[1..] {
            self.assigned = saved;
            self.mult = kept;
            self.var_flags = saved_vf.clone();
            let mut next = work.clone();
            next.push(Pend {
                node: arm,
                env: env.clone(),
            });
            let (ops, ()) = self.capture_path(|cx| cx.with_scratch_scope(|cx| cx.run(next)))?;
            arms.push(ops);
        }
        self.assigned = saved;
        self.mult = kept;
        self.var_flags = saved_vf;
        let els = arms.pop().unwrap_or_default();
        let then = arms.pop().unwrap_or_default();
        self.push_if(cond, then, els);
        Ok(())
    }

    fn exists(
        &mut self,
        pairs: &[(Nid, Nid)],
        at: usize,
        body: Nid,
        work: Vec<Pend>,
        env: &Env,
    ) -> Res<()> {
        if at == pairs.len() {
            let mut next = work;
            next.push(Pend {
                node: body,
                env: env.clone(),
            });
            return self.run(next);
        }
        let (sym, range) = pairs[at];
        let (bound, narrowed) = self.capture_flag(|cx| cx.bound_of_narrow(range, env))?;
        let saved = self.assigned;
        let kept = self.mult;
        let saved_vf = self.var_flags.clone();
        self.looped(&bound, sym, env, |cx, inner, _| {
            cx.assigned = saved;
            cx.mult = kept;
            cx.var_flags = saved_vf.clone();
            cx.with_subset_var(narrowed, |cx| {
                cx.with_path_flag(|cx| cx.exists(pairs, at + 1, body, work.clone(), inner))
            })
        })?;
        self.assigned = saved;
        self.mult = kept;
        self.var_flags = saved_vf;
        Ok(())
    }

    fn is_state_level(&self, node: Nid, env: &Env) -> bool {
        self.is_state_level_rec(node, env, 0)
    }

    fn is_state_level_rec(&self, node: Nid, env: &Env, depth: usize) -> bool {
        if depth > 64 {
            return false;
        }
        let lvl = &self.tool.sema.node(node).lvl;
        if lvl.level > tla_sema::ast::VARIABLE_LEVEL {
            return false;
        }
        for &param in &lvl.params {
            if let Some((arg, scope)) = env.lazy(param) {
                if !self.is_state_level_rec(arg, &scope, depth + 1) {
                    return false;
                }
            }
        }
        true
    }
}
