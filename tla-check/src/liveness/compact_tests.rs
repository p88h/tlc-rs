use tla_eval::context::Context;
use tla_sema::graph::Nid;

use super::be_graph::BEGraph;
use super::bt_graph::{CheckBits, CheckMask};
use super::compact_bits::{BitMatrix, BitVec};
use super::compact_graph::{CompactBehaviorGraph, CompactStep};
use super::live_check::LiveWorker;
use super::solution::process_liveness;
use super::LiveExpr;

fn state(value: u32) -> LiveExpr {
    LiveExpr::State(Nid(value), Context::empty(), 0, None)
}

fn action(value: u32) -> LiveExpr {
    LiveExpr::Action(Nid(value), Context::empty(), 0, None)
}

#[test]
fn bit_matrix_covers_zero_packed_and_wide_widths() {
    let mut zero = BitMatrix::new(0);
    zero.push_u64(0xFFFF);
    assert!(!zero.bit(0, 0));
    assert!(zero.matches_mask(0, &CheckMask::from_indices(&[])));
    assert!(!zero.matches_mask(0, &CheckMask::from_indices(&[0])));
    assert!(zero.matches_none_mask(0, &CheckMask::from_indices(&[0])));

    for width in [1usize, 3, 7, 17, 63, 64, 65, 130] {
        let mut mat = BitMatrix::new(width);
        let mut expected = Vec::new();
        for row in 0..90usize {
            let mut flags = vec![false; width];
            flags[row % width] = true;
            flags[(row * 7 + 3) % width] = true;
            let bits = CheckBits::from_bools(&flags);
            mat.push_bits(&bits);
            expected.push(flags);
        }
        mat.push_row_from_self(13);
        expected.push(expected[13].clone());

        let mut clone = BitMatrix::new(width);
        for row in 0..expected.len() {
            clone.push_row_from(&mat, row);
        }

        for (row, flags) in expected.iter().enumerate() {
            for (col, &flag) in flags.iter().enumerate() {
                assert_eq!(mat.bit(row, col), flag, "width={width} row={row} col={col}");
                assert_eq!(
                    clone.bit(row, col),
                    flag,
                    "clone width={width} row={row} col={col}"
                );
            }
            let true_indices: Vec<usize> = flags
                .iter()
                .enumerate()
                .filter_map(|(idx, &f)| f.then_some(idx))
                .collect();
            let false_indices: Vec<usize> = flags
                .iter()
                .enumerate()
                .filter_map(|(idx, &f)| (!f).then_some(idx))
                .collect();
            assert!(mat.matches_mask(row, &CheckMask::from_indices(&true_indices)));
            assert!(mat.matches_none_mask(row, &CheckMask::from_indices(&false_indices)));

            let mut acc = CheckBits::empty();
            mat.or_into_bits(row, &mut acc);
            for &idx in &true_indices {
                assert!(acc.at(idx));
            }
            for &idx in &false_indices {
                assert!(!acc.at(idx));
            }
        }
    }
}

#[test]
fn bit_vec_tracks_set_clear_push_and_reset_across_words() {
    let mut bv = BitVec::with_capacity(140);
    for idx in 0..140usize {
        bv.push(idx % 5 == 0);
    }
    for idx in 0..140usize {
        assert_eq!(bv.get(idx), idx % 5 == 0);
    }
    bv.set(63);
    bv.set(64);
    bv.set(139);
    bv.clear(0);
    bv.clear(65);
    assert!(!bv.get(0));
    assert!(bv.get(63));
    assert!(bv.get(64));
    assert!(!bv.get(65));
    assert!(bv.get(139));
    bv.clear_all();
    for idx in 0..140usize {
        assert!(!bv.get(idx));
    }
}

