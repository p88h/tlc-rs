use std::collections::HashMap;
use std::sync::Arc;

use tla_value::{kind, Value};

use crate::error::LayoutError;
use crate::fp_value::value_bytes;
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
            value_bytes(&value?, &mut bytes)?;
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
                            value_bytes(universe.value_at(position)?, &mut bytes)?;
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
                    value_bytes(&Value::Str(field.name), &mut bytes)?;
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

pub(crate) const GPU_OP_END: u32 = 0;
pub(crate) const GPU_OP_BYTES: u32 = 1;
pub(crate) const GPU_OP_INT: u32 = 2;
pub(crate) const GPU_OP_BOOL: u32 = 3;
pub(crate) const GPU_OP_ENUM: u32 = 4;
pub(crate) const GPU_OP_SUBSET: u32 = 5;
pub(crate) const GPU_OP_UNION: u32 = 6;
pub(crate) const GPU_OP_SEQ: u32 = 7;
const GPU_MAX_DEPTH: usize = 8;

pub(crate) struct GpuProgram {
    pub ops: Vec<u32>,
    pub blob: Vec<u8>,
    pub max_bytes: u32,
}

impl Plan {
    pub(crate) fn capacity(&self) -> usize {
        self.max + LANE
    }

    pub(crate) fn to_gpu(&self) -> Option<GpuProgram> {
        let mut ops = Vec::new();
        let mut blob = Vec::new();
        let mut tables = HashMap::new();
        self.encode_gpu(&mut ops, &mut blob, &mut tables, 0)?;
        ops.push(GPU_OP_END);
        Some(GpuProgram {
            ops,
            blob,
            max_bytes: u32::try_from(self.max).ok()?,
        })
    }

    fn emit_table_gpu(
        table: &Table,
        blob: &mut Vec<u8>,
        seen: &mut HashMap<usize, (u32, u32)>,
    ) -> Option<(u32, u32)> {
        let key = Arc::as_ptr(table) as *const () as usize;
        if let Some(&offsets) = seen.get(&key) {
            return Some(offsets);
        }
        let mut ends = Vec::with_capacity(table.len());
        let base = u32::try_from(blob.len()).ok()?;
        for row in table.iter() {
            blob.extend_from_slice(&row.data[..row.len]);
            ends.push(u32::try_from(blob.len()).ok()?);
        }
        while !blob.len().is_multiple_of(4) {
            blob.push(0);
        }
        let index_off = u32::try_from(blob.len()).ok()?;
        for end in &ends {
            blob.extend_from_slice(&end.to_le_bytes());
        }
        seen.insert(key, (base, index_off));
        Some((base, index_off))
    }

    fn encode_gpu(
        &self,
        ops: &mut Vec<u32>,
        blob: &mut Vec<u8>,
        seen: &mut HashMap<usize, (u32, u32)>,
        depth: usize,
    ) -> Option<()> {
        for op in &self.ops {
            match op {
                Op::Bytes(chunk) => {
                    let off = u32::try_from(blob.len()).ok()?;
                    blob.extend_from_slice(&chunk.data[..chunk.len]);
                    let len = u32::try_from(chunk.len).ok()?;
                    ops.extend_from_slice(&[GPU_OP_BYTES, off, len]);
                }
                Op::Int(at) => ops.extend_from_slice(&[GPU_OP_INT, u32::try_from(*at).ok()?]),
                Op::Bool(at) => ops.extend_from_slice(&[GPU_OP_BOOL, u32::try_from(*at).ok()?]),
                Op::Enum(at, table) => {
                    let (base, index_off) = Self::emit_table_gpu(table, blob, seen)?;
                    ops.extend_from_slice(&[
                        GPU_OP_ENUM,
                        u32::try_from(*at).ok()?,
                        base,
                        u32::try_from(table.len()).ok()?,
                        index_off,
                    ]);
                }
                Op::Subset { at, members } => {
                    let (base, index_off) = Self::emit_table_gpu(members, blob, seen)?;
                    ops.extend_from_slice(&[
                        GPU_OP_SUBSET,
                        u32::try_from(*at).ok()?,
                        u32::try_from(members.len()).ok()?,
                        base,
                        index_off,
                    ]);
                }
                Op::Seq {
                    at,
                    cap,
                    width,
                    elem,
                } => {
                    if depth >= GPU_MAX_DEPTH {
                        return None;
                    }
                    ops.extend_from_slice(&[
                        GPU_OP_SEQ,
                        u32::try_from(*at).ok()?,
                        u32::try_from(*cap).ok()?,
                        u32::try_from(*width).ok()?,
                    ]);
                    let slot = ops.len();
                    ops.extend_from_slice(&[0, 0]);
                    ops[slot] = u32::try_from(ops.len()).ok()?;
                    elem.encode_gpu(ops, blob, seen, depth + 1)?;
                    ops.push(GPU_OP_END);
                    ops[slot + 1] = u32::try_from(ops.len()).ok()?;
                }
                Op::Union { at, variants } => {
                    if depth >= GPU_MAX_DEPTH {
                        return None;
                    }
                    ops.extend_from_slice(&[
                        GPU_OP_UNION,
                        u32::try_from(*at).ok()?,
                        u32::try_from(variants.len()).ok()?,
                    ]);
                    let table = ops.len();
                    ops.resize(table + variants.len() + 1, 0);
                    for (index, variant) in variants.iter().enumerate() {
                        ops[table + index] = u32::try_from(ops.len()).ok()?;
                        variant.encode_gpu(ops, blob, seen, depth + 1)?;
                        ops.push(GPU_OP_END);
                    }
                    ops[table + variants.len()] = u32::try_from(ops.len()).ok()?;
                }
            }
        }
        Some(())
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
