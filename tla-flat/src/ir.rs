pub type Reg = u32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Region {
    State,
    Next,
    Scratch,
    Const,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Addr {
    pub region: Region,
    pub base: u32,
    pub index: Option<(Reg, u32)>,
}

impl Addr {
    pub fn at(region: Region, base: u32) -> Addr {
        Addr {
            region,
            base,
            index: None,
        }
    }

    pub fn indexed(region: Region, base: u32, reg: Reg, stride: u32) -> Addr {
        Addr {
            region,
            base,
            index: Some((reg, stride)),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinOp {
    AddI32,
    SubI32,
    MulI32,
    DivFloorI32,
    ModPosI32,
    AddW,
    MulW,
    And,
    Or,
    Xor,
    Shl,
    Shr,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnOp {
    Not,
    BitNot,
    NegI32,
    Popcnt,
    Ctz,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Op {
    Const {
        dst: Reg,
        value: i64,
    },
    Load {
        dst: Reg,
        addr: Addr,
    },
    Store {
        addr: Addr,
        src: Reg,
    },
    Copy {
        dst: Addr,
        src: Addr,
        len: u32,
    },
    Bin {
        op: BinOp,
        dst: Reg,
        a: Reg,
        b: Reg,
    },
    Un {
        op: UnOp,
        dst: Reg,
        src: Reg,
    },
    Select {
        dst: Reg,
        cond: Reg,
        then: Reg,
        els: Reg,
    },
    Skip {
        cond: Reg,
    },
    Break {
        cond: Reg,
    },
    Trap {
        code: u32,
    },
    TrapIf {
        cond: Reg,
        code: u32,
    },
    If {
        cond: Reg,
        then: Vec<Op>,
        els: Vec<Op>,
    },
    Branch {
        body: Vec<Op>,
    },
    ForBits {
        var: Reg,
        mask: Reg,
        body: Vec<Op>,
    },
    ForRange {
        var: Reg,
        low: Reg,
        high: Reg,
        body: Vec<Op>,
    },
    Emit,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Program {
    pub regs: u32,
    pub state_slots: u32,
    pub next_slots: u32,
    pub scratch_slots: u32,
    pub consts: Vec<u64>,
    pub result: Option<Reg>,
    pub traps: Vec<String>,
    pub body: Vec<Op>,
}

impl Program {
    pub fn new(state_slots: u32) -> Program {
        Program {
            regs: 0,
            state_slots,
            next_slots: state_slots,
            scratch_slots: 0,
            consts: Vec::new(),
            result: None,
            traps: Vec::new(),
            body: Vec::new(),
        }
    }
}
