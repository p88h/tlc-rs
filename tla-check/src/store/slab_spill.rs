// obsidian-vault/01-Architecture/FRONTIER-STORE.md
use std::collections::VecDeque;
use std::fs::{File, OpenOptions};
#[cfg(not(unix))]
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
#[cfg(not(unix))]
use std::sync::Mutex;

use super::schema_cache::{recycle_slab_buf, take_slab_buf};
use super::spill_port::{
    BlockCompressor, DiskMeter, DiskSlabHandle, EncodedSlab, SpillError, SpillStore,
};

const SEGMENT_TARGET_BYTES: u64 = 32 * 1024 * 1024;

static SPILL_SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Default, Clone, Copy)]
pub struct ProcessDiskMeter;

impl DiskMeter for ProcessDiskMeter {
    #[inline]
    fn admit(&self, bytes: u64) -> bool {
        tla_msg::limits::state().admit_disk(bytes)
    }

    #[inline]
    fn release(&self, bytes: u64) {
        if bytes > 0 {
            tla_msg::limits::state().release_disk(bytes);
        }
    }
}

struct SpillSegment<M: DiskMeter> {
    id: u64,
    #[cfg(unix)]
    file: File,
    #[cfg(not(unix))]
    file: Mutex<File>,
    #[cfg(not(unix))]
    path: PathBuf,
    written_bytes: u64,
    live_slabs: usize,
    meter: Arc<M>,
}

impl<M: DiskMeter> Drop for SpillSegment<M> {
    fn drop(&mut self) {
        if self.written_bytes > 0 {
            self.meter.release(self.written_bytes);
            self.written_bytes = 0;
        }
        #[cfg(not(unix))]
        {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

#[cfg(unix)]
fn pwrite_all(file: &File, mut offset: u64, mut buf: &[u8]) -> std::io::Result<()> {
    use std::os::unix::fs::FileExt;
    while !buf.is_empty() {
        let written = file.write_at(buf, offset)?;
        if written == 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::WriteZero,
                "short pwrite on slab spill",
            ));
        }
        offset += written as u64;
        buf = &buf[written..];
    }
    Ok(())
}

#[cfg(unix)]
fn pread_all(file: &File, mut offset: u64, mut buf: &mut [u8]) -> std::io::Result<()> {
    use std::os::unix::fs::FileExt;
    while !buf.is_empty() {
        let n = file.read_at(buf, offset)?;
        if n == 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "short pread on slab spill",
            ));
        }
        offset += n as u64;
        buf = &mut buf[n..];
    }
    Ok(())
}

impl<M: DiskMeter> SpillSegment<M> {
    fn create(id: u64, meter: Arc<M>) -> SpillSegment<M> {
        let pid = std::process::id();
        let candidates = [std::env::temp_dir(), PathBuf::from("/tmp")];
        for dir in &candidates {
            let Ok(canon) = std::fs::canonicalize(dir) else {
                continue;
            };
            if !canon.is_dir() {
                continue;
            }
            for _ in 0..64 {
                let seq = SPILL_SEQ.fetch_add(1, Ordering::Relaxed);
                let name = format!("tlcrs-qseg-{pid}-{seq}.bin");
                let path = canon.join(&name);
                if path.parent() != Some(canon.as_path()) {
                    continue;
                }
                let mut opts = OpenOptions::new();
                opts.read(true).write(true).create_new(true);
                #[cfg(unix)]
                {
                    use std::os::unix::fs::OpenOptionsExt;
                    opts.mode(0o600);
                }
                if let Ok(file) = opts.open(&path) {
                    #[cfg(unix)]
                    {
                        let _ = std::fs::remove_file(&path);
                    }
                    return SpillSegment {
                        id,
                        #[cfg(unix)]
                        file,
                        #[cfg(not(unix))]
                        file: Mutex::new(file),
                        #[cfg(not(unix))]
                        path,
                        written_bytes: 0,
                        live_slabs: 0,
                        meter,
                    };
                }
            }
        }
        panic!("could not create temporary frontier spill segment");
    }

