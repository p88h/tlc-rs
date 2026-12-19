use tla_flat::{Addr, Op, Program, Region};
use tla_metal::{available, compile_source, emit_predicate, emit_program, prelude};

#[test]
fn the_emitter_generates_program_and_predicate_msl_on_all_platforms() {
    let mut program = Program::new(1);
    program.regs = 2;
    program.body = vec![
        Op::Const { dst: 0, value: 1 },
        Op::Load {
            dst: 1,
            addr: Addr::at(Region::State, 0),
        },
        Op::Bin {
            op: tla_flat::BinOp::AddW,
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
    let body = emit_program("probe", &program).expect("emit program");
    assert!(body.contains("constant uint probe_STATE = 1;"));
    let mut pred = Program::new(1);
    pred.regs = 1;
    pred.body = vec![Op::Load {
        dst: 0,
        addr: Addr::at(Region::State, 0),
    }];
    pred.result = Some(0);
    let pred_msl = emit_predicate("inv", &pred).expect("emit predicate");
    assert!(pred_msl.contains("constant uint inv_STATE = 1;"));
}

#[test]
fn the_emitter_builds_msl_metal_accepts() {
    if !available() {
        return;
    }
    let mut program = Program::new(1);
    program.regs = 2;
    program.body = vec![
        Op::Const { dst: 0, value: 1 },
        Op::Load {
            dst: 1,
            addr: Addr::at(Region::State, 0),
        },
        Op::Bin {
            op: tla_flat::BinOp::AddW,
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
    let body = emit_program("probe", &program).expect("emit");
    let source = format!("{}\n{}\nkernel void probe_entry() {{}}\n", prelude(), body);
    compile_source(&source).expect("Metal compile");
}

#[test]
fn the_emitter_handles_i64_min_and_checked_ops() {
    let mut program = Program::new(1);
    program.regs = 2;
    program.body = vec![
        Op::Const {
            dst: 0,
            value: i64::MIN,
        },
        Op::Const { dst: 1, value: 0 },
        Op::Bin {
            op: tla_flat::BinOp::DivFloorI32,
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
    let body = emit_program("edge", &program).expect("emit edge");
    assert!(body.contains("(-9223372036854775807l - 1l)"));
    assert!(body.contains("tlcrs_div_floor"));
}

#[test]
fn repeated_indexed_ops_and_emits_compile_without_redefinition() {
    if !available() {
        return;
    }
    let mut program = Program::new(2);
    program.regs = 2;
    program.scratch_slots = 2;
    program.body = vec![
        Op::Const { dst: 0, value: 0 },
        Op::Load {
            dst: 1,
            addr: Addr::indexed(Region::State, 0, 0, 1),
        },
        Op::Load {
            dst: 1,
            addr: Addr::indexed(Region::State, 0, 0, 1),
        },
        Op::Store {
            addr: Addr::indexed(Region::Next, 0, 0, 1),
            src: 1,
        },
        Op::Store {
            addr: Addr::indexed(Region::Next, 0, 0, 1),
            src: 1,
        },
        Op::Copy {
            dst: Addr::indexed(Region::Scratch, 0, 0, 1),
            src: Addr::indexed(Region::State, 0, 0, 1),
            len: 1,
        },
        Op::Copy {
            dst: Addr::indexed(Region::Next, 0, 0, 1),
            src: Addr::indexed(Region::Scratch, 0, 0, 1),
            len: 1,
        },
        Op::Emit,
        Op::Emit,
    ];
    let body = emit_program("dup", &program).expect("emit dup");
    let source = format!("{}\n{}\nkernel void dup_entry() {{}}\n", prelude(), body);
    compile_source(&source).expect("Metal compile dup");
}
