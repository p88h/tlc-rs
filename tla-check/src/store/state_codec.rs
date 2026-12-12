// obsidian-vault/01-Architecture/FRONTIER-STORE.md
use std::sync::{Arc, Mutex};

use tla_eval::state::StateMut;
use tla_value::set_enum::SetEnum;
use tla_value::Value;

use super::ref_table::{put_ref_id, with_tls_ref_table, SlabRefTable};
use super::schema_cache::{take_slab_buf, with_record_scratch, SchemaBook};
use super::wire::{
    put_u64, put_var_u32, put_var_u64, put_zigzag_i32, WireReader, FCN_SCHEMA_INLINE_BASE,
    FCN_SCHEMA_INLINE_MAX, INT_INLINE_BASE, INT_INLINE_MAX, INT_INLINE_MIN, MODEL_INLINE_BASE,
    MODEL_INLINE_MAX, RCD_SCHEMA_INLINE_BASE, RCD_SCHEMA_INLINE_MAX, SET_NORM_INLINE_BASE,
    SET_NORM_INLINE_MAX, TAG_DEF_REF, TAG_FALSE, TAG_FCN_DOM, TAG_FCN_INTV, TAG_FCN_SCHEMA,
    TAG_INT, TAG_INTERVAL, TAG_MODEL, TAG_MODEL_ID, TAG_NONE, TAG_NULL, TAG_RECORD,
    TAG_RECORD_SCHEMA, TAG_SAME_PREV, TAG_SET, TAG_SET_NORM, TAG_SIDE, TAG_STR, TAG_TRUE,
    TAG_TUPLE, TAG_UNDEF, TUPLE_INLINE_BASE, TUPLE_INLINE_MAX,
};

#[derive(Debug, Default)]
pub struct SideTable {
    inner: Mutex<(Vec<Option<Value>>, Vec<u32>)>,
    schemas: SchemaBook,
}

impl SideTable {
    pub fn new() -> Arc<SideTable> {
        Arc::new(SideTable::default())
    }

    #[inline]
    pub(super) fn schemas(&self) -> &SchemaBook {
        &self.schemas
    }

    pub fn insert(&self, value: Value) -> u32 {
        let copy = value.unshared_copy();
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(free_idx) = guard.1.pop() {
            guard.0[free_idx as usize] = Some(copy);
            free_idx
        } else {
            let idx = guard.0.len();
            assert!(idx < u32::MAX as usize, "side table overflow");
            guard.0.push(Some(copy));
            idx as u32
        }
    }

    pub fn take(&self, id: u32) -> Value {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let val = guard
            .0
            .get_mut(id as usize)
            .and_then(Option::take)
            .unwrap_or(Value::Null);
        guard.1.push(id);
        val
    }
}

pub fn encode_raw_batch_buf(
    items: &[(usize, u64, u32, Arc<StateMut>)],
    side: &SideTable,
) -> Vec<u8> {
    debug_assert!(items.is_empty() || items.iter().all(|it| it.2 == items[0].2));
    let mut buf = take_slab_buf(items.len().saturating_mul(64).max(4096));
    if items.is_empty() {
        return buf;
    }
    buf.push(0);
    with_tls_ref_table(|refs| {
        let mut prev: Option<&StateMut> = None;
        for (loc, fp, _lvl, state) in items {
            encode_state_record_inner(&mut buf, *loc, *fp, state, prev, side, Some(refs));
            prev = Some(state.as_ref());
        }
    });
    buf
}

