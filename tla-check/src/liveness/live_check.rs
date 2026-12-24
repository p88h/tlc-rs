//! O verificador de liveness: aceitação sobre os SCCs do produto estado×tableau.
//!
//! Derivado de `LiveWorker.checkComponent` e `LiveCheck1`, tag v1.7.4. Licença MIT: NOTICE.

use super::be_graph::BEGraph;
use super::bt_graph::{from_behavior, product, BTGraph};
use super::compact_check::check_compact_solution;
use super::compact_graph::CompactBehaviorGraph;
use super::compact_product::walk_compact_product;
use super::ext_temporal::check_ext_pem;
use super::ext_views::{build_ext_be_product, BEGraphView};
use super::late_states::LateStates;
use super::pem::PossibleErrorModel;
use super::solution::OrderOfSolution;
use super::tb_graph::TBGraph;
use super::LiveExpr;

/// O contraexemplo: a ordem de solução, o componente do produto e os estados do
/// comportamento que o formam.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Counterexample {
    pub solution: usize,
    pub component: Vec<usize>,
    pub states: Vec<usize>,
    /// As impressões digitais do comportamento: prefixo do inicial até o SCC e o ciclo de volta.
    pub path: Vec<u64>,
    /// A impressão digital do nó de partida do SCC (o alvo do "back to state" do traço).
    pub cycle_start: u64,
    /// O ciclo fecha com um passo de stuttering (o jar imprime `State N: Stuttering`).
    pub stuttering: bool,
    /// Número (1-based) do estado de partida do ciclo no traço impresso.
    pub cycle_position: usize,
}

/// `LiveWorker` em memória: percorre as ordens de solução na ordem e devolve o primeiro
/// componente em que um dos PEMs se satisfaz.
pub struct LiveWorker {
    solutions: Vec<OrderOfSolution>,
}

impl LiveWorker {
    pub fn new(solutions: Vec<OrderOfSolution>) -> LiveWorker {
        LiveWorker { solutions }
    }

    pub fn solutions(&self) -> &[OrderOfSolution] {
        &self.solutions
    }

    pub fn is_empty(&self) -> bool {
        self.solutions.is_empty()
    }

    pub fn check(&self, behavior: &BEGraph) -> Option<Counterexample> {
        self.check_partial(behavior, true)
    }

    /// `final_check=false` é a checagem periódica: um componente só vale se todos os nós dele já
    /// foram expandidos (o jar exige o `isDone` do nó de partida).
    pub fn check_partial(&self, behavior: &BEGraph, final_check: bool) -> Option<Counterexample> {
        (0..self.solutions.len())
            .find_map(|index| self.check_solution(index, behavior, final_check))
    }
    pub fn check_compact_solution(
        &self,
        index: usize,
        behavior: &CompactBehaviorGraph,
        final_check: bool,
    ) -> Option<Counterexample> {
        self.check_compact_solution_with(index, behavior, final_check, None)
    }

    pub(crate) fn check_compact_solution_with(
        &self,
        index: usize,
        behavior: &CompactBehaviorGraph,
        final_check: bool,
        late: Option<&mut dyn LateStates>,
    ) -> Option<Counterexample> {
        let solution = &self.solutions[index];
        check_compact_solution(index, solution, behavior, final_check, late)
    }

    pub(crate) fn walk_compact_product(
        &self,
        index: usize,
        behavior: &CompactBehaviorGraph,
        late: &mut dyn LateStates,
    ) {
        let solution = &self.solutions[index];
        if let Some(tableau) = solution.tableau() {
            let state_bin = solution.state_bin();
            walk_compact_product(behavior, index, tableau, state_bin, late);
        }
    }

