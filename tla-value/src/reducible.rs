//! Os conjuntos que se reduzem na hora, sem ficar preguiçosos: união, interseção e diferença de um conjunto enumerado ou de um intervalo com outro conjunto (`Reducible`).
//!
//! Derivado de `tlc2/value/impl/SetEnumValue.java e IntervalValue.java (diff, cap e cup)` do TLA+ Tools, tag v1.7.4 (commit 5a47802b). Licença MIT do original: veja
//! NOTICE.

use crate::error::VResult;
use crate::set_enum::check_room;
use crate::value::{npe, Value};

impl Value {
    /// `v instanceof Reducible`: conjunto enumerado ou intervalo.
    pub fn is_reducible(&self) -> bool {
        matches!(self, Value::Set(_) | Value::Interval(_))
    }

    /// Percorre os elementos na ordem em que o `Reducible` os guarda, sem normalizar e sem alocar
    /// um vetor intermediário.
    fn for_each_reducible(&self, mut visit: impl FnMut(Value) -> VResult<()>) -> VResult<()> {
        match self {
            Value::Set(set) => {
                let len = set.raw_len();
                for i in 0..len {
                    visit(set.raw_at(i))?;
                }
                Ok(())
            }
            Value::Interval(interval) => {
                for i in i64::from(interval.low)..=i64::from(interval.high) {
                    visit(Value::Int(i as i32))?;
                }
                Ok(())
            }
            _ => unreachable!("conferido por is_reducible"),
        }
    }

    /// `Reducible.diff(val)`: os elementos que não estão em `val`.
    pub fn reducible_diff(&self, val: &Value) -> VResult<Value> {
        crate::source::guard(self, || self.reducible_diff_unguarded(val))
    }

    /// `reducible_diff` sem o embrulho da exceção (`source::guard`).
    fn reducible_diff_unguarded(&self, val: &Value) -> VResult<Value> {
        self.filter_into_set(val, false)
    }

    /// `Reducible.cap(val)`: os elementos que estão em `val`.
    pub fn reducible_cap(&self, val: &Value) -> VResult<Value> {
        crate::source::guard(self, || self.reducible_cap_unguarded(val))
    }

    /// `reducible_cap` sem o embrulho da exceção (`source::guard`).
    fn reducible_cap_unguarded(&self, val: &Value) -> VResult<Value> {
        self.filter_into_set(val, true)
    }

    /// O corpo comum de `diff` e `cap`: o conjunto enumerado dos elementos cuja pertinência em
    /// `val` é `keep_members`. Um intervalo dá um conjunto normalizado; um conjunto enumerado
    /// herda a marca que tem depois do laço.
    fn filter_into_set(&self, val: &Value, keep_members: bool) -> VResult<Value> {
        let mut kept = Vec::new();
        self.for_each_reducible(|elem| {
            if val.member(&elem)? == keep_members {
                check_room(kept.len())?;
                kept.push(elem);
            }
            Ok(())
        })?;
        let normalized = match self {
            Value::Interval(_) => true,
            _ => self.is_normalized(),
        };
        Ok(Value::set(kept, normalized))
    }

    /// `Reducible.cup(set)`: se `set` também se reduz, o conjunto enumerado com os elementos de
    /// `self` e os de `set` que ainda não estão; senão a união preguiçosa.
    pub fn reducible_cup(&self, set: &Value) -> VResult<Value> {
        crate::source::guard(self, || self.reducible_cup_unguarded(set))
    }

