// obsidian-vault/01-Architecture/FRONTIER-STORE.md
use std::collections::VecDeque;
use std::sync::Arc;

use tla_eval::state::StateMut;

use super::schema_cache::{recycle_slab_buf, take_slab_buf};
use super::spill_port::{
    DiskSlabHandle, EncodedSlab, RamSlabBudget, SpillError, SpillStore, SLAB_MAX_COUNT,
    SLAB_TARGET_BYTES,
};
use super::state_codec::{encode_state_record_with_prev, scan_slab_locs, SideTable};
use super::state_decode::decode_slab_records;

const HOT_DIRECT_CAP: usize = 64;

pub type RawQueueEntry = (usize, u64, u32, Arc<StateMut>);

pub enum PoppedWork {
    Empty,
    Direct(Vec<RawQueueEntry>),
    Slab(EncodedSlab, Arc<SideTable>),
}

impl PoppedWork {
    pub fn into_entries(self, unshare_direct: bool) -> Vec<RawQueueEntry> {
        match self {
            PoppedWork::Empty => Vec::new(),
            PoppedWork::Direct(mut items) => {
                if unshare_direct {
                    for item in &mut items {
                        item.3 = Arc::new(item.3.unshared_copy());
                    }
                }
                items
            }
            PoppedWork::Slab(slab, side) => {
                slab.with_raw_bytes(|raw| decode_slab_records(raw, slab.count, slab.level, &side))
            }
        }
    }
}

#[derive(Debug)]
pub struct GenericSlabQueue<S: SpillStore> {
    front_hot: VecDeque<RawQueueEntry>,
    ram_head: VecDeque<EncodedSlab>,
    disk_fifo: VecDeque<DiskSlabHandle>,
    ram_tail: VecDeque<EncodedSlab>,
    open_tail: Option<EncodedSlab>,
    open_tail_prev: Option<Arc<StateMut>>,
    spill: S,
    budget: Arc<RamSlabBudget>,
    side: Arc<SideTable>,
    total_len: usize,
}

impl<S: SpillStore> Drop for GenericSlabQueue<S> {
    fn drop(&mut self) {
        let held: usize = self
            .ram_head
            .iter()
            .chain(self.ram_tail.iter())
            .map(EncodedSlab::mem_bytes)
            .sum();
        self.budget.release_bytes(held);
    }
}

impl<S: SpillStore> GenericSlabQueue<S> {
    pub fn with_spill(
        budget: Arc<RamSlabBudget>,
        side: Arc<SideTable>,
        spill: S,
    ) -> GenericSlabQueue<S> {
        GenericSlabQueue {
            front_hot: VecDeque::new(),
            ram_head: VecDeque::new(),
            disk_fifo: VecDeque::new(),
            ram_tail: VecDeque::new(),
            open_tail: None,
            open_tail_prev: None,
            spill,
            budget,
            side,
            total_len: 0,
        }
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.total_len
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.total_len == 0
    }

    #[inline]
    pub fn disk_slab_count(&self) -> usize {
        self.disk_fifo.len()
    }

    #[inline]
    pub fn disk_bytes(&self) -> u64 {
        self.spill.disk_bytes()
    }

    #[inline]
    pub fn prefers_encoded(&self) -> bool {
        self.total_len >= HOT_DIRECT_CAP
            || !self.ram_head.is_empty()
            || !self.disk_fifo.is_empty()
            || !self.ram_tail.is_empty()
            || self.open_tail.is_some()
    }

    pub fn front_level(&self) -> Option<u32> {
        if let Some(item) = self.front_hot.front() {
            return Some(item.2);
        }
        if let Some(slab) = self.ram_head.front() {
            return Some(slab.level);
        }
        if let Some(handle) = self.disk_fifo.front() {
            return Some(handle.level);
        }
        if let Some(slab) = self.ram_tail.front() {
            return Some(slab.level);
        }
        self.open_tail.as_ref().map(|s| s.level)
    }

