//! O percurso que dá a cada nó da especificação o objeto de ferramenta: os números, as cadeias e os nomes que a tabela de definições já conhece.
//!
//! Derivado de `tlc2/tool/impl/SpecProcessor.java (processConstants)` do TLA+ Tools, tag v1.7.4 (commit 5a47802b). Licença MIT do original: veja
//! NOTICE.

use crate::lock::lock;
use tla_msg::ec;
use tla_sema::ast::*;
use tla_sema::graph::{Data, Nid};
use tla_value::error::{fail_code, VResult};
use tla_value::Value;

use crate::obj::Obj;
use crate::tool::ToolInner;

impl ToolInner {
    /// `processConstants(expr)`.
    pub(super) fn process_constants(&self, expr: Nid) -> VResult<()> {
        match self.sema.kind(expr) {
            MODULE_KIND => {
                let module = self.sema.module(expr);
                let op_defs = module
                    .op_defs
                    .clone()
                    .expect("as listas do módulo foram calculadas");
                let assumptions = module.assumptions.clone();
                let theorems = module.theorems.clone();
                for op_def in op_defs {
                    if let Some(Obj::Node(def)) = self.tool_object(op_def) {
                        lock(&self.spec).processed_defs.insert(def);
                        self.process_constants(self.sema.op_def(def).body)?;
                    }
                    self.process_constants(self.sema.op_def(op_def).body)?;
                }
                for inner in self.sema.inner_modules(expr) {
                    self.process_constants(inner)?;
                }
                for assumption in assumptions {
                    self.process_constants(assumption)?;
                }
                for theorem in theorems {
                    self.process_constants(theorem)?;
                }
            }
            OP_APPL_KIND => {
                let appl = self.sema.op_appl(expr);
                let op_node = appl.operator;
                if let Some(val) = self.defn(self.name_tok(op_node)) {
                    self.set_tool_object(op_node, val);
                } else {
                    for arg in appl.operands.clone() {
                        if !arg.is_null() {
                            self.process_constants(arg)?;
                        }
                    }
                    for bound in appl.ranges.clone() {
                        self.process_constants(bound)?;
                    }
                }
            }
            LET_IN_KIND => {
                let Data::LetIn(let_in) = &self.sema.node(expr).data else {
                    unreachable!("LetInNode")
                };
                for op_def in &let_in.op_defs {
                    if self.sema.kind(*op_def) == USER_DEFINED_OP_KIND {
                        self.process_constants(self.sema.op_def(*op_def).body)?;
                    } else if let Data::ThmOrAssumpDef(thm) = &self.sema.node(*op_def).data {
                        self.process_constants(thm.body)?;
                    }
                }
                self.process_constants(let_in.body)?;
            }
            SUBST_IN_KIND | AP_SUBST_IN_KIND => {
                let (substs, body) = match &self.sema.node(expr).data {
                    Data::SubstIn(subst) | Data::ApSubstIn(subst) => {
                        (subst.substs.clone(), subst.body)
                    }
                    _ => unreachable!("SubstInNode"),
                };
                for sub in &substs {
                    self.process_constants(sub.expr)?;
                }
                self.process_constants(body)?;
            }
            NUMERAL_KIND => {
                let Data::Numeral(numeral) = &self.sema.node(expr).data else {
                    unreachable!("NumeralNode")
                };
                let val = Value::Int(numeral.value);
                // Sem este teste um número maior que `Integer.MAX_VALUE` valeria 0.
                if numeral.big.is_some() {
                    return fail_code(ec::TLC_INTEGER_TOO_BIG, self.node_text(expr));
                }
                self.set_tool_object(expr, Obj::Value(val));
            }
            DECIMAL_KIND => {
                return fail_code(ec::TLC_CANT_HANDLE_REAL_NUMBERS, self.node_text(expr));
            }
            STRING_KIND => {
                let Data::Str { value } = &self.sema.node(expr).data else {
                    unreachable!("StringNode")
                };
                self.set_tool_object(expr, Obj::Value(Value::string(value)));
            }
            ASSUME_KIND => {
                let Data::Assume(assume) = &self.sema.node(expr).data else {
                    unreachable!("AssumeNode")
                };
                self.process_constants(assume.expr)?;
            }
            THEOREM_KIND => {
                let Data::Theorem(theorem) = &self.sema.node(expr).data else {
                    unreachable!("TheoremNode")
                };
                self.process_constants(theorem.expr)?;
            }
            OP_ARG_KIND => {
                let op_arg = self.sema.op_arg_target(expr);
                if self.sema.kind(op_arg) == USER_DEFINED_OP_KIND {
                    let first_time = lock(&self.spec).processed_defs.insert(op_arg);
                    if first_time {
                        self.process_constants(self.sema.op_def(op_arg).body)?;
                    }
                }
            }
            LABEL_KIND => {
                self.process_constants(self.sema.label_body(expr))?;
            }
            _ => {}
        }
        Ok(())
    }
}
