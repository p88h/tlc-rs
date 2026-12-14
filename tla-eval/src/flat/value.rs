use std::collections::HashSet;
use std::rc::Rc;

use tla_flat::{Addr, Reg, Region};
use tla_layout::FiniteType;
use tla_sema::graph::Nid;
use tla_value::Value;

pub(super) type Res<T> = Result<T, String>;

#[derive(Clone)]
pub(super) struct Place {
    pub region: Region,
    pub base: u32,
    pub offset: Option<Reg>,
    pub ty: FiniteType,
}

impl Place {
    pub fn new(region: Region, base: u32, ty: FiniteType) -> Place {
        Place {
            region,
            base,
            offset: None,
            ty,
        }
    }

    pub fn addr(&self) -> Addr {
        Addr {
            region: self.region,
            base: self.base,
            index: self.offset.map(|reg| (reg, 1)),
        }
    }
}

#[derive(Clone)]
pub(super) enum Sv {
    Const(Value),
    Reg(Reg, FiniteType),
    Place(Place),
}

struct Link {
    sym: Nid,
    sv: Sv,
    next: Env,
}

#[derive(Clone, Default)]
pub(super) struct Env(Option<Rc<Link>>);

impl Env {
    pub fn bind(&self, sym: Nid, sv: Sv) -> Env {
        Env(Some(Rc::new(Link {
            sym,
            sv,
            next: self.clone(),
        })))
    }

    pub fn find(&self, sym: Nid) -> Option<&Sv> {
        let mut at = &self.0;
        while let Some(link) = at {
            if link.sym == sym {
                return Some(&link.sv);
            }
            at = &link.next.0;
        }
        None
    }

    pub fn runtime(&self) -> HashSet<Nid> {
        let mut out = HashSet::new();
        let mut at = &self.0;
        while let Some(link) = at {
            if !matches!(link.sv, Sv::Const(_)) {
                out.insert(link.sym);
            }
            at = &link.next.0;
        }
        out
    }

    pub fn consts(&self) -> Vec<(Nid, Value)> {
        let mut out = Vec::new();
        let mut at = &self.0;
        while let Some(link) = at {
            if let Sv::Const(value) = &link.sv {
                out.push((link.sym, value.clone()));
            }
            at = &link.next.0;
        }
        out.reverse();
        out
    }
}
