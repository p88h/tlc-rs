use crate::{validate, Addr, BinOp, Compiled, Engine, Op, Program, Reference, Region, Trap, UnOp};

fn state(slot: u32) -> Addr {
    Addr::at(Region::State, slot)
}

fn next(slot: u32) -> Addr {
    Addr::at(Region::Next, slot)
}

fn counter(limit: i64) -> Program {
    let mut program = Program::new(1);
    program.regs = 5;
    program.body = vec![
        Op::Load {
            dst: 0,
            addr: state(0),
        },
        Op::Const {
            dst: 1,
            value: limit,
        },
        Op::Bin {
            op: BinOp::Lt,
            dst: 2,
            a: 0,
            b: 1,
        },
        Op::Skip { cond: 2 },
        Op::Const { dst: 3, value: 1 },
        Op::Bin {
            op: BinOp::AddI32,
            dst: 4,
            a: 0,
            b: 3,
        },
        Op::Store {
            addr: next(0),
            src: 4,
        },
        Op::Emit,
    ];
    program
}

fn run(program: Program, from: &[u64]) -> Result<Vec<u64>, Trap> {
    validate(&program).expect("valid");
    let mut engine = Reference::new(Compiled {
        next: program,
        predicates: Vec::new(),
    });
    let mut out = Vec::new();
    engine.successors(from, &mut out).map(|_| out)
}

#[test]
fn a_guard_that_holds_emits_one_successor() {
    assert_eq!(run(counter(3), &[1]).unwrap(), vec![2]);
}

#[test]
fn a_guard_that_fails_emits_nothing() {
    assert!(run(counter(3), &[3]).unwrap().is_empty());
}

#[test]
fn a_set_bit_loop_branches_in_ascending_order() {
    let mut program = Program::new(2);
    program.regs = 3;
    program.body = vec![
        Op::Load {
            dst: 0,
            addr: state(0),
        },
        Op::ForBits {
            var: 1,
            mask: 0,
            body: vec![
                Op::Store {
                    addr: next(1),
                    src: 1,
                },
                Op::Emit,
            ],
        },
    ];
    let out = run(program, &[0b10110, 0]).unwrap();
    assert_eq!(out, vec![0b10110, 1, 0b10110, 2, 0b10110, 4]);
}

#[test]
fn a_skip_inside_a_loop_ends_only_that_iteration() {
    let mut program = Program::new(1);
    program.regs = 4;
    program.body = vec![
        Op::Const { dst: 0, value: 1 },
        Op::Const { dst: 1, value: 4 },
        Op::Const { dst: 3, value: 2 },
        Op::ForRange {
            var: 2,
            low: 0,
            high: 1,
            body: vec![
                Op::Bin {
                    op: BinOp::Ne,
                    dst: 3,
                    a: 2,
                    b: 3,
                },
                Op::Skip { cond: 3 },
                Op::Store {
                    addr: next(0),
                    src: 2,
                },
                Op::Emit,
                Op::Const { dst: 3, value: 2 },
            ],
        },
    ];
    let out = run(program, &[0]).unwrap();
    assert_eq!(out, vec![1, 3, 4]);
}

#[test]
fn a_break_leaves_the_loop() {
    let mut program = Program::new(1);
    program.regs = 4;
    program.body = vec![
        Op::Const { dst: 0, value: 1 },
        Op::Const { dst: 1, value: 9 },
        Op::Const { dst: 3, value: 3 },
        Op::ForRange {
            var: 2,
            low: 0,
            high: 1,
            body: vec![
                Op::Store {
                    addr: next(0),
                    src: 2,
                },
                Op::Emit,
                Op::Bin {
                    op: BinOp::Eq,
                    dst: 0,
                    a: 2,
                    b: 3,
                },
                Op::Break { cond: 0 },
                Op::Const { dst: 0, value: 1 },
            ],
        },
    ];
    let out = run(program, &[0]).unwrap();
    assert_eq!(out, vec![1, 2, 3]);
}

#[test]
fn integer_overflow_is_a_trap_not_a_wrap() {
    let mut program = Program::new(1);
    program.regs = 3;
    program.body = vec![
        Op::Const {
            dst: 0,
            value: i64::from(i32::MAX),
        },
        Op::Const { dst: 1, value: 1 },
        Op::Bin {
            op: BinOp::AddI32,
            dst: 2,
            a: 0,
            b: 1,
        },
    ];
    assert_eq!(run(program, &[0]).unwrap_err(), Trap::Overflow);
}

#[test]
fn an_address_outside_the_region_is_a_trap() {
    let mut program = Program::new(2);
    program.regs = 2;
    program.body = vec![
        Op::Const { dst: 0, value: 5 },
        Op::Load {
            dst: 1,
            addr: Addr::indexed(Region::State, 0, 0, 1),
        },
    ];
    assert!(matches!(
        run(program, &[0, 0]).unwrap_err(),
        Trap::BadAddress { .. }
    ));
}

