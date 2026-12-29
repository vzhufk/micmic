//! A pretend computer for tests of the use cases: no device is ever opened.

use super::{Audio, Meter, MicLevel, Monitor, Open, Runner, System};
use crate::autostart::Login;
use crate::engine::Control;
use crate::error::AppError;
use crate::service::{self, MicLayer, Status};
use crate::store::Store;
use crate::take::Clip;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Default)]
pub struct FakeAudio {
    pub inputs: Mutex<Vec<String>>,
    pub outputs: Mutex<Vec<String>>,
    pub headphones: Mutex<Vec<String>>,
    pub speakers: Mutex<Vec<String>>,
    /// Level every meter reads, dBFS.
    pub level_db: Mutex<f32>,
    /// What the next recordings return, in order (mono, 48 kHz).
    pub takes: Mutex<VecDeque<Vec<f32>>>,
    /// Sample counts of what was played.
    pub played: Mutex<Vec<(String, usize)>>,
    pub hearing: Arc<Mutex<Option<Control>>>,
    /// Meters opened so far, and how many are open now.
    pub meters: AtomicUsize,
    pub open_meters: Arc<AtomicUsize>,
    /// Meters close themselves at once, as when a mic fails.
    pub meter_fails: AtomicBool,
}

impl FakeAudio {
    /// Two mics, a virtual cable and headphones.
    pub fn typical() -> Self {
        let s = |v: &[&str]| Mutex::new(v.iter().map(|x| x.to_string()).collect::<Vec<_>>());
        Self {
            inputs: s(&["Desk Mic", "Webcam Mic"]),
            outputs: s(&["BlackHole 2ch", "Headphones"]),
            headphones: s(&["Headphones"]),
            level_db: Mutex::new(-22.0),
            ..Default::default()
        }
    }
}

struct FakeMeter(Vec<MicLevel>, bool, Arc<AtomicUsize>);

impl Drop for FakeMeter {
    fn drop(&mut self) {
        self.2.fetch_sub(1, Ordering::Relaxed);
    }
}

impl Meter for FakeMeter {
    fn alive(&self) -> bool {
        self.1
    }

    fn levels(&self) -> Vec<MicLevel> {
        self.0.clone()
    }

    fn recent(&self, _: &str) -> Vec<f32> {
        (0..4096)
            .map(|i| (i as f32 * 2.0 * std::f32::consts::PI * 1000.0 / 48_000.0).sin() * 0.3)
            .collect()
    }
}

struct FakeMonitor(Arc<Mutex<Option<Control>>>);

impl Monitor for FakeMonitor {
    fn update(&self, control: &Control) {
        *lock(&self.0) = Some(control.clone());
    }

    fn alive(&self) -> bool {
        true
    }
}

impl Drop for FakeMonitor {
    fn drop(&mut self) {
        *lock(&self.0) = None;
    }
}

impl Audio for FakeAudio {
    fn inputs(&self) -> Vec<String> {
        lock(&self.inputs).clone()
    }

    fn outputs(&self) -> Vec<String> {
        lock(&self.outputs).clone()
    }

    fn names(&self) -> Vec<String> {
        let mut v = self.inputs();
        v.extend(self.outputs());
        v
    }

    fn headphones(&self) -> Vec<String> {
        lock(&self.headphones).clone()
    }
    fn speakers(&self) -> Vec<String> {
        lock(&self.speakers).clone()
    }

    fn meter(&self, mics: &[String]) -> Box<dyn Meter> {
        let db = *lock(&self.level_db);
        self.meters.fetch_add(1, Ordering::Relaxed);
        self.open_meters.fetch_add(1, Ordering::Relaxed);
        Box::new(FakeMeter(
            mics.iter()
                .map(|n| MicLevel {
                    name: n.clone(),
                    rms_db: db,
                    peak_db: db + 9.0,
                })
                .collect(),
            !self.meter_fails.load(Ordering::Relaxed),
            self.open_meters.clone(),
        ))
    }

    fn record(
        &self,
        mics: &[(usize, String)],
        _secs: f32,
        tick: &mut dyn FnMut(f32, f32, f32) -> bool,
    ) -> Result<Clip, String> {
        let x = lock(&self.takes)
            .pop_front()
            .ok_or("a mic stopped while recording")?;
        tick(x.len() as f32 / 48_000.0, -20.0, -10.0);
        Ok(Clip {
            mics: mics.iter().map(|_| x.clone()).collect(),
            names: mics.iter().map(|m| m.1.clone()).collect(),
            sr: 48_000.0,
            rates: mics.iter().map(|_| 48_000).collect(),
        })
    }

