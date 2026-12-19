//! A impressão digital e o texto de um estado: as variáveis na ordem de declaração, o representante da órbita de simetria e a visão (`VIEW`).
//!
//! Derivado de `tlc2/tool/TLCStateMut.java (fingerPrint, toString)` do TLA+ Tools, tag v1.7.4 (commit 5a47802b). Licença MIT do original: veja
//! NOTICE.

use crate::lock::lock;
use std::sync::Arc;

use tla_sema::graph::Nid;
use tla_value::error::VResult;
use tla_value::symmetry_fp::{
    compare_under_perms, fingerprint_slots_under_perm, prepare_fast_symmetry,
};
use tla_value::{MVPerm, Value};

use crate::context::Context;
use crate::opcode::eval_control;
use crate::state::{State, StateMut};
use crate::tool::fp_reuse::{self, Frame};
use crate::tool::{fp_stats, ToolInner};
use crate::vars;

impl ToolInner {
    /// `TLCStateMut.fingerPrint()`: com simetria o estado vale o menor, na ordem dos valores, entre
    /// ele e suas imagens pelas permutações; com visão se imprime o valor da visão.
    pub fn state_fingerprint(&self, state: &Arc<StateMut>) -> VResult<u64> {
        if let Some(frozen) = self.frozen() {
            return self.state_fingerprint_with(state, frozen.perms.as_deref(), frozen.view);
        }
        let (perms, view) = {
            let spec = lock(&self.spec);
            (spec.perms.clone(), spec.view)
        };
        self.state_fingerprint_with(state, perms.as_deref(), view)
    }

    fn state_fingerprint_with(
        &self,
        state: &Arc<StateMut>,
        perms: Option<&[MVPerm]>,
        view: Option<Nid>,
    ) -> VResult<u64> {
        let quiet = fp_reuse::quiet();
        let frame = if quiet || fp_stats::enabled() {
            fp_reuse::top()
        } else {
            None
        };
        if quiet && view.is_none() {
            if let Some(fp) = frame.as_deref().and_then(|frame| frame.identical_fp(state)) {
                debug_assert_eq!(
                    self.state_fingerprint_folded(state, perms, view, None).ok(),
                    Some(fp)
                );
                return Ok(fp);
            }
        }
        self.state_fingerprint_folded(state, perms, view, frame.as_deref())
    }

