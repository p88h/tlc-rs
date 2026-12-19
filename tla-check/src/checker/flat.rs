use std::sync::Arc;

use tla_eval::state::{State, StateMut};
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

    fn flat_run(&mut self, plan: &mut FlatPlan) -> VResult<bool> {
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

    fn flat_in_model(&mut self, plan: &mut FlatPlan, count: usize, slots: usize) -> bool {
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

    fn flat_successor(&mut self, plan: &mut FlatPlan, index: usize, slots: usize) -> VResult<()> {
        plan.scratch.clear();
        plan.scratch
            .extend_from_slice(&plan.out[index * slots..(index + 1) * slots]);
        if !plan.model[index] {
            self.checker.publish();
            return if self.flat_invariants_fail(plan)? {
                Err(ValueError::stop())
            } else {
                Ok(())
            };
        }
        let fingerprint = plan
            .layout
            .fingerprint(&self.checker.tool.fp64, &plan.scratch)
            .unwrap_or_else(|error| panic!("the flat engine produced a bad state: {error}"));
        if self.checker.fps.put(fingerprint) {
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

    fn real_entry(&self, plan: &FlatPlan) -> Entry {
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
