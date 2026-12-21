use std::cell::RefCell;
use std::collections::HashSet;

use tla_sema::graph::Nid;

use crate::context::Context;
use crate::obj::Obj;

use super::call_scc::CallScc;
use super::strict_analysis::{is_pure_in_scope, Callees, Scope};
use super::ToolInner;

pub(crate) struct OpPurity {
    scc: CallScc,
}

impl OpPurity {
    pub(crate) fn build(tool: &ToolInner, substituted: &HashSet<Nid>) -> OpPurity {
        let scc = CallScc::build(tool, |op, callees| {
            if !resolves_to_itself(tool, op) {
                return false;
            }
            let found = RefCell::new(std::mem::take(callees));
            let scope = Scope {
                params: None,
                substituted,
                callees: Callees::Record(&found),
            };
            let local = is_pure_in_scope(tool, tool.sema.op_def(op).body, &[], 0, 0, scope);
            *callees = found.into_inner();
            local
        });
        OpPurity { scc }
    }

    pub(crate) fn is_pure(&self, op: Nid) -> bool {
        self.scc.is_pure(op)
    }
}

fn resolves_to_itself(tool: &ToolInner, op: Nid) -> bool {
    matches!(tool.lookup(op, &Context::empty(), false), Obj::Node(n) if n == op)
}
