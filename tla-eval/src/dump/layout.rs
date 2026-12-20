use std::collections::{HashSet, VecDeque};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use tla_layout::{LayoutError, StateLayout, StateShape};
use tla_value::error::{catch_throwable, ErrorClass, Thrown};
use tla_value::{Fp64, VResult, Value, ValueError};

use super::flat_check::{EngineFactory, FlatCheck, FlatReport};
use super::{construct_catching, STACK_BYTES};
use crate::action::Action;
use crate::spec::SpecSource;
use crate::state::{State, StateMut};
use crate::tool::{NextStateFunctor, StateFunctor, Tool};

pub use crate::tool::Refusal;

pub struct LayoutProbeRequest {
    pub tla: PathBuf,
    pub cfg: PathBuf,
    pub max_states: usize,
    pub learn: usize,
    pub flat: bool,
    pub engine: Option<EngineFactory>,
    pub bench: usize,
}

#[derive(Debug)]
pub enum LayoutProbe {
    Refused(Vec<Refusal>),
    Checked {
        states: usize,
        slots: usize,
        outside: usize,
        mismatches: Vec<String>,
        learned: bool,
        flat: Option<FlatReport>,
    },
    Skipped(String),
}

pub fn layout_probe(request: LayoutProbeRequest) -> LayoutProbe {
    let outcome = std::thread::Builder::new()
        .name("tla-layout-probe".to_string())
        .stack_size(STACK_BYTES)
        .spawn(move || probe(&request))
        .expect("spawn the probe thread")
        .join();
    match outcome {
        Ok(result) => result,
        Err(payload) => {
            let message = payload
                .downcast_ref::<String>()
                .map(String::as_str)
                .or_else(|| payload.downcast_ref::<&str>().copied())
                .unwrap_or("panic without a message");
            LayoutProbe::Skipped(format!("panic: {message}"))
        }
    }
}

fn probe(request: &LayoutProbeRequest) -> LayoutProbe {
    let alone = tla_intern::exclusive();
    if alone.is_outermost() {
        tla_intern::reset();
    }
    let spec_dir = request
        .tla
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_default();
    let config_text = match std::fs::read_to_string(&request.cfg) {
        Ok(text) => text,
        Err(error) => return LayoutProbe::Skipped(format!("cannot read cfg: {error}")),
    };
    let root_name = request
        .tla
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    let source = SpecSource {
        spec_dir,
        root_name,
        config_text,
        standard_modules: None,
    };
    let fp64 = Fp64::from_index(0).expect("polynomial 0 exists");
    crate::modules::set_random_seed(1);
    let tool = match construct_catching(&source, fp64) {
        Ok(tool) => tool,
        Err(described) => return LayoutProbe::Skipped(format!("construct: {described}")),
    };
    let caught = catch_unwind(AssertUnwindSafe(|| {
        walk(
            &tool,
            request.max_states,
            request.learn,
            request.flat,
            (request.engine, request.bench),
        )
    }));
    match caught {
        Ok(result) => result,
        Err(payload) => {
            let message = tla_value::error::java_message(payload.as_ref());
            LayoutProbe::Skipped(format!("evaluation panic: {message}"))
        }
    }
}

