//! O que não muda depois de o processamento da especificação terminar, resolvido uma vez por nó
//! (card CD-TLARS-030): o tipo do nó, o objeto de ferramenta e o corpo do operador. A tabela
//! congela no fim de `spec::construct`; antes disso a consulta cai no caminho antigo, que continua
//! sendo a definição do comportamento.
//!
//! Derivado de `tlc2/tool/impl/Spec.java e SymbolNodeValueLookupProvider.java` do TLA+ Tools, tag
//! v1.7.4 (commit 5a47802b). Licença MIT do original: veja NOTICE.

use crate::lock::lock;
use tla_intern::Tok;
use tla_sema::ast::*;
use tla_sema::graph::{Data, Nid};
use tla_value::{MVPerm, Value};

use crate::action::Action;
use crate::obj::Obj;
use crate::tool::ToolInner;
use crate::values::MethodValue;

pub(crate) use super::node_info::NodeInfo;
use super::node_info::{
    NODE_FLAG_CLOSED_PURE, NODE_FLAG_HAS_AT, NODE_FLAG_IS_OP_DEF, NODE_FLAG_TAIL_METHOD,
};

/// O que o `SpecData` guarda e a busca lê a cada estado, copiado uma vez. Sem isto a expansão de
/// cada estado tomaria a trava do `spec` e clonaria as ações: com N threads, a trava serializaria
/// a busca inteira (CD-TLARS-091).
pub(crate) struct Frozen {
    pub(crate) actions: Vec<Action>,
    pub(crate) act_progs: Vec<Option<super::action_ir::ActProg>>,
    pub(crate) dispatch: Option<super::action_dispatch::Dispatch>,
    pub(crate) model_constraints: Vec<Nid>,
    pub(crate) action_constraints: Vec<Nid>,
    pub(crate) perms: Option<Vec<MVPerm>>,
    pub(crate) view: Option<Nid>,
    /// `TLCState.Empty`, já com o número de variáveis do módulo: a checagem de cada invariante o
    /// tomava de uma trava a cada sucessor (CD-TLARS-091).
    pub(crate) empty_state: crate::state::State,
}

/// A tabela congelada, indexada pelo número do nó.
pub(crate) struct Resolved {
    info: Vec<NodeInfo>,
    /// `tool.objects` por número de nó: o que `tool_object` devolve, sem trava.
    objects: Vec<Option<Obj>>,
    /// `tool.names` por número de nó: o nome internado, sem trava.
    names: Vec<Option<Tok>>,
    /// As listas do `spec` que a busca consulta a cada estado.
    frozen: Frozen,
}

