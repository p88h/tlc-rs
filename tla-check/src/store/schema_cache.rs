// obsidian-vault/01-Architecture/FRONTIER-STORE.md
use std::cell::RefCell;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use tla_intern::Tok;
use tla_value::model::ModelValue;
use tla_value::shared::SharedList;
use tla_value::Value;

const MAX_GLOBAL_SCHEMAS: usize = 4_096;
const PTR_CACHE_SLOTS: usize = 64;
const MODEL_CACHE_SLOTS: usize = 64;
const MAX_LOCAL_ARC_REFS: usize = 2_048;
const MAX_POOLED_BUFS: usize = 8;
const MAX_POOLED_BUF_CAP: usize = 256 * 1024;

static NEXT_BOOK_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AtomKey {
    Bool(bool),
    Int(i32),
    Str(u32),
    Model(u32, u16, u16),
}

impl AtomKey {
    #[inline]
    pub fn from_value(v: &Value) -> Option<AtomKey> {
        match v {
            Value::Bool(b) => Some(AtomKey::Bool(*b)),
            Value::Int(i) => Some(AtomKey::Int(*i)),
            Value::Str(t) => Some(AtomKey::Str(t.get())),
            Value::Model(m) => Some(AtomKey::Model(m.val.get(), m.index, m.ty)),
            _ => None,
        }
    }
}

type FcnSchemaStore = Vec<(Box<[AtomKey]>, Box<[Value]>)>;
type ModelKey = (u32, u16, u16);

#[derive(Debug)]
pub struct SchemaBook {
    id: u64,
    rcd_names: Mutex<Vec<Box<[Tok]>>>,
    fcn_domains: Mutex<FcnSchemaStore>,
    models: Mutex<Vec<ModelKey>>,
}

impl Default for SchemaBook {
    fn default() -> Self {
        Self::new()
    }
}

impl SchemaBook {
    pub fn new() -> SchemaBook {
        SchemaBook {
            id: NEXT_BOOK_ID.fetch_add(1, Ordering::Relaxed),
            rcd_names: Mutex::new(Vec::new()),
            fcn_domains: Mutex::new(Vec::new()),
            models: Mutex::new(Vec::new()),
        }
    }

    pub fn intern_rcd(&self, arc: &Arc<SharedList<Tok>>, names: &[Tok]) -> Option<u32> {
        let ptr = Arc::as_ptr(arc) as usize;
        if let Some(hit) = TLS_RCD_ENC.with(|cell| cell.borrow().lookup(self.id, ptr)) {
            return Some(hit);
        }
        let id = {
            let mut guard = self.rcd_names.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(pos) = guard.iter().position(|s| s.as_ref() == names) {
                pos as u32
            } else if guard.len() < MAX_GLOBAL_SCHEMAS {
                let pos = guard.len() as u32;
                guard.push(names.to_vec().into_boxed_slice());
                pos
            } else {
                return None;
            }
        };
        TLS_RCD_ENC.with(|cell| cell.borrow_mut().insert(self.id, ptr, Arc::clone(arc), id));
        Some(id)
    }

    pub fn resolve_rcd(&self, id: u32) -> Arc<SharedList<Tok>> {
        let idx = id as usize;
        if let Some(hit) = TLS_RCD_DEC.with(|cell| cell.borrow().get(self.id, idx)) {
            return hit;
        }
        let fresh = {
            let guard = self.rcd_names.lock().unwrap_or_else(|e| e.into_inner());
            let names = guard[idx].to_vec();
            Arc::new(SharedList::sealed(names))
        };
        TLS_RCD_DEC.with(|cell| cell.borrow_mut().put(self.id, idx, Arc::clone(&fresh)));
        fresh
    }

