//! Plain mode (`--plain` or `MICMIC_PLAIN`), for screen readers and dumb terminals:
//! ordinary lines, nothing redrawn, levels in words. The doctor and `run` ask here.

use std::sync::atomic::{AtomicBool, Ordering};

static ON: AtomicBool = AtomicBool::new(false);

/// `--plain` was given, or `MICMIC_PLAIN` is set to anything but `0` or nothing.
pub fn wanted(flag: bool, env: Option<&std::ffi::OsStr>) -> bool {
    flag || env.is_some_and(|v| !v.is_empty() && v != "0")
}

pub fn init(flag: bool) {
    let on = wanted(flag, std::env::var_os("MICMIC_PLAIN").as_deref());
    ON.store(on, Ordering::Relaxed);
}

pub fn on() -> bool {
    ON.load(Ordering::Relaxed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_flag_or_the_variable_turns_it_on() {
        let v = |s: &'static str| Some(std::ffi::OsStr::new(s));
        assert!(wanted(true, None));
        assert!(wanted(false, v("1")));
        assert!(!wanted(false, v("0")));
        assert!(!wanted(false, v("")));
        assert!(!wanted(false, None));
    }
}
