use std::sync::OnceLock;

use crate::fp64_term::Shifts;
use crate::generated::fp64_polys::POLYS;

const ONE: u64 = 0x8000_0000_0000_0000;
const X63: u64 = 1;

#[derive(Clone, Copy)]
struct StrFpEntry {
    zero_fp: u64,
    byte_len: u32,
}

pub struct Fp64 {
    irred_poly: u64,
    tables: [[u64; 256]; 8],
    str_cache: OnceLock<Box<[StrFpEntry]>>,
    shifts: OnceLock<Shifts>,
}

impl Fp64 {
    pub fn from_index(n: usize) -> Option<Fp64> {
        POLYS.get(n).map(|&poly| Fp64::from_poly(poly))
    }

    pub fn from_poly(poly: u64) -> Fp64 {
        let mut power_table = [0u64; 72];
        let mut t = ONE;
        for entry in power_table.iter_mut() {
            *entry = t;
            let mask = if t & X63 != 0 { poly } else { 0 };
            t = (t >> 1) ^ mask;
        }
        let mut tables = [[0u64; 256]; 8];
        for (j, entry) in tables[0].iter_mut().enumerate() {
            let mut v = 0u64;
            for k in 0..=7 {
                if j & (1 << k) != 0 {
                    v ^= power_table[127 - 7 * 8 - k];
                }
            }
            *entry = v;
        }
        for k in 1..8 {
            let (done, rest) = tables.split_at_mut(k);
            for (j, entry) in rest[0].iter_mut().enumerate() {
                let prev = done[k - 1][j];
                *entry = (prev >> 8) ^ done[0][usize::from(prev as u8)];
            }
        }
        Fp64 {
            irred_poly: poly,
            tables,
            str_cache: OnceLock::new(),
            shifts: OnceLock::new(),
        }
    }

    pub fn freeze_interned(&self) {
        let _ = self.str_cache.get_or_init(|| {
            let snap = tla_intern::snapshot();
            let mut entries = Vec::with_capacity(snap.len());
            for (_, text) in &snap {
                let (zero_fp, byte_len) = if text.is_ascii() {
                    let bytes = text.as_bytes();
                    (
                        self.extend_ascii_str(0, crate::kind::STRINGVALUE, bytes),
                        (5 + bytes.len()) as u32,
                    )
                } else {
                    let utf16_len = text.encode_utf16().count();
                    let fp = self.extend_byte_int(0, crate::kind::STRINGVALUE, utf16_len as i32);
                    (self.extend_str(fp, text), (5 + utf16_len) as u32)
                };
                entries.push(StrFpEntry { zero_fp, byte_len });
            }
            entries.into_boxed_slice()
        });
    }

    #[inline(always)]
    pub fn new_fp(&self) -> u64 {
        self.irred_poly
    }

    #[inline(always)]
    pub fn irred_poly(&self) -> u64 {
        self.irred_poly
    }

    #[inline(always)]
    pub fn byte_tables(&self) -> &[[u64; 256]; 8] {
        &self.tables
    }

    #[inline(always)]
    fn step(&self, fp: u64, byte: u8) -> u64 {
        self.slice::<1>(fp, u64::from(byte))
    }

    #[inline(always)]
    pub fn extend_byte(&self, fp: u64, b: u8) -> u64 {
        self.step(fp, b)
    }

    #[inline(always)]
    pub fn extend_byte_byte(&self, fp: u64, kind: u8, b: u8) -> u64 {
        self.slice::<2>(fp, u64::from(kind) | (u64::from(b) << 8))
    }

    #[inline(always)]
    pub fn extend_char(&self, fp: u64, c: u16) -> u64 {
        self.step(fp, c as u8)
    }

    #[inline(always)]
    pub fn extend_int(&self, fp: u64, x: i32) -> u64 {
        self.slice::<4>(fp, u64::from(x as u32))
    }

    #[inline(always)]
    pub fn extend_long(&self, fp: u64, x: i64) -> u64 {
        self.slice::<8>(fp, x as u64)
    }

    pub fn extend_str(&self, fp: u64, s: &str) -> u64 {
        let mut fp = fp;
        let mut word = 0u64;
        let mut filled = 0u32;
        for unit in s.encode_utf16() {
            word |= u64::from(unit as u8) << (8 * filled);
            filled += 1;
            if filled == 8 {
                fp = self.slice::<8>(fp, word);
                word = 0;
                filled = 0;
            }
        }
        for i in 0..filled {
            fp = self.step(fp, (word >> (8 * i)) as u8);
        }
        fp
    }

    #[inline]
    pub fn extend_string_value(&self, fp: u64, text: &str) -> u64 {
        if text.is_ascii() {
            return self.extend_ascii_str(fp, crate::kind::STRINGVALUE, text.as_bytes());
        }
        let fp = self.extend_byte_int(
            fp,
            crate::kind::STRINGVALUE,
            text.encode_utf16().count() as i32,
        );
        self.extend_str(fp, text)
    }

    #[inline]
    pub fn extend_str_tok(&self, fp: u64, tok: tla_intern::Tok) -> u64 {
        if let Some(entries) = self.str_cache.get() {
            if let Some(entry) = entries.get(tok.get().wrapping_sub(1) as usize) {
                return self.extend_zeros(fp, entry.byte_len) ^ entry.zero_fp;
            }
        }
        tla_intern::with_text(tok, |text| self.extend_string_value(fp, text))
            .unwrap_or_else(|| self.extend_string_value(fp, ""))
    }

