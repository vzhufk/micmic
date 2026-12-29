//! macOS: a virtual mic named "MicMic Virtual Device". It is a public aggregate device
//! over BlackHole (a separate GPL-3.0 program), made with Core Audio, so it needs no
//! admin password or Xcode. A driver cannot be renamed, so BlackHole stays listed too.
//!
//! The device outlives the process that made it. Every start makes it again if it is
//! gone. Audio MIDI Setup removes it (select it, press "-").
//!
//! Without BlackHole, a start from a terminal offers to install it with Homebrew.

use std::ffi::{CStr, c_char, c_void};
use std::io::{BufRead, Write};
use std::process::Command;
use std::ptr::null;
use std::time::Duration;

use crate::devices::{VIRTUAL_DEVICE, outputs};

const UID: &[u8] = b"audio.micmic.virtual-device\0";
/// BlackHole builds that can be wrapped: device name and device UID.
const CABLES: [(&str, &CStr); 2] = [
    ("BlackHole 2ch", c"BlackHole2ch_UID"),
    ("BlackHole 16ch", c"BlackHole16ch_UID"),
];

type Ref = *const c_void;

#[repr(C)]
struct Callbacks {
    _private: [u8; 0],
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFTypeDictionaryKeyCallBacks: Callbacks;
    static kCFTypeDictionaryValueCallBacks: Callbacks;
    static kCFTypeArrayCallBacks: Callbacks;
    fn CFStringCreateWithCString(alloc: Ref, text: *const c_char, encoding: u32) -> Ref;
    fn CFNumberCreate(alloc: Ref, kind: isize, value: *const c_void) -> Ref;
    fn CFArrayCreate(alloc: Ref, values: *const Ref, n: isize, cb: *const Callbacks) -> Ref;
    fn CFDictionaryCreate(
        alloc: Ref,
        keys: *const Ref,
        values: *const Ref,
        n: isize,
        key_cb: *const Callbacks,
        value_cb: *const Callbacks,
    ) -> Ref;
    fn CFRelease(object: Ref);
}

#[link(name = "CoreAudio", kind = "framework")]
unsafe extern "C" {
    fn AudioHardwareCreateAggregateDevice(description: Ref, id: *mut u32) -> i32;
}

const UTF8: u32 = 0x0800_0100;
const CF_INT: isize = 9;