#[inline]
fn same_wire_value(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Set(x), Value::Set(y)) => Arc::ptr_eq(x, y),
        (Value::Tuple(x), Value::Tuple(y)) => Arc::ptr_eq(x, y),
        (Value::Record(x), Value::Record(y)) => Arc::ptr_eq(x, y),
        (Value::Fcn(x), Value::Fcn(y)) => Arc::ptr_eq(x, y),
        (Value::Str(x), Value::Str(y)) => x == y,
        (Value::Interval(x), Value::Interval(y)) => x == y,
        (Value::Int(x), Value::Int(y)) => x == y && (*x < INT_INLINE_MIN || *x > INT_INLINE_MAX),
        (Value::Cup(x), Value::Cup(y)) => Arc::ptr_eq(x, y),
        (Value::Cap(x), Value::Cap(y)) => Arc::ptr_eq(x, y),
        (Value::Diff(x), Value::Diff(y)) => Arc::ptr_eq(x, y),
        (Value::Union(x), Value::Union(y)) => Arc::ptr_eq(x, y),
        (Value::Subset(x), Value::Subset(y)) => Arc::ptr_eq(x, y),
        (Value::SetOfFcns(x), Value::SetOfFcns(y)) => Arc::ptr_eq(x, y),
        (Value::SetOfRcds(x), Value::SetOfRcds(y)) => Arc::ptr_eq(x, y),
        (Value::SetOfTuples(x), Value::SetOfTuples(y)) => Arc::ptr_eq(x, y),
        (Value::Ext(x), Value::Ext(y)) => Arc::ptr_eq(x, y),
        _ => false,
    }
}

pub fn encode_state_record_with_prev(
    buf: &mut Vec<u8>,
    loc: usize,
    fingerprint: u64,
    state: &StateMut,
    prev: Option<&StateMut>,
    side: &SideTable,
) {
    encode_state_record_inner(buf, loc, fingerprint, state, prev, side, None);
}

fn encode_state_record_inner(
    buf: &mut Vec<u8>,
    loc: usize,
    fingerprint: u64,
    state: &StateMut,
    prev: Option<&StateMut>,
    side: &SideTable,
    mut refs: Option<&mut SlabRefTable>,
) {
    with_record_scratch(|scratch| {
        put_var_u64(scratch, loc as u64);
        put_u64(scratch, fingerprint);
        state.with_values(|slots| {
            assert!(slots.len() <= u32::MAX as usize, "var count overflow");
            put_var_u32(scratch, slots.len() as u32);
            if let Some(prev_state) = prev {
                prev_state.with_values(|prev_slots| {
                    for (idx, slot) in slots.iter().enumerate() {
                        match slot {
                            None => scratch.push(TAG_NONE),
                            Some(v) => {
                                if prev_slots
                                    .get(idx)
                                    .and_then(Option::as_ref)
                                    .is_some_and(|pv| same_wire_value(v, pv))
                                {
                                    scratch.push(TAG_SAME_PREV);
                                } else {
                                    encode_value(scratch, v, side, refs.as_deref_mut());
                                }
                            }
                        }
                    }
                });
            } else {
                for slot in slots {
                    match slot {
                        None => scratch.push(TAG_NONE),
                        Some(v) => encode_value(scratch, v, side, refs.as_deref_mut()),
                    }
                }
            }
        });
        assert!(scratch.len() <= u32::MAX as usize, "record size overflow");
        put_var_u32(buf, scratch.len() as u32);
        buf.extend_from_slice(scratch);
    });
}

