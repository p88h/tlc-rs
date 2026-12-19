#![cfg(all(target_os = "macos", target_arch = "aarch64"))]

use tla_flat::{Addr, BinOp, Compiled, Op, Program, Region};
use tla_layout::StateLayout;
use tla_metal::{available, FingerprintKernel};
use tla_value::{Fp64, Value};

#[test]
fn metal_fingerprint_matches_host_layout() {
    if !available() {
        return;
    }
    let layout = StateLayout::new(vec![
        (tla_intern::intern("x"), tla_layout::FiniteType::int(0, 10)),
        (tla_intern::intern("y"), tla_layout::FiniteType::bool()),
    ])
    .expect("layout");
    let (ops, blob, max_bytes) = layout.gpu_fp_program().expect("gpu program");
    let fp64 = Fp64::from_index(0).expect("poly");
    let mut kernel = FingerprintKernel::new(&fp64, &ops, &blob, max_bytes, layout.slots() as u32)
        .expect("kernel");
    let mut states = Vec::new();
    let mut expected = Vec::new();
    for x in 0i32..4 {
        for y in [false, true] {
            let mut row = vec![0u64; layout.slots()];
            layout
                .encode(&[Value::Int(x), Value::Bool(y)], &mut row)
                .expect("encode");
            expected.push(layout.fingerprint(&fp64, &row).expect("host fp"));
            states.extend_from_slice(&row);
        }
    }
    let mut got = Vec::new();
    kernel.fingerprint(&states, &mut got).expect("gpu fp");
    assert_eq!(got, expected);
}

#[test]
fn metal_fingerprint_matches_host_union_and_seq() {
    if !available() {
        return;
    }
    let union_ty = tla_layout::FiniteType::union(vec![
        tla_layout::FiniteType::int(0, 5),
        tla_layout::FiniteType::bool(),
    ])
    .expect("union");
    let seq_ty = tla_layout::FiniteType::seq(tla_layout::FiniteType::int(0, 5), 3).expect("seq");
    let layout = StateLayout::new(vec![
        (tla_intern::intern("u"), union_ty),
        (tla_intern::intern("s"), seq_ty),
    ])
    .expect("layout");
    let (ops, blob, max_bytes) = layout.gpu_fp_program().expect("gpu program");
    let fp64 = Fp64::from_index(0).expect("poly");
    let mut kernel = FingerprintKernel::new(&fp64, &ops, &blob, max_bytes, layout.slots() as u32)
        .expect("kernel");
    let cases = [
        (Value::Int(0), Value::tuple(vec![])),
        (Value::Bool(true), Value::tuple(vec![Value::Int(3)])),
        (
            Value::Int(4),
            Value::tuple(vec![Value::Int(1), Value::Int(2), Value::Int(5)]),
        ),
        (
            Value::Bool(false),
            Value::tuple(vec![Value::Int(0), Value::Int(4)]),
        ),
    ];
    let mut states = Vec::new();
    let mut expected = Vec::new();
    for (u, s) in &cases {
        let mut row = vec![0u64; layout.slots()];
        layout
            .encode(&[u.clone(), s.clone()], &mut row)
            .expect("encode");
        expected.push(layout.fingerprint(&fp64, &row).expect("host fp"));
        states.extend_from_slice(&row);
    }
    let mut got = Vec::new();
    kernel.fingerprint(&states, &mut got).expect("gpu fp");
    assert_eq!(got, expected);
}

#[test]
fn metal_fingerprint_matches_host_composite_subset_of_records() {
    if !available() {
        return;
    }
    let floor = tla_intern::intern("floor");
    let direction = tla_intern::intern("direction");
    let calls = Value::SetOfRcds(std::sync::Arc::new(
        tla_value::lazy::SetOfRcds::new(
            vec![floor, direction],
            vec![
                Value::interval(1, 3),
                Value::set(vec![Value::string("Up"), Value::string("Down")], false),
            ],
            false,
        )
        .expect("set_of_rcds"),
    ));
    let subset_ty = tla_layout::FiniteType::from_set(&Value::subset(calls)).expect("subset");
    let layout = StateLayout::new(vec![(tla_intern::intern("calls"), subset_ty)]).expect("layout");
    let (ops, blob, max_bytes) = layout.gpu_fp_program().expect("gpu program");
    let fp64 = Fp64::from_index(0).expect("poly");
    let mut kernel = FingerprintKernel::new(&fp64, &ops, &blob, max_bytes, layout.slots() as u32)
        .expect("kernel");
    let call = |n: i32, d: &str| {
        Value::record(
            vec![floor, direction],
            vec![Value::Int(n), Value::string(d)],
            false,
        )
    };
    let sets = [
        Value::set(vec![], true),
        Value::set(vec![call(1, "Up")], true),
        Value::set(vec![call(3, "Up"), call(1, "Down")], false),
        Value::set(vec![call(1, "Up"), call(2, "Down"), call(3, "Up")], false),
    ];
    let mut states = Vec::new();
    let mut expected = Vec::new();
    for set in &sets {
        let mut row = vec![0u64; layout.slots()];
        layout
            .encode(std::slice::from_ref(set), &mut row)
            .expect("encode");
        expected.push(
            layout
                .fingerprint_reference(&fp64, &row)
                .expect("reference fp"),
        );
        states.extend_from_slice(&row);
    }
    let mut got = Vec::new();
    kernel.fingerprint(&states, &mut got).expect("gpu fp");
    assert_eq!(got, expected);
}

#[test]
fn the_expand_program_still_builds() {
    let mut next = Program::new(1);
    next.regs = 2;
    next.body = vec![
        Op::Load {
            dst: 0,
            addr: Addr::at(Region::State, 0),
        },
        Op::Const { dst: 1, value: 1 },
        Op::Bin {
            op: BinOp::AddW,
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
    let _ = Compiled {
        next,
        predicates: Vec::new(),
    };
}
