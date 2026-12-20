use tla_eval::context::Context;
use tla_sema::graph::Nid;

use super::bt_graph::CheckBits;
use super::compact_graph::{CompactBehaviorGraph, CompactStep};
use super::compact_product::{build_compact_product, build_compact_product_with};
use super::compact_view::{CompactProductView, ProductView};
use super::late_states::{LateProfile, LateStates, LateSuccessor};
use super::solution::{process_liveness, OrderOfSolution};
use super::LiveExpr;

const STEPS: [(u64, &[u64], &[bool]); 3] = [
    (100, &[300, 200, 100], &[false, false, false]),
    (200, &[300, 100, 200], &[false, false, false]),
    (300, &[100, 200, 300], &[false, false, false]),
];

struct FixedLate {
    state_bit: bool,
    successor_fp: Option<u64>,
    edges: usize,
    profiles: usize,
    concrete: bool,
    released: bool,
    unknown: Vec<u64>,
    expanding: Vec<usize>,
    fail_after: Option<usize>,
}

impl FixedLate {
    fn new(state_bit: bool, successor_fp: Option<u64>, concrete: bool) -> Self {
        Self {
            state_bit,
            successor_fp,
            edges: 0,
            profiles: 0,
            concrete,
            released: false,
            unknown: Vec::new(),
            expanding: Vec::new(),
            fail_after: None,
        }
    }
}

impl LateStates for FixedLate {
    fn edge_successor(&mut self, _: &CompactBehaviorGraph, _: usize, _: usize) -> Option<u64> {
        self.edges += 1;
        self.concrete.then_some(7)
    }

    fn profile(&mut self, _: &CompactBehaviorGraph, _: usize, handle: u64) -> Option<LateProfile> {
        self.profiles += 1;
        assert_eq!(handle, 7);
        let successors = self
            .successor_fp
            .map(|fp| LateSuccessor {
                fp,
                actions: CheckBits::from_bools(&[true]),
                consistent: CheckBits::from_bools(&[true; 8]),
                handle: 7,
            })
            .into_iter()
            .collect();
        Some(LateProfile {
            state_bits: CheckBits::from_bools(&[self.state_bit]),
            stutter_actions: CheckBits::from_bools(&[true]),
            successors,
        })
    }

    fn release(&mut self) {
        self.released = true;
    }

    fn state_expanding(&mut self, state: usize) {
        self.expanding.push(state);
    }

    fn unknown_successor(&mut self, fp: u64) {
        self.unknown.push(fp);
    }

    fn failed(&self) -> bool {
        self.fail_after.is_some_and(|limit| self.profiles >= limit)
    }
}

fn state(value: u32) -> LiveExpr {
    LiveExpr::State(Nid(value), Context::empty(), 0, None)
}

fn action(value: u32) -> LiveExpr {
    LiveExpr::Action(Nid(value), Context::empty(), 0, None)
}

fn solutions() -> Vec<OrderOfSolution> {
    let formula = LiveExpr::Conj(vec![
        LiveExpr::Even(Box::new(state(1))),
        LiveExpr::All(Box::new(LiveExpr::Even(Box::new(action(2))))),
    ]);
    process_liveness(&formula).expect("valid tableau solution")
}

fn behavior(solutions: &[OrderOfSolution]) -> CompactBehaviorGraph {
    let width = solutions[0].tableau().expect("has tableau").len();
    let mut graph = CompactBehaviorGraph::from_solutions(solutions, true);
    graph.add_init(100, &[CheckBits::from_bools(&[false])]);
    for &(from, targets, acts) in &STEPS {
        let generation: Vec<u32> = (0..targets.len() as u32).collect();
        let actions: Vec<CheckBits> = acts.iter().map(|&a| CheckBits::from_bools(&[a])).collect();
        let consistent: Vec<CheckBits> = targets
            .iter()
            .map(|_| CheckBits::from_bools(&vec![true; width]))
            .collect();
        graph.record_step(CompactStep {
            current_fp: from,
            state_bits: &[CheckBits::from_bools(&[false])],
            target_fps: targets,
            per_solution_actions: &[actions],
            per_solution_consistent: &[consistent],
            generation: &generation,
            has_dup_fp: true,
        });
    }
    graph
}

fn links(view: &CompactProductView<'_>) -> Vec<Vec<(usize, bool)>> {
    (0..view.node_count())
        .map(|node| {
            (0..view.link_count(node))
                .map(|pos| {
                    (
                        view.link_target(node, pos),
                        view.link_has_check(node, pos, 0),
                    )
                })
                .collect()
        })
        .collect()
}

