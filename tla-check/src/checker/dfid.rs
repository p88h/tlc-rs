//! A busca em profundidade com aprofundamento iterativo (`-dfid`): os estados iniciais, o laço dos
//! níveis e, em cada nível, uma busca em profundidade até ele, na ordem e com os textos do jar.
//!
//! Derivado de `tlc2/tool/DFIDModelChecker.java`, `DFIDWorker.java` e
//! `tlc2/tool/fp/dfid/MemFPIntSet.java` do TLA+ Tools, tag v1.7.4 (commit 5a47802b). Licença MIT
//! do original: veja NOTICE.
//!
//! O conjunto de impressões digitais guarda, além da impressão, o nível em que o estado foi visto
//! e dois bits (`DONE` e `LEVELED`); é isso que decide se um sucessor continua no nível seguinte.
//! O jar sorteia a ordem (semente do relógio) e aqui a ordem é a de geração: um estado com mais de
//! um sucessor pode ser explorado em ordem diferente, e os totais do nível podem divergir só por
//! isso (a spec de um sucessor por estado, como a dos casos dirigidos, não diverge).

use std::collections::HashMap;
use std::sync::Arc;
use tla_eval::lock::lock;

use tla_eval::state::{State, StateMut};
use tla_eval::tool::NextStateFunctor;
use tla_msg::{ec, sink};
use tla_value::error::{catch_throwable, Thrown, VResult};
use tla_value::ValueError;

use crate::report;

use super::thrown;
use super::{Checker, Entry, InitEnd};

/// `FPIntSet.DONE`: o estado e todos os filhos já foram explorados.
const DONE: u32 = 1;
/// `FPIntSet.LeveledMask`: o bit que diz que o estado foi nivelado no nível corrente.
const LEVELED_MASK: u32 = 2;
/// `FPIntSet.NEW`: o estado não estava no conjunto.
const NEW: u32 = 0;

/// O conjunto de impressões digitais do DFID: `MemFPIntSet` com o nível global `Level`/`Leveled`.
pub(crate) struct Levels {
    status: HashMap<u64, u32>,
    /// `FPIntSet.Level`: o nível corrente (começa em 1, como no jar).
    level: u32,
    /// `FPIntSet.Leveled`: alterna entre 0 e 2 a cada nível.
    leveled: u32,
}

impl Levels {
    pub(crate) fn new() -> Levels {
        Levels {
            status: HashMap::new(),
            level: 1,
            leveled: 0,
        }
    }

    /// `FPIntSet.incLevel`: o nível seguinte e a alternância do bit `Leveled`.
    fn inc_level(&mut self) {
        self.level += 1;
        self.leveled = 2 - self.leveled;
    }

    /// `setStatus(fp, NEW)` no `doInit`: insere o estado inicial no nível 1.
    fn insert_initial(&mut self, fingerprint: u64) {
        self.status
            .entry(fingerprint)
            .or_insert((1 << 2) | self.leveled | NEW);
    }

    /// `setStatus(fp, status)`: insere no nível corrente ou devolve o estado antigo.
    fn set_status(&mut self, fingerprint: u64, status: u32) -> u32 {
        match self.status.get_mut(&fingerprint) {
            Some(current) => {
                let old = *current;
                *current |= status;
                old
            }
            None => {
                self.status
                    .insert(fingerprint, (self.level << 2) | self.leveled | status);
                NEW
            }
        }
    }

    /// `getStatus`.
    fn get(&self, fingerprint: u64) -> u32 {
        self.status.get(&fingerprint).copied().unwrap_or(NEW)
    }

    /// `setLeveled`: o estado já foi explorado neste nível.
    fn set_leveled(&mut self, fingerprint: u64) {
        if let Some(status) = self.status.get_mut(&fingerprint) {
            *status = (*status & !LEVELED_MASK) | self.leveled;
        }
    }

