use tla_flat::{BinOp, Op};
use tla_layout::{FiniteType, Kind};
use tla_sema::graph::Nid;
use tla_value::Value;

use super::cx::{scalar_kind, Cx};
use super::loops::Bound;
use super::value::{Env, Res, Sv};

const WORD: usize = 64;

impl Cx<'_> {
    fn set_type(bound: &Bound) -> Res<Option<FiniteType>> {
        let (elem, members): (FiniteType, Vec<Value>) = match bound {
            Bound::Empty => return Ok(None),
            Bound::Range { low, high } => {
                if i64::from(*high) - i64::from(*low) >= WORD as i64 {
                    return Err("a set that does not fit one machine word".to_string());
                }
                (
                    FiniteType::int(*low, *high),
                    (*low..=*high).map(Value::Int).collect(),
                )
            }
            Bound::Values { ty, count, members } => {
                if *count > WORD {
                    return Err("a set that does not fit one machine word".to_string());
                }
                (ty.clone(), members.clone())
            }
            Bound::Table { .. } => return Err("a set built over composite constants".to_string()),
            Bound::Bits { ty, .. } => return Ok(Some(ty.clone())),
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
        let bound = self.bound_of(range, env)?;
        let Some(ty) = Self::set_type(&bound)? else {
            return Ok(Sv::Const(Value::set(Vec::new(), true)));
        };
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
        let (sym, range, body) = self.single(node)?;
        let bound = self.bound_of(range, env)?;
        let natural;
        let ty = match want {
            Some(ty) if matches!(ty.kind(), Kind::Subset { .. }) => ty,
            _ => {
                natural = self.probe_set_type(&bound, sym, body, env)?;
                &natural
            }
        };
        let (_, members) = Self::subset_members(ty)?;
        let out = self.b.konst(0);
        self.looped(&bound, sym, env, |cx, inner, _| {
            let element = cx.val(body, inner, None)?;
            let merged = match cx.bit_of(&element, &members)? {
                Some(bit) => cx.bit_set(out, bit),
                None => {
                    let always = cx.b.konst(1);
                    cx.soft_violation(always);
                    out
                }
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
        let members: Vec<Value> = match ty.kind() {
            Kind::Int { low, high } if i64::from(*high) - i64::from(*low) < WORD as i64 => {
                (*low..=*high).map(Value::Int).collect()
            }
            Kind::Enum(universe) if universe.len() <= WORD => universe.elems().to_vec(),
            Kind::Bool => vec![Value::Bool(false), Value::Bool(true)],
            _ => return Err("a set map whose elements have no small universe".to_string()),
        };
        FiniteType::subset(ty, members).map_err(|error| error.to_string())
    }

    pub fn choose(&mut self, node: Nid, env: &Env, want: Option<&FiniteType>) -> Res<Sv> {
        let (sym, range, body) = self.single(node)?;
        let bound = self.bound_of(range, env)?;
        if matches!(bound, Bound::Empty) {
            return Err("CHOOSE over a set that is always empty".to_string());
        }
        let composite_ty = match &bound {
            Bound::Table { members } => {
                let ty = FiniteType::from_values(members).map_err(|e| e.to_string())?;
                (ty.slots() > 1 || !scalar_kind(&ty)).then_some(ty)
            }
            Bound::Bits { ty, .. } => match ty.kind() {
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
