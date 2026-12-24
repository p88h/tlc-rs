use tla_eval::context::Context;
use tla_sema::graph::Nid;

use crate::liveness::bt_graph::CheckBits;
use crate::liveness::compact_graph::{CompactBehaviorGraph, CompactStep};
use crate::liveness::solution::OrderOfSolution;
use crate::liveness::while_plus::{
    check_while_plus_graph, CompiledSafetyProp, SafetyProp, WhilePlusObligation,
};
use crate::liveness::LiveExpr;

fn state_expr(id: u32) -> LiveExpr {
    LiveExpr::State(Nid(id), Context::empty(), id, None)
}

fn action_expr(id: u32) -> LiveExpr {
    LiveExpr::Action(Nid(id), Context::empty(), id, None)
}

fn build_graph(
    state_count: usize,
    state_preds: &[u8],
    adj: &[Vec<(usize, u8)>],
    inits: &[usize],
) -> CompactBehaviorGraph {
    let sol = OrderOfSolution::from_bins(
        vec![state_expr(1), state_expr(2), state_expr(3)],
        vec![action_expr(10), action_expr(11)],
    );
    let mut g = CompactBehaviorGraph::from_solutions(&[sol], false);
    for &init in inits {
        let mut bits = CheckBits::empty();
        for bit in 0..3 {
            if ((state_preds[init] >> bit) & 1) != 0 {
                bits.set(bit);
            }
        }
        g.add_init((init + 1) as u64, &[bits]);
    }
    for s in 0..state_count {
        let mut sbits = CheckBits::empty();
        for bit in 0..3 {
            if ((state_preds[s] >> bit) & 1) != 0 {
                sbits.set(bit);
            }
        }
        let mut target_fps = Vec::new();
        let mut actions = Vec::new();
        let mut generation = Vec::new();
        for (pos, &(t, amask)) in adj[s].iter().enumerate() {
            target_fps.push((t + 1) as u64);
            let mut abits = CheckBits::empty();
            for bit in 0..2 {
                if ((amask >> bit) & 1) != 0 {
                    abits.set(bit);
                }
            }
            actions.push(abits);
            generation.push(pos as u32);
        }
        g.record_step(CompactStep {
            current_fp: (s + 1) as u64,
            state_bits: &[sbits],
            target_fps: &target_fps,
            per_solution_actions: &[actions],
            per_solution_consistent: &[Vec::new()],
            generation: &generation,
            has_dup_fp: false,
        });
    }
    g
}

fn oracle_prefix_holds(
    prop: &SafetyProp,
    states: &[usize],
    edges: &[u8],
    state_preds: &[u8],
) -> bool {
    if states.is_empty() {
        return true;
    }
    match prop {
        SafetyProp::True => true,
        SafetyProp::Init(atom) => ((state_preds[states[0]] >> atom) & 1) != 0,
        SafetyProp::AlwaysState(atom) => {
            states.iter().all(|&s| ((state_preds[s] >> atom) & 1) != 0)
        }
        SafetyProp::AlwaysAction(atom) => edges.iter().all(|&a| ((a >> atom) & 1) != 0),
        SafetyProp::Conj(items) => items
            .iter()
            .all(|item| oracle_prefix_holds(item, states, edges, state_preds)),
        SafetyProp::WhilePlus(env, sys) => (0..states.len()).all(|n| {
            let e_states = &states[..n];
            let e_edges = if n <= 1 { &[] } else { &edges[..n - 1] };
            let m_states = &states[..=n];
            let m_edges = &edges[..n];
            !oracle_prefix_holds(env, e_states, e_edges, state_preds)
                || oracle_prefix_holds(sys, m_states, m_edges, state_preds)
        }),
    }
}

#[allow(clippy::too_many_arguments)]
fn oracle_has_violation(
    prop: &SafetyProp,
    init_guard: Option<usize>,
    always_suffix: bool,
    state_preds: &[u8],
    adj: &[Vec<(usize, u8)>],
    inits: &[usize],
    fair_reachable: Option<&[bool]>,
    max_len: usize,
) -> bool {
    let mut reachable = vec![false; state_preds.len()];
    let mut stack: Vec<usize> = inits.to_vec();
    while let Some(s) = stack.pop() {
        if !reachable[s] {
            reachable[s] = true;
            for &(t, _) in &adj[s] {
                stack.push(t);
            }
        }
    }
    let seeds: Vec<usize> = if always_suffix {
        (0..state_preds.len()).filter(|&s| reachable[s]).collect()
    } else {
        inits
            .iter()
            .copied()
            .filter(|&s| init_guard.is_none_or(|g| ((state_preds[s] >> g) & 1) != 0))
            .collect()
    };
    let mut dfs: Vec<(Vec<usize>, Vec<u8>)> =
        seeds.into_iter().map(|s| (vec![s], vec![])).collect();
    while let Some((states, edges)) = dfs.pop() {
        let last = *states.last().unwrap();
        let is_fair = fair_reachable.is_none_or(|fr| fr[last]);
        if is_fair && !oracle_prefix_holds(prop, &states, &edges, state_preds) {
            return true;
        }
        if states.len() < max_len {
            for &(t, amask) in &adj[last] {
                let mut ns = states.clone();
                ns.push(t);
                let mut ne = edges.clone();
                ne.push(amask);
                dfs.push((ns, ne));
            }
        }
    }
    false
}

fn next_u64(seed: &mut u64) -> u64 {
    let mut x = *seed;
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    *seed = x;
    x
}

