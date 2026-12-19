use crate::enumerate::lazy_variants;
use crate::error::VResult;
use crate::fp64::Fp64;
use crate::value::Value;

const ONE: u64 = 0x8000_0000_0000_0000;
const LEVELS: usize = 20;

type Nibbles = [[u64; 16]; 16];

pub(crate) struct Shifts {
    levels: Box<[Nibbles]>,
}

impl Shifts {
    pub(crate) fn new(fp64: &Fp64) -> Shifts {
        let poly = fp64.irred_poly();
        let mut levels = vec![[[0u64; 16]; 16]; LEVELS].into_boxed_slice();
        let mut power = fp64.extend_zeros(ONE, 8);
        for table in levels.iter_mut() {
            fill(table, poly, power);
            power = times(table, power);
        }
        Shifts { levels }
    }

    pub(crate) fn shift(&self, fp64: &Fp64, mut fp: u64, len: u64) -> u64 {
        let mut words = len / 8;
        for table in self.levels.iter() {
            if words == 0 {
                break;
            }
            if words & 1 != 0 {
                fp = times(table, fp);
            }
            words >>= 1;
        }
        let top = &self.levels[LEVELS - 1];
        for _ in 0..words.saturating_mul(2) {
            fp = times(top, fp);
        }
        fp64.extend_zeros(fp, (len % 8) as u32)
    }
}

fn fill(table: &mut Nibbles, poly: u64, power: u64) {
    let mut basis = [0u64; 64];
    let mut t = power;
    for entry in basis.iter_mut() {
        *entry = t;
        t = (t >> 1) ^ if t & 1 != 0 { poly } else { 0 };
    }
    for (i, row) in table.iter_mut().enumerate() {
        row[0] = 0;
        for n in 1..16usize {
            let low = n.trailing_zeros() as usize;
            row[n] = row[n & (n - 1)] ^ basis[63 - 4 * i - low];
        }
    }
}

#[inline]
fn times(table: &Nibbles, fp: u64) -> u64 {
    let mut out = 0;
    for (i, row) in table.iter().enumerate() {
        out ^= row[((fp >> (4 * i)) & 0xf) as usize];
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fp64Term {
    zero: u64,
    len: u64,
}

impl Fp64Term {
    pub fn of(fp64: &Fp64, value: &Value) -> VResult<Option<Fp64Term>> {
        let zero = value.fingerprint(fp64, 0)?;
        Ok(Fp64Term::byte_len(fp64, value)?.map(|len| Fp64Term::after_fold(fp64, 0, zero, len)))
    }

    pub fn byte_len(fp64: &Fp64, value: &Value) -> VResult<Option<u64>> {
        byte_len(fp64, value)
    }

    pub fn after_fold(fp64: &Fp64, seed: u64, folded: u64, len: u64) -> Fp64Term {
        Fp64Term {
            zero: folded ^ fp64.shift(seed, len),
            len,
        }
    }

    #[inline]
    pub fn apply(&self, fp64: &Fp64, fp: u64) -> u64 {
        fp64.shift(fp, self.len) ^ self.zero
    }

    pub fn len(&self) -> u64 {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
}

fn byte_len(fp64: &Fp64, value: &Value) -> VResult<Option<u64>> {
    Ok(Some(match value {
        Value::Bool(_) => 2,
        Value::Int(_) | Value::Model(_) => 5,
        Value::Str(tok) => fp64.str_tok_len(*tok),
        Value::Interval(interval) => 5 + 5 * u64::from(interval.size()?.unsigned_abs()),
        Value::Set(set) => {
            let Some(elems) = sum(fp64, set.normalized_elems()?)? else {
                return Ok(None);
            };
            5 + elems
        }
        Value::Tuple(tuple) => {
            let Some(elems) = sum(fp64, &tuple.elems)? else {
                return Ok(None);
            };
            5 + 5 * tuple.elems.len() as u64 + elems
        }
        Value::Record(record) => {
            let (names, values) = record.normalized_parts()?;
            let Some(values) = sum(fp64, values)? else {
                return Ok(None);
            };
            let names: u64 = names.iter().map(|&name| fp64.str_tok_len(name)).sum();
            5 + names + values
        }
        Value::Fcn(fcn) => {
            let (domain, values) = fcn.normalized_parts()?;
            let count = values.len() as u64;
            let Some(values) = sum(fp64, values)? else {
                return Ok(None);
            };
            let keys = match (fcn.intv, domain) {
                (Some(_), _) => Some(5 * count),
                (None, Some(domain)) => sum(fp64, domain)?,
                (None, None) => None,
            };
            let Some(keys) = keys else {
                return Ok(None);
            };
            5 + keys + values
        }
        Value::Undef | Value::Null | Value::Ext(_) | lazy_variants!() => return Ok(None),
    }))
}

fn sum(fp64: &Fp64, values: &[Value]) -> VResult<Option<u64>> {
    let mut total = 0u64;
    for value in values {
        let Some(len) = byte_len(fp64, value)? else {
            return Ok(None);
        };
        total += len;
    }
    Ok(Some(total))
}

#[cfg(test)]
#[path = "fp64_term_tests.rs"]
mod tests;