    /// `isCompleted(status)`.
    fn is_completed(&self, status: u32) -> bool {
        status & LEVELED_MASK == self.leveled || status & DONE == DONE
    }

    /// `isLeaf(status)`.
    fn is_leaf(&self, status: u32) -> bool {
        status == NEW || status >> 2 == self.level
    }

    fn get_level(status: u32) -> u32 {
        status >> 2
    }

    /// `checkFPs`: a menor distância entre duas impressões guardadas, como o `MemFPIntSet` a
    /// calcula (as duas metades da impressão lidas como `int`, e o `|` que estende o sinal da
    /// metade baixa, como no jar).
    fn check_fps(&self) -> i64 {
        let mut distance = i64::MAX;
        for &fingerprint in self.status.keys() {
            let x = split(fingerprint);
            for &other in self.status.keys() {
                if other <= fingerprint {
                    continue;
                }
                let y = split(other);
                let pair = (x > y).then(|| x - y).or_else(|| Some(y - x));
                if let Some(pair) = pair {
                    if pair >= 0 {
                        distance = distance.min(pair);
                    }
                }
            }
        }
        distance
    }
}

/// `(long)high << 32 | low`: a metade baixa entra com sinal estendido, como no `checkFPs` do jar.
fn split(fingerprint: u64) -> i64 {
    let high = (fingerprint >> 32) as u32 as i32 as i64;
    let low = fingerprint as u32 as i32 as i64;
    high << 32 | low
}

/// Um estado na pilha do DFS de um nível: o estado, a impressão, o nível da pilha e os sucessores
/// ainda não explorados.
struct Frame {
    entry: Entry,
    fingerprint: u64,
    /// `succStateStack[curLevel-1]` com as impressões, na ordem de geração.
    successors: Vec<(Arc<StateMut>, u64)>,
}

impl Checker {
    /// O `modelCheckImpl` do `DFIDModelChecker`, depois das guardas de worker e de liveness (que
    /// ficam em `run.rs`, onde o erro sai antes de qualquer estado).
    pub(crate) fn dfid_model_check(&mut self, max: i32) -> i32 {
        if self
            .liveness
            .as_ref()
            .is_some_and(|liveness| liveness.is_empty())
        {
            self.leave_metadir = true;
            return sink::print_error(ec::TLC_LIVE_FORMULA_TAUTOLOGY, &[]);
        }
        let assumptions = self.tool.check_assumptions();
        if assumptions != ec::NO_ERROR {
            self.leave_metadir = true;
            return assumptions;
        }
        // O DFID não imprime `Computing initial states...`: o `doInit` dele vai direto à linha
        // `TLC_INIT_GENERATED4` (`DFIDModelChecker.java:105-132`).
        match self.do_init() {
            InitEnd::Returned(code) if code != ec::NO_ERROR => return code,
            InitEnd::Returned(_) => {}
            InitEnd::Thrown(thrown) if thrown::is_limit(&thrown) => {
                return self.stopped_by_limit_now()
            }
            InitEnd::Thrown(thrown) => return self.init_failed(thrown),
        }
        report::initial_states_generated_dfid(self.total_generated(), self.fps.len());
        let initials = self.dfid_initials();
        if lock(&self.tool.spec).actions.is_empty() {
            self.dfid_report_success();
            self.print_summary_dfid(true);
            return ec::NO_ERROR;
        }
        let mut result = ec::GENERAL;
        let mut terminated = false;
        for level in 2..=max {
            if terminated {
                if self.error.is_none() {
                    result = ec::NO_ERROR;
                    self.dfid_report_success();
                }
                break;
            }
            report::starting_level(level, self.total_generated(), self.fps.len());
            self.levels.inc_level();
            self.done = false;
            let more_level = self.dfid_run_level(level, &initials);
            if self.stopped_by_limit {
                return self.stopped_by_limit_now();
            }
            if self.error.is_some() {
                result = self.error_code;
                break;
            }
            // `setStop(2)` (a exceção do worker) ou o fim dos níveis de um worker: nos dois
            // casos o jar considera o espaço completo na volta seguinte ao laço.
            terminated = !more_level;
            result = ec::NO_ERROR;
        }
        self.print_summary_dfid(result == ec::NO_ERROR);
        result
    }

