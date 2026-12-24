use std::sync::Arc;

use tla_eval::state::{State, StateMut};
use tla_eval::tool::ToolInner;
use tla_value::error::VResult;
use tla_value::Value;

use crate::liveness::bt_graph::CheckBits;

use super::atoms::{ActionAtom, StateAtom, SubscriptAtom};
use super::order::{stutter_index, successor_order};
use super::plan::{EdgeEvalCtx, EvalPlan};

pub(crate) struct PreparedLiveStep {
    pub(crate) current_fp: u64,
    pub(crate) state_bits: Vec<CheckBits>,
    pub(crate) target_fps: Vec<u64>,
    pub(crate) per_solution_actions: Vec<Vec<CheckBits>>,
    pub(crate) per_solution_consistent: Vec<Vec<CheckBits>>,
    pub(crate) generation: Box<[u32]>,
    pub(crate) has_dup_fp: bool,
    pub(crate) mc_step: Option<Box<PreparedLiveStep>>,
    pub(crate) wp_step: Option<Box<PreparedLiveStep>>,
}

pub(crate) struct EvalScratch {
    s0_memo: Vec<Option<bool>>,
    s0_subs: Vec<Option<Value>>,
    slot_edge_memo: Vec<Option<bool>>,
    slot_sub_changed: Vec<Option<bool>>,
    slot_next_state: Vec<Option<bool>>,
    leaf_vals: Vec<bool>,
    next_states: Vec<(State, u64)>,
    mc_scratch: Option<Box<EvalScratch>>,
    mc_multiplier: usize,
    wp_scratch: Option<Box<EvalScratch>>,
    wp_multiplier: usize,
}

impl Default for EvalScratch {
    fn default() -> Self {
        Self {
            s0_memo: Vec::new(),
            s0_subs: Vec::new(),
            slot_edge_memo: Vec::new(),
            slot_sub_changed: Vec::new(),
            slot_next_state: Vec::new(),
            leaf_vals: Vec::new(),
            next_states: Vec::new(),
            mc_scratch: None,
            mc_multiplier: 1,
            wp_scratch: None,
            wp_multiplier: 1,
        }
    }
}

impl EvalPlan {
    pub(crate) fn unshared_copy(&self) -> EvalPlan {
        EvalPlan {
            state_atoms: self
                .state_atoms
                .iter()
                .map(StateAtom::unshared_copy)
                .collect(),
            subscripts: self
                .subscripts
                .iter()
                .map(SubscriptAtom::unshared_copy)
                .collect(),
            action_atoms: self
                .action_atoms
                .iter()
                .map(ActionAtom::unshared_copy)
                .collect(),
            solutions: self.solutions.clone(),
            mc_plan: self
                .mc_plan
                .as_ref()
                .map(|plan| Box::new(plan.unshared_copy())),
            wp_plan: self
                .wp_plan
                .as_ref()
                .map(|plan| Box::new(plan.unshared_copy())),
        }
    }