    fn write_at(&self, offset: u64, data: &[u8]) {
        #[cfg(unix)]
        {
            pwrite_all(&self.file, offset, data).expect("failed writing frontier slab to disk");
        }
        #[cfg(not(unix))]
        {
            let mut f = self.file.lock().unwrap_or_else(|e| e.into_inner());
            f.seek(SeekFrom::Start(offset))
                .and_then(|_| f.write_all(data))
                .expect("failed writing frontier slab to disk");
        }
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) {
        #[cfg(unix)]
        {
            pread_all(&self.file, offset, buf).expect("failed reading frontier slab from disk");
        }
        #[cfg(not(unix))]
        {
            let mut f = self.file.lock().unwrap_or_else(|e| e.into_inner());
            f.seek(SeekFrom::Start(offset))
                .and_then(|_| f.read_exact(buf))
                .expect("failed reading frontier slab from disk");
        }
    }

    fn reset(&mut self) -> u64 {
        let freed = self.written_bytes;
        if freed > 0 {
            #[cfg(unix)]
            {
                let _ = self.file.set_len(0);
            }
            #[cfg(not(unix))]
            {
                let f = self.file.lock().unwrap_or_else(|e| e.into_inner());
                let _ = f.set_len(0);
            }
            self.meter.release(freed);
            self.written_bytes = 0;
        }
        freed
    }
}

pub struct SegmentedSpillStore<C: BlockCompressor, M: DiskMeter> {
    segments: VecDeque<SpillSegment<M>>,
    next_segment_id: u64,
    segment_target_bytes: u64,
    total_disk_bytes: u64,
    compressor: C,
    meter: Arc<M>,
}

impl<C: BlockCompressor, M: DiskMeter> std::fmt::Debug for SegmentedSpillStore<C, M> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SegmentedSpillStore")
            .field("segments", &self.segments.len())
            .field("total_disk_bytes", &self.total_disk_bytes)
            .finish()
    }
}

impl<C: BlockCompressor, M: DiskMeter> SegmentedSpillStore<C, M> {
    pub fn new(compressor: C, meter: Arc<M>) -> Self {
        Self {
            segments: VecDeque::new(),
            next_segment_id: 1,
            segment_target_bytes: SEGMENT_TARGET_BYTES,
            total_disk_bytes: 0,
            compressor,
            meter,
        }
    }

    #[cfg(test)]
    pub(super) fn with_segment_target(
        compressor: C,
        meter: Arc<M>,
        segment_target_bytes: u64,
    ) -> Self {
        Self {
            segments: VecDeque::new(),
            next_segment_id: 1,
            segment_target_bytes: segment_target_bytes.max(1),
            total_disk_bytes: 0,
            compressor,
            meter,
        }
    }

    fn find_segment_idx(&self, segment_id: u64) -> Option<usize> {
        if self.segments.front().is_some_and(|s| s.id == segment_id) {
            return Some(0);
        }
        self.segments.iter().position(|s| s.id == segment_id)
    }

    fn read_from_segment(&self, seg: &SpillSegment<M>, handle: DiskSlabHandle) -> EncodedSlab {
        let disk_len = handle.disk_len as usize;
        let raw_len = handle.raw_len as usize;
        if handle.compressed {
            let mut comp = take_slab_buf(disk_len);
            comp.resize(disk_len, 0);
            seg.read_at(handle.offset, &mut comp);
            let mut raw = take_slab_buf(raw_len);
            self.compressor.decompress(&comp, raw_len, &mut raw);
            recycle_slab_buf(comp);
            EncodedSlab::raw(raw, handle.count, handle.level)
        } else {
            let mut raw = take_slab_buf(raw_len);
            raw.resize(raw_len, 0);
            seg.read_at(handle.offset, &mut raw);
            EncodedSlab::raw(raw, handle.count, handle.level)
        }
    }

