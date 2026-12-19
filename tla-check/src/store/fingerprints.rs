//! `FPSet`: o conjunto das impressões digitais dos estados vistos.

// A impressão inteira, com o bit mais alto, é a chave do estado. O jar usa `MultiFPSet` com
// `fpBits = 1` (`FPSetConfiguration.java:17`): o bit mais alto escolhe um de dois conjuntos
// aninhados, e cada um guarda `fp & 0x7FFF...` (`MultiFPSet.java:109`). Duas impressões que só
// diferem nesse bit são, portanto, dois estados, e a distância mínima de `checkFPs` é medida
// dentro de cada conjunto (CD-TLARS-109).
const INITIAL_CAPACITY: usize = 16;
const SHARD_SWITCH_CAPACITY: usize = 65_536;
const HASH_MULTIPLIER: u64 = 0x9E37_79B1_85EB_CA87;
pub const PARALLEL_FP_SHARDS: usize = 1024;
pub const PARALLEL_FP_SHIFT: u32 = 54;

#[derive(Debug, Default)]
struct FpBucket {
    slots: Vec<u64>,
    used: Vec<u64>,
    len: usize,
}

impl FpBucket {
    fn with_capacity(cap: usize) -> FpBucket {
        let cap = cap.max(INITIAL_CAPACITY).next_power_of_two();
        FpBucket {
            slots: vec![0; cap],
            used: vec![0; cap.div_ceil(64)],
            len: 0,
        }
    }

    #[inline]
    fn used_at(&self, slot: usize) -> bool {
        self.used[slot >> 6] & (1u64 << (slot & 63)) != 0
    }

    #[inline]
    fn mark_used(&mut self, slot: usize) {
        self.used[slot >> 6] |= 1u64 << (slot & 63);
    }

    #[inline]
    fn find_slot(&self, fingerprint: u64) -> usize {
        let mask = self.slots.len() - 1;
        let mut slot = (fingerprint.wrapping_mul(HASH_MULTIPLIER) >> 32) as usize & mask;
        while self.used_at(slot) {
            if self.slots[slot] == fingerprint {
                break;
            }
            slot = (slot + 1) & mask;
        }
        slot
    }

    fn put(&mut self, fingerprint: u64) -> bool {
        if self.slots.is_empty() {
            *self = FpBucket::with_capacity(1024);
        }
        let mut slot = self.find_slot(fingerprint);
        if self.used_at(slot) {
            return true;
        }
        if self.len * 10 >= self.slots.len() * 7 {
            self.grow();
            slot = self.find_slot(fingerprint);
        }
        self.slots[slot] = fingerprint;
        self.mark_used(slot);
        self.len += 1;
        false
    }

    fn contains(&self, fingerprint: u64) -> bool {
        if self.len == 0 {
            return false;
        }
        let slot = self.find_slot(fingerprint);
        self.used_at(slot)
    }

    fn grow(&mut self) {
        let capacity = self.slots.len() * 2;
        let old_slots = std::mem::replace(&mut self.slots, vec![0; capacity]);
        let old_used = std::mem::replace(&mut self.used, vec![0; capacity.div_ceil(64)]);
        for (word_idx, mut mask) in old_used.into_iter().enumerate() {
            while mask != 0 {
                let bit = mask.trailing_zeros() as usize;
                mask &= mask - 1;
                let fp = old_slots[(word_idx << 6) | bit];
                let new_slot = self.find_slot(fp);
                self.slots[new_slot] = fp;
                self.mark_used(new_slot);
            }
        }
    }

    fn sorted_vec(&self) -> Vec<u64> {
        let mut out = Vec::with_capacity(self.len);
        for (word_idx, &word) in self.used.iter().enumerate() {
            let mut mask = word;
            while mask != 0 {
                let bit = mask.trailing_zeros() as usize;
                mask &= mask - 1;
                out.push(self.slots[(word_idx << 6) | bit]);
            }
        }
        out.sort_unstable();
        out
    }
}

#[derive(Debug)]
pub struct FingerprintSet {
    slots: Vec<u64>,
    used: Vec<u64>,
    len: usize,
    buckets: Option<Vec<FpBucket>>,
    sorted_shards: Option<Vec<Vec<u64>>>,
    cached_min_distance: Option<i64>,
}

impl Default for FingerprintSet {
    fn default() -> Self {
        FingerprintSet {
            slots: vec![0; INITIAL_CAPACITY],
            used: vec![0; INITIAL_CAPACITY.div_ceil(64)],
            len: 0,
            buckets: None,
            sorted_shards: None,
            cached_min_distance: None,
        }
    }
}

