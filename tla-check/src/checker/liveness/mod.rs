mod atoms;
mod late;
mod late_slots;
mod order;
mod plan;
mod scratch;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use tla_eval::lock::lock;
use tla_eval::state::{State, StateMut};
use tla_eval::tool::ToolInner;
use tla_msg::{ec, sink};
use tla_value::error::VResult;

use crate::liveness::ast_to_live;
use crate::liveness::compact_graph::{CompactBehaviorGraph, CompactStep};
use crate::liveness::late_states::LateStates;
use crate::liveness::solution::process_liveness;
use crate::liveness::{Counterexample, LiveExpr, LiveWorker};
use crate::report;

use self::late::ConcreteLateStates;
use self::order::graph_grew;
pub(crate) use self::plan::EvalPlan;
pub(crate) use self::scratch::{EvalScratch, PreparedLiveStep};

const PERIODIC_FIRST: Duration = Duration::from_secs(3);
const PERIODIC_PERIOD: Duration = Duration::from_secs(60);
const PERIODIC_RATIO: f64 = 0.2;

pub(crate) struct Liveness {
    graph: CompactBehaviorGraph,
    worker: LiveWorker,
    plan: EvalPlan,
    scratch: EvalScratch,
    nodes_at_last_check: usize,
    next_periodic: Option<Instant>,
    spent: Duration,
    multiplier: usize,
}

impl Liveness {
    pub(crate) fn new(tool: &ToolInner) -> VResult<Option<Liveness>> {
        let Some(temporal) = parse_liveness(tool)? else {
            return Ok(None);
        };
        let has_dup_fps = {
            let config = &lock(&tool.spec).config;
            let has_symmetry = !config.symmetry.is_empty();
            if has_symmetry {
                sink::print_warning(ec::TLC_FEATURE_UNSUPPORTED_LIVENESS_SYMMETRY, &[]);
            }
            if !config.constraints.is_empty() || !config.action_constraints.is_empty() {
                sink::print_warning(ec::TLC_FEATURE_LIVENESS_CONSTRAINTS, &[]);
            }
            has_symmetry || !config.view.is_empty()
        };
        let solutions = process_liveness(&temporal)?;
        if !solutions.is_empty() {
            report::implied_branches(solutions.len());
        }
        let graph = CompactBehaviorGraph::from_solutions(&solutions, has_dup_fps);
        let plan = EvalPlan::new(&solutions);
        Ok(Some(Liveness {
            graph,
            worker: LiveWorker::new(solutions),
            plan,
            scratch: EvalScratch::default(),
            nodes_at_last_check: 0,
            next_periodic: None,
            spent: Duration::ZERO,
            multiplier: 1,
        }))
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.worker.is_empty()
    }

    pub(crate) fn node_count(&self) -> usize {
        self.graph.node_count() * self.worker.solutions().len()
    }

    pub(crate) fn solutions_len(&self) -> usize {
        self.worker.solutions().len()
    }

    pub(crate) fn plan_unshared_copy(&self) -> EvalPlan {
        self.plan.unshared_copy()
    }

    pub(crate) fn add_init_state(
        &mut self,
        tool: &ToolInner,
        state: &State,
        fingerprint: u64,
    ) -> VResult<()> {
        let bits = self.plan.eval_init_bits(tool, state)?;
        self.graph.add_init(fingerprint, &bits);
        Ok(())
    }

    pub(crate) fn add_next_state(
        &mut self,
        tool: &ToolInner,
        current: &State,
        current_fp: u64,
        successors: &[(Arc<StateMut>, u64)],
    ) -> VResult<()> {
        let step = self.plan.prepare_step(
            tool,
            current,
            current_fp,
            successors,
            &mut self.multiplier,
            &mut self.scratch,
        )?;
        self.record_prepared_step(step);
        Ok(())
    }

