use std::sync::OnceLock;

use tla_check::threads::{self, Level};

pub fn thread_cap() -> usize {
    static CAP: OnceLock<usize> = OnceLock::new();
    *CAP.get_or_init(|| {
        threads::derive(
            &system::levels(),
            threads::available(),
            cfg!(all(target_os = "macos", target_arch = "aarch64")),
        )
    })
}

#[cfg(target_os = "macos")]
mod system {
    use std::ffi::{c_char, c_int, c_void, CString};

    use super::Level;

    const MAX_LEVELS: usize = 16;

    extern "C" {
        fn sysctlbyname(
            name: *const c_char,
            oldp: *mut c_void,
            oldlenp: *mut usize,
            newp: *mut c_void,
            newlen: usize,
        ) -> c_int;
    }

    pub fn levels() -> Vec<Level> {
        let count = int("hw.nperflevels").unwrap_or(0).min(MAX_LEVELS);
        let mut levels = Vec::with_capacity(count);
        for index in 0..count {
            let Some(cpus) = int(&format!("hw.perflevel{index}.logicalcpu")) else {
                return Vec::new();
            };
            let name = text(&format!("hw.perflevel{index}.name"));
            levels.push(Level { name, cpus });
        }
        levels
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

    fn int(name: &str) -> Option<usize> {
        let mut buffer = [0_u8; 4];
        let length = read(name, &mut buffer)?;
        let value = i32::from_ne_bytes(buffer);
        (length == 4 && value > 0).then_some(value as usize)
    }

    fn text(name: &str) -> Option<String> {
        let mut buffer = [0_u8; 64];
        let length = read(name, &mut buffer)?;
        let bytes = buffer[..length].split(|byte| *byte == 0).next()?;
        String::from_utf8(bytes.to_vec()).ok()
    }
}

#[cfg(not(target_os = "macos"))]
mod system {
    use super::Level;

    pub fn levels() -> Vec<Level> {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_machine_has_a_cap_between_one_and_its_cpus() {
        let cap = thread_cap();
        assert!(cap >= 1 && cap <= threads::available(), "cap {cap}");
        assert_eq!(threads::clamp_to(1, cap), 1);
        assert_eq!(threads::clamp_to(cap, cap), cap);
    }

    #[test]
    fn other_systems_keep_the_library_default() {
        if !cfg!(target_os = "macos") {
            assert_eq!(thread_cap(), threads::default_cap());
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn the_probe_reads_levels_with_cpus() {
        let levels = system::levels();
        assert!(levels.len() <= 16);
        assert!(levels.iter().all(|level| level.cpus >= 1));
        assert!(levels.iter().map(|level| level.cpus).sum::<usize>() <= threads::available());
    }
}
