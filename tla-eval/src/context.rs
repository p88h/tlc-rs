use std::cell::RefCell;
use std::sync::Arc;

use tla_sema::graph::Nid;

use crate::obj::Obj;

const LINK_POOL_CAP: usize = 256;

#[derive(Debug)]
struct Link {
    name: Option<Nid>,
    value: Option<Obj>,
    next: Context,
    mask: u64,
}

thread_local! {
    static LINK_POOL: RefCell<Vec<Arc<Link>>> = const { RefCell::new(Vec::new()) };
}

#[inline]
fn link_mut(arc: &mut Arc<Link>) -> Option<&mut Link> {
    if Arc::strong_count(arc) != 1 {
        return None;
    }
    Arc::get_mut(arc)
}

#[inline]
fn alloc_link(name: Option<Nid>, value: Option<Obj>, next: Context, mask: u64) -> Arc<Link> {
    let reused = LINK_POOL
        .try_with(|cell| cell.try_borrow_mut().ok().and_then(|mut pool| pool.pop()))
        .ok()
        .flatten();
    if let Some(mut arc) = reused {
        if let Some(link) = link_mut(&mut arc) {
            link.name = name;
            link.value = value;
            link.next = next;
            link.mask = mask;
            return arc;
        }
    }
    Arc::new(Link {
        name,
        value,
        next,
        mask,
    })
}

#[inline]
fn recycle_link(arc: Arc<Link>) {
    let _ = LINK_POOL.try_with(|cell| {
        if let Ok(mut pool) = cell.try_borrow_mut() {
            if pool.len() < LINK_POOL_CAP {
                pool.push(arc);
            }
        }
    });
}

#[inline]
fn bit(name: Nid) -> u64 {
    1u64 << (name.0.wrapping_mul(0x9E37_79B1) >> 26)
}

#[derive(Debug, Clone, Default)]
pub struct Context(Option<Arc<Link>>);

impl Drop for Context {
    #[inline]
    fn drop(&mut self) {
        let mut cur = self.0.take();
        while let Some(mut arc) = cur {
            let Some(link) = link_mut(&mut arc) else {
                break;
            };
            let next = link.next.0.take();
            let old_val = link.value.take();
            link.name = None;
            link.mask = 0;
            drop(old_val);
            recycle_link(arc);
            cur = next;
        }
    }
}

impl Context {
    pub fn empty() -> Context {
        Context(None)
    }

    pub fn unshared_copy(&self) -> Context {
        Context(self.0.as_ref().map(|link| {
            alloc_link(
                link.name,
                link.value.as_ref().map(Obj::unshared_copy),
                link.next.unshared_copy(),
                link.mask,
            )
        }))
    }

    pub fn without(&self, exclude: &std::collections::HashSet<Nid>) -> Context {
        if exclude.is_empty() {
            return self.clone();
        }
        let mut items = Vec::new();
        let mut cur = self;
        while let Some(link) = &cur.0 {
            if !matches!(link.name, Some(name) if exclude.contains(&name)) {
                items.push((link.name, link.value.clone()));
            }
            cur = &link.next;
        }
        let mut out = Context::empty();
        for (name, value) in items.into_iter().rev() {
            let mask = out.mask() | name.map_or(0, bit);
            out = Context(Some(alloc_link(name, value, out, mask)));
        }
        out
    }

    pub fn collect_symbols_where(
        &self,
        mut pred: impl FnMut(&Obj) -> bool,
    ) -> std::collections::HashSet<Nid> {
        let mut seen = std::collections::HashSet::new();
        let mut out = std::collections::HashSet::new();
        let mut cur = self;
        while let Some(link) = &cur.0 {
            if let Some(name) = link.name {
                if seen.insert(name) {
                    if let Some(val) = &link.value {
                        if pred(val) {
                            out.insert(name);
                        }
                    }
                }
            }
            cur = &link.next;
        }
        out
    }

    pub fn branch(base: &Context) -> Context {
        Context(Some(alloc_link(None, None, base.clone(), base.mask())))
    }

