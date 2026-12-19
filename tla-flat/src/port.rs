use crate::error::Trap;
use crate::ir::Program;
use crate::machine::Machine;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FilteredLevel {
    pub kept: usize,
    pub invariants_ok: bool,
}

pub trait Engine {
    fn name(&self) -> &str;
    fn slots(&self) -> usize;
    fn successors(&mut self, state: &[u64], out: &mut Vec<u64>) -> Result<usize, Trap>;
    fn holds(&mut self, predicate: usize, state: &[u64]) -> Result<bool, Trap>;

    fn prefers_level(&self) -> bool {
        false
    }

    fn owns_visited(&self) -> bool {
        false
    }

    fn seed_visited(&mut self, _fingerprints: &[u64]) -> Result<(), Trap> {
        Ok(())
    }

    fn filter_new(&mut self, fingerprints: &[u64], is_new: &mut Vec<bool>) -> Result<(), Trap> {
        is_new.clear();
        is_new.resize(fingerprints.len(), true);
        Ok(())
    }

    fn prepare_hash(&mut self, _irred: u64, _tables: &[u64]) -> Result<(), Trap> {
        Ok(())
    }

    fn hash_bytes(
        &mut self,
        _bytes: &[u8],
        _offsets: &[u32],
        _out: &mut Vec<u64>,
    ) -> Result<bool, Trap> {
        Ok(false)
    }

    fn prepare_fp_program(
        &mut self,
        _ops: &[u32],
        _blob: &[u8],
        _max_bytes: u32,
        _slots: u32,
        _irred: u64,
        _tables: &[u64],
    ) -> Result<(), Trap> {
        Ok(())
    }

    fn fingerprint_level(&mut self, _states: &[u64], _out: &mut Vec<u64>) -> Result<bool, Trap> {
        Ok(false)
    }

    fn expand_level(
        &mut self,
        states: &[u64],
        out: &mut Vec<u64>,
        parents: &mut Vec<u32>,
    ) -> Result<usize, Trap> {
        let slots = self.slots().max(1);
        if !states.len().is_multiple_of(slots) {
            return Err(Trap::BadAddress {
                region: "state",
                slot: states.len() as i64,
            });
        }
        parents.clear();
        let mut total = 0usize;
        for index in 0..(states.len() / slots) {
            let before = out.len();
            let count = self.successors(&states[index * slots..(index + 1) * slots], out)?;
            assert_eq!(out.len(), before + count * slots);
            for _ in 0..count {
                parents.push(index as u32);
            }
            total += count;
        }
        Ok(total)
    }

    fn expand_filter_level(
        &mut self,
        _states: &[u64],
        _out: &mut Vec<u64>,
        _parents: &mut Vec<u32>,
        _fingerprints: &mut Vec<u64>,
        _parent_counts: &mut Vec<u32>,
    ) -> Result<Option<FilteredLevel>, Trap> {
        Ok(None)
    }
}

#[derive(Clone)]
pub struct Compiled {
    pub next: Program,
    pub predicates: Vec<Program>,
}

pub struct Reference {
    next: Machine,
    predicates: Vec<Machine>,
    slots: usize,
}

impl Reference {
    pub fn new(compiled: Compiled) -> Reference {
        let slots = compiled.next.state_slots as usize;
        Reference {
            next: Machine::new(compiled.next),
            predicates: compiled.predicates.into_iter().map(Machine::new).collect(),
            slots,
        }
    }
}

impl Engine for Reference {
    fn name(&self) -> &str {
        "flat-interp"
    }

    fn slots(&self) -> usize {
        self.slots
    }

    fn successors(&mut self, state: &[u64], out: &mut Vec<u64>) -> Result<usize, Trap> {
        self.next.successors(state, out)
    }

    fn holds(&mut self, predicate: usize, state: &[u64]) -> Result<bool, Trap> {
        match self.predicates.get_mut(predicate) {
            Some(machine) => Ok(machine.evaluate(state)? != 0),
            None => Err(Trap::Program {
                code: u32::MAX,
                message: format!("no predicate {predicate}"),
            }),
        }
    }
}
