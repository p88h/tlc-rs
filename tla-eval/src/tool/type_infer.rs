use std::sync::Arc;

use tla_layout::{FiniteType, StateLayout};
use tla_sema::ast::*;
use tla_sema::graph::{Data, Nid};

use crate::context::Context;
use crate::obj::Obj;
use crate::opcode::*;
use crate::tool::ToolInner;
use tla_value::lazy::SetSubset;
use tla_value::Value;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub variable: String,
    pub reason: String,
}

#[derive(Debug)]
pub struct InferredLayout {
    pub layout: Option<StateLayout>,
    pub partial: Vec<(tla_intern::Tok, Option<FiniteType>)>,
    pub refusals: Vec<Refusal>,
}

struct Membership {
    variable: Nid,
    set: Nid,
    context: Context,
    power: bool,
}

const MAX_DEPTH: usize = 32;

impl ToolInner {
    pub fn infer_layout(&self) -> InferredLayout {
        let (variables, invariants) = {
            let spec = crate::lock::lock(&self.spec);
            (spec.variables.clone(), spec.invariants.clone())
        };
        let mut found: Vec<Membership> = Vec::new();
        for (action, _) in &invariants {
            if action.substs.is_empty() {
                self.collect_memberships(action.pred, &variables, &action.con, &mut found, 0);
            }
        }
        let empty = self.empty_state();
        let mut typed: Vec<(tla_intern::Tok, FiniteType)> = Vec::new();
        let mut partial: Vec<(tla_intern::Tok, Option<FiniteType>)> = Vec::new();
        let mut refusals = Vec::new();
        for &variable in &variables {
            let name = self.name_tok(variable);
            let label = self.node_text(variable);
            let Some(Membership {
                set,
                context,
                power,
                ..
            }) = found.iter().find(|entry| entry.variable == variable)
            else {
                partial.push((name, None));
                refusals.push(Refusal {
                    variable: label,
                    reason: "no invariant of the form `var \\in Set` gives it a type".to_string(),
                });
                continue;
            };
            let outcome = self
                .eval(*set, context, &empty, Some(&empty), eval_control::CLEAR)
                .map_err(|error| error.message.clone())
                .map(|value| {
                    if *power {
                        Value::Subset(Arc::new(SetSubset::new(value)))
                    } else {
                        value
                    }
                })
                .and_then(|value| FiniteType::from_set(&value).map_err(|error| error.to_string()));
            match outcome {
                Ok(ty) => {
                    partial.push((name, Some(ty.clone())));
                    typed.push((name, ty));
                }
                Err(reason) => {
                    partial.push((name, None));
                    refusals.push(Refusal {
                        variable: label,
                        reason,
                    });
                }
            }
        }
        if !refusals.is_empty() {
            return InferredLayout {
                layout: None,
                partial,
                refusals,
            };
        }
        match StateLayout::new(typed) {
            Ok(layout) => InferredLayout {
                layout: Some(layout),
                partial,
                refusals,
            },
            Err(error) => InferredLayout {
                layout: None,
                partial,
                refusals: vec![Refusal {
                    variable: "<state>".to_string(),
                    reason: error.to_string(),
                }],
            },
        }
    }

    pub fn variable_toks(&self) -> Vec<tla_intern::Tok> {
        let variables = crate::lock::lock(&self.spec).variables.clone();
        variables
            .into_iter()
            .map(|variable| self.name_tok(variable))
            .collect()
    }

    fn collect_memberships(
        &self,
        node: Nid,
        variables: &[Nid],
        context: &Context,
        out: &mut Vec<Membership>,
        depth: usize,
    ) {
        if node.is_null() || depth > MAX_DEPTH {
            return;
        }
        match &self.sema.node(node).data {
            Data::Label(label) => {
                self.collect_memberships(label.body, variables, context, out, depth + 1)
            }
            Data::OpAppl(appl) => {
                let opcode = self.op_code_of(appl.operator);
                match opcode {
                    OPCODE_CL | OPCODE_LAND => {
                        for &arg in &appl.operands {
                            self.collect_memberships(arg, variables, context, out, depth + 1);
                        }
                    }
                    OPCODE_IN | OPCODE_SUBSETEQ if appl.operands.len() == 2 => {
                        if let Some(variable) = self.variable_ref(appl.operands[0], variables) {
                            out.push(Membership {
                                variable,
                                set: appl.operands[1],
                                context: context.clone(),
                                power: opcode == OPCODE_SUBSETEQ,
                            });
                        }
                    }
                    0 if appl.operands.is_empty()
                        && self.sema.kind(appl.operator) == USER_DEFINED_OP_KIND
                        && matches!(
                            self.lookup(appl.operator, &Context::empty(), false),
                            Obj::Node(n) if n == appl.operator
                        ) =>
                    {
                        let def = self.sema.op_def(appl.operator);
                        if def.params.as_ref().is_none_or(Vec::is_empty) {
                            self.collect_memberships(def.body, variables, context, out, depth + 1);
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }

    fn variable_ref(&self, node: Nid, variables: &[Nid]) -> Option<Nid> {
        match &self.sema.node(node).data {
            Data::OpAppl(appl)
                if appl.operands.is_empty() && variables.contains(&appl.operator) =>
            {
                Some(appl.operator)
            }
            _ => None,
        }
    }
}
