use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_foundation::NSString;
use objc2_metal::{
    MTLBuffer, MTLCommandBuffer, MTLCommandEncoder, MTLCommandQueue, MTLComputeCommandEncoder,
    MTLComputePipelineState, MTLDevice, MTLLibrary, MTLResourceOptions, MTLSize,
};

use crate::error::{MetalError, MetalResult};
use crate::runtime::{level_timeout_ms, prelude, threadgroup_width, wait_level, Device};

const MIN_CAPACITY: usize = 1 << 16;
const MAX_CAPACITY: usize = 1 << 28;
const WORDS_PER_SLOT: usize = 3;

#[repr(C)]
#[derive(Clone, Copy)]
struct InsertArgs {
    n: u32,
    mask: u32,
}

pub struct VisitedTable {
    device: Device,
    queue: Retained<ProtocolObject<dyn MTLCommandQueue>>,
    pipeline: Retained<ProtocolObject<dyn MTLComputePipelineState>>,
    table: Retained<ProtocolObject<dyn MTLBuffer>>,
    capacity: usize,
    fps_buf: Option<(Retained<ProtocolObject<dyn MTLBuffer>>, usize)>,
    flags_buf: Option<(Retained<ProtocolObject<dyn MTLBuffer>>, usize)>,
    args_buf: Retained<ProtocolObject<dyn MTLBuffer>>,
    overflow: Retained<ProtocolObject<dyn MTLBuffer>>,
    zero_err: Retained<ProtocolObject<dyn MTLBuffer>>,
    len: u64,
}

impl VisitedTable {
    pub fn new(capacity_hint: usize) -> MetalResult<VisitedTable> {
        let device = Device::system()?;
        let queue = device.queue()?;
        Self::with_device(device, queue, capacity_hint)
    }

    pub(crate) fn with_device(
        device: Device,
        queue: Retained<ProtocolObject<dyn MTLCommandQueue>>,
        capacity_hint: usize,
    ) -> MetalResult<VisitedTable> {
        let capacity = capacity_hint
            .checked_next_power_of_two()
            .unwrap_or(MIN_CAPACITY)
            .clamp(MIN_CAPACITY, MAX_CAPACITY);
        let mut source = String::from(prelude());
        source.push_str(INSERT_SOURCE);
        let library = device.compile(&source)?;
        let name = NSString::from_str("insert_fps");
        let function = library
            .newFunctionWithName(&name)
            .ok_or_else(|| MetalError::Compile("the insert_fps kernel is missing".into()))?;
        let pipeline = device
            .raw()
            .newComputePipelineStateWithFunction_error(&function)
            .map_err(|error| MetalError::Compile(error.localizedDescription().to_string()))?;
        let table = buffer_u32(&device, capacity * WORDS_PER_SLOT)?;
        write_zeros_u32(&table, capacity * WORDS_PER_SLOT);
        let args_buf = buffer_u32(&device, 4)?;
        let overflow = buffer_u32(&device, 4)?;
        write_u32s(&overflow, &[0u32, 0u32]);
        let zero_err = buffer_u32(&device, 4)?;
        write_u32s(&zero_err, &[0u32]);
        Ok(VisitedTable {
            device,
            queue,
            pipeline,
            table,
            capacity,
            fps_buf: None,
            flags_buf: None,
            args_buf,
            overflow,
            zero_err,
            len: 0,
        })
    }