/// What it takes to have the device, given the output names there are.
#[derive(Debug, PartialEq)]
enum Step {
    Ready,
    /// Wrap the BlackHole with this UID.
    Wrap(&'static CStr),
    Install,
}

fn step<S: AsRef<str>>(outs: &[S]) -> Step {
    let has = |w: &str| outs.iter().any(|n| n.as_ref() == w);
    if has(VIRTUAL_DEVICE) {
        return Step::Ready;
    }
    CABLES
        .iter()
        .find(|(name, _)| has(name))
        .map_or(Step::Install, |(_, uid)| Step::Wrap(uid))
}

/// What `ensure` does about it.
#[derive(Debug, PartialEq)]
enum Action {
    Nothing,
    Wrap(&'static CStr),
    Install,
}

fn action<S: AsRef<str>>(outs: &[S], may_install: bool) -> Action {
    match step(outs) {
        Step::Ready => Action::Nothing,
        Step::Wrap(uid) => Action::Wrap(uid),
        // Another virtual cable (the script's "MicMic", say) will do as it is.
        Step::Install if outs.iter().any(|n| crate::devices::is_cable(n.as_ref())) => Action::Nothing,
        Step::Install if may_install => Action::Install,
        Step::Install => Action::Nothing,
    }
}

fn names() -> Vec<String> {
    outputs(&crate::devices::host())
        .into_iter()
        .map(|(n, _)| n)
        .collect()
}

/// # Safety
/// `text` must be NUL-terminated.
unsafe fn string(text: &[u8]) -> Ref {
    unsafe { CFStringCreateWithCString(null(), text.as_ptr().cast(), UTF8) }
}

/// A dictionary that owns its values: the caller's references are released here.
///
/// # Safety
/// Every key is NUL-terminated and every value is a live Core Foundation object.
unsafe fn dictionary(entries: &[(&[u8], Ref)]) -> Ref {
    unsafe {
        let keys: Vec<Ref> = entries.iter().map(|(k, _)| string(k)).collect();
        let values: Vec<Ref> = entries.iter().map(|(_, v)| *v).collect();
        let d = CFDictionaryCreate(
            null(),
            keys.as_ptr(),
            values.as_ptr(),
            entries.len() as isize,
            &raw const kCFTypeDictionaryKeyCallBacks,
            &raw const kCFTypeDictionaryValueCallBacks,
        );
        keys.into_iter().chain(values).for_each(|r| CFRelease(r));
        d
    }
}

fn create(cable: &CStr) -> Result<(), String> {
    let cable = cable.to_bytes_with_nul();
    let name = format!("{VIRTUAL_DEVICE}\0");
    let public: i32 = 0;
    // SAFETY: the keys and strings are NUL-terminated, the objects are passed on with
    // one reference each, and `id` is a valid place to write.
    let status = unsafe {
        let sub = dictionary(&[(b"uid\0", string(cable))]);
        let subs = CFArrayCreate(null(), &sub, 1, &raw const kCFTypeArrayCallBacks);
        CFRelease(sub);
        let description = dictionary(&[
            (b"name\0", string(name.as_bytes())),
            (b"uid\0", string(UID)),
            (b"master\0", string(cable)),
            (b"subdevices\0", subs),
            (
                b"private\0",
                CFNumberCreate(null(), CF_INT, (&raw const public).cast()),
            ),
        ]);
        let mut id = 0;
        let status = AudioHardwareCreateAggregateDevice(description, &mut id);
        CFRelease(description);
        status
    };
    if status != 0 {
        return Err(format!("could not create {VIRTUAL_DEVICE} (Core Audio {status})"));
    }
    // Core Audio lists a new device a moment later.
    for _ in 0..40 {
        if step(&names()) == Step::Ready {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Err(format!(
        "{VIRTUAL_DEVICE} was created but is not listed yet: try again"
    ))
}

/// Ask, then install BlackHole with Homebrew (it asks for the admin password).
fn install() -> Result<(), String> {
    const BY_HAND: &str = "Install BlackHole 2ch (existential.audio/blackhole), then run micmic again.";
    print!(
        "No virtual mic found. micmic needs BlackHole (GPL-3.0, a separate audio driver).\n\
         Install it now with `brew install --cask blackhole-2ch`? It asks for your password. [y/N] "
    );
    let _ = std::io::stdout().flush();
    let mut answer = String::new();
    let _ = std::io::stdin().lock().read_line(&mut answer);
    if !matches!(answer.trim(), "y" | "Y" | "yes") {
        return Err(format!("Not installed. {BY_HAND}"));
    }
    match Command::new("brew")
        .args(["install", "--cask", "blackhole-2ch"])
        .status()
    {
        Ok(s) if s.success() => Ok(()),
        Ok(_) => Err(format!("brew could not install it. {BY_HAND}")),
        Err(_) => Err(format!("Homebrew not found. {BY_HAND}")),
    }
}

/// Make sure the device exists. `may_install`: a person is at the terminal.
pub fn ensure(may_install: bool) -> Result<(), String> {
    // A simulated computer has no Core Audio and no Homebrew.
    if crate::simulated().is_some() {
        return Ok(());
    }
    match action(&names(), may_install) {
        Action::Nothing => Ok(()),
        Action::Wrap(cable) => create(cable),
        Action::Install => {
            install()?;
            for _ in 0..100 {
                if let Step::Wrap(cable) = step(&names()) {
                    return create(cable);
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            Err("BlackHole is installed but not listed yet: restart the Mac, then run micmic again.".into())
        }
    }
}

/// Homebrew, also for an app started from the desktop (its PATH has no Homebrew).
pub fn brew() -> Option<std::path::PathBuf> {
    ["/opt/homebrew/bin/brew", "/usr/local/bin/brew"]
        .iter()
        .map(std::path::PathBuf::from)
        .find(|p| p.is_file())
}

/// The install for the desktop app, where the button is the consent: no question on
/// the terminal, and sudo asks for the password through `askpass`. Then makes the
/// MicMic device.
pub fn install_and_create(askpass: &std::path::Path) -> Result<(), String> {
    if crate::simulated().is_some() {
        return Ok(());
    }
    if matches!(step(&names()), Step::Install) {
        let brew = brew().ok_or("Homebrew not found")?;
        let ok = Command::new(brew)
            .args(["install", "--cask", "blackhole-2ch"])
            .env("SUDO_ASKPASS", askpass)
            .stdin(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        if !ok {
            return Err("brew could not install BlackHole".into());
        }
    }
    for _ in 0..100 {
        match step(&names()) {
            Step::Wrap(cable) => return create(cable),
            Step::Ready => return Ok(()),
            Step::Install => std::thread::sleep(Duration::from_millis(100)),
        }
    }
    Err("BlackHole is installed but not listed yet: restart the Mac.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wraps_blackhole_or_asks_for_it() {
        assert_eq!(step(&["Speakers"]), Step::Install);
        assert_eq!(
            step(&["Speakers", "BlackHole 2ch"]),
            Step::Wrap(c"BlackHole2ch_UID")
        );
        assert_eq!(step(&["BlackHole 2ch", VIRTUAL_DEVICE]), Step::Ready);
    }

    #[test]
    fn installs_only_on_a_first_run_with_someone_at_the_terminal() {
        assert_eq!(action(&["Speakers"], true), Action::Install);
        assert_eq!(
            action(&["Speakers"], false),
            Action::Nothing,
            "background: never asks"
        );
        assert_eq!(
            action(&["Speakers", "MicMic"], true),
            Action::Nothing,
            "another cable"
        );
        assert_eq!(action(&[VIRTUAL_DEVICE], true), Action::Nothing);
        assert_eq!(
            action(&["BlackHole 16ch"], false),
            Action::Wrap(c"BlackHole16ch_UID")
        );
    }

    #[test]
    #[ignore = "changes this Mac's audio devices"]
    fn makes_the_device_here() {
        ensure(false).unwrap();
        assert_eq!(step(&names()), Step::Ready);
    }
}
