//! micmic's core: everything with no terminal and no window. The command line
//! (`src/main.rs`) and the desktop shell are thin layers over this crate; the desktop
//! shell uses `app::App`, one method per command of `docs/gui/spec/design.md`.

pub mod adaptive;
pub mod analyze;
pub mod app;
pub mod autostart;
pub mod check;
pub mod demand;
pub mod devices;
pub mod doctor;
pub mod draft;
pub mod dsp;
pub mod engine;
pub mod error;
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub mod linux_mic;
#[cfg(target_os = "macos")]
pub mod mac_mic;
pub mod options;
pub mod picker;
pub mod ports;
pub mod profile;
pub mod service;
#[cfg(debug_assertions)]
mod sim;
pub mod store;
pub mod supervisor;
pub mod take;
pub mod text;
#[cfg_attr(not(windows), allow(dead_code))]
pub mod win_mic;

/// The folder of the simulated computer of the end-to-end tests (`sim`), if one is in
/// use. Always `None` in a release build.
pub fn simulated() -> Option<std::path::PathBuf> {
    #[cfg(debug_assertions)]
    return sim::dir();
    #[cfg(not(debug_assertions))]
    None
}

/// Test-only allocator that counts allocations per thread, so tests can prove
/// the audio path does not allocate.
#[cfg(test)]
mod alloc_count {
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::cell::Cell;

    thread_local! {
        static COUNT: Cell<usize> = const { Cell::new(0) };
    }

    struct Counting;

    fn bump() {
        let _ = COUNT.try_with(|c| c.set(c.get() + 1));
    }

    // SAFETY: forwards every call unchanged to the system allocator.
    unsafe impl GlobalAlloc for Counting {
        unsafe fn alloc(&self, l: Layout) -> *mut u8 {
            bump();
            unsafe { System.alloc(l) }
        }
        unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
            unsafe { System.dealloc(p, l) }
        }
        unsafe fn realloc(&self, p: *mut u8, l: Layout, new: usize) -> *mut u8 {
            bump();
            unsafe { System.realloc(p, l, new) }
        }
    }

    #[global_allocator]
    static A: Counting = Counting;

    pub fn get() -> usize {
        COUNT.with(|c| c.get())
    }
}
