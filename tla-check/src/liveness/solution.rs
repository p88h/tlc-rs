//! Ordens de solução: do `parseLiveness` ao tableau, às promessas e aos modelos de erro.
//!
//! Derivado de `Liveness.processLiveness` e `OrderOfSolution`, tag v1.7.4. Licença MIT: NOTICE.

use tla_msg::ec;
use tla_value::{VResult, ValueError};

use super::pem::{
    add_to_bin, classify_expr_with_ext, Classification, PossibleErrorModel, MAX_EVEN_ACTIONS,
};
use super::tb_graph::TBGraph;
use super::LiveExpr;

/// `OrderOfSolution`: um tableau (ou nenhum), as promessas da cláusula e os modelos de
/// erro possíveis, cujos índices endereçam os bins de estado e de ação da solução.
#[derive(Debug, Clone)]
pub struct OrderOfSolution {
    tableau: Option<TBGraph>,
    promises: Vec<LiveExpr>,
    pems: Vec<PossibleErrorModel>,
    check_state: Vec<LiveExpr>,
    check_action: Vec<LiveExpr>,
    /// Os bits de estado do comportamento: primeiro as predicações dos PEMs, na ordem dos
    /// índices deles, e depois as folhas do tableau que ainda não estão ali.
    state_bin: Vec<LiveExpr>,
}

impl OrderOfSolution {
    pub(crate) fn from_bins(check_state: Vec<LiveExpr>, check_action: Vec<LiveExpr>) -> Self {
        let state_bin = check_state.clone();
        Self {
            tableau: None,
            promises: Vec::new(),
            pems: Vec::new(),
            check_state,
            check_action,
            state_bin,
        }
    }

    pub fn has_tableau(&self) -> bool {
        self.tableau.is_some()
    }

    pub fn tableau(&self) -> Option<&TBGraph> {
        self.tableau.as_ref()
    }

    pub fn promises(&self) -> &[LiveExpr] {
        &self.promises
    }

    pub fn pems(&self) -> &[PossibleErrorModel] {
        &self.pems
    }

    pub fn check_state(&self) -> &[LiveExpr] {
        &self.check_state
    }

    pub fn check_action(&self) -> &[LiveExpr] {
        &self.check_action
    }

    /// O bin de estado do comportamento: os índices dos PEMs continuam válidos no começo.
    pub fn state_bin(&self) -> &[LiveExpr] {
        &self.state_bin
    }
}

/// O `OSExprPem` temporário: as quatro listas que viram PEM e tableau.
#[derive(Debug, Default)]
struct Classified {
    ea_action: Vec<LiveExpr>,
    ae_state: Vec<LiveExpr>,
    ae_action: Vec<LiveExpr>,
    always_action: Vec<LiveExpr>,
    even_action: Vec<LiveExpr>,
    tfs: Vec<LiveExpr>,
}

impl Classified {
    fn push(&mut self, expr: &LiveExpr, ext_mode: bool) -> VResult<()> {
        match classify_expr_with_ext(expr, ext_mode)? {
            Classification::EAAction(inner) => self.ea_action.push(inner),
            Classification::AEState(inner) => self.ae_state.push(inner),
            Classification::AEAction(inner) => self.ae_action.push(inner),
            Classification::AlwaysAction(inner) => self.always_action.push(inner),
            Classification::EvenAction(inner) => self.even_action.push(inner),
            Classification::Temporal(inner) => self.tfs.push(inner),
        }
        Ok(())
    }

    fn tf(&self) -> Option<LiveExpr> {
        match self.tfs.len() {
            0 => None,
            1 => Some(self.tfs[0].clone()),
            _ => Some(LiveExpr::Conj(self.tfs.clone())),
        }
    }
}

/// `processLiveness`: recebe a conjunção `parseLiveness` (fairness ∧ ¬checagens),
/// simplifica em DNF, classifica cada disjunto e agrupa pelo tableau.
pub fn process_liveness(temporal: &LiveExpr) -> VResult<Vec<OrderOfSolution>> {
    process_liveness_with_ext(temporal, false)
}

