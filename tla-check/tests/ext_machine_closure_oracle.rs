#[path = "ext_machine_closure/oracle.rs"]
mod oracle;

use oracle::{assert_matches_oracle, OracleEdge, OracleGraph};
use tla_check::liveness::machine_closure::{
    check_machine_closure, check_machine_closure_with_budget, MachineClosureResult,
};
use tla_check::liveness::solution::process_liveness;
use tla_check::liveness::LiveExpr;
use tla_eval::context::Context;
use tla_sema::graph::Nid;

fn mk_edge(from: usize, to: usize, actions: &[bool]) -> OracleEdge {
    OracleEdge {
        from,
        to,
        actions: actions.to_vec(),
        target_labels: None,
    }
}

fn mk_edge_with_labels(from: usize, to: usize, actions: &[bool], labels: &[bool]) -> OracleEdge {
    OracleEdge {
        from,
        to,
        actions: actions.to_vec(),
        target_labels: Some(labels.to_vec()),
    }
}

fn mk_graph(
    fps: &[u64],
    inits: &[usize],
    labels: &[&[bool]],
    edges: Vec<OracleEdge>,
) -> OracleGraph {
    OracleGraph {
        nodes: fps.len(),
        fps: fps.to_vec(),
        inits: inits.to_vec(),
        state_labels: labels.iter().map(|row| row.to_vec()).collect(),
        edges,
    }
}

fn state_expr(id: u32) -> LiveExpr {
    LiveExpr::State(Nid(id), Context::empty(), 0, None)
}

fn action_expr(id: u32) -> LiveExpr {
    LiveExpr::Action(Nid(id), Context::empty(), 0, None)
}

#[test]
fn empty_init_and_empty_solutions_behave_as_specified() {
    let formula = LiveExpr::All(Box::new(LiveExpr::Even(Box::new(action_expr(0)))));
    let solutions = process_liveness(&formula).unwrap();
    let empty = mk_graph(&[], &[], &[], vec![]);
    assert!(assert_matches_oracle(&empty, &solutions, "empty_init").is_none());

    let two = mk_graph(&[10, 20], &[0], &[&[], &[]], vec![mk_edge(0, 1, &[])]);
    let got = match check_machine_closure(&[], &two.to_compact(&[])) {
        MachineClosureResult::Violated(v) => v,
        other => panic!("expected Violated, got {other:?}"),
    };
    assert_eq!(got.witness_path, vec![10]);
    assert_eq!(got.dead_fp, 10);
    assert_eq!(got.dead_state, 0);
    assert_eq!(got.reachable_count, 2);
    assert_eq!(got.fair_reachable_count, 0);
}

#[test]
fn machine_closed_wf_sf_and_dup_back_edges_pass() {
    let wf_sol = process_liveness(&LiveExpr::All(Box::new(LiveExpr::Even(Box::new(
        action_expr(0),
    )))))
    .unwrap();
    let wf_graph = mk_graph(
        &[1, 2, 3],
        &[0],
        &[&[], &[], &[]],
        vec![
            mk_edge(0, 1, &[false]),
            mk_edge(1, 2, &[true]),
            mk_edge(2, 1, &[false]),
            mk_edge(2, 2, &[false]),
        ],
    );
    assert_matches_oracle(&wf_graph, &wf_sol, "machine_closed_wf");

    let dup_back = mk_graph(
        &[11, 22],
        &[0],
        &[&[], &[]],
        vec![
            mk_edge(0, 1, &[false]),
            mk_edge(1, 0, &[false]),
            mk_edge(1, 0, &[true]),
        ],
    );
    assert!(assert_matches_oracle(&dup_back, &wf_sol, "dup_back").is_none());

    let ea_ae = LiveExpr::Conj(vec![
        LiveExpr::Even(Box::new(LiveExpr::All(Box::new(action_expr(0))))),
        LiveExpr::All(Box::new(LiveExpr::Even(Box::new(action_expr(1))))),
    ]);
    let ea_ae_sol = process_liveness(&ea_ae).unwrap();
    let ea_ae_graph = mk_graph(
        &[10, 20, 30, 40],
        &[0],
        &[&[], &[], &[], &[]],
        vec![
            mk_edge(0, 1, &[false, false]),
            mk_edge(1, 2, &[true, false]),
            mk_edge(2, 3, &[true, true]),
            mk_edge(3, 2, &[true, false]),
        ],
    );
    assert_matches_oracle(&ea_ae_graph, &ea_ae_sol, "machine_closed_ea_ae");
}

