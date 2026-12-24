//! A reexecução com a pilha de chamadas: depois de uma parada por exceção o jar expande de novo o estado que estava sendo expandido, com um avaliador que registra as expressões aninhadas. A expansão repete os efeitos da busca (impressões da spec, estados novos no conjunto de impressões digitais e na fila) e decide o resultado.
//!
//! Derivado de `tlc2/tool/ModelChecker.java` (`doNext`, `doNextCheckInvariants`, `doNextCheckImplied` e o trecho de `modelCheckImpl` que reexecuta) do TLA+ Tools, tag v1.7.4 (commit 5a47802b). Licença MIT do original: veja
//! NOTICE.

use std::sync::Arc;
use tla_eval::lock::lock;

use tla_eval::state::State;
use tla_msg::{ec, sink};
use tla_value::error::{catch_throwable, Thrown};

use super::thrown;
use super::{Checker, Entry};

/// A posição de um estado que a reexecução põe na fila: o jar o escreve no traço de um worker
/// próprio, que ninguém lê, e a fila já foi encerrada.
const UNRECORDED: usize = usize::MAX;

impl Checker {
    /// O resultado da busca depois da reexecução, com o avaliador registrando a pilha de
    /// expressões: `EvalException` imprime a pilha e leva o código dela, outra exceção imprime a
    /// pilha e é `TLC_NESTED_EXPRESSION`, e sem exceção o resultado continua "sem erro".
    pub(crate) fn replay_failure(&mut self, current: &Entry) -> i32 {
        tla_eval::callstack::start_recording();
        let outcome = self.replay_expansion(current);
        let stack = tla_eval::callstack::finish_recording();
        match outcome {
            Ok(()) => ec::NO_ERROR,
            // `catch (EvalException e)`: o código de erro dela substitui o da pilha aninhada.
            Err(error) => self.report_replay_failure(&error, &stack, true),
        }
    }

    /// O que a reexecução imprime quando a exceção sobe: se ela passou por um valor marcado com a
    /// expressão de origem (`FingerprintException`), o aviso de que o TLC não conseguiu calcular a
    /// impressão digital, com a pilha de valores e o motivo, que vem antes de qualquer outro
    /// `catch`; senão a pilha de expressões aninhadas. Na expansão de um estado (`eval_code_wins`),
    /// `EvalException` leva o código dela; nos estados iniciais, e nas demais exceções, o resultado
    /// é o da pilha aninhada.
    pub(crate) fn report_replay_failure(
        &mut self,
        error: &Thrown,
        stack: &tla_eval::callstack::CallStack,
        eval_code_wins: bool,
    ) -> i32 {
        // Um limite de execução (card 019) chegou durante a reexecução: a parada que vale é a
        // dele, e quem chama escreve a mensagem e os totais.
        if thrown::is_limit(error) {
            self.stopped_by_limit = true;
            return ec::NO_ERROR;
        }
        if let Some(fingerprint) = thrown::fingerprint(error) {
            let trace = tla_eval::callstack::render_fingerprint_stack(
                &fingerprint.origins,
                &self.tool.sema,
            );
            return sink::print_error(
                ec::TLC_FINGERPRINT_EXCEPTION,
                &[trace, fingerprint.message.clone()],
            );
        }
        sink::print_error(ec::TLC_NESTED_EXPRESSION, &[stack.render(&self.tool.sema)]);
        match thrown::eval_code(error) {
            Some(code) if eval_code_wins => code,
            _ => ec::TLC_NESTED_EXPRESSION,
        }
    }

    /// `doNext(cTool, predErrState, ...)`: as ações na ordem, cada uma com todos os sucessores
    /// gerados antes de processá-los. Uma violação para a expansão sem exceção (a parada já está
    /// guardada e nada se imprime); uma exceção sobe como estava.
    fn replay_expansion(&mut self, current: &Entry) -> Result<(), Thrown> {
        let tool = Arc::clone(&self.tool);
        let state = State::Mut(Arc::clone(&current.state));
        let (actions, invariants, implied) = {
            let spec = lock(&tool.spec);
            (
                spec.actions.clone(),
                spec.invariants.clone(),
                spec.implied_actions.clone(),
            )
        };
        for action in &actions {
            let successors = catch_throwable(|| tool.get_next_states_of_action(action, &state))?;
            for successor in successors {
                let succ_state = State::Mut(Arc::clone(&successor));
                if !tool.is_good_state(&succ_state) {
                    return Ok(());
                }
                let succ_level = current.level.saturating_add(1);
                let in_model = catch_throwable(|| {
                    Ok(tool.is_in_model_at(&succ_state, succ_level)?
                        && tool.is_in_actions(&state, &succ_state)?)
                })?;
                let mut unseen = true;
                if in_model {
                    let fingerprint = catch_throwable(|| tool.state_fingerprint(&successor))?;
                    unseen = !self.fps.put(fingerprint);
                    self.publish();
                }
                if unseen {
                    for (invariant, _) in &invariants {
                        if !catch_throwable(|| {
                            tool.is_valid_in_at(invariant, &succ_state, succ_level)
                        })? {
                            return Ok(());
                        }
                    }
                }
                for (property, _) in &implied {
                    if !catch_throwable(|| tool.is_valid(property, &state, &succ_state))? {
                        return Ok(());
                    }
                }
                if in_model && unseen {
                    self.queue.enqueue(Entry {
                        state: Arc::clone(&successor),
                        loc: UNRECORDED,
                        fingerprint: 0,
                        level: current.level.saturating_add(1),
                    });
                    self.publish();
                }
            }
        }
        // Sem sucessores (deadlock) a expansão também só marcaria a parada, que já estava marcada.
        Ok(())
    }
}
