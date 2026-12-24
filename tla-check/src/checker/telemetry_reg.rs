use tla_eval::lock::lock;
use tla_eval::tool::ToolInner;
use tla_msg::ec;
use tla_msg::telemetry;
use tla_msg::telemetry_entities::EntityKind;

pub(crate) fn register_spec_entities(
    tool: &ToolInner,
    check_deadlock: bool,
    check_machine_closure: bool,
    include_implied_inits: bool,
) {
    let tel = telemetry::state();
    let spec = lock(&tool.spec);
    for (_, name) in &spec.invariants {
        tel.register_entity(EntityKind::Invariant, name);
    }
    for (_, name) in &spec.implied_actions {
        tel.register_entity(EntityKind::ActionProperty, name);
    }
    if include_implied_inits {
        for (_, name) in &spec.implied_inits {
            tel.register_entity(EntityKind::Invariant, name);
        }
    }
    for (_, name) in &spec.implied_temporals {
        tel.register_entity(EntityKind::Temporal, name);
    }
    drop(spec);
    if check_deadlock {
        tel.register_entity(EntityKind::Deadlock, "deadlock");
    }
    if check_machine_closure {
        tel.register_entity(EntityKind::Temporal, "machine_closure");
    }
}

pub(super) fn record_set_err(code: i32, parameter: Option<&str>, level: Option<u32>) {
    let tel = telemetry::state();
    if code == ec::TLC_DEADLOCK_REACHED {
        tel.record_entity_violation(EntityKind::Deadlock, "deadlock", level);
    } else if code == ec::TLC_INVARIANT_VIOLATED_INITIAL
        || code == ec::TLC_INVARIANT_VIOLATED_BEHAVIOR
        || code == ec::TLC_PROPERTY_VIOLATED_INITIAL
    {
        let name = parameter.unwrap_or("invariant");
        tel.record_entity_violation(EntityKind::Invariant, name, level);
    } else if code == ec::TLC_ACTION_PROPERTY_VIOLATED_BEHAVIOR {
        let name = parameter.unwrap_or("action_property");
        tel.record_entity_violation(EntityKind::ActionProperty, name, level);
    }
}

pub(super) fn record_eval_failed(code: i32, name: &str, level: Option<u32>) {
    let kind = if code == ec::TLC_INVARIANT_EVALUATION_FAILED {
        EntityKind::Invariant
    } else if code == ec::TLC_ACTION_PROPERTY_EVALUATION_FAILED {
        EntityKind::ActionProperty
    } else {
        EntityKind::Eval
    };
    telemetry::state().record_entity_eval_error(kind, name, level);
}

pub(super) fn record_next_failed(level: Option<u32>) {
    telemetry::state().record_entity_eval_error(EntityKind::Eval, "next", level);
}

pub(crate) fn record_init_failed() {
    telemetry::state().record_entity_eval_error(EntityKind::Eval, "init", Some(1));
}

pub(super) fn record_temporal_violation(name: &str) {
    telemetry::state().record_entity_violation(EntityKind::Temporal, name, None);
}

pub(crate) fn record_temporal_property_violation(tool: &ToolInner) {
    let spec = lock(&tool.spec);
    let name = if spec.implied_temporals.len() == 1 {
        spec.implied_temporals[0].1.clone()
    } else {
        "temporal".to_string()
    };
    drop(spec);
    telemetry::state().record_entity_violation(EntityKind::Temporal, &name, None);
}
