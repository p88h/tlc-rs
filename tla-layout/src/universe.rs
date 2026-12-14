use std::collections::HashMap;

use tla_intern::Tok;
use tla_value::Value;

use crate::error::{unsupported, LayoutError};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Key {
    Int(i32),
    Name(Tok),
}

pub(crate) fn key_of(value: &Value) -> Option<Key> {
    match value {
        Value::Int(number) => Some(Key::Int(*number)),
        Value::Str(tok) => Some(Key::Name(*tok)),
        Value::Model(model) => Some(Key::Name(model.val)),
        _ => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScalarKind {
    Int,
    Str,
    Model,
}

#[derive(Debug)]
pub struct Universe {
    kind: ScalarKind,
    elems: Vec<Value>,
    index: HashMap<Key, u32>,
}

impl Universe {
    pub fn new(values: Vec<Value>) -> Result<Universe, LayoutError> {
        let kind = match values.first() {
            Some(Value::Int(_)) => ScalarKind::Int,
            Some(Value::Str(_)) => ScalarKind::Str,
            Some(Value::Model(_)) => ScalarKind::Model,
            Some(_) => return Err(unsupported("a universe holds only integers, strings or model values")),
            None => return Err(unsupported("an empty universe has no scalar kind")),
        };
        for value in &values {
            let same = matches!(
                (kind, value),
                (ScalarKind::Int, Value::Int(_))
                    | (ScalarKind::Str, Value::Str(_))
                    | (ScalarKind::Model, Value::Model(_))
            );
            if !same {
                return Err(unsupported("a universe mixes scalar kinds"));
            }
        }
        let Value::Set(set) = Value::set(values, false) else {
            return Err(unsupported("a non-empty set is a set enumeration"));
        };
        let elems: Vec<Value> = set.normalized_elems()?.to_vec();
        let mut index = HashMap::with_capacity(elems.len());
        for (position, elem) in elems.iter().enumerate() {
            if let Some(key) = key_of(elem) {
                index.insert(key, position as u32);
            }
        }
        Ok(Universe { kind, elems, index })
    }

    pub fn kind(&self) -> ScalarKind {
        self.kind
    }

    pub fn len(&self) -> usize {
        self.elems.len()
    }

    pub fn is_empty(&self) -> bool {
        self.elems.is_empty()
    }

    pub fn elems(&self) -> &[Value] {
        &self.elems
    }

    pub fn value_at(&self, position: usize) -> Option<&Value> {
        self.elems.get(position)
    }

    pub fn index_of(&self, value: &Value) -> Option<usize> {
        let key = key_of(value)?;
        self.index.get(&key).map(|position| *position as usize)
    }
}
