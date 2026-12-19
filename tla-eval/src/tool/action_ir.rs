use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;

use tla_value::error::{fail, VResult};
use tla_value::Value;

use crate::action::Action;
use crate::state::{State, StateMut};
use crate::tool::state_ir::{BoolIr, EvalEnv, QuantIr, ValIr};
use crate::tool::{NextStateFunctor, ToolInner};

pub(crate) const ACT_MAX_REGS: usize = 64;

const MODE_UNSET: u8 = 0;
const MODE_OFF: u8 = 1;
const MODE_ON: u8 = 2;
const MODE_CHECK: u8 = 3;

static MODE: AtomicU8 = AtomicU8::new(MODE_UNSET);

fn mode() -> u8 {
    let cached = MODE.load(Ordering::Relaxed);
    if cached != MODE_UNSET {
        return cached;
    }
    let resolved = match std::env::var("TLARS_ACT_IR").as_deref() {
        Ok("0" | "off") => MODE_OFF,
        Ok("check") => MODE_CHECK,
        _ => MODE_ON,
    };
    MODE.store(resolved, Ordering::Relaxed);
    resolved
}

pub(super) fn enabled() -> bool {
    mode() != MODE_OFF
}

pub(super) fn checking() -> bool {
    mode() == MODE_CHECK
}

#[inline]
pub(super) fn active() -> bool {
    mode() != MODE_OFF && !crate::coverage::enabled() && !crate::callstack::recording_threads()
}

#[derive(Debug, Clone)]
pub(super) enum Step {
    Guard(BoolIr),
    Assign {
        slot: u16,
        val: ValIr,
    },
    AssignIn {
        slot: u16,
        set: ValIr,
    },
    Let {
        reg: u8,
        val: ValIr,
    },
    Unchanged(Box<[(u16, bool)]>),
    Exists {
        reg: u8,
        bound: QuantIr,
        body: Box<[Step]>,
    },
    Forall {
        reg: u8,
        hi: u8,
        bound: QuantIr,
        body: Box<[Step]>,
    },
    Disj(Box<[Box<[Step]>]>),
    If {
        cond: BoolIr,
        then_: Box<[Step]>,
        else_: Box<[Step]>,
    },
}

#[derive(Debug, Clone)]
pub(super) struct Prefilter {
    pub(super) slot: u16,
    pub(super) key: Option<Value>,
    pub(super) want: Value,
}

#[derive(Debug, Clone)]
pub(crate) struct ActProg {
    pub(super) steps: Box<[Step]>,
    pub(super) nvars: usize,
    pub(super) pre: Option<Prefilter>,
}

pub(super) fn prefilter_of(steps: &[Step]) -> Option<Prefilter> {
    let Some(Step::Guard(BoolIr::Eq(lhs, rhs))) = steps.first() else {
        return None;
    };
    let ValIr::Const(want) = &**rhs else {
        return None;
    };
    match &**lhs {
        ValIr::StateVar(slot) => Some(Prefilter {
            slot: *slot,
            key: None,
            want: want.clone(),
        }),
        ValIr::FcnApply(f, k) => match (&**f, &**k) {
            (ValIr::StateVar(slot), ValIr::Const(key)) => Some(Prefilter {
                slot: *slot,
                key: Some(key.clone()),
                want: want.clone(),
            }),
            _ => None,
        },
        _ => None,
    }
}

struct ForallCont<'p> {
    reg: usize,
    hi: usize,
    tail: &'p [Value],
    body: &'p [Step],
}

struct Cont<'p> {
    steps: &'p [Step],
    next: Option<&'p Cont<'p>>,
    forall: Option<ForallCont<'p>>,
}

struct Run<'r> {
    s0: &'r State,
    regs: &'r mut [Value],
    out: &'r mut Vec<StateMut>,
    nvars: usize,
}

impl ActProg {
    fn exec(&self, s0: &State, regs: &mut [Value], out: &mut Vec<StateMut>) -> Option<()> {
        let mut run = Run {
            s0,
            regs,
            out,
            nvars: self.nvars,
        };
        run.run(&self.steps, None)
    }
}

