use tla_flat::{BinOp, Op};
use tla_layout::{FiniteType, Kind};
use tla_sema::graph::Nid;
use tla_value::Value;

use super::convert::MAX_COMPREHENSION_BITS;
use super::cx::{scalar_kind, Cx};
use super::loops::Bound;
use super::value::{Env, Res, Sv};

impl Cx<'_> {
    fn set_type(bound: &Bound) -> Res<Option<FiniteType>> {
        let (elem, members): (FiniteType, Vec<Value>) = match bound {
            Bound::Empty => return Ok(None),
            Bound::Range { low, high } => {
                if i64::from(*high) - i64::from(*low) >= MAX_COMPREHENSION_BITS as i64 {
                    return Err("a set that exceeds the supported comprehension limit".to_string());
                }
                (
                    FiniteType::int(*low, *high),
                    (*low..=*high).map(Value::Int).collect(),
                )
            }
            Bound::Values { ty, count, members } => {
                if *count > MAX_COMPREHENSION_BITS {
                    return Err("a set that exceeds the supported comprehension limit".to_string());
                }
                (ty.clone(), members.clone())
            }
            Bound::Table { members } => {
                if members.len() > MAX_COMPREHENSION_BITS {
                    return Err("a set that exceeds the supported comprehension limit".to_string());
                }
                let ty = super::cmp_guard::checked_from_values(members)?;
                (ty, members.clone())
            }
            Bound::Bits { ty, .. } | Bound::WordBits { ty, .. } => return Ok(Some(ty.clone())),
        };
        FiniteType::subset(elem, members)
            .map(Some)
            .map_err(|error| error.to_string())
    }

    fn single(&self, node: Nid) -> Res<(Nid, Nid, Nid)> {
        let (pairs, body) = self.bound_pairs(node)?;
        match pairs[..] {
            [(sym, range)] => Ok((sym, range, body)),
            _ => Err("a set comprehension over several bound symbols".to_string()),
        }
    }

    pub fn set_filter(&mut self, node: Nid, env: &Env) -> Res<Sv> {
        let (sym, range, body) = self.single(node)?;
        let bound = self.bound_of_mode(range, env, true)?;
        let Some(ty) = Self::set_type(&bound)? else {
            return Ok(Sv::Const(Value::set(Vec::new(), true)));
        };
        if ty.slots() > 1 {
            let dst = self.scratch_place(&ty);
            self.zeroed(&dst, 0, ty.slots());
            self.looped(&bound, sym, env, |cx, inner, bit| {
                let keep = cx.boolean(body, inner)?;
                cx.bitset_set_bit_if(&dst, bit, keep)
            })?;
            return Ok(Sv::Place(dst));
        }
        let out = self.b.konst(0);
        self.looped(&bound, sym, env, |cx, inner, bit| {
            let keep = cx.boolean(body, inner)?;
            let one = cx.b.konst(1);
            let word = cx.b.bin(BinOp::Shl, one, bit);
            let zero = cx.b.konst(0);
            let chosen = cx.b.reg();
            cx.b.push(Op::Select {
                dst: chosen,
                cond: keep,
                then: word,
                els: zero,
            });
            let merged = cx.b.bin(BinOp::Or, out, chosen);
            cx.b.assign(out, merged);
            Ok(())
        })?;
        Ok(Sv::Reg(out, ty))
    }

    pub fn set_map(&mut self, node: Nid, env: &Env, want: Option<&FiniteType>) -> Res<Sv> {
        let lenient = self.lenient_set;
        let strict = !lenient;
        let (sym, range, body) = self.single(node)?;
        let bound = self.with_lenient_set(false, |cx| cx.bound_of(range, env))?;
        let natural;
        let ty = if lenient {
            match want {
                Some(ty) if matches!(ty.kind(), Kind::Subset { .. }) => ty,
                _ => {
                    natural = self
                        .with_lenient_set(false, |cx| cx.probe_set_type(&bound, sym, body, env))?;
                    &natural
                }
            }
        } else {
            match self.with_lenient_set(false, |cx| cx.probe_set_type(&bound, sym, body, env)) {
                Ok(found) => {
                    natural = found;
                    &natural
                }
                Err(err) => match want {
                    Some(ty) if matches!(ty.kind(), Kind::Subset { .. }) && self.allows_soft() => {
                        ty
                    }
                    _ => return Err(err),
                },
            }
        };
        let (_, members) = Self::subset_members_any(ty)?;
        if ty.slots() > 1 {
            let dst = self.scratch_place(ty);
            self.zeroed(&dst, 0, ty.slots());
            let one = self.b.konst(1);
            self.looped(&bound, sym, env, |cx, inner, _| {
                let element = cx.with_lenient_set(false, |cx| cx.val(body, inner, None))?;
                super::cmp_check::sv_comparable(&element, &element)?;
                match cx.bit_of(&element, &members)? {
                    Some(bit) if strict => {
                        if !cx.allows_soft() && !Self::sv_fits_members(&element, &members)? {
                            return Err(
                                "set map element may lie outside the typed universe".to_string()
                            );
                        }
                        cx.bitset_set_bit(&dst, bit)
                    }
                    Some(bit) => cx.bitset_set_bit_if(&dst, bit, one),
                    None if strict => {
                        if !cx.allows_soft() {
                            return Err(
                                "set map element may lie outside the typed universe".to_string()
                            );
                        }
                        cx.soft_violation(one);
                        Ok(())
                    }
                    None => Ok(()),
                }
            })?;
            return Ok(Sv::Place(dst));
        }
        let out = self.b.konst(0);
        self.looped(&bound, sym, env, |cx, inner, _| {
            let element = cx.with_lenient_set(false, |cx| cx.val(body, inner, None))?;
            super::cmp_check::sv_comparable(&element, &element)?;
            let merged = match cx.bit_of(&element, &members)? {
                Some(bit) if strict && !cx.allows_soft() => {
                    if !Self::sv_fits_members(&element, &members)? {
                        return Err(
                            "set map element may lie outside the typed universe".to_string()
                        );
                    }
                    cx.bit_set_mode(out, bit, true)
                }
                Some(bit) => cx.bit_set_mode(out, bit, strict),
                None if strict => {
                    if !cx.allows_soft() {
                        return Err(
                            "set map element may lie outside the typed universe".to_string()
                        );
                    }
                    let always = cx.b.konst(1);
                    cx.soft_violation(always);
                    out
                }
                None => out,
            };
            cx.b.assign(out, merged);
            Ok(())
        })?;
        Ok(Sv::Reg(out, ty.clone()))
    }

    fn probe_set_type(&mut self, bound: &Bound, sym: Nid, body: Nid, env: &Env) -> Res<FiniteType> {
        let mut found: Option<Sv> = None;
        let (_, ()) = self.with_scratch_scope(|cx| {
            cx.capture_into(|cx| {
                cx.looped(bound, sym, env, |cx, inner, _| {
                    found = Some(cx.val(body, inner, None)?);
                    Ok(())
                })
            })
        })?;
        let sv = found.ok_or_else(|| "a set map over a set that is always empty".to_string())?;
        let ty = match &sv {
            Sv::Reg(_, ty) => ty.clone(),
            Sv::Place(place) => place.ty.clone(),
            Sv::Const(_) => return Err("a set map without a typed context".to_string()),
        };
        let Some(raw) = Self::ty_domain_values(&ty, MAX_COMPREHENSION_BITS) else {
            return Err("a set map whose elements have no small universe".to_string());
        };
        let members = tla_layout::enumerate(&Value::set(raw, false)).map_err(|e| e.to_string())?;
        let elem_ty = super::cmp_guard::checked_from_values(&members)?;
        FiniteType::subset(elem_ty, members).map_err(|error| error.to_string())
    }

    pub fn choose(&mut self, node: Nid, env: &Env, want: Option<&FiniteType>) -> Res<Sv> {
        let (sym, range, body) = self.single(node)?;
        let bound = self.bound_of(range, env)?;
        if matches!(bound, Bound::Empty) {
            return Err("CHOOSE over a set that is always empty".to_string());
        }
        let composite_ty = match &bound {
            Bound::Table { members } => {
                let ty = super::cmp_guard::checked_from_values(members)?;
                (ty.slots() > 1 || !scalar_kind(&ty)).then_some(ty)
            }
            Bound::Bits { ty, .. } | Bound::WordBits { ty, .. } => match ty.kind() {
                Kind::Subset { elem, .. } if elem.slots() > 1 || !scalar_kind(elem) => {
                    Some((**elem).clone())
                }
                _ => None,
            },
            _ => None,
        };
        if let Some(elem_ty) = composite_ty {
            let dst = self.scratch_place(&elem_ty);
            let found = self.b.konst(0);
            let stride = elem_ty.slots() as u32;
            self.looped(&bound, sym, env, |cx, inner, _| {
                let hit = cx.boolean(body, inner)?;
                let value = inner
                    .find(sym)
                    .cloned()
                    .ok_or_else(|| "the bound symbol vanished".to_string())?;
                let Sv::Place(place) = value else {
                    return Err("CHOOSE expected a composite element".to_string());
                };
                let (ops, ()) = cx.capture_into(|cx| {
                    cx.b.copy(dst.addr(), place.addr(), stride);
                    let one = cx.b.konst(1);
                    cx.b.assign(found, one);
                    cx.b.push(Op::Break { cond: one });
                    Ok(())
                })?;
                cx.push_if(hit, ops, Vec::new());
                Ok(())
            })?;
            let missing = self.b.un(tla_flat::UnOp::Not, found);
            self.b.trap_if(
                missing,
                "CHOOSE found no element of the set that satisfies the predicate",
            );
            return Ok(Sv::Place(dst));
        }
        let result = self.b.reg();
        let found = self.b.konst(0);
        let mut kind: Option<FiniteType> = None;
        self.looped(&bound, sym, env, |cx, inner, _| {
            let hit = cx.boolean(body, inner)?;
            let value = inner
                .find(sym)
                .cloned()
                .ok_or_else(|| "the bound symbol vanished".to_string())?;
            let (reg, ty) = cx.reg_of(&value)?;
            kind = Some(ty);
            let (ops, ()) = cx.capture_into(|cx| {
                cx.b.assign(result, reg);
                let one = cx.b.konst(1);
                cx.b.assign(found, one);
                cx.b.push(Op::Break { cond: one });
                Ok(())
            })?;
            cx.push_if(hit, ops, Vec::new());
            Ok(())
        })?;
        let missing = self.b.un(tla_flat::UnOp::Not, found);
        self.b.trap_if(
            missing,
            "CHOOSE found no element of the set that satisfies the predicate",
        );
        let ty = kind
            .or_else(|| want.cloned())
            .ok_or_else(|| "CHOOSE without an element type".to_string())?;
        Ok(Sv::Reg(result, ty))
    }
}
