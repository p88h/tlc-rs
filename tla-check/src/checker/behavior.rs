//! O contraexemplo: os estados do traço refeitos pelas impressões digitais e impressos com o cabeçalho da ação que os produziu.
//!
//! Derivado de `tlc2/tool/TLCTrace.java` (`printTrace`, `getTrace`) e `ConcurrentTLCTrace.java` do TLA+ Tools, tag v1.7.4 (commit 5a47802b). Licença MIT do original: veja
//! NOTICE.

use std::sync::Arc;

use tla_eval::state::StateMut;
use tla_msg::{ec, sink};
use tla_value::error::VResult;

use super::{Checker, Entry};
use crate::replay::{self, Replayed, INITIAL_INFO};
use crate::report;

struct RandomWorkerGuard(bool);

impl RandomWorkerGuard {
    fn enter() -> Self {
        let previous = tla_eval::modules::random_worker();
        tla_eval::modules::set_random_worker(true);
        Self(previous)
    }

    fn was_worker(&self) -> bool {
        self.0
    }
}

impl Drop for RandomWorkerGuard {
    fn drop(&mut self) {
        tla_eval::modules::set_random_worker(self.0);
    }
}

impl Checker {
    /// `printTrace(s1, s2)`: o comportamento até `s1` e, se há, o sucessor `s2`.
    ///
    /// A ordem do jar importa porque refazer um estado executa a expansão de novo (e com ela as
    /// saídas da spec): os estados do prefixo se refazem todos antes da linha "The behavior up to
    /// this point is:", e `s1` e `s2` se refazem na hora de serem impressos.
    pub(crate) fn print_trace(&self, s1: &Entry, s2: Option<&Arc<StateMut>>) -> VResult<()> {
        let random_worker = RandomWorkerGuard::enter();
        let tool = &self.tool;
        // Um estado inicial não se refaz: o jar mostra o próprio `s1`.
        if self.trace.level(s1.loc) == 1 {
            sink::print_error(ec::TLC_BEHAVIOR_UP_TO_THIS_POINT, &[]);
            self.show(1, INITIAL_INFO, &s1.state)?;
            if let Some(s2) = s2 {
                if !random_worker.was_worker() {
                    tla_eval::modules::reset_random();
                }
                // Sem o estado, o jar lança `NullPointerException` ao imprimi-lo.
                let step = replay::next_equal_to(tool, s2, &s1.state, 1)?.unwrap_or_else(|| {
                    panic!(
                        "NullPointerException: o sucessor não se refez a partir do estado inicial"
                    )
                });
                self.show_diff(2, &step.info, &step.state, Some(&s1.state))?;
            }
            return Ok(());
        }
        // `getTrace(fps)` recomeça o sorteio da semente antes de refazer os estados.
        tla_eval::modules::reset_random();
        let mut prefix: Vec<Replayed> = Vec::new();
        for fingerprint in self.trace.ancestors(s1.loc) {
            let step = match prefix.last() {
                None => replay::initial_by_fingerprint(tool, fingerprint)?,
                // O estado de origem é o último do prefixo, de nível igual à posição dele.
                Some(previous) => replay::next_by_fingerprint(
                    tool,
                    fingerprint,
                    &previous.state,
                    prefix.len() as u32,
                )?,
            };
            prefix.push(recovered(step, "1"));
        }
        sink::print_error(ec::TLC_BEHAVIOR_UP_TO_THIS_POINT, &[]);
        let mut last: Option<Arc<StateMut>> = None;
        for (index, step) in prefix.iter().enumerate() {
            self.show_diff(index as u64 + 1, &step.info, &step.state, last.as_ref())?;
            last = Some(Arc::clone(&step.state));
        }
        let previous = prefix
            .last()
            .expect("um estado que não é inicial tem ao menos um ancestral");
        let mut shown = prefix.len() as u64;
        let fingerprint = tool.state_fingerprint(&s1.state)?;
        let step = recovered(
            replay::next_by_fingerprint(tool, fingerprint, &previous.state, prefix.len() as u32)?,
            "4",
        );
        shown += 1;
        self.show_diff(shown, &step.info, &step.state, last.as_ref())?;
        if let Some(s2) = s2 {
            let level = self.trace.level(s1.loc);
            let step = recovered(replay::next_equal_to(tool, s2, &s1.state, level)?, "5");
            self.show(shown + 1, &step.info, &step.state)?;
        }
        Ok(())
    }

