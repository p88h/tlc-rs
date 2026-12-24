use tla_eval::context::Context;
use tla_eval::lock::lock;
use tla_eval::obj::Obj;
use tla_eval::opcode::*;
use tla_eval::state::State;
use tla_eval::tool::ToolInner;
use tla_msg::ec;
use tla_sema::graph::{Data, Nid};
use tla_value::error::{fail_params, VResult};

use crate::liveness::compact_graph::{CompactBehaviorGraph, CompactStep};
use crate::liveness::while_plus::{
    check_while_plus_graph, CompiledSafetyProp, SafetyProp, WhilePlusObligation,
};
use crate::liveness::{Counterexample, LiveExpr, OrderOfSolution};

use super::plan::EvalPlan;
use super::scratch::{EvalScratch, PreparedLiveStep};

pub(super) struct WhilePlusTrack {
    graph: CompactBehaviorGraph,
    obligations: Vec<WhilePlusObligation>,
    plan: EvalPlan,
    scratch: EvalScratch,
    multiplier: usize,
}

struct Extractor<'a> {
    tool: &'a ToolInner,
    state_atoms: Vec<LiveExpr>,
    action_atoms: Vec<LiveExpr>,
}

impl<'a> Extractor<'a> {
    fn new(tool: &'a ToolInner) -> Self {
        Self {
            tool,
            state_atoms: Vec::new(),
            action_atoms: Vec::new(),
        }
    }

    fn intern_state(&mut self, node: Nid, con: &Context) -> usize {
        let tag = (self.state_atoms.len() + 1) as u32;
        if let Some(pos) = self.state_atoms.iter().position(
            |e| matches!(e, LiveExpr::State(n, c, _, None) if *n == node && c.same_chain(con)),
        ) {
            return pos;
        }
        let idx = self.state_atoms.len();
        self.state_atoms
            .push(LiveExpr::State(node, con.clone(), tag, None));
        idx
    }

    fn intern_action(&mut self, node: Nid, con: &Context) -> usize {
        let tag = (self.action_atoms.len() + 1) as u32;
        if let Some(pos) = self.action_atoms.iter().position(
            |e| matches!(e, LiveExpr::Action(n, c, _, None) if *n == node && c.same_chain(con)),
        ) {
            return pos;
        }
        let idx = self.action_atoms.len();
        self.action_atoms
            .push(LiveExpr::Action(node, con.clone(), tag, None));
        idx
    }

    fn resolve_op(&self, node: Nid, con: &Context) -> (i32, Option<(Nid, Context)>) {
        let appl = self.tool.sema.op_appl(node);
        let opcode = op_code(&self.tool.sema.name(appl.operator));
        if opcode != 0 {
            return (opcode, None);
        }
        if appl.operands.is_empty() {
            if let Obj::Node(def) = self.tool.lookup(appl.operator, con, false) {
                if self.tool.sema.is_op_def(def) {
                    let def_code = op_code(&self.tool.sema.name(def));
                    if def_code != 0 {
                        return (def_code, None);
                    }
                    let formals = self.tool.sema.op_def(def).params.as_deref().unwrap_or(&[]);
                    if formals.is_empty() {
                        return (0, Some((self.tool.sema.op_def(def).body, con.clone())));
                    }
                }
            }
        }
        (0, None)
    }

    fn contains_arrow(&self, node: Nid, con: &Context, depth: usize) -> bool {
        if depth > 64 {
            return false;
        }
        match &self.tool.sema.node(node).data {
            Data::OpAppl(appl) => {
                let (opcode, expanded) = self.resolve_op(node, con);
                if opcode == OPCODE_ARROW {
                    return true;
                }
                if let Some((body, con1)) = expanded {
                    return self.contains_arrow(body, &con1, depth + 1);
                }
                match opcode {
                    OPCODE_CL | OPCODE_LAND | OPCODE_BOX | OPCODE_NOP => appl
                        .operands
                        .iter()
                        .any(|&arg| self.contains_arrow(arg, con, depth + 1)),
                    OPCODE_IMPLIES => self.contains_arrow(appl.operands[1], con, depth + 1),
                    _ => false,
                }
            }
            Data::LetIn(let_in) => self.contains_arrow(let_in.body, con, depth + 1),
            Data::SubstIn(subst) | Data::ApSubstIn(subst) => {
                let mut con1 = con.clone();
                for sub in &subst.substs {
                    con1.push(sub.op, self.tool.get_val(sub.expr, &con1, false));
                }
                self.contains_arrow(subst.body, &con1, depth + 1)
            }
            _ => false,
        }
    }