    pub fn enqueue(&mut self, item: RawQueueEntry) {
        if self.total_len < HOT_DIRECT_CAP
            && self.ram_head.is_empty()
            && self.disk_fifo.is_empty()
            && self.ram_tail.is_empty()
            && self.open_tail.is_none()
        {
            self.front_hot.push_back(item);
            self.total_len += 1;
            return;
        }
        self.append_encoded(item);
        self.total_len += 1;
    }

    pub fn enqueue_batch(&mut self, items: Vec<RawQueueEntry>) {
        if items.is_empty() {
            return;
        }
        if let Some(cur_front) = self.front_level() {
            if items[0].2 < cur_front {
                self.push_front_batch(items);
                return;
            }
        }
        if self.total_len + items.len() <= HOT_DIRECT_CAP
            && self.ram_head.is_empty()
            && self.disk_fifo.is_empty()
            && self.ram_tail.is_empty()
            && self.open_tail.is_none()
        {
            self.total_len += items.len();
            self.front_hot.extend(items);
            return;
        }
        self.total_len += items.len();
        for item in items {
            self.append_encoded(item);
        }
        self.flush_open_if_head_starved();
    }

    pub fn enqueue_pre_encoded(&mut self, level: u32, count: usize, bytes: Vec<u8>) {
        if count == 0 {
            recycle_slab_buf(bytes);
            return;
        }
        if let Some(cur_front) = self.front_level() {
            if level < cur_front {
                if self.front_hot.is_empty() {
                    let slab = EncodedSlab::raw(bytes, count, level);
                    self.budget.force_acquire_bytes(slab.mem_bytes());
                    self.ram_head.push_front(slab);
                    self.total_len += count;
                } else {
                    let decoded = decode_slab_records(&bytes, count, level, &self.side);
                    recycle_slab_buf(bytes);
                    self.push_front_batch(decoded);
                }
                return;
            }
        }
        self.total_len += count;
        self.open_tail_prev = None;
        if let Some(open) = self.open_tail.as_mut() {
            if open.level == level
                && open.count + count <= SLAB_MAX_COUNT
                && open.bytes.len() + bytes.len() <= SLAB_TARGET_BYTES
            {
                open.bytes.extend_from_slice(&bytes);
                open.raw_len = open.bytes.len();
                open.count += count;
                recycle_slab_buf(bytes);
                if open.bytes.len() >= SLAB_TARGET_BYTES || open.count >= SLAB_MAX_COUNT {
                    self.seal_open_tail();
                }
                self.flush_open_if_head_starved();
                return;
            }
        }
        self.seal_open_tail();
        self.open_tail = Some(EncodedSlab::raw(bytes, count, level));
        if self.open_tail.as_ref().is_some_and(|open| {
            open.bytes.len() >= SLAB_TARGET_BYTES || open.count >= SLAB_MAX_COUNT
        }) {
            self.seal_open_tail();
        }
        self.flush_open_if_head_starved();
    }

    pub fn push_front_batch(&mut self, items: Vec<RawQueueEntry>) {
        let count = items.len();
        for item in items.into_iter().rev() {
            self.front_hot.push_front(item);
        }
        self.total_len += count;
    }

    fn append_encoded(&mut self, item: RawQueueEntry) {
        let (loc, fp, level, state) = item;
        let should_seal = self.open_tail.as_ref().is_some_and(|open| {
            open.level != level
                || open.bytes.len() >= SLAB_TARGET_BYTES
                || open.count >= SLAB_MAX_COUNT
        });
        if should_seal {
            self.seal_open_tail();
        }
        let open = self.open_tail.get_or_insert_with(|| {
            EncodedSlab::raw(take_slab_buf(SLAB_TARGET_BYTES + 1024), 0, level)
        });
        encode_state_record_with_prev(
            &mut open.bytes,
            loc,
            fp,
            &state,
            self.open_tail_prev.as_deref(),
            &self.side,
        );
        self.open_tail_prev = Some(state);
        open.raw_len = open.bytes.len();
        open.count += 1;
        if open.bytes.len() >= SLAB_TARGET_BYTES || open.count >= SLAB_MAX_COUNT {
            self.seal_open_tail();
        }
    }

