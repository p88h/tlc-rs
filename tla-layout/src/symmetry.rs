use std::cell::RefCell;
use std::cmp::Ordering;
use std::sync::Arc;

use tla_value::{Fp64, MVPerm, Value};

use crate::error::{unsupported, LayoutError};
use crate::state::StateLayout;
use crate::symmetry_ops::{apply_type, compare_type};
use crate::types::{Domain, FiniteType, Kind};

thread_local! {
    static SYM_SCRATCH: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
}

type PermPair = (Box<[u32]>, Box<[u32]>);

#[derive(Debug, Clone)]
pub(crate) enum TypePerm {
    Fixed,
    Enum(Box<[u32]>),
    Subset(Box<[u32]>),
    Fcn {
        inv_domain: Option<Box<[u32]>>,
        width: usize,
        range: Box<TypePerm>,
    },
    Record(Box<[TypePerm]>),
    Tuple(Box<[TypePerm]>),
    Seq {
        width: usize,
        elem: Box<TypePerm>,
    },
    Union(Box<[TypePerm]>),
}

impl TypePerm {
    pub(crate) fn is_fixed(&self) -> bool {
        matches!(self, TypePerm::Fixed)
    }
}

#[derive(Debug, Clone)]
struct PermPlan {
    vars: Box<[TypePerm]>,
}

#[derive(Debug, Clone)]
pub struct SymmetryPlan {
    perms: Arc<[PermPlan]>,
    slots: usize,
}

fn build_perm_map(elems: &[Value], perm: &MVPerm) -> Result<PermPair, LayoutError> {
    let len = elems.len();
    for pair in elems.windows(2) {
        if pair[0].compare_to(&pair[1])? >= 0 || pair[1].compare_to(&pair[0])? <= 0 {
            return Err(unsupported("symmetry requires strictly sorted members"));
        }
    }
    let mut fwd = vec![0u32; len];
    let mut inv = vec![u32::MAX; len];
    for (src, elem) in elems.iter().enumerate() {
        let mapped = elem.permute(perm)?;
        let dst = binary_search_value(elems, &mapped).ok_or_else(|| {
            unsupported("the symmetry permutation does not preserve a layout universe")
        })?;
        if inv[dst] != u32::MAX {
            return Err(unsupported(
                "the symmetry permutation is not a bijection on a layout universe",
            ));
        }
        fwd[src] = dst as u32;
        inv[dst] = src as u32;
    }
    Ok((fwd.into_boxed_slice(), inv.into_boxed_slice()))
}

fn binary_search_value(elems: &[Value], target: &Value) -> Option<usize> {
    let mut lo = 0usize;
    let mut hi = elems.len();
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        let cmp = elems[mid].compare_to(target).ok()?;
        match cmp.cmp(&0) {
            Ordering::Less => lo = mid + 1,
            Ordering::Equal => return Some(mid),
            Ordering::Greater => hi = mid,
        }
    }
    None
}

fn is_identity_map(map: &[u32]) -> bool {
    map.iter()
        .enumerate()
        .all(|(idx, &val)| val as usize == idx)
}

fn build_children<'a>(
    items: impl IntoIterator<Item = &'a FiniteType>,
    perm: &MVPerm,
) -> Result<Option<Box<[TypePerm]>>, LayoutError> {
    let mut children = Vec::new();
    let mut all_fixed = true;
    for item in items {
        let child = build_type_perm(item, perm)?;
        all_fixed &= child.is_fixed();
        children.push(child);
    }
    if all_fixed {
        Ok(None)
    } else {
        Ok(Some(children.into_boxed_slice()))
    }
}

