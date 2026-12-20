use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_foundation::NSString;
use objc2_metal::{
    MTLBuffer, MTLCommandBuffer, MTLCommandEncoder, MTLCommandQueue, MTLComputeCommandEncoder,
    MTLComputePipelineState, MTLDevice, MTLLibrary, MTLResourceOptions, MTLSize,
};
use tla_flat::{Compiled, Program};

use crate::emit::emit_program;
use crate::error::{MetalError, MetalResult};
use crate::runtime::{level_timeout_ms, prelude, threadgroup_width, wait_level, Device};

const MAX_SLOTS: u32 = 128;
const MAX_SCRATCH: u32 = 512;
const MAX_REGS: u32 = 16384;

#[repr(C)]
#[derive(Clone, Copy)]
struct ExpandArgs {
    n: u32,
    slots: u32,
    out_cap: u32,
    scratch: u32,
}

pub struct Level {
    pub successors: Vec<u64>,
    pub parents: Vec<u32>,
}

pub struct DeviceLevel {
    pub count: usize,
    pub parent_n: usize,
    pub next: Retained<ProtocolObject<dyn MTLBuffer>>,
    pub parents: Retained<ProtocolObject<dyn MTLBuffer>>,
    pub parent_counts: Retained<ProtocolObject<dyn MTLBuffer>>,
}

pub struct CompactTarget<'a> {
    pub out: &'a mut Vec<u64>,
    pub parents: &'a mut Vec<u32>,
    pub fingerprints: &'a mut Vec<u64>,
    pub parent_counts: &'a mut Vec<u32>,
}

struct Scratch {
    states: Retained<ProtocolObject<dyn MTLBuffer>>,
    states_words: usize,
    next: Retained<ProtocolObject<dyn MTLBuffer>>,
    next_words: usize,
    parents: Retained<ProtocolObject<dyn MTLBuffer>>,
    parents_cap: usize,
    parent_counts: Retained<ProtocolObject<dyn MTLBuffer>>,
    parent_counts_cap: usize,
    counts: Retained<ProtocolObject<dyn MTLBuffer>>,
    errors: Retained<ProtocolObject<dyn MTLBuffer>>,
    args: Retained<ProtocolObject<dyn MTLBuffer>>,
}

pub struct ExpandKernel {
    device: Device,
    queue: Retained<ProtocolObject<dyn MTLCommandQueue>>,
    slots: u32,
    scratch: u32,
    pipeline: Retained<ProtocolObject<dyn MTLComputePipelineState>>,
    buffers: Option<Scratch>,
}

impl ExpandKernel {
    pub fn new(compiled: &Compiled) -> MetalResult<ExpandKernel> {
        let device = Device::system()?;
        let queue = device.queue()?;
        Self::with_device(device, queue, compiled)
    }

    pub(crate) fn with_device(
        device: Device,
        queue: Retained<ProtocolObject<dyn MTLCommandQueue>>,
        compiled: &Compiled,
    ) -> MetalResult<ExpandKernel> {
        if compiled.next.state_slots == 0 {
            return Err(MetalError::Unsupported(
                "Metal requires at least one state slot".into(),
            ));
        }
        if compiled.next.state_slots > MAX_SLOTS
            || compiled.next.scratch_slots > MAX_SCRATCH
            || compiled.next.regs > MAX_REGS
        {
            return Err(MetalError::Emit(format!(
                "the Metal expand kernel caps state at {MAX_SLOTS} slots, scratch at {MAX_SCRATCH}, and regs at {MAX_REGS}"
            )));
        }
        let source = expand_source(&compiled.next)?;
        let library = device.compile(&source)?;
        let name = NSString::from_str("expand_level");
        let function = library
            .newFunctionWithName(&name)
            .ok_or_else(|| MetalError::Compile("the expand_level kernel is missing".into()))?;
        let pipeline = device
            .raw()
            .newComputePipelineStateWithFunction_error(&function)
            .map_err(|error| MetalError::Compile(error.localizedDescription().to_string()))?;
        Ok(ExpandKernel {
            device,
            queue,
            slots: compiled.next.state_slots,
            scratch: compiled.next.scratch_slots,
            pipeline,
            buffers: None,
        })
    }

    pub fn slots(&self) -> usize {
        self.slots as usize
    }

    pub fn expand(&mut self, states: &[u64], out_cap: usize) -> MetalResult<Level> {
        let level = self.expand_device(states, out_cap)?;
        if level.count == 0 {
            return Ok(Level {
                successors: Vec::new(),
                parents: Vec::new(),
            });
        }
        Ok(Level {
            successors: read_words(&level.next, level.count * self.slots as usize),
            parents: read_u32s(&level.parents, level.count),
        })
    }

