use std::sync::Arc;

use tla_value::{Fp64, Value};

use super::fp_reuse::{push, top};
use crate::modules::{set_current_state, set_random_worker};
use crate::state::{State, StateMut};

fn sample() -> Arc<StateMut> {
    Arc::new(StateMut::from_values(vec![
        Value::Int(7),
        Value::tuple(vec![Value::Int(1), Value::Int(2)]),
        Value::set(vec![Value::Int(3), Value::Int(4)], true),
    ]))
}

fn copy_of(state: &StateMut) -> StateMut {
    StateMut::from_opt_values(state.with_values(|slots| slots.to_vec()))
}

fn hooked(state: &Arc<StateMut>, fp: u64) {
    set_random_worker(true);
    set_current_state(Some((Arc::as_ptr(state) as usize, fp, 0)));
}

fn push_counted(state: &Arc<StateMut>) -> Option<super::fp_reuse::Pushed> {
    hooked(state, 0x1234);
    push(&State::Mut(Arc::clone(state)))
}

fn unhook() {
    set_current_state(None);
    set_random_worker(false);
}

#[test]
fn a_successor_made_of_the_parent_objects_has_the_parent_fingerprint() {
    let parent = sample();
    hooked(&parent, 0x1234);
    let frame = push(&State::Mut(Arc::clone(&parent)));
    let same = copy_of(&parent);
    assert_eq!(top().and_then(|f| f.identical_fp(&same)), Some(0x1234));
    assert_eq!(top().and_then(|f| f.identical_fp(&parent)), Some(0x1234));
    drop(frame);
    assert!(top().is_none());
    unhook();
}

#[test]
fn an_equal_but_new_slot_or_a_guarded_slot_needs_the_full_fold() {
    let parent = sample();
    hooked(&parent, 0x1234);
    let _frame = push(&State::Mut(Arc::clone(&parent)));
    let mut rebuilt = copy_of(&parent);
    rebuilt.bind_at(1, Value::tuple(vec![Value::Int(1), Value::Int(2)]));
    let mut undef = copy_of(&parent);
    undef.bind_at(0, Value::Undef);
    let short = StateMut::from_values(vec![Value::Int(7)]);
    let frame = top().expect("a frame");
    assert_eq!(frame.identical_fp(&rebuilt), None);
    assert_eq!(frame.identical_fp(&undef), None);
    assert_eq!(frame.identical_fp(&short), None);
    unhook();
}

#[test]
fn a_hook_for_another_state_or_the_main_thread_gives_no_parent_fingerprint() {
    let parent = sample();
    let other = sample();
    hooked(&other, 0x1234);
    assert!(push(&State::Mut(Arc::clone(&parent))).is_none());
    set_random_worker(false);
    set_current_state(Some((Arc::as_ptr(&parent) as usize, 0x1234, 0)));
    assert!(push(&State::Mut(Arc::clone(&parent))).is_none());
    assert!(top().is_none());
    unhook();
}

#[test]
fn a_nested_frame_restores_the_outer_frame() {
    let outer = sample();
    let inner = sample();
    hooked(&outer, 1);
    let _outer = push(&State::Mut(Arc::clone(&outer)));
    hooked(&inner, 2);
    {
        let _inner = push(&State::Mut(Arc::clone(&inner)));
        assert_eq!(top().and_then(|f| f.identical_fp(&inner)), Some(2));
    }
    assert_eq!(top().and_then(|f| f.identical_fp(&outer)), Some(1));
    unhook();
}

fn wide(count: usize) -> Arc<StateMut> {
    Arc::new(StateMut::from_values(
        (0..count)
            .map(|i| Value::tuple(vec![Value::Int(i as i32), Value::Int(1)]))
            .collect(),
    ))
}

#[test]
fn the_use_counters_track_every_slot_of_a_state_wider_than_64_slots() {
    let fp64 = Fp64::from_index(0).expect("a polynomial");
    let parent = wide(70);
    let _frame = push_counted(&parent);
    let frame = top().expect("a frame");
    let successor = copy_of(&parent);
    successor
        .with_values(|slots| frame.measured_fold(&fp64, slots))
        .expect("a fold");
    assert_eq!(frame.single_uses(), 70);
    successor
        .with_values(|slots| frame.measured_fold(&fp64, slots))
        .expect("a fold");
    assert_eq!(frame.single_uses(), 0);
    unhook();
}

#[test]
fn the_shape_counts_a_successor_as_reusable_only_when_the_parent_fingerprint_applies() {
    let parent = Arc::new(StateMut::from_values(vec![
        Value::Undef,
        Value::tuple(vec![Value::Int(1)]),
    ]));
    let _frame = push_counted(&parent);
    let frame = top().expect("a frame");
    let guarded = copy_of(&parent);
    let shape = frame.shape(&guarded);
    assert!(shape.identical);
    assert_eq!(shape.guarded, 1);
    assert_eq!(frame.identical_fp(&guarded), None);
    assert!(!shape.reusable);
    let plain = sample();
    let _inner = push_counted(&plain);
    let inner = top().expect("a frame");
    let same = copy_of(&plain);
    assert_eq!(inner.identical_fp(&same), Some(0x1234));
    assert!(inner.shape(&same).reusable);
    unhook();
}
