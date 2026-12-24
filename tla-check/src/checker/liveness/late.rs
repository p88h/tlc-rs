use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use tla_eval::action::Action;
use tla_eval::modules::{RandomContext, StateId};
use tla_eval::state::{State, StateMut};
use tla_eval::tool::{NextStateFunctor, StateFunctor, ToolInner};
use tla_msg::ec;
use tla_value::error::{catch_throwable, Thrown, VResult, ValueError};

use crate::liveness::bt_graph::CheckBits;
use crate::liveness::compact_graph::CompactBehaviorGraph;
use crate::liveness::late_states::{LateProfile, LateStates, LateSuccessor};

use super::late_slots::{Expansion, LateSlots};
use super::plan::EvalPlan;
use super::representatives::Representatives;
use super::scratch::EvalScratch;
use super::scratch::PreparedLiveStep;

const UNSEEN: u32 = u32::MAX;
const INITIAL: u32 = u32::MAX - 1;

type Successors = Vec<(Arc<StateMut>, u64)>;

pub(crate) struct ConcreteLateStates<'t> {
    tool: &'t ToolInner,
    plan: EvalPlan,
    scratch: EvalScratch,
    slots: LateSlots,
    parents: Vec<u32>,
    representatives: Representatives,
    generated: HashMap<usize, Successors>,
    expanding: Option<usize>,
    random: Option<(RandomContext, bool)>,
    unknown: HashSet<u64>,
    failure: Option<ValueError>,
}

impl<'t> ConcreteLateStates<'t> {
    pub(crate) fn new(tool: &'t ToolInner, plan: EvalPlan) -> Self {
        Self {
            tool,
            plan,
            scratch: EvalScratch::default(),
            slots: LateSlots::default(),
            parents: Vec::new(),
            representatives: Representatives::default(),
            generated: HashMap::new(),
            expanding: None,
            random: None,
            unknown: HashSet::new(),
            failure: None,
        }
    }

    pub(crate) fn take_failure(&mut self) -> Option<ValueError> {
        self.failure.take()
    }

    pub(crate) fn take_unknown_successors(&mut self) -> usize {
        std::mem::take(&mut self.unknown).len()
    }

    fn discovery_parents(&mut self, behavior: &CompactBehaviorGraph) {
        if self.parents.len() == behavior.node_count() {
            return;
        }
        let mut parents = vec![UNSEEN; behavior.node_count()];
        for &init in behavior.init_nodes() {
            parents[init as usize] = INITIAL;
        }
        for from in behavior.expansion_order() {
            for &target in behavior.edge_targets_slice(from as usize) {
                if parents[target as usize] == UNSEEN {
                    parents[target as usize] = from;
                }
            }
        }
        self.parents = parents;
    }

    fn representative(
        &mut self,
        behavior: &CompactBehaviorGraph,
        node: usize,
    ) -> Option<(Arc<StateMut>, u32)> {
        if let Some(found) = self.representatives.get(node) {
            return Some(found);
        }
        self.discovery_parents(behavior);
        let mut chain = vec![node];
        let mut current = node;
        loop {
            match self.parents[current] {
                INITIAL => break,
                UNSEEN => return None,
                parent => {
                    current = parent as usize;
                    if self.representatives.contains(current) {
                        break;
                    }
                    chain.push(current);
                }
            }
        }
        for &link in chain.iter().rev() {
            let fp = behavior.node_fp(link);
            let (state, level) = match self.parents[link] {
                INITIAL => (self.initial_representative(fp)?, 1),
                parent => {
                    let level = self.representatives.get(parent as usize)?.1;
                    let found = self
                        .generated(behavior, parent as usize)?
                        .iter()
                        .find(|(_, candidate)| *candidate == fp)
                        .map(|(state, _)| state.clone());
                    if Some(parent as usize) != self.expanding {
                        self.generated.remove(&(parent as usize));
                    }
                    (found?, level + 1)
                }
            };
            self.representatives.insert(link, state, level);
        }
        let found = self.representatives.get(node);
        self.representatives.trim();
        found
    }

    fn generated(&mut self, behavior: &CompactBehaviorGraph, node: usize) -> Option<&Successors> {
        if !self.generated.contains_key(&node) {
            let (state, level) = self.representative(behavior, node)?;
            let fp = behavior.node_fp(node);
            let current = Some((StateId::from_state(&state), fp, level));
            let mut random = RandomContext::worker_for(current);
            let outcome = guarded(|| random.run(|| in_model_successors(self.tool, &state)));
            let successors = self.settle(outcome)?;
            self.generated.insert(node, successors);
        }
        self.generated.get(&node)
    }

