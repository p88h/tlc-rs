use std::collections::HashSet;

use tla_sema::ast::*;
use tla_sema::graph::{Data, Nid};
use tla_sema::sema::Sema;
use tla_value::error::catch_throwable;
use tla_value::Value;

use crate::context::Context;
use crate::obj::Obj;
use crate::opcode::*;
use crate::state::State;
use crate::tool::ToolInner;
use crate::values::MethodValue;

const MAX_FOLD_SET: usize = 64;
const MAX_WORK: u64 = 256;
const MAX_NODES: usize = 128;
const MAX_DEPTH: usize = 20;

pub(crate) fn collect_substituted_ops(sema: &Sema) -> HashSet<Nid> {
    let mut ops = HashSet::new();
    for index in 0..sema.node_count() {
        match &sema.node(Nid(index as u32)).data {
            Data::SubstIn(subst) | Data::ApSubstIn(subst) => {
                for sub in &subst.substs {
                    ops.insert(sub.op);
                }
            }
            _ => {}
        }
    }
    ops
}

pub(crate) fn fold_const_set(
    tool: &ToolInner,
    node: Nid,
    substituted: &HashSet<Nid>,
    empty_state: &State,
) -> Option<Value> {
    if tool.tool_object(node).is_some() {
        return None;
    }
    if tool.sema.node(node).lvl.level != CONSTANT_LEVEL {
        return None;
    }
    let Data::OpAppl(appl) = &tool.sema.node(node).data else {
        return None;
    };
    let opcode = tool.op_code_of(appl.operator);
    if !matches!(
        opcode,
        OPCODE_SE
            | OPCODE_SOA
            | OPCODE_SSO
            | OPCODE_CUP
            | OPCODE_CAP
            | OPCODE_SETDIFF
            | OPCODE_UNION
    ) {
        return None;
    }
    let mut ctx = FoldCheck {
        tool,
        substituted,
        empty_state,
        bound: Vec::new(),
        work: 1,
        nodes: MAX_NODES,
    };
    if !ctx.check(node, 0) {
        return None;
    }
    let val = eval_safe(tool, node, empty_state)?;
    if !matches!(&val, Value::Set(_)) {
        return None;
    }
    if !is_small_concrete(&val, 0) {
        return None;
    }
    if catch_throwable(|| val.unshared_copy().deep_normalize()).is_err() {
        return None;
    }
    Some(val)
}

pub(crate) fn fold_const_lazy_set(
    tool: &ToolInner,
    node: Nid,
    substituted: &HashSet<Nid>,
    empty_state: &State,
) -> Option<Value> {
    if tool.tool_object(node).is_some() {
        return None;
    }
    if tool.sema.node(node).lvl.level != CONSTANT_LEVEL {
        return None;
    }
    let Data::OpAppl(appl) = &tool.sema.node(node).data else {
        return None;
    };
    let opcode = tool.op_code_of(appl.operator);
    if !matches!(opcode, OPCODE_SOR | OPCODE_SOF | OPCODE_SUBSET) {
        return None;
    }
    let mut ctx = LazyCheck {
        tool,
        substituted,
        empty_state,
        nodes: MAX_NODES,
    };
    if !ctx.check(node, 0) {
        return None;
    }
    let val = eval_safe(tool, node, empty_state)?;
    if !matches!(
        &val,
        Value::SetOfRcds(_) | Value::SetOfFcns(_) | Value::Subset(_)
    ) {
        return None;
    }
    if !is_safe_lazy_const(&val, 0) || !val.is_defined() {
        return None;
    }
    if catch_throwable(|| val.normalize()).is_err() {
        return None;
    }
    if let Value::SetOfRcds(sor) = &val {
        sor.cache_small(&val, MAX_FOLD_SET as i64);
    }
    Some(val)
}

struct LazyCheck<'a> {
    tool: &'a ToolInner,
    substituted: &'a HashSet<Nid>,
    empty_state: &'a State,
    nodes: usize,
}

impl<'a> LazyCheck<'a> {
    fn check(&mut self, node: Nid, depth: usize) -> bool {
        if node.is_null() || depth > MAX_DEPTH || self.nodes == 0 {
            return false;
        }
        self.nodes -= 1;
        if self.tool.sema.node(node).lvl.level != CONSTANT_LEVEL {
            return false;
        }
        match self.tool.sema.kind(node) {
            NUMERAL_KIND | DECIMAL_KIND | STRING_KIND => matches!(
                self.tool.tool_object(node),
                Some(Obj::Value(v)) if is_small_concrete(&v, 0)
            ),
            LABEL_KIND => self.check(self.tool.sema.label_body(node), depth + 1),
            OP_APPL_KIND => self.check_appl(node, depth + 1),
            _ => false,
        }
    }