    #[inline]
    pub fn extend_bytes(&self, fp: u64, bytes: &[u8]) -> u64 {
        let mut fp = fp;
        let (words, rest) = bytes.as_chunks::<8>();
        for c in words {
            let word = u64::from_le_bytes(*c);
            fp = self.slice::<8>(fp, word);
        }
        match rest.len() {
            0 => fp,
            1 => self.step(fp, rest[0]),
            2 => self.slice::<2>(fp, u64::from(u16::from_le_bytes([rest[0], rest[1]]))),
            3 => self.slice::<3>(
                fp,
                u64::from(rest[0]) | (u64::from(rest[1]) << 8) | (u64::from(rest[2]) << 16),
            ),
            4 => self.slice::<4>(
                fp,
                u64::from(u32::from_le_bytes([rest[0], rest[1], rest[2], rest[3]])),
            ),
            5 => self.slice::<5>(
                fp,
                u64::from(u32::from_le_bytes([rest[0], rest[1], rest[2], rest[3]]))
                    | (u64::from(rest[4]) << 32),
            ),
            6 => self.slice::<6>(
                fp,
                u64::from(u32::from_le_bytes([rest[0], rest[1], rest[2], rest[3]]))
                    | (u64::from(u16::from_le_bytes([rest[4], rest[5]])) << 32),
            ),
            7 => self.slice::<7>(
                fp,
                u64::from(u32::from_le_bytes([rest[0], rest[1], rest[2], rest[3]]))
                    | (u64::from(u16::from_le_bytes([rest[4], rest[5]])) << 32)
                    | (u64::from(rest[6]) << 48),
            ),
            _ => unreachable!(),
        }
    }

    #[inline]
    pub fn extend_ascii_str(&self, fp: u64, kind: u8, bytes: &[u8]) -> u64 {
        let len = bytes.len();
        let header = u64::from(kind) | (u64::from(len as u32) << 8);
        match len {
            0 => self.slice::<5>(fp, header),
            1 => self.slice::<6>(fp, header | (u64::from(bytes[0]) << 40)),
            2 => self.slice::<7>(
                fp,
                header | (u64::from(bytes[0]) << 40) | (u64::from(bytes[1]) << 48),
            ),
            3 => self.slice::<8>(
                fp,
                header
                    | (u64::from(bytes[0]) << 40)
                    | (u64::from(bytes[1]) << 48)
                    | (u64::from(bytes[2]) << 56),
            ),
            _ => {
                let first = self.slice::<8>(
                    fp,
                    header
                        | (u64::from(bytes[0]) << 40)
                        | (u64::from(bytes[1]) << 48)
                        | (u64::from(bytes[2]) << 56),
                );
                self.extend_bytes(first, &bytes[3..])
            }
        }
    }

    #[inline(always)]
    pub fn extend_byte_int(&self, fp: u64, kind: u8, x: i32) -> u64 {
        self.slice::<5>(fp, u64::from(kind) | (u64::from(x as u32) << 8))
    }

    #[inline]
    pub fn shift(&self, fp: u64, len: u64) -> u64 {
        self.shifts
            .get_or_init(|| Shifts::new(self))
            .shift(self, fp, len)
    }

    pub(crate) fn str_tok_len(&self, tok: tla_intern::Tok) -> u64 {
        if let Some(entries) = self.str_cache.get() {
            if let Some(entry) = entries.get(tok.get().wrapping_sub(1) as usize) {
                return u64::from(entry.byte_len);
            }
        }
        tla_intern::with_text(tok, |text| 5 + text.encode_utf16().count() as u64).unwrap_or(5)
    }

    #[inline]
    pub(crate) fn extend_zeros(&self, mut fp: u64, mut len: u32) -> u64 {
        while len >= 8 {
            fp = self.slice::<8>(fp, 0);
            len -= 8;
        }
        match len {
            0 => fp,
            1 => self.slice::<1>(fp, 0),
            2 => self.slice::<2>(fp, 0),
            3 => self.slice::<3>(fp, 0),
            4 => self.slice::<4>(fp, 0),
            5 => self.slice::<5>(fp, 0),
            6 => self.slice::<6>(fp, 0),
            7 => self.slice::<7>(fp, 0),
            _ => unreachable!(),
        }
    }

    #[inline(always)]
    fn slice<const N: usize>(&self, fp: u64, x: u64) -> u64 {
        crate::fp_bytes::add(N);
        self.slice_table::<N>(fp, x)
    }

    #[inline(always)]
    fn slice_table<const N: usize>(&self, fp: u64, x: u64) -> u64 {
        let y = fp ^ x;
        let mut out = fp.checked_shr(8 * N as u32).unwrap_or(0);
        for i in 0..N {
            out ^= self.tables[N - 1 - i][((y >> (8 * i)) & 0xff) as usize];
        }
        out
    }

    #[cfg(test)]
    fn step_table(&self, fp: u64, byte: u8) -> u64 {
        (fp >> 8) ^ self.tables[0][usize::from(byte ^ fp as u8)]
    }
}

#[cfg(test)]
#[path = "fp64_tests.rs"]
mod tests;
