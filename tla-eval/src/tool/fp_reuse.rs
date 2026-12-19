use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use tla_value::error::VResult;
use tla_value::{Fp64, Fp64Term, Value};

use crate::state::{State, StateMut};
use crate::tool::fp_stats;

pub(crate) const MIN_TERM_LEN: u64 = 64;
const HINT_FRAMES: u32 = 256;

#[derive(Clone, Copy)]
enum Cached {
    Unknown,
    Plain,
    Term(Fp64Term),
}

pub(crate) struct Frame {
    parent: Option<Arc<StateMut>>,
    parent_fp: Option<u64>,
    terms: RefCell<Vec<Cached>>,
    small: Cell<u64>,
    seen: Cell<u64>,
    counted: Cell<u64>,
    reused: Cell<u64>,
}

impl Frame {
    fn retire(&mut self) {
        fp_stats::single_uses((self.counted.get() & !self.reused.get()).count_ones());
        let (small, seen) = (self.small.get(), self.seen.get());
        HINTS.with(|hints| hints.set((hints.get().0, small, seen)));
        self.terms.get_mut().clear();
        self.parent = None;
    }

    fn with_parent<R>(&self, read: impl FnOnce(&[Option<Value>]) -> R) -> R {
        match &self.parent {
            Some(parent) => parent.with_values(read),
            None => read(&[]),
        }
    }

    fn parent_len(&self) -> usize {
        self.with_parent(<[Option<Value>]>::len)
    }

    fn reset(&mut self, parent: &Arc<StateMut>, parent_fp: Option<u64>) {
        self.parent = Some(Arc::clone(parent));
        self.parent_fp = parent_fp;
        let (small, seen) = hinted_slots();
        self.small.set(small);
        self.seen.set(seen);
        self.counted.set(0);
        self.reused.set(0);
    }
}

thread_local! {
    static TOP: RefCell<Option<Rc<Frame>>> = const { RefCell::new(None) };
    static SPARE: RefCell<Option<Rc<Frame>>> = const { RefCell::new(None) };
    static HINTS: Cell<(u32, u64, u64)> = const { Cell::new((0, 0, 0)) };
}

pub(crate) struct Pushed(Option<Rc<Frame>>);

impl Drop for Pushed {
    fn drop(&mut self) {
        let previous = self.0.take();
        let current = TOP.with(|top| std::mem::replace(&mut *top.borrow_mut(), previous));
        if let Some(mut current) = current {
            if let Some(frame) = Rc::get_mut(&mut current) {
                frame.retire();
                SPARE.with(|spare| *spare.borrow_mut() = Some(current));
            }
        }
        fp_stats::flush();
    }
}

pub(crate) fn push(state: &State) -> Option<Pushed> {
    let State::Mut(parent) = state else {
        return None;
    };
    let parent_fp = crate::modules::worker_state_fingerprint(Arc::as_ptr(parent) as usize);
    if fp_stats::enabled() {
        fp_stats::frame(parent_fp.is_some());
    }
    let mut spare = SPARE.with(|spare| spare.borrow_mut().take());
    let reused = spare.as_mut().and_then(Rc::get_mut).map(|frame| {
        frame.reset(parent, parent_fp);
    });
    let frame = match (spare, reused) {
        (Some(frame), Some(())) => frame,
        _ => {
            let mut frame = Frame {
                parent: None,
                parent_fp: None,
                terms: RefCell::new(Vec::new()),
                small: Cell::new(0),
                seen: Cell::new(0),
                counted: Cell::new(0),
                reused: Cell::new(0),
            };
            frame.reset(parent, parent_fp);
            Rc::new(frame)
        }
    };
    Some(Pushed(TOP.with(|top| top.borrow_mut().replace(frame))))
}

fn hinted_slots() -> (u64, u64) {
    HINTS.with(|hints| {
        let (age, small, seen) = hints.get();
        let next = if age >= HINT_FRAMES {
            (0, 0, 0)
        } else {
            (age + 1, small, seen)
        };
        hints.set(next);
        (next.1, next.2)
    })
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

fn bit(index: usize) -> u64 {
    if index < 64 {
        1 << index
    } else {
        0
    }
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
        let same = self.with_parent(|parent| {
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

    pub(crate) fn useful(&self) -> bool {
        let seen = self.seen.get();
        seen == 0 || seen & !self.small.get() != 0
    }

    pub(crate) fn fold(&self, fp64: &Fp64, slots: &[Option<Value>]) -> VResult<u64> {
        self.with_parent(|parent| {
            let mut fp = fp64.new_fp();
            for (index, slot) in slots.iter().enumerate() {
                fp = match slot {
                    Some(value)
                        if self.small.get() & bit(index) == 0
                            && is_compound(value)
                            && shared(parent, index, slot) =>
                    {
                        self.extend(fp64, index, value, fp)?
                    }
                    Some(value) => value.fingerprint(fp64, fp)?,
                    None => Value::Null.fingerprint(fp64, fp)?,
                };
            }
            Ok(fp)
        })
    }

    fn extend(&self, fp64: &Fp64, index: usize, value: &Value, fp: u64) -> VResult<u64> {
        let cached = self.terms.borrow().get(index).copied();
        match cached {
            Some(Cached::Term(term)) => return Ok(term.apply(fp64, fp)),
            Some(Cached::Plain) => return value.fingerprint(fp64, fp),
            Some(Cached::Unknown) | None => {}
        }
        let folded = value.fingerprint(fp64, fp)?;
        let learned = match Fp64Term::byte_len(fp64, value) {
            Ok(Some(len)) if len >= MIN_TERM_LEN => {
                self.seen.set(self.seen.get() | bit(index));
                Cached::Term(Fp64Term::after_fold(fp64, fp, folded, len))
            }
            Ok(Some(_)) => {
                self.small.set(self.small.get() | bit(index));
                self.seen.set(self.seen.get() | bit(index));
                Cached::Plain
            }
            Ok(None) | Err(_) => Cached::Plain,
        };
        let len = self.parent_len().max(index + 1);
        let mut terms = self.terms.borrow_mut();
        if terms.len() <= index {
            terms.resize(len, Cached::Unknown);
        }
        terms[index] = learned;
        Ok(folded)
    }

    pub(crate) fn count_shape(&self, state: &StateMut) {
        self.with_parent(|parent| {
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
        self.with_parent(|parent| {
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
                let mask = bit(index);
                let first_use = same && compound && self.counted.get() & mask == 0;
                if first_use {
                    self.counted.set(self.counted.get() | mask);
                } else if same && compound {
                    self.reused.set(self.reused.get() | mask);
                }
                fp_stats::slot(same, compound, first_use, bytes);
            }
            Ok(fp)
        })
    }
}
