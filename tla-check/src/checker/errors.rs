//! As paradas por erro: guardam o primeiro erro, imprimem a mensagem e o traço e decidem o que o jar faria na reexecução com a pilha de chamadas.
//!
//! Derivado de `tlc2/tool/ModelChecker.java` (`doNextSetErr`, `doNextEvalFailed`, `doNextFailed`) e `AbstractChecker.java` (`setErrState`) do TLA+ Tools, tag v1.7.4 (commit 5a47802b). Licença MIT do original: veja
//! NOTICE.

use std::sync::Arc;
use tla_eval::lock::lock;

use tla_eval::action::Action;
use tla_eval::state::StateMut;
use tla_eval::vars;
use tla_msg::{ec, sink};
use tla_value::error::{Thrown, VResult};

use super::thrown;
use super::{Checker, Entry, ErrorState};
use crate::report;

impl Checker {
    /// `setErrState`: só o primeiro erro vale.
    fn set_err_state(&mut self, code: i32, pred: Option<&Entry>, keep_call_stack: bool) -> bool {
        if self.done {
            return false;
        }
        // `IdThread.resetCurrentState()`: depois do primeiro erro o worker já não expande estado
        // algum, e o traço se refaz com o sorteio da semente.
        tla_eval::modules::set_current_state(None);
        self.error = Some(ErrorState {
            pred: pred.cloned(),
            keep_call_stack,
        });
        self.error_code = code;
        self.done = true;
        true
    }

    /// `doNextSetErr(curState, succState, false, ec, param)`: invariante, propriedade de ação ou
    /// deadlock violados.
    pub(crate) fn report_continue_violation(
        &mut self,
        current: &Entry,
        successor: &Arc<StateMut>,
        code: i32,
        name: &String,
    ) -> VResult<()> {
        super::telemetry_reg::record_set_err(
            code,
            Some(name.as_str()),
            Some(current.level.saturating_add(1)),
        );
        sink::print_error(code, std::slice::from_ref(name));
        self.print_trace(current, Some(successor))
    }

    pub(crate) fn do_next_set_err(
        &mut self,
        current: &Entry,
        successor: Option<&Arc<StateMut>>,
        code: i32,
        parameter: Option<&str>,
    ) -> VResult<()> {
        if self.set_err_state(code, Some(current), false) {
            let lvl = if successor.is_some() {
                current.level.saturating_add(1)
            } else {
                current.level
            };
            super::telemetry_reg::record_set_err(code, parameter, Some(lvl));
            match parameter {
                Some(text) => sink::print_error(code, &[text.to_string()]),
                None => sink::print_error(code, &[]),
            };
            self.print_trace(current, successor)?;
        }
        Ok(())
    }

    /// `doNextSetErr(curState, succState, action)`: o sucessor não atribui valor a todas as
    /// variáveis.
    pub(crate) fn do_next_set_err_incomplete(
        &mut self,
        current: &Entry,
        successor: &Arc<StateMut>,
        action: &Action,
    ) -> VResult<()> {
        let code = ec::TLC_STATE_NOT_COMPLETELY_SPECIFIED_NEXT;
        if !self.set_err_state(code, Some(current), false) {
            return Ok(());
        }
        let unassigned: Vec<String> = vars::var_names()
            .into_iter()
            .filter(|name| successor.lookup(*name).is_none())
            .map(|name| tla_intern::text_of(name).unwrap_or_default().to_string())
            .collect();
        let plural = if unassigned.len() > 1 { "s are" } else { " is" };
        let names = unassigned.join(", ");
        if lock(&self.tool.spec).actions.len() == 1 {
            sink::print_error(code, &[plural.to_string(), names]);
        } else {
            let action_name = tla_intern::text_of(action.name)
                .unwrap_or_default()
                .to_string();
            sink::print_error(code, &[action_name, plural.to_string(), names]);
        }
        self.print_trace(current, Some(successor))
    }

    /// `doNextEvalFailed(curState, succState, ec, name, e)`: a avaliação de uma invariante ou de
    /// uma propriedade de ação lançou `error`. Imprime, guarda a parada e relança (a exploração
    /// termina).
    pub(crate) fn do_next_eval_failed(
        &mut self,
        current: &Entry,
        successor: &Arc<StateMut>,
        code: i32,
        name: &str,
        error: &Thrown,
    ) -> VResult<()> {
        if self.set_err_state(code, Some(current), true) {
            super::telemetry_reg::record_eval_failed(
                code,
                name,
                Some(current.level.saturating_add(1)),
            );
            let message = thrown::message(error).unwrap_or_else(|| thrown::to_string(error));
            sink::print_error(code, &[name.to_string(), message]);
            self.print_trace(current, Some(successor))?;
        }
        Ok(())
    }

    /// `doNextFailed(curState, null, e)`: a avaliação da relação de próximo estado lançou um
    /// `TLCRuntimeException` ou um `EvalException`.
    pub(crate) fn do_next_failed(&mut self, current: &Entry, error: &Thrown) -> VResult<()> {
        let code = thrown::eval_code(error).unwrap_or(ec::GENERAL);
        if !self.set_err_state(code, Some(current), true) {
            return Ok(());
        }
        super::telemetry_reg::record_next_failed(Some(current.level));
        let message = thrown::message(error).unwrap_or_default();
        if code == ec::GENERAL {
            report::unexpected_exception(&thrown::displayed_class(error), Some(&message));
        } else {
            sink::println(&format!("Error: {message}"));
        }
        self.print_trace(current, None)
    }

