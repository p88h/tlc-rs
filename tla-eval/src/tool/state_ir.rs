use tla_intern::Tok;
use tla_sema::graph::Nid;
use tla_value::lazy::SetOfFcns;
use tla_value::Value;

use crate::state::State;
use crate::tool::bitset::BitSet64;
use crate::tool::state_ir_ext::eval_sso_empty;
use crate::tool::state_ir_inline::{
    eval_quant, select_compound_ref, select_record_ref, slots_unchanged,
};
use crate::tool::state_ir_val::ExtIr;

pub(super) const MAX_REGS: usize = 24;

#[inline]
pub(super) fn sym_bit(nid: Nid) -> u64 {
    1u64 << (nid.0.wrapping_mul(0x9E37_79B1) >> 26)
}

#[derive(Debug, Clone)]
pub(crate) struct CompiledPred {
    pub(super) root: BoolIr,
    pub(crate) sym_mask: u64,
    pub(crate) uses_prime: bool,
}

#[derive(Debug, Clone)]
pub(super) enum BoolIr {
    Const(bool),
    FromVal(Box<ValIr>),
    Not(Box<BoolIr>),
    And(Box<[BoolIr]>),
    Or(Box<[BoolIr]>),
    BitAnd(Box<[BoolIr]>),
    BitOr(Box<[BoolIr]>),
    Implies(Box<BoolIr>, Box<BoolIr>),
    Equiv(Box<BoolIr>, Box<BoolIr>),
    If(Box<BoolIr>, Box<BoolIr>, Box<BoolIr>),
    Case {
        arms: Box<[(BoolIr, BoolIr)]>,
        other: Option<Box<BoolIr>>,
    },
    Let {
        reg: u8,
        val: Box<ValIr>,
        body: Box<BoolIr>,
    },
    Eq(Box<ValIr>, Box<ValIr>),
    Neq(Box<ValIr>, Box<ValIr>),
    In(Box<ValIr>, Box<ValIr>),
    NotIn(Box<ValIr>, Box<ValIr>),
    SubsetEq(Box<ValIr>, Box<ValIr>),
    Guard(Box<BoolIr>, Box<BoolIr>),
    SsoEmpty {
        reg: u8,
        bound: QuantIr,
        body: Box<BoolIr>,
        negate: bool,
    },
    InBitSet {
        expr: Box<ValIr>,
        set: BitSet64,
        invert: bool,
    },
    InSetOfFcns {
        elem: Box<ValIr>,
        dom: Box<ValIr>,
        rng: Box<ValIr>,
    },
    Lt(Box<ValIr>, Box<ValIr>),
    Le(Box<ValIr>, Box<ValIr>),
    Gt(Box<ValIr>, Box<ValIr>),
    Geq(Box<ValIr>, Box<ValIr>),
    IsFinite(Box<ValIr>),
    UnchangedSlots(Box<[u16]>),
    SquareAct {
        act: Box<BoolIr>,
        slots: Box<[u16]>,
    },
    AngleAct {
        act: Box<BoolIr>,
        slots: Box<[u16]>,
    },
    Quant {
        forall: bool,
        reg: u8,
        bound: QuantIr,
        body: Box<BoolIr>,
    },
}

#[derive(Debug, Clone)]
pub(super) enum QuantIr {
    Range(Box<ValIr>, Box<ValIr>),
    Set(Box<ValIr>),
    SetDiff(Box<ValIr>, Box<ValIr>),
}

#[derive(Debug, Clone)]
pub(super) enum ValIr {
    Const(Value),
    Reg(u8),
    StateVar(u16),
    PrimedVar(u16),
    FromBool(Box<BoolIr>),
    If(Box<BoolIr>, Box<ValIr>, Box<ValIr>),
    Case {
        arms: Box<[(BoolIr, ValIr)]>,
        other: Option<Box<ValIr>>,
    },
    Let {
        reg: u8,
        val: Box<ValIr>,
        body: Box<ValIr>,
    },
    FcnApply(Box<ValIr>, Box<ValIr>),
    RcdSelect(Box<ValIr>, Tok),
    Add(Box<ValIr>, Box<ValIr>),
    Sub(Box<ValIr>, Box<ValIr>),
    Mul(Box<ValIr>, Box<ValIr>),
    Div(Box<ValIr>, Box<ValIr>),
    Mod(Box<ValIr>, Box<ValIr>),
    Neg(Box<ValIr>),
    Cardinality(Box<ValIr>),
    SeqLen(Box<ValIr>),
    Interval(Box<ValIr>, Box<ValIr>),
    Guard(Box<BoolIr>, Box<ValIr>),
    Ext(Box<ExtIr>),
}

