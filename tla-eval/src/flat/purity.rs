use tla_sema::ast::*;
use tla_sema::graph::{Data, Nid};

use super::cx::{Cx, MAX_DEPTH};

impl Cx<'_> {
    pub fn impure(&mut self, node: Nid, depth: usize) -> bool {
        if node.is_null() {
            return false;
        }
        if depth > MAX_DEPTH {
            return true;
        }
        match &self.tool.sema.node(node).data {
            Data::Label(label) => self.impure(label.body, depth + 1),
            Data::LetIn(let_in) => {
                let defs = let_in.op_defs.clone();
                let body = let_in.body;
                defs.iter()
                    .any(|&def| self.impure(self.tool.sema.op_def(def).body, depth + 1))
                    || self.impure(body, depth + 1)
            }
            Data::OpAppl(appl) => {
                let operator = appl.operator;
                let children: Vec<Nid> = appl
                    .operands
                    .iter()
                    .chain(appl.ranges.iter())
                    .copied()
                    .collect();
                self.impure_operator(operator, depth)
                    || children.iter().any(|&child| self.impure(child, depth + 1))
            }
            _ => false,
        }
    }

    fn impure_operator(&mut self, operator: Nid, depth: usize) -> bool {
        if let Some(known) = self.purity.get(&operator) {
            return *known;
        }
        if !self.visiting.insert(operator) {
            return false;
        }
        let verdict = match self.std_method(operator) {
            Some((module, name)) => !pure_method(&module, &name),
            None => {
                self.tool.sema.kind(operator) == USER_DEFINED_OP_KIND && {
                    let body = self.tool.sema.op_def(operator).body;
                    self.impure(body, depth + 1)
                }
            }
        };
        self.visiting.remove(&operator);
        if self.visiting.is_empty() || verdict {
            self.purity.insert(operator, verdict);
        }
        verdict
    }
}

fn pure_method(module: &str, name: &str) -> bool {
    match module {
        "Naturals" | "Integers" | "Sequences" | "FiniteSets" | "Bags" => true,
        "TLC" => !matches!(
            name,
            "Print"
                | "PrintT"
                | "Assert"
                | "TLCGet"
                | "TLCSet"
                | "JavaTime"
                | "RandomElement"
                | "TLCEval"
                | "Trace"
                | "TLCDefer"
                | "Any"
        ),
        _ => false,
    }
}