#[test]
fn compact_matches_be_graph_for_tableau_free_and_partial_checks() {
    let temporal = LiveExpr::All(Box::new(LiveExpr::Even(Box::new(state(1)))));
    let solutions = process_liveness(&temporal).expect("valid solution");
    let worker = LiveWorker::new(solutions.clone());

    let mut compact = CompactBehaviorGraph::from_solutions(&solutions, false);
    compact.add_init(10, &[CheckBits::from_bools(&[false])]);
    compact.record_step(CompactStep {
        current_fp: 10,
        state_bits: &[CheckBits::from_bools(&[false])],
        target_fps: &[20],
        per_solution_actions: &[Vec::new()],
        per_solution_consistent: &[Vec::new()],
        generation: &[],
        has_dup_fp: false,
    });
    assert_eq!(worker.check_compact_solution(0, &compact, false), None);

    compact.record_step(CompactStep {
        current_fp: 20,
        state_bits: &[CheckBits::from_bools(&[true])],
        target_fps: &[10],
        per_solution_actions: &[Vec::new()],
        per_solution_consistent: &[Vec::new()],
        generation: &[],
        has_dup_fp: false,
    });

    let mut be = BEGraph::new();
    let n0 = be.find_or_add(10, -1);
    let n1 = be.find_or_add(20, -1);
    be.add_init_node(n0);
    be.node_mut(n0).set_checks(&[false]);
    be.node_mut(n0).add_instance(20, -1, Vec::new(), Vec::new());
    be.node_mut(n0).set_done();
    be.node_mut(n1).set_checks(&[true]);
    be.node_mut(n1).add_instance(10, -1, Vec::new(), Vec::new());
    be.node_mut(n1).set_done();

    assert_eq!(
        worker.check_compact_solution(0, &compact, true),
        worker.check_solution(0, &be, true)
    );
    assert_eq!(
        worker.check_compact_solution(0, &compact, false),
        worker.check_solution(0, &be, false)
    );
}

#[test]
fn compact_matches_be_graph_for_tableau_promises_and_revisited_nodes() {
    let formula = LiveExpr::Conj(vec![
        LiveExpr::Even(Box::new(state(1))),
        LiveExpr::All(Box::new(LiveExpr::Even(Box::new(action(2))))),
    ]);
    let solutions = process_liveness(&formula).expect("valid tableau solution");
    assert_eq!(solutions.len(), 1);
    let worker = LiveWorker::new(solutions.clone());
    let tab_len = solutions[0].tableau().expect("has tableau").len();
    let all_consistent = vec![true; tab_len];

    let mut be = BEGraph::new();
    let s0 = be.find_or_add(100, -1);
    let s1 = be.find_or_add(200, -1);
    be.add_init_node(s0);
    be.node_mut(s0).set_checks(&[false]);
    be.node_mut(s0)
        .add_instance(200, -1, vec![false], all_consistent.clone());
    be.node_mut(s0).set_generation_order(vec![0]);
    be.node_mut(s0).set_done();
    be.node_mut(s1).set_checks(&[true]);
    be.node_mut(s1)
        .add_instance(100, -1, vec![true], all_consistent.clone());
    be.node_mut(s1)
        .add_instance(200, -1, vec![false], all_consistent.clone());
    be.node_mut(s1).set_generation_order(vec![1, 0]);
    be.node_mut(s1).set_done();

    let mut compact = CompactBehaviorGraph::from_solutions(&solutions, false);
    compact.add_init(100, &[CheckBits::from_bools(&[false])]);
    compact.record_step(CompactStep {
        current_fp: 100,
        state_bits: &[CheckBits::from_bools(&[false])],
        target_fps: &[200],
        per_solution_actions: &[vec![CheckBits::from_bools(&[false])]],
        per_solution_consistent: &[vec![CheckBits::from_bools(&all_consistent)]],
        generation: &[0],
        has_dup_fp: false,
    });
    compact.record_step(CompactStep {
        current_fp: 200,
        state_bits: &[CheckBits::from_bools(&[true])],
        target_fps: &[100, 200],
        per_solution_actions: &[vec![
            CheckBits::from_bools(&[true]),
            CheckBits::from_bools(&[false]),
        ]],
        per_solution_consistent: &[vec![
            CheckBits::from_bools(&all_consistent),
            CheckBits::from_bools(&all_consistent),
        ]],
        generation: &[1, 0],
        has_dup_fp: false,
    });

    assert_eq!(
        worker.check_compact_solution(0, &compact, true),
        worker.check_solution(0, &be, true)
    );
}

#[test]
fn compact_handles_large_scc_and_duplicate_back_edges() {
    let formula = LiveExpr::All(Box::new(LiveExpr::Even(Box::new(action(1)))));
    let solutions = process_liveness(&formula).expect("valid action solution");
    let worker = LiveWorker::new(solutions.clone());

    let mut be = BEGraph::new();
    let mut compact = CompactBehaviorGraph::from_solutions(&solutions, false);
    for idx in 0..24u64 {
        let fp = idx + 1;
        let next_fp = ((idx + 1) % 24) + 1;
        let act = idx == 23;
        let node = be.find_or_add(fp, -1);
        be.node_mut(node)
            .add_instance(next_fp, -1, vec![act], Vec::new());
        be.node_mut(node).set_done();
        if idx == 0 {
            be.add_init_node(node);
            compact.add_init(fp, &[CheckBits::empty()]);
        }
        compact.record_step(CompactStep {
            current_fp: fp,
            state_bits: &[CheckBits::empty()],
            target_fps: &[next_fp],
            per_solution_actions: &[vec![CheckBits::from_bools(&[act])]],
            per_solution_consistent: &[Vec::new()],
            generation: &[],
            has_dup_fp: false,
        });
    }
    be.node_mut(23).add_instance(1, -1, vec![true], Vec::new());
    compact.record_step(CompactStep {
        current_fp: 24,
        state_bits: &[CheckBits::empty()],
        target_fps: &[1],
        per_solution_actions: &[vec![CheckBits::from_bools(&[true])]],
        per_solution_consistent: &[Vec::new()],
        generation: &[],
        has_dup_fp: false,
    });

    assert!(compact.has_dup_edges());
    assert_eq!(
        worker.check_compact_solution(0, &compact, true),
        worker.check_solution(0, &be, true)
    );
}

