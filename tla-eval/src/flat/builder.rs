use tla_flat::{Addr, BinOp, Op, Program, Reg, UnOp};

pub(super) struct Builder {
    stack: Vec<Vec<Op>>,
    regs: u32,
    consts: Vec<u64>,
    scratch: u32,
    traps: Vec<String>,
}

impl Builder {
    pub fn new() -> Builder {
        Builder {
            stack: vec![Vec::new()],
            regs: 0,
            consts: Vec::new(),
            scratch: 0,
            traps: Vec::new(),
        }
    }

    pub fn reg(&mut self) -> Reg {
        self.regs += 1;
        self.regs - 1
    }

    pub fn push(&mut self, op: Op) {
        if let Some(top) = self.stack.last_mut() {
            top.push(op);
        }
    }

    pub fn open(&mut self) {
        self.stack.push(Vec::new());
    }

    pub fn close(&mut self) -> Vec<Op> {
        self.stack.pop().unwrap_or_default()
    }

    pub fn konst(&mut self, value: i64) -> Reg {
        let dst = self.reg();
        self.push(Op::Const { dst, value });
        dst
    }

    pub fn load(&mut self, addr: Addr) -> Reg {
        let dst = self.reg();
        self.push(Op::Load { dst, addr });
        dst
    }

    pub fn store(&mut self, addr: Addr, src: Reg) {
        self.push(Op::Store { addr, src });
    }

    pub fn copy(&mut self, dst: Addr, src: Addr, len: u32) {
        if len > 0 {
            self.push(Op::Copy { dst, src, len });
        }
    }

    pub fn bin(&mut self, op: BinOp, a: Reg, b: Reg) -> Reg {
        let dst = self.reg();
        self.push(Op::Bin { op, dst, a, b });
        dst
    }

    pub fn un(&mut self, op: UnOp, src: Reg) -> Reg {
        let dst = self.reg();
        self.push(Op::Un { op, dst, src });
        dst
    }

    pub fn assign(&mut self, dst: Reg, src: Reg) {
        let zero = self.konst(0);
        self.push(Op::Bin {
            op: BinOp::AddW,
            dst,
            a: src,
            b: zero,
        });
    }

    pub fn table(&mut self, words: &[u64]) -> u32 {
        if let Some(at) = self
            .consts
            .windows(words.len().max(1))
            .position(|window| window == words)
            .filter(|_| !words.is_empty())
        {
            return at as u32;
        }
        let base = self.consts.len() as u32;
        self.consts.extend_from_slice(words);
        base
    }

    pub fn scratch(&mut self, slots: usize) -> u32 {
        let base = self.scratch;
        self.scratch += slots as u32;
        base
    }

    pub fn trap(&mut self, message: &str) -> u32 {
        if let Some(at) = self.traps.iter().position(|known| known == message) {
            return at as u32;
        }
        self.traps.push(message.to_string());
        (self.traps.len() - 1) as u32
    }

    pub fn trap_if(&mut self, cond: Reg, message: &str) {
        let code = self.trap(message);
        self.push(Op::TrapIf { cond, code });
    }

    pub fn finish(mut self, state_slots: u32, result: Option<Reg>) -> Program {
        let mut program = Program::new(state_slots);
        program.regs = self.regs;
        program.consts = self.consts;
        program.scratch_slots = self.scratch;
        program.traps = self.traps;
        program.result = result;
        program.body = self.stack.pop().unwrap_or_default();
        program
    }
}
