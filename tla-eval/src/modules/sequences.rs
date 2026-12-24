//! O módulo `Sequences`: as operações sobre tuplas (e cadeias, que o TLC trata como sequências de caracteres) e o conjunto `Seq(S)`.
//!
//! Derivado de `tlc2/module/Sequences.java` do TLA+ Tools, tag v1.7.4 (commit 5a47802b). Licença MIT do original: veja
//! NOTICE.

use std::any::Any;

use tla_msg::ec;
use tla_value::error::VResult;
use tla_value::Value;

use super::support::{eval_error, ppr};
use crate::opcode::eval_control;
use crate::values::{UserObj, UserValue};

/// `Sequences` como `UserObj`: `Seq(S)`, o conjunto das sequências sobre `S`, com um limite de
/// tamanho que as bibliotecas de TLA+ não usam (`Integer.MAX_VALUE`).
#[derive(Debug)]
pub struct SeqSet {
    range: Value,
    size: i32,
}

impl SeqSet {
    pub(crate) fn range(&self) -> &Value {
        &self.range
    }

    fn text(&self) -> VResult<String> {
        let mut out = String::new();
        self.print(&mut out, 0, true)?;
        Ok(out)
    }
}

impl UserObj for SeqSet {
    fn compare_to(&self, other: &Value) -> VResult<i32> {
        if let Some(seq) = UserValue::obj_of::<SeqSet>(other) {
            let cmp = self.size.wrapping_sub(seq.size);
            if cmp == 0 {
                return self.range.compare_to(&seq.range);
            }
            return Ok(cmp);
        }
        if matches!(other, Value::Model(_)) {
            return Ok(1);
        }
        Err(eval_error(
            ec::TLC_MODULE_COMPARE_VALUE,
            &[&tla_value::ppr(&self.text()?), &ppr(other)?],
        ))
    }