pub fn process_liveness_with_ext(
    temporal: &LiveExpr,
    ext_mode: bool,
) -> VResult<Vec<OrderOfSolution>> {
    // `lexpr.tagExpr(1)` antes da DNF: os clones passam a carregar a identidade da ocorrência.
    let mut tagged = temporal.clone();
    let mut next_tag = 1;
    tagged.tag_expr(&mut next_tag);
    let dnf = tagged.simplify().to_dnf();
    if matches!(dnf, LiveExpr::Bool(false)) {
        return Ok(Vec::new());
    }
    let disjuncts = match dnf {
        LiveExpr::Disj(items) => items,
        other => vec![other],
    };
    let mut groups: Vec<(Option<LiveExpr>, Vec<Classified>)> = Vec::new();
    for disjunct in &disjuncts {
        let flat = disjunct.flatten_single_junctions();
        let mut classified = Classified::default();
        match &flat {
            LiveExpr::Conj(parts) => {
                for part in parts {
                    classified.push(part, ext_mode)?;
                }
            }
            other => classified.push(other, ext_mode)?,
        }
        let tf = classified.tf();
        match groups.iter_mut().find(|(candidate, _)| *candidate == tf) {
            Some((_, pems)) => pems.push(classified),
            None => groups.push((tf, vec![classified])),
        }
    }
    groups.into_iter().map(build_solution).collect()
}

fn build_solution(
    (tf, classified): (Option<LiveExpr>, Vec<Classified>),
) -> VResult<OrderOfSolution> {
    let mut promises = Vec::new();
    let tableau = tf.map(|expr| {
        let binary = expr.make_binary();
        binary.extract_promises(&mut promises);
        TBGraph::new(&binary)
    });
    let mut check_state = Vec::new();
    let mut check_action = Vec::new();
    let mut pems = Vec::with_capacity(classified.len());
    for item in classified {
        let ae_action = item
            .ae_action
            .iter()
            .map(|expr| add_to_bin(expr, &mut check_action))
            .collect();
        let ae_state = item
            .ae_state
            .iter()
            .map(|expr| add_to_bin(expr, &mut check_state))
            .collect();
        let ea_action = item
            .ea_action
            .iter()
            .map(|expr| add_to_bin(expr, &mut check_action))
            .collect();
        let always_action = item
            .always_action
            .iter()
            .map(|expr| add_to_bin(expr, &mut check_action))
            .collect();
        let even_action: Vec<usize> = item
            .even_action
            .iter()
            .map(|expr| add_to_bin(expr, &mut check_action))
            .collect();
        if even_action.len() > MAX_EVEN_ACTIONS {
            return Err(ValueError::fail_params(
                ec::TLC_LIVE_WRONG_FORMULA_FORMAT,
                &[],
            ));
        }
        pems.push(PossibleErrorModel {
            ea_action,
            ae_state,
            ae_action,
            always_action,
            even_action,
        });
    }
    let mut state_bin = check_state.clone();
    if let Some(graph) = &tableau {
        for leaf in graph.state_leaves() {
            if !state_bin.contains(leaf) {
                state_bin.push(leaf.clone());
            }
        }
    }
    Ok(OrderOfSolution {
        tableau,
        promises,
        pems,
        check_state,
        check_action,
        state_bin,
    })
}

#[cfg(test)]
mod tests {
    use tla_eval::context::Context;
    use tla_sema::graph::Nid;

    use super::*;

    fn state(value: u32) -> LiveExpr {
        LiveExpr::State(Nid(value), Context::empty(), 0, None)
    }

    #[test]
    fn an_eventually_state_check_needs_no_tableau() {
        let temporal = LiveExpr::All(Box::new(LiveExpr::Even(Box::new(state(1)))));
        let solutions = process_liveness(&temporal).unwrap();
        assert_eq!(solutions.len(), 1);
        assert!(!solutions[0].has_tableau());
        assert!(solutions[0].promises().is_empty());
        assert_eq!(solutions[0].check_state(), &[state(1)]);
        assert!(solutions[0].check_action().is_empty());
        assert_eq!(
            solutions[0].pems(),
            &[PossibleErrorModel {
                ae_state: vec![0],
                ..PossibleErrorModel::default()
            }]
        );
    }

