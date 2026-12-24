//! Modelos de erro possíveis e classificação das fórmulas de liveness.
//!
//! Derivado de `tlc2/tool/liveness/PossibleErrorModel.java` e `Liveness.java`, tag v1.7.4.

use std::fmt;

use tla_msg::ec;
use tla_value::{VResult, ValueError};

use crate::liveness::tb_par::TBPar;

use super::LiveExpr;

pub(crate) const MAX_EVEN_ACTIONS: usize = 8;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Classification {
    EAAction(LiveExpr),
    AEState(LiveExpr),
    AEAction(LiveExpr),
    AlwaysAction(LiveExpr),
    EvenAction(LiveExpr),
    Temporal(LiveExpr),
}

/// `classifyExpr`: reconhece apenas os dois padrões especiais antes do erro de ações.
pub fn classify_expr(expr: &LiveExpr) -> VResult<Classification> {
    classify_expr_with_ext(expr, false)
}

pub fn classify_expr_with_ext(expr: &LiveExpr, ext_mode: bool) -> VResult<Classification> {
    match expr {
        LiveExpr::Even(body) => {
            if let LiveExpr::All(inner) = body.as_ref() {
                if inner.level() < 3 {
                    return Ok(Classification::EAAction(inner.as_ref().clone()));
                }
            }
            if ext_mode && body.level() == 2 && body.contain_action() {
                return Ok(Classification::EvenAction(body.as_ref().clone()));
            }
        }
        LiveExpr::All(body) => {
            if let LiveExpr::Even(inner) = body.as_ref() {
                let level = inner.level();
                if level <= 1 {
                    return Ok(Classification::AEState(inner.as_ref().clone()));
                }
                if level == 2 {
                    return Ok(Classification::AEAction(inner.as_ref().clone()));
                }
            }
            if ext_mode && body.level() == 2 && body.contain_action() {
                return Ok(Classification::AlwaysAction(body.as_ref().clone()));
            }
        }
        _ => {}
    }
    if expr.contain_action() {
        return Err(ValueError::fail_params(
            ec::TLC_LIVE_WRONG_FORMULA_FORMAT,
            &[],
        ));
    }
    Ok(Classification::Temporal(expr.clone()))
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PossibleErrorModel {
    pub ea_action: Vec<usize>,
    pub ae_state: Vec<usize>,
    pub ae_action: Vec<usize>,
    pub always_action: Vec<usize>,
    pub even_action: Vec<usize>,
}

impl PossibleErrorModel {
    pub fn is_empty(&self) -> bool {
        self.ea_action.is_empty()
            && self.ae_state.is_empty()
            && self.ae_action.is_empty()
            && self.always_action.is_empty()
            && self.even_action.is_empty()
    }

    /// Percorre o termo na ordem e reutiliza as fórmulas iguais já presentes nos bins.
    pub fn from_term(
        term: &TBPar,
        state_bin: &mut Vec<LiveExpr>,
        action_bin: &mut Vec<LiveExpr>,
    ) -> VResult<PossibleErrorModel> {
        Self::from_term_with_ext(term, state_bin, action_bin, false)
    }

    pub fn from_term_with_ext(
        term: &TBPar,
        state_bin: &mut Vec<LiveExpr>,
        action_bin: &mut Vec<LiveExpr>,
        ext_mode: bool,
    ) -> VResult<PossibleErrorModel> {
        let mut model = PossibleErrorModel::default();
        for index in 0..term.len() {
            match classify_expr_with_ext(term.expr_at(index), ext_mode)? {
                Classification::EAAction(expr) => {
                    model.ea_action.push(add_to_bin(&expr, action_bin));
                }
                Classification::AEState(expr) => {
                    model.ae_state.push(add_to_bin(&expr, state_bin));
                }
                Classification::AEAction(expr) => {
                    model.ae_action.push(add_to_bin(&expr, action_bin));
                }
                Classification::AlwaysAction(expr) => {
                    model.always_action.push(add_to_bin(&expr, action_bin));
                }
                Classification::EvenAction(expr) => {
                    model.even_action.push(add_to_bin(&expr, action_bin));
                }
                Classification::Temporal(_) => {}
            }
        }
        if model.even_action.len() > MAX_EVEN_ACTIONS {
            return Err(ValueError::fail_params(
                ec::TLC_LIVE_WRONG_FORMULA_FORMAT,
                &[],
            ));
        }
        Ok(model)
    }

    /// O adaptador fornece ao `Display` os bins que o Java recebe em `toString`.
    pub fn display<'a>(
        &'a self,
        check_state: &'a [LiveExpr],
        check_action: &'a [LiveExpr],
    ) -> PossibleErrorModelDisplay<'a> {
        PossibleErrorModelDisplay {
            model: self,
            check_state,
            check_action,
        }
    }
}

/// `addToBin`: devolve a posição existente ou acrescenta ao final.
pub(crate) fn add_to_bin(check: &LiveExpr, bin: &mut Vec<LiveExpr>) -> usize {
    if let Some(index) = bin.iter().position(|candidate| candidate == check) {
        return index;
    }
    bin.push(check.clone());
    bin.len() - 1
}

pub struct PossibleErrorModelDisplay<'a> {
    model: &'a PossibleErrorModel,
    check_state: &'a [LiveExpr],
    check_action: &'a [LiveExpr],
}

