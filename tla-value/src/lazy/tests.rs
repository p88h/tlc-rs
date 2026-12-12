//! Testes dos conjuntos preguiçosos com valores medidos no jar (as fixtures `lazy_*` da régua de valores têm o resto).

use crate::value::Value;

fn fresh() -> tla_intern::Exclusive {
    let gate = tla_intern::exclusive();
    tla_intern::reset();
    crate::model::init();
    gate
}

fn ints(numbers: &[i32]) -> Vec<Value> {
    numbers.iter().map(|n| Value::Int(*n)).collect()
}

fn listed(value: &Value) -> Vec<String> {
    let mut elements = value.elements().expect("sem erro").expect("enumerável");
    let mut shown = Vec::new();
    while let Some(element) = elements.next_element().expect("sem erro") {
        shown.push(element.text().expect("imprime"));
    }
    shown
}

#[test]
fn the_powerset_comes_out_by_size_and_then_by_position() {
    let _gate = fresh();
    let powerset = Value::subset(Value::set(ints(&[3, 1, 2]), false));
    assert_eq!(
        listed(&powerset),
        [
            "{}",
            "{1}",
            "{2}",
            "{3}",
            "{1, 2}",
            "{1, 3}",
            "{2, 3}",
            "{1, 2, 3}"
        ]
    );
    assert_eq!(powerset.size().unwrap(), 8);
}

#[test]
fn the_last_domain_element_varies_fastest_in_a_set_of_functions() {
    let _gate = fresh();
    // "a" é internado antes de "b", e por isso vem antes na ordem dos elementos
    let (a, b) = (Value::string("a"), Value::string("b"));
    let functions = Value::set_of_fcns(
        Value::set(ints(&[2, 1]), false),
        Value::set(vec![b, a], false),
    );
    assert_eq!(
        listed(&functions),
        [
            r#"<<"a", "a">>"#,
            r#"<<"a", "b">>"#,
            r#"<<"b", "a">>"#,
            r#"<<"b", "b">>"#
        ]
    );
}

#[test]
fn the_last_field_varies_fastest_in_a_set_of_records() {
    let _gate = fresh();
    let records = Value::set_of_rcds(
        vec![tla_intern::intern("z"), tla_intern::intern("k")],
        vec![
            Value::set(ints(&[1, 2]), false),
            Value::set(ints(&[3, 4]), false),
        ],
        true,
    )
    .expect("sem nomes repetidos");
    assert_eq!(
        listed(&records),
        [
            "[z |-> 1, k |-> 3]",
            "[z |-> 1, k |-> 4]",
            "[z |-> 2, k |-> 3]",
            "[z |-> 2, k |-> 4]"
        ]
    );
}

#[test]
fn a_set_of_records_with_a_repeated_field_name_is_an_error() {
    let _gate = fresh();
    let x = tla_intern::intern("x");
    let error = Value::set_of_rcds(
        vec![x, x],
        vec![Value::set(vec![], true), Value::set(vec![], true)],
        false,
    )
    .expect_err("nome repetido");
    assert_eq!(
        error.message,
        "Field name x occurs multiple times in set of records."
    );
}

#[test]
fn the_union_of_enumerated_sets_is_computed_at_once() {
    let _gate = fresh();
    let inner = vec![
        Value::set(ints(&[2, 1]), false),
        Value::set(ints(&[3, 2]), false),
    ];
    let union = Value::union_of(Value::set(inner, false)).expect("sem erro");
    assert!(matches!(union, Value::Set(_)));
    assert_eq!(union.text().unwrap(), "{1, 2, 3}");
}

#[test]
fn enumerating_a_cup_of_something_that_is_not_a_set_is_an_error() {
    let _gate = fresh();
    let cup = Value::cup(Value::tuple(ints(&[1])), Value::set(ints(&[1]), false));
    let error = cup.elements().expect_err("não se enumera");
    assert_eq!(
        error.message,
        "Attempted to enumerate S \\cup T when S:\n<<1>>\nand T:\n{1}\nare not both enumerable"
    );
}

#[test]
fn the_size_of_the_powerset_overflows_at_31_elements() {
    let _gate = fresh();
    let powerset = Value::subset(Value::interval(1, 31));
    let error = powerset.size().expect_err("estoura");
    assert_eq!(error.code, 2178);
    assert_eq!(
        error.message,
        "Overflow when computing the number of elements in:\nSUBSET 1..31"
    );
    assert!(Value::subset(Value::interval(1, 30)).size().is_ok());
}

#[test]
fn set_of_fcns_compare_uses_size_without_materializing_unequal_spaces() {
    let _gate = fresh();
    let small = Value::set_of_fcns(Value::interval(0, 1), Value::interval(0, 2));
    let large = Value::set_of_fcns(Value::interval(0, 7), Value::interval(0, 2));
    let singleton = Value::set(vec![Value::tuple(vec![])], false);
    assert!(small.compare_to(&large).unwrap() < 0);
    assert!(large.compare_to(&small).unwrap() > 0);
    assert!(singleton.compare_to(&large).unwrap() < 0);
    assert!(large.compare_to(&singleton).unwrap() > 0);
    assert!(!singleton.equals(&large).unwrap());
    assert!(!large.equals(&singleton).unwrap());
    assert!(small.cached_set_enum().is_none());
    assert!(large.cached_set_enum().is_none());
}

