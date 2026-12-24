//! Os estados iniciais: gera cada um, vê se está no modelo, guarda a impressão digital, põe na fila e checa as invariantes e as propriedades de estado inicial.
//!
//! Derivado de `tlc2/tool/ModelChecker.java` (`doInit` e `DoInitFunctor`) do TLA+ Tools, tag v1.7.4 (commit 5a47802b). Licença MIT do original: veja
//! NOTICE.

use std::sync::Arc;
use tla_eval::lock::lock;

use tla_eval::state::{State, StateMut};
use tla_eval::tool::StateFunctor;
use tla_msg::{ec, sink};
use tla_value::error::{catch_throwable, ErrorClass, Thrown, VResult};
use tla_value::ValueError;

use crate::report;

use super::thrown;
use super::{Checker, Entry};

/// O fim de `doInit`: o código que ele devolve (as violações nos estados iniciais devolvem um
/// código) ou a exceção que ele deixou passar.
pub(crate) enum InitEnd {
    Returned(i32),
    Thrown(Thrown),
}

impl Checker {
    /// `doInit(false)`.
    pub(crate) fn do_init(&mut self) -> InitEnd {
        self.do_init_with(false)
    }

    /// `doInit(ignoreCancel)`: com `force_checks` (a reexecução com a pilha de chamadas) as
    /// invariantes se checam também nos estados já vistos.
    fn do_init_with(&mut self, force_checks: bool) -> InitEnd {
        let tool = Arc::clone(&self.tool);
        let mut functor = InitFunctor {
            checker: self,
            return_value: ec::NO_ERROR,
            error_state: None,
            deferred: None,
            force_checks,
        };
        let outcome = catch_throwable(|| tool.get_init_states(&mut functor));
        let InitFunctor {
            return_value,
            error_state,
            deferred,
            ..
        } = functor;
        match outcome {
            Ok(()) => {
                if let Some(state) = error_state {
                    self.init_error_state = Some(state);
                    if let Some(thrown) = deferred {
                        return InitEnd::Thrown(thrown);
                    }
                }
                InitEnd::Returned(return_value)
            }
            // `InvariantViolatedException`: a violação já foi impressa.
            Err(error) if thrown::is_stop(&error) => {
                self.init_error_state = error_state;
                InitEnd::Returned(return_value)
            }
            // `catch (TLCRuntimeException e)` de `doInit`: guarda o estado e relança.
            Err(error) if is_runtime(&error) => {
                self.init_error_state = error_state;
                InitEnd::Thrown(error)
            }
            Err(error) => InitEnd::Thrown(error),
        }
    }

    /// O `catch (Throwable e)` de `modelCheckImpl` em volta dos estados iniciais: imprime a
    /// mensagem, refaz a geração com a pilha de chamadas (que repete a falha e é do card 007) e
    /// termina com o resumo sem profundidade.
    pub(crate) fn init_failed(&mut self, error: Thrown) -> i32 {
        super::telemetry_reg::record_init_failed();
        let message = thrown::message(&error).unwrap_or_else(|| thrown::to_string(&error));
        match self.init_error_state.take() {
            Some(state) => {
                // `this.errState.toString()` dentro do `catch`: se o texto do estado falha (o mesmo
                // estouro que parou a geração, por exemplo), a exceção escapa de `modelCheckImpl` e
                // quem a trata é `TLC.process`: sem a repetição com a pilha de chamadas e sem o
                // resumo.
                let text = match self.tool.state_text(&state) {
                    Ok(text) => text,
                    Err(escaped) if escaped.class == ErrorClass::LimitReached => {
                        return self.stopped_by_limit_now()
                    }
                    Err(escaped) => return report::escaped(&escaped),
                };
                sink::print_error(ec::TLC_INITIAL_STATE, &[message, text]);
            }

            None => {
                sink::print_error(ec::GENERAL, &[message]);
            }
        }
        // A reexecução com a pilha de chamadas: `numberOfInitialStates` volta a zero, e os estados
        // iniciais se geram de novo (com as saídas da spec), checando tudo. Repete a falha, e o
        // resultado é `TLC_NESTED_EXPRESSION`, com a pilha de expressões que o avaliador registrou.
        self.initial_states = 0;
        tla_eval::callstack::start_recording();
        let outcome = self.do_init_with(true);
        let stack = tla_eval::callstack::finish_recording();
        let result = match outcome {
            InitEnd::Thrown(error) => self.report_replay_failure(&error, &stack, false),
            InitEnd::Returned(_) => ec::NO_ERROR,
        };
        if self.stopped_by_limit {
            return self.stopped_by_limit_now();
        }
        self.print_summary(false);
        result
    }
}

fn is_runtime(error: &Thrown) -> bool {
    matches!(
        error,
        Thrown::Error(error) if error.class == tla_value::error::ErrorClass::TlcRuntime
    )
}