    pub fn intern_fcn(&self, arc: &Arc<SharedList<Value>>, dom: &[Value]) -> Option<u32> {
        if dom.len() > 64 {
            return None;
        }
        let ptr = Arc::as_ptr(arc) as usize;
        if let Some(hit) = TLS_FCN_ENC.with(|cell| cell.borrow().lookup(self.id, ptr)) {
            return Some(hit);
        }
        let mut keys = Vec::with_capacity(dom.len());
        for v in dom {
            keys.push(AtomKey::from_value(v)?);
        }
        let id = {
            let mut guard = self.fcn_domains.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(pos) = guard
                .iter()
                .position(|(k, _)| k.as_ref() == keys.as_slice())
            {
                pos as u32
            } else if guard.len() < MAX_GLOBAL_SCHEMAS {
                let pos = guard.len() as u32;
                guard.push((keys.into_boxed_slice(), dom.to_vec().into_boxed_slice()));
                pos
            } else {
                return None;
            }
        };
        TLS_FCN_ENC.with(|cell| cell.borrow_mut().insert(self.id, ptr, Arc::clone(arc), id));
        Some(id)
    }

    pub fn resolve_fcn(&self, id: u32) -> Arc<SharedList<Value>> {
        let idx = id as usize;
        if let Some(hit) = TLS_FCN_DEC.with(|cell| cell.borrow().get(self.id, idx)) {
            return hit;
        }
        let fresh = {
            let guard = self.fcn_domains.lock().unwrap_or_else(|e| e.into_inner());
            let dom = guard[idx].1.to_vec();
            Arc::new(SharedList::sealed(dom))
        };
        TLS_FCN_DEC.with(|cell| cell.borrow_mut().put(self.id, idx, Arc::clone(&fresh)));
        fresh
    }

    #[inline]
    pub fn intern_model(&self, m: &ModelValue) -> Option<u32> {
        let key = (m.val.get(), m.index, m.ty);
        if let Some(hit) = TLS_MODEL_ENC.with(|cell| cell.borrow().lookup(self.id, key)) {
            return Some(hit);
        }
        let id = {
            let mut guard = self.models.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(pos) = guard.iter().position(|&k| k == key) {
                pos as u32
            } else if guard.len() < MAX_GLOBAL_SCHEMAS {
                let pos = guard.len() as u32;
                guard.push(key);
                pos
            } else {
                return None;
            }
        };
        TLS_MODEL_ENC.with(|cell| cell.borrow_mut().insert(self.id, key, id));
        Some(id)
    }

    #[inline]
    pub fn resolve_model(&self, id: u32) -> ModelValue {
        let idx = id as usize;
        if let Some((tok, index, ty)) = TLS_MODEL_DEC.with(|cell| cell.borrow().get(self.id, idx)) {
            return ModelValue {
                val: Tok::from_raw(tok),
                index,
                ty,
            };
        }
        let key = {
            let guard = self.models.lock().unwrap_or_else(|e| e.into_inner());
            guard[idx]
        };
        TLS_MODEL_DEC.with(|cell| cell.borrow_mut().put(self.id, idx, key));
        ModelValue {
            val: Tok::from_raw(key.0),
            index: key.1,
            ty: key.2,
        }
    }
}

struct PtrSlot<T> {
    book_id: u64,
    id: u32,
    keep: Option<Arc<SharedList<T>>>,
}

struct PtrEncodeCache<T> {
    slots: [PtrSlot<T>; PTR_CACHE_SLOTS],
}

impl<T> PtrEncodeCache<T> {
    const fn new() -> Self {
        Self {
            slots: [const {
                PtrSlot {
                    book_id: 0,
                    id: 0,
                    keep: None,
                }
            }; PTR_CACHE_SLOTS],
        }
    }

    #[inline]
    fn slot_idx(ptr: usize) -> usize {
        ((ptr >> 4) ^ (ptr >> 13)) & (PTR_CACHE_SLOTS - 1)
    }