    pub fn check_solution(
        &self,
        index: usize,
        behavior: &BEGraph,
        final_check: bool,
    ) -> Option<Counterexample> {
        let solution = &self.solutions[index];
        let graph = match solution.tableau() {
            Some(tableau) => product(behavior, tableau, solution.state_bin()),
            None => from_behavior(behavior),
        };
        for pem in solution.pems() {
            if !pem.always_action.is_empty() || !pem.even_action.is_empty() {
                let found = if let Some(tableau) = solution.tableau() {
                    let view = build_ext_be_product(behavior, tableau, solution.state_bin());
                    check_ext_pem(index, solution, &view, pem, final_check)
                } else {
                    let view = BEGraphView::new(behavior);
                    check_ext_pem(index, solution, &view, pem, final_check)
                };
                if let Some(cex) = found {
                    return Some(cex);
                }
                continue;
            }
            // O jar desce o DFS de Tarjan e devolve o primeiro SCC contraexemplo na ordem em que
            // o encontra; o início do traço é a raiz desse SCC.
            let Some((component, start)) = graph.first_counterexample(
                pem,
                behavior,
                solution.tableau(),
                solution.promises(),
                !final_check,
            ) else {
                continue;
            };
            let prefix = graph.prefix_to(start, behavior);
            let (path, stuttering, cycle_position) = behavior_path(
                &graph,
                behavior,
                &component,
                start,
                &prefix,
                pem,
                solution.promises(),
                solution.tableau(),
            );
            return Some(Counterexample {
                solution: index,
                component: component.clone(),
                states: component
                    .iter()
                    .map(|&node| graph.node(node).state)
                    .collect(),
                path,
                cycle_start: behavior.node(graph.node(start).state).fp,
                stuttering,
                cycle_position,
            });
        }
        None
    }
}

/// O comportamento do contraexemplo em impressões digitais: o prefixo do inicial até o SCC e o
/// ciclo que satisfaz o PEM (sem repetir o nó de volta, que vira o marcador do fim). Duas digitais
/// iguais seguidas viram uma só, como no jar.
/// Oito argumentos: o caminho depende do grafo, do comportamento, do componente, do início e do
/// prefixo, além do PEM, das promessas e do tableau.
#[allow(clippy::too_many_arguments)]
fn behavior_path(
    graph: &BTGraph,
    behavior: &BEGraph,
    component: &[usize],
    start: usize,
    prefix: &[u64],
    pem: &PossibleErrorModel,
    promises: &[LiveExpr],
    tableau: Option<&TBGraph>,
) -> (Vec<u64>, bool, usize) {
    let fingerprint = |node: usize| behavior.node(graph.node(node).state).fp;
    // Prefixo: `dg.getPath`, em impressões digitais. O traço colapsa as contíguas iguais (o
    // caminho do jar pode repetir a impressão digital de um nó para o seguinte, mudando só o
    // tableau).
    let mut path: Vec<u64> = Vec::with_capacity(prefix.len());
    for &value in prefix {
        if path.last() != Some(&value) {
            path.push(value);
        }
    }
    // O número (1-based) do estado de partida do ciclo no traço é o do último estado do prefixo;
    // o jar usa o `stateNumber` do `TLCStateInfo`, não uma busca pela impressão digital.
    let cycle_position = path.len();
    let cycle_start = fingerprint(start);
    match graph.jar_cycle(component, start, pem, promises, tableau, behavior) {
        Some(cycle) => {
            for value in cycle.into_iter().skip(1) {
                if path.last() != Some(&value) {
                    path.push(value);
                }
            }
        }
        None => {
            // Sem passeio fechado (não deveria, num componente que é contraexemplo): o cobridor
            // de caminhos mínimos garante um ciclo válido.
            let cycle = graph.cycle_covering(component, start, pem, promises, tableau, behavior);
            for &node in cycle.iter().skip(1).take(cycle.len().saturating_sub(2)) {
                let value = fingerprint(node);
                if path.last() != Some(&value) {
                    path.push(value);
                }
            }
        }
    }
    // O marcador do jar: se o último estado impresso é o de partida, o ciclo fecha por stuttering.
    let stuttering = path.last() == Some(&cycle_start);
    (path, stuttering, cycle_position)
}

#[cfg(test)]
mod tests {
    use tla_eval::context::Context;
    use tla_sema::graph::Nid;

