use tla_flat::{BinOp, Op, Reg, UnOp};
use tla_layout::{Domain, FiniteType, Kind};
use tla_sema::ast::USER_DEFINED_OP_KIND;
use tla_sema::graph::{Data, LetIn, Nid};
use tla_value::Value;

use super::convert::{domain_position, int_lookup, subset_parts, Conv, ABSENT};
use super::cx::{Cx, Index, Resolved, AT};
use super::value::{Env, Res, Sv};
use crate::opcode::*;

impl Cx<'_> {
    pub fn val(&mut self, node: Nid, env: &Env, want: Option<&FiniteType>) -> Res<Sv> {
        self.deeper()?;
        let out = self.val_inner(node, env, want);
        self.shallower();
        out
    }

    fn val_inner(&mut self, node: Nid, env: &Env, want: Option<&FiniteType>) -> Res<Sv> {
        if let Some(value) = self.fold(node, env) {
            return Ok(Sv::Const(value));
        }
        let tool = self.tool;
        match &tool.sema.node(node).data {
            Data::Label(label) => self.val(label.body, env, want),
            Data::LetIn(let_in) => {
                let inner = self.bind_lets(let_in, env)?;
                self.val(let_in.body, &inner, want)
            }
            Data::At { .. } => {
                self.check_flags();
                env.find(AT)
                    .cloned()
                    .ok_or_else(|| "the @ of an EXCEPT outside of one".to_string())
            }
            Data::OpAppl(appl) => self.val_appl(node, appl.operator, &appl.operands, env, want),
            _ => Err("a node the flat compiler does not know".to_string()),
        }
    }

    pub fn bind_lets(&mut self, let_in: &LetIn, env: &Env) -> Res<Env> {
        if !let_in.insts.is_empty() {
            return Err("a LET INSTANCE is not compiled yet".to_string());
        }
        let mut inner = env.clone();
        for &def in &let_in.op_defs {
            if self.tool.sema.kind(def) != USER_DEFINED_OP_KIND {
                return Err("a LET definition is not an operator".to_string());
            }
            let op_def = self.tool.sema.op_def(def);
            if op_def.in_recursive || op_def.in_recursive_section {
                return Err("a recursive LET operator is not compiled yet".to_string());
            }
            let body = op_def.body;
            if body.is_null() {
                return Err("a LET operator has no body".to_string());
            }
            let params = op_def.params.clone().unwrap_or_default();
            if params.is_empty() {
                inner = inner.bind_lazy(def, body, inner.clone());
            } else {
                if params.iter().any(|&p| self.tool.sema.arity(p) != 0) {
                    return Err("a LET operator takes operator arguments".to_string());
                }
                inner = inner.bind_op(def, params, body, inner.clone());
            }
        }
        Ok(inner)
    }

    fn val_appl(
        &mut self,
        node: Nid,
        op: Nid,
        args: &[Nid],
        env: &Env,
        want: Option<&FiniteType>,
    ) -> Res<Sv> {
        let opcode = self.tool.op_code_of(op);
        match opcode {
            0 if args.is_empty() => match self.resolve(op, env, false)? {
                Resolved::Value(sv) => Ok(sv),
                Resolved::Body(body, inner) => self.val(body, &inner, want),
            },
            0 => {
                if let Some(sv) = self.std_appl(op, args, env, want)? {
                    return Ok(sv);
                }
                let (body, callee) = self.user_op_body(op, args, env)?;
                self.val(body, &callee, want)
            }
            OPCODE_PRIME if args.len() == 1 => self.primed(args[0]),
            OPCODE_FA if args.len() == 2 => {
                if let Data::OpAppl(head) = &self.tool.sema.node(args[0]).data {
                    if head.operands.is_empty() && self.tool.op_code_of(head.operator) == 0 {
                        if let Some(binding) = env.rfs(head.operator) {
                            return self.rfs_self_call(&binding, args[1], env);
                        }
                    }
                }
                if let Some(sv) = self.fcn_call(args[0], args[1], env, want)? {
                    return Ok(sv);
                }
                let f = self.val(args[0], env, None)?;
                let a = self.val(args[1], env, None)?;
                self.apply(&f, &a)
            }
            OPCODE_ITE if args.len() == 3 => self.if_val(args, env, want),
            OPCODE_CL | OPCODE_LAND | OPCODE_DL | OPCODE_LOR => {
                let and = matches!(opcode, OPCODE_CL | OPCODE_LAND);
                let reg = self.chain(args, 0, and, env)?;
                Ok(Sv::Reg(reg, Self::bool_ty()))
            }
            OPCODE_IMPLIES if args.len() == 2 => {
                let lhs = self.boolean(args[0], env)?;
                let out = self.b.un(UnOp::Not, lhs);
                let (ops, ()) = self.capture_into(|cx| {
                    let rhs = cx.boolean(args[1], env)?;
                    cx.b.assign(out, rhs);
                    Ok(())
                })?;
                self.push_if(lhs, ops, Vec::new());
                Ok(Sv::Reg(out, Self::bool_ty()))
            }
            OPCODE_EQUIV if args.len() == 2 => {
                let a = self.boolean(args[0], env)?;
                let b = self.boolean(args[1], env)?;
                Ok(Sv::Reg(self.b.bin(BinOp::Eq, a, b), Self::bool_ty()))
            }
            OPCODE_LNOT if args.len() == 1 => {
                let a = self.boolean(args[0], env)?;
                Ok(Sv::Reg(self.b.un(UnOp::Not, a), Self::bool_ty()))
            }
            OPCODE_EQ | OPCODE_NOTEQ if args.len() == 2 => {
                let reg = self.equal(args[0], args[1], env, opcode == OPCODE_NOTEQ)?;
                Ok(Sv::Reg(reg, Self::bool_ty()))
            }
            OPCODE_IN | OPCODE_NOTIN if args.len() == 2 => {
                let reg = self.member(args[0], args[1], env, opcode == OPCODE_NOTIN)?;
                Ok(Sv::Reg(reg, Self::bool_ty()))
            }
            OPCODE_SUBSETEQ if args.len() == 2 => {
                let reg = self.subseteq(args[0], args[1], env)?;
                Ok(Sv::Reg(reg, Self::bool_ty()))
            }
            OPCODE_CUP | OPCODE_CAP | OPCODE_SETDIFF if args.len() == 2 => {
                self.set_op(opcode, args[0], args[1], env)
            }
            OPCODE_SE => self.set_enum(args, env, want),
            OPCODE_BE | OPCODE_BF if args.len() == 1 => {
                let reg = self.quantified(opcode == OPCODE_BF, node, env)?;
                Ok(Sv::Reg(reg, Self::bool_ty()))
            }
            OPCODE_SSO if args.len() == 1 => self.set_filter(node, env),
            OPCODE_SOA if args.len() == 1 => self.set_map(node, env, want),
            OPCODE_BC if args.len() == 1 => self.choose(node, env, want),
            OPCODE_RC => self.record_val(args, env, want),
            OPCODE_TUP => self.tuple_val(args, env, want),
            OPCODE_ENABLED if args.len() == 1 => {
                let reg = self.enabled(args[0], env)?;
                Ok(Sv::Reg(reg, Self::bool_ty()))
            }
            OPCODE_RS if args.len() == 2 => {
                let record = self.val(args[0], env, None)?;
                let field = self.val(args[1], env, None)?;
                self.apply(&record, &field)
            }
            OPCODE_EXC if args.len() >= 2 => {
                let base = self.val(args[0], env, want)?;
                let Sv::Place(place) = &base else {
                    return Err("EXCEPT over a value that is not stored in the state".to_string());
                };
                let dst = self.scratch_place(&place.ty.clone());
                self.except_into(args, env, &dst)?;
                Ok(Sv::Place(dst))
            }
            OPCODE_FC => {
                let ty = want.ok_or_else(|| {
                    "this construct needs the type of its destination".to_string()
                })?;
                let dst = self.scratch_place(ty);
                self.write_into(node, env, &dst)?;
                Ok(Sv::Place(dst))
            }
            other => Err(format!(
                "the operator with code {other} is not compiled yet"
            )),
        }
    }

    fn fcn_call(
        &mut self,
        f: Nid,
        arg: Nid,
        env: &Env,
        want: Option<&FiniteType>,
    ) -> Res<Option<Sv>> {
        let Data::OpAppl(head) = &self.tool.sema.node(f).data else {
            return Ok(None);
        };
        if !head.operands.is_empty()
            || self.tool.op_code_of(head.operator) != 0
            || env.find(head.operator).is_some()
            || env.op(head.operator).is_some()
            || env.rfs(head.operator).is_some()
            || self.var_index(head.operator).is_some()
        {
            return Ok(None);
        }
        let (def, def_env) = match self.resolve(head.operator, env, false)? {
            Resolved::Body(def, def_env) => (def, def_env),
            Resolved::Value(Sv::Const(fcn)) => return self.const_fcn_call(&fcn, arg, env),
            Resolved::Value(_) => return Ok(None),
        };
        let Data::OpAppl(shape) = &self.tool.sema.node(def).data else {
            return Ok(None);
        };
        let opcode = self.tool.op_code_of(shape.operator);
        if opcode == OPCODE_RFS {
            return self
                .rfs_call(def, head.operator, &def_env, arg, env, want)
                .map(Some);
        }
        if opcode != OPCODE_NRFS {
            return Ok(None);
        }
        let (pairs, body) = self.bound_pairs(def)?;
        let actuals: Vec<Nid> = if pairs.len() == 1 {
            vec![arg]
        } else {
            match &self.tool.sema.node(arg).data {
                Data::OpAppl(tuple)
                    if self.tool.op_code_of(tuple.operator) == OPCODE_TUP
                        && tuple.operands.len() == pairs.len() =>
                {
                    tuple.operands.clone()
                }
                _ => return Err("a function call with the wrong number of arguments".to_string()),
            }
        };
        let mut callee = def_env;
        for (&(sym, range), &actual) in pairs.iter().zip(&actuals) {
            let sv = self.val(actual, env, None)?;
            let inside = self.member_sv(&sv, range, &callee)?;
            let outside = self.b.un(UnOp::Not, inside);
            self.b
                .trap_if(outside, "function applied outside its domain");
            callee = callee.bind(sym, sv);
        }
        self.val(body, &callee, want).map(Some)
    }

    pub fn capture_into<T>(&mut self, body: impl FnOnce(&mut Self) -> Res<T>) -> Res<(Vec<Op>, T)> {
        self.b.open();
        let outcome = body(self);
        let ops = self.b.close();
        outcome.map(|value| (ops, value))
    }

    pub fn boolean(&mut self, node: Nid, env: &Env) -> Res<Reg> {
        self.with_scratch_scope(|cx| {
            let sv = cx.val(node, env, Some(&Self::bool_ty()))?;
            cx.bool_reg(&sv)
        })
    }

    fn chain(&mut self, args: &[Nid], at: usize, and: bool, env: &Env) -> Res<Reg> {
        let out = self.b.reg();
        let first = self.boolean(args[at], env)?;
        self.b.assign(out, first);
        if at + 1 < args.len() {
            let gate = if and { out } else { self.b.un(UnOp::Not, out) };
            let (ops, ()) = self.capture_into(|cx| {
                let rest = cx.chain(args, at + 1, and, env)?;
                cx.b.assign(out, rest);
                Ok(())
            })?;
            self.push_if(gate, ops, Vec::new());
        }
        Ok(out)
    }

    fn primed(&mut self, node: Nid) -> Res<Sv> {
        self.check_flags();
        let Data::OpAppl(appl) = &self.tool.sema.node(node).data else {
            return Err("a prime on something that is not a variable".to_string());
        };
        if !appl.operands.is_empty() {
            return Err("a prime on something that is not a variable".to_string());
        }
        match self.resolve(appl.operator, &Env::default(), true)? {
            Resolved::Value(sv) => Ok(sv),
            Resolved::Body(..) => Err("a prime on an operator".to_string()),
        }
    }

    fn join_types(want: Option<&FiniteType>, a: &Sv, b: &Sv) -> Res<FiniteType> {
        let typed = |sv: &Sv| -> Res<FiniteType> {
            match sv {
                Sv::Reg(_, ty) => Ok(ty.clone()),
                Sv::Place(place) => Ok(place.ty.clone()),
                Sv::Const(value) => FiniteType::from_set(&Value::set(vec![value.clone()], true))
                    .map_err(|error| error.to_string()),
            }
        };
        join_ty(want, &typed(a)?, &typed(b)?)
    }

    fn if_val(&mut self, args: &[Nid], env: &Env, want: Option<&FiniteType>) -> Res<Sv> {
        let cond = self.boolean(args[0], env)?;
        let (then_ops, then_sv) = self.capture_into(|cx| cx.val(args[1], env, want))?;
        let (else_ops, else_sv) = self.capture_into(|cx| cx.val(args[2], env, want))?;
        let ty = Self::join_types(want, &then_sv, &else_sv)?;
        if ty.slots() == 1 {
            let out = self.b.reg();
            let mut then_ops = then_ops;
            let mut else_ops = else_ops;
            let (extra_then, ()) = self.capture_into(|cx| {
                let reg = cx
                    .reg_in(&then_sv, &ty)?
                    .ok_or_else(|| "the value lies outside the target type".to_string())?;
                cx.b.assign(out, reg);
                Ok(())
            })?;
            then_ops.extend(extra_then);
            let (extra_else, ()) = self.capture_into(|cx| {
                let reg = cx
                    .reg_in(&else_sv, &ty)?
                    .ok_or_else(|| "the value lies outside the target type".to_string())?;
                cx.b.assign(out, reg);
                Ok(())
            })?;
            else_ops.extend(extra_else);
            self.push_if(cond, then_ops, else_ops);
            Ok(Sv::Reg(out, ty))
        } else {
            let dst = self.scratch_place(&ty);
            let mut then_ops = then_ops;
            let mut else_ops = else_ops;
            let (extra_then, ()) = self.capture_into(|cx| cx.store_sv(&dst, &then_sv))?;
            then_ops.extend(extra_then);
            let (extra_else, ()) = self.capture_into(|cx| cx.store_sv(&dst, &else_sv))?;
            else_ops.extend(extra_else);
            self.push_if(cond, then_ops, else_ops);
            Ok(Sv::Place(dst))
        }
    }

    pub fn apply(&mut self, f: &Sv, a: &Sv) -> Res<Sv> {
        let Sv::Place(place) = f else {
            return Err(
                "a function application on a function that is not in the state".to_string(),
            );
        };
        match (place.ty.kind(), a) {
            (Kind::Fcn { domain, range }, _) => {
                let stride = range.slots();
                let index = self.domain_index(domain, a)?;
                Ok(Sv::Place(self.place_at(
                    place,
                    index,
                    stride,
                    (**range).clone(),
                )))
            }
            (Kind::Record(fields), Sv::Const(Value::Str(name))) => {
                let mut at = 0usize;
                for field in fields {
                    if field.name == *name {
                        let ty = field.ty.clone();
                        return Ok(Sv::Place(self.place_at(place, Index::Static(at), 1, ty)));
                    }
                    at += field.ty.slots();
                }
                Err("a record selection of a field the layout does not have".to_string())
            }
            (Kind::Tuple(elems), Sv::Const(Value::Int(number))) => {
                let target = usize::try_from(*number)
                    .ok()
                    .filter(|at| (1..=elems.len()).contains(at))
                    .ok_or_else(|| "a constant index outside the tuple layout".to_string())?;
                let mut at = 0usize;
                for elem in &elems[..target - 1] {
                    at += elem.slots();
                }
                let ty = elems[target - 1].clone();
                Ok(Sv::Place(self.place_at(place, Index::Static(at), 1, ty)))
            }
            (Kind::Seq { .. }, key) => self.seq_index(place, key),
            (Kind::Union(_), key) => self.union_apply(place, key),
            _ => Err("an application of a value that is neither function nor record".to_string()),
        }
    }

    fn domain_index(&mut self, domain: &Domain, key: &Sv) -> Res<Index> {
        match key {
            Sv::Const(value) => domain_position(domain, value)
                .map(Index::Static)
                .ok_or_else(|| "a constant argument outside the function domain".to_string()),
            other => {
                let other = match domain {
                    Domain::Keys(_) => self.pick(other, |ty| matches!(ty.kind(), Kind::Enum(_)))?,
                    Domain::Interval { .. } => {
                        self.pick(other, |ty| matches!(ty.kind(), Kind::Int { .. }))?
                    }
                };
                let (reg, ty) = self.reg_of(&other)?;
                match (domain, ty.kind()) {
                    (Domain::Interval { low, high }, Kind::Int { low: lo, high: hi }) => {
                        if lo < low || hi > high {
                            let floor = self.b.konst(i64::from(*low));
                            let below = self.b.bin(BinOp::Lt, reg, floor);
                            self.b.trap_if(below, "function applied outside its domain");
                            let ceil = self.b.konst(i64::from(*high));
                            let above = self.b.bin(BinOp::Gt, reg, ceil);
                            self.b.trap_if(above, "function applied outside its domain");
                        }
                        let shift = self.b.konst(-i64::from(*low));
                        Ok(Index::Dynamic(self.b.bin(BinOp::AddW, reg, shift)))
                    }
                    _ => self.key_table(domain, reg, &ty).map(Index::Dynamic),
                }
            }
        }
    }

    fn key_table(&mut self, domain: &Domain, reg: Reg, ty: &FiniteType) -> Res<Reg> {
        let position =
            |value: &Value| domain_position(domain, value).map_or(ABSENT, |at| at as u64);
        let conv = match ty.kind() {
            Kind::Enum(universe) => {
                let words: Vec<u64> = universe.elems().iter().map(position).collect();
                if words
                    .iter()
                    .enumerate()
                    .all(|(at, word)| *word == at as u64)
                {
                    Conv::Id
                } else {
                    Conv::Table(words)
                }
            }
            Kind::Bool => Conv::Table(vec![
                position(&Value::Bool(false)),
                position(&Value::Bool(true)),
            ]),
            Kind::Int { low, high } => {
                int_lookup(*low, *high, |number| Some(position(&Value::Int(number))))
                    .ok_or_else(|| "an integer argument over a range too wide".to_string())?
            }
            _ => return Err("an argument of a type that does not match the domain".to_string()),
        };
        let total = match &conv {
            Conv::Table(words) | Conv::Shifted(_, words) => words.iter().all(|w| *w != ABSENT),
            _ => true,
        };
        let index = self.convert(reg, conv);
        if !total {
            let absent = self.b.konst(ABSENT as i64);
            let outside = self.b.bin(BinOp::Eq, index, absent);
            self.b
                .trap_if(outside, "function applied outside its domain");
        }
        Ok(index)
    }

    pub fn subset_members(ty: &FiniteType) -> Res<(FiniteType, std::sync::Arc<Vec<Value>>)> {
        subset_parts(ty)
            .map(|(elem, members)| (elem.clone(), members.clone()))
            .ok_or_else(|| "a set that does not fit one machine word".to_string())
    }
}

