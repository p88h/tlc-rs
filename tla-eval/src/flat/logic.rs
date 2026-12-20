use tla_flat::{BinOp, Reg, Region, UnOp};
use tla_layout::{Domain, FiniteType, Kind};
use tla_sema::graph::{Data, Nid};
use tla_value::Value;

use super::convert::{const_mask, encode_one, int_lookup, plan, Conv};
use super::cx::{Cx, Index};
use super::value::{Env, Place, Res, Sv};
use crate::opcode::*;

pub(super) fn type_of(sv: &Sv) -> Option<FiniteType> {
    match sv {
        Sv::Const(_) => None,
        Sv::Reg(_, ty) => Some(ty.clone()),
        Sv::Place(place) => Some(place.ty.clone()),
    }
}

impl Cx<'_> {
    fn is_enum_node(&self, node: Nid) -> bool {
        match &self.tool.sema.node(node).data {
            Data::OpAppl(appl) => self.tool.op_code_of(appl.operator) == OPCODE_SE,
            _ => false,
        }
    }

    fn pair(&mut self, a: Nid, b: Nid, env: &Env, sets: bool) -> Res<(Sv, Sv)> {
        let unwrap = |cx: &mut Self, sv: Sv| -> Res<Sv> {
            if sets {
                cx.pick(&sv, |ty| matches!(ty.kind(), Kind::Subset { .. }))
            } else {
                Ok(sv)
            }
        };
        if self.is_enum_node(a) && !self.is_enum_node(b) {
            let sb = self.val(b, env, None)?;
            let sb = unwrap(self, sb)?;
            let want = type_of(&sb);
            let sa = self.val(a, env, want.as_ref())?;
            Ok((sa, sb))
        } else {
            let sa = self.val(a, env, None)?;
            let sa = unwrap(self, sa)?;
            let want = type_of(&sa);
            let sb = self.val(b, env, want.as_ref())?;
            let sb = unwrap(self, sb)?;
            Ok((sa, sb))
        }
    }

    fn flag(&mut self, truth: bool) -> Reg {
        self.b.konst(i64::from(truth))
    }

    pub fn equal(&mut self, a: Nid, b: Nid, env: &Env, negate: bool) -> Res<Reg> {
        let (sa, sb) = self.pair(a, b, env, false)?;
        self.eq_sv(&sa, &sb, negate)
    }

    pub fn eq_sv(&mut self, sa: &Sv, sb: &Sv, negate: bool) -> Res<Reg> {
        let op = if negate { BinOp::Ne } else { BinOp::Eq };
        if let Some(reg) = self.composite_eq(sa, sb, negate)? {
            return Ok(reg);
        }
        match (sa, sb) {
            (Sv::Const(x), Sv::Const(y)) => {
                let same = x.equals(y).map_err(|e| e.message.clone())?;
                Ok(self.flag(same != negate))
            }
            (Sv::Const(c), other) | (other, Sv::Const(c)) => {
                let (reg, ty) = self.reg_of(other)?;
                match encode_one(&ty, c)? {
                    Some(word) => {
                        let rhs = self.b.konst(word as i64);
                        Ok(self.b.bin(op, reg, rhs))
                    }
                    None => Ok(self.flag(negate)),
                }
            }
            (x, y) => {
                let (rx, tx) = self.reg_of(x)?;
                let (ry, ty) = self.reg_of(y)?;
                if matches!((tx.kind(), ty.kind()), (Kind::Int { .. }, Kind::Int { .. })) {
                    return Ok(self.b.bin(op, rx, ry));
                }
                if let Some(index) = self.int_as_enum(rx, &tx, &ty) {
                    return Ok(self.b.bin(op, index, ry));
                }
                if let Some(index) = self.int_as_enum(ry, &ty, &tx) {
                    return Ok(self.b.bin(op, rx, index));
                }
                if let Some(conv) = plan(&ty, &tx) {
                    let moved = self.convert(ry, conv);
                    return Ok(self.b.bin(op, rx, moved));
                }
                if let Some(conv) = plan(&tx, &ty) {
                    let moved = self.convert(rx, conv);
                    return Ok(self.b.bin(op, moved, ry));
                }
                Err("a comparison between values of unrelated types".to_string())
            }
        }
    }

    fn int_as_enum(&mut self, reg: Reg, int: &FiniteType, other: &FiniteType) -> Option<Reg> {
        let (Kind::Int { low, high }, Kind::Enum(universe)) = (int.kind(), other.kind()) else {
            return None;
        };
        let conv = int_lookup(*low, *high, |number| {
            Some(
                universe
                    .index_of(&Value::Int(number))
                    .map_or(u64::MAX, |at| at as u64),
            )
        })?;
        Some(self.convert(reg, conv))
    }

    pub fn member(&mut self, x: Nid, set: Nid, env: &Env, negate: bool) -> Res<Reg> {
        let sx = self.val(x, env, None)?;
        let reg = self.member_sv(&sx, set, env)?;
        Ok(if negate {
            self.b.un(UnOp::Not, reg)
        } else {
            reg
        })
    }

    pub fn member_sv(&mut self, sx: &Sv, set: Nid, env: &Env) -> Res<Reg> {
        if let Some(set_value) = self.fold(set, env) {
            return self.member_const(sx, &set_value);
        }
        if self.is_enum_node(set) {
            let Data::OpAppl(appl) = &self.tool.sema.node(set).data else {
                return Err("internal: set enumeration".to_string());
            };
            let mut out = self.flag(false);
            for &elem in &appl.operands {
                let element = self.val(elem, env, None)?;
                let hit = self.eq_sv(sx, &element, false)?;
                out = self.b.bin(BinOp::Or, out, hit);
            }
            return Ok(out);
        }
        let ss = self.val(set, env, None)?;
        if let Sv::Const(set_val) = &ss {
            return self.member_const(sx, set_val);
        }
        let ss = self.pick(&ss, |ty| matches!(ty.kind(), Kind::Subset { .. }))?;
        let (mask, ty) = self.reg_of(&ss)?;
        let (_, members) = Self::subset_members(&ty)?;
        match self.bit_of(sx, &members)? {
            Some(bit) => Ok(self.bit_test(mask, bit)),
            None => Ok(self.flag(false)),
        }
    }

    fn domain_matches(domain: &Domain, set: &Value) -> Res<bool> {
        let budget = domain.len().max(4096);
        if super::fold::bounded_set_size(set, budget).is_none() {
            return Err("domain set is too large or not enumerable".to_string());
        }
        let elems = tla_layout::enumerate(set).map_err(|e| e.to_string())?;
        if elems.len() != domain.len() {
            return Ok(false);
        }
        match domain {
            Domain::Interval { low, high } => {
                for (elem, num) in elems.iter().zip(*low..=*high) {
                    if !elem
                        .equals(&Value::Int(num))
                        .map_err(|e| e.message.clone())?
                    {
                        return Ok(false);
                    }
                }
                Ok(true)
            }
            Domain::Keys(universe) => {
                for (elem, key) in elems.iter().zip(universe.elems()) {
                    if !elem.equals(key).map_err(|e| e.message.clone())? {
                        return Ok(false);
                    }
                }
                Ok(true)
            }
        }
    }

    fn member_structural(&mut self, place: &Place, set: &Value) -> Res<Option<Reg>> {
        match (place.ty.kind(), set) {
            (Kind::Fcn { domain, range }, Value::SetOfFcns(lazy)) => {
                if !Self::domain_matches(domain, &lazy.domain)? {
                    return Ok(Some(self.flag(false)));
                }
                let stride = range.slots();
                let mut acc = self.flag(true);
                for index in 0..domain.len() {
                    let elem =
                        self.place_at(place, Index::Static(index), stride, (**range).clone());
                    let ok = self.member_const(&Sv::Place(elem), &lazy.range)?;
                    acc = self.b.bin(BinOp::And, acc, ok);
                }
                Ok(Some(acc))
            }
            (Kind::Record(fields), Value::SetOfRcds(lazy)) => {
                let names = lazy.names.to_vec();
                if fields.len() != names.len() {
                    return Ok(Some(self.flag(false)));
                }
                let mut pairs: Vec<_> = names.into_iter().zip(lazy.values.iter()).collect();
                pairs.sort_by_key(|(name, _)| name.get());
                if !fields
                    .iter()
                    .zip(&pairs)
                    .all(|(field, (name, _))| field.name == *name)
                {
                    return Ok(Some(self.flag(false)));
                }
                let mut cursor = 0usize;
                let mut acc = self.flag(true);
                for (field, (_, member_set)) in fields.iter().zip(pairs) {
                    let stride = field.ty.slots();
                    let child = self.place_at(place, Index::Static(cursor), 1, field.ty.clone());
                    let ok = self.member_const(&Sv::Place(child), member_set)?;
                    acc = self.b.bin(BinOp::And, acc, ok);
                    cursor += stride;
                }
                Ok(Some(acc))
            }
            (Kind::Tuple(elems), Value::SetOfTuples(lazy)) => {
                if elems.len() != lazy.sets.len() {
                    return Ok(Some(self.flag(false)));
                }
                let mut cursor = 0usize;
                let mut acc = self.flag(true);
                for (elem_ty, member_set) in elems.iter().zip(lazy.sets.iter()) {
                    let stride = elem_ty.slots();
                    let child = self.place_at(place, Index::Static(cursor), 1, elem_ty.clone());
                    let ok = self.member_const(&Sv::Place(child), member_set)?;
                    acc = self.b.bin(BinOp::And, acc, ok);
                    cursor += stride;
                }
                Ok(Some(acc))
            }
            _ => Ok(None),
        }
    }

    fn is_exact_carrier(set: &Value) -> bool {
        match set {
            Value::Interval(_) => true,
            Value::Subset(subset) => Self::is_exact_carrier(&subset.set),
            Value::SetOfFcns(fcns) => {
                Self::is_exact_carrier(&fcns.domain) && Self::is_exact_carrier(&fcns.range)
            }
            Value::SetOfRcds(rcds) => rcds.values.iter().all(Self::is_exact_carrier),
            Value::SetOfTuples(tuples) => tuples.sets.iter().all(Self::is_exact_carrier),
            Value::Set(listed) => {
                let Ok(elems) = listed.normalized_elems() else {
                    return false;
                };
                match elems.first() {
                    Some(Value::Bool(_)) => {
                        elems.len() == 2 && elems.iter().all(|e| matches!(e, Value::Bool(_)))
                    }
                    Some(Value::Str(_)) | Some(Value::Model(_)) => elems
                        .iter()
                        .all(|e| matches!(e, Value::Str(_) | Value::Model(_))),
                    _ => false,
                }
            }
            _ => false,
        }
    }

    fn member_const(&mut self, sx: &Sv, set: &Value) -> Res<Reg> {
        if let Sv::Const(value) = sx {
            let hit = set.member(value).map_err(|e| e.message.clone())?;
            return Ok(self.flag(hit));
        }
        if Self::is_exact_carrier(set) && super::fold::safe_for_from_set(set) {
            if let (Some(ty), Ok(from)) = (type_of(sx), FiniteType::from_set(set)) {
                if from.same_as(&ty) {
                    return Ok(self.flag(true));
                }
            }
        }
        if let (Some(ty), Value::Subset(inner)) = (type_of(sx), set) {
            if matches!(ty.kind(), Kind::Subset { .. }) && ty.slots() == 1 {
                let (mask, ty) = self.reg_of(sx)?;
                let (_, members) = Self::subset_members(&ty)?;
                let mut allow = 0u64;
                for (i, member) in members.iter().enumerate() {
                    if inner.set.member(member).map_err(|e| e.message.clone())? {
                        allow |= 1u64 << i;
                    }
                }
                let disallow = self.b.konst((!allow) as i64);
                let spill = self.b.bin(BinOp::And, mask, disallow);
                let zero = self.b.konst(0);
                return Ok(self.b.bin(BinOp::Eq, spill, zero));
            }
        }
        if let Sv::Place(place) = sx {
            if let Some(hit) = self.member_structural(place, set)? {
                return Ok(hit);
            }
            if place.ty.slots() > 1 {
                return self.composite_in(place, set);
            }
        }
        let (reg, ty) = self.reg_of(sx)?;
        let (index, words) = match ty.kind() {
            Kind::Enum(universe) => {
                let mut words = Vec::with_capacity(universe.len());
                for value in universe.elems() {
                    words.push(u64::from(set.member(value).map_err(|e| e.message.clone())?));
                }
                (reg, words)
            }
            Kind::Bool => {
                let mut words = Vec::new();
                for flag in [false, true] {
                    words.push(u64::from(
                        set.member(&Value::Bool(flag))
                            .map_err(|e| e.message.clone())?,
                    ));
                }
                (reg, words)
            }
            Kind::Int { low, high } if i64::from(*high) - i64::from(*low) < 65536 => {
                let mut words = Vec::new();
                for number in *low..=*high {
                    words.push(u64::from(
                        set.member(&Value::Int(number))
                            .map_err(|e| e.message.clone())?,
                    ));
                }
                let shift = self.b.konst(-i64::from(*low));
                (self.b.bin(BinOp::AddW, reg, shift), words)
            }
            _ => return Err("a membership test over a type without a table form".to_string()),
        };
        let base = self.b.table(&words);
        Ok(self
            .b
            .load(tla_flat::Addr::indexed(Region::Const, base, index, 1)))
    }

    fn mask_in(&mut self, sv: &Sv, reference: &FiniteType) -> Res<(Reg, bool)> {
        let (_, members) = Self::subset_members(reference)?;
        match sv {
            Sv::Const(value) => {
                let (mask, exact) = const_mask(&members, value)?;
                Ok((self.b.konst(mask as i64), exact))
            }
            other => {
                let (reg, ty) = self.reg_of(other)?;
                match plan(&ty, reference) {
                    Some(Conv::Id) => Ok((reg, true)),
                    _ => Ok((self.remap_mask(reg, &ty, reference)?, true)),
                }
            }
        }
    }

    fn reference_type(sa: &Sv, sb: &Sv) -> Res<FiniteType> {
        type_of(sa)
            .or_else(|| type_of(sb))
            .ok_or_else(|| "a set operation between constants was not folded".to_string())
    }

    pub fn subseteq(&mut self, a: Nid, b: Nid, env: &Env) -> Res<Reg> {
        let (sa, sb) = self.pair(a, b, env, true)?;
        let ty = Self::reference_type(&sa, &sb)?;
        let (ma, ea) = self.mask_in(&sa, &ty)?;
        let (mb, _) = self.mask_in(&sb, &ty)?;
        if !ea {
            return Ok(self.flag(false));
        }
        let inverse = self.b.un(UnOp::BitNot, mb);
        let spill = self.b.bin(BinOp::And, ma, inverse);
        let zero = self.b.konst(0);
        Ok(self.b.bin(BinOp::Eq, spill, zero))
    }

    pub fn set_op(&mut self, opcode: i32, a: Nid, b: Nid, env: &Env) -> Res<Sv> {
        let (sa, sb) = self.pair(a, b, env, true)?;
        let ty = Self::reference_type(&sa, &sb)?;
        let (ma, ea) = self.mask_in(&sa, &ty)?;
        let (mb, eb) = self.mask_in(&sb, &ty)?;
        let reg = match opcode {
            OPCODE_CUP => {
                if !(ea && eb) {
                    return Err(
                        "a constant set holds elements outside the typed universe".to_string()
                    );
                }
                self.b.bin(BinOp::Or, ma, mb)
            }
            OPCODE_CAP => self.b.bin(BinOp::And, ma, mb),
            _ => {
                let inverse = self.b.un(UnOp::BitNot, mb);
                self.b.bin(BinOp::And, ma, inverse)
            }
        };
        Ok(Sv::Reg(reg, ty))
    }

    pub fn set_enum(&mut self, args: &[Nid], env: &Env, want: Option<&FiniteType>) -> Res<Sv> {
        let ty = want.ok_or_else(|| "a set enumeration without a typed context".to_string())?;
        let (_, members) = Self::subset_members(ty)?;
        let mut mask = self.b.konst(0);
        for &arg in args {
            let element = self.val(arg, env, None)?;
            let next = match self.bit_of(&element, &members)? {
                Some(bit) => self.bit_set(mask, bit),
                None => {
                    let always = self.b.konst(1);
                    self.soft_violation(always);
                    mask
                }
            };
            mask = next;
        }
        Ok(Sv::Reg(mask, ty.clone()))
    }
}
