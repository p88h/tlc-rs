use tla_value::{kind, Fp64};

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
            Kind::Int { .. } => Ok(fp64.extend_byte_int(fp, kind::INTVALUE, slots[0] as i64 as i32)),
            Kind::Str(universe) => match universe.value_at(slots[0] as usize) {
                Some(tla_value::Value::Str(tok)) => Ok(fp64.extend_str_tok(fp, *tok)),
                _ => Err(LayoutError::Outside(format!("universe index {}", slots[0]))),
            },
            Kind::Model(universe) => match universe.value_at(slots[0] as usize) {
                Some(tla_value::Value::Model(model)) => {
                    Ok(fp64.extend_byte_int(fp, kind::MODELVALUE, model.val.get() as i32))
                }
                _ => Err(LayoutError::Outside(format!("universe index {}", slots[0]))),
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
                        Domain::Keys(_) => domain.key_at(position).fingerprint(fp64, fp)?,
                    };
                    fp = range.fingerprint(fp64, &slots[position * width..(position + 1) * width], fp)?;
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
            Kind::Subset { elem, count } => {
                let members: i32 = slots.iter().map(|word| word.count_ones() as i32).sum();
                let mut fp = fp64.extend_byte_int(fp, kind::SETENUMVALUE, members);
                for position in 0..*count {
                    if slots[position / 64] >> (position % 64) & 1 == 1 {
                        let member = elem.scalar_value(position).ok_or_else(|| {
                            LayoutError::Unsupported("a subset element outside its universe".into())
                        })?;
                        fp = member.fingerprint(fp64, fp)?;
                    }
                }
                Ok(fp)
            }
        }
    }
}
