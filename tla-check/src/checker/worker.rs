//! O laço do worker: tira o estado mais antigo da fila, gera os sucessores um a um e, a cada um, faz as checagens na ordem do jar.
//!
//! Derivado de `tlc2/tool/Worker.java` (`run`, `addElement`, `isSeenState`, `doNextCheckInvariants`, `doNextCheckImplied`) do TLA+ Tools, tag v1.7.4 (commit 5a47802b). Licença MIT do original: veja
//! NOTICE.

use std::sync::Arc;

use tla_eval::action::Action;
use tla_eval::state::{State, StateMut};
use tla_eval::tool::NextStateFunctor;
use tla_msg::{ec, sink};
use tla_value::error::{catch_throwable, Thrown, VResult};
use tla_value::ValueError;

use crate::report;

use super::entry_queue::Taken;
use super::thrown;
use super::{Checker, Entry};

/// De onde veio a interrupção que o `addElement` deixou escapar.
pub(super) enum Cause {
    /// O erro já foi impresso e guardado (violação, estado incompleto, falha de avaliação de
    /// invariante): a `InvariantViolatedException` do jar.
    Handled,
    /// Uma exceção que `addElement` embrulhou num `RuntimeException` sem tratá-la.
    Unexpected(Thrown),
    /// A parada por um limite de execução (card 019): não é erro da especificação.
    Limit,
}

impl Checker {
    /// A busca roda no worker: o sorteio dele recomeça a cada estado expandido, da impressão
    /// digital do estado; a thread principal, que gera os estados iniciais, tem o seu. Com mais de
    /// uma thread no conjunto (CD-TLARS-091) o caminho é o de `parallel.rs`; com uma, este laço, que
    /// continua byte a byte igual ao v0.1.17.
    pub(crate) fn search(&mut self) {
        if self.parallelizable() {
            self.search_parallel();
            return;
        }
        tla_eval::modules::set_random_worker(true);
        self.search_loop();
        tla_eval::modules::set_random_worker(false);
    }

    /// A busca em paralelo cobre a busca em largura sem liveness, sem escrita de estados e sem
    /// ponto de checagem: esses caminhos têm ordem própria no jar e continuam no laço de um thread.
    pub(super) fn parallelizable(&self) -> bool {
        // O pedido explícito é o que liga as threads: sem `-workers N` (N > 1) a saída tem de ser a
        // do jar com um worker, byte a byte, e os casos dirigidos da linha de comando contam com
        // isso. O conjunto resolvido (CD-TLARS-092) diz quantas threads esse pedido custa.
        self.pool > 1
            && (self.workers > 1 || self.pool_explicit)
            && self.dump.is_none()
            && self.mermaid_dump.is_none()
            && self.checkpoint.is_none()
            && self.recover.is_none()
            && self.dfid.is_none()
            && !self.continuation
            && !tla_msg::sink::has_user_output()
            && !self
                .flat
                .as_ref()
                .is_some_and(|plan| plan.engine.prefers_level())
    }

