use tla_check::liveness::be_graph::BEGraph;
use tla_check::liveness::bt_graph::CheckBits;
use tla_check::liveness::compact_graph::{CompactBehaviorGraph, CompactStep};
use tla_check::liveness::pem::{classify_expr_with_ext, Classification, PossibleErrorModel};
use tla_check::liveness::tb_par::TBPar;
use tla_check::liveness::{process_liveness_with_ext, LiveExpr, LiveWorker};
use tla_eval::context::Context;
use tla_msg::ec;
use tla_sema::graph::Nid;

fn state(id: u32) -> LiveExpr {
    LiveExpr::State(Nid(id), Context::empty(), 0, None)
}

fn action(id: u32) -> LiveExpr {
    LiveExpr::Action(Nid(id), Context::empty(), 0, None)
}

fn bits(flags: &[bool]) -> CheckBits {
    CheckBits::from_bools(flags)
}

#[test]
fn even_action_limit_rejects_nine_and_allows_eight() {
    let eight = LiveExpr::Conj(
        (1..=8)
            .map(|i| LiveExpr::Even(Box::new(action(i))))
            .collect(),
    );
    assert!(process_liveness_with_ext(&eight, true).is_ok());

    let nine = LiveExpr::Conj(
        (1..=9)
            .map(|i| LiveExpr::Even(Box::new(action(i))))
            .collect(),
    );
    let err = process_liveness_with_ext(&nine, true).unwrap_err();
    assert_eq!(err.code, ec::TLC_LIVE_WRONG_FORMULA_FORMAT);
}

#[test]
fn be_graph_worker_enforces_always_and_even_actions() {
    let always = LiveExpr::All(Box::new(action(1)));
    let solutions = process_liveness_with_ext(&always, true).expect("always ext");
    let worker = LiveWorker::new(solutions);

    let mut failing = BEGraph::new();
    let n0 = failing.find_or_add(10, -1);
    failing.add_init_node(n0);
    failing
        .node_mut(n0)
        .add_instance(10, -1, vec![false], vec![]);
    failing.set_done(n0);
    assert_eq!(worker.check(&failing), None);

    let mut passing = BEGraph::new();
    let p0 = passing.find_or_add(10, -1);
    passing.add_init_node(p0);
    passing
        .node_mut(p0)
        .add_instance(10, -1, vec![true], vec![]);
    passing.set_done(p0);
    assert!(worker.check(&passing).is_some());

    let even = LiveExpr::Even(Box::new(action(1)));
    let even_sol = process_liveness_with_ext(&even, true).expect("even ext");
    let even_worker = LiveWorker::new(even_sol);
    assert_eq!(even_worker.check(&failing), None);
    assert!(even_worker.check(&passing).is_some());
}

#[test]
fn be_graph_worker_enforces_tableau_with_ext_actions() {
    let formula = LiveExpr::Conj(vec![
        LiveExpr::Even(Box::new(state(1))),
        LiveExpr::All(Box::new(action(2))),
    ]);
    let solutions = process_liveness_with_ext(&formula, true).expect("tableau ext");
    let tab_len = solutions[0].tableau().expect("tableau").len();
    let all_cons = vec![true; tab_len];
    let worker = LiveWorker::new(solutions);

    let mut failing = BEGraph::new();
    let f0 = failing.find_or_add(10, -1);
    failing.add_init_node(f0);
    failing.node_mut(f0).set_checks(&[true]);
    failing
        .node_mut(f0)
        .add_instance(10, -1, vec![false], all_cons.clone());
    failing.set_done(f0);
    assert_eq!(worker.check(&failing), None);

    let mut passing = BEGraph::new();
    let p0 = passing.find_or_add(10, -1);
    passing.add_init_node(p0);
    passing.node_mut(p0).set_checks(&[true]);
    passing
        .node_mut(p0)
        .add_instance(10, -1, vec![true], all_cons);
    passing.set_done(p0);
    assert!(worker.check(&passing).is_some());
}

#[test]
fn compact_tableau_preserves_parallel_edges_with_distinct_action_bits() {
    let formula = LiveExpr::Conj(vec![
        LiveExpr::Even(Box::new(state(1))),
        LiveExpr::All(Box::new(action(2))),
    ]);
    let solutions = process_liveness_with_ext(&formula, true).expect("tableau ext");
    let tab_len = solutions[0].tableau().expect("tableau").len();
    let cons = bits(&vec![true; tab_len]);
    let worker = LiveWorker::new(solutions.clone());

    let mut compact = CompactBehaviorGraph::from_solutions(&solutions, false);
    compact.add_init(10, &[bits(&[true])]);
    compact.record_step(CompactStep {
        current_fp: 10,
        state_bits: &[bits(&[true])],
        target_fps: &[10, 10],
        per_solution_actions: &[vec![bits(&[false]), bits(&[true])]],
        per_solution_consistent: &[vec![cons.clone(), cons]],
        generation: &[0, 1],
        has_dup_fp: true,
    });
    assert!(worker.check_compact_solution(0, &compact, true).is_some());
}

#[test]
fn disallowed_self_loop_does_not_report_stuttering_trace() {
    let formula = LiveExpr::All(Box::new(action(1)));
    let solutions = process_liveness_with_ext(&formula, true).expect("always ext");
    let worker = LiveWorker::new(solutions.clone());

    let mut compact = CompactBehaviorGraph::from_solutions(&solutions, false);
    compact.add_init(10, &[CheckBits::empty()]);
    compact.record_step(CompactStep {
        current_fp: 10,
        state_bits: &[CheckBits::empty()],
        target_fps: &[10, 20],
        per_solution_actions: &[vec![bits(&[false]), bits(&[true])]],
        per_solution_consistent: &[Vec::new()],
        generation: &[],
        has_dup_fp: false,
    });
    compact.record_step(CompactStep {
        current_fp: 20,
        state_bits: &[CheckBits::empty()],
        target_fps: &[20, 10],
        per_solution_actions: &[vec![bits(&[false]), bits(&[true])]],
        per_solution_consistent: &[Vec::new()],
        generation: &[],
        has_dup_fp: false,
    });
    let cex = worker
        .check_compact_solution(0, &compact, true)
        .expect("two-state cycle");
    assert_eq!(cex.path, vec![10, 20]);
    assert!(!cex.stuttering);
}

