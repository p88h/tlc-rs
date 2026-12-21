use tla_flat::{Addr, BinOp, Reg, Region};
use tla_layout::{enumerate, FiniteType};
use tla_sema::graph::Nid;
use tla_value::Value;

use super::convert::{encode_one, ABSENT};
use super::cx::Cx;
use super::value::{Env, Res, Sv};
use crate::opcode::OPCODE_TUP;
use tla_sema::graph::Data;

const MAX_KEYS: usize = 65536;

fn coordinates(keys: &[Value], arity: usize) -> Res<Vec<Vec<Value>>> {
    let mut axes: Vec<Vec<Value>> = vec![Vec::new(); arity];
    for key in keys {
        let Value::Tuple(tuple) = key else {
            return Err("a function key that is not a tuple".to_string());
        };
        let elems = &tuple.elems;
        if elems.len() != arity {
            return Err("function keys of different lengths".to_string());
        }
        for (axis, elem) in axes.iter_mut().zip(elems.iter()) {
            if !axis.iter().any(|seen| seen.equals(elem).unwrap_or(false)) {
                axis.push(elem.clone());
            }
        }
    }
    for axis in &mut axes {
        let set = Value::set(std::mem::take(axis), true);
        *axis = enumerate(&set).map_err(|error| error.to_string())?;
    }
    Ok(axes)
}

fn is_product(keys: &[Value], axes: &[Vec<Value>]) -> bool {
    let total: usize = axes.iter().map(Vec::len).product();
    if total != keys.len() {
        return false;
    }
    keys.iter().enumerate().all(|(at, key)| {
        let Value::Tuple(tuple) = key else {
            return false;
        };
        let mut rest = at;
        let mut ok = true;
        for (axis, elem) in axes.iter().zip(tuple.elems.iter()).rev() {
            ok &= axis
                .get(rest % axis.len())
                .is_some_and(|expected| expected.equals(elem).unwrap_or(false));
            rest /= axis.len();
        }
        ok
    })
}

impl Cx<'_> {
    pub fn const_fcn_call(&mut self, fcn: &Value, arg: Nid, env: &Env) -> Res<Option<Sv>> {
        if fcn.to_fcn_rcd().map_err(|e| e.message.clone())?.is_none() {
            return Ok(None);
        }
        let domain = fcn.get_domain().map_err(|e| e.message.clone())?;
        let keys = enumerate(&domain).map_err(|error| error.to_string())?;
        if keys.is_empty() || keys.len() > MAX_KEYS {
            return Err("a constant function with no keys or too many".to_string());
        }
        super::cmp_guard::check_slice_self_comparable(&keys)?;
        let mut values = Vec::with_capacity(keys.len());
        for key in &keys {
            values.push(fcn.apply(key).map_err(|e| e.message.clone())?);
        }
        let ty = FiniteType::from_set(&Value::set(values.clone(), true))
            .map_err(|error| error.to_string())?;
        super::cmp_guard::validate_type_self_comparable(&ty)?;
        let mut words = Vec::with_capacity(values.len());
        for value in &values {
            words.push(
                encode_one(&ty, value)?
                    .ok_or_else(|| "a function value outside its own type".to_string())?,
            );
        }
        let actuals = self.call_args(arg, &keys);
        let position = if let [single] = actuals[..] {
            let sv = self.val(single, env, None)?;
            self.key_position(&sv, &keys)?
        } else {
            let axes = coordinates(&keys, actuals.len())?;
            if !is_product(&keys, &axes) {
                return Err("function keys that are not a full product".to_string());
            }
            let mut acc = self.b.konst(0);
            for (&actual, axis) in actuals.iter().zip(&axes) {
                let sv = self.val(actual, env, None)?;
                let at = self.key_position(&sv, axis)?;
                let width = self.b.konst(axis.len() as i64);
                let scaled = self.b.bin(BinOp::MulW, acc, width);
                acc = self.b.bin(BinOp::AddW, scaled, at);
            }
            acc
        };
        let base = self.b.table(&words);
        let reg = self.b.load(Addr::indexed(Region::Const, base, position, 1));
        Ok(Some(Sv::Reg(reg, ty)))
    }

    fn call_args(&self, arg: Nid, keys: &[Value]) -> Vec<Nid> {
        let arity = match keys.first() {
            Some(Value::Tuple(tuple)) => tuple.elems.len(),
            _ => 1,
        };
        if let Data::OpAppl(tuple) = &self.tool.sema.node(arg).data {
            if arity > 1
                && self.tool.op_code_of(tuple.operator) == OPCODE_TUP
                && tuple.operands.len() == arity
            {
                return tuple.operands.clone();
            }
        }
        vec![arg]
    }

    fn key_position(&mut self, sv: &Sv, axis: &[Value]) -> Res<Reg> {
        const MAX_AXIS: usize = 65536;
        if axis.len() >= MAX_AXIS {
            return Err("a function key axis wider than allowed".to_string());
        }
        let Some(bit) = self.bit_of(sv, axis)? else {
            let always = self.b.konst(1);
            self.b
                .trap_if(always, "function applied outside its domain");
            return Ok(self.b.konst(0));
        };
        let limit = self.b.konst(ABSENT as i64);
        let outside = self.b.bin(BinOp::Ge, bit, limit);
        self.b
            .trap_if(outside, "function applied outside its domain");
        Ok(bit)
    }
}
