// obsidian-vault/01-Architecture/FRONTIER-STORE.md
use std::sync::Arc;

use tla_eval::state::StateMut;
use tla_intern::Tok;
use tla_value::fcn_rcd::FcnRcd;
use tla_value::interval::Interval;
use tla_value::model::ModelValue;
use tla_value::record::Record;
use tla_value::set_enum::SetEnum;
use tla_value::tuple::Tuple;
use tla_value::Value;

use super::schema_cache::{fallback_dom_schema, fallback_rcd_schema};
use super::state_codec::SideTable;
use super::wire::{
    WireReader, FCN_SCHEMA_INLINE_BASE, FCN_SCHEMA_INLINE_END, INT_INLINE_BASE, INT_INLINE_END,
    INT_INLINE_MIN, MODEL_INLINE_BASE, MODEL_INLINE_END, RCD_SCHEMA_INLINE_BASE,
    RCD_SCHEMA_INLINE_END, REF_INLINE_BASE, REF_INLINE_END, SET_NORM_INLINE_BASE,
    SET_NORM_INLINE_END, TAG_DEF_REF, TAG_FALSE, TAG_FCN_DOM, TAG_FCN_INTV, TAG_FCN_SCHEMA,
    TAG_INT, TAG_INTERVAL, TAG_MODEL, TAG_MODEL_ID, TAG_NONE, TAG_NULL, TAG_RECORD,
    TAG_RECORD_SCHEMA, TAG_REF, TAG_SAME_PREV, TAG_SET, TAG_SET_NORM, TAG_SIDE, TAG_STR, TAG_TRUE,
    TAG_TUPLE, TAG_UNDEF, TUPLE_INLINE_BASE, TUPLE_INLINE_END,
};

pub fn decode_slab_records(
    bytes: &[u8],
    expected_count: usize,
    level: u32,
    side: &SideTable,
) -> Vec<(usize, u64, u32, Arc<StateMut>)> {
    let mut reader = WireReader::new(bytes);
    let mut out: Vec<(usize, u64, u32, Arc<StateMut>)> = Vec::with_capacity(expected_count);
    let mut refs: Vec<Value> = Vec::new();
    while !reader.is_empty() {
        let payload_len = reader.read_var_u32();
        if payload_len == 0 {
            refs.clear();
            continue;
        }
        let loc = reader.read_var_u64() as usize;
        let fingerprint = reader.read_u64();
        let num_vars = reader.read_var_u32() as usize;
        let mut slots = Vec::with_capacity(num_vars);
        for slot_idx in 0..num_vars {
            let tag = reader.read_u8();
            if tag == TAG_NONE {
                slots.push(None);
            } else if tag == TAG_SAME_PREV {
                let prev = out
                    .last()
                    .expect("corrupted state slab: TAG_SAME_PREV without previous state");
                slots.push(prev.3.value_at_owned(slot_idx));
            } else {
                slots.push(Some(decode_value_with_tag(
                    &mut reader,
                    tag,
                    side,
                    &mut refs,
                )));
            }
        }
        out.push((
            loc,
            fingerprint,
            level,
            Arc::new(StateMut::from_opt_values(slots)),
        ));
    }
    out
}

#[inline]
fn decode_value(reader: &mut WireReader<'_>, side: &SideTable, refs: &mut Vec<Value>) -> Value {
    let tag = reader.read_u8();
    decode_value_with_tag(reader, tag, side, refs)
}

#[inline]
fn decode_set_body(
    reader: &mut WireReader<'_>,
    is_norm: bool,
    len: usize,
    side: &SideTable,
    refs: &mut Vec<Value>,
) -> Value {
    let mut elems = Vec::with_capacity(len);
    for _ in 0..len {
        elems.push(decode_value(reader, side, refs));
    }
    if elems.is_empty() && is_norm {
        Value::set(elems, true)
    } else {
        Value::Set(Arc::new(SetEnum::new(elems, is_norm)))
    }
}

#[inline]
fn decode_tuple_body(
    reader: &mut WireReader<'_>,
    len: usize,
    side: &SideTable,
    refs: &mut Vec<Value>,
) -> Value {
    let mut elems = Vec::with_capacity(len);
    for _ in 0..len {
        elems.push(decode_value(reader, side, refs));
    }
    if elems.is_empty() {
        Value::tuple(elems)
    } else {
        Value::Tuple(Arc::new(Tuple { elems }))
    }
}

#[inline]
fn decode_rcd_schema_body(
    reader: &mut WireReader<'_>,
    schema_id: u32,
    side: &SideTable,
    refs: &mut Vec<Value>,
) -> Value {
    let shared_names = side.schemas().resolve_rcd(schema_id);
    let len = shared_names.len();
    let mut values = Vec::with_capacity(len);
    for _ in 0..len {
        values.push(decode_value(reader, side, refs));
    }
    Value::Record(Arc::new(Record::with_shared_names(
        shared_names,
        values,
        true,
    )))
}

#[inline]
fn decode_fcn_schema_body(
    reader: &mut WireReader<'_>,
    schema_id: u32,
    side: &SideTable,
    refs: &mut Vec<Value>,
) -> Value {
    let shared_dom = side.schemas().resolve_fcn(schema_id);
    let len = shared_dom.len();
    let mut values = Vec::with_capacity(len);
    for _ in 0..len {
        values.push(decode_value(reader, side, refs));
    }
    Value::Fcn(Arc::new(FcnRcd::with_shared_domain(
        shared_dom, values, true,
    )))
}

