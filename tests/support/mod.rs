//! A sandboxed micmic for the end-to-end tests: its own config folder and a simulated
//! computer (`src/sim.rs`), so no test opens a mic, plays a sound or changes a login
//! item. Debug builds only; a release build has no simulation.

#![allow(dead_code)]

use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

pub const MIC_A: &str = "Sim Mic A";
pub const MIC_B: &str = "Sim Mic B";
pub const CABLE: &str = "BlackHole Sim";
pub const PHONES: &str = "Sim Headphones";
pub const ALL: &[(&str, &str)] = &[("in", MIC_A), ("in", MIC_B), ("out", CABLE), ("out", PHONES)];

pub struct Sandbox {
    pub root: PathBuf,
    pub speed: u32,
}

impl Sandbox {
    /// Two mics, a virtual cable and headphones; both mics hear a voice.
    pub fn new(tag: &str) -> Self {
        let root = std::env::temp_dir().join(format!("micmic-e2e-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("sim").join("mics")).unwrap();
        std::fs::create_dir_all(root.join("home")).unwrap();
        let s = Self { root, speed: 1 };
        s.devices(ALL);
        for m in [MIC_A, MIC_B] {
            s.hears(m, &voice(8.0));
        }
        // Nothing else runs until the binary shows it sees the simulated devices only.
        let seen = s.ok(&["devices"]);
        let names: Vec<&str> = seen
            .lines()
            .filter(|l| l.starts_with("  "))
            .map(|l| l.trim().trim_end_matches("[virtual]").trim())
            .collect();
        assert_eq!(names, [MIC_A, MIC_B, CABLE, PHONES], "not simulated:\n{seen}");
        s
    }

    pub fn sim(&self) -> PathBuf {
        self.root.join("sim")
    }

    /// micmic's config folder.
    pub fn dir(&self) -> PathBuf {
        self.root.join("config").join("micmic")
    }

    /// What is plugged in.
    pub fn devices(&self, list: &[(&str, &str)]) {
        let text: String = list.iter().map(|(k, n)| format!("{k} {n}\n")).collect();
        write_whole(&self.sim().join("devices"), text.as_bytes());
    }

    /// What `mic` hears in streams opened from now on.
    pub fn hears(&self, mic: &str, samples: &[f32]) {
        write_whole(&self.sim().join("mics").join(format!("{mic}.wav")), &wav(samples));
    }

    pub fn env(&self) -> Vec<(&'static str, String)> {
        let path = |p: PathBuf| p.to_string_lossy().into_owned();
        vec![
            ("MICMIC_SIM", path(self.sim())),
            ("MICMIC_SIM_SPEED", self.speed.to_string()),
            ("XDG_CONFIG_HOME", path(self.root.join("config"))),
            ("APPDATA", path(self.root.join("config"))),
            ("HOME", path(self.root.join("home"))),
        ]
    }

    pub fn command(&self, args: &[&str]) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_micmic"));
        c.args(args).envs(self.env()).stdin(Stdio::null());
        c
    }

    pub fn run(&self, args: &[&str]) -> Output {
        self.command(args).output().unwrap()
    }

    /// Stdout of a command that must succeed.
    pub fn ok(&self, args: &[&str]) -> String {
        let o = self.run(args);
        assert!(
            o.status.success(),
            "micmic {args:?}: {}{}",
            text(&o.stdout),
            text(&o.stderr)
        );
        text(&o.stdout)
    }

    /// Stderr of a command that must fail.
    pub fn fails(&self, args: &[&str]) -> String {
        let o = self.run(args);
        assert!(
            !o.status.success(),
            "micmic {args:?} succeeded: {}",
            text(&o.stdout)
        );
        text(&o.stderr)
    }

    pub fn json(&self, file: &str) -> Value {
        std::fs::read_to_string(self.dir().join(file))
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or(Value::Null)
    }

    pub fn config(&self) -> Value {
        self.json("config.json")
    }

    pub fn status(&self) -> Value {
        self.json("status.json")
    }

    /// Wait until the running micmic's status satisfies `want`.
    pub fn wait_status(&self, what: &str, want: impl Fn(&Value) -> bool) -> Value {
        wait(what, || Some(self.status()).filter(&want))
            .unwrap_or_else(|| panic!("{what}: status is {}\nlog:\n{}", self.status(), self.log()))
    }

    pub fn log(&self) -> String {
        std::fs::read_to_string(self.dir().join("micmic.log")).unwrap_or_default()
    }

    /// The samples played to `output` so far.
    pub fn played(&self, output: &str) -> Vec<f32> {
        std::fs::read(self.sim().join("out").join(format!("{output}.pcm")))
            .unwrap_or_default()
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| f32::from(i16::from_le_bytes(*b)) / 32767.0)
            .collect()
    }

    /// The loudest sample played to the cable in the next `ms`.
    pub fn peak_next(&self, output: &str, ms: u64) -> f32 {
        let from = self.played(output).len();
        std::thread::sleep(Duration::from_millis(ms));
        let all = self.played(output);
        assert!(all.len() > from, "nothing is being played to {output}");
        all[from..].iter().fold(0.0, |a, v| a.max(v.abs()))
    }
}

impl Drop for Sandbox {
    /// End any background run of this sandbox (never another micmic: its folder is its own).
    fn drop(&mut self) {
        if self.status()["pid"].is_number() {
            let _ = self.run(&["stop"]);
        }
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

pub fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

/// Poll for up to 15 s.
pub fn wait<T>(_what: &str, mut got: impl FnMut() -> Option<T>) -> Option<T> {
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(15) {
        if let Some(v) = got() {
            return Some(v);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    None
}

/// Write so that a reader never sees half a file.
fn write_whole(path: &Path, bytes: &[u8]) {
    let tmp = path.with_extension("new");
    std::fs::write(&tmp, bytes).unwrap();
    std::fs::rename(tmp, path).unwrap();
}

pub const SR: f32 = 48_000.0;

/// A voice-like signal: harmonics of 140 Hz in syllables (1.5 s of every 2 s) over
/// faint noise.
pub fn voice(secs: f32) -> Vec<f32> {
    let mut seed = 3u32;
    let mut phase = 0.0f64;
    (0..(SR * secs) as usize)
        .map(|i| {
            let t = i as f32 / SR;
            let f = 140.0 * (1.0 + 0.03 * (std::f32::consts::TAU * 0.7 * t).sin());
            phase = (phase + f64::from(f) / f64::from(SR)).fract();
            let mut v = 0.0;
            if t % 2.0 < 1.5 {
                let mut h = 1;
                while f * (h as f32) < 8000.0 {
                    v += (std::f32::consts::TAU * phase as f32 * h as f32).sin() / h as f32;
                    h += 1;
                }
                v *= 0.08;
            }
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            v + 0.0005 * ((seed >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0)
        })
        .collect()
}

/// A quiet room.
pub fn room(secs: f32) -> Vec<f32> {
    voice(2.0)[(SR * 1.55) as usize..(SR * 1.95) as usize]
        .iter()
        .copied()
        .cycle()
        .take((SR * secs) as usize)
        .collect()
}

pub fn wav(samples: &[f32]) -> Vec<u8> {
    let data = (samples.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + data as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    for v in [16u32, 1 | 1 << 16, 48_000, 96_000, 2 | 16 << 16] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data.to_le_bytes());
    for s in samples {
        out.extend_from_slice(&((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
    }
    out
}

#[cfg(unix)]
pub mod pty;
