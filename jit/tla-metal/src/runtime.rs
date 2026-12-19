use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_foundation::NSString;
use objc2_metal::{
    MTLCommandBuffer, MTLCommandBufferStatus, MTLCommandQueue, MTLCompileOptions,
    MTLComputePipelineState, MTLCreateSystemDefaultDevice, MTLDevice, MTLLibrary, MTLMathMode,
};

use crate::error::{MetalError, MetalResult};

const DEFAULT_LEVEL_MS: u64 = 120_000;
const SPIN_BEFORE_SLEEP: u32 = 50_000;
const SLEEP_US: u64 = 50;

#[derive(Clone)]
pub struct Device {
    raw: Retained<ProtocolObject<dyn MTLDevice>>,
    poisoned: Arc<AtomicBool>,
}

impl Device {
    pub fn system() -> MetalResult<Device> {
        let Some(raw) = MTLCreateSystemDefaultDevice() else {
            return Err(MetalError::Device("no Metal device".into()));
        };
        Ok(Device {
            raw,
            poisoned: Arc::new(AtomicBool::new(false)),
        })
    }

    pub fn name(&self) -> String {
        self.raw.name().to_string()
    }

    pub fn raw(&self) -> &ProtocolObject<dyn MTLDevice> {
        &self.raw
    }

    pub(crate) fn check_alive(&self) -> MetalResult<()> {
        if self.poisoned.load(Ordering::Acquire) {
            return Err(MetalError::Device(
                "Metal device poisoned after a previous command timeout".into(),
            ));
        }
        Ok(())
    }

    pub(crate) fn poison(&self) {
        self.poisoned.store(true, Ordering::Release);
    }

    pub fn queue(&self) -> MetalResult<Retained<ProtocolObject<dyn MTLCommandQueue>>> {
        self.raw
            .newCommandQueue()
            .ok_or_else(|| MetalError::Device("Metal refused a command queue".into()))
    }

    pub fn compile(&self, source: &str) -> MetalResult<Retained<ProtocolObject<dyn MTLLibrary>>> {
        let text = NSString::from_str(source);
        let options = MTLCompileOptions::new();
        options.setMathMode(MTLMathMode::Safe);
        self.raw
            .newLibraryWithSource_options_error(&text, Some(&options))
            .map_err(|error| MetalError::Compile(error.localizedDescription().to_string()))
    }
}

pub fn available() -> bool {
    MTLCreateSystemDefaultDevice().is_some()
}

pub fn compile_source(source: &str) -> MetalResult<()> {
    let device = Device::system()?;
    let _ = device.compile(source)?;
    Ok(())
}

pub(crate) fn level_timeout_ms() -> u64 {
    match std::env::var("TLCRS_METAL_LEVEL_MS") {
        Ok(text) => text.parse().unwrap_or(DEFAULT_LEVEL_MS).max(1),
        Err(_) => DEFAULT_LEVEL_MS,
    }
}

pub(crate) fn threadgroup_width(
    pipeline: &ProtocolObject<dyn MTLComputePipelineState>,
    n: usize,
) -> usize {
    let max = pipeline.maxTotalThreadsPerThreadgroup().clamp(1, 256);
    max.min(n.max(1))
}

pub(crate) fn wait_level(
    device: &Device,
    command: &ProtocolObject<dyn MTLCommandBuffer>,
    limit_ms: u64,
) -> MetalResult<()> {
    let deadline = Instant::now() + Duration::from_millis(limit_ms);
    let slice = Duration::from_micros(SLEEP_US);
    let mut spins = 0u32;
    loop {
        match command.status() {
            MTLCommandBufferStatus::Completed => return Ok(()),
            MTLCommandBufferStatus::Error => {
                let detail = command
                    .error()
                    .map(|error| error.localizedDescription().to_string())
                    .unwrap_or_else(|| "Metal command buffer failed".into());
                return Err(MetalError::Device(detail));
            }
            _ => {
                if Instant::now() >= deadline {
                    device.poison();
                    return Err(MetalError::Hang { limit_ms });
                }
                spins = spins.saturating_add(1);
                if spins < SPIN_BEFORE_SLEEP {
                    std::hint::spin_loop();
                } else {
                    thread::sleep(slice);
                }
            }
        }
    }
}

pub fn prelude() -> &'static str {
    r#"#include <metal_stdlib>
using namespace metal;

inline bool tlcrs_i32_ok(long v) {
    return v >= -2147483648l && v <= 2147483647l;
}

inline bool tlcrs_add_i32(long a, long b, thread long* out) {
    if (!tlcrs_i32_ok(a) || !tlcrs_i32_ok(b)) return false;
    long r = a + b;
    if (!tlcrs_i32_ok(r)) return false;
    *out = r;
    return true;
}

inline bool tlcrs_sub_i32(long a, long b, thread long* out) {
    if (!tlcrs_i32_ok(a) || !tlcrs_i32_ok(b)) return false;
    long r = a - b;
    if (!tlcrs_i32_ok(r)) return false;
    *out = r;
    return true;
}

inline bool tlcrs_mul_i32(long a, long b, thread long* out) {
    if (!tlcrs_i32_ok(a) || !tlcrs_i32_ok(b)) return false;
    long r = a * b;
    if (!tlcrs_i32_ok(r)) return false;
    *out = r;
    return true;
}

inline bool tlcrs_neg_i32(long a, thread long* out) {
    if (!tlcrs_i32_ok(a) || a == -2147483648l) return false;
    *out = -a;
    return true;
}

inline bool tlcrs_div_floor(long a, long b, thread long* out) {
    if (!tlcrs_i32_ok(a) || !tlcrs_i32_ok(b) || b == 0l) return false;
    if (a == -2147483648l && b == -1l) return false;
    long q = a / b;
    long r = a % b;
    if (r != 0l && ((r < 0l) != (b < 0l))) q -= 1l;
    *out = q;
    return true;
}

inline bool tlcrs_mod_pos(long a, long b, thread long* out) {
    if (!tlcrs_i32_ok(a) || !tlcrs_i32_ok(b) || b <= 0l) return false;
    long r = a % b;
    if (r < 0l) r += b;
    *out = r;
    return true;
}

inline bool tlcrs_shl(long a, long b, thread long* out) {
    if ((ulong)b >= 64ul) return false;
    *out = (long)(((ulong)a) << ((ulong)b));
    return true;
}

inline bool tlcrs_shr(long a, long b, thread long* out) {
    if ((ulong)b >= 64ul) return false;
    *out = (long)(((ulong)a) >> ((ulong)b));
    return true;
}

inline bool tlcrs_addr_ok(uint base, long idx, uint stride, uint len, uint limit, thread ulong* out) {
    if (idx < 0l) return false;
    ulong u_idx = (ulong)idx;
    ulong u_stride = (ulong)stride;
    if (u_stride != 0ul && u_idx > (0xfffffffffffffffful / u_stride)) return false;
    ulong scaled = u_idx * u_stride;
    ulong u_base = (ulong)base;
    if (scaled > (0xfffffffffffffffful - u_base)) return false;
    ulong slot = u_base + scaled;
    ulong u_len = (ulong)len;
    if (slot > (0xfffffffffffffffful - u_len)) return false;
    if (slot + u_len > (ulong)limit) return false;
    *out = slot;
    return true;
}
"#
}