fn walk(
    tool: &Tool,
    max_states: usize,
    learn: usize,
    flat: bool,
    (engine, bench): (Option<EngineFactory>, usize),
) -> LayoutProbe {
    let inferred = tool.infer_layout();
    let partial = inferred.partial;
    let (layout, shape) = match inferred.layout {
        Some(layout) => (Some(layout), None),
        None if learn > 0 => (None, Some(StateShape::new(tool.variable_toks()))),
        None => return LayoutProbe::Refused(inferred.refusals),
    };
    let learned = shape.is_some();
    let mut state = Probe {
        tool,
        layout,
        shape,
        partial,
        learn,
        sample: Vec::new(),
        conflict: None,
        max_states,
        seen: HashSet::new(),
        queue: VecDeque::new(),
        checked: 0,
        outside: 0,
        mismatches: Vec::new(),
        buffer: Vec::new(),
        flat: FlatCheck::new(flat, engine, bench),
        early: Vec::new(),
    };
    if let Some(layout) = state.layout.as_ref() {
        state.flat.arm(tool, layout);
    }
    let init = catch_throwable(|| tool.get_init_states(&mut state));
    if let Err(thrown) = init {
        if let Some(reason) = failure("init", &thrown) {
            return LayoutProbe::Skipped(reason);
        }
    }
    while let Some(current) = state.queue.pop_front() {
        let from = State::Mut(Arc::clone(&current));
        if state.flat.waiting() {
            state.early.push(Arc::clone(&current));
        }
        state.flat.begin();
        if let Err(thrown) = catch_throwable(|| tool.get_next_states(&mut state, &from)) {
            if let Some(reason) = failure("next", &thrown) {
                return LayoutProbe::Skipped(reason);
            }
            break;
        }
        if state.flat.active() {
            if let Some(layout) = state.layout.as_ref() {
                let values = values_of(&current);
                state.flat.compare(layout, &values, &current);
                state.flat.check_invariants(tool, layout, &from, &values);
            }
        }
    }
    if state.layout.is_none() && state.conflict.is_none() {
        state.finish_learning();
    }
    state.replay_early();
    if let Some(reason) = state.conflict.take() {
        return LayoutProbe::Refused(vec![Refusal {
            variable: "<learned>".to_string(),
            reason,
        }]);
    }
    if let Some(layout) = state.layout.as_ref() {
        state.flat.measure(tool, layout);
    }
    match state.layout {
        Some(layout) => LayoutProbe::Checked {
            states: state.checked,
            slots: layout.slots(),
            outside: state.outside,
            mismatches: state.mismatches,
            learned,
            flat: state.flat.finish(),
        },
        None => LayoutProbe::Skipped("no state was reached".to_string()),
    }
}

fn failure(phase: &str, thrown: &Thrown) -> Option<String> {
    match thrown {
        Thrown::Error(error) if error.class == ErrorClass::Stop => None,
        Thrown::Error(error) => Some(format!("{phase}: {}", error.message)),
        Thrown::Panic(payload) => Some(format!(
            "{phase}: {}",
            tla_value::error::java_message(payload.as_ref())
        )),
    }
}

struct Probe<'a> {
    tool: &'a Tool,
    layout: Option<StateLayout>,
    shape: Option<StateShape>,
    partial: Vec<(tla_intern::Tok, Option<tla_layout::FiniteType>)>,
    learn: usize,
    sample: Vec<(Vec<Value>, u64)>,
    conflict: Option<String>,
    max_states: usize,
    seen: HashSet<u64>,
    queue: VecDeque<Arc<StateMut>>,
    checked: usize,
    outside: usize,
    mismatches: Vec<String>,
    buffer: Vec<u64>,
    flat: FlatCheck,
    early: Vec<Arc<StateMut>>,
}

fn values_of(state: &Arc<StateMut>) -> Vec<Value> {
    state
        .values()
        .into_iter()
        .map(|v| v.unwrap_or(Value::Null))
        .collect()
}

