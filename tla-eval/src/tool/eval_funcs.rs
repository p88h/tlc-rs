//! A avaliação dos operadores de função, registro e tupla: `EXCEPT`, `f[x]`, `[x \in S |-> e]`, `[a |-> 1]`, `r.a`, `<<a, b>>` e `DOMAIN`.
//!
//! Derivado de `tlc2/tool/impl/Tool.java (evalAppl)` do TLA+ Tools, tag v1.7.4 (commit 5a47802b). Licença MIT do original: veja
//! NOTICE.

use tla_sema::ast::{AT_NODE_KIND, OP_APPL_KIND, VARIABLE_DECL_KIND};
use tla_sema::graph::Nid;
use tla_value::error::{fail, VResult};
use tla_value::Value;

use crate::callstack::set_source;
use crate::context::Context;
use crate::obj::Obj;
use crate::opcode::*;
use crate::state::State;
use crate::tool::ToolInner;
use crate::values::{FcnLambdaValue, FcnParams, LazyValue};

impl ToolInner {
    pub(super) fn eval_function_op(
        &self,
        opcode: i32,
        expr: Nid,
        c: &Context,
        s0: &State,
        s1: Option<&State>,
        control: i32,
    ) -> VResult<Value> {
        let appl = self.sema.op_appl(expr);
        let args = &appl.operands;
        match opcode {
            OPCODE_EXC => self.eval_except_op(args, c, s0, s1, control),
            OPCODE_FA => {
                if args.len() == 2 {
                    if let Some(borrowed) = self.eval_borrowed(
                        args[0],
                        c,
                        s0,
                        s1,
                        eval_control::set_keep_lazy(control),
                    )? {
                        match borrowed {
                            Value::Fcn(fcn) => {
                                if !crate::callstack::recording_threads()
                                    && !crate::coverage::enabled()
                                    && self
                                        .info(args[1])
                                        .is_some_and(|info| info.opcode() == OPCODE_TUP)
                                {
                                    let tup_ops = &self.sema.op_appl(args[1]).operands;
                                    if (1..=4).contains(&tup_ops.len()) {
                                        let mut vals: [Value; 4] = [const { Value::Null }; 4];
                                        for (slot, &arg_nid) in vals.iter_mut().zip(tup_ops.iter())
                                        {
                                            *slot = match self
                                                .eval_borrowed(arg_nid, c, s0, s1, control)?
                                            {
                                                Some(v) => v.clone(),
                                                None => self.eval(arg_nid, c, s0, s1, control)?,
                                            };
                                        }
                                        if let Some(Some(val)) =
                                            fcn.select_tuple_ref(&vals[..tup_ops.len()])?
                                        {
                                            if !matches!(val, Value::Null) {
                                                return Ok(val.clone());
                                            }
                                        }
                                        let tup = Value::tuple(
                                            vals[..tup_ops.len()]
                                                .iter_mut()
                                                .map(|v| std::mem::replace(v, Value::Null))
                                                .collect(),
                                        );
                                        return borrowed.apply_with(&tup, control);
                                    }
                                }
                                let arg_owned;
                                let arg_val =
                                    match self.eval_borrowed(args[1], c, s0, s1, control)? {
                                        Some(v) => v,
                                        None => {
                                            arg_owned = self.eval(args[1], c, s0, s1, control)?;
                                            &arg_owned
                                        }
                                    };
                                if let Some(selected) = fcn.select_ref(arg_val)? {
                                    return match selected {
                                        Some(val) if !matches!(val, Value::Null) => {
                                            Ok(val.clone())
                                        }
                                        _ => fail(format!(
                                            "Attempted to apply function:\n{}\nto argument {}, which is not in the domain of the function.",
                                            borrowed.ppr()?,
                                            arg_val.ppr()?
                                        )),
                                    };
                                }
                            }
                            Value::Tuple(tuple) => {
                                let aval_owned;
                                let aval = match self.eval_borrowed(args[1], c, s0, s1, control)? {
                                    Some(v) => v,
                                    None => {
                                        aval_owned = self.eval(args[1], c, s0, s1, control)?;
                                        &aval_owned
                                    }
                                };
                                if let Value::Int(idx) = aval {
                                    if *idx > 0 && (*idx as usize) <= tuple.elems.len() {
                                        return Ok(tuple.elems[*idx as usize - 1].clone());
                                    }
                                }
                                return borrowed.apply_with(aval, control);
                            }
                            Value::Record(_) => {
                                let aval_owned;
                                let aval = match self.eval_borrowed(args[1], c, s0, s1, control)? {
                                    Some(v) => v,
                                    None => {
                                        aval_owned = self.eval(args[1], c, s0, s1, control)?;
                                        &aval_owned
                                    }
                                };
                                return borrowed.apply_with(aval, control);
                            }
                            _ => {}
                        }
                    }
                    if let Some((body, c1)) =
                        self.try_direct_fcn_context(args, c, s0, s1, control)?
                    {
                        return self.eval(body, &c1, s0, s1, control);
                    }
                }
                let fval = self.eval(args[0], c, s0, s1, eval_control::set_keep_lazy(control))?;
                let is_fcn = matches!(fval, Value::Fcn(_)) || FcnLambdaValue::of(&fval).is_some();
                if is_fcn {
                    let arg_val = self.eval(args[1], c, s0, s1, control)?;
                    return fval.apply_with(&arg_val, control);
                }
                if matches!(fval, Value::Tuple(_) | Value::Record(_)) {
                    if args.len() != 2 {
                        return fail(format!(
                            "Attempted to evaluate an expression of form f[e1, ... , eN]\nwith f a tuple or record and N > 1.\n{}",
                            self.node_text(expr)
                        ));
                    }
                    let aval = self.eval(args[1], c, s0, s1, control)?;
                    return fval.apply_with(&aval, control);
                }
                fail(format!(
                    "A non-function ({}) was applied as a function.\n{}",
                    fval.kind_string(),
                    self.node_text(expr)
                ))
            }
            OPCODE_FC | OPCODE_NRFS | OPCODE_RFS => {
                let domains = &appl.ranges;
                if opcode != OPCODE_RFS
                    && !eval_control::is_keep_lazy(control)
                    && domains.len() == 1
                {
                    if let (Some(formals), Some(is_tuples)) =
                        (&appl.bounded_bound_symbols, &appl.tuple_ors)
                    {
                        if formals.len() == 1 && formals[0].len() == 1 && !is_tuples[0] {
                            let domain_val = self.eval(domains[0], c, s0, s1, control)?;
                            let var = formals[0][0];
                            let fbody = args[0];
                            match &domain_val {
                                Value::Interval(intv) => {
                                    let size = intv.size()? as usize;
                                    if size == 0 {
                                        return Ok(set_source(
                                            expr,
                                            Value::fcn(Vec::new(), Vec::new(), true),
                                        ));
                                    }
                                    let mut vals = Vec::with_capacity(size);
                                    let mut c1 = Context::empty();
                                    for v in intv.low..=intv.high {
                                        c1.rebind_top(var, Obj::Value(Value::Int(v)), c);
                                        vals.push(self.eval(fbody, &c1, s0, s1, control)?);
                                    }
                                    let dom = tla_value::fcn_rcd::FcnRcd::interval_domain_list(
                                        intv.low, intv.high,
                                    );
                                    return Ok(set_source(
                                        expr,
                                        Value::Fcn(std::sync::Arc::new(
                                            tla_value::fcn_rcd::FcnRcd::with_shared_domain(
                                                dom, vals, true,
                                            ),
                                        )),
                                    ));
                                }
                                Value::Set(set) => {
                                    let elems = set.normalized_elems()?;
                                    let mut dom = Vec::with_capacity(elems.len());
                                    let mut vals = Vec::with_capacity(elems.len());
                                    let mut c1 = Context::empty();
                                    for elem in elems {
                                        c1.rebind_top(var, Obj::Value(elem.clone()), c);
                                        dom.push(elem.clone());
                                        vals.push(self.eval(fbody, &c1, s0, s1, control)?);
                                    }
                                    return Ok(set_source(expr, Value::fcn(dom, vals, true)));
                                }
                                _ => {}
                            }
                        }
                    }
                }
                let formals = appl.bounded_bound_symbols.clone().unwrap_or_default();
                let is_tuples = appl.tuple_ors.clone().unwrap_or_default();
                let mut dvals = Vec::with_capacity(domains.len());
                let mut is_fcn_rcd = true;
                for domain in domains {
                    let value = self.eval(*domain, c, s0, s1, control)?;
                    is_fcn_rcd = is_fcn_rcd && value.is_reducible();
                    dvals.push(value);
                }
                let params = FcnParams::new(formals, is_tuples, dvals);
                let fbody = args[0];
                let fval = set_source(
                    expr,
                    FcnLambdaValue::new(&self.handle(), params, fbody, c.clone(), s0, s1, control),
                );
                if opcode == OPCODE_RFS {
                    let fname = appl
                        .unbounded_bound_symbols
                        .as_ref()
                        .expect("função recursiva tem nome")[0];
                    FcnLambdaValue::of(&fval)
                        .expect("acabou de criar")
                        .make_recursive(fname);
                    is_fcn_rcd = false;
                }
                if is_fcn_rcd && !eval_control::is_keep_lazy(control) {
                    return Ok(fval
                        .to_fcn_rcd()?
                        .expect("uma função preguiçosa vira função enumerada"));
                }
                Ok(fval)
            }
            OPCODE_RC => {
                let mut names = Vec::with_capacity(args.len());
                let mut vals = Vec::with_capacity(args.len());
                for pair_node in args {
                    let pair = &self.sema.op_appl(*pair_node).operands;
                    names.push(self.field_name_of(pair[0]));
                    vals.push(self.eval(pair[1], c, s0, s1, control)?);
                }
                Ok(set_source(expr, Value::record(names, vals, false)))
            }
            OPCODE_RS => {
                if let Some(Value::Record(record)) =
                    self.eval_borrowed(args[0], c, s0, s1, control)?
                {
                    if let Some(Obj::Value(Value::Str(tok))) =
                        self.info(args[1]).and_then(|info| info.tail.as_ref())
                    {
                        if let Some(result) = record.select(*tok) {
                            if !matches!(result, Value::Null) {
                                return Ok(result);
                            }
                        }
                    }
                }
                let rval = self.eval(args[0], c, s0, s1, control)?;
                let sval = match self.tool_object(args[1]) {
                    Some(Obj::Value(value)) => value,
                    _ => Value::Null,
                };
                if matches!(rval, Value::Record(_)) {
                    return match rval.select_one(&sval)? {
                        Some(result) => Ok(result),
                        None => fail(format!(
                            "Attempted to select nonexistent field {} from the record\n{}\n{}",
                            sval.text()?,
                            rval.ppr()?,
                            self.node_text(expr)
                        )),
                    };
                }
                match rval.to_fcn_rcd()? {
                    Some(fcn) => fcn.apply_with(&sval, control),
                    None => fail(format!(
                        "Attempted to select field {} from a non-record value {}\n{}",
                        sval.text()?,
                        rval.ppr()?,
                        self.node_text(expr)
                    )),
                }
            }
            OPCODE_TUP => {
                let mut vals = Vec::with_capacity(args.len());
                for arg in args {
                    vals.push(self.eval(*arg, c, s0, s1, control)?);
                }
                Ok(set_source(expr, Value::tuple(vals)))
            }
            OPCODE_DOMAIN => {
                let arg = self.eval(args[0], c, s0, s1, control)?;
                if !arg.is_applicable() {
                    return fail(format!(
                        "Attempted to apply the operator DOMAIN to a non-function\n({})\n{}",
                        arg.kind_string(),
                        self.node_text(expr)
                    ));
                }
                arg.get_domain().map(|value| set_source(expr, value))
            }
            _ => unreachable!("o despachante só manda operadores de função"),
        }
    }

