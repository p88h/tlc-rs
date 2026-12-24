use tla_check::liveness::bt_graph::CheckBits;
use tla_check::liveness::compact_graph::{CompactBehaviorGraph, CompactStep};
use tla_check::liveness::pem::PossibleErrorModel;
use tla_check::liveness::{
    process_liveness, process_liveness_with_ext, LiveExpr, LiveWorker, OrderOfSolution,
};
use tla_eval::context::Context;
use tla_msg::ec;
use tla_sema::graph::Nid;

fn state(id: u32) -> LiveExpr {
    LiveExpr::State(Nid(id), Context::empty(), 0, None)
}

fn action(id: u32) -> LiveExpr {
    LiveExpr::Action(Nid(id), Context::empty(), 0, None)
}

#[derive(Clone)]
struct RawEdge {
    from: usize,
    to: usize,
    bits: u64,
}

#[derive(Clone)]
struct RawGraph {
    nodes: usize,
    inits: Vec<usize>,
    state_bits: Vec<u64>,
    edges: Vec<RawEdge>,
}

impl RawGraph {
    fn to_compact(&self, solutions: &[OrderOfSolution]) -> CompactBehaviorGraph {
        let mut graph = CompactBehaviorGraph::from_solutions(solutions, false);
        let state_checks: Vec<CheckBits> = self
            .state_bits
            .iter()
            .map(|&mask| mask_to_bits(mask))
            .collect();
        for &init in &self.inits {
            graph.add_init(fp_of(init), &[state_checks[init].clone()]);
        }
        for (node, node_state_bits) in state_checks.iter().enumerate().take(self.nodes) {
            let mut targets = Vec::new();
            let mut actions = Vec::new();
            let mut has_dup_fp = false;
            let mut seen_targets = Vec::new();
            for edge in &self.edges {
                if edge.from == node {
                    let target_fp = fp_of(edge.to);
                    if seen_targets.contains(&target_fp) {
                        has_dup_fp = true;
                    } else {
                        seen_targets.push(target_fp);
                    }
                    targets.push(target_fp);
                    actions.push(mask_to_bits(edge.bits));
                }
            }
            graph.record_step(CompactStep {
                current_fp: fp_of(node),
                state_bits: std::slice::from_ref(node_state_bits),
                target_fps: &targets,
                per_solution_actions: &[actions],
                per_solution_consistent: &[Vec::new()],
                generation: &[],
                has_dup_fp,
            });
        }
        graph
    }
}

fn fp_of(node: usize) -> u64 {
    (node as u64 + 1) * 100
}

fn mask_to_bits(mask: u64) -> CheckBits {
    let mut bits = CheckBits::empty();
    for bit in 0..64 {
        if (mask & (1u64 << bit)) != 0 {
            bits.set(bit);
        }
    }
    bits
}

fn indices_mask(indices: &[usize]) -> u64 {
    let mut mask = 0u64;
    for &idx in indices {
        mask |= 1u64 << idx;
    }
    mask
}