fn encode_value(
    buf: &mut Vec<u8>,
    value: &Value,
    side: &SideTable,
    mut refs: Option<&mut SlabRefTable>,
) {
    match value {
        Value::Bool(false) => buf.push(TAG_FALSE),
        Value::Bool(true) => buf.push(TAG_TRUE),
        Value::Int(v) => {
            if *v >= INT_INLINE_MIN && *v <= INT_INLINE_MAX {
                buf.push(INT_INLINE_BASE + (*v - INT_INLINE_MIN) as u8);
            } else {
                buf.push(TAG_INT);
                put_zigzag_i32(buf, *v);
            }
        }
        Value::Str(tok) => {
            buf.push(TAG_STR);
            put_var_u32(buf, tok.get());
        }
        Value::Model(m) => {
            if let Some(id) = side.schemas.intern_model(m) {
                if id <= MODEL_INLINE_MAX {
                    buf.push(MODEL_INLINE_BASE + id as u8);
                } else {
                    buf.push(TAG_MODEL_ID);
                    put_var_u32(buf, id);
                }
            } else {
                buf.push(TAG_MODEL);
                put_var_u32(buf, m.val.get());
                put_var_u32(buf, u32::from(m.index));
                put_var_u32(buf, u32::from(m.ty));
            }
        }
        Value::Undef => buf.push(TAG_UNDEF),
        Value::Null => buf.push(TAG_NULL),
        Value::Interval(intv) => {
            buf.push(TAG_INTERVAL);
            put_zigzag_i32(buf, intv.low);
            put_zigzag_i32(buf, intv.high);
        }
        Value::Set(set) => encode_set_enum(buf, set, side, refs),
        Value::Tuple(tuple) => {
            let len = tuple.elems.len();
            if len == 0 {
                buf.push(TUPLE_INLINE_BASE);
                return;
            }
            let ptr = Arc::as_ptr(tuple) as usize;
            let mut defined = false;
            if Arc::strong_count(tuple) > 1 {
                if let Some(r) = refs.as_deref() {
                    if let Some(id) = r.lookup(ptr) {
                        put_ref_id(buf, id);
                        return;
                    }
                    if r.can_define() {
                        buf.push(TAG_DEF_REF);
                        defined = true;
                    }
                }
            }
            if len <= TUPLE_INLINE_MAX {
                buf.push(TUPLE_INLINE_BASE + len as u8);
            } else {
                buf.push(TAG_TUPLE);
                put_var_u32(buf, len as u32);
            }
            for elem in &tuple.elems {
                encode_value(buf, elem, side, refs.as_deref_mut());
            }
            if defined {
                if let Some(r) = refs {
                    r.commit_defined(ptr);
                }
            }
        }
        Value::Record(rcd) => {
            let ptr = Arc::as_ptr(rcd) as usize;
            let mut defined = false;
            if Arc::strong_count(rcd) > 1 {
                if let Some(r) = refs.as_deref() {
                    if let Some(id) = r.lookup(ptr) {
                        put_ref_id(buf, id);
                        return;
                    }
                    if r.can_define() {
                        buf.push(TAG_DEF_REF);
                        defined = true;
                    }
                }
            }
            let is_norm = rcd.is_normalized();
            rcd.with_raw_parts(|names, values| {
                if is_norm {
                    if let Some(schema_id) = side.schemas.intern_rcd(rcd.shared_names_arc(), names)
                    {
                        if schema_id <= RCD_SCHEMA_INLINE_MAX {
                            buf.push(RCD_SCHEMA_INLINE_BASE + schema_id as u8);
                        } else {
                            buf.push(TAG_RECORD_SCHEMA);
                            put_var_u32(buf, schema_id);
                        }
                        for val in values {
                            encode_value(buf, val, side, refs.as_deref_mut());
                        }
                        return;
                    }
                }
                buf.push(TAG_RECORD);
                buf.push(u8::from(is_norm));
                put_var_u32(buf, names.len() as u32);
                for &tok in names {
                    put_var_u32(buf, tok.get());
                }
                for val in values {
                    encode_value(buf, val, side, refs.as_deref_mut());
                }
            });
            if defined {
                if let Some(r) = refs {
                    r.commit_defined(ptr);
                }
            }
        }
        Value::Fcn(fcn) => {
            let ptr = Arc::as_ptr(fcn) as usize;
            let mut defined = false;
            if Arc::strong_count(fcn) > 1 {
                if let Some(r) = refs.as_deref() {
                    if let Some(id) = r.lookup(ptr) {
                        put_ref_id(buf, id);
                        return;
                    }
                    if r.can_define() {
                        buf.push(TAG_DEF_REF);
                        defined = true;
                    }
                }
            }
            if let Some(intv) = fcn.intv {
                buf.push(TAG_FCN_INTV);
                put_zigzag_i32(buf, intv.low);
                put_zigzag_i32(buf, intv.high);
                fcn.with_raw_parts(|_, values| {
                    put_var_u32(buf, values.len() as u32);
                    for val in values {
                        encode_value(buf, val, side, refs.as_deref_mut());
                    }
                });
            } else {
                let is_norm = fcn.is_normalized();
                fcn.with_raw_parts(|domain, values| {
                    let dom = domain.unwrap_or(&[]);
                    if is_norm {
                        if let Some(dom_arc) = fcn.shared_domain_arc() {
                            if let Some(schema_id) = side.schemas.intern_fcn(dom_arc, dom) {
                                if schema_id <= FCN_SCHEMA_INLINE_MAX {
                                    buf.push(FCN_SCHEMA_INLINE_BASE + schema_id as u8);
                                } else {
                                    buf.push(TAG_FCN_SCHEMA);
                                    put_var_u32(buf, schema_id);
                                }
                                for v in values {
                                    encode_value(buf, v, side, refs.as_deref_mut());
                                }
                                return;
                            }
                        }
                    }
                    buf.push(TAG_FCN_DOM);
                    buf.push(u8::from(is_norm));
                    put_var_u32(buf, dom.len() as u32);
                    for d in dom {
                        encode_value(buf, d, side, refs.as_deref_mut());
                    }
                    for v in values {
                        encode_value(buf, v, side, refs.as_deref_mut());
                    }
                });
            }
            if defined {
                if let Some(r) = refs {
                    r.commit_defined(ptr);
                }
            }
        }
        other => {
            if tla_value::lazy::is_expand_enabled() {
                if let Value::Ext(ext) = other {
                    if let Some(fcn_val) = ext.cached_fcn_rcd() {
                        encode_value(buf, &fcn_val, side, refs);
                        return;
                    }
                }
                if let Some(set) = other.cached_set_enum() {
                    encode_set_enum(buf, &set, side, refs);
                    return;
                }
            }
            buf.push(TAG_SIDE);
            let id = side.insert(other.clone());
            put_var_u32(buf, id);
        }
    }
}