    /// O nome de campo que o nó de um nome guarda (a cadeia que `processConstants` pôs nele).
    pub(super) fn field_name_of(&self, name_node: Nid) -> tla_intern::Tok {
        if let Some(Obj::Value(Value::Str(tok))) =
            self.info(name_node).and_then(|info| info.tail.as_ref())
        {
            return *tok;
        }
        match self.tool_object(name_node) {
            Some(Obj::Value(Value::Str(tok))) => tok,
            _ => panic!("ClassCastException: o nome de campo não é uma cadeia"),
        }
    }

    /// Tenta obter o valor de `expr` por empréstimo direto do estado `s0`, do contexto `c` ou da
    /// tabela congelada, sem clonar funções intermediárias numa cadeia `f[p][q]`.
    #[inline]
    pub(super) fn eval_borrowed<'a>(
        &'a self,
        expr: Nid,
        c: &'a Context,
        s0: &'a State,
        s1: Option<&'a State>,
        control: i32,
    ) -> VResult<Option<&'a Value>> {
        self.borrow_value::<false>(expr, c, s0, s1, control)
    }

    #[inline]
    pub(super) fn try_borrow_arg<'a>(
        &'a self,
        expr: Nid,
        c: &'a Context,
        s0: &'a State,
        s1: Option<&'a State>,
        control: i32,
    ) -> Option<&'a Value> {
        self.borrow_value::<true>(expr, c, s0, s1, control)
            .ok()
            .flatten()
    }

    fn borrow_value<'a, const LENIENT: bool>(
        &'a self,
        expr: Nid,
        c: &'a Context,
        s0: &'a State,
        s1: Option<&'a State>,
        control: i32,
    ) -> VResult<Option<&'a Value>> {
        if crate::callstack::recording_threads()
            || crate::coverage::enabled()
            || crate::tool::ir_stats::enabled()
        {
            return Ok(None);
        }
        let Some(info) = self.info(expr) else {
            return Ok(None);
        };
        if info.kind != OP_APPL_KIND {
            if info.kind == AT_NODE_KIND {
                if let Some(Obj::Value(val)) = c.lookup_ref(crate::tool::eval::EXCEPT_AT) {
                    if !matches!(val, Value::Ext(_)) {
                        return Ok(Some(val));
                    }
                }
                return Ok(None);
            }
            return info.literal.as_ref().map_or(Ok(None), |lit| Ok(Some(lit)));
        }
        if let Some(lit) = info.literal.as_ref() {
            return Ok(Some(lit));
        }
        if let Some((var, slot)) = info.appl_var_slot {
            if !c.may_bind(var) {
                if let Some(Some(value)) = s0.value_ref_at(slot as usize) {
                    if !matches!(value, Value::Ext(_)) {
                        return Ok(Some(value));
                    }
                }
            }
        }
        if let Some((var, slot)) = info.primed_var_slot {
            if let Some(next) = s1 {
                if !c.may_bind(var) {
                    if let Some(Some(value)) = next.value_ref_at(slot as usize) {
                        if !matches!(value, Value::Ext(_)) {
                            return Ok(Some(value));
                        }
                    }
                }
            }
            return Ok(None);
        }
        let appl = self.sema.op_appl(expr);
        let args = &appl.operands;
        let op_node = appl.operator;
        let opcode = info.opcode();
        if opcode == 0 && args.is_empty() {
            if let Some(op_info) = self.info(op_node) {
                let cutoff = eval_control::is_primed(control) && op_info.kind == VARIABLE_DECL_KIND;
                if let Some(Obj::Value(value)) = c
                    .lookup_cutoff_ref(op_node, cutoff)
                    .or(op_info.tail.as_ref())
                {
                    if !matches!(value, Value::Ext(_)) {
                        return Ok(Some(value));
                    }
                    if !LENIENT {
                        if let Some(lazy) = LazyValue::of(value) {
                            if s1.is_some()
                                && !lazy.is_uncachable()
                                && !eval_control::is_enabled(control)
                            {
                                if let Some(cached) = lazy.cached() {
                                    if !matches!(cached, Value::Ext(_)) {
                                        return Ok(Some(cached));
                                    }
                                }
                            }
                        }
                    }
                }
            }
            return Ok(None);
        }
        if opcode == OPCODE_FA && args.len() == 2 {
            match self.borrow_value::<LENIENT>(
                args[0],
                c,
                s0,
                s1,
                eval_control::set_keep_lazy(control),
            )? {
                Some(Value::Fcn(fcn)) => {
                    if let Some(arg_ref) =
                        self.borrow_value::<LENIENT>(args[1], c, s0, s1, control)?
                    {
                        let selected = match fcn.select_ref(arg_ref) {
                            Err(_) if LENIENT => return Ok(None),
                            other => other?,
                        };
                        if let Some(selected) = selected {
                            return match selected {
                                Some(val) if !matches!(val, Value::Null) => Ok(Some(val)),
                                _ if LENIENT => Ok(None),
                                _ => fail(format!(
                                    "Attempted to apply function:\n{}\nto argument {}, which is not in the domain of the function.",
                                    Value::Fcn(std::sync::Arc::clone(fcn)).ppr()?,
                                    arg_ref.ppr()?
                                )),
                            };
                        }
                    }
                    if LENIENT {
                        return Ok(None);
                    }
                    let arg_val = self.eval(args[1], c, s0, s1, control)?;
                    if let Some(selected) = fcn.select_ref(&arg_val)? {
                        return match selected {
                            Some(val) if !matches!(val, Value::Null) => Ok(Some(val)),
                            _ => fail(format!(
                                "Attempted to apply function:\n{}\nto argument {}, which is not in the domain of the function.",
                                Value::Fcn(std::sync::Arc::clone(fcn)).ppr()?,
                                arg_val.ppr()?
                            )),
                        };
                    }
                }
                Some(Value::Tuple(tuple)) => {
                    if let Some(Value::Int(idx)) =
                        self.borrow_value::<LENIENT>(args[1], c, s0, s1, control)?
                    {
                        if *idx > 0 && (*idx as usize) <= tuple.elems.len() {
                            let elem = &tuple.elems[*idx as usize - 1];
                            if !matches!(elem, Value::Null | Value::Ext(_)) {
                                return Ok(Some(elem));
                            }
                        }
                    }
                }
                Some(Value::Record(record)) => {
                    if let Some(Value::Str(tok)) =
                        self.borrow_value::<LENIENT>(args[1], c, s0, s1, control)?
                    {
                        if let Some(selected) = record.select_ref(*tok) {
                            if !matches!(selected, Value::Null | Value::Ext(_)) {
                                return Ok(Some(selected));
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        if opcode == OPCODE_RS && args.len() == 2 {
            if let Some(Value::Record(record)) =
                self.borrow_value::<LENIENT>(args[0], c, s0, s1, control)?
            {
                if let Some(Obj::Value(Value::Str(tok))) =
                    self.info(args[1]).and_then(|info| info.tail.as_ref())
                {
                    if let Some(selected) = record.select_ref(*tok) {
                        if !matches!(selected, Value::Null) {
                            return Ok(Some(selected));
                        }
                    }
                }
            }
        }
        Ok(None)
    }
}