#[test]
fn the_validator_refuses_a_malformed_program() {
    let mut program = Program::new(1);
    program.regs = 1;
    program.body = vec![Op::Break { cond: 0 }];
    assert!(validate(&program).is_err());
    program.body = vec![Op::Load {
        dst: 7,
        addr: state(0),
    }];
    assert!(validate(&program).is_err());
    program.body = vec![Op::Store {
        addr: state(0),
        src: 0,
    }];
    assert!(validate(&program).is_err());
    program.body = vec![Op::Trap { code: 0 }];
    assert!(validate(&program).is_err());
}

#[test]
fn a_predicate_reads_its_result_register() {
    let mut predicate = Program::new(2);
    predicate.regs = 4;
    predicate.result = Some(3);
    predicate.body = vec![
        Op::Load {
            dst: 0,
            addr: state(0),
        },
        Op::Load {
            dst: 1,
            addr: state(1),
        },
        Op::Un {
            op: UnOp::Popcnt,
            dst: 2,
            src: 0,
        },
        Op::Bin {
            op: BinOp::Le,
            dst: 3,
            a: 2,
            b: 1,
        },
    ];
    validate(&predicate).unwrap();
    let mut engine = Reference::new(Compiled {
        next: counter(1).clone_with_slots(2),
        predicates: vec![predicate],
    });
    assert!(engine.holds(0, &[0b11, 2]).unwrap());
    assert!(!engine.holds(0, &[0b111, 2]).unwrap());
    assert!(engine.holds(1, &[0, 0]).is_err());
}

trait WithSlots {
    fn clone_with_slots(&self, slots: u32) -> Program;
}

impl WithSlots for Program {
    fn clone_with_slots(&self, slots: u32) -> Program {
        let mut copy = self.clone();
        copy.state_slots = slots;
        copy.next_slots = slots;
        copy
    }
}

#[test]
fn a_table_in_the_const_region_translates_an_index() {
    let mut program = Program::new(1);
    program.regs = 3;
    program.consts = vec![7, 5, 9];
    program.body = vec![
        Op::Load {
            dst: 0,
            addr: state(0),
        },
        Op::Load {
            dst: 1,
            addr: Addr::indexed(Region::Const, 0, 0, 1),
        },
        Op::Store {
            addr: next(0),
            src: 1,
        },
        Op::Emit,
        Op::Store {
            addr: Addr::at(Region::Const, 0),
            src: 1,
        },
    ];
    assert!(validate(&program).is_err());
    program.body.pop();
    assert_eq!(run(program.clone(), &[2]).unwrap(), vec![9]);
    assert!(matches!(
        run(program, &[3]).unwrap_err(),
        Trap::BadAddress { .. }
    ));
}

fn binary(op: BinOp, a: i64, b: i64) -> Result<Vec<u64>, Trap> {
    let mut program = Program::new(1);
    program.regs = 3;
    program.body = vec![
        Op::Const { dst: 0, value: a },
        Op::Const { dst: 1, value: b },
        Op::Bin {
            op,
            dst: 2,
            a: 0,
            b: 1,
        },
        Op::Store {
            addr: next(0),
            src: 2,
        },
        Op::Emit,
    ];
    run(program, &[0])
}

fn signed(value: i64) -> u64 {
    value as u64
}

#[test]
fn floor_division_rounds_toward_negative_infinity() {
    assert_eq!(binary(BinOp::DivFloorI32, 7, 2).unwrap(), vec![signed(3)]);
    assert_eq!(binary(BinOp::DivFloorI32, -7, 2).unwrap(), vec![signed(-4)]);
    assert_eq!(binary(BinOp::DivFloorI32, 7, -2).unwrap(), vec![signed(-4)]);
    assert_eq!(binary(BinOp::DivFloorI32, -7, -2).unwrap(), vec![signed(3)]);
}

#[test]
fn floor_division_by_zero_is_a_trap() {
    assert_eq!(
        binary(BinOp::DivFloorI32, 1, 0).unwrap_err(),
        Trap::DivisionByZero
    );
}

#[test]
fn floor_division_overflow_is_a_trap() {
    assert_eq!(
        binary(BinOp::DivFloorI32, i64::from(i32::MIN), -1).unwrap_err(),
        Trap::Overflow
    );
}

#[test]
fn floor_division_of_the_widest_word_by_minus_one_is_a_trap() {
    assert_eq!(
        binary(BinOp::DivFloorI32, i64::MIN, -1).unwrap_err(),
        Trap::Overflow
    );
    assert_eq!(binary(BinOp::DivFloorI32, 9, -1).unwrap(), vec![signed(-9)]);
}

#[test]
fn positive_modulus_is_never_negative() {
    assert_eq!(binary(BinOp::ModPosI32, 7, 3).unwrap(), vec![signed(1)]);
    assert_eq!(binary(BinOp::ModPosI32, -7, 3).unwrap(), vec![signed(2)]);
    assert_eq!(binary(BinOp::ModPosI32, 0, 3).unwrap(), vec![signed(0)]);
}

#[test]
fn a_modulus_that_is_not_positive_is_a_trap() {
    assert_eq!(
        binary(BinOp::ModPosI32, 5, 0).unwrap_err(),
        Trap::BadModulus(0)
    );
    assert_eq!(
        binary(BinOp::ModPosI32, 5, -2).unwrap_err(),
        Trap::BadModulus(-2)
    );
}