    fn search_loop(&mut self) {
        let tool = Arc::clone(&self.tool);
        let mut progress =
            super::summary::ProgressTracker::new(self.total_generated(), self.fps.len() as u64);
        let mut step_ticks = 0u32;
        let mut prev_state: Option<Arc<StateMut>> = None;
        loop {
            if tla_msg::limits::stopped() {
                self.stopped_by_limit = true;
                self.done = true;
                return;
            }
            if tla_msg::telemetry::state().pause_requested() {
                tla_msg::limits::state().trip(
                    tla_msg::limits::Kind::Pause,
                    0,
                    self.search_started.elapsed().as_secs(),
                );
                self.stopped_by_limit = true;
                self.done = true;
                return;
            }
            step_ticks = step_ticks.wrapping_add(1);
            if step_ticks.is_multiple_of(512) {
                progress.maybe_report(
                    self.depth_for_reporting(),
                    self.total_generated(),
                    self.fps.len() as u64,
                    self.queue.len() as u64,
                );
            }
            self.maybe_checkpoint();
            if self
                .flat
                .as_ref()
                .is_some_and(|plan| plan.engine.prefers_level())
            {
                let mut handled = false;
                let mut outcome: Result<(), Thrown> = Ok(());
                let dummy = Arc::clone(&self.flat.as_ref().expect("flat plan").dummy);
                let (cause, mut failed_entry) = {
                    let mut adapter = NextAdapter {
                        checker: &mut *self,
                        current: Entry {
                            state: Arc::clone(&dummy),
                            loc: 0,
                            fingerprint: 0,
                            level: 0,
                        },
                        cause: None,
                        successors: Vec::new(),
                    };
                    match catch_throwable(|| adapter.flat_level_batch()) {
                        Ok(true) => handled = true,
                        Ok(false) => {}
                        Err(error) => {
                            handled = true;
                            outcome = Err(error);
                        }
                    }
                    (adapter.cause.take(), adapter.current.clone())
                };
                if handled {
                    if let Err(error) = outcome {
                        self.materialize(&mut failed_entry);
                        let _ = self.worker_failed(&failed_entry, cause, error);
                    }
                    if self.done || tla_eval::modules::stop_requested() || self.queue.is_empty() {
                        self.done = true;
                        return;
                    }
                    progress.maybe_report(
                        self.depth_for_reporting(),
                        self.total_generated(),
                        self.fps.len() as u64,
                        self.queue.len() as u64,
                    );
                    continue;
                }
            }
            let taken = match self.flat.as_mut() {
                Some(plan) => self.queue.dequeue_row(&mut plan.row),
                None => self.queue.dequeue().map(Taken::State),
            };
            let Some(taken) = taken else {
                self.done = true;
                return;
            };
            let (mut current, state_id) = match taken {
                Taken::State(entry) => {
                    if let Some(plan) = self.flat.as_mut() {
                        plan.row_live = false;
                    }
                    let id = tla_eval::modules::StateId::from_state(&entry.state);
                    (entry, id)
                }
                Taken::Row {
                    loc,
                    fingerprint,
                    level,
                } => {
                    let plan = self.flat.as_mut().expect("a flat row needs the plan");
                    plan.row_live = true;
                    (
                        Entry {
                            state: Arc::clone(&plan.dummy),
                            loc,
                            fingerprint,
                            level,
                        },
                        tla_eval::modules::StateId::from_flat(
                            super::flat_plan::next_flat_state_id(),
                        ),
                    )
                }
            };
            let fingerprint = self.trace.record(current.loc).fingerprint;
            let level = self.trace.level(current.loc);
            tla_eval::modules::set_current_state(Some((state_id, fingerprint, level)));
            self.publish();
            let before = self.generated;
            let mut handled = false;
            let mut outcome: Result<(), Thrown> = Ok(());
            let (mut cause, flat_successors) = {
                let mut adapter = NextAdapter {
                    checker: &mut *self,
                    current: current.clone(),
                    cause: None,
                    successors: Vec::new(),
                };
                match catch_throwable(|| adapter.flat_step()) {
                    Ok(true) => handled = true,
                    Ok(false) => {}
                    Err(error) => {
                        handled = true;
                        outcome = Err(error);
                    }
                }
                (adapter.cause.take(), adapter.successors)
            };
            let deadlocked = self.check_deadlock && before == self.generated;
            if !handled || outcome.is_err() || deadlocked || self.liveness.is_some() {
                self.materialize(&mut current);
            }
            let _ = prev_state.replace(Arc::clone(&current.state));
            let state = State::Mut(Arc::clone(&current.state));
            let successors = if handled {
                flat_successors
            } else {
                let mut adapter = NextAdapter {
                    checker: &mut *self,
                    current: current.clone(),
                    cause: None,
                    successors: Vec::new(),
                };
                outcome = catch_throwable(|| tool.get_next_states(&mut adapter, &state));
                cause = adapter.cause.take();
                adapter.successors
            };
            let sampled = match outcome {
                Ok(()) => true,
                Err(error) => self.worker_failed(&current, cause, error),
            };
            if self.check_deadlock && before == self.generated {
                // Um deadlock é um estado sem sucessor algum, visto ou não, dentro do modelo ou não.
                if let Err(error) =
                    self.do_next_set_err(&current, None, ec::TLC_DEADLOCK_REACHED, None)
                {
                    panic!(
                        "o traço do deadlock não pôde ser refeito: {}",
                        error.message
                    );
                }
            }
            // `outDegree.addSample(unseenSuccessorStates)`: só onde o jar chega a ele, e não
            if sampled {
                self.outdegree.add_sample(self.unseen_successors);
                self.unseen_successors = 0;
            }
            if self.done {
                return;
            }
            // `doNextCheckLiveness`: uma aresta por sucessor no modelo, mais o stuttering. Só no
            // caminho que o jar também percorre: parada, limite e exceção inesperada saem antes.
            if sampled {
                if let Some(liveness) = self.liveness.as_mut() {
                    // `Worker.doNextCheckLiveness`: o passo de stuttering entra no fim do
                    // conjunto; o `SetOfStates` descarta o duplicado comparando valores.
                    let mut next = successors;
                    next.push((Arc::clone(&current.state), fingerprint));
                    if let Err(error) = liveness.add_next_state(&tool, &state, fingerprint, &next) {
                        self.error_code = report::escaped(&error);
                        self.done = true;
                        return;
                    }
                }
            }
            // `doPeriodicWork`: a checagem periódica do liveness, quando o grafo cresceu 10% desde
            // a última e o liveness ainda não consumiu 20% do runtime.
            let started = self.search_started;
            let periodic_started = self.periodic_started;
            // `doLiveness()`: com `-lncheck final` o jar não faz a checagem periódica.
            let periodic = match self.liveness.as_mut() {
                Some(liveness) if self.lncheck == crate::run::LnCheck::Default => {
                    liveness.maybe_check(&tool, started, periodic_started, 1)
                }
                _ => Ok(None),
            };
            match periodic {
                Ok(Some((found, elapsed))) => {
                    if let Err(error) = self.emit_liveness(found, elapsed) {
                        self.liveness_failed(&error);
                    }
                    self.done = true;
                    return;
                }
                Ok(None) => {}
                Err(error) => {
                    self.late_failed(&error);
                    return;
                }
            }
            // `TLCSet("exit", TRUE)`: a fila está encerrada, e o worker termina ao voltar a ela.
            if tla_eval::modules::stop_requested() {
                self.done = true;
                return;
            }
        }
    }

