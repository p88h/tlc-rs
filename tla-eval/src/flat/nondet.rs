use tla_flat::{Addr, Region};
use tla_sema::graph::Nid;

use super::action::Pend;
use super::convert::encode_all;
use super::cx::Cx;
use super::loops::Bound;
use super::value::{Env, Res};

impl Cx<'_> {
    pub(super) fn assign_from(
        &mut self,
        index: usize,
        range: Nid,
        work: Vec<Pend>,
        env: &Env,
    ) -> Res<()> {
        let bound = self.capture_flag(|cx| cx.bound_of(range, env))?;
        let saved = self.assigned;
        let kept = self.mult;
        let dst = self.var_place(index, true);
        let table = match &bound {
            Bound::Values { members, .. } | Bound::Table { members } => {
                let mut words = Vec::new();
                for member in members {
                    words.extend(encode_all(&dst.ty, member).map_err(|reason| {
                        format!(
                            "a member of the set assigned to {} lies outside its layout: {reason}",
                            self.var_name(index)
                        )
                    })?);
                }
                Some(self.b.table(&words))
            }
            _ => None,
        };
        let slots = dst.ty.slots() as u32;
        self.each(&bound, |cx, sv, bit| {
            cx.assigned = saved;
            cx.mult = kept;
            cx.with_path_flag(|cx| {
                match table {
                    Some(base) => cx.b.copy(
                        dst.addr(),
                        Addr::indexed(Region::Const, base, bit, slots),
                        slots,
                    ),
                    None => cx.store_sv(&dst, &sv)?,
                }
                cx.assigned |= 1u64 << index;
                cx.run(work)
            })
        })?;
        self.assigned = saved;
        self.mult = kept;
        Ok(())
    }
}