fn decode_value_with_tag(
    reader: &mut WireReader<'_>,
    tag: u8,
    side: &SideTable,
    refs: &mut Vec<Value>,
) -> Value {
    match tag {
        REF_INLINE_BASE..=REF_INLINE_END => refs[(tag - REF_INLINE_BASE) as usize].clone(),
        INT_INLINE_BASE..=INT_INLINE_END => {
            Value::Int(INT_INLINE_MIN + i32::from(tag - INT_INLINE_BASE))
        }
        TUPLE_INLINE_BASE..=TUPLE_INLINE_END => {
            decode_tuple_body(reader, usize::from(tag - TUPLE_INLINE_BASE), side, refs)
        }
        SET_NORM_INLINE_BASE..=SET_NORM_INLINE_END => decode_set_body(
            reader,
            true,
            usize::from(tag - SET_NORM_INLINE_BASE),
            side,
            refs,
        ),
        RCD_SCHEMA_INLINE_BASE..=RCD_SCHEMA_INLINE_END => {
            decode_rcd_schema_body(reader, u32::from(tag - RCD_SCHEMA_INLINE_BASE), side, refs)
        }
        FCN_SCHEMA_INLINE_BASE..=FCN_SCHEMA_INLINE_END => {
            decode_fcn_schema_body(reader, u32::from(tag - FCN_SCHEMA_INLINE_BASE), side, refs)
        }
        MODEL_INLINE_BASE..=MODEL_INLINE_END => Value::Model(
            side.schemas()
                .resolve_model(u32::from(tag - MODEL_INLINE_BASE)),
        ),
        TAG_DEF_REF => {
            let val = decode_value(reader, side, refs);
            refs.push(val.clone());
            val
        }
        TAG_REF => {
            let id = reader.read_var_u32() as usize;
            refs[id].clone()
        }
        TAG_FALSE => Value::Bool(false),
        TAG_TRUE => Value::Bool(true),
        TAG_INT => Value::Int(reader.read_zigzag_i32()),
        TAG_STR => Value::Str(Tok::from_raw(reader.read_var_u32())),
        TAG_MODEL_ID => Value::Model(side.schemas().resolve_model(reader.read_var_u32())),
        TAG_MODEL => {
            let val = Tok::from_raw(reader.read_var_u32());
            let index = reader.read_var_u32() as u16;
            let ty = reader.read_var_u32() as u16;
            Value::Model(ModelValue { val, index, ty })
        }
        TAG_UNDEF => Value::Undef,
        TAG_NULL => Value::Null,
        TAG_INTERVAL => {
            let low = reader.read_zigzag_i32();
            let high = reader.read_zigzag_i32();
            Value::Interval(Interval::new(low, high))
        }
        TAG_SET_NORM => {
            let len = reader.read_var_u32() as usize;
            decode_set_body(reader, true, len, side, refs)
        }
        TAG_SET => {
            let is_norm = reader.read_u8() != 0;
            let len = reader.read_var_u32() as usize;
            decode_set_body(reader, is_norm, len, side, refs)
        }
        TAG_TUPLE => {
            let len = reader.read_var_u32() as usize;
            decode_tuple_body(reader, len, side, refs)
        }
        TAG_RECORD_SCHEMA => {
            let schema_id = reader.read_var_u32();
            decode_rcd_schema_body(reader, schema_id, side, refs)
        }
        TAG_RECORD => {
            let is_norm = reader.read_u8() != 0;
            let len = reader.read_var_u32() as usize;
            let mut names = Vec::with_capacity(len);
            for _ in 0..len {
                names.push(Tok::from_raw(reader.read_var_u32()));
            }
            let mut values = Vec::with_capacity(len);
            for _ in 0..len {
                values.push(decode_value(reader, side, refs));
            }
            if is_norm {
                let shared_names = fallback_rcd_schema(names);
                Value::Record(Arc::new(Record::with_shared_names(
                    shared_names,
                    values,
                    true,
                )))
            } else {
                Value::Record(Arc::new(Record::new(names, values, false)))
            }
        }
        TAG_FCN_INTV => {
            let low = reader.read_zigzag_i32();
            let high = reader.read_zigzag_i32();
            let len = reader.read_var_u32() as usize;
            let mut values = Vec::with_capacity(len);
            for _ in 0..len {
                values.push(decode_value(reader, side, refs));
            }
            Value::Fcn(Arc::new(FcnRcd::from_interval(
                Interval::new(low, high),
                values,
            )))
        }
        TAG_FCN_SCHEMA => {
            let schema_id = reader.read_var_u32();
            decode_fcn_schema_body(reader, schema_id, side, refs)
        }
        TAG_FCN_DOM => {
            let is_norm = reader.read_u8() != 0;
            let len = reader.read_var_u32() as usize;
            let mut domain = Vec::with_capacity(len);
            for _ in 0..len {
                domain.push(decode_value(reader, side, refs));
            }
            let mut values = Vec::with_capacity(len);
            for _ in 0..len {
                values.push(decode_value(reader, side, refs));
            }
            if is_norm {
                if let Some(shared_dom) = fallback_dom_schema(&domain) {
                    return Value::Fcn(Arc::new(FcnRcd::with_shared_domain(
                        shared_dom, values, true,
                    )));
                }
            }
            Value::Fcn(Arc::new(FcnRcd::from_domain(domain, values, is_norm)))
        }
        TAG_SIDE => {
            let id = reader.read_var_u32();
            side.take(id)
        }
        other => panic!("corrupted state slab tag {other}"),
    }
}