    /// Os estados iniciais distintos, tirados da fila que o `doInit` encheu: no DFID eles são a
    /// lista `theInitStates` do jar, e a fila não existe.
    fn dfid_initials(&mut self) -> Vec<Entry> {
        let mut initials = Vec::new();
        while let Some(entry) = self.queue.dequeue() {
            if let Ok(fingerprint) = self.tool.state_fingerprint(&entry.state) {
                self.levels.insert_initial(fingerprint);
            }
            initials.push(entry);
        }
        self.publish();
        initials
    }

    /// O `DFIDWorker.run` de um worker no nível `level`: para cada inicial ainda não completado,
    /// uma busca em profundidade até `level`. Devolve `moreLevel`.
    fn dfid_run_level(&mut self, level: i32, initials: &[Entry]) -> bool {
        let mut more_level = false;
        for initial in initials {
            let fingerprint = self.tool.state_fingerprint(&initial.state).unwrap_or(0);
            if self.done || self.levels.is_completed(self.levels.get(fingerprint)) {
                continue;
            }
            let mut stack = vec![Frame {
                entry: initial.clone(),
                fingerprint,
                successors: Vec::new(),
            }];
            if !self.dfid_expand(&mut stack, 0, false) {
                more_level = true;
            }
            let mut current = 0usize;
            let mut leaf = false;
            while !self.done && !leaf {
                match next_successor(&mut stack[current], (current + 1) as u32, &self.levels) {
                    Some((state, fp)) => {
                        // O `stateStack[curLevel]` do jar é sobrescrito: a pilha é o caminho.
                        stack.truncate(current + 1);
                        stack.push(Frame {
                            entry: Entry {
                                state,
                                loc: 0,
                                fingerprint: fp,
                                level: (current + 2) as u32,
                            },
                            fingerprint: fp,
                            successors: Vec::new(),
                        });
                        current += 1;
                        leaf = current as i32 >= level - 1;
                        if !self.dfid_expand(&mut stack, current, leaf) {
                            more_level = true;
                        }
                    }
                    None => {
                        self.levels.set_leveled(stack[current].fingerprint);
                        if current == 0 {
                            break;
                        }
                        current -= 1;
                    }
                }
            }
            if self.done {
                break;
            }
        }
        more_level
    }

    /// O `doNext` do jar para o estado da pilha em `at`: gera os sucessores, guarda os que ainda
    /// não foram completados neste nível, checa invariantes, propriedades de ação e deadlock e
    /// marca o estado como `DONE` quando todos os filhos já estão. Devolve `allSuccNonLeaf`.
    fn dfid_expand(&mut self, stack: &mut [Frame], at: usize, is_leaf: bool) -> bool {
        let tool = Arc::clone(&self.tool);
        let entry = stack[at].entry.clone();
        let fingerprint = stack[at].fingerprint;
        let before = self.generated;
        let path: Vec<Entry> = stack[..=at]
            .iter()
            .map(|frame| frame.entry.clone())
            .collect();
        let (all_succ_done, all_succ_non_leaf, successors, failed) = {
            let mut adapter = DfidNext {
                checker: &mut *self,
                path: path.clone(),
                fingerprint,
                successors: Vec::new(),
                all_succ_done: true,
                all_succ_non_leaf: true,
                cause: None,
            };
            let outcome = catch_throwable(|| {
                let state = State::Mut(Arc::clone(&entry.state));
                tool.get_next_states(&mut adapter, &state)
            });
            (
                adapter.all_succ_done,
                adapter.all_succ_non_leaf,
                adapter.successors,
                outcome.err().or(adapter.cause),
            )
        };
        if let Some(error) = failed {
            // O laço do worker termina: o jar guarda `curState` no erro e sai do `run`.
            if thrown::is_limit(&error) {
                self.stopped_by_limit = true;
            } else if !thrown::is_stop(&error) {
                if thrown::is_eval_or_runtime(&error) {
                    if let Err(second) = self.dfid_failed(&path, &error) {
                        panic!("o traço da falha não pôde ser refeito: {}", second.message);
                    }
                } else {
                    self.unexpected_failure(&entry, &error, false);
                }
            }
            stack[at].successors = successors;
            self.done = true;
            return all_succ_non_leaf;
        }
        stack[at].successors = successors;
        if self.check_deadlock && before == self.generated {
            if let Err(error) = self.dfid_set_err(&path, None, ec::TLC_DEADLOCK_REACHED, None) {
                panic!(
                    "o traço do deadlock não pôde ser refeito: {}",
                    error.message
                );
            }
        }
        if all_succ_done || (is_leaf && all_succ_non_leaf) {
            self.levels.set_status(fingerprint, DONE);
        }
        all_succ_non_leaf
    }

