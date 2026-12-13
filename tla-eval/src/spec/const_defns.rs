//! A pré-avaliação das definições constantes: cada definição sem argumentos e de nível constante vira o valor dela, para a especificação não calcular a mesma expressão a cada estado.
//!
//! Derivado de `tlc2/tool/impl/SpecProcessor.java (processConstantDefns)` do TLA+ Tools, tag v1.7.4 (commit 5a47802b). Licença MIT do original: veja
//! NOTICE.

use crate::lock::lock;
use tla_msg::ec;
use tla_sema::graph::Nid;
use tla_value::error::{catch_throwable, fail_params, ErrorClass, VResult};
use tla_value::Value;

use crate::context::Context;
use crate::obj::Obj;
use crate::opcode::eval_control;
use crate::tool::ToolInner;
use crate::values::MethodValue;

impl ToolInner {
    /// `processConstantDefns()`: roda em cada módulo da tabela, menos nos instanciados que têm
    /// parâmetros (`CONSTANT` ou `VARIABLE`).
    pub(super) fn process_constant_defns(&self) -> VResult<()> {
        let modules = lock(&self.spec).module_nodes.clone();
        for module in modules {
            if !self.is_instantiated_with_parameters(module) {
                self.process_constant_defns_in(module)?;
            }
        }
        Ok(())
    }

    fn is_instantiated_with_parameters(&self, module: Nid) -> bool {
        self.sema.module(module).is_instantiated
            && (!self.module_constants_of(module).is_empty()
                || !self.module_variables_of(module).is_empty())
    }

    /// `Value.initialize()`: normaliza por completo e percorre a impressão digital, que deixa em
    /// cache o que o valor guarda convertido; um operador só normaliza.
    fn initialize_value(&self, value: &Value) -> VResult<()> {
        value.deep_normalize()?;
        if MethodValue::of(value).is_none() {
            value.fingerprint(&self.fp64, 0)?;
        }
        Ok(())
    }

    /// `WorkerValue.demux(evaluator, opDef)` com um só trabalhador: o valor do corpo, normalizado.
    pub(crate) fn evaluate_constant_body(&self, op_def: Nid) -> VResult<Value> {
        let empty = self.empty_state();
        let body = self.sema.op_def(op_def).body;
        let value = self.eval(
            body,
            &Context::empty(),
            &empty,
            Some(&empty),
            eval_control::CLEAR,
        )?;
        value.deep_normalize()?;
        Ok(value)
    }

    /// `processConstantDefns(mod)`.
    fn process_constant_defns_in(&self, module: Nid) -> VResult<()> {
        for decl in self.module_constants_of(module) {
            match self.tool_object(decl) {
                Some(Obj::Value(value)) => self.initialize_value(&value)?,
                Some(Obj::Node(op_def)) if self.sema.is_op_def(op_def) => {
                    self.convert_substituted_constant(decl, op_def)?
                }
                _ => {}
            }
        }
        for op_def in self.module_op_defs_of(module) {
            self.pre_evaluate(op_def);
        }
        for inner in self.sema.inner_modules(module) {
            self.process_constant_defns_in(inner)?;
        }
        Ok(())
    }

    /// Um operador definido substitui uma constante declarada: o número de argumentos tem de
    /// ser o mesmo e, sem argumentos, a definição é avaliada uma vez.
    fn convert_substituted_constant(&self, decl: Nid, op_def: Nid) -> VResult<()> {
        let const_name = self.sema.name(decl).to_string();
        let def_name = self.sema.name(op_def).to_string();
        if self.sema.arity(op_def) != self.sema.arity(decl) {
            return fail_params(
                ec::TLC_CONFIG_WRONG_SUBSTITUTION_NUMBER_OF_ARGS,
                &[const_name, def_name],
            );
        }
        if self.sema.arity(op_def) != 0 {
            return Ok(());
        }
        match self.evaluate_constant_body(op_def) {
            Ok(value) => {
                self.set_tool_object(op_def, Obj::Value(value));
                Ok(())
            }
            Err(error) if matches!(error.class, ErrorClass::TlcRuntime | ErrorClass::Eval) => {
                let addendum = if error.class == ErrorClass::Eval {
                    String::new()
                } else {
                    format!(" - specifically: {}", error.message)
                };
                fail_params(
                    ec::TLC_CONFIG_SUBSTITUTION_NON_CONSTANT,
                    &[const_name, def_name, addendum],
                )
            }
            Err(error) => Err(error),
        }
    }

    /// A definição sem argumentos e de nível constante vira valor; se a avaliação falha (um
    /// operador que só vale em certos contextos, como `Reals!Infinity`), a definição fica como
    /// está.
    fn pre_evaluate(&self, op_def: Nid) {
        let originally = self.sema.op_def(op_def).sym.originally_defined_in;
        let evaluate = originally.is_null()
            || !self.sema.module(originally).is_instantiated
            || (self.module_constants_of(originally).is_empty()
                && self.module_variables_of(originally).is_empty());
        if !evaluate || self.sema.arity(op_def) != 0 {
            return;
        }
        let Obj::Node(real) = self.lookup(op_def, &Context::empty(), false) else {
            return;
        };
        if !self.sema.is_op_def(real) {
            return;
        }
        if self.get_level_bound(self.sema.op_def(real).body, &Context::empty()) != 0 {
            return;
        }
        let name = self.name_tok(real);
        if let Ok(value) = catch_throwable(|| self.evaluate_constant_body(real)) {
            self.set_tool_object(real, Obj::Value(value.clone()));
            lock(&self.spec).pre_evaluated_ops.insert(real);
            if matches!(self.defn(name), Some(Obj::Node(node)) if node == real) {
                self.set_defn(name, Obj::Value(value));
            }
        }
    }
}
