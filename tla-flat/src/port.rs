use crate::error::Trap;
use crate::ir::Program;
use crate::machine::Machine;

pub trait Engine {
    fn name(&self) -> &str;
    fn slots(&self) -> usize;
    fn successors(&mut self, state: &[u64], out: &mut Vec<u64>) -> Result<usize, Trap>;
    fn holds(&mut self, predicate: usize, state: &[u64]) -> Result<bool, Trap>;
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
