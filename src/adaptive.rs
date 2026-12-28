//! `micmic adaptive`: while the background run feeds calls, measure the raw mic voice
//! and keep a suggested profile up to date. Off until `micmic adaptive on`.
//!
//! Only numbers are kept (`adaptive/learned.json`: per mic, per day averages of level,
//! noise, tone, sibilance, pops, pitch). Audio is held in memory for one window
//! (`WINDOW_S`) and dropped; nothing is sent anywhere. The audio callback only copies
//! the mic in use into a lock-free ring (`engine::Tap`); everything here runs on an
//! ordinary thread.
//!
//! A suggestion is always worked out from the *anchor* (the settings the user had,
//! not an earlier suggestion) and the averaged numbers, so it cannot run away: the
//! doctor's small fixes (`analyze::candidates`), at most one bounded step per update.
//! It is saved as the user profile "Adaptive" and applied only by `accept` (or, after
//! `use always`, while the layer still uses that profile).

use crate::analyze::{self, Measures, Pitch, Region, Tone};
use crate::dsp::Settings;
use crate::engine::{Control, MIX, MicCfg, Res, Shared, Tap};
use crate::profile::Profile;
use crate::store::{Store, USER, slug, write_atomic};
use crate::take::Clip;
use clap::Subcommand;
use ringbuf::traits::{Consumer, Observer};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

/// Audio looked at in one go, seconds.
const WINDOW_S: f32 = 30.0;
/// Least talking in a window for it to count, seconds.
const WINDOW_SPEECH_S: f32 = 5.0;
/// Least talking, over the days kept, before anything is suggested.
const MIN_TOTAL_S: f32 = 120.0;
/// Quieter talking is not learned from, dBFS.
const MIN_SPEECH_DB: f32 = -38.0;
/// A voice closer to the room than this is not learned from, dB.
const MIN_SNR_DB: f32 = 10.0;
/// Least share of the talking with a clear pitch (keys and bangs have none).
const MIN_VOICED_PCT: f32 = 40.0;
/// Days kept, the weight each day back loses, and the most one day weighs (s).
const DAYS: u64 = 14;
const DECAY: f32 = 0.8;
const DAY_CAP_S: f32 = 600.0;
/// The regions of `analyze::Measures`, in order.
const REGIONS: [&str; 6] = ["warmth", "mud", "boxy", "nasal", "presence", "air"];
const NAME: &str = "Adaptive";

#[derive(Subcommand)]
pub enum AdaptiveCmd {
    /// Learn from your calls while micmic runs in the background.
    On,
    /// Stop learning. What was learned is kept (`reset` forgets it).
    Off,
    /// Whether it is on, what it has heard and what it suggests.
    Status,
    /// Apply the suggestion (`micmic doctor --undo` goes back).
    Accept {
        /// Which mic's suggestion, when there is more than one.
        #[arg(long, short)]
        mic: Option<String>,
    },
    /// Forget everything learned. Your settings stay as they are.
    Reset,
    /// always: apply now and keep following the suggestion. suggest: only on `accept`.
    Use {
        #[arg(value_parser = ["always", "suggest"])]
        mode: String,
    },
}

/// What the user chose (`adaptive/settings.json`, written by the commands only).
#[derive(Serialize, Deserialize, Default, Clone, Copy, Debug)]
#[serde(default)]
pub struct Choice {
    pub enabled: bool,
    pub always: bool,
}

/// Averages over some talking. All numbers; no audio.
#[derive(Serialize, Deserialize, Default, Clone, Copy, Debug)]
#[serde(default)]
pub struct Numbers {
    speech_db: f32,
    noise_db: f32,
    snr_raw: f32,
    pitch_hz: f32,
    pitch_low_hz: f32,
    pops: f32,
    sib_hz: f32,
    /// Share of windows from a narrow-band mic.
    narrow: f32,
    /// Share of windows with a steady tone, and the tone's Hz times that share.
    hum: f32,
    hum_hz: f32,
    /// As the anchor settings render it.
    snr_now: f32,
    sib_db: f32,
    raw_regions: [f32; 6],
    now_regions: [f32; 6],
}