fn oracle_accepts(graph: &RawGraph, pem: &PossibleErrorModel) -> bool {
    let always_mask = indices_mask(&pem.always_action);
    let ea_mask = indices_mask(&pem.ea_action);
    let even_count = pem.even_action.len();
    let ae_state_count = pem.ae_state.len();
    let ae_action_count = pem.ae_action.len();
    let full_even = (1usize << even_count) - 1;
    let full_ae_state = (1usize << ae_state_count) - 1;
    let full_ae_action = (1usize << ae_action_count) - 1;
    let even_states = 1usize << even_count;
    let ae_s_states = 1usize << ae_state_count;
    let ae_a_states = 1usize << ae_action_count;

    let prefix_size = graph.nodes * even_states;
    let mut prefix_reach = vec![false; prefix_size];
    let mut prefix_queue = Vec::new();
    for &init in &graph.inits {
        let key = init * even_states;
        if !prefix_reach[key] {
            prefix_reach[key] = true;
            prefix_queue.push((init, 0usize));
        }
    }
    while let Some((node, seen)) = prefix_queue.pop() {
        for edge in &graph.edges {
            if edge.from != node || (edge.bits & always_mask) != always_mask {
                continue;
            }
            let next_seen = seen | fired_bits(edge.bits, &pem.even_action);
            let key = edge.to * even_states + next_seen;
            if !prefix_reach[key] {
                prefix_reach[key] = true;
                prefix_queue.push((edge.to, next_seen));
            }
        }
    }

    let cyc_stride_node = even_states * ae_s_states * ae_a_states;
    let cyc_stride_even = ae_s_states * ae_a_states;
    let cyc_stride_aes = ae_a_states;
    let mut cyc_reach = vec![false; graph.nodes * cyc_stride_node];
    let mut cyc_queue = Vec::new();

    for start in 0..graph.nodes {
        for start_seen in 0..even_states {
            if !prefix_reach[start * even_states + start_seen] {
                continue;
            }
            cyc_reach.fill(false);
            cyc_queue.clear();
            let start_aes = fired_bits(graph.state_bits[start], &pem.ae_state);
            for edge in &graph.edges {
                if edge.from != start
                    || (edge.bits & always_mask) != always_mask
                    || (edge.bits & ea_mask) != ea_mask
                {
                    continue;
                }
                let next_seen = start_seen | fired_bits(edge.bits, &pem.even_action);
                let next_aes = start_aes | fired_bits(graph.state_bits[edge.to], &pem.ae_state);
                let next_aea = fired_bits(edge.bits, &pem.ae_action);
                if edge.to == start
                    && next_seen == full_even
                    && next_aes == full_ae_state
                    && next_aea == full_ae_action
                {
                    return true;
                }
                let key = edge.to * cyc_stride_node
                    + next_seen * cyc_stride_even
                    + next_aes * cyc_stride_aes
                    + next_aea;
                if !cyc_reach[key] {
                    cyc_reach[key] = true;
                    cyc_queue.push((edge.to, next_seen, next_aes, next_aea));
                }
            }
            while let Some((node, seen, aes, aea)) = cyc_queue.pop() {
                for edge in &graph.edges {
                    if edge.from != node
                        || (edge.bits & always_mask) != always_mask
                        || (edge.bits & ea_mask) != ea_mask
                    {
                        continue;
                    }
                    let next_seen = seen | fired_bits(edge.bits, &pem.even_action);
                    let next_aes = aes | fired_bits(graph.state_bits[edge.to], &pem.ae_state);
                    let next_aea = aea | fired_bits(edge.bits, &pem.ae_action);
                    if edge.to == start
                        && next_seen == full_even
                        && next_aes == full_ae_state
                        && next_aea == full_ae_action
                    {
                        return true;
                    }
                    let key = edge.to * cyc_stride_node
                        + next_seen * cyc_stride_even
                        + next_aes * cyc_stride_aes
                        + next_aea;
                    if !cyc_reach[key] {
                        cyc_reach[key] = true;
                        cyc_queue.push((edge.to, next_seen, next_aes, next_aea));
                    }
                }
            }
        }
    }
    false
}

fn fired_bits(word: u64, indices: &[usize]) -> usize {
    let mut out = 0usize;
    for (bit, &idx) in indices.iter().enumerate() {
        if (word & (1u64 << idx)) != 0 {
            out |= 1usize << bit;
        }
    }
    out
}

