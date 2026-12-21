use std::collections::HashSet;

use tla_flat::{BinOp, Op, Reg, Region, UnOp};
use tla_layout::{FiniteType, Kind, StateLayout};
use tla_sema::ast::*;
use tla_sema::graph::Nid;
use tla_value::Value;

use super::builder::Builder;
use super::convert::{
    canonical_scalar, encode_all, encode_one, encode_opt, partial, plan, Conv, ABSENT,
};
use super::fold::{is_foldable_value, materialize_foldable};
use super::value::{Env, Place, Res, Sv};
use crate::context::Context;
use crate::obj::Obj;
use crate::state::State;
use crate::tool::ToolInner;

pub(super) const AT: Nid = Nid(u32::MAX - 3);
pub(super) const MAX_DEPTH: usize = 160;

pub(super) enum Resolved {
    Value(Sv),
    Body(Nid, Env),
}

pub(super) struct Cx<'a> {
    pub tool: &'a ToolInner,
    pub layout: &'a StateLayout,
    pub vars: Vec<Nid>,
    pub con: Context,
    pub substituted: HashSet<Nid>,
    pub b: Builder,
    pub assigned: u64,
    pub mult: Option<Reg>,
    pub empty: State,
    pub depth: usize,
    pub flags: Vec<Reg>,
    pub in_action: bool,
    pub sink: Option<(Reg, u32)>,
    pub label: String,
    pub loop_depth: usize,
    pub lenient_set: bool,
    pub suppress_soft: bool,
    pub subset_vars: u64,
    pub var_flags: Vec<Option<Reg>>,
    pub active_var: Option<usize>,
    pub purity: super::purity::FoldPurity,
}