impl Resolved {
    /// Monta a tabela sobre o grafo e as tabelas já preenchidas do avaliador.
    fn build(tool: &ToolInner) -> Resolved {
        let (variables, root_preds, pre_evaluated_ops, mut frozen) = {
            let spec = lock(&tool.spec);
            let mut roots = std::collections::HashSet::new();
            for (act, _) in &spec.invariants {
                roots.insert(act.pred);
            }
            for (act, _) in &spec.implied_actions {
                roots.insert(act.pred);
            }
            for &c in &spec.model_constraints {
                roots.insert(c);
            }
            for &c in &spec.action_constraints {
                roots.insert(c);
            }
            (
                spec.variables.clone(),
                roots,
                spec.pre_evaluated_ops.clone(),
                Frozen {
                    actions: spec.actions.clone(),
                    act_progs: Vec::new(),
                    dispatch: None,
                    model_constraints: spec.model_constraints.clone(),
                    action_constraints: spec.action_constraints.clone(),
                    perms: spec.perms.clone(),
                    view: spec.view,
                    empty_state: crate::state::State::Mut(std::sync::Arc::new(
                        crate::state::StateMut::empty(),
                    )),
                },
            )
        };
        let mut info = Vec::with_capacity(tool.sema.node_count());
        // Com `TLARS_IR_STATS=1` a tabela também entrega ao contador o nome de cada operador
        // definido, para o relatório nomear os operadores interpretados (card CD-TLARS-088).
        let collect_stats = crate::tool::ir_stats::requested();
        let substituted_ops = super::const_fold::collect_substituted_ops(&tool.sema);
        let mut stat_ops: Vec<(u32, String, bool)> = Vec::new();
        let mut pure_lazy = super::closed_pure::closed_lazy_nodes(tool, &substituted_ops);
        for index in 0..tool.sema.node_count() {
            let node = Nid(index as u32);
            let kind = tool.sema.kind(node);
            let tail = match tool.tool_object(node) {
                Some(obj) => Some(obj),
                None if kind == USER_DEFINED_OP_KIND => {
                    let mut body = tool.sema.op_def(node).body;
                    let mut result = tool.tool_object(body);
                    while result.is_none() && tool.sema.kind(body) == SUBST_IN_KIND {
                        body = tool.sema.subst_in_body(body);
                        result = tool.tool_object(body);
                    }
                    result
                }
                None => None,
            };
            let op_body = match &tool.sema.node(node).data {
                Data::OpDef(def) => def.body,
                _ => Nid::NULL,
            };
            let thm_body = match &tool.sema.node(node).data {
                Data::ThmOrAssumpDef(def) => def.body,
                _ => Nid::NULL,
            };
            if let Some(Obj::Value(val)) = tail.as_ref() {
                if let Value::SetOfRcds(sor) = val {
                    sor.cache_small(val, 64);
                }
            }
            let literal = match kind {
                NUMERAL_KIND | DECIMAL_KIND | STRING_KIND => match tail.as_ref() {
                    Some(Obj::Value(value)) => Some(value.clone()),
                    _ => None,
                },
                OP_APPL_KIND => super::const_fold::fold_const_set(
                    tool,
                    node,
                    &substituted_ops,
                    &frozen.empty_state,
                )
                .or_else(|| {
                    super::const_fold::fold_const_lazy_set(
                        tool,
                        node,
                        &substituted_ops,
                        &frozen.empty_state,
                    )
                }),
                _ => None,
            };
            let bit_set = literal
                .as_ref()
                .and_then(super::bitset::BitSet64::from_value)
                .or_else(|| match tail.as_ref() {
                    Some(Obj::Value(val)) => super::bitset::BitSet64::from_value(val),
                    _ => None,
                });
            let var_slot = if kind == VARIABLE_DECL_KIND {
                variables
                    .iter()
                    .position(|decl| *decl == node)
                    .map(|slot| slot as u32)
            } else {
                None
            };
            let appl_var = match &tool.sema.node(node).data {
                Data::OpAppl(appl)
                    if appl.operands.is_empty()
                        && tool.sema.kind(appl.operator) == VARIABLE_DECL_KIND
                        && tool.sema.arity(appl.operator) == 0 =>
                {
                    Some(appl.operator)
                }
                _ => None,
            };
            let appl_var_slot = appl_var.and_then(|var| {
                variables
                    .iter()
                    .position(|decl| *decl == var)
                    .map(|slot| (var, slot as u32))
            });
            let appl_opcode = match &tool.sema.node(node).data {
                Data::OpAppl(appl) => tool.op_code_of(appl.operator),
                _ => 0,
            };
            let primed_var_slot = match &tool.sema.node(node).data {
                Data::OpAppl(appl)
                    if appl_opcode == crate::opcode::OPCODE_PRIME && appl.operands.len() == 1 =>
                {
                    let inner = appl.operands[0];
                    match &tool.sema.node(inner).data {
                        Data::OpAppl(inner_appl)
                            if inner_appl.operands.is_empty()
                                && tool.sema.kind(inner_appl.operator) == VARIABLE_DECL_KIND
                                && tool.sema.arity(inner_appl.operator) == 0 =>
                        {
                            variables
                                .iter()
                                .position(|decl| *decl == inner_appl.operator)
                                .map(|slot| (inner_appl.operator, slot as u32))
                        }
                        _ => None,
                    }
                }
                _ => None,
            };
            let has_at = may_use_at(&tool.sema, node);
            let strict_params = if kind == USER_DEFINED_OP_KIND {
                super::strict_analysis::detect_strict_params(tool, node, &substituted_ops)
            } else {
                None
            };
            let (let_pure_mask, let_strict_mask) = if kind == LET_IN_KIND {
                super::strict_analysis::detect_let_masks(tool, node, &substituted_ops)
            } else {
                (0, 0)
            };
            let strict_if_concrete = match (strict_params, kind) {
                (Some((_, _, base)), _) => super::strict_cond::strict_params_if_concrete(
                    tool,
                    node,
                    &substituted_ops,
                    base,
                ),
                (None, LET_IN_KIND) => super::strict_cond::let_mask_if_concrete(
                    tool,
                    node,
                    &substituted_ops,
                    let_pure_mask,
                    let_strict_mask,
                ),
                _ => None,
            };
            let let_plan = if kind == LET_IN_KIND {
                super::direct_fcn::detect_let_plan(
                    tool,
                    node,
                    let_pure_mask,
                    let_strict_mask,
                    &substituted_ops,
                )
            } else {
                None
            };
            let direct_fcn = if kind == USER_DEFINED_OP_KIND && tail.is_none() && !has_at {
                super::direct_fcn::detect_direct_fcn(tool, node, &substituted_ops)
            } else {
                None
            };
            let compiled = if kind == USER_DEFINED_OP_KIND && tail.is_none() {
                let definition = tool.sema.op_def(node);
                definition.params.as_deref().and_then(|params| {
                    if params.is_empty() {
                        None
                    } else {
                        crate::tool::compiled::compile(tool, definition.body, params)
                    }
                })
            } else {
                None
            };
            let state_pred = if kind == USER_DEFINED_OP_KIND && tail.is_none() {
                let definition = tool.sema.op_def(node);
                if definition.params.as_ref().is_none_or(Vec::is_empty) {
                    super::state_ir_compile::compile_nullary_pred(
                        tool,
                        &variables,
                        &substituted_ops,
                        &pre_evaluated_ops,
                        definition.body,
                    )
                } else {
                    None
                }
            } else if root_preds.contains(&node) {
                super::state_ir_compile::compile_nullary_pred(
                    tool,
                    &variables,
                    &substituted_ops,
                    &pre_evaluated_ops,
                    node,
                )
            } else {
                None
            };
            if collect_stats && kind == USER_DEFINED_OP_KIND {
                stat_ops.push((
                    node.0,
                    tool.sema.name(node).to_string(),
                    compiled.is_some() || state_pred.is_some(),
                ));
            }
            let mut flags = 0u8;
            if tool.sema.is_op_def(node) {
                flags |= NODE_FLAG_IS_OP_DEF;
            }
            if has_at {
                flags |= NODE_FLAG_HAS_AT;
            }
            if matches!(tool.sema.node(node).data, Data::OpDef(_) | Data::OpDecl(_))
                && matches!(tail.as_ref(), Some(Obj::Value(value)) if MethodValue::of(value).is_some())
            {
                flags |= NODE_FLAG_TAIL_METHOD;
            }
            if pure_lazy.closed.get(index).copied().unwrap_or(false) {
                flags |= NODE_FLAG_CLOSED_PURE;
            }
            info.push(NodeInfo {
                kind,
                op_body,
                tail,
                thm_body,
                var_slot,
                appl_var,
                appl_var_slot,
                primed_var_slot,
                appl_opcode: u8::try_from(appl_opcode).unwrap_or(0),
                flags,
                let_pure_mask,
                let_strict_mask,
                pure_params: pure_lazy.params.remove(&node.0),
                strict_if_concrete,
                let_plan,
                direct_fcn,
                bit_set,
                strict_params,
                literal,
                compiled,
                state_pred,
            });
        }
        if collect_stats {
            crate::tool::ir_stats::init(tool.sema.node_count(), stat_ops);
        }
        frozen.act_progs = frozen
            .actions
            .iter()
            .map(|action| {
                super::action_ir_compile::compile_action(
                    tool,
                    &variables,
                    &substituted_ops,
                    &pre_evaluated_ops,
                    action,
                )
            })
            .collect();
        frozen.dispatch = super::action_dispatch::Dispatch::build(&frozen.act_progs);
        if collect_stats {
            let compiled = frozen.act_progs.iter().flatten().count();
            crate::tool::ir_stats::act_compiled(frozen.act_progs.len(), compiled);
            for (action, prog) in frozen.actions.iter().zip(&frozen.act_progs) {
                if prog.is_none() {
                    eprintln!(
                        "action IR: not compiled: {} (id {})",
                        tla_intern::text_of(action.name).unwrap_or_default(),
                        action.id
                    );
                }
            }
        }
        // As duas tabelas de consulta já estão completas: a cópia por nó dispensa a trava em cada
        // `lookup` da expansão.
        let count = tool.sema.node_count();
        let objects = {
            let map = lock(&tool.objects);
            (0..count as u32).map(|key| map.get(key)).collect()
        };
        let names = {
            let map = lock(&tool.names);
            (0..count as u32).map(|key| map.get(key)).collect()
        };
        Resolved {
            info,
            objects,
            names,
            frozen,
        }
    }

