//! Is a call app recording from the virtual mic right now? While none is, a background
//! run keeps every mic closed. macOS 14.2 and newer can tell; elsewhere the answer is
//! unknown and the mics stay open.

use std::time::{Duration, Instant};

/// How long the mics stay open after the last app stopped recording: call apps close
/// and reopen their mic when settings change.
const LINGER: Duration = Duration::from_secs(5);

/// `Some(true)` while another program records from a virtual cable, `None` when the
/// system cannot say. Our own process does not count.
pub fn listening() -> Option<bool> {
    if let Some(sim) = crate::simulated() {
        return Some(!sim.join("idle").exists());
    }
    #[cfg(target_os = "macos")]
    return mac::listening();
    #[cfg(not(target_os = "macos"))]
    None
}

/// Turns `listening` into "keep the mics closed".
#[derive(Default)]
pub struct Gate {
    last: Option<Instant>,
}

impl Gate {
    pub fn idle(&mut self, listening: Option<bool>, now: Instant) -> bool {
        match listening {
            None => false,
            Some(true) => {
                self.last = Some(now);
                false
            }
            Some(false) => self.last.is_none_or(|t| now.duration_since(t) >= LINGER),
        }
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use crate::devices::is_cable;
    use std::ffi::{c_char, c_void};
    use std::ptr::null;

    #[repr(C)]
    struct Address {
        selector: u32,
        scope: u32,
        element: u32,
    }

    #[link(name = "CoreAudio", kind = "framework")]
    unsafe extern "C" {
        fn AudioObjectGetPropertyDataSize(
            object: u32,
            address: *const Address,
            qualifier_size: u32,
            qualifier: *const c_void,
            size: *mut u32,
        ) -> i32;
        fn AudioObjectGetPropertyData(
            object: u32,
            address: *const Address,
            qualifier_size: u32,
            qualifier: *const c_void,
            size: *mut u32,
            data: *mut c_void,
        ) -> i32;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFStringGetCString(text: *const c_void, to: *mut c_char, size: isize, enc: u32) -> u8;
        fn CFRelease(object: *const c_void);
    }

    const SYSTEM: u32 = 1;
    const GLOBAL: u32 = u32::from_be_bytes(*b"glob");
    const INPUT: u32 = u32::from_be_bytes(*b"inpt");
    const PROCESSES: u32 = u32::from_be_bytes(*b"prs#");
    const PID: u32 = u32::from_be_bytes(*b"ppid");
    const RUNNING_INPUT: u32 = u32::from_be_bytes(*b"piri");
    const DEVICES: u32 = u32::from_be_bytes(*b"pdv#");
    const NAME: u32 = u32::from_be_bytes(*b"lnam");
    const UTF8: u32 = 0x0800_0100;

    /// Read up to `buf` of a property; how many items were written.
    fn read<T>(object: u32, selector: u32, scope: u32, buf: &mut [T]) -> Option<usize> {
        let a = Address {
            selector,
            scope,
            element: 0,
        };
        let mut size = std::mem::size_of_val(buf) as u32;
        // SAFETY: `size` is the size of `buf`, which Core Audio writes at most.
        let status =
            unsafe { AudioObjectGetPropertyData(object, &a, 0, null(), &mut size, buf.as_mut_ptr().cast()) };
        (status == 0).then(|| size as usize / std::mem::size_of::<T>())
    }

    fn list(object: u32, selector: u32, scope: u32) -> Option<Vec<u32>> {
        let a = Address {
            selector,
            scope,
            element: 0,
        };
        let mut size = 0;
        // SAFETY: plain out parameter.
        if unsafe { AudioObjectGetPropertyDataSize(object, &a, 0, null(), &mut size) } != 0 {
            return None;
        }
        let mut ids = vec![0u32; size as usize / 4];
        let n = read(object, selector, scope, &mut ids)?;
        ids.truncate(n);
        Some(ids)
    }

    fn one(object: u32, selector: u32) -> u32 {
        let mut v = [0u32];
        read(object, selector, GLOBAL, &mut v).map_or(0, |_| v[0])
    }

    fn name(device: u32) -> String {
        let mut s = [null::<c_void>()];
        if read(device, NAME, GLOBAL, &mut s) != Some(1) || s[0].is_null() {
            return String::new();
        }
        let mut buf = [0 as c_char; 256];
        // SAFETY: `s[0]` is a CFString we own; `buf` is null-terminated on success.
        unsafe {
            let ok = CFStringGetCString(s[0], buf.as_mut_ptr(), buf.len() as isize, UTF8) != 0;
            CFRelease(s[0]);
            if !ok {
                return String::new();
            }
            std::ffi::CStr::from_ptr(buf.as_ptr())
                .to_string_lossy()
                .into_owned()
        }
    }

    pub fn listening() -> Option<bool> {
        let me = std::process::id();
        Some(list(SYSTEM, PROCESSES, GLOBAL)?.into_iter().any(|p| {
            one(p, RUNNING_INPUT) != 0
                && one(p, PID) != me
                && list(p, DEVICES, INPUT).is_some_and(|d| d.into_iter().any(|d| is_cable(&name(d))))
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mics_close_a_while_after_the_last_app_stops() {
        let t = Instant::now();
        let at = |s| t + Duration::from_secs(s);
        let mut g = Gate::default();
        assert!(g.idle(Some(false), at(0)), "nobody has recorded yet");
        assert!(!g.idle(Some(true), at(1)));
        assert!(!g.idle(Some(false), at(3)), "lingers");
        assert!(g.idle(Some(false), at(6)));
        assert!(!g.idle(None, at(7)), "unknown keeps the mics open");
    }

    /// By hand: `cargo test prints_who_listens -- --ignored --nocapture`.
    #[test]
    #[ignore = "asks the real audio system"]
    fn prints_who_listens() {
        println!("listening: {:?}", listening());
    }
}
