use std::cell::Cell;

thread_local! {
    static CHECKED_LEVEL: Cell<Option<u32>> = const { Cell::new(None) };
}

struct LevelGuard(Option<u32>);

impl Drop for LevelGuard {
    fn drop(&mut self) {
        CHECKED_LEVEL.with(|level| level.set(self.0));
    }
}

pub fn with_checked_level<R>(level: u32, run: impl FnOnce() -> R) -> R {
    let saved = CHECKED_LEVEL.with(|cell| cell.replace(Some(level)));
    let _guard = LevelGuard(saved);
    run()
}

pub fn checked_level() -> Option<u32> {
    CHECKED_LEVEL.with(Cell::get)
}