fn verify_against_oracle(formula: &LiveExpr, graphs: &[RawGraph]) {
    let solutions = process_liveness_with_ext(formula, true).expect("ext solution");
    assert_eq!(solutions.len(), 1);
    let pem = &solutions[0].pems()[0];
    let worker = LiveWorker::new(solutions.clone());
    for (case_idx, raw) in graphs.iter().enumerate() {
        let compact = raw.to_compact(&solutions);
        let actual = worker.check_compact_solution(0, &compact, true);
        let expected = oracle_accepts(raw, pem);
        assert_eq!(
            actual.is_some(),
            expected,
            "mismatch case={case_idx} formula={formula} pem={pem:?} inits={:?} state_bits={:?} edges={:?} actual={actual:?}",
            raw.inits,
            raw.state_bits,
            raw.edges.iter().map(|e| (e.from, e.to, e.bits)).collect::<Vec<_>>()
        );
        if let Some(cex) = actual {
            assert!(!cex.path.is_empty(), "empty trace case={case_idx}");
            assert!(
                raw.inits.iter().any(|&i| fp_of(i) == cex.path[0]),
                "trace does not start at init case={case_idx}"
            );
            assert!(
                cex.cycle_position >= 1 && cex.cycle_position <= cex.path.len(),
                "invalid cycle_position case={case_idx}"
            );
        }
    }
}

struct Rng(u64);

impl Rng {
    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn gen_graph(&mut self, nodes: usize, action_bits: usize, state_bits: usize) -> RawGraph {
        let init_count = 1 + (self.next_u64() as usize % nodes.min(2));
        let mut inits = Vec::new();
        for _ in 0..init_count {
            let candidate = self.next_u64() as usize % nodes;
            if !inits.contains(&candidate) {
                inits.push(candidate);
            }
        }
        let s_mask = (1u64 << state_bits) - 1;
        let a_mask = (1u64 << action_bits) - 1;
        let s_vals: Vec<u64> = (0..nodes).map(|_| self.next_u64() & s_mask).collect();
        let mut edges = Vec::new();
        for from in 0..nodes {
            if (self.next_u64() & 1) == 0 {
                edges.push(RawEdge {
                    from,
                    to: from,
                    bits: self.next_u64() & a_mask,
                });
            }
            let out_deg = self.next_u64() as usize % (nodes + 2);
            for _ in 0..out_deg {
                let to = self.next_u64() as usize % nodes;
                edges.push(RawEdge {
                    from,
                    to,
                    bits: self.next_u64() & a_mask,
                });
            }
        }
        RawGraph {
            nodes,
            inits,
            state_bits: s_vals,
            edges,
        }
    }
}

#[test]
fn classic_mode_rejects_always_and_even_actions() {
    let cases = [
        LiveExpr::All(Box::new(action(1))),
        LiveExpr::All(Box::new(LiveExpr::Neg(Box::new(action(1))))),
        LiveExpr::Even(Box::new(action(2))),
        LiveExpr::Even(Box::new(LiveExpr::Neg(Box::new(action(2))))),
    ];
    for expr in cases {
        let err_default = process_liveness(&expr).unwrap_err();
        assert_eq!(err_default.code, ec::TLC_LIVE_WRONG_FORMULA_FORMAT);
        let err_flag_off = process_liveness_with_ext(&expr, false).unwrap_err();
        assert_eq!(err_flag_off.code, ec::TLC_LIVE_WRONG_FORMULA_FORMAT);
    }
}

#[test]
fn oracle_matches_eventually_action_property() {
    let formula = LiveExpr::All(Box::new(LiveExpr::Neg(Box::new(action(1)))));
    let mut rng = Rng(0x1C00_0001_CAFE_BABE);
    let graphs: Vec<RawGraph> = (0..180).map(|_| rng.gen_graph(4, 1, 0)).collect();
    verify_against_oracle(&formula, &graphs);
}

#[test]
fn oracle_matches_implication_always_action_property() {
    let formula = LiveExpr::Conj(vec![
        LiveExpr::All(Box::new(LiveExpr::Even(Box::new(state(1))))),
        LiveExpr::Even(Box::new(LiveExpr::Neg(Box::new(action(2))))),
    ]);
    let mut rng = Rng(0x1C00_0002_DEAD_BEEF);
    let graphs: Vec<RawGraph> = (0..180).map(|_| rng.gen_graph(4, 1, 1)).collect();
    verify_against_oracle(&formula, &graphs);
}

