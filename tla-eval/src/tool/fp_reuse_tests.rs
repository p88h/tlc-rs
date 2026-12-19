use std::sync::Arc;

use tla_value::{state_fingerprint_opt, Fp64, Value};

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
    {
        let _frame = push(&State::Mut(Arc::clone(&parent)));
        assert_eq!(top().and_then(|f| f.identical_fp(&parent)), None);
    }
    set_random_worker(false);
    set_current_state(Some((Arc::as_ptr(&parent) as usize, 0x1234, 0)));
    {
        let _frame = push(&State::Mut(Arc::clone(&parent)));
        assert_eq!(top().and_then(|f| f.identical_fp(&parent)), None);
    }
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

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

const WORDS: [&str; 5] = ["a", "bc", "idle", "é", "waiting"];

fn random_value(rng: &mut Rng, depth: u32) -> Value {
    if depth == 0 || rng.below(3) == 0 {
        return match rng.below(4) {
            0 => Value::Bool(rng.below(2) == 0),
            1 => Value::string(WORDS[rng.below(5) as usize]),
            _ => Value::Int(rng.below(9) as i32 - 3),
        };
    }
    let len = rng.below(4) as usize;
    let children: Vec<Value> = (0..len).map(|_| random_value(rng, depth - 1)).collect();
    match rng.below(4) {
        0 => Value::set(
            (0..len).map(|_| Value::Int(rng.below(20) as i32)).collect(),
            false,
        ),
        1 => Value::tuple(children),
        2 => {
            let names = ["f", "g", "h"][..len].iter().map(|n| tla_intern::intern(n));
            Value::record(names.collect(), children, false)
        }
        _ => Value::fcn_interval(1, len as i32, children),
    }
}

fn random_slots(rng: &mut Rng, count: usize) -> Vec<Option<Value>> {
    (0..count).map(|_| Some(random_value(rng, 3))).collect()
}

#[test]
fn a_frame_fold_is_the_plain_fold_for_random_successor_shapes() {
    let _gate = tla_intern::exclusive();
    let mut rng = Rng(0x2545_f491_4f6c_dd1d);
    for index in [0usize, 1, 17, 64, 130] {
        let fp64 = Fp64::from_index(index).expect("a polynomial");
        for _ in 0..40 {
            let count = 1 + rng.below(22) as usize;
            let parent = Arc::new(StateMut::from_opt_values(random_slots(&mut rng, count)));
            let _frame = push(&State::Mut(Arc::clone(&parent)));
            let frame = top().expect("a frame");
            for _ in 0..8 {
                let mut slots = parent.with_values(|slots| slots.to_vec());
                for slot in slots.iter_mut() {
                    match rng.below(4) {
                        0 => *slot = Some(random_value(&mut rng, 3)),
                        1 => *slot = slot.as_ref().map(|v| v.deep_copy().expect("a copy")),
                        _ => {}
                    }
                }
                let expected = state_fingerprint_opt(&fp64, &slots).expect("a plain fold");
                assert_eq!(frame.fold(&fp64, &slots).expect("a frame fold"), expected);
                assert_eq!(frame.fold(&fp64, &slots).expect("a frame fold"), expected);
            }
        }
    }
}
