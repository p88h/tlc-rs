mod atoms;
mod late;
mod late_slots;
mod machine_closure;
mod order;
mod plan;
mod representatives;
mod scratch;
mod while_plus_track;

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
use crate::liveness::machine_closure::MachineClosureResult;
use crate::liveness::solution::process_liveness_with_ext;
use crate::liveness::{Counterexample, LiveExpr, LiveWorker};
use crate::report;

use self::late::ConcreteLateStates;
use self::machine_closure::MachineClosureTrack;
use self::order::graph_grew;
pub(crate) use self::plan::EvalPlan;
pub(crate) use self::scratch::{EvalScratch, PreparedLiveStep};
use self::while_plus_track::WhilePlusTrack;

const PERIODIC_FIRST: Duration = Duration::from_secs(3);
const PERIODIC_PERIOD: Duration = Duration::from_secs(60);
const PERIODIC_RATIO: f64 = 0.2;

pub(crate) struct Liveness {
    graph: CompactBehaviorGraph,
    worker: LiveWorker,
    plan: EvalPlan,
    scratch: EvalScratch,
    has_properties: bool,
    machine_closure: Option<MachineClosureTrack>,
    report_machine_closure: bool,
    while_plus: Option<WhilePlusTrack>,
    nodes_at_last_check: usize,
    next_periodic: Option<Instant>,
    spent: Duration,
    multiplier: usize,
}

impl Liveness {
    pub(crate) fn new(tool: &ToolInner) -> VResult<Option<Liveness>> {
        Self::new_with_machine_closure(tool, false)
    }

    pub(crate) fn new_with_machine_closure(
        tool: &ToolInner,
        check_machine_closure: bool,
    ) -> VResult<Option<Liveness>> {
        let temporal = parse_liveness(tool)?;
        let has_temporals = check_machine_closure && !lock(&tool.spec).temporals.is_empty();
        if temporal.is_none() && !has_temporals {
            return Ok(None);
        }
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
        let while_plus = WhilePlusTrack::new(tool, has_dup_fps)?;
        let need_fair_track =
            has_temporals || (while_plus.is_some() && !lock(&tool.spec).temporals.is_empty());
        let machine_closure = if need_fair_track {
            MachineClosureTrack::new(tool, has_dup_fps)?
        } else {
            None
        };
        let has_properties = temporal.is_some();
        let solutions = match &temporal {
            Some(expr) => {
                let sols = process_liveness_with_ext(expr, tool.ext_mode())?;
                if !sols.is_empty() {
                    report::implied_branches(sols.len());
                }
                sols
            }
            None => Vec::new(),
        };
        if !has_properties && machine_closure.is_none() && while_plus.is_none() {
            return Ok(None);
        }
        let graph = CompactBehaviorGraph::from_solutions(&solutions, has_dup_fps);
        let mut plan = EvalPlan::new(&solutions);
        if let Some(mc) = &machine_closure {
            plan.attach_machine_closure(mc.plan_unshared_copy());
        }
        if let Some(wp) = &while_plus {
            plan.attach_while_plus(wp.plan_unshared_copy());
        }
        Ok(Some(Liveness {
            graph,
            worker: LiveWorker::new(solutions),
            plan,
            scratch: EvalScratch::default(),
            has_properties,
            machine_closure,
            report_machine_closure: has_temporals,
            while_plus,
            nodes_at_last_check: 0,
            next_periodic: None,
            spent: Duration::ZERO,
            multiplier: 1,
        }))
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.has_properties && self.worker.is_empty()
    }

    pub(crate) fn has_properties(&self) -> bool {
        self.has_properties
    }

    pub(crate) fn has_machine_closure(&self) -> bool {
        self.report_machine_closure && self.machine_closure.is_some()
    }