    /// Uma cópia da tabela congelada com valores constantes independentes para uma thread de busca.
    pub(crate) fn worker_copy(&self) -> Resolved {
        let info = self
            .info
            .iter()
            .map(|item| NodeInfo {
                kind: item.kind,
                op_body: item.op_body,
                tail: item.tail.as_ref().map(Obj::unshared_copy),
                thm_body: item.thm_body,
                var_slot: item.var_slot,
                appl_var: item.appl_var,
                appl_var_slot: item.appl_var_slot,
                primed_var_slot: item.primed_var_slot,
                appl_opcode: item.appl_opcode,
                flags: item.flags,
                let_pure_mask: item.let_pure_mask,
                let_strict_mask: item.let_strict_mask,
                pure_params: item.pure_params.clone(),
                strict_if_concrete: item.strict_if_concrete.clone(),
                let_plan: item.let_plan,
                direct_fcn: item.direct_fcn,
                bit_set: item.bit_set,
                strict_params: item.strict_params,
                literal: item.literal.as_ref().map(Value::unshared_copy),
                compiled: item.compiled.clone(),
                state_pred: item
                    .state_pred
                    .as_ref()
                    .map(|p| std::sync::Arc::new(p.unshared_copy())),
            })
            .collect();
        let objects = self
            .objects
            .iter()
            .map(|opt| opt.as_ref().map(Obj::unshared_copy))
            .collect();
        let names = self.names.clone();
        let frozen = Frozen {
            actions: self
                .frozen
                .actions
                .iter()
                .map(Action::unshared_copy)
                .collect(),
            act_progs: self.frozen.act_progs.clone(),
            dispatch: self.frozen.dispatch.clone(),
            model_constraints: self.frozen.model_constraints.clone(),
            action_constraints: self.frozen.action_constraints.clone(),
            perms: self.frozen.perms.clone(),
            view: self.frozen.view,
            empty_state: crate::state::State::Mut(std::sync::Arc::new(
                crate::state::StateMut::empty(),
            )),
        };
        Resolved {
            info,
            objects,
            names,
            frozen,
        }
    }
}

