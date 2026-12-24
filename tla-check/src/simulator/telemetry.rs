use std::sync::Arc;

use tla_eval::tool::Tool;
use tla_msg::telemetry::{self, Stage};
use tla_msg::telemetry_entities::EntityKind;
use tla_value::error::ErrorClass;

use crate::checker::telemetry_reg;
use crate::simulator::trace::{Failure, Occurrence};

pub(super) fn set_init_stage() {
    telemetry::state().set_stage(Stage::Init);
}

pub(super) fn set_simulate_stage() {
    telemetry::state().set_stage(Stage::Simulate);
}

pub(super) fn register_entities(tool: &Tool, check_deadlock: bool) {
    telemetry_reg::register_spec_entities(tool, check_deadlock, false, false);
}

pub(super) fn publish_progress(generated: u64, front_level: u32, max_level: u32) {
    telemetry::state().publish(generated, 0, 0, front_level, max_level, 1, 1);
}

pub(super) fn record_init_failed() {
    telemetry_reg::record_init_failed();
}

pub(super) fn record_init_invariant_violation(name: &str) {
    telemetry::state().record_entity_violation(EntityKind::Invariant, name, Some(1));
}

pub(super) fn record_init_invariant_eval_error(name: &str) {
    telemetry::state().record_entity_eval_error(EntityKind::Invariant, name, Some(1));
}

pub(super) fn record_occurrence(tool: &Tool, occurrence: &Occurrence) -> Option<u32> {
    let tel = telemetry::state();
    let trace_len = u32::try_from(occurrence.trace.len()).unwrap_or(u32::MAX);
    let next_level = trace_len.saturating_add(1);
    match &occurrence.failure {
        Failure::Deadlock => {
            let level = trace_len.max(1);
            tel.record_entity_violation(EntityKind::Deadlock, "deadlock", Some(level));
            Some(level)
        }
        Failure::NotSpecified => {
            tel.record_entity_eval_error(EntityKind::Eval, "next", Some(next_level));
            Some(next_level)
        }
        Failure::Invariant(name) => {
            tel.record_entity_violation(EntityKind::Invariant, name, Some(next_level));
            Some(next_level)
        }
        Failure::InvariantEval(name, _) => {
            tel.record_entity_eval_error(EntityKind::Invariant, name, Some(next_level));
            Some(next_level)
        }
        Failure::ActionProperty(name) => {
            tel.record_entity_violation(EntityKind::ActionProperty, name, Some(next_level));
            Some(next_level)
        }
        Failure::ActionPropertyEval(name, _) => {
            tel.record_entity_eval_error(EntityKind::ActionProperty, name, Some(next_level));
            Some(next_level)
        }
        Failure::Temporal(_) => {
            telemetry_reg::record_temporal_property_violation(tool);
            None
        }
        Failure::Runtime(error) if error.class == ErrorClass::LimitReached => None,
        Failure::Runtime(_) => {
            if occurrence.trace.is_empty() {
                tel.record_entity_eval_error(EntityKind::Eval, "init", Some(1));
                Some(1)
            } else {
                let is_current = occurrence
                    .trace
                    .last()
                    .is_some_and(|last| Arc::ptr_eq(last, &occurrence.state));
                let level = if is_current { trace_len } else { next_level };
                tel.record_entity_eval_error(EntityKind::Eval, "next", Some(level));
                Some(level)
            }
        }
        Failure::TraceFile { .. } | Failure::TraceWrite { .. } => {
            tel.record_entity_eval_error(EntityKind::Eval, "trace_file", None);
            None
        }
    }
}
