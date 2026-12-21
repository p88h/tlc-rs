use tla_flat::{Addr, BinOp, Op, Region, UnOp};

use super::cmp_check::const_comparable;
use super::convert::encode_opt;
use super::cx::Cx;
use super::seqs::seq_shape;
use super::unions::variants_of;
use super::value::{Place, Res, Sv};

impl Cx<'_> {
    pub fn composite_eq(&mut self, sa: &Sv, sb: &Sv, negate: bool) -> Res<Option<tla_flat::Reg>> {
        self.with_scratch_scope(|cx| cx.composite_eq_inner(sa, sb, negate))
    }

    fn composite_eq_inner(&mut self, sa: &Sv, sb: &Sv, negate: bool) -> Res<Option<tla_flat::Reg>> {
        let union = |sv: &Sv| matches!(sv, Sv::Place(p) if variants_of(&p.ty).is_some());
        let (sa, sb) = if union(sb) && !union(sa) {
            (sb, sa)
        } else {
            (sa, sb)
        };
        let (left, other) = match (sa, sb) {
            (Sv::Place(a), b) if a.ty.slots() > 1 => (a, b),
            (a, Sv::Place(b)) if b.ty.slots() > 1 => (b, a),
            _ => return Ok(None),
        };
        if let Sv::Place(right) = other {
            if matches!(left.ty.kind(), tla_layout::Kind::Subset { .. })
                && matches!(right.ty.kind(), tla_layout::Kind::Subset { .. })
                && !left.ty.same_as(&right.ty)
            {
                return Ok(Some(self.bitset_eq(sa, sb, negate)?));
            }
            if let (Some((le, lc)), Some((re, rc))) = (seq_shape(&left.ty), seq_shape(&right.ty)) {
                if le.same_as(&re) && lc != rc {
                    super::cmp_guard::check_nested_unions_comparable(&le)?;
                    return Ok(Some(self.seq_eq_cross(left, right, le.slots(), negate)?));
                }
            }
        }
        if let Sv::Reg(_, right_ty) = other {
            if matches!(left.ty.kind(), tla_layout::Kind::Subset { .. })
                && matches!(right_ty.kind(), tla_layout::Kind::Subset { .. })
            {
                return Ok(Some(self.bitset_eq(sa, sb, negate)?));
            }
        }
        let right = match other {
            Sv::Const(value) => match encode_opt(&left.ty, value)? {
                Some(words) => {
                    let base = self.b.table(&words);
                    Place::new(Region::Const, base, left.ty.clone())
                }
                None => {
                    const_comparable(&left.ty, value)?;
                    let outcome = self.b.konst(i64::from(negate));
                    return Ok(Some(outcome));
                }
            },
            Sv::Place(place) if place.ty.same_as(&left.ty) => place.clone(),
            Sv::Reg(..) | Sv::Place(_) if variants_of(&left.ty).is_some() => {
                let tmp = self.scratch_place(&left.ty);
                self.store_union(&tmp, other)?;
                tmp
            }
            _ => return Err("a comparison between composite values of unrelated types".to_string()),
        };
        self.guard_union_eq(left, other)?;
        let differs = self.b.konst(0);
        let (var, low) = (self.b.reg(), self.b.konst(0));
        let high = self.b.konst(left.ty.slots() as i64 - 1);
        let (body, ()) = self.capture_into(|cx| {
            let a = cx.slot_by(left, var);
            let b = cx.slot_by(&right, var);
            let (x, y) = (cx.b.load(a), cx.b.load(b));
            let unequal = cx.b.bin(BinOp::Ne, x, y);
            let merged = cx.b.bin(BinOp::Or, differs, unequal);
            cx.b.assign(differs, merged);
            Ok(())
        })?;
        self.b.push(Op::ForRange {
            var,
            low,
            high,
            body,
        });
        Ok(Some(if negate {
            differs
        } else {
            self.b.un(UnOp::Not, differs)
        }))
    }

    fn seq_eq_cross(
        &mut self,
        left: &Place,
        right: &Place,
        width: usize,
        negate: bool,
    ) -> Res<tla_flat::Reg> {
        let l_len = self.b.load(left.addr());
        let r_len = self.b.load(right.addr());
        let differs = self.b.bin(BinOp::Ne, l_len, r_len);
        let same_len = self.b.un(UnOp::Not, differs);
        let (body, ()) = self.capture_into(|cx| {
            let var = cx.b.reg();
            let lo = cx.b.konst(1);
            let count = cx.b.konst(width as i64);
            let span = cx.b.bin(BinOp::MulW, l_len, count);
            let (inner, ()) = cx.capture_into(|cx| {
                let a = cx.slot_by(left, var);
                let b = cx.slot_by(right, var);
                let (x, y) = (cx.b.load(a), cx.b.load(b));
                let unequal = cx.b.bin(BinOp::Ne, x, y);
                let merged = cx.b.bin(BinOp::Or, differs, unequal);
                cx.b.assign(differs, merged);
                Ok(())
            })?;
            cx.b.push(Op::ForRange {
                var,
                low: lo,
                high: span,
                body: inner,
            });
            Ok(())
        })?;
        self.push_if(same_len, body, Vec::new());
        Ok(if negate {
            differs
        } else {
            self.b.un(UnOp::Not, differs)
        })
    }

    fn guard_union_eq(&mut self, left: &Place, other: &Sv) -> Res<()> {
        let Some(variants) = variants_of(&left.ty) else {
            return super::cmp_guard::check_nested_unions_comparable(&left.ty);
        };
        for variant in variants {
            super::cmp_guard::check_nested_unions_comparable(variant)?;
        }
        let left_tag = self.b.load(left.addr());
        match other {
            Sv::Const(value) => {
                for (tag, variant) in variants.iter().enumerate() {
                    if const_comparable(variant, value).is_err() {
                        if !super::cmp_guard::guaranteed_incomparable_const(variant, value) {
                            return Err(
                                "incomparable or cross-form union comparison is not compiled"
                                    .to_string(),
                            );
                        }
                        let expected = self.b.konst(tag as i64);
                        let bad = self.b.bin(BinOp::Eq, left_tag, expected);
                        self.b.trap_if(bad, "incomparable union comparison");
                    }
                }
            }
            Sv::Place(place) if place.ty.same_as(&left.ty) => {
                let right_tag = self.b.load(place.addr());
                for (i, va) in variants.iter().enumerate() {
                    for (j, vb) in variants.iter().enumerate() {
                        if i != j && super::cmp_check::types_comparable(va, vb).is_err() {
                            if !super::cmp_guard::guaranteed_incomparable_types(va, vb) {
                                return Err(
                                    "incomparable or cross-form union comparison is not compiled"
                                        .to_string(),
                                );
                            }
                            let ti = self.b.konst(i as i64);
                            let tj = self.b.konst(j as i64);
                            let li = self.b.bin(BinOp::Eq, left_tag, ti);
                            let rj = self.b.bin(BinOp::Eq, right_tag, tj);
                            let bad = self.b.bin(BinOp::And, li, rj);
                            self.b.trap_if(bad, "incomparable union comparison");
                        }
                    }
                }
            }
            Sv::Reg(_, other_ty) | Sv::Place(Place { ty: other_ty, .. }) => {
                for (tag, variant) in variants.iter().enumerate() {
                    if super::cmp_check::types_comparable(variant, other_ty).is_err() {
                        if !super::cmp_guard::guaranteed_incomparable_types(variant, other_ty) {
                            return Err(
                                "incomparable or cross-form union comparison is not compiled"
                                    .to_string(),
                            );
                        }
                        let expected = self.b.konst(tag as i64);
                        let bad = self.b.bin(BinOp::Eq, left_tag, expected);
                        self.b.trap_if(bad, "incomparable union comparison");
                    }
                }
            }
        }
        Ok(())
    }

    fn slot_by(&mut self, place: &Place, var: tla_flat::Reg) -> Addr {
        let index = match place.offset {
            Some(offset) => self.b.bin(BinOp::AddW, offset, var),
            None => var,
        };
        Addr::indexed(place.region, place.base, index, 1)
    }
}
