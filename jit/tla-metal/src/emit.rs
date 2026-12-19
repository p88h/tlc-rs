use tla_flat::{Addr, BinOp, Op, Program, Reg, Region, UnOp};

use crate::error::{MetalError, MetalResult};

pub fn emit_program(name: &str, program: &Program) -> MetalResult<String> {
    emit_inner(name, program, false)
}

pub fn emit_predicate(name: &str, program: &Program) -> MetalResult<String> {
    emit_inner(name, program, true)
}

fn emit_inner(name: &str, program: &Program, is_pred: bool) -> MetalResult<String> {
    if !is_ident(name) {
        return Err(MetalError::Emit(format!("bad program name '{name}'")));
    }
    tla_flat::validate(program).map_err(|error| MetalError::Emit(error.to_string()))?;
    let mut out = String::new();
    out.push_str(&format!(
        "constant uint {name}_STATE = {};\n",
        program.state_slots
    ));
    out.push_str(&format!(
        "constant uint {name}_SCRATCH = {};\n",
        program.scratch_slots
    ));
    out.push_str(&format!(
        "constant uint {name}_REGS = {};\n",
        program.regs.max(1)
    ));
    let const_n = program.consts.len().max(1);
    out.push_str(&format!("constant ulong {name}_CONSTS[{const_n}] = {{\n"));
    if program.consts.is_empty() {
        out.push_str("    0ul\n");
    } else {
        for (index, value) in program.consts.iter().enumerate() {
            let comma = if index + 1 == program.consts.len() {
                ""
            } else {
                ","
            };
            out.push_str(&format!("    {value}ul{comma}\n"));
        }
    }
    out.push_str("};\n\n");
    if is_pred {
        out.push_str(&format!(
            "inline ulong {name}_eval(thread const ulong* state, thread ulong* scratch) {{\n"
        ));
    } else {
        out.push_str(&format!(
            "inline ulong {name}_run(thread const ulong* state, thread ulong* next, thread ulong* scratch, device ulong* out, device uint* parents, device atomic_uint* counts, uint gid, thread uint* emitted, uint out_cap) {{\n"
        ));
    }
    out.push_str(&format!(
        "    long regs[{name}_REGS];\n    for (uint i = 0; i < {name}_REGS; i++) regs[i] = 0;\n    int __flow = 0;\n"
    ));
    emit_body(&mut out, name, program, &program.body, 1, is_pred)?;
    match program.result {
        Some(reg) => out.push_str(&format!("    return (ulong)regs[{reg}];\n")),
        None => out.push_str("    return 0ul;\n"),
    }
    out.push_str("}\n");
    Ok(out)
}

fn emit_body(
    out: &mut String,
    name: &str,
    program: &Program,
    body: &[Op],
    indent: usize,
    is_pred: bool,
) -> MetalResult<()> {
    let pad = "    ".repeat(indent);
    out.push_str(&format!("{pad}do {{\n"));
    for op in body {
        emit_op(out, name, program, op, indent + 1, is_pred)?;
        out.push_str(&format!(
            "{}if (__flow != 0) break;\n",
            "    ".repeat(indent + 1)
        ));
    }
    out.push_str(&format!("{pad}}} while (0);\n"));
    Ok(())
}

fn emit_loop_tail(out: &mut String, pad: &str) {
    out.push_str(&format!(
        "{pad}    if (__flow == 2) {{ __flow = 0; break; }}\n"
    ));
    out.push_str(&format!("{pad}    if (__flow == 1) {{ __flow = 0; }}\n"));
    out.push_str(&format!("{pad}}}\n"));
}

fn region_limit(program: &Program, region: Region) -> usize {
    match region {
        Region::State | Region::Next => program.state_slots as usize,
        Region::Scratch => program.scratch_slots as usize,
        Region::Const => program.consts.len(),
    }
}