    /// O que `Worker.run` faz com uma exceção que saiu da geração dos sucessores. Devolve `true`
    /// quando o jar segue o laço até a amostra do grau de saída (a falha de avaliação do `Next`,
    /// que `doNextFailed` trata); a parada e a exceção inesperada saem do laço antes dela.
    fn worker_failed(&mut self, current: &Entry, cause: Option<Cause>, error: Thrown) -> bool {
        if thrown::is_limit(&error) || matches!(cause, Some(Cause::Limit)) {
            self.stopped_by_limit = true;
            self.done = true;
            return false;
        }
        if thrown::is_stop(&error) {
            // `InvariantViolatedException` ou o embrulho de uma exceção de `addElement`.
            if let Some(Cause::Unexpected(inner)) = cause {
                self.unexpected_failure(current, &inner, true);
            }
            return false;
        }
        if thrown::is_eval_or_runtime(&error) {
            if let Err(second) = self.do_next_failed(current, &error) {
                panic!("o traço da falha não pôde ser refeito: {}", second.message);
            }
            return true;
        }
        self.unexpected_failure(current, &error, false);
        false
    }
}

/// `Worker` como quem recebe cada sucessor (`INextStateFunctor`).
pub(super) struct NextAdapter<'a> {
    pub(super) checker: &'a mut Checker,
    pub(super) current: Entry,

    /// Os sucessores no modelo, na ordem de geração, com a impressão digital de cada um.
    pub(super) successors: Vec<(Arc<StateMut>, u64)>,
    pub(super) cause: Option<Cause>,
}

