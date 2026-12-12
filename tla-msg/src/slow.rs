use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::{limits, sink};

pub const ENV_EVAL_NOTICE: &str = "TLCRS_EVAL_NOTICE";
pub const NOTICE_PREFIX: &str = "tlc-rs notice:";

const CHECK_MASK: u64 = 0x3F;
const EARLY_TOTAL: f64 = 1.0e9;
const ENGAGE_AFTER: Duration = Duration::from_secs(1);
const DEFAULT_AFTER_SECS: u64 = 30;
const OFF: u64 = u64::MAX;

static AFTER_SECS: AtomicU64 = AtomicU64::new(DEFAULT_AFTER_SECS);
static OWNER: AtomicU64 = AtomicU64::new(0);
static NEXT_ID: AtomicU64 = AtomicU64::new(1);
static LIVE_DONE: AtomicU64 = AtomicU64::new(0);
static LIVE: Mutex<Option<Live>> = Mutex::new(None);
static STUCK: Mutex<Option<String>> = Mutex::new(None);

thread_local! {
    static ME: u64 = NEXT_ID.fetch_add(1, Ordering::Relaxed);
}

struct Live {
    op: &'static str,
    place: String,
    total: Option<f64>,
    started: Instant,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub fn configure(after: Option<Duration>) {
    AFTER_SECS.store(after.map_or(OFF, |d| d.as_secs()), Ordering::Relaxed);
}

pub fn configure_from(lookup: &dyn Fn(&str) -> Option<String>) -> Result<(), String> {
    let Some(raw) = lookup(ENV_EVAL_NOTICE).filter(|value| !value.is_empty()) else {
        return Ok(());
    };
    match raw.trim() {
        "off" | "0" => configure(None),
        text => match text.parse::<u64>() {
            Ok(secs) if secs < OFF => configure(Some(Duration::from_secs(secs))),
            _ => {
                return Err(format!(
                    "Error: {ENV_EVAL_NOTICE} requires a number of seconds or 'off'."
                ))
            }
        },
    }
    Ok(())
}

pub fn reset() {
    *lock(&STUCK) = None;
    *lock(&LIVE) = None;
    OWNER.store(0, Ordering::Release);
    LIVE_DONE.store(0, Ordering::Relaxed);
    AFTER_SECS.store(DEFAULT_AFTER_SECS, Ordering::Relaxed);
}

pub fn stuck() -> Option<String> {
    if let Some(text) = lock(&STUCK).clone() {
        return Some(text);
    }
    let live = lock(&LIVE);
    live.as_ref().map(|l| {
        describe(
            l.op,
            &l.place,
            LIVE_DONE.load(Ordering::Relaxed),
            l.total,
            l.started.elapsed(),
        )
    })
}

pub struct Watch {
    op: &'static str,
    done: u64,
    started: Option<Instant>,
    next: Duration,
    probed: bool,
    big: bool,
    blocked: bool,
    claimed: bool,
    place: String,
    total: Option<f64>,
}

impl Watch {
    #[inline]
    pub fn new(op: &'static str) -> Watch {
        Watch {
            op,
            done: 0,
            started: None,
            next: Duration::ZERO,
            probed: false,
            big: false,
            blocked: false,
            claimed: false,
            place: String::new(),
            total: None,
        }
    }

    #[inline]
    pub fn tick(&mut self, total: impl FnOnce() -> Option<f64>, place: impl FnOnce() -> String) {
        self.done += 1;
        if self.done & CHECK_MASK == 0 && !self.blocked {
            self.check(total, place);
        }
    }

    #[inline(never)]
    fn check(&mut self, total: impl FnOnce() -> Option<f64>, place: impl FnOnce() -> String) {
        let (started, elapsed) = match self.started {
            Some(started) => (started, started.elapsed()),
            None => {
                let now = Instant::now();
                self.started = Some(now);
                (now, Duration::ZERO)
            }
        };
        if !self.probed {
            self.probed = true;
            self.total = total();
            self.big = self.total.is_some_and(|t| t >= EARLY_TOTAL);
        }
        if !self.claimed {
            if !self.big && elapsed < ENGAGE_AFTER {
                return;
            }
            if !self.engage(place(), started) {
                return;
            }
            if self.big {
                self.emit(early_notice(
                    self.op,
                    &self.place,
                    self.total.unwrap_or(0.0),
                ));
            }
        }
        LIVE_DONE.store(self.done, Ordering::Relaxed);
        let after = AFTER_SECS.load(Ordering::Relaxed);
        if after == OFF {
            return;
        }
        if self.next.is_zero() {
            self.next = Duration::from_secs(after);
        }
        if elapsed >= self.next {
            let text = notice(self.op, &self.place, self.done, self.total, elapsed);
            self.emit(text);
            self.next = elapsed.max(Duration::from_secs(after)) * 2;
        }
    }

