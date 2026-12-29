//! The real computer (or the simulated one under `MICMIC_SIM`). Streams live on
//! their own threads, so everything here can be shared between threads.

use super::{Audio, METER_SR, Meter, MicLevel, Monitor, Open, Runner, System};
use crate::autostart::{self, Login};
use crate::devices;
use crate::engine::{self, Control, MicDev, Shared};
use crate::error::AppError;
use crate::service::{self, Status};
use crate::store::Store;
use crate::take::Clip;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const SILENT_DB: f32 = -120.0;
/// Samples kept per mic for the spectrum.
const RECENT: usize = 4096;

fn mic_devices(mics: &[(usize, String)]) -> Vec<MicDev> {
    let host = devices::host();
    let inputs = devices::inputs(&host);
    mics.iter()
        .filter_map(|(cfg, name)| {
            devices::find(&inputs, name).map(|(_, d)| MicDev {
                cfg: *cfg,
                name: name.clone(),
                dev: d.clone(),
            })
        })
        .collect()
}

#[derive(Default)]
struct Heard {
    level: MicLevel,
    recent: Vec<f32>,
}

struct RealMeter {
    heard: Arc<Mutex<Vec<Heard>>>,
    stop: Arc<AtomicBool>,
    read: Arc<Mutex<Instant>>,
    alive: Arc<AtomicBool>,
}

/// A meter nobody has read for this long closes its mics (the window is gone).
const IDLE: Duration = Duration::from_secs(3);

impl Meter for RealMeter {
    fn alive(&self) -> bool {
        self.alive.load(Ordering::Relaxed)
    }

    fn levels(&self) -> Vec<MicLevel> {
        if let Ok(mut t) = self.read.lock() {
            *t = Instant::now();
        }
        self.heard
            .lock()
            .map(|h| h.iter().map(|m| m.level.clone()).collect())
            .unwrap_or_default()
    }

    fn recent(&self, mic: &str) -> Vec<f32> {
        self.heard
            .lock()
            .ok()
            .and_then(|h| h.iter().find(|m| m.level.name == mic).map(|m| m.recent.clone()))
            .unwrap_or_default()
    }
}

impl Drop for RealMeter {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

struct RealMonitor {
    tx: Sender<Control>,
    alive: Arc<AtomicBool>,
}

impl Monitor for RealMonitor {
    fn update(&self, control: &Control) {
        let _ = self.tx.send(control.clone());
    }

    fn alive(&self) -> bool {
        self.alive.load(Ordering::Relaxed)
    }
}

#[derive(Clone, Copy, Default)]
pub struct RealAudio;

impl Audio for RealAudio {
    fn inputs(&self) -> Vec<String> {
        crate::supervisor::real_inputs(&devices::host())
    }

    fn outputs(&self) -> Vec<String> {
        devices::outputs(&devices::host())
            .into_iter()
            .map(|(n, _)| n)
            .collect()
    }

    fn names(&self) -> Vec<String> {
        devices::names(&devices::host())
    }

    fn headphones(&self) -> Vec<String> {
        let found = devices::outputs(&devices::host());
        let names: Vec<String> = found.iter().map(|(n, _)| n.clone()).collect();
        devices::headphones(&names, &devices::worn(&found))
    }

    fn speakers(&self) -> Vec<String> {
        let outs: Vec<String> = devices::outputs(&devices::host())
            .into_iter()
            .map(|(n, _)| n)
            .collect();
        devices::speakers(&outs, &self.headphones())
    }

    fn meter(&self, mics: &[String]) -> Box<dyn Meter> {
        let heard = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let (out, done) = (heard.clone(), stop.clone());
        let read = Arc::new(Mutex::new(Instant::now()));
        let alive = Arc::new(AtomicBool::new(true));
        let (last, running) = (read.clone(), alive.clone());
        let wanted: Vec<(usize, String)> = mics.iter().cloned().enumerate().collect();
        std::thread::spawn(move || {
            let devs = mic_devices(&wanted);
            if let Ok(mut h) = out.lock() {
                *h = devs
                    .iter()
                    .map(|d| Heard {
                        level: MicLevel {
                            name: d.name.clone(),
                            rms_db: SILENT_DB,
                            peak_db: SILENT_DB,
                        },
                        recent: Vec::new(),
                    })
                    .collect();
            }
            // A mic that fails ends the meter; its levels drop to silence.
            let _ = engine::listen(&devs, METER_SR, |new| {
                if let Ok(mut h) = out.lock() {
                    for (m, x) in h.iter_mut().zip(new) {
                        if x.is_empty() {
                            continue;
                        }
                        m.level.rms_db = crate::dsp::rms_db(x).max(SILENT_DB);
                        let peak = x.iter().fold(0.0f32, |a, v| a.max(v.abs()));
                        m.level.peak_db = crate::dsp::db(peak).max(SILENT_DB);
                        m.recent.extend_from_slice(x);
                        let over = m.recent.len().saturating_sub(RECENT);
                        m.recent.drain(..over);
                    }
                }
                !done.load(Ordering::Relaxed) && last.lock().is_ok_and(|t| t.elapsed() < IDLE)
            });
            if let Ok(mut h) = out.lock() {
                for m in h.iter_mut() {
                    (m.level.rms_db, m.level.peak_db) = (SILENT_DB, SILENT_DB);
                }
            }
            running.store(false, Ordering::Relaxed);
        });
        Box::new(RealMeter {
            heard,
            stop,
            read,
            alive,
        })
    }

