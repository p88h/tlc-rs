use tla_flat::{Addr, BinOp, Op, Reg, Region, UnOp};
use tla_layout::{FiniteType, Kind};

use super::bitset::UNROLL_LIMIT;
use super::convert::{const_words, members_equal};
use super::cx::Cx;
use super::elems::position_of;
use super::logic::type_of;
use super::value::{Place, Res, Sv};
use crate::opcode::*;

impl Cx<'_> {
    pub fn bitset_remap_into(&mut self, dst: &Place, src: &Sv, strict: bool) -> Res<()> {
        let (_, target) = Self::subset_members_any(&dst.ty)?;
        match src {
            Sv::Const(value) => {
                let (words, exact) = const_words(&target, value)?;
                if strict && !exact {
                    let always = self.b.konst(1);
                    self.soft_violation(always);
                }
                let base = self.b.table(&words);
                self.b.copy(
                    dst.addr(),
                    Addr::at(Region::Const, base),
                    words.len() as u32,
                );
                Ok(())
            }
            other => {
                let from =
                    type_of(other).ok_or_else(|| "internal: untyped subset source".to_string())?;
                let (_, source) = Self::subset_members_any(&from)?;
                if members_equal(&source, &target)? {
                    return match other {
                        Sv::Place(p) => {
                            self.b.copy(dst.addr(), p.addr(), dst.ty.slots() as u32);
                            Ok(())
                        }
                        Sv::Reg(r, _) => {
                            self.b.store(dst.addr(), *r);
                            Ok(())
                        }
                        Sv::Const(_) => unreachable!(),
                    };
                }
                let table: Vec<u64> = source
                    .iter()
                    .map(|v| position_of(&target, v))
                    .collect::<Res<Vec<u64>>>()?;
                let base = self.b.table(&table);
                self.zeroed(dst, 0, dst.ty.slots());
                let one = self.b.konst(1);
                self.bitset_iter_bits(other, |cx, bit| {
                    let mapped = cx.b.load(Addr::indexed(Region::Const, base, bit, 1));
                    if strict {
                        cx.bitset_set_bit(dst, mapped)
                    } else {
                        cx.bitset_set_bit_if(dst, mapped, one)
                    }
                })
            }
        }
    }

    pub fn bitset_remap_to_reg(&mut self, src: &Place, to: &FiniteType, strict: bool) -> Res<Reg> {
        let (_, source) = Self::subset_members_any(&src.ty)?;
        let (_, target) = Self::subset_members_any(to)?;
        let table: Vec<u64> = source
            .iter()
            .map(|v| position_of(&target, v))
            .collect::<Res<Vec<u64>>>()?;
        let base = self.b.table(&table);
        let out = self.b.konst(0);
        self.bitset_iter_bits(&Sv::Place(src.clone()), |cx, bit| {
            let mapped = cx.b.load(Addr::indexed(Region::Const, base, bit, 1));
            let next = if strict {
                cx.bit_set(out, mapped)
            } else {
                let zero = cx.b.konst(0);
                let limit = cx.b.konst(64);
                let non_neg = cx.b.bin(BinOp::Ge, mapped, zero);
                let below = cx.b.bin(BinOp::Lt, mapped, limit);
                let inside = cx.b.bin(BinOp::And, non_neg, below);
                let low = cx.b.konst(63);
                let safe = cx.b.bin(BinOp::And, mapped, low);
                let one = cx.b.konst(1);
                let shifted = cx.b.bin(BinOp::Shl, one, safe);
                let kept = cx.b.select(inside, shifted, zero);
                cx.b.bin(BinOp::Or, out, kept)
            };
            cx.b.assign(out, next);
            Ok(())
        })?;
        Ok(out)
    }

    pub fn try_bitset_reg_in(&mut self, sv: &Sv, ty: &FiniteType) -> Res<Option<Reg>> {
        let Sv::Place(place) = sv else {
            return Ok(None);
        };
        if !matches!(place.ty.kind(), Kind::Subset { .. })
            || place.ty.slots() <= 1
            || !matches!(ty.kind(), Kind::Subset { .. })
            || ty.slots() != 1
            || (!Self::subset_fits(&place.ty, ty) && !self.allows_soft())
        {
            return Ok(None);
        }
        self.bitset_remap_to_reg(place, ty, true).map(Some)
    }

    pub fn bitset_store(&mut self, dst: &Place, sv: &Sv) -> Res<()> {
        let from = type_of(sv).ok_or_else(|| "internal: untyped subset store".to_string())?;
        if !matches!(from.kind(), Kind::Subset { .. })
            || !matches!(dst.ty.kind(), Kind::Subset { .. })
        {
            return Err("a value of another type cannot fill a set place".to_string());
        }
        if !Self::subset_fits(&from, &dst.ty) && !self.allows_soft_store(dst) {
            return Err(format!("the value of type {from} does not fit {}", dst.ty));
        }
        if dst.ty.slots() == 1 {
            let reg = match sv {
                Sv::Place(p) if p.ty.slots() > 1 => self.bitset_remap_to_reg(p, &dst.ty, true)?,
                _ => self
                    .reg_in(sv, &dst.ty)?
                    .ok_or_else(|| "the value lies outside the target type".to_string())?,
            };
            self.b.store(dst.addr(), reg);
            return Ok(());
        }
        self.bitset_remap_into(dst, sv, true)
    }

    fn bitset_op_type(&self, opcode: i32, sa: &Sv, sb: &Sv) -> Res<FiniteType> {
        match (type_of(sa), type_of(sb)) {
            (Some(ta), Some(tb)) if ta.same_as(&tb) => Ok(ta),
            (Some(ta), Some(tb)) if opcode == OPCODE_CUP => {
                if Self::subset_fits(&ta, &tb) {
                    Ok(tb)
                } else if Self::subset_fits(&tb, &ta) {
                    Ok(ta)
                } else {
                    join_ty(None, &ta, &tb)
                }
            }
            (Some(ta), _) => Ok(ta),
            (None, Some(tb)) => Ok(tb),
            (None, None) => Err("a set operation between constants was not folded".to_string()),
        }
    }

    fn bitset_materialize(&mut self, sv: &Sv, ty: &FiniteType, strict: bool) -> Res<Place> {
        let (_, target) = Self::subset_members_any(ty)?;
        match sv {
            Sv::Const(value) => {
                let (words, exact) = const_words(&target, value)?;
                if strict && !exact {
                    return Err(
                        "a constant set holds elements outside the typed universe".to_string()
                    );
                }
                let base = self.b.table(&words);
                Ok(Place::new(Region::Const, base, ty.clone()))
            }
            Sv::Place(place) if place.ty.same_as(ty) => Ok(place.clone()),
            other => {
                let tmp = self.scratch_place(ty);
                self.bitset_remap_into(&tmp, other, strict)?;
                Ok(tmp)
            }
        }
    }

    pub fn bitset_op(&mut self, opcode: i32, sa: &Sv, sb: &Sv) -> Res<Sv> {
        let ty = self.bitset_op_type(opcode, sa, sb)?;
        let dst = self.scratch_place(&ty);
        let strict_a = opcode != OPCODE_CAP;
        let strict_b = opcode == OPCODE_CUP;
        self.with_scratch_scope(|cx| {
            let pa = cx.bitset_materialize(sa, &ty, strict_a)?;
            let pb = cx.bitset_materialize(sb, &ty, strict_b)?;
            let words = ty.slots();
            let emit_word = |cx: &mut Self, a: Reg, b: Reg| -> Reg {
                match opcode {
                    OPCODE_CUP => cx.b.bin(BinOp::Or, a, b),
                    OPCODE_CAP => cx.b.bin(BinOp::And, a, b),
                    _ => {
                        let inv = cx.b.un(UnOp::BitNot, b);
                        cx.b.bin(BinOp::And, a, inv)
                    }
                }
            };
            if words <= UNROLL_LIMIT {
                for w in 0..words {
                    let a = cx.b.load(Self::bitset_static_word_addr(&pa, w));
                    let b = cx.b.load(Self::bitset_static_word_addr(&pb, w));
                    let out = emit_word(cx, a, b);
                    cx.b.store(Self::bitset_static_word_addr(&dst, w), out);
                }
            } else {
                let var = cx.b.reg();
                let lo = cx.b.konst(0);
                let hi = cx.b.konst(words as i64 - 1);
                let (ops, ()) = cx.capture_into(|cx| {
                    let aa = cx.bitset_word_addr(&pa, var);
                    let ab = cx.bitset_word_addr(&pb, var);
                    let ad = cx.bitset_word_addr(&dst, var);
                    let (a, b) = (cx.b.load(aa), cx.b.load(ab));
                    let out = emit_word(cx, a, b);
                    cx.b.store(ad, out);
                    Ok(())
                })?;
                cx.b.push(Op::ForRange {
                    var,
                    low: lo,
                    high: hi,
                    body: ops,
                });
            }
            Ok(())
        })?;
        if ty.slots() == 1 {
            Ok(Sv::Reg(self.b.load(dst.addr()), ty))
        } else {
            Ok(Sv::Place(dst))
        }
    }

    fn bitset_diff_zero(&mut self, pa: &Place, pb: &Place, words: usize) -> Res<Reg> {
        let spill = self.b.konst(0);
        if words <= UNROLL_LIMIT {
            for w in 0..words {
                let wa = self.b.load(Self::bitset_static_word_addr(pa, w));
                let wb = self.b.load(Self::bitset_static_word_addr(pb, w));
                let inv = self.b.un(UnOp::BitNot, wb);
                let hit = self.b.bin(BinOp::And, wa, inv);
                let merged = self.b.bin(BinOp::Or, spill, hit);
                self.b.assign(spill, merged);
            }
        } else {
            let var = self.b.reg();
            let lo = self.b.konst(0);
            let hi = self.b.konst(words as i64 - 1);
            let (ops, ()) = self.capture_into(|cx| {
                let aa = cx.bitset_word_addr(pa, var);
                let ab = cx.bitset_word_addr(pb, var);
                let wa = cx.b.load(aa);
                let wb = cx.b.load(ab);
                let inv = cx.b.un(UnOp::BitNot, wb);
                let hit = cx.b.bin(BinOp::And, wa, inv);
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

    pub fn bitset_subseteq(&mut self, sa: &Sv, sb: &Sv) -> Res<Reg> {
        match (sa, sb) {
            (Sv::Const(a), Sv::Const(b)) => {
                let elems = tla_layout::enumerate(a).map_err(|e| e.to_string())?;
                for elem in &elems {
                    if !super::cmp_guard::checked_set_member(b, elem)? {
                        return Ok(self.b.konst(0));
                    }
                }
                Ok(self.b.konst(1))
            }
            (Sv::Const(a), other) => {
                let tb = type_of(other).ok_or_else(|| "internal: untyped rhs".to_string())?;
                let (_, members_b) = Self::subset_members_any(&tb)?;
                let (words_a, exact) = const_words(&members_b, a)?;
                if !exact {
                    return Ok(self.b.konst(0));
                }
                self.with_scratch_scope(|cx| {
                    let base = cx.b.table(&words_a);
                    let pa = Place::new(Region::Const, base, tb.clone());
                    let pb = cx.bitset_materialize(other, &tb, false)?;
                    cx.bitset_diff_zero(&pa, &pb, tb.slots())
                })
            }
            (other, Sv::Const(b)) => {
                let ta = type_of(other).ok_or_else(|| "internal: untyped lhs".to_string())?;
                let (_, members_a) = Self::subset_members_any(&ta)?;
                let mut disallow = vec![!0u64; ta.slots()];
                for (i, member) in members_a.iter().enumerate() {
                    if super::cmp_guard::checked_set_member(b, member)? {
                        disallow[i / 64] &= !(1u64 << (i % 64));
                    }
                }
                self.with_scratch_scope(|cx| {
                    let pa = cx.bitset_materialize(other, &ta, false)?;
                    cx.bitset_disallow_check(&pa, &disallow)
                })
            }
            (other_a, other_b) => {
                let ta = type_of(other_a).ok_or_else(|| "internal: untyped lhs".to_string())?;
                let tb = type_of(other_b).ok_or_else(|| "internal: untyped rhs".to_string())?;
                let (_, members_a) = Self::subset_members_any(&ta)?;
                let (_, members_b) = Self::subset_members_any(&tb)?;
                if members_equal(&members_a, &members_b)? {
                    return self.with_scratch_scope(|cx| {
                        let pa = cx.bitset_materialize(other_a, &ta, false)?;
                        let pb = cx.bitset_materialize(other_b, &ta, false)?;
                        cx.bitset_diff_zero(&pa, &pb, ta.slots())
                    });
                }
                self.bitset_subseteq_cross(other_a, other_b, &members_a, &members_b)
            }
        }
    }

    fn bitset_subseteq_cross(
        &mut self,
        other_a: &Sv,
        other_b: &Sv,
        members_a: &[tla_value::Value],
        members_b: &[tla_value::Value],
    ) -> Res<Reg> {
        let table: Vec<u64> = members_a
            .iter()
            .map(|v| position_of(members_b, v))
            .collect::<Res<Vec<u64>>>()?;
        let base = self.b.table(&table);
        let ok = self.b.konst(1);
        let broke = self.b.konst(0);
        let check_bit = |cx: &mut Self, bit: Reg, set_broke: bool| -> Res<()> {
            let mapped = cx.b.load(Addr::indexed(Region::Const, base, bit, 1));
            let hit = match other_b {
                Sv::Place(pb) if pb.ty.slots() > 1 => cx.bitset_test_bit(pb, mapped)?,
                _ => {
                    let (mb, _) = cx.reg_of(other_b)?;
                    cx.bit_test(mb, mapped)
                }
            };
            let next = cx.b.bin(BinOp::And, ok, hit);
            cx.b.assign(ok, next);
            let miss = cx.b.un(UnOp::Not, ok);
            if set_broke {
                cx.b.assign(broke, miss);
            }
            cx.b.push(Op::Break { cond: miss });
            Ok(())
        };
        match other_a {
            Sv::Place(pa) if pa.ty.slots() > 1 => {
                let w = self.b.reg();
                let lo = self.b.konst(0);
                let hi = self.b.konst(pa.ty.slots() as i64 - 1);
                let (outer, ()) = self.capture_into(|cx| {
                    let addr = cx.bitset_word_addr(pa, w);
                    let mask = cx.b.load(addr);
                    let lane = cx.b.reg();
                    let (inner, ()) = cx.capture_into(|cx| {
                        let six = cx.b.konst(6);
                        let base_bit = cx.b.bin(BinOp::Shl, w, six);
                        let bit = cx.b.bin(BinOp::AddW, base_bit, lane);
                        check_bit(cx, bit, true)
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
            }
            _ => {
                let (ma, _) = self.reg_of(other_a)?;
                let bit = self.b.reg();
                let (ops, ()) = self.capture_into(|cx| check_bit(cx, bit, false))?;
                self.b.push(Op::ForBits {
                    var: bit,
                    mask: ma,
                    body: ops,
                });
            }
        }
        Ok(ok)
    }

    pub fn bitset_eq(&mut self, sa: &Sv, sb: &Sv, negate: bool) -> Res<Reg> {
        let ab = self.bitset_subseteq(sa, sb)?;
        let ba = self.bitset_subseteq(sb, sa)?;
        let eq = self.b.bin(BinOp::And, ab, ba);
        Ok(if negate { self.b.un(UnOp::Not, eq) } else { eq })
    }
}

pub(super) fn join_ty(
    want: Option<&FiniteType>,
    left: &FiniteType,
    right: &FiniteType,
) -> Res<FiniteType> {
    if matches!(left.kind(), Kind::Subset { members, .. } if members.is_empty())
        && matches!(right.kind(), Kind::Subset { members, .. } if members.is_empty())
    {
        if let Some(w) = want {
            if matches!(w.kind(), Kind::Subset { .. }) && w.slots() >= 1 {
                return Ok(w.clone());
            }
        }
        return Ok(left.clone());
    }
    if left.same_as(right) {
        super::cmp_guard::validate_type_self_comparable(left)?;
        return Ok(left.clone());
    }
    if let (Kind::Subset { members: a, .. }, Kind::Subset { members: b, .. }) =
        (left.kind(), right.kind())
    {
        super::cmp_check::types_comparable(left, right)?;
        let mut merged = a.as_ref().clone();
        merged.extend(b.iter().cloned());
        let merged = tla_layout::enumerate(&tla_value::Value::set(merged, false))
            .map_err(|error| error.to_string())?;
        if merged.is_empty() {
            return Ok(left.clone());
        }
        if merged.len() <= super::convert::MAX_COMPREHENSION_BITS {
            let elem = super::cmp_guard::checked_from_values(&merged)?;
            return FiniteType::subset(elem, merged).map_err(|error| error.to_string());
        }
        if let Some(w) = want {
            if matches!(w.kind(), Kind::Subset { .. })
                && Cx::subset_fits(left, w)
                && Cx::subset_fits(right, w)
            {
                return Ok(w.clone());
            }
        }
        return Err("a set union exceeds the supported bitset limit".to_string());
    }
    let allow_want = |w: &FiniteType| -> bool {
        matches!(w.kind(), Kind::Union(_))
            || (left.slots() == 1
                && right.slots() == 1
                && matches!(w.kind(), Kind::Enum(_))
                && super::convert::plan(left, w).is_some()
                && super::convert::plan(right, w).is_some()
                && super::cmp_check::types_comparable(left, right).is_ok()
                && super::cmp_check::types_comparable(w, w).is_ok())
    };
    if left.slots() == 1 && right.slots() == 1 {
        match (left.kind(), right.kind()) {
            (Kind::Int { low: a, high: b }, Kind::Int { low: c, high: d }) => {
                return Ok(FiniteType::int(*a.min(c), *b.max(d)));
            }
            (Kind::Enum(x), Kind::Enum(y)) => {
                super::cmp_check::types_comparable(left, right)?;
                let mut elems = x.elems().to_vec();
                elems.extend(y.elems().iter().cloned());
                let universe =
                    tla_layout::Universe::new(elems).map_err(|error| error.to_string())?;
                return Ok(FiniteType::enumeration(universe));
            }
            _ => {}
        }
    }
    if let Some(w) = want {
        if allow_want(w) {
            return Ok(w.clone());
        }
    }
    Err(format!(
        "cannot join incompatible branch types {left} and {right}"
    ))
}
