use tla_eval::context::Context;
use tla_sema::graph::Nid;

use super::index::ProductIndex;
use super::*;

fn state(value: u32) -> LiveExpr {
    LiveExpr::State(Nid(value), Context::empty(), 0, None)
}

fn enabled(value: u32) -> LiveExpr {
    LiveExpr::StateEnabled(Nid(value), Context::empty(), 0, None)
}

fn one_node_tableau(positive: LiveExpr, negative: LiveExpr) -> TBGraph {
    let formula = LiveExpr::All(Box::new(LiveExpr::Conj(vec![
        positive,
        LiveExpr::Neg(Box::new(negative)),
    ])));
    let tableau = TBGraph::new(&formula);
    assert_eq!(tableau.len(), 1);
    assert_eq!(tableau.get_init_cnt(), 1);
    tableau
}

fn predicate_behavior() -> BEGraph {
    let mut behavior = BEGraph::new();
    let matching = behavior.find_or_add(10, -1);
    let positive_false = behavior.find_or_add(20, -1);
    let negative_true = behavior.find_or_add(30, -1);
    behavior.node_mut(matching).set_checks(&[true, false]);
    behavior
        .node_mut(positive_false)
        .set_checks(&[false, false]);
    behavior.node_mut(negative_true).set_checks(&[true, true]);
    behavior
        .node_mut(matching)
        .add_instance(20, -1, Vec::new(), vec![false]);
    behavior
        .node_mut(matching)
        .add_instance(30, -1, Vec::new(), vec![false]);
    behavior.add_init_node(matching);
    behavior
}

#[test]
fn check_bits_and_masks_cover_inline_and_heap_ranges() {
    let mut flags = vec![false; 130];
    flags[0] = true;
    flags[63] = true;
    flags[64] = true;
    flags[129] = true;
    let heap = CheckBits::from_bools(&flags);
    assert!(heap.at(0) && heap.at(63) && heap.at(64) && heap.at(129));
    assert!(!heap.at(1) && !heap.at(65) && !heap.at(200));
    let mask_ok = CheckMask::from_indices(&[0, 64, 129]);
    let mask_fail = CheckMask::from_indices(&[0, 65]);
    assert!(mask_ok.passes(&heap));
    assert!(!mask_fail.passes(&heap));
    assert!(CheckMask::from_indices(&[1, 65]).passes_none(&heap));
    assert!(!CheckMask::from_indices(&[1, 64]).passes_none(&heap));

    let inline = CheckBits::from_bools(&[true, false, true, false]);
    assert_eq!(inline, CheckBits::from_bools(&[true, false, true]));
    assert!(CheckMask::from_indices(&[0, 2]).passes(&inline));
    assert!(!CheckMask::from_indices(&[0, 1]).passes(&inline));
    assert!(!mask_ok.passes(&inline));
}

#[test]
fn product_index_handles_dense_identity_and_sparse_spill() {
    let mut dense = ProductIndex::new(4, 3);
    assert_eq!(dense.get(2, 1), None);
    dense.insert(2, 1, 7);
    assert_eq!(dense.get(2, 1), Some(7));
    dense.insert(9, 5, 11);
    assert_eq!(dense.get(2, 1), Some(7));
    assert_eq!(dense.get(9, 5), Some(11));

    let id = ProductIndex::identity(3);
    assert_eq!(id.get(2, 0), Some(2));
    assert_eq!(id.get(3, 0), None);
    assert_eq!(id.get(1, 1), None);
}

#[test]
fn product_requires_positive_and_negated_predicates_including_enabled() {
    let tableaux = [
        one_node_tableau(state(1), state(2)),
        one_node_tableau(enabled(1), enabled(2)),
    ];
    for tableau in tableaux {
        let behavior = predicate_behavior();
        let graph = product(&behavior, &tableau, tableau.state_leaves());
        assert_eq!(graph.nodes().len(), 1);
        assert_eq!(graph.node_index(0, 0), Some(0));
        assert_eq!(graph.node_index(1, 0), None);
        assert_eq!(graph.node_index(2, 0), None);
        assert!(graph.node(0).links.is_empty());
    }
}