    fn record(
        &self,
        mics: &[(usize, String)],
        secs: f32,
        tick: &mut dyn FnMut(f32, f32, f32) -> bool,
    ) -> Result<Clip, String> {
        let devs = mic_devices(mics);
        if devs.is_empty() {
            return Err("none of the chosen mics is connected".into());
        }
        engine::record(&devs, secs, METER_SR, |at, levels| {
            let rms = levels.iter().map(|l| l.rms_db).fold(SILENT_DB, f32::max);
            let peak = levels.iter().map(|l| l.peak_db).fold(SILENT_DB, f32::max);
            tick(at, rms, peak)
        })
        .map_err(|e| e.to_string())
    }

    fn play(&self, phones: &str, x: &[f32], sr: f32, stop: &AtomicBool) -> Result<(), String> {
        let outs = devices::outputs(&devices::host());
        let (_, dev) = outs
            .iter()
            .find(|(n, _)| n == phones)
            .ok_or_else(|| format!("{phones} is not connected"))?;
        engine::play(dev, x, sr, || stop.load(Ordering::Relaxed))
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    fn hear(&self, control: &Control) -> Result<Box<dyn Monitor>, String> {
        let (tx, rx) = channel::<Control>();
        let (ready_tx, ready_rx) = channel::<Result<(), String>>();
        let alive = Arc::new(AtomicBool::new(true));
        let running = alive.clone();
        let control = control.clone();
        std::thread::spawn(move || {
            let host = devices::host();
            let shared = Shared::new(control.clone(), true);
            let (chosen, _) = crate::supervisor::mic_devs(&host, &control);
            let outs = devices::outputs(&host);
            let run = outs
                .iter()
                .find(|(n, _)| *n == control.out)
                .ok_or_else(|| format!("{} is not connected", control.out))
                .and_then(|(_, dev)| engine::start(&shared, chosen, dev.clone()).map_err(|e| e.to_string()));
            match run {
                Ok(_streams) => {
                    let _ = ready_tx.send(Ok(()));
                    // Ends when the monitor is dropped.
                    loop {
                        match rx.recv_timeout(Duration::from_millis(200)) {
                            Ok(c) => shared.set_control(c),
                            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                            Err(_) => break,
                        }
                        if shared.stream_failed.load(Ordering::Relaxed) {
                            break;
                        }
                    }
                }
                Err(e) => {
                    let _ = ready_tx.send(Err(e));
                }
            }
            running.store(false, Ordering::Relaxed);
        });
        ready_rx
            .recv_timeout(Duration::from_secs(5))
            .map_err(|_| "the headphones did not open".to_string())??;
        Ok(Box::new(RealMonitor { tx, alive }))
    }
}

/// Run a system command unless the computer is simulated.
fn run(cmd: &str, args: &[&str]) -> Result<(), String> {
    if crate::simulated().is_some() {
        service::note(&format!("simulated: {cmd} {}", args.join(" ")));
        return Ok(());
    }
    let ok = Command::new(cmd)
        .args(args)
        .status()
        .map_err(|e| format!("{cmd}: {e}"))?
        .success();
    ran(cmd, ok)
}

/// explorer.exe exits with 1 when it worked.
fn ran(cmd: &str, ok: bool) -> Result<(), String> {
    (ok || cmd == "explorer")
        .then_some(())
        .ok_or_else(|| format!("{cmd} failed"))
}

/// The program sudo runs to ask for the password in a window (`SUDO_ASKPASS`),
/// written into the user's own config folder.
#[cfg(target_os = "macos")]
fn askpass() -> std::io::Result<std::path::PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let path = Store::default_location().dir().join("askpass.sh");
    crate::store::write_atomic(
        &path,
        "#!/bin/sh\nexec osascript -e 'display dialog \"micmic installs the BlackHole audio driver. \
         Enter your Mac password.\" default answer \"\" with hidden answer' -e 'text returned of result'\n",
    )?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700))?;
    Ok(path)
}

#[derive(Clone, Copy, Default)]
pub struct RealSystem;