pub(super) fn join_ty(
    want: Option<&FiniteType>,
    left: &FiniteType,
    right: &FiniteType,
) -> Res<FiniteType> {
    if left.slots() != 1 || right.slots() != 1 {
        return Ok(want.cloned().unwrap_or_else(|| left.clone()));
    }
    match (left.kind(), right.kind()) {
        (Kind::Int { low: a, high: b }, Kind::Int { low: c, high: d }) => {
            Ok(FiniteType::int(*a.min(c), *b.max(d)))
        }
        (Kind::Enum(x), Kind::Enum(y)) => {
            let mut elems = x.elems().to_vec();
            elems.extend(y.elems().iter().cloned());
            let universe = tla_layout::Universe::new(elems).map_err(|error| error.to_string())?;
            Ok(FiniteType::enumeration(universe))
        }
        (Kind::Subset { members: a, .. }, Kind::Subset { members: b, .. }) => {
            let mut merged = a.as_ref().clone();
            merged.extend(b.iter().cloned());
            let merged = tla_layout::enumerate(&Value::set(merged, false))
                .map_err(|error| error.to_string())?;
            if merged.len() <= 64 {
                let elem = FiniteType::from_values(&merged).map_err(|error| error.to_string())?;
                FiniteType::subset(elem, merged).map_err(|error| error.to_string())
            } else {
                Ok(want.cloned().unwrap_or_else(|| left.clone()))
            }
        }
        _ if left.same_as(right) => Ok(left.clone()),
        _ => Ok(want.cloned().unwrap_or_else(|| left.clone())),
    }
}
