use tla_value::{kind, Value};

pub(crate) fn value_bytes(value: &Value, out: &mut Vec<u8>) -> Option<()> {
    match value {
        Value::Bool(flag) => {
            out.push(kind::BOOLVALUE);
            out.push(if *flag { b't' } else { b'f' });
        }
        Value::Int(number) => {
            out.push(kind::INTVALUE);
            out.extend_from_slice(&number.to_le_bytes());
        }
        Value::Str(tok) => {
            tla_intern::with_text(*tok, |text| {
                out.push(kind::STRINGVALUE);
                out.extend_from_slice(&(text.encode_utf16().count() as i32).to_le_bytes());
                out.extend(text.encode_utf16().map(|unit| unit as u8));
            })?;
        }
        Value::Model(model) => {
            out.push(kind::MODELVALUE);
            out.extend_from_slice(&(model.val.get() as i32).to_le_bytes());
        }
        Value::Set(set) => {
            let elems = set.normalized_elems().ok()?;
            out.push(kind::SETENUMVALUE);
            out.extend_from_slice(&(elems.len() as i32).to_le_bytes());
            for elem in elems {
                value_bytes(elem, out)?;
            }
        }
        Value::Interval(intv) => {
            let size = intv.size().ok()?;
            out.push(kind::SETENUMVALUE);
            out.extend_from_slice(&size.to_le_bytes());
            for i in intv.low..=intv.high {
                out.push(kind::INTVALUE);
                out.extend_from_slice(&i.to_le_bytes());
            }
        }
        Value::Tuple(tuple) => {
            out.push(kind::FCNRCDVALUE);
            out.extend_from_slice(&(tuple.elems.len() as i32).to_le_bytes());
            for (i, elem) in tuple.elems.iter().enumerate() {
                out.push(kind::INTVALUE);
                out.extend_from_slice(&(i as i32 + 1).to_le_bytes());
                value_bytes(elem, out)?;
            }
        }
        Value::Record(record) => {
            let (names, values) = record.normalized_parts().ok()?;
            out.push(kind::FCNRCDVALUE);
            out.extend_from_slice(&(names.len() as i32).to_le_bytes());
            for (&name, val) in names.iter().zip(values) {
                value_bytes(&Value::Str(name), out)?;
                value_bytes(val, out)?;
            }
        }
        Value::Fcn(fcn) => {
            let (domain, values) = fcn.normalized_parts().ok()?;
            out.push(kind::FCNRCDVALUE);
            out.extend_from_slice(&(values.len() as i32).to_le_bytes());
            match fcn.intv {
                None => {
                    for (d, v) in domain?.iter().zip(values) {
                        value_bytes(d, out)?;
                        value_bytes(v, out)?;
                    }
                }
                Some(intv) => {
                    for (i, v) in values.iter().enumerate() {
                        out.push(kind::INTVALUE);
                        out.extend_from_slice(&(i as i32).wrapping_add(intv.low).to_le_bytes());
                        value_bytes(v, out)?;
                    }
                }
            }
        }
        _ => return None,
    }
    Some(())
}