    pub fn len(&self) -> u64 {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn capacity(&self) -> usize {
        self.capacity
    }

    pub fn insert_batch(
        &mut self,
        fingerprints: &[u64],
        is_new: &mut Vec<bool>,
    ) -> MetalResult<()> {
        self.device.check_alive()?;
        is_new.clear();
        if fingerprints.is_empty() {
            return Ok(());
        }
        if self.len as usize + fingerprints.len() > self.capacity * 7 / 10 {
            self.grow(fingerprints.len())?;
        }
        self.ensure_io(fingerprints.len())?;
        let fps_buf = self.fps_buf.as_ref().expect("fps buf").0.clone();
        write_words(&fps_buf, fingerprints);
        self.insert_device(&fps_buf, fingerprints.len(), is_new, None)
    }

    pub(crate) fn insert_device(
        &mut self,
        fps: &ProtocolObject<dyn MTLBuffer>,
        n: usize,
        is_new: &mut Vec<bool>,
        out_fps: Option<&mut Vec<u64>>,
    ) -> MetalResult<()> {
        self.device.check_alive()?;
        is_new.clear();
        if n == 0 {
            if let Some(out) = out_fps {
                out.clear();
            }
            return Ok(());
        }
        let flags_buf = self.prepare_encode(n)?;
        let command = self
            .queue
            .commandBuffer()
            .ok_or_else(|| MetalError::Device("Metal refused a command buffer".into()))?;
        self.encode_device(&command, fps, &flags_buf, n, None)?;
        command.commit();
        wait_level(&self.device, &command, level_timeout_ms())?;
        if (read_u32_at(&self.overflow, 0) & 1) != 0 {
            return Err(MetalError::Device(
                "the Metal visited table overflowed during insert".into(),
            ));
        }
        let physical = u64::from(read_u32_at(&self.overflow, 1));
        let fp_slice =
            unsafe { std::slice::from_raw_parts(fps.contents().as_ptr() as *const u64, n) };
        let flag_slice =
            unsafe { std::slice::from_raw_parts(flags_buf.contents().as_ptr() as *const u32, n) };
        let mut seen = std::collections::HashSet::new();
        is_new.reserve(n);
        for index in 0..n {
            let fresh = flag_slice[index] != 0 && seen.insert(fp_slice[index]);
            is_new.push(fresh);
        }
        self.len += physical;
        if let Some(out) = out_fps {
            out.clear();
            out.extend_from_slice(fp_slice);
        }
        Ok(())
    }

    pub(crate) fn prepare_encode(
        &mut self,
        n: usize,
    ) -> MetalResult<Retained<ProtocolObject<dyn MTLBuffer>>> {
        self.device.check_alive()?;
        if self.len as usize + n > self.capacity * 7 / 10 {
            self.grow(n)?;
        }
        self.ensure_io(n)?;
        let (flags_buf, _) = self.flags_buf.as_ref().expect("flags buf");
        write_zeros_u32(flags_buf, n);
        write_u32s(&self.overflow, &[0u32, 0u32]);
        let args = InsertArgs {
            n: u32::try_from(n)
                .map_err(|_| MetalError::Device("too many fingerprints for Metal".into()))?,
            mask: u32::try_from(self.capacity - 1)
                .map_err(|_| MetalError::Device("visited table capacity overflow".into()))?,
        };
        write_u32s(&self.args_buf, &[args.n, args.mask]);
        Ok(flags_buf.clone())
    }

    pub(crate) fn encode_device(
        &self,
        command: &ProtocolObject<dyn MTLCommandBuffer>,
        fps: &ProtocolObject<dyn MTLBuffer>,
        flags_buf: &ProtocolObject<dyn MTLBuffer>,
        n: usize,
        fp_errors: Option<&ProtocolObject<dyn MTLBuffer>>,
    ) -> MetalResult<()> {
        if n == 0 {
            return Ok(());
        }
        let err_buf = fp_errors.unwrap_or(&self.zero_err);
        let encoder = command
            .computeCommandEncoder()
            .ok_or_else(|| MetalError::Device("Metal refused a compute encoder".into()))?;
        encoder.setComputePipelineState(&self.pipeline);
        unsafe {
            encoder.setBuffer_offset_atIndex(Some(fps), 0, 0);
            encoder.setBuffer_offset_atIndex(Some(&self.table), 0, 1);
            encoder.setBuffer_offset_atIndex(Some(flags_buf), 0, 2);
            encoder.setBuffer_offset_atIndex(Some(&self.overflow), 0, 3);
            encoder.setBuffer_offset_atIndex(Some(&self.args_buf), 0, 4);
            encoder.setBuffer_offset_atIndex(Some(err_buf), 0, 5);
        }
        let tg = threadgroup_width(&self.pipeline, n);
        encoder.dispatchThreads_threadsPerThreadgroup(
            MTLSize {
                width: n,
                height: 1,
                depth: 1,
            },
            MTLSize {
                width: tg,
                height: 1,
                depth: 1,
            },
        );
        encoder.endEncoding();
        Ok(())
    }

    pub(crate) fn check_status(&self) -> MetalResult<(bool, u64)> {
        self.device.check_alive()?;
        let status = read_u32_at(&self.overflow, 0);
        if (status & 1) != 0 {
            return Err(MetalError::Device(
                "the Metal visited table overflowed during insert".into(),
            ));
        }
        Ok(((status & 2) != 0, u64::from(read_u32_at(&self.overflow, 1))))
    }

    pub(crate) fn add_len(&mut self, added: u64) {
        self.len += added;
    }

    fn grow(&mut self, extra: usize) -> MetalResult<()> {
        self.device.check_alive()?;
        let needed = (self.len as usize + extra)
            .saturating_mul(2)
            .max(MIN_CAPACITY);
        let new_cap = self
            .capacity
            .saturating_mul(2)
            .max(needed.checked_next_power_of_two().unwrap_or(MAX_CAPACITY))
            .max(MIN_CAPACITY);
        if new_cap > MAX_CAPACITY {
            return Err(MetalError::Device(
                "the Metal visited table reached maximum capacity".into(),
            ));
        }
        let table = buffer_u32(&self.device, new_cap * WORDS_PER_SLOT)?;
        write_zeros_u32(&table, new_cap * WORDS_PER_SLOT);
        let old = unsafe {
            std::slice::from_raw_parts(
                self.table.contents().as_ptr() as *const u32,
                self.capacity * WORDS_PER_SLOT,
            )
        };
        let new_slice = unsafe {
            std::slice::from_raw_parts_mut(
                table.contents().as_ptr() as *mut u32,
                new_cap * WORDS_PER_SLOT,
            )
        };
        let mask = new_cap - 1;
        let mut len = 0u64;
        for index in 0..self.capacity {
            let base = index * WORDS_PER_SLOT;
            if old[base + 2] == 0 {
                continue;
            }
            let lo = old[base];
            let hi = old[base + 1];
            let fp = (u64::from(hi) << 32) | u64::from(lo);
            let mut at = (fp as usize) & mask;
            loop {
                let slot = at * WORDS_PER_SLOT;
                let stamp = new_slice[slot + 2];
                if stamp == 0 {
                    new_slice[slot] = lo;
                    new_slice[slot + 1] = hi;
                    new_slice[slot + 2] = 2;
                    len += 1;
                    break;
                }
                if new_slice[slot] == lo && new_slice[slot + 1] == hi {
                    break;
                }
                at = (at + 1) & mask;
            }
        }
        self.table = table;
        self.capacity = new_cap;
        self.len = len;
        Ok(())
    }

    fn ensure_io(&mut self, n: usize) -> MetalResult<()> {
        let need_fps = self
            .fps_buf
            .as_ref()
            .map(|(_, cap)| *cap < n)
            .unwrap_or(true);
        if need_fps {
            self.fps_buf = Some((buffer_words_u64(&self.device, n)?, n));
        }
        let need_flags = self
            .flags_buf
            .as_ref()
            .map(|(_, cap)| *cap < n)
            .unwrap_or(true);
        if need_flags {
            self.flags_buf = Some((buffer_u32(&self.device, n)?, n));
        }
        Ok(())
    }
}

fn buffer_u32(
    device: &Device,
    words: usize,
) -> MetalResult<Retained<ProtocolObject<dyn MTLBuffer>>> {
    let bytes = words.max(1).saturating_mul(4).max(16);
    device
        .raw()
        .newBufferWithLength_options(bytes, MTLResourceOptions::StorageModeShared)
        .ok_or_else(|| MetalError::Device("Metal refused a shared buffer".into()))
}

fn buffer_words_u64(
    device: &Device,
    words: usize,
) -> MetalResult<Retained<ProtocolObject<dyn MTLBuffer>>> {
    let bytes = words.max(1).saturating_mul(8).max(16);
    device
        .raw()
        .newBufferWithLength_options(bytes, MTLResourceOptions::StorageModeShared)
        .ok_or_else(|| MetalError::Device("Metal refused a shared buffer".into()))
}

fn write_u32s(buffer: &ProtocolObject<dyn MTLBuffer>, words: &[u32]) {
    let ptr = buffer.contents().as_ptr() as *mut u32;
    unsafe {
        std::ptr::copy_nonoverlapping(words.as_ptr(), ptr, words.len());
    }
}

fn write_zeros_u32(buffer: &ProtocolObject<dyn MTLBuffer>, words: usize) {
    let ptr = buffer.contents().as_ptr() as *mut u32;
    unsafe {
        std::ptr::write_bytes(ptr, 0, words);
    }
}

fn write_words(buffer: &ProtocolObject<dyn MTLBuffer>, words: &[u64]) {
    let ptr = buffer.contents().as_ptr() as *mut u64;
    unsafe {
        std::ptr::copy_nonoverlapping(words.as_ptr(), ptr, words.len());
    }
}

fn read_u32_at(buffer: &ProtocolObject<dyn MTLBuffer>, index: usize) -> u32 {
    let ptr = buffer.contents().as_ptr() as *const u32;
    unsafe { *ptr.add(index) }
}

const INSERT_SOURCE: &str = r#"
struct InsertArgs {
    uint n;
    uint mask;
};

kernel void insert_fps(
    device const ulong* fps [[buffer(0)]],
    device atomic_uint* table [[buffer(1)]],
    device uint* flags [[buffer(2)]],
    device atomic_uint* overflow [[buffer(3)]],
    constant InsertArgs& args [[buffer(4)]],
    device const uint* fp_errors [[buffer(5)]],
    uint gid [[thread_position_in_grid]]
) {
    if (gid >= args.n || fp_errors[0] != 0u) return;
    ulong key = fps[gid];
    uint klo = (uint)(key & 0xfffffffful);
    uint khi = (uint)(key >> 32);
    uint slot = (uint)(key & (ulong)args.mask);
    uint cap = args.mask + 1u;
    for (uint i = 0u; i < cap; i++) {
        uint at = (slot + i) & args.mask;
        ulong base = (ulong)at * 3ul;
        uint stamp = atomic_load_explicit(&table[base + 2ul], memory_order_relaxed);
        while (stamp == 0u) {
            uint expected = 0u;
            bool won = atomic_compare_exchange_weak_explicit(
                &table[base + 2ul], &expected, 1u, memory_order_relaxed, memory_order_relaxed);
            if (won) {
                atomic_store_explicit(&table[base], klo, memory_order_relaxed);
                atomic_store_explicit(&table[base + 1ul], khi, memory_order_relaxed);
                atomic_thread_fence(mem_flags::mem_device, memory_order_seq_cst, thread_scope_device);
                atomic_store_explicit(&table[base + 2ul], 2u, memory_order_relaxed);
                atomic_fetch_add_explicit(&overflow[1], 1u, memory_order_relaxed);
                flags[gid] = 1u;
                return;
            }
            stamp = expected;
        }
        uint spins = 0u;
        while (stamp == 1u && spins < 1024u) {
            stamp = atomic_load_explicit(&table[base + 2ul], memory_order_relaxed);
            spins += 1u;
        }
        if (stamp == 2u) {
            atomic_thread_fence(mem_flags::mem_device, memory_order_seq_cst, thread_scope_device);
            uint glo = atomic_load_explicit(&table[base], memory_order_relaxed);
            uint ghi = atomic_load_explicit(&table[base + 1ul], memory_order_relaxed);
            if (glo == klo && ghi == khi) {
                flags[gid] = 0u;
                return;
            }
        } else if (stamp == 1u) {
            atomic_fetch_or_explicit(&overflow[0], 2u, memory_order_relaxed);
        }
    }
    atomic_fetch_or_explicit(&overflow[0], 1u, memory_order_relaxed);
    flags[gid] = 0u;
}
"#;
