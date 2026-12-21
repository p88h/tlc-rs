use tla_flat::BinOp;
use tla_layout::{Domain, FiniteType, Kind};
use tla_value::Value;

use super::convert::{domain_position, plan, Conv};
use super::cx::{scalar_kind, Cx, Index};
use super::expr::join_ty;
use super::logic::type_of;
use super::value::{Place, Res, Sv};

pub(super) fn variants_of(ty: &FiniteType) -> Option<&[FiniteType]> {
    match ty.kind() {
        Kind::Union(variants) => Some(variants),
        _ => None,
    }
}

fn class(kind: &Kind) -> u8 {
    match kind {
        Kind::Bool | Kind::Int { .. } | Kind::Enum(_) => 0,
        Kind::Subset { .. } => 1,
        Kind::Union(_) => 3,
        _ => 2,
    }
}

fn overlaps(a: &FiniteType, b: &FiniteType) -> bool {
    match (a.kind(), b.kind()) {
        (Kind::Union(va), _) => va.iter().any(|v| overlaps(v, b)),
        (_, Kind::Union(vb)) => vb.iter().any(|v| overlaps(a, v)),
        (Kind::Bool, Kind::Bool) => true,
        (Kind::Int { low: a, high: b }, Kind::Int { low: c, high: d }) => a <= d && c <= b,
        (Kind::Enum(x), Kind::Enum(y)) => x.elems().iter().any(|v| y.index_of(v).is_some()),
        (Kind::Enum(u), Kind::Int { low, high }) | (Kind::Int { low, high }, Kind::Enum(u)) => u
            .elems()
            .iter()
            .any(|v| matches!(v, Value::Int(n) if n >= low && n <= high)),
        (Kind::Enum(u), Kind::Bool) | (Kind::Bool, Kind::Enum(u)) => {
            u.elems().iter().any(|v| matches!(v, Value::Bool(_)))
        }
        (Kind::Bool, Kind::Int { .. }) | (Kind::Int { .. }, Kind::Bool) => false,
        (Kind::Record(x), Kind::Record(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(f, g)| f.name == g.name)
        }
        (x, y) => class(x) == class(y),
    }
}

fn fits(from: &FiniteType, to: &FiniteType) -> bool {
    from.same_as(to)
        || (from.slots() == 1
            && to.slots() == 1
            && scalar_kind(from)
            && scalar_kind(to)
            && matches!(
                plan(from, to),
                Some(Conv::Id | Conv::Table(_) | Conv::Shifted(..))
            ))
}

fn can_hold_str(ty: &FiniteType) -> bool {
    match ty.kind() {
        Kind::Enum(u) => u.elems().iter().any(|v| matches!(v, Value::Str(_))),
        Kind::Union(vs) => vs.iter().any(can_hold_str),
        _ => false,
    }
}

fn can_hold_int(ty: &FiniteType) -> bool {
    match ty.kind() {
        Kind::Int { .. } => true,
        Kind::Enum(u) => u.elems().iter().any(|v| matches!(v, Value::Int(_))),
        Kind::Union(vs) => vs.iter().any(can_hold_int),
        _ => false,
    }
}

pub(super) fn is_bool_variant(ty: &FiniteType) -> bool {
    match ty.kind() {
        Kind::Bool | Kind::Union(_) => true,
        Kind::Enum(u) => u.elems().iter().any(|v| matches!(v, Value::Bool(_))),
        _ => false,
    }
}

pub(super) fn is_int_variant(ty: &FiniteType) -> bool {
    match ty.kind() {
        Kind::Int { .. } | Kind::Union(_) => true,
        Kind::Enum(u) => u.elems().iter().any(|v| matches!(v, Value::Int(_))),
        _ => false,
    }
}

pub(super) fn is_set_variant(ty: &FiniteType) -> bool {
    match ty.kind() {
        Kind::Subset { .. } | Kind::Union(_) => true,
        Kind::Enum(u) => u.elems().iter().any(super::set_lit::is_set_value),
        _ => false,
    }
}

