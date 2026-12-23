use std::collections::HashSet;

use tla_sema::ast::*;
use tla_sema::graph::{Data, Nid};
use tla_value::error::VResult;
use tla_value::Value;

use crate::context::Context;
use crate::obj::Obj;
use crate::opcode::*;
use crate::state::State;
use crate::tool::bitset::BitSet64;
use crate::tool::let_guards::{expr_uses_only_mask, is_non_branching_guard};
use crate::tool::strict_analysis::{scan_infallible_prefix_u64, Leaves};
use crate::tool::ToolInner;
use crate::values::LazyValue;

#[derive(Clone, Copy)]
pub(crate) struct DirectFcn {
    pub body: Nid,
    pub arity: u8,
    pub formals: [Nid; 4],
    pub domains: [Nid; 4],
}

#[derive(Clone, Copy)]
pub(crate) struct LetGuardPlan {
    pub prefix_len: u16,
    pub post_strict_mask: u64,
    pub skip_lazy_mask: u64,
    pub all_zero_arg_pure: bool,
}

pub(super) fn detect_direct_fcn(
    tool: &ToolInner,
    op_def: Nid,
    substituted: &HashSet<Nid>,
) -> Option<DirectFcn> {
    if substituted.contains(&op_def) {
        return None;
    }
    let def = tool.sema.op_def(op_def);
    if !def.params.as_ref().is_none_or(Vec::is_empty) || def.body.is_null() {
        return None;
    }
    if tool.sema.kind(def.body) != OP_APPL_KIND {
        return None;
    }
    let appl = tool.sema.op_appl(def.body);
    let opcode = tool.op_code_of(appl.operator);
    if (opcode != OPCODE_FC && opcode != OPCODE_NRFS) || appl.operands.len() != 1 {
        return None;
    }
    let bvars = appl.bounded_bound_symbols.as_ref()?;
    let tuple_ors = appl.tuple_ors.as_ref()?;
    if bvars.len() != appl.ranges.len()
        || tuple_ors.len() != appl.ranges.len()
        || tuple_ors.iter().any(|&t| t)
    {
        return None;
    }
    let mut formals = [Nid::NULL; 4];
    let mut domains = [Nid::NULL; 4];
    let mut arity = 0usize;
    for (group, &dom) in bvars.iter().zip(&appl.ranges) {
        for &sym in group {
            if arity >= 4 {
                return None;
            }
            formals[arity] = sym;
            domains[arity] = dom;
            arity += 1;
        }
    }
    if arity == 0 {
        return None;
    }
    Some(DirectFcn {
        body: appl.operands[0],
        arity: arity as u8,
        formals,
        domains,
    })
}

