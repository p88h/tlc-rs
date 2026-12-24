use tla_eval::lock::lock;
use tla_eval::state::State;
use tla_eval::tool::ToolInner;
use tla_value::error::VResult;

use crate::liveness::ast_to_live;
use crate::liveness::compact_graph::{CompactBehaviorGraph, CompactStep};
use crate::liveness::machine_closure::{check_machine_closure, MachineClosureResult};
use crate::liveness::solution::process_liveness;
use crate::liveness::{LiveExpr, OrderOfSolution};

use super::plan::EvalPlan;
use super::scratch::{EvalScratch, PreparedLiveStep};

pub(super) struct MachineClosureTrack {
    graph: CompactBehaviorGraph,
    solutions: Vec<OrderOfSolution>,
    plan: EvalPlan,
    scratch: EvalScratch,
    multiplier: usize,
}

impl MachineClosureTrack {
    pub(super) fn new(tool: &ToolInner, has_dup_fps: bool) -> VResult<Option<MachineClosureTrack>> {
        let temporals = lock(&tool.spec).temporals.clone();
        if temporals.is_empty() {
            return Ok(None);
        }
        let mut parts = Vec::with_capacity(temporals.len());
        for (action, _) in &temporals {
            parts.push(ast_to_live::from_action(tool, action)?);
        }
        let temporal = if parts.len() == 1 {
            parts.pop().expect("single temporal")
        } else {
            LiveExpr::Conj(parts)
        };
        let solutions = process_liveness(&temporal)?;
        let graph = CompactBehaviorGraph::from_solutions(&solutions, has_dup_fps);
        let plan = EvalPlan::new(&solutions);
        Ok(Some(MachineClosureTrack {
            graph,
            solutions,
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

    pub(super) fn check(&self) -> MachineClosureResult {
        check_machine_closure(&self.solutions, &self.graph)
    }

    pub(super) fn fair_reachable_fps(&self) -> std::collections::HashSet<u64> {
        crate::liveness::while_plus::fair_reachable_fps(&self.solutions, &self.graph)
    }
}
