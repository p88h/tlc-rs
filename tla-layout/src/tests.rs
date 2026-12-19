use std::sync::Arc;

use tla_intern::intern;
use tla_value::lazy::{SetOfFcns, SetOfRcds, SetOfTuples, SetSubset};
use tla_value::{state_fingerprint, Fp64, Value};

use crate::{Domain, Field, FiniteType, LayoutError, StateLayout, Universe};

fn fp64() -> Fp64 {
    Fp64::from_index(0).expect("polynomial 0 exists")
}

fn fresh() -> tla_intern::Exclusive {
    let gate = tla_intern::exclusive();
    tla_intern::reset();
    tla_value::model::init();
    gate
}

fn value_fp(value: &Value) -> u64 {
    value
        .fingerprint(&fp64(), fp64().new_fp())
        .expect("value fingerprint")
}

fn roundtrip(ty: &FiniteType, value: &Value) {
    let mut slots = vec![0u64; ty.slots()];
    ty.encode(value, &mut slots).expect("encode");
    let decoded = ty.decode(&slots).expect("decode");
    assert!(
        decoded.equals(value).expect("equals"),
        "{decoded:?} vs {value:?}"
    );
    let flat = ty
        .fingerprint(&fp64(), &slots, fp64().new_fp())
        .expect("flat fp");
    assert_eq!(flat, value_fp(value), "flat fingerprint of {value:?}");
    assert_eq!(flat, value_fp(&decoded), "decoded fingerprint of {value:?}");
}

fn strings(names: &[&str]) -> FiniteType {
    let values = names.iter().map(|n| Value::string(n)).collect();
    FiniteType::enumeration(Universe::new(values).expect("universe"))
}

fn models(names: &[&str]) -> FiniteType {
    let values = names.iter().map(|n| Value::model(n)).collect();
    FiniteType::enumeration(Universe::new(values).expect("universe"))
}

fn universe_of(ty: &FiniteType) -> Arc<Universe> {
    match ty.kind() {
        crate::Kind::Enum(universe) => Arc::clone(universe),
        _ => unreachable!("an enumeration"),
    }
}

fn lazy_fcns(domain: Value, range: Value) -> Value {
    Value::SetOfFcns(Arc::new(SetOfFcns::new(domain, range)))
}

fn ints(low: i32, high: i32) -> Value {
    Value::interval(low, high)
}

#[test]
fn scalars_round_trip_with_the_value_fingerprint() {
    let _gate = fresh();
    roundtrip(&FiniteType::bool(), &Value::Bool(true));
    roundtrip(&FiniteType::bool(), &Value::Bool(false));
    roundtrip(&FiniteType::int(-5, 5), &Value::Int(-5));
    roundtrip(&FiniteType::int(-5, 5), &Value::Int(3));
    let names = strings(&["zeta", "alpha", "mid"]);
    for name in ["zeta", "alpha", "mid"] {
        roundtrip(&names, &Value::string(name));
    }
    let procs = models(&["p1", "p2", "p3"]);
    for name in ["p3", "p1"] {
        roundtrip(&procs, &Value::model(name));
    }
    let mixed = FiniteType::enumeration(
        Universe::new(vec![Value::Int(2), Value::model("none"), Value::Int(1)]).unwrap(),
    );
    for member in [Value::Int(1), Value::model("none"), Value::Int(2)] {
        roundtrip(&mixed, &member);
    }
}

#[test]
fn a_function_over_an_interval_matches_the_function_and_the_tuple() {
    let _gate = fresh();
    let ty = FiniteType::fcn(Domain::Interval { low: 1, high: 3 }, FiniteType::int(0, 9)).unwrap();
    assert_eq!(ty.slots(), 3);
    let values = vec![Value::Int(7), Value::Int(0), Value::Int(9)];
    roundtrip(&ty, &Value::fcn_interval(1, 3, values.clone()));
    roundtrip(&ty, &Value::tuple(values.clone()));
    roundtrip(
        &ty,
        &Value::fcn(
            vec![Value::Int(1), Value::Int(2), Value::Int(3)],
            values,
            true,
        ),
    );
}

#[test]
fn a_function_over_strings_normalizes_the_domain_like_the_value() {
    let _gate = fresh();
    let universe = Universe::new(vec![
        Value::string("b"),
        Value::string("a"),
        Value::string("c"),
    ])
    .unwrap();
    let ty = FiniteType::fcn(Domain::Keys(Arc::new(universe)), FiniteType::bool()).unwrap();
    let unordered = Value::fcn(
        vec![Value::string("c"), Value::string("a"), Value::string("b")],
        vec![Value::Bool(true), Value::Bool(false), Value::Bool(true)],
        false,
    );
    roundtrip(&ty, &unordered);
}

