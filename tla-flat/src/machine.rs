use crate::error::Trap;
use crate::ir::{Addr, BinOp, Op, Program, Region, UnOp};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Flow {
    Next,
    Skip,
    Break,
}

#[derive(Debug)]
pub struct Machine {
    program: Program,
    regs: Vec<i64>,
    next: Vec<u64>,
    scratch: Vec<u64>,
}

struct Run<'a> {
    state: &'a [u64],
    out: &'a mut Vec<u64>,
    emitted: usize,
}

impl Machine {
    pub fn new(program: Program) -> Machine {
        Machine {
            regs: vec![0; program.regs as usize],
            next: vec![0; program.next_slots as usize],
            scratch: vec![0; program.scratch_slots as usize],
            program,
        }
    }

    pub fn program(&self) -> &Program {
        &self.program
    }

    pub fn successors(&mut self, state: &[u64], out: &mut Vec<u64>) -> Result<usize, Trap> {
        if state.len() != self.program.state_slots as usize {
            return Err(Trap::BadAddress {
                region: "state",
                slot: state.len() as i64,
            });
        }
        self.regs.fill(0);
        self.next.copy_from_slice(state);
        let mut run = Run {
            state,
            out,
            emitted: 0,
        };
        let body = std::mem::take(&mut self.program.body);
        let result = self.exec(&body, &mut run);
        self.program.body = body;
        result?;
        Ok(run.emitted)
    }

    pub fn evaluate(&mut self, state: &[u64]) -> Result<i64, Trap> {
        if state.len() != self.program.state_slots as usize {
            return Err(Trap::BadAddress {
                region: "state",
                slot: state.len() as i64,
            });
        }
        self.regs.fill(0);
        let mut sink = Vec::new();
        let mut run = Run {
            state,
            out: &mut sink,
            emitted: 0,
        };
        let body = std::mem::take(&mut self.program.body);
        let result = self.exec(&body, &mut run);
        self.program.body = body;
        result?;
        match self.program.result {
            Some(reg) => Ok(self.regs.get(reg as usize).copied().unwrap_or(0)),
            None => Ok(0),
        }
    }

    fn slot(&self, addr: &Addr, len: u32) -> Result<(Region, usize), Trap> {
        let (size, name) = match addr.region {
            Region::State => (self.program.state_slots as usize, "state"),
            Region::Next => (self.next.len(), "next"),
            Region::Scratch => (self.scratch.len(), "scratch"),
            Region::Const => (self.program.consts.len(), "const"),
        };
        let offset = match addr.index {
            Some((reg, stride)) => self.regs[reg as usize]
                .checked_mul(i64::from(stride))
                .ok_or(Trap::BadAddress {
                    region: name,
                    slot: self.regs[reg as usize],
                })?,
            None => 0,
        };
        let slot = i64::from(addr.base)
            .checked_add(offset)
            .ok_or(Trap::BadAddress {
                region: name,
                slot: offset,
            })?;
        if slot < 0 || (slot as usize).saturating_add(len as usize) > size {
            return Err(Trap::BadAddress { region: name, slot });
        }
        Ok((addr.region, slot as usize))
    }

    fn read(&self, addr: &Addr, state: &[u64]) -> Result<u64, Trap> {
        let (region, slot) = self.slot(addr, 1)?;
        Ok(match region {
            Region::State => state[slot],
            Region::Next => self.next[slot],
            Region::Scratch => self.scratch[slot],
            Region::Const => self.program.consts[slot],
        })
    }

    fn write(&mut self, addr: &Addr, value: u64) -> Result<(), Trap> {
        let (region, slot) = self.slot(addr, 1)?;
        match region {
            Region::Next => self.next[slot] = value,
            Region::Scratch => self.scratch[slot] = value,
            Region::State | Region::Const => {
                return Err(Trap::BadAddress {
                    region: "read only",
                    slot: slot as i64,
                })
            }
        }
        Ok(())
    }

