use std::cell::RefCell;
use std::sync::Arc;

use tla_sema::ast::{
    CONSTANT_DECL_KIND, FORMAL_PARAM_KIND, OP_APPL_KIND, USER_DEFINED_OP_KIND, VARIABLE_DECL_KIND,
};
use tla_sema::graph::{Data, Nid};
use tla_value::error::VResult;
use tla_value::Value;

use crate::context::Context;
use crate::obj::Obj;
use crate::opcode::*;
use crate::state::State;

use super::quant_cache::{
    eval_one_int_range, eval_one_lazy_with_cache, eval_one_slice, eval_three_int_range,
    eval_three_lazy_with_cache, eval_three_slice, eval_two_int_range, eval_two_lazy_with_cache,
    eval_two_slice, is_pure_lazy_set, LazyCacheVec,
};
use super::ToolInner;

const MAX_CACHE_ENTRIES: usize = 16;

enum CachedDomain {
    Impure,
    Interval(i32, i32),
    Frozen(Arc<[Value]>),
    Lazy(Option<LazyCacheVec>),
}

struct CacheEntry {
    op_def: Nid,
    dep_mask: u64,
    deps: Box<[Nid]>,
    domain: CachedDomain,
}

pub(crate) struct PredCacheFrame {
    s0_ptr: usize,
    s1_ptr: usize,
    control: i32,
    entries: Vec<CacheEntry>,
}

impl PredCacheFrame {
    pub(crate) fn new() -> Self {
        Self {
            s0_ptr: 0,
            s1_ptr: 0,
            control: 0,
            entries: Vec::new(),
        }
    }

    pub(crate) fn clear(&mut self) {
        self.entries.clear();
    }
}

thread_local! {
    static CACHE_STACK: RefCell<Vec<PredCacheFrame>> = const { RefCell::new(Vec::new()) };
}

pub(crate) struct PredCacheGuard<'a> {
    slot: &'a mut Option<PredCacheFrame>,
    active: bool,
}

impl<'a> PredCacheGuard<'a> {
    pub(crate) fn activate(
        slot: &'a mut Option<PredCacheFrame>,
        s0: &State,
        s1: Option<&State>,
        control: i32,
    ) -> Self {
        if let Some(mut frame) = slot.take() {
            frame.s0_ptr = s0 as *const State as usize;
            frame.s1_ptr = s1.map_or(0, |s| s as *const State as usize);
            frame.control = control;
            CACHE_STACK.with(|cell| cell.borrow_mut().push(frame));
            return Self { slot, active: true };
        }
        Self {
            slot,
            active: false,
        }
    }
}

impl Drop for PredCacheGuard<'_> {
    fn drop(&mut self) {
        if self.active {
            let popped = CACHE_STACK.with(|cell| cell.borrow_mut().pop());
            *self.slot = popped;
        }
    }
}

enum LookupState {
    NoFrame,
    Impure,
    Interval(i32, i32),
    Frozen(Arc<[Value]>),
    TakenLazy(u64, Box<[Nid]>, LazyCacheVec),
    Busy,
    Miss,
}

fn with_matching_frame<R>(
    s0: &State,
    s1: Option<&State>,
    control: i32,
    f: impl FnOnce(&mut PredCacheFrame) -> R,
) -> Option<R> {
    let s0_ptr = s0 as *const State as usize;
    let s1_ptr = s1.map_or(0, |s| s as *const State as usize);
    CACHE_STACK.with(|cell| {
        let mut stack = cell.borrow_mut();
        let frame = stack.last_mut()?;
        if frame.s0_ptr != s0_ptr || frame.s1_ptr != s1_ptr || frame.control != control {
            return None;
        }
        Some(f(frame))
    })
}

