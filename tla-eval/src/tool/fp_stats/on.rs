use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::OnceLock;

const FRAMES: usize = 0;
const HOOK_MATCHES: usize = 1;
const SUCCESSORS: usize = 2;
const REUSABLE: usize = 3;
const IDENTICAL: usize = 4;
const SLOTS: usize = 5;
const SHARED: usize = 6;
const GUARDED: usize = 7;
const FOLDS: usize = 8;
const FOLD_SLOTS: usize = 9;
const FOLD_SHARED: usize = 10;
const FOLD_COMPOUND: usize = 11;
const FIRST_USES: usize = 12;
const BYTES_ALL: usize = 13;
const BYTES_SHARED: usize = 14;
const BYTES_COMPOUND: usize = 15;
const SINGLE_USES: usize = 16;
const FOLD_LARGE: usize = 17;
const BYTES_LARGE: usize = 18;
const COUNTERS: usize = 19;
const LARGE_LEN: u64 = 64;

static TOTALS: [AtomicU64; COUNTERS] = [const { AtomicU64::new(0) }; COUNTERS];
static REPORTED: AtomicBool = AtomicBool::new(false);
static ON: OnceLock<bool> = OnceLock::new();

thread_local! {
    static LOCAL: [Cell<u64>; COUNTERS] = const { [const { Cell::new(0) }; COUNTERS] };
}

#[inline]
pub(crate) fn enabled() -> bool {
    *ON.get_or_init(|| match std::env::var_os("TLARS_FP_STATS") {
        Some(value) => !value.is_empty() && value != "0",
        None => false,
    })
}

#[inline]
fn add(index: usize, amount: u64) {
    LOCAL.with(|local| local[index].set(local[index].get() + amount));
}

pub(crate) fn single_uses(count: u32) {
    add(SINGLE_USES, u64::from(count));
}

pub(crate) fn frame(hook_match: bool) {
    add(FRAMES, 1);
    add(HOOK_MATCHES, u64::from(hook_match));
}

pub(crate) fn successor(reusable: bool, identical: bool, slots: u64, shared: u64, guarded: u64) {
    add(SUCCESSORS, 1);
    add(REUSABLE, u64::from(reusable));
    add(IDENTICAL, u64::from(identical));
    add(SLOTS, slots);
    add(SHARED, shared);
    add(GUARDED, guarded);
}

pub(crate) fn identity_fold() {
    add(FOLDS, 1);
}

pub(crate) fn slot(shared: bool, compound: bool, first_use: bool, bytes: u64) {
    add(FOLD_SLOTS, 1);
    add(BYTES_ALL, bytes);
    if shared {
        add(FOLD_SHARED, 1);
        add(BYTES_SHARED, bytes);
    }
    if shared && compound {
        add(FOLD_COMPOUND, 1);
        add(BYTES_COMPOUND, bytes);
        add(FIRST_USES, u64::from(first_use));
        if bytes >= LARGE_LEN {
            add(FOLD_LARGE, 1);
            add(BYTES_LARGE, bytes);
        }
    }
}

pub(crate) fn flush() {
    LOCAL.with(|local| {
        for (total, cell) in TOTALS.iter().zip(local) {
            total.fetch_add(cell.replace(0), Relaxed);
        }
    });
}

fn read(index: usize) -> u64 {
    TOTALS[index].load(Relaxed)
}

fn share(part: u64, whole: u64) -> f64 {
    if whole == 0 {
        0.0
    } else {
        part as f64 * 100.0 / whole as f64
    }
}

pub fn report() {
    if !enabled() || REPORTED.swap(true, Relaxed) {
        return;
    }
    flush();
    let frames = read(FRAMES);
    let successors = read(SUCCESSORS);
    let compound = read(FOLD_COMPOUND);
    let first = read(FIRST_USES);
    eprintln!("FP stats (TLARS_FP_STATS=1)");
    eprintln!(
        "  parent frames: {frames} (worker hook matches: {})",
        read(HOOK_MATCHES)
    );
    eprintln!(
        "  successor fingerprints in a frame: {successors} ({:.2} per frame)",
        if frames == 0 {
            0.0
        } else {
            successors as f64 / frames as f64
        }
    );
    eprintln!(
        "  successors with the parent fingerprint (parent fingerprint known, every slot the parent object, no Ext or lazy slot): {} ({:.2}%)",
        read(REUSABLE),
        share(read(REUSABLE), successors)
    );
    eprintln!(
        "  successors with every slot the parent object, of any kind: {} ({:.2}%)",
        read(IDENTICAL),
        share(read(IDENTICAL), successors)
    );
    eprintln!(
        "  slots: {}, shared with the parent: {} ({:.2}%), shared Ext or lazy: {}",
        read(SLOTS),
        read(SHARED),
        share(read(SHARED), read(SLOTS)),
        read(GUARDED)
    );
    eprintln!(
        "  identity folds: {}, slots folded: {}, shared: {}, shared compound: {compound}",
        read(FOLDS),
        read(FOLD_SLOTS),
        read(FOLD_SHARED)
    );
    eprintln!(
        "  bytes folded: {}, for shared slots: {} ({:.2}%), for shared compound slots: {} ({:.2}%)",
        read(BYTES_ALL),
        read(BYTES_SHARED),
        share(read(BYTES_SHARED), read(BYTES_ALL)),
        read(BYTES_COMPOUND),
        share(read(BYTES_COMPOUND), read(BYTES_ALL))
    );
    eprintln!(
        "  shared compound slots: first use in a frame {first}, later uses {} ({:.2} later uses per first use), used once only {}",
        compound - first,
        if first == 0 { 0.0 } else { (compound - first) as f64 / first as f64 },
        read(SINGLE_USES)
    );
    eprintln!(
        "  shared compound slots of {LARGE_LEN} bytes or more: {}, bytes: {} ({:.2}% of bytes folded)",
        read(FOLD_LARGE),
        read(BYTES_LARGE),
        share(read(BYTES_LARGE), read(BYTES_ALL))
    );
    eprintln!(
        "  mean bytes: per folded slot {:.1}, per shared compound slot {:.1}",
        if read(FOLD_SLOTS) == 0 {
            0.0
        } else {
            read(BYTES_ALL) as f64 / read(FOLD_SLOTS) as f64
        },
        if compound == 0 {
            0.0
        } else {
            read(BYTES_COMPOUND) as f64 / compound as f64
        }
    );
}