#[inline]
fn encode_set_enum(
    buf: &mut Vec<u8>,
    set: &Arc<SetEnum>,
    side: &SideTable,
    mut refs: Option<&mut SlabRefTable>,
) {
    let is_norm = set.is_normalized();
    let ptr = Arc::as_ptr(set) as usize;
    let shared = Arc::strong_count(set) > 1;
    let mut defined = false;
    let hit = set.with_raw_elems(|elems| {
        if !elems.is_empty() && shared {
            if let Some(r) = refs.as_deref() {
                if let Some(id) = r.lookup(ptr) {
                    put_ref_id(buf, id);
                    return true;
                }
                if r.can_define() {
                    buf.push(TAG_DEF_REF);
                    defined = true;
                }
            }
        }
        if is_norm {
            if elems.len() <= SET_NORM_INLINE_MAX {
                buf.push(SET_NORM_INLINE_BASE + elems.len() as u8);
            } else {
                buf.push(TAG_SET_NORM);
                put_var_u32(buf, elems.len() as u32);
            }
        } else {
            buf.push(TAG_SET);
            buf.push(0);
            put_var_u32(buf, elems.len() as u32);
        }
        for elem in elems {
            encode_value(buf, elem, side, refs.as_deref_mut());
        }
        false
    });
    if !hit && defined {
        if let Some(r) = refs {
            r.commit_defined(ptr);
        }
    }
}

pub fn scan_slab_locs(bytes: &[u8], out: &mut Vec<usize>) {
    let mut reader = WireReader::new(bytes);
    while !reader.is_empty() {
        let payload_len = reader.read_var_u32() as usize;
        if payload_len == 0 {
            continue;
        }
        let next_pos = reader.pos() + payload_len;
        let loc = reader.read_var_u64() as usize;
        out.push(loc);
        reader.set_pos(next_pos);
    }
}
