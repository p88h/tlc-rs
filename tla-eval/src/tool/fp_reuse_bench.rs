use std::hint::black_box;
use std::sync::Arc;
use std::time::Instant;

use tla_value::{state_fingerprint_opt, Fp64, Value};

use super::fp_reuse::{push, quiet, top};
use crate::modules::{set_current_state, set_random_worker};
use crate::state::{State, StateMut};

const RUNS: usize = 1_000_000;
const CHANGED: usize = 11;

fn text(word: &str) -> Value {
    Value::string(word)
}

fn car(seed: i32) -> Value {
    let names = ["floor", "dir", "doors"].map(tla_intern::intern).to_vec();
    let values = vec![
        Value::Int(seed % 7),
        text(if seed % 2 == 0 { "up" } else { "down" }),
        Value::Bool(seed % 3 == 0),
    ];
    Value::record(names, values, false)
}

fn slot(index: usize, seed: i32) -> Value {
    match index % 5 {
        0 => Value::Int(seed + index as i32),
        1 => Value::fcn_interval(1, 3, (0..3).map(|i| car(seed + i)).collect()),
        2 => Value::set((0..4).map(|i| Value::Int(seed * 5 + i)).collect(), false),
        3 => Value::tuple((0..5).map(|i| Value::Int(seed + i)).collect()),
        _ => Value::set((0..3).map(|i| car(seed * 3 + i)).collect(), false),
    }
}

fn parent() -> Vec<Value> {
    (0..22).map(|index| slot(index, 1)).collect()
}

fn one_changed(parent: &[Value], round: i32) -> Arc<StateMut> {
    let mut values = parent.to_vec();
    values[CHANGED] = slot(CHANGED, round + 2);
    Arc::new(StateMut::from_values(values))
}

fn reused(fp64: &Fp64, state: &StateMut) -> u64 {
    if quiet() {
        if let Some(fp) = top().and_then(|frame| frame.identical_fp(state)) {
            return fp;
        }
    }
    state
        .with_values(|slots| state_fingerprint_opt(fp64, slots))
        .expect("a fold")
}

fn best(label: &str, mut run: impl FnMut() -> u64) {
    let mut nanos = f64::MAX;
    for _ in 0..3 {
        let started = Instant::now();
        black_box(run());
        nanos = nanos.min(started.elapsed().as_nanos() as f64 / RUNS as f64);
    }
    println!("fp_reuse bench: {label}: {nanos:.1} ns per successor fingerprint");
}

fn plain(label: &str, fp64: &Fp64, states: &[Arc<StateMut>]) {
    best(label, || {
        let mut acc = 0u64;
        for i in 0..RUNS {
            let state = &states[i % states.len()];
            acc ^= state
                .with_values(|slots| state_fingerprint_opt(fp64, slots))
                .expect("a fold");
        }
        acc
    });
}

fn framed(label: &str, fp64: &Fp64, parent: &Arc<StateMut>, states: &[Arc<StateMut>], k: usize) {
    set_random_worker(true);
    set_current_state(Some((Arc::as_ptr(parent) as usize, 0x5eed, 0)));
    best(label, || {
        let mut acc = 0u64;
        for frame in 0..RUNS / k {
            let _frame = push(&State::Mut(Arc::clone(parent)));
            for i in 0..k {
                acc ^= reused(fp64, &states[(frame * k + i) % states.len()]);
            }
        }
        acc
    });
    set_current_state(None);
    set_random_worker(false);
}

#[test]
#[ignore]
fn fp_reuse_bench_identical_and_changed_successors_of_twenty_two_slots() {
    let _gate = tla_intern::exclusive();
    let fp64 = Fp64::from_index(0).expect("a polynomial");
    let values = parent();
    let parent = Arc::new(StateMut::from_values(values.clone()));
    let changed: Vec<_> = (0..64).map(|round| one_changed(&values, round)).collect();
    let same = vec![Arc::new(StateMut::from_values(values.clone()))];
    fp64.freeze_interned();
    plain("plain fold, one slot changed", &fp64, &changed);
    for k in [1, 4] {
        framed(
            &format!("frame, one slot changed, {k} successors per frame"),
            &fp64,
            &parent,
            &changed,
            k,
        );
    }
    plain("plain fold, identical successor", &fp64, &same);
    for k in [1, 4] {
        framed(
            &format!("frame, identical successor, {k} successors per frame"),
            &fp64,
            &parent,
            &same,
            k,
        );
    }
}