#[test]
fn oracle_matches_wf_and_eventually_action() {
    let formula = LiveExpr::Conj(vec![
        LiveExpr::All(Box::new(LiveExpr::Even(Box::new(state(1))))),
        LiveExpr::All(Box::new(LiveExpr::Even(Box::new(action(2))))),
        LiveExpr::Even(Box::new(LiveExpr::All(Box::new(action(3))))),
        LiveExpr::All(Box::new(LiveExpr::Neg(Box::new(action(4))))),
    ]);
    let mut rng = Rng(0x1C00_0003_ABCD_EF01);
    let graphs: Vec<RawGraph> = (0..220).map(|_| rng.gen_graph(4, 3, 1)).collect();
    verify_against_oracle(&formula, &graphs);
}

#[test]
fn oracle_matches_wf_and_implication_always_action() {
    let formula = LiveExpr::Conj(vec![
        LiveExpr::All(Box::new(LiveExpr::Even(Box::new(state(1))))),
        LiveExpr::All(Box::new(LiveExpr::Even(Box::new(action(2))))),
        LiveExpr::Even(Box::new(LiveExpr::All(Box::new(action(3))))),
        LiveExpr::Even(Box::new(LiveExpr::Neg(Box::new(action(4))))),
    ]);
    let mut rng = Rng(0x1C00_0004_9876_5432);
    let graphs: Vec<RawGraph> = (0..220).map(|_| rng.gen_graph(4, 3, 1)).collect();
    verify_against_oracle(&formula, &graphs);
}

#[test]
fn oracle_matches_multi_even_and_always_actions() {
    let formula = LiveExpr::Conj(vec![
        LiveExpr::All(Box::new(action(1))),
        LiveExpr::Even(Box::new(action(2))),
        LiveExpr::Even(Box::new(action(3))),
    ]);
    let mut rng = Rng(0x1C00_0005_F00D_FACE);
    let graphs: Vec<RawGraph> = (0..220).map(|_| rng.gen_graph(4, 3, 0)).collect();
    verify_against_oracle(&formula, &graphs);
}

#[test]
fn edge_cases_prefix_filter_prefix_even_ea_and_overflow() {
    let always_only = LiveExpr::All(Box::new(action(1)));
    let bad_prefix = RawGraph {
        nodes: 2,
        inits: vec![0],
        state_bits: vec![0, 0],
        edges: vec![
            RawEdge {
                from: 0,
                to: 1,
                bits: 0,
            },
            RawEdge {
                from: 1,
                to: 1,
                bits: 1,
            },
        ],
    };
    let always_sol = process_liveness_with_ext(&always_only, true).expect("always");
    assert!(!oracle_accepts(&bad_prefix, &always_sol[0].pems()[0]));
    verify_against_oracle(&always_only, &[bad_prefix]);

    let even_and_ea = LiveExpr::Conj(vec![
        LiveExpr::All(Box::new(action(1))),
        LiveExpr::Even(Box::new(LiveExpr::All(Box::new(action(2))))),
        LiveExpr::Even(Box::new(action(3))),
    ]);
    let ee_sol = process_liveness_with_ext(&even_and_ea, true).expect("ee");
    let ee_pem = &ee_sol[0].pems()[0];
    let aa_bit = 1u64 << ee_pem.always_action[0];
    let ea_bit = 1u64 << ee_pem.ea_action[0];
    let ev_bit = 1u64 << ee_pem.even_action[0];
    let prefix_even_and_failing_ea = RawGraph {
        nodes: 3,
        inits: vec![0],
        state_bits: vec![0, 0, 0],
        edges: vec![
            RawEdge {
                from: 0,
                to: 1,
                bits: aa_bit | ev_bit,
            },
            RawEdge {
                from: 1,
                to: 2,
                bits: aa_bit | ea_bit,
            },
            RawEdge {
                from: 2,
                to: 1,
                bits: aa_bit | ea_bit,
            },
        ],
    };
    assert!(oracle_accepts(&prefix_even_and_failing_ea, ee_pem));
    verify_against_oracle(&even_and_ea, &[prefix_even_and_failing_ea]);

    let nine_evens = LiveExpr::Conj(
        (1..=9)
            .map(|i| LiveExpr::Even(Box::new(action(i))))
            .collect(),
    );
    let err = process_liveness_with_ext(&nine_evens, true).unwrap_err();
    assert_eq!(err.code, ec::TLC_LIVE_WRONG_FORMULA_FORMAT);
}

