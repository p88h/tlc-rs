use tla_intern::Tok;
use tla_layout::{Field, FiniteType, Kind};
use tla_sema::graph::Nid;
use tla_value::Value;

use super::cx::{Cx, Index};
use super::value::{Env, Place, Res, Sv};
use crate::obj::Obj;

fn infer(sv: &Sv) -> Res<FiniteType> {
    match sv {
        Sv::Reg(_, ty) => Ok(ty.clone()),
        Sv::Place(place) => Ok(place.ty.clone()),
        Sv::Const(value) => {
            let ty = FiniteType::from_set(&Value::set(vec![value.clone()], true))
                .map_err(|error| error.to_string())?;
            super::cmp_guard::validate_type_self_comparable(&ty)?;
            Ok(ty)
        }
    }
}

fn ty_fits_ty(from: &FiniteType, target: &FiniteType) -> bool {
    if from.same_as(target) {
        return true;
    }
    if matches!(target.kind(), Kind::Union(vs) if vs.iter().any(|v| ty_fits_ty(from, v))) {
        return true;
    }
    if matches!(from.kind(), Kind::Subset { .. }) && matches!(target.kind(), Kind::Subset { .. }) {
        return Cx::subset_fits(from, target);
    }
    matches!(
        super::convert::plan(from, target),
        Some(
            super::convert::Conv::Id
                | super::convert::Conv::Table(_)
                | super::convert::Conv::Shifted(..)
        )
    )
}

fn sv_fits_ty(sv: &Sv, target: &FiniteType) -> Res<bool> {
    match sv {
        Sv::Const(v) => Ok(super::convert::encode_opt(target, v)?.is_some()),
        Sv::Reg(_, from) | Sv::Place(Place { ty: from, .. }) => Ok(ty_fits_ty(from, target)),
    }
}