impl System for RealSystem {
    fn os(&self) -> &'static str {
        if cfg!(target_os = "macos") {
            "macos"
        } else if cfg!(windows) {
            "windows"
        } else {
            "linux"
        }
    }

    fn locale(&self) -> Option<String> {
        let env = ["LC_ALL", "LC_MESSAGES", "LANG"]
            .iter()
            .filter_map(|k| std::env::var(k).ok())
            .find(|v| !v.is_empty() && v != "C");
        // A window started from the desktop has no LANG: ask the system.
        let text = env.or_else(|| {
            if crate::simulated().is_some() {
                return None;
            }
            let (cmd, args): (&str, &[&str]) = match self.os() {
                "macos" => ("defaults", &["read", "-g", "AppleLocale"]),
                "windows" => ("powershell", &["-NoProfile", "-Command", "(Get-UICulture).Name"]),
                _ => return None,
            };
            let out = Command::new(cmd).args(args).output().ok()?;
            Some(String::from_utf8_lossy(&out.stdout).into_owned())
        })?;
        Some(text.trim().get(..2)?.to_lowercase())
    }

    fn pactl(&self) -> bool {
        crate::check::pactl_works()
    }

    fn login(&self) -> Result<Login, String> {
        autostart::state().map_err(|e| e.to_string())
    }

    fn set_login(&self, store: &Store, on: bool) -> Result<(), String> {
        if on {
            autostart::turn_on(store).map_err(|e| e.to_string())
        } else {
            autostart::turn_off(store).map(|_| ()).map_err(|e| e.to_string())
        }
    }

    fn install_driver(&self) -> Result<(), AppError> {
        if crate::simulated().is_some() {
            return Err(AppError::other("a simulated computer has no driver to install"));
        }
        #[cfg(target_os = "macos")]
        {
            let installed = || RealAudio.outputs().iter().any(|n| n.starts_with("BlackHole"));
            if crate::mac_mic::brew().is_none() && !installed() {
                return Err(AppError::new("E4", "Homebrew is not installed"));
            }
            let askpass = askpass().map_err(AppError::other)?;
            crate::mac_mic::install_and_create(&askpass)
                .map_err(|e| AppError::new(if installed() { "E6" } else { "E5" }, e))
        }
        #[cfg(windows)]
        {
            crate::win_mic::run(false, false).map_err(|e| {
                let cable = RealAudio.outputs().iter().any(|n| devices::is_cable(n));
                AppError::new(if cable { "E9" } else { "E8" }, e.to_string())
            })
        }
        #[cfg(target_os = "linux")]
        {
            crate::linux_mic::ensure().map_err(|e| {
                let found = Command::new("pactl").arg("--version").output().is_ok();
                AppError::new(if found { "E11" } else { "E10" }, e)
            })
        }
    }

    fn request_permission(&self) {
        // Opening a mic once makes the system ask.
        let audio = RealAudio;
        let meter = audio.meter(&audio.inputs());
        std::thread::sleep(Duration::from_millis(500));
        drop(meter);
    }

    fn open(&self, what: Open) -> Result<(), String> {
        let target = match what {
            Open::DriverPage => match self.os() {
                "macos" => "https://existential.audio/blackhole/",
                "windows" => "https://vb-audio.com/Cable/",
                _ => "https://pipewire.org/",
            }
            .to_string(),
            Open::SoundSettings => match self.os() {
                "macos" => "x-apple.systempreferences:com.apple.Sound-Settings.extension".into(),
                "windows" => "ms-settings:sound".into(),
                _ => return run("pavucontrol", &[]),
            },
            Open::LoginItems => match self.os() {
                "macos" => "x-apple.systempreferences:com.apple.LoginItems-Settings.extension".into(),
                "windows" => "ms-settings:startupapps".into(),
                _ => return run("gnome-session-properties", &[]),
            },
            Open::File(p) => p.display().to_string(),
        };
        match self.os() {
            "macos" => run("open", &[&target]),
            "windows" => run("explorer", &[&target]),
            _ => run("xdg-open", &[&target]),
        }
    }

    fn restart(&self) -> Result<(), String> {
        match self.os() {
            "macos" => run(
                "osascript",
                &["-e", "tell application \"System Events\" to restart"],
            ),
            "windows" => run("shutdown", &["/r", "/t", "0"]),
            _ => run("systemctl", &["reboot"]),
        }
    }
}

#[derive(Clone, Copy, Default)]
pub struct RealRunner;

impl Runner for RealRunner {
    fn status(&self, store: &Store) -> Option<Status> {
        service::status(store)
    }

    fn start(&self, store: &Store) -> Result<Status, String> {
        service::start(store).map_err(|e| e.to_string())
    }

    fn stop(&self, store: &Store) -> Result<bool, String> {
        service::stop(store).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_explorer_may_exit_with_a_failure_and_still_have_worked() {
        assert!(ran("explorer", false).is_ok());
        assert!(ran("open", false).is_err());
        assert!(ran("open", true).is_ok());
    }
}
