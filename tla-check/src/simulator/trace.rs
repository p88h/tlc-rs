//! O que o simulador escreve quando acha um erro: a mensagem, o comportamento até ali (com o
//! cabeçalho da ação que produziu cada estado) e o resumo.
//!
//! Derivado de `tlc2/tool/Simulator.java` (`printBehavior`, `printSummary`) e de
//! `tlc2/output/StatePrinter.java` do TLA+ Tools, tag v1.7.4 (commit 5a47802b). Licença MIT do
//! original: veja NOTICE.

use std::fs::File;
use std::io::Write;
use std::sync::Arc;

use tla_eval::state::StateMut;
use tla_eval::tool::Tool;
use tla_msg::{clock, ec, sink};
use tla_value::error::{java_class_of_panic, java_message, Thrown, VResult, ValueError};

use crate::liveness::Counterexample;
use crate::replay;
use crate::report;

/// O erro que uma traça achou, como o `SimulationWorkerError` do jar (código e parâmetros).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// `TLC_DEADLOCK_REACHED`: a ação sorteada não tem sucessor em nenhum estado.
    Deadlock,
    /// `TLC_STATE_NOT_COMPLETELY_SPECIFIED_NEXT`, sem parâmetros (só a forma de 1 parâmetro).
    NotSpecified,
    /// `TLC_INVARIANT_VIOLATED_BEHAVIOR`, com o nome do invariante.
    Invariant(String),
    /// `TLC_INVARIANT_EVALUATION_FAILED`: o nome e a mensagem da exceção.
    InvariantEval(String, String),
    /// `TLC_ACTION_PROPERTY_VIOLATED_BEHAVIOR`.
    ActionProperty(String),
    /// `TLC_ACTION_PROPERTY_EVALUATION_FAILED`: o nome e a mensagem da exceção.
    ActionPropertyEval(String, String),
    /// Uma `TLCRuntimeException` que escapou da avaliação; o jar a imprime com o código dela.
    Runtime(tla_value::ValueError),
    TraceFile {
        file_name: String,
        message: String,
    },
    TraceWrite {
        message: String,
    },
    Temporal(Counterexample),
}

/// Um erro e a traça até ele: o estado que falhou e os estados já percorridos.
pub struct Occurrence {
    pub failure: Failure,
    pub state: Arc<StateMut>,
    pub trace: Vec<Arc<StateMut>>,
}

/// `MP.printError(errorCode, parameters)`: a linha do erro, e o código dele.
pub fn print_error(tool: &Tool, use_view: bool, failure: &Failure) -> i32 {
    match failure {
        Failure::Deadlock => sink::print_error(ec::TLC_DEADLOCK_REACHED, &[]),
        Failure::NotSpecified => {
            sink::print_error(ec::TLC_STATE_NOT_COMPLETELY_SPECIFIED_NEXT, &[])
        }
        Failure::Invariant(name) => sink::print_error(
            ec::TLC_INVARIANT_VIOLATED_BEHAVIOR,
            std::slice::from_ref(name),
        ),
        Failure::InvariantEval(name, message) => sink::print_error(
            ec::TLC_INVARIANT_EVALUATION_FAILED,
            &[name.clone(), message.clone()],
        ),
        Failure::ActionProperty(name) => sink::print_error(
            ec::TLC_ACTION_PROPERTY_VIOLATED_BEHAVIOR,
            std::slice::from_ref(name),
        ),
        Failure::ActionPropertyEval(name, message) => sink::print_error(
            ec::TLC_ACTION_PROPERTY_EVALUATION_FAILED,
            &[name.clone(), message.clone()],
        ),
        Failure::Runtime(error) => report::escaped(error),
        Failure::TraceFile { file_name, message } => {
            sink::println(&format!("Error: Unable to write to file {file_name}"));
            report::unexpected_exception("java.io.FileNotFoundException", Some(message))
        }
        Failure::TraceWrite { message } => {
            report::unexpected_exception("java.io.IOException", Some(message))
        }
        Failure::Temporal(found) => {
            if let Err(error) = crate::checker::print_liveness_trace(
                tool,
                use_view,
                &found.path,
                found.cycle_start,
                found.stuttering,
                found.cycle_position,
            ) {
                return report::escaped(&error);
            }
            ec::TLC_TEMPORAL_PROPERTY_VIOLATED
        }
    }
}