#[test]
fn a_late_node_takes_the_state_checks_and_the_links_of_its_concrete_state() {
    let solutions = solutions();
    let tableau = solutions[0].tableau().expect("has tableau");
    let graph = behavior(&solutions);
    let mut late = FixedLate::new(true, None, true);
    let state_bin = solutions[0].state_bin();
    let built = build_compact_product_with(&graph, 0, tableau, state_bin, Some(&mut late));
    let view = CompactProductView::new(&graph, 0, &built);
    assert!(late.edges > 0);
    assert!(late.profiles >= late.edges);
    assert!(late.released);
    let mut concrete = 0;
    for (node, got) in links(&view).iter().enumerate() {
        if !view.state_has_check(node, 0) {
            continue;
        }
        concrete += 1;
        for &(target, act) in got {
            assert_eq!(
                view.node_state(target),
                view.node_state(node),
                "node {node}"
            );
            assert!(act, "node {node}: {got:?}");
        }
    }
    assert!(concrete > 0);
}

#[test]
fn a_late_successor_of_a_concrete_state_is_looked_up_by_its_fingerprint() {
    let solutions = solutions();
    let tableau = solutions[0].tableau().expect("has tableau");
    let graph = behavior(&solutions);
    let mut late = FixedLate::new(false, Some(200), true);
    let state_bin = solutions[0].state_bin();
    let built = build_compact_product_with(&graph, 0, tableau, state_bin, Some(&mut late));
    let view = CompactProductView::new(&graph, 0, &built);
    let target_state = graph.node_of_fp(200).expect("200 is a state");
    let reached = links(&view)
        .iter()
        .flatten()
        .any(|&(target, act)| act && view.node_state(target) == target_state);
    assert!(reached);
}

#[test]
fn a_late_source_without_concrete_states_keeps_the_stored_product() {
    let solutions = solutions();
    let tableau = solutions[0].tableau().expect("has tableau");
    let graph = behavior(&solutions);
    let state_bin = solutions[0].state_bin();
    let stored = build_compact_product(&graph, 0, tableau, state_bin);
    let mut late = FixedLate::new(true, None, false);
    let built = build_compact_product_with(&graph, 0, tableau, state_bin, Some(&mut late));
    assert!(late.edges > 0);
    assert_eq!(late.profiles, 0);
    let stored_view = CompactProductView::new(&graph, 0, &stored);
    let view = CompactProductView::new(&graph, 0, &built);
    assert_eq!(links(&view), links(&stored_view));
    assert!(built.late.is_none());
}

#[test]
fn a_concrete_successor_outside_the_graph_is_reported_to_the_port() {
    let solutions = solutions();
    let tableau = solutions[0].tableau().expect("has tableau");
    let graph = behavior(&solutions);
    let mut late = FixedLate::new(false, Some(999), true);
    let state_bin = solutions[0].state_bin();
    build_compact_product_with(&graph, 0, tableau, state_bin, Some(&mut late));
    assert!(graph.node_of_fp(999).is_none());
    assert!(!late.unknown.is_empty());
    assert!(late.unknown.iter().all(|&fp| fp == 999));
}

#[test]
fn the_port_hears_each_expanded_state_in_the_expansion_order() {
    let solutions = solutions();
    let tableau = solutions[0].tableau().expect("has tableau");
    let graph = behavior(&solutions);
    let mut late = FixedLate::new(false, None, true);
    let state_bin = solutions[0].state_bin();
    build_compact_product_with(&graph, 0, tableau, state_bin, Some(&mut late));
    let order: Vec<usize> = graph
        .expansion_order()
        .into_iter()
        .map(|s| s as usize)
        .collect();
    assert_eq!(late.expanding, order);
}

#[test]
fn a_failed_port_stops_the_product_build_after_the_failing_state() {
    let solutions = solutions();
    let tableau = solutions[0].tableau().expect("has tableau");
    let graph = behavior(&solutions);
    let mut late = FixedLate::new(true, None, true);
    late.fail_after = Some(1);
    let state_bin = solutions[0].state_bin();
    build_compact_product_with(&graph, 0, tableau, state_bin, Some(&mut late));
    let total = graph.expansion_order().len();
    assert!(late.expanding.len() < total, "{:?}", late.expanding);
    assert!(late.released);
}
