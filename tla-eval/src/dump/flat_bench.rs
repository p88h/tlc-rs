use std::sync::Arc;
use std::time::Instant;

use tla_flat::Engine;
use tla_layout::StateLayout;
use tla_value::error::catch_throwable;
use tla_value::{VResult, Value};

use crate::action::Action;
use crate::opcode::eval_control;
use crate::state::{State, StateMut};
use crate::tool::{NextStateFunctor, ToolInner};

const REPEATS: usize = 3;

#[derive(Debug, Clone, Default)]
pub struct BenchReport {
    pub states: usize,
    pub dropped: usize,
    pub successors: usize,
    pub invariants: usize,
    pub build_ns: u128,
    pub interpreter_next_ns: u128,
    pub engine_next_ns: u128,
    pub interpreter_holds_ns: u128,
    pub engine_holds_ns: u128,
    pub fingerprint_ns: u128,
}

fn ratio(engine: u128, interpreter: u128) -> f64 {
    if interpreter == 0 {
        0.0
    } else {
        engine as f64 / interpreter as f64
    }
}

impl BenchReport {
    pub fn summary(&self) -> String {
        let ms = |ns: u128| ns as f64 / 1e6;
        format!(
            "fingerprint_ms={:.1} fingerprint_ns_per_successor={:.1} states={} dropped={} successors={} invariants={} build_ms={:.1} next_interpreter_ms={:.1} next_engine_ms={:.1} next_ratio={:.3} holds_interpreter_ms={:.1} holds_engine_ms={:.1} holds_ratio={:.3}",
            ms(self.fingerprint_ns),
            ratio(self.fingerprint_ns, self.successors as u128),
            self.states,
            self.dropped,
            self.successors,
            self.invariants,
            ms(self.build_ns),
            ms(self.interpreter_next_ns),
            ms(self.engine_next_ns),
            ratio(self.engine_next_ns, self.interpreter_next_ns),
            ms(self.interpreter_holds_ns),
            ms(self.engine_holds_ns),
            ratio(self.engine_holds_ns, self.interpreter_holds_ns),
        )
    }
}

pub(super) struct Held {
    pub current: Arc<StateMut>,
    pub slots: Vec<u64>,
}

struct Counter(usize);

impl NextStateFunctor for Counter {
    fn add_next(&mut self, _: &State, _: &Action, _: Arc<StateMut>) -> VResult<()> {
        self.0 += 1;
        Ok(())
    }
}

fn best(runs: impl Iterator<Item = u128>) -> u128 {
    runs.min().unwrap_or(0)
}

fn interpreter_next(tool: &ToolInner, states: &[(State, &Held)]) -> Option<usize> {
    let mut counter = Counter(0);
    for (from, _) in states {
        catch_throwable(|| tool.get_next_states(&mut counter, from)).ok()?;
    }
    Some(counter.0)
}

fn interpreter_holds(tool: &ToolInner, states: &[(State, &Held)]) -> usize {
    let invariants = crate::lock::lock(&tool.spec).invariants.clone();
    let mut passed = 0;
    for (from, _) in states {
        for (action, _) in &invariants {
            let verdict = tool.eval(action.pred, &action.con, from, None, eval_control::CLEAR);
            if matches!(verdict, Ok(Value::Bool(true))) {
                passed += 1;
            }
        }
    }
    passed
}

pub(super) fn measure(
    tool: &ToolInner,
    engine: &mut dyn Engine,
    layout: &StateLayout,
    held: &[Held],
    build_ns: u128,
) -> BenchReport {
    let invariants = crate::lock::lock(&tool.spec).invariants.len();
    let mut report = BenchReport {
        build_ns,
        invariants,
        ..BenchReport::default()
    };
    let mut kept: Vec<(State, &Held)> = Vec::with_capacity(held.len());
    let mut out = Vec::new();
    for item in held {
        let from = State::Mut(Arc::clone(&item.current));
        let mut counter = Counter(0);
        let interpreted = catch_throwable(|| tool.get_next_states(&mut counter, &from)).is_ok();
        out.clear();
        let compiled = engine.successors(&item.slots, &mut out).is_ok();
        let holds = (0..invariants).all(|at| engine.holds(at, &item.slots).is_ok());
        if interpreted && compiled && holds {
            report.successors += counter.0;
            kept.push((from, item));
        } else {
            report.dropped += 1;
        }
    }
    report.states = kept.len();
    report.interpreter_next_ns = best((0..REPEATS).map(|_| {
        let started = Instant::now();
        let _ = interpreter_next(tool, &kept);
        started.elapsed().as_nanos()
    }));
    report.engine_next_ns = best((0..REPEATS).map(|_| {
        let started = Instant::now();
        for (_, item) in &kept {
            out.clear();
            let _ = engine.successors(&item.slots, &mut out);
        }
        started.elapsed().as_nanos()
    }));
    report.fingerprint_ns = best((0..REPEATS).map(|_| {
        let width = layout.slots();
        let mut spent = 0u128;
        for (_, item) in &kept {
            out.clear();
            let _ = engine.successors(&item.slots, &mut out);
            let started = Instant::now();
            if width > 0 {
                for successor in out.chunks(width) {
                    let _ = layout.fingerprint(&tool.fp64, successor);
                }
            }
            spent += started.elapsed().as_nanos();
        }
        spent
    }));
    if invariants > 0 {
        report.interpreter_holds_ns = best((0..REPEATS).map(|_| {
            let started = Instant::now();
            let _ = interpreter_holds(tool, &kept);
            started.elapsed().as_nanos()
        }));
        report.engine_holds_ns = best((0..REPEATS).map(|_| {
            let started = Instant::now();
            for (_, item) in &kept {
                for at in 0..invariants {
                    let _ = engine.holds(at, &item.slots);
                }
            }
            started.elapsed().as_nanos()
        }));
    }
    report
}
