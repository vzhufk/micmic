//! Audio engine: one input stream per mic (resampled to the output rate into a
//! lock-free ring) and one output stream that pulls a block from each, runs each
//! mic's own voice chain, picks the clearest mic (or overlays them), runs the mixed
//! mic's chain and writes to the output device. `render` runs the same mixer offline
//! over a recorded take; `record` captures a take for `micmic doctor`.
//!
//! Settings reach the output callback as a `Params` value (fixed size, `Copy`)
//! through a lock-free ring, so the callback never locks or allocates for them.

use crate::dsp::biquad::{Filter, Kind};
use crate::dsp::resample::Resampler;
use crate::dsp::{Chain, ChainMeter, NoiseFloor, Settings, denoise, fx, lin, rms_db};
use crate::picker::Picker;
use crate::take::{Clip, ClipReader};
use cpal::traits::{DeviceTrait, StreamTrait};
use cpal::{Device, FromSample, Sample, SizedSample, Stream};
use ringbuf::traits::{Consumer, Observer, Producer, Split};
use ringbuf::{HeapCons, HeapProd, HeapRb};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

/// Most mics the engine runs at once.
pub const MAX_MICS: usize = 8;

/// Longest per-mic delay the knobs allow.
pub const MAX_DELAY_MS: f32 = 250.0;

/// The setup: mics, mixing, output and the profile of each layer. Saved as config.json.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Control {
    /// Pick the clearest mic automatically.
    pub auto: bool,
    /// Index into `mics` used when `auto` is off.
    pub fixed: usize,
    /// Overlay all enabled mics using the per-mic delay and gain instead of picking one.
    pub blend: bool,
    /// The selected mics, in order, with their own settings.
    pub mics: Vec<MicCfg>,
    /// Output device name. Empty: the first virtual cable found.
    pub out: String,
    /// The mixed mic's own voice chain ("profile on top"), run after picking or overlaying.
    pub settings: Settings,
    /// Id of the mixed mic's profile last loaded or saved (empty: none).
    pub profile: String,
    /// Run the mixed mic's chain. Off: the mix goes out as it is.
    pub voice: bool,
    /// Output silenced (`micmic mute`); the mics keep being measured.
    pub muted: bool,
    /// Every voice chain skipped (`micmic bypass`), to hear the mics as they are.
    /// The settings are kept.
    pub bypass: bool,
    /// How loud you hear yourself (headphone output only), dB. Callers are not affected.
    pub monitor_db: f32,
}

impl Default for Control {
    fn default() -> Self {
        Self {
            auto: true,
            fixed: 0,
            blend: false,
            mics: Vec::new(),
            out: String::new(),
            settings: Settings::default(),
            profile: String::new(),
            voice: true,
            muted: false,
            bypass: false,
            monitor_db: 0.0,
        }
    }
}

/// A voice layer: the mixed mic (`MIX`) or one mic, by index in `Control::mics`.
pub const MIX: u8 = u8::MAX;

impl Control {
    /// "mix", or a mic's device name.
    pub fn target(&self, name: &str) -> Option<u8> {
        if name == "mix" {
            return Some(MIX);
        }
        self.mics
            .iter()
            .take(MAX_MICS)
            .position(|m| m.name == name)
            .map(|i| i as u8)
    }

    /// Settings, profile id and chain switch of a layer.
    pub fn layer(&self, t: u8) -> Option<(&Settings, &str, bool)> {
        if t == MIX {
            return Some((&self.settings, &self.profile, self.voice));
        }
        self.mics
            .get(t as usize)
            .map(|m| (&m.settings, m.profile.as_str(), m.voice))
    }

    pub fn layer_mut(&mut self, t: u8) -> Option<(&mut Settings, &mut String, &mut bool)> {
        if t == MIX {
            return Some((&mut self.settings, &mut self.profile, &mut self.voice));
        }
        self.mics
            .get_mut(t as usize)
            .map(|m| (&mut m.settings, &mut m.profile, &mut m.voice))
    }

