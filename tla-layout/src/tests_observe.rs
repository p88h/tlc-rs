use tla_intern::intern;
use tla_value::{state_fingerprint, Fp64, Value};

use crate::{LayoutError, StateShape};

fn fp64() -> Fp64 {
    Fp64::from_index(0).expect("polynomial 0 exists")
}

fn fresh() -> tla_intern::Exclusive {
    let gate = tla_intern::exclusive();
    tla_intern::reset();
    tla_value::model::init();
    gate
}

fn row(flags: &[bool]) -> Value {
    Value::fcn_interval(
        1,
        flags.len() as i32,
        flags.iter().map(|f| Value::Bool(*f)).collect(),
    )
}

#[test]
fn a_layout_learned_from_samples_encodes_every_sampled_state() {
    let _gate = fresh();
    let (b, k, pc) = (intern("b"), intern("k"), intern("pc"));
    let mut shape = StateShape::new(vec![b, k, pc]);
    let procs = [Value::model("p1"), Value::model("p2")];
    let keyed = |flags: [bool; 2], who: usize, label: &str| {
        let domain = vec![procs[0].clone(), procs[1].clone()];
        let flags = Value::fcn(
            domain.clone(),
            flags.iter().map(|f| Value::Bool(*f)).collect(),
            true,
        );
        let labels = Value::fcn(
            domain,
            vec![Value::string(label), Value::string("Li0")],
            true,
        );
        vec![flags, procs[who].clone(), labels]
    };
    let samples = [
        keyed([true, true], 0, "Li0"),
        keyed([false, true], 1, "Li1"),
        keyed([true, false], 0, "Li4"),
    ];
    for sample in &samples {
        shape.observe(sample).unwrap();
    }
    let layout = shape.into_layout().unwrap();
    assert_eq!(layout.slots(), 2 + 1 + 2);
    for sample in &samples {
        let mut slots = vec![0u64; layout.slots()];
        layout.encode(sample, &mut slots).unwrap();
        assert_eq!(
            layout.fingerprint(&fp64(), &slots).unwrap(),
            state_fingerprint(&fp64(), sample).unwrap()
        );
        assert_eq!(
            layout.fingerprint(&fp64(), &slots).unwrap(),
            layout.fingerprint_reference(&fp64(), &slots).unwrap()
        );
    }
    let stray = keyed([true, true], 0, "Li9");
    let mut slots = vec![0u64; layout.slots()];
    assert!(matches!(
        layout.encode(&stray, &mut slots),
        Err(LayoutError::Outside(_))
    ));
}

#[test]
fn integers_learn_a_range_and_a_mixed_universe_learns_members() {
    let _gate = fresh();
    let (n, m) = (intern("n"), intern("m"));
    let mut shape = StateShape::new(vec![n, m]);
    shape.observe(&[Value::Int(3), Value::Int(1)]).unwrap();
    shape
        .observe(&[Value::Int(-2), Value::model("none")])
        .unwrap();
    let layout = shape.into_layout().unwrap();
    let mut slots = vec![0u64; 2];
    layout
        .encode(&[Value::Int(0), Value::model("none")], &mut slots)
        .unwrap();
    assert!(layout
        .encode(&[Value::Int(4), Value::Int(1)], &mut slots)
        .is_err());
    assert!(layout
        .encode(&[Value::Int(0), Value::Int(2)], &mut slots)
        .is_err());
}

#[test]
fn functions_over_one_to_n_of_many_lengths_learn_a_sequence_capacity() {
    let _gate = fresh();
    let queue = intern("queue");
    let mut shape = StateShape::new(vec![queue]);
    for length in 1..=9 {
        shape.observe(&[row(&vec![true; length])]).unwrap();
    }
    let layout = shape.into_layout().unwrap();
    assert_eq!(layout.slots(), 1 + 9);
    let mut slots = vec![0u64; layout.slots()];
    layout.encode(&[row(&[true, false])], &mut slots).unwrap();
    assert_eq!(
        layout.fingerprint(&fp64(), &slots).unwrap(),
        state_fingerprint(&fp64(), &[row(&[true, false])]).unwrap()
    );
    assert_eq!(
        layout.fingerprint(&fp64(), &slots).unwrap(),
        layout.fingerprint_reference(&fp64(), &slots).unwrap()
    );
}

