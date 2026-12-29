//! A simulated computer for the end-to-end tests (`tests/e2e.rs`): debug builds only,
//! and only while `MICMIC_SIM` names a folder. Release builds compile none of it.
//!
//! In that folder:
//! - `devices`: one `in NAME` or `out NAME` per line, read again on every listing, so
//!   a test can plug devices in and out.
//! - `mics/NAME.wav`: what that mic hears (16-bit mono 48 kHz), looped from the start
//!   of each stream; silence without it.
//! - `idle`: while it exists, no call app records from the cable (`demand`).
//! - `stall`: while it exists the mics deliver nothing (a gap).
//! - `out/NAME.pcm`: what was played there (16-bit mono 48 kHz).
//! - the login item and `launchctl` / registry calls (`autostart`), instead of the
//!   system's.
//!
//! `MICMIC_SIM_SPEED=N` runs the audio clock N times faster.

use cpal::platform::{CustomDevice, CustomHost, CustomStream};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const SR: u32 = 48_000;
const BLOCK: usize = 480;
/// Most output kept, bytes.
const KEEP: u64 = 20 << 20;

/// The simulated computer's folder, when there is one.
pub fn dir() -> Option<PathBuf> {
    std::env::var_os("MICMIC_SIM").map(PathBuf::from)
}

pub fn host() -> Option<cpal::Host> {
    dir().map(|d| CustomHost::from_host(Host(d)).into())
}

fn listed(dir: &Path, kind: &str) -> Vec<String> {
    std::fs::read_to_string(dir.join("devices"))
        .unwrap_or_default()
        .lines()
        .filter_map(|l| l.strip_prefix(kind)?.strip_prefix(' '))
        .map(str::to_string)
        .collect()
}

struct Host(PathBuf);

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Device {
    dir: PathBuf,
    name: String,
    input: bool,
}

impl Host {
    fn list(&self, input: bool) -> impl Iterator<Item = Device> + use<> {
        let dir = self.0.clone();
        listed(&dir, if input { "in" } else { "out" })
            .into_iter()
            .map(move |name| Device {
                dir: dir.clone(),
                name,
                input,
            })
    }
}

impl HostTrait for Host {
    type Devices = std::vec::IntoIter<CustomDevice>;
    type Device = CustomDevice;

    fn is_available() -> bool {
        true
    }
    fn devices(&self) -> Result<Self::Devices, cpal::Error> {
        let all: Vec<CustomDevice> = self
            .list(true)
            .chain(self.list(false))
            .map(CustomDevice::from_device)
            .collect();
        Ok(all.into_iter())
    }
    fn default_input_device(&self) -> Option<Self::Device> {
        self.list(true).next().map(CustomDevice::from_device)
    }
    fn default_output_device(&self) -> Option<Self::Device> {
        self.list(false).next().map(CustomDevice::from_device)
    }
}

fn range() -> cpal::SupportedStreamConfigRange {
    cpal::SupportedStreamConfigRange::new(
        1,
        SR,
        SR,
        cpal::SupportedBufferSize::Unknown,
        cpal::SampleFormat::F32,
    )
}

fn config(input: bool, want: bool) -> Result<cpal::SupportedStreamConfig, cpal::Error> {
    if input == want {
        Ok(range().with_max_sample_rate())
    } else {
        Err(cpal::Error::new(cpal::ErrorKind::UnsupportedOperation))
    }
}

impl std::fmt::Display for Device {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.name)
    }
}

impl DeviceTrait for Device {
    type SupportedInputConfigs = std::vec::IntoIter<cpal::SupportedStreamConfigRange>;
    type SupportedOutputConfigs = std::vec::IntoIter<cpal::SupportedStreamConfigRange>;
    type Stream = CustomStream;

