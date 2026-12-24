use super::bt_graph::{CheckBits, CheckMask};

#[derive(Debug, Clone)]
pub(crate) struct BitMatrix {
    width: usize,
    rows: usize,
    words: Vec<u64>,
}

impl BitMatrix {
    pub(crate) fn new(width: usize) -> Self {
        Self {
            width,
            rows: 0,
            words: Vec::new(),
        }
    }

    #[inline]
    pub(crate) fn width(&self) -> usize {
        self.width
    }

    #[inline]
    pub(crate) fn rows(&self) -> usize {
        self.rows
    }

    #[inline]
    fn row_mask(&self) -> u64 {
        if self.width >= 64 {
            u64::MAX
        } else {
            (1u64 << self.width) - 1
        }
    }

    #[inline]
    fn words_per_row(&self) -> usize {
        self.width.div_ceil(64)
    }

    pub(crate) fn ensure_rows(&mut self, rows: usize) {
        if rows <= self.rows {
            return;
        }
        self.rows = rows;
        if self.width == 0 {
            return;
        }
        let needed_words = if self.width <= 64 {
            (rows * self.width).div_ceil(64)
        } else {
            rows * self.words_per_row()
        };
        if self.words.len() < needed_words {
            self.words.resize(needed_words, 0);
        }
    }

    #[inline]
    pub(crate) fn push_u64(&mut self, val: u64) {
        let row = self.rows;
        self.ensure_rows(row + 1);
        if self.width == 0 {
            return;
        }
        self.or_row_u64(row, val);
    }

    #[inline]
    pub(crate) fn push_bits(&mut self, bits: &CheckBits) {
        let row = self.rows;
        self.ensure_rows(row + 1);
        if self.width == 0 {
            return;
        }
        self.or_row_bits(row, bits);
    }

    pub(crate) fn push_row_from(&mut self, src: &BitMatrix, src_row: usize) {
        debug_assert_eq!(self.width, src.width);
        let row = self.rows;
        self.ensure_rows(row + 1);
        if self.width == 0 {
            return;
        }
        if self.width <= 64 {
            let val = src.row_u64(src_row);
            self.or_row_u64(row, val);
        } else {
            let wpr = self.words_per_row();
            let src_start = src_row * wpr;
            let dst_start = row * wpr;
            self.words[dst_start..dst_start + wpr]
                .copy_from_slice(&src.words[src_start..src_start + wpr]);
        }
    }

    pub(crate) fn push_row_from_self(&mut self, src_row: usize) {
        let row = self.rows;
        self.ensure_rows(row + 1);
        if self.width == 0 {
            return;
        }
        if self.width <= 64 {
            let val = self.row_u64(src_row);
            self.or_row_u64(row, val);
        } else {
            let wpr = self.words_per_row();
            let src_start = src_row * wpr;
            let dst_start = row * wpr;
            self.words
                .copy_within(src_start..src_start + wpr, dst_start);
        }
    }

    #[inline]
    pub(crate) fn or_row_u64(&mut self, row: usize, val: u64) {
        if self.width == 0 {
            return;
        }
        debug_assert!(self.width <= 64);
        let masked = val & self.row_mask();
        if masked == 0 {
            return;
        }
        let bit_pos = row * self.width;
        let word_idx = bit_pos >> 6;
        let shift = bit_pos & 63;
        self.words[word_idx] |= masked << shift;
        if shift + self.width > 64 {
            self.words[word_idx + 1] |= masked >> (64 - shift);
        }
    }

    #[inline]
    pub(crate) fn or_row_bits(&mut self, row: usize, bits: &CheckBits) {
        if self.width == 0 {
            return;
        }
        if self.width <= 64 {
            self.or_row_u64(row, bits.low_word());
        } else {
            let wpr = self.words_per_row();
            let dst_start = row * wpr;
            let src = bits.as_words();
            let n = wpr.min(src.len());
            for (dst, &word) in self.words[dst_start..dst_start + n]
                .iter_mut()
                .zip(src.iter())
            {
                *dst |= word;
            }
        }
    }

