use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use tla_sema::ast::*;
use tla_sema::graph::{Data, Nid};

use super::strict_analysis::{is_pure_in_scope, Scope};
use super::ToolInner;

pub(super) struct PureLazyNodes {
    pub closed: Vec<bool>,
    pub params: HashMap<u32, Box<[Nid]>>,
}

impl PureLazyNodes {
    fn mark(&mut self, node: Nid, params: Vec<Nid>) {
        if params.is_empty() {
            self.closed[node.0 as usize] = true;
            return;
        }
        let mut params = params;
        params.sort_unstable_by_key(|p| p.0);
        params.dedup();
        self.params.insert(node.0, params.into_boxed_slice());
    }
}

fn pure_params(
    tool: &ToolInner,
    node: Nid,
    prior_lets: &[Nid],
    pure_mask: u64,
    substituted: &HashSet<Nid>,
) -> Option<Vec<Nid>> {
    let free = RefCell::new(Vec::new());
    let scope = Scope {
        params: Some(&[]),
        substituted,
        free: Some(&free),
    };
    let pure = !node.is_null()
        && tool.sema.is_expr_node(node)
        && tool.sema.node(node).lvl.level <= VARIABLE_LEVEL
        && is_pure_in_scope(tool, node, prior_lets, pure_mask, 0, scope);
    pure.then(|| free.into_inner())
}

pub(super) fn closed_lazy_nodes(tool: &ToolInner, substituted: &HashSet<Nid>) -> PureLazyNodes {
    let mut nodes = PureLazyNodes {
        closed: vec![false; tool.sema.node_count()],
        params: HashMap::new(),
    };
    for index in 0..tool.sema.node_count() {
        let node = Nid(index as u32);
        match &tool.sema.node(node).data {
            Data::OpAppl(appl) if tool.op_code_of(appl.operator) == 0 => {
                for &arg in &appl.operands {
                    if let Some(params) = pure_params(tool, arg, &[], 0, substituted) {
                        nodes.mark(arg, params);
                    }
                }
            }
            Data::LetIn(let_in) => {
                let defs = &let_in.op_defs[..let_in.op_defs.len().min(64)];
                let mut closed_mask = 0u64;
                let mut mask = 0u64;
                let mut inherited: Vec<Nid> = Vec::new();
                for (idx, &def) in defs.iter().enumerate() {
                    if tool.sema.arity(def) != 0 {
                        continue;
                    }
                    let body = tool.sema.op_def(def).body;
                    let prior = &defs[..idx];
                    if pure_params(tool, body, prior, closed_mask, substituted)
                        .is_some_and(|params| params.is_empty())
                    {
                        closed_mask |= 1u64 << idx;
                        mask |= 1u64 << idx;
                        nodes.mark(body, Vec::new());
                    } else if let Some(mut params) =
                        pure_params(tool, body, prior, mask, substituted)
                    {
                        mask |= 1u64 << idx;
                        params.extend_from_slice(&inherited);
                        inherited.clone_from(&params);
                        nodes.mark(body, params);
                    }
                }
            }
            _ => {}
        }
    }
    nodes
}
