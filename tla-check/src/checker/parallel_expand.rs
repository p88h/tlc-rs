use std::sync::atomic::Ordering;
use std::sync::Arc;

use tla_eval::action::Action;
use tla_eval::state::{State, StateMut};
use tla_eval::tool::NextStateFunctor;
use tla_msg::ec;
use tla_value::error::{catch_throwable, Thrown, VResult, ValueError};

use crate::store::OutDegree;

mod flat;

pub(super) use flat::{FlatCounters, FlatShared, FlatWorker};

use super::fault::{self, Fault};
use super::liveness::{EvalPlan, EvalScratch, PreparedLiveStep};
use super::pool::Shared;
use super::thrown;
use super::Entry;

pub(super) type LiveExpandCtx<'a> = (&'a EvalPlan, &'a mut EvalScratch, &'a mut usize);

#[derive(Clone, Copy)]
pub(super) struct Checks<'a> {
    pub invariants: &'a [(Action, String)],
    pub implied_actions: &'a [(Action, String)],
}

pub(super) fn expand(
    shared: &Shared,
    tool: &tla_eval::tool::Tool,
    checks: Checks<'_>,
    entry: Entry,
    local: &mut OutDegree,
    mut flat: Option<&mut FlatWorker>,
    live_ctx: Option<LiveExpandCtx<'_>>,
) -> (
    Vec<Entry>,
    usize,
    bool,
    Option<Entry>,
    Option<PreparedLiveStep>,
) {
    let Checks {
        invariants,
        implied_actions,
    } = checks;
    tla_eval::modules::set_current_state(Some((
        Arc::as_ptr(&entry.state) as usize,
        entry.fingerprint,
        entry.level,
    )));
    let state = State::Mut(Arc::clone(&entry.state));
    let collect_live = live_ctx.is_some();
    let mut adapter = Adapter {
        shared,
        tool,
        invariants,
        implied_actions,
        current: entry.clone(),
        unseen: 0,
        added: 0,
        failed: false,
        drop_last_pending: false,
        stage: EvalStage::Next,
        last_succ: None,
        pending: Vec::new(),
        collect_live,
        live_successors: Vec::new(),
    };
    let flat_count = flat
        .as_deref_mut()
        .and_then(|worker| worker.prepare(&entry));
    let outcome = match (flat, flat_count) {
        (Some(worker), Some(count)) => {
            catch_throwable(|| flat::successors(worker, &mut adapter, count))
        }
        _ => catch_throwable(|| tool.get_next_states(&mut adapter, &state)),
    };
    let added = adapter.added;
    let unseen = adapter.unseen;
    let failed = adapter.failed;
    let mut drop_last_pending = adapter.drop_last_pending;
    let stage = adapter.stage;
    let last_succ = adapter.last_succ.take();
    let pending = std::mem::take(&mut adapter.pending);
    let mut live_successors = std::mem::take(&mut adapter.live_successors);
    drop(adapter);
    let mut prepared_live = None;
    let aborted = match outcome {
        Ok(()) => {
            local.add_sample(unseen);
            if shared.check_deadlock && added == 0 {
                shared.fail(Fault::Violation {
                    current: entry,
                    successor: None,
                    code: ec::TLC_DEADLOCK_REACHED,
                    parameter: None,
                });
            } else if let Some((plan, scratch, multiplier)) = live_ctx {
                if !shared.stop.load(Ordering::Acquire) {
                    live_successors.push((Arc::clone(&entry.state), entry.fingerprint));
                    match plan.prepare_step(
                        tool,
                        &state,
                        entry.fingerprint,
                        &live_successors,
                        multiplier,
                        scratch,
                    ) {
                        Ok(step) => prepared_live = Some(step),
                        Err(err) => {
                            let thrown = Thrown::Error(err);
                            if thrown::is_limit(&thrown) {
                                shared.fail(Fault::Limit);
                            } else if let Thrown::Error(err) = thrown {
                                shared.fail(Fault::LiveEval(err));
                            }
                        }
                    }
                }
            }
            None
        }
        Err(error) => {
            if !failed {
                match stage {
                    EvalStage::Invariant(idx, drop_on_err) => {
                        if drop_on_err {
                            drop_last_pending = true;
                        }
                        record_check_error(
                            shared,
                            &entry,
                            last_succ,
                            ec::TLC_INVARIANT_EVALUATION_FAILED,
                            &invariants[idx].1,
                            error,
                        );
                    }
                    EvalStage::Implied(idx, drop_on_err) => {
                        if drop_on_err {
                            drop_last_pending = true;
                        }
                        record_check_error(
                            shared,
                            &entry,
                            last_succ,
                            ec::TLC_ACTION_PROPERTY_EVALUATION_FAILED,
                            &implied_actions[idx].1,
                            error,
                        );
                    }
                    EvalStage::Next => fault::record_thrown(shared, &entry, error),
                }
            }
            Some(entry)
        }
    };
    (pending, added, drop_last_pending, aborted, prepared_live)
}

