use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_foundation::NSString;
use objc2_metal::{
    MTLBuffer, MTLCommandBuffer, MTLCommandEncoder, MTLComputeCommandEncoder,
    MTLComputePipelineState, MTLDevice, MTLLibrary, MTLResourceOptions, MTLSize,
};
use tla_flat::Program;

use crate::emit::emit_predicate;
use crate::error::{MetalError, MetalResult};
use crate::runtime::{prelude, threadgroup_width, Device};

const MAX_SLOTS: u32 = 128;
const MAX_SCRATCH: u32 = 512;
const MAX_REGS: u32 = 16384;

#[repr(C)]
#[derive(Clone, Copy)]
struct PredArgs {
    n: u32,
    slots: u32,
    scratch: u32,
    _pad: u32,
}

pub struct PredicateKernel {
    pipeline: Retained<ProtocolObject<dyn MTLComputePipelineState>>,
    failed: Retained<ProtocolObject<dyn MTLBuffer>>,
    args_buf: Retained<ProtocolObject<dyn MTLBuffer>>,
    slots: u32,
    scratch: u32,
}

impl PredicateKernel {
    pub(crate) fn with_device(
        device: Device,
        slots: u32,
        predicates: &[Program],
    ) -> MetalResult<Option<PredicateKernel>> {
        if predicates.is_empty() {
            return Ok(None);
        }
        let max_scratch = predicates
            .iter()
            .map(|p| p.scratch_slots)
            .max()
            .unwrap_or(0);
        let max_regs = predicates.iter().map(|p| p.regs).max().unwrap_or(0);
        if slots > MAX_SLOTS
            || max_scratch > MAX_SCRATCH
            || max_regs > MAX_REGS
            || predicates.iter().any(|p| p.state_slots != slots)
        {
            return Ok(None);
        }
        let Some(source) = build_source(slots, max_scratch, predicates) else {
            return Ok(None);
        };
        let library = device.compile(&source)?;
        let name = NSString::from_str("check_invariants");
        let function = library
            .newFunctionWithName(&name)
            .ok_or_else(|| MetalError::Compile("the check_invariants kernel is missing".into()))?;
        let pipeline = device
            .raw()
            .newComputePipelineStateWithFunction_error(&function)
            .map_err(|error| MetalError::Compile(error.localizedDescription().to_string()))?;
        let failed = buffer_bytes(&device, 16)?;
        let args_buf = buffer_bytes(&device, std::mem::size_of::<PredArgs>())?;
        Ok(Some(PredicateKernel {
            pipeline,
            failed,
            args_buf,
            slots,
            scratch: max_scratch,
        }))
    }

    pub(crate) fn encode_device(
        &self,
        command: &ProtocolObject<dyn MTLCommandBuffer>,
        states: &ProtocolObject<dyn MTLBuffer>,
        flags: &ProtocolObject<dyn MTLBuffer>,
        n: usize,
    ) -> MetalResult<()> {
        if n == 0 {
            write_u32(&self.failed, 0);
            return Ok(());
        }
        write_u32(&self.failed, 0);
        let args = PredArgs {
            n: u32::try_from(n)
                .map_err(|_| MetalError::Device("too many states for invariant kernel".into()))?,
            slots: self.slots,
            scratch: self.scratch,
            _pad: 0,
        };
        write_plain(&self.args_buf, &args);
        let encoder = command
            .computeCommandEncoder()
            .ok_or_else(|| MetalError::Device("Metal refused a compute encoder".into()))?;
        encoder.setComputePipelineState(&self.pipeline);
        unsafe {
            encoder.setBuffer_offset_atIndex(Some(states), 0, 0);
            encoder.setBuffer_offset_atIndex(Some(flags), 0, 1);
            encoder.setBuffer_offset_atIndex(Some(&self.failed), 0, 2);
            encoder.setBuffer_offset_atIndex(Some(&self.args_buf), 0, 3);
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

    pub(crate) fn passed(&self) -> bool {
        let ptr = self.failed.contents().as_ptr() as *const u32;
        unsafe { *ptr == 0 }
    }
}

fn build_source(slots: u32, max_scratch: u32, predicates: &[Program]) -> Option<String> {
    let mut source = String::from(prelude());
    source.push('\n');
    for (index, program) in predicates.iter().enumerate() {
        let emitted = emit_predicate(&format!("pred_{index}"), program).ok()?;
        source.push_str(&emitted);
        source.push('\n');
    }
    let state_len = slots.max(1);
    let scratch_len = max_scratch.max(1);
    source.push_str(&format!(
        r#"
struct PredArgs {{
    uint n;
    uint slots;
    uint scratch;
    uint pad;
}};

kernel void check_invariants(
    device const ulong* states [[buffer(0)]],
    device const uint* flags [[buffer(1)]],
    device atomic_uint* failed [[buffer(2)]],
    constant PredArgs& args [[buffer(3)]],
    uint gid [[thread_position_in_grid]]
) {{
    if (gid >= args.n || flags[gid] == 0u) return;
    thread ulong state_local[{state_len}];
    thread ulong scratch_local[{scratch_len}];
    for (uint i = 0; i < args.slots; i++) {{
        state_local[i] = states[(ulong)gid * (ulong)args.slots + (ulong)i];
    }}
"#
    ));
    for index in 0..predicates.len() {
        source.push_str(&format!(
            r#"    for (uint i = 0; i < args.scratch; i++) scratch_local[i] = 0ul;
    ulong r_{index} = pred_{index}_eval(state_local, scratch_local);
    if (r_{index} == 0ul || (r_{index} & 0x80000000ul) != 0ul) {{
        atomic_fetch_or_explicit(failed, 1u, memory_order_relaxed);
        return;
    }}
"#
        ));
    }
    source.push_str("}\n");
    Some(source)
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

fn write_u32(buffer: &ProtocolObject<dyn MTLBuffer>, value: u32) {
    let ptr = buffer.contents().as_ptr() as *mut u32;
    unsafe {
        *ptr = value;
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

#[cfg(test)]
mod tests {
    use super::*;
    use tla_flat::{Addr, Op, Region};

    fn simple_pred(slots: u32, scratch: u32, regs: u32) -> Program {
        let mut p = Program::new(slots);
        p.scratch_slots = scratch;
        p.regs = regs.max(1);
        p.body = vec![Op::Load {
            dst: 0,
            addr: Addr::at(Region::State, 0),
        }];
        p.result = Some(0);
        p
    }

    #[test]
    fn predicate_kernel_enforces_slots_scratch_and_reg_caps() {
        let Ok(device) = Device::system() else {
            return;
        };
        let mismatched = [simple_pred(2, 0, 1)];
        assert!(PredicateKernel::with_device(device.clone(), 4, &mismatched)
            .expect("mismatched")
            .is_none());
        let over_scratch = [simple_pred(1, MAX_SCRATCH + 1, 1)];
        assert!(
            PredicateKernel::with_device(device.clone(), 1, &over_scratch)
                .expect("over scratch")
                .is_none()
        );
        let over_regs = [simple_pred(1, 0, MAX_REGS + 1)];
        assert!(PredicateKernel::with_device(device.clone(), 1, &over_regs)
            .expect("over regs")
            .is_none());
        let at_cap = [simple_pred(MAX_SLOTS, MAX_SCRATCH, 1)];
        assert!(PredicateKernel::with_device(device, MAX_SLOTS, &at_cap)
            .expect("at cap")
            .is_some());
    }
}
