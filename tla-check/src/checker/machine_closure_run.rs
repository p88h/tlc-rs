use tla_msg::{ec, sink};
use tla_value::error::VResult;

use super::liveness::Liveness;
use super::Checker;
use crate::liveness::machine_closure::MachineClosureResult;
use crate::replay::{self, Replayed};
use crate::report;

impl Checker {
    pub(super) fn run_machine_closure_check(&mut self) -> VResult<()> {
        if self
            .liveness
            .as_ref()
            .is_none_or(|live| !live.has_machine_closure())
        {
            return Ok(());
        }
        if tla_eval::modules::stop_requested() || !self.queue.is_empty() {
            let msg =
                "Machine closure check requires a complete state graph (search stopped early)."
                    .to_string();
            sink::print_error(ec::GENERAL, &[msg]);
            self.error_code = ec::GENERAL;
            return Ok(());
        }
        let Some(result) = self
            .liveness
            .as_ref()
            .and_then(Liveness::check_machine_closure)
        else {
            return Ok(());
        };
        tla_msg::telemetry::state().set_stage(tla_msg::telemetry::Stage::Liveness);
        match result {
            MachineClosureResult::Closed => Ok(()),
            MachineClosureResult::BudgetExceeded { visited, limit } => {
                let msg = format!(
                    "Machine closure check exceeded subset state budget ({visited} >= {limit})."
                );
                sink::print_error(ec::GENERAL, &[msg]);
                self.error_code = ec::GENERAL;
                Ok(())
            }
            MachineClosureResult::Violated(violation) => {
                super::telemetry_reg::record_temporal_violation("machine_closure");
                let msg = format!(
                    "Machine closure violated: reachable state has no fair continuation (reachable={}, fair_reachable={}).",
                    violation.reachable_count, violation.fair_reachable_count
                );
                sink::print_error(ec::GENERAL, &[msg]);
                sink::print_error(ec::TLC_TEMPORAL_PROPERTY_VIOLATED, &[]);
                sink::print_error(ec::TLC_COUNTER_EXAMPLE, &[]);
                self.print_machine_closure_witness(&violation.witness_path)?;
                self.error_code = ec::TLC_TEMPORAL_PROPERTY_VIOLATED;
                Ok(())
            }
        }
    }

    fn print_machine_closure_witness(&self, witness_path: &[u64]) -> VResult<()> {
        tla_eval::modules::with_saved_random(|| {
            tla_eval::modules::set_random_worker(true);
            tla_eval::modules::set_current_state(None);
            tla_eval::modules::reset_random();
            let mut previous: Option<Replayed> = None;
            for (index, &fingerprint) in witness_path.iter().enumerate() {
                let number = index as u64 + 1;
                let replayed = if index == 0 {
                    replay::initial_by_fingerprint(&self.tool, fingerprint)?
                } else {
                    match &previous {
                        Some(prev) => replay::next_by_fingerprint(
                            &self.tool,
                            fingerprint,
                            &prev.state,
                            index as u32,
                        )?,
                        None => None,
                    }
                };
                match replayed {
                    Some(step) => {
                        let text = self.tool.state_text_using(&step.state, self.use_view)?;
                        let fp = if step.state.all_assigned() {
                            self.tool.state_fingerprint(&step.state)?
                        } else {
                            u64::MAX
                        };
                        report::state(number, &step.info, &text, fp);
                        previous = Some(step);
                    }
                    None => {
                        report::state(
                            number,
                            "<State>",
                            &format!("/\\ fp = {fingerprint}"),
                            fingerprint,
                        );
                        previous = None;
                    }
                }
            }
            Ok(())
        })
    }
}