#[test]
fn product_links_init_nodes_and_scc_follow_both_graphs() {
    let tableau = one_node_tableau(state(1), state(2));
    let mut behavior = BEGraph::new();
    let first = behavior.find_or_add(10, -1);
    let second = behavior.find_or_add(20, -1);
    behavior.node_mut(first).set_checks(&[true, false]);
    behavior.node_mut(second).set_checks(&[true, false]);
    behavior
        .node_mut(first)
        .add_instance(20, -1, vec![true, false], vec![true]);
    behavior
        .node_mut(second)
        .add_instance(10, -1, vec![false, true], vec![true]);
    behavior.add_init_node(first);
    behavior.add_init_node(second);

    let graph = product(&behavior, &tableau, tableau.state_leaves());
    assert_eq!(graph.nodes().len(), 2);
    assert_eq!((graph.node(0).state, graph.node(0).tableau), (0, 0));
    assert_eq!((graph.node(1).state, graph.node(1).tableau), (1, 0));
    assert_eq!(graph.node(0).links.len(), 1);
    assert_eq!(graph.node(0).links[0].target, 1);
    assert_eq!(
        graph.node(0).links[0].checks,
        CheckBits::from_bools(&[true, false])
    );
    assert_eq!(graph.node(1).links[0].target, 0);
    assert_eq!(
        graph.node(1).links[0].checks,
        CheckBits::from_bools(&[false, true])
    );
    assert_eq!(graph.init_nodes(), &[0, 1]);
    assert_eq!(graph.node_index(1, 0), Some(1));

    let scc = graph.scc();
    assert_eq!(scc.component_count(), 1);
    assert_eq!(scc.components(), &[vec![1, 0]]);
    assert!(!scc.is_trivial(0));
}

fn self_loop_product(link_checks: Vec<bool>) -> (BEGraph, TBGraph, BTGraph) {
    let tableau = one_node_tableau(state(1), state(2));
    let mut behavior = BEGraph::new();
    let state = behavior.find_or_add(10, -1);
    behavior.node_mut(state).set_checks(&[true, false]);
    behavior
        .node_mut(state)
        .add_instance(10, -1, link_checks, vec![true]);
    behavior.add_init_node(state);
    let graph = product(&behavior, &tableau, tableau.state_leaves());
    (behavior, tableau, graph)
}

#[test]
fn acceptance_rejects_a_false_ae_state() {
    let (behavior, tableau, graph) = self_loop_product(Vec::new());
    let pem = PossibleErrorModel {
        ae_state: vec![1],
        ..PossibleErrorModel::default()
    };
    assert!(!is_counterexample(
        &behavior,
        Some(&tableau),
        &graph,
        &[0],
        &pem,
        &[]
    ));
}

#[test]
fn acceptance_uses_only_true_internal_ae_action_links() {
    let tableau = one_node_tableau(state(1), state(2));
    let mut behavior = BEGraph::new();
    let first = behavior.find_or_add(10, -1);
    let second = behavior.find_or_add(20, -1);
    behavior.node_mut(first).set_checks(&[true, false]);
    behavior.node_mut(second).set_checks(&[true, false]);
    behavior
        .node_mut(first)
        .add_instance(10, -1, vec![false], vec![true]);
    behavior
        .node_mut(first)
        .add_instance(20, -1, vec![true], vec![true]);
    behavior
        .node_mut(second)
        .add_instance(20, -1, vec![true], vec![true]);
    behavior.add_init_node(first);
    let graph = product(&behavior, &tableau, tableau.state_leaves());
    let pem = PossibleErrorModel {
        ae_action: vec![0],
        ..PossibleErrorModel::default()
    };
    assert!(!is_counterexample(
        &behavior,
        Some(&tableau),
        &graph,
        &[0],
        &pem,
        &[]
    ));
}

#[test]
fn acceptance_filters_links_that_fail_ea_action_eligibility() {
    let (behavior, tableau, graph) = self_loop_product(vec![false, true]);
    let pem = PossibleErrorModel {
        ea_action: vec![0],
        ae_action: vec![1],
        ..PossibleErrorModel::default()
    };
    assert!(!is_counterexample(
        &behavior,
        Some(&tableau),
        &graph,
        &[0],
        &pem,
        &[]
    ));
}

#[test]
fn acceptance_returns_true_when_all_checks_pass() {
    let tableau = one_node_tableau(state(1), state(2));
    let mut behavior = BEGraph::new();
    let first = behavior.find_or_add(10, -1);
    let second = behavior.find_or_add(20, -1);
    behavior.node_mut(first).set_checks(&[true, false]);
    behavior.node_mut(second).set_checks(&[true, false]);
    behavior
        .node_mut(first)
        .add_instance(20, -1, vec![true, false], vec![true]);
    behavior
        .node_mut(second)
        .add_instance(10, -1, vec![true, true], vec![true]);
    behavior.add_init_node(first);
    let graph = product(&behavior, &tableau, tableau.state_leaves());
    let pem = PossibleErrorModel {
        ea_action: vec![0],
        ae_state: vec![0],
        ae_action: vec![1],
        ..PossibleErrorModel::default()
    };
    assert!(is_counterexample(
        &behavior,
        Some(&tableau),
        &graph,
        &[0, 1],
        &pem,
        &[]
    ));
}