    fn check_appl(&mut self, node: Nid, depth: usize) -> bool {
        let appl = self.tool.sema.op_appl(node);
        match self.tool.op_code_of(appl.operator) {
            OPCODE_SOF | OPCODE_SUBSET | OPCODE_CUP | OPCODE_CAP | OPCODE_SETDIFF | OPCODE_SE
            | OPCODE_TUP | OPCODE_CP => appl.operands.iter().all(|&a| self.check(a, depth)),
            OPCODE_SOR => appl.operands.iter().all(|&pair_node| {
                if self.tool.sema.kind(pair_node) != OP_APPL_KIND {
                    return false;
                }
                let pair = &self.tool.sema.op_appl(pair_node).operands;
                pair.len() == 2
                    && matches!(
                        self.tool.tool_object(pair[0]),
                        Some(Obj::Value(Value::Str(_)))
                    )
                    && self.check(pair[1], depth)
            }),
            0 => {
                if self.substituted.contains(&appl.operator) {
                    return false;
                }
                match self.tool.lookup(appl.operator, &Context::empty(), false) {
                    Obj::Value(val) => {
                        if let Some(method) = MethodValue::of(&val) {
                            return is_pure_fold_method(method.signature)
                                && appl.operands.iter().all(|&a| self.check(a, depth));
                        }
                        appl.operands.is_empty() && is_safe_lazy_const(&val, 0)
                    }
                    Obj::Node(n)
                        if n == appl.operator
                            && appl.operands.is_empty()
                            && self.tool.sema.kind(n) == USER_DEFINED_OP_KIND =>
                    {
                        let def = self.tool.sema.op_def(n);
                        def.params.as_ref().is_none_or(Vec::is_empty) && self.check(def.body, depth)
                    }
                    _ => false,
                }
            }
            _ => {
                let mut ctx = FoldCheck {
                    tool: self.tool,
                    substituted: self.substituted,
                    empty_state: self.empty_state,
                    bound: Vec::new(),
                    work: 1,
                    nodes: self.nodes,
                };
                let ok = ctx.check(node, depth);
                self.nodes = ctx.nodes;
                ok
            }
        }
    }
}

fn is_safe_lazy_const(val: &Value, depth: usize) -> bool {
    if depth > 16 {
        return false;
    }
    match val {
        Value::SetOfFcns(sof) => {
            is_safe_lazy_const(&sof.domain, depth + 1) && is_safe_lazy_const(&sof.range, depth + 1)
        }
        Value::SetOfRcds(sor) => sor.values.iter().all(|v| is_safe_lazy_const(v, depth + 1)),
        Value::Subset(sub) => is_safe_lazy_const(&sub.set, depth + 1),
        Value::SetOfTuples(sot) => sot.sets.iter().all(|v| is_safe_lazy_const(v, depth + 1)),
        _ => is_small_concrete(val, depth),
    }
}

struct FoldCheck<'a> {
    tool: &'a ToolInner,
    substituted: &'a HashSet<Nid>,
    empty_state: &'a State,
    bound: Vec<Nid>,
    work: u64,
    nodes: usize,
}

impl<'a> FoldCheck<'a> {
    fn check(&mut self, node: Nid, depth: usize) -> bool {
        if node.is_null() || depth > MAX_DEPTH || self.nodes == 0 {
            return false;
        }
        self.nodes -= 1;
        if self.tool.sema.node(node).lvl.level != CONSTANT_LEVEL {
            return false;
        }
        match self.tool.sema.kind(node) {
            NUMERAL_KIND | DECIMAL_KIND | STRING_KIND => matches!(
                self.tool.tool_object(node),
                Some(Obj::Value(v)) if is_small_concrete(&v, 0)
            ),
            LABEL_KIND => self.check(self.tool.sema.label_body(node), depth + 1),
            OP_APPL_KIND => self.check_appl(node, depth + 1),
            _ => false,
        }
    }

