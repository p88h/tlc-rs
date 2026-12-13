//! O simulador aleatório do TLC (`-simulate`): sorteia uma traça de cada vez — um estado inicial,
//! uma ação por passo — e checa cada sucessor gerado como o `SimulationWorker` do jar; o primeiro
//! erro imprime a mensagem, o comportamento e o resumo.
//!
//! Derivado de `tlc2/tool/Simulator.java` e `tlc2/tool/SimulationWorker.java` do TLA+ Tools, tag
//! v1.7.4 (commit 5a47802b). Licença MIT do original: veja NOTICE.

mod primes;
mod rng;
mod trace;

use std::fs::File;
use std::io::Write;
use std::sync::Arc;
use tla_eval::lock::lock;

use tla_eval::state::{State, StateMut};
use tla_eval::tool::{StateFunctor, Tool};
use tla_msg::{clock, ec, sink};
use tla_value::error::{catch_throwable, java_class_of_panic, java_message, Thrown, ValueError};

use crate::checker::Liveness;
use crate::report;
use rng::{pick_index, SimulationRandom};
use trace::{Failure, Occurrence};

/// `num=`, `-depth` e `-aril` do `-simulate`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    /// `num=N`: o número de traças; sem a opção o jar usa `Long.MAX_VALUE` (traças para sempre).
    pub trace_num: u64,
    /// O `-depth` cru: `-1` é o traço sem limite (`Long.MAX_VALUE` no jar).
    pub depth: i32,
    /// `-aril N`: quantos sorteios a semente avança antes do primeiro traço.
    pub aril: i64,
    pub trace_file: Option<String>,
}

impl Settings {
    /// Os valores do jar para o que a linha não deu: `num` sem limite, `-depth 100`, `-aril 0`.
    pub fn from_options(trace_num: Option<i64>, depth: Option<i32>, aril: Option<i64>) -> Settings {
        Settings {
            trace_num: match trace_num {
                Some(num) if num > 0 => num as u64,
                Some(_) => 0,
                None => i64::MAX as u64,
            },
            depth: depth.unwrap_or(100),
            aril: aril.unwrap_or(0),
            trace_file: None,
        }
    }
}

/// O simulador de uma execução: os estados iniciais (gerados uma vez) e o total de estados
/// gerados, que é o número que o resumo e a linha de progresso mostram.
struct Simulator<'a> {
    tool: &'a Tool,
    check_deadlock: bool,
    continuation: bool,
    use_view: bool,
    difftrace: bool,
    init: Vec<Arc<StateMut>>,
    generated: u64,
    liveness: Option<Liveness>,
}

enum TraceFileError {
    Create(std::io::Error),
    Write(std::io::Error),
    State(ValueError),
}