#[test]
fn a_record_follows_the_interning_order_of_its_names() {
    let _gate = fresh();
    let (second, first) = (intern("zz"), intern("aa"));
    let ty = FiniteType::record(vec![
        Field {
            name: first,
            ty: FiniteType::int(0, 3),
        },
        Field {
            name: second,
            ty: FiniteType::bool(),
        },
    ])
    .unwrap();
    let record = Value::record(
        vec![first, second],
        vec![Value::Int(2), Value::Bool(true)],
        false,
    );
    roundtrip(&ty, &record);
    let reversed = Value::record(
        vec![second, first],
        vec![Value::Bool(true), Value::Int(2)],
        false,
    );
    roundtrip(&ty, &reversed);
}

#[test]
fn a_tuple_type_holds_mixed_positions() {
    let _gate = fresh();
    let ty = FiniteType::tuple(vec![
        FiniteType::int(0, 9),
        strings(&["x", "y"]),
        FiniteType::bool(),
    ])
    .unwrap();
    let tuple = Value::tuple(vec![Value::Int(4), Value::string("y"), Value::Bool(false)]);
    roundtrip(&ty, &tuple);
}

#[test]
fn a_subset_uses_a_bitmask_across_words() {
    let _gate = fresh();
    let ty =
        FiniteType::subset(FiniteType::int(1, 70), (1..=70).map(Value::Int).collect()).unwrap();
    assert_eq!(ty.slots(), 2);
    for members in [vec![], vec![1], vec![64, 65, 70], vec![1, 63, 64, 70]] {
        let elems: Vec<Value> = members.iter().map(|n| Value::Int(*n)).collect();
        roundtrip(&ty, &Value::set(elems.into_iter().rev().collect(), false));
    }
    roundtrip(&ty, &ints(10, 20));
    let named = FiniteType::subset(
        strings(&["q", "r", "s"]),
        vec![Value::string("q"), Value::string("r"), Value::string("s")],
    )
    .unwrap();
    roundtrip(
        &named,
        &Value::set(vec![Value::string("s"), Value::string("q")], false),
    );
}

#[test]
fn nested_types_round_trip() {
    let _gate = fresh();
    let domain = Domain::Keys(universe_of(&models(&["n1", "n2"])));
    let inner = FiniteType::subset(
        strings(&["m1", "m2", "m3"]),
        vec![
            Value::string("m1"),
            Value::string("m2"),
            Value::string("m3"),
        ],
    )
    .unwrap();
    let ty = FiniteType::fcn(domain, inner).unwrap();
    let value = Value::fcn(
        vec![Value::model("n2"), Value::model("n1")],
        vec![
            Value::set(vec![Value::string("m3")], false),
            Value::set(vec![Value::string("m2"), Value::string("m1")], false),
        ],
        false,
    );
    roundtrip(&ty, &value);
}

#[test]
fn a_subset_of_records_uses_one_bit_per_record() {
    let _gate = fresh();
    let (floor, direction) = (intern("floor"), intern("direction"));
    let calls = Value::SetOfRcds(Arc::new(
        SetOfRcds::new(
            vec![floor, direction],
            vec![
                ints(1, 3),
                Value::set(vec![Value::string("Up"), Value::string("Down")], false),
            ],
            false,
        )
        .unwrap(),
    ));
    let power = Value::Subset(Arc::new(SetSubset::new(calls)));
    let ty = FiniteType::from_set(&power).unwrap();
    assert_eq!(ty.slots(), 1);
    let call = |n: i32, d: &str| {
        Value::record(
            vec![floor, direction],
            vec![Value::Int(n), Value::string(d)],
            false,
        )
    };
    roundtrip(&ty, &Value::set(vec![], true));
    roundtrip(
        &ty,
        &Value::set(vec![call(3, "Up"), call(1, "Down")], false),
    );
    let mut slots = vec![0u64; 1];
    let stray = Value::set(vec![call(4, "Up")], false);
    assert!(matches!(
        ty.encode(&stray, &mut slots),
        Err(LayoutError::Outside(_))
    ));
}

