use crate::error::Invalid;
use crate::ir::{Addr, Op, Program, Region};

#[derive(Clone, Copy)]
struct Scope {
    in_branch: bool,
    in_loop: bool,
}

pub fn validate(program: &Program) -> Result<(), Invalid> {
    if program.next_slots != program.state_slots {
        return Err(Invalid(
            "the next region must have as many slots as the state".to_string(),
        ));
    }
    let top = Scope {
        in_branch: true,
        in_loop: false,
    };
    block(program, &program.body, top)?;
    if let Some(reg) = program.result {
        reg_ok(program, reg)?;
    }
    Ok(())
}

fn reg_ok(program: &Program, reg: u32) -> Result<(), Invalid> {
    if reg < program.regs {
        Ok(())
    } else {
        Err(Invalid(format!(
            "register {reg} is outside 0..{}",
            program.regs
        )))
    }
}

fn addr_ok(program: &Program, addr: &Addr, len: u32, write: bool) -> Result<(), Invalid> {
    if write && matches!(addr.region, Region::State | Region::Const) {
        return Err(Invalid(
            "the state and const regions are read only".to_string(),
        ));
    }
    if let Some((reg, _)) = addr.index {
        reg_ok(program, reg)?;
        return Ok(());
    }
    let size = match addr.region {
        Region::State => program.state_slots,
        Region::Next => program.next_slots,
        Region::Scratch => program.scratch_slots,
        Region::Const => u32::try_from(program.consts.len())
            .map_err(|_| Invalid("the const region exceeds u32::MAX slots".to_string()))?,
    };
    if u64::from(addr.base) + u64::from(len) > u64::from(size) {
        return Err(Invalid(format!(
            "slot {} is outside the {:?} region",
            addr.base, addr.region
        )));
    }
    Ok(())
}

fn block(program: &Program, ops: &[Op], scope: Scope) -> Result<(), Invalid> {
    for op in ops {
        match op {
            Op::Const { dst, .. } => reg_ok(program, *dst)?,
            Op::Load { dst, addr } => {
                reg_ok(program, *dst)?;
                addr_ok(program, addr, 1, false)?;
            }
            Op::Store { addr, src } => {
                reg_ok(program, *src)?;
                addr_ok(program, addr, 1, true)?;
            }
            Op::Copy { dst, src, len } => {
                addr_ok(program, src, *len, false)?;
                addr_ok(program, dst, *len, true)?;
            }
            Op::Bin { dst, a, b, .. } => {
                for reg in [dst, a, b] {
                    reg_ok(program, *reg)?;
                }
            }
            Op::Un { dst, src, .. } => {
                reg_ok(program, *dst)?;
                reg_ok(program, *src)?;
            }
            Op::Select {
                dst,
                cond,
                then,
                els,
            } => {
                for reg in [dst, cond, then, els] {
                    reg_ok(program, *reg)?;
                }
            }
            Op::Skip { cond } => {
                reg_ok(program, *cond)?;
                if !scope.in_branch {
                    return Err(Invalid("Skip outside a branch".to_string()));
                }
            }
            Op::Break { cond } => {
                reg_ok(program, *cond)?;
                if !scope.in_loop {
                    return Err(Invalid("Break outside a loop".to_string()));
                }
            }
            Op::Trap { code } => trap_ok(program, *code)?,
            Op::TrapIf { cond, code } => {
                reg_ok(program, *cond)?;
                trap_ok(program, *code)?;
            }
            Op::If { cond, then, els } => {
                reg_ok(program, *cond)?;
                block(program, then, scope)?;
                block(program, els, scope)?;
            }
            Op::Branch { body } => block(
                program,
                body,
                Scope {
                    in_branch: true,
                    ..scope
                },
            )?,
            Op::ForBits { var, mask, body } => {
                reg_ok(program, *var)?;
                reg_ok(program, *mask)?;
                block(
                    program,
                    body,
                    Scope {
                        in_branch: true,
                        in_loop: true,
                    },
                )?;
            }
            Op::ForRange {
                var,
                low,
                high,
                body,
            } => {
                for reg in [var, low, high] {
                    reg_ok(program, *reg)?;
                }
                block(
                    program,
                    body,
                    Scope {
                        in_branch: true,
                        in_loop: true,
                    },
                )?;
            }
            Op::Emit => {}
        }
    }
    Ok(())
}

fn trap_ok(program: &Program, code: u32) -> Result<(), Invalid> {
    if (code as usize) < program.traps.len() {
        Ok(())
    } else {
        Err(Invalid(format!("trap code {code} has no message")))
    }
}
