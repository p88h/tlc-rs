use tla_layout::{FiniteType, Kind};
use tla_sema::graph::Nid;
use tla_value::Value;

use super::cmp_check::check_elems_comparable;
use super::cmp_guard::checked_from_values;
use super::convert::{ABSENT, MAX_COMPREHENSION_BITS};
use super::cx::Cx;
use super::elems::position_of;
use super::value::{Env, Place, Res, Sv};

fn build_records(
    idx: usize,
    names: &[tla_intern::Tok],
    choices: &[Vec<Value>],
    cur: &mut Vec<Value>,
    out: &mut Vec<Value>,
) {
    if idx == choices.len() {
        out.push(Value::record(names.to_vec(), cur.clone(), false));
        return;
    }
    for v in &choices[idx] {
        cur.push(v.clone());
        build_records(idx + 1, names, choices, cur, out);
        cur.pop();
    }
}

fn build_tuples(idx: usize, choices: &[Vec<Value>], cur: &mut Vec<Value>, out: &mut Vec<Value>) {
    if idx == choices.len() {
        out.push(Value::tuple(cur.clone()));
        return;
    }
    for v in &choices[idx] {
        cur.push(v.clone());
        build_tuples(idx + 1, choices, cur, out);
        cur.pop();
    }
}

impl Cx<'_> {
    pub(super) fn ty_domain_values(ty: &FiniteType, limit: usize) -> Option<Vec<Value>> {
        if limit == 0 {
            return None;
        }
        match ty.kind() {
            Kind::Bool => (2 <= limit).then(|| vec![Value::Bool(false), Value::Bool(true)]),
            Kind::Int { low, high } => {
                let span = i64::from(*high) - i64::from(*low) + 1;
                (span >= 0 && span <= limit as i64)
                    .then(|| (*low..=*high).map(Value::Int).collect())
            }
            Kind::Enum(u) => (u.len() <= limit).then(|| u.elems().to_vec()),
            Kind::Record(fields) => {
                let mut names = Vec::with_capacity(fields.len());
                let mut choices = Vec::with_capacity(fields.len());
                let mut total = 1usize;
                for field in fields {
                    let vals = Self::ty_domain_values(&field.ty, limit)?;
                    total = total.checked_mul(vals.len())?;
                    if total > limit {
                        return None;
                    }
                    names.push(field.name);
                    choices.push(vals);
                }
                let mut out = Vec::with_capacity(total);
                let mut cur = Vec::with_capacity(fields.len());
                build_records(0, &names, &choices, &mut cur, &mut out);
                Some(out)
            }
            Kind::Tuple(elems) => {
                let mut choices = Vec::with_capacity(elems.len());
                let mut total = 1usize;
                for elem in elems {
                    let vals = Self::ty_domain_values(elem, limit)?;
                    total = total.checked_mul(vals.len())?;
                    if total > limit {
                        return None;
                    }
                    choices.push(vals);
                }
                let mut out = Vec::with_capacity(total);
                let mut cur = Vec::with_capacity(elems.len());
                build_tuples(0, &choices, &mut cur, &mut out);
                Some(out)
            }
            _ => None,
        }
    }

    pub(super) fn infer_subset_type(elems: &[Sv]) -> Res<FiniteType> {
        let cap = MAX_COMPREHENSION_BITS * 4;
        let mut raw = Vec::new();
        for elem in elems {
            match elem {
                Sv::Const(v) => raw.push(v.clone()),
                Sv::Reg(_, ty) | Sv::Place(Place { ty, .. }) => {
                    let vals =
                        Self::ty_domain_values(ty, MAX_COMPREHENSION_BITS).ok_or_else(|| {
                            "set enumeration elements have no small universe".to_string()
                        })?;
                    raw.extend(vals);
                }
            }
            if raw.len() > cap {
                return Err("set enumeration exceeds the supported bitset limit".to_string());
            }
        }
        let members = tla_layout::enumerate(&Value::set(raw, false)).map_err(|e| e.to_string())?;
        if members.len() > MAX_COMPREHENSION_BITS {
            return Err("set enumeration exceeds the supported bitset limit".to_string());
        }
        let elem_ty = checked_from_values(&members)?;
        FiniteType::subset(elem_ty, members).map_err(|e| e.to_string())
    }

    pub(super) fn sv_fits_members(sv: &Sv, members: &[Value]) -> Res<bool> {
        match sv {
            Sv::Const(v) => Ok(position_of(members, v)? != ABSENT),
            Sv::Reg(_, ty) | Sv::Place(Place { ty, .. }) => {
                let Some(vals) = Self::ty_domain_values(ty, MAX_COMPREHENSION_BITS) else {
                    return Ok(false);
                };
                for v in &vals {
                    if position_of(members, v)? == ABSENT {
                        return Ok(false);
                    }
                }
                Ok(true)
            }
        }
    }

    pub fn eval_set_enum(&mut self, args: &[Nid], env: &Env, want: Option<&FiniteType>) -> Res<Sv> {
        let strict = !self.lenient_set;
        if strict && args.is_empty() {
            return Ok(Sv::Const(Value::set(Vec::new(), true)));
        }
        if !strict {
            let ty = want.ok_or_else(|| "a set enumeration without a typed context".to_string())?;
            if ty.slots() > 1 {
                return self.bitset_enum_mode(args, env, ty, false);
            }
            let (_, members) = Self::subset_members(ty)?;
            let mask = self.with_scratch_scope(|cx| {
                let mut elems = Vec::with_capacity(args.len());
                for &arg in args {
                    elems.push(cx.with_lenient_set(false, |cx| cx.val(arg, env, None))?);
                }
                check_elems_comparable(&elems)?;
                let mut mask = cx.b.konst(0);
                for element in &elems {
                    if let Some(bit) = cx.bit_of(element, &members)? {
                        mask = cx.bit_set_mode(mask, bit, false);
                    }
                }
                Ok(mask)
            })?;
            return Ok(Sv::Reg(mask, ty.clone()));
        }
        let mut elems = Vec::with_capacity(args.len());
        for &arg in args {
            elems.push(self.with_lenient_set(false, |cx| cx.val(arg, env, None))?);
        }
        check_elems_comparable(&elems)?;
        let use_want = match want {
            Some(ty) if matches!(ty.kind(), Kind::Subset { .. }) => {
                let (_, members) = Self::subset_members_any(ty)?;
                let mut all_fit = true;
                for elem in &elems {
                    if !Self::sv_fits_members(elem, &members)? {
                        all_fit = false;
                        break;
                    }
                }
                (all_fit || self.allows_soft()).then(|| ty.clone())
            }
            _ => None,
        };
        let ty = match use_want {
            Some(ty) => ty,
            None => Self::infer_subset_type(&elems)?,
        };
        let (_, members) = Self::subset_members_any(&ty)?;
        if ty.slots() > 1 {
            let dst = self.scratch_place(&ty);
            self.zeroed(&dst, 0, ty.slots());
            let one = self.b.konst(1);
            for element in &elems {
                match self.bit_of(element, &members)? {
                    Some(bit) if !self.allows_soft() => {
                        if !Self::sv_fits_members(element, &members)? {
                            return Err(
                                "set element may lie outside the typed universe".to_string()
                            );
                        }
                        self.bitset_set_bit(&dst, bit)?;
                    }
                    Some(bit) => self.bitset_set_bit(&dst, bit)?,
                    None if !self.allows_soft() => {
                        return Err("set element may lie outside the typed universe".to_string());
                    }
                    None => self.soft_violation(one),
                }
            }
            return Ok(Sv::Place(dst));
        }
        let mut mask = self.b.konst(0);
        for element in &elems {
            let next = match self.bit_of(element, &members)? {
                Some(bit) if !self.allows_soft() => {
                    if !Self::sv_fits_members(element, &members)? {
                        return Err("set element may lie outside the typed universe".to_string());
                    }
                    self.bit_set_mode(mask, bit, true)
                }
                Some(bit) => self.bit_set_mode(mask, bit, true),
                None if !self.allows_soft() => {
                    return Err("set element may lie outside the typed universe".to_string());
                }
                None => {
                    let always = self.b.konst(1);
                    self.soft_violation(always);
                    mask
                }
            };
            mask = next;
        }
        Ok(Sv::Reg(mask, ty))
    }
}
