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
struct FpArgs {
    n: u32,
    slots: u32,
    max_bytes: u32,
    _pad: u32,
    irred: u64,
}

pub struct FingerprintKernel {
    device: Device,
    queue: Retained<ProtocolObject<dyn MTLCommandQueue>>,
    pipeline: Retained<ProtocolObject<dyn MTLComputePipelineState>>,
    tables: Retained<ProtocolObject<dyn MTLBuffer>>,
    ops: Retained<ProtocolObject<dyn MTLBuffer>>,
    blob: Retained<ProtocolObject<dyn MTLBuffer>>,
    states_buf: Option<(Retained<ProtocolObject<dyn MTLBuffer>>, usize)>,
    out_buf: Option<(Retained<ProtocolObject<dyn MTLBuffer>>, usize)>,
    errors_buf: Retained<ProtocolObject<dyn MTLBuffer>>,
    args_buf: Retained<ProtocolObject<dyn MTLBuffer>>,
    slots: u32,
    max_bytes: u32,
    irred: u64,
}

impl FingerprintKernel {
    pub fn new(
        fp64: &Fp64,
        ops: &[u32],
        blob: &[u8],
        max_bytes: u32,
        slots: u32,
    ) -> MetalResult<FingerprintKernel> {
        let device = Device::system()?;
        let queue = device.queue()?;
        Self::with_device(device, queue, fp64, ops, blob, max_bytes, slots)
    }

    pub(crate) fn with_device(
        device: Device,
        queue: Retained<ProtocolObject<dyn MTLCommandQueue>>,
        fp64: &Fp64,
        ops: &[u32],
        blob: &[u8],
        max_bytes: u32,
        slots: u32,
    ) -> MetalResult<FingerprintKernel> {
        let mut source = String::from(prelude());
        source.push_str(FP_SOURCE);
        let library = device.compile(&source)?;
        let name = NSString::from_str("fingerprint_level");
        let function = library
            .newFunctionWithName(&name)
            .ok_or_else(|| MetalError::Compile("the fingerprint_level kernel is missing".into()))?;
        let pipeline = device
            .raw()
            .newComputePipelineStateWithFunction_error(&function)
            .map_err(|error| MetalError::Compile(error.localizedDescription().to_string()))?;
        let tables = buffer_bytes(&device, 8 * 256 * 8)?;
        let flat: Vec<u64> = fp64.byte_tables().iter().flatten().copied().collect();
        write_words(&tables, &flat);
        let ops_buf = buffer_bytes(&device, ops.len().max(1) * 4)?;
        write_u32s(&ops_buf, ops);
        let blob_buf = buffer_bytes(&device, blob.len().max(1))?;
        if !blob.is_empty() {
            write_bytes(&blob_buf, blob);
        }
        let errors_buf = buffer_bytes(&device, 16)?;
        write_u32s(&errors_buf, &[0]);
        let args_buf = buffer_bytes(&device, std::mem::size_of::<FpArgs>())?;
        Ok(FingerprintKernel {
            device,
            queue,
            pipeline,
            tables,
            ops: ops_buf,
            blob: blob_buf,
            states_buf: None,
            out_buf: None,
            errors_buf,
            args_buf,
            slots,
            max_bytes,
            irred: fp64.irred_poly(),
        })
    }

    pub fn fingerprint(&mut self, states: &[u64], out: &mut Vec<u64>) -> MetalResult<()> {
        self.device.check_alive()?;
        out.clear();
        if states.is_empty() {
            return Ok(());
        }
        if self.slots == 0 || !states.len().is_multiple_of(self.slots as usize) {
            return Err(MetalError::Device(
                "fingerprint state length is not a multiple of the slot count".into(),
            ));
        }
        let n = states.len() / self.slots as usize;
        self.ensure(states.len(), n)?;
        let states_buf = self.states_buf.as_ref().expect("states").0.clone();
        write_words(&states_buf, states);
        let out_buf = self.dispatch(&states_buf, n)?;
        self.check_errors()?;
        out.extend_from_slice(&read_words(&out_buf, n));
        Ok(())
    }