impl Probe<'_> {
    fn admit(&mut self, state: &Arc<StateMut>) -> VResult<bool> {
        let fp = state.fingerprint_plain(&self.tool.fp64)?;
        if !self.seen.insert(fp) {
            return Ok(false);
        }
        if self.checked >= self.max_states {
            return Err(ValueError::stop());
        }
        self.checked += 1;
        let values: Vec<Value> = state
            .values()
            .into_iter()
            .map(|v| v.unwrap_or(Value::Null))
            .collect();
        if self.layout.is_none() {
            self.learn_from(values, fp)?;
        } else {
            self.check(&values, fp);
        }
        Ok(true)
    }

    fn learn_from(&mut self, values: Vec<Value>, fp: u64) -> VResult<()> {
        if let Some(shape) = self.shape.as_mut() {
            if let Err(error) = shape.observe(&values) {
                self.conflict = Some(error.detail().to_string());
                return Err(ValueError::stop());
            }
        }
        self.sample.push((values, fp));
        if self.sample.len() >= self.learn {
            self.finish_learning();
            if self.conflict.is_some() {
                return Err(ValueError::stop());
            }
        }
        Ok(())
    }

    fn replay_early(&mut self) {
        let early = std::mem::take(&mut self.early);
        let Some(layout) = self.layout.as_ref() else {
            return;
        };
        if !self.flat.active() {
            return;
        }
        for current in early {
            let from = State::Mut(Arc::clone(&current));
            self.flat.begin();
            let mut sink = Replay {
                flat: &mut self.flat,
                layout,
            };
            if catch_throwable(|| self.tool.get_next_states(&mut sink, &from)).is_err() {
                continue;
            }
            let values = values_of(&current);
            self.flat.compare(layout, &values, &current);
            self.flat
                .check_invariants(self.tool, layout, &from, &values);
        }
    }

    fn finish_learning(&mut self) {
        let Some(shape) = self.shape.take() else {
            return;
        };
        match shape.into_layout() {
            Ok(learned) => {
                let layout = crate::tool::merge_partial_layout(&self.partial, learned);
                self.flat.arm(self.tool, &layout);
                self.layout = Some(layout);
                for (values, fp) in std::mem::take(&mut self.sample) {
                    self.check(&values, fp);
                }
            }
            Err(error) => self.conflict = Some(error.detail().to_string()),
        }
    }

    fn check(&mut self, values: &[Value], fp: u64) {
        let Some(layout) = self.layout.as_ref() else {
            return;
        };
        self.buffer.clear();
        self.buffer.resize(layout.slots(), 0);
        match layout.encode(values, &mut self.buffer) {
            Ok(()) => self.compare(values, fp),
            Err(LayoutError::Outside(detail)) => {
                self.outside += 1;
                self.note(format!("outside: {detail}"));
            }
            Err(other) => self.note(format!("encode: {other}")),
        }
    }

    fn compare(&mut self, values: &[Value], fp: u64) {
        let Some(layout) = self.layout.as_ref() else {
            return;
        };
        let mut problems: Vec<String> = Vec::new();
        match layout.fingerprint(&self.tool.fp64, &self.buffer) {
            Ok(flat) if flat == fp => {}
            Ok(flat) => problems.push(format!("fingerprint {flat:016x} != {fp:016x}")),
            Err(error) => problems.push(format!("flat fingerprint: {error}")),
        }
        match layout.decode(&self.buffer) {
            Ok(back) => {
                let same = back.len() == values.len()
                    && back
                        .iter()
                        .zip(values)
                        .all(|(a, b)| a.equals(b).unwrap_or(false));
                if !same {
                    problems.push("decoded state differs from the original".to_string());
                }
                let decoded = back.iter().try_fold(self.tool.fp64.new_fp(), |acc, v| {
                    v.fingerprint(&self.tool.fp64, acc)
                });
                if !matches!(decoded, Ok(found) if found == fp) {
                    problems.push("decoded fingerprint differs".to_string());
                }
            }
            Err(error) => problems.push(format!("decode: {error}")),
        }
        for problem in problems {
            self.note(problem);
        }
    }

    fn note(&mut self, message: String) {
        if self.mismatches.len() < 5 {
            self.mismatches.push(message);
        }
    }
}

struct Replay<'a> {
    flat: &'a mut FlatCheck,
    layout: &'a StateLayout,
}

impl NextStateFunctor for Replay<'_> {
    fn add_next(
        &mut self,
        _current: &State,
        _action: &Action,
        successor: Arc<StateMut>,
    ) -> VResult<()> {
        self.flat.record(self.layout, &values_of(&successor));
        Ok(())
    }
}

impl StateFunctor for Probe<'_> {
    fn add_state(&mut self, state: Arc<StateMut>) -> VResult<()> {
        let current = State::Mut(Arc::clone(&state));
        if !self.tool.is_good_state(&current) || !self.tool.is_in_model(&current)? {
            return Ok(());
        }
        if self.admit(&state)? {
            self.queue.push_back(state);
        }
        Ok(())
    }
}

impl NextStateFunctor for Probe<'_> {
    fn add_next(
        &mut self,
        current: &State,
        _action: &Action,
        successor: Arc<StateMut>,
    ) -> VResult<()> {
        if self.flat.active() {
            if let Some(layout) = self.layout.as_ref() {
                self.flat.record(layout, &values_of(&successor));
            }
        }
        let succ = State::Mut(Arc::clone(&successor));
        if !self.tool.is_good_state(&succ)
            || !self.tool.is_in_model(&succ)?
            || !self.tool.is_in_actions(current, &succ)?
        {
            return Ok(());
        }
        if self.admit(&successor)? {
            self.queue.push_back(successor);
        }
        Ok(())
    }
}
