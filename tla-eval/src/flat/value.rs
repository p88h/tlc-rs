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

enum Entry {
    Val(Sv),
    Lazy(Nid, Env),
    Op(Vec<Nid>, Nid, Env),
}

struct Link {
    sym: Nid,
    entry: Entry,
    next: Env,
}

#[derive(Clone, Default)]
pub(super) struct Env(Option<Rc<Link>>);

impl Env {
    pub fn bind(&self, sym: Nid, sv: Sv) -> Env {
        self.link(sym, Entry::Val(sv))
    }

    pub fn bind_lazy(&self, sym: Nid, node: Nid, scope: Env) -> Env {
        self.link(sym, Entry::Lazy(node, scope))
    }

    pub fn bind_op(&self, sym: Nid, params: Vec<Nid>, body: Nid, scope: Env) -> Env {
        self.link(sym, Entry::Op(params, body, scope))
    }

    fn link(&self, sym: Nid, entry: Entry) -> Env {
        Env(Some(Rc::new(Link {
            sym,
            entry,
            next: self.clone(),
        })))
    }

    fn entry(&self, sym: Nid) -> Option<&Entry> {
        let mut at = &self.0;
        while let Some(link) = at {
            if link.sym == sym {
                return Some(&link.entry);
            }
            at = &link.next.0;
        }
        None
    }

    pub fn find(&self, sym: Nid) -> Option<&Sv> {
        match self.entry(sym) {
            Some(Entry::Val(sv)) => Some(sv),
            _ => None,
        }
    }

    pub fn lazy(&self, sym: Nid) -> Option<(Nid, Env)> {
        match self.entry(sym) {
            Some(Entry::Lazy(node, scope)) => Some((*node, scope.clone())),
            _ => None,
        }
    }

    pub fn op(&self, sym: Nid) -> Option<(Vec<Nid>, Nid, Env)> {
        match self.entry(sym) {
            Some(Entry::Op(params, body, scope)) => Some((params.clone(), *body, scope.clone())),
            _ => None,
        }
    }

    pub fn has(&self, sym: Nid) -> bool {
        self.entry(sym).is_some()
    }

    pub fn runtime(&self) -> HashSet<Nid> {
        let mut seen = HashSet::new();
        let mut out = HashSet::new();
        let mut at = &self.0;
        while let Some(link) = at {
            if seen.insert(link.sym) && !matches!(link.entry, Entry::Val(Sv::Const(_))) {
                out.insert(link.sym);
            }
            at = &link.next.0;
        }
        out
    }

    pub fn consts(&self) -> Vec<(Nid, Value)> {
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        let mut at = &self.0;
        while let Some(link) = at {
            if seen.insert(link.sym) {
                if let Entry::Val(Sv::Const(value)) = &link.entry {
                    out.push((link.sym, value.clone()));
                }
            }
            at = &link.next.0;
        }
        out.reverse();
        out
    }
}