#[test]
fn while_plus_matches_brute_force_prefix_oracle() {
    let formulas: Vec<(SafetyProp, Option<usize>, bool)> = vec![
        (
            SafetyProp::WhilePlus(Box::new(SafetyProp::Init(0)), Box::new(SafetyProp::Init(1))),
            None,
            false,
        ),
        (
            SafetyProp::WhilePlus(
                Box::new(SafetyProp::AlwaysState(0)),
                Box::new(SafetyProp::AlwaysState(1)),
            ),
            None,
            false,
        ),
        (
            SafetyProp::WhilePlus(
                Box::new(SafetyProp::Conj(vec![
                    SafetyProp::Init(0),
                    SafetyProp::AlwaysAction(0),
                ])),
                Box::new(SafetyProp::Conj(vec![
                    SafetyProp::Init(1),
                    SafetyProp::AlwaysAction(1),
                ])),
            ),
            None,
            false,
        ),
        (
            SafetyProp::WhilePlus(
                Box::new(SafetyProp::AlwaysState(0)),
                Box::new(SafetyProp::WhilePlus(
                    Box::new(SafetyProp::AlwaysState(1)),
                    Box::new(SafetyProp::AlwaysState(2)),
                )),
            ),
            None,
            false,
        ),
        (
            SafetyProp::WhilePlus(
                Box::new(SafetyProp::WhilePlus(
                    Box::new(SafetyProp::AlwaysState(0)),
                    Box::new(SafetyProp::AlwaysState(1)),
                )),
                Box::new(SafetyProp::AlwaysState(2)),
            ),
            None,
            false,
        ),
        (
            SafetyProp::WhilePlus(
                Box::new(SafetyProp::AlwaysState(0)),
                Box::new(SafetyProp::AlwaysState(1)),
            ),
            None,
            true,
        ),
        (
            SafetyProp::WhilePlus(
                Box::new(SafetyProp::AlwaysState(0)),
                Box::new(SafetyProp::AlwaysState(1)),
            ),
            Some(2),
            false,
        ),
    ];

    let mut rng = 0x5EED_CAFE_1234_5678u64;
    for case in 0..80 {
        let n = 2 + (next_u64(&mut rng) as usize % 3);
        let state_preds: Vec<u8> = (0..n).map(|_| (next_u64(&mut rng) & 7) as u8).collect();
        let mut adj = vec![Vec::new(); n];
        for edges in &mut adj {
            let deg = 1 + (next_u64(&mut rng) as usize % 2);
            for _ in 0..deg {
                let target = next_u64(&mut rng) as usize % n;
                let amask = (next_u64(&mut rng) & 3) as u8;
                edges.push((target, amask));
            }
        }
        let init_count = 1 + (next_u64(&mut rng) as usize % 2);
        let inits: Vec<usize> = (0..init_count)
            .map(|_| next_u64(&mut rng) as usize % n)
            .collect();
        let use_fair = case % 3 == 0;
        let fair_vec: Vec<bool> = (0..n).map(|_| (next_u64(&mut rng) & 1) != 0).collect();
        let fair_opt = if use_fair {
            Some(fair_vec.as_slice())
        } else {
            None
        };
        let graph = build_graph(n, &state_preds, &adj, &inits);
        let fair_graph_vec: Vec<bool> = (0..graph.node_count())
            .map(|node_idx| {
                let s = (graph.node_fp(node_idx) - 1) as usize;
                fair_vec[s]
            })
            .collect();
        let fair_graph_opt = if use_fair {
            Some(fair_graph_vec.as_slice())
        } else {
            None
        };
        for (prop, guard, suffix) in &formulas {
            let compiled = CompiledSafetyProp::compile(prop).expect("compile");
            let ob = WhilePlusObligation {
                branch: 0,
                prop: compiled,
                init_guard: *guard,
                always_suffix: *suffix,
            };
            let cex = check_while_plus_graph(&[ob], &graph, fair_graph_opt);
            let actual = cex.is_some();
            let expected = oracle_has_violation(
                prop,
                *guard,
                *suffix,
                &state_preds,
                &adj,
                &inits,
                fair_opt,
                6,
            );
            assert_eq!(
                actual, expected,
                "case={case} guard={guard:?} suffix={suffix} fair={fair_opt:?} preds={state_preds:?} adj={adj:?} inits={inits:?} cex={cex:?} prop={prop:?}"
            );
        }
    }
}

#[test]
fn one_step_longer_passes_when_m_breaks_after_e_and_fails_on_same_step() {
    let prop = SafetyProp::WhilePlus(
        Box::new(SafetyProp::AlwaysState(0)),
        Box::new(SafetyProp::AlwaysState(1)),
    );
    let compiled = CompiledSafetyProp::compile(&prop).expect("compile");
    let ob = WhilePlusObligation {
        branch: 0,
        prop: compiled,
        init_guard: None,
        always_suffix: false,
    };

    let pass_graph = build_graph(
        4,
        &[0b11, 0b10, 0b00, 0b00],
        &[vec![(1, 0)], vec![(2, 0)], vec![(3, 0)], vec![(3, 0)]],
        &[0],
    );
    assert!(check_while_plus_graph(std::slice::from_ref(&ob), &pass_graph, None).is_none());

    let fail_graph = build_graph(
        3,
        &[0b11, 0b00, 0b00],
        &[vec![(1, 0)], vec![(2, 0)], vec![(2, 0)]],
        &[0],
    );
    let cex = check_while_plus_graph(&[ob], &fail_graph, None).expect("same-step break fails");
    assert!(cex.stuttering);
    assert_eq!(cex.path, vec![1, 2]);
}