    fn member(&self, s: &Value) -> VResult<bool> {
        let Some(Value::Tuple(tuple)) = s.to_tuple()? else {
            if let Value::Model(model) = s {
                return model.model_value_member_of(&self.text()?);
            }
            return Err(eval_error(
                ec::TLC_MODULE_CHECK_MEMBER_OF,
                &[&ppr(s)?, &tla_value::ppr(&self.text()?)],
            ));
        };
        if tuple.elems.len() as i64 > i64::from(self.size) {
            return Ok(false);
        }
        for elem in &tuple.elems {
            if !self.range.member(elem)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn is_finite(&self) -> bool {
        self.size != i32::MAX
    }

    fn print(&self, out: &mut String, offset: i32, swallow: bool) -> VResult<()> {
        if self.size == i32::MAX {
            out.push_str("Seq(");
            self.range.print(out, offset, swallow)?;
            out.push(')');
        } else {
            out.push_str("BSeq(");
            self.range.print(out, offset, swallow)?;
            out.push_str(", ");
            out.push_str(&self.size.to_string());
            out.push(')');
        }
        Ok(())
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// Os elementos da tupla em que o valor se converte (`(TupleValue) s.toTuple()`), ou `None`.
pub(super) fn elements(value: &Value) -> VResult<Option<Vec<Value>>> {
    Ok(match value.to_tuple()? {
        Some(Value::Tuple(tuple)) => Some(tuple.elems.clone()),
        _ => None,
    })
}

/// O texto de uma cadeia (`StringValue.val.toString()`).
fn string_text(value: &Value) -> Option<String> {
    match value {
        Value::Str(tok) => Some(
            tla_intern::text_of(*tok)
                .map(|text| text.to_string())
                .unwrap_or_default(),
        ),
        _ => None,
    }
}

/// O pedaço `[from, to)` da cadeia em unidades UTF-16, como `String.substring`.
fn substring(text: &str, from: usize, to: usize) -> String {
    let units: Vec<u16> = text.encode_utf16().collect();
    String::from_utf16_lossy(&units[from..to])
}

fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

pub fn seq(args: &[Value]) -> VResult<Value> {
    Ok(UserValue::new(Box::new(SeqSet {
        range: args[0].clone(),
        size: i32::MAX,
    })))
}

pub fn len(args: &[Value]) -> VResult<Value> {
    let s = &args[0];
    if let Value::Str(tok) = s {
        let count = tla_intern::with_text(*tok, utf16_len).unwrap_or(0);
        return Ok(Value::Int(count as i32));
    }
    match s.to_tuple()? {
        Some(Value::Tuple(tuple)) => Ok(Value::Int(tuple.elems.len() as i32)),
        _ => Err(eval_error(
            ec::TLC_MODULE_ONE_ARGUMENT_ERROR,
            &["Len", "sequence", &ppr(s)?],
        )),
    }
}

pub fn head(args: &[Value]) -> VResult<Value> {
    let s = &args[0];
    if let Some(text) = string_text(s) {
        if text.is_empty() {
            return Err(eval_error(ec::TLC_MODULE_APPLY_EMPTY_SEQ, &["Head"]));
        }
        return Ok(Value::string(&substring(&text, 0, 1)));
    }
    match s.to_tuple()? {
        Some(Value::Tuple(tuple)) => match tuple.elems.first() {
            Some(first) => Ok(first.clone()),
            None => Err(eval_error(ec::TLC_MODULE_APPLY_EMPTY_SEQ, &["Head"])),
        },
        _ => Err(eval_error(
            ec::TLC_MODULE_ONE_ARGUMENT_ERROR,
            &["Head", "sequence", &ppr(s)?],
        )),
    }
}

pub fn tail(args: &[Value]) -> VResult<Value> {
    let s = &args[0];
    if let Some(text) = string_text(s) {
        if text.is_empty() {
            return Err(eval_error(ec::TLC_MODULE_APPLY_EMPTY_SEQ, &["Tail"]));
        }
        return Ok(Value::string(&substring(&text, 1, utf16_len(&text))));
    }
    match s.to_tuple()? {
        Some(Value::Tuple(tuple)) => {
            if tuple.elems.is_empty() {
                return Err(eval_error(ec::TLC_MODULE_APPLY_EMPTY_SEQ, &["Tail"]));
            }
            Ok(Value::tuple(tuple.elems[1..].to_vec()))
        }
        _ => Err(eval_error(
            ec::TLC_MODULE_ONE_ARGUMENT_ERROR,
            &["Tail", "sequence", &ppr(s)?],
        )),
    }
}

pub fn cons(args: &[Value]) -> VResult<Value> {
    let (v, s) = (&args[0], &args[1]);
    let Some(elems) = elements(s)? else {
        return Err(eval_error(
            ec::TLC_MODULE_EVALUATING,
            &["Cons(v, s)", "sequence", &ppr(s)?],
        ));
    };
    let mut values = Vec::with_capacity(elems.len() + 1);
    values.push(v.clone());
    values.extend(elems);
    Ok(Value::tuple(values))
}

pub fn append(args: &[Value]) -> VResult<Value> {
    let (s, v) = (&args[0], &args[1]);
    if let Some(first) = string_text(s) {
        let Some(second) = string_text(v) else {
            return Err(eval_error(
                ec::TLC_MODULE_EVALUATING,
                &["t \\o s", "string", &ppr(v)?],
            ));
        };
        return Ok(Value::string(&format!("{first}{second}")));
    }
    let Some(mut elems) = elements(s)? else {
        return Err(eval_error(
            ec::TLC_MODULE_EVALUATING,
            &["Append(v, s)", "sequence", &ppr(s)?],
        ));
    };
    elems.push(v.clone());
    Ok(Value::tuple(elems))
}

pub fn concat(args: &[Value]) -> VResult<Value> {
    let (s1, s2) = (&args[0], &args[1]);
    if let Some(first) = string_text(s1) {
        let Some(second) = string_text(s2) else {
            return Err(eval_error(
                ec::TLC_MODULE_EVALUATING,
                &["t \\o s", "string", &ppr(s2)?],
            ));
        };
        return Ok(Value::string(&format!("{first}{second}")));
    }
    let Some(seq1) = elements(s1)? else {
        return Err(eval_error(
            ec::TLC_MODULE_EVALUATING,
            &["s \\o t", "sequence", &ppr(s1)?],
        ));
    };
    let Some(seq2) = elements(s2)? else {
        return Err(eval_error(
            ec::TLC_MODULE_EVALUATING,
            &["t \\o s", "sequence", &ppr(s2)?],
        ));
    };
    if seq1.is_empty() {
        return Ok(s2.to_tuple()?.expect("já é tupla"));
    }
    if seq2.is_empty() {
        return Ok(s1.to_tuple()?.expect("já é tupla"));
    }
    let mut values = seq1;
    values.extend(seq2);
    Ok(Value::tuple(values))
}

pub fn select_in_seq(args: &[Value]) -> VResult<Value> {
    let (s, test) = (&args[0], &args[1]);
    let Some(elems) = elements(s)? else {
        return Err(eval_error(
            ec::TLC_MODULE_ARGUMENT_ERROR,
            &["first", "SelectInSeq", "sequence", &ppr(s)?],
        ));
    };
    if !test.is_applicable() {
        return Err(eval_error(
            ec::TLC_MODULE_ARGUMENT_ERROR,
            &["second", "SelectInSeq", "function", &ppr(test)?],
        ));
    }
    for (index, elem) in elems.iter().enumerate() {
        let val = test.apply_args_with(std::slice::from_ref(elem), eval_control::CLEAR)?;
        match val {
            Value::Bool(true) => return Ok(Value::Int(index as i32 + 1)),
            Value::Bool(false) => {}
            _ => {
                return Err(eval_error(
                    ec::TLC_MODULE_ARGUMENT_ERROR,
                    &[
                        "second",
                        "SelectInSeq",
                        "boolean-valued function",
                        &ppr(test)?,
                    ],
                ));
            }
        }
    }
    Ok(Value::Int(0))
}

pub fn sub_seq(args: &[Value]) -> VResult<Value> {
    let (s, m, n) = (&args[0], &args[1], &args[2]);
    let text = string_text(s);
    let mut seq: Vec<Value> = Vec::new();
    if text.is_none() {
        match elements(s)? {
            Some(elems) => seq = elems,
            None => {
                return Err(eval_error(
                    ec::TLC_MODULE_ARGUMENT_ERROR,
                    &["first", "SubSeq", "sequence", &ppr(s)?],
                ));
            }
        }
    }
    let Value::Int(beg) = m else {
        return Err(eval_error(
            ec::TLC_MODULE_ARGUMENT_ERROR,
            &["second", "SubSeq", "natural number", &ppr(m)?],
        ));
    };
    let Value::Int(end) = n else {
        return Err(eval_error(
            ec::TLC_MODULE_ARGUMENT_ERROR,
            &["third", "SubSeq", "natural number", &ppr(n)?],
        ));
    };
    let (beg, end) = (*beg, *end);
    if beg > end {
        return Ok(match text {
            Some(_) => Value::string(""),
            None => Value::tuple(Vec::new()),
        });
    }
    let len = match &text {
        Some(text) => utf16_len(text) as i32,
        None => seq.len() as i32,
    };
    if beg < 1 || beg > len {
        return Err(eval_error(
            ec::TLC_MODULE_ARGUMENT_NOT_IN_DOMAIN,
            &["second", "SubSeq", "first", &ppr(s)?, &ppr(m)?],
        ));
    }
    if end < 1 || end > len {
        return Err(eval_error(
            ec::TLC_MODULE_ARGUMENT_NOT_IN_DOMAIN,
            &["third", "SubSeq", "first", &ppr(s)?, &ppr(n)?],
        ));
    }
    if let Some(text) = text {
        return Ok(Value::string(&substring(
            &text,
            (beg - 1) as usize,
            end as usize,
        )));
    }
    Ok(Value::tuple(seq[(beg - 1) as usize..end as usize].to_vec()))
}

pub fn select_seq(args: &[Value]) -> VResult<Value> {
    let (s, test) = (&args[0], &args[1]);
    let Some(elems) = elements(s)? else {
        return Err(eval_error(
            ec::TLC_MODULE_ARGUMENT_ERROR,
            &["first", "SelectSeq", "sequence", &ppr(s)?],
        ));
    };
    if elems.is_empty() {
        return Ok(Value::tuple(Vec::new()));
    }
    if !test.is_op_value() {
        return Err(eval_error(
            ec::TLC_MODULE_ARGUMENT_ERROR,
            &["second", "SelectSeq", "operator", &ppr(test)?],
        ));
    }
    let mut kept = Vec::new();
    for elem in &elems {
        let val = test.apply_args_with(std::slice::from_ref(elem), eval_control::CLEAR)?;
        match val {
            Value::Bool(true) => kept.push(elem.clone()),
            Value::Bool(false) => {}
            _ => {
                return Err(eval_error(
                    ec::TLC_MODULE_ARGUMENT_ERROR,
                    &[
                        "second",
                        "SelectSeq",
                        "boolean-valued operator",
                        &ppr(test)?,
                    ],
                ));
            }
        }
    }
    Ok(Value::tuple(kept))
}

pub fn insert(args: &[Value]) -> VResult<Value> {
    let (s, v, test) = (&args[0], &args[1], &args[2]);
    let Some(elems) = elements(s)? else {
        return Err(eval_error(
            ec::TLC_MODULE_ARGUMENT_ERROR,
            &["first", "Insert", "sequence", &ppr(s)?],
        ));
    };
    if !test.is_applicable() {
        return Err(eval_error(
            ec::TLC_MODULE_ARGUMENT_ERROR,
            &["second", "SubSeq", "function", &ppr(test)?],
        ));
    }
    let len = elems.len();
    let mut values: Vec<Option<Value>> = vec![None; len + 1];
    let mut idx = len;
    while idx > 0 {
        let pair = [v.clone(), elems[idx - 1].clone()];
        let val = test.apply_args_with(&pair, eval_control::CLEAR)?;
        let Value::Bool(flag) = val else {
            return Err(eval_error(
                ec::TLC_MODULE_ARGUMENT_ERROR,
                &["third", "Insert", "boolean-valued operator", &ppr(test)?],
            ));
        };
        if flag && v.compare_to(&pair[1])? < 0 {
            values[idx] = Some(pair[1].clone());
            idx -= 1;
        } else {
            values[idx] = Some(v.clone());
            break;
        }
    }
    if idx == 0 {
        values[0] = Some(v.clone());
    } else {
        for i in (0..idx).rev() {
            values[i] = Some(elems[i].clone());
        }
    }
    Ok(Value::tuple(
        values
            .into_iter()
            .map(|value| value.unwrap_or(Value::Null))
            .collect(),
    ))
}