    pub(crate) fn check_machine_closure(&self) -> Option<MachineClosureResult> {
        if !self.report_machine_closure {
            return None;
        }
        self.machine_closure
            .as_ref()
            .map(MachineClosureTrack::check)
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
        if self.has_properties {
            let bits = self.plan.eval_init_bits(tool, state)?;
            self.graph.add_init(fingerprint, &bits);
        }
        if let Some(mc) = self.machine_closure.as_mut() {
            mc.add_init_state(tool, state, fingerprint)?;
        }
        if let Some(wp) = self.while_plus.as_mut() {
            wp.add_init_state(tool, state, fingerprint)?;
        }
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

    pub(crate) fn record_prepared_step(&mut self, mut step: PreparedLiveStep) {
        if let (Some(mc), Some(mc_step)) = (self.machine_closure.as_mut(), step.mc_step.take()) {
            mc.record_prepared_step(*mc_step);
        }
        if let (Some(wp), Some(wp_step)) = (self.while_plus.as_mut(), step.wp_step.take()) {
            wp.record_prepared_step(*wp_step);
        }
        if self.has_properties {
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
    ) -> VResult<Option<Counterexample>> {
        if !self.has_properties {
            return Ok(None);
        }
        if std::env::var_os("TLARS_LOCK_STATS").is_some() {
            eprintln!("tlc-rs lock stats: liveness_threads={threads}");
        }
        if let Some(wp) = &self.while_plus {
            let fair = self
                .machine_closure
                .as_ref()
                .map(MachineClosureTrack::fair_reachable_fps);
            if let Some(cex) = wp.check(fair.as_ref()) {
                return Ok(Some(cex));
            }
        }
        self.check_all_solutions(tool, threads, true, true)
    }

    pub(crate) fn check_trace(
        &mut self,
        tool: &ToolInner,
        trace: &[Arc<StateMut>],
    ) -> VResult<Option<Counterexample>> {
        if !self.has_properties {
            return Ok(None);
        }
        self.graph.clear();
        self.scratch = EvalScratch::default();
        self.multiplier = 1;
        if let Some(mc) = self.machine_closure.as_mut() {
            mc.reset_scratch();
        }
        if let Some(wp) = self.while_plus.as_mut() {
            wp.reset_scratch();
        }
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
        if let Some(wp) = &self.while_plus {
            let fair = self
                .machine_closure
                .as_ref()
                .map(MachineClosureTrack::fair_reachable_fps);
            if let Some(cex) = wp.check(fair.as_ref()) {
                return Ok(Some(cex));
            }
        }
        self.check_all_solutions(None, 1, true, false)
    }

    fn needs_concrete_states(&self) -> bool {
        self.graph.per_edge_tableau() && self.graph.any_tableau()
    }

    fn check_concrete(
        &self,
        tool: &ToolInner,
        final_check: bool,
        announce: bool,
    ) -> VResult<Option<Counterexample>> {
        let mut found = None;
        let mut unknown = 0;
        let mut plan = self.plan.unshared_copy();
        plan.mc_plan = None;
        plan.wp_plan = None;
        let mut late = ConcreteLateStates::new(tool, plan);
        for index in 0..self.worker.solutions().len() {
            let graph = &self.graph;
            if found.is_none() {
                found = self.worker.check_compact_solution_with(
                    index,
                    graph,
                    final_check,
                    Some(&mut late),
                );
            } else {
                self.worker.walk_compact_product(index, graph, &mut late);
            }
            if let Some(error) = late.take_failure() {
                return Err(error);
            }
            unknown += late.take_unknown_successors();
        }
        if announce {
            let nodes = self.node_count() + unknown;
            report::checking_temporal_props(final_check, nodes, self.solutions_len());
        }
        Ok(found)
    }

    fn check_all_solutions(
        &self,
        tool: Option<&ToolInner>,
        threads: usize,
        final_check: bool,
        announce: bool,
    ) -> VResult<Option<Counterexample>> {
        if let Some(tool) = tool.filter(|_| self.needs_concrete_states()) {
            return self.check_concrete(tool, final_check, announce);
        }
        if announce {
            report::checking_temporal_props(final_check, self.node_count(), self.solutions_len());
        }
        let count = self.worker.solutions().len();
        let par = threads.min(count);
        if par <= 1 {
            return Ok((0..count).find_map(|index| {
                self.worker
                    .check_compact_solution_with(index, &self.graph, final_check, None)
            }));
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
                    let res = self.worker.check_compact_solution_with(
                        index,
                        &self.graph,
                        final_check,
                        None,
                    );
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
        Ok(results.into_iter().flatten().next())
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
    ) -> VResult<Option<(Counterexample, u64)>> {
        if !self.has_properties {
            return Ok(None);
        }
        let now = Instant::now();
        let due = *self
            .next_periodic
            .get_or_insert(periodic_started + PERIODIC_FIRST);
        if now < due {
            return Ok(None);
        }
        self.next_periodic = Some(now + PERIODIC_PERIOD);
        let total = now.duration_since(started);
        let current_nodes = self.graph.node_count();
        let grew = graph_grew(current_nodes, self.nodes_at_last_check, self.spent, total);
        if !grew {
            return Ok(None);
        }
        if !total.is_zero() && self.spent.as_secs_f64() / total.as_secs_f64() > PERIODIC_RATIO {
            return Ok(None);
        }
        self.nodes_at_last_check = current_nodes;
        let check_started = Instant::now();
        let found = self.check_all_solutions(Some(tool), threads, false, true)?;
        let elapsed = check_started.elapsed();
        self.spent += elapsed;
        match found {
            Some(found) => Ok(Some((found, elapsed.as_millis() as u64))),
            None => {
                report::checking_temporal_props_end(elapsed.as_millis() as u64);
                Ok(None)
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
    let ext_mode = tool.ext_mode();
    let mut parts = Vec::with_capacity(temporals.len() + 1);
    for (action, _) in &temporals {
        parts.push(ast_to_live::from_action_with_ext(tool, action, ext_mode)?);
    }
    match checks.len() {
        0 => {}
        1 => {
            let negation = LiveExpr::Neg(Box::new(ast_to_live::from_action_with_ext(
                tool,
                &checks[0].0,
                ext_mode,
            )?));
            if parts.is_empty() {
                return Ok(Some(negation));
            }
            parts.push(negation);
        }
        _ => {
            let mut negations = Vec::with_capacity(checks.len());
            for (action, _) in &checks {
                negations.push(LiveExpr::Neg(Box::new(ast_to_live::from_action_with_ext(
                    tool, action, ext_mode,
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