    fn check_appl(&mut self, node: Nid, depth: usize) -> bool {
        let appl = self.tool.sema.op_appl(node);
        let opcode = self.tool.op_code_of(appl.operator);
        match opcode {
            OPCODE_PRIME | OPCODE_UNCHANGED | OPCODE_ENABLED | OPCODE_AA | OPCODE_SA
            | OPCODE_CDOT | OPCODE_SF | OPCODE_WF | OPCODE_TE | OPCODE_TF | OPCODE_LEADTO
            | OPCODE_ARROW | OPCODE_BOX | OPCODE_DIAMOND | OPCODE_UC | OPCODE_UE | OPCODE_UF
            | OPCODE_RFS | OPCODE_SEQ | OPCODE_SUBSET | OPCODE_SOF | OPCODE_SOR | OPCODE_CP
            | OPCODE_EXC => false,
            OPCODE_SE => {
                appl.operands.len() <= MAX_FOLD_SET
                    && appl.operands.iter().all(|&arg| self.check(arg, depth))
            }
            OPCODE_CASE => appl.operands.iter().all(|&pair_node| {
                if self.tool.sema.kind(pair_node) != OP_APPL_KIND {
                    return false;
                }
                let pair = &self.tool.sema.op_appl(pair_node).operands;
                pair.len() == 2
                    && (pair[0].is_null() || self.check(pair[0], depth))
                    && self.check(pair[1], depth)
            }),
            OPCODE_RC => {
                appl.operands.len() <= MAX_FOLD_SET
                    && appl.operands.iter().all(|&pair_node| {
                        if self.tool.sema.kind(pair_node) != OP_APPL_KIND {
                            return false;
                        }
                        let pair = &self.tool.sema.op_appl(pair_node).operands;
                        pair.len() == 2
                            && matches!(
                                self.tool.tool_object(pair[0]),
                                Some(Obj::Value(Value::Str(_)))
                            )
                            && self.check(pair[1], depth)
                    })
            }
            OPCODE_RS => {
                appl.operands.len() == 2
                    && self.check(appl.operands[0], depth)
                    && matches!(
                        self.tool.tool_object(appl.operands[1]),
                        Some(Obj::Value(Value::Str(_)))
                    )
            }
            OPCODE_SOA | OPCODE_SSO | OPCODE_BE | OPCODE_BF | OPCODE_BC | OPCODE_FC
            | OPCODE_NRFS => self.check_ranged(appl, depth),
            OPCODE_UNION => {
                if appl.operands.len() != 1 || !self.check(appl.operands[0], depth) {
                    return false;
                }
                if !self.bound.is_empty() {
                    return false;
                }
                let Some(outer) = eval_safe(self.tool, appl.operands[0], self.empty_state) else {
                    return false;
                };
                let Value::Set(outer_set) = &outer else {
                    return false;
                };
                if small_reducible_size(&outer).is_none() {
                    return false;
                }
                let mut total = 0u64;
                outer_set.with_raw_elems(|elems| {
                    for elem in elems {
                        let Some(sz) = small_reducible_size(elem) else {
                            return false;
                        };
                        total = total.saturating_add(sz);
                        if total > MAX_FOLD_SET as u64 {
                            return false;
                        }
                    }
                    true
                })
            }
            0 => {
                if appl.operands.is_empty() && self.bound.contains(&appl.operator) {
                    return true;
                }
                if self.substituted.contains(&appl.operator) {
                    return false;
                }
                let Obj::Value(val) = self.tool.lookup(appl.operator, &Context::empty(), false)
                else {
                    return false;
                };
                if let Some(method) = MethodValue::of(&val) {
                    if !is_pure_fold_method(method.signature) {
                        return false;
                    }
                    if is_dot_dot_method(method.signature) {
                        if !self.bound.is_empty() || appl.operands.len() != 2 {
                            return false;
                        }
                        if !appl.operands.iter().all(|&arg| self.check(arg, depth)) {
                            return false;
                        }
                        let Some(intv) = eval_safe(self.tool, node, self.empty_state) else {
                            return false;
                        };
                        return small_reducible_size(&intv).is_some();
                    }
                    return appl.operands.iter().all(|&arg| self.check(arg, depth));
                }
                appl.operands.is_empty() && is_small_concrete(&val, 0)
            }
            _ => appl.ranges.is_empty() && appl.operands.iter().all(|&arg| self.check(arg, depth)),
        }
    }

