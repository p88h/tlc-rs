#[inline(always)]
pub(crate) const fn enabled() -> bool {
    false
}

#[inline(always)]
pub(crate) fn single_uses(_count: u32) {}

#[inline(always)]
pub(crate) fn frame(_hook_match: bool) {}

#[inline(always)]
pub(crate) fn successor(
    _reusable: bool,
    _identical: bool,
    _slots: u64,
    _shared: u64,
    _guarded: u64,
) {
}

#[inline(always)]
pub(crate) fn identity_fold() {}

#[inline(always)]
pub(crate) fn slot(_shared: bool, _compound: bool, _first_use: bool, _bytes: u64) {}

#[inline(always)]
pub(crate) fn flush() {}

#[inline(always)]
pub fn report() {}