    /// `DFIDWorker.printTrace`: a mensagem e a pilha do DFS até o estado que falhou. O jar não
    /// mostra `<Initial predicate>` nem a ação: cada estado sai como `State N:` e o texto dele.
    pub(crate) fn report_dfid_continue_violation(
        &mut self,
        path: &[Entry],
        successor: &Arc<StateMut>,
        code: i32,
        name: &String,
    ) -> VResult<()> {
        let lvl = path.last().map(|e| e.level.saturating_add(1));
        super::telemetry_reg::record_set_err(code, Some(name.as_str()), lvl);
        sink::print_error(code, std::slice::from_ref(name));
        self.dfid_print_trace(path, Some(successor))
    }

    pub(crate) fn dfid_set_err(
        &mut self,
        path: &[Entry],
        successor: Option<&Arc<StateMut>>,
        code: i32,
        parameter: Option<&str>,
    ) -> VResult<()> {
        if !self.set_err_state(code, path.last(), false) {
            return Ok(());
        }
        let lvl = path.last().map(|e| {
            if successor.is_some() {
                e.level.saturating_add(1)
            } else {
                e.level
            }
        });
        super::telemetry_reg::record_set_err(code, parameter, lvl);
        match parameter {
            Some(text) => sink::print_error(code, &[text.to_string()]),
            None => sink::print_error(code, &[]),
        };
        self.dfid_print_trace(path, successor)
    }

    /// O sucessor que não atribui valor a todas as variáveis, com a pilha do DFS.
    pub(crate) fn dfid_set_err_incomplete(
        &mut self,
        path: &[Entry],
        successor: &Arc<StateMut>,
        action: &Action,
    ) -> VResult<()> {
        let code = ec::TLC_STATE_NOT_COMPLETELY_SPECIFIED_NEXT;
        if !self.set_err_state(code, path.last(), false) {
            return Ok(());
        }
        let unassigned: Vec<String> = vars::var_names()
            .into_iter()
            .filter(|name| successor.lookup(*name).is_none())
            .map(|name| tla_intern::text_of(name).unwrap_or_default().to_string())
            .collect();
        let plural = if unassigned.len() > 1 { "s are" } else { " is" };
        let names = unassigned.join(", ");
        if lock(&self.tool.spec).actions.len() == 1 {
            sink::print_error(code, &[plural.to_string(), names]);
        } else {
            let action_name = tla_intern::text_of(action.name)
                .unwrap_or_default()
                .to_string();
            sink::print_error(code, &[action_name, plural.to_string(), names]);
        }
        self.dfid_print_trace(path, Some(successor))
    }

    /// A avaliação de uma invariante ou de uma ação falhou, com a pilha do DFS.
    pub(crate) fn dfid_eval_failed(
        &mut self,
        path: &[Entry],
        successor: &Arc<StateMut>,
        code: i32,
        name: &str,
        error: &Thrown,
    ) -> VResult<()> {
        if !self.set_err_state(code, path.last(), true) {
            return Ok(());
        }
        super::telemetry_reg::record_eval_failed(
            code,
            name,
            path.last().map(|e| e.level.saturating_add(1)),
        );
        let message = thrown::message(error).unwrap_or_else(|| thrown::to_string(error));
        sink::print_error(code, &[name.to_string(), message]);
        self.dfid_print_trace(path, Some(successor))
    }

    /// O `catch (Throwable e)` do `DFIDWorker.run`: a pilha do DFS e, para `ec::GENERAL`, o
    /// aviso de exceção inesperada.
    pub(crate) fn dfid_failed(&mut self, path: &[Entry], error: &Thrown) -> VResult<()> {
        let code = thrown::eval_code(error).unwrap_or(ec::GENERAL);
        if !self.set_err_state(code, path.last(), true) {
            return Ok(());
        }
        super::telemetry_reg::record_next_failed(path.last().map(|e| e.level));
        let message = thrown::message(error).unwrap_or_default();
        if code == ec::GENERAL {
            report::unexpected_exception(&thrown::displayed_class(error), Some(&message));
        } else {
            sink::println(&format!("Error: {message}"));
        }
        self.dfid_print_trace(path, None)
    }

    /// Os estados da pilha do DFS e, se há, o sucessor. `DFIDWorker.printTrace` imprime cada um
    /// pelo `StatePrinter.printState(state, num)`, isto é `TLC_STATE_PRINT1` (`"%1%:\n%2%"`), e não
    /// pelo modelo do traço da busca em largura: não há `<Initial predicate>` nem ação.
    pub(crate) fn dfid_print_trace(
        &self,
        path: &[Entry],
        successor: Option<&Arc<StateMut>>,
    ) -> VResult<()> {
        sink::print_error(ec::TLC_BEHAVIOR_UP_TO_THIS_POINT, &[]);
        for (index, entry) in path.iter().enumerate() {
            let text = self.tool.state_text_using(&entry.state, self.use_view)?;
            report::dfid_state(index as u64 + 1, &text);
        }
        if let Some(state) = successor {
            let text = self.tool.state_text_using(state, self.use_view)?;
            report::dfid_state(path.len() as u64 + 1, &text);
        }
        Ok(())
    }

    /// O `catch (Throwable e)` de `Worker.run`: uma exceção que nenhum tratamento anterior pegou.
    /// `wrapped` é a exceção embrulhada num `RuntimeException` por `addElement`; sem ela, é a
    /// própria exceção que chegou. Só imprime a mensagem geral: não há traço.
    pub(crate) fn unexpected_failure(&mut self, current: &Entry, error: &Thrown, wrapped: bool) {
        if !self.set_err_state(ec::GENERAL, Some(current), true) {
            return;
        }
        if wrapped {
            let message = thrown::wrapped_message(error);
            report::unexpected_exception("java.lang.RuntimeException", Some(&message));
        } else {
            let message = thrown::message(error);
            report::unexpected_exception(&thrown::displayed_class(error), message.as_deref());
        }
    }
}