pub(super) fn detect_let_plan(
    tool: &ToolInner,
    let_node: Nid,
    pure_mask: u64,
    strict_mask: u64,
    substituted: &HashSet<Nid>,
) -> Option<LetGuardPlan> {
    let Data::LetIn(let_in) = &tool.sema.node(let_node).data else {
        return None;
    };
    if pure_mask == 0 || let_in.op_defs.is_empty() || let_in.op_defs.len() > 64 {
        return None;
    }
    let defs = &let_in.op_defs;
    let all_zero_arg_pure = defs.iter().enumerate().all(|(i, &d)| {
        tool.sema.kind(d) != USER_DEFINED_OP_KIND
            || tool.sema.arity(d) != 0
            || (pure_mask & (1u64 << i)) != 0
    });
    let mut prefix_len = 0u16;
    let mut post_strict_mask = 0u64;
    let eligible = pure_mask & !strict_mask;
    if eligible != 0 && tool.sema.kind(let_in.body) == OP_APPL_KIND {
        let appl = tool.sema.op_appl(let_in.body);
        let op = tool.op_code_of(appl.operator);
        if (op == OPCODE_CL || op == OPCODE_LAND) && appl.operands.len() > 1 {
            let mut count = 0usize;
            while count < appl.operands.len() && count < u16::MAX as usize {
                let cnode = appl.operands[count];
                if tool.sema.node(cnode).lvl.level > VARIABLE_LEVEL
                    || !is_non_branching_guard(tool, cnode)
                    || !expr_uses_only_mask(tool, cnode, defs, strict_mask, 0)
                {
                    break;
                }
                count += 1;
            }
            prefix_len = count as u16;
            if count > 0 && count < appl.operands.len() {
                let mut pm = 0u64;
                let _ = scan_infallible_prefix_u64(
                    tool,
                    appl.operands[count],
                    defs,
                    eligible | strict_mask,
                    &mut pm,
                    Leaves::strict(substituted),
                );
                for idx in (0..defs.len()).rev() {
                    if (pm & (1u64 << idx)) != 0
                        && tool.sema.kind(defs[idx]) == USER_DEFINED_OP_KIND
                    {
                        let body = tool.sema.op_def(defs[idx]).body;
                        let _ = scan_infallible_prefix_u64(
                            tool,
                            body,
                            &defs[..idx],
                            eligible | strict_mask,
                            &mut pm,
                            Leaves::strict(substituted),
                        );
                    }
                }
                post_strict_mask = pm & eligible;
            }
        }
    }
    let mut ref_counts = [0u8; 64];
    let mut unsafe_skip = 0u64;
    let ok = count_let_refs(
        tool,
        let_in.body,
        defs,
        false,
        0,
        &mut ref_counts,
        &mut unsafe_skip,
    ) && defs.iter().enumerate().all(|(i, &d)| {
        tool.sema.kind(d) != USER_DEFINED_OP_KIND
            || tool.sema.arity(d) != 0
            || count_let_refs(
                tool,
                tool.sema.op_def(d).body,
                &defs[..i],
                false,
                0,
                &mut ref_counts,
                &mut unsafe_skip,
            )
    });
    let mut skip_lazy_mask = 0u64;
    if ok {
        let non_eager = pure_mask & !(strict_mask | post_strict_mask);
        for (i, &cnt) in ref_counts.iter().take(defs.len()).enumerate() {
            let bit = 1u64 << i;
            if (non_eager & bit) != 0 && (unsafe_skip & bit) == 0 && cnt <= 1 {
                skip_lazy_mask |= bit;
            }
        }
    }
    if prefix_len == 0 && skip_lazy_mask == 0 && !all_zero_arg_pure {
        return None;
    }
    Some(LetGuardPlan {
        prefix_len,
        post_strict_mask,
        skip_lazy_mask,
        all_zero_arg_pure,
    })
}

fn count_let_refs(
    tool: &ToolInner,
    node: Nid,
    defs: &[Nid],
    in_loop: bool,
    depth: usize,
    counts: &mut [u8; 64],
    unsafe_mask: &mut u64,
) -> bool {
    if node.is_null() {
        return true;
    }
    if depth > 28 {
        return false;
    }
    match tool.sema.kind(node) {
        NUMERAL_KIND | DECIMAL_KIND | STRING_KIND | AT_NODE_KIND => true,
        LABEL_KIND => count_let_refs(
            tool,
            tool.sema.label_body(node),
            defs,
            in_loop,
            depth + 1,
            counts,
            unsafe_mask,
        ),
        OP_APPL_KIND => {
            let appl = tool.sema.op_appl(node);
            if let Some(pos) = defs.iter().position(|&d| d == appl.operator) {
                counts[pos] = counts[pos].saturating_add(1);
                if in_loop {
                    *unsafe_mask |= 1u64 << pos;
                }
            }
            let op = tool.op_code_of(appl.operator);
            let child_loop = in_loop
                || matches!(
                    op,
                    OPCODE_BE
                        | OPCODE_BF
                        | OPCODE_BC
                        | OPCODE_SOA
                        | OPCODE_SSO
                        | OPCODE_FC
                        | OPCODE_NRFS
                        | OPCODE_RFS
                        | OPCODE_PRIME
                        | OPCODE_ENABLED
                );
            appl.ranges
                .iter()
                .all(|&r| count_let_refs(tool, r, defs, in_loop, depth + 1, counts, unsafe_mask))
                && appl.operands.iter().all(|&o| {
                    count_let_refs(tool, o, defs, child_loop, depth + 1, counts, unsafe_mask)
                })
        }
        LET_IN_KIND => match &tool.sema.node(node).data {
            Data::LetIn(li) => {
                count_let_refs(tool, li.body, defs, in_loop, depth + 1, counts, unsafe_mask)
                    && li.op_defs.iter().all(|&d| {
                        let body = match &tool.sema.node(d).data {
                            Data::OpDef(od) if od.body.is_null() => return true,
                            Data::OpDef(od) => od.body,
                            Data::ThmOrAssumpDef(t) => t.body,
                            _ => return false,
                        };
                        count_let_refs(tool, body, defs, true, depth + 1, counts, unsafe_mask)
                    })
            }
            _ => false,
        },
        _ => false,
    }
}