    pub(crate) fn prepare_step(
        &self,
        tool: &ToolInner,
        current: &State,
        current_fp: u64,
        successors: &[(Arc<StateMut>, u64)],
        multiplier: &mut usize,
        scratch: &mut EvalScratch,
    ) -> VResult<PreparedLiveStep> {
        let any_tableau = self.solutions.iter().any(|s| s.tableau.is_some());
        let stutter = match current {
            State::Mut(state) if any_tableau => stutter_index(state, current_fp, successors)?,
            _ => None,
        };
        let (ordered, generation, has_dup_fp) =
            successor_order(successors, multiplier, any_tableau, stutter)?;
        let memoize = !tla_eval::coverage::enabled();
        let state_atoms_len = self.state_atoms.len();
        let subscripts_len = self.subscripts.len();
        let action_atoms_len = self.action_atoms.len();
        let slots_len = ordered.len();

        scratch.s0_memo.clear();
        scratch.s0_memo.resize(state_atoms_len, None);
        let state_bits = self.eval_state_bins_bits(tool, current, &mut scratch.s0_memo, memoize)?;

        scratch.s0_subs.clear();
        scratch.s0_subs.resize(subscripts_len, None);
        scratch.slot_edge_memo.clear();
        scratch
            .slot_edge_memo
            .resize(slots_len * action_atoms_len, None);
        scratch.slot_sub_changed.clear();
        scratch
            .slot_sub_changed
            .resize(slots_len * subscripts_len, None);
        scratch.slot_next_state.clear();
        scratch
            .slot_next_state
            .resize(slots_len * state_atoms_len, None);

        scratch.next_states.clear();
        scratch.next_states.reserve(slots_len);
        let mut target_fps = Vec::with_capacity(slots_len);
        for &slot in &ordered {
            let (succ, fp) = &successors[slot];
            scratch
                .next_states
                .push((State::Mut(Arc::clone(succ)), *fp));
            target_fps.push(*fp);
        }

        let sol_count = self.solutions.len();
        let mut per_solution_actions = Vec::with_capacity(sol_count);
        let mut per_solution_consistent = Vec::with_capacity(sol_count);
        for solution in &self.solutions {
            let has_actions = !solution.actions.is_empty();
            let mut action_vec = if has_actions {
                Vec::with_capacity(slots_len)
            } else {
                Vec::new()
            };
            let mut consistent_vec = if solution.tableau.is_some() {
                Vec::with_capacity(slots_len)
            } else {
                Vec::new()
            };
            if has_actions || solution.tableau.is_some() {
                for (pos, (next, _)) in scratch.next_states.iter().enumerate() {
                    if has_actions {
                        let edge_start = pos * action_atoms_len;
                        let sub_start = pos * subscripts_len;
                        let mut ctx = EdgeEvalCtx {
                            s0_memo: &mut scratch.s0_memo,
                            s0_subs: &mut scratch.s0_subs,
                            edge_memo: &mut scratch.slot_edge_memo
                                [edge_start..edge_start + action_atoms_len],
                            edge_sub_changed: &mut scratch.slot_sub_changed
                                [sub_start..sub_start + subscripts_len],
                            memoize,
                        };
                        let mut checks = CheckBits::empty();
                        for (act_idx, action_expr) in solution.actions.iter().enumerate() {
                            if self.eval_compiled_action(
                                tool,
                                action_expr,
                                current,
                                next,
                                &mut ctx,
                            )? {
                                checks.set(act_idx);
                            }
                        }
                        action_vec.push(checks);
                    }
                    if let Some(tab) = &solution.tableau {
                        let ns_start = pos * state_atoms_len;
                        let consistent = self.eval_tableau_bits(
                            tool,
                            tab,
                            next,
                            &mut scratch.slot_next_state[ns_start..ns_start + state_atoms_len],
                            &mut scratch.leaf_vals,
                            memoize,
                        )?;
                        consistent_vec.push(consistent);
                    }
                }
            }
            per_solution_actions.push(action_vec);
            per_solution_consistent.push(consistent_vec);
        }
        scratch.next_states.clear();
        let mc_step = if let Some(mc_plan) = &self.mc_plan {
            let mc_scratch = scratch.mc_scratch.get_or_insert_with(Default::default);
            Some(Box::new(mc_plan.prepare_step(
                tool,
                current,
                current_fp,
                successors,
                &mut scratch.mc_multiplier,
                mc_scratch,
            )?))
        } else {
            None
        };
        let wp_step = if let Some(wp_plan) = &self.wp_plan {
            let wp_scratch = scratch.wp_scratch.get_or_insert_with(Default::default);
            Some(Box::new(wp_plan.prepare_step(
                tool,
                current,
                current_fp,
                successors,
                &mut scratch.wp_multiplier,
                wp_scratch,
            )?))
        } else {
            None
        };
        Ok(PreparedLiveStep {
            current_fp,
            state_bits,
            target_fps,
            per_solution_actions,
            per_solution_consistent,
            generation,
            has_dup_fp,
            mc_step,
            wp_step,
        })
    }
}