#[test]
fn next_expr_without_action_stays_temporal_and_from_term_with_ext_works() {
    let next_state = LiveExpr::NextExpr(Box::new(state(1)));
    let all_next = LiveExpr::All(Box::new(next_state.clone()));
    let even_next = LiveExpr::Even(Box::new(next_state));
    assert_eq!(
        classify_expr_with_ext(&all_next, true).unwrap(),
        Classification::Temporal(all_next)
    );
    assert_eq!(
        classify_expr_with_ext(&even_next, true).unwrap(),
        Classification::Temporal(even_next)
    );

    let term = TBPar::from_items(vec![
        LiveExpr::All(Box::new(action(1))),
        LiveExpr::Even(Box::new(action(2))),
    ]);
    let mut state_bin = Vec::new();
    let mut action_bin = Vec::new();
    let err = PossibleErrorModel::from_term(&term, &mut state_bin, &mut action_bin).unwrap_err();
    assert_eq!(err.code, ec::TLC_LIVE_WRONG_FORMULA_FORMAT);
    let model =
        PossibleErrorModel::from_term_with_ext(&term, &mut state_bin, &mut action_bin, true)
            .expect("ext pem");
    assert_eq!(model.always_action, vec![0]);
    assert_eq!(model.even_action, vec![1]);
}

#[test]
fn eight_even_actions_run_without_shift_overflow() {
    let eight = LiveExpr::Conj(
        (1..=8)
            .map(|i| LiveExpr::Even(Box::new(action(i))))
            .collect(),
    );
    let solutions = process_liveness_with_ext(&eight, true).expect("eight evens");
    let worker = LiveWorker::new(solutions.clone());

    let mut all_fire = CompactBehaviorGraph::from_solutions(&solutions, false);
    all_fire.add_init(10, &[CheckBits::empty()]);
    all_fire.record_step(CompactStep {
        current_fp: 10,
        state_bits: &[CheckBits::empty()],
        target_fps: &[10],
        per_solution_actions: &[vec![bits(&[true; 8])]],
        per_solution_consistent: &[Vec::new()],
        generation: &[],
        has_dup_fp: false,
    });
    assert!(worker.check_compact_solution(0, &all_fire, true).is_some());

    let mut seven_fire = CompactBehaviorGraph::from_solutions(&solutions, false);
    seven_fire.add_init(10, &[CheckBits::empty()]);
    seven_fire.record_step(CompactStep {
        current_fp: 10,
        state_bits: &[CheckBits::empty()],
        target_fps: &[10],
        per_solution_actions: &[vec![bits(&[
            true, true, true, true, true, true, true, false,
        ])]],
        per_solution_consistent: &[Vec::new()],
        generation: &[],
        has_dup_fp: false,
    });
    assert_eq!(worker.check_compact_solution(0, &seven_fire, true), None);
}

#[test]
fn be_graph_tableau_preserves_parallel_edges_with_distinct_action_bits() {
    let formula = LiveExpr::Conj(vec![
        LiveExpr::Even(Box::new(state(1))),
        LiveExpr::All(Box::new(action(2))),
    ]);
    let solutions = process_liveness_with_ext(&formula, true).expect("tableau ext");
    let tab_len = solutions[0].tableau().expect("tableau").len();
    let cons = vec![true; tab_len];
    let worker = LiveWorker::new(solutions);

    let mut be = BEGraph::new();
    let n0 = be.find_or_add(10, -1);
    be.add_init_node(n0);
    be.node_mut(n0).set_checks(&[true]);
    be.node_mut(n0)
        .add_instance(10, -1, vec![false], cons.clone());
    be.node_mut(n0).add_instance(10, -1, vec![true], cons);
    be.set_done(n0);
    assert!(worker.check(&be).is_some());
}

#[test]
fn compact_tableau_dead_end_has_no_phantom_self_loop() {
    let formula = LiveExpr::Conj(vec![
        LiveExpr::Even(Box::new(state(1))),
        LiveExpr::Even(Box::new(action(2))),
    ]);
    let solutions = process_liveness_with_ext(&formula, true).expect("tableau ext");
    let tab_len = solutions[0].tableau().expect("tableau").len();
    let cons = bits(&vec![true; tab_len]);
    let worker = LiveWorker::new(solutions.clone());

    let mut compact = CompactBehaviorGraph::from_solutions(&solutions, false);
    compact.add_init(10, &[bits(&[false])]);
    compact.add_init(20, &[bits(&[true])]);
    compact.record_step(CompactStep {
        current_fp: 20,
        state_bits: &[bits(&[true])],
        target_fps: &[],
        per_solution_actions: &[Vec::new()],
        per_solution_consistent: &[Vec::new()],
        generation: &[],
        has_dup_fp: false,
    });
    compact.record_step(CompactStep {
        current_fp: 10,
        state_bits: &[bits(&[false])],
        target_fps: &[20],
        per_solution_actions: &[vec![bits(&[true])]],
        per_solution_consistent: &[vec![cons]],
        generation: &[0],
        has_dup_fp: false,
    });
    assert_eq!(worker.check_compact_solution(0, &compact, true), None);
}