    fn collect_obligations(
        &mut self,
        node: Nid,
        con: &Context,
        init_guard: Option<usize>,
        always_suffix: bool,
        out: &mut Vec<WhilePlusObligation>,
        depth: usize,
    ) -> VResult<()> {
        if depth > 64 {
            return Ok(());
        }
        match &self.tool.sema.node(node).data {
            Data::OpAppl(appl) => {
                let (opcode, expanded) = self.resolve_op(node, con);
                if let Some((body, con1)) = expanded {
                    return self.collect_obligations(
                        body,
                        &con1,
                        init_guard,
                        always_suffix,
                        out,
                        depth + 1,
                    );
                }
                match opcode {
                    OPCODE_ARROW => {
                        let env = self.extract_closure(appl.operands[0], con, depth + 1)?;
                        let sys = self.extract_closure(appl.operands[1], con, depth + 1)?;
                        let prop = SafetyProp::WhilePlus(Box::new(env), Box::new(sys));
                        let Some(compiled) = CompiledSafetyProp::compile(&prop) else {
                            return fail_params(
                                ec::TLC_LIVE_CANNOT_HANDLE_FORMULA,
                                &[self.tool.node_text(node)],
                            );
                        };
                        out.push(WhilePlusObligation {
                            branch: 0,
                            prop: compiled,
                            init_guard,
                            always_suffix,
                        });
                        Ok(())
                    }
                    OPCODE_CL | OPCODE_LAND => {
                        let args = appl.operands.clone();
                        for arg in args {
                            self.collect_obligations(
                                arg,
                                con,
                                init_guard,
                                always_suffix,
                                out,
                                depth + 1,
                            )?;
                        }
                        Ok(())
                    }
                    OPCODE_BOX => {
                        self.collect_obligations(appl.operands[0], con, None, true, out, depth + 1)
                    }
                    OPCODE_NOP => self.collect_obligations(
                        appl.operands[0],
                        con,
                        init_guard,
                        always_suffix,
                        out,
                        depth + 1,
                    ),
                    OPCODE_IMPLIES => {
                        let lhs = appl.operands[0];
                        let rhs = appl.operands[1];
                        let lhs_level = self.tool.get_level_bound(lhs, con);
                        if lhs_level <= 1 && init_guard.is_none() && !always_suffix {
                            let guard = self.intern_state(lhs, con);
                            self.collect_obligations(rhs, con, Some(guard), false, out, depth + 1)
                        } else {
                            self.collect_obligations(
                                rhs,
                                con,
                                init_guard,
                                always_suffix,
                                out,
                                depth + 1,
                            )
                        }
                    }
                    _ => Ok(()),
                }
            }
            Data::LetIn(let_in) => self.collect_obligations(
                let_in.body,
                con,
                init_guard,
                always_suffix,
                out,
                depth + 1,
            ),
            Data::SubstIn(subst) | Data::ApSubstIn(subst) => {
                let mut con1 = con.clone();
                for sub in &subst.substs {
                    con1.push(sub.op, self.tool.get_val(sub.expr, &con1, false));
                }
                self.collect_obligations(
                    subst.body,
                    &con1,
                    init_guard,
                    always_suffix,
                    out,
                    depth + 1,
                )
            }
            _ => Ok(()),
        }
    }