    /// O que o jar faz quando acha o contraexemplo: o traço, o fim da checagem e o estado do erro.
    pub(crate) fn emit_liveness(
        &mut self,
        found: crate::liveness::Counterexample,
        elapsed_ms: u64,
    ) -> VResult<()> {
        self.print_liveness_counterexample(
            &found.path,
            found.cycle_start,
            found.stuttering,
            found.cycle_position,
        )?;

        report::checking_temporal_props_end(elapsed_ms);
        super::telemetry_reg::record_temporal_property_violation(&self.tool);
        self.live_counterexample = Some(found);
        self.error_code = ec::TLC_TEMPORAL_PROPERTY_VIOLATED;
        Ok(())
    }

    pub(crate) fn finish_liveness(&mut self) -> Option<i32> {
        let has_props = self
            .liveness
            .as_ref()
            .is_some_and(super::Liveness::has_properties);
        if !has_props {
            return None;
        }
        tla_msg::telemetry::state().set_stage(tla_msg::telemetry::Stage::Liveness);
        sink::debug_line("checking liveness");
        let started = std::time::Instant::now();
        let live_threads = self.live_threads();
        let found = match self.liveness.as_ref() {
            Some(liveness) => liveness.verdict(Some(&self.tool), live_threads),
            None => Ok(None),
        };
        match found {
            Ok(Some(found)) => {
                let elapsed = started.elapsed().as_millis() as u64;
                if let Err(error) = self.emit_liveness(found, elapsed) {
                    self.liveness_failed(&error);
                    if self.stopped_by_limit {
                        return Some(self.stopped_by_limit_now());
                    }
                    sink::debug_line("exiting error status on liveness check");
                    return Some(self.error_code);
                }
            }
            Ok(None) => {
                report::checking_temporal_props_end(started.elapsed().as_millis() as u64);
            }
            Err(error) if self.limit_failure(&error) => {
                return Some(self.stopped_by_limit_now());
            }
            Err(error) => {
                self.error_code = report::general_failure(&error);
                self.print_summary(true);
                return Some(self.error_code);
            }
        }
        sink::debug_line("liveness check complete");
        None
    }

    pub(crate) fn periodic_liveness(&mut self, tool: &tla_eval::tool::ToolInner) -> bool {
        let started = self.search_started;
        let periodic_started = self.periodic_started;
        let periodic = match self.liveness.as_mut() {
            Some(liveness) if self.lncheck == crate::run::LnCheck::Default => {
                liveness.maybe_check(tool, started, periodic_started, 1)
            }
            _ => Ok(None),
        };
        match periodic {
            Ok(Some((found, elapsed))) => {
                if let Err(error) = self.emit_liveness(found, elapsed) {
                    self.liveness_failed(&error);
                }
                self.done = true;
                true
            }
            Ok(None) => false,
            Err(error) => {
                self.late_failed(&error);
                true
            }
        }
    }

    pub(crate) fn liveness_failed(&mut self, error: &tla_value::error::ValueError) {
        if self.limit_failure(error) {
            return;
        }
        self.error_code = report::general_failure(error);
        self.exit_now = Some(1);
        self.done = true;
    }

    pub(crate) fn late_failed(&mut self, error: &tla_value::error::ValueError) {
        if self.limit_failure(error) {
            return;
        }
        self.error_code = report::general_failure(error);
        self.error = Some(super::ErrorState {
            pred: None,
            keep_call_stack: false,
        });
        self.done = true;
    }

    pub(crate) fn limit_failure(&mut self, error: &tla_value::error::ValueError) -> bool {
        if error.class != tla_value::error::ErrorClass::LimitReached {
            return false;
        }
        self.stopped_by_limit = true;
        self.done = true;
        true
    }

    /// `LiveWorker.printTrace`: as duas mensagens do jar, os estados do comportamento (prefixo mais
    /// ciclo) e o marcador final — stuttering quando o caminho volta ao nó de partida, senão o
    /// `back to state`.
    pub(crate) fn print_liveness_counterexample(
        &self,
        path: &[u64],
        cycle_start: u64,
        stuttering: bool,
        cycle_position: usize,
    ) -> VResult<()> {
        print_liveness_trace(
            &self.tool,
            self.use_view,
            path,
            cycle_start,
            stuttering,
            cycle_position,
        )
    }

    /// `StatePrinter.printState`: o cabeçalho e o texto do estado.
    fn show(&self, number: u64, info: &str, state: &Arc<StateMut>) -> VResult<()> {
        let text = self.tool.state_text_using(state, self.use_view)?;
        report::state(number, info, &text, trace_fingerprint(&self.tool, state)?);
        Ok(())
    }