    #[inline]
    fn lookup(&self, book_id: u64, ptr: usize) -> Option<u32> {
        let slot = &self.slots[Self::slot_idx(ptr)];
        if slot.book_id == book_id
            && slot
                .keep
                .as_ref()
                .is_some_and(|arc| Arc::as_ptr(arc) as usize == ptr)
        {
            Some(slot.id)
        } else {
            None
        }
    }

    #[inline]
    fn insert(&mut self, book_id: u64, ptr: usize, keep: Arc<SharedList<T>>, id: u32) {
        let idx = Self::slot_idx(ptr);
        self.slots[idx] = PtrSlot {
            book_id,
            id,
            keep: Some(keep),
        };
    }
}

struct IdDecodeCache<T> {
    book_id: u64,
    items: Vec<Option<Arc<SharedList<T>>>>,
}

impl<T> IdDecodeCache<T> {
    const fn new() -> Self {
        Self {
            book_id: 0,
            items: Vec::new(),
        }
    }

    #[inline]
    fn get(&self, book_id: u64, idx: usize) -> Option<Arc<SharedList<T>>> {
        if self.book_id != book_id {
            return None;
        }
        let arc = self.items.get(idx)?.as_ref()?;
        if Arc::strong_count(arc) <= MAX_LOCAL_ARC_REFS {
            Some(Arc::clone(arc))
        } else {
            None
        }
    }

    fn put(&mut self, book_id: u64, idx: usize, arc: Arc<SharedList<T>>) {
        if self.book_id != book_id {
            self.book_id = book_id;
            self.items.clear();
        }
        if self.items.len() <= idx {
            self.items.resize(idx + 1, None);
        }
        self.items[idx] = Some(arc);
    }
}

#[derive(Clone, Copy)]
struct ModelSlot {
    book_id: u64,
    key: ModelKey,
    id: u32,
}

struct ModelEncCache {
    slots: [ModelSlot; MODEL_CACHE_SLOTS],
}

impl ModelEncCache {
    const fn new() -> Self {
        Self {
            slots: [ModelSlot {
                book_id: 0,
                key: (0, 0, 0),
                id: u32::MAX,
            }; MODEL_CACHE_SLOTS],
        }
    }

    #[inline]
    fn slot_idx(key: ModelKey) -> usize {
        ((key.0.wrapping_mul(2_654_435_761) >> 26) as usize
            ^ (key.1 as usize)
            ^ ((key.2 as usize) << 3))
            & (MODEL_CACHE_SLOTS - 1)
    }

    #[inline]
    fn lookup(&self, book_id: u64, key: ModelKey) -> Option<u32> {
        let slot = &self.slots[Self::slot_idx(key)];
        if slot.book_id == book_id && slot.id != u32::MAX && slot.key == key {
            Some(slot.id)
        } else {
            None
        }
    }

    #[inline]
    fn insert(&mut self, book_id: u64, key: ModelKey, id: u32) {
        let idx = Self::slot_idx(key);
        self.slots[idx] = ModelSlot { book_id, key, id };
    }
}

struct ModelDecCache {
    book_id: u64,
    items: Vec<Option<ModelKey>>,
}

impl ModelDecCache {
    const fn new() -> Self {
        Self {
            book_id: 0,
            items: Vec::new(),
        }
    }

    #[inline]
    fn get(&self, book_id: u64, idx: usize) -> Option<ModelKey> {
        if self.book_id != book_id {
            return None;
        }
        self.items.get(idx).copied().flatten()
    }

    fn put(&mut self, book_id: u64, idx: usize, key: ModelKey) {
        if self.book_id != book_id {
            self.book_id = book_id;
            self.items.clear();
        }
        if self.items.len() <= idx {
            self.items.resize(idx + 1, None);
        }
        self.items[idx] = Some(key);
    }
}

type FallbackRcdVec = Vec<(Vec<Tok>, Arc<SharedList<Tok>>)>;
type FallbackDomVec = Vec<(Vec<AtomKey>, Arc<SharedList<Value>>)>;

