use tla_value::{kind, Fp64, Value};

use crate::error::LayoutError;
use crate::types::{Domain, FiniteType, Kind};

impl FiniteType {
    pub fn fingerprint(&self, fp64: &Fp64, slots: &[u64], fp: u64) -> Result<u64, LayoutError> {
        match self.kind() {
            Kind::Bool => Ok(fp64.extend_byte_byte(
                fp,
                kind::BOOLVALUE,
                if slots[0] != 0 { b't' } else { b'f' },
            )),
            Kind::Int { .. } => {
                Ok(fp64.extend_byte_int(fp, kind::INTVALUE, slots[0] as i64 as i32))
            }
            Kind::Enum(universe) => match universe.value_at(slots[0] as usize) {
                Some(member) => scalar(fp64, member, fp),
                None => Err(LayoutError::Outside(format!("universe index {}", slots[0]))),
            },
            Kind::Fcn { domain, range } => {
                let width = range.slots();
                let count = domain.len();
                let mut fp = fp64.extend_byte_int(fp, kind::FCNRCDVALUE, count as i32);
                for position in 0..count {
                    fp = match domain {
                        Domain::Interval { low, .. } => fp64.extend_byte_int(
                            fp,
                            kind::INTVALUE,
                            low.wrapping_add(position as i32),
                        ),
                        Domain::Keys(universe) => match universe.value_at(position) {
                            Some(key) => scalar(fp64, key, fp)?,
                            None => {
                                return Err(LayoutError::Outside(format!("domain key {position}")))
                            }
                        },
                    };
                    fp = range.fingerprint(
                        fp64,
                        &slots[position * width..(position + 1) * width],
                        fp,
                    )?;
                }
                Ok(fp)
            }
            Kind::Record(fields) => {
                let mut fp = fp64.extend_byte_int(fp, kind::FCNRCDVALUE, fields.len() as i32);
                let mut at = 0;
                for field in fields {
                    let next = at + field.ty.slots();
                    fp = fp64.extend_str_tok(fp, field.name);
                    fp = field.ty.fingerprint(fp64, &slots[at..next], fp)?;
                    at = next;
                }
                Ok(fp)
            }
            Kind::Tuple(elems) => {
                let mut fp = fp64.extend_byte_int(fp, kind::FCNRCDVALUE, elems.len() as i32);
                let mut at = 0;
                for (position, ty) in elems.iter().enumerate() {
                    let next = at + ty.slots();
                    fp = fp64.extend_byte_int(fp, kind::INTVALUE, position as i32 + 1);
                    fp = ty.fingerprint(fp64, &slots[at..next], fp)?;
                    at = next;
                }
                Ok(fp)
            }
            Kind::Seq { elem, cap } => {
                let len = slots[0] as usize;
                if len > *cap {
                    return Err(LayoutError::Outside(format!("sequence length {len}")));
                }
                let width = elem.slots();
                let mut fp = fp64.extend_byte_int(fp, kind::FCNRCDVALUE, len as i32);
                for position in 0..len {
                    let from = 1 + position * width;
                    fp = fp64.extend_byte_int(fp, kind::INTVALUE, position as i32 + 1);
                    fp = elem.fingerprint(fp64, &slots[from..from + width], fp)?;
                }
                Ok(fp)
            }
            Kind::Union(variants) => {
                let variant = variants
                    .get(slots[0] as usize)
                    .ok_or_else(|| LayoutError::Outside(format!("union tag {}", slots[0])))?;
                variant.fingerprint(fp64, &slots[1..=variant.slots()], fp)
            }
            Kind::Subset { members, .. } => {
                let chosen: i32 = slots.iter().map(|word| word.count_ones() as i32).sum();
                let mut fp = fp64.extend_byte_int(fp, kind::SETENUMVALUE, chosen);
                for (position, member) in members.iter().enumerate() {
                    if slots[position / 64] >> (position % 64) & 1 == 1 {
                        fp = scalar(fp64, member, fp)?;
                    }
                }
                Ok(fp)
            }
        }
    }
}

#[inline]
fn scalar(fp64: &Fp64, value: &Value, fp: u64) -> Result<u64, LayoutError> {
    match value {
        Value::Bool(flag) => {
            Ok(fp64.extend_byte_byte(fp, kind::BOOLVALUE, if *flag { b't' } else { b'f' }))
        }
        Value::Int(number) => Ok(fp64.extend_byte_int(fp, kind::INTVALUE, *number)),
        Value::Str(tok) => Ok(fp64.extend_str_tok(fp, *tok)),
        Value::Model(model) => {
            Ok(fp64.extend_byte_int(fp, kind::MODELVALUE, model.val.get() as i32))
        }
        other => Ok(other.fingerprint(fp64, fp)?),
    }
}
