use tla_sema::ast::*;
use tla_sema::graph::{Data, Nid};
use tla_value::Value;

use crate::context::Context;
use crate::obj::Obj;
use crate::opcode::*;
use crate::values::MethodValue;

use super::ToolInner;

pub(super) fn detect_strict_params(tool: &ToolInner, op_def: Nid) -> Option<(u8, [Nid; 8], u8)> {
    let def = tool.sema.op_def(op_def);
    let params = def.params.as_deref()?;
    if params.is_empty() || params.len() > 8 {
        return None;
    }
    if params.iter().any(|&p| tool.sema.arity(p) != 0) {
        return None;
    }
    if !is_pure_s0_expr(tool, def.body, &[], 0, 0) {
        return None;
    }
    let mut arr = [Nid::NULL; 8];
    for (i, &p) in params.iter().enumerate() {
        arr[i] = p;
    }
    let mut mask = 0u64;
    let _ = scan_infallible_prefix_u64(tool, def.body, params, u64::MAX, &mut mask);
    Some((params.len() as u8, arr, mask as u8))
}

pub(super) fn detect_let_masks(tool: &ToolInner, let_node: Nid) -> (u64, u64) {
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
        if tool.sema.arity(op_def) == 0 {
            let body = tool.sema.op_def(op_def).body;
            if !body.is_null()
                && tool.sema.node(body).lvl.level <= VARIABLE_LEVEL
                && is_pure_s0_expr(tool, body, &defs[..idx], pure_mask, 0)
            {
                pure_mask |= 1u64 << idx;
            }
        }
    }
    if pure_mask == 0 {
        return (0, 0);
    }
    let mut strict_mask = 0u64;
    let _ = scan_infallible_prefix_u64(tool, let_in.body, defs, pure_mask, &mut strict_mask);
    for idx in (0..cap).rev() {
        if (strict_mask & (1u64 << idx)) != 0 {
            let body = tool.sema.op_def(defs[idx]).body;
            let _ =
                scan_infallible_prefix_u64(tool, body, &defs[..idx], pure_mask, &mut strict_mask);
        }
    }
    strict_mask &= pure_mask;
    (pure_mask, strict_mask)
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
    depth: usize,
) -> bool {
    if node.is_null() || depth > 28 {
        return false;
    }
    match tool.sema.kind(node) {
        NUMERAL_KIND | DECIMAL_KIND | STRING_KIND => true,
        LABEL_KIND => is_pure_s0_expr(
            tool,
            tool.sema.label_body(node),
            prior_lets,
            pure_mask,
            depth + 1,
        ),
        LET_IN_KIND => match &tool.sema.node(node).data {
            Data::LetIn(let_in) => {
                if let_in.op_defs.len() > 64 {
                    return false;
                }
                let mut inner_mask = 0u64;
                for (i, &d) in let_in.op_defs.iter().enumerate() {
                    if tool.sema.arity(d) != 0 {
                        return false;
                    }
                    let d_body = tool.sema.op_def(d).body;
                    if !is_pure_s0_expr(tool, d_body, &let_in.op_defs[..i], inner_mask, depth + 1)
                        && !is_pure_s0_expr(tool, d_body, prior_lets, pure_mask, depth + 1)
                    {
                        return false;
                    }
                    inner_mask |= 1u64 << i;
                }
                is_pure_s0_expr(tool, let_in.body, &let_in.op_defs, inner_mask, depth + 1)
                    || is_pure_s0_expr(tool, let_in.body, prior_lets, pure_mask, depth + 1)
            }
            _ => false,
        },
        OP_APPL_KIND => {
            let appl = tool.sema.op_appl(node);
            let opcode = tool.op_code_of(appl.operator);
            match opcode {
                OPCODE_PRIME | OPCODE_UNCHANGED | OPCODE_ENABLED | OPCODE_AA | OPCODE_SA
                | OPCODE_SF | OPCODE_WF | OPCODE_TE | OPCODE_TF | OPCODE_LEADTO | OPCODE_ARROW
                | OPCODE_BOX | OPCODE_DIAMOND | OPCODE_UC | OPCODE_UE | OPCODE_UF => return false,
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
                            && !is_pure_s0_expr(
                                tool,
                                pair_args[0],
                                prior_lets,
                                pure_mask,
                                depth + 1,
                            )
                        {
                            return false;
                        }
                        if !is_pure_s0_expr(tool, pair_args[1], prior_lets, pure_mask, depth + 1) {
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
                                    let body = tool.sema.op_def(appl.operator).body;
                                    if !is_pure_s0_expr(tool, body, &[], 0, depth + 1) {
                                        return false;
                                    }
                                } else if !matches!(
                                    op_kind,
                                    FORMAL_PARAM_KIND
                                        | VARIABLE_DECL_KIND
                                        | CONSTANT_DECL_KIND
                                        | BOUND_SYMBOL_KIND
                                ) {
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
                .all(|&r| is_pure_s0_expr(tool, r, prior_lets, pure_mask, depth + 1))
                && appl
                    .operands
                    .iter()
                    .all(|&o| is_pure_s0_expr(tool, o, prior_lets, pure_mask, depth + 1))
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
                let okind = tool.sema.kind(appl.operator);
                return matches!(
                    okind,
                    VARIABLE_DECL_KIND | CONSTANT_DECL_KIND | FORMAL_PARAM_KIND
                );
            }
            match opcode {
                OPCODE_CL | OPCODE_DL | OPCODE_LAND | OPCODE_LOR | OPCODE_IMPLIES | OPCODE_ITE
                | OPCODE_LNOT | OPCODE_DOMAIN | OPCODE_SUBSET | OPCODE_RS => {
                    if let Some(&first) = appl.operands.first() {
                        let _ =
                            scan_infallible_prefix_u64(tool, first, targets, eligible_mask, mask);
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
                                );
                            }
                        }
                    }
                    false
                }
                OPCODE_EQ | OPCODE_NOTEQ | OPCODE_IN | OPCODE_NOTIN | OPCODE_EQUIV | OPCODE_FA
                | OPCODE_CUP | OPCODE_CAP | OPCODE_SETDIFF => {
                    if let Some(&first) = appl.operands.first() {
                        let before = *mask;
                        if scan_infallible_prefix_u64(tool, first, targets, eligible_mask, mask) {
                            let added_first = *mask & !before;
                            let max_first = if added_first == 0 {
                                0
                            } else {
                                63 - added_first.leading_zeros()
                            };
                            if let Some(&second) = appl.operands.get(1) {
                                let mut second_mask = 0u64;
                                let _ = scan_infallible_prefix_u64(
                                    tool,
                                    second,
                                    targets,
                                    eligible_mask,
                                    &mut second_mask,
                                );
                                let min_second = if second_mask == 0 {
                                    64
                                } else {
                                    second_mask.trailing_zeros()
                                };
                                if added_first == 0 || min_second > max_first {
                                    *mask |= second_mask;
                                }
                            }
                        }
                    }
                    false
                }
                OPCODE_TUP | OPCODE_SE => {
                    for &elem in &appl.operands {
                        if !scan_infallible_prefix_u64(tool, elem, targets, eligible_mask, mask) {
                            return false;
                        }
                    }
                    true
                }
                OPCODE_RC => {
                    for &pair_node in &appl.operands {
                        if tool.sema.kind(pair_node) != OP_APPL_KIND {
                            return false;
                        }
                        let pair = &tool.sema.op_appl(pair_node).operands;
                        if pair.len() != 2
                            || !scan_infallible_prefix_u64(
                                tool,
                                pair[1],
                                targets,
                                eligible_mask,
                                mask,
                            )
                        {
                            return false;
                        }
                    }
                    true
                }
                _ => {
                    if opcode == 0 && appl.operands.len() <= 2 && is_method_op(tool, appl.operator)
                    {
                        if let Some(&first) = appl.operands.first() {
                            if scan_infallible_prefix_u64(tool, first, targets, eligible_mask, mask)
                                && appl.operands.len() == 2
                            {
                                let _ = scan_infallible_prefix_u64(
                                    tool,
                                    appl.operands[1],
                                    targets,
                                    eligible_mask,
                                    mask,
                                );
                            }
                        }
                    }
                    false
                }
            }
        }
        _ => false,
    }
}