/// `printBehavior(state, stateTrace)`: o comportamento até o estado que falhou.
///
/// `depth` é o `traceDepth` do jar: sem limite (`-depth -1`), só o estado do erro sai. Os estados
/// que repetem a impressão digital do anterior (stuttering que o sorteio pode produzir) não se
/// imprimem, e o número do estado só avança quando um deles sai.
pub fn print_behavior(
    tool: &Tool,
    state: &Arc<StateMut>,
    states: &[Arc<StateMut>],
    bounded: bool,
    use_view: bool,
    difftrace: bool,
) -> VResult<()> {
    if !bounded {
        sink::print_message(ec::TLC_ERROR_STATE, &[]);
        let text = tool.state_text_using(state, use_view)?;
        sink::println(&format!(":\n{text}"));
        return Ok(());
    }
    let mut trace: Vec<Arc<StateMut>> = states.to_vec();
    if !trace.last().is_some_and(|last| Arc::ptr_eq(last, state)) {
        trace.push(Arc::clone(state));
    }
    sink::print_error(ec::TLC_BEHAVIOR_UP_TO_THIS_POINT, &[]);
    let mut last: Option<Arc<StateMut>> = None;
    let mut number = 1;
    for current in &trace {
        // `tool.getState(curState, lastState)`: o jar refaz o sucessor para achar a ação e o
        // cabeçalho; a chamada acontece mesmo quando o estado não se imprime.
        let (info, shown) = match &last {
            None => (replay::INITIAL_INFO.to_string(), Arc::clone(current)),
            Some(previous) => match replay::next_equal_to(tool, current, previous, 1)? {
                Some(step) => (step.info, step.state),
                None => panic!("o estado do traço não se refez a partir do anterior"),
            },
        };
        let repeated = match &last {
            Some(previous) => {
                tool.state_fingerprint(current)? == tool.state_fingerprint(previous)?
            }
            None => false,
        };
        if !repeated {
            let fingerprint = tool.state_fingerprint(current)?;
            let text = match last.filter(|_| difftrace) {
                Some(previous) => tool.state_text_diff(&shown, &previous, use_view)?,
                None => tool.state_text_using(&shown, use_view)?,
            };
            report::state(number, &info, &text, fingerprint);
            number += 1;
        }
        last = Some(Arc::clone(current));
    }
    Ok(())
}

pub(super) enum TraceFileError {
    Create(std::io::Error),
    Write(std::io::Error),
    State(ValueError),
}

pub(super) fn write_trace(
    tool: &Tool,
    use_view: bool,
    file_name: &str,
    states: &[Arc<StateMut>],
) -> Result<(), TraceFileError> {
    let mut file = File::create(file_name).map_err(TraceFileError::Create)?;
    writeln!(
        file,
        "---------------- MODULE {file_name} -----------------"
    )
    .map_err(TraceFileError::Write)?;
    for (index, state) in states.iter().enumerate() {
        let text = tool
            .state_text_using(state, use_view)
            .map_err(TraceFileError::State)?;
        writeln!(file, "STATE_{} == ", index + 1).map_err(TraceFileError::Write)?;
        write!(file, "{text}\n\n").map_err(TraceFileError::Write)?;
    }
    writeln!(file, "=================================================")
        .map_err(TraceFileError::Write)
}

pub(super) fn final_progress(generated: u64) {
    let text = if sink::tool() {
        format!(
            "Progress(-1) at {}: {generated} states generated, -1 distinct states found, -1 states left on queue.",
            clock::now()
        )
    } else {
        format!("Progress: {generated} states checked.")
    };
    sink::print_message_text_with(ec::TLC_PROGRESS_SIMU, &text, &[generated.to_string()]);
}

pub(super) fn state_text(tool: &Tool, state: &Arc<StateMut>, use_view: bool) -> String {
    tool.state_text_using(state, use_view).unwrap_or_default()
}

pub(super) fn file_error_message(error: &std::io::Error) -> String {
    let text = error.to_string();
    match error.raw_os_error() {
        Some(code) => text
            .strip_suffix(&format!(" (os error {code})"))
            .unwrap_or(&text)
            .to_string(),
        None => text,
    }
}

pub(super) fn message_of(thrown: &Thrown) -> String {
    match thrown {
        Thrown::Error(error) => error.message.clone(),
        Thrown::Panic(payload) => java_message(payload.as_ref()),
    }
}

pub(super) fn escaped(thrown: Thrown) -> i32 {
    match thrown {
        Thrown::Error(error) => report::escaped(&error),
        Thrown::Panic(payload) => report::unexpected_exception(
            &java_class_of_panic(payload.as_ref()),
            Some(&java_message(payload.as_ref())),
        ),
    }
}