    fn state_fingerprint_folded(
        &self,
        state: &Arc<StateMut>,
        perms: Option<&[MVPerm]>,
        view: Option<Nid>,
        frame: Option<&Frame>,
    ) -> VResult<u64> {
        if fp_stats::enabled() {
            if let Some(frame) = frame {
                frame.count_shape(state);
            }
        }
        // Sem simetria e sem `VIEW` — o caso comum — a impressão digital é a dos valores na ordem
        // das variáveis; montar o `Vec<Value>` intermediário só custava alocação e cópias.
        if perms.is_none() && view.is_none() {
            return state.with_values(|slots| self.fold_identity(slots, frame));
        }
        if let Some(perms) = perms {
            if !perms.is_empty() && perms.iter().all(MVPerm::is_bijection) {
                if let Some(fp) = self.try_fast_symmetry_fp(state, perms, view, frame)? {
                    return Ok(fp);
                }
            }
        }
        let (min_vals, min_is_original) =
            state.with_values(|slots| -> VResult<(Vec<Value>, bool)> {
                let size = slots.len();
                let mut min_vals: Vec<Value> = Vec::new();
                let mut min_is_original = true;
                if let Some(perms) = perms {
                    let mut vals: Vec<Value> = Vec::with_capacity(size);
                    'next_perm: for perm in perms {
                        vals.clear();
                        if vals.capacity() < size {
                            vals.reserve(size);
                        }
                        let mut cmp = 0;
                        for j in 0..size {
                            let orig_j = slots[j].as_ref().unwrap_or(&Value::Null);
                            let permuted_j = orig_j.permute_opt(perm)?;
                            if cmp == 0 {
                                let cand_ref = permuted_j.as_ref().unwrap_or(orig_j);
                                let min_ref = if min_is_original {
                                    orig_j
                                } else {
                                    &min_vals[j]
                                };
                                cmp = cand_ref.compare_to(min_ref)?;
                                if cmp > 0 {
                                    continue 'next_perm;
                                }
                            }
                            vals.push(permuted_j.unwrap_or_else(|| orig_j.clone()));
                        }
                        if cmp < 0 {
                            std::mem::swap(&mut min_vals, &mut vals);
                            min_is_original = false;
                        }
                    }
                }
                Ok((min_vals, min_is_original))
            })?;
        let mut fp = self.fp64.new_fp();
        match view {
            None => {
                if min_is_original {
                    fp = state.with_values(|slots| self.fold_identity(slots, frame))?;
                } else {
                    for value in &min_vals {
                        fp = value.fingerprint(&self.fp64, fp)?;
                    }
                    state.with_values(|slots| -> VResult<()> {
                        for slot in slots {
                            slot.as_ref().unwrap_or(&Value::Null).deep_normalize()?;
                        }
                        Ok(())
                    })?;
                }
            }
            Some(view) => {
                state.with_values(|slots| -> VResult<()> {
                    for slot in slots {
                        slot.as_ref().unwrap_or(&Value::Null).deep_normalize()?;
                    }
                    Ok(())
                })?;
                let target = if min_is_original {
                    Arc::clone(state)
                } else {
                    Arc::new(StateMut::from_values(min_vals))
                };
                let empty = self.empty_state();
                // `mytool.eval(viewMap, Context.Empty, state)`: o estado avalia a visão com o
                // avaliador com que o programa começou, não com o que registra a pilha.
                let val = crate::callstack::untracked(|| {
                    self.eval(
                        view,
                        &Context::empty(),
                        &State::Mut(target),
                        Some(&empty),
                        eval_control::CLEAR,
                    )
                })?;
                fp = val.fingerprint(&self.fp64, fp)?;
            }
        }
        Ok(fp)
    }

    fn try_fast_symmetry_fp(
        &self,
        state: &Arc<StateMut>,
        perms: &[MVPerm],
        view: Option<Nid>,
        frame: Option<&Frame>,
    ) -> VResult<Option<u64>> {
        if crate::callstack::recording_threads() {
            return Ok(None);
        }
        let outcome = state.with_values(|slots| -> VResult<Option<(Option<usize>, u64)>> {
            if view.is_some() {
                for slot in slots {
                    let Some(value) = slot.as_ref() else {
                        return Ok(None);
                    };
                    if !prepare_fast_symmetry(value)? {
                        return Ok(None);
                    }
                }
            } else if slots.iter().any(Option::is_none) {
                return Ok(None);
            }
            let mut best_idx: Option<usize> = None;
            'next_perm: for (p_idx, perm) in perms.iter().enumerate() {
                if perm.is_identity() {
                    continue;
                }
                let best_perm = best_idx.map(|i| &perms[i]);
                for slot in slots {
                    let orig = slot.as_ref().expect("verified slot");
                    let cmp = compare_under_perms(orig, Some(perm), orig, best_perm)?;
                    if cmp > 0 {
                        continue 'next_perm;
                    }
                    if cmp < 0 {
                        best_idx = Some(p_idx);
                        break;
                    }
                }
            }
            if view.is_some() {
                return Ok(Some((best_idx, 0)));
            }
            let fp = match best_idx {
                None => self.fold_identity(slots, frame)?,
                Some(idx) => fingerprint_slots_under_perm(slots, &self.fp64, &perms[idx])?,
            };
            Ok(Some((best_idx, fp)))
        })?;
        let Some((best_idx, direct_fp)) = outcome else {
            return Ok(None);
        };
        let Some(view) = view else {
            return Ok(Some(direct_fp));
        };
        let target = match best_idx {
            None => Arc::clone(state),
            Some(idx) => {
                let win_perm = &perms[idx];
                let min_vals = state.with_values(|slots| -> VResult<Vec<Value>> {
                    let mut out = Vec::with_capacity(slots.len());
                    for slot in slots {
                        out.push(slot.as_ref().expect("verified slot").permute(win_perm)?);
                    }
                    Ok(out)
                })?;
                Arc::new(StateMut::from_values(min_vals))
            }
        };
        let empty = self.empty_state();
        let val = crate::callstack::untracked(|| {
            self.eval(
                view,
                &Context::empty(),
                &State::Mut(target),
                Some(&empty),
                eval_control::CLEAR,
            )
        })?;
        Ok(Some(val.fingerprint(&self.fp64, self.fp64.new_fp())?))
    }

    fn fold_identity(&self, slots: &[Option<Value>], frame: Option<&Frame>) -> VResult<u64> {
        match frame {
            Some(frame) if fp_stats::enabled() => frame.measured_fold(&self.fp64, slots),
            Some(frame) if frame.useful() => {
                let fp = frame.fold(&self.fp64, slots)?;
                debug_assert_eq!(
                    tla_value::state_fingerprint_opt(&self.fp64, slots).ok(),
                    Some(fp)
                );
                Ok(fp)
            }
            Some(_) | None => tla_value::state_fingerprint_opt(&self.fp64, slots),
        }
    }

    /// `TLCStateMut.toString()`: `/\ nome = valor` por variável (ou `nome = valor` se é uma só).
    pub fn state_text(&self, state: &Arc<StateMut>) -> VResult<String> {
        self.state_text_using(state, false)
    }

    /// O mesmo com `-view`: `TLCStateMut.toString()` devolve o valor do `VIEW`, sem quebra de linha.
    pub fn state_text_using(&self, state: &Arc<StateMut>, use_view: bool) -> VResult<String> {
        if use_view {
            if let Some(view) = self
                .frozen()
                .and_then(|frozen| frozen.view)
                .or_else(|| lock(&self.spec).view)
            {
                let empty = self.empty_state();
                let value = crate::callstack::untracked(|| {
                    self.eval(
                        view,
                        &Context::empty(),
                        &State::Mut(Arc::clone(state)),
                        Some(&empty),
                        eval_control::CLEAR,
                    )
                })?;
                return value.ppr();
            }
        }
        let names = vars::var_names();
        let mut out = String::new();
        let shown = |value: Option<&Value>| -> VResult<String> {
            match value {
                None => Ok("null".to_string()),
                Some(value) => value.ppr(),
            }
        };
        if names.len() == 1 {
            let key = names[0];
            out.push_str(&tok_text(key));
            out.push_str(" = ");
            out.push_str(&shown(state.lookup(key))?);
            out.push('\n');
        } else {
            for key in names {
                out.push_str("/\\ ");
                out.push_str(&tok_text(key));
                out.push_str(" = ");
                out.push_str(&shown(state.lookup(key))?);
                out.push('\n');
            }
        }
        Ok(out)
    }

    /// `TLCStateMut.toString(lastState)` com `-difftrace`: só as variáveis cujo valor mudou.
    pub fn state_text_diff(
        &self,
        state: &Arc<StateMut>,
        last: &Arc<StateMut>,
        use_view: bool,
    ) -> VResult<String> {
        if use_view {
            return self.state_text_using(state, true);
        }
        let names = vars::var_names();
        let one = names.len() == 1;
        let mut out = String::new();
        for key in names {
            let value = state.lookup(key);
            let old = last.lookup(key);
            let changed = match (&value, &old) {
                (None, None) => false,
                (Some(a), Some(b)) => !a.equals(b)?,
                _ => true,
            };
            if changed {
                out.push_str(if one { "" } else { "/\\ " });
                out.push_str(&tok_text(key));
                out.push_str(" = ");
                out.push_str(&match value {
                    Some(value) => value.ppr()?,
                    None => "null".to_string(),
                });
                out.push('\n');
            }
        }
        Ok(out)
    }
}

fn tok_text(tok: tla_intern::Tok) -> String {
    tla_intern::text_of(tok)
        .map(|text| text.to_string())
        .unwrap_or_default()
}