    /// Every layer that uses profile `id`.
    pub fn layers_using(&self, id: &str) -> Vec<u8> {
        let mut v: Vec<u8> = self
            .mics
            .iter()
            .enumerate()
            .take(MAX_MICS)
            .filter(|(_, m)| m.profile == id)
            .map(|(i, _)| i as u8)
            .collect();
        if self.profile == id {
            v.push(MIX);
        }
        v
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct NotchCfg {
    pub on: bool,
    pub freq_hz: f32,
    pub q: f32,
}

impl Default for NotchCfg {
    fn default() -> Self {
        Self {
            on: false,
            freq_hz: 1000.0,
            q: 10.0,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct MicCfg {
    /// Device name, as the OS reports it.
    pub name: String,
    pub on: bool,
    pub gain_db: f32,
    pub delay_ms: f32,
    /// Two notch filters applied to this mic before picking or overlaying.
    pub notches: [NotchCfg; 2],
    /// Run this mic's own voice chain (after the notches, before picking). Off: no profile.
    pub voice: bool,
    pub settings: Settings,
    /// Id of this mic's profile (empty: none or unsaved).
    pub profile: String,
}

impl Default for MicCfg {
    fn default() -> Self {
        Self {
            name: String::new(),
            on: true,
            gain_db: 0.0,
            delay_ms: 0.0,
            notches: [NotchCfg::default(); 2],
            voice: false,
            settings: Settings::default(),
            profile: String::new(),
        }
    }
}

/// The audio-thread copy of one mic's settings.
#[derive(Clone, Copy, Debug)]
pub struct MicParams {
    pub on: bool,
    pub gain_db: f32,
    pub delay_ms: f32,
    pub notches: [NotchCfg; 2],
    pub voice: bool,
    pub settings: Settings,
}

impl From<&MicCfg> for MicParams {
    fn from(m: &MicCfg) -> Self {
        Self {
            on: m.on,
            gain_db: m.gain_db,
            delay_ms: m.delay_ms,
            notches: m.notches,
            voice: m.voice,
            settings: m.settings.clamped(),
        }
    }
}

impl Default for MicParams {
    fn default() -> Self {
        (&MicCfg::default()).into()
    }
}

/// The audio-thread copy of `Control`: fixed size, no heap.
#[derive(Clone, Copy, Debug, Default)]
pub struct Params {
    pub auto: bool,
    pub fixed: usize,
    pub blend: bool,
    /// One per `Control::mics`, plus a spare slot of defaults (`SPARE`) for a
    /// recorded mic that is no longer in the list.
    pub mics: [MicParams; MAX_MICS + 1],
    pub settings: Settings,
    pub voice: bool,
    pub bypass: bool,
    pub monitor_db: f32,
}

/// Index in `Params::mics` that always holds default mic settings.
pub const SPARE: usize = MAX_MICS;

impl Control {
    pub fn params(&self) -> Params {
        let mut mics = [MicParams::default(); MAX_MICS + 1];
        for (p, m) in mics.iter_mut().zip(&self.mics) {
            *p = m.into();
        }
        Params {
            auto: self.auto,
            fixed: self.fixed,
            blend: self.blend,
            mics,
            settings: self.settings.clamped(),
            voice: self.voice,
            bypass: self.bypass,
            monitor_db: if self.monitor_db.is_finite() {
                self.monitor_db.clamp(-30.0, 0.0)
            } else {
                0.0
            },
        }
    }

    /// Where each recorded mic's settings are now, found by name.
    pub fn map_names(&self, names: &[String]) -> [usize; MAX_MICS] {
        let mut map = [SPARE; MAX_MICS];
        for (m, n) in map.iter_mut().zip(names) {
            if let Some(i) = self.mics.iter().take(MAX_MICS).position(|c| c.name == *n) {
                *m = i;
            }
        }
        map
    }
}

/// Live readings of one mic.
#[derive(Clone, Default)]
pub struct MicMeter {
    pub name: String,
    pub level_db: f32,
    pub floor_db: f32,
    pub snr_db: f32,
}

#[derive(Clone, Default)]
pub struct Snapshot {
    /// The mics that are actually running.
    pub mics: Vec<MicMeter>,
    /// Index into `mics` of the mic in use.
    pub active: usize,
    pub blend: bool,
    /// The output: the mixed mic's chain, or the plain mix when that chain is off.
    pub chain: ChainMeter,
}

pub struct Shared {
    /// The current setup. The audio threads never read this.
    pub control: RwLock<Control>,
    /// One ring per running mixer, keyed by an id.
    params_tx: Mutex<Vec<(u64, HeapProd<Params>)>>,
    next_id: AtomicU64,
    pub snapshot: RwLock<Snapshot>,
    /// Output on or off. The chain keeps running so the meters still work.
    pub playback: AtomicBool,
    /// Set by live stream error callbacks; the supervisor rebuilds the streams.
    pub stream_failed: Arc<AtomicBool>,
    /// Blocks in which a mic ran out of samples and silence filled the gap, and
    /// times a mic's backlog was thrown away. Counted over the whole run.
    pub underruns: AtomicU64,
    pub skips: AtomicU64,
    /// `adaptive`: copy the mic in use into its tap.
    pub learning: AtomicBool,
    /// The taps of the streams opened last, until the learner takes them.
    taps: Mutex<Option<Vec<Tap>>>,
}

/// The raw audio of one running mic (at the output rate), for `adaptive`.
pub struct Tap {
    pub name: String,
    pub sr: f32,
    pub rx: HeapCons<f32>,
}

impl Shared {
    pub fn new(control: Control, playback: bool) -> Arc<Self> {
        Arc::new(Self {
            control: RwLock::new(control),
            params_tx: Mutex::new(Vec::new()),
            next_id: AtomicU64::new(1),
            snapshot: RwLock::new(Snapshot::default()),
            playback: AtomicBool::new(playback),
            stream_failed: Arc::new(AtomicBool::new(false)),
            underruns: AtomicU64::new(0),
            skips: AtomicU64::new(0),
            learning: AtomicBool::new(false),
            taps: Mutex::new(None),
        })
    }

    pub fn take_taps(&self) -> Option<Vec<Tap>> {
        self.taps.lock().ok()?.take()
    }

    pub fn control(&self) -> Control {
        self.control.read().map(|c| c.clone()).unwrap_or_default()
    }

    /// Store new settings and hand them to every running mixer.
    pub fn set_control(&self, c: Control) {
        let p = c.params();
        if let Ok(mut w) = self.control.write() {
            *w = c;
        }
        let Ok(mut txs) = self.params_tx.lock() else {
            return;
        };
        for (_, tx) in txs.iter_mut() {
            // The audio thread drains its ring every block; a full ring means it is
            // stalled or about to be rebuilt, so wait briefly instead of dropping the newest.
            for _ in 0..50 {
                if tx.try_push(p).is_ok() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(2));
            }
        }
    }

    /// A new settings ring for a mixer: its id, the audio side and the current settings.
    fn register_params(&self) -> (u64, HeapCons<Params>, Params) {
        let (tx, rx) = HeapRb::<Params>::new(16).split();
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let first = self.control().params();
        if let Ok(mut txs) = self.params_tx.lock() {
            txs.push((id, tx));
        }
        (id, rx, first)
    }

    fn unregister_params(&self, id: u64) {
        if let Ok(mut txs) = self.params_tx.lock() {
            txs.retain(|(i, _)| *i != id);
        }
    }
}

pub struct Running {
    _streams: Vec<Stream>,
    params_id: u64,
    shared: Arc<Shared>,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.shared.unregister_params(self.params_id);
    }
}

pub type Res<T> = Result<T, Box<dyn std::error::Error>>;

/// One mic to open: its index in `Control::mics`, its name and the device.
pub struct MicDev {
    pub cfg: usize,
    pub name: String,
    pub dev: Device,
}

pub fn start(shared: &Arc<Shared>, mics: Vec<MicDev>, out: Device) -> Res<Running> {
    if mics.is_empty() {
        return Err("no mic to open".into());
    }
    if mics.len() > MAX_MICS {
        return Err(format!("at most {MAX_MICS} mics").into());
    }
    let out_cfg = out.default_output_config()?;
    let sr: u32 = out_cfg.sample_rate();
    let channels = out_cfg.channels() as usize;

    if let Ok(mut s) = shared.snapshot.write() {
        *s = Snapshot {
            mics: mics
                .iter()
                .map(|m| MicMeter {
                    name: m.name.clone(),
                    level_db: -120.0,
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
    }
    shared.stream_failed.store(false, Ordering::Relaxed);

    let mut streams = Vec::new();
    let mut cons: Vec<HeapCons<f32>> = Vec::new();
    let mut map = [0usize; MAX_MICS];
    for (i, m) in mics.iter().enumerate() {
        let cfg = m
            .dev
            .default_input_config()
            .map_err(|e| format!("{}: {e}", m.name))?;
        let ring = HeapRb::<f32>::new(sr as usize); // one second of slack
        let (prod, cons_i) = ring.split();
        let st = build_input(&m.dev, &cfg, prod, sr as f64, shared.stream_failed.clone())
            .map_err(|e| format!("{}: {e}", m.name))?;
        st.play()?;
        streams.push(st);
        cons.push(cons_i);
        map[i] = m.cfg;
    }

    let (params_id, prx, first) = shared.register_params();
    let mut mixer = Mixer::new(Source::Live(cons), map, sr as f32, first, Some(shared.clone()));
    mixer.params_rx = Some(prx);
    mixer.monitor = out
        .description()
        .is_ok_and(|d| !crate::devices::is_cable(d.name()));
    let taps = mics
        .iter()
        .map(|m| {
            // Room for a few seconds, should the reader be busy.
            let (tx, rx) = HeapRb::<f32>::new(4 * sr as usize).split();
            mixer.tap.push(tx);
            Tap {
                name: m.name.clone(),
                sr: sr as f32,
                rx,
            }
        })
        .collect();
    if let Ok(mut t) = shared.taps.lock() {
        *t = Some(taps);
    }
    // Built before the output stream so an error below still unregisters.
    let mut run = Running {
        _streams: Vec::new(),
        params_id,
        shared: shared.clone(),
    };
    let out_stream = build_output(&out, &out_cfg, channels, mixer, shared.stream_failed.clone())?;
    out_stream.play()?;
    streams.push(out_stream);
    run._streams = streams;
    Ok(run)
}

/// A take run through the mixer offline: what `focus` gives, a mic after its own
/// chain or (`MIX`) the output.
pub fn render(c: &Control, clip: Arc<Clip>, focus: u8) -> Vec<f32> {
    let sr = clip.sr;
    let len = clip.len();
    let map = c.map_names(&clip.names);
    let mut m = Mixer::new(Source::Clip(ClipReader::new(clip)), map, sr, c.params(), None);
    m.solo = focus;
    let mut out = Vec::with_capacity(len);
    let block = 480;
    while out.len() < len {
        let n = block.min(len - out.len());
        out.extend_from_slice(&m.block(block)[..n]);
    }
    out
}

/// One mic's level over the last tenth of a second.
#[derive(Clone, Copy, Debug)]
pub struct Level {
    pub rms_db: f32,
    pub peak_db: f32,
}

/// Record up to `secs` from each mic at `sr`, for `micmic doctor`: no output, no
/// mixer. `tick` gets the seconds recorded so far and each mic's level, ten times a
/// second; returning false stops early and keeps what was recorded.
pub fn record(mics: &[MicDev], secs: f32, sr: u32, mut tick: impl FnMut(f32, &[Level]) -> bool) -> Res<Clip> {
    let failed = Arc::new(AtomicBool::new(false));
    let mut streams = Vec::new();
    let mut cons = Vec::new();
    let mut rates = Vec::new();
    for m in mics {
        let cfg = m
            .dev
            .default_input_config()
            .map_err(|e| format!("{}: {e}", m.name))?;
        rates.push(cfg.sample_rate());
        let (prod, c) = HeapRb::<f32>::new(2 * sr as usize).split();
        let st = build_input(&m.dev, &cfg, prod, sr as f64, failed.clone())
            .map_err(|e| format!("{}: {e}", m.name))?;
        st.play()?;
        streams.push(st);
        cons.push(c);
    }
    let want = (secs * sr as f32) as usize;
    let mut data: Vec<Vec<f32>> = (0..mics.len()).map(|_| Vec::with_capacity(want)).collect();
    let mut buf = vec![0.0; 2 * sr as usize];
    let silent = Level {
        rms_db: -120.0,
        peak_db: -120.0,
    };
    let mut levels = vec![silent; mics.len()];
    let t0 = Instant::now();
    while data.iter().any(|d| d.len() < want) {
        std::thread::sleep(Duration::from_millis(100));
        if failed.load(Ordering::Relaxed) {
            return Err("a mic stopped while recording".into());
        }
        let done = data.iter().map(Vec::len).min().unwrap_or(0);
        let late = t0.elapsed().as_secs_f32();
        if (done == 0 && late > 5.0) || late > secs + 5.0 {
            return Err("a mic sends no sound; is it muted or in use by another app?".into());
        }
        for ((c, d), l) in cons.iter_mut().zip(&mut data).zip(&mut levels) {
            let got = c.pop_slice(&mut buf);
            *l = if got > 0 {
                let peak = buf[..got].iter().fold(0.0f32, |a, v| a.max(v.abs()));
                Level {
                    rms_db: rms_db(&buf[..got]),
                    peak_db: crate::dsp::db(peak),
                }
            } else {
                silent
            };
            d.extend_from_slice(&buf[..got]);
        }
        let done = data.iter().map(Vec::len).min().unwrap_or(0);
        if !tick(done.min(want) as f32 / sr as f32, &levels) {
            break;
        }
    }
    drop(streams);
    let len = data.iter().map(Vec::len).min().unwrap_or(0).min(want);
    for d in &mut data {
        d.truncate(len);
    }
    Ok(Clip {
        names: mics.iter().map(|m| m.name.clone()).collect(),
        mics: data,
        sr: sr as f32,
        rates,
    })
}

/// Open `mics` and hand their new samples (mono, at `sr`) to `tick` twenty times a
/// second, until it returns false: the app's meters and spectrum. No output.
/// A mic that does not open stays silent; an error only when none opens.
pub fn listen(mics: &[MicDev], sr: u32, mut tick: impl FnMut(&[Vec<f32>]) -> bool) -> Res<()> {
    let failed = Arc::new(AtomicBool::new(false));
    let opened = open_each(mics, |m| {
        let open = || -> Res<_> {
            let cfg = m.dev.default_input_config()?;
            let (prod, c) = HeapRb::<f32>::new(sr as usize).split();
            let st = build_input(&m.dev, &cfg, prod, sr as f64, failed.clone())?;
            st.play()?;
            Ok((st, c))
        };
        open().map_err(|e| format!("{}: {e}", m.name))
    })?;
    // One entry per mic, so `tick` gets the samples in the order of `mics`.
    let mut streams = Vec::new();
    let mut cons = Vec::new();
    for o in opened {
        let (st, c) = o.unzip();
        streams.extend(st);
        cons.push(c);
    }
    let mut buf = vec![0.0; sr as usize];
    let mut new: Vec<Vec<f32>> = vec![Vec::new(); mics.len()];
    loop {
        std::thread::sleep(Duration::from_millis(50));
        if failed.load(Ordering::Relaxed) {
            return Err("a mic stopped".into());
        }
        for (c, d) in cons.iter_mut().zip(&mut new) {
            let got = c.as_mut().map_or(0, |c| c.pop_slice(&mut buf));
            d.clear();
            d.extend_from_slice(&buf[..got]);
        }
        if !tick(&new) {
            return Ok(());
        }
    }
}

/// `open` every mic and keep what works, in place; the last error if none does.
fn open_each<M, T>(mics: &[M], open: impl FnMut(&M) -> Result<T, String>) -> Result<Vec<Option<T>>, String> {
    let mut error = None;
    let opened: Vec<Option<T>> = mics
        .iter()
        .map(open)
        .map(|r| r.map_err(|e| error = Some(e)).ok())
        .collect();
    match error {
        Some(e) if opened.iter().all(Option::is_none) => Err(e),
        _ => Ok(opened),
    }
}

/// Play `x` (mono, at `sr`) once on `dev` and return when it has finished, or as
/// soon as `stop` says so (then true). For listening back to a take, after
/// recording: no mic is open while it plays.
pub fn play(dev: &Device, x: &[f32], sr: f32, mut stop: impl FnMut() -> bool) -> Res<bool> {
    let cfg = dev.default_output_config()?;
    let rate = cfg.sample_rate();
    let channels = cfg.channels() as usize;
    let mut rs = Resampler::new(sr as f64, rate as f64);
    let mut out = Vec::with_capacity((x.len() as f64 * rate as f64 / sr as f64) as usize + 16);
    for v in x {
        rs.push(*v, &mut out);
    }
    let total = out.len();
    let buf = Arc::new(out);
    let pos = Arc::new(AtomicUsize::new(0));
    let failed = Arc::new(AtomicBool::new(false));
    let sc: cpal::StreamConfig = cfg.config();
    let (b, p, f) = (buf.clone(), pos.clone(), failed.clone());
    let st = match cfg.sample_format() {
        cpal::SampleFormat::F32 => play_stream::<f32>(dev, &sc, channels, b, p, f)?,
        cpal::SampleFormat::I16 => play_stream::<i16>(dev, &sc, channels, b, p, f)?,
        cpal::SampleFormat::I32 => play_stream::<i32>(dev, &sc, channels, b, p, f)?,
        f => return Err(format!("unsupported output sample format {f:?}").into()),
    };
    st.play()?;
    let deadline = Instant::now() + Duration::from_secs_f32(total as f32 / rate as f32 + 3.0);
    while pos.load(Ordering::Relaxed) < total && Instant::now() < deadline {
        if failed.load(Ordering::Relaxed) {
            return Err("the output device stopped".into());
        }
        if stop() {
            return Ok(true);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    // Let the device play out its last buffer.
    std::thread::sleep(Duration::from_millis(200));
    Ok(false)
}

fn play_stream<T>(
    dev: &Device,
    sc: &cpal::StreamConfig,
    channels: usize,
    buf: Arc<Vec<f32>>,
    pos: Arc<AtomicUsize>,
    failed: Arc<AtomicBool>,
) -> Res<Stream>
where
    T: SizedSample + FromSample<f32> + Send + 'static,
{
    let s = dev.build_output_stream(
        *sc,
        move |data: &mut [T], _| {
            let mut p = pos.load(Ordering::Relaxed);
            for frame in data.chunks_mut(channels) {
                let v = buf.get(p).copied().unwrap_or(0.0);
                p = (p + 1).min(buf.len());
                for o in frame.iter_mut() {
                    *o = T::from_sample(v);
                }
            }
            pos.store(p, Ordering::Relaxed);
        },
        move |e| stream_error("output", e, &failed),
        None,
    )?;
    Ok(s)
}

fn build_input(
    dev: &Device,
    cfg: &cpal::SupportedStreamConfig,
    prod: HeapProd<f32>,
    out_rate: f64,
    failed: Arc<AtomicBool>,
) -> Res<Stream> {
    let sc: cpal::StreamConfig = cfg.config();
    let in_rate: u32 = cfg.sample_rate();
    let ch = cfg.channels() as usize;
    let r = Resampler::new(in_rate as f64, out_rate);
    let s = match cfg.sample_format() {
        cpal::SampleFormat::F32 => input_stream::<f32>(dev, &sc, ch, prod, r, failed)?,
        cpal::SampleFormat::I16 => input_stream::<i16>(dev, &sc, ch, prod, r, failed)?,
        cpal::SampleFormat::U16 => input_stream::<u16>(dev, &sc, ch, prod, r, failed)?,
        cpal::SampleFormat::I32 => input_stream::<i32>(dev, &sc, ch, prod, r, failed)?,
        f => return Err(format!("unsupported sample format {f:?}").into()),
    };
    Ok(s)
}

fn input_stream<T>(
    dev: &Device,
    sc: &cpal::StreamConfig,
    ch: usize,
    mut prod: HeapProd<f32>,
    mut rs: Resampler,
    failed: Arc<AtomicBool>,
) -> Res<Stream>
where
    T: SizedSample + Send + 'static,
    f32: FromSample<T>,
{
    let mut tmp: Vec<f32> = Vec::with_capacity(16384);
    let s = dev.build_input_stream(
        *sc,
        move |data: &[T], _| {
            tmp.clear();
            for frame in data.chunks(ch) {
                let m = frame.iter().map(|v| f32::from_sample(*v)).sum::<f32>() / ch as f32;
                rs.push(m, &mut tmp);
            }
            // Full ring means the output is not draining: drop, never block.
            prod.push_slice(&tmp);
        },
        move |e| stream_error("input", e, &failed),
        None,
    )?;
    Ok(s)
}

/// An underrun or overrun (xrun) only drops a block and the stream carries on, so it is
/// ignored: reopening would glitch far longer. Any other error marks the stream failed.
/// This is cpal's error callback, not the audio data callback, so it may print (over
/// the meter or on the panel's message line, or to the log in the background).
fn stream_error(what: &str, e: cpal::Error, failed: &AtomicBool) {
    if !matches!(e.kind(), cpal::ErrorKind::Xrun) {
        failed.store(true, Ordering::Relaxed);
        crate::service::say(&format!("{what} error: {e}"));
    }
}

fn build_output(
    dev: &Device,
    cfg: &cpal::SupportedStreamConfig,
    channels: usize,
    st: Mixer,
    failed: Arc<AtomicBool>,
) -> Res<Stream> {
    let sc: cpal::StreamConfig = cfg.config();
    let s = match cfg.sample_format() {
        cpal::SampleFormat::F32 => output_stream::<f32>(dev, &sc, channels, st, failed)?,
        cpal::SampleFormat::I16 => output_stream::<i16>(dev, &sc, channels, st, failed)?,
        cpal::SampleFormat::I32 => output_stream::<i32>(dev, &sc, channels, st, failed)?,
        f => return Err(format!("unsupported output sample format {f:?}").into()),
    };
    Ok(s)
}

fn output_stream<T>(
    dev: &Device,
    sc: &cpal::StreamConfig,
    channels: usize,
    mut st: Mixer,
    failed: Arc<AtomicBool>,
) -> Res<Stream>
where
    T: SizedSample + FromSample<f32> + Send + 'static,
{
    let s = dev.build_output_stream(
        *sc,
        move |data: &mut [T], _| {
            let frames = data.len() / channels;
            let mono = st.block(frames);
            for (frame, v) in data.chunks_mut(channels).zip(mono) {
                for o in frame.iter_mut() {
                    *o = T::from_sample(*v);
                }
            }
        },
        move |e| stream_error("output", e, &failed),
        None,
    )?;
    Ok(s)
}

/// Fixed-length delay used to line mics up against each other.
struct DelayLine {
    buf: Vec<f32>,
    pos: usize,
}

impl DelayLine {
    fn new(max_samples: usize) -> Self {
        Self {
            buf: vec![0.0; max_samples + 1],
            pos: 0,
        }
    }

    fn process(&mut self, input: &[f32], delay: usize, out: &mut Vec<f32>) {
        out.clear();
        let cap = self.buf.len();
        let d = delay.min(cap - 1);
        for &x in input {
            self.buf[self.pos] = x;
            out.push(self.buf[(self.pos + cap - d) % cap]);
            self.pos = (self.pos + 1) % cap;
        }
    }
}

/// What feeds a mixer.
enum Source {
    /// Live mics, one ring each.
    Live(Vec<HeapCons<f32>>),
    /// A recorded take.
    Clip(ClipReader),
}

impl Source {
    fn len(&self) -> usize {
        match self {
            Source::Live(c) => c.len(),
            Source::Clip(r) => r.mics(),
        }
    }
}

/// Readings for a layer whose chain is off: level and peak only.
fn plain_meter(x: &[f32], speech: bool) -> ChainMeter {
    let peak = x.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    ChainMeter {
        level_db: rms_db(x),
        speech,
        out_peak_db: 20.0 * peak.max(1e-6).log10(),
        ..Default::default()
    }
}

/// Everything an output callback owns. `block` does no allocation once warm.
struct Mixer {
    src: Source,
    /// `map[i]` is source mic i's index in `Control::mics` (and `Params::mics`).
    map: [usize; MAX_MICS],
    sr: f32,
    bufs: Vec<Vec<f32>>,
    delayed: Vec<Vec<f32>>,
    delays: Vec<DelayLine>,
    notches: Vec<[Filter; 2]>,
    floors: Vec<NoiseFloor>,
    snr: Vec<f32>,
    levels: Vec<f32>,
    /// Mics in the mix, for the picker (fixed size: no allocation in the callback).
    allowed: [bool; MAX_MICS],
    /// Live: mics that have delivered samples; gaps before that are start-up.
    started: [bool; MAX_MICS],
    picker: Picker,
    /// The mixed mic's chain.
    chain: Chain,
    /// Each mic's own voice chain.
    chains: Vec<Chain>,
    /// Offline: the layer to render.
    solo: u8,
    /// The output is for the speaker's own ears, not a call app.
    monitor: bool,
    mono: Vec<f32>,
    prev_active: usize,
    params: Params,
    params_rx: Option<HeapCons<Params>>,
    /// Live only: meters and the mute switch.
    shared: Option<Arc<Shared>>,
    /// Live only: one ring per mic for `adaptive`, and the mic in use last block.
    tap: Vec<HeapProd<f32>>,
    heard: usize,
}

impl Mixer {
    fn new(
        src: Source,
        map: [usize; MAX_MICS],
        sr: f32,
        params: Params,
        shared: Option<Arc<Shared>>,
    ) -> Self {
        let n = src.len();
        // Room for large callbacks up front so the first blocks do not allocate either.
        let pre = 8192;
        Self {
            src,
            map,
            sr,
            bufs: vec![Vec::with_capacity(pre); n],
            delayed: vec![Vec::with_capacity(pre); n],
            delays: (0..n)
                .map(|_| {
                    DelayLine::new((sr * MAX_DELAY_MS / 1000.0) as usize + denoise::MAX_LATENCY + fx::LATENCY)
                })
                .collect(),
            notches: vec![[Filter::default(); 2]; n],
            floors: (0..n).map(|_| NoiseFloor::new()).collect(),
            snr: vec![0.0; n],
            levels: vec![-120.0; n],
            allowed: [true; MAX_MICS],
            started: [false; MAX_MICS],
            picker: Picker::new(n),
            chain: Chain::new(sr),
            chains: (0..n).map(|_| Chain::new(sr)).collect(),
            solo: MIX,
            monitor: false,
            mono: Vec::with_capacity(pre),
            prev_active: 0,
            params,
            params_rx: None,
            shared,
            tap: Vec::new(),
            heard: 0,
        }
    }

    fn mic(&self, i: usize) -> MicParams {
        self.params.mics[self.map[i]]
    }

    /// Samples mic `i`'s own chain holds its signal back.
    fn chain_latency(&self, i: usize) -> usize {
        let cfg = self.mic(i);
        if cfg.voice && !self.params.bypass {
            cfg.settings.denoise.mode.latency(self.sr) + cfg.settings.fx.latency()
        } else {
            0
        }
    }

    /// Fill `bufs` with one block per mic. Returns how many samples each really got.
    fn fill(&mut self, frames: usize) -> usize {
        for b in &mut self.bufs {
            b.resize(frames, 0.0);
        }
        match &mut self.src {
            Source::Live(cons) => {
                let mut least = frames;
                for ((c, buf), started) in cons.iter_mut().zip(&mut self.bufs).zip(&mut self.started) {
                    let got = c.pop_slice(buf);
                    let counted = self.shared.as_ref().filter(|_| *started);
                    *started |= got > 0;
                    if got < frames
                        && let Some(s) = counted
                    {
                        s.underruns.fetch_add(1, Ordering::Relaxed);
                    }
                    // Keep latency bounded if this mic's clock runs fast.
                    let backlog = c.occupied_len();
                    if backlog > frames * 3 {
                        c.skip(backlog - frames);
                        if let Some(s) = counted {
                            s.skips.fetch_add(1, Ordering::Relaxed);
                        }
                    }
                    buf[got..].fill(0.0);
                    least = least.min(got);
                }
                least
            }
            Source::Clip(r) => {
                for (i, buf) in self.bufs.iter_mut().enumerate() {
                    r.read(i, buf);
                }
                r.advance(frames);
                frames
            }
        }
    }

    fn block(&mut self, frames: usize) -> &[f32] {
        let dt = frames as f32 / self.sr;
        if let Some(rx) = self.params_rx.as_mut() {
            while let Some(p) = rx.try_pop() {
                self.params = p;
            }
        }
        let got = self.fill(frames);
        let n = self.src.len();
        for i in 0..n {
            self.snr[i] = 0.0;
            self.levels[i] = -120.0;
            if got * 2 >= frames {
                let level = rms_db(&self.bufs[i]);
                self.levels[i] = level;
                self.floors[i].update(level, dt);
                if level > self.params.settings.min_speech_db {
                    self.snr[i] = level - self.floors[i].db;
                }
            }
        }

        // The raw mic in use, for `adaptive`: whole blocks only, never while muted or
        // bypassed. A full ring drops samples; nothing here waits.
        if got == frames
            && !self.params.bypass
            && self
                .shared
                .as_ref()
                .is_some_and(|s| s.learning.load(Ordering::Relaxed) && s.playback.load(Ordering::Relaxed))
            && let Some(tx) = self.tap.get_mut(self.heard)
        {
            tx.push_slice(&self.bufs[self.heard]);
        }

        // Per-mic notch filters, then each mic's own voice chain. Every mic runs, heard
        // or not, so a switch to another mic finds its chain already settled.
        let mut solo = None;
        for i in 0..n {
            let cfg = self.mic(i);
            for (k, nc) in cfg.notches.iter().enumerate() {
                if nc.on {
                    self.notches[i][k].set(Kind::Notch, self.sr, nc.freq_hz, nc.q, 0.0);
                    self.notches[i][k].process(&mut self.bufs[i]);
                }
            }
            if cfg.voice && !self.params.bypass {
                self.chains[i].process(&mut self.bufs[i], &cfg.settings);
            }
            if self.solo != MIX && self.map[i] == self.solo as usize {
                solo = Some(i);
            }
        }

        let active = if n == 1 {
            0
        } else if self.params.auto {
            // Mics left out of the mix are not picked, unless every mic is left out.
            let mut any = false;
            for i in 0..n {
                self.allowed[i] = self.mic(i).on;
                any |= self.allowed[i];
            }
            if !any {
                self.allowed[..n].fill(true);
            }
            self.picker.update(&self.snr, &self.allowed[..n], dt)
        } else {
            (0..n).find(|&i| self.map[i] == self.params.fixed).unwrap_or(0)
        };
        let blend = self.params.blend && n > 1;
        self.heard = active;

        self.mono.clear();
        if blend {
            // Overlay every enabled mic, each with its own delay and gain.
            self.mono.resize(frames, 0.0);
            // The others wait for the slowest chain in the mix, so they stay lined up.
            let slowest = (0..n)
                .filter(|&i| self.mic(i).on)
                .map(|i| self.chain_latency(i))
                .max()
                .unwrap_or(0);
            for i in 0..n {
                let cfg = self.mic(i);
                let d = (cfg.delay_ms.clamp(0.0, MAX_DELAY_MS) * self.sr / 1000.0) as usize
                    + slowest.saturating_sub(self.chain_latency(i));
                self.delays[i].process(&self.bufs[i], d, &mut self.delayed[i]);
                if cfg.on {
                    let g = lin(cfg.gain_db);
                    for (m, s) in self.mono.iter_mut().zip(&self.delayed[i]) {
                        *m += s * g;
                    }
                }
            }
        } else {
            self.mono.extend_from_slice(&self.bufs[active]);
            if active != self.prev_active {
                let prev = &self.bufs[self.prev_active.min(n - 1)];
                let len = frames as f32;
                for (i, (m, p)) in self.mono.iter_mut().zip(prev).enumerate() {
                    let t = i as f32 / len;
                    *m = *m * t + *p * (1.0 - t);
                }
                self.prev_active = active;
            }
        }

        let Some(shared) = self.shared.as_ref() else {
            // Offline: the rendered layer's output.
            match solo {
                Some(i) => {
                    self.mono.clear();
                    self.mono.extend_from_slice(&self.bufs[i]);
                }
                None => {
                    self.mix_chain(active);
                }
            }
            return &self.mono;
        };
        let playing = shared.playback.load(Ordering::Relaxed);
        let shared = shared.clone();
        let meter = self.mix_chain(active);
        if !playing {
            self.mono.fill(0.0);
        } else if self.monitor && self.params.monitor_db != 0.0 {
            let g = lin(self.params.monitor_db);
            self.mono.iter_mut().for_each(|v| *v *= g);
        }
        if let Ok(mut snap) = shared.snapshot.try_write() {
            snap.active = active;
            snap.blend = blend;
            snap.chain = meter;
            for (i, m) in snap.mics.iter_mut().enumerate().take(n) {
                m.level_db = self.levels[i];
                m.floor_db = self.floors[i].db;
                m.snr_db = self.snr[i];
            }
        }
        &self.mono
    }

    /// The mixed mic's chain over `mono`, or its plain readings when it is off.
    fn mix_chain(&mut self, active: usize) -> ChainMeter {
        if self.params.voice && !self.params.bypass {
            self.chain.process(&mut self.mono, &self.params.settings)
        } else {
            plain_meter(&self.mono, self.snr[active] > self.params.settings.gate_margin_db)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mic_that_does_not_open_is_skipped() {
        let open = |m: &&str| {
            if *m == "bad" {
                Err(format!("{m} failed"))
            } else {
                Ok(m.len())
            }
        };
        assert_eq!(
            open_each(&["a", "bad", "cc"], open),
            Ok(vec![Some(1), None, Some(2)])
        );
        assert_eq!(open_each(&["bad"], open), Err("bad failed".to_string()));
        assert_eq!(open_each(&[], open), Ok(vec![]));
    }

    #[test]
    fn delay_line_shifts_by_the_requested_samples() {
        let mut d = DelayLine::new(100);
        let mut out = Vec::new();
        let mut input = vec![0.0; 50];
        input[0] = 1.0;
        d.process(&input, 10, &mut out);
        assert_eq!(out[10], 1.0);
        assert_eq!(out[0], 0.0);
    }

    /// A mixer fed by test rings instead of devices. Returns the producers.
    fn test_mixer(n: usize, control: Control) -> (Mixer, Vec<HeapProd<f32>>, Arc<Shared>) {
        let shared = Shared::new(control, true);
        let (_, prx, first) = shared.register_params();
        let mut prods = Vec::new();
        let mut cons = Vec::new();
        let mut map = [0; MAX_MICS];
        let mut snap = Snapshot::default();
        for (i, slot) in map.iter_mut().enumerate().take(n) {
            let (p, c) = HeapRb::<f32>::new(48000).split();
            prods.push(p);
            cons.push(c);
            *slot = i;
            snap.mics.push(MicMeter::default());
        }
        *shared.snapshot.write().unwrap() = snap;
        let mut m = Mixer::new(Source::Live(cons), map, 48000.0, first, Some(shared.clone()));
        m.params_rx = Some(prx);
        (m, prods, shared)
    }

    #[test]
    fn settings_reach_the_audio_thread_through_the_ring() {
        let (mut m, mut prods, shared) = test_mixer(2, Control::default());
        let mut c = shared.control();
        c.auto = false;
        c.fixed = 1;
        c.settings.hpf_hz = 123.0;
        shared.set_control(c);
        for p in &mut prods {
            p.push_slice(&[0.0; 480]);
        }
        m.block(480);
        assert!(!m.params.auto);
        assert_eq!(m.params.fixed, 1);
        assert_eq!(m.params.settings.hpf_hz, 123.0);
        assert_eq!(shared.snapshot.read().unwrap().active, 1);
    }

    #[test]
    fn underruns_and_skips_are_counted_once_a_mic_has_delivered() {
        let (mut m, mut prods, shared) = test_mixer(1, Control::default());
        let count = || {
            let u = shared.underruns.load(Ordering::Relaxed);
            (u, shared.skips.load(Ordering::Relaxed))
        };
        m.block(480); // nothing yet
        prods[0].push_slice(&[0.0; 100]);
        m.block(480); // the first samples, a short block
        assert_eq!(count(), (0, 0));
        m.block(480);
        assert_eq!(count(), (1, 0));
        prods[0].push_slice(&[0.0; 480 * 5]);
        m.block(480);
        assert_eq!(count(), (1, 1));

        // A backlog that built up before the output started is not a fault.
        let (mut m, mut prods, shared) = test_mixer(1, Control::default());
        prods[0].push_slice(&[0.0; 480 * 5]);
        m.block(480);
        assert_eq!(shared.skips.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn block_does_not_allocate_once_warm() {
        let mut c = Control {
            blend: true,
            mics: vec![MicCfg::default(), MicCfg::default()],
            ..Default::default()
        };
        // Exercise every stage: EQ cut and boost, a macro, the de-esser, both denoisers.
        c.settings.eq[0] = crate::dsp::eq::Band::new(Kind::Peak, 300.0, -3.0, 1.0);
        c.settings.eq[1] = crate::dsp::eq::Band::new(Kind::Peak, 3000.0, 3.0, 1.0);
        c.settings.macros.air.gain_db = 2.0;
        c.settings.deess.on = true;
        c.settings.denoise.mode = crate::dsp::denoise::Mode::Rnnoise;
        c.settings.input_gain_db = 3.0;
        c.settings.output_gain_db = -3.0;
        c.settings.depop.on = true;
        c.settings.fx = crate::dsp::fx::Fx {
            pitch_st: 2.0,
            formant_st: -1.0,
            reverb_pct: 20.0,
            echo_pct: 20.0,
            echo_ms: 120.0,
        };
        c.mics[0].notches[0].on = true;
        // A mic with its own chain.
        c.mics[1].voice = true;
        c.mics[1].settings.denoise.mode = crate::dsp::denoise::Mode::Spectral;
        let (mut m, mut prods, shared) = test_mixer(2, c);
        // The tap for `adaptive`, never read: it fills up and must stay harmless.
        let mut taps = Vec::new();
        for _ in 0..2 {
            let (tx, rx) = HeapRb::<f32>::new(4800).split();
            m.tap.push(tx);
            taps.push(rx);
        }
        shared.learning.store(true, Ordering::Relaxed);
        let tone: Vec<f32> = (0..480).map(|i| 0.1 * (i as f32 * 0.05).sin()).collect();
        let mut run = |m: &mut Mixer| {
            for p in prods.iter_mut() {
                p.push_slice(&tone);
            }
            m.block(480);
        };
        for _ in 0..20 {
            run(&mut m);
        }
        // The counter must see this thread's allocations, or the checks below prove nothing.
        let before = crate::alloc_count::get();
        drop(std::hint::black_box(Vec::<u8>::with_capacity(64)));
        assert!(
            crate::alloc_count::get() > before,
            "allocation counter is not counting"
        );
        let before = crate::alloc_count::get();
        for _ in 0..200 {
            run(&mut m);
        }
        assert_eq!(crate::alloc_count::get() - before, 0, "allocated while running");
        // A settings change must not allocate on the audio side either.
        let mut c2 = shared.control();
        c2.settings.hpf_hz = 100.0;
        shared.set_control(c2);
        let before = crate::alloc_count::get();
        run(&mut m);
        assert_eq!(
            crate::alloc_count::get() - before,
            0,
            "allocated on settings change"
        );
        assert!(taps.iter().any(|t| t.occupied_len() > 0), "nothing was tapped");
        assert_eq!(m.params.settings.hpf_hz, 100.0);

        // The input callback's resampler, into its preallocated buffer.
        let mut rs = Resampler::new(96000.0, 48000.0);
        let mut out = Vec::with_capacity(1024);
        let before = crate::alloc_count::get();
        for &v in tone.iter().cycle().take(1920) {
            rs.push(v, &mut out);
        }
        assert_eq!(
            crate::alloc_count::get() - before,
            0,
            "allocated while resampling"
        );
    }

    #[test]
    fn the_tap_takes_the_raw_mic_and_nothing_while_off_muted_or_bypassed() {
        let (mut m, mut prods, shared) = test_mixer(1, Control::default());
        let (tx, mut rx) = HeapRb::<f32>::new(4800).split();
        m.tap.push(tx);
        let mut run = |m: &mut Mixer| {
            prods[0].push_slice(&[0.25; 480]);
            m.block(480);
        };
        run(&mut m);
        assert_eq!(rx.occupied_len(), 0, "off");
        shared.learning.store(true, Ordering::Relaxed);
        shared.playback.store(false, Ordering::Relaxed);
        run(&mut m);
        assert_eq!(rx.occupied_len(), 0, "muted");
        shared.playback.store(true, Ordering::Relaxed);
        shared.set_control(Control {
            bypass: true,
            ..Default::default()
        });
        run(&mut m);
        assert_eq!(rx.occupied_len(), 0, "bypassed");
        shared.set_control(Control::default());
        run(&mut m);
        assert_eq!(rx.occupied_len(), 480);
        assert_eq!(rx.try_pop(), Some(0.25), "before any processing");
    }

    /// Overlay: a mic without a chain waits for one whose noise suppression is late.
    #[test]
    fn overlay_lines_up_mics_with_different_chain_latency() {
        use crate::dsp::denoise::Mode;
        for mode in [Mode::Rnnoise, Mode::Spectral] {
            let mic = |name: &str| MicCfg {
                name: name.into(),
                ..Default::default()
            };
            let mut c = Control {
                blend: true,
                voice: false,
                mics: vec![mic("m0"), mic("m1")],
                ..Default::default()
            };
            c.mics[1].voice = true;
            c.mics[1].settings.denoise.mode = mode;
            c.mics[1].settings.denoise.amount = 0.0;
            let mut click = vec![0.0; 24000];
            click[12000] = 0.5;
            let out = render(&c, clip_of(vec![click.clone(), click]), MIX);
            let at = 12000 + mode.latency(48000.0);
            let early = out[..at].iter().fold(0.0f32, |m, v| m.max(v.abs()));
            assert!(early < 0.01, "{mode:?}: heard {early} before the late mic");
            assert!(
                out[at] > 0.6,
                "{mode:?}: the clicks should add up, got {}",
                out[at]
            );
        }
    }

    /// Bursts of a 200 Hz tone with quiet gaps, so the chain sees speech and pauses.
    fn bursts(n: usize, sr: f32) -> Vec<f32> {
        (0..n)
            .map(|i| {
                let t = i as f32 / sr;
                let on = (t * 2.0).fract() < 0.6;
                let a = if on { 0.05 } else { 0.0005 };
                a * (std::f32::consts::TAU * 200.0 * t).sin()
            })
            .collect()
    }

    fn clip_of(mics: Vec<Vec<f32>>) -> Arc<Clip> {
        Arc::new(Clip {
            names: (0..mics.len()).map(|i| format!("m{i}")).collect(),
            mics,
            sr: 48000.0,
            ..Default::default()
        })
    }

    #[test]
    fn render_levels_a_quiet_voice_up() {
        let bare = Control {
            voice: false,
            ..Default::default()
        };
        let clip = clip_of(vec![bursts(48000 * 4, 48000.0)]);
        let raw = render(&bare, clip.clone(), MIX);
        let out = render(&Control::default(), clip.clone(), MIX);
        let bypassed = Control {
            bypass: true,
            ..Default::default()
        };
        assert_eq!(render(&bypassed, clip, MIX), raw, "bypass is the raw mic");
        assert_eq!(raw.len(), 48000 * 4);
        assert_eq!(out.len(), raw.len());
        // Compare the last two seconds, after the auto-level has settled.
        let tail = |x: &[f32]| rms_db(&x[x.len() / 2..]);
        assert!(
            tail(&out) > tail(&raw) + 3.0,
            "auto-level should raise a quiet voice: {} -> {}",
            tail(&raw),
            tail(&out)
        );
    }

    /// A mic's own chain shapes only that mic; rendering a mic gives its own output.
    #[test]
    fn a_mic_profile_is_rendered_on_its_own() {
        let mic = |name: &str, voice: bool| MicCfg {
            name: name.into(),
            voice,
            ..Default::default()
        };
        let mut c = Control {
            voice: false,
            mics: vec![mic("m0", false), mic("m1", true)],
            ..Default::default()
        };
        c.mics[1].settings.target_db = -14.0;
        let b = bursts(48000 * 4, 48000.0);
        let clip = clip_of(vec![b.clone(), b.clone()]);
        let tail = |x: &[f32]| rms_db(&x[x.len() / 2..]);
        let one = render(&c, clip.clone(), 1);
        assert!(tail(&one) > tail(&b) + 6.0, "mic 1's chain should level it up");
        let zero = render(&c, clip.clone(), 0);
        assert!((tail(&zero) - tail(&b)).abs() < 0.1);
        // The output follows the picked mic, here mic 0 (fixed), with the mix chain off.
        c.auto = false;
        let mix = render(&c, clip, MIX);
        assert!((tail(&mix) - tail(&b)).abs() < 0.1);
    }
}