pub(super) struct EvalEnv<'a> {
    pub(super) s0: &'a State,
    pub(super) s1: Option<&'a State>,
    pub(super) regs: &'a mut [Value],
}

pub(super) enum RefOrOwned<'a> {
    Ref(&'a Value),
    Owned(Value),
}

impl<'a> std::ops::Deref for RefOrOwned<'a> {
    type Target = Value;

    #[inline]
    fn deref(&self) -> &Value {
        match self {
            RefOrOwned::Ref(r) => r,
            RefOrOwned::Owned(v) => v,
        }
    }
}

impl<'a> RefOrOwned<'a> {
    #[inline]
    pub(super) fn into_owned(self) -> Value {
        match self {
            RefOrOwned::Ref(r) => r.clone(),
            RefOrOwned::Owned(v) => v,
        }
    }
}

impl CompiledPred {
    #[inline]
    pub(crate) fn eval(&self, s0: &State, s1: Option<&State>) -> Option<bool> {
        if self.uses_prime && s1.is_none() {
            return None;
        }
        let mut regs = [const { Value::Null }; MAX_REGS];
        let mut env = EvalEnv {
            s0,
            s1,
            regs: &mut regs,
        };
        self.root.eval(&mut env)
    }

    pub(crate) fn unshared_copy(&self) -> CompiledPred {
        self.clone()
    }
}

impl BoolIr {
    pub(super) fn is_direct_atom(&self) -> bool {
        match self {
            BoolIr::Const(_) => true,
            BoolIr::Not(inner) => inner.is_direct_atom(),
            BoolIr::InBitSet { expr, .. } => expr.is_direct(),
            BoolIr::Lt(a, b) | BoolIr::Le(a, b) | BoolIr::Gt(a, b) | BoolIr::Geq(a, b) => {
                a.is_direct() && b.is_direct()
            }
            _ => false,
        }
    }

    pub(super) fn eval(&self, env: &mut EvalEnv<'_>) -> Option<bool> {
        match self {
            BoolIr::Const(b) => Some(*b),
            BoolIr::FromVal(v) => match &*v.eval_ref(env)? {
                Value::Bool(b) => Some(*b),
                _ => None,
            },
            BoolIr::Not(inner) => Some(!inner.eval(env)?),
            BoolIr::And(items) => {
                for item in items.iter() {
                    if !item.eval(env)? {
                        return Some(false);
                    }
                }
                Some(true)
            }
            BoolIr::Or(items) => {
                for item in items.iter() {
                    if item.eval(env)? {
                        return Some(true);
                    }
                }
                Some(false)
            }
            BoolIr::BitAnd(atoms) => {
                let mut acc = 1u8;
                for atom in atoms.iter() {
                    acc &= u8::from(atom.eval(env)?);
                }
                Some(acc != 0)
            }
            BoolIr::BitOr(atoms) => {
                let mut acc = 0u8;
                for atom in atoms.iter() {
                    acc |= u8::from(atom.eval(env)?);
                }
                Some(acc != 0)
            }
            BoolIr::Implies(lhs, rhs) => {
                if !lhs.eval(env)? {
                    Some(true)
                } else {
                    rhs.eval(env)
                }
            }
            BoolIr::Equiv(lhs, rhs) => Some(lhs.eval(env)? == rhs.eval(env)?),
            BoolIr::If(cond, t_br, e_br) => {
                if cond.eval(env)? {
                    t_br.eval(env)
                } else {
                    e_br.eval(env)
                }
            }
            BoolIr::Case { arms, other } => {
                for (guard, arm_body) in arms.iter() {
                    if guard.eval(env)? {
                        return arm_body.eval(env);
                    }
                }
                other.as_ref()?.eval(env)
            }
            BoolIr::Let { reg, val, body } => {
                let bound = val.eval_ref(env)?.into_owned();
                env.regs[*reg as usize] = bound;
                let res = body.eval(env);
                env.regs[*reg as usize] = Value::Null;
                res
            }
            BoolIr::Eq(a, b) => {
                let va = a.eval_ref(env)?;
                let vb = b.eval_ref(env)?;
                if va.same_object(&vb) {
                    return Some(true);
                }
                va.equals(&vb).ok()
            }
            BoolIr::Neq(a, b) => {
                let va = a.eval_ref(env)?;
                let vb = b.eval_ref(env)?;
                if va.same_object(&vb) {
                    return Some(false);
                }
                va.equals(&vb).ok().map(|eq| !eq)
            }
            BoolIr::In(a, b) => {
                let va = a.eval_ref(env)?;
                let vb = b.eval_ref(env)?;
                vb.member(&va).ok()
            }
            BoolIr::NotIn(a, b) => {
                let va = a.eval_ref(env)?;
                let vb = b.eval_ref(env)?;
                vb.member(&va).ok().map(|m| !m)
            }
            BoolIr::SubsetEq(a, b) => {
                let va = a.eval_ref(env)?;
                let vb = b.eval_ref(env)?;
                va.is_subset_eq(&vb).ok().flatten()
            }
            BoolIr::Guard(cond, body) => {
                if !cond.eval(env)? {
                    return None;
                }
                body.eval(env)
            }
            BoolIr::SsoEmpty {
                reg,
                bound,
                body,
                negate,
            } => eval_sso_empty(*reg as usize, bound, body, *negate, env),
            BoolIr::InBitSet { expr, set, invert } => {
                let v = expr.eval_ref(env)?;
                set.contains(&v).map(|hit| hit ^ *invert)
            }
            BoolIr::InSetOfFcns { elem, dom, rng } => {
                let ve = elem.eval_ref(env)?;
                let vd = dom.eval_ref(env)?;
                let vr = rng.eval_ref(env)?;
                SetOfFcns::check_member_direct(&ve, &vd, &vr).ok()
            }
            BoolIr::Lt(a, b) => Some(a.eval_int(env)? < b.eval_int(env)?),
            BoolIr::Le(a, b) => Some(a.eval_int(env)? <= b.eval_int(env)?),
            BoolIr::Gt(a, b) => Some(a.eval_int(env)? > b.eval_int(env)?),
            BoolIr::Geq(a, b) => Some(a.eval_int(env)? >= b.eval_int(env)?),
            BoolIr::IsFinite(a) => match &*a.eval_ref(env)? {
                Value::Set(_) | Value::Interval(_) => Some(true),
                other => other.is_finite().ok(),
            },
            BoolIr::UnchangedSlots(slots) => slots_unchanged(env, slots),
            BoolIr::SquareAct { act, slots } => {
                if act.eval(env)? {
                    return Some(true);
                }
                slots_unchanged(env, slots)
            }
            BoolIr::AngleAct { act, slots } => {
                if !act.eval(env)? {
                    return Some(false);
                }
                slots_unchanged(env, slots).map(|eq| !eq)
            }
            BoolIr::Quant {
                forall,
                reg,
                bound,
                body,
            } => eval_quant(*forall, *reg as usize, bound, body, env),
        }
    }
}