#[cold]
fn record_check_error(
    shared: &Shared,
    current: &Entry,
    last_succ: Option<State>,
    code: i32,
    name: &str,
    error: Thrown,
) {
    if thrown::is_limit(&error) {
        shared.fail(Fault::Limit);
        return;
    }
    let successor = match last_succ {
        Some(State::Mut(s)) => s,
        _ => Arc::new(StateMut::empty()),
    };
    shared.fail(Fault::EvalFailed {
        current: current.clone(),
        successor,
        code,
        name: name.to_string(),
        error,
    });
}

#[derive(Clone, Copy)]
enum EvalStage {
    Next,
    Invariant(usize, bool),
    Implied(usize, bool),
}

struct Adapter<'a> {
    shared: &'a Shared,
    tool: &'a tla_eval::tool::Tool,
    invariants: &'a [(Action, String)],
    implied_actions: &'a [(Action, String)],
    current: Entry,
    unseen: usize,
    added: usize,
    failed: bool,
    drop_last_pending: bool,
    stage: EvalStage,
    last_succ: Option<State>,
    pending: Vec<Entry>,
    collect_live: bool,
    live_successors: Vec<(Arc<StateMut>, u64)>,
}

impl NextStateFunctor for Adapter<'_> {
    fn add_next(
        &mut self,
        current: &State,
        action: &Action,
        successor: Arc<StateMut>,
    ) -> VResult<()> {
        self.added += 1;
        self.stage = EvalStage::Next;
        let res = self.process(current, action, successor);
        self.settle(res)
    }
}

