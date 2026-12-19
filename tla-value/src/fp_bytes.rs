#[cfg(feature = "fp-stats")]
thread_local! {
    static BYTES: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

#[inline(always)]
pub(crate) fn add(_bytes: usize) {
    #[cfg(feature = "fp-stats")]
    BYTES.with(|count| count.set(count.get().wrapping_add(_bytes as u64)));
}

#[inline(always)]
pub fn read() -> u64 {
    #[cfg(feature = "fp-stats")]
    {
        BYTES.with(std::cell::Cell::get)
    }
    #[cfg(not(feature = "fp-stats"))]
    {
        0
    }
}