    fn initial_representative(&mut self, fp: u64) -> Option<Arc<StateMut>> {
        let outcome = guarded(|| {
            tla_eval::modules::set_random_worker(false);
            tla_eval::modules::reset_random();
            tla_eval::modules::set_current_state(None);
            first_initial(self.tool, fp)
        });
        self.settle(outcome)?
    }

    fn settle<T>(&mut self, outcome: VResult<T>) -> Option<T> {
        match outcome {
            Ok(found) => Some(found),
            Err(error) => {
                self.failure.get_or_insert(error);
                None
            }
        }
    }

    fn expanding_state(
        &mut self,
        behavior: &CompactBehaviorGraph,
    ) -> Option<(Arc<StateMut>, u64, u32)> {
        let node = self.expanding?;
        let (state, level) = self.representative(behavior, node)?;
        Some((state, behavior.node_fp(node), level))
    }

    fn concrete_step(
        &mut self,
        state: &Arc<StateMut>,
        fp: u64,
        random: &mut RandomContext,
    ) -> VResult<(Successors, PreparedLiveStep, usize)> {
        guarded(|| {
            random.run(|| {
                let successors = in_model_successors(self.tool, state)?;
                let mut with_stutter = successors.clone();
                with_stutter.push((Arc::clone(state), fp));
                let mut multiplier = 1;
                let step = self.plan.prepare_step(
                    self.tool,
                    &State::Mut(Arc::clone(state)),
                    fp,
                    &with_stutter,
                    &mut multiplier,
                    &mut self.scratch,
                )?;
                Ok((successors, step, with_stutter.len()))
            })
        })
    }

    fn expansion(&mut self, behavior: &CompactBehaviorGraph, handle: u64) -> Option<&Expansion> {
        if self.slots.expansion(handle).is_none() {
            if self.failure.is_some() {
                return None;
            }
            let (state, fp) = self.slots.state(handle)?;
            let expanding = self.expanding_state(behavior);
            if self.failure.is_some() {
                return None;
            }
            let current = expanding
                .as_ref()
                .map(|(state, fp, level)| (StateId::from_state(state), *fp, *level));
            let (mut random, primed) = self
                .random
                .take()
                .unwrap_or_else(|| (RandomContext::worker_for(current), false));
            let start = random.clone();
            let mut outcome = self.concrete_step(&state, fp, &mut random);
            if !primed && random.drew() {
                random = start;
                if let Some((expanding, _, _)) = expanding.as_ref() {
                    let primed =
                        guarded(|| random.run(|| in_model_successors(self.tool, expanding)));
                    self.settle(primed)?;
                }
                outcome = self.concrete_step(&state, fp, &mut random);
            }
            let primed = primed || random.drew();
            self.random = Some((random, primed));
            drop(expanding);
            let (successors, step, generated) = match outcome {
                Ok(found) => found,
                Err(error) => {
                    self.failure.get_or_insert(error);
                    return None;
                }
            };
            if step.generation.len() != generated {
                return None;
            }
            let successors = successors
                .into_iter()
                .map(|(successor, fp)| self.slots.insert(successor, fp, 0))
                .collect();
            self.slots
                .set_expansion(handle, Expansion { step, successors });
        }
        self.slots.expansion(handle)
    }
}

