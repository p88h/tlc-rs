use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use tla_sema::graph::{Data, Nid};
use tla_value::error::{fail, VResult};
use tla_value::{Fp64, Value};

use crate::action::Action;
use crate::context::Context;
use crate::lock::lock;
use crate::obj::Obj;
use crate::opcode::{eval_control, op_code, OPCODE_CDOT, OPCODE_DL, OPCODE_LOR, OPCODE_NOP};
use crate::state::{State, StateFun, StateMut};
use crate::tool::enabled::EnabledActs;
use crate::tool::next::NextActs;
use crate::tool::{NextStateFunctor, ToolInner};
use crate::vars;

const MAX_CLOSURE_STATES: usize = 100_000;
const CLASSIC_CDOT_ERROR: &str = "The current version of TLC does not support action composition.";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ClosureKind {
    LeftLinear { base: Nid, step: Nid },
    RightLinear { base: Nid, step: Nid },
}

struct TargetCollector {
    states: Vec<Arc<StateMut>>,
}

impl NextStateFunctor for TargetCollector {
    fn add_next(
        &mut self,
        _current: &State,
        _action: &Action,
        successor: Arc<StateMut>,
    ) -> VResult<()> {
        self.states.push(successor);
        Ok(())
    }
}

struct StateSet {
    fp64: Fp64,
    buckets: HashMap<u64, Vec<Arc<StateMut>>>,
    count: usize,
}

impl StateSet {
    fn new() -> Self {
        Self {
            fp64: Fp64::from_index(0).expect("fp64"),
            buckets: HashMap::new(),
            count: 0,
        }
    }

    fn insert(&mut self, state: &Arc<StateMut>) -> VResult<bool> {
        let key = state.fingerprint_plain(&self.fp64)?;
        let bucket = self.buckets.entry(key).or_default();
        for existing in bucket.iter() {
            if states_equal(existing, state)? {
                return Ok(false);
            }
        }
        bucket.push(Arc::clone(state));
        self.count += 1;
        Ok(true)
    }
}

fn states_equal(a: &StateMut, b: &StateMut) -> VResult<bool> {
    a.with_values(|sa| {
        b.with_values(|sb| {
            if sa.len() != sb.len() {
                return Ok(false);
            }
            for (va, vb) in sa.iter().zip(sb.iter()) {
                match (va, vb) {
                    (Some(x), Some(y)) => {
                        if !x.equals(y)? {
                            return Ok(false);
                        }
                    }
                    (None, None) => {}
                    _ => return Ok(false),
                }
            }
            Ok(true)
        })
    })
}

fn state_fun_to_mut(s1: &StateFun) -> StateMut {
    let mut out = StateMut::empty();
    s1.for_each_binding(|_nid, name, value| {
        if vars::var_loc(name).is_some() {
            out.bind(name, value.clone());
        }
    });
    out
}

fn state_mut_to_fun(tool: &ToolInner, state: &StateMut) -> StateFun {
    let decls = lock(&tool.spec).variables.clone();
    let names = vars::var_names();
    let mut out = StateFun::empty();
    for (loc, (&nid, &name)) in decls.iter().zip(names.iter()).enumerate() {
        if let Some(value) = state.value_at(loc) {
            out = out.bind(nid, name, value.clone());
        }
    }
    out
}

fn state_matches_target(actual: &StateMut, target: &State) -> VResult<bool> {
    let names = vars::var_names();
    for (loc, &name) in names.iter().enumerate() {
        let Some(expected) = target
            .value_at(loc)
            .flatten()
            .or_else(|| target.lookup(name))
        else {
            continue;
        };
        let Some(got) = actual.value_at(loc) else {
            return Ok(false);
        };
        if !got.equals(&expected)? {
            return Ok(false);
        }
    }
    Ok(true)
}

impl ToolInner {
    fn unwrap_nop(&self, mut nid: Nid) -> Nid {
        for _ in 0..16 {
            if self.sema.kind(nid) != tla_sema::ast::OP_APPL_KIND {
                break;
            }
            let appl = self.sema.op_appl(nid);
            if self.op_code_of(appl.operator) != OPCODE_NOP || appl.operands.len() != 1 {
                break;
            }
            nid = appl.operands[0];
        }
        nid
    }

