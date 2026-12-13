// obsidian-vault/01-Architecture/FRONTIER-STORE.md
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use super::schema_cache::{recycle_slab_buf, take_slab_buf};

pub const SLAB_TARGET_BYTES: usize = 32 * 1024;
pub const SLAB_MAX_COUNT: usize = 512;
const DEFAULT_RAM_BUDGET_MB: usize = 384;
const MAX_COMPRESS_THRESHOLD_BYTES: usize = 8 * 1024 * 1024;

#[derive(Debug)]
pub struct RamSlabBudget {
    limit_bytes: usize,
    compress_threshold_bytes: usize,
    live_bytes: AtomicUsize,
}

impl Default for RamSlabBudget {
    fn default() -> Self {
        Self::from_env()
    }
}

impl RamSlabBudget {
    pub fn new(limit_slabs: usize) -> Arc<RamSlabBudget> {
        let limit_bytes = limit_slabs.max(1).saturating_mul(SLAB_TARGET_BYTES);
        Arc::new(RamSlabBudget {
            limit_bytes,
            compress_threshold_bytes: (limit_bytes / 4).min(MAX_COMPRESS_THRESHOLD_BYTES),
            live_bytes: AtomicUsize::new(0),
        })
    }

    pub fn from_env() -> Self {
        let mb = std::env::var("TLARS_QUEUE_RAM_MB")
            .ok()
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(DEFAULT_RAM_BUDGET_MB)
            .max(4);
        let limit_bytes = (mb * 1024 * 1024).max(8 * SLAB_TARGET_BYTES);
        RamSlabBudget {
            limit_bytes,
            compress_threshold_bytes: (limit_bytes / 4).min(MAX_COMPRESS_THRESHOLD_BYTES),
            live_bytes: AtomicUsize::new(0),
        }
    }

    pub fn shared_from_env() -> Arc<RamSlabBudget> {
        Arc::new(Self::from_env())
    }

    #[inline]
    pub fn limit_slabs(&self) -> usize {
        self.limit_bytes / SLAB_TARGET_BYTES
    }

    #[inline]
    pub(super) fn should_compress(&self) -> bool {
        self.live_bytes.load(Ordering::Relaxed) >= self.compress_threshold_bytes
    }

    #[inline]
    pub(super) fn try_acquire_bytes(&self, bytes: usize) -> bool {
        let mut cur = self.live_bytes.load(Ordering::Relaxed);
        loop {
            if cur.saturating_add(bytes) > self.limit_bytes {
                return false;
            }
            match self.live_bytes.compare_exchange_weak(
                cur,
                cur + bytes,
                Ordering::Relaxed,
                Ordering::Relaxed,
            ) {
                Ok(_) => return true,
                Err(actual) => cur = actual,
            }
        }
    }

    #[inline]
    pub(super) fn force_acquire_bytes(&self, bytes: usize) {
        if bytes > 0 {
            self.live_bytes.fetch_add(bytes, Ordering::Relaxed);
        }
    }

    #[inline]
    pub(super) fn release_bytes(&self, bytes: usize) {
        if bytes > 0 {
            self.live_bytes.fetch_sub(bytes, Ordering::Relaxed);
        }
    }

    #[inline]
    pub(super) fn acquire_or_force(&self, bytes: usize, force: bool) -> bool {
        if bytes == 0 {
            return true;
        }
        if self.try_acquire_bytes(bytes) {
            return true;
        }
        if force {
            self.force_acquire_bytes(bytes);
            return true;
        }
        false
    }

    #[inline]
    pub(super) fn reconcile_bytes(&self, accounted: usize, actual: usize) {
        if actual > accounted {
            self.force_acquire_bytes(actual - accounted);
        } else if accounted > actual {
            self.release_bytes(accounted - actual);
        }
    }

    pub fn live_slabs(&self) -> usize {
        self.live_bytes
            .load(Ordering::Relaxed)
            .div_ceil(SLAB_TARGET_BYTES)
    }
}

pub type DecompressFn = fn(&[u8], usize, &mut Vec<u8>);

pub struct EncodedSlab {
    pub bytes: Vec<u8>,
    pub raw_len: usize,
    pub count: usize,
    pub level: u32,
    pub decompress: Option<DecompressFn>,
}

impl EncodedSlab {
    #[inline]
    pub fn raw(bytes: Vec<u8>, count: usize, level: u32) -> Self {
        let raw_len = bytes.len();
        Self {
            bytes,
            raw_len,
            count,
            level,
            decompress: None,
        }
    }

    #[inline]
    pub fn packed(
        bytes: Vec<u8>,
        raw_len: usize,
        count: usize,
        level: u32,
        decompress: DecompressFn,
    ) -> Self {
        Self {
            bytes,
            raw_len,
            count,
            level,
            decompress: Some(decompress),
        }
    }

    #[inline]
    pub fn is_compressed(&self) -> bool {
        self.decompress.is_some()
    }

    #[inline]
    pub fn mem_bytes(&self) -> usize {
        self.bytes.len()
    }

    #[inline]
    pub fn with_raw_bytes<R>(&self, f: impl FnOnce(&[u8]) -> R) -> R {
        if let Some(decompress) = self.decompress {
            let mut raw = take_slab_buf(self.raw_len);
            decompress(&self.bytes, self.raw_len, &mut raw);
            let out = f(&raw);
            recycle_slab_buf(raw);
            out
        } else {
            f(&self.bytes)
        }
    }
}

impl Drop for EncodedSlab {
    fn drop(&mut self) {
        if self.decompress.is_none() {
            let buf = std::mem::take(&mut self.bytes);
            recycle_slab_buf(buf);
        }
    }
}

impl std::fmt::Debug for EncodedSlab {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EncodedSlab")
            .field("byte_len", &self.bytes.len())
            .field("raw_len", &self.raw_len)
            .field("count", &self.count)
            .field("level", &self.level)
            .field("compressed", &self.is_compressed())
            .finish()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiskSlabHandle {
    pub segment_id: u64,
    pub offset: u64,
    pub disk_len: u32,
    pub raw_len: u32,
    pub count: usize,
    pub level: u32,
    pub compressed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpillError {
    DiskLimitExceeded,
}

pub trait BlockCompressor: Send + Sync {
    fn compress(&self, input: &[u8], out: &mut Vec<u8>) -> bool;
    fn decompress(&self, input: &[u8], raw_len: usize, out: &mut Vec<u8>);
    fn decompress_fn(&self) -> DecompressFn;
}

pub trait DiskMeter: Send + Sync {
    fn admit(&self, bytes: u64) -> bool;
    fn release(&self, bytes: u64);
}

pub trait SpillStore: std::fmt::Debug + Send {
    fn compress_slab(&self, slab: EncodedSlab) -> EncodedSlab {
        slab
    }
    fn write_slab(&mut self, slab: &EncodedSlab) -> Result<DiskSlabHandle, SpillError>;
    fn read_slab(&mut self, handle: DiskSlabHandle) -> EncodedSlab;
    fn read_slab_packed(&mut self, handle: DiskSlabHandle) -> EncodedSlab {
        self.read_slab(handle)
    }
    fn peek_slab(&self, handle: DiskSlabHandle) -> EncodedSlab;
    fn disk_bytes(&self) -> u64;
    fn active_segments(&self) -> usize;
}