impl FingerprintSet {
    pub fn new() -> FingerprintSet {
        FingerprintSet::default()
    }

    /// Constrói o conjunto a partir dos 64 fragmentos já ordenados por faixa (`fp >> 58`) e da
    /// menor distância já calculada em paralelo.
    pub fn from_sorted_shards(
        shards: Vec<Vec<u64>>,
        min_distance: i64,
        len: usize,
    ) -> FingerprintSet {
        FingerprintSet {
            slots: Vec::new(),
            used: Vec::new(),
            len,
            buckets: None,
            sorted_shards: Some(shards),
            cached_min_distance: Some(min_distance),
        }
    }

    pub fn from_unsorted_shards(mut shards: Vec<Vec<u64>>, len: usize) -> FingerprintSet {
        let workers = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1)
            .clamp(1, 16);
        let chunk = shards.len().div_ceil(workers).max(1);
        let mut per_chunk_min = vec![i64::MAX; shards.len().div_ceil(chunk)];
        std::thread::scope(|scope| {
            for (group, min_out) in shards.chunks_mut(chunk).zip(per_chunk_min.iter_mut()) {
                scope.spawn(move || {
                    let mut best = i64::MAX;
                    for shard in group.iter_mut() {
                        if shard.len() < 2 {
                            continue;
                        }
                        shard.sort_unstable();
                        for pair in shard.windows(2) {
                            best = best.min((pair[1] - pair[0]) as i64);
                        }
                    }
                    *min_out = best;
                });
            }
        });
        let mut min_distance = per_chunk_min.into_iter().min().unwrap_or(i64::MAX);
        let mut prev_high: Option<(u64, u64)> = None;
        for shard in &shards {
            if let (Some(&first), Some(&last)) = (shard.first(), shard.last()) {
                let half = first >> 63;
                if let Some((prev_half, prev_last)) = prev_high {
                    if prev_half == half {
                        min_distance = min_distance.min((first - prev_last) as i64);
                    }
                }
                prev_high = Some((half, last));
            }
        }
        FingerprintSet::from_sorted_shards(shards, min_distance, len)
    }

    pub fn record_external(&mut self, count: usize) {
        self.len += count;
    }

    fn materialize_shards(&mut self) {
        let Some(shards) = self.sorted_shards.take() else {
            return;
        };
        self.cached_min_distance = None;
        if self.len * 10 >= SHARD_SWITCH_CAPACITY * 7 {
            let mut buckets: Vec<FpBucket> = (0..PARALLEL_FP_SHARDS)
                .map(|_| FpBucket::default())
                .collect();
            for (idx, shard) in shards.into_iter().enumerate() {
                if !shard.is_empty() {
                    let mut b = FpBucket::with_capacity(shard.len().saturating_mul(10) / 7);
                    for fp in shard {
                        let _ = b.put(fp);
                    }
                    buckets[idx] = b;
                }
            }
            self.buckets = Some(buckets);
            return;
        }
        let needed = (self.len.saturating_mul(10) / 7)
            .max(INITIAL_CAPACITY)
            .next_power_of_two();
        self.slots = vec![0; needed];
        self.used = vec![0; needed.div_ceil(64)];
        for shard in shards {
            for fp in shard {
                let slot = self.find_slot(fp);
                self.slots[slot] = fp;
                self.mark_used(slot);
            }
        }
    }

    fn promote_to_buckets(&mut self) {
        let per_bucket = (self.len / PARALLEL_FP_SHARDS).saturating_mul(2).max(1024);
        let mut buckets: Vec<FpBucket> = (0..PARALLEL_FP_SHARDS)
            .map(|_| FpBucket::with_capacity(per_bucket))
            .collect();
        let old_slots = std::mem::take(&mut self.slots);
        let old_used = std::mem::take(&mut self.used);
        for (word_idx, mut mask) in old_used.into_iter().enumerate() {
            while mask != 0 {
                let bit = mask.trailing_zeros() as usize;
                mask &= mask - 1;
                let fp = old_slots[(word_idx << 6) | bit];
                let _ = buckets[(fp >> PARALLEL_FP_SHIFT) as usize].put(fp);
            }
        }
        self.buckets = Some(buckets);
    }

    pub fn put(&mut self, fingerprint: u64) -> bool {
        if self.sorted_shards.is_some() {
            self.materialize_shards();
        }
        if let Some(buckets) = &mut self.buckets {
            let seen = buckets[(fingerprint >> PARALLEL_FP_SHIFT) as usize].put(fingerprint);
            if !seen {
                self.len += 1;
            }
            return seen;
        }
        let mut slot = self.find_slot(fingerprint);
        if self.used_at(slot) {
            return true;
        }
        if self.len * 10 >= self.slots.len() * 7 {
            if self.slots.len() >= SHARD_SWITCH_CAPACITY {
                self.promote_to_buckets();
                let buckets = self.buckets.as_mut().expect("promoted");
                let _ = buckets[(fingerprint >> PARALLEL_FP_SHIFT) as usize].put(fingerprint);
                self.len += 1;
                return false;
            }
            self.grow();
            slot = self.find_slot(fingerprint);
        }
        self.slots[slot] = fingerprint;
        self.mark_used(slot);
        self.len += 1;
        false
    }

    pub fn contains(&self, fingerprint: u64) -> bool {
        if let Some(shards) = &self.sorted_shards {
            let idx = (fingerprint >> PARALLEL_FP_SHIFT) as usize;
            return shards
                .get(idx)
                .is_some_and(|s| s.binary_search(&fingerprint).is_ok());
        }
        if let Some(buckets) = &self.buckets {
            return buckets[(fingerprint >> PARALLEL_FP_SHIFT) as usize].contains(fingerprint);
        }
        let slot = self.find_slot(fingerprint);
        self.used_at(slot)
    }

    /// `FPSet.size`: quantas impressões distintas o conjunto tem (os estados distintos).
    pub fn len(&self) -> usize {
        self.len
    }

    pub fn fingerprints(&self) -> Vec<u64> {
        if let Some(shards) = &self.sorted_shards {
            let mut all = Vec::with_capacity(self.len);
            for shard in shards {
                all.extend_from_slice(shard);
            }
            return all;
        }
        if let Some(buckets) = &self.buckets {
            let mut all = Vec::with_capacity(self.len);
            for bucket in buckets {
                if bucket.len > 0 {
                    all.extend(bucket.sorted_vec());
                }
            }
            return all;
        }
        let mut all = Vec::with_capacity(self.len);
        for (slot, fingerprint) in self.slots.iter().enumerate() {
            if self.used_at(slot) {
                all.push(*fingerprint);
            }
        }
        all.sort_unstable();
        all
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn min_distance(&self) -> i64 {
        if let Some(dist) = self.cached_min_distance {
            return dist;
        }
        if let Some(buckets) = &self.buckets {
            let mut min_dist = i64::MAX;
            let mut prev_high: Option<(u64, u64)> = None;
            for bucket in buckets {
                if bucket.len == 0 {
                    continue;
                }
                let sorted = bucket.sorted_vec();
                for pair in sorted.windows(2) {
                    let gap = (pair[1] - pair[0]) as i64;
                    if gap < min_dist {
                        min_dist = gap;
                    }
                }
                if let (Some(&first), Some(&last)) = (sorted.first(), sorted.last()) {
                    let half = first >> 63;
                    if let Some((prev_half, prev_last)) = prev_high {
                        if prev_half == half {
                            let cross = (first - prev_last) as i64;
                            if cross < min_dist {
                                min_dist = cross;
                            }
                        }
                    }
                    prev_high = Some((half, last));
                }
            }
            return min_dist;
        }
        let sorted = self.fingerprints();
        sorted
            .windows(2)
            .filter(|pair| (pair[0] ^ pair[1]) >> 63 == 0)
            .map(|pair| (pair[1] - pair[0]) as i64)
            .min()
            .unwrap_or(i64::MAX)
    }

    #[inline]
    fn find_slot(&self, fingerprint: u64) -> usize {
        let mask = self.slots.len() - 1;
        let mut slot = (fingerprint.wrapping_mul(HASH_MULTIPLIER) >> 32) as usize & mask;
        while self.used_at(slot) {
            if self.slots[slot] == fingerprint {
                break;
            }
            slot = (slot + 1) & mask;
        }
        slot
    }

    #[inline]
    fn used_at(&self, slot: usize) -> bool {
        self.used[slot / 64] & (1u64 << (slot % 64)) != 0
    }

    #[inline]
    fn mark_used(&mut self, slot: usize) {
        self.used[slot / 64] |= 1u64 << (slot % 64);
    }

    fn grow(&mut self) {
        let capacity = self.slots.len() * 2;
        let old_slots = std::mem::replace(&mut self.slots, vec![0; capacity]);
        let old_used = std::mem::replace(&mut self.used, vec![0; capacity.div_ceil(64)]);
        for (slot, fingerprint) in old_slots.into_iter().enumerate() {
            if old_used[slot / 64] & (1u64 << (slot % 64)) != 0 {
                let new_slot = self.find_slot(fingerprint);
                self.slots[new_slot] = fingerprint;
                self.mark_used(new_slot);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn put_tells_whether_the_fingerprint_was_already_there_and_counts_the_distinct_ones() {
        let mut set = FingerprintSet::new();
        assert!(set.is_empty());
        assert!(!set.put(42), "a primeira vez não estava");
        assert!(set.put(42), "a segunda vez já estava");
        assert!(!set.put(7));
        assert_eq!(set.len(), 2);
        assert!(set.contains(42) && set.contains(7) && !set.contains(8));
    }

    #[test]
    fn two_fingerprints_that_differ_only_in_the_highest_bit_are_two_states() {
        // `MultiFPSet` (fpBits = 1) manda a impressão para o conjunto aninhado `fp >>> 63`; cada
        // conjunto guarda `fp & 0x7FFF...`. Impressões que só diferem no bit mais alto caem em
        // conjuntos diferentes: são dois estados (`MultiFPSet.java:109`, `:150-166`).
        let mut set = FingerprintSet::new();
        assert!(!set.put(1));
        assert!(
            !set.put(1 | (1 << 63)),
            "só o bit mais alto difere: outro conjunto"
        );
        assert!(set.contains(1) && set.contains(1 | (1 << 63)));
        assert_eq!(set.len(), 2);
        assert!(set.put(1 | (1 << 63)), "a segunda vez já estava");
        assert!(set.put(1));
        assert_eq!(set.len(), 2);
    }

    #[test]
    fn the_minimum_distance_is_taken_inside_each_highest_bit_group_never_across_them() {
        // `MultiFPSet.checkFPs` é o mínimo dos `checkFPs` dos conjuntos aninhados; cada um ordena
        // as suas impressões já sem o bit mais alto. 5 e (1<<63)+6 ficariam a distância 1 numa
        // lista só com a máscara: o jar não os compara.
        let mut set = FingerprintSet::new();
        let _ = set.put(5);
        let _ = set.put((1 << 63) + 6);
        assert_eq!(
            set.min_distance(),
            i64::MAX,
            "uma impressão por conjunto: nenhum par"
        );
        let _ = set.put(9);
        assert_eq!(
            set.min_distance(),
            4,
            "5 e 9, os dois no conjunto do bit zero"
        );
        let _ = set.put((1 << 63) + 7);
        assert_eq!(
            set.min_distance(),
            1,
            "(1<<63)+6 e (1<<63)+7, no outro conjunto"
        );
    }

    #[test]
    fn the_minimum_distance_is_the_smallest_gap_between_sorted_fingerprints() {
        let mut set = FingerprintSet::new();
        assert_eq!(set.min_distance(), i64::MAX, "sem impressões");
        let _ = set.put(100);
        assert_eq!(set.min_distance(), i64::MAX, "com uma só");
        for fp in [10, 130, 103] {
            let _ = set.put(fp);
        }
        assert_eq!(set.min_distance(), 3, "100 e 103");
    }

    #[test]
    fn zero_and_the_extremes_are_ordinary_fingerprints() {
        let mut set = FingerprintSet::new();
        for fp in [0, u64::MAX, u64::MAX >> 1] {
            let _ = set.put(fp);
        }
        // `u64::MAX` e `u64::MAX >> 1` só diferem no bit mais alto: o jar os manda para dois
        // conjuntos aninhados, então são dois estados.
        assert_eq!(set.len(), 3);
        assert!(set.contains(0) && set.contains(u64::MAX) && set.contains(u64::MAX >> 1));
    }

    #[test]
    fn sequential_fingerprints_survive_many_collisions() {
        let mut set = FingerprintSet::new();
        for fingerprint in 0..100_000 {
            assert!(!set.put(fingerprint));
        }
        assert_eq!(set.len(), 100_000);
        for fingerprint in 0..100_000 {
            assert!(set.contains(fingerprint));
            assert!(set.put(fingerprint));
        }
        assert_eq!(set.len(), 100_000);
    }

    #[test]
    fn growth_doubles_the_capacity_and_preserves_every_entry() {
        let mut set = FingerprintSet::new();
        assert_eq!(set.slots.len(), INITIAL_CAPACITY);
        for fingerprint in 0..12 {
            assert!(!set.put(fingerprint));
        }
        assert_eq!(set.slots.len(), INITIAL_CAPACITY);
        assert!(!set.put(12));
        assert_eq!(set.slots.len(), INITIAL_CAPACITY * 2);
        for fingerprint in 0..13 {
            assert!(set.contains(fingerprint));
        }
        assert_eq!(set.len(), 13);
    }
}