fn emit_checked_slot(
    out: &mut String,
    pad: &str,
    program: &Program,
    addr: &Addr,
    len: u32,
    slot_var: &str,
) -> Option<String> {
    let (reg, stride) = addr.index?;
    let limit = region_limit(program, addr.region);
    out.push_str(&format!(
        "{pad}ulong {slot_var} = 0ul;\n{pad}if (!tlcrs_addr_ok({}u, regs[{reg}], {stride}u, {len}u, {limit}u, &{slot_var})) return 0xa0000000ul;\n",
        addr.base
    ));
    Some(slot_var.to_string())
}

fn emit_op(
    out: &mut String,
    name: &str,
    program: &Program,
    op: &Op,
    indent: usize,
    is_pred: bool,
) -> MetalResult<()> {
    let pad = "    ".repeat(indent);
    match op {
        Op::Const { dst, value } => {
            if *value == i64::MIN {
                out.push_str(&format!(
                    "{pad}regs[{dst}] = (-9223372036854775807l - 1l);\n"
                ));
            } else {
                out.push_str(&format!("{pad}regs[{dst}] = {value}l;\n"));
            }
        }
        Op::Load { dst, addr } => {
            let base = region_ptr(name, addr.region, false, is_pred)?;
            out.push_str(&format!("{pad}{{\n"));
            let inner = format!("{pad}    ");
            match emit_checked_slot(out, &inner, program, addr, 1, "__slot") {
                Some(slot) => {
                    out.push_str(&format!("{inner}regs[{dst}] = (long)({base}[{slot}]);\n"));
                }
                None => {
                    out.push_str(&format!(
                        "{inner}regs[{dst}] = (long)({base}[{}u]);\n",
                        addr.base
                    ));
                }
            }
            out.push_str(&format!("{pad}}}\n"));
        }
        Op::Store { addr, src } => {
            let base = region_ptr(name, addr.region, true, is_pred)?;
            out.push_str(&format!("{pad}{{\n"));
            let inner = format!("{pad}    ");
            match emit_checked_slot(out, &inner, program, addr, 1, "__slot") {
                Some(slot) => {
                    out.push_str(&format!("{inner}{base}[{slot}] = (ulong)regs[{src}];\n"));
                }
                None => {
                    out.push_str(&format!(
                        "{inner}{base}[{}u] = (ulong)regs[{src}];\n",
                        addr.base
                    ));
                }
            }
            out.push_str(&format!("{pad}}}\n"));
        }
        Op::Copy { dst, src, len } => {
            let from = region_ptr(name, src.region, false, is_pred)?;
            let to = region_ptr(name, dst.region, true, is_pred)?;
            out.push_str(&format!("{pad}{{\n"));
            let inner = format!("{pad}    ");
            let from_slot = emit_checked_slot(out, &inner, program, src, *len, "__from")
                .unwrap_or_else(|| format!("{}u", src.base));
            let to_slot = emit_checked_slot(out, &inner, program, dst, *len, "__to")
                .unwrap_or_else(|| format!("{}u", dst.base));
            out.push_str(&format!(
                "{inner}for (uint i = 0; i < {len}u; i++) {to}[{to_slot} + i] = {from}[{from_slot} + i];\n"
            ));
            out.push_str(&format!("{pad}}}\n"));
        }
        Op::Bin { op, dst, a, b } => emit_bin(out, &pad, *op, *dst, *a, *b),
        Op::Un { op, dst, src } => emit_un(out, &pad, *op, *dst, *src),
        Op::Select {
            dst,
            cond,
            then,
            els,
        } => {
            out.push_str(&format!(
                "{pad}regs[{dst}] = regs[{cond}] != 0 ? regs[{then}] : regs[{els}];\n"
            ));
        }
        Op::Skip { cond } => out.push_str(&format!(
            "{pad}if (regs[{cond}] == 0) {{ __flow = 1; break; }}\n"
        )),
        Op::Break { cond } => out.push_str(&format!(
            "{pad}if (regs[{cond}] != 0) {{ __flow = 2; break; }}\n"
        )),
        Op::Trap { code } => out.push_str(&format!(
            "{pad}return 0x80000000ul | ({code}ul & 0x1ffffffful);\n"
        )),
        Op::TrapIf { cond, code } => {
            out.push_str(&format!(
                "{pad}if (regs[{cond}] != 0) return 0x80000000ul | ({code}ul & 0x1ffffffful);\n"
            ));
        }
        Op::If { cond, then, els } => {
            out.push_str(&format!("{pad}if (regs[{cond}] != 0) {{\n"));
            emit_body(out, name, program, then, indent + 1, is_pred)?;
            out.push_str(&format!("{pad}}} else {{\n"));
            emit_body(out, name, program, els, indent + 1, is_pred)?;
            out.push_str(&format!("{pad}}}\n{pad}if (__flow != 0) break;\n"));
        }
        Op::Branch { body } => {
            emit_body(out, name, program, body, indent, is_pred)?;
            out.push_str(&format!(
                "{pad}if (__flow == 2) break;\n{pad}if (__flow == 1) {{ __flow = 0; }}\n"
            ));
        }
        Op::ForBits { var, mask, body } => {
            out.push_str(&format!(
                "{pad}for (ulong __m = (ulong)regs[{mask}]; __m != 0; __m &= __m - 1ul) {{\n{pad}    regs[{var}] = (long)ctz(__m);\n"
            ));
            emit_body(out, name, program, body, indent + 1, is_pred)?;
            emit_loop_tail(out, &pad);
        }
        Op::ForRange {
            var,
            low,
            high,
            body,
        } => emit_for_range(out, name, program, *var, *low, *high, body, indent, is_pred)?,
        Op::Emit if is_pred => {
            return Err(MetalError::Emit("predicates cannot emit states".into()))
        }
        Op::Emit => {
            out.push_str(&format!("{pad}{{\n"));
            let inner = format!("{pad}    ");
            out.push_str(&format!(
                "{inner}uint __at = atomic_fetch_add_explicit(counts, 1u, memory_order_relaxed);\n"
            ));
            out.push_str(&format!(
                "{inner}if (__at >= out_cap) return 0xc0000000ul;\n"
            ));
            out.push_str(&format!("{inner}parents[__at] = gid;\n"));
            out.push_str(&format!(
                "{inner}for (uint i = 0; i < {name}_STATE; i++) out[(ulong)__at * (ulong){name}_STATE + (ulong)i] = next[i];\n"
            ));
            out.push_str(&format!("{inner}(*emitted)++;\n"));
            out.push_str(&format!("{pad}}}\n"));
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn emit_for_range(
    out: &mut String,
    name: &str,
    program: &Program,
    var: Reg,
    low: Reg,
    high: Reg,
    body: &[Op],
    indent: usize,
    is_pred: bool,
) -> MetalResult<()> {
    let pad = "    ".repeat(indent);
    out.push_str(&format!(
        "{pad}for (long __i = regs[{low}], __end = regs[{high}], __step = 0l; __i <= __end && __step == 0l; __step = (__i == __end) ? 1l : 0l, __i = (long)((ulong)__i + 1ul)) {{\n"
    ));
    out.push_str(&format!("{pad}    regs[{var}] = __i;\n"));
    emit_body(out, name, program, body, indent + 1, is_pred)?;
    emit_loop_tail(out, &pad);
    Ok(())
}

fn region_ptr(name: &str, region: Region, store: bool, is_pred: bool) -> MetalResult<String> {
    match region {
        Region::State if store => Err(MetalError::Emit("cannot store into state".into())),
        Region::State => Ok("state".into()),
        Region::Next if is_pred => Err(MetalError::Emit("predicates cannot access next".into())),
        Region::Next => Ok("next".into()),
        Region::Scratch => Ok("scratch".into()),
        Region::Const if store => Err(MetalError::Emit("cannot store into const".into())),
        Region::Const => Ok(format!("{name}_CONSTS")),
    }
}

fn emit_bin(out: &mut String, pad: &str, op: BinOp, dst: u32, a: u32, b: u32) {
    let checked = match op {
        BinOp::AddI32 => Some("tlcrs_add_i32"),
        BinOp::SubI32 => Some("tlcrs_sub_i32"),
        BinOp::MulI32 => Some("tlcrs_mul_i32"),
        BinOp::DivFloorI32 => Some("tlcrs_div_floor"),
        BinOp::ModPosI32 => Some("tlcrs_mod_pos"),
        BinOp::Shl => Some("tlcrs_shl"),
        BinOp::Shr => Some("tlcrs_shr"),
        _ => None,
    };
    if let Some(helper) = checked {
        out.push_str(&format!(
            "{pad}if (!{helper}(regs[{a}], regs[{b}], &regs[{dst}])) return 0xa0000000ul;\n"
        ));
        return;
    }
    let expr = match op {
        BinOp::AddW => format!("(long)((ulong)regs[{a}] + (ulong)regs[{b}])"),
        BinOp::MulW => format!("(long)((ulong)regs[{a}] * (ulong)regs[{b}])"),
        BinOp::And => format!("regs[{a}] & regs[{b}]"),
        BinOp::Or => format!("regs[{a}] | regs[{b}]"),
        BinOp::Xor => format!("regs[{a}] ^ regs[{b}]"),
        BinOp::Eq => format!("(long)(regs[{a}] == regs[{b}])"),
        BinOp::Ne => format!("(long)(regs[{a}] != regs[{b}])"),
        BinOp::Lt => format!("(long)(regs[{a}] < regs[{b}])"),
        BinOp::Le => format!("(long)(regs[{a}] <= regs[{b}])"),
        BinOp::Gt => format!("(long)(regs[{a}] > regs[{b}])"),
        BinOp::Ge => format!("(long)(regs[{a}] >= regs[{b}])"),
        _ => unreachable!(),
    };
    out.push_str(&format!("{pad}regs[{dst}] = {expr};\n"));
}

fn emit_un(out: &mut String, pad: &str, op: UnOp, dst: u32, src: u32) {
    if matches!(op, UnOp::NegI32) {
        out.push_str(&format!(
            "{pad}if (!tlcrs_neg_i32(regs[{src}], &regs[{dst}])) return 0xa0000000ul;\n"
        ));
        return;
    }
    let expr = match op {
        UnOp::Not => format!("(long)(regs[{src}] == 0)"),
        UnOp::BitNot => format!("~regs[{src}]"),
        UnOp::Popcnt => format!("(long)popcount((ulong)regs[{src}])"),
        UnOp::Ctz => format!("(long)ctz((ulong)regs[{src}])"),
        UnOp::NegI32 => unreachable!(),
    };
    out.push_str(&format!("{pad}regs[{dst}] = {expr};\n"));
}

fn is_ident(text: &str) -> bool {
    let mut chars = text.chars();
    match chars.next() {
        Some(c) if c == '_' || c.is_ascii_alphabetic() => {
            chars.all(|c| c == '_' || c.is_ascii_alphanumeric())
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tla_flat::{Op, Program, Region};

    #[test]
    fn a_store_and_emit_program_compiles_to_msl() {
        let mut program = Program::new(1);
        program.regs = 1;
        program.body = vec![
            Op::Const { dst: 0, value: 7 },
            Op::Store {
                addr: Addr::at(Region::Next, 0),
                src: 0,
            },
            Op::Emit,
        ];
        let source = emit_program("demo", &program).unwrap();
        assert!(source.contains("demo_run"));
        assert!(source.contains("(*emitted)++"));
        assert!(source.contains("__flow"));
        assert!(source.contains("0xc0000000ul"));
    }
}
