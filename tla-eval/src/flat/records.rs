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
        Sv::Const(value) => FiniteType::from_set(&Value::set(vec![value.clone()], true))
            .map_err(|error| error.to_string()),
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
            let sv = self.val(value, env, hint.as_ref())?;
            named.push((name, sv));
        }
        let ty = match want {
            Some(ty) if matches!(ty.kind(), Kind::Record(_)) => ty.clone(),
            _ => {
                let mut fields = Vec::with_capacity(named.len());
                for (name, sv) in &named {
                    fields.push(Field {
                        name: *name,
                        ty: infer(sv)?,
                    });
                }
                FiniteType::record(fields).map_err(|error| error.to_string())?
            }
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
            parts.push(self.val(arg, env, hint.as_ref())?);
        }
        let ty = match want {
            Some(ty) if matches!(ty.kind(), Kind::Tuple(_)) => ty.clone(),
            _ => {
                let elems: Res<Vec<FiniteType>> = parts.iter().map(infer).collect();
                FiniteType::tuple(elems?).map_err(|error| error.to_string())?
            }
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