/// `DoInitFunctor`: recebe cada estado inicial.
struct InitFunctor<'a> {
    checker: &'a mut Checker,
    return_value: i32,
    error_state: Option<Arc<StateMut>>,
    /// Uma exceção de Java que não é do TLC: o jar a guarda e só a lança depois de gerar todos os
    /// estados iniciais.
    deferred: Option<Thrown>,
    force_checks: bool,
}

impl StateFunctor for InitFunctor<'_> {
    fn add_state(&mut self, current: Arc<StateMut>) -> VResult<()> {
        // O ponto de parada dos limites de execução (card 019) nos estados iniciais.
        if tla_msg::limits::stopped() {
            return Err(ValueError::limit());
        }
        // `Long.bitCount(numberOfInitialStates) == 1 && numberOfInitialStates > 1`: o progresso sai
        // quando o número de estados iniciais já contados é uma potência de dois maior que um.
        let counted = self.checker.initial_states;
        if counted.count_ones() == 1 && counted > 1 {
            report::computing_initial_states_progress(counted);
        }
        self.checker.initial_states += 1;
        // Depois do primeiro erro os estados iniciais seguintes só são contados.
        if self.error_state.is_some() {
            if self.return_value == ec::NO_ERROR {
                self.return_value = ec::TLC_INITIAL_STATE;
            }
            return Ok(());
        }
        match catch_throwable(|| self.check_state(&current)) {
            Ok(()) => Ok(()),
            Err(error) => {
                self.error_state = Some(current);
                if thrown::is_stop(&error) || thrown::is_eval_or_runtime(&error) {
                    return match error {
                        Thrown::Error(error) => Err(error),
                        Thrown::Panic(payload) => std::panic::resume_unwind(payload),
                    };
                }
                self.deferred = Some(error);
                Ok(())
            }
        }
    }
}

impl InitFunctor<'_> {
    /// O corpo do `try` de `addElement`: a violação devolve `Err(stop)`, a `InvariantViolatedException`.
    fn check_state(&mut self, current: &Arc<StateMut>) -> VResult<()> {
        tla_eval::modules::with_checked_level(1, || self.check_initial(current))
    }

    fn check_initial(&mut self, current: &Arc<StateMut>) -> VResult<()> {
        let tool = Arc::clone(&self.checker.tool);
        let state = State::Mut(Arc::clone(current));
        if !tool.is_good_state(&state) {
            let text = tool.state_text(current)?;
            sink::print_error(
                ec::TLC_INITIAL_STATE,
                &["current state is not a legal state".to_string(), text],
            );
            self.return_value = ec::TLC_INITIAL_STATE;
            return Err(ValueError::stop());
        }
        let in_model = tool.is_in_model(&state)?;
        let mut seen = false;
        if in_model {
            let fingerprint = tool.state_fingerprint(current)?;
            seen = self.checker.fps.put(fingerprint);
            if !seen {
                let loc = self.checker.trace.write_initial(fingerprint);
                if let Some(writer) = self.checker.dump.as_mut() {
                    let text = tool.state_text_using(current, self.checker.use_view)?;
                    writer.initial(fingerprint, &text, 1);
                }
                if let Some(mmd) = self.checker.mermaid_dump.as_ref() {
                    let text = if mmd.needs_state_text(fingerprint) {
                        tool.state_text_using(current, self.checker.use_view)?
                    } else {
                        String::new()
                    };
                    mmd.record_initial(fingerprint, &text);
                }
                self.checker.queue.enqueue(Entry {
                    state: Arc::clone(current),
                    loc,
                    fingerprint,
                    level: 1,
                });
                if let Some(liveness) = self.checker.liveness.as_mut() {
                    liveness.add_init_state(&tool, &state, fingerprint)?;
                }
                self.checker.publish();
            }
        }
        if seen && !self.force_checks {
            return Ok(());
        }
        let (invariants, implied_inits) = {
            let spec = lock(&tool.spec);
            (spec.invariants.clone(), spec.implied_inits.clone())
        };
        for (action, name) in &invariants {
            if !tool.is_valid_in(action, &state)? {
                self.violated(ec::TLC_INVARIANT_VIOLATED_INITIAL, name, current)?;
                return Err(ValueError::stop());
            }
        }
        for (action, name) in &implied_inits {
            if !tool.is_valid_in(action, &state)? {
                self.violated(ec::TLC_PROPERTY_VIOLATED_INITIAL, name, current)?;
                return Err(ValueError::stop());
            }
        }
        Ok(())
    }

    /// Imprime a violação no estado inicial e guarda o código que `doInit` devolverá.
    fn violated(&mut self, code: i32, name: &str, current: &Arc<StateMut>) -> VResult<()> {
        super::telemetry_reg::record_set_err(code, Some(name), Some(1));
        let text = self
            .checker
            .tool
            .state_text_using(current, self.checker.use_view)?;
        sink::print_error(code, &[name.to_string(), text]);
        self.return_value = code;
        Ok(())
    }
}