    fn check_ranged(&mut self, appl: &tla_sema::graph::OpAppl, depth: usize) -> bool {
        let Some(bvars) = appl.bounded_bound_symbols.as_ref() else {
            return false;
        };
        let Some(tuple_ors) = appl.tuple_ors.as_ref() else {
            return false;
        };
        if appl.ranges.is_empty()
            || bvars.len() != appl.ranges.len()
            || tuple_ors.len() != appl.ranges.len()
        {
            return false;
        }
        let saved_bound = std::mem::take(&mut self.bound);
        for (idx, &range_nid) in appl.ranges.iter().enumerate() {
            if !self.check(range_nid, depth) {
                self.bound = saved_bound;
                return false;
            }
            let Some(range_val) = eval_safe(self.tool, range_nid, self.empty_state) else {
                self.bound = saved_bound;
                return false;
            };
            let Some(sz) = small_reducible_size(&range_val) else {
                self.bound = saved_bound;
                return false;
            };
            let factor = if tuple_ors[idx] {
                sz
            } else {
                sat_pow(sz, bvars[idx].len())
            };
            self.work = self.work.saturating_mul(factor.max(1));
            if self.work > MAX_WORK {
                self.bound = saved_bound;
                return false;
            }
        }
        self.bound = saved_bound;
        let prev_len = self.bound.len();
        for group in bvars {
            self.bound.extend_from_slice(group);
        }
        let ok = appl.operands.iter().all(|&arg| self.check(arg, depth));
        self.bound.truncate(prev_len);
        ok
    }
}

fn eval_safe(tool: &ToolInner, node: Nid, empty_state: &State) -> Option<Value> {
    catch_throwable(|| {
        tool.eval(
            node,
            &Context::empty(),
            empty_state,
            None,
            eval_control::CLEAR,
        )
    })
    .ok()
}

fn sat_pow(base: u64, exp: usize) -> u64 {
    let mut acc = 1u64;
    for _ in 0..exp {
        acc = acc.saturating_mul(base);
        if acc > MAX_WORK {
            return acc;
        }
    }
    acc
}

fn small_reducible_size(val: &Value) -> Option<u64> {
    match val {
        Value::Set(set) => {
            if set.raw_len() > MAX_FOLD_SET {
                return None;
            }
            let sz = set.size().ok()?;
            (sz <= MAX_FOLD_SET).then_some(sz as u64)
        }
        Value::Interval(intv) => {
            let sz = intv.size().ok()?;
            (sz >= 0 && (sz as usize) <= MAX_FOLD_SET).then_some(sz as u64)
        }
        _ => None,
    }
}

fn is_small_concrete(val: &Value, depth: usize) -> bool {
    if depth > 16 {
        return false;
    }
    match val {
        Value::Bool(_) | Value::Int(_) | Value::Str(_) | Value::Model(_) => true,
        Value::Interval(intv) => intv
            .size()
            .ok()
            .is_some_and(|sz| sz >= 0 && (sz as usize) <= MAX_FOLD_SET),
        Value::Tuple(tup) => {
            tup.elems.len() <= MAX_FOLD_SET
                && tup.elems.iter().all(|e| is_small_concrete(e, depth + 1))
        }
        Value::Set(set) => {
            set.raw_len() <= MAX_FOLD_SET
                && set.with_raw_elems(|elems| elems.iter().all(|e| is_small_concrete(e, depth + 1)))
        }
        Value::Record(rcd) => {
            rcd.len() <= MAX_FOLD_SET
                && (0..rcd.len()).all(|i| is_small_concrete(&rcd.value_at(i), depth + 1))
        }
        Value::Fcn(fcn) => {
            fcn.raw_len() <= MAX_FOLD_SET
                && (0..fcn.raw_len()).all(|i| {
                    (fcn.intv.is_some() || is_small_concrete(&fcn.domain_at(i), depth + 1))
                        && is_small_concrete(&fcn.value_at(i), depth + 1)
                })
        }
        _ => false,
    }
}

fn is_dot_dot_method(sig: &str) -> bool {
    sig.contains("tlc2.module.Naturals.DotDot(") || sig.contains("tlc2.module.Integers.DotDot(")
}

fn is_pure_fold_method(sig: &str) -> bool {
    let Some(pos) = sig.find("tlc2.module.") else {
        return false;
    };
    let rest = &sig[pos + 12..];
    let Some((module, method)) = rest.split_once('.') else {
        return false;
    };
    let name = method.split('(').next().unwrap_or_default();
    match module {
        "Naturals" | "Integers" => matches!(
            name,
            "Plus"
                | "Minus"
                | "Times"
                | "LT"
                | "LE"
                | "GT"
                | "GEQ"
                | "Mod"
                | "Divide"
                | "DotDot"
                | "Neg"
                | "Power"
        ),
        "Sequences" => matches!(name, "Len" | "Head" | "Tail" | "Append" | "Concat"),
        _ => false,
    }
}
