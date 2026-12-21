use tla_flat::{Addr, BinOp, Op, Reg, Region};
use tla_layout::{enumerate, FiniteType, Kind, Universe};
use tla_sema::graph::Nid;
use tla_value::Value;

use super::convert::{bit_to_elem, encode_all, Conv};
use super::cx::{scalar_kind, Cx};
use super::value::{Env, Place, Res, Sv};

pub(super) enum Bound {
    Empty,
    Range {
        low: i32,
        high: i32,
    },
    Values {
        ty: FiniteType,
        count: usize,
        members: Vec<Value>,
    },
    Table {
        members: Vec<Value>,
    },
    Bits {
        mask: Reg,
        ty: FiniteType,
    },
    WordBits {
        place: Place,
        ty: FiniteType,
    },
}

impl Cx<'_> {
    pub(super) fn state_var_index(&self, sv: &Sv) -> Option<usize> {
        let Sv::Place(place) = sv else {
            return None;
        };
        if place.region != Region::State || place.offset.is_some() {
            return None;
        }
        self.layout
            .vars()
            .iter()
            .position(|var| var.offset as u32 == place.base && var.ty.same_as(&place.ty))
    }

    pub(super) fn is_unnarrowed_union(&self, sv: &Sv) -> bool {
        super::logic::type_of(sv).is_some_and(|t| matches!(t.kind(), Kind::Union(_)))
            && !self
                .state_var_index(sv)
                .is_some_and(|idx| (self.subset_vars >> idx) & 1 != 0)
    }

    pub(super) fn with_subset_var<T>(
        &mut self,
        var: Option<usize>,
        body: impl FnOnce(&mut Self) -> Res<T>,
    ) -> Res<T> {
        let saved = self.subset_vars;
        if let Some(idx) = var {
            self.subset_vars |= 1u64 << idx;
        }
        let outcome = body(self);
        self.subset_vars = saved;
        outcome
    }

    pub fn bound_of(&mut self, range: Nid, env: &Env) -> Res<Bound> {
        self.bound_of_inner(range, env, false).map(|(b, _)| b)
    }

    pub fn bound_of_mode(&mut self, range: Nid, env: &Env, reject_union: bool) -> Res<Bound> {
        self.bound_of_inner(range, env, reject_union)
            .map(|(b, _)| b)
    }

    pub fn bound_of_narrow(&mut self, range: Nid, env: &Env) -> Res<(Bound, Option<usize>)> {
        self.bound_of_inner(range, env, false)
    }

    fn bound_of_inner(
        &mut self,
        range: Nid,
        env: &Env,
        reject_union: bool,
    ) -> Res<(Bound, Option<usize>)> {
        if let Some(set) = self.fold(range, env) {
            if let Value::Interval(interval) = &set {
                return Ok((
                    if interval.low > interval.high {
                        Bound::Empty
                    } else {
                        Bound::Range {
                            low: interval.low,
                            high: interval.high,
                        }
                    },
                    None,
                ));
            }
            let elems = enumerate(&set).map_err(|e| e.to_string())?;
            if elems.is_empty() {
                return Ok((Bound::Empty, None));
            }
            super::cmp_guard::check_slice_self_comparable(&elems)?;
            let count = elems.len();
            if !elems.iter().all(scalar) {
                return Ok((Bound::Table { members: elems }, None));
            }
            let universe = Universe::new(elems).map_err(|e| e.to_string())?;
            let members = universe.elems().to_vec();
            return Ok((
                Bound::Values {
                    ty: FiniteType::enumeration(universe),
                    count,
                    members,
                },
                None,
            ));
        }
        let sv = self.with_no_flags(|cx| cx.val(range, env, None))?;
        if reject_union && self.is_unnarrowed_union(&sv) {
            return Err("set comprehension over a union range is not compiled".to_string());
        }
        let narrowed =
            if super::logic::type_of(&sv).is_some_and(|t| matches!(t.kind(), Kind::Union(_))) {
                self.state_var_index(&sv)
            } else {
                None
            };
        let sv = self.pick(&sv, super::unions::is_set_variant)?;
        if let Sv::Place(place) = &sv {
            if place.ty.slots() > 1 {
                Self::subset_members_any(&place.ty)?;
                return Ok((
                    Bound::WordBits {
                        ty: place.ty.clone(),
                        place: place.clone(),
                    },
                    narrowed,
                ));
            }
        }
        let (mask, ty) = self.reg_of(&sv)?;
        Self::subset_members(&ty)?;
        Ok((Bound::Bits { mask, ty }, narrowed))
    }

    pub fn looped(
        &mut self,
        bound: &Bound,
        sym: Nid,
        env: &Env,
        body: impl FnOnce(&mut Self, &Env, Reg) -> Res<()>,
    ) -> Res<()> {
        if let Bound::Table { members } = bound {
            return self.looped_table(members, sym, env, body);
        }
        self.each(bound, |cx, sv, bit| {
            let inner = env.bind(sym, sv);
            body(cx, &inner, bit)
        })
    }

    fn looped_table(
        &mut self,
        members: &[Value],
        sym: Nid,
        env: &Env,
        body: impl FnOnce(&mut Self, &Env, Reg) -> Res<()>,
    ) -> Res<()> {
        let elem_ty = super::cmp_guard::checked_from_values(members)?;
        let mut words = Vec::new();
        for member in members {
            words.extend(encode_all(&elem_ty, member)?);
        }
        let base = self.b.table(&words);
        let var = self.b.reg();
        let (lo, hi) = (self.b.konst(0), self.b.konst(members.len() as i64 - 1));
        let ops = if elem_ty.slots() == 1 && scalar_kind(&elem_ty) {
            let (ops, ()) = self.capture_into(|cx| {
                let word = cx.b.load(Addr::indexed(Region::Const, base, var, 1));
                let inner = env.bind(sym, Sv::Reg(word, elem_ty.clone()));
                cx.loop_depth += 1;
                let out = body(cx, &inner, var);
                cx.loop_depth -= 1;
                out
            })?;
            ops
        } else {
            self.with_scratch_scope(|cx| {
                let place = cx.scratch_place(&elem_ty);
                let (ops, ()) = cx.capture_into(|cx| {
                    let stride = elem_ty.slots() as u32;
                    if stride > 0 {
                        let src = Addr::indexed(Region::Const, base, var, stride);
                        cx.b.copy(place.addr(), src, stride);
                    }
                    let inner = env.bind(sym, Sv::Place(place.clone()));
                    cx.loop_depth += 1;
                    let out = body(cx, &inner, var);
                    cx.loop_depth -= 1;
                    out
                })?;
                Ok(ops)
            })?
        };
        self.b.push(Op::ForRange {
            var,
            low: lo,
            high: hi,
            body: ops,
        });
        Ok(())
    }

    pub fn each(
        &mut self,
        bound: &Bound,
        body: impl FnOnce(&mut Self, Sv, Reg) -> Res<()>,
    ) -> Res<()> {
        if matches!(bound, Bound::Empty) {
            return Ok(());
        }
        self.loop_depth += 1;
        let out = self.each_inner(bound, body);
        self.loop_depth -= 1;
        out
    }

    fn each_inner(
        &mut self,
        bound: &Bound,
        body: impl FnOnce(&mut Self, Sv, Reg) -> Res<()>,
    ) -> Res<()> {
        match bound {
            Bound::Empty => Ok(()),
            Bound::Range { low, high } => {
                let var = self.b.reg();
                let (lo, hi) = (
                    self.b.konst(i64::from(*low)),
                    self.b.konst(i64::from(*high)),
                );
                let sv = Sv::Reg(var, FiniteType::int(*low, *high));
                let (ops, ()) = self.capture_into(|cx| {
                    let shift = cx.b.konst(-i64::from(*low));
                    let bit = cx.b.bin(BinOp::AddW, var, shift);
                    body(cx, sv, bit)
                })?;
                self.b.push(Op::ForRange {
                    var,
                    low: lo,
                    high: hi,
                    body: ops,
                });
                Ok(())
            }
            Bound::Values { ty, count, .. } => {
                let var = self.b.reg();
                let (lo, hi) = (self.b.konst(0), self.b.konst(*count as i64 - 1));
                let sv = Sv::Reg(var, ty.clone());
                let (ops, ()) = self.capture_into(|cx| body(cx, sv, var))?;
                self.b.push(Op::ForRange {
                    var,
                    low: lo,
                    high: hi,
                    body: ops,
                });
                Ok(())
            }
            Bound::Table { members } => {
                let var = self.b.reg();
                let (lo, hi) = (self.b.konst(0), self.b.konst(members.len() as i64 - 1));
                let sv = Sv::Reg(var, FiniteType::int(0, members.len() as i32 - 1));
                let (ops, ()) = self.capture_into(|cx| body(cx, sv, var))?;
                self.b.push(Op::ForRange {
                    var,
                    low: lo,
                    high: hi,
                    body: ops,
                });
                Ok(())
            }
            Bound::Bits { mask, ty } => {
                let (elem, members) = Self::subset_members(ty)?;
                let var = self.b.reg();
                let (ops, ()) = match bit_to_elem(&elem, &members) {
                    Some(conv) => self.capture_into(|cx| {
                        let value = match conv {
                            Conv::Id => var,
                            other => cx.convert(var, other),
                        };
                        body(cx, Sv::Reg(value, elem.clone()), var)
                    })?,
                    None if elem.slots() > 1 => {
                        let mut words = Vec::new();
                        for member in members.iter() {
                            words.extend(encode_all(&elem, member)?);
                        }
                        let base = self.b.table(&words);
                        self.with_scratch_scope(|cx| {
                            let place = cx.scratch_place(&elem);
                            cx.capture_into(|cx| {
                                let src =
                                    Addr::indexed(Region::Const, base, var, elem.slots() as u32);
                                cx.b.copy(place.addr(), src, elem.slots() as u32);
                                body(cx, Sv::Place(place.clone()), var)
                            })
                        })?
                    }
                    None => {
                        return Err("a set whose elements have no register form".to_string());
                    }
                };
                self.b.push(Op::ForBits {
                    var,
                    mask: *mask,
                    body: ops,
                });
                Ok(())
            }
            Bound::WordBits { place, ty } => self.bitset_for_each(place, ty, body),
        }
    }

    pub fn bound_pairs(&self, node: Nid) -> Res<(Vec<(Nid, Nid)>, Nid)> {
        let appl = self.tool.sema.op_appl(node);
        let symbols = appl
            .bounded_bound_symbols
            .as_ref()
            .ok_or_else(|| "an unbounded quantifier".to_string())?;
        let tuple_ors = appl
            .tuple_ors
            .as_ref()
            .ok_or_else(|| "an unbounded quantifier".to_string())?;
        if symbols.len() != appl.ranges.len()
            || tuple_ors.len() != appl.ranges.len()
            || tuple_ors.iter().any(|&tuple| tuple)
        {
            return Err("a quantifier over tuples of bound symbols".to_string());
        }
        let mut pairs = Vec::new();
        for (group, &range) in symbols.iter().zip(&appl.ranges) {
            for &sym in group {
                pairs.push((sym, range));
            }
        }
        Ok((pairs, appl.operands[0]))
    }

    pub fn quantified(&mut self, forall: bool, node: Nid, env: &Env) -> Res<Reg> {
        let (pairs, body) = self.bound_pairs(node)?;
        let out = self.b.reg();
        self.b.push(Op::Const {
            dst: out,
            value: i64::from(forall),
        });
        self.quant_level(forall, &pairs, 0, body, env, out)?;
        Ok(out)
    }

    fn quant_level(
        &mut self,
        forall: bool,
        pairs: &[(Nid, Nid)],
        at: usize,
        body: Nid,
        env: &Env,
        out: Reg,
    ) -> Res<()> {
        if at == pairs.len() {
            let result = self.boolean(body, env)?;
            let decided = if forall { self.not(result) } else { result };
            let (ops, ()) = self.capture_into(|cx| {
                let verdict = cx.b.konst(i64::from(!forall));
                cx.b.assign(out, verdict);
                let always = cx.b.konst(1);
                cx.b.push(Op::Break { cond: always });
                Ok(())
            })?;
            self.push_if(decided, ops, Vec::new());
            return Ok(());
        }
        let (sym, range) = pairs[at];
        let (bound, narrowed) = self.bound_of_narrow(range, env)?;
        self.looped(&bound, sym, env, |cx, inner, _| {
            cx.with_subset_var(narrowed, |cx| {
                cx.quant_level(forall, pairs, at + 1, body, inner, out)
            })?;
            if at + 1 < pairs.len() {
                let decided = if forall { cx.not(out) } else { out };
                cx.b.push(Op::Break { cond: decided });
            }
            Ok(())
        })
    }
}

fn scalar(value: &Value) -> bool {
    matches!(
        value,
        Value::Bool(_) | Value::Int(_) | Value::Str(_) | Value::Model(_)
    )
}