    fn calls_op_def(&self, operator: Nid, def: Nid) -> bool {
        operator == def || self.lookup(operator, &Context::empty(), false).is_node(def)
    }

    fn references_def(&self, nid: Nid, def: Nid, depth: usize) -> bool {
        if depth > 64 {
            return true;
        }
        match &self.sema.node(nid).data {
            Data::OpAppl(appl) => {
                self.calls_op_def(appl.operator, def)
                    || appl
                        .operands
                        .iter()
                        .any(|&arg| self.references_def(arg, def, depth + 1))
            }
            Data::LetIn(let_in) => self.references_def(let_in.body, def, depth + 1),
            Data::SubstIn(s) | Data::ApSubstIn(s) => self.references_def(s.body, def, depth + 1),
            _ => false,
        }
    }

    fn is_self_call(&self, nid: Nid, def: Nid, formals: &[Nid]) -> bool {
        let nid = self.unwrap_nop(nid);
        if self.sema.kind(nid) != tla_sema::ast::OP_APPL_KIND {
            return false;
        }
        let appl = self.sema.op_appl(nid);
        if !self.calls_op_def(appl.operator, def) || appl.operands.len() != formals.len() {
            return false;
        }
        appl.operands.iter().zip(formals.iter()).all(|(&arg, &f)| {
            let arg = self.unwrap_nop(arg);
            self.sema.kind(arg) == tla_sema::ast::OP_APPL_KIND && {
                let a = self.sema.op_appl(arg);
                a.operands.is_empty() && a.operator == f
            }
        })
    }

    pub(super) fn detect_transitive_closure(
        &self,
        def: Nid,
        call_args: &[Nid],
    ) -> Option<ClosureKind> {
        if !self.ext_mode() || !self.is_op_def(def) {
            return None;
        }
        let op_def = self.sema.op_def(def);
        let formals = op_def.params.as_deref().unwrap_or(&[]);
        if formals.len() != call_args.len() {
            return None;
        }
        let body = self.unwrap_nop(op_def.body);
        if self.sema.kind(body) != tla_sema::ast::OP_APPL_KIND {
            return None;
        }
        let appl = self.sema.op_appl(body);
        let opcode = op_code(&self.sema.name(appl.operator));
        if !matches!(opcode, OPCODE_DL | OPCODE_LOR) || appl.operands.len() != 2 {
            return None;
        }
        for (base, rec) in [
            (appl.operands[0], appl.operands[1]),
            (appl.operands[1], appl.operands[0]),
        ] {
            if self.references_def(base, def, 0) {
                continue;
            }
            let rec = self.unwrap_nop(rec);
            if self.sema.kind(rec) != tla_sema::ast::OP_APPL_KIND {
                continue;
            }
            let rappl = self.sema.op_appl(rec);
            if op_code(&self.sema.name(rappl.operator)) != OPCODE_CDOT || rappl.operands.len() != 2
            {
                continue;
            }
            let (lhs, rhs) = (rappl.operands[0], rappl.operands[1]);
            if self.is_self_call(rhs, def, formals) && !self.references_def(lhs, def, 0) {
                return Some(ClosureKind::LeftLinear { base, step: lhs });
            }
            if self.is_self_call(lhs, def, formals) && !self.references_def(rhs, def, 0) {
                return Some(ClosureKind::RightLinear { base, step: rhs });
            }
        }
        None
    }

    fn collect_action_targets(
        &self,
        pred: Nid,
        c: &Context,
        s0: &State,
        seed_s1: Option<&StateMut>,
    ) -> VResult<Vec<Arc<StateMut>>> {
        let dummy = Action::unnamed(pred, c.clone());
        let mut s1 = match seed_s1 {
            Some(seed) => State::Mut(Arc::new(seed.copy())),
            None => State::Mut(Arc::new(StateMut::empty())),
        };
        let mut collector = TargetCollector { states: Vec::new() };
        self.get_next_states_node(
            &dummy,
            pred,
            &NextActs::Empty,
            c,
            s0,
            &mut s1,
            &mut collector,
        )?;
        Ok(collector.states)
    }