    use super::super::solution::process_liveness;
    use super::super::LiveExpr;
    use super::*;

    fn state(value: u32) -> LiveExpr {
        LiveExpr::State(Nid(value), Context::empty(), 0, None)
    }

    /// A ordem de solução sem tableau de `[]<>(state 1)`, que vira um só PEM de estado.
    fn state_solution() -> LiveWorker {
        let temporal = LiveExpr::All(Box::new(LiveExpr::Even(Box::new(state(1)))));
        LiveWorker::new(process_liveness(&temporal).expect("solução bem formada"))
    }

    fn cycle(checks: &[&[bool]]) -> BEGraph {
        let mut behavior = BEGraph::new();
        let first = behavior.find_or_add(10, -1);
        let second = behavior.find_or_add(20, -1);
        for (index, values) in checks.iter().enumerate() {
            let node = if index == 0 { first } else { second };
            behavior.node_mut(node).set_checks(values);
        }
        behavior
            .node_mut(first)
            .add_instance(20, -1, Vec::new(), Vec::new());
        behavior
            .node_mut(second)
            .add_instance(10, -1, Vec::new(), Vec::new());
        behavior.add_init_node(first);
        behavior
    }

    /// A checagem periódica não pode fechar componente com nó ainda não expandido.
    #[test]
    fn a_partial_check_ignores_components_with_undone_nodes() {
        let worker = state_solution();
        let mut behavior = cycle(&[&[true], &[false]]);
        assert_eq!(worker.check_partial(&behavior, false), None);
        for node in 0..behavior.nodes().len() {
            behavior.set_done(node);
        }
        assert!(worker.check_partial(&behavior, false).is_some());
    }
    #[test]
    fn a_cycle_without_the_state_check_is_not_a_counterexample() {
        let worker = state_solution();
        assert_eq!(worker.check(&cycle(&[&[false], &[false]])), None);
    }

    #[test]
    fn a_cycle_with_the_state_check_is_a_counterexample() {
        let worker = state_solution();
        let found = worker
            .check(&cycle(&[&[false], &[true]]))
            .expect("o ciclo quebra a propriedade");
        assert_eq!(found.solution, 0);
        assert_eq!(found.states, vec![1, 0]);
        // Prefixo (inicial -> SCC) mais o passeio do jar, que para no nó onde a condição se
        // completa; o nó de volta vira o marcador, não um estado.
        assert_eq!(found.path, vec![10, 20]);
        assert!(!found.stuttering);
        assert_eq!(found.cycle_position, 1);
        assert_eq!(found.component.len(), 2);
    }

    /// Com a condição já satisfeita no nó de partida o passeio não anda: o jar imprime só o
    /// prefixo e o marcador `Stuttering` (`LiveWorker.printTrace`, `postfix` vazio).
    #[test]
    fn a_component_whose_start_satisfies_the_check_ends_in_a_stuttering_marker() {
        let worker = state_solution();
        let found = worker
            .check(&cycle(&[&[true], &[false]]))
            .expect("o ciclo quebra a propriedade");
        assert_eq!(found.path, vec![10]);
        assert!(found.stuttering);
        assert_eq!(found.cycle_position, 1);
    }

    #[test]
    fn a_singleton_without_a_self_loop_is_not_a_counterexample() {
        let worker = state_solution();
        let mut behavior = BEGraph::new();
        let only = behavior.find_or_add(10, -1);
        behavior.node_mut(only).set_checks(&[true]);
        behavior.add_init_node(only);
        assert_eq!(worker.check(&behavior), None);
    }

    #[test]
    fn an_worker_without_solutions_finds_nothing() {
        let mut behavior = BEGraph::new();
        let only = behavior.find_or_add(10, -1);
        behavior
            .node_mut(only)
            .add_instance(10, -1, Vec::new(), Vec::new());
        assert!(LiveWorker::new(Vec::new()).is_empty());
        assert_eq!(LiveWorker::new(Vec::new()).check(&behavior), None);
    }
}