impl ToolInner {
    /// Congela a tabela por nó. Idempotente; chamado no fim de `spec::construct`.
    pub(crate) fn freeze(&self) {
        if self.resolved.get().is_none() {
            let _ = self.resolved.set(Resolved::build(self));
        }
        self.fp64.freeze_interned();
    }

    /// A linha do nó, se a tabela já congelou.
    #[inline]
    pub(crate) fn info(&self, node: Nid) -> Option<&NodeInfo> {
        self.resolved.get()?.info.get(node.0 as usize)
    }

    /// O objeto de ferramenta congelado do nó, se a tabela já congelou.
    #[inline]
    pub(crate) fn frozen_object(&self, node: Nid) -> Option<Option<Obj>> {
        self.resolved.get()?.objects.get(node.0 as usize).cloned()
    }

    /// O nome internado congelado do nó, se a tabela já congelou.
    #[inline]
    pub(crate) fn frozen_name(&self, node: Nid) -> Option<Option<Tok>> {
        self.resolved.get()?.names.get(node.0 as usize).copied()
    }

    /// As listas do `spec` congeladas, se a tabela já congelou.
    #[inline]
    pub(crate) fn frozen(&self) -> Option<&Frozen> {
        self.resolved.get().map(|resolved| &resolved.frozen)
    }

    /// `sema.isOpDef(node)`, pela tabela quando há.
    #[inline]
    pub(crate) fn is_op_def(&self, node: Nid) -> bool {
        match self.info(node) {
            Some(info) => info.is_op_def(),
            None => self.sema.is_op_def(node),
        }
    }

    /// `sema.opDef(node).getBody()`, pela tabela quando há.
    #[inline]
    pub(crate) fn op_body(&self, node: Nid) -> Nid {
        match self.info(node) {
            Some(info) => info.op_body,
            None => self.sema.op_def(node).body,
        }
    }

    /// O corpo de um `ThmOrAssumpDefNode`, pela tabela quando há.
    #[inline]
    pub(crate) fn thm_body(&self, node: Nid) -> Option<Nid> {
        match self.info(node) {
            Some(info) if info.thm_body != Nid::NULL => Some(info.thm_body),
            Some(_) => None,
            None => match &self.sema.node(node).data {
                Data::ThmOrAssumpDef(def) => Some(def.body),
                _ => None,
            },
        }
    }
}

fn may_use_at(sema: &tla_sema::sema::Sema, node: Nid) -> bool {
    if node.is_null() {
        return false;
    }
    match sema.kind(node) {
        AT_NODE_KIND => true,
        LABEL_KIND => may_use_at(sema, sema.label_body(node)),
        OP_APPL_KIND => {
            let appl = sema.op_appl(node);
            appl.operands.iter().any(|&arg| may_use_at(sema, arg))
                || appl.ranges.iter().any(|&r| may_use_at(sema, r))
        }
        LET_IN_KIND => match &sema.node(node).data {
            Data::LetIn(let_in) => {
                may_use_at(sema, let_in.body)
                    || let_in
                        .op_defs
                        .iter()
                        .any(|&def| may_use_at(sema, sema.op_def(def).body))
            }
            _ => true,
        },
        SUBST_IN_KIND | AP_SUBST_IN_KIND => match &sema.node(node).data {
            Data::SubstIn(subst) | Data::ApSubstIn(subst) => {
                may_use_at(sema, subst.body)
                    || subst.substs.iter().any(|sub| may_use_at(sema, sub.expr))
            }
            _ => true,
        },
        NUMERAL_KIND | DECIMAL_KIND | STRING_KIND => false,
        _ => true,
    }
}