    fn flush_open_if_head_starved(&mut self) {
        if self.front_hot.is_empty()
            && self.ram_head.is_empty()
            && self.disk_fifo.is_empty()
            && self.ram_tail.is_empty()
            && self.open_tail.is_some()
        {
            self.seal_open_tail();
        }
    }

    fn push_tail_or_spill(&mut self, mut slab: EncodedSlab) {
        if self.budget.should_compress() {
            slab = self.spill.compress_slab(slab);
        }
        let mut need = slab.mem_bytes();
        if self.budget.try_acquire_bytes(need) {
            self.ram_tail.push_back(slab);
            return;
        }
        if !slab.is_compressed() {
            slab = self.spill.compress_slab(slab);
            need = slab.mem_bytes();
        }
        while !self.budget.try_acquire_bytes(need) {
            if let Some(oldest_tail) = self.ram_tail.pop_front() {
                match self.spill.write_slab(&oldest_tail) {
                    Ok(handle) => {
                        self.budget.release_bytes(oldest_tail.mem_bytes());
                        self.disk_fifo.push_back(handle);
                    }
                    Err(SpillError::DiskLimitExceeded) => {
                        self.ram_tail.push_front(oldest_tail);
                        self.budget.force_acquire_bytes(need);
                        self.ram_tail.push_back(slab);
                        return;
                    }
                }
            } else {
                match self.spill.write_slab(&slab) {
                    Ok(handle) => self.disk_fifo.push_back(handle),
                    Err(SpillError::DiskLimitExceeded) => {
                        self.budget.force_acquire_bytes(need);
                        self.ram_tail.push_back(slab);
                    }
                }
                return;
            }
        }
        self.ram_tail.push_back(slab);
    }

    fn seal_open_tail(&mut self) {
        self.open_tail_prev = None;
        let Some(slab) = self.open_tail.take() else {
            return;
        };
        if slab.count == 0 {
            return;
        }
        if self.disk_fifo.is_empty()
            && self.ram_tail.is_empty()
            && self.ram_head.len() < 2
            && self.budget.try_acquire_bytes(slab.mem_bytes())
        {
            self.ram_head.push_back(slab);
            return;
        }
        self.push_tail_or_spill(slab);
    }

    fn promote_disk_to_head(&mut self, force: bool) -> bool {
        let Some(&handle) = self.disk_fifo.front() else {
            return false;
        };
        let packed_mem = handle.disk_len as usize;
        if !self.budget.acquire_or_force(packed_mem, force) {
            return false;
        }
        let handle = self.disk_fifo.pop_front().expect("checked front");
        let slab = self.spill.read_slab_packed(handle);
        self.budget.reconcile_bytes(packed_mem, slab.mem_bytes());
        self.ram_head.push_back(slab);
        true
    }

    fn promote_tail_to_head(&mut self) -> bool {
        let Some(slab) = self.ram_tail.pop_front() else {
            return false;
        };
        self.ram_head.push_back(slab);
        true
    }

    fn ensure_head_ready(&mut self) {
        if !self.front_hot.is_empty() || !self.ram_head.is_empty() {
            return;
        }
        while self.ram_head.len() < 2 {
            let force = self.ram_head.is_empty();
            if self.promote_disk_to_head(force) {
                continue;
            }
            if !self.disk_fifo.is_empty() {
                break;
            }
            if self.promote_tail_to_head() {
                continue;
            }
            break;
        }
        if self.ram_head.is_empty() && self.open_tail.is_some() {
            self.seal_open_tail();
            if self.ram_head.is_empty() && !self.promote_disk_to_head(true) {
                let _ = self.promote_tail_to_head();
            }
        }
    }

    pub fn dequeue(&mut self) -> Option<RawQueueEntry> {
        if let Some(item) = self.front_hot.pop_front() {
            self.total_len -= 1;
            return Some(item);
        }
        self.ensure_head_ready();
        let slab = self.ram_head.pop_front()?;
        self.budget.release_bytes(slab.mem_bytes());
        let mut decoded = slab
            .with_raw_bytes(|raw| decode_slab_records(raw, slab.count, slab.level, &self.side))
            .into_iter();
        let first = decoded.next()?;
        self.front_hot.extend(decoded);
        self.total_len -= 1;
        Some(first)
    }

