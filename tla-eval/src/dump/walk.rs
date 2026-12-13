//! A busca em largura da régua: o que o verificador faz com cada estado (fila, conjunto de impressões digitais, checagens), limitada a um número de estados, e o cabeçalho com as ações, invariantes e propriedades que o processamento da especificação montou.
//!
//! Derivado de `tlc2/tool/ModelChecker.java e Worker.java` do TLA+ Tools, tag v1.7.4 (commit 5a47802b), pela sequência de checagens. Licença MIT do original: veja
//! NOTICE.

use crate::lock::lock;
use std::collections::{HashSet, VecDeque};
use std::sync::Arc;

use tla_value::error::{catch_throwable, ErrorClass, Thrown, VResult};
use tla_value::ValueError;

use super::{escape, Dump};
use crate::action::{unnamed_action, Action};
use crate::state::{State, StateMut};
use crate::tool::{NextStateFunctor, StateFunctor, Tool};

/// `Action.getLocation()`.
pub fn action_location(tool: &Tool, action: &Action) -> String {
    let location = tool.sema.location(action.display_node());
    let named = action.name != unnamed_action()
        && !tla_intern::text_of(action.name)
            .map(|text| text.is_empty())
            .unwrap_or(true);
    if named {
        format!(
            "<{} {}>",
            tla_intern::text_of(action.name).unwrap_or_default(),
            location
        )
    } else {
        format!("<Action {location}>")
    }
}

pub fn trace_location(tool: &Tool, action: &Action) -> String {
    let base = action_location(tool, action);
    if !crate::action::show_params() {
        return base;
    }
    let params = parameter_list(tool, action);
    if params.is_empty() {
        return base;
    }
    match base.split_once(' ') {
        Some((head, rest)) => format!("{head}{params} {rest}"),
        None => base,
    }
}

fn parameter_list(tool: &Tool, action: &Action) -> String {
    let Some(def) = action.op_def else {
        return String::new();
    };
    let formals = tool.sema.op_def(def).params.as_deref().unwrap_or(&[]);
    let shown: Vec<String> = formals
        .iter()
        .filter_map(|formal| action.con.lookup(*formal))
        .filter_map(|obj| obj.as_value().and_then(|value| value.text().ok()))
        .collect();
    if shown.is_empty() {
        String::new()
    } else {
        format!("({})", shown.join(","))
    }
}

/// O cabeçalho do dump: ações, invariantes, propriedades e o resultado dos `ASSUME`; depois a
/// busca. Devolve sem buscar se um `ASSUME` falha.
pub(super) fn explore(dump: &mut Dump, tool: &Tool, max_states: usize) {
    let (actions, invariants, implied_inits, implied_actions) = {
        let spec = lock(&tool.spec);
        (
            spec.actions.clone(),
            spec.invariants.clone(),
            spec.implied_inits.clone(),
            spec.implied_actions.clone(),
        )
    };
    dump.record(&format!("#actions\t{}", actions.len()));
    for (index, action) in actions.iter().enumerate() {
        let name = tla_intern::text_of(action.name)
            .map(|text| text.to_string())
            .unwrap_or_default();
        dump.record(&format!(
            "#action\t{index}\t{}\t{}",
            escape(&name),
            escape(&action_location(tool, action))
        ));
    }
    dump.record(&format!("#invariants\t{}", invariants.len()));
    for (index, (_, name)) in invariants.iter().enumerate() {
        dump.record(&format!("#invariant\t{index}\t{}", escape(name)));
    }
    dump.record(&format!("#impliedinits\t{}", implied_inits.len()));
    for (index, (_, name)) in implied_inits.iter().enumerate() {
        dump.record(&format!("#impliedinit-name\t{index}\t{}", escape(name)));
    }
    dump.record(&format!("#impliedactions\t{}", implied_actions.len()));
    for (index, (_, name)) in implied_actions.iter().enumerate() {
        dump.record(&format!("#impliedaction-name\t{index}\t{}", escape(name)));
    }
    let code = tool.check_assumptions();
    dump.record(&format!("#assume\t{code}"));
    if code != 0 {
        return;
    }
    let mut walk = Walk {
        tool,
        dump,
        max_states,
        seen: HashSet::new(),
        queue: VecDeque::new(),
        discovered: 0,
        expanded: 0,
        succs: 0,
        current_id: -1,
        actions,
        invariants: invariants.into_iter().map(|(action, _)| action).collect(),
        implied_inits: implied_inits
            .into_iter()
            .map(|(action, _)| action)
            .collect(),
        implied: implied_actions
            .into_iter()
            .map(|(action, _)| action)
            .collect(),
    };
    if walk.run_init() {
        walk.search();
    }
}

