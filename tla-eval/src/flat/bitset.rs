use std::sync::Arc;

use tla_flat::{Addr, BinOp, Op, Reg, Region, UnOp};
use tla_layout::FiniteType;
use tla_sema::graph::Nid;
use tla_value::Value;

use super::convert::{bit_to_elem, encode_all, subset_parts_any, Conv};
use super::cx::{scalar_kind, Cx};
use super::value::{Env, Place, Res, Sv};

pub(super) const UNROLL_LIMIT: usize = 8;

impl Cx<'_> {
    pub fn subset_members_any(ty: &FiniteType) -> Res<(FiniteType, Arc<Vec<Value>>)> {
        subset_parts_any(ty)
            .map(|(elem, members)| (elem.clone(), members.clone()))
            .ok_or_else(|| "a set that exceeds the supported bitset limit".to_string())
    }

    pub(super) fn bitset_word_addr(&mut self, place: &Place, word_idx: Reg) -> Addr {
        let index = match place.offset {
            Some(offset) => self.b.bin(BinOp::AddW, offset, word_idx),
            None => word_idx,
        };
        Addr::indexed(place.region, place.base, index, 1)
    }

    pub(super) fn bitset_static_word_addr(place: &Place, word: usize) -> Addr {
        Addr {
            region: place.region,
            base: place.base + word as u32,
            index: place.offset.map(|reg| (reg, 1)),
        }
    }

    fn bitset_bounds(&mut self, bit: Reg, len: usize) -> (Reg, Reg, Reg) {
        let zero = self.b.konst(0);
        let limit = self.b.konst(len as i64);
        let non_neg = self.b.bin(BinOp::Ge, bit, zero);
        let below = self.b.bin(BinOp::Lt, bit, limit);
        let inside = self.b.bin(BinOp::And, non_neg, below);
        let safe = self.b.select(inside, bit, zero);
        let six = self.b.konst(6);
        let word_idx = self.b.bin(BinOp::Shr, safe, six);
        let mask63 = self.b.konst(63);
        let lane = self.b.bin(BinOp::And, safe, mask63);
        (inside, word_idx, lane)
    }

    pub fn bitset_test_bit(&mut self, place: &Place, bit: Reg) -> Res<Reg> {
        let (_, members) = Self::subset_members_any(&place.ty)?;
        if members.is_empty() {
            return Ok(self.b.konst(0));
        }
        let (inside, word_idx, lane) = self.bitset_bounds(bit, members.len());
        let addr = self.bitset_word_addr(place, word_idx);
        let word = self.b.load(addr);
        let shifted = self.b.bin(BinOp::Shr, word, lane);
        let one = self.b.konst(1);
        let bit_val = self.b.bin(BinOp::And, shifted, one);
        Ok(self.b.bin(BinOp::And, bit_val, inside))
    }

    pub fn bitset_set_bit(&mut self, dst: &Place, bit: Reg) -> Res<()> {
        let (_, members) = Self::subset_members_any(&dst.ty)?;
        let (inside, word_idx, lane) = self.bitset_bounds(bit, members.len());
        let absent = self.b.un(UnOp::Not, inside);
        self.soft_violation(absent);
        if members.is_empty() {
            return Ok(());
        }
        self.bitset_or_lane(dst, word_idx, lane, inside);
        Ok(())
    }

    pub fn bitset_set_bit_if(&mut self, dst: &Place, bit: Reg, cond: Reg) -> Res<()> {
        let (_, members) = Self::subset_members_any(&dst.ty)?;
        if members.is_empty() {
            return Ok(());
        }
        let (inside, word_idx, lane) = self.bitset_bounds(bit, members.len());
        let do_set = self.b.bin(BinOp::And, inside, cond);
        self.bitset_or_lane(dst, word_idx, lane, do_set);
        Ok(())
    }

    fn bitset_or_lane(&mut self, dst: &Place, word_idx: Reg, lane: Reg, enable: Reg) {
        let one = self.b.konst(1);
        let zero = self.b.konst(0);
        let shifted = self.b.bin(BinOp::Shl, one, lane);
        let add = self.b.select(enable, shifted, zero);
        let addr = self.bitset_word_addr(dst, word_idx);
        let cur = self.b.load(addr);
        let merged = self.b.bin(BinOp::Or, cur, add);
        self.b.store(addr, merged);
    }

    pub fn bitset_member_sv(&mut self, sx: &Sv, place: &Place) -> Res<Reg> {
        let (_, members) = Self::subset_members_any(&place.ty)?;
        match self.bit_of(sx, &members)? {
            Some(bit) => self.bitset_test_bit(place, bit),
            None => Ok(self.b.konst(0)),
        }
    }

    pub(super) fn bitset_disallow_check(&mut self, place: &Place, disallow: &[u64]) -> Res<Reg> {
        let spill = self.b.konst(0);
        let words = disallow.len();
        if words <= UNROLL_LIMIT {
            for (w, &mask) in disallow.iter().enumerate() {
                if mask == 0 {
                    continue;
                }
                let word = self.b.load(Self::bitset_static_word_addr(place, w));
                let bad = self.b.konst(mask as i64);
                let hit = self.b.bin(BinOp::And, word, bad);
                let merged = self.b.bin(BinOp::Or, spill, hit);
                self.b.assign(spill, merged);
            }
        } else {
            let base = self.b.table(disallow);
            let var = self.b.reg();
            let lo = self.b.konst(0);
            let hi = self.b.konst(words as i64 - 1);
            let (ops, ()) = self.capture_into(|cx| {
                let addr = cx.bitset_word_addr(place, var);
                let word = cx.b.load(addr);
                let bad = cx.b.load(Addr::indexed(Region::Const, base, var, 1));
                let hit = cx.b.bin(BinOp::And, word, bad);
                let merged = cx.b.bin(BinOp::Or, spill, hit);
                cx.b.assign(spill, merged);
                Ok(())
            })?;
            self.b.push(Op::ForRange {
                var,
                low: lo,
                high: hi,
                body: ops,
            });
        }
        let zero = self.b.konst(0);
        Ok(self.b.bin(BinOp::Eq, spill, zero))
    }

    pub fn bitset_member_const(&mut self, place: &Place, inner_set: &Value) -> Res<Reg> {
        let (_, members) = Self::subset_members_any(&place.ty)?;
        let mut disallow = vec![!0u64; place.ty.slots()];
        for (i, member) in members.iter().enumerate() {
            if super::cmp_guard::checked_set_member(inner_set, member)? {
                disallow[i / 64] &= !(1u64 << (i % 64));
            }
        }
        self.bitset_disallow_check(place, &disallow)
    }

    pub fn bitset_cardinality(&mut self, place: &Place) -> Res<Sv> {
        let (_, members) = Self::subset_members_any(&place.ty)?;
        let words = place.ty.slots();
        let total = self.b.konst(0);
        if words <= UNROLL_LIMIT {
            for w in 0..words {
                let word = self.b.load(Self::bitset_static_word_addr(place, w));
                let pop = self.b.un(UnOp::Popcnt, word);
                let next = self.b.bin(BinOp::AddW, total, pop);
                self.b.assign(total, next);
            }
        } else {
            let var = self.b.reg();
            let lo = self.b.konst(0);
            let hi = self.b.konst(words as i64 - 1);
            let (ops, ()) = self.capture_into(|cx| {
                let addr = cx.bitset_word_addr(place, var);
                let word = cx.b.load(addr);
                let pop = cx.b.un(UnOp::Popcnt, word);
                let next = cx.b.bin(BinOp::AddW, total, pop);
                cx.b.assign(total, next);
                Ok(())
            })?;
            self.b.push(Op::ForRange {
                var,
                low: lo,
                high: hi,
                body: ops,
            });
        }
        Ok(Sv::Reg(total, FiniteType::int(0, members.len() as i32)))
    }

    pub fn bitset_enum_mode(
        &mut self,
        args: &[Nid],
        env: &Env,
        ty: &FiniteType,
        strict: bool,
    ) -> Res<Sv> {
        let (_, members) = Self::subset_members_any(ty)?;
        let dst = self.scratch_place(ty);
        self.zeroed(&dst, 0, ty.slots());
        self.with_scratch_scope(|cx| {
            let one = cx.b.konst(1);
            let mut elems = Vec::with_capacity(args.len());
            for &arg in args {
                elems.push(cx.with_lenient_set(false, |cx| cx.val(arg, env, None))?);
            }
            super::cmp_check::check_elems_comparable(&elems)?;
            for element in &elems {
                match cx.bit_of(element, &members)? {
                    Some(bit) if strict => {
                        if !cx.allows_soft() && !Self::sv_fits_members(element, &members)? {
                            return Err(
                                "set element may lie outside the typed universe".to_string()
                            );
                        }
                        cx.bitset_set_bit(&dst, bit)?
                    }
                    Some(bit) => cx.bitset_set_bit_if(&dst, bit, one)?,
                    None if strict => {
                        if !cx.allows_soft() {
                            return Err(
                                "set element may lie outside the typed universe".to_string()
                            );
                        }
                        cx.soft_violation(one);
                    }
                    None => {}
                }
            }
            Ok(())
        })?;
        Ok(Sv::Place(dst))
    }

    pub(super) fn bitset_iter_bits(
        &mut self,
        src: &Sv,
        body: impl FnOnce(&mut Self, Reg) -> Res<()>,
    ) -> Res<()> {
        match src {
            Sv::Place(place) if place.ty.slots() > 1 => {
                let words = place.ty.slots();
                let w = self.b.reg();
                let lo = self.b.konst(0);
                let hi = self.b.konst(words as i64 - 1);
                let (outer, ()) = self.capture_into(|cx| {
                    let addr = cx.bitset_word_addr(place, w);
                    let mask = cx.b.load(addr);
                    let lane = cx.b.reg();
                    let (inner, ()) = cx.capture_into(|cx| {
                        let six = cx.b.konst(6);
                        let base_bit = cx.b.bin(BinOp::Shl, w, six);
                        let bit = cx.b.bin(BinOp::AddW, base_bit, lane);
                        body(cx, bit)
                    })?;
                    cx.b.push(Op::ForBits {
                        var: lane,
                        mask,
                        body: inner,
                    });
                    Ok(())
                })?;
                self.b.push(Op::ForRange {
                    var: w,
                    low: lo,
                    high: hi,
                    body: outer,
                });
                Ok(())
            }
            other => {
                let (mask, _) = self.reg_of(other)?;
                let var = self.b.reg();
                let (ops, ()) = self.capture_into(|cx| body(cx, var))?;
                self.b.push(Op::ForBits {
                    var,
                    mask,
                    body: ops,
                });
                Ok(())
            }
        }
    }

    pub fn bitset_for_each(
        &mut self,
        place: &Place,
        ty: &FiniteType,
        body: impl FnOnce(&mut Self, Sv, Reg) -> Res<()>,
    ) -> Res<()> {
        let (elem, members) = Self::subset_members_any(ty)?;
        let words = ty.slots();
        let conv = bit_to_elem(&elem, &members);
        let const_table = if conv.is_none() && (elem.slots() > 1 || !scalar_kind(&elem)) {
            let mut packed = Vec::new();
            for member in members.iter() {
                packed.extend(encode_all(&elem, member)?);
            }
            Some(self.b.table(&packed))
        } else if conv.is_none() {
            return Err("a set whose elements have no register form".to_string());
        } else {
            None
        };
        let broke = self.b.konst(0);
        let w = self.b.reg();
        let lo = self.b.konst(0);
        let hi = self.b.konst(words as i64 - 1);
        let (outer, ()) = self.capture_into(|cx| {
            let addr = cx.bitset_word_addr(place, w);
            let mask = cx.b.load(addr);
            let lane = cx.b.reg();
            let (inner, ()) = cx.capture_into(|cx| {
                let six = cx.b.konst(6);
                let base_bit = cx.b.bin(BinOp::Shl, w, six);
                let bit = cx.b.bin(BinOp::AddW, base_bit, lane);
                let one = cx.b.konst(1);
                cx.b.assign(broke, one);
                let branch_ops = match (conv, const_table) {
                    (Some(conv), _) => {
                        let (ops, ()) = cx.capture_into(|cx| {
                            let value = match conv {
                                Conv::Id => bit,
                                other => cx.convert(bit, other),
                            };
                            body(cx, Sv::Reg(value, elem.clone()), bit)
                        })?;
                        ops
                    }
                    (None, Some(base)) => cx.with_scratch_scope(|cx| {
                        let elem_place = cx.scratch_place(&elem);
                        let (ops, ()) = cx.capture_into(|cx| {
                            let stride = elem.slots() as u32;
                            let src = Addr::indexed(Region::Const, base, bit, stride);
                            cx.b.copy(elem_place.addr(), src, stride);
                            body(cx, Sv::Place(elem_place.clone()), bit)
                        })?;
                        Ok(ops)
                    })?,
                    (None, None) => unreachable!(),
                };
                cx.b.push(Op::Branch { body: branch_ops });
                let zero = cx.b.konst(0);
                cx.b.assign(broke, zero);
                Ok(())
            })?;
            cx.b.push(Op::ForBits {
                var: lane,
                mask,
                body: inner,
            });
            cx.b.push(Op::Break { cond: broke });
            Ok(())
        })?;
        self.b.push(Op::ForRange {
            var: w,
            low: lo,
            high: hi,
            body: outer,
        });
        Ok(())
    }
}