#[inline]
fn floor_div_i32(x: i32, y: i32) -> Option<i32> {
    if y == 0 || (x == i32::MIN && y == -1) {
        return None;
    }
    let mut q = x.wrapping_div(y);
    if ((x < 0) != (y < 0)) && q.wrapping_mul(y) != x {
        q -= 1;
    }
    Some(q)
}

impl ValIr {
    #[inline]
    pub(super) fn is_direct(&self) -> bool {
        matches!(
            self,
            ValIr::Const(_) | ValIr::Reg(_) | ValIr::StateVar(_) | ValIr::PrimedVar(_)
        )
    }

    #[inline]
    pub(super) fn eval_int(&self, env: &mut EvalEnv<'_>) -> Option<i32> {
        match self {
            ValIr::Const(Value::Int(v)) => Some(*v),
            ValIr::Reg(r) => match &env.regs[*r as usize] {
                Value::Int(v) => Some(*v),
                _ => None,
            },
            ValIr::StateVar(slot) => match env.s0.value_ref_at(*slot as usize)?? {
                Value::Int(v) => Some(*v),
                _ => None,
            },
            ValIr::PrimedVar(slot) => match env.s1?.value_ref_at(*slot as usize)?? {
                Value::Int(v) => Some(*v),
                _ => None,
            },
            ValIr::If(cond, t_br, e_br) => {
                if cond.eval(env)? {
                    t_br.eval_int(env)
                } else {
                    e_br.eval_int(env)
                }
            }
            ValIr::Case { arms, other } => {
                for (guard, arm_body) in arms.iter() {
                    if guard.eval(env)? {
                        return arm_body.eval_int(env);
                    }
                }
                other.as_ref()?.eval_int(env)
            }
            ValIr::Let { reg, val, body } => {
                let bound = val.eval_ref(env)?.into_owned();
                env.regs[*reg as usize] = bound;
                let res = body.eval_int(env);
                env.regs[*reg as usize] = Value::Null;
                res
            }
            ValIr::Add(a, b) => a.eval_int(env)?.checked_add(b.eval_int(env)?),
            ValIr::Sub(a, b) => a.eval_int(env)?.checked_sub(b.eval_int(env)?),
            ValIr::Mul(a, b) => a.eval_int(env)?.checked_mul(b.eval_int(env)?),
            ValIr::Div(a, b) => floor_div_i32(a.eval_int(env)?, b.eval_int(env)?),
            ValIr::Neg(a) => a.eval_int(env)?.checked_neg(),
            ValIr::Cardinality(a) => match &*a.eval_ref(env)? {
                Value::Set(s) => i32::try_from(s.size().ok()?).ok(),
                Value::Interval(i) => i.size().ok(),
                _ => None,
            },
            ValIr::SeqLen(a) => match &*a.eval_ref(env)? {
                Value::Tuple(t) => i32::try_from(t.elems.len()).ok(),
                _ => None,
            },
            ValIr::Guard(cond, body) => {
                if !cond.eval(env)? {
                    return None;
                }
                body.eval_int(env)
            }
            _ => match &*self.eval_ref(env)? {
                Value::Int(v) => Some(*v),
                _ => None,
            },
        }
    }