    #[inline]
    pub(crate) fn row_u64(&self, row: usize) -> u64 {
        if self.width == 0 {
            return 0;
        }
        debug_assert!(self.width <= 64);
        let bit_pos = row * self.width;
        let word_idx = bit_pos >> 6;
        let shift = bit_pos & 63;
        let mut out = self.words[word_idx] >> shift;
        if shift + self.width > 64 {
            out |= self.words[word_idx + 1] << (64 - shift);
        }
        out & self.row_mask()
    }

    #[inline]
    pub(crate) fn row_words(&self, row: usize) -> &[u64] {
        debug_assert!(self.width > 64);
        let wpr = self.words_per_row();
        let start = row * wpr;
        &self.words[start..start + wpr]
    }

    #[inline]
    pub(crate) fn bit(&self, row: usize, index: usize) -> bool {
        if index >= self.width {
            return false;
        }
        if self.width <= 64 {
            ((self.row_u64(row) >> index) & 1) != 0
        } else {
            let words = self.row_words(row);
            ((words[index >> 6] >> (index & 63)) & 1) != 0
        }
    }

    #[inline]
    pub(crate) fn matches_mask(&self, row: usize, mask: &CheckMask) -> bool {
        if self.width == 0 {
            return mask.passes_u64(0);
        }
        if self.width <= 64 {
            mask.passes_u64(self.row_u64(row))
        } else {
            mask.passes_words(self.row_words(row))
        }
    }

    #[inline]
    pub(crate) fn matches_none_mask(&self, row: usize, mask: &CheckMask) -> bool {
        if self.width == 0 {
            return true;
        }
        if self.width <= 64 {
            mask.passes_none_u64(self.row_u64(row))
        } else {
            mask.passes_none_words(self.row_words(row))
        }
    }

    pub(crate) fn row_to_check_bits(&self, row: usize) -> CheckBits {
        if self.width == 0 {
            return CheckBits::empty();
        }
        if self.width <= 64 {
            CheckBits::Inline(self.row_u64(row))
        } else {
            let words = self.row_words(row);
            let Some(last) = words.iter().rposition(|&w| w != 0) else {
                return CheckBits::empty();
            };
            if last == 0 {
                CheckBits::Inline(words[0])
            } else {
                CheckBits::Heap(words[..=last].to_vec().into_boxed_slice())
            }
        }
    }

    #[inline]
    pub(crate) fn or_into_bits(&self, row: usize, dst: &mut CheckBits) {
        if self.width == 0 {
            return;
        }
        if self.width <= 64 {
            let val = self.row_u64(row);
            if val != 0 {
                dst.or_assign(&CheckBits::Inline(val));
            }
        } else {
            let bits = self.row_to_check_bits(row);
            dst.or_assign(&bits);
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct BitVec {
    len: usize,
    words: Vec<u64>,
}

impl BitVec {
    pub(crate) fn new_zeroed(len: usize) -> Self {
        Self {
            len,
            words: vec![0u64; len.div_ceil(64)],
        }
    }

    pub(crate) fn with_capacity(cap: usize) -> Self {
        Self {
            len: 0,
            words: Vec::with_capacity(cap.div_ceil(64)),
        }
    }

    #[inline]
    pub(crate) fn push(&mut self, val: bool) {
        let idx = self.len;
        self.len += 1;
        let word = idx >> 6;
        if word >= self.words.len() {
            self.words.push(0);
        }
        if val {
            self.words[word] |= 1u64 << (idx & 63);
        }
    }

    #[inline]
    pub(crate) fn get(&self, idx: usize) -> bool {
        ((self.words[idx >> 6] >> (idx & 63)) & 1) != 0
    }

    #[inline]
    pub(crate) fn set(&mut self, idx: usize) {
        self.words[idx >> 6] |= 1u64 << (idx & 63);
    }

    #[inline]
    pub(crate) fn clear(&mut self, idx: usize) {
        self.words[idx >> 6] &= !(1u64 << (idx & 63));
    }

    #[inline]
    pub(crate) fn clear_all(&mut self) {
        self.words.fill(0);
    }
}
