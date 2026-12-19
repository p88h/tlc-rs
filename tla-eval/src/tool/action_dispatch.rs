use tla_value::Value;

use crate::state::State;
use crate::tool::action_ir::ActProg;
use crate::tool::state_ir_inline::select_compound_ref;

pub(crate) const DISPATCH_MAX: usize = 128;

#[derive(Debug, Clone)]
pub(crate) struct Dispatch {
    keys: Vec<(u16, Option<Value>)>,
    tables: Vec<Vec<(Value, Vec<u32>)>>,
    always: Vec<u32>,
}

fn same_key(a: &Option<Value>, b: &Option<Value>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(x), Some(y)) => x.equals(y).unwrap_or(false),
        _ => false,
    }
}

impl Dispatch {
    pub(crate) fn build(progs: &[Option<ActProg>]) -> Option<Dispatch> {
        if progs.len() > DISPATCH_MAX {
            return None;
        }
        let mut keys: Vec<(u16, Option<Value>)> = Vec::new();
        let mut tables: Vec<Vec<(Value, Vec<u32>)>> = Vec::new();
        let mut always = Vec::new();
        for (index, prog) in progs.iter().enumerate() {
            let index = index as u32;
            let Some(pre) = prog.as_ref().and_then(|p| p.pre.as_ref()) else {
                always.push(index);
                continue;
            };
            let ki = match keys
                .iter()
                .position(|(slot, key)| *slot == pre.slot && same_key(key, &pre.key))
            {
                Some(ki) => ki,
                None => {
                    keys.push((pre.slot, pre.key.clone()));
                    tables.push(Vec::new());
                    keys.len() - 1
                }
            };
            let table = &mut tables[ki];
            match table
                .iter_mut()
                .find(|(want, _)| want.equals(&pre.want).unwrap_or(false))
            {
                Some((_, acts)) => acts.push(index),
                None => table.push((pre.want.clone(), vec![index])),
            }
        }
        if keys.is_empty() {
            return None;
        }
        Some(Dispatch {
            keys,
            tables,
            always,
        })
    }

    #[inline]
    pub(crate) fn select(&self, state: &State, buf: &mut [u32; DISPATCH_MAX]) -> Option<usize> {
        let mut n = 0;
        for &a in &self.always {
            buf[n] = a;
            n += 1;
        }
        for ((slot, key), table) in self.keys.iter().zip(&self.tables) {
            let base = state.value_ref_at(*slot as usize)??;
            let value = match key {
                Some(k) => select_compound_ref(base, k)?,
                None => base,
            };
            for (want, acts) in table {
                if value.same_object(want) || value.equals(want).ok()? {
                    for &a in acts {
                        buf[n] = a;
                        n += 1;
                    }
                    break;
                }
            }
        }
        buf[..n].sort_unstable();
        Some(n)
    }
}