impl<'a> Cx<'a> {
    pub fn new(
        tool: &'a ToolInner,
        layout: &'a StateLayout,
        vars: Vec<Nid>,
        substituted: HashSet<Nid>,
    ) -> Cx<'a> {
        let var_count = vars.len();
        let purity = super::purity::FoldPurity::build(tool, &substituted);
        Cx {
            tool,
            layout,
            vars,
            con: Context::empty(),
            substituted,
            b: Builder::new(),
            assigned: 0,
            mult: None,
            empty: tool.empty_state(),
            depth: 0,
            flags: Vec::new(),
            in_action: false,
            sink: None,
            label: String::new(),
            loop_depth: 0,
            lenient_set: false,
            suppress_soft: false,
            subset_vars: 0,
            var_flags: vec![None; var_count],
            active_var: None,
            purity,
        }
    }

    pub fn deeper(&mut self) -> Res<()> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err("the expression nests deeper than the compiler allows".to_string());
        }
        Ok(())
    }

    pub fn shallower(&mut self) {
        self.depth = self.depth.saturating_sub(1);
    }

    pub fn full_mask(&self) -> u64 {
        match self.vars.len() {
            64 => u64::MAX,
            n => (1u64 << n) - 1,
        }
    }

    pub fn var_index(&self, op: Nid) -> Option<usize> {
        self.vars.iter().position(|&var| var == op)
    }

    pub fn var_place(&self, index: usize, primed: bool) -> Place {
        let var = &self.layout.vars()[index];
        let (region, base) = match (primed, self.sink) {
            (true, Some((_, scratch))) => (Region::Scratch, scratch + var.offset as u32),
            (true, None) => (Region::Next, var.offset as u32),
            (false, _) => (Region::State, var.offset as u32),
        };
        Place::new(region, base, var.ty.clone())
    }

    pub fn var_name(&self, index: usize) -> String {
        self.tool.node_text(self.vars[index])
    }

    pub fn bool_ty() -> FiniteType {
        FiniteType::bool()
    }

    pub fn resolve(&mut self, op: Nid, env: &Env, primed: bool) -> Res<Resolved> {
        if let Some((node, scope)) = env.lazy(op) {
            return Ok(Resolved::Body(node, scope));
        }
        if env.op(op).is_some() {
            return Err(format!(
                "the operator {} needs arguments",
                self.tool.node_text(op)
            ));
        }
        if let Some(sv) = env.find(op) {
            return Ok(Resolved::Value(sv.clone()));
        }
        if let Some(Obj::Value(value)) = self.con.lookup_ref(op) {
            if is_foldable_value(value) {
                return Ok(Resolved::Value(Sv::Const(value.clone())));
            }
        }
        if let Some(index) = self.var_index(op) {
            if primed && (self.assigned >> index) & 1 == 0 {
                return Err(format!(
                    "{}' is read before the action assigns it",
                    self.var_name(index)
                ));
            }
            return Ok(Resolved::Value(Sv::Place(self.var_place(index, primed))));
        }
        if self.substituted.contains(&op) {
            return Err("the operator sits under an INSTANCE substitution".to_string());
        }
        match self.tool.lookup(op, &Context::empty(), false) {
            Obj::Value(value) => {
                let impure_sp =
                    crate::values::SetPredValue::of(&value).is_some() && !self.purity.is_pure(op);
                if !impure_sp {
                    if let Some(value) = materialize_foldable(value) {
                        if is_foldable_value(&value) {
                            return Ok(Resolved::Value(Sv::Const(value)));
                        }
                    }
                }
                Err(format!(
                    "the symbol {} has no value",
                    self.tool.node_text(op)
                ))
            }
            Obj::Node(node) => {
                let target = if node == op { op } else { node };
                if self.tool.sema.kind(target) != USER_DEFINED_OP_KIND {
                    return Err(format!(
                        "the symbol {} has no value",
                        self.tool.node_text(op)
                    ));
                }
                let def = self.tool.sema.op_def(target);
                if def.let_in_level > 0 && (def.in_recursive || def.in_recursive_section) {
                    return Err("a recursive LET operator is not compiled yet".to_string());
                }
                if def.params.as_ref().is_some_and(|p| !p.is_empty()) || def.body.is_null() {
                    return Err(format!(
                        "the operator {} needs arguments",
                        self.tool.node_text(op)
                    ));
                }
                Ok(Resolved::Body(def.body, Env::default()))
            }
        }
    }

    pub fn user_op_body(&mut self, op: Nid, args: &[Nid], env: &Env) -> Res<(Nid, Env)> {
        if let Some((params, body, scope)) = env.op(op) {
            if params.len() != args.len() {
                return Err(format!(
                    "the operator {} got the wrong number of arguments",
                    self.tool.node_text(op)
                ));
            }
            let mut callee = scope;
            for (param, &arg) in params.iter().zip(args) {
                callee = match self.fold(arg, env) {
                    Some(value) => callee.bind(*param, Sv::Const(value)),
                    None => callee.bind_lazy(*param, arg, env.clone()),
                };
            }
            return Ok((body, callee));
        }
        if self.substituted.contains(&op) {
            return Err("the operator sits under an INSTANCE substitution".to_string());
        }
        if self.tool.sema.kind(op) != USER_DEFINED_OP_KIND
            || !matches!(
                self.tool.lookup(op, &Context::empty(), false),
                Obj::Node(n) if n == op
            )
        {
            return Err(format!(
                "the operator {} is not a plain definition",
                self.tool.node_text(op)
            ));
        }
        let def = self.tool.sema.op_def(op);
        if def.let_in_level > 0 && (def.in_recursive || def.in_recursive_section) {
            return Err("a recursive LET operator is not compiled yet".to_string());
        }
        let params = def.params.clone().unwrap_or_default();
        if params.len() != args.len()
            || def.body.is_null()
            || params.iter().any(|&p| self.tool.sema.arity(p) != 0)
        {
            return Err(format!(
                "the operator {} takes operator arguments",
                self.tool.node_text(op)
            ));
        }
        let mut callee = Env::default();
        for (param, &arg) in params.iter().zip(args) {
            callee = match self.fold(arg, env) {
                Some(value) => callee.bind(*param, Sv::Const(value)),
                None => callee.bind_lazy(*param, arg, env.clone()),
            };
        }
        Ok((def.body, callee))
    }

    pub fn reg_of(&mut self, sv: &Sv) -> Res<(Reg, FiniteType)> {
        match sv {
            Sv::Reg(reg, ty) => Ok((*reg, ty.clone())),
            Sv::Place(place) if place.ty.slots() == 1 && scalar_kind(&place.ty) => {
                Ok((self.b.load(place.addr()), place.ty.clone()))
            }
            Sv::Place(place) => Err(format!(
                "a value of {} slots cannot sit in a register",
                place.ty.slots()
            )),
            Sv::Const(_) => Err("a constant has no type here".to_string()),
        }
    }

    pub fn reg_in(&mut self, sv: &Sv, ty: &FiniteType) -> Res<Option<Reg>> {
        match sv {
            Sv::Const(value) => Ok(encode_one(ty, value)?.map(|word| self.b.konst(word as i64))),
            other => {
                if let Some(reg) = self.try_bitset_reg_in(other, ty)? {
                    return Ok(Some(reg));
                }
                let (reg, from) = self.reg_of(other)?;
                match plan(&from, ty) {
                    Some(Conv::Range(..)) if !self.allows_soft() => {
                        Err(format!("the value of type {from} does not fit {ty}"))
                    }
                    Some(conv) => Ok(Some(self.convert(reg, conv))),
                    None if matches!(from.kind(), Kind::Subset { .. })
                        && matches!(ty.kind(), Kind::Subset { .. })
                        && (Self::subset_fits(&from, ty) || self.allows_soft()) =>
                    {
                        Ok(Some(self.remap_mask(reg, &from, ty)?))
                    }
                    None if self.allows_soft() => {
                        let conv = partial(&from, ty)
                            .ok_or_else(|| format!("the value of type {from} does not fit {ty}"))?;
                        let index = self.convert(reg, conv);
                        let absent = self.b.konst(ABSENT as i64);
                        let outside = self.b.bin(BinOp::Eq, index, absent);
                        self.soft_violation(outside);
                        let fallback = self.b.konst(canonical_scalar(ty));
                        Ok(Some(self.b.select(outside, fallback, index)))
                    }
                    None => Err(format!("the value of type {from} does not fit {ty}")),
                }
            }
        }
    }

    pub fn convert(&mut self, reg: Reg, conv: Conv) -> Reg {
        match conv {
            Conv::Id => reg,
            Conv::Table(words) => {
                let base = self.b.table(&words);
                self.b
                    .load(tla_flat::Addr::indexed(Region::Const, base, reg, 1))
            }
            Conv::Shifted(low, words) => {
                let base = self.b.table(&words);
                let shift = self.b.konst(-low);
                let index = self.b.bin(BinOp::AddW, reg, shift);
                self.b
                    .load(tla_flat::Addr::indexed(Region::Const, base, index, 1))
            }
            Conv::Range(low, high) => {
                let lo = self.b.konst(i64::from(low));
                let below = self.b.bin(BinOp::Lt, reg, lo);
                let hi = self.b.konst(i64::from(high));
                let above = self.b.bin(BinOp::Gt, reg, hi);
                let either = self.b.bin(BinOp::Or, below, above);
                self.soft_violation(either);
                self.b.select(either, lo, reg)
            }
        }
    }

    pub fn bool_reg(&mut self, sv: &Sv) -> Res<Reg> {
        match sv {
            Sv::Const(Value::Bool(flag)) => Ok(self.b.konst(i64::from(*flag))),
            Sv::Const(_) => Err("a non-boolean constant used as a condition".to_string()),
            other => {
                let other = self.pick(other, super::unions::is_bool_variant)?;
                let (reg, ty) = self.reg_of(&other)?;
                if let Kind::Enum(universe) = ty.kind() {
                    let words: Vec<u64> = universe
                        .elems()
                        .iter()
                        .map(|value| match value {
                            Value::Bool(flag) => u64::from(*flag),
                            _ => 2,
                        })
                        .collect();
                    if words.iter().any(|word| *word < 2) {
                        let all = words.iter().all(|word| *word < 2);
                        let truth = self.convert(reg, Conv::Table(words));
                        if !all {
                            let two = self.b.konst(2);
                            let bad = self.b.bin(BinOp::Eq, truth, two);
                            self.b
                                .trap_if(bad, "a value that is not boolean used as a condition");
                        }
                        return Ok(truth);
                    }
                }
                if matches!(ty.kind(), Kind::Bool) {
                    Ok(reg)
                } else {
                    Err(format!("a value of type {ty} used as a condition"))
                }
            }
        }
    }

    pub fn store_sv(&mut self, dst: &Place, sv: &Sv) -> Res<()> {
        match sv {
            Sv::Const(value) => {
                let words = match encode_opt(&dst.ty, value)? {
                    Some(words) => words,
                    None if self.allows_soft_store(dst) => {
                        self.write_canonical(dst);
                        let always = self.b.konst(1);
                        self.soft_violation(always);
                        return Ok(());
                    }
                    None => return Err(encode_all(&dst.ty, value).err().unwrap_or_default()),
                };
                if let [word] = words[..] {
                    let reg = self.b.konst(word as i64);
                    self.b.store(dst.addr(), reg);
                } else {
                    let base = self.b.table(&words);
                    self.b.copy(
                        dst.addr(),
                        tla_flat::Addr::at(Region::Const, base),
                        words.len() as u32,
                    );
                }
                Ok(())
            }
            Sv::Place(src) if src.ty.same_as(&dst.ty) => {
                self.b.copy(dst.addr(), src.addr(), dst.ty.slots() as u32);
                Ok(())
            }
            other => {
                if matches!(dst.ty.kind(), Kind::Union(_)) {
                    return self.store_union(dst, other);
                }
                if matches!(dst.ty.kind(), Kind::Subset { .. })
                    && super::logic::type_of(other)
                        .is_some_and(|t| matches!(t.kind(), Kind::Subset { .. }))
                {
                    return self.bitset_store(dst, other);
                }
                if dst.ty.slots() != 1 {
                    return Err("a value of another type cannot fill a composite place".to_string());
                }
                let reg = self
                    .reg_in(other, &dst.ty)?
                    .ok_or_else(|| "the value lies outside the target type".to_string())?;
                self.b.store(dst.addr(), reg);
                Ok(())
            }
        }
    }

    pub fn place_at(&mut self, base: &Place, index: Index, stride: usize, ty: FiniteType) -> Place {
        match index {
            Index::Static(at) => Place {
                region: base.region,
                base: base.base + (at * stride) as u32,
                offset: base.offset,
                ty,
            },
            Index::Dynamic(reg) => {
                let scaled = if stride == 1 {
                    reg
                } else {
                    let factor = self.b.konst(stride as i64);
                    self.b.bin(BinOp::MulW, reg, factor)
                };
                let offset = match base.offset {
                    Some(prior) => self.b.bin(BinOp::AddW, prior, scaled),
                    None => scaled,
                };
                Place {
                    region: base.region,
                    base: base.base,
                    offset: Some(offset),
                    ty,
                }
            }
        }
    }

    pub fn scratch_place(&mut self, ty: &FiniteType) -> Place {
        let base = self.b.scratch(ty.slots());
        Place::new(Region::Scratch, base, ty.clone())
    }

    pub fn with_scratch_scope<T>(&mut self, body: impl FnOnce(&mut Self) -> Res<T>) -> Res<T> {
        let mark = self.b.scratch_mark();
        let out = body(self);
        self.b.restore_scratch(mark);
        out
    }

    pub fn not(&mut self, reg: Reg) -> Reg {
        self.b.un(UnOp::Not, reg)
    }

    pub fn capture_flag<T>(&mut self, body: impl FnOnce(&mut Self) -> Res<T>) -> Res<T> {
        let scoped = self.in_action;
        if scoped {
            let flag = self.b.reg();
            self.b.push(Op::Const {
                dst: flag,
                value: 0,
            });
            self.flags.push(flag);
        }
        let out = body(self);
        if scoped {
            if let Some(flag) = self.flags.pop() {
                if out.is_ok() {
                    let message = format!("a value left the state layout in {}", self.label);
                    self.b.trap_if(flag, &message);
                }
            }
        }
        out
    }

    pub fn with_path_flag<T>(&mut self, body: impl FnOnce(&mut Self) -> Res<T>) -> Res<T> {
        let scoped = self.in_action;
        if scoped {
            let flag = self.b.reg();
            self.b.push(Op::Const {
                dst: flag,
                value: 0,
            });
            self.flags.push(flag);
        }
        let out = body(self);
        if scoped {
            self.flags.pop();
        }
        out
    }

    pub fn capture_path<T>(&mut self, body: impl FnOnce(&mut Self) -> Res<T>) -> Res<(Vec<Op>, T)> {
        self.capture_into(|cx| cx.with_path_flag(body))
    }

    pub fn check_flags(&mut self) {
        let flags = self.flags.clone();
        for flag in flags {
            let message = format!("a value left the state layout in {}", self.label);
            self.b.trap_if(flag, &message);
        }
    }

    pub fn push_if(&mut self, cond: Reg, then: Vec<Op>, els: Vec<Op>) {
        self.b.push(Op::If { cond, then, els });
    }
}

pub(super) enum Index {
    Static(usize),
    Dynamic(Reg),
}

pub(super) fn scalar_kind(ty: &FiniteType) -> bool {
    matches!(
        ty.kind(),
        Kind::Bool | Kind::Int { .. } | Kind::Enum(_) | Kind::Subset { .. }
    )
}
