// obsidian-vault/01-Architecture/FRONTIER-STORE.md
pub const TAG_NONE: u8 = 0;
pub const TAG_FALSE: u8 = 1;
pub const TAG_TRUE: u8 = 2;
pub const TAG_INT: u8 = 3;
pub const TAG_STR: u8 = 4;
pub const TAG_MODEL: u8 = 5;
pub const TAG_UNDEF: u8 = 6;
pub const TAG_NULL: u8 = 7;
pub const TAG_INTERVAL: u8 = 8;
pub const TAG_SET: u8 = 9;
pub const TAG_TUPLE: u8 = 10;
pub const TAG_RECORD: u8 = 11;
pub const TAG_FCN_INTV: u8 = 12;
pub const TAG_FCN_DOM: u8 = 13;
pub const TAG_SIDE: u8 = 14;
pub const TAG_RECORD_SCHEMA: u8 = 15;
pub const TAG_FCN_SCHEMA: u8 = 16;
pub const TAG_MODEL_ID: u8 = 17;
pub const TAG_SET_NORM: u8 = 18;
pub const TAG_SAME_PREV: u8 = 19;
pub const TAG_REF: u8 = 20;
pub const TAG_DEF_REF: u8 = 21;

pub const REF_INLINE_BASE: u8 = 0x20;
pub const REF_INLINE_END: u8 = 0x7F;
pub const REF_INLINE_MAX: u32 = 95;
pub const SLAB_REF_MAX: u32 = 4_000;

pub const INT_INLINE_BASE: u8 = 0x80;
pub const INT_INLINE_END: u8 = 0xBF;
pub const INT_INLINE_MIN: i32 = -16;
pub const INT_INLINE_MAX: i32 = 47;

pub const TUPLE_INLINE_BASE: u8 = 0xC0;
pub const TUPLE_INLINE_END: u8 = 0xC7;
pub const TUPLE_INLINE_MAX: usize = 7;

pub const SET_NORM_INLINE_BASE: u8 = 0xC8;
pub const SET_NORM_INLINE_END: u8 = 0xCF;
pub const SET_NORM_INLINE_MAX: usize = 7;

pub const RCD_SCHEMA_INLINE_BASE: u8 = 0xD0;
pub const RCD_SCHEMA_INLINE_END: u8 = 0xD7;
pub const RCD_SCHEMA_INLINE_MAX: u32 = 7;

pub const FCN_SCHEMA_INLINE_BASE: u8 = 0xD8;
pub const FCN_SCHEMA_INLINE_END: u8 = 0xDF;
pub const FCN_SCHEMA_INLINE_MAX: u32 = 7;

pub const MODEL_INLINE_BASE: u8 = 0xE0;
pub const MODEL_INLINE_END: u8 = 0xFF;
pub const MODEL_INLINE_MAX: u32 = 31;

#[inline]
pub fn put_u64(buf: &mut Vec<u8>, v: u64) {
    buf.extend_from_slice(&v.to_le_bytes());
}

#[inline]
pub fn put_var_u32(buf: &mut Vec<u8>, mut v: u32) {
    while v >= 0x80 {
        buf.push((v as u8) | 0x80);
        v >>= 7;
    }
    buf.push(v as u8);
}

#[inline]
pub fn put_var_u64(buf: &mut Vec<u8>, mut v: u64) {
    while v >= 0x80 {
        buf.push((v as u8) | 0x80);
        v >>= 7;
    }
    buf.push(v as u8);
}

#[inline]
pub fn put_zigzag_i32(buf: &mut Vec<u8>, v: i32) {
    let encoded = ((v << 1) ^ (v >> 31)) as u32;
    put_var_u32(buf, encoded);
}

pub struct WireReader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> WireReader<'a> {
    #[inline]
    pub fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, pos: 0 }
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.pos >= self.bytes.len()
    }

    #[inline]
    pub fn pos(&self) -> usize {
        self.pos
    }

    #[inline]
    pub fn set_pos(&mut self, pos: usize) {
        self.pos = pos;
    }

    #[inline]
    pub fn read_u8(&mut self) -> u8 {
        let b = self.bytes[self.pos];
        self.pos += 1;
        b
    }

    #[inline]
    pub fn read_u64(&mut self) -> u64 {
        let mut arr = [0u8; 8];
        arr.copy_from_slice(&self.bytes[self.pos..self.pos + 8]);
        self.pos += 8;
        u64::from_le_bytes(arr)
    }

    #[inline]
    pub fn read_var_u32(&mut self) -> u32 {
        let mut result = 0u32;
        let mut shift = 0u32;
        loop {
            let b = self.read_u8();
            result |= ((b & 0x7F) as u32) << shift;
            if b & 0x80 == 0 {
                return result;
            }
            shift += 7;
        }
    }

    #[inline]
    pub fn read_var_u64(&mut self) -> u64 {
        let mut result = 0u64;
        let mut shift = 0u32;
        loop {
            let b = self.read_u8();
            result |= ((b & 0x7F) as u64) << shift;
            if b & 0x80 == 0 {
                return result;
            }
            shift += 7;
        }
    }

    #[inline]
    pub fn read_zigzag_i32(&mut self) -> i32 {
        let u = self.read_var_u32();
        ((u >> 1) as i32) ^ -((u & 1) as i32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn varint_and_zigzag_roundtrip_extremes() {
        let mut buf = Vec::new();
        let u32_cases = [0u32, 1, 127, 128, 16_383, 16_384, u32::MAX / 2, u32::MAX];
        let u64_cases = [0u64, 1, 127, 128, 16_384, 1 << 32, (1 << 56) + 7, u64::MAX];
        let i32_cases = [
            i32::MIN,
            i32::MIN + 1,
            -1000,
            -17,
            -1,
            0,
            1,
            48,
            1000,
            i32::MAX,
        ];
        for &v in &u32_cases {
            put_var_u32(&mut buf, v);
        }
        for &v in &u64_cases {
            put_var_u64(&mut buf, v);
        }
        for &v in &i32_cases {
            put_zigzag_i32(&mut buf, v);
        }
        let mut r = WireReader::new(&buf);
        for &v in &u32_cases {
            assert_eq!(r.read_var_u32(), v);
        }
        for &v in &u64_cases {
            assert_eq!(r.read_var_u64(), v);
        }
        for &v in &i32_cases {
            assert_eq!(r.read_zigzag_i32(), v);
        }
        assert!(r.is_empty());
    }
}