    pub(super) fn eval_ref<'a, 's: 'a>(&'a self, env: &mut EvalEnv<'s>) -> Option<RefOrOwned<'a>> {
        let s0 = env.s0;
        let s1 = env.s1;
        match self {
            ValIr::Const(v) => Some(RefOrOwned::Ref(v)),
            ValIr::Reg(r) => {
                let v = &env.regs[*r as usize];
                if matches!(v, Value::Null | Value::Ext(_)) {
                    None
                } else {
                    Some(RefOrOwned::Owned(v.clone()))
                }
            }
            ValIr::StateVar(slot) => {
                let v = s0.value_ref_at(*slot as usize)??;
                if matches!(v, Value::Ext(_)) {
                    None
                } else {
                    Some(RefOrOwned::Ref(v))
                }
            }
            ValIr::PrimedVar(slot) => {
                let v = s1?.value_ref_at(*slot as usize)??;
                if matches!(v, Value::Ext(_)) {
                    None
                } else {
                    Some(RefOrOwned::Ref(v))
                }
            }
            ValIr::FromBool(b) => Some(RefOrOwned::Owned(Value::Bool(b.eval(env)?))),
            ValIr::If(cond, t_br, e_br) => {
                if cond.eval(env)? {
                    t_br.eval_ref(env)
                } else {
                    e_br.eval_ref(env)
                }
            }
            ValIr::Case { arms, other } => {
                for (guard, arm_body) in arms.iter() {
                    if guard.eval(env)? {
                        return arm_body.eval_ref(env);
                    }
                }
                other.as_ref()?.eval_ref(env)
            }
            ValIr::Let { reg, val, body } => {
                let bound = val.eval_ref(env)?.into_owned();
                env.regs[*reg as usize] = bound;
                let res = body.eval_ref(env).map(RefOrOwned::into_owned);
                env.regs[*reg as usize] = Value::Null;
                res.map(RefOrOwned::Owned)
            }
            ValIr::FcnApply(f_ir, k_ir) => {
                let k = k_ir.eval_ref(env)?.into_owned();
                match f_ir.eval_ref(env)? {
                    RefOrOwned::Ref(f_ref) => select_compound_ref(f_ref, &k).map(RefOrOwned::Ref),
                    RefOrOwned::Owned(f_val) => {
                        select_compound_ref(&f_val, &k).map(|v| RefOrOwned::Owned(v.clone()))
                    }
                }
            }
            ValIr::RcdSelect(r_ir, tok) => match r_ir.eval_ref(env)? {
                RefOrOwned::Ref(r_ref) => select_record_ref(r_ref, *tok).map(RefOrOwned::Ref),
                RefOrOwned::Owned(r_val) => {
                    select_record_ref(&r_val, *tok).map(|v| RefOrOwned::Owned(v.clone()))
                }
            },
            ValIr::Add(_, _)
            | ValIr::Sub(_, _)
            | ValIr::Mul(_, _)
            | ValIr::Div(_, _)
            | ValIr::Neg(_)
            | ValIr::Cardinality(_)
            | ValIr::SeqLen(_) => Some(RefOrOwned::Owned(Value::Int(self.eval_int(env)?))),
            ValIr::Mod(a, b) => {
                let (x, y) = (a.eval_int(env)?, b.eval_int(env)?);
                if y <= 0 {
                    return None;
                }
                let rem = x.wrapping_rem(y);
                Some(RefOrOwned::Owned(Value::Int(if rem < 0 {
                    rem + y
                } else {
                    rem
                })))
            }
            ValIr::Interval(lo_ir, hi_ir) => {
                let lo = lo_ir.eval_int(env)?;
                let hi = hi_ir.eval_int(env)?;
                Some(RefOrOwned::Owned(Value::interval(lo, hi)))
            }
            ValIr::Guard(cond, body) => {
                if !cond.eval(env)? {
                    return None;
                }
                body.eval_ref(env)
            }
            ValIr::Ext(ext) => ext.eval(env).map(RefOrOwned::Owned),
        }
    }
}
