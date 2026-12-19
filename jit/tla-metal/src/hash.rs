use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_foundation::NSString;
use objc2_metal::{
    MTLBuffer, MTLCommandBuffer, MTLCommandEncoder, MTLCommandQueue, MTLComputeCommandEncoder,
    MTLComputePipelineState, MTLDevice, MTLLibrary, MTLResourceOptions, MTLSize,
};
use tla_value::Fp64;

use crate::error::{MetalError, MetalResult};
use crate::runtime::{level_timeout_ms, prelude, threadgroup_width, wait_level, Device};

#[repr(C)]
#[derive(Clone, Copy)]
struct HashArgs {
    n: u32,
    seed: u32,
    _pad0: u32,
    _pad1: u32,
    irred: u64,
}

pub struct HashKernel {
    device: Device,
    queue: Retained<ProtocolObject<dyn MTLCommandQueue>>,
    pipeline: Retained<ProtocolObject<dyn MTLComputePipelineState>>,
    tables: Retained<ProtocolObject<dyn MTLBuffer>>,
    bytes_buf: Option<(Retained<ProtocolObject<dyn MTLBuffer>>, usize)>,
    offsets_buf: Option<(Retained<ProtocolObject<dyn MTLBuffer>>, usize)>,
    out_buf: Option<(Retained<ProtocolObject<dyn MTLBuffer>>, usize)>,
    args_buf: Retained<ProtocolObject<dyn MTLBuffer>>,
    irred: u64,
}

impl HashKernel {
    pub fn new(fp64: &Fp64) -> MetalResult<HashKernel> {
        let device = Device::system()?;
        let queue = device.queue()?;
        Self::with_device(device, queue, fp64)
    }

    pub(crate) fn with_device(
        device: Device,
        queue: Retained<ProtocolObject<dyn MTLCommandQueue>>,
        fp64: &Fp64,
    ) -> MetalResult<HashKernel> {
        let mut source = String::from(prelude());
        source.push_str(HASH_SOURCE);
        let library = device.compile(&source)?;
        let name = NSString::from_str("hash_bytes");
        let function = library
            .newFunctionWithName(&name)
            .ok_or_else(|| MetalError::Compile("the hash_bytes kernel is missing".into()))?;
        let pipeline = device
            .raw()
            .newComputePipelineStateWithFunction_error(&function)
            .map_err(|error| MetalError::Compile(error.localizedDescription().to_string()))?;
        let tables = buffer_bytes(&device, 8 * 256 * 8)?;
        let flat: Vec<u64> = fp64.byte_tables().iter().flatten().copied().collect();
        write_words(&tables, &flat);
        let args_buf = buffer_bytes(&device, std::mem::size_of::<HashArgs>())?;
        Ok(HashKernel {
            device,
            queue,
            pipeline,
            tables,
            bytes_buf: None,
            offsets_buf: None,
            out_buf: None,
            args_buf,
            irred: fp64.irred_poly(),
        })
    }