    fn exec(&mut self, ops: &[Op], run: &mut Run<'_>) -> Result<Flow, Trap> {
        for op in ops {
            match op {
                Op::Const { dst, value } => self.regs[*dst as usize] = *value,
                Op::Load { dst, addr } => {
                    let value = self.read(addr, run.state)?;
                    self.regs[*dst as usize] = value as i64;
                }
                Op::Store { addr, src } => {
                    let value = self.regs[*src as usize] as u64;
                    self.write(addr, value)?;
                }
                Op::Copy { dst, src, len } => {
                    let (from_region, from) = self.slot(src, *len)?;
                    let (to_region, to) = self.slot(dst, *len)?;
                    for step in 0..*len as usize {
                        let value = match from_region {
                            Region::State => run.state[from + step],
                            Region::Next => self.next[from + step],
                            Region::Scratch => self.scratch[from + step],
                            Region::Const => self.program.consts[from + step],
                        };
                        match to_region {
                            Region::Next => self.next[to + step] = value,
                            Region::Scratch => self.scratch[to + step] = value,
                            Region::State | Region::Const => {
                                return Err(Trap::BadAddress {
                                    region: "read only",
                                    slot: to as i64,
                                })
                            }
                        }
                    }
                }
                Op::Bin { op, dst, a, b } => {
                    let value = binary(*op, self.regs[*a as usize], self.regs[*b as usize])?;
                    self.regs[*dst as usize] = value;
                }
                Op::Un { op, dst, src } => {
                    let value = unary(*op, self.regs[*src as usize])?;
                    self.regs[*dst as usize] = value;
                }
                Op::Select {
                    dst,
                    cond,
                    then,
                    els,
                } => {
                    let pick = if self.regs[*cond as usize] != 0 {
                        *then
                    } else {
                        *els
                    };
                    self.regs[*dst as usize] = self.regs[pick as usize];
                }
                Op::Skip { cond } => {
                    if self.regs[*cond as usize] == 0 {
                        return Ok(Flow::Skip);
                    }
                }
                Op::Break { cond } => {
                    if self.regs[*cond as usize] != 0 {
                        return Ok(Flow::Break);
                    }
                }
                Op::Trap { code } => return Err(self.trap(*code)),
                Op::TrapIf { cond, code } => {
                    if self.regs[*cond as usize] != 0 {
                        return Err(self.trap(*code));
                    }
                }
                Op::If { cond, then, els } => {
                    let branch = if self.regs[*cond as usize] != 0 {
                        then
                    } else {
                        els
                    };
                    match self.exec(branch, run)? {
                        Flow::Next => {}
                        other => return Ok(other),
                    }
                }
                Op::Branch { body } => {
                    if self.exec(body, run)? == Flow::Break {
                        return Ok(Flow::Break);
                    }
                }
                Op::ForBits { var, mask, body } => {
                    let mut bits = self.regs[*mask as usize] as u64;
                    while bits != 0 {
                        self.regs[*var as usize] = i64::from(bits.trailing_zeros());
                        bits &= bits - 1;
                        if self.exec(body, run)? == Flow::Break {
                            break;
                        }
                    }
                }
                Op::ForRange {
                    var,
                    low,
                    high,
                    body,
                } => {
                    let (mut at, end) = (self.regs[*low as usize], self.regs[*high as usize]);
                    if at <= end {
                        loop {
                            self.regs[*var as usize] = at;
                            if self.exec(body, run)? == Flow::Break || at == end {
                                break;
                            }
                            at += 1;
                        }
                    }
                }
                Op::Emit => {
                    run.out.extend_from_slice(&self.next);
                    run.emitted += 1;
                }
            }
        }
        Ok(Flow::Next)
    }

    fn trap(&self, code: u32) -> Trap {
        let message = self
            .program
            .traps
            .get(code as usize)
            .cloned()
            .unwrap_or_default();
        Trap::Program { code, message }
    }
}

fn binary(op: BinOp, a: i64, b: i64) -> Result<i64, Trap> {
    let narrow = |value: Option<i64>| match value {
        Some(found) if i32::try_from(found).is_ok() => Ok(found),
        _ => Err(Trap::Overflow),
    };
    Ok(match op {
        BinOp::AddI32 => narrow(a.checked_add(b))?,
        BinOp::SubI32 => narrow(a.checked_sub(b))?,
        BinOp::MulI32 => narrow(a.checked_mul(b))?,
        BinOp::DivFloorI32 => {
            if b == 0 {
                return Err(Trap::DivisionByZero);
            }
            if b == -1 {
                return narrow(a.checked_neg());
            }
            narrow(Some(floor_div(a, b)))?
        }
        BinOp::ModPosI32 => {
            if b <= 0 {
                return Err(Trap::BadModulus(b));
            }
            a.rem_euclid(b)
        }
        BinOp::AddW => a.wrapping_add(b),
        BinOp::MulW => a.wrapping_mul(b),
        BinOp::And => a & b,
        BinOp::Or => a | b,
        BinOp::Xor => a ^ b,
        BinOp::Shl | BinOp::Shr => {
            if !(0..64).contains(&b) {
                return Err(Trap::BadShift(b));
            }
            if op == BinOp::Shl {
                ((a as u64) << b) as i64
            } else {
                ((a as u64) >> b) as i64
            }
        }
        BinOp::Eq => i64::from(a == b),
        BinOp::Ne => i64::from(a != b),
        BinOp::Lt => i64::from(a < b),
        BinOp::Le => i64::from(a <= b),
        BinOp::Gt => i64::from(a > b),
        BinOp::Ge => i64::from(a >= b),
    })
}

fn unary(op: UnOp, a: i64) -> Result<i64, Trap> {
    Ok(match op {
        UnOp::Not => i64::from(a == 0),
        UnOp::BitNot => !a,
        UnOp::NegI32 => match a.checked_neg() {
            Some(found) if i32::try_from(found).is_ok() => found,
            _ => return Err(Trap::Overflow),
        },
        UnOp::Popcnt => i64::from((a as u64).count_ones()),
        UnOp::Ctz => i64::from((a as u64).trailing_zeros()),
    })
}

fn floor_div(a: i64, b: i64) -> i64 {
    let quotient = a / b;
    if (a % b != 0) && ((a < 0) != (b < 0)) {
        quotient - 1
    } else {
        quotient
    }
}