pub(super) fn domain_accepts_variant(domain: &Domain, ty: &FiniteType) -> bool {
    match (domain, ty.kind()) {
        (Domain::Interval { low, high }, Kind::Int { low: lo, high: hi }) => {
            lo <= high && low <= hi
        }
        (Domain::Interval { low, high }, Kind::Enum(u)) => u
            .elems()
            .iter()
            .any(|v| matches!(v, Value::Int(n) if n >= low && n <= high)),
        (Domain::Interval { .. }, Kind::Union(_)) => true,
        (Domain::Interval { .. }, _) => false,
        (Domain::Keys(_), Kind::Enum(u)) => u
            .elems()
            .iter()
            .any(|v| domain_position(domain, v).is_some()),
        (Domain::Keys(keys), Kind::Int { low, high }) => keys
            .elems()
            .iter()
            .any(|v| matches!(v, Value::Int(n) if n >= low && n <= high)),
        (Domain::Keys(keys), Kind::Bool) => {
            keys.elems().iter().any(|v| matches!(v, Value::Bool(_)))
        }
        (Domain::Keys(keys), Kind::Subset { .. }) => {
            keys.elems().iter().any(super::set_lit::is_set_value)
        }
        (Domain::Keys(keys), Kind::Record(_)) => keys
            .elems()
            .iter()
            .any(|v| matches!(v, Value::Record(_) | Value::Fcn(_))),
        (Domain::Keys(keys), Kind::Tuple(_) | Kind::Seq { .. }) => keys
            .elems()
            .iter()
            .any(|v| matches!(v, Value::Tuple(_) | Value::Fcn(_) | Value::Str(_))),
        (Domain::Keys(keys), Kind::Fcn { .. }) => keys.elems().iter().any(|v| {
            matches!(
                v,
                Value::Record(_) | Value::Tuple(_) | Value::Fcn(_) | Value::Str(_)
            )
        }),
        (Domain::Keys(_), Kind::Union(_)) => true,
    }
}

fn applies(ty: &FiniteType, key: &Sv) -> bool {
    match (ty.kind(), key) {
        (Kind::Record(fields), Sv::Const(Value::Str(name))) => {
            fields.iter().any(|field| field.name == *name)
        }
        (Kind::Tuple(elems), Sv::Const(Value::Int(number))) => {
            usize::try_from(*number).is_ok_and(|at| (1..=elems.len()).contains(&at))
        }
        (Kind::Fcn { domain, .. }, Sv::Const(value)) => domain_position(domain, value).is_some(),
        (Kind::Seq { .. }, Sv::Const(Value::Int(number))) => *number >= 1,
        (Kind::Record(_), Sv::Reg(_, kt) | Sv::Place(Place { ty: kt, .. })) => can_hold_str(kt),
        (Kind::Tuple(_), Sv::Reg(_, kt) | Sv::Place(Place { ty: kt, .. })) => can_hold_int(kt),
        (Kind::Fcn { .. } | Kind::Seq { .. }, Sv::Reg(..) | Sv::Place(_)) => true,
        (Kind::Enum(u), _) => u
            .elems()
            .iter()
            .any(|v| matches!(v, Value::Record(_) | Value::Tuple(_) | Value::Fcn(_))),
        (Kind::Union(vs), _) => vs.iter().any(|v| applies(v, key)),
        _ => false,
    }
}

