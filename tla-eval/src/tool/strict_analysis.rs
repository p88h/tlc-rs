use std::cell::RefCell;
use std::collections::HashSet;

use tla_sema::ast::*;
use tla_sema::graph::{Data, Nid};
use tla_value::Value;

use crate::context::Context;
use crate::obj::Obj;
use crate::opcode::*;
use crate::values::MethodValue;

use super::op_purity::OpPurity;
use super::ToolInner;

pub(super) fn detect_strict_params(
    tool: &ToolInner,
    op_def: Nid,
    substituted: &HashSet<Nid>,
    purity: &OpPurity,
) -> Option<(u8, [Nid; 8], u8)> {
    let def = tool.sema.op_def(op_def);
    let params = def.params.as_deref()?;
    if params.is_empty() || params.len() > 8 {
        return None;
    }
    if params.iter().any(|&p| tool.sema.arity(p) != 0) {
        return None;
    }
    if !is_pure_s0_expr(tool, def.body, &[], 0, substituted, Callees::Scc(purity)) {
        return None;
    }
    let mut arr = [Nid::NULL; 8];
    for (i, &p) in params.iter().enumerate() {
        arr[i] = p;
    }
    let mut mask = 0u64;
    let leaves = Leaves::strict(substituted);
    let _ = scan_infallible_prefix_u64(tool, def.body, params, u64::MAX, &mut mask, leaves);
    Some((params.len() as u8, arr, mask as u8))
}

pub(super) fn detect_let_masks(
    tool: &ToolInner,
    let_node: Nid,
    substituted: &HashSet<Nid>,
) -> (u64, u64) {
    let Data::LetIn(let_in) = &tool.sema.node(let_node).data else {
        return (0, 0);
    };
    if let_in.op_defs.is_empty() {
        return (0, 0);
    }
    let cap = let_in.op_defs.len().min(64);
    let defs = &let_in.op_defs[..cap];
    let mut pure_mask = 0u64;
    for (idx, &op_def) in defs.iter().enumerate() {
        if tool.sema.kind(op_def) == USER_DEFINED_OP_KIND && tool.sema.arity(op_def) == 0 {
            let body = tool.sema.op_def(op_def).body;
            if !body.is_null()
                && tool.sema.node(body).lvl.level <= VARIABLE_LEVEL
                && is_pure_s0_expr(
                    tool,
                    body,
                    &defs[..idx],
                    pure_mask,
                    substituted,
                    Callees::Walk,
                )
            {
                pure_mask |= 1u64 << idx;
            }
        }
    }
    pure_mask &= !super::let_primed::primed_let_mask(tool, let_in.body, &let_in.op_defs);
    if pure_mask == 0 {
        return (0, 0);
    }
    let strict_mask = let_strict_mask(
        tool,
        let_in.body,
        defs,
        pure_mask,
        Leaves::strict(substituted),
    );
    (pure_mask, strict_mask)
}

pub(super) fn let_strict_mask(
    tool: &ToolInner,
    body: Nid,
    defs: &[Nid],
    pure_mask: u64,
    leaves: Leaves<'_>,
) -> u64 {
    let mut strict_mask = 0u64;
    let _ = scan_infallible_prefix_u64(tool, body, defs, pure_mask, &mut strict_mask, leaves);
    for idx in (0..defs.len()).rev() {
        if (strict_mask & (1u64 << idx)) != 0 {
            let def_body = tool.sema.op_def(defs[idx]).body;
            let _ = scan_infallible_prefix_u64(
                tool,
                def_body,
                &defs[..idx],
                pure_mask,
                &mut strict_mask,
                leaves,
            );
        }
    }
    strict_mask & pure_mask
}

pub(super) fn is_pure_method_sig(sig: &str) -> bool {
    let Some(pos) = sig.find("tlc2.module.") else {
        return false;
    };
    let rest = &sig[pos + 12..];
    let Some((module, _)) = rest.split_once('.') else {
        return false;
    };
    matches!(module, "Naturals" | "Integers" | "FiniteSets" | "Sequences")
}

