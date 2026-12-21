use tla_flat::{BinOp, Reg, UnOp};
use tla_layout::{FiniteType, Kind};
use tla_sema::graph::{Data, Nid};
use tla_value::Value;

use super::cmp_check::check_elems_comparable;
use super::cx::{Cx, Resolved};
use super::logic::type_of;
use super::value::{Env, Res, Sv};
use crate::opcode::*;

pub(super) fn is_set_value(value: &Value) -> bool {
    matches!(
        value,
        Value::Set(_)
            | Value::Interval(_)
            | Value::Subset(_)
            | Value::SetOfFcns(_)
            | Value::SetOfRcds(_)
            | Value::SetOfTuples(_)
            | Value::Cup(_)
            | Value::Cap(_)
            | Value::Diff(_)
            | Value::Union(_)
    ) || crate::values::SetPredValue::of(value).is_some()
}

impl Cx<'_> {
    pub fn with_lenient_set<T>(
        &mut self,
        lenient: bool,
        body: impl FnOnce(&mut Self) -> Res<T>,
    ) -> Res<T> {
        let saved = self.lenient_set;
        self.lenient_set = lenient;
        let out = body(self);
        self.lenient_set = saved;
        out
    }

    pub fn unwrap_set_wrapper(&mut self, node: Nid, env: &Env) -> Res<(Nid, Env)> {
        self.deeper()?;
        let out = self.unwrap_set_wrapper_inner(node, env);
        self.shallower();
        out
    }

    fn unwrap_set_wrapper_inner(&mut self, node: Nid, env: &Env) -> Res<(Nid, Env)> {
        if self.fold(node, env).is_some() {
            return Ok((node, env.clone()));
        }
        match &self.tool.sema.node(node).data {
            Data::Label(label) => self.unwrap_set_wrapper(label.body, env),
            Data::LetIn(let_in) => match self.bind_lets(let_in, env) {
                Ok(inner) => self.unwrap_set_wrapper(let_in.body, &inner),
                Err(_) => Ok((node, env.clone())),
            },
            Data::OpAppl(appl) if self.tool.op_code_of(appl.operator) == 0 => {
                let op = appl.operator;
                let args = appl.operands.clone();
                if args.is_empty() {
                    if let Some((body, scope)) = env.lazy(op) {
                        return self.unwrap_set_wrapper(body, &scope);
                    }
                    if let Ok(Resolved::Body(body, inner)) = self.resolve(op, env, false) {
                        return self.unwrap_set_wrapper(body, &inner);
                    }
                } else if self.std_method(op).is_none() {
                    if let Ok((body, callee)) = self.user_op_body(op, &args, env) {
                        return self.unwrap_set_wrapper(body, &callee);
                    }
                }
                Ok((node, env.clone()))
            }
            _ => Ok((node, env.clone())),
        }
    }

    pub fn is_enum_node_env(&mut self, node: Nid, env: &Env) -> Res<bool> {
        let (core, core_env) = self.unwrap_set_wrapper(node, env)?;
        match &self.tool.sema.node(core).data {
            Data::OpAppl(appl) => {
                let opcode = self.tool.op_code_of(appl.operator);
                if opcode == OPCODE_SE {
                    return Ok(true);
                }
                if opcode == OPCODE_ITE && appl.operands.len() == 3 {
                    let t = appl.operands[1];
                    let e = appl.operands[2];
                    return Ok(self.is_enum_node_env(t, &core_env)?
                        && self.is_enum_node_env(e, &core_env)?);
                }
                Ok(false)
            }
            _ => Ok(false),
        }
    }

    pub fn unwrap_enum_elems(&mut self, node: Nid, env: &Env) -> Res<Option<(Vec<Nid>, Env)>> {
        let (core, core_env) = self.unwrap_set_wrapper(node, env)?;
        match &self.tool.sema.node(core).data {
            Data::OpAppl(appl) if self.tool.op_code_of(appl.operator) == OPCODE_SE => {
                Ok(Some((appl.operands.clone(), core_env)))
            }
            _ => Ok(None),
        }
    }

    fn elem_in_subset_sv(&mut self, elem: &Sv, sb: &Sv, sb_ty: &FiniteType) -> Res<Reg> {
        if sb_ty.slots() == 0 {
            return Ok(self.b.konst(0));
        }
        match sb {
            Sv::Place(place) if place.ty.slots() > 1 => self.bitset_member_sv(elem, place),
            _ => {
                let (mask, ty) = self.reg_of(sb)?;
                let (_, members) = Self::subset_members(&ty)?;
                match self.bit_of(elem, &members)? {
                    Some(bit) => Ok(self.bit_test(mask, bit)),
                    None => Ok(self.b.konst(0)),
                }
            }
        }
    }

    fn validate_rhs_subset(&mut self, sb: &Sv) -> Res<FiniteType> {
        let ty =
            type_of(sb).ok_or_else(|| "the right side of SUBSETEQ is not a set".to_string())?;
        if !matches!(ty.kind(), Kind::Subset { .. }) {
            return Err("the right side of SUBSETEQ is not a set".to_string());
        }
        if ty.slots() == 1 {
            let _ = Self::subset_members(&ty)?;
        } else if ty.slots() > 1 {
            let _ = Self::subset_members_any(&ty)?;
        }
        Ok(ty)
    }

    fn subseteq_elems_vs_node(&mut self, lhs_elems: &[Sv], b: Nid, env: &Env) -> Res<Reg> {
        if let Some(set_val) = self.fold(b, env) {
            if !is_set_value(&set_val) {
                return Err("the right side of SUBSETEQ is not a set".to_string());
            }
            let mut all = self.b.konst(1);
            for elem in lhs_elems {
                let hit = self.member_const_pub(elem, &set_val)?;
                all = self.b.bin(BinOp::And, all, hit);
            }
            return Ok(all);
        }
        if let Some((rhs_nodes, rhs_env)) = self.unwrap_enum_elems(b, env)? {
            let mut rhs_elems = Vec::with_capacity(rhs_nodes.len());
            for elem in rhs_nodes {
                rhs_elems.push(self.with_lenient_set(false, |cx| cx.val(elem, &rhs_env, None))?);
            }
            check_elems_comparable(&rhs_elems)?;
            let mut all = self.b.konst(1);
            for lhs in lhs_elems {
                let mut found = self.b.konst(0);
                for rhs in &rhs_elems {
                    let hit = self.eq_sv(lhs, rhs, false)?;
                    found = self.b.bin(BinOp::Or, found, hit);
                }
                all = self.b.bin(BinOp::And, all, found);
            }
            return Ok(all);
        }
        let sb = self.with_lenient_set(false, |cx| cx.val(b, env, None))?;
        if let Sv::Const(set_val) = &sb {
            if !is_set_value(set_val) {
                return Err("the right side of SUBSETEQ is not a set".to_string());
            }
            let mut all = self.b.konst(1);
            for elem in lhs_elems {
                let hit = self.member_const_pub(elem, set_val)?;
                all = self.b.bin(BinOp::And, all, hit);
            }
            return Ok(all);
        }
        if type_of(&sb).is_some_and(|t| matches!(t.kind(), Kind::Union(_))) {
            return Err("SUBSETEQ with union right operand is not compiled".to_string());
        }
        let sb = self.pick(&sb, |ty| matches!(ty.kind(), Kind::Subset { .. }))?;
        let sb_ty = self.validate_rhs_subset(&sb)?;
        let mut all = self.b.konst(1);
        for elem in lhs_elems {
            let hit = self.elem_in_subset_sv(elem, &sb, &sb_ty)?;
            all = self.b.bin(BinOp::And, all, hit);
        }
        Ok(all)
    }

    pub fn subseteq_enum_lhs(&mut self, enum_node: Nid, b: Nid, env: &Env) -> Res<Option<Reg>> {
        let (core, core_env) = self.unwrap_set_wrapper(enum_node, env)?;
        if let Data::OpAppl(appl) = &self.tool.sema.node(core).data {
            let opcode = self.tool.op_code_of(appl.operator);
            if opcode == OPCODE_ITE && appl.operands.len() == 3 {
                let (c_n, t_n, e_n) = (appl.operands[0], appl.operands[1], appl.operands[2]);
                if self.is_enum_node_env(t_n, &core_env)?
                    && self.is_enum_node_env(e_n, &core_env)?
                {
                    let cond = self.with_lenient_set(false, |cx| cx.boolean(c_n, &core_env))?;
                    let sb = self.with_lenient_set(false, |cx| cx.val(b, env, None))?;
                    let out = self.b.reg();
                    let (t_ops, ()) = self.capture_into(|cx| {
                        let r = cx.subseteq_enum_vs_sv(t_n, &core_env, &sb)?;
                        cx.b.assign(out, r);
                        Ok(())
                    })?;
                    let (e_ops, ()) = self.capture_into(|cx| {
                        let r = cx.subseteq_enum_vs_sv(e_n, &core_env, &sb)?;
                        cx.b.assign(out, r);
                        Ok(())
                    })?;
                    self.push_if(cond, t_ops, e_ops);
                    return Ok(Some(out));
                }
            }
        }
        let Some((target, lhs_env)) = self.unwrap_enum_elems(core, &core_env)? else {
            return Ok(None);
        };
        let mut lhs_elems = Vec::with_capacity(target.len());
        for elem in target {
            lhs_elems.push(self.with_lenient_set(false, |cx| cx.val(elem, &lhs_env, None))?);
        }
        check_elems_comparable(&lhs_elems)?;
        self.subseteq_elems_vs_node(&lhs_elems, b, env).map(Some)
    }

    fn subseteq_enum_vs_sv(&mut self, enum_node: Nid, enum_env: &Env, sb: &Sv) -> Res<Reg> {
        let (core, core_env) = self.unwrap_set_wrapper(enum_node, enum_env)?;
        if let Data::OpAppl(appl) = &self.tool.sema.node(core).data {
            if self.tool.op_code_of(appl.operator) == OPCODE_ITE && appl.operands.len() == 3 {
                let (c_n, t_n, e_n) = (appl.operands[0], appl.operands[1], appl.operands[2]);
                let cond = self.with_lenient_set(false, |cx| cx.boolean(c_n, &core_env))?;
                let out = self.b.reg();
                let (t_ops, ()) = self.capture_into(|cx| {
                    let r = cx.subseteq_enum_vs_sv(t_n, &core_env, sb)?;
                    cx.b.assign(out, r);
                    Ok(())
                })?;
                let (e_ops, ()) = self.capture_into(|cx| {
                    let r = cx.subseteq_enum_vs_sv(e_n, &core_env, sb)?;
                    cx.b.assign(out, r);
                    Ok(())
                })?;
                self.push_if(cond, t_ops, e_ops);
                return Ok(out);
            }
        }
        let (target, lhs_env) = self
            .unwrap_enum_elems(core, &core_env)?
            .ok_or_else(|| "internal: expected set enumeration".to_string())?;
        let mut lhs_elems = Vec::with_capacity(target.len());
        for elem in target {
            lhs_elems.push(self.with_lenient_set(false, |cx| cx.val(elem, &lhs_env, None))?);
        }
        check_elems_comparable(&lhs_elems)?;
        if let Sv::Const(set_val) = sb {
            if !is_set_value(set_val) {
                return Err("the right side of SUBSETEQ is not a set".to_string());
            }
            let mut all = self.b.konst(1);
            for elem in &lhs_elems {
                let hit = self.member_const_pub(elem, set_val)?;
                all = self.b.bin(BinOp::And, all, hit);
            }
            return Ok(all);
        }
        if type_of(sb).is_some_and(|t| matches!(t.kind(), Kind::Union(_))) {
            return Err("SUBSETEQ with union right operand is not compiled".to_string());
        }
        let sb = self.pick(sb, |ty| matches!(ty.kind(), Kind::Subset { .. }))?;
        let sb_ty = self.validate_rhs_subset(&sb)?;
        let mut all = self.b.konst(1);
        for elem in &lhs_elems {
            let hit = self.elem_in_subset_sv(elem, &sb, &sb_ty)?;
            all = self.b.bin(BinOp::And, all, hit);
        }
        Ok(all)
    }

    pub fn equal_enum_side(&mut self, a: Nid, b: Nid, env: &Env, negate: bool) -> Res<Option<Reg>> {
        let a_enum = self.is_enum_node_env(a, env)?;
        let b_enum = self.is_enum_node_env(b, env)?;
        let (enum_nid, other_nid) = match (a_enum, b_enum) {
            (true, false) => (a, b),
            (false, true) => (b, a),
            _ => return Ok(None),
        };
        let mark = self.b.scratch_mark();
        let (other_ops, other) = match self
            .capture_into(|cx| cx.with_lenient_set(false, |cx| cx.val(other_nid, env, None)))
        {
            Ok(pair) => pair,
            Err(err) => {
                self.b.restore_scratch(mark);
                return Err(err);
            }
        };
        let Some(other_ty) = type_of(&other) else {
            self.b.restore_scratch(mark);
            return Ok(None);
        };
        if !matches!(other_ty.kind(), Kind::Subset { .. }) {
            self.b.restore_scratch(mark);
            return Ok(None);
        }
        for op in other_ops {
            self.b.push(op);
        }
        let res = self.equal_enum_node_vs_subset(enum_nid, env, &other, &other_ty);
        self.b.restore_scratch(mark);
        let same = res?;
        Ok(Some(if negate {
            self.b.un(UnOp::Not, same)
        } else {
            same
        }))
    }

    fn equal_enum_node_vs_subset(
        &mut self,
        enum_nid: Nid,
        env: &Env,
        other: &Sv,
        other_ty: &FiniteType,
    ) -> Res<Reg> {
        let (core, core_env) = self.unwrap_set_wrapper(enum_nid, env)?;
        if let Data::OpAppl(appl) = &self.tool.sema.node(core).data {
            if self.tool.op_code_of(appl.operator) == OPCODE_ITE && appl.operands.len() == 3 {
                let (c_n, t_n, e_n) = (appl.operands[0], appl.operands[1], appl.operands[2]);
                let cond = self.with_lenient_set(false, |cx| cx.boolean(c_n, &core_env))?;
                let out = self.b.reg();
                let (t_ops, ()) = self.capture_into(|cx| {
                    let r = cx.equal_enum_node_vs_subset(t_n, &core_env, other, other_ty)?;
                    cx.b.assign(out, r);
                    Ok(())
                })?;
                let (e_ops, ()) = self.capture_into(|cx| {
                    let r = cx.equal_enum_node_vs_subset(e_n, &core_env, other, other_ty)?;
                    cx.b.assign(out, r);
                    Ok(())
                })?;
                self.push_if(cond, t_ops, e_ops);
                return Ok(out);
            }
        }
        let (target, e_env) = self
            .unwrap_enum_elems(core, &core_env)?
            .ok_or_else(|| "internal: expected set enumeration".to_string())?;
        let mut elems = Vec::with_capacity(target.len());
        for elem in target {
            elems.push(self.with_lenient_set(false, |cx| cx.val(elem, &e_env, None))?);
        }
        check_elems_comparable(&elems)?;
        let mut all_in = self.b.konst(1);
        for elem in &elems {
            let hit = self.elem_in_subset_sv(elem, other, other_ty)?;
            all_in = self.b.bin(BinOp::And, all_in, hit);
        }
        if other_ty.slots() == 0 {
            return Ok(all_in);
        }
        let (_, members) = Self::subset_members_any(other_ty)?;
        let eq_mask = self.with_scratch_scope(|cx| {
            let enum_sv = if other_ty.slots() == 1 {
                let mut mask = cx.b.konst(0);
                for elem in &elems {
                    if let Some(bit) = cx.bit_of(elem, &members)? {
                        mask = cx.bit_set_mode(mask, bit, false);
                    }
                }
                Sv::Reg(mask, other_ty.clone())
            } else {
                let dst = cx.scratch_place(other_ty);
                cx.zeroed(&dst, 0, other_ty.slots());
                let one = cx.b.konst(1);
                for elem in &elems {
                    if let Some(bit) = cx.bit_of(elem, &members)? {
                        cx.bitset_set_bit_if(&dst, bit, one)?;
                    }
                }
                Sv::Place(dst)
            };
            cx.eq_sv(other, &enum_sv, false)
        })?;
        Ok(self.b.bin(BinOp::And, all_in, eq_mask))
    }
}
