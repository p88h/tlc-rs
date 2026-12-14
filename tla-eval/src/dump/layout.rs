use std::collections::{HashSet, VecDeque};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use tla_layout::{LayoutError, StateLayout};
use tla_value::error::{catch_throwable, ErrorClass, Thrown};
use tla_value::{Fp64, Value, ValueError, VResult};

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
}

#[derive(Debug)]
pub enum LayoutProbe {
    Refused(Vec<Refusal>),
    Checked {
        states: usize,
        slots: usize,
        outside: usize,
        mismatches: Vec<String>,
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
    let spec_dir = request.tla.parent().map(Path::to_path_buf).unwrap_or_default();
    let config_text = match std::fs::read_to_string(&request.cfg) {
        Ok(text) => text,
        Err(error) => return LayoutProbe::Skipped(format!("cannot read cfg: {error}")),
    };
    let root_name = request
        .tla
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    let source = SpecSource { spec_dir, root_name, config_text, standard_modules: None };
    let fp64 = Fp64::from_index(0).expect("polynomial 0 exists");
    crate::modules::set_random_seed(1);
    let tool = match construct_catching(&source, fp64) {
        Ok(tool) => tool,
        Err(described) => return LayoutProbe::Skipped(format!("construct: {described}")),
    };
    let caught = catch_unwind(AssertUnwindSafe(|| walk(&tool, request.max_states)));
    match caught {
        Ok(result) => result,
        Err(payload) => {
            let message = tla_value::error::java_message(payload.as_ref());
            LayoutProbe::Skipped(format!("evaluation panic: {message}"))
        }
    }
}

fn walk(tool: &Tool, max_states: usize) -> LayoutProbe {
    let inferred = tool.infer_layout();
    let Some(layout) = inferred.layout else {
        return LayoutProbe::Refused(inferred.refusals);
    };
    let mut state = Probe {
        tool,
        layout,
        max_states,
        seen: HashSet::new(),
        queue: VecDeque::new(),
        checked: 0,
        outside: 0,
        mismatches: Vec::new(),
        buffer: Vec::new(),
    };
    let init = catch_throwable(|| tool.get_init_states(&mut state));
    if let Err(thrown) = init {
        if let Some(reason) = failure("init", &thrown) {
            return LayoutProbe::Skipped(reason);
        }
    }
    while let Some(current) = state.queue.pop_front() {
        let from = State::Mut(current);
        if let Err(thrown) = catch_throwable(|| tool.get_next_states(&mut state, &from)) {
            if let Some(reason) = failure("next", &thrown) {
                return LayoutProbe::Skipped(reason);
            }
            break;
        }
    }
    LayoutProbe::Checked {
        states: state.checked,
        slots: state.layout.slots(),
        outside: state.outside,
        mismatches: state.mismatches,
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
    layout: StateLayout,
    max_states: usize,
    seen: HashSet<u64>,
    queue: VecDeque<Arc<StateMut>>,
    checked: usize,
    outside: usize,
    mismatches: Vec<String>,
    buffer: Vec<u64>,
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
        let values: Vec<Value> = state.values().into_iter().map(|v| v.unwrap_or(Value::Null)).collect();
        self.buffer.clear();
        self.buffer.resize(self.layout.slots(), 0);
        match self.layout.encode(&values, &mut self.buffer) {
            Ok(()) => self.compare(&values, fp),
            Err(LayoutError::Outside(detail)) => {
                self.outside += 1;
                if self.mismatches.len() < 5 {
                    self.mismatches.push(format!("outside: {detail}"));
                }
            }
            Err(other) => self.note(format!("encode: {other}")),
        }
        Ok(true)
    }

    fn compare(&mut self, values: &[Value], fp: u64) {
        match self.layout.fingerprint(&self.tool.fp64, &self.buffer) {
            Ok(flat) if flat == fp => {}
            Ok(flat) => self.note(format!("fingerprint {flat:016x} != {fp:016x}")),
            Err(error) => self.note(format!("flat fingerprint: {error}")),
        }
        match self.layout.decode(&self.buffer) {
            Ok(back) => {
                let same = back.len() == values.len()
                    && back.iter().zip(values).all(|(a, b)| a.equals(b).unwrap_or(false));
                if !same {
                    self.note("decoded state differs from the original".to_string());
                }
                match self
                    .layout
                    .vars()
                    .iter()
                    .zip(&back)
                    .try_fold(self.tool.fp64.new_fp(), |acc, (_, v)| v.fingerprint(&self.tool.fp64, acc))
                {
                    Ok(decoded_fp) if decoded_fp == fp => {}
                    _ => self.note("decoded fingerprint differs".to_string()),
                }
            }
            Err(error) => self.note(format!("decode: {error}")),
        }
    }

    fn note(&mut self, message: String) {
        if self.mismatches.len() < 5 {
            self.mismatches.push(message);
        }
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
    fn add_next(&mut self, current: &State, _action: &Action, successor: Arc<StateMut>) -> VResult<()> {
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
