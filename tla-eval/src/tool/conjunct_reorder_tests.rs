use std::collections::HashSet;

use tla_sema::graph::Nid;

use super::conjunct_reorder::{schedule_def_use, ConjunctDeps};
use super::conjunct_reorder_guard::is_impure_op_name;

fn deps(defs: &[u32], uses: &[u32]) -> ConjunctDeps {
    deps_may(defs, defs, uses)
}

fn deps_may(defs: &[u32], may_defs: &[u32], uses: &[u32]) -> ConjunctDeps {
    ConjunctDeps {
        defs: defs.iter().copied().map(Nid).collect(),
        may_defs: may_defs.iter().copied().map(Nid).collect(),
        uses: uses.iter().copied().map(Nid).collect(),
        has_partial: false,
        has_guard: false,
    }
}

#[test]
fn already_ordered_returns_none() {
    let items = vec![deps(&[1], &[]), deps(&[], &[1])];
    assert_eq!(schedule_def_use(&items, &HashSet::new()), None);
}

#[test]
fn guard_before_def_is_reordered() {
    let items = vec![deps(&[], &[1]), deps(&[1], &[])];
    assert_eq!(schedule_def_use(&items, &HashSet::new()), Some(vec![1, 0]));
}

#[test]
fn three_stage_chain_resolves_in_dependency_order() {
    let items = vec![deps(&[3], &[2]), deps(&[2], &[1]), deps(&[1], &[])];
    assert_eq!(
        schedule_def_use(&items, &HashSet::new()),
        Some(vec![2, 1, 0])
    );
}

#[test]
fn cyclic_deps_keep_every_conjunct_without_dropping() {
    let items = vec![deps(&[1], &[2]), deps(&[2], &[1])];
    assert_eq!(schedule_def_use(&items, &HashSet::new()), None);
    let with_ready = vec![deps(&[1], &[2]), deps(&[2], &[1]), deps(&[3], &[])];
    assert_eq!(schedule_def_use(&with_ready, &HashSet::new()), None);
}

#[test]
fn prebound_var_satisfies_use_without_reordering() {
    let items = vec![deps(&[], &[1]), deps(&[2], &[])];
    let bound: HashSet<Nid> = [Nid(1)].into_iter().collect();
    assert_eq!(schedule_def_use(&items, &bound), None);
}

#[test]
fn non_enumerable_guard_waits_for_definition() {
    let items = vec![deps(&[], &[1]), deps(&[1], &[])];
    assert_eq!(schedule_def_use(&items, &HashSet::new()), Some(vec![1, 0]));
}

#[test]
fn impure_names_include_random_family() {
    for name in [
        "Print",
        "PrintT",
        "TLCSet",
        "TLCGet",
        "Assert",
        "RandomElement",
        "RandomSubset",
        "RandomSetOfSubsets",
        "RandomSubsetSet",
        "JavaTime",
        "TLCEval",
    ] {
        assert!(is_impure_op_name(name), "{name}");
    }
    assert!(!is_impure_op_name("Next"));
}

#[test]
fn schedule_does_not_hoist_def_over_earlier_may_def() {
    let items = vec![deps_may(&[], &[2], &[]), deps(&[1], &[2]), deps(&[2], &[])];
    assert_eq!(schedule_def_use(&items, &HashSet::new()), None);
    let blocked = vec![deps_may(&[], &[2], &[9]), deps(&[2], &[])];
    assert_eq!(schedule_def_use(&blocked, &HashSet::new()), None);
    let disj_may = vec![deps_may(&[], &[2], &[9]), deps(&[2], &[]), deps(&[9], &[])];
    assert_eq!(
        schedule_def_use(&disj_may, &HashSet::new()),
        Some(vec![2, 0, 1])
    );
}

#[test]
fn schedule_does_not_hoist_zero_def_guard_ahead_of_unscheduled() {
    let items = vec![deps_may(&[], &[], &[1]), deps(&[], &[]), deps(&[1], &[])];
    assert_eq!(
        schedule_def_use(&items, &HashSet::new()),
        Some(vec![2, 0, 1])
    );
    let mut partial = deps(&[9], &[]);
    partial.has_partial = true;
    let mut guard = deps(&[], &[1]);
    guard.has_guard = true;
    let blocked_partial = vec![guard, partial, deps(&[1], &[])];
    assert_eq!(
        schedule_def_use(&blocked_partial, &HashSet::new()),
        Some(vec![2, 0, 1])
    );
}

#[test]
fn schedule_does_not_hoist_partial_past_may_bound_guard() {
    let mut partial = deps(&[2], &[]);
    partial.has_partial = true;
    let items = vec![
        deps_may(&[], &[3], &[]),
        deps(&[], &[3]),
        deps(&[3], &[2]),
        partial,
    ];
    assert_eq!(schedule_def_use(&items, &HashSet::new()), None);
}