    pub fn pop_work(&mut self, max_direct: usize, max_lvl: u32) -> PoppedWork {
        if let Some(first) = self.front_hot.front() {
            if first.2 > max_lvl {
                return PoppedWork::Empty;
            }
            let target_lvl = first.2;
            let limit = max_direct.min(self.front_hot.len());
            let mut out = Vec::with_capacity(limit);
            while out.len() < limit {
                match self.front_hot.front() {
                    Some(item) if item.2 == target_lvl => {
                        out.push(self.front_hot.pop_front().expect("checked front"));
                    }
                    _ => break,
                }
            }
            self.total_len -= out.len();
            return PoppedWork::Direct(out);
        }
        self.ensure_head_ready();
        let Some(first_slab) = self.ram_head.front() else {
            return PoppedWork::Empty;
        };
        if first_slab.level > max_lvl {
            return PoppedWork::Empty;
        }
        let slab = self.ram_head.pop_front().expect("checked front");
        self.budget.release_bytes(slab.mem_bytes());
        self.total_len -= slab.count;
        PoppedWork::Slab(slab, Arc::clone(&self.side))
    }

    pub fn collect_locs(&self) -> Vec<usize> {
        let mut locs = Vec::with_capacity(self.total_len);
        for item in &self.front_hot {
            locs.push(item.0);
        }
        for slab in &self.ram_head {
            slab.with_raw_bytes(|raw| scan_slab_locs(raw, &mut locs));
        }
        for &handle in &self.disk_fifo {
            let slab = self.spill.peek_slab(handle);
            slab.with_raw_bytes(|raw| scan_slab_locs(raw, &mut locs));
        }
        for slab in &self.ram_tail {
            slab.with_raw_bytes(|raw| scan_slab_locs(raw, &mut locs));
        }
        if let Some(open) = &self.open_tail {
            scan_slab_locs(&open.bytes, &mut locs);
        }
        locs
    }

    pub fn take_all_entries(&mut self) -> VecDeque<RawQueueEntry> {
        let mut all = VecDeque::with_capacity(self.total_len);
        while let Some(item) = self.dequeue() {
            all.push_back(item);
        }
        all
    }

    pub fn absorb(&mut self, mut other: GenericSlabQueue<S>) {
        if other.is_empty() {
            return;
        }
        if self.is_empty() {
            *self = other;
            return;
        }
        while let Some(item) = other.front_hot.pop_front() {
            self.append_encoded(item);
            self.total_len += 1;
        }
        while let Some(slab) = other.ram_head.pop_front() {
            other.budget.release_bytes(slab.mem_bytes());
            self.absorb_slab(slab, &other.side);
        }
        while let Some(handle) = other.disk_fifo.pop_front() {
            let slab = other.spill.read_slab_packed(handle);
            self.absorb_slab(slab, &other.side);
        }
        while let Some(slab) = other.ram_tail.pop_front() {
            other.budget.release_bytes(slab.mem_bytes());
            self.absorb_slab(slab, &other.side);
        }
        if let Some(open) = other.open_tail.take() {
            self.absorb_slab(open, &other.side);
        }
    }

    fn absorb_slab(&mut self, slab: EncodedSlab, other_side: &Arc<SideTable>) {
        if Arc::ptr_eq(&self.side, other_side) {
            self.seal_open_tail();
            self.total_len += slab.count;
            if self.disk_fifo.is_empty()
                && self.ram_tail.is_empty()
                && self.ram_head.len() < 2
                && self.budget.try_acquire_bytes(slab.mem_bytes())
            {
                self.ram_head.push_back(slab);
                return;
            }
            self.push_tail_or_spill(slab);
        } else {
            let entries = slab
                .with_raw_bytes(|raw| decode_slab_records(raw, slab.count, slab.level, other_side));
            self.enqueue_batch(entries);
        }
    }
}

#[cfg(test)]
#[path = "slab_queue_tests.rs"]
mod tests;
