use tla_flat::{Addr, BinOp, Compiled, Engine, Machine, Op, Program, Region, Trap, UnOp};

use crate::Jit;

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, bound: u64) -> u64 {
        self.next() % bound
    }
}

const REGS: u32 = 8;
const STATE: u32 = 4;
const SCRATCH: u32 = 4;
const CONSTS: usize = 6;

const WORDS: [i64; 14] = [
    0,
    1,
    -1,
    2,
    3,
    7,
    63,
    64,
    i64::MAX,
    i64::MIN,
    i32::MAX as i64,
    i32::MIN as i64,
    1 << 31,
    -(1 << 31) - 1,
];

const BINS: [BinOp; 18] = [
    BinOp::AddI32,
    BinOp::SubI32,
    BinOp::MulI32,
    BinOp::DivFloorI32,
    BinOp::ModPosI32,
    BinOp::AddW,
    BinOp::MulW,
    BinOp::And,
    BinOp::Or,
    BinOp::Xor,
    BinOp::Shl,
    BinOp::Shr,
    BinOp::Eq,
    BinOp::Ne,
    BinOp::Lt,
    BinOp::Le,
    BinOp::Gt,
    BinOp::Ge,
];

const UNS: [UnOp; 5] = [
    UnOp::Not,
    UnOp::BitNot,
    UnOp::NegI32,
    UnOp::Popcnt,
    UnOp::Ctz,
];

struct Gen {
    rng: Rng,
}

impl Gen {
    fn reg(&mut self) -> u32 {
        self.rng.below(u64::from(REGS)) as u32
    }

    fn word(&mut self) -> i64 {
        if self.rng.below(4) == 0 {
            self.rng.next() as i64
        } else {
            WORDS[self.rng.below(WORDS.len() as u64) as usize]
        }
    }

    fn addr(&mut self, write: bool, len: u32) -> Addr {
        let (region, size) = match (write, self.rng.below(4)) {
            (true, 0) => (Region::Next, STATE),
            (true, _) => (Region::Scratch, SCRATCH),
            (false, 0) => (Region::State, STATE),
            (false, 1) => (Region::Next, STATE),
            (false, 2) => (Region::Scratch, SCRATCH),
            (false, _) => (Region::Const, CONSTS as u32),
        };
        if self.rng.below(3) == 0 {
            let stride = 1 + self.rng.below(3) as u32;
            Addr::indexed(region, self.rng.below(2) as u32, self.reg(), stride)
        } else {
            let room = size.saturating_sub(len).max(1);
            Addr::at(region, self.rng.below(u64::from(room)) as u32)
        }
    }

    fn block(&mut self, depth: u32, in_branch: bool, in_loop: bool, len: u64) -> Vec<Op> {
        (0..len)
            .filter_map(|_| self.op(depth, in_branch, in_loop))
            .flatten()
            .collect()
    }

    fn op(&mut self, depth: u32, in_branch: bool, in_loop: bool) -> Option<Vec<Op>> {
        let pick = self.rng.below(22);
        let body = |this: &mut Self, looped: bool| {
            let len = 1 + this.rng.below(4);
            this.block(depth + 1, true, looped, len)
        };
        Some(match pick {
            0 | 1 => vec![Op::Const {
                dst: self.reg(),
                value: self.word(),
            }],
            2 | 3 => vec![Op::Load {
                dst: self.reg(),
                addr: self.addr(false, 1),
            }],
            4 | 5 => vec![Op::Store {
                addr: self.addr(true, 1),
                src: self.reg(),
            }],
            6 => {
                let len = 1 + self.rng.below(3) as u32;
                let len = if self.rng.below(6) == 0 { 9 + len } else { len };
                if len > 4 {
                    return None;
                }
                vec![Op::Copy {
                    dst: self.addr(true, len),
                    src: self.addr(false, len),
                    len,
                }]
            }
            7..=10 => vec![Op::Bin {
                op: BINS[self.rng.below(BINS.len() as u64) as usize],
                dst: self.reg(),
                a: self.reg(),
                b: self.reg(),
            }],
            11 | 12 => vec![Op::Un {
                op: UNS[self.rng.below(UNS.len() as u64) as usize],
                dst: self.reg(),
                src: self.reg(),
            }],
            13 => vec![Op::Select {
                dst: self.reg(),
                cond: self.reg(),
                then: self.reg(),
                els: self.reg(),
            }],
            14 if in_branch => vec![Op::Skip { cond: self.reg() }],
            15 if in_loop => vec![Op::Break { cond: self.reg() }],
            16 => vec![Op::TrapIf {
                cond: self.reg(),
                code: self.rng.below(2) as u32,
            }],
            17 if depth < 3 => vec![Op::If {
                cond: self.reg(),
                then: body(self, in_loop),
                els: body(self, in_loop),
            }],
            18 if depth < 3 => vec![Op::Branch {
                body: body(self, in_loop),
            }],
            19 if depth < 2 => vec![Op::ForBits {
                var: self.reg(),
                mask: self.reg(),
                body: body(self, true),
            }],
            20 if depth < 2 => {
                let (low, high) = (self.reg(), self.reg());
                let lo = self.rng.below(3) as i64;
                let hi = lo + self.rng.below(4) as i64 - 1;
                vec![
                    Op::Const {
                        dst: low,
                        value: lo,
                    },
                    Op::Const {
                        dst: high,
                        value: hi,
                    },
                    Op::ForRange {
                        var: self.reg(),
                        low,
                        high,
                        body: body(self, true),
                    },
                ]
            }
            21 => vec![Op::Emit],
            _ => return None,
        })
    }

