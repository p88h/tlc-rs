use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum EntityKind {
    Invariant,
    ActionProperty,
    Temporal,
    Deadlock,
    Eval,
}

impl EntityKind {
    pub fn as_str(self) -> &'static str {
        match self {
            EntityKind::Invariant => "invariant",
            EntityKind::ActionProperty => "action_property",
            EntityKind::Temporal => "temporal",
            EntityKind::Deadlock => "deadlock",
            EntityKind::Eval => "eval",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EntityCounter {
    pub failures: u64,
    pub eval_errors: u64,
    pub first_level: Option<u32>,
    pub last_level: Option<u32>,
}

impl EntityCounter {
    pub fn status(&self) -> &'static str {
        if self.failures > 0 {
            "violated"
        } else if self.eval_errors > 0 {
            "eval_error"
        } else {
            "ok"
        }
    }

    fn note_level(&mut self, level: Option<u32>) {
        if let Some(lvl) = level {
            if self.first_level.is_none() {
                self.first_level = Some(lvl);
            }
            self.last_level = Some(lvl);
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EntitySnapshot {
    pub total_entities: usize,
    pub total_failures: u64,
    pub total_eval_errors: u64,
    pub entries: Vec<(EntityKind, String, EntityCounter)>,
}

#[derive(Debug, Default)]
pub struct EntityTable {
    map: BTreeMap<(EntityKind, String), EntityCounter>,
}

impl EntityTable {
    pub const fn new() -> Self {
        Self {
            map: BTreeMap::new(),
        }
    }

    pub fn clear(&mut self) {
        self.map.clear();
    }

    pub fn register(&mut self, kind: EntityKind, name: &str) {
        let key = (kind, name.to_string());
        self.map.entry(key).or_default();
    }

    pub fn record_violation(&mut self, kind: EntityKind, name: &str, level: Option<u32>) {
        let key = (kind, name.to_string());
        let entry = self.map.entry(key).or_default();
        entry.failures = entry.failures.saturating_add(1);
        entry.note_level(level);
    }

    pub fn record_eval_error(&mut self, kind: EntityKind, name: &str, level: Option<u32>) {
        let key = (kind, name.to_string());
        let entry = self.map.entry(key).or_default();
        entry.eval_errors = entry.eval_errors.saturating_add(1);
        entry.note_level(level);
    }

    pub fn snapshot(&self, total_failures: u64, total_eval_errors: u64) -> EntitySnapshot {
        let entries = self
            .map
            .iter()
            .map(|((kind, name), counter)| (*kind, name.clone(), *counter))
            .collect();
        EntitySnapshot {
            total_entities: self.map.len(),
            total_failures,
            total_eval_errors,
            entries,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entity_table_retains_all_declared_entities_without_cap() {
        let mut table = EntityTable::new();
        for i in 0..512 {
            table.register(EntityKind::Invariant, &format!("Inv{i:03}"));
        }
        table.record_violation(EntityKind::Invariant, "Inv511", Some(4));
        table.record_violation(EntityKind::Invariant, "Inv511", Some(7));
        table.record_eval_error(EntityKind::Eval, "next", Some(2));
        let snap = table.snapshot(2, 1);
        assert_eq!(snap.total_entities, 513);
        let inv511 = snap
            .entries
            .iter()
            .find(|(_, name, _)| name == "Inv511")
            .expect("Inv511 retained");
        assert_eq!(inv511.2.status(), "violated");
        assert_eq!(inv511.2.failures, 2);
        assert_eq!(inv511.2.first_level, Some(4));
        assert_eq!(inv511.2.last_level, Some(7));
        let inv0 = snap
            .entries
            .iter()
            .find(|(_, name, _)| name == "Inv000")
            .expect("Inv000 retained");
        assert_eq!(inv0.2.status(), "ok");
    }
}