#[test]
fn contradictory_fairness_deadlock_and_acyclic_dag_fail() {
    let formula = LiveExpr::Conj(vec![
        LiveExpr::All(Box::new(LiveExpr::Even(Box::new(action_expr(0))))),
        LiveExpr::All(Box::new(LiveExpr::Even(Box::new(action_expr(1))))),
    ]);
    let solutions = process_liveness(&formula).unwrap();
    let graph = mk_graph(
        &[100, 101, 102, 103, 104],
        &[0],
        &[&[], &[], &[], &[], &[]],
        vec![
            mk_edge(0, 1, &[true, false]),
            mk_edge(1, 1, &[true, true]),
            mk_edge(0, 2, &[true, false]),
            mk_edge(2, 3, &[true, false]),
            mk_edge(3, 4, &[true, false]),
            mk_edge(4, 4, &[true, false]),
        ],
    );
    assert_matches_oracle(&graph, &solutions, "contradictory_shortest");

    let deadlock = mk_graph(
        &[1, 2],
        &[0],
        &[&[], &[]],
        vec![mk_edge(0, 0, &[true, true]), mk_edge(0, 1, &[true, true])],
    );
    assert_matches_oracle(&deadlock, &solutions, "deadlock_blocked");

    let ev_p = process_liveness(&LiveExpr::Even(Box::new(state_expr(0)))).unwrap();
    let dag = mk_graph(
        &[10, 20, 30, 40],
        &[0],
        &[&[false], &[false], &[true], &[false]],
        vec![mk_edge(0, 2, &[]), mk_edge(2, 1, &[]), mk_edge(1, 3, &[])],
    );
    let v = assert_matches_oracle(&dag, &ev_p, "acyclic_dag").expect("dag must violate");
    assert_eq!(v.dead_fp, 10);
    assert_eq!(v.fair_reachable_count, 0);
    assert_eq!(v.reachable_count, 4);
}

#[test]
fn disjunction_of_two_tableaux_and_leads_to_dead_prefix_match_oracle() {
    let disj_pq = LiveExpr::Disj(vec![
        LiveExpr::Even(Box::new(state_expr(0))),
        LiveExpr::Even(Box::new(state_expr(1))),
    ]);
    let disj_sol = process_liveness(&disj_pq).unwrap();
    let disj_graph = mk_graph(
        &[1, 2, 3, 4],
        &[0],
        &[
            &[false, false],
            &[true, false],
            &[false, true],
            &[false, false],
        ],
        vec![
            mk_edge(0, 1, &[]),
            mk_edge(0, 2, &[]),
            mk_edge(1, 3, &[]),
            mk_edge(2, 3, &[]),
            mk_edge(3, 3, &[]),
        ],
    );
    assert!(assert_matches_oracle(&disj_graph, &disj_sol, "disj_pq").is_none());

    let leads_to = LiveExpr::All(Box::new(LiveExpr::Disj(vec![
        LiveExpr::Neg(Box::new(state_expr(0))),
        LiveExpr::Even(Box::new(state_expr(1))),
    ])));
    let lt_sol = process_liveness(&leads_to).unwrap();
    let lt_graph = mk_graph(
        &[10, 20, 30, 40],
        &[0],
        &[
            &[false, false],
            &[true, false],
            &[false, false],
            &[false, true],
        ],
        vec![
            mk_edge(0, 2, &[]),
            mk_edge(0, 1, &[]),
            mk_edge(1, 2, &[]),
            mk_edge(1, 3, &[]),
            mk_edge(2, 2, &[]),
            mk_edge(3, 3, &[]),
        ],
    );
    let v = assert_matches_oracle(&lt_graph, &lt_sol, "leads_to_dead_prefix")
        .expect("leads_to must violate");
    assert_eq!(v.witness_path, vec![10, 20, 30]);
    assert_eq!(v.dead_fp, 30);
}

#[test]
fn per_edge_tableau_parallel_dead_edge_is_detected() {
    let ev_p = process_liveness(&LiveExpr::Even(Box::new(state_expr(0)))).unwrap();
    let graph = mk_graph(
        &[10, 20],
        &[0],
        &[&[false], &[false]],
        vec![
            mk_edge_with_labels(0, 1, &[], &[true]),
            mk_edge_with_labels(0, 1, &[], &[false]),
            mk_edge_with_labels(1, 1, &[], &[false]),
        ],
    );
    let v = assert_matches_oracle(&graph, &ev_p, "per_edge_tableau_parallel_dead")
        .expect("parallel dead edge must violate");
    assert_eq!(v.dead_fp, 20);
    assert_eq!(v.witness_path, vec![10, 20]);
}

