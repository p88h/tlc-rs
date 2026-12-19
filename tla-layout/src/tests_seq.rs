use tla_value::{Fp64, Value};

use crate::{FiniteType, Kind, LayoutError, StateShape};

fn fp64() -> Fp64 {
    Fp64::from_index(0).expect("polynomial 0 exists")
}

fn fresh() -> tla_intern::Exclusive {
    let gate = tla_intern::exclusive();
    tla_intern::reset();
    tla_value::model::init();
    gate
}

fn ints(items: &[i32]) -> Value {
    Value::tuple(items.iter().map(|n| Value::Int(*n)).collect())
}

fn value_fp(value: &Value) -> u64 {
    value
        .fingerprint(&fp64(), fp64().new_fp())
        .expect("value fingerprint")
}

#[test]
fn a_sequence_round_trips_with_the_value_fingerprint() {
    let _gate = fresh();
    let ty = FiniteType::seq(FiniteType::int(0, 9), 3).unwrap();
    assert_eq!(ty.slots(), 4);
    for items in [&[][..], &[7], &[1, 2], &[9, 0, 4]] {
        let value = ints(items);
        let mut slots = vec![0u64; ty.slots()];
        ty.encode(&value, &mut slots).unwrap();
        assert_eq!(slots[0], items.len() as u64);
        assert!(slots[1 + items.len()..].iter().all(|word| *word == 0));
        assert!(ty.decode(&slots).unwrap().equals(&value).unwrap());
        let flat = ty.fingerprint(&fp64(), &slots, fp64().new_fp()).unwrap();
        assert_eq!(flat, value_fp(&value));
    }
}

#[test]
fn a_sequence_above_the_capacity_is_outside_the_layout() {
    let _gate = fresh();
    let ty = FiniteType::seq(FiniteType::int(0, 9), 2).unwrap();
    let mut slots = vec![0u64; ty.slots()];
    assert!(matches!(
        ty.encode(&ints(&[1, 2, 3]), &mut slots),
        Err(LayoutError::Outside(_))
    ));
}

#[test]
fn a_function_over_one_to_n_encodes_as_a_sequence() {
    let _gate = fresh();
    let ty = FiniteType::seq(FiniteType::int(0, 9), 3).unwrap();
    let function = Value::fcn_interval(1, 2, vec![Value::Int(4), Value::Int(5)]);
    let mut slots = vec![0u64; ty.slots()];
    ty.encode(&function, &mut slots).unwrap();
    assert_eq!(slots, vec![2, 4, 5, 0]);
}

#[test]
fn tuples_of_different_lengths_are_learned_as_a_sequence() {
    let _gate = fresh();
    let queue = tla_intern::intern("queue");
    let mut shape = StateShape::new(vec![queue]);
    for items in [&[][..], &[3], &[1, 2], &[5]] {
        shape.observe(&[ints(items)]).unwrap();
    }
    let layout = shape.into_layout().unwrap();
    let Kind::Seq { cap, .. } = layout.vars()[0].ty.kind() else {
        panic!("expected a sequence type");
    };
    assert_eq!(*cap, 2);
}

#[test]
fn sequences_of_records_with_different_fields_learn_a_union_element() {
    let _gate = fresh();
    let stack = tla_intern::intern("stack");
    let (pc, even, odd) = (
        tla_intern::intern("pc"),
        tla_intern::intern("xEven"),
        tla_intern::intern("xOdd"),
    );
    let frame_even =
        |n: i32| Value::record(vec![pc, even], vec![Value::Int(n), Value::Int(1)], false);
    let frame_odd =
        |n: i32| Value::record(vec![pc, odd], vec![Value::Int(n), Value::Int(2)], false);
    let samples = [
        Value::tuple(vec![]),
        Value::tuple(vec![frame_even(1)]),
        Value::tuple(vec![frame_odd(2), frame_even(3)]),
        Value::tuple(vec![frame_even(1), frame_odd(2), frame_even(3)]),
    ];
    let mut shape = StateShape::new(vec![stack]);
    for sample in &samples {
        shape.observe(std::slice::from_ref(sample)).unwrap();
    }
    let layout = shape.into_layout().unwrap();
    let Kind::Seq { elem, cap } = layout.vars()[0].ty.kind() else {
        panic!("expected a sequence type");
    };
    assert_eq!(*cap, 3);
    assert!(matches!(elem.kind(), Kind::Union(_)));
    for sample in &samples {
        let mut slots = vec![0u64; layout.slots()];
        layout
            .encode(std::slice::from_ref(sample), &mut slots)
            .unwrap();
        let back = layout.decode(&slots).unwrap();
        assert!(back[0].equals(sample).unwrap());
        assert_eq!(
            layout.fingerprint(&fp64(), &slots).unwrap(),
            tla_value::state_fingerprint(&fp64(), std::slice::from_ref(sample)).unwrap()
        );
        assert_eq!(
            layout.fingerprint(&fp64(), &slots).unwrap(),
            layout.fingerprint_reference(&fp64(), &slots).unwrap()
        );
    }
}

#[test]
fn a_function_with_a_listed_one_to_n_domain_encodes_as_a_sequence() {
    let _gate = fresh();
    let ty = FiniteType::seq(FiniteType::int(0, 9), 3).unwrap();
    let listed = Value::fcn(
        vec![Value::Int(1), Value::Int(2)],
        vec![Value::Int(4), Value::Int(5)],
        true,
    );
    let empty = Value::fcn(vec![], vec![], true);
    let mut slots = vec![0u64; ty.slots()];
    ty.encode(&listed, &mut slots).unwrap();
    assert_eq!(slots, vec![2, 4, 5, 0]);
    ty.encode(&empty, &mut slots).unwrap();
    assert_eq!(slots, vec![0, 0, 0, 0]);
    let shifted = Value::fcn(vec![Value::Int(2)], vec![Value::Int(4)], true);
    assert!(ty.encode(&shifted, &mut slots).is_err());
}