impl ToolInner {
    pub(super) fn try_direct_fcn_context(
        &self,
        args: &[Nid],
        c: &Context,
        s0: &State,
        s1: Option<&State>,
        control: i32,
    ) -> VResult<Option<(Nid, Context)>> {
        if args.len() != 2
            || crate::callstack::recording_threads()
            || crate::coverage::enabled()
            || crate::tool::ir_stats::enabled()
        {
            return Ok(None);
        }
        let Some(f_info) = self.info(args[0]) else {
            return Ok(None);
        };
        if f_info.kind != OP_APPL_KIND || f_info.opcode() != 0 {
            return Ok(None);
        }
        let fappl = self.sema.op_appl(args[0]);
        if !fappl.operands.is_empty() {
            return Ok(None);
        }
        let op_node = fappl.operator;
        if c.may_bind(op_node) {
            return Ok(None);
        }
        let Some(op_info) = self.info(op_node) else {
            return Ok(None);
        };
        if op_info.tail.is_some() {
            return Ok(None);
        }
        let Some(df) = op_info.direct_fcn else {
            return Ok(None);
        };
        let arity = df.arity as usize;
        let mut dom_bs: [Option<BitSet64>; 4] = [None; 4];
        let mut dom_ref: [Option<&Value>; 4] = [None; 4];
        for i in 0..arity {
            if let Some(bs) = self.rhs_bit_set(df.domains[i], c) {
                dom_bs[i] = Some(bs);
            } else if let Some(r) = self.eval_borrowed(df.domains[i], c, s0, s1, control)? {
                dom_ref[i] = Some(r);
            } else {
                return Ok(None);
            }
        }
        let mut vals: [Value; 4] = [const { Value::Null }; 4];
        if arity == 1 {
            vals[0] = match self.eval_borrowed(args[1], c, s0, s1, control)? {
                Some(v) => v.clone(),
                None => self.eval(args[1], c, s0, s1, control)?,
            };
        } else if self
            .info(args[1])
            .is_some_and(|info| info.opcode() == OPCODE_TUP)
            && self.sema.op_appl(args[1]).operands.len() == arity
        {
            let tup_ops = &self.sema.op_appl(args[1]).operands;
            for i in 0..arity {
                vals[i] = match self.eval_borrowed(tup_ops[i], c, s0, s1, control)? {
                    Some(v) => v.clone(),
                    None => self.eval(tup_ops[i], c, s0, s1, control)?,
                };
            }
        } else {
            let arg_owned;
            let arg_ref = match self.eval_borrowed(args[1], c, s0, s1, control)? {
                Some(v) => v,
                None => {
                    arg_owned = self.eval(args[1], c, s0, s1, control)?;
                    &arg_owned
                }
            };
            let Value::Tuple(tv) = arg_ref else {
                return Ok(None);
            };
            if tv.elems.len() != arity {
                return Ok(None);
            }
            vals[..arity].clone_from_slice(&tv.elems[..arity]);
        }
        for i in 0..arity {
            let in_dom = if let Some(bs) = dom_bs[i] {
                match bs.contains(&vals[i]) {
                    Some(hit) => hit,
                    None => match self.eval_borrowed(df.domains[i], c, s0, s1, control)? {
                        Some(d) => d.member(&vals[i])?,
                        None => return Ok(None),
                    },
                }
            } else {
                dom_ref[i].expect("borrowed domain").member(&vals[i])?
            };
            if !in_dom {
                return Ok(None);
            }
        }
        let mut c1 = c.clone();
        for (formal, slot) in df.formals.iter().zip(vals.iter_mut()).take(arity) {
            let v = std::mem::replace(slot, Value::Null);
            c1.push(*formal, Obj::Value(v));
        }
        Ok(Some((df.body, c1)))
    }