    /// `reducible_cup` sem o embrulho da exceção (`source::guard`).
    fn reducible_cup_unguarded(&self, set: &Value) -> VResult<Value> {
        let empty = match self {
            Value::Set(own) => own.raw_len() == 0,
            Value::Interval(interval) => interval.size()? == 0,
            _ => unreachable!("conferido por is_reducible"),
        };
        if empty {
            return Ok(set.clone());
        }
        if let (Value::Set(own), Value::Set(other)) = (self, set) {
            return self.reducible_cup_sets(own, set, other);
        }
        if set.is_reducible() {
            let own_cap = match self {
                Value::Set(own) => own.raw_len(),
                Value::Interval(interval) => interval.size()?.max(0) as usize,
                _ => 0,
            };
            let other_cap = match set {
                Value::Set(other) => other.raw_len(),
                Value::Interval(interval) => interval.size()?.max(0) as usize,
                _ => 0,
            };
            let mut cup_elems = Vec::with_capacity(
                own_cap
                    .saturating_add(other_cap)
                    .min(crate::set_enum::set_bound()),
            );
            self.for_each_reducible(|elem| {
                check_room(cup_elems.len())?;
                cup_elems.push(elem);
                Ok(())
            })?;
            let mut elements = set.elements()?.unwrap_or_else(|| npe());
            while let Some(elem) = elements.next_element()? {
                if !self.member(&elem)? {
                    check_room(cup_elems.len())?;
                    cup_elems.push(elem);
                }
            }
            return Ok(Value::set(cup_elems, false));
        }
        Ok(Value::cup(self.clone(), set.clone()))
    }

    pub fn reducible_cup_singleton(&self, elem: &Value) -> VResult<Value> {
        if let Value::Set(own) = self {
            if !crate::source::is_recording() {
                if own.raw_len() == 0 {
                    let keep_norm = !matches!(elem, Value::Null | Value::Undef | Value::Ext(_));
                    return Ok(Value::set(vec![elem.clone()], keep_norm));
                }
                if own.is_normalized() {
                    let own_elems = own.normalized_elems()?;
                    check_room(own_elems.len() - 1)?;
                    if !own_elems
                        .iter()
                        .any(|e| matches!(e, Value::Null | Value::Undef | Value::Ext(_)))
                    {
                        match search_insert_pos(own_elems, elem)? {
                            None => return Ok(self.clone()),
                            Some(pos) => {
                                check_room(own_elems.len())?;
                                let mut merged = Vec::with_capacity(own_elems.len() + 1);
                                merged.extend_from_slice(&own_elems[..pos]);
                                merged.push(elem.clone());
                                merged.extend_from_slice(&own_elems[pos..]);
                                let keep_norm = !matches!(elem, Value::Undef | Value::Ext(_));
                                return Ok(Value::set(merged, keep_norm));
                            }
                        }
                    }
                }
            }
        }
        self.reducible_cup(&Value::set(vec![elem.clone()], false))
    }

    pub fn reducible_diff_singleton(&self, elem: &Value) -> VResult<Value> {
        if let Value::Set(own) = self {
            if !crate::source::is_recording() && own.is_normalized() {
                let own_elems = own.normalized_elems()?;
                if own_elems.is_empty() {
                    return Ok(self.clone());
                }
                let safe_type = match (elem, &own_elems[0]) {
                    (Value::Model(m), _) if m.ty == 0 => true,
                    (Value::Int(_), Value::Int(_))
                    | (Value::Str(_), Value::Str(_))
                    | (Value::Bool(_), Value::Bool(_))
                    | (Value::Record(_), Value::Record(_)) => true,
                    _ => false,
                };
                if safe_type
                    && !own_elems
                        .iter()
                        .any(|e| matches!(e, Value::Null | Value::Undef | Value::Ext(_)))
                {
                    if let Ok(found) = search_exact_pos(own_elems, elem) {
                        return match found {
                            None => Ok(self.clone()),
                            Some(pos) => {
                                let mut out = Vec::with_capacity(own_elems.len() - 1);
                                out.extend_from_slice(&own_elems[..pos]);
                                out.extend_from_slice(&own_elems[pos + 1..]);
                                Ok(Value::set(out, true))
                            }
                        };
                    }
                }
            }
        }
        self.reducible_diff(&Value::set(vec![elem.clone()], false))
    }