    /// `reportSuccess()` do `DFIDModelChecker`: sempre as duas estimativas, da distância mínima
    /// entre as impressões guardadas.
    fn dfid_report_success(&self) {
        report::success_dfid(
            self.fps.len(),
            self.total_generated(),
            self.levels.check_fps(),
        );
    }

    /// `DFIDModelChecker.printSummary`: a cobertura (quando pedida), a linha de progresso do modo
    /// `-tool` e os totais, que no DFID não têm fila, profundidade nem grau de saída.
    fn print_summary_dfid(&self, _success: bool) {
        if self.coverage {
            tla_eval::coverage::report();
        }
        if self.tool_mode {
            report::progress_dfid(self.total_generated(), self.fps.len());
        }
        report::totals_dfid(self.total_generated(), self.fps.len());
    }
}

/// `getNext`: o primeiro sucessor que ainda não foi completado neste nível e cujo nível é maior
/// que o da pilha; os anteriores que não servem saem do conjunto, como no jar.
fn next_successor(
    frame: &mut Frame,
    cur_level: u32,
    levels: &Levels,
) -> Option<(Arc<StateMut>, u64)> {
    let at = 0;
    while at < frame.successors.len() {
        let status = levels.get(frame.successors[at].1);
        if !levels.is_completed(status) && cur_level < Levels::get_level(status) {
            return Some(frame.successors.remove(at));
        }
        // O `getNext` do jar tira do conjunto o sucessor que não serve e segue a varredura.
        frame.successors.remove(at);
    }
    None
}

/// `DFIDModelChecker.doNext` como quem recebe cada sucessor: atualiza o conjunto com o nível,
/// guarda os sucessores ainda não completados e faz as checagens de invariante e de ação.
struct DfidNext<'a> {
    checker: &'a mut Checker,
    /// A pilha do DFS até o estado que está sendo expandido, para o traço do erro.
    path: Vec<Entry>,
    /// A impressão digital do estado expandido, para a aresta do `-dump`.
    fingerprint: u64,
    successors: Vec<(Arc<StateMut>, u64)>,
    all_succ_done: bool,
    all_succ_non_leaf: bool,
    cause: Option<Thrown>,
}

impl NextStateFunctor for DfidNext<'_> {
    fn add_next(
        &mut self,
        current: &State,
        action: &tla_eval::action::Action,
        successor: Arc<StateMut>,
    ) -> VResult<()> {
        self.checker.generated += 1;
        match catch_throwable(|| self.add_element(current, action, &successor)) {
            Ok(()) => Ok(()),
            Err(error) => {
                self.cause = Some(error);
                Err(ValueError::stop())
            }
        }
    }
}