#[test]
fn values_outside_the_type_are_refused_with_the_reason() {
    let _gate = fresh();
    let mut slots = vec![0u64; 1];
    let error = FiniteType::int(0, 3)
        .encode(&Value::Int(4), &mut slots)
        .unwrap_err();
    assert!(matches!(error, LayoutError::Outside(_)));
    let error = strings(&["a"])
        .encode(&Value::string("b"), &mut slots)
        .unwrap_err();
    assert!(matches!(error, LayoutError::Outside(_)));
    let ty = FiniteType::fcn(Domain::Interval { low: 1, high: 2 }, FiniteType::bool()).unwrap();
    let mut slots = vec![0u64; ty.slots()];
    let short = Value::fcn_interval(1, 3, vec![Value::Bool(true); 3]);
    assert!(ty.encode(&short, &mut slots).is_err());
    let shifted = Value::fcn_interval(2, 3, vec![Value::Bool(true); 2]);
    assert!(ty.encode(&shifted, &mut slots).is_err());
}

#[test]
fn types_are_inferred_from_the_type_invariant_sets() {
    let _gate = fresh();
    let boolean = Value::set(vec![Value::Bool(false), Value::Bool(true)], false);
    let procs = Value::set(vec![Value::string("p"), Value::string("q")], false);
    let space = lazy_fcns(procs, lazy_fcns(ints(1, 2), boolean));
    let ty = FiniteType::from_set(&space).unwrap();
    assert_eq!(ty.slots(), 4);
    let row = Value::fcn_interval(1, 2, vec![Value::Bool(true), Value::Bool(false)]);
    let value = Value::fcn(
        vec![Value::string("q"), Value::string("p")],
        vec![row.clone(), row],
        false,
    );
    roundtrip(&ty, &value);

    let record_set = Value::SetOfRcds(Arc::new(
        SetOfRcds::new(
            vec![intern("pc"), intern("n")],
            vec![
                Value::set(vec![Value::string("a"), Value::string("b")], false),
                ints(0, 3),
            ],
            false,
        )
        .unwrap(),
    ));
    let ty = FiniteType::from_set(&record_set).unwrap();
    let record = Value::record(
        vec![intern("pc"), intern("n")],
        vec![Value::string("b"), Value::Int(2)],
        false,
    );
    roundtrip(&ty, &record);

    let tuples = Value::SetOfTuples(Arc::new(SetOfTuples::new(vec![ints(0, 2), ints(5, 6)])));
    let ty = FiniteType::from_set(&tuples).unwrap();
    roundtrip(&ty, &Value::tuple(vec![Value::Int(2), Value::Int(6)]));

    let power = Value::Subset(Arc::new(SetSubset::new(ints(1, 4))));
    let ty = FiniteType::from_set(&power).unwrap();
    roundtrip(&ty, &Value::set(vec![Value::Int(4), Value::Int(2)], false));
}

#[test]
fn a_set_that_is_not_one_scalar_kind_is_refused() {
    let _gate = fresh();
    let mixed = Value::set(vec![Value::Int(1), Value::string("a")], false);
    assert!(FiniteType::from_set(&mixed).is_err());
    let bools_and_ints = Value::set(vec![Value::Bool(true), Value::Bool(false)], true);
    assert!(FiniteType::from_set(&bools_and_ints).is_ok());
    let empty = Value::set(vec![], true);
    assert!(matches!(
        FiniteType::from_set(&empty),
        Err(LayoutError::Unsupported(_))
    ));
    let huge = lazy_fcns(ints(1, 3000), lazy_fcns(ints(1, 3000), ints(1, 3000)));
    assert!(matches!(
        FiniteType::from_set(&huge),
        Err(LayoutError::Unsupported(_))
    ));
}

#[test]
fn a_state_fingerprint_folds_the_variables_in_order() {
    let _gate = fresh();
    let (x, y) = (intern("x"), intern("y"));
    let layout = StateLayout::new(vec![
        (x, FiniteType::int(0, 9)),
        (
            y,
            FiniteType::fcn(Domain::Interval { low: 1, high: 2 }, FiniteType::bool()).unwrap(),
        ),
    ])
    .unwrap();
    let state = vec![
        Value::Int(5),
        Value::fcn_interval(1, 2, vec![Value::Bool(false), Value::Bool(true)]),
    ];
    let mut slots = vec![0u64; layout.slots()];
    layout.encode(&state, &mut slots).unwrap();
    assert_eq!(
        layout.fingerprint(&fp64(), &slots).unwrap(),
        state_fingerprint(&fp64(), &state).unwrap()
    );
    let back = layout.decode(&slots).unwrap();
    assert!(back[0].equals(&state[0]).unwrap() && back[1].equals(&state[1]).unwrap());
    let bad = vec![Value::Int(11), state[1].clone()];
    let error = layout.encode(&bad, &mut slots).unwrap_err();
    assert!(error.to_string().contains("variable x"), "{error}");
}
