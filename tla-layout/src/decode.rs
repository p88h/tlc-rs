use tla_value::Value;

use crate::error::{unsupported, LayoutError};
use crate::types::{Domain, FiniteType, Kind};

impl FiniteType {
    pub fn decode(&self, slots: &[u64]) -> Result<Value, LayoutError> {
        debug_assert_eq!(slots.len(), self.slots());
        match self.kind() {
            Kind::Bool => Ok(Value::Bool(slots[0] != 0)),
            Kind::Int { .. } => Ok(Value::Int(slots[0] as i64 as i32)),
            Kind::Str(_) | Kind::Model(_) => self
                .scalar_value(slots[0] as usize)
                .ok_or_else(|| LayoutError::Outside(format!("universe index {}", slots[0]))),
            Kind::Fcn { domain, range } => {
                let width = range.slots();
                let mut values = Vec::with_capacity(domain.len());
                for position in 0..domain.len() {
                    values.push(range.decode(&slots[position * width..(position + 1) * width])?);
                }
                match domain {
                    Domain::Interval { low, high } => Ok(Value::fcn_interval(*low, *high, values)),
                    Domain::Keys(universe) => Ok(Value::fcn(universe.elems().to_vec(), values, true)),
                }
            }
            Kind::Record(fields) => {
                let mut values = Vec::with_capacity(fields.len());
                let mut at = 0;
                for field in fields {
                    let next = at + field.ty.slots();
                    values.push(field.ty.decode(&slots[at..next])?);
                    at = next;
                }
                Ok(Value::record(fields.iter().map(|f| f.name).collect(), values, true))
            }
            Kind::Tuple(elems) => {
                let mut values = Vec::with_capacity(elems.len());
                let mut at = 0;
                for ty in elems {
                    let next = at + ty.slots();
                    values.push(ty.decode(&slots[at..next])?);
                    at = next;
                }
                Ok(Value::tuple(values))
            }
            Kind::Subset { elem, count } => {
                let mut members = Vec::new();
                for position in 0..*count {
                    if slots[position / 64] >> (position % 64) & 1 == 1 {
                        members.push(
                            elem.scalar_value(position)
                                .ok_or_else(|| unsupported("a subset element outside its universe"))?,
                        );
                    }
                }
                Ok(Value::set(members, true))
            }
        }
    }
}
