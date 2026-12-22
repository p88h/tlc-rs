use std::collections::HashSet;

use tla_sema::ast::*;
use tla_sema::graph::{Data, Nid};

use crate::opcode::*;

use super::ToolInner;

const MAX_DEPTH: usize = 256;

pub(super) fn primed_let_mask(tool: &ToolInner, body: Nid, defs: &[Nid]) -> u64 {
    let mut scan = PrimedRefs {
        tool,
        defs,
        mask: 0,
        expanded: HashSet::new(),
        overflow: false,
    };
    scan.walk(body, false, 0);
    for &def in defs {
        scan.walk(tool.sema.op_def(def).body, false, 0);
    }
    if scan.overflow {
        return u64::MAX;
    }
    scan.mask
}

struct PrimedRefs<'a> {
    tool: &'a ToolInner,
    defs: &'a [Nid],
    mask: u64,
    expanded: HashSet<Nid>,
    overflow: bool,
}

fn opens_next_state(opcode: i32) -> bool {
    matches!(
        opcode,
        OPCODE_PRIME | OPCODE_UNCHANGED | OPCODE_ENABLED | OPCODE_AA | OPCODE_SA | OPCODE_CDOT
    )
}

impl PrimedRefs<'_> {
    fn walk(&mut self, node: Nid, primed: bool, depth: usize) {
        if node.is_null() || self.overflow {
            return;
        }
        if depth > MAX_DEPTH {
            self.overflow = true;
            return;
        }
        match &self.tool.sema.node(node).data {
            Data::Label(label) => self.walk(label.body, primed, depth + 1),
            Data::SubstIn(subst) | Data::ApSubstIn(subst) => {
                self.walk(subst.body, primed, depth + 1)
            }
            Data::LetIn(let_in) => {
                for &def in &let_in.op_defs {
                    self.walk(self.tool.sema.op_def(def).body, primed, depth + 1);
                }
                self.walk(let_in.body, primed, depth + 1);
            }
            Data::OpArg(arg) => {
                if self.tool.sema.kind(arg.op) == USER_DEFINED_OP_KIND {
                    self.walk(self.tool.sema.op_def(arg.op).body, primed, depth + 1);
                }
            }
            Data::OpAppl(appl) => {
                let op = appl.operator;
                if let Some(idx) = self.defs.iter().position(|&d| d == op) {
                    if primed && idx < 64 {
                        self.mask |= 1u64 << idx;
                        if self.expanded.insert(op) {
                            self.walk(self.tool.sema.op_def(op).body, true, depth + 1);
                        }
                    }
                }
                let inner = primed || opens_next_state(self.tool.op_code_of(op));
                for &range in &appl.ranges {
                    self.walk(range, inner, depth + 1);
                }
                for &operand in &appl.operands {
                    self.walk(operand, inner, depth + 1);
                }
            }
            _ => {}
        }
    }
}