#[test]
fn compact_per_edge_tableau_preserves_distinct_symmetry_edges() {
    let formula = LiveExpr::Even(Box::new(state(1)));
    let solutions = process_liveness(&formula).expect("valid tableau solution");
    let worker = LiveWorker::new(solutions.clone());
    let tab_len = solutions[0].tableau().expect("has tableau").len();
    let mut only_first = vec![false; tab_len];
    only_first[0] = true;
    let mut only_second = vec![false; tab_len];
    if tab_len > 1 {
        only_second[1] = true;
    }

    let mut be = BEGraph::new();
    let s0 = be.find_or_add(10, -1);
    let s1 = be.find_or_add(20, -1);
    be.add_init_node(s0);
    be.node_mut(s0).set_checks(&[false]);
    be.node_mut(s0)
        .add_instance(20, -1, Vec::new(), only_first.clone());
    be.node_mut(s0)
        .add_instance(20, -1, Vec::new(), only_second.clone());
    be.node_mut(s0).set_generation_order(vec![0, 1]);
    be.node_mut(s0).set_done();
    be.node_mut(s1).set_checks(&[true]);
    be.node_mut(s1)
        .add_instance(20, -1, Vec::new(), only_second.clone());
    be.node_mut(s1).set_generation_order(vec![0]);
    be.node_mut(s1).set_done();

    let mut compact = CompactBehaviorGraph::from_solutions(&solutions, true);
    compact.add_init(10, &[CheckBits::from_bools(&[false])]);
    compact.record_step(CompactStep {
        current_fp: 10,
        state_bits: &[CheckBits::from_bools(&[false])],
        target_fps: &[20, 20],
        per_solution_actions: &[Vec::new()],
        per_solution_consistent: &[vec![
            CheckBits::from_bools(&only_first),
            CheckBits::from_bools(&only_second),
        ]],
        generation: &[0, 1],
        has_dup_fp: true,
    });
    compact.record_step(CompactStep {
        current_fp: 20,
        state_bits: &[CheckBits::from_bools(&[true])],
        target_fps: &[20],
        per_solution_actions: &[Vec::new()],
        per_solution_consistent: &[vec![CheckBits::from_bools(&only_second)]],
        generation: &[0],
        has_dup_fp: false,
    });

    assert_eq!(
        worker.check_compact_solution(0, &compact, true),
        worker.check_solution(0, &be, true)
    );
}

#[test]
fn compact_reexpanded_node_preserves_old_and_shifted_generation_positions() {
    let formula = LiveExpr::Even(Box::new(state(1)));
    let solutions = process_liveness(&formula).expect("valid tableau solution");
    let tab_len = solutions[0].tableau().expect("has tableau").len();
    let cons = CheckBits::from_bools(&vec![true; tab_len]);

    let mut compact = CompactBehaviorGraph::from_solutions(&solutions, true);
    compact.add_init(10, &[CheckBits::from_bools(&[false])]);
    compact.record_step(CompactStep {
        current_fp: 10,
        state_bits: &[CheckBits::from_bools(&[false])],
        target_fps: &[20, 30],
        per_solution_actions: &[Vec::new()],
        per_solution_consistent: &[vec![cons.clone(), cons.clone()]],
        generation: &[1, 0],
        has_dup_fp: false,
    });
    compact.record_step(CompactStep {
        current_fp: 10,
        state_bits: &[CheckBits::from_bools(&[false])],
        target_fps: &[40, 50],
        per_solution_actions: &[Vec::new()],
        per_solution_consistent: &[vec![cons.clone(), cons]],
        generation: &[0, 1],
        has_dup_fp: false,
    });

    assert!(compact.has_dup_edges());
    assert_eq!(compact.edge_range(0).1, 4);
    let mut positions = Vec::new();
    compact.for_each_generation_pos(0, |pos| positions.push(pos));
    assert_eq!(positions, vec![1, 0, 2, 3]);
}
