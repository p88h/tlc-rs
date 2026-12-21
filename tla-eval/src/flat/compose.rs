use tla_flat::{Addr, Op, Region};
use tla_layout::{Domain, FiniteType, Kind, Universe};
use tla_sema::graph::{Data, Nid};

use super::convert::{canonical_words, domain_matches};
use super::cx::{Cx, Index, Resolved, AT};
use super::unions::variants_of;
use super::value::{Env, Place, Res, Sv};
use crate::opcode::*;

fn same_place(a: &Place, b: &Place) -> bool {
    a.region == b.region && a.base == b.base && a.offset == b.offset
}

impl Cx<'_> {
    pub(super) fn with_no_flags<T>(&mut self, body: impl FnOnce(&mut Self) -> Res<T>) -> Res<T> {
        let saved = self.suppress_soft;
        self.suppress_soft = true;
        let out = body(self);
        self.suppress_soft = saved;
        out
    }

    pub(super) fn allows_soft(&self) -> bool {
        !self.suppress_soft && !self.flags.is_empty()
    }

    pub(super) fn with_var_flag<T>(
        &mut self,
        index: usize,
        body: impl FnOnce(&mut Self) -> Res<T>,
    ) -> Res<T> {
        let flag = self.b.reg();
        self.b.push(Op::Const {
            dst: flag,
            value: 0,
        });
        self.var_flags[index] = Some(flag);
        let saved = self.active_var;
        self.active_var = Some(index);
        let out = body(self);
        self.active_var = saved;
        out
    }

    pub(super) fn check_var_flag(&mut self, index: usize) {
        if let Some(flag) = self.var_flags.get(index).copied().flatten() {
            let message = format!("a value left the state layout in {}", self.label);
            self.b.trap_if(flag, &message);
        }
    }

    pub fn write_canonical(&mut self, dst: &Place) {
        let words = canonical_words(&dst.ty);
        if words.is_empty() {
            return;
        }
        if let [word] = words[..] {
            let reg = self.b.konst(word as i64);
            self.b.store(dst.addr(), reg);
        } else {
            let base = self.b.table(&words);
            self.b.copy(
                dst.addr(),
                Addr::at(Region::Const, base),
                words.len() as u32,
            );
        }
    }

    fn is_sink_place(&self, dst: &Place) -> bool {
        let Some((_, base)) = self.sink else {
            return false;
        };
        let end = base + self.layout.slots() as u32;
        dst.region == Region::Scratch && dst.base >= base && dst.base < end
    }

    fn is_rvalue_subset_scratch(&self, dst: &Place) -> bool {
        dst.region == Region::Scratch
            && !self.is_sink_place(dst)
            && super::cmp_check::contains_subset(&dst.ty)
    }

    pub(super) fn allows_soft_store(&self, dst: &Place) -> bool {
        self.allows_soft() && !self.is_rvalue_subset_scratch(dst)
    }

    pub fn write_into(&mut self, node: Nid, env: &Env, dst: &Place) -> Res<()> {
        self.deeper()?;
        let out = if self.is_rvalue_subset_scratch(dst) {
            self.with_no_flags(|cx| cx.with_scratch_scope(|cx| cx.write_node(node, env, dst)))
        } else {
            self.with_scratch_scope(|cx| cx.write_node(node, env, dst))
        };
        self.shallower();
        out
    }

    fn write_node(&mut self, node: Nid, env: &Env, dst: &Place) -> Res<()> {
        if let Some(value) = self.fold(node, env) {
            return self.store_sv(dst, &Sv::Const(value));
        }
        let tool = self.tool;
        match &tool.sema.node(node).data {
            Data::Label(label) => self.write_into(label.body, env, dst),
            Data::LetIn(let_in) => {
                let inner = self.bind_lets(let_in, env)?;
                self.write_into(let_in.body, &inner, dst)
            }
            Data::OpAppl(appl) => {
                let args = &appl.operands;
                match tool.op_code_of(appl.operator) {
                    OPCODE_ITE if args.len() == 3 => {
                        let cond = self.boolean(args[0], env)?;
                        let (then_ops, ()) =
                            self.capture_into(|cx| cx.write_into(args[1], env, dst))?;
                        let (else_ops, ()) =
                            self.capture_into(|cx| cx.write_into(args[2], env, dst))?;
                        self.push_if(cond, then_ops, else_ops);
                        Ok(())
                    }
                    OPCODE_EXC if args.len() >= 2 => self.except_into(args, env, dst),
                    OPCODE_FC => self.fcn_into(node, env, dst),
                    0 if args.is_empty() => match self.resolve(appl.operator, env, false)? {
                        Resolved::Value(sv) => self.store_sv(dst, &sv),
                        Resolved::Body(body, inner) => self.write_into(body, &inner, dst),
                    },
                    0 if self.std_method(appl.operator).is_some() => {
                        let sv = self.val(node, env, Some(&dst.ty))?;
                        self.store_sv(dst, &sv)
                    }
                    0 => {
                        let (body, callee) = self.user_op_body(appl.operator, args, env)?;
                        self.write_into(body, &callee, dst)
                    }
                    _ => {
                        let sv = self.val(node, env, Some(&dst.ty))?;
                        self.store_sv(dst, &sv)
                    }
                }
            }
            _ => {
                let sv = self.val(node, env, Some(&dst.ty))?;
                self.store_sv(dst, &sv)
            }
        }
    }

    fn selectors_may_overlap(&mut self, a: &[Nid], b: &[Nid], env: &Env) -> bool {
        for (&sa, &sb) in a.iter().zip(b.iter()) {
            let (Some(va), Some(vb)) = (self.fold(sa, env), self.fold(sb, env)) else {
                continue;
            };
            if matches!(va.equals(&vb), Ok(false)) {
                return false;
            }
        }
        true
    }

    pub fn except_into(&mut self, args: &[Nid], env: &Env, dst: &Place) -> Res<()> {
        self.with_scratch_scope(|cx| {
            cx.with_no_flags(|cx| {
                let base = cx.val(args[0], env, Some(&dst.ty))?;
                match &base {
                    Sv::Place(place) if same_place(place, dst) => {}
                    other => cx.store_sv(dst, other)?,
                }
                Ok(())
            })
        })?;
        let clause_sels: Vec<Vec<Nid>> = args[1..]
            .iter()
            .map(|&pair| {
                let operands = self.tool.sema.op_appl(pair).operands.clone();
                self.tool.sema.op_appl(operands[0]).operands.clone()
            })
            .collect();
        for (idx, &pair) in args[1..].iter().enumerate() {
            let overwritten = (idx + 1..clause_sels.len())
                .any(|j| self.selectors_may_overlap(&clause_sels[idx], &clause_sels[j], env));
            self.with_scratch_scope(|cx| {
                let operands = cx.tool.sema.op_appl(pair).operands.clone();
                let selectors = &clause_sels[idx];
                let mut place = dst.clone();
                for &selector in selectors {
                    if matches!(place.ty.kind(), Kind::Union(_)) {
                        return Err("an EXCEPT selector through a union value".to_string());
                    }
                    let key = cx.with_no_flags(|cx| cx.val(selector, env, None))?;
                    match cx.apply(&Sv::Place(place), &key)? {
                        Sv::Place(next) => place = next,
                        _ => {
                            return Err(
                                "an EXCEPT selector that leaves the stored value".to_string()
                            )
                        }
                    }
                }
                let snapshot = cx.scratch_place(&place.ty);
                cx.b.copy(snapshot.addr(), place.addr(), place.ty.slots() as u32);
                let inner = env.bind(AT, Sv::Place(snapshot));
                if overwritten {
                    cx.with_no_flags(|cx| cx.write_into(operands[1], &inner, &place))
                } else {
                    cx.write_into(operands[1], &inner, &place)
                }
            })?;
        }
        Ok(())
    }

    fn fcn_into(&mut self, node: Nid, env: &Env, dst: &Place) -> Res<()> {
        let (pairs, body) = self.bound_pairs(node)?;
        if pairs.len() != 1 {
            return Err("a function constructor over several bound symbols".to_string());
        }
        if let Some(variants) = variants_of(&dst.ty) {
            let set = self.fold(pairs[0].1, env).ok_or_else(|| {
                "a function constructor over a set that is not constant".to_string()
            })?;
            let hits: Vec<usize> = (0..variants.len())
                .filter(|&at| {
                    matches!(variants[at].kind(), Kind::Fcn { domain, .. } if domain_matches(domain, &set))
                })
                .collect();
            let [at] = hits[..] else {
                return Err("a function constructor no single union variant takes".to_string());
            };
            let variant = variants[at].clone();
            let payload = self.enter_variant(dst, at, &variant)?;
            return self.fcn_into(node, env, &payload);
        }
        let Kind::Fcn { domain, range } = dst.ty.kind() else {
            return Err(
                "a function constructor stored into a value that is not a function".to_string(),
            );
        };
        let (sym, set_node) = pairs[0];
        let set = self
            .fold(set_node, env)
            .ok_or_else(|| "a function constructor over a set that is not constant".to_string())?;
        if !domain_matches(domain, &set) {
            return Err("a function constructor whose domain differs from the layout".to_string());
        }
        let count = domain.len();
        if count == 0 {
            return Ok(());
        }
        let var = self.b.reg();
        let lo = self.b.konst(0);
        let hi = self.b.konst(count as i64 - 1);
        let stride = range.slots();
        let (ops, ()) = self.capture_into(|cx| {
            let key = match domain {
                Domain::Keys(universe) => {
                    let ty = FiniteType::enumeration(
                        Universe::new(universe.elems().to_vec()).map_err(|e| e.to_string())?,
                    );
                    Sv::Reg(var, ty)
                }
                Domain::Interval { low, high } => {
                    let shift = cx.b.konst(i64::from(*low));
                    let value = cx.b.bin(tla_flat::BinOp::AddW, var, shift);
                    Sv::Reg(value, FiniteType::int(*low, *high))
                }
            };
            let inner = env.bind(sym, key);
            let elem = cx.place_at(dst, Index::Dynamic(var), stride, (**range).clone());
            cx.loop_depth += 1;
            let out = cx.write_into(body, &inner, &elem);
            cx.loop_depth -= 1;
            out
        })?;
        self.b.push(Op::ForRange {
            var,
            low: lo,
            high: hi,
            body: ops,
        });
        Ok(())
    }
}
