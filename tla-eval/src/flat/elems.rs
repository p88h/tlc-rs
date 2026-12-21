use tla_flat::{Addr, BinOp, Reg, Region};
use tla_layout::{FiniteType, Kind};
use tla_value::Value;

use super::convert::{int_lookup, ABSENT};
use super::cx::{Cx, Index};
use super::value::{Place, Res, Sv};

const MAX_KEYS: usize = 65536;

struct Leaf {
    at: usize,
    radix: usize,
    low: i64,
}

fn leaves(ty: &FiniteType, at: usize, out: &mut Vec<Leaf>) -> Res<()> {
    match ty.kind() {
        Kind::Bool => out.push(Leaf {
            at,
            radix: 2,
            low: 0,
        }),
        Kind::Int { low, high } => out.push(Leaf {
            at,
            radix: (i64::from(*high) - i64::from(*low) + 1) as usize,
            low: i64::from(*low),
        }),
        Kind::Enum(universe) => out.push(Leaf {
            at,
            radix: universe.len(),
            low: 0,
        }),
        Kind::Record(fields) => {
            let mut cursor = at;
            for field in fields {
                leaves(&field.ty, cursor, out)?;
                cursor += field.ty.slots();
            }
        }
        Kind::Tuple(elems) => {
            let mut cursor = at;
            for elem in elems {
                leaves(elem, cursor, out)?;
                cursor += elem.slots();
            }
        }
        _ => return Err("an element whose type has no key form".to_string()),
    }
    Ok(())
}

pub(super) fn position_of(members: &[Value], value: &Value) -> Res<u64> {
    for (at, member) in members.iter().enumerate() {
        super::cmp_check::values_comparable(member, value)?;
        if member.equals(value).map_err(|e| e.message.clone())? {
            return Ok(at as u64);
        }
    }
    Ok(ABSENT)
}

