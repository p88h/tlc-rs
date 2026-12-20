use std::sync::Arc;

use tla_value::fcn_rcd::FcnRcd;
use tla_value::Value;

use crate::error::LayoutError;
use crate::types::{Domain, FiniteType, Kind};

impl FiniteType {
    pub fn decode(&self, slots: &[u64]) -> Result<Value, LayoutError> {
        debug_assert_eq!(slots.len(), self.slots());
        match self.kind() {
            Kind::Bool => Ok(Value::Bool(slots[0] != 0)),
            Kind::Int { .. } => Ok(Value::Int(slots[0] as i64 as i32)),
            Kind::Enum(universe) => universe
                .value_at(slots[0] as usize)
                .cloned()
                .ok_or_else(|| LayoutError::Outside(format!("universe index {}", slots[0]))),
            Kind::Fcn { domain, range } => {
                let width = range.slots();
                let mut values = Vec::with_capacity(domain.len());
                for position in 0..domain.len() {
                    values.push(range.decode(&slots[position * width..(position + 1) * width])?);
                }
                match domain {
                    Domain::Interval { low, high } => {
                        Ok(Value::Fcn(Arc::new(FcnRcd::with_shared_domain(
                            FcnRcd::interval_domain_list(*low, *high),
                            values,
                            true,
                        ))))
                    }
                    Domain::Keys(universe) => {
                        Ok(Value::fcn(universe.elems().to_vec(), values, true))
                    }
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
                Ok(Value::record(
                    fields.iter().map(|f| f.name).collect(),
                    values,
                    true,
                ))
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
            Kind::Union(variants) => {
                let variant = variants
                    .get(slots[0] as usize)
                    .ok_or_else(|| LayoutError::Outside(format!("union tag {}", slots[0])))?;
                variant.decode(&slots[1..=variant.slots()])
            }
            Kind::Seq { elem, cap } => {
                let len = slots[0] as usize;
                if len > *cap {
                    return Err(LayoutError::Outside(format!("sequence length {len}")));
                }
                let width = elem.slots();
                let mut values = Vec::with_capacity(len);
                for position in 0..len {
                    let from = 1 + position * width;
                    values.push(elem.decode(&slots[from..from + width])?);
                }
                Ok(Value::tuple(values))
            }
            Kind::Subset { members, .. } => {
                let mut chosen = Vec::new();
                for (position, member) in members.iter().enumerate() {
                    if slots[position / 64] >> (position % 64) & 1 == 1 {
                        chosen.push(member.clone());
                    }
                }
                Ok(Value::set(chosen, true))
            }
        }
    }
}