/// `Simulator.simulate()`: o código do resultado (`EC`), com tudo o que o jar escreve.
pub fn simulate(
    tool: &Tool,
    check_deadlock: bool,
    continuation: bool,
    use_view: bool,
    difftrace: bool,
    settings: Settings,
    seed: i64,
) -> i32 {
    let liveness = match crate::checker::Liveness::new(tool) {
        Ok(liveness) => liveness,
        Err(error) => return report::escaped(&error),
    };
    simulate_with_liveness(
        tool,
        check_deadlock,
        continuation,
        use_view,
        difftrace,
        settings,
        seed,
        liveness,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn simulate_with_liveness(
    tool: &Tool,
    check_deadlock: bool,
    continuation: bool,
    use_view: bool,
    difftrace: bool,
    settings: Settings,
    seed: i64,
    liveness: Option<Liveness>,
) -> i32 {
    let mut simulator = Simulator {
        tool,
        check_deadlock,
        continuation,
        use_view,
        difftrace,
        init: Vec::new(),
        generated: 0,
        liveness,
    };
    simulator.run(settings, seed)
}

impl Simulator<'_> {
    fn run(&mut self, settings: Settings, seed: i64) -> i32 {
        let assumptions = self.tool.check_assumptions();
        if assumptions != ec::NO_ERROR {
            return assumptions;
        }
        // `StateVec initStates = this.tool.getInitStates()`: fora do `try` do jar, então uma falha
        // aqui sobe para `TLC.process` como qualquer exceção que escapou.
        if let Err(thrown) = catch_throwable(|| self.collect_init()) {
            return escaped(thrown);
        }
        self.generated = self.init.len() as u64;
        report::computing_initial_states_progress(self.generated);
        if let Some(code) = self.check_init(seed) {
            return code;
        }
        if self.generated == 0 {
            return sink::print_error(ec::TLC_NO_STATES_SATISFYING_INIT, &[]);
        }
        let code = self.simulate(settings, seed);
        // `ProgressReport` imprime a última linha quando termina: o total no instante da parada.
        final_progress(self.generated);
        code
    }

    /// `tool.getInitStates()`: cada estado inicial, uma vez.
    fn collect_init(&mut self) -> tla_value::error::VResult<()> {
        struct Collect<'a>(&'a mut Vec<Arc<StateMut>>);
        impl StateFunctor for Collect<'_> {
            fn add_state(&mut self, state: Arc<StateMut>) -> tla_value::error::VResult<()> {
                self.0.push(state);
                Ok(())
            }
        }
        self.tool.get_init_states(&mut Collect(&mut self.init))
    }

    /// A checagem de cada estado inicial: completo e dentro dos invariantes. Um erro devolve o
    /// código que o jar devolve (sem resumo, como os dois `return` de dentro do `try`).
    fn check_init(&mut self, seed: i64) -> Option<i32> {
        let invariants = lock(&self.tool.spec).invariants.clone();
        for index in 0..self.init.len() {
            let slot = Arc::clone(&self.init[index]);
            let state = State::Mut(Arc::clone(&slot));
            if !self.tool.is_good_state(&state) {
                return Some(sink::print_error(
                    ec::TLC_STATE_NOT_COMPLETELY_SPECIFIED_INITIAL,
                    &[state_text(self.tool, &slot, self.use_view)],
                ));
            }
            for (action, name) in &invariants {
                match catch_throwable(|| self.tool.is_valid_in(action, &state)) {
                    Ok(true) => {}
                    Ok(false) => {
                        return Some(sink::print_error(
                            ec::TLC_INVARIANT_VIOLATED_INITIAL,
                            &[name.clone(), state_text(self.tool, &slot, self.use_view)],
                        ))
                    }
                    Err(thrown) => {
                        // O `catch` do jar: `TLC_INITIAL_STATE` com a mensagem e o estado, e o
                        // resumo dos estados iniciais.
                        let code = sink::print_error(
                            ec::TLC_INITIAL_STATE,
                            &[
                                message_of(&thrown),
                                state_text(self.tool, &slot, self.use_view),
                            ],
                        );
                        self.summary(seed, 0);
                        return Some(code);
                    }
                }
            }
        }
        None
    }

    /// As traças até o número pedido (`num=`), parando no primeiro erro sem `-continue`.
    fn simulate(&mut self, settings: Settings, seed: i64) -> i32 {
        // `rng.setSeed(seed, aril)` e a semente de cada worker: `rng.nextLong()`.
        let mut outer = SimulationRandom::seeded(seed, settings.aril);
        let worker_seed = outer.next_long();
        let aril = outer.aril();
        let mut random = SimulationRandom::new(worker_seed);
        let bounded = settings.depth != -1;
        let depth = u64::try_from(settings.depth).unwrap_or(u64::MAX);
        let mut code = ec::NO_ERROR;
        let mut traces = 0u64;
        while traces < settings.trace_num {
            let trace_index = traces;
            traces += 1;
            let Some(failure) = self.trace(
                &mut random,
                depth,
                trace_index,
                settings.trace_file.as_deref(),
            ) else {
                continue;
            };
            let temporal = matches!(&failure.failure, Failure::Temporal(_));
            let failure_code = trace::print_error(self.tool, self.use_view, &failure.failure);
            let printed = if temporal {
                Ok(())
            } else {
                trace::print_behavior(
                    self.tool,
                    &failure.state,
                    &failure.trace,
                    bounded,
                    self.use_view,
                    self.difftrace,
                )
            };
            let failure_code = match printed {
                Ok(()) => failure_code,
                Err(error) => report::escaped(&error),
            };
            self.summary(seed, aril);
            if !self.continuation || temporal {
                code = failure_code;
                break;
            }
            if code == ec::NO_ERROR {
                code = ec::GENERAL;
            }
        }
        code
    }

    /// `SimulationWorker.simulateRandomTrace()`: uma traça sorteada, do estado inicial sorteado até
    /// o limite de profundidade, com a checagem de cada sucessor.
    fn trace(
        &mut self,
        random: &mut SimulationRandom,
        depth: u64,
        trace_index: u64,
        trace_file: Option<&str>,
    ) -> Option<Occurrence> {
        let mut current = Arc::clone(&self.init[pick_index(random, self.init.len())]);
        let mut states: Vec<Arc<StateMut>> = Vec::new();
        let mut in_constraints = match self.tool.is_in_model(&State::Mut(Arc::clone(&current))) {
            Ok(inside) => inside,
            Err(error) => return Some(self.thrown(error, &current, &states)),
        };
        for _ in 0..depth {
            if tla_msg::limits::stopped() {
                return None;
            }
            states.push(Arc::clone(&current));
            if !in_constraints {
                break;
            }
            let next = match self.random_next_states(random, &current) {
                Ok(Some(next)) => next,
                Ok(None) => {
                    if self.check_deadlock {
                        return Some(Occurrence {
                            failure: Failure::Deadlock,
                            state: current,
                            trace: states,
                        });
                    }
                    break;
                }
                Err(error) => return Some(self.thrown(error, &current, &states)),
            };
            if let Some(failure) = self.check_successors(&current, &next, &states) {
                return Some(failure);
            }
            let Some(successor) = pick_state(random, &next) else {
                break;
            };
            in_constraints = match self.tool.is_in_model(&State::Mut(Arc::clone(&successor))) {
                Ok(false) => false,
                Ok(true) => match self.tool.is_in_actions(
                    &State::Mut(Arc::clone(&current)),
                    &State::Mut(Arc::clone(&successor)),
                ) {
                    Ok(inside) => inside,
                    Err(error) => return Some(self.thrown(error, &successor, &states)),
                },
                Err(error) => return Some(self.thrown(error, &successor, &states)),
            };
            current = successor;
        }
        let temporal = match self.liveness.as_mut() {
            Some(liveness) => liveness.check_trace(self.tool, &states),
            None => Ok(None),
        };
        match temporal {
            Ok(Some(found)) => {
                return Some(Occurrence {
                    failure: Failure::Temporal(found),
                    state: current,
                    trace: states,
                });
            }
            Ok(None) => {}
            Err(error) => return Some(self.thrown(error, &current, &states)),
        }
        if let Some(prefix) = trace_file {
            let file_name = format!("{prefix}_0_{trace_index}");
            if let Err(error) = self.write_trace(&file_name, &states) {
                let failure = match error {
                    TraceFileError::Create(error) => Failure::TraceFile {
                        file_name: file_name.clone(),
                        message: format!("{file_name} ({})", file_error_message(&error)),
                    },
                    TraceFileError::Write(error) => Failure::TraceWrite {
                        message: error.to_string(),
                    },
                    TraceFileError::State(error) => {
                        return Some(self.thrown(error, &current, &states));
                    }
                };
                return Some(Occurrence {
                    failure,
                    state: current,
                    trace: states,
                });
            }
        }
        None
    }

    fn write_trace(&self, file_name: &str, states: &[Arc<StateMut>]) -> Result<(), TraceFileError> {
        let mut file = File::create(file_name).map_err(TraceFileError::Create)?;
        writeln!(
            file,
            "---------------- MODULE {file_name} -----------------"
        )
        .map_err(TraceFileError::Write)?;
        for (index, state) in states.iter().enumerate() {
            let text = self
                .tool
                .state_text_using(state, self.use_view)
                .map_err(TraceFileError::State)?;
            writeln!(file, "STATE_{} == ", index + 1).map_err(TraceFileError::Write)?;
            write!(file, "{text}\n\n").map_err(TraceFileError::Write)?;
        }
        writeln!(file, "=================================================")
            .map_err(TraceFileError::Write)
    }

    /// `randomNextStates`: a ação sorteada e, se ela não tiver sucessor, as seguintes no passo do
    /// primo sorteado; `Ok(None)` quando nenhuma ação tem sucessor, e o erro de uma avaliação.
    fn random_next_states(
        &mut self,
        random: &mut SimulationRandom,
        current: &Arc<StateMut>,
    ) -> tla_value::error::VResult<Option<Vec<Arc<StateMut>>>> {
        let actions = lock(&self.tool.spec).actions.clone();
        let length = actions.len();
        if length == 0 {
            return Ok(None);
        }
        let mut index = pick_index(random, length);
        let step = random.next_prime();
        let state = State::Mut(Arc::clone(current));
        for _ in 0..length {
            let successors = self
                .tool
                .get_next_states_of_action(&actions[index], &state)?;
            if !successors.is_empty() {
                return Ok(Some(successors));
            }
            index = (index + step as usize) % length;
        }
        Ok(None)
    }

    /// A checagem de todos os sucessores gerados, na ordem do jar: estado completo, invariantes e
    /// propriedades de ação.
    fn check_successors(
        &mut self,
        current: &Arc<StateMut>,
        next: &[Arc<StateMut>],
        states: &[Arc<StateMut>],
    ) -> Option<Occurrence> {
        let invariants = lock(&self.tool.spec).invariants.clone();
        let implied = lock(&self.tool.spec).implied_actions.clone();
        for successor in next {
            self.generated += 1;
            let state = State::Mut(Arc::clone(successor));
            if !self.tool.is_good_state(&state) {
                return Some(Occurrence {
                    failure: Failure::NotSpecified,
                    state: Arc::clone(successor),
                    trace: states.to_vec(),
                });
            }
            for (action, name) in &invariants {
                match catch_throwable(|| self.tool.is_valid_in(action, &state)) {
                    Ok(true) => {}
                    Ok(false) => {
                        return Some(Occurrence {
                            failure: Failure::Invariant(name.clone()),
                            state: Arc::clone(successor),
                            trace: states.to_vec(),
                        })
                    }
                    Err(thrown) => {
                        return Some(Occurrence {
                            failure: Failure::InvariantEval(name.clone(), message_of(&thrown)),
                            state: Arc::clone(successor),
                            trace: states.to_vec(),
                        })
                    }
                }
            }
            for (action, name) in &implied {
                let pair = (
                    State::Mut(Arc::clone(current)),
                    State::Mut(Arc::clone(successor)),
                );
                match catch_throwable(|| self.tool.is_valid(action, &pair.0, &pair.1)) {
                    Ok(true) => {}
                    Ok(false) => {
                        return Some(Occurrence {
                            failure: Failure::ActionProperty(name.clone()),
                            state: Arc::clone(successor),
                            trace: states.to_vec(),
                        })
                    }
                    Err(thrown) => {
                        return Some(Occurrence {
                            failure: Failure::ActionPropertyEval(name.clone(), message_of(&thrown)),
                            state: Arc::clone(successor),
                            trace: states.to_vec(),
                        })
                    }
                }
            }
        }
        None
    }

    /// O erro que uma avaliação lançou (`SimulationWorker.run` o embrulha com o estado corrente).
    fn thrown(
        &self,
        error: ValueError,
        state: &Arc<StateMut>,
        states: &[Arc<StateMut>],
    ) -> Occurrence {
        Occurrence {
            failure: Failure::Runtime(error),
            state: Arc::clone(state),
            trace: states.to_vec(),
        }
    }

    /// `Simulator.printSummary()`: a linha de progresso do Toolbox e o resumo.
    fn summary(&self, seed: i64, aril: i64) {
        if sink::tool() {
            sink::print_message_text_with(
                ec::TLC_PROGRESS_SIMU,
                &format!(
                    "Progress(-1) at {}: {} states generated, -1 distinct states found, -1 states left on queue.",
                    clock::now(),
                    self.generated
                ),
                &[self.generated.to_string()],
            );
        }
        sink::print_message(
            ec::TLC_STATS_SIMU,
            &[
                self.generated.to_string(),
                seed.to_string(),
                aril.to_string(),
            ],
        );
    }
}

