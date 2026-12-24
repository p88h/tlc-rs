//! O avaliador (`Tool`): consultas de símbolos, avaliação de expressões, geração dos estados iniciais e dos sucessores, `ENABLED` e as verificações de modelo.
//!
//! Derivado de `tlc2/tool/impl/Tool.java, Spec.java e FastTool.java` do TLA+ Tools, tag v1.7.4 (commit 5a47802b). Licença MIT do original: veja
//! NOTICE.

mod action_comp;
#[cfg(test)]
mod action_comp_tests;
mod action_dispatch;
mod action_ir;
mod action_ir_compile;
mod bitset;
pub(crate) mod call_scc;
mod checks;
mod compiled;
mod compiled_build;
mod conjunct_reorder;
mod conjunct_reorder_analyze;
mod conjunct_reorder_guard;
mod conjunct_reorder_partial;
mod conjunct_reorder_sc;
#[cfg(test)]
mod conjunct_reorder_tests;
mod conjunct_reorder_walk;
mod const_fold;
#[cfg(test)]
mod const_fold_tests;
mod contexts;
mod direct_fcn;
mod eager_args;
mod enabled;
mod enabled_unchanged;
mod eval;
mod eval_appl;
mod eval_except;
mod eval_funcs;
mod eval_in;
mod eval_logic;
mod eval_sets;
mod eval_sso;
mod init;
mod init_bind;
pub mod ir_stats;
mod layout_learn;
mod let_guards;
mod let_primed;
mod level_exact;
pub use layout_learn::merge_partial_layout;
mod lookup;
mod next;
mod next_appl;
mod next_arms;
mod next_tail;
mod next_unchanged;
mod node_info;
mod op_purity;
#[cfg(test)]
mod op_purity_tests;
pub(crate) mod pred_cache;
mod quant_cache;
mod range_plan;
mod range_quant;
mod resolved;
mod state_fp;
mod state_ir;
mod state_ir_coll;
mod state_ir_coll_compile;
mod state_ir_compile;
mod state_ir_ext;
mod state_ir_inline;
mod state_ir_val;
mod state_ir_val_compile;
mod strict_analysis;
mod strict_cond;
#[cfg(test)]
mod strict_cond_tests;
#[cfg(test)]
mod strict_shape_bench;
mod type_infer;

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Arc, OnceLock, Weak};

use tla_intern::Tok;
use tla_sema::graph::{Data, Nid};
use tla_sema::sema::Sema;
use tla_syntax::config::ModelConfig;
use tla_value::error::VResult;
use tla_value::spin::Spin;
use tla_value::{Fp64, MVPerm};

pub(crate) use const_fold::collect_substituted_ops;
pub use contexts::{ContextEnumerator, QuantVar};
pub use type_infer::{InferredLayout, Refusal};

use crate::action::Action;
use crate::fast_map::{DenseMap, FastMap};
use crate::lock::lock;
use crate::obj::Obj;
use crate::state::{State, StateMut};

/// O código de operador ainda não calculado no cache de `op_code_of`.
const OPCODE_UNSET: i32 = i32::MIN;

/// `IStateFunctor`: quem recebe cada estado inicial.
pub trait StateFunctor {
    fn add_state(&mut self, state: Arc<StateMut>) -> VResult<()>;
}

/// `INextStateFunctor`: quem recebe cada sucessor, com o estado de origem e a ação.
pub trait NextStateFunctor {
    fn add_next(
        &mut self,
        current: &State,
        action: &Action,
        successor: Arc<StateMut>,
    ) -> VResult<()>;
}

/// O avaliador compartilhado: os valores que o avaliador define guardam uma cópia dele, como os
/// objetos de Java guardam a referência para o `ITool`.
pub type Tool = Arc<ToolInner>;

