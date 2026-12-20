use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use tla_eval::state::{State, StateMut};
use tla_flat::{Compiled, Engine, Reference};
use tla_layout::{LayoutError, StateLayout, SymmetryPlan};
use tla_value::error::VResult;
use tla_value::{Fp64, ValueError};

use super::{Adapter, EvalStage};
use crate::checker::flat_plan::FlatPlan;
use crate::checker::Entry;
use crate::engine::EngineFactory;

#[derive(Default)]
pub(in crate::checker) struct FlatCounters {
    pub flat: AtomicU64,
    pub interpreted: AtomicU64,
    pub outside: AtomicU64,
    pub trapped: AtomicU64,
}

pub(in crate::checker) struct FlatShared {
    layout: StateLayout,
    symmetry: Option<Arc<SymmetryPlan>>,
    compiled: Compiled,
    factory: Option<EngineFactory>,
    constraints: usize,
    counters: Arc<FlatCounters>,
}

impl FlatShared {
    pub(in crate::checker) fn new(plan: &FlatPlan, counters: Arc<FlatCounters>) -> FlatShared {
        FlatShared {
            layout: plan.layout.clone(),
            symmetry: plan.symmetry.clone(),
            compiled: plan.compiled.clone(),
            factory: plan.factory,
            constraints: plan.constraints,
            counters,
        }
    }
}

pub(in crate::checker) struct FlatWorker {
    layout: StateLayout,
    symmetry: Option<Arc<SymmetryPlan>>,
    engine: Box<dyn Engine>,
    counters: Arc<FlatCounters>,
    constraints: usize,
    invariants: usize,
    row: Vec<u64>,
    out: Vec<u64>,
    scratch: Vec<u64>,
    model: Vec<bool>,
    flat: u64,
    interpreted: u64,
    outside: u64,
    trapped: u64,
}

impl FlatWorker {
    pub(in crate::checker) fn new(shared: &FlatShared, invariants: usize) -> FlatWorker {
        let engine = match shared.factory {
            Some(factory) => factory(shared.compiled.clone())
                .unwrap_or_else(|reason| panic!("the flat engine failed to start: {reason}")),
            None => Box::new(Reference::new(shared.compiled.clone())) as Box<dyn Engine>,
        };
        let slots = shared.layout.slots();
        FlatWorker {
            layout: shared.layout.clone(),
            symmetry: shared.symmetry.clone(),
            engine,
            counters: Arc::clone(&shared.counters),
            constraints: shared.constraints,
            invariants,
            row: vec![0; slots],
            out: Vec::new(),
            scratch: vec![0; slots],
            model: Vec::new(),
            flat: 0,
            interpreted: 0,
            outside: 0,
            trapped: 0,
        }
    }

    pub(in crate::checker) fn flush(&self) {
        self.counters.flat.fetch_add(self.flat, Ordering::Relaxed);
        self.counters
            .interpreted
            .fetch_add(self.interpreted, Ordering::Relaxed);
        self.counters
            .outside
            .fetch_add(self.outside, Ordering::Relaxed);
        self.counters
            .trapped
            .fetch_add(self.trapped, Ordering::Relaxed);
    }

    pub(super) fn prepare(&mut self, entry: &Entry) -> Option<usize> {
        let slots = self.layout.slots();
        let mut values = Vec::with_capacity(slots);
        for value in entry.state.values() {
            values.push(value?);
        }
        if self.layout.encode(&values, &mut self.row).is_err() {
            self.outside += 1;
            self.interpreted += 1;
            return None;
        }
        self.out.clear();
        let count = match self.engine.successors(&self.row, &mut self.out) {
            Ok(count) => count,
            Err(_) => {
                self.trapped += 1;
                self.interpreted += 1;
                return None;
            }
        };
        assert!(
            self.out.len() == count * slots,
            "the flat engine returned a successor buffer of the wrong size"
        );
        if !self.in_model(count, slots) {
            self.trapped += 1;
            self.interpreted += 1;
            return None;
        }
        self.flat += 1;
        Some(count)
    }