impl DfidNext<'_> {
    /// O corpo do laço do jar para um sucessor.
    fn add_element(
        &mut self,
        current: &State,
        action: &tla_eval::action::Action,
        successor: &Arc<StateMut>,
    ) -> VResult<()> {
        let tool = Arc::clone(&self.checker.tool);
        let succ = State::Mut(Arc::clone(successor));
        if !tool.is_good_state(&succ) {
            self.checker
                .dfid_set_err_incomplete(&self.path, successor, action)?;
            return Err(ValueError::stop());
        }
        let in_model = tool.is_in_model(&succ)? && tool.is_in_actions(current, &succ)?;
        let mut status = NEW;
        if in_model {
            let fingerprint = tool.state_fingerprint(successor)?;
            status = self.checker.levels.set_status(fingerprint, NEW);
            self.checker.fps.put(fingerprint);
            self.all_succ_done &= status & DONE == DONE;
            self.all_succ_non_leaf &= !self.checker.levels.is_leaf(status);
            if !self.checker.levels.is_completed(status) {
                self.successors.push((Arc::clone(successor), fingerprint));
            }
            // `writeState(curState, succState, status == NEW)`: o DFID não passa a ação, então a
            // aresta do grafo sai sem rótulo, e o nível do estado é o `INIT_LEVEL` do jar (o DFID
            // nunca chama `setPredecessor`), o mesmo dos iniciais.
            if let Some(writer) = self.checker.dump.as_mut() {
                let text = tool.state_text_using(successor, self.checker.use_view)?;
                writer.successor(self.fingerprint, fingerprint, &text, status == NEW, 1, None);
            }
        }
        if status == NEW {
            for (invariant, name) in self.checker.invariants.clone().iter() {
                match catch_throwable(|| tool.is_valid_in(invariant, &succ)) {
                    Ok(true) => {}
                    Ok(false) => {
                        // Com `-continue` o jar imprime o traço e segue a busca: o erro não é
                        // guardado, o sucessor já entrou no conjunto e as propriedades de ação dele
                        // não são checadas (`continue` do laço do `doNext`).
                        if self.checker.continuation {
                            self.checker.report_dfid_continue_violation(
                                &self.path,
                                successor,
                                ec::TLC_INVARIANT_VIOLATED_BEHAVIOR,
                                name,
                            )?;
                            return Ok(());
                        }
                        self.checker.dfid_set_err(
                            &self.path,
                            Some(successor),
                            ec::TLC_INVARIANT_VIOLATED_BEHAVIOR,
                            Some(name),
                        )?;
                        return Err(ValueError::stop());
                    }
                    Err(error) if thrown::is_limit(&error) => return Err(ValueError::limit()),
                    Err(error) => {
                        self.checker.dfid_eval_failed(
                            &self.path,
                            successor,
                            ec::TLC_INVARIANT_EVALUATION_FAILED,
                            name,
                            &error,
                        )?;
                        return Err(ValueError::stop());
                    }
                }
            }
        }
        for (implied, name) in self.checker.implied_actions.clone().iter() {
            match catch_throwable(|| tool.is_valid(implied, current, &succ)) {
                Ok(true) => {}
                Ok(false) => {
                    if self.checker.continuation {
                        self.checker.report_dfid_continue_violation(
                            &self.path,
                            successor,
                            ec::TLC_ACTION_PROPERTY_VIOLATED_BEHAVIOR,
                            name,
                        )?;
                        return Ok(());
                    }
                    self.checker.dfid_set_err(
                        &self.path,
                        Some(successor),
                        ec::TLC_ACTION_PROPERTY_VIOLATED_BEHAVIOR,
                        Some(name),
                    )?;
                    return Err(ValueError::stop());
                }
                Err(error) if thrown::is_limit(&error) => return Err(ValueError::limit()),
                Err(error) => {
                    self.checker.dfid_eval_failed(
                        &self.path,
                        successor,
                        ec::TLC_ACTION_PROPERTY_EVALUATION_FAILED,
                        name,
                        &error,
                    )?;
                    return Err(ValueError::stop());
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "dfid_tests.rs"]
mod tests;
