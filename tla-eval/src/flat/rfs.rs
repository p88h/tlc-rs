use std::rc::Rc;

use tla_flat::{Addr, BinOp, Op, Reg, Region, UnOp};
use tla_layout::{FiniteType, Kind};
use tla_sema::graph::{Data, Nid};
use tla_value::Value;

use super::convert::{const_mask, plan, Conv};
use super::cx::{scalar_kind, Cx};
use super::loops::Bound;
use super::value::{Env, Res, RfsBinding, RfsDomain, Sv};
use crate::opcode::OPCODE_SUBSET;

const MAX_RFS_DOMAIN: usize = 64;
const MAX_RFS_SUBSET_BITS: usize = 6;

impl Cx<'_> {
    fn rfs_domain(&mut self, range: Nid, def_env: &Env) -> Res<RfsDomain> {
        if let Data::OpAppl(appl) = &self.tool.sema.node(range).data {
            if self.tool.op_code_of(appl.operator) == OPCODE_SUBSET && appl.operands.len() == 1 {
                let sv = self.val(appl.operands[0], def_env, None)?;
                let sv = self.pick(&sv, |ty| matches!(ty.kind(), Kind::Subset { .. }))?;
                let (mask, ty) = self.reg_of(&sv)?;
                let (_, members) = Self::subset_members(&ty)?;
                if members.len() > MAX_RFS_SUBSET_BITS {
                    return Err("recursive function SUBSET domain exceeds 6 elements".to_string());
                }
                let count = 1usize << members.len();
                return Ok(RfsDomain::Subset { mask, ty, count });
            }
        }
        match self.bound_of(range, def_env)? {
            Bound::Range { low, high } => {
                let span = i64::from(high) - i64::from(low) + 1;
                if span <= 0 || span > MAX_RFS_DOMAIN as i64 {
                    return Err("recursive function domain exceeds 64 elements".to_string());
                }
                Ok(RfsDomain::Range { low, high })
            }
            Bound::Values {
                ty, count, members, ..
            } => {
                if count == 0 || count > MAX_RFS_DOMAIN {
                    return Err("recursive function domain exceeds 64 elements".to_string());
                }
                Ok(RfsDomain::Values { ty, members })
            }
            _ => Err("recursive function domain is not supported yet".to_string()),
        }
    }

    fn rfs_len(domain: &RfsDomain) -> usize {
        match domain {
            RfsDomain::Subset { count, .. } => *count,
            RfsDomain::Range { low, high } => (i64::from(*high) - i64::from(*low) + 1) as usize,
            RfsDomain::Values { members, .. } => members.len(),
        }
    }

    fn rfs_index(&mut self, domain: &RfsDomain, arg: &Sv) -> Res<Reg> {
        match domain {
            RfsDomain::Subset { mask, ty, .. } => {
                let (_, members) = Self::subset_members(ty)?;
                let reg = match arg {
                    Sv::Const(value) => {
                        let (bits, exact) = const_mask(&members, value)?;
                        if !exact {
                            let one = self.b.konst(1);
                            self.b
                                .trap_if(one, "recursive function applied outside its domain");
                        }
                        self.b.konst(bits as i64)
                    }
                    other => {
                        let (reg, arg_ty) = self.reg_of(other)?;
                        match plan(&arg_ty, ty) {
                            Some(Conv::Id) => reg,
                            _ => {
                                let saved = std::mem::take(&mut self.flags);
                                let remapped = self.remap_mask(reg, &arg_ty, ty);
                                self.flags = saved;
                                remapped?
                            }
                        }
                    }
                };
                let inverse = self.b.un(UnOp::BitNot, *mask);
                let spill = self.b.bin(BinOp::And, reg, inverse);
                let zero = self.b.konst(0);
                let outside = self.b.bin(BinOp::Ne, spill, zero);
                self.b
                    .trap_if(outside, "recursive function applied outside its domain");
                Ok(reg)
            }
            RfsDomain::Range { low, high } => {
                let op = self.int_operand(arg)?;
                let lo = self.b.konst(i64::from(*low));
                let hi = self.b.konst(i64::from(*high));
                let below = self.b.bin(BinOp::Lt, op.reg, lo);
                let above = self.b.bin(BinOp::Gt, op.reg, hi);
                let outside = self.b.bin(BinOp::Or, below, above);
                self.b
                    .trap_if(outside, "recursive function applied outside its domain");
                let shift = self.b.konst(-i64::from(*low));
                Ok(self.b.bin(BinOp::AddW, op.reg, shift))
            }
            RfsDomain::Values { members, .. } => {
                let Some(bit) = self.bit_of(arg, members)? else {
                    let one = self.b.konst(1);
                    self.b
                        .trap_if(one, "recursive function applied outside its domain");
                    return Ok(self.b.konst(0));
                };
                let limit = self.b.konst(members.len() as i64);
                let outside = self.b.bin(BinOp::Ge, bit, limit);
                self.b
                    .trap_if(outside, "recursive function applied outside its domain");
                Ok(bit)
            }
        }
    }

    fn rfs_elem_sv(domain: &RfsDomain, idx: Reg, cx: &mut Self) -> Sv {
        match domain {
            RfsDomain::Subset { ty, .. } => Sv::Reg(idx, ty.clone()),
            RfsDomain::Range { low, high } => {
                let lo = cx.b.konst(i64::from(*low));
                let val = cx.b.bin(BinOp::AddW, idx, lo);
                Sv::Reg(val, FiniteType::int(*low, *high))
            }
            RfsDomain::Values { ty, .. } => Sv::Reg(idx, ty.clone()),
        }
    }

    fn rfs_bit_of(&mut self, idx: Reg) -> Reg {
        let one = self.b.konst(1);
        self.b.bin(BinOp::Shl, one, idx)
    }

    fn probe_rfs_val_ty(&mut self, node: Nid, env: &Env, fname: Nid) -> Option<FiniteType> {
        match &self.tool.sema.node(node).data {
            Data::Label(label) => self.probe_rfs_val_ty(label.body, env, fname),
            Data::OpAppl(appl) => {
                if self.tool.op_code_of(appl.operator) == crate::opcode::OPCODE_ITE
                    && appl.operands.len() == 3
                {
                    if let Some(ty) = self.probe_rfs_val_ty(appl.operands[1], env, fname) {
                        return Some(ty);
                    }
                    return self.probe_rfs_val_ty(appl.operands[2], env, fname);
                }
                if self.tool.op_code_of(appl.operator) == crate::opcode::OPCODE_FA
                    && appl.operands.len() == 2
                {
                    if let Data::OpAppl(head) = &self.tool.sema.node(appl.operands[0]).data {
                        if head.operator == fname {
                            return None;
                        }
                    }
                }
                if let Some(value) = self.fold(node, env) {
                    return match value {
                        Value::Int(_) => Some(FiniteType::int(i32::MIN, i32::MAX)),
                        Value::Bool(_) => Some(FiniteType::bool()),
                        _ => None,
                    };
                }
                None
            }
            _ => None,
        }
    }

    fn rfs_val_ty(sv: &Sv) -> Res<FiniteType> {
        match sv {
            Sv::Const(Value::Int(_)) => Ok(FiniteType::int(i32::MIN, i32::MAX)),
            Sv::Const(Value::Bool(_)) => Ok(FiniteType::bool()),
            Sv::Reg(_, ty) if ty.slots() == 1 && scalar_kind(ty) => match ty.kind() {
                Kind::Int { .. } => Ok(FiniteType::int(i32::MIN, i32::MAX)),
                _ => Ok(ty.clone()),
            },
            Sv::Place(place) if place.ty.slots() == 1 && scalar_kind(&place.ty) => {
                match place.ty.kind() {
                    Kind::Int { .. } => Ok(FiniteType::int(i32::MIN, i32::MAX)),
                    _ => Ok(place.ty.clone()),
                }
            }
            _ => Err("recursive function result must be a scalar register value".to_string()),
        }
    }

    pub fn rfs_call(
        &mut self,
        def: Nid,
        op_sym: Nid,
        def_env: &Env,
        arg: Nid,
        caller_env: &Env,
        want: Option<&FiniteType>,
    ) -> Res<Sv> {
        let Data::OpAppl(shape) = &self.tool.sema.node(def).data else {
            return Err("recursive function definition is malformed".to_string());
        };
        let fname = shape
            .unbounded_bound_symbols
            .as_ref()
            .and_then(|syms| syms.first().copied())
            .filter(|id| !id.is_null())
            .ok_or_else(|| "recursive function has no bound name".to_string())?;
        let (pairs, body) = self.bound_pairs(def)?;
        if pairs.len() != 1 {
            return Err(
                "recursive function with multiple parameters is not compiled yet".to_string(),
            );
        }
        let (sym, range) = pairs[0];
        let domain = self.rfs_domain(range, def_env)?;
        let count = Self::rfs_len(&domain);
        let arg_want = match &domain {
            RfsDomain::Subset { ty, .. } | RfsDomain::Values { ty, .. } => Some(ty.clone()),
            RfsDomain::Range { low, high } => Some(FiniteType::int(*low, *high)),
        };
        let target_sv = self.val(arg, caller_env, arg_want.as_ref())?;
        let target_idx = self.rfs_index(&domain, &target_sv)?;
        let seeded_ty = want
            .and_then(|ty| match ty.kind() {
                Kind::Bool => Some(FiniteType::bool()),
                Kind::Int { .. } => Some(FiniteType::int(i32::MIN, i32::MAX)),
                _ => None,
            })
            .or_else(|| self.probe_rfs_val_ty(body, def_env, fname));
        self.with_scratch_scope(|cx| {
            let vals_base = cx.b.scratch(count);
            let ready = cx.b.konst(0);
            let needed = cx.rfs_bit_of(target_idx);
            let changed = cx.b.konst(0);
            let pass = cx.b.reg();
            let idx = cx.b.reg();
            let zero = cx.b.konst(0);
            let high = cx.b.konst(count as i64 - 1);
            let high_pass = cx.b.konst((2 * count) as i64 - 1);
            cx.loop_depth += 1;
            let binding = Rc::new(RfsBinding {
                domain: domain.clone(),
                vals_base,
                val_ty: seeded_ty.clone(),
                ready,
                needed,
                changed,
                assumed_int: std::cell::Cell::new(false),
                base_loop_depth: cx.loop_depth,
            });
            let mut rec_env = def_env.bind_rfs(fname, Rc::clone(&binding));
            if op_sym != fname {
                rec_env = rec_env.bind_rfs(op_sym, Rc::clone(&binding));
            }
            let mut inferred_ty = seeded_ty;
            let outer_out = cx.capture_into(|cx| {
                cx.b.assign(changed, zero);
                let (inner_ops, ()) = cx.capture_into(|cx| {
                    let (branch_ops, ()) = cx.capture_into(|cx| {
                        let bit = cx.rfs_bit_of(idx);
                        let is_needed = cx.b.bin(BinOp::And, needed, bit);
                        let need_it = cx.b.bin(BinOp::Ne, is_needed, zero);
                        cx.b.push(Op::Skip { cond: need_it });
                        let is_ready = cx.b.bin(BinOp::And, ready, bit);
                        let not_ready = cx.b.bin(BinOp::Eq, is_ready, zero);
                        cx.b.push(Op::Skip { cond: not_ready });
                        if let RfsDomain::Subset { mask, .. } = &domain {
                            let inv = cx.b.un(UnOp::BitNot, *mask);
                            let spill = cx.b.bin(BinOp::And, idx, inv);
                            let valid = cx.b.bin(BinOp::Eq, spill, zero);
                            cx.b.push(Op::Skip { cond: valid });
                        }
                        let sym_sv = Self::rfs_elem_sv(&domain, idx, cx);
                        let iter_env = rec_env.bind(sym, sym_sv);
                        let iter_flag = cx.b.konst(0);
                        cx.flags.push(iter_flag);
                        let res_out = cx.val(body, &iter_env, inferred_ty.as_ref());
                        cx.flags.pop();
                        let res_sv = res_out?;
                        let res_ty = Self::rfs_val_ty(&res_sv)?;
                        if binding.assumed_int.get() && !matches!(res_ty.kind(), Kind::Int { .. }) {
                            return Err("recursive function result type mismatch".to_string());
                        }
                        let same_ty = |a: &FiniteType, b: &FiniteType| {
                            a.same_as(b)
                                || matches!(
                                    (a.kind(), b.kind()),
                                    (Kind::Int { .. }, Kind::Int { .. })
                                )
                        };
                        match &inferred_ty {
                            Some(expected) if !same_ty(expected, &res_ty) => {
                                return Err("recursive function result type mismatch".to_string());
                            }
                            None => inferred_ty = Some(res_ty),
                            _ => {}
                        }
                        let target_ty = inferred_ty
                            .as_ref()
                            .ok_or_else(|| "recursive function has no result type".to_string())?;
                        let res_reg = cx.reg_in(&res_sv, target_ty)?.ok_or_else(|| {
                            "recursive function result lies outside its type".to_string()
                        })?;
                        cx.b.store(Addr::indexed(Region::Scratch, vals_base, idx, 1), res_reg);
                        let next_ready = cx.b.bin(BinOp::Or, ready, bit);
                        cx.b.assign(ready, next_ready);
                        let one = cx.b.konst(1);
                        cx.b.assign(changed, one);
                        cx.soft_violation(iter_flag);
                        Ok(())
                    })?;
                    cx.b.push(Op::Branch { body: branch_ops });
                    Ok(())
                })?;
                cx.b.push(Op::ForRange {
                    var: idx,
                    low: zero,
                    high,
                    body: inner_ops,
                });
                let target_bit = cx.rfs_bit_of(target_idx);
                let target_hit = cx.b.bin(BinOp::And, ready, target_bit);
                let target_ready = cx.b.bin(BinOp::Ne, target_hit, zero);
                let stalled = cx.b.bin(BinOp::Eq, changed, zero);
                let done = cx.b.bin(BinOp::Or, target_ready, stalled);
                cx.b.push(Op::Break { cond: done });
                Ok(())
            });
            cx.loop_depth -= 1;
            let (outer_ops, ()) = outer_out?;
            cx.b.push(Op::ForRange {
                var: pass,
                low: zero,
                high: high_pass,
                body: outer_ops,
            });
            let target_bit = cx.rfs_bit_of(target_idx);
            let target_hit = cx.b.bin(BinOp::And, ready, target_bit);
            let not_ready = cx.b.bin(BinOp::Eq, target_hit, zero);
            cx.b.trap_if(not_ready, "recursive function did not converge");
            let result =
                cx.b.load(Addr::indexed(Region::Scratch, vals_base, target_idx, 1));
            let val_ty =
                inferred_ty.ok_or_else(|| "recursive function has no result type".to_string())?;
            Ok(Sv::Reg(result, val_ty))
        })
    }

    pub fn rfs_self_call(&mut self, binding: &RfsBinding, arg: Nid, env: &Env) -> Res<Sv> {
        if self.loop_depth != binding.base_loop_depth {
            return Err("a recursive function call inside a loop is not compiled yet".to_string());
        }
        let arg_want = match &binding.domain {
            RfsDomain::Subset { ty, .. } | RfsDomain::Values { ty, .. } => Some(ty.clone()),
            RfsDomain::Range { low, high } => Some(FiniteType::int(*low, *high)),
        };
        let dep_sv = self.val(arg, env, arg_want.as_ref())?;
        let dep_idx = self.rfs_index(&binding.domain, &dep_sv)?;
        let bit = self.rfs_bit_of(dep_idx);
        let zero = self.b.konst(0);
        let need_hit = self.b.bin(BinOp::And, binding.needed, bit);
        let fresh = self.b.bin(BinOp::Eq, need_hit, zero);
        let next_needed = self.b.bin(BinOp::Or, binding.needed, bit);
        self.b.assign(binding.needed, next_needed);
        let next_changed = self.b.bin(BinOp::Or, binding.changed, fresh);
        self.b.assign(binding.changed, next_changed);
        let hit = self.b.bin(BinOp::And, binding.ready, bit);
        let dep_ready = self.b.bin(BinOp::Ne, hit, zero);
        self.b.push(Op::Skip { cond: dep_ready });
        let value = self.b.load(Addr::indexed(
            Region::Scratch,
            binding.vals_base,
            dep_idx,
            1,
        ));
        let val_ty = match &binding.val_ty {
            Some(ty) => ty.clone(),
            None => {
                binding.assumed_int.set(true);
                FiniteType::int(i32::MIN, i32::MAX)
            }
        };
        Ok(Sv::Reg(value, val_ty))
    }
}
