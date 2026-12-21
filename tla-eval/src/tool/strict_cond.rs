use std::cell::RefCell;
use std::collections::HashSet;

use tla_sema::graph::{Data, Nid};
use tla_value::Value;

use crate::context::Context;
use crate::obj::Obj;

use super::strict_analysis::{let_strict_mask, scan_infallible_prefix_u64, Leaves};
use super::ToolInner;

#[derive(Debug, Clone)]
pub(crate) struct StrictIfConcrete {
    mask: u64,
    params: Box<[Nid]>,
}

impl StrictIfConcrete {
    fn of(mask: u64, base: u64, params: RefCell<Vec<Nid>>) -> Option<Box<StrictIfConcrete>> {
        if mask == base {
            return None;
        }
        let mut params = params.into_inner();
        params.sort_unstable_by_key(|p| p.0);
        params.dedup();
        Some(Box::new(StrictIfConcrete {
            mask,
            params: params.into_boxed_slice(),
        }))
    }

    #[inline]
    pub(crate) fn mask(&self) -> u64 {
        self.mask
    }

    #[inline]
    pub(crate) fn mask_in(&self, c: &Context) -> Option<u64> {
        let concrete = self.params.iter().all(|&param| {
            matches!(
                c.lookup_ref(param),
                Some(Obj::Value(value)) if !matches!(value, Value::Ext(_) | Value::Undef | Value::Null)
            )
        });
        concrete.then_some(self.mask)
    }
}

#[inline]
pub(crate) fn strict_mask_in(cond: Option<&StrictIfConcrete>, base: u64, c: &Context) -> u64 {
    cond.and_then(|cond| cond.mask_in(c)).unwrap_or(base)
}

pub(super) fn strict_params_if_concrete(
    tool: &ToolInner,
    op_def: Nid,
    substituted: &HashSet<Nid>,
    base: u8,
) -> Option<Box<StrictIfConcrete>> {
    let def = tool.sema.op_def(op_def);
    let params = def.params.as_deref()?;
    let read = RefCell::new(Vec::new());
    let leaves = Leaves {
        substituted,
        params: Some(&read),
    };
    let mut mask = 0u64;
    let _ = scan_infallible_prefix_u64(tool, def.body, params, u64::MAX, &mut mask, leaves);
    StrictIfConcrete::of(mask & 0xff, u64::from(base), read)
}

pub(super) fn let_mask_if_concrete(
    tool: &ToolInner,
    let_node: Nid,
    substituted: &HashSet<Nid>,
    pure_mask: u64,
    base: u64,
) -> Option<Box<StrictIfConcrete>> {
    let Data::LetIn(let_in) = &tool.sema.node(let_node).data else {
        return None;
    };
    if pure_mask == 0 {
        return None;
    }
    let defs = &let_in.op_defs[..let_in.op_defs.len().min(64)];
    let read = RefCell::new(Vec::new());
    let leaves = Leaves {
        substituted,
        params: Some(&read),
    };
    let mask = let_strict_mask(tool, let_in.body, defs, pure_mask, leaves);
    StrictIfConcrete::of(mask, base, read)
}
