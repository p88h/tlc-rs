use tla_flat::{Addr, BinOp, Op, Reg, Region};
use tla_layout::{FiniteType, Kind};
use tla_sema::graph::Nid;
use tla_value::Value;

use super::cx::{Cx, Index};
use super::value::{Env, Place, Res, Sv};

pub(super) struct SeqRef {
    pub place: Place,
    pub elem: FiniteType,
    pub cap: usize,
}

pub(super) fn slot_at(place: &Place, at: usize) -> Addr {
    Addr {
        region: place.region,
        base: place.base + at as u32,
        index: place.offset.map(|reg| (reg, 1)),
    }
}

fn elements_of(place: &Place, elem: &FiniteType) -> Place {
    Place {
        region: place.region,
        base: place.base + 1,
        offset: place.offset,
        ty: elem.clone(),
    }
}

pub(super) fn seq_shape(ty: &FiniteType) -> Option<(FiniteType, usize)> {
    match ty.kind() {
        Kind::Seq { elem, cap } => Some(((**elem).clone(), *cap)),
        _ => None,
    }
}

impl Cx<'_> {
    pub fn seq_appl(
        &mut self,
        name: &str,
        args: &[Nid],
        env: &Env,
        want: Option<&FiniteType>,
    ) -> Res<Option<Sv>> {
        let sv = match (name, args.len()) {
            ("Len", 1) => {
                let seq = self.with_no_flags(|cx| cx.seq_arg(args[0], env, want))?;
                let len = self.b.load(slot_at(&seq.place, 0));
                Sv::Reg(len, FiniteType::int(0, seq.cap as i32))
            }
            ("Head", 1) => {
                let seq = self.with_no_flags(|cx| cx.seq_arg(args[0], env, want))?;
                self.non_empty(&seq, "Head applied to the empty sequence");
                Sv::Place(elements_of(&seq.place, &seq.elem))
            }
            ("Tail", 1) => self.seq_tail(args[0], env, want)?,
            ("Append", 2) => self.seq_append(args, env, want)?,
            ("Concat", 2) => self.seq_concat(args, env, want)?,
            _ => return Err(format!("the operator Sequences!{name} is not compiled yet")),
        };
        Ok(Some(sv))
    }

    fn seq_arg(&mut self, node: Nid, env: &Env, want: Option<&FiniteType>) -> Res<SeqRef> {
        let no_flags = want.is_some_and(super::cmp_check::contains_subset);
        let sv = if no_flags {
            self.with_no_flags(|cx| cx.val(node, env, want))?
        } else {
            self.val(node, env, want)?
        };
        if let Sv::Place(place) = &sv {
            if let Some((elem, cap)) = seq_shape(&place.ty) {
                return Ok(SeqRef {
                    place: place.clone(),
                    elem,
                    cap,
                });
            }
        }
        let ty = want
            .filter(|ty| seq_shape(ty).is_some())
            .ok_or_else(|| "a sequence without a typed context".to_string())?;
        let (elem, cap) = seq_shape(ty).ok_or_else(|| "internal: sequence type".to_string())?;
        let place = self.scratch_place(ty);
        if no_flags {
            self.with_no_flags(|cx| cx.store_sv(&place, &sv))?;
        } else {
            self.store_sv(&place, &sv)?;
        }
        Ok(SeqRef { place, elem, cap })
    }

    fn non_empty(&mut self, seq: &SeqRef, message: &str) -> Reg {
        let len = self.b.load(slot_at(&seq.place, 0));
        let zero = self.b.konst(0);
        let empty = self.b.bin(BinOp::Eq, len, zero);
        self.b.trap_if(empty, message);
        len
    }

    pub(super) fn zeroed(&mut self, dst: &Place, from: usize, count: usize) {
        if count == 0 {
            return;
        }
        let base = self.b.table(&vec![0u64; count]);
        self.b.copy(
            slot_at(dst, from),
            Addr::at(Region::Const, base),
            count as u32,
        );
    }

    fn seq_tail(&mut self, arg: Nid, env: &Env, want: Option<&FiniteType>) -> Res<Sv> {
        let seq = self.with_no_flags(|cx| cx.seq_arg(arg, env, want))?;
        let len = self.non_empty(&seq, "Tail applied to the empty sequence");
        let dst = self.scratch_place(&seq.place.ty);
        let width = seq.elem.slots();
        if seq.cap > 1 {
            self.b.copy(
                slot_at(&dst, 1),
                slot_at(&seq.place, 1 + width),
                ((seq.cap - 1) * width) as u32,
            );
        }
        if seq.cap > 0 {
            self.zeroed(&dst, 1 + (seq.cap - 1) * width, width);
        }
        let minus = self.b.konst(-1);
        let shorter = self.b.bin(BinOp::AddW, len, minus);
        self.b.store(slot_at(&dst, 0), shorter);
        Ok(Sv::Place(dst))
    }

    fn seq_append(&mut self, args: &[Nid], env: &Env, want: Option<&FiniteType>) -> Res<Sv> {
        let seq = if want.is_none() {
            self.with_no_flags(|cx| cx.seq_arg(args[0], env, want))?
        } else {
            self.seq_arg(args[0], env, want)?
        };
        let no_flags = want.is_none() || super::cmp_check::contains_subset(&seq.elem);
        let item = if no_flags {
            self.with_no_flags(|cx| cx.val(args[1], env, Some(&seq.elem)))?
        } else {
            self.val(args[1], env, Some(&seq.elem))?
        };
        let dst = self.scratch_place(&seq.place.ty);
        self.store_sv(&dst, &Sv::Place(seq.place.clone()))?;
        let len = self.b.load(slot_at(&seq.place, 0));
        let cap = self.b.konst(seq.cap as i64);
        let full = self.b.bin(BinOp::Ge, len, cap);
        self.b
            .trap_if(full, "a sequence outgrew the capacity of its layout");
        let base = elements_of(&dst, &seq.elem);
        let target = self.place_at(
            &base,
            Index::Dynamic(len),
            seq.elem.slots(),
            seq.elem.clone(),
        );
        if no_flags {
            self.with_no_flags(|cx| cx.store_sv(&target, &item))?;
        } else {
            self.store_sv(&target, &item)?;
        }
        let one = self.b.konst(1);
        let longer = self.b.bin(BinOp::AddW, len, one);
        self.b.store(slot_at(&dst, 0), longer);
        Ok(Sv::Place(dst))
    }

    fn seq_concat(&mut self, args: &[Nid], env: &Env, want: Option<&FiniteType>) -> Res<Sv> {
        self.with_no_flags(|cx| {
            let first = cx.seq_arg(args[0], env, want)?;
            let second = cx.seq_arg(args[1], env, want.or(Some(&first.place.ty)))?;
            if !first.elem.same_as(&second.elem) {
                return Err("sequences with different element types".to_string());
            }
            let target_ty = match want {
                Some(ty) if seq_shape(ty).is_some_and(|(e, _)| e.same_as(&first.elem)) => {
                    ty.clone()
                }
                _ => FiniteType::seq(first.elem.clone(), first.cap + second.cap)
                    .map_err(|err| err.to_string())?,
            };
            let target_cap = seq_shape(&target_ty)
                .map(|(_, cap)| cap)
                .unwrap_or(first.cap);
            let dst = cx.scratch_place(&target_ty);
            cx.zeroed(&dst, 0, target_ty.slots());
            let left = cx.b.load(slot_at(&first.place, 0));
            let right = cx.b.load(slot_at(&second.place, 0));
            let total = cx.b.bin(BinOp::AddW, left, right);
            let cap = cx.b.konst(target_cap as i64);
            let over = cx.b.bin(BinOp::Gt, total, cap);
            cx.b.trap_if(over, "a sequence outgrew the capacity of its layout");
            let width = first.elem.slots();
            let (copy_l, ()) = cx.capture_into(|cx| {
                let var = cx.b.reg();
                let lo = cx.b.konst(0);
                let minus = cx.b.konst(-1);
                let hi = cx.b.bin(BinOp::AddW, left, minus);
                let (body, ()) = cx.capture_into(|cx| {
                    let out = elements_of(&dst, &first.elem);
                    let to = cx.place_at(&out, Index::Dynamic(var), width, first.elem.clone());
                    let inn = elements_of(&first.place, &first.elem);
                    let from = cx.place_at(&inn, Index::Dynamic(var), width, first.elem.clone());
                    cx.b.copy(to.addr(), from.addr(), width as u32);
                    Ok(())
                })?;
                cx.b.push(Op::ForRange {
                    var,
                    low: lo,
                    high: hi,
                    body,
                });
                Ok(())
            })?;
            cx.b.push(Op::Branch { body: copy_l });
            let (var, low) = (cx.b.reg(), cx.b.konst(0));
            let minus = cx.b.konst(-1);
            let high = cx.b.bin(BinOp::AddW, right, minus);
            let (body, ()) = cx.capture_into(|cx| {
                let at = cx.b.bin(BinOp::AddW, left, var);
                let out = elements_of(&dst, &first.elem);
                let to = cx.place_at(&out, Index::Dynamic(at), width, first.elem.clone());
                let inn = elements_of(&second.place, &second.elem);
                let from = cx.place_at(&inn, Index::Dynamic(var), width, second.elem.clone());
                cx.b.copy(to.addr(), from.addr(), width as u32);
                Ok(())
            })?;
            cx.b.push(Op::ForRange {
                var,
                low,
                high,
                body,
            });
            cx.b.store(slot_at(&dst, 0), total);
            Ok(Sv::Place(dst))
        })
    }

    pub fn seq_index(&mut self, place: &Place, key: &Sv) -> Res<Sv> {
        let (elem, cap) =
            seq_shape(&place.ty).ok_or_else(|| "internal: sequence type".to_string())?;
        let len = self.b.load(slot_at(place, 0));
        let message = "function applied outside its domain";
        let index = match key {
            Sv::Const(Value::Int(number)) => {
                let at = usize::try_from(*number)
                    .ok()
                    .filter(|at| (1..=cap).contains(at))
                    .ok_or_else(|| "a constant index outside the sequence layout".to_string())?;
                let wanted = self.b.konst(at as i64);
                let short = self.b.bin(BinOp::Lt, len, wanted);
                self.b.trap_if(short, message);
                Index::Static(at - 1)
            }
            other => {
                let operand = self.int_operand(other)?;
                let one = self.b.konst(1);
                let below = self.b.bin(BinOp::Lt, operand.reg, one);
                self.b.trap_if(below, message);
                let above = self.b.bin(BinOp::Gt, operand.reg, len);
                self.b.trap_if(above, message);
                let minus = self.b.konst(-1);
                Index::Dynamic(self.b.bin(BinOp::AddW, operand.reg, minus))
            }
        };
        let base = elements_of(place, &elem);
        let width = elem.slots();
        Ok(Sv::Place(self.place_at(&base, index, width, elem)))
    }

    pub fn seq_literal(&mut self, args: &[Nid], env: &Env, ty: &FiniteType) -> Res<Sv> {
        let (elem, cap) = seq_shape(ty).ok_or_else(|| "internal: sequence type".to_string())?;
        if args.len() > cap {
            return Err("a sequence literal longer than the capacity of its layout".to_string());
        }
        let mut parts = Vec::with_capacity(args.len());
        let no_flags = super::cmp_check::contains_subset(&elem);
        for &arg in args {
            let part = if no_flags {
                self.with_no_flags(|cx| cx.val(arg, env, Some(&elem)))?
            } else {
                self.val(arg, env, Some(&elem))?
            };
            parts.push(part);
        }
        let dst = self.scratch_place(ty);
        self.zeroed(&dst, 0, ty.slots());
        let len = self.b.konst(args.len() as i64);
        self.b.store(slot_at(&dst, 0), len);
        let base = elements_of(&dst, &elem);
        for (at, part) in parts.iter().enumerate() {
            let target = self.place_at(&base, Index::Static(at), elem.slots(), elem.clone());
            self.store_sv(&target, part)?;
        }
        Ok(Sv::Place(dst))
    }
}
