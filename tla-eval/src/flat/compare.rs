use tla_flat::{Addr, BinOp, Op, Region, UnOp};

use super::convert::encode_opt;
use super::cx::Cx;
use super::unions::variants_of;
use super::value::{Place, Res, Sv};

impl Cx<'_> {
    pub fn composite_eq(&mut self, sa: &Sv, sb: &Sv, negate: bool) -> Res<Option<tla_flat::Reg>> {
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
        let right = match other {
            Sv::Const(value) => match encode_opt(&left.ty, value)? {
                Some(words) => {
                    let base = self.b.table(&words);
                    Place::new(Region::Const, base, left.ty.clone())
                }
                None => {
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

    fn slot_by(&mut self, place: &Place, var: tla_flat::Reg) -> Addr {
        let index = match place.offset {
            Some(offset) => self.b.bin(BinOp::AddW, offset, var),
            None => var,
        };
        Addr::indexed(place.region, place.base, index, 1)
    }
}
