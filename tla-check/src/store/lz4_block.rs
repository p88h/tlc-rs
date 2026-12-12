// obsidian-vault/01-Architecture/FRONTIER-STORE.md
use super::spill_port::{BlockCompressor, DecompressFn};

const MIN_MATCH: usize = 4;
const MFLIMIT: usize = 12;
const LAST_LITERALS: usize = 5;
const MIN_COMPRESS_INPUT: usize = 64;
const MAX_DISTANCE: usize = 65_535;
const HASH_LOG: u32 = 12;
const HASH_SIZE: usize = 1 << HASH_LOG;

#[derive(Debug, Default, Clone, Copy)]
pub struct Lz4BlockCodec;

#[inline]
fn read_u32_le(src: &[u8], pos: usize) -> u32 {
    u32::from_le_bytes([src[pos], src[pos + 1], src[pos + 2], src[pos + 3]])
}

#[inline]
fn read_u64_le(src: &[u8], pos: usize) -> u64 {
    u64::from_le_bytes([
        src[pos],
        src[pos + 1],
        src[pos + 2],
        src[pos + 3],
        src[pos + 4],
        src[pos + 5],
        src[pos + 6],
        src[pos + 7],
    ])
}

#[inline]
fn hash4(v: u32) -> usize {
    (v.wrapping_mul(2_654_435_761) >> (32 - HASH_LOG)) as usize
}

#[inline]
fn write_ext_len(out: &mut Vec<u8>, mut rem: usize) {
    while rem >= 255 {
        out.push(255);
        rem -= 255;
    }
    out.push(rem as u8);
}

#[inline]
fn extend_match(input: &[u8], ip: usize, match_pos: usize, match_limit: usize) -> usize {
    let mut m_len = MIN_MATCH;
    let mut exact_mismatch = false;
    while ip + m_len + 8 <= match_limit {
        let diff = read_u64_le(input, ip + m_len) ^ read_u64_le(input, match_pos + m_len);
        if diff == 0 {
            m_len += 8;
        } else {
            m_len += (diff.trailing_zeros() >> 3) as usize;
            exact_mismatch = true;
            break;
        }
    }
    if !exact_mismatch {
        while ip + m_len < match_limit && input[ip + m_len] == input[match_pos + m_len] {
            m_len += 1;
        }
    }
    m_len
}

impl BlockCompressor for Lz4BlockCodec {
    fn compress(&self, input: &[u8], out: &mut Vec<u8>) -> bool {
        let len = input.len();
        if len < MIN_COMPRESS_INPUT {
            return false;
        }
        let max_out = len - (len >> 4);
        out.clear();
        let mut table = [0u32; HASH_SIZE];
        let mflimit = len - MFLIMIT;
        let match_limit = len - LAST_LITERALS;
        table[hash4(read_u32_le(input, 0))] = 1;
        let mut ip = 1usize;
        let mut anchor = 0usize;

        while ip <= mflimit {
            let mut step = 1usize;
            let mut search_miss = 1usize << 6;
            let mut match_pos = 0usize;
            let mut found = false;
            while ip <= mflimit {
                let seq = read_u32_le(input, ip);
                let h = hash4(seq);
                let prev = table[h];
                table[h] = (ip + 1) as u32;
                if prev != 0 {
                    let cand = (prev - 1) as usize;
                    if ip - cand <= MAX_DISTANCE && read_u32_le(input, cand) == seq {
                        match_pos = cand;
                        found = true;
                        break;
                    }
                }
                ip += step;
                search_miss += 1;
                step = search_miss >> 6;
            }
            if !found {
                break;
            }
            while ip > anchor && match_pos > 0 && input[ip - 1] == input[match_pos - 1] {
                ip -= 1;
                match_pos -= 1;
            }
            let lit_len = ip - anchor;
            let m_len = extend_match(input, ip, match_pos, match_limit);
            let match_extra = m_len - MIN_MATCH;
            let token = ((lit_len.min(15) as u8) << 4) | (match_extra.min(15) as u8);
            out.push(token);
            if lit_len >= 15 {
                write_ext_len(out, lit_len - 15);
            }
            out.extend_from_slice(&input[anchor..ip]);
            let offset = (ip - match_pos) as u16;
            out.extend_from_slice(&offset.to_le_bytes());
            if match_extra >= 15 {
                write_ext_len(out, match_extra - 15);
            }
            if out.len() >= max_out {
                return false;
            }
            ip += m_len;
            anchor = ip;
            if ip > mflimit {
                break;
            }
            table[hash4(read_u32_le(input, ip - 2))] = (ip - 1) as u32;
        }

        let last_lit = len - anchor;
        out.push((last_lit.min(15) as u8) << 4);
        if last_lit >= 15 {
            write_ext_len(out, last_lit - 15);
        }
        out.extend_from_slice(&input[anchor..len]);
        out.len() < max_out
    }