    fn extract_closure(&mut self, node: Nid, con: &Context, depth: usize) -> VResult<SafetyProp> {
        if depth > 64 {
            return Ok(SafetyProp::True);
        }
        match &self.tool.sema.node(node).data {
            Data::OpAppl(appl) => {
                let (opcode, expanded) = self.resolve_op(node, con);
                if let Some((body, con1)) = expanded {
                    return self.extract_closure(body, &con1, depth + 1);
                }
                match opcode {
                    OPCODE_ARROW => {
                        let env = self.extract_closure(appl.operands[0], con, depth + 1)?;
                        let sys = self.extract_closure(appl.operands[1], con, depth + 1)?;
                        Ok(SafetyProp::WhilePlus(Box::new(env), Box::new(sys)))
                    }
                    OPCODE_CL | OPCODE_LAND => {
                        let args = appl.operands.clone();
                        let mut parts = Vec::with_capacity(args.len());
                        for arg in args {
                            let part = self.extract_closure(arg, con, depth + 1)?;
                            if part != SafetyProp::True {
                                parts.push(part);
                            }
                        }
                        Ok(match parts.len() {
                            0 => SafetyProp::True,
                            1 => parts.pop().unwrap(),
                            _ => SafetyProp::Conj(parts),
                        })
                    }
                    OPCODE_BOX => {
                        let inner = appl.operands[0];
                        let level = self.tool.get_level_bound(inner, con);
                        if level <= 1 {
                            Ok(SafetyProp::AlwaysState(self.intern_state(inner, con)))
                        } else if level == 2 {
                            Ok(SafetyProp::AlwaysAction(self.intern_action(inner, con)))
                        } else {
                            self.extract_closure(inner, con, depth + 1)
                        }
                    }
                    OPCODE_NOP => self.extract_closure(appl.operands[0], con, depth + 1),
                    OPCODE_DIAMOND | OPCODE_LEADTO | OPCODE_WF | OPCODE_SF => Ok(SafetyProp::True),
                    _ => {
                        let level = self.tool.get_level_bound(node, con);
                        if level <= 1 {
                            Ok(SafetyProp::Init(self.intern_state(node, con)))
                        } else {
                            Ok(SafetyProp::True)
                        }
                    }
                }
            }
            Data::LetIn(let_in) => self.extract_closure(let_in.body, con, depth + 1),
            Data::SubstIn(subst) | Data::ApSubstIn(subst) => {
                let mut con1 = con.clone();
                for sub in &subst.substs {
                    con1.push(sub.op, self.tool.get_val(sub.expr, &con1, false));
                }
                self.extract_closure(subst.body, &con1, depth + 1)
            }
            _ => {
                let level = self.tool.get_level_bound(node, con);
                if level <= 1 {
                    Ok(SafetyProp::Init(self.intern_state(node, con)))
                } else {
                    Ok(SafetyProp::True)
                }
            }
        }
    }
}

impl WhilePlusTrack {
    pub(super) fn new(tool: &ToolInner, has_dup_fps: bool) -> VResult<Option<Self>> {
        if !tool.ext_mode() {
            return Ok(None);
        }
        let checks = lock(&tool.spec).implied_temporals.clone();
        if checks.is_empty() {
            return Ok(None);
        }
        let mut extractor = Extractor::new(tool);
        let mut has_any = false;
        for (action, _) in &checks {
            let con = tool.action_context(action, false);
            if extractor.contains_arrow(action.pred, &con, 0) {
                has_any = true;
                break;
            }
        }
        if !has_any {
            return Ok(None);
        }
        let mut obligations = Vec::new();
        for (action, _) in &checks {
            let con = tool.action_context(action, false);
            extractor.collect_obligations(action.pred, &con, None, false, &mut obligations, 0)?;
        }
        if obligations.is_empty() {
            return Ok(None);
        }
        let solution = OrderOfSolution::from_bins(extractor.state_atoms, extractor.action_atoms);
        let solutions = [solution];
        let graph = CompactBehaviorGraph::from_solutions(&solutions, has_dup_fps);
        let plan = EvalPlan::new(&solutions);
        Ok(Some(Self {
            graph,
            obligations,
            plan,
            scratch: EvalScratch::default(),
            multiplier: 1,
        }))
    }

    pub(super) fn plan_unshared_copy(&self) -> EvalPlan {
        self.plan.unshared_copy()
    }

    pub(super) fn add_init_state(
        &mut self,
        tool: &ToolInner,
        state: &State,
        fingerprint: u64,
    ) -> VResult<()> {
        let bits = self.plan.eval_init_bits(tool, state)?;
        self.graph.add_init(fingerprint, &bits);
        Ok(())
    }

    pub(super) fn record_prepared_step(&mut self, step: PreparedLiveStep) {
        self.graph.record_step(CompactStep {
            current_fp: step.current_fp,
            state_bits: &step.state_bits,
            target_fps: &step.target_fps,
            per_solution_actions: &step.per_solution_actions,
            per_solution_consistent: &step.per_solution_consistent,
            generation: &step.generation,
            has_dup_fp: step.has_dup_fp,
        });
    }

    pub(super) fn reset_scratch(&mut self) {
        self.graph.clear();
        self.scratch = EvalScratch::default();
        self.multiplier = 1;
    }

    pub(super) fn check(
        &self,
        fair_fps: Option<&std::collections::HashSet<u64>>,
    ) -> Option<Counterexample> {
        let fair_mask = fair_fps.map(|fps| {
            (0..self.graph.node_count())
                .map(|idx| fps.contains(&self.graph.node_fp(idx)))
                .collect::<Vec<bool>>()
        });
        check_while_plus_graph(&self.obligations, &self.graph, fair_mask.as_deref())
    }
}
