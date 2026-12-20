use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

use tla_value::Value;

use crate::lock::{lock, Spin};
use crate::opcode::eval_control;
use crate::state::State;
use crate::state_copy::StateCopy;

const IGNORED_CONTROL: i32 = eval_control::KEEP_LAZY | eval_control::INIT;

#[derive(Debug)]
struct LazyKey {
    s0: Option<StateCopy>,
    s1: Option<StateCopy>,
    control: i32,
}

#[derive(Debug)]
struct LazyEntry {
    value: Value,
    key: LazyKey,
}

#[derive(Debug, Default)]
pub(crate) struct LazyCache {
    first: OnceLock<LazyEntry>,
    replaced: AtomicBool,
    latest: Spin<Option<Arc<LazyEntry>>>,
}

#[inline]
pub(crate) fn same_control(control: i32, kept: i32) -> bool {
    ((control ^ kept) & !IGNORED_CONTROL) == 0
}

#[inline]
fn agrees(state: Option<&State>, kept: &Option<StateCopy>) -> bool {
    match kept {
        None => true,
        Some(kept) => kept.agrees(state),
    }
}

impl LazyKey {
    #[inline]
    fn matches(&self, s0: &State, s1: Option<&State>, control: i32) -> bool {
        same_control(control, self.control) && agrees(Some(s0), &self.s0) && agrees(s1, &self.s1)
    }
}

impl LazyCache {
    pub(crate) fn has_value(&self) -> bool {
        self.first.get().is_some()
    }

    #[inline]
    pub(crate) fn lend(&self, s0: &State, s1: Option<&State>, control: i32) -> Option<&Value> {
        if self.replaced.load(Ordering::Acquire) {
            return None;
        }
        let entry = self.first.get()?;
        entry.key.matches(s0, s1, control).then_some(&entry.value)
    }

    #[inline]
    pub(crate) fn get(&self, s0: &State, s1: Option<&State>, control: i32) -> Option<Value> {
        if !self.replaced.load(Ordering::Acquire) {
            let entry = self.first.get()?;
            return entry
                .key
                .matches(s0, s1, control)
                .then(|| entry.value.clone());
        }
        let entry = lock(&self.latest).clone()?;
        entry
            .key
            .matches(s0, s1, control)
            .then(|| entry.value.clone())
    }

    pub(crate) fn store(&self, value: Value, s0: &State, s1: Option<&State>, control: i32) {
        let entry = LazyEntry {
            value,
            key: LazyKey {
                s0: StateCopy::of(s0),
                s1: s1.and_then(StateCopy::of),
                control,
            },
        };
        if let Err(entry) = self.first.set(entry) {
            *lock(&self.latest) = Some(Arc::new(entry));
            self.replaced.store(true, Ordering::Release);
        }
    }

    pub(crate) fn value(&self) -> Option<Value> {
        if self.replaced.load(Ordering::Acquire) {
            return lock(&self.latest).as_ref().map(|entry| entry.value.clone());
        }
        self.first.get().map(|entry| entry.value.clone())
    }
}