fn lookup_frame(
    op_def: Nid,
    c: &Context,
    s0: &State,
    s1: Option<&State>,
    control: i32,
) -> LookupState {
    with_matching_frame(s0, s1, control, |frame| {
        for entry in &mut frame.entries {
            if entry.op_def == op_def {
                if matches!(entry.domain, CachedDomain::Impure) {
                    return LookupState::Impure;
                }
                if c.binds_any(entry.dep_mask, &entry.deps) {
                    return LookupState::Busy;
                }
                return match &mut entry.domain {
                    CachedDomain::Impure => LookupState::Impure,
                    CachedDomain::Interval(lo, hi) => LookupState::Interval(*lo, *hi),
                    CachedDomain::Frozen(arc) => LookupState::Frozen(Arc::clone(arc)),
                    CachedDomain::Lazy(slot) => match slot.take() {
                        Some(cache) => {
                            LookupState::TakenLazy(entry.dep_mask, entry.deps.clone(), cache)
                        }
                        None => LookupState::Busy,
                    },
                };
            }
        }
        if frame.entries.len() >= MAX_CACHE_ENTRIES {
            return LookupState::Impure;
        }
        LookupState::Miss
    })
    .unwrap_or(LookupState::NoFrame)
}

fn remove_entry(op_def: Nid, s0: &State, s1: Option<&State>, control: i32) {
    with_matching_frame(s0, s1, control, |frame| {
        if let Some(pos) = frame.entries.iter().position(|e| e.op_def == op_def) {
            frame.entries.swap_remove(pos);
        }
    });
}

fn store_entry(
    op_def: Nid,
    dep_mask: u64,
    deps: Box<[Nid]>,
    s0: &State,
    s1: Option<&State>,
    control: i32,
    domain: CachedDomain,
) {
    with_matching_frame(s0, s1, control, |frame| {
        for entry in &mut frame.entries {
            if entry.op_def == op_def {
                entry.dep_mask = dep_mask;
                entry.deps = deps;
                entry.domain = domain;
                return;
            }
        }
        if frame.entries.len() < MAX_CACHE_ENTRIES {
            frame.entries.push(CacheEntry {
                op_def,
                dep_mask,
                deps,
                domain,
            });
        }
    });
}

const PURE_OPCODES: &[i32] = &[
    OPCODE_UNION,
    OPCODE_SUBSET,
    OPCODE_SOA,
    OPCODE_SOR,
    OPCODE_SOF,
    OPCODE_SE,
    OPCODE_SETDIFF,
    OPCODE_CUP,
    OPCODE_CAP,
    OPCODE_CP,
    OPCODE_FA,
    OPCODE_DOMAIN,
    OPCODE_TUP,
    OPCODE_RC,
    OPCODE_RS,
    OPCODE_PAIR,
    OPCODE_FC,
    OPCODE_ITE,
    OPCODE_CL,
    OPCODE_DL,
    OPCODE_LAND,
    OPCODE_LOR,
    OPCODE_LNOT,
    OPCODE_IMPLIES,
    OPCODE_EQUIV,
    OPCODE_EQ,
    OPCODE_NOTEQ,
    OPCODE_IN,
    OPCODE_NOTIN,
    OPCODE_SUBSETEQ,
    OPCODE_BF,
    OPCODE_BE,
    OPCODE_BC,
    OPCODE_NOP,
];

#[derive(Default)]
struct PureDeps {
    locals: Vec<Nid>,
    deps: Vec<Nid>,
    mask: u64,
}

impl PureDeps {
    fn push_dep(&mut self, nid: Nid) {
        self.mask |= Context::nid_bit(nid);
        if !self.deps.contains(&nid) {
            self.deps.push(nid);
        }
    }