#[test]
fn budget_exceeded_never_silently_passes_and_wide_tableau_works() {
    let formula = LiveExpr::Conj(vec![
        LiveExpr::Even(Box::new(state_expr(0))),
        LiveExpr::Even(Box::new(state_expr(1))),
        LiveExpr::Even(Box::new(state_expr(2))),
        LiveExpr::Even(Box::new(state_expr(3))),
    ]);
    let solutions = process_liveness(&formula).unwrap();
    let tb_len = solutions[0].tableau().expect("tableau").len();
    assert!(tb_len > 64, "expected wide tableau > 64, got {tb_len}");

    let closed_wide = mk_graph(
        &[1, 2],
        &[0],
        &[&[false, false, false, false], &[true, true, true, true]],
        vec![mk_edge(0, 1, &[]), mk_edge(1, 1, &[])],
    );
    assert_eq!(
        check_machine_closure(&solutions, &closed_wide.to_compact(&solutions)),
        MachineClosureResult::Closed
    );

    let budget_res =
        check_machine_closure_with_budget(&solutions, &closed_wide.to_compact(&solutions), 1);
    assert_eq!(
        budget_res,
        MachineClosureResult::BudgetExceeded {
            visited: 1,
            limit: 1
        }
    );

    let bad_wide = mk_graph(
        &[1, 2, 3],
        &[0],
        &[
            &[false, false, false, false],
            &[true, true, true, true],
            &[false, false, false, false],
        ],
        vec![
            mk_edge(0, 1, &[]),
            mk_edge(1, 1, &[]),
            mk_edge(0, 2, &[]),
            mk_edge(2, 2, &[]),
        ],
    );
    match check_machine_closure(&solutions, &bad_wide.to_compact(&solutions)) {
        MachineClosureResult::Violated(v) => {
            assert_eq!(v.witness_path, vec![1, 3]);
            assert_eq!(v.dead_fp, 3);
        }
        other => panic!("expected Violated on wide tableau, got {other:?}"),
    }
}

#[test]
fn exhaustive_generated_graph_sweep_matches_oracle() {
    let formulas = [
        LiveExpr::All(Box::new(LiveExpr::Even(Box::new(action_expr(0))))),
        LiveExpr::Conj(vec![
            LiveExpr::Even(Box::new(LiveExpr::All(Box::new(action_expr(0))))),
            LiveExpr::All(Box::new(LiveExpr::Even(Box::new(action_expr(1))))),
        ]),
        LiveExpr::Conj(vec![
            LiveExpr::All(Box::new(LiveExpr::Even(Box::new(state_expr(0))))),
            LiveExpr::All(Box::new(LiveExpr::Even(Box::new(state_expr(1))))),
        ]),
        LiveExpr::Even(Box::new(state_expr(0))),
        LiveExpr::Disj(vec![
            LiveExpr::Even(Box::new(state_expr(0))),
            LiveExpr::Even(Box::new(state_expr(1))),
        ]),
    ];
    let mut seed: u64 = 0x5EED_CAFE_1234_5678;
    let mut next_bit = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for (f_idx, formula) in formulas.iter().enumerate() {
        let solutions = process_liveness(formula).unwrap();
        for trial in 0..16usize {
            let nodes = 3 + ((next_bit() as usize) % 3);
            let state_labels: Vec<Vec<bool>> = (0..nodes)
                .map(|_| vec![(next_bit() & 1) != 0, (next_bit() & 1) != 0])
                .collect();
            let mut edges = Vec::new();
            for from in 0..nodes {
                for to in 0..nodes {
                    if (next_bit() % 10) < 4 {
                        edges.push(mk_edge(
                            from,
                            to,
                            &[(next_bit() & 1) != 0, (next_bit() & 1) != 0],
                        ));
                    }
                }
            }
            let graph = OracleGraph {
                nodes,
                fps: (0..nodes).map(|i| 1000 + i as u64).collect(),
                inits: vec![0],
                state_labels,
                edges,
            };
            assert_matches_oracle(&graph, &solutions, &format!("sweep_f{f_idx}_t{trial}"));
        }
    }
}
