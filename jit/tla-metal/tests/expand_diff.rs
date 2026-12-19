#![cfg(all(target_os = "macos", target_arch = "aarch64"))]

use tla_flat::{Addr, BinOp, Compiled, Engine, Op, Program, Reference, Region};
use tla_metal::{available, ExpandKernel};

fn program_add_one() -> Compiled {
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
    Compiled {
        next,
        predicates: Vec::new(),
    }
}

#[test]
fn metal_expand_matches_the_reference_machine() {
    if !available() {
        return;
    }
    let compiled = program_add_one();
    let mut reference = Reference::new(compiled.clone());
    let mut kernel = ExpandKernel::new(&compiled).expect("kernel");
    for state in [0u64, 3, 10] {
        let mut expected = Vec::new();
        let count = reference.successors(&[state], &mut expected).unwrap();
        assert_eq!(count, 1);
        let got = kernel.expand(&[state], 8).expect("expand");
        assert_eq!(got.successors, expected, "state {state}");
    }
    let batch = [0u64, 3, 10];
    let mut expected = Vec::new();
    for state in batch {
        let mut out = Vec::new();
        reference.successors(&[state], &mut out).unwrap();
        expected.extend(out);
    }
    let mut got = kernel.expand(&batch, 16).expect("batch").successors;
    expected.sort_unstable();
    got.sort_unstable();
    assert_eq!(got, expected);
}

fn compile_single(body: Vec<Op>) -> Compiled {
    let mut next = Program::new(1);
    next.regs = 4;
    next.body = body;
    Compiled {
        next,
        predicates: Vec::new(),
    }
}

#[test]
fn metal_expand_traps_on_div_zero_overflow_oob_and_code_two() {
    if !available() {
        return;
    }
    let div_zero = compile_single(vec![
        Op::Const { dst: 0, value: 1 },
        Op::Const { dst: 1, value: 0 },
        Op::Bin {
            op: BinOp::DivFloorI32,
            dst: 2,
            a: 0,
            b: 1,
        },
        Op::Emit,
    ]);
    let mut k = ExpandKernel::new(&div_zero).expect("div kernel");
    assert!(k.expand(&[0], 4).is_err());

    let overflow = compile_single(vec![
        Op::Const {
            dst: 0,
            value: i32::MAX as i64,
        },
        Op::Const { dst: 1, value: 1 },
        Op::Bin {
            op: BinOp::AddI32,
            dst: 2,
            a: 0,
            b: 1,
        },
        Op::Emit,
    ]);
    let mut k = ExpandKernel::new(&overflow).expect("ovf kernel");
    assert!(k.expand(&[0], 4).is_err());

    let oob = compile_single(vec![
        Op::Const { dst: 0, value: 99 },
        Op::Load {
            dst: 1,
            addr: Addr::indexed(Region::State, 0, 0, 1),
        },
        Op::Emit,
    ]);
    let mut k = ExpandKernel::new(&oob).expect("oob kernel");
    assert!(k.expand(&[0], 4).is_err());

    let mut trap_two = compile_single(vec![Op::Trap { code: 2 }]);
    trap_two.next.traps = vec!["m0".into(), "m1".into(), "m2".into()];
    let mut k = ExpandKernel::new(&trap_two).expect("trap2 kernel");
    let Err(err) = k.expand(&[0], 4) else {
        panic!("trap code 2 must fail");
    };
    assert!(!matches!(err, tla_metal::MetalError::Overflow), "{err:?}");
}

#[test]
fn metal_expand_handles_i64_min_and_for_range_at_i64_max() {
    if !available() {
        return;
    }
    let min_prog = compile_single(vec![
        Op::Const {
            dst: 0,
            value: i64::MIN,
        },
        Op::Store {
            addr: Addr::at(Region::Next, 0),
            src: 0,
        },
        Op::Emit,
    ]);
    let mut k = ExpandKernel::new(&min_prog).expect("min kernel");
    let got = k.expand(&[0], 4).expect("min expand");
    assert_eq!(got.successors, vec![i64::MIN as u64]);

    let range_prog = compile_single(vec![
        Op::Const {
            dst: 0,
            value: i64::MAX,
        },
        Op::Const {
            dst: 1,
            value: i64::MAX,
        },
        Op::ForRange {
            var: 2,
            low: 0,
            high: 1,
            body: vec![
                Op::Store {
                    addr: Addr::at(Region::Next, 0),
                    src: 2,
                },
                Op::Emit,
            ],
        },
    ]);
    let mut k = ExpandKernel::new(&range_prog).expect("range kernel");
    let got = k.expand(&[0], 4).expect("range expand");
    assert_eq!(got.successors, vec![i64::MAX as u64]);
}
