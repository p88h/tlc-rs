use crate::source;
use crate::value::Value;

struct Recording;

impl Recording {
    fn on() -> Recording {
        source::begin();
        Recording
    }
}

impl Drop for Recording {
    fn drop(&mut self) {
        source::end();
    }
}

fn norm_ints(xs: &[i32]) -> Value {
    let set = Value::set(xs.iter().copied().map(Value::Int).collect(), false);
    set.normalize().expect("normalize");
    set
}

#[test]
fn reducible_cup_normalized_single_element_inserts_sorted() {
    let base = norm_ints(&[2, 5, 8]);
    let at_start = base.reducible_cup(&norm_ints(&[1])).expect("cup start");
    assert!(at_start.is_normalized());
    assert_eq!(at_start.text().expect("text"), "{1, 2, 5, 8}");

    let at_mid = base.reducible_cup(&norm_ints(&[4])).expect("cup mid");
    assert!(at_mid.is_normalized());
    assert_eq!(at_mid.text().expect("text"), "{2, 4, 5, 8}");

    let at_end = base.reducible_cup(&norm_ints(&[9])).expect("cup end");
    assert!(at_end.is_normalized());
    assert_eq!(at_end.text().expect("text"), "{2, 5, 8, 9}");

    let existing = base.reducible_cup(&norm_ints(&[5])).expect("cup dup");
    assert!(existing.is_normalized());
    assert_eq!(existing.text().expect("text"), "{2, 5, 8}");
}

#[test]
fn reducible_cup_normalized_multi_element_merges_sorted_and_dedups() {
    let left = norm_ints(&[2, 6, 10]);
    let right = Value::set(
        vec![
            Value::Int(12),
            Value::Int(4),
            Value::Int(6),
            Value::Int(1),
            Value::Int(4),
            Value::Int(7),
            Value::Int(8),
        ],
        false,
    );
    let merged = left.reducible_cup(&right).expect("cup multi");
    assert!(merged.is_normalized());
    assert_eq!(merged.text().expect("text"), "{1, 2, 4, 6, 7, 8, 10, 12}");

    let empty = Value::set(Vec::new(), true);
    let same = left.reducible_cup(&empty).expect("cup empty");
    assert!(same.is_normalized());
    assert_eq!(same.text().expect("text"), "{2, 6, 10}");
}

#[test]
fn reducible_cup_recording_returns_distinct_object_for_subset() {
    let _recording = Recording::on();
    let left = source::mark(norm_ints(&[1, 2, 3]), 42);
    let right = norm_ints(&[2]);
    let out = left.reducible_cup(&right).expect("cup subset");
    assert!(out.is_normalized());
    assert_eq!(out.text().expect("text"), "{1, 2, 3}");
    assert_eq!(source::origin_of(&left), Some(42));
    assert_eq!(source::origin_of(&out), None);

    let out_empty = left
        .reducible_cup(&Value::set(Vec::new(), true))
        .expect("cup empty");
    assert_eq!(source::origin_of(&out_empty), None);
}

#[test]
fn reducible_cup_incomparable_error_matches_member_exactly() {
    let _gate = tla_intern::exclusive();
    let left = norm_ints(&[1, 2, 3]);
    let bad = Value::Str(tla_intern::intern("a"));
    let right = Value::set(vec![bad.clone()], true);

    let cup_err = left.reducible_cup(&right).expect_err("must fail");
    let mem_err = left.member(&bad).expect_err("must fail");
    assert_eq!(cup_err.message, mem_err.message);
}

#[test]
fn is_subset_eq_normalized_fast_path_and_errors() {
    let _gate = tla_intern::exclusive();
    let sub = norm_ints(&[2, 4]);
    let sup = norm_ints(&[1, 2, 3, 4, 5]);
    let miss = norm_ints(&[2, 6]);
    let empty = Value::set(Vec::new(), true);

    assert_eq!(sub.is_subset_eq(&sup).expect("subset"), Some(true));
    assert_eq!(empty.is_subset_eq(&sup).expect("empty sub"), Some(true));
    assert_eq!(empty.is_subset_eq(&empty).expect("empty empty"), Some(true));
    assert_eq!(miss.is_subset_eq(&sup).expect("not subset"), Some(false));
    assert_eq!(
        sup.is_subset_eq(&empty).expect("nonempty empty"),
        Some(false)
    );

    let bad_set = Value::set(vec![Value::Str(tla_intern::intern("x"))], true);
    let _recording = Recording::on();
    let marked_sup = source::mark(sup.clone(), 99);
    let err = bad_set.is_subset_eq(&marked_sup).expect_err("must fail");
    assert_eq!(err.origins, vec![99]);
}
