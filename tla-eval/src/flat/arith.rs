use tla_flat::{BinOp, Reg, UnOp};
use tla_layout::{FiniteType, Kind};
use tla_sema::graph::Nid;
use tla_value::Value;

use super::convert::Conv;
use super::cx::Cx;
use super::value::{Env, Res, Sv};
use crate::context::Context;
use crate::obj::Obj;
use crate::values::MethodValue;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Std {
    Plus,
    Minus,
    Times,
    Divide,
    Modulo,
    Less,
    LessEq,
    Greater,
    GreaterEq,
}

pub(super) struct Operand {
    pub reg: Reg,
    pub low: i64,
    pub high: i64,
}

fn clamp(value: i64) -> i32 {
    value.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}

impl Cx<'_> {
    pub fn std_method(&self, op: Nid) -> Option<(String, String)> {
        let Obj::Value(value) = self.tool.lookup(op, &Context::empty(), false) else {
            return None;
        };
        let method = MethodValue::of(&value)?;
        let rest = &method.signature[method.signature.find("tlc2.module.")? + 12..];
        let (module, tail) = rest.split_once('.')?;
        let name = tail.split('(').next()?;
        Some((module.to_string(), name.to_string()))
    }

    fn std_arith(module: &str, name: &str) -> Option<Std> {
        if module != "Naturals" && module != "Integers" {
            return None;
        }
        match name {
            "Plus" => Some(Std::Plus),
            "Minus" => Some(Std::Minus),
            "Times" => Some(Std::Times),
            "Divide" => Some(Std::Divide),
            "Mod" => Some(Std::Modulo),
            "LT" => Some(Std::Less),
            "LE" => Some(Std::LessEq),
            "GT" => Some(Std::Greater),
            "GEQ" => Some(Std::GreaterEq),
            _ => None,
        }
    }

    pub fn std_appl(
        &mut self,
        op: Nid,
        args: &[Nid],
        env: &Env,
        want: Option<&FiniteType>,
    ) -> Res<Option<Sv>> {
        let Some((module, name)) = self.std_method(op) else {
            return Ok(None);
        };
        if module == "Sequences" {
            return self.seq_appl(&name, args, env, want);
        }
        if matches!(module.as_str(), "Naturals" | "Integers") && name == "Neg" && args.len() == 1 {
            let a = self.operand(args[0], env)?;
            let reg = self.b.un(UnOp::NegI32, a.reg);
            return Ok(Some(Sv::Reg(reg, int_type(-a.high, -a.low))));
        }
        let Some(kind) = Self::std_arith(&module, &name).filter(|_| args.len() == 2) else {
            return Err(format!("the operator {module}!{name} is not compiled yet"));
        };
        let a = self.operand(args[0], env)?;
        let b = self.operand(args[1], env)?;
        Ok(Some(self.arith(kind, &a, &b)))
    }

    pub fn operand(&mut self, node: Nid, env: &Env) -> Res<Operand> {
        let sv = self.val(node, env, None)?;
        self.int_operand(&sv)
    }

    pub fn int_operand(&mut self, sv: &Sv) -> Res<Operand> {
        if let Sv::Const(Value::Int(number)) = sv {
            let reg = self.b.konst(i64::from(*number));
            return Ok(Operand {
                reg,
                low: i64::from(*number),
                high: i64::from(*number),
            });
        }
        let sv = self.pick(sv, |ty| matches!(ty.kind(), Kind::Int { .. }))?;
        let (reg, ty) = self.reg_of(&sv)?;
        if let Kind::Enum(universe) = ty.kind() {
            let numbers: Option<Vec<i32>> = universe
                .elems()
                .iter()
                .map(|value| match value {
                    Value::Int(number) => Some(*number),
                    _ => None,
                })
                .collect();
            if let Some(numbers) = numbers {
                let words = numbers.iter().map(|n| i64::from(*n) as u64).collect();
                let reg = self.convert(reg, Conv::Table(words));
                return Ok(Operand {
                    reg,
                    low: i64::from(numbers.iter().copied().min().unwrap_or(0)),
                    high: i64::from(numbers.iter().copied().max().unwrap_or(0)),
                });
            }
        }
        match ty.kind() {
            Kind::Int { low, high } => Ok(Operand {
                reg,
                low: i64::from(*low),
                high: i64::from(*high),
            }),
            _ => Err(format!(
                "an arithmetic operand of type {ty} is not an integer"
            )),
        }
    }

    fn arith(&mut self, kind: Std, a: &Operand, b: &Operand) -> Sv {
        let bool_ty = Self::bool_ty();
        let compare =
            |cx: &mut Self, op: BinOp| Sv::Reg(cx.b.bin(op, a.reg, b.reg), bool_ty.clone());
        match kind {
            Std::Less => compare(self, BinOp::Lt),
            Std::LessEq => compare(self, BinOp::Le),
            Std::Greater => compare(self, BinOp::Gt),
            Std::GreaterEq => compare(self, BinOp::Ge),
            Std::Plus => {
                let reg = self.b.bin(BinOp::AddI32, a.reg, b.reg);
                Sv::Reg(reg, int_type(a.low + b.low, a.high + b.high))
            }
            Std::Minus => {
                let reg = self.b.bin(BinOp::SubI32, a.reg, b.reg);
                Sv::Reg(reg, int_type(a.low - b.high, a.high - b.low))
            }
            Std::Times => {
                let reg = self.b.bin(BinOp::MulI32, a.reg, b.reg);
                let corners = [
                    a.low * b.low,
                    a.low * b.high,
                    a.high * b.low,
                    a.high * b.high,
                ];
                let low = corners.iter().copied().min().unwrap_or(0);
                let high = corners.iter().copied().max().unwrap_or(0);
                Sv::Reg(reg, int_type(low, high))
            }
            Std::Divide => {
                let reg = self.b.bin(BinOp::DivFloorI32, a.reg, b.reg);
                let bound = a.low.abs().max(a.high.abs());
                Sv::Reg(reg, int_type(-bound, bound))
            }
            Std::Modulo => {
                let reg = self.b.bin(BinOp::ModPosI32, a.reg, b.reg);
                let top = (b.high - 1).max(0);
                Sv::Reg(reg, int_type(0, top))
            }
        }
    }
}

fn int_type(low: i64, high: i64) -> FiniteType {
    FiniteType::int(clamp(low), clamp(high))
}
