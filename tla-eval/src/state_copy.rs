use std::sync::Arc;

use tla_value::Value;

use crate::state::State;
use crate::vars;

#[derive(Debug, Clone)]
pub enum StateCopy {
    Whole(State),
    Slots(Box<[(u32, Value)]>),
}

#[inline]
fn same_value(value: &Value, kept: &Value) -> bool {
    value.same_object(kept) || matches!(value.equals(kept), Ok(true))
}

impl StateCopy {
    pub fn of(state: &State) -> Option<StateCopy> {
        if !state.has_assigned() {
            return None;
        }
        match state {
            State::Mut(partial) if !partial.all_assigned() => {
                Some(StateCopy::Slots(partial.with_values(|slots| {
                    slots
                        .iter()
                        .enumerate()
                        .filter_map(|(loc, slot)| slot.clone().map(|value| (loc as u32, value)))
                        .collect()
                })))
            }
            _ => Some(StateCopy::Whole(state.clone())),
        }
    }

    #[inline]
    pub fn agrees(&self, state: Option<&State>) -> bool {
        match self {
            StateCopy::Whole(kept) => State::is_subset(state, kept),
            StateCopy::Slots(slots) => state.is_some_and(|state| {
                slots
                    .iter()
                    .all(|(loc, kept)| state.agrees_at(*loc as usize, kept))
            }),
        }
    }
}

impl State {
    #[inline]
    pub fn is_subset(state: Option<&State>, stored: &State) -> bool {
        let same = match (state, stored) {
            (Some(State::Mut(a)), State::Mut(b)) => Arc::ptr_eq(a, b) || a.shares_values(b),
            (Some(State::Fun(a)), State::Fun(b)) => a.same_list(b),
            _ => false,
        };
        same || State::is_subset_by_value(state, stored)
    }

    #[inline(never)]
    fn is_subset_by_value(state: Option<&State>, stored: &State) -> bool {
        match stored {
            State::Mut(stored) => stored.with_values(|slots| {
                slots.iter().enumerate().all(|(loc, slot)| match slot {
                    None => true,
                    Some(kept) => state.is_some_and(|s| s.agrees_at(loc, kept)),
                })
            }),
            State::Fun(stored) => stored.latest_bindings().into_iter().all(|(name, kept)| {
                match state.and_then(|s| s.lookup(name)) {
                    Some(value) => same_value(&value, kept),
                    None => false,
                }
            }),
        }
    }

    #[inline]
    fn agrees_at(&self, loc: usize, kept: &Value) -> bool {
        match self {
            State::Mut(state) => state
                .value_at(loc)
                .is_some_and(|value| same_value(value, kept)),
            State::Fun(state) => {
                let name = vars::var_names().get(loc).copied();
                match name.and_then(|name| state.lookup(name)) {
                    Some(value) => same_value(&value, kept),
                    None => false,
                }
            }
        }
    }
}
