use tla_sema::graph::{Data, Nid};
use tla_value::error::VResult;
use tla_value::Value;

use crate::context::Context;
use crate::obj::Obj;
use crate::state::State;
use crate::values::MethodValue;

use super::ToolInner;

const NATURALS_DOT_DOT: &str = "public static tlc2.value.impl.IntervalValue tlc2.module.Naturals.DotDot(tlc2.value.impl.IntValue,tlc2.value.impl.IntValue)";
const INTEGERS_DOT_DOT: &str = "public static tlc2.value.impl.IntervalValue tlc2.module.Integers.DotDot(tlc2.value.impl.IntValue,tlc2.value.impl.IntValue)";

impl ToolInner {
    pub(crate) fn standard_range(&self, expr: Nid) -> Option<(Nid, Nid)> {
        let Data::OpAppl(appl) = &self.sema.node(expr).data else {
            return None;
        };
        let [left, right] = appl.operands.as_slice() else {
            return None;
        };
        let Data::OpDef(definition) = &self.sema.node(appl.operator).data else {
            return None;
        };
        if definition.sym.name.as_ref() != ".." {
            return None;
        }
        let origin = definition.sym.originally_defined_in;
        if origin.is_null() {
            return None;
        }
        let Data::Module(module) = &self.sema.node(origin).data else {
            return None;
        };
        if module.name.as_ref() != "Naturals" {
            return None;
        }
        Some((*left, *right))
    }

    fn range_quantifier_parts(&self, domain: Nid, c: &Context) -> Option<(Nid, Nid)> {
        let (left, right) = self.standard_range(domain)?;
        let operator = self.sema.op_appl(domain).operator;
        let obj = c
            .lookup_ref(operator)
            .or_else(|| self.info(operator).and_then(|info| info.tail.as_ref()));
        match obj {
            Some(Obj::Value(method_value)) => {
                let method = MethodValue::of(method_value)?;
                if method.signature != NATURALS_DOT_DOT && method.signature != INTEGERS_DOT_DOT {
                    return None;
                }
                Some((left, right))
            }
            _ => {
                let Obj::Value(method_value) = self.lookup(operator, c, false) else {
                    return None;
                };
                let method = MethodValue::of(&method_value)?;
                if method.signature != NATURALS_DOT_DOT && method.signature != INTEGERS_DOT_DOT {
                    return None;
                }
                Some((left, right))
            }
        }
    }

    pub(super) fn eval_int_range_or_val(
        &self,
        domain: Nid,
        c: &Context,
        s0: &State,
        s1: Option<&State>,
        control: i32,
    ) -> VResult<Result<(i32, i32), Value>> {
        if let Some((left_nid, right_nid)) = self.range_quantifier_parts(domain, c) {
            let left = self.eval(left_nid, c, s0, s1, control)?;
            let right = self.eval(right_nid, c, s0, s1, control)?;
            if let (Value::Int(lower), Value::Int(upper)) = (&left, &right) {
                return Ok(Ok((*lower, *upper)));
            }
            let operator = self.sema.op_appl(domain).operator;
            if let Obj::Value(method_value) = self.lookup(operator, c, false) {
                let val = method_value.apply_args_with(&[left, right], control)?;
                return Ok(Err(val));
            }
        }
        Ok(Err(self.eval(domain, c, s0, s1, control)?))
    }

    pub(crate) fn for_each_range_value(
        &self,
        expr: Nid,
        c: &Context,
        s0: &State,
        s1: Option<&State>,
        control: i32,
        mut visit: impl FnMut(&Context) -> VResult<bool>,
    ) -> VResult<Option<bool>> {
        let quantifier = self.sema.op_appl(expr);
        if quantifier.ranges.is_empty() {
            return Ok(None);
        }
        let Some(symbols) = quantifier.bounded_bound_symbols.as_ref() else {
            return Ok(None);
        };
        let Some(tuple_ors) = quantifier.tuple_ors.as_ref() else {
            return Ok(None);
        };
        if symbols.len() != quantifier.ranges.len()
            || tuple_ors.len() != quantifier.ranges.len()
            || tuple_ors.iter().any(|&is_tup| is_tup)
        {
            return Ok(None);
        }
        if quantifier.ranges.len() == 1 && symbols[0].len() <= 3 && !symbols[0].is_empty() {
            if let Some(hit) = self.try_eval_pred_cached_quant(
                &symbols[0],
                quantifier.ranges[0],
                c,
                s0,
                s1,
                control,
                &mut visit,
            )? {
                return Ok(Some(hit));
            }
        }
        if quantifier.ranges.len() == 1 && symbols[0].len() == 1 {
            let symbol = symbols[0][0];
            let domain = quantifier.ranges[0];
            if let Some(borrowed) = self.eval_borrowed(domain, c, s0, s1, control)? {
                match borrowed {
                    Value::Interval(intv) => {
                        if intv.low > intv.high {
                            return Ok(Some(false));
                        }
                        let mut c1 = Context::empty();
                        for value in intv.low..=intv.high {
                            c1.rebind_top(symbol, Obj::Value(Value::Int(value)), c);
                            if visit(&c1)? {
                                return Ok(Some(true));
                            }
                        }
                        return Ok(Some(false));
                    }
                    Value::Set(set) => {
                        let elems = set.normalized_elems()?;
                        let mut c1 = Context::empty();
                        for elem in elems {
                            if matches!(elem, Value::Null) {
                                break;
                            }
                            c1.rebind_top(symbol, Obj::Value(elem.clone()), c);
                            if visit(&c1)? {
                                return Ok(Some(true));
                            }
                        }
                        return Ok(Some(false));
                    }
                    _ => {}
                }
            }
        }
        match self.prepare_range_plan(expr, c, s0, s1, control)? {
            Some(plan) => plan.for_each(c, visit).map(Some),
            None => Ok(None),
        }
    }
}

#[cfg(test)]
#[path = "range_quant_tests.rs"]
mod tests;
