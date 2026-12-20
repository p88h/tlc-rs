use std::collections::HashSet;

use tla_sema::ast::*;
use tla_sema::graph::{Data, Nid};

use super::strict_analysis::{is_pure_in_scope, Scope};
use super::ToolInner;

fn is_closed_pure(
    tool: &ToolInner,
    node: Nid,
    prior_lets: &[Nid],
    closed_mask: u64,
    substituted: &HashSet<Nid>,
) -> bool {
    let closed = Scope {
        params: Some(&[]),
        substituted,
    };
    !node.is_null()
        && tool.sema.is_expr_node(node)
        && tool.sema.node(node).lvl.level <= VARIABLE_LEVEL
        && is_pure_in_scope(tool, node, prior_lets, closed_mask, 0, closed)
}

pub(super) fn closed_lazy_nodes(tool: &ToolInner, substituted: &HashSet<Nid>) -> Vec<bool> {
    let mut closed = vec![false; tool.sema.node_count()];
    for index in 0..tool.sema.node_count() {
        let node = Nid(index as u32);
        match &tool.sema.node(node).data {
            Data::OpAppl(appl) if tool.op_code_of(appl.operator) == 0 => {
                for &arg in &appl.operands {
                    if is_closed_pure(tool, arg, &[], 0, substituted) {
                        closed[arg.0 as usize] = true;
                    }
                }
            }
            Data::LetIn(let_in) => {
                let defs = &let_in.op_defs[..let_in.op_defs.len().min(64)];
                let mut mask = 0u64;
                for (idx, &def) in defs.iter().enumerate() {
                    let body = tool.sema.op_def(def).body;
                    if tool.sema.arity(def) == 0
                        && is_closed_pure(tool, body, &defs[..idx], mask, substituted)
                    {
                        mask |= 1u64 << idx;
                        closed[body.0 as usize] = true;
                    }
                }
            }
            _ => {}
        }
    }
    closed
}
