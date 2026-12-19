use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use tla_value::error::VResult;
use tla_value::{Fp64, Value};

use crate::state::{State, StateMut};
use crate::tool::fp_stats;

#[derive(Default)]
struct SlotUses {
    counted: Vec<u64>,
    reused: Vec<u64>,
}

impl SlotUses {
    fn note(&mut self, index: usize) -> bool {
        let (word, bit) = (index / 64, 1u64 << (index % 64));
        if self.counted.len() <= word {
            self.counted.resize(word + 1, 0);
            self.reused.resize(word + 1, 0);
        }
        let first = self.counted[word] & bit == 0;
        if first {
            self.counted[word] |= bit;
        } else {
            self.reused[word] |= bit;
        }
        first
    }

    fn single(&self) -> u32 {
        let words = self.counted.iter().zip(&self.reused);
        words
            .map(|(counted, reused)| (counted & !reused).count_ones())
            .sum()
    }
}

#[derive(Default)]
pub(crate) struct Shape {
    pub(crate) reusable: bool,
    pub(crate) identical: bool,
    pub(crate) slots: u64,
    pub(crate) shared: u64,
    pub(crate) guarded: u64,
}

pub(crate) struct Frame {
    parent: Arc<StateMut>,
    parent_fp: Option<u64>,
    uses: RefCell<SlotUses>,
}

impl Drop for Frame {
    fn drop(&mut self) {
        if fp_stats::enabled() {
            fp_stats::single_uses(self.uses.get_mut().single());
        }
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
        if fp_stats::enabled() {
            fp_stats::flush();
        }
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
        uses: RefCell::default(),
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

    pub(crate) fn shape(&self, state: &StateMut) -> Shape {
        let mut shape = self.parent.with_values(|parent| {
            state.with_values(|slots| {
                let mut shape = Shape {
                    slots: slots.len() as u64,
                    ..Shape::default()
                };
                for (index, slot) in slots.iter().enumerate() {
                    if shared(parent, index, slot) {
                        shape.shared += 1;
                        shape.guarded += u64::from(slot.as_ref().is_some_and(is_guarded));
                    }
                }
                shape.identical = shape.shared == shape.slots && parent.len() == slots.len();
                shape
            })
        });
        shape.reusable = self.identical_fp(state).is_some();
        shape
    }

    pub(crate) fn count_shape(&self, state: &StateMut) {
        let shape = self.shape(state);
        fp_stats::successor(
            shape.reusable,
            shape.identical,
            shape.slots,
            shape.shared,
            shape.guarded,
        );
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
                let first_use = same && compound && self.uses.borrow_mut().note(index);
                fp_stats::slot(same, compound, first_use, bytes);
            }
            Ok(fp)
        })
    }
}

#[cfg(test)]
impl Frame {
    pub(crate) fn single_uses(&self) -> u32 {
        self.uses.borrow().single()
    }
}