    /// `StatePrinter.printState(current, lastState, num)`: com `-difftrace`, só o que mudou.
    fn show_diff(
        &self,
        number: u64,
        info: &str,
        state: &Arc<StateMut>,
        last: Option<&Arc<StateMut>>,
    ) -> VResult<()> {
        let text = match last.filter(|_| self.difftrace) {
            Some(last) => self.tool.state_text_diff(state, last, self.use_view)?,
            None => self.tool.state_text_using(state, self.use_view)?,
        };
        report::state(number, info, &text, trace_fingerprint(&self.tool, state)?);
        Ok(())
    }
}

pub(crate) fn print_liveness_trace(
    tool: &tla_eval::tool::Tool,
    use_view: bool,
    path: &[u64],
    cycle_start: u64,
    stuttering: bool,
    cycle_position: usize,
) -> VResult<()> {
    let _random_worker = RandomWorkerGuard::enter();
    sink::print_error(ec::TLC_TEMPORAL_PROPERTY_VIOLATED, &[]);
    sink::print_error(ec::TLC_COUNTER_EXAMPLE, &[]);
    tla_eval::modules::reset_random();
    tla_eval::modules::set_current_state(None);
    let split = cycle_position.clamp(1, path.len().max(1)).min(path.len());
    let mut prefix: Vec<Replayed> = Vec::with_capacity(split);
    for (index, fingerprint) in path[..split].iter().enumerate() {
        let step = match prefix.last() {
            None => replay::initial_by_fingerprint(tool, *fingerprint)?
                .ok_or_else(|| not_recovered(ec::TLC_FAILED_TO_RECOVER_INIT))?,
            Some(previous) => next_or_fail(tool, *fingerprint, &previous.state, index as u32)?,
        };
        prefix.push(step);
    }
    for (index, step) in prefix.iter().enumerate() {
        show_liveness_state(tool, use_view, index as u64 + 1, &step.info, &step.state)?;
    }
    let mut shown = prefix.len() as u64;
    let mut previous = prefix.pop();
    for fingerprint in &path[split..] {
        let Some(last) = previous.as_ref() else {
            break;
        };
        let step = next_or_fail(tool, *fingerprint, &last.state, shown as u32)?;
        shown += 1;
        show_liveness_state(tool, use_view, shown, &step.info, &step.state)?;
        previous = Some(step);
    }
    if stuttering {
        report::stuttering(split as u64 + 1);
    } else if let Some(last) = previous {
        let step = next_or_fail(tool, cycle_start, &last.state, shown as u32)?;
        report::back_to_state(cycle_position as u64, &step.info);
    }
    Ok(())
}

fn next_or_fail(
    tool: &tla_eval::tool::Tool,
    fingerprint: u64,
    previous: &Arc<StateMut>,
    level: u32,
) -> VResult<Replayed> {
    replay::next_by_fingerprint(tool, fingerprint, previous, level)?
        .ok_or_else(|| not_recovered(ec::TLC_FAILED_TO_RECOVER_NEXT))
}

fn not_recovered(code: i32) -> tla_value::error::ValueError {
    tla_value::error::ValueError::eval(code, &[])
}

fn show_liveness_state(
    tool: &tla_eval::tool::Tool,
    use_view: bool,
    number: u64,
    info: &str,
    state: &Arc<StateMut>,
) -> VResult<()> {
    let text = tool.state_text_using(state, use_view)?;
    report::state(number, info, &text, trace_fingerprint(tool, state)?);
    Ok(())
}

/// `StatePrinter.printState`: a impressão digital do quarto parâmetro, e `-1` quando o estado não
/// tem todas as variáveis atribuídas (o jar não consegue calculá-la e escreve `-1`).
fn trace_fingerprint(tool: &tla_eval::tool::Tool, state: &Arc<StateMut>) -> VResult<u64> {
    if !state.all_assigned() {
        return Ok(u64::MAX);
    }
    tool.state_fingerprint(state)
}

/// Um estado que não se refaz pela impressão digital é um defeito: o jar imprime
/// `TLC_FAILED_TO_RECOVER_INIT` e `TLC_BUG` e sai com 1.
fn recovered(step: Option<Replayed>, bug: &str) -> Replayed {
    match step {
        Some(step) => step,
        None => panic!("não foi possível refazer um estado do traço (TLC_BUG {bug})"),
    }
}