    pub(crate) fn record_prepared_step(&mut self, step: PreparedLiveStep) {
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

    pub(crate) fn record_prepared_batch(&mut self, steps: Vec<PreparedLiveStep>) {
        for step in steps {
            self.record_prepared_step(step);
        }
    }

    pub(crate) fn verdict(
        &self,
        tool: Option<&ToolInner>,
        threads: usize,
    ) -> Option<Counterexample> {
        if std::env::var_os("TLARS_LOCK_STATS").is_some() {
            eprintln!("tlc-rs lock stats: liveness_threads={threads}");
        }
        self.check_all_solutions(tool, threads, true)
    }

    pub(crate) fn check_trace(
        &mut self,
        tool: &ToolInner,
        trace: &[Arc<StateMut>],
    ) -> VResult<Option<Counterexample>> {
        self.graph.clear();
        self.scratch = EvalScratch::default();
        self.multiplier = 1;
        let Some(first) = trace.first() else {
            return Ok(None);
        };
        let first_fp = tool.state_fingerprint(first)?;
        self.add_init_state(tool, &State::Mut(Arc::clone(first)), first_fp)?;
        for pair in trace.windows(2) {
            let current = &pair[0];
            let next = &pair[1];
            let current_fp = tool.state_fingerprint(current)?;
            let next_fp = tool.state_fingerprint(next)?;
            let successors = [
                (Arc::clone(current), current_fp),
                (Arc::clone(next), next_fp),
            ];
            let step = self.plan.prepare_step(
                tool,
                &State::Mut(Arc::clone(current)),
                current_fp,
                &successors,
                &mut self.multiplier,
                &mut self.scratch,
            )?;
            self.record_prepared_step(step);
        }
        let last = trace.last().expect("traço não vazio");
        let last_fp = tool.state_fingerprint(last)?;
        let step = self.plan.prepare_step(
            tool,
            &State::Mut(Arc::clone(last)),
            last_fp,
            &[(Arc::clone(last), last_fp)],
            &mut self.multiplier,
            &mut self.scratch,
        )?;
        self.record_prepared_step(step);
        Ok(self.verdict(None, 1))
    }

    fn check_solution(
        &self,
        tool: Option<&ToolInner>,
        index: usize,
        final_check: bool,
    ) -> Option<Counterexample> {
        let mut late = tool
            .filter(|_| self.needs_concrete_states())
            .map(|tool| ConcreteLateStates::new(tool, self.plan.unshared_copy()));
        let late = late.as_mut().map(|late| late as &mut dyn LateStates);
        self.worker
            .check_compact_solution_with(index, &self.graph, final_check, late)
    }

    fn needs_concrete_states(&self) -> bool {
        self.graph.per_edge_tableau() && self.graph.any_tableau()
    }

    fn check_all_solutions(
        &self,
        tool: Option<&ToolInner>,
        threads: usize,
        final_check: bool,
    ) -> Option<Counterexample> {
        let count = self.worker.solutions().len();
        let par = threads.min(count);
        if par <= 1 || (tool.is_some() && self.needs_concrete_states()) {
            return (0..count).find_map(|index| self.check_solution(tool, index, final_check));
        }
        let next_idx = AtomicUsize::new(0);
        let best_found = AtomicUsize::new(count);
        let mut results: Vec<Option<Counterexample>> = (0..count).map(|_| None).collect();
        let slots: Vec<std::sync::Mutex<Option<Counterexample>>> =
            (0..count).map(|_| std::sync::Mutex::new(None)).collect();
        std::thread::scope(|scope| {
            for _ in 0..par {
                scope.spawn(|| loop {
                    let index = next_idx.fetch_add(1, Ordering::Relaxed);
                    if index >= count || index >= best_found.load(Ordering::Relaxed) {
                        break;
                    }
                    let res = self.check_solution(None, index, final_check);
                    if res.is_some() {
                        best_found.fetch_min(index, Ordering::Relaxed);
                        *slots[index].lock().unwrap_or_else(|e| e.into_inner()) = res;
                    }
                });
            }
        });
        for (idx, slot) in slots.into_iter().enumerate() {
            results[idx] = slot.into_inner().unwrap_or_else(|e| e.into_inner());
        }
        results.into_iter().flatten().next()
    }

    pub(crate) fn is_periodic_due(&self, periodic_started: Instant) -> bool {
        let due = self
            .next_periodic
            .unwrap_or(periodic_started + PERIODIC_FIRST);
        Instant::now() >= due
    }

    pub(crate) fn maybe_check(
        &mut self,
        tool: &ToolInner,
        started: Instant,
        periodic_started: Instant,
        threads: usize,
    ) -> Option<(Counterexample, u64)> {
        let now = Instant::now();
        let due = *self
            .next_periodic
            .get_or_insert(periodic_started + PERIODIC_FIRST);
        if now < due {
            return None;
        }
        self.next_periodic = Some(now + PERIODIC_PERIOD);
        let total = now.duration_since(started);
        let current_nodes = self.graph.node_count();
        let grew = graph_grew(current_nodes, self.nodes_at_last_check, self.spent, total);
        if !grew {
            return None;
        }
        if !total.is_zero() && self.spent.as_secs_f64() / total.as_secs_f64() > PERIODIC_RATIO {
            return None;
        }
        self.nodes_at_last_check = current_nodes;
        report::checking_temporal_props(false, self.node_count(), self.solutions_len());
        let check_started = Instant::now();
        let found = self.check_all_solutions(Some(tool), threads, false);
        let elapsed = check_started.elapsed();
        self.spent += elapsed;
        match found {
            Some(found) => Some((found, elapsed.as_millis() as u64)),
            None => {
                report::checking_temporal_props_end(elapsed.as_millis() as u64);
                None
            }
        }
    }
}

fn parse_liveness(tool: &ToolInner) -> VResult<Option<LiveExpr>> {
    let (temporals, checks) = {
        let spec = lock(&tool.spec);
        (spec.temporals.clone(), spec.implied_temporals.clone())
    };
    if checks.is_empty() {
        return Ok(None);
    }
    let mut parts = Vec::with_capacity(temporals.len() + 1);
    for (action, _) in &temporals {
        parts.push(ast_to_live::from_action(tool, action)?);
    }
    match checks.len() {
        0 => {}
        1 => {
            let negation = LiveExpr::Neg(Box::new(ast_to_live::from_action(tool, &checks[0].0)?));
            if parts.is_empty() {
                return Ok(Some(negation));
            }
            parts.push(negation);
        }
        _ => {
            let mut negations = Vec::with_capacity(checks.len());
            for (action, _) in &checks {
                negations.push(LiveExpr::Neg(Box::new(ast_to_live::from_action(
                    tool, action,
                )?)));
            }
            let disjunction = LiveExpr::Disj(negations);
            if parts.is_empty() {
                return Ok(Some(disjunction));
            }
            parts.push(disjunction);
        }
    }
    Ok(Some(LiveExpr::Conj(parts)))
}