    fn walk(&mut self, tool: &ToolInner, nid: Nid, depth: u8) -> bool {
        if depth == 0 || nid.is_null() {
            return false;
        }
        match &tool.sema.node(nid).data {
            Data::Str { .. } | Data::Numeral(_) | Data::Decimal(_) => true,
            Data::OpAppl(appl) => {
                let opcode = tool.op_code_of(appl.operator);
                if opcode != 0 {
                    if !PURE_OPCODES.contains(&opcode)
                        || appl
                            .unbounded_bound_symbols
                            .as_ref()
                            .is_some_and(|v| !v.is_empty())
                        || !appl.ranges.iter().all(|&r| self.walk(tool, r, depth - 1))
                    {
                        return false;
                    }
                    let saved = self.locals.len();
                    if let Some(groups) = &appl.bounded_bound_symbols {
                        for g in groups {
                            self.locals.extend_from_slice(g);
                        }
                    }
                    let ok = appl.operands.iter().all(|&a| self.walk(tool, a, depth - 1));
                    self.locals.truncate(saved);
                    return ok;
                }
                if !appl.operands.is_empty() {
                    return false;
                }
                let op_node = appl.operator;
                match tool.sema.node(op_node).kind {
                    VARIABLE_DECL_KIND | CONSTANT_DECL_KIND => {
                        self.push_dep(op_node);
                        true
                    }
                    FORMAL_PARAM_KIND => self.locals.contains(&op_node),
                    USER_DEFINED_OP_KIND => {
                        self.push_dep(op_node);
                        let Some(info) = tool.info(op_node) else {
                            return false;
                        };
                        if let Some(Obj::Value(v)) = info.tail.as_ref() {
                            return !matches!(v, Value::Ext(_));
                        }
                        if info.tail.is_some() || info.op_body.is_null() {
                            return false;
                        }
                        matches!(
                            &tool.sema.node(op_node).data,
                            Data::OpDef(def) if def.let_in_level == 0 && !def.in_recursive
                        ) && self.walk(tool, info.op_body, depth - 1)
                    }
                    _ => false,
                }
            }
            _ => false,
        }
    }
}

fn run_slice(
    vars: &[Nid],
    elems: &[Value],
    c: &Context,
    visit: &mut impl FnMut(&Context) -> VResult<bool>,
) -> VResult<bool> {
    match vars.len() {
        1 => eval_one_slice(vars[0], elems, c, visit),
        2 => eval_two_slice(vars[0], vars[1], elems, c, visit),
        3 => eval_three_slice(vars[0], vars[1], vars[2], elems, c, visit),
        _ => unreachable!(),
    }
}

fn run_interval(
    vars: &[Nid],
    low: i32,
    high: i32,
    c: &Context,
    visit: &mut impl FnMut(&Context) -> VResult<bool>,
) -> VResult<bool> {
    match vars.len() {
        1 => eval_one_int_range(vars[0], low, high, c, visit),
        2 => eval_two_int_range(vars[0], vars[1], low, high, c, visit),
        3 => eval_three_int_range(vars[0], vars[1], vars[2], low, high, c, visit),
        _ => unreachable!(),
    }
}

fn run_and_store_lazy(
    op_def: Nid,
    dep_mask: u64,
    deps: Box<[Nid]>,
    mut cache: LazyCacheVec,
    vars: &[Nid],
    c: &Context,
    s0: &State,
    s1: Option<&State>,
    control: i32,
    visit: &mut impl FnMut(&Context) -> VResult<bool>,
) -> VResult<Option<bool>> {
    let res = match vars.len() {
        1 => eval_one_lazy_with_cache(vars[0], &mut cache, c, visit),
        2 => eval_two_lazy_with_cache(vars[0], vars[1], &mut cache, c, visit),
        3 => eval_three_lazy_with_cache(vars[0], vars[1], vars[2], &mut cache, c, visit),
        _ => unreachable!(),
    };
    match res {
        Ok(hit) => {
            let domain = if cache.is_done() {
                CachedDomain::Frozen(Arc::from(cache.into_items()))
            } else {
                CachedDomain::Lazy(Some(cache))
            };
            store_entry(op_def, dep_mask, deps, s0, s1, control, domain);
            Ok(Some(hit))
        }
        Err(err) => {
            remove_entry(op_def, s0, s1, control);
            Err(err)
        }
    }
}

fn mark_impure(op_def: Nid, s0: &State, s1: Option<&State>, control: i32) {
    store_entry(
        op_def,
        0,
        Box::new([]),
        s0,
        s1,
        control,
        CachedDomain::Impure,
    );
}