impl Cx<'_> {
    pub fn narrow(
        want: Option<&FiniteType>,
        fit: impl Fn(&FiniteType) -> bool,
    ) -> Option<FiniteType> {
        let ty = want?;
        let Some(variants) = variants_of(ty) else {
            return Some(ty.clone());
        };
        let mut hits = variants.iter().filter(|variant| fit(variant));
        match (hits.next(), hits.next()) {
            (Some(only), None) => Some(only.clone()),
            _ => Some(ty.clone()),
        }
    }

    pub fn enter_variant(&mut self, dst: &Place, at: usize, from: &FiniteType) -> Res<Place> {
        let variants = variants_of(&dst.ty).ok_or_else(|| "internal: union type".to_string())?;
        if variants[..at].iter().any(|earlier| overlaps(from, earlier)) {
            return Err("a value that two variants of the union could hold".to_string());
        }
        let variant = variants[at].clone();
        let tag = self.b.konst(at as i64);
        self.b.store(dst.addr(), tag);
        let used = 1 + variant.slots();
        self.zeroed(dst, used, dst.ty.slots() - used);
        Ok(self.place_at(dst, Index::Static(1), 1, variant))
    }

    pub fn store_union(&mut self, dst: &Place, sv: &Sv) -> Res<()> {
        let from = type_of(sv).ok_or_else(|| "internal: constant in a union store".to_string())?;
        let variants = variants_of(&dst.ty).ok_or_else(|| "internal: union type".to_string())?;
        let at = variants
            .iter()
            .position(|variant| fits(&from, variant))
            .ok_or_else(|| "the value fits no variant of the union".to_string())?;
        let payload = self.enter_variant(dst, at, &from)?;
        self.store_sv(&payload, sv)
    }

    pub fn pick(&mut self, sv: &Sv, accept: impl Fn(&FiniteType) -> bool) -> Res<Sv> {
        let Sv::Place(place) = sv else {
            return Ok(sv.clone());
        };
        let Some(variants) = variants_of(&place.ty) else {
            return Ok(sv.clone());
        };
        if variants.iter().any(|v| matches!(v.kind(), Kind::Union(_))) {
            return Err("nested union value is not compiled".to_string());
        }
        let hits: Vec<usize> = (0..variants.len())
            .filter(|&at| accept(&variants[at]))
            .collect();
        let [at] = hits[..] else {
            return Err("a union value whose variant its use does not fix".to_string());
        };
        let variant = variants[at].clone();
        self.expect_tag(place, at);
        Ok(Sv::Place(self.place_at(
            place,
            Index::Static(1),
            1,
            variant,
        )))
    }

    fn expect_tag(&mut self, place: &Place, at: usize) {
        let tag = self.b.load(place.addr());
        let want = self.b.konst(at as i64);
        let other = self.b.bin(BinOp::Ne, tag, want);
        self.b.trap_if(
            other,
            "a union value holds another variant than its use needs",
        );
    }

    pub fn union_apply(&mut self, place: &Place, key: &Sv) -> Res<Sv> {
        let variants = variants_of(&place.ty)
            .ok_or_else(|| "internal: union type".to_string())?
            .to_vec();
        if variants.iter().any(|v| matches!(v.kind(), Kind::Union(_))) {
            return Err("nested union value is not compiled".to_string());
        }
        let live: Vec<usize> = (0..variants.len())
            .filter(|&at| applies(&variants[at], key))
            .collect();
        if live.is_empty() {
            return Err("no variant of the union accepts this selection".to_string());
        }
        if let [only] = live[..] {
            self.expect_tag(place, only);
            let payload = self.place_at(place, Index::Static(1), 1, variants[only].clone());
            return self.apply(&Sv::Place(payload), key);
        }
        let tag = self.b.load(place.addr());
        let mut arms = Vec::new();
        for &at in &live {
            let payload = self.place_at(place, Index::Static(1), 1, variants[at].clone());
            let (ops, sv) = self.capture_into(|cx| cx.apply(&Sv::Place(payload), key))?;
            arms.push((at, ops, sv));
        }
        let mut ty: Option<FiniteType> = None;
        for (_, _, sv) in &arms {
            let found =
                type_of(sv).ok_or_else(|| "a union selection without a type".to_string())?;
            ty = Some(match ty {
                Some(prior) => join_ty(None, &prior, &found)?,
                None => found,
            });
        }
        let ty = ty.ok_or_else(|| "a union without variants".to_string())?;
        let out = self.scratch_place(&ty);
        let mut missed = self.b.konst(1);
        for (at, mut ops, sv) in arms {
            let want = self.b.konst(at as i64);
            let hit = self.b.bin(BinOp::Eq, tag, want);
            let (store, ()) = self.capture_into(|cx| cx.store_sv(&out, &sv))?;
            ops.extend(store);
            self.push_if(hit, ops, Vec::new());
            let other = self.b.bin(BinOp::Ne, tag, want);
            missed = self.b.bin(BinOp::And, missed, other);
        }
        self.b.trap_if(
            missed,
            "a union value holds a variant the selection does not fit",
        );
        Ok(Sv::Place(out))
    }
}
