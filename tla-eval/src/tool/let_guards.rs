use tla_sema::ast::*;
use tla_sema::graph::{Data, Nid};

use crate::opcode::*;

use super::ToolInner;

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
                        let body = match &tool.sema.node(d).data {
                            Data::OpDef(od) if od.body.is_null() => return true,
                            Data::OpDef(od) => od.body,
                            Data::ThmOrAssumpDef(t) => t.body,
                            _ => return false,
                        };
                        expr_uses_only_mask(tool, body, defs, allowed, depth + 1)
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
