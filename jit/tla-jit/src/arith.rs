use cranelift_codegen::ir::condcodes::IntCC;
use cranelift_codegen::ir::{types, InstBuilder, Value};
use tla_flat::{BinOp, UnOp};

use crate::lower::Lower;
use crate::runtime::{BAD_MODULUS, BAD_SHIFT, DIVISION_BY_ZERO, OVERFLOW};

impl Lower<'_, '_> {
    fn flag(&mut self, cond: Value) -> Value {
        self.b.ins().uextend(types::I64, cond)
    }

    fn narrow_trap(&mut self, value: Value) {
        let shifted = self.b.ins().iadd_imm_s(value, 0x8000_0000);
        let wide = self
            .b
            .ins()
            .icmp_imm_s(IntCC::UnsignedGreaterThan, shifted, 0xFFFF_FFFF);
        self.trap_if(wide, OVERFLOW, 0, 0);
    }

    pub(crate) fn binary(&mut self, op: BinOp, a: Value, b: Value) -> Value {
        match op {
            BinOp::AddI32 => {
                let (sum, overflow) = self.b.ins().sadd_overflow(a, b);
                self.trap_if(overflow, OVERFLOW, 0, 0);
                self.narrow_trap(sum);
                sum
            }
            BinOp::SubI32 => {
                let (diff, overflow) = self.b.ins().ssub_overflow(a, b);
                self.trap_if(overflow, OVERFLOW, 0, 0);
                self.narrow_trap(diff);
                diff
            }
            BinOp::MulI32 => {
                let (product, overflow) = self.b.ins().smul_overflow(a, b);
                self.trap_if(overflow, OVERFLOW, 0, 0);
                self.narrow_trap(product);
                product
            }
            BinOp::DivFloorI32 => self.div_floor(a, b),
            BinOp::ModPosI32 => {
                let bad = self.b.ins().icmp_imm_s(IntCC::SignedLessThanOrEqual, b, 0);
                self.trap_if_with(bad, BAD_MODULUS, b);
                let rem = self.b.ins().srem(a, b);
                let negative = self.b.ins().icmp_imm_s(IntCC::SignedLessThan, rem, 0);
                let lifted = self.b.ins().iadd(rem, b);
                self.b.ins().select(negative, lifted, rem)
            }
            BinOp::AddW => self.b.ins().iadd(a, b),
            BinOp::MulW => self.b.ins().imul(a, b),
            BinOp::And => self.b.ins().band(a, b),
            BinOp::Or => self.b.ins().bor(a, b),
            BinOp::Xor => self.b.ins().bxor(a, b),
            BinOp::Shl | BinOp::Shr => {
                let bad = self.b.ins().icmp_imm_s(IntCC::UnsignedGreaterThan, b, 63);
                self.trap_if_with(bad, BAD_SHIFT, b);
                if op == BinOp::Shl {
                    self.b.ins().ishl(a, b)
                } else {
                    self.b.ins().ushr(a, b)
                }
            }
            BinOp::Eq => self.compare(IntCC::Equal, a, b),
            BinOp::Ne => self.compare(IntCC::NotEqual, a, b),
            BinOp::Lt => self.compare(IntCC::SignedLessThan, a, b),
            BinOp::Le => self.compare(IntCC::SignedLessThanOrEqual, a, b),
            BinOp::Gt => self.compare(IntCC::SignedGreaterThan, a, b),
            BinOp::Ge => self.compare(IntCC::SignedGreaterThanOrEqual, a, b),
        }
    }

    fn compare(&mut self, cc: IntCC, a: Value, b: Value) -> Value {
        let hit = self.b.ins().icmp(cc, a, b);
        self.flag(hit)
    }

    fn div_floor(&mut self, a: Value, b: Value) -> Value {
        let zero = self.b.ins().icmp_imm_s(IntCC::Equal, b, 0);
        self.trap_if(zero, DIVISION_BY_ZERO, 0, 0);
        let minus_one = self.b.ins().icmp_imm_s(IntCC::Equal, b, -1);
        let one = self.b.ins().iconst(types::I64, 1);
        let divisor = self.b.ins().select(minus_one, one, b);
        let quotient = self.b.ins().sdiv(a, divisor);
        let rest = self.b.ins().srem(a, divisor);
        let inexact = self.b.ins().icmp_imm_s(IntCC::NotEqual, rest, 0);
        let a_neg = self.b.ins().icmp_imm_s(IntCC::SignedLessThan, a, 0);
        let b_neg = self.b.ins().icmp_imm_s(IntCC::SignedLessThan, divisor, 0);
        let signs = self.b.ins().icmp(IntCC::NotEqual, a_neg, b_neg);
        let adjust = self.b.ins().band(inexact, signs);
        let step = self.flag(adjust);
        let floored = self.b.ins().isub(quotient, step);
        let zero_word = self.b.ins().iconst(types::I64, 0);
        let (negated, overflow) = self.b.ins().ssub_overflow(zero_word, a);
        let wrapped = self.b.ins().band(minus_one, overflow);
        self.trap_if(wrapped, OVERFLOW, 0, 0);
        let result = self.b.ins().select(minus_one, negated, floored);
        self.narrow_trap(result);
        result
    }

    pub(crate) fn unary(&mut self, op: UnOp, a: Value) -> Value {
        match op {
            UnOp::Not => {
                let hit = self.b.ins().icmp_imm_s(IntCC::Equal, a, 0);
                self.flag(hit)
            }
            UnOp::BitNot => self.b.ins().bnot(a),
            UnOp::NegI32 => {
                let zero = self.b.ins().iconst(types::I64, 0);
                let (negated, overflow) = self.b.ins().ssub_overflow(zero, a);
                self.trap_if(overflow, OVERFLOW, 0, 0);
                self.narrow_trap(negated);
                negated
            }
            UnOp::Popcnt => self.b.ins().popcnt(a),
            UnOp::Ctz => self.b.ins().ctz(a),
        }
    }
}