impl Adapter<'_> {
    fn settle(&mut self, res: VResult<()>) -> VResult<()> {
        self.stage = EvalStage::Next;
        match res {
            Ok(()) => Ok(()),
            Err(err) if self.failed => Err(err),
            Err(err) => {
                self.failed = true;
                fault::record_thrown(self.shared, &self.current, Thrown::Error(err));
                Err(ValueError::stop())
            }
        }
    }

    fn process(
        &mut self,
        current: &State,
        action: &Action,
        successor: Arc<StateMut>,
    ) -> VResult<()> {
        let tool = self.tool;
        self.last_succ = Some(State::Mut(successor));
        let succ_ref = self.last_succ.as_ref().expect("installed");
        if !tool.is_good_state(succ_ref) {
            let succ_arc = Arc::clone(succ_ref.as_mut_arc());
            self.failed = true;
            self.shared.fail(Fault::Incomplete {
                current: self.current.clone(),
                successor: succ_arc,
                action: action.clone(),
            });
            return Err(ValueError::stop());
        }
        let in_model = tool.is_in_model(succ_ref)? && tool.is_in_actions(current, succ_ref)?;
        let mut unseen = true;
        if in_model {
            let fingerprint = tool.state_fingerprint(succ_ref.as_mut_arc())?;
            let seen = self.shared.put(fingerprint);
            if self.collect_live {
                self.live_successors
                    .push((Arc::clone(succ_ref.as_mut_arc()), fingerprint));
            }
            if !seen {
                let next_level = self.current.level.saturating_add(1);
                if self.unseen == 0 && next_level > self.shared.max_level.load(Ordering::Relaxed) {
                    self.shared
                        .max_level
                        .fetch_max(next_level, Ordering::Relaxed);
                }
                self.unseen += 1;
                self.pending.push(Entry {
                    state: Arc::clone(succ_ref.as_mut_arc()),
                    loc: self.current.loc,
                    fingerprint,
                    level: next_level,
                });
            }
            unseen = !seen;
        }
        let pushed = in_model && unseen;
        if unseen && self.check_invariants(pushed)? {
            if pushed {
                self.drop_last_pending = true;
            }
            return Err(ValueError::stop());
        }
        if self.check_implied(current, pushed)? {
            if pushed {
                self.drop_last_pending = true;
            }
            return Err(ValueError::stop());
        }
        self.last_succ = None;
        Ok(())
    }

    fn check_invariants(&mut self, pushed: bool) -> VResult<bool> {
        let tool = self.tool;
        for (idx, (action, name)) in self.invariants.iter().enumerate() {
            self.stage = EvalStage::Invariant(idx, pushed);
            let succ_state = self.last_succ.as_ref().expect("installed");
            match tool.is_valid_in(action, succ_state) {
                Ok(true) => {}
                Ok(false) => {
                    let succ_arc = Arc::clone(succ_state.as_mut_arc());
                    self.failed = true;
                    self.shared.fail(Fault::Violation {
                        current: self.current.clone(),
                        successor: Some(succ_arc),
                        code: ec::TLC_INVARIANT_VIOLATED_BEHAVIOR,
                        parameter: Some(name.clone()),
                    });
                    return Ok(true);
                }
                Err(err) => {
                    self.failed = true;
                    if pushed {
                        self.drop_last_pending = true;
                    }
                    let thrown = Thrown::Error(err);
                    let is_lim = thrown::is_limit(&thrown);
                    record_check_error(
                        self.shared,
                        &self.current,
                        self.last_succ.take(),
                        ec::TLC_INVARIANT_EVALUATION_FAILED,
                        name,
                        thrown,
                    );
                    if is_lim {
                        return Err(ValueError::limit());
                    }
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    fn check_implied(&mut self, current_state: &State, drop_on_err: bool) -> VResult<bool> {
        let tool = self.tool;
        for (idx, (action, name)) in self.implied_actions.iter().enumerate() {
            self.stage = EvalStage::Implied(idx, drop_on_err);
            let succ_state = self.last_succ.as_ref().expect("installed");
            match tool.is_valid(action, current_state, succ_state) {
                Ok(true) => {}
                Ok(false) => {
                    let succ_arc = Arc::clone(succ_state.as_mut_arc());
                    self.failed = true;
                    self.shared.fail(Fault::Violation {
                        current: self.current.clone(),
                        successor: Some(succ_arc),
                        code: ec::TLC_ACTION_PROPERTY_VIOLATED_BEHAVIOR,
                        parameter: Some(name.clone()),
                    });
                    return Ok(true);
                }
                Err(err) => {
                    self.failed = true;
                    if drop_on_err {
                        self.drop_last_pending = true;
                    }
                    let thrown = Thrown::Error(err);
                    let is_lim = thrown::is_limit(&thrown);
                    record_check_error(
                        self.shared,
                        &self.current,
                        self.last_succ.take(),
                        ec::TLC_ACTION_PROPERTY_EVALUATION_FAILED,
                        name,
                        thrown,
                    );
                    if is_lim {
                        return Err(ValueError::limit());
                    }
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }
}
