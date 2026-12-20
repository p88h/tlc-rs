#![cfg(all(target_os = "macos", target_arch = "aarch64"))]

use tla_flat::{Addr, BinOp, Compiled, Engine, FilteredLevel, Op, Program, Reference, Region};
use tla_layout::StateLayout;
use tla_metal::{available, Metal};
use tla_value::{Fp64, Value};

fn cyclic_or_deadlock_program(predicates: Vec<Program>) -> Compiled {
    let mut next = Program::new(1);
    next.regs = 2;
    next.body = vec![
        Op::Load {
            dst: 0,
            addr: Addr::at(Region::State, 0),
        },
        Op::Const { dst: 1, value: 2 },
        Op::Bin {
            op: BinOp::Lt,
            dst: 1,
            a: 0,
            b: 1,
        },
        Op::Skip { cond: 1 },
        Op::Const { dst: 1, value: 1 },
        Op::Bin {
            op: BinOp::Xor,
            dst: 0,
            a: 0,
            b: 1,
        },
        Op::Store {
            addr: Addr::at(Region::Next, 0),
            src: 0,
        },
        Op::Emit,
    ];
    Compiled { next, predicates }
}

fn inv_x_lt(bound: i64) -> Program {
    let mut pred = Program::new(1);
    pred.regs = 2;
    pred.result = Some(0);
    pred.body = vec![
        Op::Load {
            dst: 0,
            addr: Addr::at(Region::State, 0),
        },
        Op::Const {
            dst: 1,
            value: bound,
        },
        Op::Bin {
            op: BinOp::Lt,
            dst: 0,
            a: 0,
            b: 1,
        },
    ];
    pred
}

#[test]
fn expand_filter_level_tracks_parent_counts_and_deadlocks() {
    if !available() {
        return;
    }
    let compiled = cyclic_or_deadlock_program(vec![inv_x_lt(5)]);
    let layout = StateLayout::new(vec![(
        tla_intern::intern("x"),
        tla_layout::FiniteType::int(0, 10),
    )])
    .expect("layout");
    let fp64 = Fp64::from_index(0).expect("poly");
    let tables: Vec<u64> = fp64.byte_tables().iter().flatten().copied().collect();
    let (ops, blob, max_bytes) = layout.gpu_fp_program().expect("fp program");
    let mut metal = Metal::new(compiled.clone()).expect("metal");
    metal
        .prepare_fp_program(
            &ops,
            &blob,
            max_bytes,
            layout.slots() as u32,
            fp64.irred_poly(),
            &tables,
        )
        .expect("prepare");
    let mut seed_fps = Vec::new();
    for state in 0i32..3 {
        let mut row = vec![0u64; layout.slots()];
        layout
            .encode(&[Value::Int(state)], &mut row)
            .expect("encode");
        seed_fps.push(layout.fingerprint(&fp64, &row).expect("fp"));
    }
    metal.seed_visited(&seed_fps[..1]).expect("seed");

    let mut out = Vec::new();
    let mut parents = Vec::new();
    let mut fps = Vec::new();
    let mut parent_counts = Vec::new();
    let filtered = metal
        .expand_filter_level(
            &[0, 1, 2],
            &mut out,
            &mut parents,
            &mut fps,
            &mut parent_counts,
        )
        .expect("expand_filter_level")
        .expect("some");

    assert_eq!(
        filtered,
        FilteredLevel {
            kept: 1,
            invariants_ok: true,
        }
    );
    assert_eq!(parent_counts, vec![1, 1, 0]);
    assert_eq!(out, vec![1]);
    assert_eq!(parents, vec![0]);

    let mut reference = Reference::new(compiled);
    let mut ref_out = Vec::new();
    let mut ref_parents = Vec::new();
    let ref_total = reference
        .expand_level(&[0, 1, 2], &mut ref_out, &mut ref_parents)
        .expect("ref");
    let sum_counts: u32 = parent_counts.iter().sum();
    assert_eq!(sum_counts as usize, ref_total);
}

#[test]
fn expand_filter_level_detects_gpu_invariant_violation() {
    if !available() {
        return;
    }
    let compiled = cyclic_or_deadlock_program(vec![inv_x_lt(1)]);
    let layout = StateLayout::new(vec![(
        tla_intern::intern("x"),
        tla_layout::FiniteType::int(0, 10),
    )])
    .expect("layout");
    let fp64 = Fp64::from_index(0).expect("poly");
    let tables: Vec<u64> = fp64.byte_tables().iter().flatten().copied().collect();
    let (ops, blob, max_bytes) = layout.gpu_fp_program().expect("fp program");
    let mut metal = Metal::new(compiled).expect("metal");
    metal
        .prepare_fp_program(
            &ops,
            &blob,
            max_bytes,
            layout.slots() as u32,
            fp64.irred_poly(),
            &tables,
        )
        .expect("prepare");

    let mut out = Vec::new();
    let mut parents = Vec::new();
    let mut fps = Vec::new();
    let mut parent_counts = Vec::new();
    let filtered = metal
        .expand_filter_level(&[0], &mut out, &mut parents, &mut fps, &mut parent_counts)
        .expect("expand_filter_level")
        .expect("some");

    assert_eq!(
        filtered,
        FilteredLevel {
            kept: 1,
            invariants_ok: false,
        }
    );
}

#[test]
fn expand_filter_level_does_not_mutate_visited_when_fingerprint_traps() {
    if !available() {
        return;
    }
    let mut next = Program::new(1);
    next.regs = 1;
    next.body = vec![
        Op::Const { dst: 0, value: 99 },
        Op::Store {
            addr: Addr::at(Region::Next, 0),
            src: 0,
        },
        Op::Emit,
    ];
    let compiled = Compiled {
        next,
        predicates: Vec::new(),
    };
    let ops = vec![4u32, 0, 1, 0, 4, 0];
    let blob = [0u8, 0, 0, 0, 0, 0, 0, 0];
    let fp64 = Fp64::from_index(0).expect("poly");
    let tables: Vec<u64> = fp64.byte_tables().iter().flatten().copied().collect();
    let mut metal = Metal::new(compiled).expect("metal");
    metal
        .prepare_fp_program(&ops, &blob, 8, 1, fp64.irred_poly(), &tables)
        .expect("prepare");
    let mut out = Vec::new();
    let mut parents = Vec::new();
    let mut fps = Vec::new();
    let mut parent_counts = Vec::new();
    let err = metal.expand_filter_level(&[0], &mut out, &mut parents, &mut fps, &mut parent_counts);
    assert!(err.is_err(), "expected fingerprint trap, got {err:?}");
    let mut is_new = Vec::new();
    metal.filter_new(&[0u64], &mut is_new).expect("filter_new");
    assert_eq!(is_new, vec![true]);
}
