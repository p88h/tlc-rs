use std::sync::OnceLock;

pub const APPLE_FALLBACK: usize = 8;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Level {
    pub name: Option<String>,
    pub cpus: usize,
}

pub fn derive(levels: &[Level], available: usize, apple_silicon: bool) -> usize {
    let available = available.max(1);
    let fast = if levels.iter().all(|level| level.name.is_some()) {
        levels
            .iter()
            .filter(|level| !is_efficiency(level.name.as_deref()))
            .map(|level| level.cpus)
            .sum()
    } else {
        levels.first().map_or(0, |level| level.cpus)
    };
    match fast {
        0 if apple_silicon => APPLE_FALLBACK.min(available),
        0 => available,
        count => count.min(available),
    }
}

fn is_efficiency(name: Option<&str>) -> bool {
    name.is_some_and(|name| name.to_ascii_lowercase().contains("efficien"))
}

pub fn clamp_to(pool: usize, cap: usize) -> usize {
    pool.clamp(1, cap.max(1))
}

pub fn clamp(pool: usize) -> usize {
    clamp_to(pool, cap())
}

pub fn available() -> usize {
    std::thread::available_parallelism().map_or(1, |count| count.get())
}

pub fn cap() -> usize {
    static CAP: OnceLock<usize> = OnceLock::new();
    *CAP.get_or_init(|| {
        derive(
            &levels(),
            available(),
            cfg!(all(target_os = "macos", target_arch = "aarch64")),
        )
    })
}

#[cfg(target_os = "macos")]
fn levels() -> Vec<Level> {
    let count = sysctl::int("hw.nperflevels").unwrap_or(0).min(16);
    let mut levels = Vec::with_capacity(count);
    for index in 0..count {
        let Some(cpus) = sysctl::int(&format!("hw.perflevel{index}.logicalcpu")) else {
            return Vec::new();
        };
        let name = sysctl::text(&format!("hw.perflevel{index}.name"));
        levels.push(Level { name, cpus });
    }
    levels
}

#[cfg(not(target_os = "macos"))]
fn levels() -> Vec<Level> {
    Vec::new()
}

#[cfg(target_os = "macos")]
mod sysctl {
    use std::ffi::{c_char, c_int, c_void, CString};

    extern "C" {
        fn sysctlbyname(
            name: *const c_char,
            oldp: *mut c_void,
            oldlenp: *mut usize,
            newp: *mut c_void,
            newlen: usize,
        ) -> c_int;
    }

    fn read(name: &str, buffer: &mut [u8]) -> Option<usize> {
        let name = CString::new(name).ok()?;
        let mut length = buffer.len();
        let status = unsafe {
            sysctlbyname(
                name.as_ptr(),
                buffer.as_mut_ptr().cast(),
                &mut length,
                std::ptr::null_mut(),
                0,
            )
        };
        (status == 0 && length <= buffer.len()).then_some(length)
    }

    pub(super) fn int(name: &str) -> Option<usize> {
        let mut buffer = [0_u8; 4];
        let length = read(name, &mut buffer)?;
        let value = i32::from_ne_bytes(buffer);
        (length == 4 && value > 0).then_some(value as usize)
    }

    pub(super) fn text(name: &str) -> Option<String> {
        let mut buffer = [0_u8; 64];
        let length = read(name, &mut buffer)?;
        let bytes = buffer[..length].split(|byte| *byte == 0).next()?;
        String::from_utf8(bytes.to_vec()).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn level(name: &str, cpus: usize) -> Level {
        Level {
            name: Some(name.to_string()),
            cpus,
        }
    }

    #[test]
    fn an_m2_max_keeps_its_eight_performance_cores() {
        let levels = [level("Performance", 8), level("Efficiency", 4)];
        assert_eq!(derive(&levels, 12, true), 8);
    }

    #[test]
    fn a_machine_with_more_performance_cores_lifts_the_cap() {
        let ultra = [level("Performance", 16), level("Efficiency", 8)];
        assert_eq!(derive(&ultra, 24, true), 16);
        let m4_max = [level("Performance", 12), level("Efficiency", 4)];
        assert_eq!(derive(&m4_max, 16, true), 12);
    }

    #[test]
    fn levels_without_efficiency_cores_all_count() {
        let m5_pro = [level("Super", 6), level("Performance", 12)];
        assert_eq!(derive(&m5_pro, 18, true), 18);
        let single = [level("Performance", 10)];
        assert_eq!(derive(&single, 10, true), 10);
    }

    #[test]
    fn a_level_without_a_name_counts_only_the_first_level() {
        let levels = [
            Level {
                name: None,
                cpus: 8,
            },
            level("Efficiency", 4),
        ];
        assert_eq!(derive(&levels, 12, true), 8);
    }

    #[test]
    fn apple_silicon_without_levels_uses_eight() {
        assert_eq!(derive(&[], 12, true), APPLE_FALLBACK);
        assert_eq!(derive(&[], 4, true), 4);
        assert_eq!(derive(&[level("Efficiency", 4)], 12, true), APPLE_FALLBACK);
    }

    #[test]
    fn other_machines_use_the_available_cpus() {
        assert_eq!(derive(&[], 16, false), 16);
        assert_eq!(derive(&[], 64, false), 64);
        assert_eq!(derive(&[], 0, false), 1);
    }

    #[test]
    fn the_cap_never_passes_the_available_cpus() {
        let levels = [level("Performance", 16)];
        assert_eq!(derive(&levels, 6, true), 6);
    }

    #[test]
    fn a_pool_at_or_below_the_cap_is_unchanged_and_a_bigger_one_is_cut() {
        for cap in [1, 6, 8, 12, 16, 64] {
            for pool in 1..=cap {
                assert_eq!(clamp_to(pool, cap), pool, "pool {pool} cap {cap}");
            }
            assert_eq!(clamp_to(cap + 1, cap), cap);
            assert_eq!(clamp_to(cap * 4, cap), cap);
        }
        assert_eq!(clamp_to(0, 8), 1);
        assert_eq!(
            clamp_to(16, 16),
            16,
            "-workers 16 on 16 CPUs runs 16 threads"
        );
    }

    #[test]
    fn this_machine_has_a_cap_between_one_and_its_cpus() {
        let cap = cap();
        assert!(cap >= 1 && cap <= available(), "cap {cap}");
        assert_eq!(clamp(1), 1);
        assert_eq!(clamp(cap), cap);
    }
}