/// O que o processamento da especificação e da configuração monta.
#[derive(Default)]
pub struct SpecData {
    /// Os nós `OpDeclNode` das variáveis, na ordem de declaração.
    pub variables: Vec<Nid>,
    pub init_preds: Vec<Action>,
    pub next_pred: Option<Action>,
    pub temporals: Vec<(Action, String)>,
    pub implied_temporals: Vec<(Action, String)>,
    /// Os módulos que trazem um algoritmo PlusCal, cuja tradução o front-end não confere.
    pub pluscal_units: Vec<String>,
    pub invariants: Vec<(Action, String)>,
    pub implied_inits: Vec<(Action, String)>,
    pub implied_actions: Vec<(Action, String)>,
    pub model_constraints: Vec<Nid>,
    pub action_constraints: Vec<Nid>,
    pub assumptions: Vec<Nid>,
    pub assumption_is_axiom: Vec<bool>,
    /// As ações em que o Next se divide (`Tool.actions`).
    pub actions: Vec<Action>,
    /// As permutações da simetria, se há (`getSymmetryPerms`).
    pub perms: Option<Vec<MVPerm>>,
    /// A visão (`VIEW`), se há.
    pub view: Option<Nid>,
    pub root_module: Option<Nid>,
    /// Todos os módulos da tabela de módulos externos, na ordem em que a análise os terminou.
    pub module_nodes: Vec<Nid>,
    /// A configuração (`ModelConfig`).
    pub config: ModelConfig,
    /// `unprocessedDefns`: a tabela de definições antes de as constantes serem pré-avaliadas.
    pub unprocessed_defns: HashMap<Tok, Obj>,
    pub processed_defs: HashSet<Nid>,
    pub pre_evaluated_ops: HashSet<Nid>,
}

/// Os dados do avaliador.
pub struct ToolInner {
    me: Weak<ToolInner>,
    pub sema: Arc<Sema>,
    pub fp64: Arc<Fp64>,
    objects: Spin<DenseMap<Obj>>,
    defns: Spin<FastMap<Tok, Obj>>,
    /// O código do operador embutido de cada nó de operador, calculado na primeira vez
    /// (`BuiltInOPs.getOpCode` é uma busca por tabela; a comparação de nomes custava a cada nó).
    opcodes: Vec<AtomicI32>,
    empty_state: Spin<Option<State>>,
    pub spec: Spin<SpecData>,
    names: Spin<DenseMap<Tok>>,
    /// O que não muda depois do processamento, por nó (card CD-TLARS-030).
    resolved: OnceLock<resolved::Resolved>,
    ext_mode: AtomicBool,
}

impl std::fmt::Debug for ToolInner {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("ToolInner")
    }
}

impl ToolInner {
    /// Um avaliador sem definições, sobre o grafo semântico já analisado.
    pub fn new(sema: Sema, fp64: Arc<Fp64>) -> Tool {
        let node_count = sema.node_count();
        let opcodes = (0..node_count)
            .map(|_| AtomicI32::new(OPCODE_UNSET))
            .collect();
        Arc::new_cyclic(|me| ToolInner {
            me: me.clone(),
            sema: Arc::new(sema),
            fp64,
            objects: Spin::new(DenseMap::with_capacity(node_count)),
            defns: Spin::new(FastMap::default()),
            opcodes,
            empty_state: Spin::new(None),
            spec: Spin::new(SpecData::default()),
            names: Spin::new(DenseMap::with_capacity(node_count)),
            resolved: OnceLock::new(),
            ext_mode: AtomicBool::new(false),
        })
    }

    /// Uma cópia do avaliador para uma thread de busca: compartilha o grafo semântico imutável, mas
    /// tem a sua própria contagem de referência (`Arc<ToolInner>`) e cópias independentes dos
    /// valores constantes da tabela congelada.
    pub fn worker_copy(&self) -> Tool {
        let node_count = self.sema.node_count();
        let opcodes = self
            .opcodes
            .iter()
            .map(|cell| AtomicI32::new(cell.load(Ordering::Relaxed)))
            .collect();
        let resolved = OnceLock::new();
        if let Some(frozen_resolved) = self.resolved.get() {
            let _ = resolved.set(frozen_resolved.worker_copy());
        }
        Arc::new_cyclic(|me| ToolInner {
            me: me.clone(),
            sema: Arc::clone(&self.sema),
            fp64: Arc::clone(&self.fp64),
            objects: Spin::new(DenseMap::with_capacity(node_count)),
            defns: Spin::new(FastMap::default()),
            opcodes,
            empty_state: Spin::new(Some(State::Mut(Arc::new(StateMut::empty())))),
            spec: Spin::new(SpecData::default()),
            names: Spin::new(DenseMap::with_capacity(node_count)),
            resolved,
            ext_mode: AtomicBool::new(self.ext_mode()),
        })
    }

    pub fn set_ext_mode(&self, enabled: bool) {
        self.ext_mode.store(enabled, Ordering::Relaxed);
    }

    #[inline]
    pub fn ext_mode(&self) -> bool {
        self.ext_mode.load(Ordering::Relaxed)
    }

    /// Uma cópia do avaliador compartilhado, para os valores que o guardam.
    pub fn handle(&self) -> Tool {
        self.me.upgrade().expect("o avaliador está vivo")
    }