impl Cx<'_> {
    pub fn soft_violation(&mut self, cond: Reg) {
        if self.allows_soft() {
            if let Some(&flag) = self.flags.last() {
                let marked = self.b.bin(BinOp::Or, flag, cond);
                self.b.assign(flag, marked);
                if let Some(var_flag) = self.active_var.and_then(|i| self.var_flags[i]) {
                    let vmarked = self.b.bin(BinOp::Or, var_flag, cond);
                    self.b.assign(var_flag, vmarked);
                }
                return;
            }
        }
        self.b
            .trap_if(cond, "an element outside the typed universe");
    }

    pub fn subset_fits(from: &FiniteType, to: &FiniteType) -> bool {
        let (Ok((_, source)), Ok((_, target))) =
            (Self::subset_members_any(from), Self::subset_members_any(to))
        else {
            return false;
        };
        source.iter().all(|member| {
            target.iter().any(|t| {
                super::cmp_check::values_comparable(t, member).is_ok()
                    && matches!(t.equals(member), Ok(true))
            })
        })
    }

    pub fn remap_mask(&mut self, mask: Reg, from: &FiniteType, to: &FiniteType) -> Res<Reg> {
        let (_, source) = Self::subset_members(from)?;
        let (_, target) = Self::subset_members(to)?;
        let words: Vec<u64> = source
            .iter()
            .map(|value| position_of(&target, value))
            .collect::<Res<Vec<u64>>>()?;
        let base = self.b.table(&words);
        let out = self.b.reg();
        self.b.push(tla_flat::Op::Const { dst: out, value: 0 });
        let var = self.b.reg();
        let (ops, ()) = self.capture_into(|cx| {
            let bit = cx.b.load(Addr::indexed(Region::Const, base, var, 1));
            let next = cx.bit_set(out, bit);
            cx.b.assign(out, next);
            Ok(())
        })?;
        self.b.push(tla_flat::Op::ForBits {
            var,
            mask,
            body: ops,
        });
        Ok(out)
    }

    pub fn bit_of(&mut self, sx: &Sv, members: &[Value]) -> Res<Option<Reg>> {
        match sx {
            Sv::Const(value) => {
                let at = position_of(members, value)?;
                Ok((at != ABSENT).then(|| self.b.konst(at as i64)))
            }
            Sv::Place(place) if place.ty.slots() > 1 || !super::cx::scalar_kind(&place.ty) => {
                self.composite_bit(place, members)
            }
            other => {
                let (reg, ty) = self.reg_of(other)?;
                let (index, words) = match ty.kind() {
                    Kind::Enum(universe) => (
                        reg,
                        universe
                            .elems()
                            .iter()
                            .map(|value| position_of(members, value))
                            .collect::<Res<Vec<u64>>>()?,
                    ),
                    Kind::Bool => {
                        let mut words = Vec::with_capacity(2);
                        for flag in [false, true] {
                            words.push(position_of(members, &Value::Bool(flag))?);
                        }
                        (reg, words)
                    }
                    Kind::Int { low, high } => {
                        let mut failure: Option<String> = None;
                        let Some(conv) = int_lookup(*low, *high, |number| {
                            Some(match position_of(members, &Value::Int(number)) {
                                Ok(at) => at,
                                Err(error) => {
                                    failure = Some(error);
                                    ABSENT
                                }
                            })
                        }) else {
                            return Err("an integer element over a range too wide".to_string());
                        };
                        if let Some(reason) = failure {
                            return Err(reason);
                        }
                        let super::convert::Conv::Shifted(low, words) = conv else {
                            return Err("an integer element without a table".to_string());
                        };
                        let shift = self.b.konst(-low);
                        (self.b.bin(BinOp::AddW, reg, shift), words)
                    }
                    _ => {
                        return Err("an element whose type does not map to the set bits".to_string())
                    }
                };
                let base = self.b.table(&words);
                Ok(Some(self.b.load(Addr::indexed(
                    Region::Const,
                    base,
                    index,
                    1,
                ))))
            }
        }
    }

    fn composite_bit(&mut self, place: &Place, members: &[Value]) -> Res<Option<Reg>> {
        let mut failure: Option<String> = None;
        let reg = self.place_lookup(
            place,
            ABSENT,
            &mut |value| match position_of(members, value) {
                Ok(at) => at,
                Err(error) => {
                    failure = Some(error);
                    ABSENT
                }
            },
        )?;
        match failure {
            Some(reason) => Err(reason),
            None => Ok(Some(reg)),
        }
    }

    pub fn composite_in(&mut self, place: &Place, set: &Value) -> Res<Reg> {
        let mut failure: Option<String> = None;
        let reg =
            self.place_lookup(
                place,
                0,
                &mut |value| match super::cmp_guard::checked_set_member(set, value) {
                    Ok(hit) => u64::from(hit),
                    Err(error) => {
                        failure = Some(error);
                        0
                    }
                },
            )?;
        match failure {
            Some(reason) => Err(reason),
            None => Ok(reg),
        }
    }

    fn place_lookup(
        &mut self,
        place: &Place,
        default_word: u64,
        word_of: &mut impl FnMut(&Value) -> u64,
    ) -> Res<Reg> {
        if let Kind::Union(variants) = place.ty.kind() {
            let tag = self.b.load(place.addr());
            let out = self.b.konst(default_word as i64);
            for (at, variant) in variants.iter().enumerate() {
                let payload = self.place_at(place, Index::Static(1), 1, variant.clone());
                let ops = self.with_scratch_scope(|cx| {
                    let (ops, ()) = cx.capture_into(|cx| {
                        let got = cx.place_lookup(&payload, default_word, word_of)?;
                        cx.b.assign(out, got);
                        Ok(())
                    })?;
                    Ok(ops)
                })?;
                let want = self.b.konst(at as i64);
                let hit = self.b.bin(BinOp::Eq, tag, want);
                self.push_if(hit, ops, Vec::new());
            }
            return Ok(out);
        }
        if place.ty.slots() == 1 && !matches!(place.ty.kind(), Kind::Record(_) | Kind::Tuple(_)) {
            let reg = self.b.load(place.addr());
            let (index, words) = match place.ty.kind() {
                Kind::Bool => (
                    reg,
                    [false, true]
                        .iter()
                        .map(|flag| word_of(&Value::Bool(*flag)))
                        .collect::<Vec<u64>>(),
                ),
                Kind::Enum(universe) => (
                    reg,
                    universe
                        .elems()
                        .iter()
                        .map(&mut *word_of)
                        .collect::<Vec<u64>>(),
                ),
                Kind::Int { low, high } if i64::from(*high) - i64::from(*low) < MAX_KEYS as i64 => {
                    let words: Vec<u64> = (*low..=*high).map(|n| word_of(&Value::Int(n))).collect();
                    let shift = self.b.konst(-i64::from(*low));
                    (self.b.bin(BinOp::AddW, reg, shift), words)
                }
                _ => return Err("an element whose type has no key form".to_string()),
            };
            let base = self.b.table(&words);
            return Ok(self.b.load(Addr::indexed(Region::Const, base, index, 1)));
        }
        self.composite_lookup(place, word_of)
    }

    fn composite_lookup(
        &mut self,
        place: &Place,
        word_of: &mut impl FnMut(&Value) -> u64,
    ) -> Res<Reg> {
        let mut parts = Vec::new();
        leaves(&place.ty, 0, &mut parts)?;
        let mut total = 1usize;
        for leaf in &parts {
            total = total
                .checked_mul(leaf.radix)
                .filter(|&size| size <= MAX_KEYS)
                .ok_or_else(|| "an element type with too many combinations".to_string())?;
        }
        let mut words = Vec::with_capacity(total);
        let mut slots = vec![0u64; place.ty.slots()];
        for key in 0..total {
            let mut rest = key;
            for leaf in parts.iter().rev() {
                slots[leaf.at] = ((rest % leaf.radix) as i64 + leaf.low) as u64;
                rest /= leaf.radix;
            }
            let value = place.ty.decode(&slots).map_err(|e| e.to_string())?;
            words.push(word_of(&value));
        }
        let mut acc = self.b.konst(0);
        for leaf in &parts {
            let word = self.b.load(Addr {
                region: place.region,
                base: place.base + leaf.at as u32,
                index: place.offset.map(|reg| (reg, 1)),
            });
            let shift = self.b.konst(-leaf.low);
            let digit = self.b.bin(BinOp::AddW, word, shift);
            let radix = self.b.konst(leaf.radix as i64);
            let scaled = self.b.bin(BinOp::MulW, acc, radix);
            acc = self.b.bin(BinOp::AddW, scaled, digit);
        }
        let base = self.b.table(&words);
        Ok(self.b.load(Addr::indexed(Region::Const, base, acc, 1)))
    }

    pub fn bit_set_mode(&mut self, mask: Reg, bit: Reg, strict: bool) -> Reg {
        let zero = self.b.konst(0);
        let limit = self.b.konst(64);
        let non_neg = self.b.bin(BinOp::Ge, bit, zero);
        let below = self.b.bin(BinOp::Lt, bit, limit);
        let inside = self.b.bin(BinOp::And, non_neg, below);
        if strict {
            let absent = self.b.un(tla_flat::UnOp::Not, inside);
            self.soft_violation(absent);
        }
        let low = self.b.konst(63);
        let safe = self.b.bin(BinOp::And, bit, low);
        let one = self.b.konst(1);
        let word = self.b.bin(BinOp::Shl, one, safe);
        let kept = self.b.reg();
        self.b.push(tla_flat::Op::Select {
            dst: kept,
            cond: inside,
            then: word,
            els: zero,
        });
        self.b.bin(BinOp::Or, mask, kept)
    }

    pub fn bit_set(&mut self, mask: Reg, bit: Reg) -> Reg {
        self.bit_set_mode(mask, bit, true)
    }

    pub fn bit_test(&mut self, mask: Reg, bit: Reg) -> Reg {
        let zero = self.b.konst(0);
        let limit = self.b.konst(64);
        let non_neg = self.b.bin(BinOp::Ge, bit, zero);
        let below = self.b.bin(BinOp::Lt, bit, limit);
        let inside = self.b.bin(BinOp::And, non_neg, below);
        let low = self.b.konst(63);
        let safe = self.b.bin(BinOp::And, bit, low);
        let shifted = self.b.bin(BinOp::Shr, mask, safe);
        let one = self.b.konst(1);
        let single = self.b.bin(BinOp::And, shifted, one);
        self.b.bin(BinOp::And, single, inside)
    }
}