    fn collect_closure_targets(
        &self,
        kind: ClosureKind,
        c: &Context,
        s0: &State,
        seed_s1: Option<&StateMut>,
    ) -> VResult<Vec<Arc<StateMut>>> {
        let mut results = Vec::new();
        let mut emitted = StateSet::new();
        match kind {
            ClosureKind::LeftLinear { base, step } => {
                let mut visited = StateSet::new();
                let mut queue = VecDeque::new();
                let start = s0.as_mut_arc().clone();
                visited.insert(&start)?;
                queue.push_back(start);
                while let Some(cur) = queue.pop_front() {
                    let cur_state = State::Mut(Arc::clone(&cur));
                    for target in self.collect_action_targets(base, c, &cur_state, seed_s1)? {
                        if emitted.insert(&target)? {
                            results.push(target);
                        }
                    }
                    for mid in self.collect_action_targets(step, c, &cur_state, None)? {
                        if visited.count >= MAX_CLOSURE_STATES {
                            return fail(format!(
                                "Action transitive closure exceeded limit of {MAX_CLOSURE_STATES} intermediate states."
                            ));
                        }
                        if visited.insert(&mid)? {
                            queue.push_back(mid);
                        }
                    }
                }
            }
            ClosureKind::RightLinear { base, step } => {
                let mut visited = StateSet::new();
                let mut queue = VecDeque::new();
                for initial in self.collect_action_targets(base, c, s0, None)? {
                    if visited.insert(&initial)? {
                        queue.push_back(initial);
                    }
                }
                while let Some(cur) = queue.pop_front() {
                    if matches_seed(&cur, seed_s1)? && emitted.insert(&cur)? {
                        results.push(Arc::clone(&cur));
                    }
                    let cur_state = State::Mut(cur);
                    for next in self.collect_action_targets(step, c, &cur_state, None)? {
                        if visited.count >= MAX_CLOSURE_STATES {
                            return fail(format!(
                                "Action transitive closure exceeded limit of {MAX_CLOSURE_STATES} intermediate states."
                            ));
                        }
                        if visited.insert(&next)? {
                            queue.push_back(next);
                        }
                    }
                }
            }
        }
        Ok(results)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn next_cdot(
        &self,
        action: &Action,
        pred: Nid,
        acts: &NextActs<'_>,
        c: &Context,
        s0: &State,
        s1: &mut State,
        nss: &mut dyn NextStateFunctor,
    ) -> VResult<()> {
        if !self.ext_mode() {
            return fail(CLASSIC_CDOT_ERROR);
        }
        let args = &self.sema.op_appl(pred).operands;
        if args.len() != 2 {
            return fail(CLASSIC_CDOT_ERROR);
        }
        let seed_s1 = s1.as_mut_arc().clone();
        let mids = self.collect_action_targets(args[0], c, s0, None)?;
        let mut seen = StateSet::new();
        for mid in mids {
            let mid_state = State::Mut(mid);
            for target in self.collect_action_targets(args[1], c, &mid_state, Some(&seed_s1))? {
                if seen.insert(&target)? {
                    let mut target_state = State::Mut(target);
                    self.get_next_states_acts(action, acts, s0, &mut target_state, nss)?;
                }
            }
        }
        Ok(())
    }

    pub(super) fn eval_cdot(
        &self,
        expr: Nid,
        c: &Context,
        s0: &State,
        s1: Option<&State>,
        _control: i32,
    ) -> VResult<Value> {
        if !self.ext_mode() {
            return fail(CLASSIC_CDOT_ERROR);
        }
        let args = &self.sema.op_appl(expr).operands;
        if args.len() != 2 {
            return fail(CLASSIC_CDOT_ERROR);
        }
        let target = self.require_state(s1);
        let seed = target_to_mut(target);
        let mids = self.collect_action_targets(args[0], c, s0, None)?;
        for mid in mids {
            let mid_state = State::Mut(mid);
            let finals = self.collect_action_targets(args[1], c, &mid_state, Some(&seed))?;
            for final_state in finals {
                if state_matches_target(&final_state, target)? {
                    return Ok(Value::Bool(true));
                }
            }
        }
        Ok(Value::Bool(false))
    }

    pub(super) fn enabled_cdot(
        &self,
        pred: Nid,
        acts: EnabledActs<'_>,
        c: &Context,
        s0: &State,
        s1: &StateFun,
    ) -> VResult<Option<StateFun>> {
        if !self.ext_mode() {
            return fail(CLASSIC_CDOT_ERROR);
        }
        let args = &self.sema.op_appl(pred).operands;
        if args.len() != 2 {
            return fail(CLASSIC_CDOT_ERROR);
        }
        let seed = state_fun_to_mut(s1);
        let mids = self.collect_action_targets(args[0], c, s0, None)?;
        let mut seen = StateSet::new();
        for mid in mids {
            let mid_state = State::Mut(mid);
            for target in self.collect_action_targets(args[1], c, &mid_state, Some(&seed))? {
                if !seen.insert(&target)? {
                    continue;
                }
                let t_fun = state_mut_to_fun(self, &target);
                if let Some(found) = self.enabled_acts(acts, s0, &t_fun)? {
                    return Ok(Some(found));
                }
            }
        }
        Ok(None)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn try_next_closure(
        &self,
        action: &Action,
        def: Nid,
        args: &[Nid],
        acts: &NextActs<'_>,
        c: &Context,
        s0: &State,
        s1: &mut State,
        nss: &mut dyn NextStateFunctor,
    ) -> VResult<bool> {
        let Some(kind) = self.detect_transitive_closure(def, args) else {
            return Ok(false);
        };
        let c1 = self.get_op_context(def, args, c, true);
        let seed = s1.as_mut_arc().clone();
        for target in self.collect_closure_targets(kind, &c1, s0, Some(&seed))? {
            let mut target_state = State::Mut(target);
            self.get_next_states_acts(action, acts, s0, &mut target_state, nss)?;
        }
        Ok(true)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn try_enabled_closure(
        &self,
        def: Nid,
        args: &[Nid],
        acts: EnabledActs<'_>,
        c: &Context,
        s0: &State,
        s1: &StateFun,
    ) -> VResult<Option<Option<StateFun>>> {
        let Some(kind) = self.detect_transitive_closure(def, args) else {
            return Ok(None);
        };
        let c1 = self.get_op_context(def, args, c, true);
        let seed = state_fun_to_mut(s1);
        for target in self.collect_closure_targets(kind, &c1, s0, Some(&seed))? {
            let t_fun = state_mut_to_fun(self, &target);
            if let Some(found) = self.enabled_acts(acts, s0, &t_fun)? {
                return Ok(Some(Some(found)));
            }
        }
        Ok(Some(None))
    }

    pub(super) fn try_eval_closure(
        &self,
        def: Nid,
        args: &[Nid],
        c: &Context,
        s0: &State,
        s1: Option<&State>,
        control: i32,
    ) -> VResult<Option<Value>> {
        if s1.is_none() || eval_control::is_enabled(control) {
            return Ok(None);
        }
        let Some(kind) = self.detect_transitive_closure(def, args) else {
            return Ok(None);
        };
        let c1 = self.get_op_context(def, args, c, true);
        let target = s1.expect("checked");
        let seed = target_to_mut(target);
        for cand in self.collect_closure_targets(kind, &c1, s0, Some(&seed))? {
            if state_matches_target(&cand, target)? {
                return Ok(Some(Value::Bool(true)));
            }
        }
        Ok(Some(Value::Bool(false)))
    }
}

fn target_to_mut(target: &State) -> StateMut {
    match target {
        State::Mut(m) => m.copy(),
        State::Fun(f) => state_fun_to_mut(f),
    }
}

fn matches_seed(cand: &StateMut, seed: Option<&StateMut>) -> VResult<bool> {
    let Some(seed) = seed else {
        return Ok(true);
    };
    cand.with_values(|ca| {
        seed.with_values(|sa| {
            for (cv, sv) in ca.iter().zip(sa.iter()) {
                if let Some(expected) = sv {
                    let Some(actual) = cv else {
                        return Ok(false);
                    };
                    if !actual.equals(expected)? {
                        return Ok(false);
                    }
                }
            }
            Ok(true)
        })
    })
}

trait ObjIsNode {
    fn is_node(&self, nid: Nid) -> bool;
}

impl ObjIsNode for Obj {
    fn is_node(&self, nid: Nid) -> bool {
        matches!(self, Obj::Node(n) if *n == nid)
    }
}