    fn in_model(&mut self, count: usize, slots: usize) -> bool {
        self.model.clear();
        for index in 0..count {
            let row = &self.out[index * slots..(index + 1) * slots];
            let mut inside = true;
            for constraint in 0..self.constraints {
                match self.engine.holds(self.invariants + constraint, row) {
                    Ok(true) => {}
                    Ok(false) => {
                        inside = false;
                        break;
                    }
                    Err(_) => return false,
                }
            }
            self.model.push(inside);
        }
        true
    }

    fn decode(&self) -> Arc<StateMut> {
        let values = self
            .layout
            .decode(&self.scratch)
            .unwrap_or_else(|error| panic!("the flat engine produced a bad state: {error}"));
        Arc::new(StateMut::from_values(values))
    }

    fn fingerprint(&self, fp64: &Fp64, row: &[u64]) -> Result<u64, LayoutError> {
        match &self.symmetry {
            Some(symmetry) => symmetry.fingerprint(&self.layout, fp64, row),
            None => self.layout.fingerprint(fp64, row),
        }
    }

    fn invariants_fail(&mut self) -> (bool, bool) {
        for index in 0..self.invariants {
            match self.engine.holds(index, &self.scratch) {
                Ok(true) => {}
                Ok(false) => return (true, false),
                Err(_) => {
                    self.trapped += 1;
                    return (false, true);
                }
            }
        }
        (false, false)
    }
}

pub(super) fn successors(
    worker: &mut FlatWorker,
    adapter: &mut Adapter<'_>,
    count: usize,
) -> VResult<()> {
    let slots = worker.layout.slots();
    for index in 0..count {
        if index & 63 == 0 && tla_msg::limits::stopped() {
            return Err(ValueError::limit());
        }
        adapter.added += 1;
        adapter.stage = EvalStage::Next;
        worker.scratch.clear();
        worker
            .scratch
            .extend_from_slice(&worker.out[index * slots..(index + 1) * slots]);
        let inside = worker.model[index];
        let res = successor(worker, adapter, inside);
        adapter.settle(res)?;
    }
    Ok(())
}

fn successor(worker: &mut FlatWorker, adapter: &mut Adapter<'_>, inside: bool) -> VResult<()> {
    let mut unseen = true;
    let mut decoded: Option<Arc<StateMut>> = None;
    if inside {
        let fingerprint = match worker.fingerprint(&adapter.tool.fp64, &worker.scratch) {
            Ok(fp) => fp,
            Err(LayoutError::Value(msg)) => return Err(ValueError::fail(msg)),
            Err(error) => panic!("the flat engine produced a bad state: {error}"),
        };
        let seen = adapter.shared.put(fingerprint);
        if !seen {
            let next_level = adapter.current.level.saturating_add(1);
            if adapter.unseen == 0 && next_level > adapter.shared.max_level.load(Ordering::Relaxed)
            {
                adapter
                    .shared
                    .max_level
                    .fetch_max(next_level, Ordering::Relaxed);
            }
            adapter.unseen += 1;
            let state = worker.decode();
            adapter.pending.push(Entry {
                state: Arc::clone(&state),
                loc: adapter.current.loc,
                fingerprint,
                level: next_level,
            });
            decoded = Some(state);
        }
        unseen = !seen;
    }
    if unseen {
        let (violated, doubtful) = worker.invariants_fail();
        if violated || doubtful {
            let pushed = inside && unseen;
            let state = decoded.unwrap_or_else(|| worker.decode());
            adapter.last_succ = Some(State::Mut(state));
            let found = adapter.check_invariants(pushed)?;
            if found {
                if pushed {
                    adapter.drop_last_pending = true;
                }
                return Err(ValueError::stop());
            }
            assert!(
                !violated,
                "the flat engine reports a violated invariant that the interpreter accepts"
            );
        }
    }
    adapter.last_succ = None;
    Ok(())
}
