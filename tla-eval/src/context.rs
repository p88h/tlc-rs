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
fn alloc_link(name: Option<Nid>, value: Option<Obj>, next: Context, mask: u64) -> Arc<Link> {
    let reused = LINK_POOL
        .try_with(|cell| cell.try_borrow_mut().ok().and_then(|mut pool| pool.pop()))
        .ok()
        .flatten();
    if let Some(mut arc) = reused {
        if let Some(link) = Arc::get_mut(&mut arc) {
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
            let Some(link) = Arc::get_mut(&mut arc) else {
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
    pub fn rebind_top(&mut self, name: Nid, value: Obj, base: &Context) {
        let new_mask = base.mask() | bit(name);
        if let Some(arc) = &mut self.0 {
            if let Some(link) = Arc::get_mut(arc) {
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
            let Some(link) = Arc::get_mut(arc) else {
                return Err(value);
            };
            cur = &mut link.next;
        }
        let Some(arc) = cur.0.as_mut() else {
            return Err(value);
        };
        let Some(link) = Arc::get_mut(arc) else {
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
mod tests {
    use super::*;
    use tla_value::Value;

    fn int(context: &Context, name: u32) -> Option<i32> {
        match context.lookup(Nid(name)) {
            Some(Obj::Value(Value::Int(value))) => Some(value),
            _ => None,
        }
    }

    fn int_cutoff(context: &Context, name: u32) -> Option<i32> {
        match context.lookup_cutoff(Nid(name), true) {
            Some(Obj::Value(Value::Int(value))) => Some(value),
            _ => None,
        }
    }

    #[test]
    fn empty_context_finds_nothing() {
        assert!(Context::empty().lookup(Nid(1)).is_none());
        assert!(Context::empty().lookup_cutoff(Nid(1), true).is_none());
    }

    #[test]
    fn cons_shadows_an_earlier_binding_and_keeps_the_original_intact() {
        let first = Context::empty().cons(Nid(1), Obj::Value(Value::Int(10)));
        let second = first
            .cons(Nid(2), Obj::Value(Value::Int(20)))
            .cons(Nid(1), Obj::Value(Value::Int(30)));
        assert_eq!(int(&first, 1), Some(10));
        assert_eq!(int(&first, 2), None);
        assert_eq!(int(&second, 1), Some(30));
        assert_eq!(int(&second, 2), Some(20));
    }

    #[test]
    fn branch_stops_a_cutoff_lookup_and_is_transparent_without_cutoff() {
        let before = Context::empty().cons(Nid(1), Obj::Value(Value::Int(10)));
        let branched = Context::branch(&before).cons(Nid(2), Obj::Value(Value::Int(20)));
        assert_eq!(int(&branched, 1), Some(10));
        assert_eq!(int_cutoff(&branched, 1), None);
        assert_eq!(int_cutoff(&branched, 2), Some(20));
    }

    #[test]
    fn rebind_top_preserves_captured_snapshots_when_shared() {
        let base = Context::empty();
        let mut loop_ctx = base.cons(Nid(1), Obj::Value(Value::Int(1)));
        let captured = loop_ctx.clone();
        loop_ctx.rebind_top(Nid(1), Obj::Value(Value::Int(2)), &base);
        assert_eq!(int(&captured, 1), Some(1));
        assert_eq!(int(&loop_ctx, 1), Some(2));
        loop_ctx.rebind_top(Nid(1), Obj::Value(Value::Int(3)), &base);
        assert_eq!(int(&loop_ctx, 1), Some(3));
    }
}