impl ToolInner {
    pub(super) fn try_eval_pred_cached_quant(
        &self,
        vars: &[Nid],
        domain_nid: Nid,
        c: &Context,
        s0: &State,
        s1: Option<&State>,
        control: i32,
        visit: &mut impl FnMut(&Context) -> VResult<bool>,
    ) -> VResult<Option<bool>> {
        if vars.is_empty()
            || vars.len() > 3
            || crate::callstack::recording_threads()
            || crate::coverage::enabled()
            || crate::tool::ir_stats::enabled()
        {
            return Ok(None);
        }
        let Some(dom_info) = self.info(domain_nid) else {
            return Ok(None);
        };
        if dom_info.kind != OP_APPL_KIND || dom_info.opcode() != 0 {
            return Ok(None);
        }
        let appl = self.sema.op_appl(domain_nid);
        if !appl.operands.is_empty() || c.may_bind(appl.operator) {
            return Ok(None);
        }
        let op_def = appl.operator;
        let Some(op_info) = self.info(op_def) else {
            return Ok(None);
        };
        if op_info.kind != USER_DEFINED_OP_KIND
            || op_info.tail.is_some()
            || op_info.op_body.is_null()
        {
            return Ok(None);
        }
        match lookup_frame(op_def, c, s0, s1, control) {
            LookupState::NoFrame | LookupState::Impure | LookupState::Busy => Ok(None),
            LookupState::Interval(lo, hi) => run_interval(vars, lo, hi, c, visit).map(Some),
            LookupState::Frozen(elems) => run_slice(vars, &elems, c, visit).map(Some),
            LookupState::TakenLazy(dep_mask, deps, cache) => run_and_store_lazy(
                op_def, dep_mask, deps, cache, vars, c, s0, s1, control, visit,
            ),
            LookupState::Miss => {
                if let Data::OpDef(def) = &self.sema.node(op_def).data {
                    if def.let_in_level != 0 || def.in_recursive {
                        mark_impure(op_def, s0, s1, control);
                        return Ok(None);
                    }
                } else {
                    mark_impure(op_def, s0, s1, control);
                    return Ok(None);
                }
                let mut pure = PureDeps::default();
                pure.push_dep(op_def);
                if !pure.walk(self, op_info.op_body, 16) {
                    mark_impure(op_def, s0, s1, control);
                    return Ok(None);
                }
                if c.binds_any(pure.mask, &pure.deps) {
                    return Ok(None);
                }
                let dep_mask = pure.mask;
                let deps = pure.deps.into_boxed_slice();
                let val = self.eval(domain_nid, c, s0, s1, control)?;
                match val {
                    Value::Interval(intv) => {
                        store_entry(
                            op_def,
                            dep_mask,
                            deps,
                            s0,
                            s1,
                            control,
                            CachedDomain::Interval(intv.low, intv.high),
                        );
                        run_interval(vars, intv.low, intv.high, c, visit).map(Some)
                    }
                    Value::Set(set) => {
                        let elems = set.normalized_elems()?;
                        let trimmed: Vec<Value> = elems
                            .iter()
                            .take_while(|v| !matches!(v, Value::Null))
                            .cloned()
                            .collect();
                        let arc: Arc<[Value]> = Arc::from(trimmed);
                        store_entry(
                            op_def,
                            dep_mask,
                            deps,
                            s0,
                            s1,
                            control,
                            CachedDomain::Frozen(Arc::clone(&arc)),
                        );
                        run_slice(vars, &arc, c, visit).map(Some)
                    }
                    bound_set => {
                        if !bound_set.is_enumerable() {
                            return tla_value::error::fail(format!(
                                "TLC encountered a non-enumerable quantifier bound\n{}.\n{}",
                                bound_set.ppr()?,
                                self.node_text(domain_nid)
                            ));
                        }
                        if !is_pure_lazy_set(&bound_set, 16) {
                            mark_impure(op_def, s0, s1, control);
                            if vars.len() == 1 {
                                let mut elems = bound_set.elements()?.expect("enumerável");
                                let mut c1 = Context::empty();
                                while let Some(elem) = elems.next_element()? {
                                    c1.rebind_top(vars[0], Obj::Value(elem), c);
                                    if visit(&c1)? {
                                        return Ok(Some(true));
                                    }
                                }
                                return Ok(Some(false));
                            }
                            return self.eval_multi_slots_single_bound(
                                vars, domain_nid, bound_set, c, visit,
                            );
                        }
                        let cache = LazyCacheVec::new(bound_set)?;
                        run_and_store_lazy(
                            op_def, dep_mask, deps, cache, vars, c, s0, s1, control, visit,
                        )
                    }
                }
            }
        }
    }
}
