use std::collections::HashMap;
use std::sync::Arc;

use tla_value::{kind, Value};

use crate::error::LayoutError;
use crate::state::VarLayout;
use crate::types::{Domain, FiniteType, Kind};

const MAX_OPS: usize = 1 << 16;
const MAX_BYTES: usize = 1 << 22;

const LANE: usize = 16;

type Table = Arc<[Chunk]>;

#[derive(Debug, Clone)]
struct Chunk {
    len: usize,
    data: Box<[u8]>,
}

impl Chunk {
    fn new(bytes: &[u8]) -> Chunk {
        let mut data = bytes.to_vec();
        data.resize(bytes.len().div_ceil(LANE).max(1) * LANE, 0);
        Chunk {
            len: bytes.len(),
            data: data.into_boxed_slice(),
        }
    }

    #[inline(always)]
    fn copy(&self, out: &mut [u8], pos: usize) -> usize {
        for (lane, source) in self.data.as_chunks::<LANE>().0.iter().enumerate() {
            let at = pos + lane * LANE;
            out[at..at + LANE].copy_from_slice(source);
        }
        pos + self.len
    }
}

#[derive(Debug, Clone)]
enum Op {
    Bytes(Chunk),
    Int(usize),
    Bool(usize),
    Enum(usize, Table),
    Seq {
        at: usize,
        cap: usize,
        width: usize,
        elem: Plan,
    },
    Union {
        at: usize,
        variants: Box<[Plan]>,
    },
    Subset {
        at: usize,
        members: Table,
    },
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Plan {
    ops: Vec<Op>,
    max: usize,
}

struct Budget {
    ops: usize,
    bytes: usize,
    tables: HashMap<usize, Table>,
}

struct Builder<'a> {
    ops: Vec<Op>,
    pending: Vec<u8>,
    budget: &'a mut Budget,
}

pub(crate) fn build(vars: &[VarLayout]) -> Option<Plan> {
    let mut budget = Budget {
        ops: 0,
        bytes: 0,
        tables: HashMap::new(),
    };
    let mut builder = Builder::new(&mut budget);
    for var in vars {
        builder.emit(&var.ty, var.offset)?;
    }
    builder.finish()
}

impl<'a> Builder<'a> {
    fn new(budget: &'a mut Budget) -> Builder<'a> {
        Builder {
            ops: Vec::new(),
            pending: Vec::new(),
            budget,
        }
    }

    fn finish(mut self) -> Option<Plan> {
        self.flush()?;
        let max = self
            .ops
            .iter()
            .map(Op::max)
            .fold(0usize, usize::saturating_add);
        (max <= MAX_BYTES).then_some(Plan { ops: self.ops, max })
    }

    fn flush(&mut self) -> Option<()> {
        if self.pending.is_empty() {
            return Some(());
        }
        let bytes = std::mem::take(&mut self.pending);
        self.push(Op::Bytes(Chunk::new(&bytes)))
    }

    fn push(&mut self, op: Op) -> Option<()> {
        self.budget.ops += 1;
        if self.budget.ops > MAX_OPS {
            return None;
        }
        self.ops.push(op);
        Some(())
    }

    fn put(&mut self, bytes: &[u8]) -> Option<()> {
        self.budget.bytes += bytes.len();
        if self.budget.bytes > MAX_BYTES {
            return None;
        }
        self.pending.extend_from_slice(bytes);
        Some(())
    }

    fn header(&mut self, tag: u8, count: usize) -> Option<()> {
        self.put(&[tag])?;
        self.put(&(count as i32).to_le_bytes())
    }

    fn dynamic(&mut self, op: Op) -> Option<()> {
        self.flush()?;
        self.push(op)
    }

    fn table(&mut self, key: usize, values: impl Iterator<Item = Option<Value>>) -> Option<Table> {
        if let Some(table) = self.budget.tables.get(&key) {
            return Some(table.clone());
        }
        let mut rows: Vec<Chunk> = Vec::new();
        for value in values {
            let mut bytes = Vec::new();
            scalar_bytes(&value?, &mut bytes)?;
            self.budget.bytes += bytes.len();
            if self.budget.bytes > MAX_BYTES {
                return None;
            }
            rows.push(Chunk::new(&bytes));
        }
        let table: Table = rows.into();
        self.budget.tables.insert(key, table.clone());
        Some(table)
    }

    fn sub(&mut self, ty: &FiniteType) -> Option<Plan> {
        let mut inner = Builder::new(&mut *self.budget);
        inner.emit(ty, 0)?;
        inner.finish()
    }

    fn emit(&mut self, ty: &FiniteType, at: usize) -> Option<()> {
        match ty.kind() {
            Kind::Bool => self.dynamic(Op::Bool(at)),
            Kind::Int { .. } => self.dynamic(Op::Int(at)),
            Kind::Enum(universe) => {
                let key = Arc::as_ptr(universe) as usize;
                let table = self.table(
                    key,
                    (0..universe.len()).map(|i| universe.value_at(i).cloned()),
                )?;
                self.dynamic(Op::Enum(at, table))
            }
            Kind::Fcn { domain, range } => {
                let width = range.slots();
                let count = domain.len();
                self.header(kind::FCNRCDVALUE, count)?;
                for position in 0..count {
                    match domain {
                        Domain::Interval { low, .. } => {
                            self.put(&[kind::INTVALUE])?;
                            self.put(&low.wrapping_add(position as i32).to_le_bytes())?;
                        }
                        Domain::Keys(universe) => {
                            let mut bytes = Vec::new();
                            scalar_bytes(universe.value_at(position)?, &mut bytes)?;
                            self.put(&bytes)?;
                        }
                    }
                    self.emit(range, at + position * width)?;
                }
                Some(())
            }
            Kind::Record(fields) => {
                self.header(kind::FCNRCDVALUE, fields.len())?;
                let mut offset = at;
                for field in fields {
                    let mut bytes = Vec::new();
                    scalar_bytes(&Value::Str(field.name), &mut bytes)?;
                    self.put(&bytes)?;
                    self.emit(&field.ty, offset)?;
                    offset += field.ty.slots();
                }
                Some(())
            }
            Kind::Tuple(elems) => {
                self.header(kind::FCNRCDVALUE, elems.len())?;
                let mut offset = at;
                for (position, elem) in elems.iter().enumerate() {
                    self.put(&[kind::INTVALUE])?;
                    self.put(&(position as i32 + 1).to_le_bytes())?;
                    self.emit(elem, offset)?;
                    offset += elem.slots();
                }
                Some(())
            }
            Kind::Seq { elem, cap } => {
                let plan = self.sub(elem)?;
                self.dynamic(Op::Seq {
                    at,
                    cap: *cap,
                    width: elem.slots(),
                    elem: plan,
                })
            }
            Kind::Union(variants) => {
                let mut plans = Vec::with_capacity(variants.len());
                for variant in variants {
                    plans.push(self.sub(variant)?);
                }
                self.dynamic(Op::Union {
                    at,
                    variants: plans.into_boxed_slice(),
                })
            }
            Kind::Subset { members, .. } => {
                let key = Arc::as_ptr(members) as usize;
                let table = self.table(key, members.iter().cloned().map(Some))?;
                self.dynamic(Op::Subset { at, members: table })
            }
        }
    }
}

fn scalar_bytes(value: &Value, out: &mut Vec<u8>) -> Option<()> {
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
        _ => return None,
    }
    Some(())
}