    fn decompress(&self, input: &[u8], raw_len: usize, out: &mut Vec<u8>) {
        decompress_lz4_block(input, raw_len, out);
    }

    fn decompress_fn(&self) -> DecompressFn {
        decompress_lz4_block
    }
}

fn decompress_lz4_block(input: &[u8], raw_len: usize, out: &mut Vec<u8>) {
    out.clear();
    if out.capacity() < raw_len {
        out.reserve(raw_len - out.capacity());
    }
    let mut pos = 0usize;
    while pos < input.len() {
        let token = input[pos];
        pos += 1;
        let mut lit_len = (token >> 4) as usize;
        if lit_len == 15 {
            loop {
                let b = input[pos];
                pos += 1;
                lit_len += b as usize;
                if b != 255 {
                    break;
                }
            }
        }
        out.extend_from_slice(&input[pos..pos + lit_len]);
        pos += lit_len;
        if pos == input.len() {
            break;
        }
        let offset = u16::from_le_bytes([input[pos], input[pos + 1]]) as usize;
        pos += 2;
        assert!(offset > 0 && offset <= out.len(), "corrupted lz4 offset");
        let mut match_len = ((token & 0x0F) as usize) + MIN_MATCH;
        if (token & 0x0F) == 15 {
            loop {
                let b = input[pos];
                pos += 1;
                match_len += b as usize;
                if b != 255 {
                    break;
                }
            }
        }
        let start = out.len() - offset;
        if offset >= match_len {
            out.extend_from_within(start..start + match_len);
        } else {
            let mut rem = match_len;
            while rem > 0 {
                let chunk = rem.min(out.len() - start);
                out.extend_from_within(start..start + chunk);
                rem -= chunk;
            }
        }
    }
    assert_eq!(out.len(), raw_len, "corrupted lz4 output length");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roundtrip(input: &[u8]) -> usize {
        let codec = Lz4BlockCodec;
        let mut comp = Vec::new();
        assert!(codec.compress(input, &mut comp));
        assert!(comp.len() < input.len());
        let mut decomp = Vec::new();
        codec.decompress(&comp, input.len(), &mut decomp);
        assert_eq!(decomp, input);
        comp.len()
    }

    #[test]
    fn compresses_and_restores_rle_and_overlapping_patterns() {
        let rle1 = vec![0xABu8; 4096];
        assert!(roundtrip(&rle1) < 40);

        let mut rle2 = Vec::with_capacity(4096);
        for i in 0..2048 {
            rle2.push(if i % 2 == 0 { 0x11 } else { 0x22 });
            rle2.push(0x33);
        }
        assert!(roundtrip(&rle2) < 64);

        let pat = b"ABC";
        let rle3: Vec<u8> = pat.iter().copied().cycle().take(5000).collect();
        assert!(roundtrip(&rle3) < 64);
    }

    #[test]
    fn handles_inputs_larger_than_64k_window() {
        let mut data = Vec::with_capacity(140_000);
        for block in 0..350u32 {
            data.extend_from_slice(&block.to_le_bytes());
            for j in 0..99u32 {
                data.extend_from_slice(&(j ^ (block & 3)).to_le_bytes());
            }
        }
        let comp_len = roundtrip(&data);
        assert!(comp_len < data.len() / 2);
    }

    #[test]
    fn skips_tiny_and_incompressible_blocks() {
        let codec = Lz4BlockCodec;
        let mut out = Vec::new();
        assert!(!codec.compress(&[1, 2, 3], &mut out));

        let mut x = 0x9E37_79B9_7F4A_7C15u64;
        let mut noise = Vec::with_capacity(4096);
        for _ in 0..4096 {
            x ^= x >> 12;
            x ^= x << 25;
            x ^= x >> 27;
            noise.push((x.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 56) as u8);
        }
        assert!(!codec.compress(&noise, &mut out));
    }

    #[test]
    fn sibling_state_slab_achieves_high_compression() {
        let mut slab = Vec::with_capacity(32_768);
        for state_idx in 0..80u32 {
            slab.extend_from_slice(&(state_idx as u64).to_le_bytes());
            slab.extend_from_slice(&[0xD0, 0xC2, 0xE0, 0x91, 0xC2, 0xE1, 0x92]);
            for edge in 0..50u8 {
                slab.extend_from_slice(&[0xC2, 0xC2, 0xE0 + (edge & 3), 0x90 + (edge & 7)]);
                slab.extend_from_slice(&[0xC2, 0xE0 + ((edge + 1) & 3), 0x90 + ((edge + 2) & 7)]);
            }
            slab.push((state_idx & 0xFF) as u8);
        }
        let comp_len = roundtrip(&slab);
        assert!(
            comp_len * 5 < slab.len(),
            "ratio too weak: {comp_len} / {}",
            slab.len()
        );
    }
}