impl Run<'_> {
    #[inline]
    fn env(&mut self) -> EvalEnv<'_> {
        EvalEnv {
            s0: self.s0,
            s1: None,
            regs: self.regs,
        }
    }

    #[inline]
    fn guard(&mut self, cond: &BoolIr) -> Option<bool> {
        cond.eval(&mut self.env())
    }

    #[inline]
    fn value(&mut self, val: &ValIr) -> Option<Value> {
        Some(val.eval_ref(&mut self.env())?.into_owned())
    }

    fn emit(&mut self) -> Option<()> {
        let state = StateMut::from_assigned(self.regs[..self.nvars].iter().cloned());
        self.out.push(state);
        Some(())
    }

    fn run<'p>(&mut self, mut steps: &'p [Step], mut next: Option<&'p Cont<'p>>) -> Option<()> {
        loop {
            let Some((first, rest)) = steps.split_first() else {
                match next {
                    Some(cont) => {
                        if let Some(fa) = &cont.forall {
                            let saved: Vec<Value> = self.regs[fa.reg..fa.hi].to_vec();
                            let res = self
                                .run_forall(fa.reg, fa.hi, fa.tail, fa.body, cont.steps, cont.next);
                            self.regs[fa.reg..fa.hi].clone_from_slice(&saved);
                            return res;
                        }
                        steps = cont.steps;
                        next = cont.next;
                        continue;
                    }
                    None => return self.emit(),
                }
            };
            match first {
                Step::Guard(cond) => {
                    if !self.guard(cond)? {
                        return Some(());
                    }
                }
                Step::Assign { slot, val } => {
                    let v = self.value(val)?;
                    self.regs[*slot as usize] = v;
                }
                Step::Let { reg, val } => {
                    let v = self.value(val)?;
                    self.regs[*reg as usize] = v;
                }
                Step::Unchanged(items) => {
                    for &(slot, assigned) in items.iter() {
                        let loc = slot as usize;
                        let v0 = self.s0.value_ref_at(loc)??;
                        if matches!(v0, Value::Ext(_)) {
                            return None;
                        }
                        if assigned {
                            let v1 = &self.regs[loc];
                            if !v0.same_object(v1) && !v0.equals(v1).ok()? {
                                return None;
                            }
                        } else {
                            self.regs[loc] = v0.clone();
                        }
                    }
                }
                Step::AssignIn { slot, set } => {
                    let set_val = self.value(set)?;
                    return self
                        .each_value(&set_val, None, *slot as usize, &mut |me| me.run(rest, next));
                }
                Step::Exists { reg, bound, body } => {
                    let cont = Cont {
                        steps: rest,
                        next,
                        forall: None,
                    };
                    return self.each(bound, *reg as usize, &mut |me| me.run(body, Some(&cont)));
                }
                Step::Forall {
                    reg,
                    hi,
                    bound,
                    body,
                } => {
                    let mut elems = Vec::new();
                    let r = *reg as usize;
                    self.each(bound, r, &mut |me| {
                        elems.push(me.regs[r].clone());
                        Some(())
                    })?;
                    return self.run_forall(r, *hi as usize, &elems, body, rest, next);
                }
                Step::Disj(branches) => {
                    let cont = Cont {
                        steps: rest,
                        next,
                        forall: None,
                    };
                    for branch in branches.iter() {
                        self.run(branch, Some(&cont))?;
                    }
                    return Some(());
                }
                Step::If { cond, then_, else_ } => {
                    let cont = Cont {
                        steps: rest,
                        next,
                        forall: None,
                    };
                    let branch = if self.guard(cond)? { then_ } else { else_ };
                    return self.run(branch, Some(&cont));
                }
            }
            steps = rest;
        }
    }

    fn run_forall<'p>(
        &mut self,
        reg: usize,
        hi: usize,
        elems: &[Value],
        body: &'p [Step],
        after: &'p [Step],
        next: Option<&'p Cont<'p>>,
    ) -> Option<()> {
        let Some((first, tail)) = elems.split_first() else {
            return self.run(after, next);
        };
        self.regs[reg] = first.clone();
        let cont = Cont {
            steps: after,
            next,
            forall: Some(ForallCont {
                reg,
                hi,
                tail,
                body,
            }),
        };
        self.run(body, Some(&cont))
    }

    fn each(
        &mut self,
        bound: &QuantIr,
        reg: usize,
        f: &mut dyn FnMut(&mut Self) -> Option<()>,
    ) -> Option<()> {
        match bound {
            QuantIr::Range(lo, hi) => {
                let lo = lo.eval_int(&mut self.env())?;
                let hi = hi.eval_int(&mut self.env())?;
                if lo > hi {
                    return Some(());
                }
                let mut cur = lo;
                loop {
                    self.regs[reg] = Value::Int(cur);
                    f(self)?;
                    if cur == hi {
                        return Some(());
                    }
                    cur = cur.checked_add(1)?;
                }
            }
            QuantIr::Set(set) => {
                let set_val = self.value(set)?;
                self.each_value(&set_val, None, reg, f)
            }
            QuantIr::SetDiff(lhs, rhs) => {
                let lhs_val = self.value(lhs)?;
                let rhs_val = self.value(rhs)?;
                self.each_value(&lhs_val, Some(&rhs_val), reg, f)
            }
        }
    }

    fn each_value(
        &mut self,
        set: &Value,
        exclude: Option<&Value>,
        reg: usize,
        f: &mut dyn FnMut(&mut Self) -> Option<()>,
    ) -> Option<()> {
        if !set.is_enumerable() {
            return None;
        }
        let mut elements = set.elements().ok()??;
        while let Some(elem) = elements.next_element().ok()? {
            if let Some(other) = exclude {
                if other.member(&elem).ok()? {
                    continue;
                }
            }
            self.regs[reg] = elem;
            f(self)?;
        }
        Some(())
    }
}