    /// `BuiltInOPs.getOpCode(name)` do operador do nó `op_node` (0 para os definidos pelo usuário),
    /// calculado uma vez por nó.
    #[inline]
    pub(crate) fn op_code_of(&self, op_node: Nid) -> i32 {
        match self.opcodes.get(op_node.0 as usize) {
            Some(cell) => {
                let cached = cell.load(Ordering::Relaxed);
                if cached != OPCODE_UNSET {
                    return cached;
                }
                let computed = crate::opcode::op_code(&self.sema.name(op_node));
                cell.store(computed, Ordering::Relaxed);
                computed
            }
            None => crate::opcode::op_code(&self.sema.name(op_node)),
        }
    }

    /// `getToolObject(toolId)`.
    pub fn tool_object(&self, node: Nid) -> Option<Obj> {
        // Depois de `freeze` a tabela é só de leitura, e a cópia por nó dispensa a trava: ela era
        // tomada em cada consulta de símbolo, e com N threads a disputa aparecia (CD-TLARS-091).
        if let Some(object) = self.frozen_object(node) {
            return object;
        }
        lock(&self.objects).get(node.0)
    }

    /// `setToolObject(toolId, obj)`.
    pub fn set_tool_object(&self, node: Nid, obj: Obj) {
        lock(&self.objects).insert(node.0, obj);
    }

    /// `setToolObject(toolId, obj)` com um objeto que pode ser nulo: nulo apaga o que havia.
    pub fn set_tool_object_opt(&self, node: Nid, obj: Option<Obj>) {
        match obj {
            Some(obj) => self.set_tool_object(node, obj),
            None => {
                lock(&self.objects).remove(node.0);
            }
        }
    }

    /// `defns.put(name, obj)` com um objeto que pode ser nulo: nulo apaga o que havia.
    pub fn set_defn_opt(&self, name: Tok, obj: Option<Obj>) {
        match obj {
            Some(obj) => self.set_defn(name, obj),
            None => {
                lock(&self.defns).remove(&name);
            }
        }
    }

    /// `defns.snapshot()`.
    pub fn defns_snapshot(&self) -> HashMap<Tok, Obj> {
        lock(&self.defns)
            .iter()
            .map(|(name, obj)| (*name, obj.clone()))
            .collect()
    }

    /// `defns.get(name)`.
    pub fn defn(&self, name: Tok) -> Option<Obj> {
        lock(&self.defns).get(&name).cloned()
    }

    /// `defns.put(name, obj)`.
    pub fn set_defn(&self, name: Tok, obj: Obj) {
        lock(&self.defns).insert(name, obj);
    }

    /// O nome do símbolo, internado (`getName()` é um `UniqueString`).
    pub fn name_tok(&self, node: Nid) -> Tok {
        if let Some(frozen) = self.frozen_name(node) {
            if let Some(tok) = frozen {
                return tok;
            }
            // Um nome que a tabela não guardou: a tabela de nomes é uma só, então internar de novo
            // na thread corrente dá o mesmo número.
            return tla_intern::intern(&self.sema.name(node));
        }
        if let Some(tok) = lock(&self.names).get(node.0) {
            return tok;
        }
        let tok = tla_intern::intern(&self.sema.name(node));
        lock(&self.names).insert(node.0, tok);
        tok
    }

    /// O texto de um nó nas mensagens (`SemanticNode.toString()`): o número ou a imagem dele, ou
    /// a posição no texto da especificação.
    pub fn node_text(&self, node: Nid) -> String {
        match &self.sema.node(node).data {
            Data::Numeral(numeral) => numeral.image.clone(),
            Data::Decimal(decimal) => decimal.image.clone(),
            _ => self.sema.location(node).to_string(),
        }
    }

    /// `TLCState.Empty`: o estado sem valor algum. Depois de `freeze` a cópia é da tabela congelada,
    /// sem trava: a expansão pede o estado vazio a cada invariante de cada sucessor.
    pub fn empty_state(&self) -> State {
        if let Some(frozen) = self.frozen() {
            return frozen.empty_state.clone();
        }
        let mut slot = lock(&self.empty_state);
        slot.get_or_insert_with(|| State::Mut(Arc::new(StateMut::empty())))
            .clone()
    }

    /// Recria `TLCState.Empty` depois de as variáveis serem definidas (`TLCStateMut.setVariables`).
    pub fn reset_empty_state(&self) {
        *lock(&self.empty_state) = Some(State::Mut(Arc::new(StateMut::empty())));
    }
}
