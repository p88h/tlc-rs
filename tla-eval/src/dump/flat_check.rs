use std::sync::Arc;
use std::time::Instant;

use tla_flat::{Compiled, Engine, Reference};
use tla_layout::StateLayout;
use tla_value::Value;

use super::flat_bench::{measure, BenchReport, Held};
use crate::opcode::eval_control;
use crate::state::{State, StateMut};
use crate::tool::ToolInner;

pub type EngineFactory = fn(Compiled) -> Result<Box<dyn Engine>, String>;

#[derive(Debug, Clone, Default)]
pub struct FlatReport {
    pub compiled: bool,
    pub refusals: Vec<String>,
    pub compared: usize,
    pub successors: usize,
    pub diffs: Vec<String>,
    pub holds: usize,
    pub skipped: usize,
    pub bench: Option<Box<BenchReport>>,
}

pub(super) struct FlatCheck {
    enabled: bool,
    factory: Option<EngineFactory>,
    engine: Option<Box<dyn Engine>>,
    expected: Vec<Vec<u64>>,
    valid: bool,
    live: bool,
    report: FlatReport,
    bench: usize,
    held: Vec<Held>,
    build_ns: u128,
}

impl FlatCheck {
    pub fn new(enabled: bool, factory: Option<EngineFactory>, bench: usize) -> FlatCheck {
        FlatCheck {
            enabled,
            factory,
            engine: None,
            expected: Vec::new(),
            valid: true,
            live: false,
            report: FlatReport::default(),
            bench,
            held: Vec::new(),
            build_ns: 0,
        }
    }

    pub fn active(&self) -> bool {
        self.engine.is_some()
    }

    pub fn waiting(&self) -> bool {
        self.enabled && self.engine.is_none() && self.report.refusals.is_empty()
    }

    pub fn arm(&mut self, tool: &ToolInner, layout: &StateLayout) {
        if !self.enabled || self.engine.is_some() {
            return;
        }
        match tool.compile_flat(layout) {
            Ok(compiled) => {
                let started = Instant::now();
                let built = match self.factory {
                    Some(factory) => factory(compiled),
                    None => Ok(Box::new(Reference::new(compiled)) as Box<dyn Engine>),
                };
                self.build_ns = started.elapsed().as_nanos();
                match built {
                    Ok(engine) => {
                        self.report.compiled = true;
                        self.engine = Some(engine);
                    }
                    Err(reason) => self.report.refusals = vec![reason],
                }
            }
            Err(refusals) => {
                self.report.refusals = refusals.iter().map(ToString::to_string).collect();
            }
        }
    }

    pub fn begin(&mut self) {
        self.expected.clear();
        self.live = self.engine.is_some();
        self.valid = true;
    }

    pub fn record(&mut self, layout: &StateLayout, values: &[Value]) {
        if !self.live {
            return;
        }
        let mut slots = vec![0u64; layout.slots()];
        match layout.encode(values, &mut slots) {
            Ok(()) => self.expected.push(slots),
            Err(_) => self.valid = false,
        }
    }

    pub fn check_invariants(
        &mut self,
        tool: &ToolInner,
        layout: &StateLayout,
        state: &State,
        current: &[Value],
    ) {
        let Some(engine) = self.engine.as_mut() else {
            return;
        };
        let mut from = vec![0u64; layout.slots()];
        if layout.encode(current, &mut from).is_err() {
            return;
        }
        let invariants = crate::lock::lock(&tool.spec).invariants.clone();
        for (index, (action, name)) in invariants.iter().enumerate() {
            let expected = tool
                .eval(action.pred, &action.con, state, None, eval_control::CLEAR)
                .ok();
            let found = engine.holds(index, &from);
            match (expected, found) {
                (Some(Value::Bool(want)), Ok(got)) if want == got => self.report.holds += 1,
                (want, got) => note(
                    &mut self.report,
                    format!("invariant {name}: interpreter {want:?} flat {got:?}"),
                ),
            }
        }
    }

    pub fn compare(&mut self, layout: &StateLayout, current: &[Value], source: &Arc<StateMut>) {
        let Some(engine) = self.engine.as_mut() else {
            return;
        };
        if !self.live {
            return;
        }
        if !self.valid {
            let mut from = vec![0u64; layout.slots()];
            if layout.encode(current, &mut from).is_ok() {
                let mut out = Vec::new();
                if let Ok(count) = engine.successors(&from, &mut out) {
                    note(
                        &mut self.report,
                        format!(
                            "layout exit missed: flat emitted {count} where interpreter left layout"
                        ),
                    );
                    return;
                }
            }
            self.report.skipped += 1;
            return;
        }
        let mut from = vec![0u64; layout.slots()];
        if layout.encode(current, &mut from).is_err() {
            return;
        }
        let mut out = Vec::new();
        let width = layout.slots();
        self.report.compared += 1;
        if self.held.len() < self.bench {
            self.held.push(Held {
                current: Arc::clone(source),
                slots: from.clone(),
            });
        }
        match engine.successors(&from, &mut out) {
            Err(trap) => {
                let shown = layout
                    .decode(&from)
                    .map(|values| {
                        values
                            .iter()
                            .map(|v| v.ppr().unwrap_or_default().replace('\n', " "))
                            .collect::<Vec<_>>()
                            .join(" ; ")
                    })
                    .unwrap_or_default();
                note(&mut self.report, format!("trap: {trap} at {shown}"));
            }
            Ok(count) => {
                self.report.successors += count;
                if width == 0 {
                    if count != self.expected.len() {
                        note(
                            &mut self.report,
                            format!(
                                "successors differ: flat {count} interpreter {} on zero-slot state",
                                self.expected.len(),
                            ),
                        );
                    }
                    return;
                }
                let got: Vec<&[u64]> = out.chunks(width).collect();
                let same = got.len() == self.expected.len()
                    && got
                        .iter()
                        .zip(&self.expected)
                        .all(|(a, b)| *a == b.as_slice());
                if !same {
                    let at = got
                        .iter()
                        .zip(&self.expected)
                        .position(|(a, b)| *a != b.as_slice());
                    let show = |slots: &[u64]| {
                        layout
                            .decode(slots)
                            .map(|values| {
                                values
                                    .iter()
                                    .map(|v| v.ppr().unwrap_or_default().replace('\n', " "))
                                    .collect::<Vec<_>>()
                                    .join(" ; ")
                            })
                            .unwrap_or_default()
                    };
                    let first = at.map(|at| {
                        format!(
                            " flat [{}] interpreter [{}]",
                            show(got[at]),
                            show(&self.expected[at])
                        )
                    });
                    note(
                        &mut self.report,
                        format!(
                            "successors differ: flat {} interpreter {} first difference at {:?} from [{}]{}",
                            got.len(),
                            self.expected.len(),
                            at,
                            show(&from),
                            first.unwrap_or_default()
                        ),
                    );
                }
            }
        }
    }

    pub fn measure(&mut self, tool: &ToolInner, layout: &StateLayout) {
        let Some(engine) = self.engine.as_mut() else {
            return;
        };
        if self.bench == 0 {
            return;
        }
        let held = std::mem::take(&mut self.held);
        self.report.bench = Some(Box::new(measure(
            tool,
            engine.as_mut(),
            layout,
            &held,
            self.build_ns,
        )));
    }

    pub fn finish(self) -> Option<FlatReport> {
        self.enabled.then_some(self.report)
    }
}

fn note(report: &mut FlatReport, message: String) {
    if report.diffs.len() < 5 {
        report.diffs.push(message);
    }
}