#[test]
fn sets_of_records_learn_their_members() {
    let _gate = fresh();
    let (calls, floor) = (intern("calls"), intern("floor"));
    let call = |n: i32| Value::record(vec![floor], vec![Value::Int(n)], false);
    let mut shape = StateShape::new(vec![calls]);
    shape.observe(&[Value::set(vec![call(2)], false)]).unwrap();
    shape
        .observe(&[Value::set(vec![call(1), call(2)], false)])
        .unwrap();
    shape.observe(&[Value::set(vec![], true)]).unwrap();
    let layout = shape.into_layout().unwrap();
    assert_eq!(layout.slots(), 1);
    let mut slots = vec![0u64; 1];
    layout
        .encode(&[Value::set(vec![call(1)], false)], &mut slots)
        .unwrap();
    let back = layout.decode(&slots).unwrap();
    assert!(back[0].equals(&Value::set(vec![call(1)], false)).unwrap());
    assert!(layout
        .encode(&[Value::set(vec![call(7)], false)], &mut slots)
        .is_err());
}

#[test]
fn a_variable_that_changes_kind_learns_a_union_with_a_tag() {
    let _gate = fresh();
    let temp = intern("temp");
    let procs = [Value::model("p1"), Value::model("p2")];
    let mut shape = StateShape::new(vec![temp]);
    let samples = [
        Value::model("defaultInitValue"),
        procs[0].clone(),
        Value::set(vec![procs[0].clone(), procs[1].clone()], false),
        Value::set(vec![procs[1].clone()], false),
        Value::set(vec![], true),
    ];
    for sample in &samples {
        shape.observe(std::slice::from_ref(sample)).unwrap();
    }
    let layout = shape.into_layout().unwrap();
    for sample in &samples {
        let mut slots = vec![0u64; layout.slots()];
        layout
            .encode(std::slice::from_ref(sample), &mut slots)
            .unwrap();
        let back = layout.decode(&slots).unwrap();
        assert!(back[0].equals(sample).unwrap());
        assert_eq!(
            layout.fingerprint(&fp64(), &slots).unwrap(),
            state_fingerprint(&fp64(), std::slice::from_ref(sample)).unwrap()
        );
        assert_eq!(
            layout.fingerprint(&fp64(), &slots).unwrap(),
            layout.fingerprint_reference(&fp64(), &slots).unwrap()
        );
    }
    let mut slots = vec![0u64; layout.slots()];
    assert!(matches!(
        layout.encode(&[Value::Int(3)], &mut slots),
        Err(LayoutError::Outside(_))
    ));
}

#[test]
fn records_with_different_fields_and_empty_tuples_become_variants() {
    let _gate = fresh();
    let (msg, seq) = (intern("msg"), intern("seq"));
    let (type_name, ballot) = (intern("type"), intern("bal"));
    let mut shape = StateShape::new(vec![msg, seq]);
    let phase1 = Value::record(vec![type_name], vec![Value::string("p1a")], false);
    let phase2 = Value::record(
        vec![type_name, ballot],
        vec![Value::string("p2a"), Value::Int(1)],
        false,
    );
    shape
        .observe(&[phase1.clone(), Value::tuple(vec![])])
        .unwrap();
    shape
        .observe(&[
            phase2.clone(),
            Value::fcn_interval(0, 0, vec![Value::Int(5)]),
        ])
        .unwrap();
    let layout = shape.into_layout().unwrap();
    for state in [
        vec![phase1.clone(), Value::tuple(vec![])],
        vec![
            phase2.clone(),
            Value::fcn_interval(0, 0, vec![Value::Int(5)]),
        ],
    ] {
        let mut slots = vec![0u64; layout.slots()];
        layout.encode(&state, &mut slots).unwrap();
        assert_eq!(
            layout.fingerprint(&fp64(), &slots).unwrap(),
            state_fingerprint(&fp64(), &state).unwrap()
        );
        assert_eq!(
            layout.fingerprint(&fp64(), &slots).unwrap(),
            layout.fingerprint_reference(&fp64(), &slots).unwrap()
        );
    }
}
