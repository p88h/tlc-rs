use std::collections::{HashSet, VecDeque};
use std::sync::Arc;

use tla_layout::{StateLayout, StateShape};
use tla_value::error::catch_throwable;
use tla_value::{VResult, Value, ValueError};

use crate::action::Action;
use crate::state::{State, StateMut};
use crate::tool::{NextStateFunctor, StateFunctor, ToolInner};

struct Sampler<'a> {
    tool: &'a ToolInner,
    shape: StateShape,
    seen: HashSet<u64>,
    queue: VecDeque<Arc<StateMut>>,
    limit: usize,
    failure: Option<String>,
}

fn values_of(state: &StateMut) -> Vec<Value> {
    state
        .values()
        .into_iter()
        .map(|value| value.unwrap_or(Value::Null))
        .collect()
}

impl Sampler<'_> {
    fn admit(&mut self, state: Arc<StateMut>) -> VResult<()> {
        let view = State::Mut(Arc::clone(&state));
        if !self.tool.is_good_state(&view) {
            return Ok(());
        }
        if !self.tool.is_in_model(&view)? {
            let mut probe = self.shape.clone();
            if probe.observe(&values_of(&state)).is_ok() {
                self.shape = probe;
            }
            return Ok(());
        }
        let fingerprint = state.fingerprint_plain(&self.tool.fp64)?;
        if !self.seen.insert(fingerprint) {
            return Ok(());
        }
        if let Err(error) = self.shape.observe(&values_of(&state)) {
            self.failure = Some(error.detail().to_string());
            return Err(ValueError::stop());
        }
        self.queue.push_back(state);
        if self.seen.len() >= self.limit {
            return Err(ValueError::stop());
        }
        Ok(())
    }
}

impl StateFunctor for Sampler<'_> {
    fn add_state(&mut self, state: Arc<StateMut>) -> VResult<()> {
        self.admit(state)
    }
}

impl NextStateFunctor for Sampler<'_> {
    fn add_next(&mut self, _: &State, _: &Action, successor: Arc<StateMut>) -> VResult<()> {
        self.admit(successor)
    }
}

impl ToolInner {
    pub fn flat_blockers(&self) -> Vec<String> {
        let spec = crate::lock::lock(&self.spec);
        let mut found = Vec::new();
        let mut note = |blocked: bool, what: &str| {
            if blocked {
                found.push(what.to_string());
            }
        };
        note(!spec.implied_actions.is_empty(), "action properties");
        note(!spec.action_constraints.is_empty(), "action constraints");
        note(spec.view.is_some(), "VIEW");
        found
    }

    pub fn flat_symmetry_perms(&self) -> Option<Vec<tla_value::MVPerm>> {
        crate::lock::lock(&self.spec).perms.clone()
    }

    pub fn flat_constraint_count(&self) -> usize {
        crate::lock::lock(&self.spec).model_constraints.len()
    }

    pub fn flat_layout(&self, sample: usize) -> Result<StateLayout, Vec<String>> {
        let inferred = self.infer_layout();
        if let Some(layout) = inferred.layout {
            return Ok(layout);
        }
        crate::modules::with_isolated_checker_view(|| {
            crate::modules::with_saved_random(|| {
                tla_msg::sink::silenced(|| self.learn_layout(sample))
            })
        })
        .map_err(|reason| {
            let mut reasons: Vec<String> = inferred
                .refusals
                .iter()
                .map(|refusal| format!("{}: {}", refusal.variable, refusal.reason))
                .collect();
            reasons.push(format!("learned layout: {reason}"));
            reasons
        })
    }

    pub fn learn_layout(&self, sample: usize) -> Result<StateLayout, String> {
        let mut sampler = Sampler {
            tool: self,
            shape: StateShape::new(self.variable_toks()),
            seen: HashSet::new(),
            queue: VecDeque::new(),
            limit: sample.max(1),
            failure: None,
        };
        let _ = catch_throwable(|| self.get_init_states(&mut sampler));
        while sampler.failure.is_none() && sampler.seen.len() < sampler.limit {
            let Some(current) = sampler.queue.pop_front() else {
                break;
            };
            let from = State::Mut(current);
            if catch_throwable(|| self.get_next_states(&mut sampler, &from)).is_err() {
                break;
            }
        }
        if let Some(reason) = sampler.failure {
            return Err(reason);
        }
        if sampler.seen.is_empty() {
            return Err("no state was reached to learn a layout".to_string());
        }
        sampler
            .shape
            .into_layout()
            .map_err(|error| error.detail().to_string())
    }
}