fn is_pure_s0_expr(
    tool: &ToolInner,
    node: Nid,
    prior_lets: &[Nid],
    pure_mask: u64,
    substituted: &HashSet<Nid>,
    callees: Callees<'_>,
) -> bool {
    let scope = Scope {
        params: None,
        substituted,
        callees,
    };
    is_pure_in_scope(tool, node, prior_lets, pure_mask, 0, scope)
}

#[derive(Clone, Copy)]
pub(super) struct Leaves<'a> {
    pub substituted: &'a HashSet<Nid>,
    pub params: Option<&'a RefCell<Vec<Nid>>>,
}

impl<'a> Leaves<'a> {
    pub(super) fn strict(substituted: &'a HashSet<Nid>) -> Leaves<'a> {
        Leaves {
            substituted,
            params: None,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum Callees<'a> {
    Walk,
    Scc(&'a OpPurity),
    Record(&'a RefCell<Vec<Nid>>),
}

#[derive(Clone, Copy)]
pub(super) struct Scope<'a> {
    pub params: Option<&'a [Nid]>,
    pub substituted: &'a HashSet<Nid>,
    pub callees: Callees<'a>,
}

impl Scope<'_> {
    fn refuses(&self, op: Nid, op_kind: i32) -> bool {
        match op_kind {
            FORMAL_PARAM_KIND => self.params.is_some_and(|params| !params.contains(&op)),
            VARIABLE_DECL_KIND | CONSTANT_DECL_KIND => self.substituted.contains(&op),
            _ => false,
        }
    }

    fn callee_is_pure(self, tool: &ToolInner, op: Nid, depth: usize) -> bool {
        match self.callees {
            Callees::Scc(purity) => purity.is_pure(op),
            Callees::Record(found) => {
                found.borrow_mut().push(op);
                true
            }
            Callees::Walk => {
                let def = tool.sema.op_def(op);
                let params = def.params.as_deref().unwrap_or(&[]);
                let inner = Scope {
                    params: self.params.map(|_| params),
                    ..self
                };
                is_pure_in_scope(tool, def.body, &[], 0, depth + 1, inner)
            }
        }
    }
}

pub(super) fn is_pure_in_scope(
    tool: &ToolInner,
    node: Nid,
    prior_lets: &[Nid],
    pure_mask: u64,
    depth: usize,
    scope: Scope<'_>,
) -> bool {
    if node.is_null() || depth > 28 {
        return false;
    }
    match tool.sema.kind(node) {
        NUMERAL_KIND | DECIMAL_KIND | STRING_KIND => true,
        LABEL_KIND => is_pure_in_scope(
            tool,
            tool.sema.label_body(node),
            prior_lets,
            pure_mask,
            depth + 1,
            scope,
        ),
        LET_IN_KIND => match &tool.sema.node(node).data {
            Data::LetIn(let_in) => {
                if let_in.op_defs.len() > 64 {
                    return false;
                }
                let mut inner_mask = 0u64;
                for (i, &d) in let_in.op_defs.iter().enumerate() {
                    if tool.sema.kind(d) != USER_DEFINED_OP_KIND || tool.sema.arity(d) != 0 {
                        return false;
                    }
                    let d_body = tool.sema.op_def(d).body;
                    if !is_pure_in_scope(
                        tool,
                        d_body,
                        &let_in.op_defs[..i],
                        inner_mask,
                        depth + 1,
                        scope,
                    ) && !is_pure_in_scope(tool, d_body, prior_lets, pure_mask, depth + 1, scope)
                    {
                        return false;
                    }
                    inner_mask |= 1u64 << i;
                }
                is_pure_in_scope(
                    tool,
                    let_in.body,
                    &let_in.op_defs,
                    inner_mask,
                    depth + 1,
                    scope,
                ) || is_pure_in_scope(tool, let_in.body, prior_lets, pure_mask, depth + 1, scope)
            }
            _ => false,
        },
        OP_APPL_KIND => {
            let appl = tool.sema.op_appl(node);
            let opcode = tool.op_code_of(appl.operator);
            match opcode {
                OPCODE_PRIME | OPCODE_UNCHANGED | OPCODE_ENABLED | OPCODE_AA | OPCODE_SA
                | OPCODE_CDOT | OPCODE_SF | OPCODE_WF | OPCODE_TE | OPCODE_TF | OPCODE_LEADTO
                | OPCODE_ARROW | OPCODE_BOX | OPCODE_DIAMOND | OPCODE_UC | OPCODE_UE
                | OPCODE_UF => return false,
                OPCODE_CASE => {
                    for &pair_node in &appl.operands {
                        if tool.sema.kind(pair_node) != OP_APPL_KIND {
                            return false;
                        }
                        let pair_args = &tool.sema.op_appl(pair_node).operands;
                        if pair_args.len() != 2 {
                            return false;
                        }
                        if !pair_args[0].is_null()
                            && !is_pure_in_scope(
                                tool,
                                pair_args[0],
                                prior_lets,
                                pure_mask,
                                depth + 1,
                                scope,
                            )
                        {
                            return false;
                        }
                        if !is_pure_in_scope(
                            tool,
                            pair_args[1],
                            prior_lets,
                            pure_mask,
                            depth + 1,
                            scope,
                        ) {
                            return false;
                        }
                    }
                    return true;
                }
                0 => {
                    if let Some(pos) = prior_lets.iter().rposition(|&d| d == appl.operator) {
                        if (pure_mask & (1u64 << pos)) == 0 {
                            return false;
                        }
                    } else {
                        let op_kind = tool.sema.kind(appl.operator);
                        match tool.lookup(appl.operator, &Context::empty(), false) {
                            Obj::Value(val) => {
                                if let Some(m) = MethodValue::of(&val) {
                                    if !is_pure_method_sig(m.signature) {
                                        return false;
                                    }
                                } else if matches!(val, Value::Ext(_) | Value::Undef | Value::Null)
                                {
                                    return false;
                                }
                            }
                            Obj::Node(n) if n == appl.operator => {
                                if op_kind == USER_DEFINED_OP_KIND {
                                    if !scope.callee_is_pure(tool, appl.operator, depth) {
                                        return false;
                                    }
                                } else if !matches!(
                                    op_kind,
                                    FORMAL_PARAM_KIND
                                        | VARIABLE_DECL_KIND
                                        | CONSTANT_DECL_KIND
                                        | BOUND_SYMBOL_KIND
                                ) || tool.sema.arity(appl.operator) != 0
                                    || scope.refuses(appl.operator, op_kind)
                                {
                                    return false;
                                }
                            }
                            _ => return false,
                        }
                    }
                }
                _ => {}
            }
            appl.ranges
                .iter()
                .all(|&r| is_pure_in_scope(tool, r, prior_lets, pure_mask, depth + 1, scope))
                && appl
                    .operands
                    .iter()
                    .all(|&o| is_pure_in_scope(tool, o, prior_lets, pure_mask, depth + 1, scope))
        }
        _ => false,
    }
}

pub(super) fn scan_infallible_prefix_u64(
    tool: &ToolInner,
    expr: Nid,
    targets: &[Nid],
    eligible_mask: u64,
    mask: &mut u64,
    leaves: Leaves<'_>,
) -> bool {
    if expr.is_null() {
        return false;
    }
    match tool.sema.kind(expr) {
        NUMERAL_KIND | DECIMAL_KIND | STRING_KIND => true,
        LABEL_KIND => scan_infallible_prefix_u64(
            tool,
            tool.sema.label_body(expr),
            targets,
            eligible_mask,
            mask,
            leaves,
        ),
        OP_APPL_KIND => {
            let appl = tool.sema.op_appl(expr);
            let opcode = tool.op_code_of(appl.operator);
            if opcode == 0 && appl.operands.is_empty() {
                if let Some(pos) = targets.iter().rposition(|&t| t == appl.operator) {
                    if pos < 64 && (eligible_mask & (1u64 << pos)) != 0 {
                        *mask |= 1u64 << pos;
                        return true;
                    }
                    return false;
                }
                return is_infallible_leaf(tool, appl.operator, leaves);
            }
            match opcode {
                OPCODE_CL | OPCODE_DL | OPCODE_LAND | OPCODE_LOR | OPCODE_IMPLIES | OPCODE_ITE
                | OPCODE_LNOT | OPCODE_DOMAIN | OPCODE_SUBSET | OPCODE_RS | OPCODE_FA => {
                    if let Some(&first) = appl.operands.first() {
                        let _ = scan_infallible_prefix_u64(
                            tool,
                            first,
                            targets,
                            eligible_mask,
                            mask,
                            leaves,
                        );
                    }
                    false
                }
                OPCODE_CASE => {
                    if let Some(&pair_node) = appl.operands.first() {
                        if tool.sema.kind(pair_node) == OP_APPL_KIND {
                            let pair_args = &tool.sema.op_appl(pair_node).operands;
                            if pair_args.len() == 2 && !pair_args[0].is_null() {
                                let _ = scan_infallible_prefix_u64(
                                    tool,
                                    pair_args[0],
                                    targets,
                                    eligible_mask,
                                    mask,
                                    leaves,
                                );
                            }
                        }
                    }
                    false
                }
                OPCODE_EQ | OPCODE_NOTEQ | OPCODE_IN | OPCODE_NOTIN | OPCODE_EQUIV | OPCODE_CUP
                | OPCODE_CAP | OPCODE_SETDIFF => {
                    let _ = scan_ordered_seq(
                        tool,
                        appl.operands.iter().take(2).copied(),
                        targets,
                        eligible_mask,
                        mask,
                        leaves,
                    );
                    false
                }
                OPCODE_TUP | OPCODE_SE => scan_ordered_seq(
                    tool,
                    appl.operands.iter().copied(),
                    targets,
                    eligible_mask,
                    mask,
                    leaves,
                ),
                OPCODE_RC => {
                    let values: Vec<Nid> = appl
                        .operands
                        .iter()
                        .map_while(|&pair_node| record_field_value(tool, pair_node))
                        .collect();
                    scan_ordered_seq(
                        tool,
                        values.iter().copied(),
                        targets,
                        eligible_mask,
                        mask,
                        leaves,
                    ) && values.len() == appl.operands.len()
                }
                _ => {
                    if opcode == 0 && appl.operands.len() <= 2 && is_method_op(tool, appl.operator)
                    {
                        let _ = scan_ordered_seq(
                            tool,
                            appl.operands.iter().copied(),
                            targets,
                            eligible_mask,
                            mask,
                            leaves,
                        );
                    }
                    false
                }
            }
        }
        _ => false,
    }
}

fn scan_ordered_seq(
    tool: &ToolInner,
    elems: impl Iterator<Item = Nid>,
    targets: &[Nid],
    eligible_mask: u64,
    mask: &mut u64,
    leaves: Leaves<'_>,
) -> bool {
    let mut max_new: Option<u32> = None;
    for elem in elems {
        let mut elem_mask = 0u64;
        let complete =
            scan_infallible_prefix_u64(tool, elem, targets, eligible_mask, &mut elem_mask, leaves);
        let new_bits = elem_mask & !*mask;
        if new_bits != 0 {
            if max_new.is_some_and(|max| new_bits.trailing_zeros() <= max) {
                return false;
            }
            max_new = Some(63 - new_bits.leading_zeros());
        }
        *mask |= elem_mask;
        if !complete {
            return false;
        }
    }
    true
}

fn is_infallible_leaf(tool: &ToolInner, op: Nid, leaves: Leaves<'_>) -> bool {
    if tool.sema.arity(op) != 0 {
        return false;
    }
    match tool.sema.kind(op) {
        VARIABLE_DECL_KIND => !leaves.substituted.contains(&op),
        FORMAL_PARAM_KIND => leaves.params.is_some_and(|params| {
            params.borrow_mut().push(op);
            true
        }),
        CONSTANT_DECL_KIND => {
            !leaves.substituted.contains(&op)
                && matches!(
                    tool.lookup(op, &Context::empty(), false),
                    Obj::Value(value) if !matches!(value, Value::Ext(_) | Value::Undef | Value::Null)
                )
        }
        _ => false,
    }
}

fn record_field_value(tool: &ToolInner, pair_node: Nid) -> Option<Nid> {
    if tool.sema.kind(pair_node) != OP_APPL_KIND {
        return None;
    }
    match tool.sema.op_appl(pair_node).operands.as_slice() {
        [_, value] => Some(*value),
        _ => None,
    }
}

fn is_method_op(tool: &ToolInner, op: Nid) -> bool {
    matches!(tool.tool_object(op), Some(Obj::Value(val)) if MethodValue::of(&val).is_some())
}