struct Walk<'a> {
    tool: &'a Tool,
    dump: &'a mut Dump,
    max_states: usize,
    seen: HashSet<u64>,
    queue: VecDeque<(Arc<StateMut>, usize)>,
    discovered: usize,
    expanded: usize,
    succs: usize,
    current_id: i64,
    actions: Vec<Action>,
    invariants: Vec<Action>,
    implied_inits: Vec<Action>,
    implied: Vec<Action>,
}

impl Walk<'_> {
    /// Os estados iniciais; `false` se a busca não deve seguir.
    fn run_init(&mut self) -> bool {
        let tool = Arc::clone(self.tool);
        let outcome = catch_throwable(|| tool.get_init_states(self));
        match outcome {
            Ok(()) => true,
            Err(thrown) => {
                self.fail("init", thrown);
                false
            }
        }
    }

    /// Uma exceção que escapou de uma fase: a interrupção da exploração é silenciosa e as outras
    /// viram `#error`.
    fn fail(&mut self, phase: &str, thrown: Thrown) {
        match thrown {
            Thrown::Error(error) if error.class == ErrorClass::Stop => {}
            Thrown::Error(error) => {
                let described = self.dump.describe(&error);
                self.dump.record(&format!("#error\t{phase}\t{described}"));
            }
            Thrown::Panic(payload) => match self.dump.describe_panic(payload.as_ref()) {
                Some(described) => self.dump.record(&format!("#error\t{phase}\t{described}")),
                None => std::panic::resume_unwind(payload),
            },
        }
    }

    /// `report(prefix, check)`: escreve o resultado de uma checagem; um erro para a exploração.
    fn report(&mut self, prefix: &str, check: impl FnOnce() -> VResult<bool>) -> VResult<()> {
        match catch_throwable(check) {
            Ok(flag) => {
                self.dump.record(&format!(
                    "{prefix}\t{}",
                    if flag { "true" } else { "false" }
                ));
                Ok(())
            }
            Err(Thrown::Error(error)) => {
                let described = self.dump.describe(&error);
                self.dump.record(&format!("{prefix}\terror\t{described}"));
                Err(ValueError::stop())
            }
            Err(Thrown::Panic(payload)) => match self.dump.describe_panic(payload.as_ref()) {
                Some(described) => {
                    self.dump.record(&format!("{prefix}\terror\t{described}"));
                    Err(ValueError::stop())
                }
                None => std::panic::resume_unwind(payload),
            },
        }
    }

    fn record_state(&mut self, state: &Arc<StateMut>, fp: &str) -> VResult<usize> {
        let id = self.discovered;
        self.discovered += 1;
        let text = self.tool.state_text(state)?;
        let shown = escape(&text);
        self.dump.record(&format!("#state\t{id}\t{fp}\t{shown}"));
        Ok(id)
    }

    fn check_invariants(&mut self, id: usize, state: &State) -> VResult<()> {
        for index in 0..self.invariants.len() {
            let tool = Arc::clone(self.tool);
            let action = self.invariants[index].clone();
            self.report(&format!("#inv\t{id}\t{index}"), || {
                tool.is_valid_in(&action, state)
            })?;
        }
        Ok(())
    }

    /// `ModelChecker.doNext` e `Worker`: expande os estados da fila na ordem de chegada.
    fn search(&mut self) {
        // Sem ações o verificador termina aqui: com a fila vazia é sucesso, com estados na fila é
        // o erro "No next state actions defined".
        if self.actions.is_empty() {
            self.dump
                .record(&format!("#no-actions\t{}", self.queue.len()));
            return;
        }
        while !self.queue.is_empty() {
            if self.discovered >= self.max_states {
                self.dump.record(&format!(
                    "#truncated\t{}\t{}",
                    self.expanded,
                    self.queue.len()
                ));
                return;
            }
            let (current, id) = self.queue.pop_front().expect("a fila não está vazia");
            self.current_id = id as i64;
            self.dump.record(&format!("#expand\t{id}"));
            self.succs = 0;
            let tool = Arc::clone(self.tool);
            let state = State::Mut(current);
            if let Err(thrown) = catch_throwable(|| tool.get_next_states(self, &state)) {
                self.fail("next", thrown);
                return;
            }
            self.expanded += 1;
            self.dump.record(&format!("#succs\t{id}\t{}", self.succs));
        }
        self.dump.record(&format!(
            "#complete\t{}\t{}",
            self.discovered, self.expanded
        ));
    }
}