    #[inline]
    pub fn cons(&self, name: Nid, value: Obj) -> Context {
        Context(Some(alloc_link(
            Some(name),
            Some(value),
            self.clone(),
            self.mask() | bit(name),
        )))
    }

    #[inline]
    pub fn push(&mut self, name: Nid, value: Obj) {
        let mask = self.mask() | bit(name);
        let next = std::mem::take(self);
        self.0 = Some(alloc_link(Some(name), Some(value), next, mask));
    }

    #[inline]
    pub fn rebind_top(&mut self, name: Nid, value: Obj, base: &Context) {
        let new_mask = base.mask() | bit(name);
        if let Some(arc) = &mut self.0 {
            if let Some(link) = link_mut(arc) {
                link.name = Some(name);
                let old_val = link.value.replace(value);
                if !link.next.same_chain(base) {
                    link.next = base.clone();
                }
                link.mask = new_mask;
                drop(old_val);
                return;
            }
        }
        *self = base.cons(name, value);
    }

    #[inline]
    pub fn try_rebind_slot(&mut self, depth: usize, value: Obj) -> Result<(), Obj> {
        let mut cur = self;
        for _ in 0..depth {
            let Some(arc) = cur.0.as_mut() else {
                return Err(value);
            };
            let Some(link) = link_mut(arc) else {
                return Err(value);
            };
            cur = &mut link.next;
        }
        let Some(arc) = cur.0.as_mut() else {
            return Err(value);
        };
        let Some(link) = link_mut(arc) else {
            return Err(value);
        };
        let old_val = link.value.replace(value);
        drop(old_val);
        Ok(())
    }

    #[inline]
    fn mask(&self) -> u64 {
        match &self.0 {
            Some(link) => link.mask,
            None => 0,
        }
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.0.is_none()
    }

    #[inline]
    pub fn raw_mask(&self) -> u64 {
        self.mask()
    }

    #[inline]
    pub fn may_bind(&self, var: Nid) -> bool {
        self.mask() & bit(var) != 0
    }

    #[inline]
    pub fn lookup_ref(&self, var: Nid) -> Option<&Obj> {
        if self.mask() & bit(var) == 0 {
            return None;
        }
        let mut cur = self;
        while let Some(link) = &cur.0 {
            if link.name == Some(var) {
                return link.value.as_ref();
            }
            cur = &link.next;
        }
        None
    }

    #[inline]
    pub fn lookup(&self, var: Nid) -> Option<Obj> {
        self.lookup_ref(var).cloned()
    }

    #[inline]
    pub fn lookup_cutoff_ref(&self, var: Nid, cutoff: bool) -> Option<&Obj> {
        if self.mask() & bit(var) == 0 {
            return None;
        }
        let mut cur = self;
        while let Some(link) = &cur.0 {
            match link.name {
                Some(name) => {
                    if name == var {
                        return link.value.as_ref();
                    }
                }
                None => {
                    if cutoff {
                        return None;
                    }
                }
            }
            cur = &link.next;
        }
        None
    }

    #[inline]
    pub fn lookup_cutoff(&self, var: Nid, cutoff: bool) -> Option<Obj> {
        self.lookup_cutoff_ref(var, cutoff).cloned()
    }

    #[inline]
    pub fn nid_bit(var: Nid) -> u64 {
        bit(var)
    }

    #[inline]
    pub fn binds_any(&self, mask: u64, nids: &[Nid]) -> bool {
        if self.mask() & mask == 0 {
            return false;
        }
        let mut cur = self;
        while let Some(link) = &cur.0 {
            if let Some(name) = link.name {
                if nids.contains(&name) {
                    return true;
                }
            }
            cur = &link.next;
        }
        false
    }

    pub fn same_chain(&self, other: &Context) -> bool {
        match (&self.0, &other.0) {
            (None, None) => true,
            (Some(left), Some(right)) => Arc::ptr_eq(left, right),
            _ => false,
        }
    }
}

#[cfg(test)]
#[path = "context_tests.rs"]
mod tests;