    fn engage(&mut self, place: String, started: Instant) -> bool {
        let me = ME.with(|id| *id);
        if OWNER
            .compare_exchange(0, me, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            self.blocked = true;
            return false;
        }
        self.claimed = true;
        self.place = place;
        LIVE_DONE.store(self.done, Ordering::Relaxed);
        *lock(&LIVE) = Some(Live {
            op: self.op,
            place: self.place.clone(),
            total: self.total,
            started,
        });
        true
    }

    fn emit(&self, text: String) {
        if AFTER_SECS.load(Ordering::Relaxed) != OFF {
            sink::eprintln(&text);
        }
    }

    fn release(&mut self, stopped: bool) {
        if !self.claimed {
            return;
        }
        self.claimed = false;
        if stopped {
            let elapsed = self
                .started
                .map_or(Duration::ZERO, |started| started.elapsed());
            *lock(&STUCK) = Some(describe(
                self.op,
                &self.place,
                self.done,
                self.total,
                elapsed,
            ));
        }
        *lock(&LIVE) = None;
        OWNER.store(0, Ordering::Release);
    }
}

impl Drop for Watch {
    #[inline]
    fn drop(&mut self) {
        if self.claimed {
            self.release(limits::stopped());
        }
    }
}

pub fn group(value: u64) -> String {
    let digits = value.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

fn count(value: f64) -> String {
    if value < 1.0e18 {
        group(value.round() as u64)
    } else {
        format!("{value:.3e}")
    }
}

pub fn span(seconds: f64) -> String {
    if seconds < 60.0 {
        format!("{seconds:.0} s")
    } else if seconds < 3600.0 {
        format!("{:.0} min", seconds / 60.0)
    } else if seconds < 86_400.0 {
        format!("{:.1} h", seconds / 3600.0)
    } else if seconds < 31_536_000.0 {
        format!("{:.1} days", seconds / 86_400.0)
    } else {
        "more than a year".to_string()
    }
}

fn progress(done: u64, total: Option<f64>) -> String {
    match total {
        Some(total) if total >= done as f64 && total > 0.0 => format!(
            "{} of {} candidates ({:.1}%)",
            group(done),
            count(total),
            done as f64 * 100.0 / total
        ),
        _ => format!("{} candidates", group(done)),
    }
}

fn describe(op: &str, place: &str, done: u64, total: Option<f64>, elapsed: Duration) -> String {
    format!(
        "{op} at {place}: {} after {}",
        progress(done, total),
        span(elapsed.as_secs_f64())
    )
}

fn notice(op: &str, place: &str, done: u64, total: Option<f64>, elapsed: Duration) -> String {
    let secs = elapsed.as_secs_f64().max(0.001);
    let rate = done as f64 / secs;
    let eta = match total {
        Some(total) if total > done as f64 && rate > 0.0 => format!(
            " Estimated time to finish: {}.",
            span((total - done as f64) / rate)
        ),
        _ => String::new(),
    };
    format!(
        "{NOTICE_PREFIX} slow evaluation. A {op} at {place} checked {} in {}. Speed: {} per second.{eta} This evaluation uses one thread. Use --tlcrs-max-time to stop the run.",
        progress(done, total),
        span(secs),
        group(rate as u64)
    )
}

fn early_notice(op: &str, place: &str, total: f64) -> String {
    format!(
        "{NOTICE_PREFIX} large evaluation. A {op} at {place} must check {} candidates. This evaluation uses one thread. Use --tlcrs-max-time to stop the run. Set {ENV_EVAL_NOTICE}=off to hide this notice.",
        count(total)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    static SERIAL: Mutex<()> = Mutex::new(());

    #[test]
    fn numbers_get_thousands_separators() {
        assert_eq!(group(0), "0");
        assert_eq!(group(999), "999");
        assert_eq!(group(1_000), "1,000");
        assert_eq!(group(25_937_424_601), "25,937,424,601");
    }

    #[test]
    fn spans_use_the_largest_fitting_unit() {
        assert_eq!(span(4.0), "4 s");
        assert_eq!(span(600.0), "10 min");
        assert_eq!(span(7_200.0), "2.0 h");
        assert_eq!(span(172_800.0), "2.0 days");
        assert_eq!(span(1.0e9), "more than a year");
    }

    #[test]
    fn the_notice_states_progress_speed_and_estimate() {
        let text = notice(
            "set filter",
            "line 3",
            1_000,
            Some(4_000.0),
            Duration::from_secs(10),
        );
        assert!(
            text.starts_with("tlc-rs notice: slow evaluation."),
            "{text}"
        );
        assert!(
            text.contains("1,000 of 4,000 candidates (25.0%) in 10 s"),
            "{text}"
        );
        assert!(text.contains("Speed: 100 per second."), "{text}");
        assert!(text.contains("Estimated time to finish: 30 s."), "{text}");
    }

    #[test]
    fn the_notice_without_a_total_has_no_estimate() {
        let text = notice("set map", "line 1", 50, None, Duration::from_secs(5));
        assert!(text.contains("checked 50 candidates in 5 s"), "{text}");
        assert!(!text.contains("Estimated"), "{text}");
    }

    #[test]
    fn the_early_notice_names_the_size_and_the_way_out() {
        let text = early_notice("set filter", "line 20", 25_937_424_601.0);
        assert!(
            text.contains("must check 25,937,424,601 candidates"),
            "{text}"
        );
        assert!(text.contains("--tlcrs-max-time"), "{text}");
        assert!(text.contains("TLCRS_EVAL_NOTICE=off"), "{text}");
    }

    #[test]
    fn the_environment_value_is_a_number_of_seconds_or_off() {
        let _serial = lock(&SERIAL);
        let with = |value: &'static str| move |_: &str| Some(value.to_string());
        assert!(configure_from(&with("12")).is_ok());
        assert_eq!(AFTER_SECS.load(Ordering::Relaxed), 12);
        assert!(configure_from(&with("off")).is_ok());
        assert_eq!(AFTER_SECS.load(Ordering::Relaxed), OFF);
        assert!(configure_from(&with("soon")).is_err());
        assert!(configure_from(&|_: &str| None).is_ok());
        reset();
        assert_eq!(AFTER_SECS.load(Ordering::Relaxed), DEFAULT_AFTER_SECS);
    }

    #[test]
    fn a_short_loop_never_reads_the_clock() {
        let _serial = lock(&SERIAL);
        reset();
        let mut watch = Watch::new("set map");
        for _ in 0..63 {
            watch.tick(|| Some(10.0), || "line 1".to_string());
        }
        assert!(watch.started.is_none());
        assert!(!watch.claimed);
        watch.tick(|| Some(10.0), || "line 1".to_string());
        assert!(watch.started.is_some());
        assert!(!watch.claimed);
    }

    #[test]
    fn a_small_loop_never_claims_the_slot() {
        let _serial = lock(&SERIAL);
        reset();
        let mut watch = Watch::new("set filter");
        for _ in 0..1_000 {
            watch.tick(|| Some(10.0), || "line 1".to_string());
        }
        assert!(!watch.claimed);
        assert!(stuck().is_none());
    }

    #[test]
    fn a_huge_loop_claims_the_slot_and_the_stop_records_where_it_was() {
        let _serial = lock(&SERIAL);
        reset();
        configure(None);
        let mut watch = Watch::new("set filter");
        for _ in 0..200 {
            watch.tick(|| Some(2.0e10), || "line 20".to_string());
        }
        assert!(watch.claimed);
        let live = stuck().expect("em andamento");
        assert!(live.starts_with("set filter at line 20: "), "{live}");
        let mut rival = Watch::new("set map");
        for _ in 0..200 {
            rival.tick(|| Some(2.0e10), || "line 9".to_string());
        }
        assert!(!rival.claimed && rival.blocked);
        watch.release(true);
        let kept = stuck().expect("registrado");
        assert!(kept.contains("200 of 20,000,000,000 candidates"), "{kept}");
        reset();
        assert!(stuck().is_none());
    }
}
