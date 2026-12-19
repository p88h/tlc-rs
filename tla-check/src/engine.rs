use std::cell::RefCell;
use std::fmt;

use tla_flat::{Compiled, Engine};

pub type EngineFactory = fn(Compiled) -> Result<Box<dyn Engine>, String>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EngineKind {
    #[default]
    Interp,
    Auto,
    Flat,
    Metal,
}

impl EngineKind {
    pub fn parse(text: &str) -> Option<EngineKind> {
        match text {
            "interp" => Some(EngineKind::Interp),
            "auto" => Some(EngineKind::Auto),
            "flat" => Some(EngineKind::Flat),
            "metal" => Some(EngineKind::Metal),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Default)]
pub struct EngineChoice {
    pub kind: EngineKind,
    pub factory: Option<EngineFactory>,
}

impl fmt::Debug for EngineChoice {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            out,
            "EngineChoice({:?}, factory: {})",
            self.kind,
            self.factory.is_some()
        )
    }
}

impl PartialEq for EngineChoice {
    fn eq(&self, other: &EngineChoice) -> bool {
        self.kind == other.kind
            && self.factory.map(|f| f as usize) == other.factory.map(|f| f as usize)
    }
}

impl Eq for EngineChoice {}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct EngineReport {
    pub requested: EngineKind,
    pub engine: String,
    pub refusals: Vec<String>,
    pub flat_states: u64,
    pub interpreted_states: u64,
    pub outside_layout: u64,
    pub trapped: u64,
}

thread_local! {
    static LAST: RefCell<Option<EngineReport>> = const { RefCell::new(None) };
}

pub fn last_report() -> Option<EngineReport> {
    LAST.with(|slot| slot.borrow().clone())
}

pub(crate) fn store_report(report: EngineReport) {
    LAST.with(|slot| *slot.borrow_mut() = Some(report));
}

pub(crate) fn clear_report() {
    LAST.with(|slot| *slot.borrow_mut() = None);
}