#[test]
fn acceptance_rejects_a_singleton_without_a_self_loop() {
    let tableau = one_node_tableau(state(1), state(2));
    let mut behavior = BEGraph::new();
    let state = behavior.find_or_add(10, -1);
    behavior.node_mut(state).set_checks(&[true, false]);
    behavior.add_init_node(state);
    let graph = product(&behavior, &tableau, tableau.state_leaves());
    assert!(!is_counterexample(
        &behavior,
        Some(&tableau),
        &graph,
        &[0],
        &PossibleErrorModel::default(),
        &[]
    ));
}

#[test]
fn acceptance_ores_promise_fulfillment_over_component_nodes() {
    let promise = LiveExpr::Even(Box::new(state(1)));
    let tableau = TBGraph::new(&promise);
    let mut behavior = BEGraph::new();
    let state = behavior.find_or_add(10, -1);
    behavior.node_mut(state).set_checks(&[true]);
    behavior
        .node_mut(state)
        .add_instance(10, -1, Vec::new(), vec![true, true, true]);
    behavior.add_init_node(state);
    let graph = product(&behavior, &tableau, tableau.state_leaves());
    let fulfilled = graph.node_index(0, 0).unwrap();
    let pending = graph.node_index(0, 1).unwrap();
    let terminal = graph.node_index(0, 2).unwrap();
    let pem = PossibleErrorModel::default();
    assert!(!is_counterexample(
        &behavior,
        Some(&tableau),
        &graph,
        &[pending],
        &pem,
        std::slice::from_ref(&promise)
    ));
    assert!(is_counterexample(
        &behavior,
        Some(&tableau),
        &graph,
        &[fulfilled, terminal],
        &pem,
        &[promise]
    ));
}

#[test]
fn first_counterexample_clears_reused_members_between_large_sccs() {
    let mut behavior = BEGraph::new();
    for idx in 0..40u64 {
        let node = behavior.find_or_add(idx + 1, -1);
        behavior.set_done(node);
    }
    for i in 0..20 {
        let next = (i + 1) % 20;
        behavior
            .node_mut(i)
            .add_instance((next + 1) as u64, -1, vec![false], Vec::new());
    }
    for i in 20..40 {
        let next = 20 + ((i - 20 + 1) % 20);
        behavior
            .node_mut(i)
            .add_instance((next + 1) as u64, -1, vec![false], Vec::new());
    }
    behavior
        .node_mut(20)
        .add_instance(1, -1, vec![true], Vec::new());
    behavior.add_init_node(20);
    let graph = from_behavior(&behavior);
    let pem = PossibleErrorModel {
        ae_action: vec![0],
        ..PossibleErrorModel::default()
    };
    assert!(graph
        .first_counterexample(&pem, &behavior, None, &[], false)
        .is_none());

    behavior
        .node_mut(20)
        .add_instance(22, -1, vec![true], Vec::new());
    let graph_hit = from_behavior(&behavior);
    let found = graph_hit
        .first_counterexample(&pem, &behavior, None, &[], false)
        .expect("internal ae_action link in second SCC must match");
    assert_eq!(found.0.len(), 20);
}

#[test]
fn first_counterexample_many_singleton_sccs_with_ae_action_is_linear() {
    let mut behavior = BEGraph::new();
    let count = 20_000usize;
    for idx in 0..count {
        let fp = (idx + 1) as u64;
        let node = behavior.find_or_add(fp, -1);
        behavior
            .node_mut(node)
            .add_instance(fp, -1, vec![false], Vec::new());
        behavior.set_done(node);
        behavior.add_init_node(node);
    }
    let graph = from_behavior(&behavior);
    let pem = PossibleErrorModel {
        ae_action: vec![0],
        ..PossibleErrorModel::default()
    };
    let started = std::time::Instant::now();
    assert!(graph
        .first_counterexample(&pem, &behavior, None, &[], false)
        .is_none());
    assert!(
        started.elapsed() < std::time::Duration::from_secs(5),
        "20k singleton SCCs took {:?}",
        started.elapsed()
    );
}