#[test]
fn set_of_fcns_compare_preserves_equal_size_and_error_parity() {
    let _gate = fresh();
    let a = Value::set_of_fcns(Value::interval(1, 1), Value::interval(1, 2));
    let b = Value::set_of_fcns(Value::interval(1, 1), Value::interval(2, 3));
    assert!(a.compare_to(&b).unwrap() < 0);
    assert!(b.compare_to(&a).unwrap() > 0);
    assert!(a.cached_set_enum().is_some());
    assert!(b.cached_set_enum().is_some());

    let empty_dom_bad_range = Value::set_of_fcns(
        Value::set(vec![], true),
        Value::set(vec![Value::Int(1), Value::string("a")], false),
    );
    let two = Value::set(ints(&[1, 2]), true);
    assert!(empty_dom_bad_range.compare_to(&two).unwrap() < 0);

    let bad_dom = Value::set_of_fcns(
        Value::set(vec![Value::Int(1), Value::string("a")], false),
        Value::interval(0, 1),
    );
    assert!(bad_dom.compare_to(&two).is_err());
    assert!(two.compare_to(&bad_dom).is_err());
}

#[test]
fn set_of_fcns_with_subset_range_streams_normalized_without_materializing() {
    let _gate = fresh();
    let range = Value::subset(Value::interval(1, 2));
    let space = Value::set_of_fcns(Value::interval(1, 2), range);
    let mut iter = space
        .elements_ordered(true)
        .expect("ordered")
        .expect("enumerable");
    let mut streamed = Vec::new();
    while let Some(v) = iter.next_element().expect("next") {
        streamed.push(v);
    }
    assert!(space.cached_set_enum().is_none());
    assert_eq!(streamed.len(), 16);
    for pair in streamed.windows(2) {
        assert!(pair[0].compare_to(&pair[1]).expect("cmp") < 0);
    }
    let materialized = space.to_set_enum().expect("to_set_enum").expect("set");
    materialized.normalize().expect("norm");
    let mut eager_iter = materialized
        .elements_ordered(true)
        .expect("eager")
        .expect("enumerable");
    let mut eager = Vec::new();
    while let Some(v) = eager_iter.next_element().expect("next") {
        eager.push(v);
    }
    assert_eq!(streamed.len(), eager.len());
    for (a, b) in streamed.iter().zip(&eager) {
        assert!(a.equals(b).expect("eq"));
    }
}

#[test]
fn set_enum_member_tuple_matches_normalized_sets_without_allocating_tuples() {
    let _gate = fresh();
    let p1 = Value::tuple(vec![Value::Int(1), Value::string("a")]);
    let p2 = Value::tuple(vec![Value::Int(2), Value::string("b")]);
    let raw = Value::set(vec![p2.clone(), p1.clone()], false);
    let Value::Set(set) = &raw else {
        panic!("expected Set");
    };
    let one = Value::Int(1);
    let two = Value::Int(2);
    let three = Value::Int(3);
    let sa = Value::string("a");
    let sb = Value::string("b");
    assert_eq!(set.member_tuple(&[&one, &sa]).expect("unnorm"), None);
    set.normalize().expect("norm");
    assert_eq!(set.member_tuple(&[&one, &sa]).expect("hit1"), Some(true));
    assert_eq!(set.member_tuple(&[&two, &sb]).expect("hit2"), Some(true));
    assert_eq!(set.member_tuple(&[&one, &sb]).expect("miss1"), Some(false));
    assert_eq!(
        set.member_tuple(&[&three, &sa]).expect("miss2"),
        Some(false)
    );
    assert_eq!(
        set.member_tuple(&[&one, &sa, &two]).expect("arity"),
        Some(false)
    );
}

#[test]
fn fast_compare_and_equals_preserve_typed_models_records_and_functions() {
    let _gate = fresh();
    let untyped_a = Value::model("a");
    let untyped_b = Value::model("b");
    let typed_x = Value::model("T_x");
    let typed_y = Value::model("T_y");
    let typed_z = Value::model("U_z");
    assert!(untyped_a.compare_to(&untyped_b).expect("cmp") < 0);
    assert!(typed_x.compare_to(&typed_y).expect("same ty") < 0);
    assert!(typed_x.compare_to(&Value::Int(1)).expect("model<int") < 0);
    assert!(typed_x.equals(&Value::Int(1)).is_err());
    assert!(typed_x.equals(&typed_z).is_err());
    assert!(!untyped_a.equals(&Value::Int(1)).expect("untyped!=int"));
    assert!(Value::tuple(vec![typed_x.clone()])
        .equals(&Value::tuple(vec![typed_z.clone()]))
        .is_err());
    assert!(!Value::tuple(vec![typed_x.clone()])
        .equals(&Value::tuple(vec![typed_y.clone()]))
        .expect("same ty tuple"));

    let k1 = tla_intern::intern("proc");
    let k2 = tla_intern::intern("idx");
    let r1 = Value::record(vec![k1, k2], vec![untyped_a.clone(), Value::Int(1)], false);
    let r2 = Value::record(vec![k1, k2], vec![untyped_a.clone(), Value::Int(2)], false);
    let r3 = Value::record(vec![k1, k2], vec![untyped_b.clone(), Value::Int(1)], false);
    assert!(r1.compare_to(&r2).expect("r1<r2") < 0);
    assert!(r2.compare_to(&r3).expect("r2<r3") < 0);
    assert!(r1.equals(&r1).expect("r1==r1"));
    assert!(!r1.equals(&r2).expect("r1!=r2"));

    let dom = vec![Value::Int(1), Value::Int(2)];
    let f1 = Value::fcn(dom.clone(), vec![Value::Bool(false), Value::Int(1)], true);
    let f2 = Value::fcn(dom, vec![Value::Bool(false), Value::Int(2)], true);
    assert!(f1.compare_to(&f2).expect("f1<f2") < 0);
    assert!(!f1.equals(&f2).expect("f1!=f2"));
    assert!(f1.equals(&f1).expect("f1==f1"));
}
