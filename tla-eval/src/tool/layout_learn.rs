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
    deadline: Option<std::time::Instant>,
    timed_out: bool,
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
        if self
            .deadline
            .is_some_and(|deadline| std::time::Instant::now() >= deadline)
        {
            self.timed_out = true;
            return Err(ValueError::stop());
        }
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

fn domain_same(a: &tla_layout::Domain, b: &tla_layout::Domain) -> bool {
    match (a, b) {
        (
            tla_layout::Domain::Interval { low: al, high: ah },
            tla_layout::Domain::Interval { low: bl, high: bh },
        ) => al == bl && ah == bh,
        (tla_layout::Domain::Keys(ak), tla_layout::Domain::Keys(bk)) => {
            ak.len() == bk.len()
                && ak
                    .elems()
                    .iter()
                    .zip(bk.elems())
                    .all(|(x, y)| x.equals(y).unwrap_or(false))
        }
        _ => false,
    }
}

fn type_subsumes(wider: &tla_layout::FiniteType, narrower: &tla_layout::FiniteType) -> bool {
    use tla_layout::Kind;
    if wider.same_as(narrower) {
        return true;
    }
    match (wider.kind(), narrower.kind()) {
        (Kind::Bool, Kind::Bool) => true,
        (Kind::Int { low: wl, high: wh }, Kind::Int { low: nl, high: nh }) => {
            *wl <= *nl && *nh <= *wh
        }
        (Kind::Enum(w), Kind::Enum(n)) => n
            .elems()
            .iter()
            .all(|x| w.elems().iter().any(|y| x.equals(y).unwrap_or(false))),
        (Kind::Subset { members: w, .. }, Kind::Subset { members: n, .. }) => n
            .iter()
            .all(|x| w.iter().any(|y| x.equals(y).unwrap_or(false))),
        (Kind::Record(wf), Kind::Record(nf)) => {
            wf.len() == nf.len()
                && wf
                    .iter()
                    .zip(nf)
                    .all(|(w, n)| w.name == n.name && type_subsumes(&w.ty, &n.ty))
        }
        (Kind::Tuple(we), Kind::Tuple(ne)) => {
            we.len() == ne.len() && we.iter().zip(ne).all(|(w, n)| type_subsumes(w, n))
        }
        (
            Kind::Fcn {
                domain: wd,
                range: wr,
            },
            Kind::Fcn {
                domain: nd,
                range: nr,
            },
        ) => domain_same(wd, nd) && type_subsumes(wr, nr),
        (Kind::Union(wv), Kind::Union(nv)) => {
            nv.iter().all(|n| wv.iter().any(|w| type_subsumes(w, n)))
        }
        (Kind::Union(wv), _) => wv.iter().any(|w| type_subsumes(w, narrower)),
        _ => false,
    }
}

pub fn merge_partial_layout(
    partial: &[(tla_intern::Tok, Option<tla_layout::FiniteType>)],
    learned: StateLayout,
) -> StateLayout {
    if partial.iter().all(|(_, ty)| ty.is_none()) {
        return learned;
    }
    let merged: Vec<(tla_intern::Tok, tla_layout::FiniteType)> = learned
        .vars()
        .iter()
        .map(|var| {
            let ty = partial
                .iter()
                .find(|(tok, _)| *tok == var.name)
                .and_then(|(_, inferred)| inferred.as_ref())
                .filter(|inferred| type_subsumes(inferred, &var.ty))
                .cloned()
                .unwrap_or_else(|| var.ty.clone());
            (var.name, ty)
        })
        .collect();
    StateLayout::new(merged).unwrap_or(learned)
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
        self.flat_layout_bounded(sample, None)
    }

    pub fn flat_layout_bounded(
        &self,
        sample: usize,
        budget: Option<std::time::Duration>,
    ) -> Result<StateLayout, Vec<String>> {
        let inferred = self.infer_layout();
        if let Some(layout) = inferred.layout {
            return Ok(layout);
        }
        crate::modules::with_isolated_checker_view(|| {
            crate::modules::with_saved_random(|| {
                tla_msg::sink::silenced(|| self.learn_layout_bounded(sample, budget))
            })
        })
        .map(|learned| merge_partial_layout(&inferred.partial, learned))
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
        self.learn_layout_bounded(sample, None)
    }

    pub fn learn_layout_bounded(
        &self,
        sample: usize,
        budget: Option<std::time::Duration>,
    ) -> Result<StateLayout, String> {
        let deadline = budget.map(|duration| std::time::Instant::now() + duration);
        let mut sampler = Sampler {
            tool: self,
            shape: StateShape::new(self.variable_toks()),
            seen: HashSet::new(),
            queue: VecDeque::new(),
            limit: sample.max(1),
            deadline,
            timed_out: false,
            failure: None,
        };
        let _ = catch_throwable(|| self.get_init_states(&mut sampler));
        while sampler.failure.is_none()
            && !sampler.timed_out
            && sampler.seen.len() < sampler.limit
            && !sampler
                .deadline
                .is_some_and(|limit| std::time::Instant::now() >= limit)
        {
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
            return Err(if sampler.timed_out {
                "layout sampling exceeded auto budget".to_string()
            } else {
                "no state was reached to learn a layout".to_string()
            });
        }
        sampler
            .shape
            .into_layout()
            .map_err(|error| error.detail().to_string())
    }
}