/// O sorteio de um estado da lista (`randomState`): o índice sai de um `nextDouble`.
fn pick_state(random: &mut SimulationRandom, states: &[Arc<StateMut>]) -> Option<Arc<StateMut>> {
    if states.is_empty() {
        return None;
    }
    let index = pick_index(random, states.len());
    Some(Arc::clone(&states[index]))
}

/// `MP.printMessage(EC.TLC_PROGRESS_SIMU)` no fim: o que a thread de progresso imprime ao ser
/// encerrada, com o total de estados do instante da parada.
fn final_progress(generated: u64) {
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

/// O texto de um estado para as mensagens do simulador (`curState.toString()`), sem que uma falha
/// dele derrube o que já foi escrito: o jar a deixaria escapar para `TLC.process`.
fn state_text(tool: &Tool, state: &Arc<StateMut>, use_view: bool) -> String {
    tool.state_text_using(state, use_view).unwrap_or_default()
}

fn file_error_message(error: &std::io::Error) -> String {
    let text = error.to_string();
    match error.raw_os_error() {
        Some(code) => text
            .strip_suffix(&format!(" (os error {code})"))
            .unwrap_or(&text)
            .to_string(),
        None => text,
    }
}

/// `e.getMessage()` de uma exceção de Java: a mensagem do erro de valor ou a do pânico.
fn message_of(thrown: &Thrown) -> String {
    match thrown {
        Thrown::Error(error) => error.message.clone(),
        Thrown::Panic(payload) => java_message(payload.as_ref()),
    }
}

/// O que `TLC.process` faz com uma exceção que escapou do simulador.
fn escaped(thrown: Thrown) -> i32 {
    match thrown {
        Thrown::Error(error) => report::escaped(&error),
        Thrown::Panic(payload) => report::unexpected_exception(
            &java_class_of_panic(payload.as_ref()),
            Some(&java_message(payload.as_ref())),
        ),
    }
}