    fn play(&self, phones: &str, x: &[f32], _sr: f32, _stop: &AtomicBool) -> Result<(), String> {
        lock(&self.played).push((phones.into(), x.len()));
        Ok(())
    }

    fn hear(&self, control: &Control) -> Result<Box<dyn Monitor>, String> {
        *lock(&self.hearing) = Some(control.clone());
        Ok(Box::new(FakeMonitor(self.hearing.clone())))
    }
}

pub struct FakeSystem {
    pub os: &'static str,
    pub locale: Option<String>,
    pub login: Mutex<Login>,
    pub login_fails: AtomicBool,
    pub install: Mutex<Result<(), AppError>>,
    pub opened: Mutex<Vec<Open>>,
    pub restarts: Mutex<usize>,
}

impl Default for FakeSystem {
    fn default() -> Self {
        Self {
            os: "macos",
            locale: Some("de".into()),
            login: Mutex::new(Login::Off),
            login_fails: AtomicBool::new(false),
            install: Mutex::new(Ok(())),
            opened: Mutex::new(Vec::new()),
            restarts: Mutex::new(0),
        }
    }
}

impl System for FakeSystem {
    fn os(&self) -> &'static str {
        self.os
    }

    fn locale(&self) -> Option<String> {
        self.locale.clone()
    }

    fn pactl(&self) -> bool {
        false
    }

    fn login(&self) -> Result<Login, String> {
        Ok(lock(&self.login).clone())
    }

    fn set_login(&self, _: &Store, on: bool) -> Result<(), String> {
        if self.login_fails.load(std::sync::atomic::Ordering::Relaxed) {
            return Err("refused".into());
        }
        *lock(&self.login) = if on { Login::On } else { Login::Off };
        Ok(())
    }

    fn install_driver(&self) -> Result<(), AppError> {
        lock(&self.install).clone()
    }

    fn request_permission(&self) {}

    fn open(&self, what: Open) -> Result<(), String> {
        lock(&self.opened).push(what);
        Ok(())
    }

    fn restart(&self) -> Result<(), String> {
        *lock(&self.restarts) += 1;
        Ok(())
    }
}

/// A run that takes up config.json at once.
#[derive(Default)]
pub struct FakeRunner {
    pub running: AtomicBool,
    pub fails: AtomicBool,
    /// Loudness the pretend run hears, dBFS.
    pub deaf: AtomicBool,
}

impl Runner for FakeRunner {
    fn status(&self, store: &Store) -> Option<Status> {
        if !self.running.load(std::sync::atomic::Ordering::Relaxed) {
            return None;
        }
        let c = store.load_control();
        let fixed = c.mics.get(c.fixed).map(|m| m.name.clone()).unwrap_or_default();
        Some(Status {
            pid: 1,
            updated: service::now() + 1,
            started: service::now().saturating_sub(10),
            output: if c.out.is_empty() {
                "BlackHole 2ch".into()
            } else {
                c.out.clone()
            },
            mode: if c.blend {
                "overlay"
            } else if c.auto {
                "auto"
            } else {
                "fixed"
            }
            .into(),
            mic: fixed,
            profile: c.profile.clone(),
            mic_profiles: c
                .mics
                .iter()
                .filter(|m| m.voice)
                .map(|m| MicLayer {
                    mic: m.name.clone(),
                    ..Default::default()
                })
                .collect(),
            in_db: if self.deaf.load(std::sync::atomic::Ordering::Relaxed) {
                -120.0
            } else {
                -20.0
            },
            bypass: c.bypass,
            muted: c.muted,
            ..Default::default()
        })
    }

    fn start(&self, store: &Store) -> Result<Status, String> {
        if self.fails.load(std::sync::atomic::Ordering::Relaxed) {
            return Err("micmic did not start within 5 s".into());
        }
        self.running.store(true, std::sync::atomic::Ordering::Relaxed);
        self.status(store).ok_or_else(|| "no status".into())
    }

    fn stop(&self, _: &Store) -> Result<bool, String> {
        Ok(self.running.swap(false, std::sync::atomic::Ordering::Relaxed))
    }
}