thread_local! {
    static TLS_RCD_ENC: RefCell<PtrEncodeCache<Tok>> = const { RefCell::new(PtrEncodeCache::new()) };
    static TLS_FCN_ENC: RefCell<PtrEncodeCache<Value>> = const { RefCell::new(PtrEncodeCache::new()) };
    static TLS_RCD_DEC: RefCell<IdDecodeCache<Tok>> = const { RefCell::new(IdDecodeCache::new()) };
    static TLS_FCN_DEC: RefCell<IdDecodeCache<Value>> = const { RefCell::new(IdDecodeCache::new()) };
    static TLS_MODEL_ENC: RefCell<ModelEncCache> = const { RefCell::new(ModelEncCache::new()) };
    static TLS_MODEL_DEC: RefCell<ModelDecCache> = const { RefCell::new(ModelDecCache::new()) };
    static TLS_SLAB_BUFS: RefCell<Vec<Vec<u8>>> = const { RefCell::new(Vec::new()) };
    static TLS_REC_SCRATCH: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static TLS_FALLBACK_RCD: RefCell<FallbackRcdVec> = const { RefCell::new(Vec::new()) };
    static TLS_FALLBACK_DOM: RefCell<FallbackDomVec> = const { RefCell::new(Vec::new()) };
}

pub fn with_record_scratch<R>(f: impl FnOnce(&mut Vec<u8>) -> R) -> R {
    TLS_REC_SCRATCH.with(|cell| {
        let mut buf = cell.borrow_mut();
        buf.clear();
        f(&mut buf)
    })
}

pub fn fallback_rcd_schema(names: Vec<Tok>) -> Arc<SharedList<Tok>> {
    TLS_FALLBACK_RCD.with(|cell| {
        let mut entries = cell.borrow_mut();
        for (key, shared) in entries.iter() {
            if key.as_slice() == names.as_slice() && Arc::strong_count(shared) <= 4096 {
                return Arc::clone(shared);
            }
        }
        let shared = Arc::new(SharedList::sealed(names.clone()));
        if entries.len() >= 32 {
            entries.remove(0);
        }
        entries.push((names, Arc::clone(&shared)));
        shared
    })
}

pub fn fallback_dom_schema(domain: &[Value]) -> Option<Arc<SharedList<Value>>> {
    if domain.len() > 64 {
        return None;
    }
    let mut key = Vec::with_capacity(domain.len());
    for v in domain {
        key.push(AtomKey::from_value(v)?);
    }
    TLS_FALLBACK_DOM.with(|cell| {
        let mut entries = cell.borrow_mut();
        for (k, shared) in entries.iter() {
            if k.as_slice() == key.as_slice() && Arc::strong_count(shared) <= 4096 {
                return Some(Arc::clone(shared));
            }
        }
        let shared = Arc::new(SharedList::sealed(domain.to_vec()));
        if entries.len() >= 32 {
            entries.remove(0);
        }
        entries.push((key, Arc::clone(&shared)));
        Some(shared)
    })
}

pub fn take_slab_buf(min_cap: usize) -> Vec<u8> {
    TLS_SLAB_BUFS.with(|cell| {
        let mut pool = cell.borrow_mut();
        if let Some(mut buf) = pool.pop() {
            buf.clear();
            if buf.capacity() < min_cap {
                buf.reserve(min_cap - buf.capacity());
            }
            return buf;
        }
        Vec::with_capacity(min_cap)
    })
}

pub fn recycle_slab_buf(mut buf: Vec<u8>) {
    if buf.capacity() == 0 || buf.capacity() > MAX_POOLED_BUF_CAP {
        return;
    }
    buf.clear();
    TLS_SLAB_BUFS.with(|cell| {
        let mut pool = cell.borrow_mut();
        if pool.len() < MAX_POOLED_BUFS {
            pool.push(buf);
        }
    });
}