fn build_type_perm(ty: &FiniteType, perm: &MVPerm) -> Result<TypePerm, LayoutError> {
    match ty.kind() {
        Kind::Bool | Kind::Int { .. } => Ok(TypePerm::Fixed),
        Kind::Enum(universe) => {
            let (fwd, _) = build_perm_map(universe.elems(), perm)?;
            Ok(if is_identity_map(&fwd) {
                TypePerm::Fixed
            } else {
                TypePerm::Enum(fwd)
            })
        }
        Kind::Subset { members, .. } => {
            let (_, inv) = build_perm_map(members, perm)?;
            Ok(if is_identity_map(&inv) {
                TypePerm::Fixed
            } else {
                TypePerm::Subset(inv)
            })
        }
        Kind::Fcn { domain, range } => {
            let inv_domain = match domain {
                Domain::Interval { .. } => None,
                Domain::Keys(universe) => {
                    let (_, inv) = build_perm_map(universe.elems(), perm)?;
                    (!is_identity_map(&inv)).then_some(inv)
                }
            };
            let range_perm = build_type_perm(range, perm)?;
            if inv_domain.is_none() && range_perm.is_fixed() {
                Ok(TypePerm::Fixed)
            } else {
                Ok(TypePerm::Fcn {
                    inv_domain,
                    width: range.slots(),
                    range: Box::new(range_perm),
                })
            }
        }
        Kind::Record(fields) => Ok(build_children(fields.iter().map(|f| &f.ty), perm)?
            .map_or(TypePerm::Fixed, TypePerm::Record)),
        Kind::Tuple(elems) => {
            Ok(build_children(elems.iter(), perm)?.map_or(TypePerm::Fixed, TypePerm::Tuple))
        }
        Kind::Seq { elem, .. } => {
            let child = build_type_perm(elem, perm)?;
            Ok(if child.is_fixed() {
                TypePerm::Fixed
            } else {
                TypePerm::Seq {
                    width: elem.slots(),
                    elem: Box::new(child),
                }
            })
        }
        Kind::Union(variants) => {
            Ok(build_children(variants.iter(), perm)?.map_or(TypePerm::Fixed, TypePerm::Union))
        }
    }
}

impl SymmetryPlan {
    pub fn build(
        layout: &StateLayout,
        perms: &[MVPerm],
    ) -> Result<Option<SymmetryPlan>, LayoutError> {
        let mut plans = Vec::new();
        for perm in perms {
            if !perm.is_bijection() {
                return Err(unsupported(
                    "symmetry permutations must be bijections for the flat engine",
                ));
            }
            if perm.is_identity() {
                continue;
            }
            let mut vars = Vec::with_capacity(layout.vars().len());
            let mut all_fixed = true;
            for var in layout.vars() {
                let child = build_type_perm(&var.ty, perm)?;
                all_fixed &= child.is_fixed();
                vars.push(child);
            }
            if !all_fixed {
                plans.push(PermPlan {
                    vars: vars.into_boxed_slice(),
                });
            }
        }
        Ok((!plans.is_empty()).then(|| SymmetryPlan {
            perms: plans.into(),
            slots: layout.slots(),
        }))
    }

    pub fn fingerprint(
        &self,
        layout: &StateLayout,
        fp64: &Fp64,
        slots: &[u64],
    ) -> Result<u64, LayoutError> {
        if layout.slots() != self.slots
            || slots.len() != self.slots
            || self
                .perms
                .iter()
                .any(|perm| perm.vars.len() != layout.vars().len())
        {
            return Err(LayoutError::Unsupported(
                "symmetry state does not match layout width".into(),
            ));
        }
        let mut best: Option<usize> = None;
        'next_perm: for (idx, perm) in self.perms.iter().enumerate() {
            let best_vars = best.map(|i| &self.perms[i].vars);
            for (var_idx, var) in layout.vars().iter().enumerate() {
                let end = var.offset + var.ty.slots();
                let slice = &slots[var.offset..end];
                let pb = best_vars.map_or(&TypePerm::Fixed, |v| &v[var_idx]);
                match compare_type(slice, &perm.vars[var_idx], slice, pb, &var.ty)? {
                    Ordering::Greater => continue 'next_perm,
                    Ordering::Less => {
                        best = Some(idx);
                        break;
                    }
                    Ordering::Equal => {}
                }
            }
        }
        let Some(idx) = best else {
            return layout.fingerprint(fp64, slots);
        };
        let winner = &self.perms[idx];
        SYM_SCRATCH.with(|scratch| {
            let mut buf = scratch.borrow_mut();
            if buf.len() < self.slots {
                buf.resize(self.slots, 0);
            }
            for (var, perm) in layout.vars().iter().zip(winner.vars.iter()) {
                let end = var.offset + var.ty.slots();
                apply_type(
                    &slots[var.offset..end],
                    perm,
                    &var.ty,
                    &mut buf[var.offset..end],
                )?;
            }
            layout.fingerprint(fp64, &buf[..self.slots])
        })
    }
}

#[cfg(test)]
#[path = "symmetry_tests.rs"]
mod tests;