fn is_method_op(tool: &ToolInner, op: Nid) -> bool {
    matches!(tool.tool_object(op), Some(Obj::Value(val)) if MethodValue::of(&val).is_some())
}

pub(super) fn is_non_branching_guard(tool: &ToolInner, node: Nid) -> bool {
    if tool.sema.kind(node) != OP_APPL_KIND {
        return false;
    }
    matches!(
        tool.op_code_of(tool.sema.op_appl(node).operator),
        OPCODE_LNOT
            | OPCODE_EQ
            | OPCODE_NOTEQ
            | OPCODE_IN
            | OPCODE_NOTIN
            | OPCODE_SUBSETEQ
            | OPCODE_BF
            | OPCODE_RS
            | OPCODE_ENABLED
    )
}

pub(super) fn expr_uses_only_mask(
    tool: &ToolInner,
    node: Nid,
    defs: &[Nid],
    allowed: u64,
    depth: usize,
) -> bool {
    if node.is_null() || depth > 24 {
        return false;
    }
    match tool.sema.kind(node) {
        NUMERAL_KIND | DECIMAL_KIND | STRING_KIND => true,
        LABEL_KIND => {
            expr_uses_only_mask(tool, tool.sema.label_body(node), defs, allowed, depth + 1)
        }
        OP_APPL_KIND => {
            let appl = tool.sema.op_appl(node);
            if let Some(pos) = defs.iter().position(|&d| d == appl.operator) {
                if (allowed & (1u64 << pos)) == 0 {
                    return false;
                }
            }
            appl.ranges
                .iter()
                .all(|&r| expr_uses_only_mask(tool, r, defs, allowed, depth + 1))
                && appl
                    .operands
                    .iter()
                    .all(|&o| expr_uses_only_mask(tool, o, defs, allowed, depth + 1))
        }
        LET_IN_KIND => match &tool.sema.node(node).data {
            Data::LetIn(li) => {
                expr_uses_only_mask(tool, li.body, defs, allowed, depth + 1)
                    && li.op_defs.iter().all(|&d| {
                        expr_uses_only_mask(
                            tool,
                            tool.sema.op_def(d).body,
                            defs,
                            allowed,
                            depth + 1,
                        )
                    })
            }
            _ => false,
        },
        SUBST_IN_KIND | AP_SUBST_IN_KIND => match &tool.sema.node(node).data {
            Data::SubstIn(s) | Data::ApSubstIn(s) => {
                expr_uses_only_mask(tool, s.body, defs, allowed, depth + 1)
                    && s.substs
                        .iter()
                        .all(|sub| expr_uses_only_mask(tool, sub.expr, defs, allowed, depth + 1))
            }
            _ => false,
        },
        _ => false,
    }
}