    fn program(&mut self) -> Program {
        let mut program = Program::new(STATE);
        program.regs = REGS;
        program.scratch_slots = SCRATCH;
        program.consts = (0..CONSTS).map(|_| self.word() as u64).collect();
        program.traps = vec!["first".to_string(), "second".to_string()];
        let mut body: Vec<Op> = (0..REGS).map(|dst| Op::Const { dst, value: 0 }).collect();
        let len = 4 + self.rng.below(16);
        body.extend(self.block(0, true, false, len));
        program.body = body;
        program.result = Some(self.reg());
        program
    }

    fn state(&mut self) -> Vec<u64> {
        (0..STATE).map(|_| self.word() as u64).collect()
    }
}

fn same(program: &Program, states: &[Vec<u64>]) {
    let mut reference = Machine::new(program.clone());
    let mut guard = Machine::new(program.clone());
    let compiled = Compiled {
        next: program.clone(),
        predicates: vec![program.clone()],
    };
    let mut jit = Jit::new(compiled).expect("the JIT accepts a valid program");
    for state in states {
        let (mut want, mut got) = (Vec::new(), Vec::new());
        let expected = reference.successors(state, &mut want);
        let found = jit.successors(state, &mut got);
        assert_eq!(expected, found, "result on {state:?} of {program:?}");
        assert_eq!(want, got, "successors on {state:?} of {program:?}");
        let expected = guard.evaluate(state).map(|word| word != 0);
        let found = jit.holds(0, state);
        assert_eq!(expected, found, "predicate on {state:?} of {program:?}");
    }
}

#[test]
fn random_programs_match_the_reference_machine() {
    let mut gen = Gen {
        rng: Rng(0x9E37_79B9_7F4A_7C15),
    };
    for _ in 0..1500 {
        let program = gen.program();
        tla_flat::validate(&program).expect("the generator builds valid programs");
        let states: Vec<Vec<u64>> = (0..4).map(|_| gen.state()).collect();
        same(&program, &states);
    }
}

fn single(ops: Vec<Op>, regs: u32) -> Program {
    let mut program = Program::new(2);
    program.regs = regs;
    program.scratch_slots = 2;
    program.traps = vec!["boom".to_string()];
    program.body = ops;
    program
}

fn run(program: Program, state: &[u64]) -> (Result<usize, Trap>, Vec<u64>) {
    let mut jit = Jit::new(Compiled {
        next: program,
        predicates: Vec::new(),
    })
    .expect("compile");
    let mut out = Vec::new();
    let result = jit.successors(state, &mut out);
    (result, out)
}

#[test]
fn a_guard_that_fails_emits_nothing() {
    let program = single(
        vec![
            Op::Const { dst: 0, value: 0 },
            Op::Skip { cond: 0 },
            Op::Emit,
        ],
        1,
    );
    assert_eq!(run(program, &[1, 2]), (Ok(0), Vec::new()));
}

#[test]
fn an_emit_copies_the_next_region() {
    let program = single(
        vec![
            Op::Const { dst: 0, value: 9 },
            Op::Store {
                addr: Addr::at(Region::Next, 1),
                src: 0,
            },
            Op::Emit,
        ],
        1,
    );
    assert_eq!(run(program, &[1, 2]), (Ok(1), vec![1, 9]));
}

#[test]
fn an_out_of_range_index_is_a_bad_address_trap() {
    let program = single(
        vec![
            Op::Const { dst: 0, value: 5 },
            Op::Load {
                dst: 1,
                addr: Addr::indexed(Region::State, 0, 0, 1),
            },
        ],
        2,
    );
    assert_eq!(
        run(program, &[1, 2]).0,
        Err(Trap::BadAddress {
            region: "state",
            slot: 5
        })
    );
}