    pub(crate) fn check_errors(&self) -> MetalResult<()> {
        let ptr = self.errors_buf.contents().as_ptr() as *const u32;
        let code = unsafe { *ptr };
        if code != 0 {
            return Err(MetalError::Device(format!(
                "fingerprint kernel trapped with error mask {code:#x}"
            )));
        }
        Ok(())
    }

    pub(crate) fn errors_buffer(&self) -> &ProtocolObject<dyn MTLBuffer> {
        &self.errors_buf
    }

    #[allow(dead_code)]
    pub(crate) fn fingerprint_device(
        &mut self,
        states: &ProtocolObject<dyn MTLBuffer>,
        n: usize,
    ) -> MetalResult<Retained<ProtocolObject<dyn MTLBuffer>>> {
        self.device.check_alive()?;
        if n == 0 {
            self.ensure(1, 1)?;
            return Ok(self.out_buf.as_ref().expect("out").0.clone());
        }
        let words = n
            .checked_mul(self.slots as usize)
            .ok_or(MetalError::Overflow)?;
        self.ensure(words, n)?;
        let out_buf = self.dispatch(states, n)?;
        self.check_errors()?;
        Ok(out_buf)
    }

    pub(crate) fn encode_device(
        &mut self,
        command: &ProtocolObject<dyn MTLCommandBuffer>,
        states: &ProtocolObject<dyn MTLBuffer>,
        n: usize,
    ) -> MetalResult<Retained<ProtocolObject<dyn MTLBuffer>>> {
        self.device.check_alive()?;
        let n32 = u32::try_from(n).map_err(|_| MetalError::Overflow)?;
        let words = n
            .max(1)
            .checked_mul(self.slots as usize)
            .ok_or(MetalError::Overflow)?;
        self.ensure(words, n.max(1))?;
        let out_buf = self.out_buf.as_ref().expect("out").0.clone();
        write_u32s(&self.errors_buf, &[0]);
        if n == 0 {
            return Ok(out_buf);
        }
        let args = FpArgs {
            n: n32,
            slots: self.slots,
            max_bytes: self.max_bytes,
            _pad: 0,
            irred: self.irred,
        };
        write_plain(&self.args_buf, &args);
        let encoder = command
            .computeCommandEncoder()
            .ok_or_else(|| MetalError::Device("Metal refused a compute encoder".into()))?;
        encoder.setComputePipelineState(&self.pipeline);
        unsafe {
            encoder.setBuffer_offset_atIndex(Some(states), 0, 0);
            encoder.setBuffer_offset_atIndex(Some(&out_buf), 0, 1);
            encoder.setBuffer_offset_atIndex(Some(&self.ops), 0, 2);
            encoder.setBuffer_offset_atIndex(Some(&self.blob), 0, 3);
            encoder.setBuffer_offset_atIndex(Some(&self.tables), 0, 4);
            encoder.setBuffer_offset_atIndex(Some(&self.args_buf), 0, 5);
            encoder.setBuffer_offset_atIndex(Some(&self.errors_buf), 0, 6);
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
        Ok(out_buf)
    }

    fn dispatch(
        &mut self,
        states: &ProtocolObject<dyn MTLBuffer>,
        n: usize,
    ) -> MetalResult<Retained<ProtocolObject<dyn MTLBuffer>>> {
        let command = self
            .queue
            .commandBuffer()
            .ok_or_else(|| MetalError::Device("Metal refused a command buffer".into()))?;
        let out_buf = self.encode_device(&command, states, n)?;
        command.commit();
        wait_level(&self.device, &command, level_timeout_ms())?;
        Ok(out_buf)
    }

    fn ensure(&mut self, state_words: usize, outs: usize) -> MetalResult<()> {
        if self
            .states_buf
            .as_ref()
            .map(|(_, cap)| *cap < state_words)
            .unwrap_or(true)
        {
            self.states_buf = Some((
                buffer_bytes(&self.device, state_words.max(1) * 8)?,
                state_words.max(1),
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

const FP_SOURCE: &str = r#"
constant uint OP_END = 0u;
constant uint OP_BYTES = 1u;
constant uint OP_INT = 2u;
constant uint OP_BOOL = 3u;
constant uint OP_ENUM = 4u;
constant uint OP_SUBSET = 5u;
constant uint OP_UNION = 6u;
constant uint OP_SEQ = 7u;
constant uchar KIND_BOOL = 0;
constant uchar KIND_INT = 1;
constant uchar KIND_SET = 5;
constant uchar KIND_FCN = 9;

struct FpArgs {
    uint n;
    uint slots;
    uint max_bytes;
    uint pad;
    ulong irred;
};

inline ulong slice_n(device const ulong* tables, ulong fp, ulong x, uint n) {
    ulong y = fp ^ x;
    ulong out = (n >= 8u) ? 0ul : (fp >> (8u * n));
    for (uint i = 0u; i < n; i++) {
        uint byte = (uint)((y >> (8u * i)) & 0xfful);
        out ^= tables[(n - 1u - i) * 256u + byte];
    }
    return out;
}

inline void push_byte(
    device const ulong* tables,
    thread ulong* fp,
    thread ulong* word,
    thread uint* fill,
    uchar b
) {
    *word |= ((ulong)b) << (8u * (*fill));
    (*fill) += 1u;
    if (*fill == 8u) {
        *fp = slice_n(tables, *fp, *word, 8u);
        *word = 0ul;
        *fill = 0u;
    }
}

inline void push_i32(
    device const ulong* tables,
    thread ulong* fp,
    thread ulong* word,
    thread uint* fill,
    uchar kind,
    int value
) {
    push_byte(tables, fp, word, fill, kind);
    push_byte(tables, fp, word, fill, (uchar)(value & 0xff));
    push_byte(tables, fp, word, fill, (uchar)((value >> 8) & 0xff));
    push_byte(tables, fp, word, fill, (uchar)((value >> 16) & 0xff));
    push_byte(tables, fp, word, fill, (uchar)((value >> 24) & 0xff));
}

inline void push_blob(
    device const ulong* tables,
    thread ulong* fp,
    thread ulong* word,
    thread uint* fill,
    device const uchar* src,
    uint off,
    uint len
) {
    for (uint i = 0u; i < len; i++) {
        push_byte(tables, fp, word, fill, src[off + i]);
    }
}

kernel void fingerprint_level(
    device const ulong* states [[buffer(0)]],
    device ulong* out [[buffer(1)]],
    device const uint* ops [[buffer(2)]],
    device const uchar* blob [[buffer(3)]],
    device const ulong* tables [[buffer(4)]],
    constant FpArgs& args [[buffer(5)]],
    device atomic_uint* errors [[buffer(6)]],
    uint gid [[thread_position_in_grid]]
) {
    if (gid >= args.n) return;
    ulong fp = args.irred;
    ulong word = 0ul;
    uint fill = 0u;
    uint cursor = 0u;
    uint base = 0u;
    uint sp = 0u;
    uint ret_cursor[8];
    uint ret_base[8];
    uint seq_rem[8];
    uint seq_idx[8];
    uint seq_stride[8];
    uint seq_base[8];
    uint seq_body[8];
    device const ulong* row = states + (ulong)gid * (ulong)args.slots;
    while (true) {
        uint code = ops[cursor];
        cursor += 1u;
        if (code == OP_END) {
            if (sp == 0u) break;
            sp -= 1u;
            if (seq_rem[sp] > 0u) {
                push_i32(tables, &fp, &word, &fill, KIND_INT, (int)(seq_idx[sp] + 1u));
                base = seq_base[sp] + seq_idx[sp] * seq_stride[sp];
                seq_idx[sp] += 1u;
                seq_rem[sp] -= 1u;
                cursor = seq_body[sp];
                sp += 1u;
            } else {
                cursor = ret_cursor[sp];
                base = ret_base[sp];
            }
        } else if (code == OP_BYTES) {
            uint off = ops[cursor];
            uint len = ops[cursor + 1u];
            cursor += 2u;
            push_blob(tables, &fp, &word, &fill, blob, off, len);
        } else if (code == OP_INT) {
            uint at = ops[cursor];
            cursor += 1u;
            push_i32(tables, &fp, &word, &fill, KIND_INT, (int)(long)row[base + at]);
        } else if (code == OP_BOOL) {
            uint at = ops[cursor];
            cursor += 1u;
            push_byte(tables, &fp, &word, &fill, KIND_BOOL);
            push_byte(tables, &fp, &word, &fill, row[base + at] != 0ul ? (uchar)'t' : (uchar)'f');
        } else if (code == OP_ENUM) {
            uint at = ops[cursor];
            uint blob_base = ops[cursor + 1u];
            uint count = ops[cursor + 2u];
            uint index_off = ops[cursor + 3u];
            cursor += 4u;
            uint index = (uint)row[base + at];
            if (index >= count) {
                atomic_fetch_or_explicit(errors, 1u, memory_order_relaxed);
                out[gid] = 0ul;
                return;
            }
            uint end = *((device const uint*)(blob + index_off) + index);
            uint start = index == 0u ? blob_base : *((device const uint*)(blob + index_off) + (index - 1u));
            push_blob(tables, &fp, &word, &fill, blob, start, end - start);
        } else if (code == OP_SUBSET) {
            uint at = ops[cursor];
            uint count = ops[cursor + 1u];
            uint blob_base = ops[cursor + 2u];
            uint index_off = ops[cursor + 3u];
            cursor += 4u;
            uint chosen = 0u;
            uint words = (count + 63u) / 64u;
            for (uint w = 0u; w < words; w++) {
                chosen += popcount(row[base + at + w]);
            }
            push_i32(tables, &fp, &word, &fill, KIND_SET, (int)chosen);
            for (uint i = 0u; i < count; i++) {
                ulong bit = (row[base + at + (i / 64u)] >> (i % 64u)) & 1ul;
                if (bit == 0ul) continue;
                uint end = *((device const uint*)(blob + index_off) + i);
                uint start = i == 0u ? blob_base : *((device const uint*)(blob + index_off) + (i - 1u));
                push_blob(tables, &fp, &word, &fill, blob, start, end - start);
            }
        } else if (code == OP_UNION) {
            uint at = ops[cursor];
            uint count = ops[cursor + 1u];
            uint table = cursor + 2u;
            uint after = ops[table + count];
            uint tag = (uint)row[base + at];
            if (tag >= count || sp >= 8u) {
                atomic_fetch_or_explicit(errors, 2u, memory_order_relaxed);
                out[gid] = 0ul;
                return;
            }
            ret_cursor[sp] = after;
            ret_base[sp] = base;
            seq_rem[sp] = 0u;
            sp += 1u;
            base = base + at + 1u;
            cursor = ops[table + tag];
        } else if (code == OP_SEQ) {
            uint at = ops[cursor];
            uint cap = ops[cursor + 1u];
            uint width = ops[cursor + 2u];
            uint body = ops[cursor + 3u];
            uint after = ops[cursor + 4u];
            uint len = (uint)row[base + at];
            if (len > cap || sp >= 8u) {
                atomic_fetch_or_explicit(errors, 4u, memory_order_relaxed);
                out[gid] = 0ul;
                return;
            }
            push_i32(tables, &fp, &word, &fill, KIND_FCN, (int)len);
            if (len == 0u) {
                cursor = after;
            } else {
                push_i32(tables, &fp, &word, &fill, KIND_INT, 1);
                ret_cursor[sp] = after;
                ret_base[sp] = base;
                seq_rem[sp] = len - 1u;
                seq_idx[sp] = 1u;
                seq_stride[sp] = width;
                seq_base[sp] = base + at + 1u;
                seq_body[sp] = body;
                sp += 1u;
                base = base + at + 1u;
                cursor = body;
            }
        } else {
            atomic_fetch_or_explicit(errors, 8u, memory_order_relaxed);
            out[gid] = 0ul;
            return;
        }
    }
    if (fill > 0u) {
        fp = slice_n(tables, fp, word, fill);
    }
    out[gid] = fp;
}
"#;