    fn read_packed_from_segment(
        &self,
        seg: &SpillSegment<M>,
        handle: DiskSlabHandle,
    ) -> EncodedSlab {
        let disk_len = handle.disk_len as usize;
        let raw_len = handle.raw_len as usize;
        if handle.compressed {
            let mut comp = vec![0u8; disk_len];
            seg.read_at(handle.offset, &mut comp);
            EncodedSlab::packed(
                comp,
                raw_len,
                handle.count,
                handle.level,
                self.compressor.decompress_fn(),
            )
        } else {
            let mut raw = take_slab_buf(raw_len);
            raw.resize(raw_len, 0);
            seg.read_at(handle.offset, &mut raw);
            EncodedSlab::raw(raw, handle.count, handle.level)
        }
    }

    fn reclaim_drained(&mut self) {
        while self.segments.len() > 1 && self.segments.front().is_some_and(|s| s.live_slabs == 0) {
            let seg = self.segments.pop_front().expect("checked front");
            self.total_disk_bytes = self.total_disk_bytes.saturating_sub(seg.written_bytes);
            drop(seg);
        }
        if self.segments.len() == 1 && self.segments[0].live_slabs == 0 {
            let freed = self.segments[0].reset();
            self.total_disk_bytes = self.total_disk_bytes.saturating_sub(freed);
        }
    }
}

impl<C: BlockCompressor, M: DiskMeter> SpillStore for SegmentedSpillStore<C, M> {
    fn compress_slab(&self, mut slab: EncodedSlab) -> EncodedSlab {
        if slab.is_compressed() {
            return slab;
        }
        let raw_len = slab.bytes.len();
        let mut comp_buf = take_slab_buf(raw_len);
        if self.compressor.compress(&slab.bytes, &mut comp_buf) {
            let compact = comp_buf.to_vec();
            recycle_slab_buf(comp_buf);
            let raw_buf = std::mem::take(&mut slab.bytes);
            recycle_slab_buf(raw_buf);
            EncodedSlab::packed(
                compact,
                raw_len,
                slab.count,
                slab.level,
                self.compressor.decompress_fn(),
            )
        } else {
            recycle_slab_buf(comp_buf);
            slab
        }
    }

    fn write_slab(&mut self, slab: &EncodedSlab) -> Result<DiskSlabHandle, SpillError> {
        let raw_len = slab.raw_len;
        assert!(raw_len <= u32::MAX as usize, "slab size overflow");
        let mut comp_buf = Vec::new();
        let (compressed, payload): (bool, &[u8]) = if slab.is_compressed() {
            (true, &slab.bytes)
        } else {
            comp_buf = take_slab_buf(raw_len);
            if self.compressor.compress(&slab.bytes, &mut comp_buf) {
                (true, &comp_buf)
            } else {
                (false, &slab.bytes)
            }
        };
        let disk_len = payload.len() as u64;
        if !self.meter.admit(disk_len) {
            if comp_buf.capacity() > 0 {
                recycle_slab_buf(comp_buf);
            }
            return Err(SpillError::DiskLimitExceeded);
        }
        let need_new = self.segments.back().is_none_or(|seg| {
            seg.written_bytes > 0 && seg.written_bytes + disk_len > self.segment_target_bytes
        });
        if need_new {
            let id = self.next_segment_id;
            self.next_segment_id += 1;
            let seg = SpillSegment::create(id, Arc::clone(&self.meter));
            self.segments.push_back(seg);
        }
        let seg = self.segments.back_mut().expect("segment available");
        let offset = seg.written_bytes;
        seg.write_at(offset, payload);
        seg.written_bytes += disk_len;
        seg.live_slabs += 1;
        let segment_id = seg.id;
        self.total_disk_bytes += disk_len;
        if comp_buf.capacity() > 0 {
            recycle_slab_buf(comp_buf);
        }
        Ok(DiskSlabHandle {
            segment_id,
            offset,
            disk_len: disk_len as u32,
            raw_len: raw_len as u32,
            count: slab.count,
            level: slab.level,
            compressed,
        })
    }

    fn read_slab(&mut self, handle: DiskSlabHandle) -> EncodedSlab {
        let idx = self
            .find_segment_idx(handle.segment_id)
            .expect("missing spill segment");
        let slab = self.read_from_segment(&self.segments[idx], handle);
        self.segments[idx].live_slabs -= 1;
        self.reclaim_drained();
        slab
    }