impl fmt::Display for PossibleErrorModelDisplay<'_> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        for &index in &self.model.ea_action {
            writeln!(out, "/\\ <>[]{}", self.check_action[index])?;
        }
        for &index in &self.model.ae_state {
            writeln!(out, "/\\ []<>{}", self.check_state[index])?;
        }
        for &index in &self.model.ae_action {
            writeln!(out, "/\\ []<>{}", self.check_action[index])?;
        }
        for &index in &self.model.always_action {
            writeln!(out, "/\\ []{}", self.check_action[index])?;
        }
        for &index in &self.model.even_action {
            writeln!(out, "/\\ <>{}", self.check_action[index])?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use tla_eval::context::Context;
    use tla_sema::graph::Nid;

    use super::*;

    fn state(value: u32) -> LiveExpr {
        LiveExpr::State(Nid(value), Context::empty(), 0, None)
    }

    fn action(value: u32) -> LiveExpr {
        LiveExpr::Action(Nid(value), Context::empty(), 0, None)
    }

    #[test]
    fn always_eventually_state_is_an_ae_state_check() {
        let expr = LiveExpr::All(Box::new(LiveExpr::Even(Box::new(state(1)))));
        assert_eq!(
            classify_expr(&expr).unwrap(),
            Classification::AEState(state(1))
        );
    }

    #[test]
    fn eventually_always_action_is_an_ea_action_check() {
        let expr = LiveExpr::Even(Box::new(LiveExpr::All(Box::new(action(2)))));
        assert_eq!(
            classify_expr(&expr).unwrap(),
            Classification::EAAction(action(2))
        );
    }

    #[test]
    fn always_eventually_action_is_an_ae_action_check() {
        let expr = LiveExpr::All(Box::new(LiveExpr::Even(Box::new(action(3)))));
        assert_eq!(
            classify_expr(&expr).unwrap(),
            Classification::AEAction(action(3))
        );
    }

    #[test]
    fn plain_junctions_are_temporal_formulas() {
        let expressions = [
            LiveExpr::Disj(vec![state(1), state(2)]),
            LiveExpr::Conj(vec![state(1), state(2)]),
        ];
        for expr in expressions {
            assert_eq!(
                classify_expr(&expr).unwrap(),
                Classification::Temporal(expr.clone())
            );
        }
    }

    #[test]
    fn an_action_in_another_temporal_shape_is_the_java_error() {
        let expr = LiveExpr::Even(Box::new(action(4)));
        let error = classify_expr(&expr).unwrap_err();
        assert_eq!(error.code, ec::TLC_LIVE_WRONG_FORMULA_FORMAT);
        assert_eq!(
            error.message,
            "Temporal formulas containing actions must be of forms <>[]A or []<>A."
        );
    }

    #[test]
    fn from_term_deduplicates_shared_bins_and_records_indices() {
        let term = TBPar::from_items(vec![
            LiveExpr::All(Box::new(LiveExpr::Even(Box::new(state(1))))),
            LiveExpr::Even(Box::new(LiveExpr::All(Box::new(action(2))))),
            LiveExpr::All(Box::new(LiveExpr::Even(Box::new(action(2))))),
            LiveExpr::All(Box::new(LiveExpr::Even(Box::new(action(3))))),
        ]);
        let mut state_bin = Vec::new();
        let mut action_bin = Vec::new();
        let model = PossibleErrorModel::from_term(&term, &mut state_bin, &mut action_bin).unwrap();
        assert_eq!(state_bin, vec![state(1)]);
        assert_eq!(action_bin, vec![action(2), action(3)]);
        assert_eq!(model.ae_state, vec![0]);
        assert_eq!(model.ea_action, vec![0]);
        assert_eq!(model.ae_action, vec![0, 1]);

        let again = PossibleErrorModel::from_term(&term, &mut state_bin, &mut action_bin).unwrap();
        assert_eq!(again, model);
        assert_eq!(state_bin.len(), 1);
        assert_eq!(action_bin.len(), 2);
    }

    #[test]
    fn emptiness_and_display_match_the_pem_shape() {
        let mut model = PossibleErrorModel::default();
        assert!(model.is_empty());
        assert_eq!(model.display(&[], &[]).to_string(), "");

        model.ea_action.push(0);
        model.ae_state.push(0);
        model.ae_action.push(1);
        assert!(!model.is_empty());
        let text = model
            .display(&[state(1)], &[action(2), action(3)])
            .to_string();
        assert_eq!(
            text,
            "/\\ <>[]<action 2>
/\\ []<><state 1>
/\\ []<><action 3>
"
        );
    }

    #[test]
    fn from_term_with_ext_rejects_more_than_max_even_actions() {
        let items = (1..=9)
            .map(|id| LiveExpr::Even(Box::new(action(id))))
            .collect();
        let term = TBPar::from_items(items);
        let mut state_bin = Vec::new();
        let mut action_bin = Vec::new();
        let err =
            PossibleErrorModel::from_term_with_ext(&term, &mut state_bin, &mut action_bin, true)
                .unwrap_err();
        assert_eq!(err.code, ec::TLC_LIVE_WRONG_FORMULA_FORMAT);
    }
}