    fn reducible_cup_sets(
        &self,
        own: &crate::set_enum::SetEnum,
        other_val: &Value,
        other: &crate::set_enum::SetEnum,
    ) -> VResult<Value> {
        if own.is_normalized() {
            let own_elems = own.normalized_elems()?;
            check_room(own_elems.len() - 1)?;
            let other_all = crate::source::guard(other_val, || other.normalized_elems())?;
            let other_len = other_all
                .iter()
                .position(|elem| matches!(elem, Value::Null))
                .unwrap_or(other_all.len());
            let other_elems = &other_all[..other_len];
            if other_elems.is_empty() {
                if !crate::source::is_recording() {
                    return Ok(self.clone());
                }
                return Ok(Value::set(own_elems.to_vec(), true));
            }
            if !own_elems
                .iter()
                .any(|elem| matches!(elem, Value::Null | Value::Undef | Value::Ext(_)))
            {
                if other_elems.len() == 1 {
                    let elem = &other_elems[0];
                    match search_insert_pos(own_elems, elem)? {
                        None => {
                            if !crate::source::is_recording() {
                                return Ok(self.clone());
                            }
                            return Ok(Value::set(own_elems.to_vec(), true));
                        }
                        Some(pos) => {
                            check_room(own_elems.len())?;
                            let mut merged = Vec::with_capacity(own_elems.len() + 1);
                            merged.extend_from_slice(&own_elems[..pos]);
                            merged.push(elem.clone());
                            merged.extend_from_slice(&own_elems[pos..]);
                            let keep_norm = !matches!(elem, Value::Undef | Value::Ext(_));
                            return Ok(Value::set(merged, keep_norm));
                        }
                    }
                }
                let mut missing: Vec<(usize, &Value)> = Vec::with_capacity(other_elems.len());
                let mut keep_norm = true;
                let mut prev_pos = 0usize;
                for elem in other_elems {
                    if let Some(pos) = search_insert_pos(own_elems, elem)? {
                        check_room(own_elems.len() + missing.len())?;
                        if pos < prev_pos || matches!(elem, Value::Undef | Value::Ext(_)) {
                            keep_norm = false;
                        }
                        prev_pos = pos;
                        missing.push((pos, elem));
                    }
                }
                if missing.is_empty() {
                    if !crate::source::is_recording() {
                        return Ok(self.clone());
                    }
                    return Ok(Value::set(own_elems.to_vec(), true));
                }
                let mut merged = Vec::with_capacity(own_elems.len() + missing.len());
                if keep_norm {
                    let mut cursor = 0usize;
                    for (pos, elem) in missing {
                        merged.extend_from_slice(&own_elems[cursor..pos]);
                        merged.push(elem.clone());
                        cursor = pos;
                    }
                    merged.extend_from_slice(&own_elems[cursor..]);
                    return Ok(Value::set(merged, true));
                }
                merged.extend_from_slice(own_elems);
                for (_, elem) in missing {
                    merged.push(elem.clone());
                }
                return Ok(Value::set(merged, false));
            }
        }
        let own_len = own.raw_len();
        let mut cup_elems = Vec::with_capacity(
            own_len
                .saturating_add(other.raw_len())
                .min(crate::set_enum::set_bound()),
        );
        self.for_each_reducible(|elem| {
            check_room(cup_elems.len())?;
            cup_elems.push(elem);
            Ok(())
        })?;
        let other_all = crate::source::guard(other_val, || other.normalized_elems())?;
        let other_len = other_all
            .iter()
            .position(|elem| matches!(elem, Value::Null))
            .unwrap_or(other_all.len());
        for elem in &other_all[..other_len] {
            if !self.member(elem)? {
                check_room(cup_elems.len())?;
                cup_elems.push(elem.clone());
            }
        }
        Ok(Value::set(cup_elems, false))
    }
}

#[inline]
fn search_insert_pos(elems: &[Value], elem: &Value) -> VResult<Option<usize>> {
    let (mut low, mut high) = (0usize, elems.len());
    while low < high {
        let mid = (low + high) >> 1;
        let cmp = elem.compare_to_fast(&elems[mid])?;
        if cmp == 0 {
            return Ok(None);
        }
        if cmp < 0 {
            high = mid;
        } else {
            low = mid + 1;
        }
    }
    Ok(Some(low))
}

#[inline]
fn search_exact_pos(elems: &[Value], elem: &Value) -> VResult<Option<usize>> {
    let (mut low, mut high) = (0usize, elems.len());
    while low < high {
        let mid = (low + high) >> 1;
        let cmp = elem.compare_to_fast(&elems[mid])?;
        if cmp == 0 {
            return Ok(Some(mid));
        }
        if cmp < 0 {
            high = mid;
        } else {
            low = mid + 1;
        }
    }
    Ok(None)
}