    fn read_slab_packed(&mut self, handle: DiskSlabHandle) -> EncodedSlab {
        let idx = self
            .find_segment_idx(handle.segment_id)
            .expect("missing spill segment");
        let slab = self.read_packed_from_segment(&self.segments[idx], handle);
        self.segments[idx].live_slabs -= 1;
        self.reclaim_drained();
        slab
    }

    fn peek_slab(&self, handle: DiskSlabHandle) -> EncodedSlab {
        let idx = self
            .find_segment_idx(handle.segment_id)
            .expect("missing spill segment");
        self.read_from_segment(&self.segments[idx], handle)
    }

    #[inline]
    fn disk_bytes(&self) -> u64 {
        self.total_disk_bytes
    }

    #[inline]
    fn active_segments(&self) -> usize {
        self.segments.iter().filter(|s| s.live_slabs > 0).count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::lz4_block::Lz4BlockCodec;

    struct FakeMeter {
        limit: u64,
        used: AtomicU64,
    }

    impl FakeMeter {
        fn new(limit: u64) -> Arc<Self> {
            Arc::new(Self {
                limit,
                used: AtomicU64::new(0),
            })
        }

        fn used(&self) -> u64 {
            self.used.load(Ordering::Relaxed)
        }
    }

    impl DiskMeter for FakeMeter {
        fn admit(&self, bytes: u64) -> bool {
            let cur = self.used.load(Ordering::Relaxed);
            if cur + bytes > self.limit {
                return false;
            }
            self.used.fetch_add(bytes, Ordering::Relaxed);
            true
        }

        fn release(&self, bytes: u64) {
            let _ = self
                .used
                .try_update(Ordering::Relaxed, Ordering::Relaxed, |u| {
                    Some(u.saturating_sub(bytes))
                });
        }
    }

    #[test]
    fn segments_rotate_compress_reclaim_and_release_meter() {
        let meter = FakeMeter::new(10 * 1024 * 1024);
        let mut store =
            SegmentedSpillStore::with_segment_target(Lz4BlockCodec, Arc::clone(&meter), 4096);
        let mut handles = Vec::new();
        let payload = vec![0x5Au8; 6000];
        for i in 0..25u32 {
            let mut bytes = payload.clone();
            bytes.extend_from_slice(&i.to_le_bytes());
            let slab = EncodedSlab::raw(bytes, 10, i);
            let h = store.write_slab(&slab).expect("admit");
            assert!(h.compressed);
            assert!(h.disk_len < 200);
            handles.push(h);
        }
        assert!(store.disk_bytes() > 0);
        assert_eq!(meter.used(), store.disk_bytes());

        for (i, h) in handles.into_iter().enumerate() {
            let peeked = store.peek_slab(h);
            assert_eq!(peeked.bytes.len(), 6004);
            let read = store.read_slab(h);
            assert_eq!(read.level, i as u32);
            assert_eq!(&read.bytes[6000..], &(i as u32).to_le_bytes());
        }
        assert_eq!(store.disk_bytes(), 0);
        assert_eq!(store.active_segments(), 0);
        assert_eq!(meter.used(), 0);
    }

    #[test]
    fn rejects_write_when_disk_meter_limit_exceeded() {
        let meter = FakeMeter::new(100);
        let mut store =
            SegmentedSpillStore::with_segment_target(Lz4BlockCodec, Arc::clone(&meter), 4096);
        let mut noise = Vec::with_capacity(512);
        let mut x = 1u64;
        for _ in 0..512 {
            x = x.wrapping_mul(6364136223846793005).wrapping_add(1);
            noise.push((x >> 56) as u8);
        }
        let slab = EncodedSlab::raw(noise, 1, 1);
        assert_eq!(store.write_slab(&slab), Err(SpillError::DiskLimitExceeded));
        assert_eq!(store.disk_bytes(), 0);
        assert_eq!(meter.used(), 0);
    }
}