#[test]
fn tableau_combines_with_always_and_even_actions() {
    let formula = LiveExpr::Conj(vec![
        LiveExpr::Even(Box::new(state(1))),
        LiveExpr::All(Box::new(action(2))),
        LiveExpr::Even(Box::new(action(3))),
    ]);
    let solutions = process_liveness_with_ext(&formula, true).expect("tableau ext");
    assert_eq!(solutions.len(), 1);
    assert!(solutions[0].has_tableau());
    let tab_len = solutions[0].tableau().expect("tableau").len();
    let all_cons = CheckBits::from_bools(&vec![true; tab_len]);
    let pem = &solutions[0].pems()[0];
    let aa_bit = 1u64 << pem.always_action[0];
    let ev_bit = 1u64 << pem.even_action[0];
    let worker = LiveWorker::new(solutions.clone());

    let mut compact = CompactBehaviorGraph::from_solutions(&solutions, false);
    compact.add_init(10, &[CheckBits::from_bools(&[false])]);
    compact.record_step(CompactStep {
        current_fp: 10,
        state_bits: &[CheckBits::from_bools(&[false])],
        target_fps: &[20],
        per_solution_actions: &[vec![mask_to_bits(aa_bit | ev_bit)]],
        per_solution_consistent: &[vec![all_cons.clone()]],
        generation: &[0],
        has_dup_fp: false,
    });
    compact.record_step(CompactStep {
        current_fp: 20,
        state_bits: &[CheckBits::from_bools(&[true])],
        target_fps: &[20],
        per_solution_actions: &[vec![mask_to_bits(aa_bit)]],
        per_solution_consistent: &[vec![all_cons]],
        generation: &[0],
        has_dup_fp: false,
    });
    let cex = worker
        .check_compact_solution(0, &compact, true)
        .expect("tableau ext counterexample");
    assert_eq!(cex.path, vec![10, 20]);
    assert!(cex.stuttering);
}

#[test]
fn partial_check_waits_until_nodes_are_expanded() {
    let formula = LiveExpr::Conj(vec![
        LiveExpr::All(Box::new(action(1))),
        LiveExpr::Even(Box::new(action(2))),
    ]);
    let solutions = process_liveness_with_ext(&formula, true).expect("ext solution");
    let worker = LiveWorker::new(solutions.clone());
    let mut compact = CompactBehaviorGraph::from_solutions(&solutions, false);
    compact.add_init(10, &[CheckBits::empty()]);
    compact.record_step(CompactStep {
        current_fp: 10,
        state_bits: &[CheckBits::empty()],
        target_fps: &[20],
        per_solution_actions: &[vec![mask_to_bits(0b11)]],
        per_solution_consistent: &[Vec::new()],
        generation: &[],
        has_dup_fp: false,
    });
    assert_eq!(worker.check_compact_solution(0, &compact, false), None);
    compact.record_step(CompactStep {
        current_fp: 20,
        state_bits: &[CheckBits::empty()],
        target_fps: &[20],
        per_solution_actions: &[vec![mask_to_bits(0b01)]],
        per_solution_consistent: &[Vec::new()],
        generation: &[],
        has_dup_fp: false,
    });
    let cex = worker
        .check_compact_solution(0, &compact, false)
        .expect("complete prefix and cycle");
    assert_eq!(cex.path, vec![10, 20]);
    assert!(cex.stuttering);
}
