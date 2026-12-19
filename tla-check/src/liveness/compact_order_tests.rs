use tla_eval::context::Context;
use tla_sema::graph::Nid;

use super::be_graph::BEGraph;
use super::bt_graph::{from_behavior, product, CheckBits};
use super::compact_graph::{CompactBehaviorGraph, CompactStep};
use super::compact_product::{build_compact_from_behavior, build_compact_product};
use super::compact_view::{CompactProductView, ProductView};
use super::live_check::LiveWorker;
use super::solution::process_liveness;
use super::LiveExpr;

fn state(value: u32) -> LiveExpr {
    LiveExpr::State(Nid(value), Context::empty(), 0, None)
}

fn action(value: u32) -> LiveExpr {
    LiveExpr::Action(Nid(value), Context::empty(), 0, None)
}

fn bits(values: &[bool]) -> Vec<CheckBits> {
    values
        .iter()
        .map(|&value| CheckBits::from_bools(&[value]))
        .collect()
}

fn step(
    graph: &mut CompactBehaviorGraph,
    from: u64,
    targets: &[u64],
    acts: &[bool],
    cons: &[bool],
) {
    let generation: Vec<u32> = (0..targets.len() as u32).collect();
    step_with(graph, (from, targets, acts, &generation), cons);
}

fn step_with(graph: &mut CompactBehaviorGraph, step: Step<'_>, cons: &[bool]) {
    let (from, targets, acts, generation) = step;
    let consistent: Vec<CheckBits> = targets
        .iter()
        .map(|_| CheckBits::from_bools(cons))
        .collect();
    graph.record_step(CompactStep {
        current_fp: from,
        state_bits: &[CheckBits::from_bools(&[false])],
        target_fps: targets,
        per_solution_actions: &[bits(acts)],
        per_solution_consistent: &[consistent],
        generation,
        has_dup_fp: true,
    });
}

fn links(view: &CompactProductView<'_>, node: usize) -> Vec<(usize, bool)> {
    (0..view.link_count(node))
        .map(|pos| {
            (
                view.link_target(node, pos),
                view.link_has_check(node, pos, 0),
            )
        })
        .collect()
}

type Step<'a> = (u64, &'a [u64], &'a [bool], &'a [u32]);

fn be_graph(steps: &[(u64, &[u64], &[bool])], cons: &[bool]) -> BEGraph {
    let generations: Vec<Vec<u32>> = steps
        .iter()
        .map(|&(_, targets, _)| (0..targets.len() as u32).collect())
        .collect();
    let with: Vec<Step<'_>> = steps
        .iter()
        .zip(&generations)
        .map(|(&(from, targets, acts), generation)| (from, targets, acts, &generation[..]))
        .collect();
    be_graph_with(&with, cons)
}

