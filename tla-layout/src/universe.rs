use std::collections::HashMap;

use tla_intern::Tok;
use tla_value::Value;

use crate::error::{unsupported, LayoutError};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Key {
    Bool(bool),
    Int(i32),
    Str(Tok),
    Model(Tok),
}

pub(crate) fn key_of(value: &Value) -> Option<Key> {
    match value {
        Value::Bool(flag) => Some(Key::Bool(*flag)),
        Value::Int(number) => Some(Key::Int(*number)),
        Value::Str(tok) => Some(Key::Str(*tok)),
        Value::Model(model) => Some(Key::Model(model.val)),
        _ => None,
    }
}

#[derive(Debug)]
pub struct Universe {
    elems: Vec<Value>,
    index: HashMap<Key, u32>,
}

impl Universe {
    pub fn new(values: Vec<Value>) -> Result<Universe, LayoutError> {
        if values.is_empty() {
            return Err(unsupported("an empty universe has no members"));
        }
        if values.iter().any(|value| key_of(value).is_none()) {
            return Err(unsupported(
                "a universe holds only booleans, integers, strings or model values",
            ));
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
        Ok(Universe { elems, index })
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
