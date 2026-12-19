use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use tla_value::error::VResult;
use tla_value::{Fp64, Value};

use crate::state::{State, StateMut};
use crate::tool::fp_stats;

pub(crate) struct Frame {
    parent: Arc<StateMut>,
    parent_fp: Option<u64>,
    counted: Cell<u64>,
    reused: Cell<u64>,
}

impl Drop for Frame {
    fn drop(&mut self) {
        fp_stats::single_uses((self.counted.get() & !self.reused.get()).count_ones());
    }
}

thread_local! {
    static TOP: RefCell<Option<Rc<Frame>>> = const { RefCell::new(None) };
}

pub(crate) struct Pushed(Option<Rc<Frame>>);

impl Drop for Pushed {
    fn drop(&mut self) {
        let previous = self.0.take();
        TOP.with(|top| *top.borrow_mut() = previous);
        fp_stats::flush();
    }
}

pub(crate) fn push(state: &State) -> Option<Pushed> {
    let State::Mut(parent) = state else {
        return None;
    };
    let parent_fp = crate::modules::worker_state_fingerprint(Arc::as_ptr(parent) as usize);
    let stats = fp_stats::enabled();
    if stats {
        fp_stats::frame(parent_fp.is_some());
    } else if parent_fp.is_none() {
        return None;
    }
    let frame = Rc::new(Frame {
        parent: Arc::clone(parent),
        parent_fp,
        counted: Cell::new(0),
        reused: Cell::new(0),
    });
    Some(Pushed(TOP.with(|top| top.borrow_mut().replace(frame))))
}

pub(crate) fn top() -> Option<Rc<Frame>> {
    TOP.with(|top| top.borrow().clone())
}

pub(crate) fn quiet() -> bool {
    !fp_stats::enabled()
        && !crate::callstack::recording_threads()
        && !crate::coverage::enabled()
        && !tla_value::source::is_recording()
}

pub(crate) fn is_compound(value: &Value) -> bool {
    matches!(
        value,
        Value::Set(_) | Value::Tuple(_) | Value::Record(_) | Value::Fcn(_)
    )
}

pub(crate) fn is_guarded(value: &Value) -> bool {
    !matches!(
        value,
        Value::Bool(_)
            | Value::Int(_)
            | Value::Str(_)
            | Value::Model(_)
            | Value::Interval(_)
            | Value::Set(_)
            | Value::Tuple(_)
            | Value::Record(_)
            | Value::Fcn(_)
    )
}

fn shared(parent: &[Option<Value>], index: usize, slot: &Option<Value>) -> bool {
    match (parent.get(index), slot) {
        (Some(Some(old)), Some(new)) => old.same_object(new),
        _ => false,
    }
}

impl Frame {
    pub(crate) fn identical_fp(&self, state: &StateMut) -> Option<u64> {
        let fp = self.parent_fp?;
        let same = self.parent.with_values(|parent| {
            state.with_values(|slots| {
                parent.len() == slots.len()
                    && parent.iter().zip(slots).all(|pair| match pair {
                        (Some(old), Some(new)) => !is_guarded(new) && old.same_object(new),
                        _ => false,
                    })
            })
        });
        same.then_some(fp)
    }

    pub(crate) fn count_shape(&self, state: &StateMut) {
        self.parent.with_values(|parent| {
            state.with_values(|slots| {
                let mut same = 0u64;
                let mut guarded = 0u64;
                for (index, slot) in slots.iter().enumerate() {
                    if shared(parent, index, slot) {
                        same += 1;
                        guarded += u64::from(slot.as_ref().is_some_and(is_guarded));
                    }
                }
                let total = slots.len() as u64;
                let identical = same == total && parent.len() == slots.len();
                fp_stats::successor(identical, total, same, guarded);
            })
        });
    }

    pub(crate) fn measured_fold(&self, fp64: &Fp64, slots: &[Option<Value>]) -> VResult<u64> {
        fp_stats::identity_fold();
        self.parent.with_values(|parent| {
            let mut fp = fp64.new_fp();
            for (index, slot) in slots.iter().enumerate() {
                let before = tla_value::fp_bytes::read();
                fp = slot
                    .as_ref()
                    .unwrap_or(&Value::Null)
                    .fingerprint(fp64, fp)?;
                let bytes = tla_value::fp_bytes::read().wrapping_sub(before);
                let same = shared(parent, index, slot);
                let compound = slot.as_ref().is_some_and(is_compound);
                let bit = if index < 64 { 1u64 << index } else { 0 };
                let first_use = same && compound && self.counted.get() & bit == 0;
                if first_use {
                    self.counted.set(self.counted.get() | bit);
                } else if same && compound {
                    self.reused.set(self.reused.get() | bit);
                }
                fp_stats::slot(same, compound, first_use, bytes);
            }
            Ok(fp)
        })
    }
}
