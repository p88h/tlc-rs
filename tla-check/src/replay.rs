//! Refazer um estado do traço: o jar guarda só a impressão digital de cada estado e, na hora de mostrar o contraexemplo, gera de novo os estados e fica com o primeiro que combina.
//!
//! Derivado de `tlc2/tool/impl/Tool.java (getState)` do TLA+ Tools, tag v1.7.4 (commit 5a47802b). Licença MIT do original: veja
//! NOTICE.

use std::sync::Arc;
use tla_eval::lock::lock;

use tla_eval::dump::trace_location;
use tla_eval::state::{State, StateMut};
use tla_eval::tool::{StateFunctor, Tool};
use tla_value::error::VResult;

/// O cabeçalho de um estado inicial no traço.
pub const INITIAL_INFO: &str = "<Initial predicate>";

/// Um estado refeito e o cabeçalho que o traço mostra: `<Initial predicate>` ou a localização da
/// ação que o produziu.
pub struct Replayed {
    pub state: Arc<StateMut>,
    pub info: String,
}

/// `getState(fp)`: o primeiro estado inicial com essa impressão digital. Como o jar, continua a
/// gerar os estados iniciais depois de achar (os efeitos de `Print` se repetem) e não deixa um
/// achado posterior substituir o primeiro.
pub fn initial_by_fingerprint(tool: &Tool, fingerprint: u64) -> VResult<Option<Replayed>> {
    let mut finder = InitFinder {
        tool,
        fingerprint,
        found: None,
    };
    tool.get_init_states(&mut finder)?;
    Ok(finder.found.map(|state| Replayed {
        state,
        info: INITIAL_INFO.to_string(),
    }))
}

/// `getState(fp, s)`: o primeiro sucessor de `pred` com essa impressão digital, na ordem das ações
/// e dos sucessores.
pub fn next_by_fingerprint(
    tool: &Tool,
    fingerprint: u64,
    pred: &Arc<StateMut>,
    level: u32,
) -> VResult<Option<Replayed>> {
    find_next(tool, Wanted::Fingerprint(fingerprint), pred, level)
}

/// `getState(s1, s)`: o primeiro sucessor de `pred` igual a `target`.
pub fn next_equal_to(
    tool: &Tool,
    target: &Arc<StateMut>,
    pred: &Arc<StateMut>,
    level: u32,
) -> VResult<Option<Replayed>> {
    find_next(tool, Wanted::Equal(target), pred, level)
}

enum Wanted<'a> {
    Fingerprint(u64),
    Equal(&'a Arc<StateMut>),
}

struct InitFinder<'a> {
    tool: &'a Tool,
    fingerprint: u64,
    found: Option<Arc<StateMut>>,
}

impl StateFunctor for InitFinder<'_> {
    fn add_state(&mut self, state: Arc<StateMut>) -> VResult<()> {
        if self.found.is_none() && self.tool.state_fingerprint(&state)? == self.fingerprint {
            self.found = Some(state);
        }
        Ok(())
    }
}

/// Percorre as ações na ordem; de cada uma gera todos os sucessores (o jar monta o vetor inteiro
/// antes de olhar) e fica com o primeiro que combina.
fn find_next(
    tool: &Tool,
    wanted: Wanted,
    pred: &Arc<StateMut>,
    level: u32,
) -> VResult<Option<Replayed>> {
    // `IdThread.setCurrentState(s)`: o sorteio recomeça da impressão digital do estado de origem,
    // e `TLCGet("level")` vale o nível dele.
    tla_eval::modules::set_current_state(Some((
        tla_eval::modules::StateId::from_state(pred),
        tool.state_fingerprint(pred)?,
        level,
    )));
    let state = State::Mut(Arc::clone(pred));
    let actions = lock(&tool.spec).actions.clone();
    for action in &actions {
        for successor in tool.get_next_states_of_action(action, &state)? {
            let matches = match &wanted {
                Wanted::Fingerprint(fp) => tool.state_fingerprint(&successor)? == *fp,
                Wanted::Equal(target) => states_equal(&successor, target)?,
            };
            if matches {
                return Ok(Some(Replayed {
                    state: successor,
                    info: trace_location(tool, action),
                }));
            }
        }
    }
    Ok(None)
}

/// O estado da posição `location` do traço, refeito a partir dos estados iniciais (o mesmo caminho
/// que `print_trace` percorre para montar um contraexemplo). Um ponto de checagem guarda só as
/// impressões digitais; a fila recuperada volta por aqui.
pub fn state_at(
    tool: &Tool,
    trace: &crate::store::TraceLog,
    location: usize,
) -> VResult<Option<Arc<StateMut>>> {
    let mut chain = trace.ancestors(location);
    chain.push(trace.record(location).fingerprint);
    let mut state: Option<Arc<StateMut>> = None;
    for (index, fingerprint) in chain.iter().enumerate() {
        state = match &state {
            None => initial_by_fingerprint(tool, *fingerprint)?.map(|step| step.state),
            Some(previous) => next_by_fingerprint(tool, *fingerprint, previous, index as u32)?
                .map(|step| step.state),
        };
        if state.is_none() {
            return Ok(None);
        }
    }
    Ok(state)
}

/// `TLCStateMut.equals`: as mesmas variáveis com valores iguais.
fn states_equal(a: &StateMut, b: &StateMut) -> VResult<bool> {
    let (left, right) = (a.values(), b.values());
    if left.len() != right.len() {
        return Ok(false);
    }
    for (x, y) in left.iter().zip(right.iter()) {
        match (x, y) {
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
}
