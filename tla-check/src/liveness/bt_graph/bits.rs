#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheckBits {
    Inline(u64),
    Heap(Box<[u64]>),
}

impl Default for CheckBits {
    fn default() -> Self {
        CheckBits::Inline(0)
    }
}

impl CheckBits {
    #[inline]
    pub fn empty() -> CheckBits {
        CheckBits::Inline(0)
    }

    pub fn from_bools(values: &[bool]) -> CheckBits {
        let Some(max_true) = values.iter().rposition(|&flag| flag) else {
            return CheckBits::Inline(0);
        };
        if max_true < 64 {
            let mut word = 0u64;
            for (index, &flag) in values[..=max_true].iter().enumerate() {
                if flag {
                    word |= 1u64 << index;
                }
            }
            return CheckBits::Inline(word);
        }
        let mut words = vec![0u64; (max_true / 64) + 1];
        for (index, &flag) in values[..=max_true].iter().enumerate() {
            if flag {
                words[index / 64] |= 1u64 << (index % 64);
            }
        }
        CheckBits::Heap(words.into_boxed_slice())
    }

    #[inline]
    pub fn set(&mut self, index: usize) {
        match self {
            CheckBits::Inline(word) if index < 64 => {
                *word |= 1u64 << index;
            }
            CheckBits::Inline(word) => {
                let mut words = vec![0u64; (index / 64) + 1];
                words[0] = *word;
                words[index / 64] |= 1u64 << (index % 64);
                *self = CheckBits::Heap(words.into_boxed_slice());
            }
            CheckBits::Heap(words) => {
                let slot = index / 64;
                if slot < words.len() {
                    let mut vec = std::mem::take(words).into_vec();
                    vec[slot] |= 1u64 << (index % 64);
                    *words = vec.into_boxed_slice();
                } else {
                    let mut vec = std::mem::take(words).into_vec();
                    vec.resize(slot + 1, 0);
                    vec[slot] |= 1u64 << (index % 64);
                    *words = vec.into_boxed_slice();
                }
            }
        }
    }

    #[inline]
    pub fn or_assign(&mut self, other: &CheckBits) {
        match (self, other) {
            (CheckBits::Inline(a), CheckBits::Inline(b)) => {
                *a |= *b;
            }
            (CheckBits::Heap(a), CheckBits::Inline(b)) => {
                if *b != 0 {
                    let mut vec = std::mem::take(a).into_vec();
                    if vec.is_empty() {
                        vec.push(*b);
                    } else {
                        vec[0] |= *b;
                    }
                    *a = vec.into_boxed_slice();
                }
            }
            (this @ CheckBits::Inline(_), CheckBits::Heap(b)) => {
                let prev = match *this {
                    CheckBits::Inline(w) => w,
                    CheckBits::Heap(_) => 0,
                };
                let mut vec = b.to_vec();
                if vec.is_empty() {
                    vec.push(prev);
                } else {
                    vec[0] |= prev;
                }
                *this = CheckBits::Heap(vec.into_boxed_slice());
            }
            (CheckBits::Heap(a), CheckBits::Heap(b)) => {
                let mut vec = std::mem::take(a).into_vec();
                if vec.len() < b.len() {
                    vec.resize(b.len(), 0);
                }
                for (dst, &src) in vec.iter_mut().zip(b.iter()) {
                    *dst |= src;
                }
                *a = vec.into_boxed_slice();
            }
        }
    }

    #[inline]
    pub fn at(&self, index: usize) -> bool {
        match self {
            CheckBits::Inline(word) => index < 64 && ((*word >> index) & 1) != 0,
            CheckBits::Heap(words) => words
                .get(index / 64)
                .is_some_and(|&word| ((word >> (index % 64)) & 1) != 0),
        }
    }

    #[inline]
    pub(crate) fn low_word(&self) -> u64 {
        match self {
            CheckBits::Inline(word) => *word,
            CheckBits::Heap(words) => words.first().copied().unwrap_or(0),
        }
    }

    #[inline]
    pub(crate) fn as_words(&self) -> &[u64] {
        match self {
            CheckBits::Inline(word) => std::slice::from_ref(word),
            CheckBits::Heap(words) => words,
        }
    }
}

#[derive(Debug, Clone)]
pub enum CheckMask {
    Inline(u64),
    Multi(Box<[u64]>),
}

impl CheckMask {
    pub fn from_indices(indices: &[usize]) -> CheckMask {
        let Some(&max_index) = indices.iter().max() else {
            return CheckMask::Inline(0);
        };
        if max_index < 64 {
            let mut mask = 0u64;
            for &index in indices {
                mask |= 1u64 << index;
            }
            return CheckMask::Inline(mask);
        }
        let mut masks = vec![0u64; (max_index / 64) + 1];
        for &index in indices {
            masks[index / 64] |= 1u64 << (index % 64);
        }
        CheckMask::Multi(masks.into_boxed_slice())
    }

    #[inline]
    pub fn passes(&self, bits: &CheckBits) -> bool {
        match (self, bits) {
            (CheckMask::Inline(mask), CheckBits::Inline(word)) => (*word & *mask) == *mask,
            (CheckMask::Inline(mask), CheckBits::Heap(words)) => {
                (words.first().copied().unwrap_or(0) & *mask) == *mask
            }
            (CheckMask::Multi(_), CheckBits::Inline(_)) => false,
            (CheckMask::Multi(masks), CheckBits::Heap(words)) => {
                words.len() >= masks.len()
                    && masks
                        .iter()
                        .zip(words.iter())
                        .all(|(&mask, &word)| (word & mask) == mask)
            }
        }
    }

    #[inline]
    pub fn passes_none(&self, bits: &CheckBits) -> bool {
        match (self, bits) {
            (CheckMask::Inline(mask), CheckBits::Inline(word)) => (*word & *mask) == 0,
            (CheckMask::Inline(mask), CheckBits::Heap(words)) => {
                (words.first().copied().unwrap_or(0) & *mask) == 0
            }
            (CheckMask::Multi(masks), CheckBits::Inline(word)) => (*word & masks[0]) == 0,
            (CheckMask::Multi(masks), CheckBits::Heap(words)) => masks
                .iter()
                .zip(words.iter())
                .all(|(&mask, &word)| (word & mask) == 0),
        }
    }

    #[inline]
    pub(crate) fn passes_u64(&self, word: u64) -> bool {
        match self {
            CheckMask::Inline(mask) => (word & *mask) == *mask,
            CheckMask::Multi(_) => false,
        }
    }

    #[inline]
    pub(crate) fn passes_none_u64(&self, word: u64) -> bool {
        match self {
            CheckMask::Inline(mask) => (word & *mask) == 0,
            CheckMask::Multi(masks) => (word & masks[0]) == 0,
        }
    }

    #[inline]
    pub(crate) fn passes_words(&self, words: &[u64]) -> bool {
        match self {
            CheckMask::Inline(mask) => (words.first().copied().unwrap_or(0) & *mask) == *mask,
            CheckMask::Multi(masks) => {
                words.len() >= masks.len()
                    && masks
                        .iter()
                        .zip(words.iter())
                        .all(|(&mask, &word)| (word & mask) == mask)
            }
        }
    }

    #[inline]
    pub(crate) fn passes_none_words(&self, words: &[u64]) -> bool {
        match self {
            CheckMask::Inline(mask) => (words.first().copied().unwrap_or(0) & *mask) == 0,
            CheckMask::Multi(masks) => masks
                .iter()
                .zip(words.iter())
                .all(|(&mask, &word)| (word & mask) == 0),
        }
    }
}
