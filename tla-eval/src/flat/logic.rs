use tla_flat::{BinOp, Reg, Region, UnOp};
use tla_layout::{FiniteType, Kind};
use tla_sema::graph::{Data, Nid};
use tla_value::Value;

use super::convert::{const_mask, elem_to_bit, encode_one, plan, Conv};
use super::cx::Cx;
use super::value::{Env, Res, Sv};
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

    fn pair(&mut self, a: Nid, b: Nid, env: &Env) -> Res<(Sv, Sv)> {
        if self.is_enum_node(a) && !self.is_enum_node(b) {
            let sb = self.val(b, env, None)?;
            let want = type_of(&sb);
            let sa = self.val(a, env, want.as_ref())?;
            Ok((sa, sb))
        } else {
            let sa = self.val(a, env, None)?;
            let want = type_of(&sa);
            let sb = self.val(b, env, want.as_ref())?;
            Ok((sa, sb))
        }
    }

    fn flag(&mut self, truth: bool) -> Reg {
        self.b.konst(i64::from(truth))
    }

    pub fn equal(&mut self, a: Nid, b: Nid, env: &Env, negate: bool) -> Res<Reg> {
        let (sa, sb) = self.pair(a, b, env)?;
        self.eq_sv(&sa, &sb, negate)
    }

    pub fn eq_sv(&mut self, sa: &Sv, sb: &Sv, negate: bool) -> Res<Reg> {
        let op = if negate { BinOp::Ne } else { BinOp::Eq };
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

    pub fn member(&mut self, x: Nid, set: Nid, env: &Env, negate: bool) -> Res<Reg> {
        let sx = self.val(x, env, None)?;
        let reg = self.member_sv(&sx, set, env)?;
        Ok(if negate {
            self.b.un(UnOp::Not, reg)
        } else {
            reg
        })
    }

    fn member_sv(&mut self, sx: &Sv, set: Nid, env: &Env) -> Res<Reg> {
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
        let (mask, ty) = self.reg_of(&ss)?;
        let (_, members) = Self::subset_members(&ty)?;
        let bit = match sx {
            Sv::Const(value) => {
                match members
                    .iter()
                    .position(|member| member.equals(value).unwrap_or(false))
                {
                    Some(at) => self.b.konst(at as i64),
                    None => return Ok(self.flag(false)),
                }
            }
            other => {
                let (reg, xt) = self.reg_of(other)?;
                let conv = elem_to_bit(&xt, &members).ok_or_else(|| {
                    "an element whose type does not map to the set bits".to_string()
                })?;
                self.convert(reg, conv)
            }
        };
        let shifted = self.b.bin(BinOp::Shr, mask, bit);
        let one = self.b.konst(1);
        Ok(self.b.bin(BinOp::And, shifted, one))
    }

    fn member_const(&mut self, sx: &Sv, set: &Value) -> Res<Reg> {
        if let Sv::Const(value) = sx {
            let hit = set.member(value).map_err(|e| e.message.clone())?;
            return Ok(self.flag(hit));
        }
        if let (Some(ty), Ok(from)) = (type_of(sx), FiniteType::from_set(set)) {
            if from.same_as(&ty) {
                return Ok(self.flag(true));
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
                    _ => Err("two sets over different universes".to_string()),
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
        let (sa, sb) = self.pair(a, b, env)?;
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
        let (sa, sb) = self.pair(a, b, env)?;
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
            let bit = match &element {
                Sv::Const(value) => {
                    let at = members
                        .iter()
                        .position(|member| member.equals(value).unwrap_or(false))
                        .ok_or_else(|| "an element outside the typed universe".to_string())?;
                    self.b.konst(at as i64)
                }
                other => {
                    let (reg, xt) = self.reg_of(other)?;
                    let conv = elem_to_bit(&xt, &members).ok_or_else(|| {
                        "an element whose type does not map to the set bits".to_string()
                    })?;
                    self.convert(reg, conv)
                }
            };
            let one = self.b.konst(1);
            let word = self.b.bin(BinOp::Shl, one, bit);
            mask = self.b.bin(BinOp::Or, mask, word);
        }
        Ok(Sv::Reg(mask, ty.clone()))
    }
}