    #[test]
    fn a_temporal_formula_creates_the_tableau_and_its_promises() {
        let eventually = LiveExpr::Even(Box::new(state(2)));
        let disjunct_prefix = LiveExpr::All(Box::new(LiveExpr::Even(Box::new(state(1)))));
        let disjunct = LiveExpr::Conj(vec![disjunct_prefix, eventually.clone()]);
        let solutions = process_liveness(&disjunct).unwrap();
        assert_eq!(solutions.len(), 1);
        let solution = &solutions[0];
        assert!(solution.has_tableau());
        assert!(solution
            .tableau()
            .expect("tableau presente")
            .state_leaves()
            .iter()
            .any(|leaf| *leaf == state(2)));
        assert_eq!(solution.promises(), &[eventually]);
        assert_eq!(
            solution.pems(),
            &[PossibleErrorModel {
                ae_state: vec![0],
                ..PossibleErrorModel::default()
            }]
        );
        assert_eq!(solution.check_state(), &[state(1)]);
    }

    #[test]
    fn boolean_temporals_produce_the_java_classification() {
        let eventually = LiveExpr::Neg(Box::new(LiveExpr::All(Box::new(LiveExpr::Even(
            Box::new(LiveExpr::Bool(true)),
        )))));
        let always = LiveExpr::Neg(Box::new(LiveExpr::Even(Box::new(LiveExpr::All(Box::new(
            LiveExpr::Bool(true),
        ))))));
        let eventual = process_liveness(&eventually).unwrap();
        assert_eq!(
            eventual[0].pems(),
            &[PossibleErrorModel {
                ea_action: vec![0],
                ..PossibleErrorModel::default()
            }]
        );
        assert_eq!(eventual[0].check_action(), &[LiveExpr::Bool(false)]);
        let always = process_liveness(&always).unwrap();
        assert_eq!(
            always[0].pems(),
            &[PossibleErrorModel {
                ae_state: vec![0],
                ..PossibleErrorModel::default()
            }]
        );
        assert_eq!(always[0].check_state(), &[LiveExpr::Bool(false)]);
    }

    #[test]
    fn disjuncts_are_grouped_by_the_shared_tableau() {
        // A DNF distribui a conjunção e repete a mesma ocorrência do tf nas duas cláusulas:
        // é o caso que o jar agrupa em uma única ordem de solução.
        let tf = LiveExpr::All(Box::new(LiveExpr::Disj(vec![
            LiveExpr::Neg(Box::new(state(1))),
            LiveExpr::Even(Box::new(state(2))),
        ])));
        let temporal = LiveExpr::Conj(vec![
            tf,
            LiveExpr::Disj(vec![
                LiveExpr::Even(Box::new(LiveExpr::All(Box::new(state(3))))),
                LiveExpr::Even(Box::new(LiveExpr::All(Box::new(state(4))))),
            ]),
        ]);
        let solutions = process_liveness(&temporal).unwrap();
        assert_eq!(solutions.len(), 1, "um tableau só para as duas cláusulas");
        assert_eq!(solutions[0].pems().len(), 2);
        assert_eq!(solutions[0].check_action(), &[state(3), state(4)]);
        assert!(solutions[0].has_tableau());
    }

    #[test]
    fn tagging_separates_occurrences_of_the_same_node() {
        let first = LiveExpr::State(Nid(1), Context::empty(), 0, None);
        let second = LiveExpr::State(Nid(1), Context::empty(), 0, None);
        assert_eq!(first, second, "sem tag a comparação cai no nó");
        let formula = LiveExpr::Conj(vec![
            LiveExpr::All(Box::new(LiveExpr::Even(Box::new(first)))),
            LiveExpr::All(Box::new(LiveExpr::Even(Box::new(second)))),
        ]);
        let solutions = process_liveness(&formula).unwrap();
        assert_eq!(solutions.len(), 1);
        assert_eq!(
            solutions[0].check_state().len(),
            2,
            "duas ocorrências do mesmo nó são duas entradas de bin"
        );
        assert_ne!(solutions[0].check_state()[0], solutions[0].check_state()[1]);
    }
    #[test]
    fn an_unsatisfiable_formula_yields_no_solution() {
        assert!(process_liveness(&LiveExpr::Bool(false)).unwrap().is_empty());
    }
}