    pub(super) fn eval_bool_fast(
        &self,
        expr: Nid,
        c: &Context,
        s0: &State,
        s1: Option<&State>,
        control: i32,
    ) -> VResult<Value> {
        if let Some(info) = self.info(expr) {
            if info.kind == OP_APPL_KIND {
                match info.opcode() {
                    OPCODE_RS => {
                        if let Some(Value::Bool(b)) =
                            self.eval_borrowed(expr, c, s0, s1, control)?
                        {
                            return Ok(Value::Bool(*b));
                        }
                    }
                    OPCODE_LNOT => {
                        let inner = self.sema.op_appl(expr).operands[0];
                        if let Some(Value::Bool(b)) =
                            self.eval_borrowed(inner, c, s0, s1, control)?
                        {
                            return Ok(Value::Bool(!*b));
                        }
                    }
                    OPCODE_EQ => {
                        let args = &self.sema.op_appl(expr).operands;
                        if let (Some(l), Some(r)) = (
                            self.eval_borrowed(args[0], c, s0, s1, control)?,
                            self.eval_borrowed(args[1], c, s0, s1, control)?,
                        ) {
                            return Ok(Value::Bool(l.equals(r)?));
                        }
                    }
                    OPCODE_NOTEQ => {
                        let args = &self.sema.op_appl(expr).operands;
                        if let (Some(l), Some(r)) = (
                            self.eval_borrowed(args[0], c, s0, s1, control)?,
                            self.eval_borrowed(args[1], c, s0, s1, control)?,
                        ) {
                            return Ok(Value::Bool(!l.equals(r)?));
                        }
                    }
                    OPCODE_IN => {
                        let args = &self.sema.op_appl(expr).operands;
                        return self
                            .eval_in_op(args[0], args[1], c, s0, s1, control)
                            .map(Value::Bool);
                    }
                    OPCODE_NOTIN => {
                        let args = &self.sema.op_appl(expr).operands;
                        return self
                            .eval_in_op(args[0], args[1], c, s0, s1, control)
                            .map(|b| Value::Bool(!b));
                    }
                    _ => {}
                }
            }
        }
        self.eval(expr, c, s0, s1, control)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn bind_let_mask(
        &self,
        defs: &[Nid],
        bind_mask: u64,
        eager_mask: u64,
        skip_mask: u64,
        c1: &mut Context,
        s0: &State,
        s1: Option<&State>,
        control: i32,
    ) -> VResult<()> {
        for (idx, &op_def) in defs.iter().enumerate() {
            if idx >= 64 {
                break;
            }
            let bit = 1u64 << idx;
            if (bind_mask & bit) == 0 || (skip_mask & bit) != 0 {
                continue;
            }
            let body = self.sema.op_def(op_def).body;
            let rhs = if (eager_mask & bit) != 0 {
                self.eval(body, c1, s0, s1, control)?
            } else {
                match self.get_val(body, c1, true) {
                    Obj::Value(val) => val,
                    Obj::Node(_) => LazyValue::new(&self.handle(), body, c1.clone(), true),
                }
            };
            c1.push(op_def, Obj::Value(rhs));
        }
        Ok(())
    }
}