#[test]
fn a_program_trap_carries_its_message() {
    let program = single(vec![Op::Trap { code: 0 }], 1);
    assert_eq!(
        run(program, &[0, 0]).0,
        Err(Trap::Program {
            code: 0,
            message: "boom".to_string()
        })
    );
}

#[test]
fn a_state_of_the_wrong_width_is_refused() {
    let program = single(vec![Op::Emit], 1);
    assert_eq!(
        run(program, &[1]).0,
        Err(Trap::BadAddress {
            region: "state",
            slot: 1
        })
    );
}

#[test]
fn an_invalid_program_is_refused_before_compilation() {
    let program = single(
        vec![Op::Store {
            addr: Addr::at(Region::State, 0),
            src: 0,
        }],
        1,
    );
    let refused = Jit::new(Compiled {
        next: program,
        predicates: Vec::new(),
    });
    assert!(refused.is_err());
}

#[test]
fn uninitialized_register_starts_at_zero_on_repeated_calls() {
    let program = single(
        vec![
            Op::Store {
                addr: Addr::at(Region::Next, 0),
                src: 0,
            },
            Op::Emit,
            Op::Const { dst: 0, value: 42 },
        ],
        1,
    );
    let mut machine = Machine::new(program.clone());
    let mut jit = Jit::new(Compiled {
        next: program,
        predicates: Vec::new(),
    })
    .expect("compile");
    for _ in 0..2 {
        let (mut want, mut got) = (Vec::new(), Vec::new());
        assert_eq!(machine.successors(&[7, 9], &mut want), Ok(1));
        assert_eq!(jit.successors(&[7, 9], &mut got), Ok(1));
        assert_eq!(want, vec![0, 9]);
        assert_eq!(got, vec![0, 9]);
    }
}

#[test]
fn zero_slot_state_emits_exact_count() {
    let mut program = Program::new(0);
    program.body = vec![Op::Emit];
    let mut machine = Machine::new(program.clone());
    let mut jit = Jit::new(Compiled {
        next: program,
        predicates: Vec::new(),
    })
    .expect("compile");
    let (mut want, mut got) = (Vec::new(), Vec::new());
    assert_eq!(machine.successors(&[], &mut want), Ok(1));
    assert_eq!(jit.successors(&[], &mut got), Ok(1));
    assert!(want.is_empty());
    assert!(got.is_empty());
}

#[test]
fn for_range_handles_i64_max_without_hanging() {
    let program = single(
        vec![
            Op::Const {
                dst: 0,
                value: i64::MAX - 1,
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
        ],
        3,
    );
    let mut machine = Machine::new(program.clone());
    let mut jit = Jit::new(Compiled {
        next: program,
        predicates: Vec::new(),
    })
    .expect("compile");
    let (mut want, mut got) = (Vec::new(), Vec::new());
    assert_eq!(machine.successors(&[0, 5], &mut want), Ok(2));
    assert_eq!(jit.successors(&[0, 5], &mut got), Ok(2));
    let expected = vec![(i64::MAX - 1) as u64, 5, i64::MAX as u64, 5];
    assert_eq!(want, expected);
    assert_eq!(got, expected);
}

#[test]
fn dynamic_addr_overflow_traps_bad_address() {
    let program = single(
        vec![
            Op::Const {
                dst: 0,
                value: i64::MIN,
            },
            Op::Load {
                dst: 1,
                addr: Addr::indexed(Region::State, 0, 0, 2),
            },
        ],
        2,
    );
    let mut machine = Machine::new(program.clone());
    let mut jit = Jit::new(Compiled {
        next: program,
        predicates: Vec::new(),
    })
    .expect("compile");
    let (mut want, mut got) = (Vec::new(), Vec::new());
    let expected = Err(Trap::BadAddress {
        region: "state",
        slot: i64::MIN,
    });
    assert_eq!(machine.successors(&[1, 2], &mut want), expected);
    assert_eq!(jit.successors(&[1, 2], &mut got), expected);
}

#[test]
fn machine_evaluate_checks_state_len_and_none_result() {
    let program = single(vec![Op::Emit], 1);
    let mut machine = Machine::new(program);
    assert_eq!(
        machine.evaluate(&[1]),
        Err(Trap::BadAddress {
            region: "state",
            slot: 1
        })
    );
    assert_eq!(machine.evaluate(&[1, 2]), Ok(0));
}