    fn description(&self) -> Result<cpal::DeviceDescription, cpal::Error> {
        Ok(cpal::DeviceDescriptionBuilder::new(self.name.clone()).build())
    }
    fn id(&self) -> Result<cpal::DeviceId, cpal::Error> {
        Ok(cpal::DeviceId::new(cpal::HostId::Custom, self.name.clone()))
    }
    fn supported_input_configs(&self) -> Result<Self::SupportedInputConfigs, cpal::Error> {
        Ok(self.input.then(range).into_iter().collect::<Vec<_>>().into_iter())
    }
    fn supported_output_configs(&self) -> Result<Self::SupportedOutputConfigs, cpal::Error> {
        Ok((!self.input)
            .then(range)
            .into_iter()
            .collect::<Vec<_>>()
            .into_iter())
    }
    fn default_input_config(&self) -> Result<cpal::SupportedStreamConfig, cpal::Error> {
        config(self.input, true)
    }
    fn default_output_config(&self) -> Result<cpal::SupportedStreamConfig, cpal::Error> {
        config(self.input, false)
    }
    fn build_input_stream_raw<D, E>(
        &self,
        _: cpal::StreamConfig,
        _: cpal::SampleFormat,
        mut data: D,
        mut error: E,
        _: Option<Duration>,
    ) -> Result<Self::Stream, cpal::Error>
    where
        D: FnMut(&cpal::Data, &cpal::InputCallbackInfo) + Send + 'static,
        E: FnMut(cpal::Error) + Send + 'static,
    {
        let me = self.clone();
        let heard = wav(&me.dir.join("mics").join(format!("{}.wav", me.name)));
        let mut at = 0;
        Ok(Stream::start(move || {
            if !listed(&me.dir, "in").contains(&me.name) {
                error(cpal::Error::new(cpal::ErrorKind::DeviceNotAvailable));
                return false;
            }
            if me.dir.join("stall").exists() {
                return true;
            }
            let mut block = [0.0f32; BLOCK];
            for v in &mut block {
                *v = heard.get(at).copied().unwrap_or(0.0);
                at = (at + 1) % heard.len().max(1);
            }
            // SAFETY: `block` outlives the call and holds BLOCK samples of the format.
            let d =
                unsafe { cpal::Data::from_parts(block.as_mut_ptr().cast(), BLOCK, cpal::SampleFormat::F32) };
            let t = cpal::StreamInstant::new(0, 0);
            let info = cpal::InputCallbackInfo::new(cpal::InputStreamTimestamp {
                callback: t,
                capture: t,
            });
            data(&d, &info);
            true
        }))
    }
    fn build_output_stream_raw<D, E>(
        &self,
        _: cpal::StreamConfig,
        _: cpal::SampleFormat,
        mut data: D,
        mut error: E,
        _: Option<Duration>,
    ) -> Result<Self::Stream, cpal::Error>
    where
        D: FnMut(&mut cpal::Data, &cpal::OutputCallbackInfo) + Send + 'static,
        E: FnMut(cpal::Error) + Send + 'static,
    {
        let me = self.clone();
        let path = me.dir.join("out").join(format!("{}.pcm", me.name));
        let _ = std::fs::create_dir_all(me.dir.join("out"));
        let mut kept = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .ok();
        Ok(Stream::start(move || {
            if !listed(&me.dir, "out").contains(&me.name) {
                error(cpal::Error::new(cpal::ErrorKind::DeviceNotAvailable));
                return false;
            }
            let mut block = [0.0f32; BLOCK];
            // SAFETY: `block` outlives the call and holds BLOCK samples of the format.
            let mut d =
                unsafe { cpal::Data::from_parts(block.as_mut_ptr().cast(), BLOCK, cpal::SampleFormat::F32) };
            let t = cpal::StreamInstant::new(0, 0);
            let info = cpal::OutputCallbackInfo::new(cpal::OutputStreamTimestamp {
                callback: t,
                playback: t,
            });
            data(&mut d, &info);
            if let Some(f) = &mut kept
                && f.metadata().is_ok_and(|m| m.len() < KEEP)
            {
                let bytes: Vec<u8> = block
                    .iter()
                    .flat_map(|v| ((v.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes())
                    .collect();
                let _ = f.write_all(&bytes);
            }
            true
        }))
    }
}

/// The samples of a 16-bit mono WAV as `take::wav` writes it.
fn wav(path: &Path) -> Vec<f32> {
    std::fs::read(path)
        .unwrap_or_default()
        .get(44..)
        .unwrap_or_default()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| f32::from(i16::from_le_bytes(*b)) / 32767.0)
        .collect()
}

/// A thread that calls `block` once per block of audio time while playing.
struct Stream {
    playing: Arc<AtomicBool>,
    closed: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Stream {
    fn start(mut block: impl FnMut() -> bool + Send + 'static) -> CustomStream {
        let playing = Arc::new(AtomicBool::new(false));
        let closed = Arc::new(AtomicBool::new(false));
        let speed: f64 = std::env::var("MICMIC_SIM_SPEED")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(1.0);
        let step = Duration::from_secs_f64(BLOCK as f64 / f64::from(SR) / speed);
        let (p, c) = (playing.clone(), closed.clone());
        let thread = std::thread::spawn(move || {
            let mut due = Instant::now();
            while !c.load(Ordering::Relaxed) {
                if !p.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_millis(1));
                    due = Instant::now();
                } else if due > Instant::now() {
                    std::thread::sleep(due - Instant::now());
                } else {
                    due += step;
                    if !block() {
                        break;
                    }
                }
            }
        });
        CustomStream::from_stream(Stream {
            playing,
            closed,
            thread: Some(thread),
        })
    }
}

impl StreamTrait for Stream {
    fn buffer_size(&self) -> Result<u32, cpal::Error> {
        Ok(BLOCK as u32)
    }
    fn now(&self) -> cpal::StreamInstant {
        cpal::StreamInstant::new(0, 0)
    }
    fn play(&self) -> Result<(), cpal::Error> {
        self.playing.store(true, Ordering::Relaxed);
        Ok(())
    }
    fn pause(&self) -> Result<(), cpal::Error> {
        self.playing.store(false, Ordering::Relaxed);
        Ok(())
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        self.closed.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}