impl Cx<'_> {
    fn field_name(&self, node: Nid) -> Res<Tok> {
        match self
            .tool
            .info(node)
            .and_then(|info| info.tail.as_ref())
            .cloned()
        {
            Some(Obj::Value(Value::Str(tok))) => Ok(tok),
            _ => match self.tool.tool_object(node) {
                Some(Obj::Value(Value::Str(tok))) => Ok(tok),
                _ => Err("a record field without a name".to_string()),
            },
        }
    }

    pub fn record_val(&mut self, args: &[Nid], env: &Env, want: Option<&FiniteType>) -> Res<Sv> {
        let mut pairs = Vec::with_capacity(args.len());
        for &pair in args {
            let operands = self.tool.sema.op_appl(pair).operands.clone();
            if operands.len() != 2 {
                return Err("a record field without a value".to_string());
            }
            pairs.push((self.field_name(operands[0])?, operands[1]));
        }
        let narrowed = Self::narrow(want, |variant| match variant.kind() {
            Kind::Record(fields) => {
                fields.len() == pairs.len()
                    && fields
                        .iter()
                        .all(|f| pairs.iter().any(|(n, _)| *n == f.name))
            }
            _ => false,
        });
        let want = narrowed.as_ref();
        let mut named = Vec::with_capacity(args.len());
        for (name, value) in pairs {
            let hint = match want.map(FiniteType::kind) {
                Some(Kind::Record(fields)) => fields
                    .iter()
                    .find(|field| field.name == name)
                    .map(|field| field.ty.clone()),
                _ => None,
            };
            let sv = if hint.as_ref().is_some_and(super::cmp_check::contains_subset) {
                self.with_no_flags(|cx| cx.val(value, env, hint.as_ref()))?
            } else {
                self.val(value, env, hint.as_ref())?
            };
            named.push((name, sv));
        }
        let want_fits = match want {
            Some(ty) => match ty.kind() {
                Kind::Record(fields) if fields.len() == named.len() => {
                    let mut ok = true;
                    for field in fields {
                        let Some((_, sv)) = named.iter().find(|(n, _)| *n == field.name) else {
                            ok = false;
                            break;
                        };
                        if !sv_fits_ty(sv, &field.ty)? {
                            ok = false;
                            break;
                        }
                    }
                    ok
                }
                _ => false,
            },
            None => false,
        };
        let use_want = want_fits
            || (self.allows_soft()
                && want.is_some_and(|ty| {
                    matches!(ty.kind(), Kind::Record(_)) && !super::cmp_check::contains_subset(ty)
                }));
        let ty = if use_want {
            want.cloned()
                .ok_or_else(|| "internal: record type".to_string())?
        } else {
            let mut fields = Vec::with_capacity(named.len());
            for (name, sv) in &named {
                fields.push(Field {
                    name: *name,
                    ty: infer(sv)?,
                });
            }
            FiniteType::record(fields).map_err(|error| error.to_string())?
        };
        let Kind::Record(fields) = ty.kind() else {
            return Err("a record built for a type that is not a record".to_string());
        };
        let dst = self.scratch_place(&ty);
        let mut at = 0usize;
        for field in fields {
            let Some((_, sv)) = named.iter().find(|(name, _)| *name == field.name) else {
                return Err("a record constructor misses a field of the type".to_string());
            };
            let place = Place {
                ty: field.ty.clone(),
                ..self.place_at(&dst, Index::Static(at), 1, field.ty.clone())
            };
            self.store_sv(&place, sv)?;
            at += field.ty.slots();
        }
        if named.len() != fields.len() {
            return Err("a record constructor with fields the type does not have".to_string());
        }
        Ok(Sv::Place(dst))
    }

    pub fn tuple_val(&mut self, args: &[Nid], env: &Env, want: Option<&FiniteType>) -> Res<Sv> {
        let narrowed = Self::narrow(want, |variant| match variant.kind() {
            Kind::Seq { .. } => true,
            Kind::Tuple(elems) => elems.len() == args.len(),
            _ => false,
        });
        let want = narrowed.as_ref();
        if let Some(ty) = want.filter(|ty| matches!(ty.kind(), Kind::Seq { .. })) {
            return self.seq_literal(args, env, ty);
        }
        let mut parts = Vec::with_capacity(args.len());
        for (at, &arg) in args.iter().enumerate() {
            let hint = match want.map(FiniteType::kind) {
                Some(Kind::Tuple(elems)) => elems.get(at).cloned(),
                _ => None,
            };
            let part = if hint.as_ref().is_some_and(super::cmp_check::contains_subset) {
                self.with_no_flags(|cx| cx.val(arg, env, hint.as_ref()))?
            } else {
                self.val(arg, env, hint.as_ref())?
            };
            parts.push(part);
        }
        let want_fits = match want {
            Some(ty) => match ty.kind() {
                Kind::Tuple(elems) if elems.len() == parts.len() => {
                    let mut ok = true;
                    for (elem, sv) in elems.iter().zip(&parts) {
                        if !sv_fits_ty(sv, elem)? {
                            ok = false;
                            break;
                        }
                    }
                    ok
                }
                _ => false,
            },
            None => false,
        };
        let use_want = want_fits
            || (self.allows_soft()
                && want.is_some_and(|ty| {
                    matches!(ty.kind(), Kind::Tuple(_)) && !super::cmp_check::contains_subset(ty)
                }));
        let ty = if use_want {
            want.cloned()
                .ok_or_else(|| "internal: tuple type".to_string())?
        } else {
            let elems: Res<Vec<FiniteType>> = parts.iter().map(infer).collect();
            FiniteType::tuple(elems?).map_err(|error| error.to_string())?
        };
        let Kind::Tuple(elems) = ty.kind() else {
            return Err("a tuple built for a type that is not a tuple".to_string());
        };
        if elems.len() != parts.len() {
            return Err("a tuple with another length than its type".to_string());
        }
        let dst = self.scratch_place(&ty);
        let mut at = 0usize;
        for (elem, sv) in elems.iter().zip(&parts) {
            let place = self.place_at(&dst, Index::Static(at), 1, elem.clone());
            self.store_sv(&place, sv)?;
            at += elem.slots();
        }
        Ok(Sv::Place(dst))
    }
}