impl Numbers {
    /// `self` moved toward `b` by `k` (0 to 1): a running weighted average.
    fn toward(&mut self, b: &Numbers, k: f32) {
        let f = |a: &mut f32, b: f32| *a += (b - *a) * k;
        f(&mut self.speech_db, b.speech_db);
        f(&mut self.noise_db, b.noise_db);
        f(&mut self.snr_raw, b.snr_raw);
        f(&mut self.pitch_hz, b.pitch_hz);
        f(&mut self.pitch_low_hz, b.pitch_low_hz);
        f(&mut self.pops, b.pops);
        f(&mut self.sib_hz, b.sib_hz);
        f(&mut self.narrow, b.narrow);
        f(&mut self.hum, b.hum);
        f(&mut self.hum_hz, b.hum_hz);
        f(&mut self.snr_now, b.snr_now);
        f(&mut self.sib_db, b.sib_db);
        for i in 0..REGIONS.len() {
            f(&mut self.raw_regions[i], b.raw_regions[i]);
            f(&mut self.now_regions[i], b.now_regions[i]);
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Day {
    day: u64,
    /// Talking, seconds.
    secs: f32,
    mean: Numbers,
}

/// What was learned about one mic. Mics are never mixed.
#[derive(Serialize, Deserialize, Default, Clone, Debug)]
#[serde(default)]
pub struct MicState {
    pub mic: String,
    days: Vec<Day>,
    /// The user's own settings the suggestion starts from.
    anchor: Option<Settings>,
    suggestion: Option<Settings>,
    /// Id of the profile the suggestion is saved as (empty: none yet).
    profile: String,
    /// The settings last put on the layer from here.
    applied: Option<Settings>,
    /// A suggestion was applied once, so `always` does not apply one unasked again.
    taken: bool,
}

#[derive(Serialize, Deserialize, Default, Clone, Debug)]
#[serde(default)]
pub struct Learned {
    pub mics: Vec<MicState>,
}

fn path(store: &Store, name: &str) -> PathBuf {
    store.dir().join("adaptive").join(name)
}

fn read<T: Default + serde::de::DeserializeOwned>(store: &Store, name: &str) -> T {
    std::fs::read_to_string(path(store, name))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

fn write<T: Serialize>(store: &Store, name: &str, v: &T) -> Res<()> {
    let text = serde_json::to_string_pretty(v)?;
    Ok(write_atomic(&path(store, name), &text)?)
}

fn render(s: &Settings, x: &[f32], sr: f32) -> Vec<f32> {
    let c = Control {
        mics: vec![MicCfg {
            name: "m".into(),
            ..Default::default()
        }],
        settings: *s,
        ..Default::default()
    };
    let clip = Clip {
        mics: vec![x.to_vec()],
        names: vec!["m".into()],
        sr,
        ..Default::default()
    };
    crate::engine::render(&c, Arc::new(clip), MIX)
}

/// One window of raw mic audio as numbers (seconds of talking, averages), or `None`
/// when it is not fit to learn from: little or no voice, quiet, clipped or noisy.
fn window(x: &[f32], sr: f32, anchor: &Settings) -> Option<(f32, Numbers, Measures)> {
    let seg = analyze::segment(x, sr, 0.0);
    let raw = analyze::measure(x, sr, &seg, true);
    let pitch = raw.pitch.as_ref()?;
    if raw.speech_seconds < WINDOW_SPEECH_S
        || raw.speech_db < MIN_SPEECH_DB
        || raw.clipped > 0
        || raw.snr_db < MIN_SNR_DB
        || pitch.voiced_pct < MIN_VOICED_PCT
        || raw.bands.is_empty()
    {
        return None;
    }
    let now = analyze::measure(&render(anchor, x, sr), sr, &seg, false);
    let regions =
        |m: &Measures| REGIONS.map(|k| m.regions.iter().find(|r| r.key == k).map_or(0.0, |r| r.diff_db));
    let tone = raw.tones.first();
    let n = Numbers {
        speech_db: raw.speech_db,
        noise_db: raw.noise_floor_db,
        snr_raw: raw.snr_db,
        pitch_hz: pitch.median_hz,
        pitch_low_hz: pitch.low_hz,
        pops: raw.plosives_per_min,
        sib_hz: raw.sibilance_hz,
        narrow: f32::from(u8::from(raw.narrowband)),
        hum: f32::from(u8::from(tone.is_some())),
        hum_hz: tone.map_or(0.0, |t| t.hz),
        snr_now: now.snr_db,
        sib_db: now.sibilance_db,
        raw_regions: regions(&raw),
        now_regions: regions(&now),
    };
    Some((raw.speech_seconds, n, now))
}

fn add(days: &mut Vec<Day>, today: u64, secs: f32, n: &Numbers) {
    days.retain(|d| today.saturating_sub(d.day) < DAYS);
    match days.iter_mut().find(|d| d.day == today) {
        Some(d) => {
            // Past the cap a day still follows new talking, as if it held that much.
            d.mean.toward(n, secs / (d.secs.min(DAY_CAP_S) + secs));
            d.secs += secs;
        }
        None => days.push(Day {
            day: today,
            secs,
            mean: *n,
        }),
    }
}

/// Talking kept (seconds) and its average, recent days weighing more.
fn combined(days: &[Day], today: u64) -> (f32, Numbers) {
    let (mut total, mut weight, mut mean) = (0.0, 0.0, Numbers::default());
    for d in days.iter().filter(|d| today.saturating_sub(d.day) < DAYS) {
        let w = d.secs.min(DAY_CAP_S) * DECAY.powi(today.saturating_sub(d.day) as i32);
        total += d.secs;
        weight += w;
        if weight > 0.0 {
            mean.toward(&d.mean, w / weight);
        }
    }
    (total, mean)
}

/// The doctor's small fixes for the averaged numbers, on top of `anchor`.
fn target(anchor: &Settings, n: &Numbers) -> Settings {
    let regions = |v: &[f32; 6]| {
        REGIONS
            .iter()
            .zip(v)
            .map(|(key, d)| Region {
                key,
                name: key,
                diff_db: *d,
            })
            .collect()
    };
    let raw = Measures {
        snr_db: n.snr_raw,
        plosives_per_min: n.pops,
        sibilance_hz: n.sib_hz,
        narrowband: n.narrow > 0.5,
        regions: regions(&n.raw_regions),
        pitch: Some(Pitch {
            median_hz: n.pitch_hz,
            low_hz: n.pitch_low_hz,
            ..Default::default()
        }),
        tones: if n.hum > 0.6 {
            vec![Tone {
                hz: n.hum_hz / n.hum,
                above_db: 0.0,
            }]
        } else {
            Vec::new()
        },
        ..Default::default()
    };
    let now = Measures {
        snr_db: n.snr_now,
        sibilance_db: n.sib_db,
        regions: regions(&n.now_regions),
        ..Default::default()
    };
    let mut s = *anchor;
    for fix in analyze::candidates(&raw, &now, anchor, false) {
        if let Ok(next) = analyze::apply(&s, &fix.changes) {
            s = next;
        }
    }
    s
}

/// `from` moved toward `to`, each number by a bounded amount. Things switched on or
/// off (an EQ band, the de-esser, the denoiser) change whole.
fn step(from: &Settings, to: &Settings) -> Settings {
    fn walk(key: &str, a: &Value, b: &Value) -> Value {
        match (a, b) {
            (Value::Object(x), Value::Object(y))
                if x.get("on") == y.get("on") && x.get("mode") == y.get("mode") =>
            {
                Value::Object(
                    y.iter()
                        .map(|(k, vb)| (k.clone(), x.get(k).map_or(vb.clone(), |va| walk(k, va, vb))))
                        .collect(),
                )
            }
            (Value::Array(x), Value::Array(y)) => {
                Value::Array(x.iter().zip(y).map(|(va, vb)| walk(key, va, vb)).collect())
            }
            (Value::Number(x), Value::Number(y)) => {
                let most = match key {
                    "hpf_hz" | "amount" => 10.0,
                    k if k.ends_with("_db") => 1.0,
                    _ => return b.clone(),
                };
                let (x, y) = (x.as_f64().unwrap_or(0.0), y.as_f64().unwrap_or(0.0));
                serde_json::json!(x + (y - x).clamp(-most, most))
            }
            _ => b.clone(),
        }
    }
    let va = serde_json::to_value(from).unwrap_or_default();
    let vb = serde_json::to_value(to).unwrap_or_default();
    serde_json::from_value::<Settings>(walk("", &va, &vb)).map_or(*from, |s| s.clamped())
}

/// Learn from one window of `m`'s raw audio. `current`: the settings on its layer.
/// True when `m` changed.
fn learn(m: &mut MicState, current: &Settings, x: &[f32], sr: f32, today: u64) -> bool {
    let known = [m.anchor, m.applied, m.suggestion];
    // Settings the user chose since: start again from them.
    let moved = !known.contains(&Some(*current));
    let anchor = match m.anchor {
        Some(a) if !moved => a,
        _ => *current,
    };
    let Some((secs, n, now)) = window(x, sr, &anchor) else {
        return false;
    };
    if moved {
        m.days.clear();
        m.suggestion = None;
        m.applied = None;
        m.anchor = Some(anchor);
    }
    add(&mut m.days, today, secs, &n);
    let (total, mean) = combined(&m.days, today);
    if total < MIN_TOTAL_S {
        return true;
    }
    let want = target(&anchor, &mean);
    let next = step(&m.suggestion.unwrap_or(anchor), &want);
    // A last check on the audio still in memory: never clearly worse than the anchor.
    let seg = analyze::segment(x, sr, 0.0);
    let heard = analyze::measure(&render(&next, x, sr), sr, &seg, false);
    if analyze::score(&heard) <= analyze::score(&now) + 0.5 {
        m.suggestion = Some(next);
    }
    true
}

/// The layer a mic's suggestion belongs to: the mixed mic when it is the only mic
/// without a chain of its own, else the mic's own.
fn layer_of(c: &Control, mic: &str) -> Option<u8> {
    let t = c.target(mic)?;
    let own = c.mics.get(t as usize)?.voice;
    Some(if !own && c.mics.len() == 1 { MIX } else { t })
}

/// Save the suggestion as a profile: "Adaptive", or "Adaptive 2" and on for other mics.
fn keep_profile(store: &Store, m: &mut MicState, s: &Settings) -> Res<()> {
    let mut p = Profile {
        description: "Learned from your calls by `micmic adaptive`; updated as it learns.".into(),
        voice: *s,
        ..Default::default()
    };
    if let Ok(old) = store.load(&m.profile) {
        p.name = old.name;
        store.save(&p, Some(&m.profile))?;
        return Ok(());
    }
    for n in 1..100 {
        p.name = if n == 1 {
            NAME.into()
        } else {
            format!("{NAME} {n}")
        };
        if store.load(&format!("{USER}{}", slug(&p.name))).is_err() {
            m.profile = store.save(&p, None)?;
            return Ok(());
        }
    }
    Err("too many profiles named Adaptive".into())
}

/// Put the suggestion on the mic's layer, keeping what was there for `doctor --undo`.
fn apply(store: &Store, m: &mut MicState) -> Res<Vec<String>> {
    let s = m.suggestion.ok_or("no suggestion yet")?;
    keep_profile(store, m, &s)?;
    let c = store.load_control();
    let t = layer_of(&c, &m.mic).ok_or_else(|| format!("{} is no longer in the config", m.mic))?;
    let layer = if t == MIX { "" } else { m.mic.as_str() };
    let lines = crate::doctor::save(store, layer, s, m.profile.clone())?;
    m.applied = Some(s);
    m.taken = true;
    Ok(lines)
}

/// Take one window of `mic`: learn, update its profile, and under `always` follow it.
fn update(store: &Store, mic: &str, x: &[f32], sr: f32, today: u64) -> Res<()> {
    let choice: Choice = read(store, "settings.json");
    if !choice.enabled {
        return Ok(());
    }
    let c = store.read_control()?;
    let Some(t) = layer_of(&c, mic) else {
        return Ok(());
    };
    let (current, id) = c
        .layer(t)
        .map(|(s, id, _)| (s.clamped(), id.to_string()))
        .ok_or("no such layer")?;
    let mut all: Learned = read(store, "learned.json");
    let i = all.mics.iter().position(|m| m.mic == mic).unwrap_or_else(|| {
        all.mics.push(MicState {
            mic: mic.into(),
            ..Default::default()
        });
        all.mics.len() - 1
    });
    let m = &mut all.mics[i];
    // `profile use Adaptive` counts as accepting.
    if !m.profile.is_empty() && id == m.profile && m.suggestion == Some(current) {
        m.applied = Some(current);
        m.taken = true;
    }
    let following = !id.is_empty() && id == m.profile && m.applied == Some(current);
    if !learn(m, &current, x, sr, today) {
        return Ok(());
    }
    if let (Some(s), Some(a)) = (m.suggestion, m.anchor) {
        if s != a || !m.profile.is_empty() {
            keep_profile(store, m, &s)?;
        }
        if choice.always && following {
            // Read again: the analysis took a while and the user may have changed things.
            let mut c = store.read_control()?;
            if s != current
                && let Some((settings, now_id, _)) = c.layer_mut(t)
                && *now_id == id
                && settings.clamped() == current
            {
                *settings = s;
                store.save_control(&c)?;
                m.applied = Some(s);
            }
        } else if choice.always && !m.taken && s != a {
            apply(store, m)?;
        }
    }
    write(store, "learned.json", &all)
}

/// The learning thread of a background run.
pub fn spawn(store: Store, shared: Arc<Shared>) {
    std::thread::spawn(move || {
        let mut taps: Vec<(Tap, Vec<f32>)> = Vec::new();
        let mut buf = vec![0.0f32; 1 << 16];
        let mut tick = 0u32;
        loop {
            if tick.is_multiple_of(5) {
                let on = read::<Choice>(&store, "settings.json").enabled;
                shared.learning.store(on, Ordering::Relaxed);
                if !on {
                    taps.iter_mut().for_each(|t| t.1 = Vec::new());
                }
            }
            tick = tick.wrapping_add(1);
            if let Some(new) = shared.take_taps() {
                taps = new.into_iter().map(|t| (t, Vec::new())).collect();
            }
            let on = shared.learning.load(Ordering::Relaxed);
            for (tap, window) in &mut taps {
                while tap.rx.occupied_len() > 0 {
                    let n = tap.rx.pop_slice(&mut buf);
                    if on {
                        window.extend_from_slice(&buf[..n]);
                    }
                }
                if window.len() >= (WINDOW_S * tap.sr) as usize {
                    let today = crate::service::now() / 86_400;
                    if let Err(e) = update(&store, &tap.name, window, tap.sr, today) {
                        crate::service::say(&format!("adaptive: {e}"));
                    }
                    window.clear();
                }
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    });
}

/// The learned mics with a suggestion that changes something.
fn suggesting(all: &Learned) -> impl Iterator<Item = usize> {
    all.mics
        .iter()
        .enumerate()
        .filter(|(_, m)| m.suggestion.is_some() && m.suggestion != m.anchor)
        .map(|(i, _)| i)
}

fn accept(store: &Store, mic: Option<&str>) -> Res<()> {
    let mut all: Learned = read(store, "learned.json");
    let q = mic.map(str::to_lowercase);
    let hits: Vec<usize> = suggesting(&all)
        .filter(|&i| {
            q.as_ref()
                .is_none_or(|q| all.mics[i].mic.to_lowercase().contains(q))
        })
        .collect();
    let i = match hits[..] {
        [i] => i,
        [] => return Err("nothing to accept yet; see `micmic adaptive status`".into()),
        _ => return Err("more than one mic has a suggestion: pick one with --mic NAME".into()),
    };
    let m = &mut all.mics[i];
    let lines = apply(store, m)?;
    let c = store.load_control();
    println!("Applied the suggestion for {}:", m.mic);
    for l in lines {
        println!("  {l}");
    }
    if layer_of(&c, &m.mic) != Some(MIX) && c.voice {
        println!(
            "The mixed mic's own processing still runs on top (`micmic profile use none` turns it off)."
        );
    }
    println!("Undo: micmic doctor --undo");
    write(store, "learned.json", &all)
}

fn status(store: &Store) {
    let choice: Choice = read(store, "settings.json");
    let all: Learned = read(store, "learned.json");
    println!(
        "Adaptive: {}{}",
        if choice.enabled { "on" } else { "off" },
        if !choice.enabled {
            " (`micmic adaptive on` starts learning)"
        } else if choice.always {
            ", always: suggestions are applied as they change"
        } else {
            ", suggest: nothing changes until `micmic adaptive accept`"
        }
    );
    if choice.enabled && !crate::service::status(store).is_some_and(|s| s.background) {
        println!("It learns only while micmic runs in the background: `micmic start`.");
    }
    let today = crate::service::now() / 86_400;
    for m in &all.mics {
        let (total, _) = combined(&m.days, today);
        println!(
            "\n{}: {:.0} s of talking on {} day(s).",
            m.mic,
            total,
            m.days.len()
        );
        match (m.suggestion, m.anchor) {
            (Some(s), Some(a)) if s != a => {
                let name = store.load(&m.profile).map_or(NAME.into(), |p| p.name);
                println!("Suggestion, saved as profile \"{name}\":");
                for (k, old, new) in analyze::diff(&a, &s) {
                    println!("  {k}: {old} -> {new}");
                }
            }
            (Some(_), _) => println!("Your settings fit what it hears; nothing to suggest."),
            _ => println!("Still listening: a suggestion needs {MIN_TOTAL_S:.0} s of clear talking."),
        }
    }
    if choice.enabled && all.mics.is_empty() {
        println!("Nothing learned yet.");
    }
}

pub fn run(store: &Store, cmd: AdaptiveCmd) -> Res<()> {
    let mut choice: Choice = read(store, "settings.json");
    match cmd {
        AdaptiveCmd::On => {
            choice.enabled = true;
            write(store, "settings.json", &choice)?;
            println!(
                "Adaptive is on. While micmic runs in the background (`micmic start`), it measures your\n\
                 voice on the mic in use. Only numbers are saved, on this computer; no audio is written\n\
                 to disk or sent anywhere. Not while muted or bypassed. It suggests a profile; nothing\n\
                 changes until `micmic adaptive accept`. See `micmic adaptive status`; `off` stops it."
            );
        }
        AdaptiveCmd::Off => {
            choice.enabled = false;
            write(store, "settings.json", &choice)?;
            println!("Adaptive is off. `micmic adaptive reset` forgets what it learned.");
        }
        AdaptiveCmd::Status => status(store),
        AdaptiveCmd::Accept { mic } => accept(store, mic.as_deref())?,
        AdaptiveCmd::Reset => {
            let mut all: Learned = read(store, "learned.json");
            // Keep which profile is whose, so it is updated rather than duplicated.
            for m in &mut all.mics {
                *m = MicState {
                    mic: std::mem::take(&mut m.mic),
                    profile: std::mem::take(&mut m.profile),
                    ..Default::default()
                };
            }
            write(store, "learned.json", &all)?;
            println!("Forgot what was learned. Your settings and profiles stay as they are.");
        }
        AdaptiveCmd::Use { mode } => {
            choice.always = mode == "always";
            if choice.always {
                choice.enabled = true;
            }
            write(store, "settings.json", &choice)?;
            if !choice.always {
                println!("Suggestions are applied only with `micmic adaptive accept`.");
                return Ok(());
            }
            println!(
                "Adaptive is on and followed: each change (a small step) is applied as it is learned,\n\
                 while the layer still uses the Adaptive profile. Picking another profile or\n\
                 changing settings stops that. `micmic adaptive use suggest` turns it off."
            );
            let all: Learned = read(store, "learned.json");
            match suggesting(&all).count() {
                0 => {}
                1 => accept(store, None)?,
                _ => println!("Apply each once: `micmic adaptive accept --mic NAME`."),
            }
        }
    }
    Ok(())
}

/// Is learning switched on (`micmic adaptive on`)?
pub fn is_on(store: &Store) -> bool {
    read::<Choice>(store, "settings.json").enabled
}

/// Switch learning on or off.
pub fn set_on(store: &Store, on: bool) -> Res<()> {
    let mut choice: Choice = read(store, "settings.json");
    choice.enabled = on;
    write(store, "settings.json", &choice)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analyze::tests::{SR, voice};

    /// Window length in tests: shorter than `WINDOW_S`, as debug builds are slow.
    const SECS: f32 = 8.0;

    /// Stand in for the days of talking a suggestion needs.
    fn heard_enough(m: &mut MicState) {
        m.days.iter_mut().for_each(|d| d.secs = MIN_TOTAL_S);
    }

    fn seed(store: &Store) {
        let mut all: Learned = read(store, "learned.json");
        all.mics.iter_mut().for_each(heard_enough);
        write(store, "learned.json", &all).unwrap();
    }

    fn temp(tag: &str) -> Store {
        let d = std::env::temp_dir().join(format!("micmic-adaptive-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        Store::new(d)
    }

    fn one_mic(store: &Store) {
        store
            .save_control(&Control {
                mics: vec![MicCfg {
                    name: "m".into(),
                    ..Default::default()
                }],
                ..Default::default()
            })
            .unwrap();
    }

    #[test]
    fn a_steady_voice_converges_after_enough_talking() {
        let x = voice(120.0, SECS, None);
        let current = Settings::default();
        let mut m = MicState::default();
        learn(&mut m, &current, &x, SR, 100);
        assert!(m.suggestion.is_none(), "one window is not enough");
        heard_enough(&mut m);
        let all: Vec<Settings> = (0..12)
            .map(|_| {
                learn(&mut m, &current, &x, SR, 100);
                m.suggestion.expect("a suggestion")
            })
            .collect();
        let last = all[11];
        assert_ne!(last, current, "this voice has something to fix");
        assert!(all[8..].iter().all(|s| *s == last), "still moving");
        // Each update is small.
        let mut prev = current;
        for s in all {
            for (key, a, b) in analyze::diff(&prev, &s) {
                if key.starts_with("macros.") {
                    let d = b.as_f64().unwrap() - a.as_f64().unwrap();
                    assert!(d.abs() <= 1.01, "{key} moved {d}");
                }
            }
            prev = s;
        }
    }

    #[test]
    fn silence_noise_quiet_and_clipped_teach_nothing() {
        let mut seed = 1u32;
        let noise: Vec<f32> = (0..(SR * SECS) as usize)
            .map(|i| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                // Bursts of noise: loud enough to count as sound, with no pitch.
                let a = if (i as f32 / SR) % 2.0 < 1.0 { 0.2 } else { 0.001 };
                a * (seed as f32 / u32::MAX as f32 - 0.5)
            })
            .collect();
        let speech = voice(120.0, SECS, None);
        let quiet: Vec<f32> = speech.iter().map(|v| v * 0.02).collect();
        let clipped: Vec<f32> = speech.iter().map(|v| (v * 30.0).clamp(-1.0, 1.0)).collect();
        let buried: Vec<f32> = speech.iter().zip(&noise).map(|(a, b)| a * 0.3 + b).collect();
        let silence = vec![0.0; speech.len()];
        let mut m = MicState::default();
        for (what, x) in [
            ("silence", &silence),
            ("noise", &noise),
            ("quiet", &quiet),
            ("clipped", &clipped),
            ("buried", &buried),
        ] {
            assert!(
                !learn(&mut m, &Settings::default(), x, SR, 100),
                "learned from {what}"
            );
        }
        assert!(m.days.is_empty() && m.suggestion.is_none());
    }

    #[test]
    fn recent_days_weigh_more_and_old_ones_go() {
        let at = |db: f32| Numbers {
            speech_db: db,
            ..Default::default()
        };
        let mut days = Vec::new();
        add(&mut days, 1, 100.0, &at(-40.0));
        add(&mut days, 20, 100.0, &at(-30.0));
        assert_eq!(days.len(), 1, "older than two weeks");
        add(&mut days, 23, 100.0, &at(-20.0));
        let (total, mean) = combined(&days, 23);
        assert_eq!(total, 200.0);
        assert!(mean.speech_db > -25.0, "{}", mean.speech_db);
    }

    #[test]
    fn settings_the_user_changes_start_the_learning_again() {
        let x = voice(120.0, SECS, None);
        let mut m = MicState::default();
        learn(&mut m, &Settings::default(), &x, SR, 100);
        heard_enough(&mut m);
        learn(&mut m, &Settings::default(), &x, SR, 100);
        assert!(m.suggestion.is_some());
        let mine = Settings {
            hpf_hz: 140.0,
            ..Default::default()
        };
        learn(&mut m, &mine, &x, SR, 100);
        assert_eq!(m.anchor, Some(mine));
        assert!(m.suggestion.is_none());
        assert_eq!(m.days.len(), 1);
    }

    #[test]
    fn suggested_saved_applied_only_on_accept_and_undone() {
        let store = temp("accept");
        one_mic(&store);
        let x = voice(120.0, SECS, None);
        update(&store, "m", &x, SR, 100).unwrap();
        assert!(read::<Learned>(&store, "learned.json").mics.is_empty(), "off");
        write(
            &store,
            "settings.json",
            &Choice {
                enabled: true,
                always: false,
            },
        )
        .unwrap();
        update(&store, "m", &x, SR, 100).unwrap();
        seed(&store);
        update(&store, "m", &x, SR, 100).unwrap();
        assert!(store.load("user:adaptive").is_ok(), "listed as a profile");
        assert_eq!(store.load_control().settings, Settings::default(), "not applied");
        accept(&store, None).unwrap();
        let c = store.load_control();
        assert_eq!(c.profile, "user:adaptive");
        assert_ne!(c.settings, Settings::default());
        crate::doctor::undo(&store).unwrap();
        assert_eq!(store.load_control().settings, Settings::default());
        let _ = std::fs::remove_dir_all(store.dir());
    }

    #[test]
    fn always_follows_until_another_profile_is_picked() {
        let store = temp("always");
        one_mic(&store);
        write(
            &store,
            "settings.json",
            &Choice {
                enabled: true,
                always: true,
            },
        )
        .unwrap();
        let x = voice(120.0, SECS, None);
        update(&store, "m", &x, SR, 100).unwrap();
        seed(&store);
        for _ in 0..3 {
            update(&store, "m", &x, SR, 100).unwrap();
        }
        let followed = store.load_control().settings;
        assert_eq!(
            Some(followed),
            read::<Learned>(&store, "learned.json").mics[0].suggestion
        );
        // The user goes back: it does not put itself on again.
        crate::doctor::undo(&store).unwrap();
        seed(&store);
        for _ in 0..3 {
            update(&store, "m", &x, SR, 100).unwrap();
        }
        assert_eq!(store.load_control().settings, Settings::default());
        let _ = std::fs::remove_dir_all(store.dir());
    }
}