impl Op {
    fn max(&self) -> usize {
        match self {
            Op::Bytes(chunk) => chunk.len,
            Op::Int(_) => 5,
            Op::Bool(_) => 2,
            Op::Enum(_, table) => table.iter().map(|row| row.len).max().unwrap_or(0),
            Op::Seq { cap, elem, .. } => 5usize.saturating_add(cap.saturating_mul(5 + elem.max)),
            Op::Union { variants, .. } => variants.iter().map(|plan| plan.max).max().unwrap_or(0),
            Op::Subset { members, .. } => 5 + members.iter().map(|row| row.len).sum::<usize>(),
        }
    }
}

impl Plan {
    pub(crate) fn capacity(&self) -> usize {
        self.max + LANE
    }

    pub(crate) fn run(
        &self,
        slots: &[u64],
        base: usize,
        out: &mut [u8],
        mut pos: usize,
    ) -> Result<usize, LayoutError> {
        for op in &self.ops {
            match op {
                Op::Bytes(chunk) => pos = chunk.copy(out, pos),
                Op::Int(at) => {
                    let [a, b, c, d] = (slots[base + at] as i64 as i32).to_le_bytes();
                    out[pos..pos + 5].copy_from_slice(&[kind::INTVALUE, a, b, c, d]);
                    pos += 5;
                }
                Op::Bool(at) => {
                    let flag = if slots[base + at] != 0 { b't' } else { b'f' };
                    out[pos..pos + 2].copy_from_slice(&[kind::BOOLVALUE, flag]);
                    pos += 2;
                }
                Op::Enum(at, table) => {
                    let index = slots[base + at];
                    match table.get(index as usize) {
                        Some(chunk) => pos = chunk.copy(out, pos),
                        None => {
                            return Err(LayoutError::Outside(format!("universe index {index}")))
                        }
                    }
                }
                Op::Seq {
                    at,
                    cap,
                    width,
                    elem,
                } => {
                    let len = slots[base + at] as usize;
                    if len > *cap {
                        return Err(LayoutError::Outside(format!("sequence length {len}")));
                    }
                    let [a, b, c, d] = (len as i32).to_le_bytes();
                    out[pos..pos + 5].copy_from_slice(&[kind::FCNRCDVALUE, a, b, c, d]);
                    pos += 5;
                    for position in 0..len {
                        let [a, b, c, d] = (position as i32 + 1).to_le_bytes();
                        out[pos..pos + 5].copy_from_slice(&[kind::INTVALUE, a, b, c, d]);
                        pos += 5;
                        pos = elem.run(slots, base + at + 1 + position * width, out, pos)?;
                    }
                }
                Op::Union { at, variants } => {
                    let tag = slots[base + at];
                    let variant = variants
                        .get(tag as usize)
                        .ok_or_else(|| LayoutError::Outside(format!("union tag {tag}")))?;
                    pos = variant.run(slots, base + at + 1, out, pos)?;
                }
                Op::Subset { at, members } => {
                    let words = &slots[base + at..];
                    let chosen: usize = words[..members.len().div_ceil(64)]
                        .iter()
                        .map(|word| word.count_ones() as usize)
                        .sum();
                    let [a, b, c, d] = (chosen as i32).to_le_bytes();
                    out[pos..pos + 5].copy_from_slice(&[kind::SETENUMVALUE, a, b, c, d]);
                    pos += 5;
                    for (position, chunk) in members.iter().enumerate() {
                        if words[position / 64] >> (position % 64) & 1 == 1 {
                            pos = chunk.copy(out, pos);
                        }
                    }
                }
            }
        }
        Ok(pos)
    }
}