    pub(crate) fn expand_device(
        &mut self,
        states: &[u64],
        out_cap: usize,
    ) -> MetalResult<DeviceLevel> {
        self.device.check_alive()?;
        if !states.len().is_multiple_of(self.slots as usize) {
            return Err(MetalError::Device(
                "the state buffer length is not a multiple of the slot count".into(),
            ));
        }
        let n = u32::try_from(states.len() / self.slots as usize)
            .map_err(|_| MetalError::Device("too many frontier states for Metal".into()))?;
        if n == 0 {
            let empty = self.buffer_bytes(16)?;
            return Ok(DeviceLevel {
                count: 0,
                parent_n: 0,
                next: empty.clone(),
                parents: empty.clone(),
                parent_counts: empty,
            });
        }
        let out_cap = u32::try_from(out_cap.max(1))
            .map_err(|_| MetalError::Device("the successor capacity exceeds u32".into()))?;
        let next_words = (out_cap as usize)
            .checked_mul(self.slots as usize)
            .ok_or_else(|| MetalError::Device("the successor buffer is too large".into()))?;
        self.ensure_buffers(states.len(), next_words, out_cap as usize, n as usize)?;
        let buffers = self.buffers.as_ref().expect("buffers after ensure");
        write_words(&buffers.states, states);
        write_u32s(&buffers.counts, &[0u32]);
        write_u32s(&buffers.errors, &[0u32]);
        let args = ExpandArgs {
            n,
            slots: self.slots,
            out_cap,
            scratch: self.scratch,
        };
        let mut args_u32 = [0u32; 4];
        unsafe {
            std::ptr::copy_nonoverlapping(
                (&args as *const ExpandArgs) as *const u32,
                args_u32.as_mut_ptr(),
                4,
            );
        }
        write_u32s(&buffers.args, &args_u32);
        let command = self
            .queue
            .commandBuffer()
            .ok_or_else(|| MetalError::Device("Metal refused a command buffer".into()))?;
        let encoder = command
            .computeCommandEncoder()
            .ok_or_else(|| MetalError::Device("Metal refused a compute encoder".into()))?;
        encoder.setComputePipelineState(&self.pipeline);
        unsafe {
            encoder.setBuffer_offset_atIndex(Some(&buffers.states), 0, 0);
            encoder.setBuffer_offset_atIndex(Some(&buffers.next), 0, 1);
            encoder.setBuffer_offset_atIndex(Some(&buffers.parents), 0, 2);
            encoder.setBuffer_offset_atIndex(Some(&buffers.counts), 0, 3);
            encoder.setBuffer_offset_atIndex(Some(&buffers.errors), 0, 4);
            encoder.setBuffer_offset_atIndex(Some(&buffers.args), 0, 5);
            encoder.setBuffer_offset_atIndex(Some(&buffers.parent_counts), 0, 6);
        }
        let tg = threadgroup_width(&self.pipeline, n as usize);
        encoder.dispatchThreads_threadsPerThreadgroup(
            MTLSize {
                width: n as usize,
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
        command.commit();
        wait_level(&self.device, &command, level_timeout_ms())?;
        let error_bits = read_u32_at(&buffers.errors, 0);
        if (error_bits & 2) != 0 {
            return Err(MetalError::Overflow);
        }
        if error_bits != 0 {
            return Err(MetalError::Device(format!(
                "the expand kernel stopped with error bits {error_bits}"
            )));
        }
        let written = read_u32_at(&buffers.counts, 0) as usize;
        if written > out_cap as usize {
            return Err(MetalError::Overflow);
        }
        Ok(DeviceLevel {
            count: written,
            parent_n: n as usize,
            next: buffers.next.clone(),
            parents: buffers.parents.clone(),
            parent_counts: buffers.parent_counts.clone(),
        })
    }

    pub(crate) fn compact_new(
        &self,
        level: &DeviceLevel,
        flags_buf: &ProtocolObject<dyn MTLBuffer>,
        fps_buf: &ProtocolObject<dyn MTLBuffer>,
        dedup: bool,
        target: CompactTarget<'_>,
    ) -> MetalResult<usize> {
        self.device.check_alive()?;
        target.parent_counts.clear();
        if level.parent_n > 0 {
            let counts_ptr = level.parent_counts.contents().as_ptr() as *const u32;
            let counts_slice = unsafe { std::slice::from_raw_parts(counts_ptr, level.parent_n) };
            target.parent_counts.extend_from_slice(counts_slice);
        }
        target.out.clear();
        target.parents.clear();
        target.fingerprints.clear();
        if level.count == 0 {
            return Ok(0);
        }
        let flags_ptr = flags_buf.contents().as_ptr() as *const u32;
        let fps_ptr = fps_buf.contents().as_ptr() as *const u64;
        let next_ptr = level.next.contents().as_ptr() as *const u64;
        let parent_ptr = level.parents.contents().as_ptr() as *const u32;
        let slots = self.slots as usize;
        let mut seen = dedup.then(std::collections::HashSet::new);
        let mut kept = 0usize;
        for index in 0..level.count {
            let flag = unsafe { *flags_ptr.add(index) };
            if flag == 0 {
                continue;
            }
            let fp = unsafe { *fps_ptr.add(index) };
            if let Some(ref mut set) = seen {
                if !set.insert(fp) {
                    continue;
                }
            }
            unsafe {
                let row = std::slice::from_raw_parts(next_ptr.add(index * slots), slots);
                target.out.extend_from_slice(row);
                target.parents.push(*parent_ptr.add(index));
            }
            target.fingerprints.push(fp);
            kept += 1;
        }
        Ok(kept)
    }

    fn ensure_buffers(
        &mut self,
        states_words: usize,
        next_words: usize,
        parents_cap: usize,
        parent_counts_cap: usize,
    ) -> MetalResult<()> {
        let need_new = match &self.buffers {
            None => true,
            Some(buffers) => {
                buffers.states_words < states_words
                    || buffers.next_words < next_words
                    || buffers.parents_cap < parents_cap
                    || buffers.parent_counts_cap < parent_counts_cap
            }
        };
        if !need_new {
            return Ok(());
        }
        let states = self.buffer_bytes(states_words.max(1) * 8)?;
        let next = self.buffer_bytes(next_words.max(1) * 8)?;
        let parents = self.buffer_bytes(parents_cap.max(1) * 4)?;
        let parent_counts = self.buffer_bytes(parent_counts_cap.max(1) * 4)?;
        let counts = self.buffer_bytes(16)?;
        let errors = self.buffer_bytes(16)?;
        let args = self.buffer_bytes(16)?;
        self.buffers = Some(Scratch {
            states,
            states_words: states_words.max(1),
            next,
            next_words: next_words.max(1),
            parents,
            parents_cap: parents_cap.max(1),
            parent_counts,
            parent_counts_cap: parent_counts_cap.max(1),
            counts,
            errors,
            args,
        });
        Ok(())
    }

    fn buffer_bytes(&self, bytes: usize) -> MetalResult<Retained<ProtocolObject<dyn MTLBuffer>>> {
        self.device
            .raw()
            .newBufferWithLength_options(bytes.max(16), MTLResourceOptions::StorageModeShared)
            .ok_or_else(|| MetalError::Device("Metal refused a shared buffer".into()))
    }
}

fn expand_source(next: &Program) -> MetalResult<String> {
    let mut source = String::from(prelude());
    source.push('\n');
    source.push_str(&emit_program("next", next)?);
    source.push_str(
        r#"
struct ExpandArgs {
    uint n;
    uint slots;
    uint out_cap;
    uint scratch;
};

kernel void expand_level(
    device const ulong* states [[buffer(0)]],
    device ulong* next [[buffer(1)]],
    device uint* parents [[buffer(2)]],
    device atomic_uint* counts [[buffer(3)]],
    device atomic_uint* errors [[buffer(4)]],
    constant ExpandArgs& args [[buffer(5)]],
    device uint* parent_counts [[buffer(6)]],
    uint gid [[thread_position_in_grid]]
) {
    if (gid >= args.n) return;
    thread ulong state_local[next_STATE > 0u ? next_STATE : 1u];
    thread ulong next_local[next_STATE > 0u ? next_STATE : 1u];
    thread ulong scratch_local[next_SCRATCH > 0u ? next_SCRATCH : 1u];
    for (uint i = 0; i < args.slots; i++) {
        state_local[i] = states[(ulong)gid * (ulong)args.slots + (ulong)i];
        next_local[i] = state_local[i];
    }
    for (uint i = 0; i < args.scratch; i++) scratch_local[i] = 0ul;
    uint emitted = 0;
    ulong status = next_run(state_local, next_local, scratch_local, next, parents, counts, gid, &emitted, args.out_cap);
    if ((status & 0x40000000ul) != 0ul) {
        atomic_fetch_or_explicit(errors, 2u, memory_order_relaxed);
        return;
    }
    if ((status & 0x80000000ul) != 0ul) {
        atomic_fetch_or_explicit(errors, 1u, memory_order_relaxed);
        return;
    }
    parent_counts[gid] = emitted;
}
"#,
    );
    Ok(source)
}

fn write_words(buffer: &ProtocolObject<dyn MTLBuffer>, words: &[u64]) {
    let ptr = buffer.contents().as_ptr() as *mut u64;
    unsafe {
        std::ptr::copy_nonoverlapping(words.as_ptr(), ptr, words.len());
    }
}

fn write_u32s(buffer: &ProtocolObject<dyn MTLBuffer>, words: &[u32]) {
    let ptr = buffer.contents().as_ptr() as *mut u32;
    unsafe {
        std::ptr::copy_nonoverlapping(words.as_ptr(), ptr, words.len());
    }
}

fn read_words(buffer: &ProtocolObject<dyn MTLBuffer>, count: usize) -> Vec<u64> {
    let ptr = buffer.contents().as_ptr() as *const u64;
    unsafe { std::slice::from_raw_parts(ptr, count).to_vec() }
}

fn read_u32s(buffer: &ProtocolObject<dyn MTLBuffer>, count: usize) -> Vec<u32> {
    let ptr = buffer.contents().as_ptr() as *const u32;
    unsafe { std::slice::from_raw_parts(ptr, count).to_vec() }
}

fn read_u32_at(buffer: &ProtocolObject<dyn MTLBuffer>, index: usize) -> u32 {
    let ptr = buffer.contents().as_ptr() as *const u32;
    unsafe { *ptr.add(index) }
}
