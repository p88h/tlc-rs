use tla_flat::Trap;

pub(crate) const OVERFLOW: i64 = 1;
pub(crate) const DIVISION_BY_ZERO: i64 = 2;
pub(crate) const BAD_MODULUS: i64 = 3;
pub(crate) const BAD_ADDRESS: i64 = 4;
pub(crate) const BAD_SHIFT: i64 = 5;
pub(crate) const PROGRAM: i64 = 6;

pub(crate) const REGIONS: [&str; 4] = ["state", "next", "scratch", "const"];

#[repr(C)]
pub(crate) struct Ctx {
    pub state: *const u64,
    pub next: *mut u64,
    pub scratch: *mut u64,
    pub consts: *const u64,
    pub out: *mut Vec<u64>,
    pub slots: usize,
    pub emitted: usize,
    pub kind: i64,
    pub a: i64,
    pub b: i64,
    pub result: i64,
}

pub(crate) mod field {
    use super::Ctx;
    use std::mem::offset_of;

    pub const STATE: i32 = offset_of!(Ctx, state) as i32;
    pub const NEXT: i32 = offset_of!(Ctx, next) as i32;
    pub const SCRATCH: i32 = offset_of!(Ctx, scratch) as i32;
    pub const CONSTS: i32 = offset_of!(Ctx, consts) as i32;
    pub const KIND: i32 = offset_of!(Ctx, kind) as i32;
    pub const A: i32 = offset_of!(Ctx, a) as i32;
    pub const B: i32 = offset_of!(Ctx, b) as i32;
    pub const RESULT: i32 = offset_of!(Ctx, result) as i32;
}

pub(crate) extern "C" fn emit(ctx: *mut Ctx) {
    let ctx = unsafe { &mut *ctx };
    let words = unsafe { std::slice::from_raw_parts(ctx.next, ctx.slots) };
    unsafe { &mut *ctx.out }.extend_from_slice(words);
    ctx.emitted += 1;
}

pub(crate) type Entry = unsafe extern "C" fn(*mut Ctx) -> i64;

pub(crate) fn entry_from(code: *const u8) -> Entry {
    unsafe { std::mem::transmute::<*const u8, Entry>(code) }
}

pub(crate) fn release(module: cranelift_jit::JITModule) {
    unsafe { module.free_memory() }
}

pub(crate) struct Frame {
    pub next: Vec<u64>,
    pub scratch: Vec<u64>,
    pub consts: Vec<u64>,
    pub traps: Vec<String>,
}

pub(crate) fn invoke(
    entry: Entry,
    frame: &mut Frame,
    state: &[u64],
    out: &mut Vec<u64>,
) -> Result<(i64, usize), Trap> {
    let mut ctx = Ctx {
        state: state.as_ptr(),
        next: frame.next.as_mut_ptr(),
        scratch: frame.scratch.as_mut_ptr(),
        consts: frame.consts.as_ptr(),
        out: out as *mut Vec<u64>,
        slots: frame.next.len(),
        emitted: 0,
        kind: 0,
        a: 0,
        b: 0,
        result: 0,
    };
    let status = unsafe { entry(&mut ctx) };
    if status == 0 {
        return Ok((ctx.result, ctx.emitted));
    }
    Err(match status {
        OVERFLOW => Trap::Overflow,
        DIVISION_BY_ZERO => Trap::DivisionByZero,
        BAD_MODULUS => Trap::BadModulus(ctx.a),
        BAD_ADDRESS => Trap::BadAddress {
            region: REGIONS[(ctx.b as usize).min(REGIONS.len() - 1)],
            slot: ctx.a,
        },
        BAD_SHIFT => Trap::BadShift(ctx.a),
        _ => {
            let code = ctx.a as u32;
            Trap::Program {
                code,
                message: frame.traps.get(code as usize).cloned().unwrap_or_default(),
            }
        }
    })
}
