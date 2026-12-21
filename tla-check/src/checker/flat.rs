use std::sync::Arc;

use tla_eval::state::{State, StateMut};
use tla_msg::sink;
use tla_value::error::VResult;
use tla_value::ValueError;

use super::flat_plan::FlatPlan;
use super::worker::NextAdapter;
use super::Entry;

impl NextAdapter<'_> {
    pub(super) fn flat_step(&mut self) -> VResult<bool> {
        let Some(mut plan) = self.checker.flat.take() else {
            return Ok(false);
        };
        let result = self.flat_run(&mut plan);
        self.checker.flat = Some(plan);
        result
    }

    pub(super) fn metal_hang(&self, limit_ms: u64) -> VResult<bool> {
        sink::eprintln(&format!(
            "Error: tlc-rs stopped: a Metal expand level did not finish within {limit_ms} ms."
        ));
        tla_msg::limits::state().trip(
            tla_msg::limits::Kind::Time,
            limit_ms.div_ceil(1000).max(1),
            limit_ms.div_ceil(1000).max(1),
        );
        Err(ValueError::limit())
    }

    fn flat_run(&mut self, plan: &mut FlatPlan) -> VResult<bool> {
        plan.successor_fp.clear();
        plan.successor_new.clear();
        let slots = plan.layout.slots();
        let Some(count) = self.flat_successors(plan, slots) else {
            plan.report.interpreted_states += 1;
            return Ok(false);
        };
        if !self.flat_in_model(plan, count, slots) {
            plan.report.trapped += 1;
            return Ok(false);
        }
        plan.report.flat_states += 1;
        for index in 0..count {
            if index & 63 == 0 && tla_msg::limits::stopped() {
                return Err(ValueError::limit());
            }
            self.checker.generated += 1;
            self.guard(|this| this.flat_successor(plan, index, slots))?;
        }
        Ok(true)
    }

    fn flat_successors(&mut self, plan: &mut FlatPlan, slots: usize) -> Option<usize> {
        if !plan.row_live {
            let mut values = Vec::with_capacity(slots);
            for value in self.current.state.values() {
                values.push(value?);
            }
            plan.row.resize(slots, 0);
            if plan.layout.encode(&values, &mut plan.row).is_err() {
                plan.report.outside_layout += 1;
                return None;
            }
        }
        plan.out.clear();
        match plan.engine.successors(&plan.row, &mut plan.out) {
            Ok(count) => {
                assert!(
                    plan.out.len() == count * slots,
                    "the flat engine returned a successor buffer of the wrong size"
                );
                Some(count)
            }
            Err(_) => {
                plan.report.trapped += 1;
                None
            }
        }
    }

    pub(super) fn flat_in_model(
        &mut self,
        plan: &mut FlatPlan,
        count: usize,
        slots: usize,
    ) -> bool {
        plan.model.clear();
        let base = self.checker.invariants.len();
        for index in 0..count {
            let row = &plan.out[index * slots..(index + 1) * slots];
            let mut inside = true;
            for constraint in 0..plan.constraints {
                match plan.engine.holds(base + constraint, row) {
                    Ok(true) => {}
                    Ok(false) => {
                        inside = false;
                        break;
                    }
                    Err(_) => return false,
                }
            }
            plan.model.push(inside);
        }
        true
    }

    pub(super) fn flat_successor(
        &mut self,
        plan: &mut FlatPlan,
        index: usize,
        slots: usize,
    ) -> VResult<()> {
        plan.scratch.clear();
        plan.scratch
            .extend_from_slice(&plan.out[index * slots..(index + 1) * slots]);
        if plan.constraints > 0 && !plan.model[index] {
            self.checker.publish();
            return if self.flat_invariants_fail(plan)? {
                Err(ValueError::stop())
            } else {
                Ok(())
            };
        }
        let fingerprint = if index < plan.successor_fp.len() {
            plan.successor_fp[index]
        } else {
            match plan.fingerprint(&self.checker.tool.fp64, &plan.scratch) {
                Ok(fp) => fp,
                Err(tla_layout::LayoutError::Value(msg)) => return Err(ValueError::fail(msg)),
                Err(error) => panic!("the flat engine produced a bad state: {error}"),
            }
        };
        if plan.engine.owns_visited()
            && index < plan.successor_new.len()
            && !plan.successor_new[index]
        {
            return Ok(());
        }
        let seen = self.checker.fps.put(fingerprint);
        if self.checker.liveness.is_some() {
            let values = plan
                .layout
                .decode(&plan.scratch)
                .unwrap_or_else(|error| panic!("the flat engine produced a bad state: {error}"));
            self.successors
                .push((Arc::new(StateMut::from_values(values)), fingerprint));
        }
        if seen {
            self.checker.publish();
            return Ok(());
        }
        let parent = self.current.loc;
        let location = self.checker.trace.write_successor(parent, fingerprint);
        let level = self.checker.trace.level(location);
        self.checker.run_max_level = self.checker.run_max_level.max(level);
        self.checker.unseen_successors += 1;
        if self.flat_invariants_fail(plan)? {
            return Err(ValueError::stop());
        }
        let record = self.checker.trace.record(location);
        self.checker
            .queue
            .enqueue_slots(location, record.fingerprint, record.level, &plan.scratch);
        self.checker.publish();
        Ok(())
    }

    fn flat_invariants_fail(&mut self, plan: &mut FlatPlan) -> VResult<bool> {
        let mut violated = false;
        let mut doubtful = false;
        for index in 0..self.checker.invariants.len() {
            match plan.engine.holds(index, &plan.scratch) {
                Ok(true) => {}
                Ok(false) => {
                    violated = true;
                    break;
                }
                Err(_) => {
                    plan.report.trapped += 1;
                    doubtful = true;
                    break;
                }
            }
        }
        if !violated && !doubtful {
            return Ok(false);
        }
        let values = plan
            .layout
            .decode(&plan.scratch)
            .unwrap_or_else(|error| panic!("the flat engine produced a bad state: {error}"));
        let successor = Arc::new(StateMut::from_values(values));
        let entry = self.real_entry(plan);
        self.checker.publish();
        let view = State::Mut(Arc::clone(&successor));
        let found = self.check_invariants(&entry, &successor, &view)?;
        if violated && !found {
            panic!("the flat engine reports a violated invariant that the interpreter accepts");
        }
        Ok(found)
    }

    pub(super) fn real_entry(&self, plan: &FlatPlan) -> Entry {
        let mut entry = self.current.clone();
        if plan.row_live {
            let values = plan
                .layout
                .decode(&plan.row)
                .unwrap_or_else(|error| panic!("the flat queue holds a bad row: {error}"));
            entry.state = Arc::new(StateMut::from_values(values));
        }
        entry
    }
}