impl ToolInner {
    pub(super) fn act_ir_run(
        &self,
        prog: &ActProg,
        action: &Action,
        state: &State,
        regs: &mut [Value],
        nss: &mut dyn NextStateFunctor,
    ) -> VResult<bool> {
        crate::callstack::guard()?;
        let mut out = Vec::new();
        if prog.exec(state, regs, &mut out).is_none() {
            crate::tool::ir_stats::act_bail();
            return Ok(false);
        }
        crate::tool::ir_stats::act_hit();
        if mode() == MODE_CHECK {
            self.act_ir_verify(action, state, &out)?;
        }
        for successor in out {
            nss.add_next(state, action, Arc::new(successor))?;
        }
        Ok(true)
    }

    #[cold]
    pub(super) fn act_ir_check_skipped(
        &self,
        progs: &[Option<ActProg>],
        picked: &[u32],
        state: &State,
        regs: &mut [Value],
    ) -> VResult<()> {
        for (index, prog) in progs.iter().enumerate() {
            let Some(prog) = prog else {
                continue;
            };
            if picked.binary_search(&(index as u32)).is_ok() {
                continue;
            }
            let mut out = Vec::new();
            if prog.exec(state, regs, &mut out).is_some() && !out.is_empty() {
                return fail(format!(
                    "ACT_IR dispatch skipped action id {index} that yields {} successors",
                    out.len()
                ));
            }
        }
        Ok(())
    }

    #[cold]
    fn act_ir_verify(&self, action: &Action, state: &State, out: &[StateMut]) -> VResult<()> {
        let expected = self.get_next_states_of_action(action, state)?;
        let mismatch = |why: String| -> VResult<()> {
            fail(format!(
                "ACT_IR differential mismatch in action {} (id {}): {why}",
                tla_intern::text_of(action.name).unwrap_or_default(),
                action.id
            ))
        };
        if expected.len() != out.len() {
            let show_state = |st: &[Option<Value>]| {
                st.iter()
                    .map(|v| {
                        v.as_ref()
                            .map_or("?".to_string(), |v| v.text().unwrap_or_default())
                    })
                    .collect::<Vec<_>>()
                    .join(" | ")
            };
            let from = show_state(
                &(0..out.first().map_or(0, |o| o.values().len()))
                    .map(|i| state.value_at(i).flatten())
                    .collect::<Vec<_>>(),
            );
            let want: Vec<String> = expected.iter().map(|s| show_state(&s.values())).collect();
            let got: Vec<String> = out.iter().map(|s| show_state(&s.values())).collect();
            return mismatch(format!(
                "interpreter {} successors, IR {}\nFROM {from}\nWANT {want:?}\nGOT {got:?}",
                expected.len(),
                out.len()
            ));
        }
        for (index, (want, got)) in expected.iter().zip(out).enumerate() {
            let (want, got) = (want.values(), got.values());
            for (slot, (a, b)) in want.iter().zip(&got).enumerate() {
                let same = match (a, b) {
                    (Some(a), Some(b)) => a.equals(b).unwrap_or(false),
                    (None, None) => true,
                    _ => false,
                };
                if !same {
                    let show = |v: &Option<Value>| match v {
                        Some(v) => v.text().unwrap_or_default(),
                        None => "<unassigned>".to_string(),
                    };
                    return mismatch(format!(
                        "successor {index} slot {slot}: interpreter {}, IR {}",
                        show(a),
                        show(b)
                    ));
                }
            }
        }
        Ok(())
    }
}