impl LateStates for ConcreteLateStates<'_> {
    fn hold(&mut self, handle: u64) {
        self.slots.hold(handle);
    }

    fn drop_handle(&mut self, handle: u64) {
        self.slots.release(handle);
    }

    fn state_expanded(&mut self, _state: usize) {
        self.generated.clear();
    }

    fn release(&mut self) {
        self.slots = LateSlots::default();
        self.generated = HashMap::new();
        self.expanding = None;
        self.random = None;
    }

    fn state_expanding(&mut self, state: usize) {
        self.expanding = Some(state);
        self.random = None;
    }

    fn unknown_successor(&mut self, fp: u64) {
        self.unknown.insert(fp);
    }

    fn failed(&self) -> bool {
        self.failure.is_some()
    }

    fn edge_successor(
        &mut self,
        behavior: &CompactBehaviorGraph,
        from: usize,
        edge_idx: usize,
    ) -> Option<u64> {
        if self.failure.is_some() {
            return None;
        }
        let (start, len) = behavior.edge_range(from);
        let pos = edge_idx.checked_sub(start).filter(|&pos| pos < len)?;
        let mut generation = Vec::new();
        behavior.for_each_generation_pos(from, |slot| generation.push(slot));
        let count = self.generated(behavior, from)?.len();
        if generation.len() != count + 1 {
            return None;
        }
        let state = match generation[..count].iter().position(|&slot| slot == pos) {
            Some(raw) => self.generated.get(&from)?[raw].clone(),
            None if generation[count] == pos => {
                let representative = self.representative(behavior, from)?.0;
                (representative, behavior.node_fp(from))
            }
            None => return None,
        };
        if state.1 != behavior.node_fp(behavior.edge_target(edge_idx)) {
            return None;
        }
        Some(self.slots.insert(state.0, state.1, 1))
    }

    fn profile(
        &mut self,
        behavior: &CompactBehaviorGraph,
        branch: usize,
        handle: u64,
    ) -> Option<LateProfile> {
        self.expansion(behavior, handle)?;
        let expansion = self.slots.expansion(handle)?;
        let step = &expansion.step;
        let actions = step.per_solution_actions.get(branch)?;
        let consistent = step.per_solution_consistent.get(branch)?;
        let stutter = *step.generation.last()? as usize;
        let successors = expansion
            .successors
            .iter()
            .zip(step.generation.iter())
            .map(|(&successor, &slot)| LateSuccessor {
                fp: self.slots.fp(successor).unwrap_or(u64::MAX),
                actions: bits_at(actions, slot as usize),
                consistent: bits_at(consistent, slot as usize),
                handle: successor,
            })
            .collect();
        Some(LateProfile {
            state_bits: step.state_bits.get(branch)?.clone(),
            stutter_actions: bits_at(actions, stutter),
            successors,
        })
    }
}

fn bits_at(bits: &[CheckBits], slot: usize) -> CheckBits {
    bits.get(slot).cloned().unwrap_or_else(CheckBits::empty)
}

fn guarded<R>(run: impl FnOnce() -> VResult<R>) -> VResult<R> {
    quietly(|| match catch_throwable(run) {
        Ok(found) => Ok(found),
        Err(Thrown::Error(error)) => Err(error),
        Err(Thrown::Panic(payload)) => Err(ValueError::from_java_panic(payload.as_ref())),
    })
}

fn quietly<R>(run: impl FnOnce() -> R) -> R {
    tla_msg::sink::silenced(|| {
        tla_eval::coverage::paused(|| {
            tla_eval::modules::with_saved_checker_view(|| tla_eval::modules::with_saved_random(run))
        })
    })
}

struct FirstInitial<'a> {
    tool: &'a ToolInner,
    fp: u64,
    found: Option<Arc<StateMut>>,
}

impl StateFunctor for FirstInitial<'_> {
    fn add_state(&mut self, state: Arc<StateMut>) -> VResult<()> {
        if !self.tool.is_good_state(&State::Mut(Arc::clone(&state))) {
            return Err(ValueError::eval(ec::TLC_FAILED_TO_RECOVER_INIT, &[]));
        }
        if self.found.is_none()
            && self.tool.is_in_model(&State::Mut(Arc::clone(&state)))?
            && self.tool.state_fingerprint(&state)? == self.fp
        {
            self.found = Some(state);
        }
        Ok(())
    }
}

fn first_initial(tool: &ToolInner, fp: u64) -> VResult<Option<Arc<StateMut>>> {
    let mut finder = FirstInitial {
        tool,
        fp,
        found: None,
    };
    tool.get_init_states(&mut finder)?;
    Ok(finder.found)
}

struct InModel<'a> {
    tool: &'a ToolInner,
    successors: Successors,
}

impl NextStateFunctor for InModel<'_> {
    fn add_next(
        &mut self,
        current: &State,
        _action: &Action,
        successor: Arc<StateMut>,
    ) -> VResult<()> {
        let next = State::Mut(Arc::clone(&successor));
        if !self.tool.is_good_state(&next) {
            return Err(ValueError::eval(ec::TLC_FAILED_TO_RECOVER_NEXT, &[]));
        }
        if self.tool.is_in_model(&next)? && self.tool.is_in_actions(current, &next)? {
            let fp = self.tool.state_fingerprint(&successor)?;
            self.successors.push((successor, fp));
        }
        Ok(())
    }
}

fn in_model_successors(tool: &ToolInner, state: &Arc<StateMut>) -> VResult<Successors> {
    let mut collect = InModel {
        tool,
        successors: Vec::new(),
    };
    tool.get_next_states(&mut collect, &State::Mut(Arc::clone(state)))?;
    Ok(collect.successors)
}
