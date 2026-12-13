use tla_sema::graph::Nid;
use tla_value::error::VResult;
use tla_value::Value;

use crate::callstack::set_source;
use crate::context::Context;
use crate::opcode::*;
use crate::state::State;
use crate::tool::ToolInner;

impl ToolInner {
    #[inline]
    pub(super) fn eval_in_op(
        &self,
        lhs_nid: Nid,
        rhs_nid: Nid,
        c: &Context,
        s0: &State,
        s1: Option<&State>,
        control: i32,
    ) -> VResult<bool> {
        if !crate::callstack::recording_threads() && !crate::coverage::enabled() {
            if let Some(lhs_info) = self.info(lhs_nid) {
                if lhs_info.opcode() == OPCODE_TUP && !crate::tool::ir_stats::enabled() {
                    if let Some(res) =
                        self.try_eval_tuple_in_set(lhs_nid, rhs_nid, c, s0, s1, control)?
                    {
                        return Ok(res);
                    }
                }
            }
            if let Some(rhs_info) = self.info(rhs_nid) {
                if let Some(bs) = rhs_info.bit_set {
                    return self.eval_in_with_bitset(lhs_nid, rhs_nid, bs, c, s0, s1, control);
                } else if rhs_info.opcode() == OPCODE_SOF {
                    if let Some(res) =
                        self.try_eval_in_set_of_fcns(lhs_nid, rhs_nid, c, s0, s1, control)?
                    {
                        return Ok(res);
                    }
                } else if rhs_info.opcode() == OPCODE_SE
                    && rhs_info.literal.is_none()
                    && !crate::tool::ir_stats::enabled()
                {
                    if let Some(res) =
                        self.try_eval_in_small_enum(lhs_nid, rhs_nid, c, s0, s1, control)?
                    {
                        return Ok(res);
                    }
                } else if rhs_info.kind == tla_sema::ast::OP_APPL_KIND && rhs_info.opcode() == 0 {
                    let appl = self.sema.op_appl(rhs_nid);
                    if appl.operands.is_empty() && !c.may_bind(appl.operator) {
                        if let Some(op_info) = self.info(appl.operator) {
                            if op_info.kind != tla_sema::ast::VARIABLE_DECL_KIND {
                                if let Some(bs) = op_info.bit_set {
                                    return self.eval_in_with_bitset(
                                        lhs_nid, rhs_nid, bs, c, s0, s1, control,
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }
        if let Some(arg1) = self.eval_borrowed(lhs_nid, c, s0, s1, control)? {
            if let Some(arg2) = self.eval_borrowed(rhs_nid, c, s0, s1, control)? {
                return arg2.member(arg1);
            }
            let arg2 = self.eval(rhs_nid, c, s0, s1, control)?;
            return arg2.member(arg1);
        }
        let arg1 = self.eval(lhs_nid, c, s0, s1, control)?;
        if let Some(arg2) = self.eval_borrowed(rhs_nid, c, s0, s1, control)? {
            return arg2.member(&arg1);
        }
        let arg2 = self.eval(rhs_nid, c, s0, s1, control)?;
        arg2.member(&arg1)
    }

    fn eval_in_with_bitset(
        &self,
        lhs_nid: Nid,
        rhs_nid: Nid,
        bs: crate::tool::bitset::BitSet64,
        c: &Context,
        s0: &State,
        s1: Option<&State>,
        control: i32,
    ) -> VResult<bool> {
        let elem_owned;
        let elem = match self.eval_borrowed(lhs_nid, c, s0, s1, control)? {
            Some(v) => v,
            None => {
                elem_owned = self.eval(lhs_nid, c, s0, s1, control)?;
                &elem_owned
            }
        };
        if let Some(hit) = bs.contains(elem) {
            return Ok(hit);
        }
        if let Some(rhs) = self.eval_borrowed(rhs_nid, c, s0, s1, control)? {
            return rhs.member(elem);
        }
        let rhs = self.eval(rhs_nid, c, s0, s1, control)?;
        rhs.member(elem)
    }

    #[inline]
    pub(super) fn rhs_bit_set(
        &self,
        rhs_nid: Nid,
        c: &Context,
    ) -> Option<crate::tool::bitset::BitSet64> {
        let rhs_info = self.info(rhs_nid)?;
        if let Some(bs) = rhs_info.bit_set {
            return Some(bs);
        }
        if rhs_info.kind == tla_sema::ast::OP_APPL_KIND && rhs_info.opcode() == 0 {
            let appl = self.sema.op_appl(rhs_nid);
            if !appl.operands.is_empty() || c.may_bind(appl.operator) {
                return None;
            }
            let op_info = self.info(appl.operator)?;
            if op_info.kind == tla_sema::ast::VARIABLE_DECL_KIND {
                return None;
            }
            return op_info.bit_set;
        }
        None
    }

    fn try_eval_in_set_of_fcns(
        &self,
        lhs_nid: Nid,
        rhs_nid: Nid,
        c: &Context,
        s0: &State,
        s1: Option<&State>,
        control: i32,
    ) -> VResult<Option<bool>> {
        let rhs_args = &self.sema.op_appl(rhs_nid).operands;
        if rhs_args.len() != 2 {
            return Ok(None);
        }
        let elem_owned;
        let elem = match self.eval_borrowed(lhs_nid, c, s0, s1, control)? {
            Some(v) => v,
            None => {
                elem_owned = self.eval(lhs_nid, c, s0, s1, control)?;
                &elem_owned
            }
        };
        let dom_owned;
        let dom = match self.eval_borrowed(rhs_args[0], c, s0, s1, control)? {
            Some(v) => v,
            None => {
                dom_owned = self.eval(rhs_args[0], c, s0, s1, control)?;
                &dom_owned
            }
        };
        let rng_owned;
        let rng = match self.eval_borrowed(rhs_args[1], c, s0, s1, control)? {
            Some(v) => v,
            None => {
                rng_owned = self.eval(rhs_args[1], c, s0, s1, control)?;
                &rng_owned
            }
        };
        tla_value::lazy::SetOfFcns::check_member_direct(elem, dom, rng).map(Some)
    }

    fn try_eval_tuple_in_set(
        &self,
        lhs_nid: Nid,
        rhs_nid: Nid,
        c: &Context,
        s0: &State,
        s1: Option<&State>,
        control: i32,
    ) -> VResult<Option<bool>> {
        let tup_args = &self.sema.op_appl(lhs_nid).operands;
        let arity = tup_args.len();
        if arity == 2 {
            let borrowed0 = self.eval_borrowed(tup_args[0], c, s0, s1, control)?;
            let own0 = match borrowed0 {
                Some(_) => None,
                None => Some(self.eval(tup_args[0], c, s0, s1, control)?),
            };
            let borrowed1 = self.eval_borrowed(tup_args[1], c, s0, s1, control)?;
            let own1 = match borrowed1 {
                Some(_) => None,
                None => Some(self.eval(tup_args[1], c, s0, s1, control)?),
            };
            let rhs_owned;
            let rhs = match self.eval_borrowed(rhs_nid, c, s0, s1, control)? {
                Some(v) => v,
                None => {
                    rhs_owned = self.eval(rhs_nid, c, s0, s1, control)?;
                    &rhs_owned
                }
            };
            if let Value::Set(set) = rhs {
                let ref0 = borrowed0.unwrap_or_else(|| own0.as_ref().expect("evaluated"));
                let ref1 = borrowed1.unwrap_or_else(|| own1.as_ref().expect("evaluated"));
                if let Some(hit) = set.member_tuple(&[ref0, ref1])? {
                    return Ok(Some(hit));
                }
            }
            let v0 = match own0 {
                Some(v) => v,
                None => borrowed0.expect("evaluated").clone(),
            };
            let v1 = match own1 {
                Some(v) => v,
                None => borrowed1.expect("evaluated").clone(),
            };
            let tup = set_source(lhs_nid, Value::tuple(vec![v0, v1]));
            return rhs.member(&tup).map(Some);
        }
        if arity == 0 || arity > 4 {
            return Ok(None);
        }
        let mut borrowed: [Option<&Value>; 4] = [None; 4];
        let mut owned: [Option<Value>; 4] = [None, None, None, None];
        for (i, &arg) in tup_args.iter().enumerate() {
            if let Some(v) = self.eval_borrowed(arg, c, s0, s1, control)? {
                borrowed[i] = Some(v);
            } else {
                owned[i] = Some(self.eval(arg, c, s0, s1, control)?);
            }
        }
        let rhs_owned;
        let rhs = match self.eval_borrowed(rhs_nid, c, s0, s1, control)? {
            Some(v) => v,
            None => {
                rhs_owned = self.eval(rhs_nid, c, s0, s1, control)?;
                &rhs_owned
            }
        };
        if let Value::Set(set) = rhs {
            let mut refs: [&Value; 4] = [&Value::Undef; 4];
            for i in 0..arity {
                refs[i] = match borrowed[i] {
                    Some(v) => v,
                    None => owned[i].as_ref().expect("evaluated"),
                };
            }
            if let Some(hit) = set.member_tuple(&refs[..arity])? {
                return Ok(Some(hit));
            }
        }
        let mut vals = Vec::with_capacity(arity);
        for i in 0..arity {
            if let Some(v) = owned[i].take() {
                vals.push(v);
            } else {
                vals.push(borrowed[i].expect("evaluated").clone());
            }
        }
        let tup = set_source(lhs_nid, Value::tuple(vals));
        rhs.member(&tup).map(Some)
    }

    fn try_eval_in_small_enum(
        &self,
        lhs_nid: Nid,
        rhs_nid: Nid,
        c: &Context,
        s0: &State,
        s1: Option<&State>,
        control: i32,
    ) -> VResult<Option<bool>> {
        let se_args = &self.sema.op_appl(rhs_nid).operands;
        let len = se_args.len();
        if len == 0 || len > 4 {
            return Ok(None);
        }
        let elem_owned;
        let elem = match self.eval_borrowed(lhs_nid, c, s0, s1, control)? {
            Some(v) => v,
            None => {
                elem_owned = self.eval(lhs_nid, c, s0, s1, control)?;
                &elem_owned
            }
        };
        let mut borrowed: [Option<&Value>; 4] = [None; 4];
        let mut owned: [Option<Value>; 4] = [None, None, None, None];
        for i in 0..len {
            if let Some(v) = self.eval_borrowed(se_args[i], c, s0, s1, control)? {
                borrowed[i] = Some(v);
            } else {
                owned[i] = Some(self.eval(se_args[i], c, s0, s1, control)?);
            }
        }
        let mut refs: [&Value; 4] = [&Value::Undef; 4];
        for i in 0..len {
            refs[i] = match borrowed[i] {
                Some(v) => v,
                None => owned[i].as_ref().expect("evaluated"),
            };
        }
        let fast = match elem {
            Value::Int(x) if refs[..len].iter().all(|v| matches!(v, Value::Int(_))) => Some(
                refs[..len]
                    .iter()
                    .any(|v| matches!(v, Value::Int(y) if y == x)),
            ),
            Value::Bool(x) if refs[..len].iter().all(|v| matches!(v, Value::Bool(_))) => Some(
                refs[..len]
                    .iter()
                    .any(|v| matches!(v, Value::Bool(y) if y == x)),
            ),
            Value::Str(x) if refs[..len].iter().all(|v| matches!(v, Value::Str(_))) => Some(
                refs[..len]
                    .iter()
                    .any(|v| matches!(v, Value::Str(y) if y == x)),
            ),
            Value::Model(x)
                if refs[..len]
                    .iter()
                    .all(|v| matches!(v, Value::Model(m) if m.ty == x.ty)) =>
            {
                Some(
                    refs[..len]
                        .iter()
                        .any(|v| matches!(v, Value::Model(m) if m.val == x.val)),
                )
            }
            _ => None,
        };
        if fast.is_some() {
            return Ok(fast);
        }
        let mut vals = Vec::with_capacity(len);
        for i in 0..len {
            if let Some(v) = owned[i].take() {
                vals.push(v);
            } else {
                vals.push(borrowed[i].expect("evaluated").clone());
            }
        }
        let set = set_source(rhs_nid, Value::set(vals, false));
        set.member(elem).map(Some)
    }
}