fn be_graph_with(steps: &[Step<'_>], cons: &[bool]) -> BEGraph {
    let mut be = BEGraph::new();
    let init = be.find_or_add(steps[0].0, -1);
    be.add_init_node(init);
    for &(from, targets, acts, generation) in steps {
        let node = be.find_or_add(from, -1);
        be.node_mut(node).set_checks(&[false]);
        for (&target, &act) in targets.iter().zip(acts) {
            be.find_or_add(target, -1);
            be.node_mut(node)
                .add_instance(target, -1, vec![act], cons.to_vec());
        }
        be.node_mut(node)
            .set_generation_order(generation.iter().map(|&pos| pos as usize).collect());
        be.set_done(node);
    }
    be
}

#[test]
fn parallel_edges_merge_only_when_the_target_was_expanded_first() {
    let formula = LiveExpr::All(Box::new(LiveExpr::Even(Box::new(action(1)))));
    let solutions = process_liveness(&formula).expect("valid action solution");
    let worker = LiveWorker::new(solutions.clone());
    let steps: [(u64, &[u64], &[bool]); 3] = [
        (10, &[30, 20], &[false, false]),
        (20, &[30, 30], &[true, false]),
        (30, &[20, 20], &[true, false]),
    ];
    let mut compact = CompactBehaviorGraph::from_solutions(&solutions, false);
    compact.add_init(10, &[CheckBits::from_bools(&[false])]);
    for &(from, targets, acts) in &steps {
        step(&mut compact, from, targets, acts, &[]);
    }
    assert_eq!(compact.expansion_order(), vec![0, 2, 1]);
    let built = build_compact_from_behavior(&compact, 0);
    let view = CompactProductView::new(&compact, 0, &built);
    assert_eq!(links(&view, 2), vec![(1, true), (1, false)]);
    assert_eq!(links(&view, 1), vec![(2, true)]);

    let be = be_graph(&steps, &[]);
    let reference = from_behavior(&be);
    for node in 0..3 {
        let expected: Vec<(usize, bool)> = reference
            .node(node)
            .links
            .iter()
            .map(|link| (link.target, link.checks.at(0)))
            .collect();
        assert_eq!(links(&view, node), expected, "node {node}");
    }
    for final_check in [true, false] {
        assert_eq!(
            worker.check_compact_solution(0, &compact, final_check),
            worker.check_solution(0, &be, final_check)
        );
    }
}

#[test]
fn tableau_links_keep_the_first_edge_to_each_product_node() {
    let formula = LiveExpr::Conj(vec![
        LiveExpr::Even(Box::new(state(1))),
        LiveExpr::All(Box::new(LiveExpr::Even(Box::new(action(2))))),
    ]);
    let solutions = process_liveness(&formula).expect("valid tableau solution");
    let worker = LiveWorker::new(solutions.clone());
    let tableau = solutions[0].tableau().expect("has tableau");
    let cons = vec![true; tableau.len()];
    let steps: [(u64, &[u64], &[bool]); 3] = [
        (100, &[300, 200], &[false, false]),
        (200, &[300, 300, 200, 200], &[true, false, true, false]),
        (300, &[200, 200], &[true, false]),
    ];
    let mut compact = CompactBehaviorGraph::from_solutions(&solutions, false);
    compact.add_init(100, &[CheckBits::from_bools(&[false])]);
    for &(from, targets, acts) in &steps {
        step(&mut compact, from, targets, acts, &cons);
    }
    let built = build_compact_product(&compact, 0, tableau, solutions[0].state_bin());
    let view = CompactProductView::new(&compact, 0, &built);
    let be = be_graph(&steps, &cons);
    let reference = product(&be, tableau, solutions[0].state_bin());
    assert_eq!(view.node_count(), reference.nodes().len());
    let mut linked = 0;
    for node in 0..view.node_count() {
        let got = links(&view, node);
        let mut targets: Vec<usize> = got.iter().map(|&(target, _)| target).collect();
        targets.sort_unstable();
        targets.dedup();
        assert_eq!(targets.len(), got.len(), "node {node}: {got:?}");
        if view.node_state(node) == 1 && view.node_tableau(node) == 1 {
            assert_eq!(got.len(), 2, "node {node}: {got:?}");
            assert!(got.iter().all(|&(_, act)| act), "node {node}: {got:?}");
            linked += got.len();
        }
        let expected: Vec<(usize, bool)> = reference
            .node(node)
            .links
            .iter()
            .map(|link| (link.target, link.checks.at(0)))
            .collect();
        assert_eq!(got, expected, "node {node}");
    }
    assert!(linked > 0);
    assert_eq!(
        worker.check_compact_solution(0, &compact, true),
        worker.check_solution(0, &be, true)
    );
}

#[test]
fn a_private_self_loop_takes_the_stutter_even_when_a_permuted_edge_follows_it() {
    let formula = LiveExpr::Conj(vec![
        LiveExpr::Even(Box::new(state(1))),
        LiveExpr::All(Box::new(LiveExpr::Even(Box::new(action(2))))),
    ]);
    let solutions = process_liveness(&formula).expect("valid tableau solution");
    let worker = LiveWorker::new(solutions.clone());
    let tableau = solutions[0].tableau().expect("has tableau");
    let cons = vec![true; tableau.len()];
    let steps: [Step<'_>; 3] = [
        (100, &[300, 200], &[false, false], &[0, 1]),
        (200, &[200, 200, 300], &[true, false, false], &[1, 2, 0]),
        (300, &[200, 200], &[false, false], &[0, 1]),
    ];
    let mut compact = CompactBehaviorGraph::from_solutions(&solutions, true);
    compact.add_init(100, &[CheckBits::from_bools(&[false])]);
    for &step in &steps {
        step_with(&mut compact, step, &cons);
    }
    let built = build_compact_product(&compact, 0, tableau, solutions[0].state_bin());
    let view = CompactProductView::new(&compact, 0, &built);
    let be = be_graph_with(&steps, &cons);
    let reference = product(&be, tableau, solutions[0].state_bin());
    assert_eq!(view.node_count(), reference.nodes().len());
    let mut self_loops = 0;
    for node in 0..view.node_count() {
        let got = links(&view, node);
        for &(target, act) in &got {
            if view.node_state(node) == 2 && view.node_state(target) == 2 {
                assert!(act, "node {node}: {got:?}");
                self_loops += 1;
            }
        }
        let expected: Vec<(usize, bool)> = reference
            .node(node)
            .links
            .iter()
            .map(|link| (link.target, link.checks.at(0)))
            .collect();
        assert_eq!(got, expected, "node {node}");
    }
    assert!(self_loops > 0);
    assert_eq!(
        worker.check_compact_solution(0, &compact, true),
        worker.check_solution(0, &be, true)
    );
}

#[test]
fn a_second_record_merges_edges_to_states_expanded_before_it() {
    let formula = LiveExpr::All(Box::new(LiveExpr::Even(Box::new(action(1)))));
    let solutions = process_liveness(&formula).expect("valid action solution");
    let mut compact = CompactBehaviorGraph::from_solutions(&solutions, false);
    compact.add_init(10, &[CheckBits::from_bools(&[false])]);
    step(&mut compact, 10, &[20], &[false], &[]);
    step(&mut compact, 20, &[10], &[true], &[]);
    step(&mut compact, 10, &[20, 10], &[true, false], &[]);
    step(&mut compact, 10, &[10, 30], &[true, true], &[]);
    let built = build_compact_from_behavior(&compact, 0);
    let view = CompactProductView::new(&compact, 0, &built);
    assert_eq!(links(&view, 0), vec![(1, false), (0, false), (2, true)]);
    assert_eq!(links(&view, 1), vec![(0, true)]);
}