    pub fn hash_batch(
        &mut self,
        bytes: &[u8],
        offsets: &[u32],
        out: &mut Vec<u64>,
    ) -> MetalResult<()> {
        self.device.check_alive()?;
        out.clear();
        if offsets.len() < 2 {
            return Ok(());
        }
        if offsets[0] != 0 {
            return Err(MetalError::Device("hash offsets must start at zero".into()));
        }
        let max_len = u32::try_from(bytes.len()).map_err(|_| MetalError::Overflow)?;
        for pair in offsets.windows(2) {
            if pair[0] > pair[1] || pair[1] > max_len {
                return Err(MetalError::Device("hash offsets are invalid".into()));
            }
        }
        let n = offsets.len() - 1;
        let n32 = u32::try_from(n).map_err(|_| MetalError::Overflow)?;
        self.ensure(bytes.len(), offsets.len(), n)?;
        let (bytes_buf, _) = self.bytes_buf.as_ref().expect("bytes");
        let (offsets_buf, _) = self.offsets_buf.as_ref().expect("offsets");
        let (out_buf, _) = self.out_buf.as_ref().expect("out");
        if !bytes.is_empty() {
            write_bytes(bytes_buf, bytes);
        }
        write_u32s(offsets_buf, offsets);
        let args = HashArgs {
            n: n32,
            seed: 0,
            _pad0: 0,
            _pad1: 0,
            irred: self.irred,
        };
        write_plain(&self.args_buf, &args);
        let command = self
            .queue
            .commandBuffer()
            .ok_or_else(|| MetalError::Device("Metal refused a command buffer".into()))?;
        let encoder = command
            .computeCommandEncoder()
            .ok_or_else(|| MetalError::Device("Metal refused a compute encoder".into()))?;
        encoder.setComputePipelineState(&self.pipeline);
        unsafe {
            encoder.setBuffer_offset_atIndex(Some(bytes_buf), 0, 0);
            encoder.setBuffer_offset_atIndex(Some(offsets_buf), 0, 1);
            encoder.setBuffer_offset_atIndex(Some(out_buf), 0, 2);
            encoder.setBuffer_offset_atIndex(Some(&self.tables), 0, 3);
            encoder.setBuffer_offset_atIndex(Some(&self.args_buf), 0, 4);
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
        command.commit();
        wait_level(&self.device, &command, level_timeout_ms())?;
        out.extend_from_slice(&read_words(out_buf, n));
        Ok(())
    }

    fn ensure(&mut self, bytes: usize, offsets: usize, outs: usize) -> MetalResult<()> {
        if self
            .bytes_buf
            .as_ref()
            .map(|(_, cap)| *cap < bytes)
            .unwrap_or(true)
        {
            self.bytes_buf = Some((buffer_bytes(&self.device, bytes.max(16))?, bytes.max(16)));
        }
        if self
            .offsets_buf
            .as_ref()
            .map(|(_, cap)| *cap < offsets)
            .unwrap_or(true)
        {
            self.offsets_buf = Some((
                buffer_bytes(&self.device, offsets.max(2) * 4)?,
                offsets.max(2),
            ));
        }
        if self
            .out_buf
            .as_ref()
            .map(|(_, cap)| *cap < outs)
            .unwrap_or(true)
        {
            self.out_buf = Some((buffer_bytes(&self.device, outs.max(1) * 8)?, outs.max(1)));
        }
        Ok(())
    }
}

fn buffer_bytes(
    device: &Device,
    bytes: usize,
) -> MetalResult<Retained<ProtocolObject<dyn MTLBuffer>>> {
    device
        .raw()
        .newBufferWithLength_options(bytes.max(16), MTLResourceOptions::StorageModeShared)
        .ok_or_else(|| MetalError::Device("Metal refused a shared buffer".into()))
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

fn write_bytes(buffer: &ProtocolObject<dyn MTLBuffer>, bytes: &[u8]) {
    let ptr = buffer.contents().as_ptr() as *mut u8;
    unsafe {
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr, bytes.len());
    }
}

fn write_plain<T>(buffer: &ProtocolObject<dyn MTLBuffer>, value: &T) {
    let ptr = buffer.contents().as_ptr() as *mut u8;
    unsafe {
        std::ptr::copy_nonoverlapping(
            (value as *const T) as *const u8,
            ptr,
            std::mem::size_of::<T>(),
        );
    }
}

fn read_words(buffer: &ProtocolObject<dyn MTLBuffer>, count: usize) -> Vec<u64> {
    let ptr = buffer.contents().as_ptr() as *const u64;
    unsafe { std::slice::from_raw_parts(ptr, count).to_vec() }
}

const HASH_SOURCE: &str = r#"
struct HashArgs {
    uint n;
    uint seed;
    uint pad0;
    uint pad1;
    ulong irred;
};

inline ulong slice_n(
    device const ulong* tables,
    ulong fp,
    ulong x,
    uint n
) {
    ulong y = fp ^ x;
    ulong out = (n >= 8u) ? 0ul : (fp >> (8u * n));
    for (uint i = 0u; i < n; i++) {
        uint byte = (uint)((y >> (8u * i)) & 0xfful);
        out ^= tables[(n - 1u - i) * 256u + byte];
    }
    return out;
}

inline ulong extend_bytes(
    device const ulong* tables,
    ulong fp,
    device const uchar* bytes,
    uint start,
    uint end
) {
    uint at = start;
    while (end - at >= 8u) {
        ulong word = 0ul;
        for (uint i = 0u; i < 8u; i++) {
            word |= ((ulong)bytes[at + i]) << (8u * i);
        }
        fp = slice_n(tables, fp, word, 8u);
        at += 8u;
    }
    uint rem = end - at;
    if (rem == 0u) return fp;
    ulong word = 0ul;
    for (uint i = 0u; i < rem; i++) {
        word |= ((ulong)bytes[at + i]) << (8u * i);
    }
    return slice_n(tables, fp, word, rem);
}

kernel void hash_bytes(
    device const uchar* bytes [[buffer(0)]],
    device const uint* offsets [[buffer(1)]],
    device ulong* out [[buffer(2)]],
    device const ulong* tables [[buffer(3)]],
    constant HashArgs& args [[buffer(4)]],
    uint gid [[thread_position_in_grid]]
) {
    if (gid >= args.n) return;
    uint start = offsets[gid];
    uint end = offsets[gid + 1u];
    out[gid] = extend_bytes(tables, args.irred, bytes, start, end);
}
"#;