impl NextStateFunctor for NextAdapter<'_> {
    /// `Worker.addElement(curState, action, succState)`: qualquer exceção sai embrulhada.
    fn add_next(
        &mut self,
        current: &State,
        action: &Action,
        successor: Arc<StateMut>,
    ) -> VResult<()> {
        self.checker.generated += 1;
        self.guard(|this| this.process(current, action, &successor))
    }
}

impl NextAdapter<'_> {
    pub(super) fn guard(&mut self, run: impl FnOnce(&mut Self) -> VResult<()>) -> VResult<()> {
        match catch_throwable(|| run(self)) {
            Ok(()) => Ok(()),
            Err(error) => {
                self.cause = Some(if thrown::is_limit(&error) {
                    Cause::Limit
                } else if thrown::is_stop(&error) {
                    Cause::Handled
                } else {
                    Cause::Unexpected(error)
                });
                Err(ValueError::stop())
            }
        }
    }
}

impl NextAdapter<'_> {
    /// O corpo do `try` de `addElement`. `Err(stop)` é a `InvariantViolatedException`.
    fn process(
        &mut self,
        current: &State,
        action: &Action,
        successor: &Arc<StateMut>,
    ) -> VResult<()> {
        let tool = Arc::clone(&self.checker.tool);
        let entry = self.current.clone();
        let succ_state = State::Mut(Arc::clone(successor));
        if !tool.is_good_state(&succ_state) {
            self.checker
                .do_next_set_err_incomplete(&entry, successor, action)?;
            return Err(ValueError::stop());
        }
        let in_model =
            tool.is_in_model(&succ_state)? && tool.is_in_actions(current, &succ_state)?;
        let mut unseen = true;
        let mut location = None;
        if in_model {
            let fingerprint = tool.state_fingerprint(successor)?;
            let seen = self.checker.fps.put(fingerprint);
            if let Some(writer) = self.checker.dump.as_mut() {
                let current_fp = self.checker.trace.record(entry.loc).fingerprint;
                let level = self.checker.trace.level(entry.loc) as i32;
                let text = tool.state_text_using(successor, self.checker.use_view)?;
                let name = tla_intern::text_of(action.name)
                    .unwrap_or_default()
                    .to_string();
                writer.successor(current_fp, fingerprint, &text, !seen, level, Some(&name));
            }
            if let Some(mmd) = self.checker.mermaid_dump.as_ref() {
                let current_fp = self.checker.trace.record(entry.loc).fingerprint;
                let text = if !seen && mmd.needs_state_text(fingerprint) {
                    tool.state_text_using(successor, self.checker.use_view)?
                } else {
                    String::new()
                };
                let name = tla_intern::text_of(action.name);
                mmd.record_transition(
                    current_fp,
                    fingerprint,
                    !seen,
                    &text,
                    name.as_deref().unwrap_or("Action"),
                );
            }
            // `isSeenState`: o sucessor entra no conjunto do liveness, visto ou não.
            if self.checker.liveness.is_some() {
                self.successors.push((Arc::clone(successor), fingerprint));
            }
            if !seen {
                // `Worker.isSeenState:391`: o estado novo conta na raiz da ação (CD-TLARS-049).
                tla_eval::coverage::secondary(action.pred);
                location = Some(self.checker.trace.write_successor(entry.loc, fingerprint));
                // `Worker.writeState`: o maior nível que esta execução escreveu.
                let level = self
                    .checker
                    .trace
                    .level(location.expect("a posição escrita"));
                self.checker.run_max_level = self.checker.run_max_level.max(level);
                // `writeState` conta o sucessor novo para o grau de saída.
                self.checker.unseen_successors += 1;
            }
            self.checker.publish();
            unseen = !seen;
        }
        if unseen && self.check_invariants(&entry, successor, &succ_state)? {
            return Err(ValueError::stop());
        }
        if self.check_implied(&entry, successor, current, &succ_state)? {
            return Err(ValueError::stop());
        }
        if let Some(loc) = location {
            let record = self.checker.trace.record(loc);
            self.checker.queue.enqueue(Entry {
                state: Arc::clone(successor),
                loc,
                fingerprint: record.fingerprint,
                level: record.level,
            });
            self.checker.publish();
        }
        Ok(())
    }

    /// `doNextCheckInvariants`: `true` se alguma invariante falhou ou não pôde ser avaliada.
    pub(super) fn check_invariants(
        &mut self,
        current: &Entry,
        successor: &Arc<StateMut>,
        succ_state: &State,
    ) -> VResult<bool> {
        let tool = Arc::clone(&self.checker.tool);
        let invariants = Arc::clone(&self.checker.invariants);
        for (action, name) in invariants.iter() {
            match catch_throwable(|| tool.is_valid_in(action, succ_state)) {
                Ok(true) => {}
                Ok(false) => {
                    if self.checker.continuation {
                        sink::print_error(
                            ec::TLC_INVARIANT_VIOLATED_BEHAVIOR,
                            std::slice::from_ref(name),
                        );
                        self.checker.print_trace(current, Some(successor))?;
                        return Ok(false);
                    }
                    self.checker.do_next_set_err(
                        current,
                        Some(successor),
                        ec::TLC_INVARIANT_VIOLATED_BEHAVIOR,
                        Some(name),
                    )?;
                    return Ok(true);
                }
                Err(error) if thrown::is_limit(&error) => return Err(ValueError::limit()),
                Err(error) => {
                    self.checker.do_next_eval_failed(
                        current,
                        successor,
                        ec::TLC_INVARIANT_EVALUATION_FAILED,
                        name,
                        &error,
                    )?;
                    return Err(ValueError::stop());
                }
            }
        }
        Ok(false)
    }

    /// `doNextCheckImplied`: `true` se alguma propriedade de ação falhou ou não pôde ser avaliada.
    fn check_implied(
        &mut self,
        current: &Entry,
        successor: &Arc<StateMut>,
        current_state: &State,
        succ_state: &State,
    ) -> VResult<bool> {
        let tool = Arc::clone(&self.checker.tool);
        let implied = Arc::clone(&self.checker.implied_actions);
        for (action, name) in implied.iter() {
            match catch_throwable(|| tool.is_valid(action, current_state, succ_state)) {
                Ok(true) => {}
                Ok(false) => {
                    if self.checker.continuation {
                        sink::print_error(
                            ec::TLC_ACTION_PROPERTY_VIOLATED_BEHAVIOR,
                            std::slice::from_ref(name),
                        );
                        self.checker.print_trace(current, Some(successor))?;
                        return Ok(false);
                    }
                    self.checker.do_next_set_err(
                        current,
                        Some(successor),
                        ec::TLC_ACTION_PROPERTY_VIOLATED_BEHAVIOR,
                        Some(name),
                    )?;
                    return Ok(true);
                }
                Err(error) if thrown::is_limit(&error) => return Err(ValueError::limit()),
                Err(error) => {
                    self.checker.do_next_eval_failed(
                        current,
                        successor,
                        ec::TLC_ACTION_PROPERTY_EVALUATION_FAILED,
                        name,
                        &error,
                    )?;
                    return Err(ValueError::stop());
                }
            }
        }
        Ok(false)
    }
}