impl StateFunctor for Walk<'_> {
    /// Um estado inicial (`ModelChecker.DoInitFunctor`).
    fn add_state(&mut self, state: Arc<StateMut>) -> VResult<()> {
        if self.discovered >= self.max_states {
            self.dump
                .record(&format!("#truncated\tinit\t{}", self.discovered));
            return Err(ValueError::stop());
        }
        let current = State::Mut(Arc::clone(&state));
        if !self.tool.is_good_state(&current) {
            self.dump.record("#init\t-\tillegal\t0\t-");
            return Err(ValueError::stop());
        }
        let in_model = self.tool.is_in_model(&current)?;
        let mut fresh = true;
        let mut fp = "-".to_string();
        if in_model {
            let value = self.tool.state_fingerprint(&state)?;
            fp = format!("{value:016x}");
            fresh = self.seen.insert(value);
        }
        self.dump.record(&format!(
            "#init\t{fp}\tgood\t{}\t{}",
            u8::from(in_model),
            if fresh { "new" } else { "dup" }
        ));
        if fresh {
            let id = self.record_state(&state, &fp)?;
            if in_model {
                self.queue.push_back((Arc::clone(&state), id));
            }
            self.check_invariants(id, &current)?;
            for index in 0..self.implied_inits.len() {
                let tool = Arc::clone(self.tool);
                let action = self.implied_inits[index].clone();
                self.report(&format!("#impliedinit\t{id}\t{index}"), || {
                    tool.is_valid_in(&action, &current)
                })?;
            }
        }
        Ok(())
    }
}

impl NextStateFunctor for Walk<'_> {
    /// Um sucessor (`Worker.addElement`).
    fn add_next(
        &mut self,
        current: &State,
        action: &Action,
        successor: Arc<StateMut>,
    ) -> VResult<()> {
        self.succs += 1;
        let succ = State::Mut(Arc::clone(&successor));
        if !self.tool.is_good_state(&succ) {
            self.dump.record(&format!(
                "#succ\t{}\t{}\t-\tillegal\t0\t-",
                self.current_id, action.id
            ));
            return Err(ValueError::stop());
        }
        let in_model = self.tool.is_in_model(&succ)? && self.tool.is_in_actions(current, &succ)?;
        let mut fresh = true;
        let mut fp = "-".to_string();
        if in_model {
            let value = self.tool.state_fingerprint(&successor)?;
            fp = format!("{value:016x}");
            fresh = self.seen.insert(value);
        }
        self.dump.record(&format!(
            "#succ\t{}\t{}\t{fp}\tgood\t{}\t{}",
            self.current_id,
            action.id,
            u8::from(in_model),
            if fresh { "new" } else { "dup" }
        ));
        let mut id = 0;
        if fresh {
            id = self.record_state(&successor, &fp)?;
            self.check_invariants(id, &succ)?;
        }
        for index in 0..self.implied.len() {
            let tool = Arc::clone(self.tool);
            let implied = self.implied[index].clone();
            let current_id = self.current_id;
            self.report(&format!("#implied\t{current_id}\t{index}"), || {
                tool.is_valid(&implied, current, &succ)
            })?;
        }
        if in_model && fresh {
            self.queue.push_back((successor, id));
        }
        Ok(())
    }
}
