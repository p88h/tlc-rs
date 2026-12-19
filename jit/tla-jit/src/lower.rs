use cranelift_codegen::ir::condcodes::IntCC;
use cranelift_codegen::ir::{types, BlockArg, FuncRef, InstBuilder, MemFlagsData, Value};
use cranelift_codegen::ir::{Block, Type};
use cranelift_frontend::{FunctionBuilder, Variable};
use tla_flat::{Addr, Op, Program, Region};

use crate::runtime::{field, BAD_ADDRESS, PROGRAM};

const UNROLL: u32 = 8;

pub(crate) struct Lower<'a, 'f> {
    pub b: &'a mut FunctionBuilder<'f>,
    vars: Vec<Variable>,
    ctx: Value,
    bases: [Value; 4],
    sizes: [u64; 4],
    trap_exit: Block,
    emit: FuncRef,
}

fn region_id(region: Region) -> usize {
    match region {
        Region::State => 0,
        Region::Next => 1,
        Region::Scratch => 2,
        Region::Const => 3,
    }
}

impl<'a, 'f> Lower<'a, 'f> {
    pub fn build(
        b: &'a mut FunctionBuilder<'f>,
        program: &Program,
        emit: FuncRef,
        ptr: Type,
    ) -> Result<(), String> {
        let entry = b.create_block();
        b.append_block_params_for_function_params(entry);
        b.switch_to_block(entry);
        let ctx = b.block_params(entry)[0];
        let trap_exit = b.create_block();
        for _ in 0..3 {
            b.append_block_param(trap_exit, types::I64);
        }
        let done = b.create_block();
        let zero = b.ins().iconst(types::I64, 0);
        let vars: Vec<Variable> = (0..program.regs)
            .map(|_| {
                let var = b.declare_var(types::I64);
                b.def_var(var, zero);
                var
            })
            .collect();
        let load = |b: &mut FunctionBuilder<'f>, at: i32| {
            b.ins().load(ptr, MemFlagsData::trusted(), ctx, at)
        };
        let bases = [
            load(b, field::STATE),
            load(b, field::NEXT),
            load(b, field::SCRATCH),
            load(b, field::CONSTS),
        ];
        let sizes = [
            u64::from(program.state_slots),
            u64::from(program.next_slots),
            u64::from(program.scratch_slots),
            program.consts.len() as u64,
        ];
        let mut lower = Lower {
            b,
            vars,
            ctx,
            bases,
            sizes,
            trap_exit,
            emit,
        };
        lower.ops(&program.body, done, None)?;
        lower.b.ins().jump(done, &[]);
        lower.b.switch_to_block(done);
        if let Some(reg) = program.result {
            let value = lower.get(reg);
            lower
                .b
                .ins()
                .store(MemFlagsData::trusted(), value, lower.ctx, field::RESULT);
        }
        let ok = lower.b.ins().iconst(types::I64, 0);
        lower.b.ins().return_(&[ok]);
        lower.b.switch_to_block(trap_exit);
        let params = lower.b.block_params(trap_exit).to_vec();
        for (value, at) in params.iter().zip([field::KIND, field::A, field::B]) {
            lower
                .b
                .ins()
                .store(MemFlagsData::trusted(), *value, lower.ctx, at);
        }
        lower.b.ins().return_(&[params[0]]);
        lower.b.seal_all_blocks();
        Ok(())
    }

    fn get(&mut self, reg: u32) -> Value {
        self.b.use_var(self.vars[reg as usize])
    }

    fn set(&mut self, reg: u32, value: Value) {
        self.b.def_var(self.vars[reg as usize], value);
    }

    pub fn trap_if(&mut self, cond: Value, kind: i64, a: i64, b: i64) {
        let kind = self.b.ins().iconst(types::I64, kind);
        let a = self.b.ins().iconst(types::I64, a);
        let b = self.b.ins().iconst(types::I64, b);
        self.trap_args(cond, [kind, a, b]);
    }

    pub fn trap_if_with(&mut self, cond: Value, kind: i64, a: Value) {
        let kind = self.b.ins().iconst(types::I64, kind);
        let b = self.b.ins().iconst(types::I64, 0);
        self.trap_args(cond, [kind, a, b]);
    }

    fn trap_args(&mut self, cond: Value, args: [Value; 3]) {
        let rest = self.b.create_block();
        let passed = args.map(BlockArg::Value);
        let exit = self.trap_exit;
        self.b.ins().brif(cond, exit, &passed, rest, &[]);
        self.b.switch_to_block(rest);
    }

    fn trap_now(&mut self, kind: i64, a: Value, b: i64) {
        let kind = self.b.ins().iconst(types::I64, kind);
        let b = self.b.ins().iconst(types::I64, b);
        let passed = [kind, a, b].map(BlockArg::Value);
        let exit = self.trap_exit;
        self.b.ins().jump(exit, &passed);
        let rest = self.b.create_block();
        self.b.switch_to_block(rest);
    }

    fn place(&mut self, addr: &Addr, len: u32) -> (Value, i32) {
        let id = region_id(addr.region);
        let base = self.bases[id];
        let Some((reg, stride)) = addr.index else {
            let byte_off = i64::from(addr.base) * 8;
            if let Ok(small) = i32::try_from(byte_off) {
                return (base, small);
            }
            return (self.b.ins().iadd_imm_s(base, byte_off), 0);
        };
        let index = self.get(reg);
        let stride_val = self.b.ins().iconst(types::I64, i64::from(stride));
        let (scaled, mul_ovf) = self.b.ins().smul_overflow(index, stride_val);
        let kind = self.b.ins().iconst(types::I64, BAD_ADDRESS);
        let region = self.b.ins().iconst(types::I64, id as i64);
        self.trap_args(mul_ovf, [kind, index, region]);
        let base_val = self.b.ins().iconst(types::I64, i64::from(addr.base));
        let (slot, add_ovf) = self.b.ins().sadd_overflow(scaled, base_val);
        self.trap_args(add_ovf, [kind, scaled, region]);
        match self.sizes[id].checked_sub(u64::from(len)) {
            Some(limit) => {
                let beyond =
                    self.b
                        .ins()
                        .icmp_imm_s(IntCC::UnsignedGreaterThan, slot, limit as i64);
                self.trap_args(beyond, [kind, slot, region]);
            }
            None => self.trap_now(BAD_ADDRESS, slot, id as i64),
        }
        let bytes = self.b.ins().ishl_imm_s(slot, 3);
        (self.b.ins().iadd(base, bytes), 0)
    }

    fn load(&mut self, addr: &Addr) -> Value {
        let (ptr, at) = self.place(addr, 1);
        self.b
            .ins()
            .load(types::I64, MemFlagsData::trusted(), ptr, at)
    }

    fn copy(&mut self, dst: &Addr, src: &Addr, len: u32) {
        let (from, from_at) = self.place(src, len);
        let (to, to_at) = self.place(dst, len);
        if len <= UNROLL {
            let from = if from_at == 0 {
                from
            } else {
                self.b.ins().iadd_imm_s(from, i64::from(from_at))
            };
            let to = if to_at == 0 {
                to
            } else {
                self.b.ins().iadd_imm_s(to, i64::from(to_at))
            };
            for step in 0..len as i32 {
                let word = self
                    .b
                    .ins()
                    .load(types::I64, MemFlagsData::trusted(), from, step * 8);
                self.b
                    .ins()
                    .store(MemFlagsData::trusted(), word, to, step * 8);
            }
            return;
        }
        let from = self.b.ins().iadd_imm_s(from, i64::from(from_at));
        let to = self.b.ins().iadd_imm_s(to, i64::from(to_at));
        let count = self.b.ins().iconst(types::I64, i64::from(len));
        let header = self.b.create_block();
        self.b.append_block_param(header, types::I64);
        let body = self.b.create_block();
        let exit = self.b.create_block();
        let start = self.b.ins().iconst(types::I64, 0);
        self.b.ins().jump(header, &[BlockArg::Value(start)]);
        self.b.switch_to_block(header);
        let at = self.b.block_params(header)[0];
        let more = self.b.ins().icmp(IntCC::UnsignedLessThan, at, count);
        self.b.ins().brif(more, body, &[], exit, &[]);
        self.b.switch_to_block(body);
        let bytes = self.b.ins().ishl_imm_s(at, 3);
        let source = self.b.ins().iadd(from, bytes);
        let target = self.b.ins().iadd(to, bytes);
        let word = self
            .b
            .ins()
            .load(types::I64, MemFlagsData::trusted(), source, 0);
        self.b.ins().store(MemFlagsData::trusted(), word, target, 0);
        let next = self.b.ins().iadd_imm_s(at, 1);
        self.b.ins().jump(header, &[BlockArg::Value(next)]);
        self.b.switch_to_block(exit);
    }

    fn ops(&mut self, ops: &[Op], skip: Block, exit: Option<Block>) -> Result<(), String> {
        for op in ops {
            self.op(op, skip, exit)?;
        }
        Ok(())
    }

    fn op(&mut self, op: &Op, skip: Block, exit: Option<Block>) -> Result<(), String> {
        match op {
            Op::Const { dst, value } => {
                let word = self.b.ins().iconst(types::I64, *value);
                self.set(*dst, word);
            }
            Op::Load { dst, addr } => {
                let word = self.load(addr);
                self.set(*dst, word);
            }
            Op::Store { addr, src } => {
                let word = self.get(*src);
                let (ptr, at) = self.place(addr, 1);
                self.b.ins().store(MemFlagsData::trusted(), word, ptr, at);
            }
            Op::Copy { dst, src, len } => self.copy(dst, src, *len),
            Op::Bin { op, dst, a, b } => {
                let (x, y) = (self.get(*a), self.get(*b));
                let word = self.binary(*op, x, y);
                self.set(*dst, word);
            }
            Op::Un { op, dst, src } => {
                let x = self.get(*src);
                let word = self.unary(*op, x);
                self.set(*dst, word);
            }
            Op::Select {
                dst,
                cond,
                then,
                els,
            } => {
                let (c, t, e) = (self.get(*cond), self.get(*then), self.get(*els));
                let word = self.b.ins().select(c, t, e);
                self.set(*dst, word);
            }
            Op::Skip { cond } => {
                let c = self.get(*cond);
                let rest = self.b.create_block();
                self.b.ins().brif(c, rest, &[], skip, &[]);
                self.b.switch_to_block(rest);
            }
            Op::Break { cond } => {
                let target = exit.ok_or_else(|| "Break outside a loop".to_string())?;
                let c = self.get(*cond);
                let rest = self.b.create_block();
                self.b.ins().brif(c, target, &[], rest, &[]);
                self.b.switch_to_block(rest);
            }
            Op::Trap { code } => {
                let at = self.b.ins().iconst(types::I64, i64::from(*code));
                self.trap_now(PROGRAM, at, 0);
            }
            Op::TrapIf { cond, code } => {
                let c = self.get(*cond);
                self.trap_if(c, PROGRAM, i64::from(*code), 0);
            }
            Op::If { cond, then, els } => {
                let c = self.get(*cond);
                let (yes, no, merge) = (
                    self.b.create_block(),
                    self.b.create_block(),
                    self.b.create_block(),
                );
                self.b.ins().brif(c, yes, &[], no, &[]);
                self.b.switch_to_block(yes);
                self.ops(then, skip, exit)?;
                self.b.ins().jump(merge, &[]);
                self.b.switch_to_block(no);
                self.ops(els, skip, exit)?;
                self.b.ins().jump(merge, &[]);
                self.b.switch_to_block(merge);
            }
            Op::Branch { body } => {
                let after = self.b.create_block();
                self.ops(body, after, exit)?;
                self.b.ins().jump(after, &[]);
                self.b.switch_to_block(after);
            }
            Op::ForBits { var, mask, body } => self.for_bits(*var, *mask, body)?,
            Op::ForRange {
                var,
                low,
                high,
                body,
            } => self.for_range(*var, *low, *high, body)?,
            Op::Emit => {
                let ctx = self.ctx;
                self.b.ins().call(self.emit, &[ctx]);
            }
        }
        Ok(())
    }

    fn for_bits(&mut self, var: u32, mask: u32, body: &[Op]) -> Result<(), String> {
        let bits = self.b.declare_var(types::I64);
        let start = self.get(mask);
        self.b.def_var(bits, start);
        let (header, work, latch, exit) = self.loop_blocks();
        self.b.ins().jump(header, &[]);
        self.b.switch_to_block(header);
        let live = self.b.use_var(bits);
        self.b.ins().brif(live, work, &[], exit, &[]);
        self.b.switch_to_block(work);
        let first = self.b.ins().ctz(live);
        self.set(var, first);
        let lower = self.b.ins().iadd_imm_s(live, -1);
        let rest = self.b.ins().band(live, lower);
        self.b.def_var(bits, rest);
        self.ops(body, latch, Some(exit))?;
        self.b.ins().jump(latch, &[]);
        self.close_loop(header, latch, exit);
        Ok(())
    }

    fn for_range(&mut self, var: u32, low: u32, high: u32, body: &[Op]) -> Result<(), String> {
        let at = self.b.declare_var(types::I64);
        let end = self.b.declare_var(types::I64);
        let (from, to) = (self.get(low), self.get(high));
        let enter = self.b.create_block();
        let header = self.b.create_block();
        let latch = self.b.create_block();
        let exit = self.b.create_block();
        let has_any = self.b.ins().icmp(IntCC::SignedLessThanOrEqual, from, to);
        self.b.ins().brif(has_any, enter, &[], exit, &[]);
        self.b.switch_to_block(enter);
        self.b.def_var(at, from);
        self.b.def_var(end, to);
        self.b.ins().jump(header, &[]);
        self.b.switch_to_block(header);
        let now = self.b.use_var(at);
        self.set(var, now);
        self.ops(body, latch, Some(exit))?;
        self.b.ins().jump(latch, &[]);
        self.b.switch_to_block(latch);
        let (cur, last) = (self.b.use_var(at), self.b.use_var(end));
        let more = self.b.ins().icmp(IntCC::SignedLessThan, cur, last);
        let next = self.b.ins().iadd_imm_s(cur, 1);
        self.b.def_var(at, next);
        self.b.ins().brif(more, header, &[], exit, &[]);
        self.b.switch_to_block(exit);
        Ok(())
    }

    fn loop_blocks(&mut self) -> (Block, Block, Block, Block) {
        (
            self.b.create_block(),
            self.b.create_block(),
            self.b.create_block(),
            self.b.create_block(),
        )
    }

    fn close_loop(&mut self, header: Block, latch: Block, exit: Block) {
        self.b.switch_to_block(latch);
        self.b.ins().jump(header, &[]);
        self.b.switch_to_block(exit);
    }
}
