//! Voice analyzer for `micmic doctor`. Runs on a recorded take, off the audio
//! thread.
//!
//! `segment` decides once, on the raw take, where the room tone and the talking
//! are. `measure` reads any render of the take over those same frames, so raw,
//! current and proposed numbers compare like with like. `check` rejects a take that
//! cannot be tuned on, `findings` says in plain words what it hears, `candidates`
//! lists fixes in chain order, and `score` ranks renders (lower is better) so the
//! doctor keeps only the fixes that measurably help.

use crate::dsp::biquad::{Biquad, Coefs, Kind};
use crate::dsp::denoise::Mode;
use crate::dsp::fft::power_spectrum;
use crate::dsp::{Settings, db, rms_db};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// Long-term average speech spectrum, 1/3 octave, dB at 70 dB SPL overall: the
/// "Combined" column of Table II in Byrne et al., "An international comparison of
/// long-term average speech spectra", J. Acoust. Soc. Am. 96(4), 1994,
/// doi:10.1121/1.410152. Male and female talkers agree within about 2 dB from
/// 250 to 5000 Hz. Only the shape matters here.
const LTASS: [(f32, f32); 23] = [
    (80.0, 43.5),
    (100.0, 54.4),
    (125.0, 57.7),
    (160.0, 56.8),
    (200.0, 60.2),
    (250.0, 60.3),
    (315.0, 59.0),
    (400.0, 62.1),
    (500.0, 62.1),
    (630.0, 60.5),
    (800.0, 56.8),
    (1000.0, 53.7),
    (1250.0, 53.0),
    (1600.0, 52.0),
    (2000.0, 48.7),
    (2500.0, 48.1),
    (3150.0, 46.8),
    (4000.0, 45.6),
    (5000.0, 44.5),
    (6300.0, 44.3),
    (8000.0, 43.7),
    (10000.0, 43.4),
    (12500.0, 41.3),
];

/// The same table's (male, female) columns for the bands below 250 Hz, in the
/// order of `LTASS` (80 to 200 Hz), where the two differ with the pitch.
const LTASS_LOW: [(f32, f32); 5] = [
    (43.5, 36.0),
    (54.4, 37.5),
    (57.7, 40.1),
    (56.8, 53.4),
    (58.2, 62.2),
];
/// Median pitch between typical male and female pitch. A rule of thumb, not from the
/// paper.
const FEMALE_PITCH_HZ: f32 = 165.0;
/// The low bands move from the male to the female curve over this many Hz around
/// `FEMALE_PITCH_HZ`, so a voice near it is not judged differently from day to day.
const PITCH_BLEND_HZ: f32 = 40.0;
/// Lowest band compared against the female curve: at 125 Hz and under it holds
/// next to no voice, so a voice just above `FEMALE_PITCH_HZ` would read as boomy.
const FEMALE_LOWEST_HZ: f32 = 140.0;

/// The speech spectrum to compare a voice of this pitch against; the combined
/// curve when no pitch was found.
fn reference(pitch: Option<&Pitch>) -> [(f32, f32); 23] {
    let mut r = LTASS;
    if let Some(p) = pitch {
        let w = ((p.median_hz - FEMALE_PITCH_HZ) / PITCH_BLEND_HZ + 0.5).clamp(0.0, 1.0);
        for (band, (male, female)) in r.iter_mut().zip(LTASS_LOW) {
            band.1 = male + (female - male) * w;
        }
    }
    r
}

/// Regions of the voice, each tied to an emphasis control: [low, high) in Hz, so
/// every 1/3-octave band belongs to one region at most.
const REGIONS: [(&str, &str, f32, f32); 6] = [
    ("warmth", "Body (chest)", 120.0, 250.0),
    ("mud", "Low-mid thickness", 250.0, 400.0),
    ("boxy", "Boxiness", 400.0, 800.0),
    ("nasal", "Around 1 kHz", 800.0, 1600.0),
    ("presence", "Presence (consonants)", 1600.0, 5000.0),
    ("air", "Air (breath, sparkle)", 8000.0, 13000.0),
];

/// Least talking worth tuning on, seconds.
pub const MIN_SPEECH_S: f32 = 8.0;
/// Frames closer than this to talking are not room tone (word tails, breaths).
const NEAR_FRAMES: usize = 5;

/// Where the room tone and the talking are, decided once on the raw take.
#[derive(Clone, Debug, Default)]
pub struct Segments {
    /// Samples per frame (20 ms).
    pub hop: usize,
    /// Per frame: talking.
    pub speech: Vec<bool>,
    /// Per frame: room tone (the quiet start, and pauses well away from talking).
    pub room: Vec<bool>,
    /// Seconds of the quiet start that were as loud as talking.
    pub quiet_loud_s: f32,
    /// The voice's pitch, from the raw take. Bands below its low end carry no
    /// voice and are left out of the tone comparison.
    pub pitch: Option<Pitch>,
}

/// Find the talking: frames 10 dB above the room, after the quiet start of
/// `quiet_secs` (0 when the take has none).
pub fn segment(raw: &[f32], sr: f32, quiet_secs: f32) -> Segments {
    let hop = ((sr * 0.02) as usize).max(1);
    let levels: Vec<f32> = raw.chunks(hop).map(rms_db).collect();
    let n = levels.len();
    let frame = |s: f32| ((s.max(0.0) * sr) as usize / hop).min(n);
    let first = frame(quiet_secs);
    let quiet = if quiet_secs > 1.0 {
        frame(0.5)..frame(quiet_secs - 0.2)
    } else {
        0..0
    };
    let all = percentile(&levels[first..], 0.1);
    let floor = if quiet.len() >= 25 {
        percentile(&levels[quiet.clone()], 0.5).min(all)
    } else {
        all
    }
    .max(-100.0);
    let thresh = (floor + 10.0).max(-60.0);
    let speech: Vec<bool> = levels
        .iter()
        .enumerate()
        .map(|(i, l)| i >= first && *l > thresh)
        .collect();
    let room = (0..n)
        .map(|i| {
            quiet.contains(&i)
                || (i >= first
                    && !speech[i.saturating_sub(NEAR_FRAMES)..(i + NEAR_FRAMES + 1).min(n)]
                        .iter()
                        .any(|s| *s))
        })
        .collect();
    let loud = levels[quiet.clone()].iter().filter(|l| **l > thresh).count();
    let pitch = pitch(raw, sr, &speech, hop);
    Segments {
        hop,
        speech,
        room,
        quiet_loud_s: loud as f32 * hop as f32 / sr,
        pitch,
    }
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Band {
    pub hz: f32,
    /// Level relative to the reference shape, after removing the overall offset.
    pub diff_db: f32,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Region {
    pub key: &'static str,
    pub name: &'static str,
    pub diff_db: f32,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Pitch {
    pub median_hz: f32,
    pub low_hz: f32,
    pub high_hz: f32,
    /// Range between the 10th and 90th percentile, semitones.
    pub range_st: f32,
    /// Share of speech frames with a clear pitch.
    pub voiced_pct: f32,
    /// Harmonics-to-noise ratio of voiced frames (lower = breathier or rougher).
    pub hnr_db: f32,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Tone {
    pub hz: f32,
    /// How far the peak stands above nearby frequencies, dB.
    pub above_db: f32,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Measures {
    pub seconds: f32,
    pub speech_seconds: f32,
    /// Average level while talking, dBFS RMS.
    pub speech_db: f32,
    pub peak_db: f32,
    /// Places where the signal sat at full scale for 3 samples or more.
    pub clipped: usize,
    /// Median level of the room tone, dBFS RMS.
    pub noise_floor_db: f32,
    pub snr_db: f32,
    pub pitch: Option<Pitch>,
    pub bands: Vec<Band>,
    pub regions: Vec<Region>,
    /// Slope 250 Hz–8 kHz in dB per octave, and the reference's.
    pub tilt_db_oct: f32,
    pub ref_tilt_db_oct: f32,
    /// 95th percentile of the 5–9 kHz share of each speech frame, dB.
    pub sibilance_db: f32,
    /// Where the "s" sounds peak (full measure only).
    pub sibilance_hz: f32,
    /// Pops from "p" and "b", per minute of talking.
    pub plosives_per_min: f32,
    /// Narrow peaks in the room tone: mains hum and whines (full measure only).
    pub tones: Vec<Tone>,
    /// True when almost nothing comes through above 8 kHz.
    pub narrowband: bool,
}

/// One change to the settings: a dotted path into the settings JSON and a value.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Change {
    pub path: String,
    pub value: Value,
}

#[derive(Clone, Debug, Serialize)]
pub struct Finding {
    /// "ok", "fix" or "info".
    pub level: &'static str,
    pub text: String,
}

/// What a fix is meant to improve, so its effect can be shown.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub enum Aim {
    Pops,
    Hum,
    Noise,
    Region(&'static str),
    Sibilance,
    /// Pops again, with the de-popper (after the low cut has had its turn).
    Blast,
    /// Fitted to the voice itself (its pitch or level), not to a reading of the take.
    Voice,
}

#[derive(Clone, Debug, Serialize)]
pub struct Suggestion {
    pub title: String,
    pub why: String,
    pub changes: Vec<Change>,
    pub aim: Aim,
}

/// Something wrong with the take itself.
#[derive(Clone, Debug)]
pub struct Problem {
    /// Tuning on this take would mislead: record again after fixing it.
    pub redo: bool,
    pub text: String,
}

fn percentile(v: &[f32], p: f32) -> f32 {
    if v.is_empty() {
        return -120.0;
    }
    let mut s = v.to_vec();
    s.sort_by(f32::total_cmp);
    s[((s.len() - 1) as f32 * p).round() as usize]
}

/// Mean of powers in dB, returned in dB.
fn power_mean_db(v: impl Iterator<Item = f32>) -> f32 {
    let (mut sum, mut n) = (0.0f64, 0usize);
    for d in v {
        sum += 10f64.powf(d as f64 / 10.0);
        n += 1;
    }
    if n == 0 {
        -120.0
    } else {
        (10.0 * (sum / n as f64).log10()) as f32
    }
}

/// Least-squares slope of `y` against log2 of `x`.
fn slope_per_octave(pts: &[(f32, f32)]) -> f32 {
    let n = pts.len() as f32;
    if n < 2.0 {
        return 0.0;
    }
    let xs: Vec<f32> = pts.iter().map(|p| p.0.log2()).collect();
    let mx = xs.iter().sum::<f32>() / n;
    let my = pts.iter().map(|p| p.1).sum::<f32>() / n;
    let num: f32 = xs.iter().zip(pts).map(|(x, p)| (x - mx) * (p.1 - my)).sum();
    let den: f32 = xs.iter().map(|x| (x - mx).powi(2)).sum();
    if den > 0.0 { num / den } else { 0.0 }
}

/// Runs of 3 or more samples at full scale.
fn clip_events(x: &[f32]) -> usize {
    let (mut events, mut run) = (0, 0);
    for v in x {
        if v.abs() >= 0.99 {
            run += 1;
            if run == 3 {
                events += 1;
            }
        } else {
            run = 0;
        }
    }
    events
}

/// Measure one render of the take over the frames `seg` found on the raw take.
/// `full` adds what is only needed once, on the raw take: where the "s" sounds
/// peak, steady tones, and the pitch.
pub fn measure(x: &[f32], sr: f32, seg: &Segments, full: bool) -> Measures {
    let mut m = Measures {
        seconds: x.len() as f32 / sr,
        ..Default::default()
    };
    let hop = seg.hop.max(1);
    let levels: Vec<f32> = x.chunks(hop).map(rms_db).collect();
    let flag = |mask: &[bool], i: usize| mask.get(i).copied().unwrap_or(false);
    let pick = |mask: &[bool]| -> Vec<f32> {
        levels
            .iter()
            .enumerate()
            .filter(|(i, _)| flag(mask, *i))
            .map(|(_, l)| *l)
            .collect()
    };
    let (talk, room) = (pick(&seg.speech), pick(&seg.room));
    m.noise_floor_db = if room.is_empty() {
        percentile(&levels, 0.1)
    } else {
        percentile(&room, 0.5)
    }
    .max(-100.0);
    m.speech_seconds = talk.len() as f32 * hop as f32 / sr;
    m.speech_db = power_mean_db(talk.iter().copied());
    m.snr_db = m.speech_db - m.noise_floor_db;
    m.peak_db = db(x.iter().fold(0.0f32, |a, v| a.max(v.abs())));
    m.clipped = clip_events(x);
    if m.speech_seconds < 1.0 {
        return m;
    }
    let is_speech = |start: usize, len: usize| {
        let (a, b) = (start / hop, ((start + len) / hop).min(seg.speech.len()));
        a < b && seg.speech[a..b].iter().filter(|s| **s).count() * 2 > b - a
    };

    // Long-term spectrum of speech, and the sibilance share of each frame.
    let n = if sr > 30000.0 { 4096 } else { 2048 };
    let bin_hz = sr / n as f32;
    let (mut re, mut im, mut pw) = (Vec::new(), Vec::new(), Vec::new());
    let mut ltas = vec![0.0f64; n / 2 + 1];
    let mut count = 0;
    let mut sib = Vec::new();
    let band_sum = |pw: &[f32], lo: f32, hi: f32| -> f32 {
        let (a, b) = (
            (lo / bin_hz).ceil() as usize,
            ((hi / bin_hz).floor() as usize).min(pw.len() - 1),
        );
        if a > b { 0.0 } else { pw[a..=b].iter().sum() }
    };
    let mut start = 0;
    while start + n <= x.len() {
        if is_speech(start, n) {
            power_spectrum(&x[start..start + n], &mut re, &mut im, &mut pw);
            for (l, p) in ltas.iter_mut().zip(&pw) {
                *l += *p as f64;
            }
            count += 1;
            let total = band_sum(&pw, 80.0, sr / 2.0 * 0.95);
            if sr > 19000.0 && total > 0.0 {
                sib.push((start, db(band_sum(&pw, 5000.0, 9000.0) / total) / 2.0));
            }
        }
        start += n / 2;
    }
    let ltas: Vec<f32> = ltas.iter().map(|v| (v / count.max(1) as f64) as f32).collect();
    // db() is 20·log10, powers need 10·log10: halve.
    let pdb = |p: f32| db(p.max(1e-20)) / 2.0;

    let ltass = reference(seg.pitch.as_ref());
    let mut raw = Vec::new();
    for (hz, r) in ltass {
        let (lo, hi) = (hz * 2f32.powf(-1.0 / 6.0), hz * 2f32.powf(1.0 / 6.0));
        if hi > sr * 0.47 {
            break;
        }
        raw.push((hz, pdb(band_sum(&ltas, lo, hi)) - r));
    }
    let mid: Vec<f32> = raw
        .iter()
        .filter(|(hz, _)| (200.0..=5000.0).contains(hz))
        .map(|b| b.1)
        .collect();
    let offset = mid.iter().sum::<f32>() / mid.len().max(1) as f32;
    // Below the voice's lowest pitch there is no voice, only rumble and hum.
    let lowest = seg.pitch.as_ref().map_or(0.0, |p| {
        let voice = p.low_hz * 0.85;
        if p.median_hz >= FEMALE_PITCH_HZ {
            voice.max(FEMALE_LOWEST_HZ)
        } else {
            voice
        }
    });
    m.bands = raw
        .iter()
        .filter(|(hz, _)| *hz >= lowest)
        .map(|(hz, d)| Band {
            hz: *hz,
            diff_db: d - offset,
        })
        .collect();
    m.regions = REGIONS
        .iter()
        .map(|(key, name, lo, hi)| {
            let inside: Vec<f32> = m
                .bands
                .iter()
                .filter(|b| b.hz >= *lo && b.hz < *hi)
                .map(|b| b.diff_db)
                .collect();
            Region {
                key,
                name,
                diff_db: if inside.is_empty() {
                    0.0
                } else {
                    inside.iter().sum::<f32>() / inside.len() as f32
                },
            }
        })
        .collect();
    let tilt_pts: Vec<(f32, f32)> = raw
        .iter()
        .zip(ltass)
        .filter(|((hz, _), _)| (250.0..=8000.0).contains(hz))
        .map(|((hz, d), (_, r))| (*hz, d + r))
        .collect();
    m.tilt_db_oct = slope_per_octave(&tilt_pts);
    let ref_pts: Vec<(f32, f32)> = LTASS
        .iter()
        .filter(|(hz, _)| (250.0..=8000.0).contains(hz))
        .copied()
        .collect();
    m.ref_tilt_db_oct = slope_per_octave(&ref_pts);
    m.narrowband = m
        .bands
        .iter()
        .filter(|b| b.hz >= 8000.0)
        .all(|b| b.diff_db < -20.0)
        && m.bands.iter().any(|b| b.hz >= 8000.0);
    let shares: Vec<f32> = sib.iter().map(|s| s.1).collect();
    m.sibilance_db = percentile(&shares, 0.95);
    if full {
        m.sibilance_hz = sibilance_peak(x, sr, n, &sib, &ltas);
        m.tones = tones(x, sr, &seg.room, hop);
        m.pitch = seg.pitch.clone();
    }
    m.plosives_per_min = plosives(x, sr, m.speech_db, seg) / (m.speech_seconds / 60.0).max(1e-3);
    m
}

/// Where the "s" sounds peak: the frames with the most 5–9 kHz energy, against the
/// average spectrum, so the answer is not pulled down by the vowels.
fn sibilance_peak(x: &[f32], sr: f32, n: usize, sib: &[(usize, f32)], ltas: &[f32]) -> f32 {
    let bin_hz = sr / n as f32;
    let (a, b) = (
        (4500.0 / bin_hz) as usize,
        ((9000.0 / bin_hz) as usize).min(ltas.len() - 1),
    );
    let shares: Vec<f32> = sib.iter().map(|s| s.1).collect();
    let cut = percentile(&shares, 0.9);
    let (mut re, mut im, mut pw) = (Vec::new(), Vec::new(), Vec::new());
    let mut sum = vec![0.0f64; ltas.len()];
    let mut count = 0;
    for (start, share) in sib {
        if *share >= cut {
            power_spectrum(&x[*start..*start + n], &mut re, &mut im, &mut pw);
            for (s, p) in sum.iter_mut().zip(&pw) {
                *s += *p as f64;
            }
            count += 1;
        }
    }
    if a >= b || count == 0 {
        return 6500.0;
    }
    let k = (a..=b)
        .max_by(|i, j| {
            let r = |k: usize| sum[k] / (ltas[k] as f64).max(1e-20);
            r(*i).total_cmp(&r(*j))
        })
        .unwrap_or(a);
    (k as f32 * bin_hz / 100.0).round() * 100.0
}

/// Bursts of energy below 80 Hz, while talking, that jump well above what came
/// just before and carry most of the sound: a voiced onset also jumps, but its
/// energy sits in the harmonics above.
fn plosives(x: &[f32], sr: f32, speech_db: f32, seg: &Segments) -> f32 {
    let mut lp = Biquad::new(Coefs::new(Kind::LowPass, sr, 80.0, 0.707, 0.0));
    let mut lp2 = Biquad::new(Coefs::new(Kind::LowPass, sr, 80.0, 0.707, 0.0));
    let hop = ((sr * 0.01) as usize).max(1);
    let mut buf = vec![0.0; hop];
    let mut hist = [-120.0f32; 5];
    let (mut count, mut quiet) = (0u32, 0u32);
    for (i, c) in x.chunks(hop).enumerate() {
        buf.clear();
        buf.extend(c.iter().map(|v| lp2.tick(lp.tick(*v))));
        let l = rms_db(&buf);
        let whole = rms_db(c);
        let before = hist.iter().fold(-120.0f32, |a, v| a.max(*v));
        let f = i * hop / seg.hop.max(1);
        let talking = (f..f + 3).any(|k| seg.speech.get(k).copied().unwrap_or(false));
        if talking && quiet == 0 && l > speech_db - 12.0 && l > before + 12.0 && l > whole - 6.0 {
            count += 1;
            quiet = 10; // one pop per 100 ms at most
        }
        quiet = quiet.saturating_sub(1);
        hist.rotate_left(1);
        hist[4] = l;
    }
    count as f32
}

/// Narrow peaks in the room tone: mains hum (50/60 Hz and harmonics) and whines.
fn tones(x: &[f32], sr: f32, room: &[bool], hop: usize) -> Vec<Tone> {
    let n = 16384.min(x.len().next_power_of_two() / 2).max(1024);
    let bin_hz = sr / n as f32;
    let (mut re, mut im, mut pw) = (Vec::new(), Vec::new(), Vec::new());
    let mut avg = vec![0.0f32; n / 2 + 1];
    let mut count = 0;
    let mut start = 0;
    while start + n <= x.len() && count < 40 {
        let (a, b) = (start / hop, ((start + n) / hop).min(room.len()));
        if a < b && room[a..b].iter().all(|r| *r) {
            power_spectrum(&x[start..start + n], &mut re, &mut im, &mut pw);
            for (v, p) in avg.iter_mut().zip(&pw) {
                *v += p;
            }
            count += 1;
            start += n / 2;
        } else {
            start += hop * 5;
        }
    }
    if count == 0 {
        return Vec::new();
    }
    let ldb: Vec<f32> = avg.iter().map(|p| db(p.max(1e-20)) / 2.0).collect();
    let around = |k: usize| -> f32 {
        // Median of the neighbourhood 8–40 Hz away on both sides.
        let (a, b) = ((8.0 / bin_hz).ceil() as usize, (40.0 / bin_hz).ceil() as usize);
        let mut v: Vec<f32> = (a..=b)
            .flat_map(|d| [k.checked_sub(d), Some(k + d)])
            .flatten()
            .filter(|i| *i < ldb.len())
            .map(|i| ldb[i])
            .collect();
        v.sort_by(f32::total_cmp);
        v.get(v.len() / 2).copied().unwrap_or(-120.0)
    };
    let mut found: Vec<Tone> = Vec::new();
    let lo = (45.0 / bin_hz) as usize;
    let hi = ((8000.0 / bin_hz) as usize).min(ldb.len() - 2);
    for k in lo.max(1)..hi {
        if ldb[k] >= ldb[k - 1] && ldb[k] > ldb[k + 1] && ldb[k] > -100.0 {
            let above = ldb[k] - around(k);
            if above > 12.0 {
                found.push(Tone {
                    hz: (k as f32 * bin_hz * 10.0).round() / 10.0,
                    above_db: above,
                });
            }
        }
    }
    found.sort_by(|a, b| b.above_db.total_cmp(&a.above_db));
    found.truncate(3);
    found
}

/// YIN pitch tracking on a copy decimated to about 16 kHz.
fn pitch(x: &[f32], sr: f32, speech: &[bool], hop: usize) -> Option<Pitch> {
    let d = ((sr / 16000.0).round() as usize).max(1);
    let fs = sr / d as f32;
    let mut a = Biquad::new(Coefs::new(Kind::LowPass, sr, fs * 0.4, 0.707, 0.0));
    let mut b = Biquad::new(Coefs::new(Kind::LowPass, sr, fs * 0.4, 0.707, 0.0));
    let y: Vec<f32> = x.iter().map(|v| b.tick(a.tick(*v))).step_by(d).collect();
    let w = (fs * 0.04) as usize;
    let (tmin, tmax) = ((fs / 400.0) as usize, (fs / 60.0) as usize);
    let step = (fs * 0.02) as usize;
    let mut f0s = Vec::new();
    let mut hnrs = Vec::new();
    let mut frames = 0;
    let mut diff = vec![0.0f32; tmax + 2];
    let mut start = 0;
    while start + w + tmax + 1 < y.len() {
        let si = (start * d) / hop;
        if si < speech.len() && speech[si] {
            frames += 1;
            let f = &y[start..start + w + tmax + 1];
            for (tau, dv) in diff.iter_mut().enumerate().take(tmax + 1).skip(1) {
                *dv = (0..w).map(|i| (f[i] - f[i + tau]).powi(2)).sum();
            }
            // Cumulative mean normalised difference.
            let mut run = 0.0;
            for (tau, dv) in diff.iter_mut().enumerate().take(tmax + 1).skip(1) {
                run += *dv;
                *dv = if run > 0.0 { *dv * tau as f32 / run } else { 1.0 };
            }
            let mut best = None;
            let mut tau = tmin;
            while tau < tmax {
                if diff[tau] < 0.15 {
                    while tau + 1 < tmax && diff[tau + 1] < diff[tau] {
                        tau += 1;
                    }
                    best = Some(tau);
                    break;
                }
                tau += 1;
            }
            if let Some(t) = best {
                let (l, c, r) = (diff[t - 1], diff[t], diff[t + 1]);
                let den = l + r - 2.0 * c;
                let shift = if den.abs() > 1e-9 {
                    0.5 * (l - r) / den
                } else {
                    0.0
                };
                f0s.push(fs / (t as f32 + shift.clamp(-1.0, 1.0)));
                // Normalised autocorrelation at the period gives the harmonic share.
                let (mut xy, mut xx, mut yy) = (0.0f32, 0.0f32, 0.0f32);
                for i in 0..w {
                    xy += f[i] * f[i + t];
                    xx += f[i] * f[i];
                    yy += f[i + t] * f[i + t];
                }
                let rr = (xy / (xx * yy).sqrt().max(1e-12)).clamp(0.0, 0.9999);
                hnrs.push(10.0 * (rr / (1.0 - rr)).log10());
            }
        }
        start += step;
    }
    if f0s.len() < 10 {
        return None;
    }
    let (lo, hi) = (percentile(&f0s, 0.1), percentile(&f0s, 0.9));
    Some(Pitch {
        median_hz: percentile(&f0s, 0.5),
        low_hz: lo,
        high_hz: hi,
        range_st: 12.0 * (hi / lo).log2(),
        voiced_pct: 100.0 * f0s.len() as f32 / frames.max(1) as f32,
        hnr_db: percentile(&hnrs, 0.5),
    })
}

fn num(v: f32) -> Value {
    json!((v * 10.0).round() / 10.0)
}

/// Too little level to tune on: under -45 dBFS, unless the room is so quiet (30 dB
/// below the voice) that a soft voice down to -50 dBFS still stands clear of it.
pub fn too_quiet(voice_db: f32, room_db: f32) -> bool {
    voice_db < -50.0 || (voice_db < -45.0 && voice_db - room_db < 30.0)
}

/// What is wrong with the take itself, worst first. Problems with `redo` make the
/// take unfit for tuning: they are fixed at the mic or in the room, then recorded
/// again.
pub fn check(raw: &Measures, seg: &Segments) -> Vec<Problem> {
    let mut p = Vec::new();
    let mut say = |redo, text: String| p.push(Problem { redo, text });
    if seg.quiet_loud_s > 0.3 {
        say(
            true,
            format!(
                "There was sound during the quiet start ({:.1} s of it). Stay silent for the first seconds: no talking, typing or clicks.",
                seg.quiet_loud_s
            ),
        );
    }
    if raw.clipped >= 3 {
        say(
            true,
            format!(
                "The mic clipped {} times: its input level is too high. Lower it in your system sound settings; clipping cannot be undone afterwards.",
                raw.clipped
            ),
        );
    } else if raw.clipped > 0 || raw.peak_db > -1.0 {
        say(
            false,
            format!(
                "Peaks reach {:.1} dBFS. A slightly lower input level leaves headroom for laughs and loud words.",
                raw.peak_db
            ),
        );
    }
    if raw.speech_seconds >= 1.0 && too_quiet(raw.speech_db, raw.noise_floor_db) {
        say(
            true,
            format!(
                "Very quiet ({:.0} dBFS while talking). Move closer to the mic or raise its input level in your system sound settings.",
                raw.speech_db
            ),
        );
    } else if raw.speech_seconds >= 1.0 && raw.speech_db < -38.0 {
        say(
            false,
            format!(
                "A bit quiet ({:.0} dBFS while talking). Raising the mic's input level gives a cleaner result than boosting here.",
                raw.speech_db
            ),
        );
    }
    if raw.speech_seconds < MIN_SPEECH_S && raw.peak_db < -30.0 {
        say(
            true,
            format!(
                "Very quiet: hardly any voice reached the mic (peaks {:.0} dBFS). Check it is not muted, move closer or raise its input level in your system sound settings.",
                raw.peak_db
            ),
        );
    } else if raw.speech_seconds < MIN_SPEECH_S {
        say(
            true,
            format!(
                "Only {:.0} s of talking found; at least {MIN_SPEECH_S:.0} s are needed. Read every line, in your normal call voice.",
                raw.speech_seconds
            ),
        );
    }
    if raw.speech_seconds >= MIN_SPEECH_S && raw.snr_db < 10.0 {
        say(
            false,
            format!(
                "Very noisy: your voice is only {:.0} dB above the room. Fixing the noise itself (fan, window, distance to the mic) helps far more than any setting.",
                raw.snr_db
            ),
        );
    }
    p.sort_by_key(|x| !x.redo);
    p
}

/// What the doctor hears, in plain words: `raw` is the mic as it is, `now` the
/// current settings (what goes out today).
pub fn findings(raw: &Measures, now: &Measures) -> Vec<Finding> {
    let mut f = Vec::new();
    let mut say = |level, text: String| f.push(Finding { level, text });
    say(
        "ok",
        format!(
            "Level: {:.0} dBFS while talking, peaks {:.0} dBFS.",
            raw.speech_db, raw.peak_db
        ),
    );
    match now.snr_db {
        s if s >= 30.0 => say("ok", format!("Quiet background: voice {s:.0} dB above the room.")),
        s if s >= 20.0 => say(
            "info",
            format!("Some background noise: voice {s:.0} dB above the room."),
        ),
        s => say(
            "fix",
            format!("Noisy background: voice only {s:.0} dB above the room."),
        ),
    }
    for t in raw.tones.iter().take(1) {
        let mains = [50.0f32, 60.0]
            .iter()
            .any(|m| (1..=4).any(|h| (t.hz - m * h as f32).abs() < 3.0));
        say(
            "fix",
            format!(
                "{} at {:.0} Hz in the pauses.",
                if mains { "Mains hum" } else { "A steady whine" },
                t.hz
            ),
        );
    }
    let words = |key: &str| match key {
        "warmth" => ("full in the lows", "light in the lows"),
        "mud" => ("thick in the low mids", "light in the low mids"),
        "boxy" => ("strong in the mids", "light in the mids"),
        "nasal" => ("strong around 1 kHz", "light around 1 kHz"),
        "presence" => ("strong in the consonants", "muffled"),
        _ => ("hissy", "dull"),
    };
    let mut off: Vec<&Region> = now
        .regions
        .iter()
        .filter(|r| r.diff_db.abs() > limit(r.key) && !(r.key == "air" && raw.narrowband))
        .collect();
    off.sort_by(|a, b| b.diff_db.abs().total_cmp(&a.diff_db.abs()));
    if off.is_empty() {
        say("ok", "Tone close to typical speech.".into());
    }
    for r in off.iter().take(2) {
        let (more, less) = words(r.key);
        say(
            "fix",
            format!(
                "Sounds {} ({}, {:+.0} dB against typical speech).",
                if r.diff_db > 0.0 { more } else { less },
                r.name.to_lowercase(),
                r.diff_db
            ),
        );
    }
    if now.sibilance_db > -10.0 && !raw.narrowband {
        say("fix", "Sharp \"s\" sounds.".into());
    }
    let close = raw.regions.first().is_some_and(|r| r.diff_db > 6.0) && raw.plosives_per_min > 4.0;
    if close {
        say(
            "info",
            "Very close to the mic: boomy lows and pops. Moving back 3-5 cm helps more than any setting."
                .into(),
        );
    } else if raw.plosives_per_min > 6.0 {
        say(
            "info",
            format!(
                "Pops from \"p\" and \"b\" ({:.0} a minute). Turn the mic slightly away from your mouth.",
                raw.plosives_per_min
            ),
        );
    }
    if raw.narrowband {
        say(
            "info",
            "Narrow-band mic (nothing above about 8 kHz, common with Bluetooth). Fine for calls; Air boosts will not help.".into(),
        );
    }
    f
}

/// How far a region may sit from typical speech before it is worth touching. The
/// lows and the top vary most between voices and mics.
pub fn limit(key: &str) -> f32 {
    if matches!(key, "warmth" | "air") { 5.0 } else { 4.0 }
}

/// Fixes for what is still off after the settings `s`, in chain order (low cut,
/// hum, noise, cuts, boosts, de-esser), each small. `raw` is the mic as it is, `now`
/// the render with `s`. `denoise_elsewhere`: another layer already suppresses noise.
pub fn candidates(raw: &Measures, now: &Measures, s: &Settings, denoise_elsewhere: bool) -> Vec<Suggestion> {
    let mut out = Vec::new();
    let mut add = |title: String, why: &str, aim, changes: Vec<(String, Value)>| {
        out.push(Suggestion {
            title,
            why: why.into(),
            aim,
            changes: changes
                .into_iter()
                .map(|(path, value)| Change { path, value })
                .collect(),
        })
    };

    // Low cut: never under 80 Hz, a little higher for pops, always below the voice.
    let low = raw.pitch.as_ref().map_or(100.0, |p| p.low_hz);
    let mut hpf = (low * 0.75).clamp(80.0, 120.0);
    if raw.plosives_per_min > 4.0 {
        hpf = hpf.max(100.0).min(low * 0.9).max(80.0);
    }
    let hpf = (hpf / 5.0).round() * 5.0;
    if hpf > s.hpf_hz + 10.0 {
        add(
            format!("Low cut at {hpf:.0} Hz"),
            "Takes out rumble and pops below your voice.",
            Aim::Pops,
            vec![("hpf_hz".into(), json!(hpf))],
        );
    }

    // Still popping: duck the lows only while it happens.
    if now.plosives_per_min > 4.0 && !s.depop.on {
        add(
            "De-popper on".into(),
            "Turns down the air blasts of \"p\" and \"b\" only while they happen.",
            Aim::Blast,
            vec![("depop.on".into(), json!(true))],
        );
    }

    // Too quiet for the auto-level to reach: more input gain, keeping peak headroom.
    let short = s.target_db - (raw.speech_db + s.input_gain_db + s.max_gain_db);
    let room = -6.0 - (raw.peak_db + s.input_gain_db);
    let more = short.min(room).min(12.0 - s.input_gain_db).floor();
    if raw.speech_seconds >= 1.0 && more >= 3.0 {
        let gain = s.input_gain_db + more;
        add(
            format!("Input gain {gain:+.0} dB"),
            "Your voice is too quiet for the auto-level alone.",
            Aim::Voice,
            vec![("input_gain_db".into(), json!(gain))],
        );
    }

    // Hum: a narrow notch, once.
    if let Some(t) = raw.tones.first() {
        let have = s.eq.iter().any(|b| b.on && (b.freq_hz / t.hz - 1.0).abs() < 0.03);
        if let (false, Some(slot)) = (have, s.eq.iter().position(|b| !b.on)) {
            add(
                format!("Notch out {:.0} Hz", t.hz),
                "A narrow cut removes the tone and leaves the voice alone.",
                Aim::Hum,
                vec![(
                    format!("eq.{slot}"),
                    json!({"on": true, "kind": "notch", "freq_hz": num(t.hz), "gain_db": 0, "q": 8}),
                )],
            );
        }
    }

    // Noise: light first; more only when it is still noisy.
    if now.snr_db < 25.0 && !denoise_elsewhere {
        if s.denoise.mode == Mode::Off {
            let amount = if raw.snr_db < 15.0 { 80 } else { 60 };
            add(
                format!("Noise suppression on ({amount} %)"),
                "Lowers the room between and under your words.",
                Aim::Noise,
                vec![
                    ("denoise.mode".into(), json!("rnnoise")),
                    ("denoise.amount".into(), json!(amount)),
                ],
            );
        } else if now.snr_db < 18.0 && s.denoise.amount < 90.0 {
            let amount = (s.denoise.amount + 15.0).min(90.0).round();
            add(
                format!("Stronger noise suppression ({amount:.0} %)"),
                "The room is still loud with the current amount.",
                Aim::Noise,
                vec![("denoise.amount".into(), json!(amount))],
            );
        }
    }

    // Tone: cuts first, then boosts, each a small step towards typical speech.
    let tone = |cut: bool| -> Vec<(&'static str, f32)> {
        now.regions
            .iter()
            .filter(|r| r.diff_db.abs() > limit(r.key))
            .filter(|r| (r.diff_db > 0.0) == cut)
            // No boost for what the mic does not carry; no Air in a noisy room (it lifts
            // the hiss), and little of it at all: calls often cut above 7-8 kHz.
            .filter(|r| cut || !(raw.narrowband && matches!(r.key, "air" | "presence")))
            .filter(|r| cut || r.key != "air" || raw.snr_db >= 25.0)
            .filter_map(|r| {
                let cur = macro_gain(s, r.key);
                let step = (-r.diff_db).clamp(-4.0, 3.0);
                let most = if r.key == "air" { 3.0 } else { 6.0 };
                let target = ((cur + step).clamp(-9.0, most) * 2.0).round() / 2.0;
                ((target - cur) * step > 0.0 && (target - cur).abs() >= 1.0).then_some((r.key, target))
            })
            .collect()
    };
    for (key, target) in tone(true).into_iter().chain(tone(false)) {
        let cur = macro_gain(s, key);
        add(
            format!("{} {:+.1} dB", control_name(key), target - cur),
            if target < cur {
                "Too much of this region against typical speech."
            } else {
                "Too little of this region against typical speech."
            },
            Aim::Region(key),
            vec![(format!("macros.{key}.gain_db"), json!(target))],
        );
    }

    // "s" sounds: switch the de-esser on where they peak, or press a little harder.
    if now.sibilance_db > -10.0 && !raw.narrowband {
        if !s.deess.on {
            let hz = raw.sibilance_hz.clamp(4000.0, 10000.0);
            let thresh = (now.sibilance_db - 4.0).clamp(-30.0, -6.0).round();
            add(
                format!("De-esser at {hz:.0} Hz"),
                "Turns down sharp \"s\" sounds only while they happen.",
                Aim::Sibilance,
                vec![
                    ("deess.on".into(), json!(true)),
                    ("deess.freq_hz".into(), json!(hz)),
                    ("deess.thresh_db".into(), json!(thresh)),
                ],
            );
        } else if s.deess.thresh_db > -30.0 {
            let thresh = (s.deess.thresh_db - 3.0).max(-30.0);
            add(
                format!("De-esser a little stronger ({thresh:.0} dB)"),
                "The \"s\" sounds are still sharp.",
                Aim::Sibilance,
                vec![("deess.thresh_db".into(), json!(thresh))],
            );
        }
    }
    out
}

/// How far a render is from a clear call voice; lower is better. Tone is weighted
/// by how much each band matters for understanding speech, deviations under 2 dB
/// are ignored (voices differ that much), quiet beyond 30 dB earns nothing more, and
/// sharp "s" sounds and pops cost extra.
pub fn score(m: &Measures) -> f32 {
    if m.speech_seconds < 1.0 || m.bands.is_empty() {
        return f32::INFINITY;
    }
    let (mut tone, mut w) = (0.0, 0.0);
    for b in &m.bands {
        if b.hz < 160.0 || b.hz > 8000.0 || (m.narrowband && b.hz > 7000.0) {
            continue;
        }
        let k = if b.hz < 400.0 {
            0.5
        } else if b.hz <= 4000.0 {
            1.0
        } else {
            0.7
        };
        tone += k * (b.diff_db.abs() - 2.0).max(0.0);
        w += k;
    }
    let tone = tone / w.max(1e-3);
    let noise = 0.3 * (30.0 - m.snr_db).clamp(0.0, 30.0);
    let sib = 0.5 * (m.sibilance_db + 10.0).max(0.0);
    let pops = 0.1 * (m.plosives_per_min - 4.0).max(0.0);
    tone + noise + sib + pops
}

/// Whether a fix moved what it aimed at, from `before` to `after`: the region
/// closer to typical speech by 1 dB, the room 3 dB further below the voice, the
/// "s" peaks 1 dB lower, fewer pops. Hum does not show here.
pub fn helped(aim: Aim, before: &Measures, after: &Measures) -> bool {
    match aim {
        Aim::Region(key) => {
            let r = |m: &Measures| m.regions.iter().find(|r| r.key == key).map(|r| r.diff_db.abs());
            matches!((r(before), r(after)), (Some(b), Some(a)) if a <= b - 1.0)
        }
        Aim::Noise => after.snr_db >= before.snr_db + 3.0,
        Aim::Sibilance => after.sibilance_db <= before.sibilance_db - 1.0,
        Aim::Pops => after.plosives_per_min <= before.plosives_per_min,
        Aim::Blast => after.plosives_per_min < before.plosives_per_min,
        Aim::Hum | Aim::Voice => true,
    }
}

pub fn macro_gain(s: &Settings, key: &str) -> f32 {
    let m = &s.macros;
    match key {
        "warmth" => m.warmth.gain_db,
        "mud" => m.mud.gain_db,
        "boxy" => m.boxy.gain_db,
        "nasal" => m.nasal.gain_db,
        "presence" => m.presence.gain_db,
        _ => m.air.gain_db,
    }
}

pub fn control_name(key: &str) -> &'static str {
    match key {
        "warmth" => "Warmth",
        "mud" => "Mud",
        "boxy" => "Boxiness",
        "nasal" => "Nasal",
        "presence" => "Presence",
        _ => "Air",
    }
}

/// Settings part way from `a` to `b`: numbers move by `k` (0 = a, 1 = b, above 1
/// goes further), anything else takes `b`'s value once `k` is above 0. Clamped.
pub fn blend(a: &Settings, b: &Settings, k: f32) -> Settings {
    fn walk(a: &Value, b: &Value, k: f64) -> Value {
        match (a, b) {
            // Something switched on takes all its new values at once.
            (Value::Object(x), Value::Object(y))
                if k > 0.0 && x.get("on") == Some(&json!(false)) && y.get("on") == Some(&json!(true)) =>
            {
                b.clone()
            }
            (Value::Object(x), Value::Object(y)) => Value::Object(
                y.iter()
                    .map(|(key, vb)| (key.clone(), x.get(key).map_or(vb.clone(), |va| walk(va, vb, k))))
                    .collect(),
            ),
            (Value::Array(x), Value::Array(y)) if x.len() == y.len() => {
                Value::Array(x.iter().zip(y).map(|(va, vb)| walk(va, vb, k)).collect())
            }
            (Value::Number(x), Value::Number(y)) => {
                let whole = x.is_i64() && y.is_i64();
                let (x, y) = (x.as_f64().unwrap_or(0.0), y.as_f64().unwrap_or(0.0));
                let v = x + (y - x) * k;
                if whole { json!(v.round() as i64) } else { json!(v) }
            }
            _ if k > 0.0 => b.clone(),
            _ => a.clone(),
        }
    }
    let (va, vb) = (
        serde_json::to_value(a).unwrap_or_default(),
        serde_json::to_value(b).unwrap_or_default(),
    );
    serde_json::from_value::<Settings>(walk(&va, &vb, k as f64))
        .map(|s| s.clamped())
        .unwrap_or(*b)
}

/// Apply changes to settings. Every path must already exist and keep its kind of
/// value (number, true/false, text, or a whole EQ band); the result is clamped.
pub fn apply(s: &Settings, changes: &[Change]) -> Result<Settings, String> {
    Ok(apply_to(s, changes)?.clamped())
}

/// Apply dotted-path changes to anything that round-trips through JSON. Not clamped.
pub fn apply_to<T: Serialize + serde::de::DeserializeOwned>(x: &T, changes: &[Change]) -> Result<T, String> {
    if changes.len() > 64 {
        return Err("too many changes".into());
    }
    let mut v = serde_json::to_value(x).map_err(|e| e.to_string())?;
    for c in changes {
        let mut at = &mut v;
        for seg in c.path.split('.') {
            at = match at {
                Value::Object(o) => o.get_mut(seg),
                Value::Array(a) => seg.parse::<usize>().ok().and_then(|i| a.get_mut(i)),
                _ => None,
            }
            .ok_or_else(|| format!("unknown setting: {}", c.path))?;
        }
        let same = matches!(
            (&*at, &c.value),
            (Value::Number(_), Value::Number(_))
                | (Value::Bool(_), Value::Bool(_))
                | (Value::String(_), Value::String(_))
                | (Value::Object(_), Value::Object(_))
        );
        if !same {
            return Err(format!("wrong kind of value for {}", c.path));
        }
        *at = c.value.clone();
    }
    serde_json::from_value(v).map_err(|e| format!("not a valid value: {e}"))
}

/// Every leaf value that differs, as (path, before, after).
pub fn diff(a: &Settings, b: &Settings) -> Vec<(String, Value, Value)> {
    fn walk(p: &str, a: &Value, b: &Value, out: &mut Vec<(String, Value, Value)>) {
        let join = |k: &str| {
            if p.is_empty() {
                k.to_string()
            } else {
                format!("{p}.{k}")
            }
        };
        match (a, b) {
            (Value::Object(x), Value::Object(y)) => {
                for (k, va) in x {
                    if let Some(vb) = y.get(k) {
                        walk(&join(k), va, vb, out);
                    }
                }
            }
            (Value::Array(x), Value::Array(y)) => {
                for (i, (va, vb)) in x.iter().zip(y).enumerate() {
                    walk(&join(&i.to_string()), va, vb, out);
                }
            }
            _ if a != b => out.push((p.to_string(), a.clone(), b.clone())),
            _ => {}
        }
    }
    let mut out = Vec::new();
    let (va, vb) = (
        serde_json::to_value(a).unwrap_or_default(),
        serde_json::to_value(b).unwrap_or_default(),
    );
    walk("", &va, &vb, &mut out);
    out
}

/// The measurements as JSON, rounded, for the AI prompt.
pub fn measures_json(x: &Measures) -> Value {
    json!({
        "seconds": x.seconds, "speech_seconds": x.speech_seconds,
        "speech_level_dbfs": x.speech_db, "peak_dbfs": x.peak_db, "clipped_samples": x.clipped,
        "noise_floor_dbfs": x.noise_floor_db, "snr_db": x.snr_db,
        "pitch": x.pitch, "tilt_db_per_octave": x.tilt_db_oct, "reference_tilt_db_per_octave": x.ref_tilt_db_oct,
        "third_octave_vs_typical_speech_db": x.bands.iter().map(|b| json!([b.hz, (b.diff_db * 10.0).round() / 10.0])).collect::<Vec<_>>(),
        "regions_vs_typical_speech_db": x.regions.iter().map(|g| json!({"region": g.key, "diff_db": (g.diff_db * 10.0).round() / 10.0})).collect::<Vec<_>>(),
        "sibilance_p95_db": x.sibilance_db, "sibilance_peak_hz": x.sibilance_hz,
        "plosives_per_minute": x.plosives_per_min, "tonal_peaks_in_pauses": x.tones, "narrowband": x.narrowband,
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::f32::consts::TAU;

    pub(crate) const SR: f32 = 48000.0;

    /// A buzzy "voice": harmonics of `f0` with a speech-like 6 dB/octave roll-off,
    /// talking in 1.5 s phrases with 0.5 s pauses, over faint noise.
    pub(crate) fn voice(f0: f32, secs: f32, hum: Option<f32>) -> Vec<f32> {
        let mut seed = 3u32;
        let mut phase = 0.0f64;
        (0..(SR * secs) as usize)
            .map(|i| {
                let t = i as f32 / SR;
                let talking = (t % 2.0) < 1.5;
                // Slow 3 % vibrato, integrated so the pitch stays where it should.
                let f = f0 * (1.0 + 0.03 * (TAU * 0.7 * t).sin());
                phase = (phase + f as f64 / SR as f64).fract();
                let mut v = 0.0;
                if talking {
                    let mut h = 1;
                    while f * (h as f32) < 8000.0 {
                        v += (TAU * (phase as f32) * h as f32).sin() / h as f32;
                        h += 1;
                    }
                    v *= 0.05;
                }
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                v += 0.0005 * ((seed >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0);
                if let Some(h) = hum {
                    v += 0.002 * (TAU * h * t).sin();
                }
                v
            })
            .collect()
    }

    /// `x` after 3 s of the same faint noise (and hum), as the doctor records it.
    pub(crate) fn after_quiet(x: Vec<f32>) -> Vec<f32> {
        after_quiet_with(x, None)
    }

    fn after_quiet_with(x: Vec<f32>, hum: Option<f32>) -> Vec<f32> {
        let mut seed = 7u32;
        let mut q: Vec<f32> = (0..(SR * 3.0) as usize)
            .map(|i| {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let h = hum.map_or(0.0, |h| 0.002 * (TAU * h * i as f32 / SR).sin());
                0.0005 * ((seed >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0) + h
            })
            .collect();
        q.extend(x);
        q
    }

    fn measured(x: &[f32], quiet: f32) -> (Segments, Measures) {
        let seg = segment(x, SR, quiet);
        let m = measure(x, SR, &seg, true);
        (seg, m)
    }

    fn dull(x: &mut [f32]) {
        let mut lp = Biquad::new(Coefs::new(Kind::LowPass, SR, 1200.0, 0.707, 0.0));
        let mut lp2 = Biquad::new(Coefs::new(Kind::LowPass, SR, 1200.0, 0.707, 0.0));
        x.iter_mut().for_each(|v| *v = lp2.tick(lp.tick(*v)));
    }

    #[test]
    fn finds_pitch_level_and_noise() {
        let (seg, m) = measured(&after_quiet(voice(120.0, 12.0, None)), 3.0);
        let p = m.pitch.clone().expect("pitch");
        assert!((p.median_hz - 120.0).abs() < 4.0, "{p:?}");
        assert!(p.voiced_pct > 80.0, "{p:?}");
        assert!((m.speech_seconds - 9.0).abs() < 1.0, "{}", m.speech_seconds);
        assert!(m.snr_db > 30.0, "{}", m.snr_db);
        assert_eq!(m.clipped, 0);
        assert!(check(&m, &seg).is_empty(), "{:?}", check(&m, &seg));
    }

    #[test]
    fn finds_mains_hum_in_the_pauses() {
        let (_, m) = measured(&after_quiet_with(voice(200.0, 12.0, Some(50.0)), Some(50.0)), 3.0);
        assert!(m.tones.iter().any(|t| (t.hz - 50.0).abs() < 3.0), "{:?}", m.tones);
        let (_, clean) = measured(&after_quiet(voice(200.0, 12.0, None)), 3.0);
        assert!(clean.tones.is_empty(), "{:?}", clean.tones);
        // The notch is suggested once: not again when one is already there.
        let s = Settings::default();
        let c = candidates(&m, &m, &s, false);
        let notch = c.iter().find(|c| c.aim == Aim::Hum).expect("a notch");
        let s = apply(&s, &notch.changes).unwrap();
        assert!(!candidates(&m, &m, &s, false).iter().any(|c| c.aim == Aim::Hum));
    }

    #[test]
    fn a_dull_voice_gets_more_presence() {
        let mut x = after_quiet(voice(150.0, 12.0, None));
        dull(&mut x);
        let (_, m) = measured(&x, 3.0);
        let c = candidates(&m, &m, &Settings::default(), false);
        let s = c
            .iter()
            .find(|s| s.changes.iter().any(|c| c.path == "macros.presence.gain_db"))
            .expect("a presence suggestion");
        let v = s.changes[0].value.as_f64().unwrap();
        assert!(v > 0.0 && v <= 3.0, "small boost: {v}");
        let f = findings(&m, &m);
        assert!(
            f.iter()
                .any(|f| f.text.contains("muffled") || f.text.contains("dull")),
            "{f:?}"
        );
        assert!(
            !f.iter().any(|f| f.text.contains("pops")),
            "a voiced onset is no pop: {f:?}"
        );
        // Every suggestion applies cleanly.
        for s in &c {
            apply(&Settings::default(), &s.changes).unwrap_or_else(|e| panic!("{}: {e}", s.title));
        }
        let (_, flat) = measured(&after_quiet(voice(150.0, 12.0, None)), 3.0);
        assert!(score(&m) > score(&flat), "{} vs {}", score(&m), score(&flat));
    }

    #[test]
    fn low_bands_are_compared_by_pitch() {
        let x = after_quiet(voice(150.0, 12.0, None));
        let seg = segment(&x, SR, 3.0);
        let at = |median_hz: f32, low_hz: f32| {
            let mut seg = seg.clone();
            seg.pitch = Some(Pitch {
                median_hz,
                low_hz,
                ..Default::default()
            });
            measure(&x, SR, &seg, false)
        };
        let diff = |m: &Measures, hz: f32| m.bands.iter().find(|b| b.hz == hz).map(|b| b.diff_db);
        let (male, female) = (at(120.0, 100.0), at(210.0, 100.0));
        // The female curve is 4 dB higher at 200 Hz; the level offset takes a little back.
        let step = |hz| diff(&male, hz).unwrap() - diff(&female, hz).unwrap();
        assert!((step(200.0) - step(1000.0) - 4.0).abs() < 0.01, "{}", step(200.0));
        assert!(step(1000.0).abs() < 0.5, "{}", step(1000.0));
        assert_eq!(male.ref_tilt_db_oct, female.ref_tilt_db_oct);
        // A female voice dipping low is not judged where the curve holds no voice.
        assert!(diff(&male, 125.0).is_some());
        assert!(diff(&female, 125.0).is_none() && diff(&female, 160.0).is_some());
        // No pitch: the combined curve.
        assert_eq!(reference(None), LTASS);
    }

    #[test]
    fn the_reference_has_no_step_in_pitch() {
        let at = |median_hz| {
            reference(Some(&Pitch {
                median_hz,
                ..Default::default()
            }))[4]
                .1
        };
        // Unchanged outside 145-185 Hz, half way in the middle, no jumps.
        assert_eq!((at(120.0), at(145.0)), (LTASS_LOW[4].0, LTASS_LOW[4].0));
        assert_eq!((at(185.0), at(230.0)), (LTASS_LOW[4].1, LTASS_LOW[4].1));
        assert!((at(165.0) - (LTASS_LOW[4].0 + LTASS_LOW[4].1) / 2.0).abs() < 0.01);
        assert!((at(165.0) - at(164.0)).abs() < 0.2);
    }

    #[test]
    fn findings_describe_the_sound_not_the_person() {
        let (_, mut m) = measured(&after_quiet(voice(150.0, 12.0, None)), 3.0);
        for key in ["warmth", "nasal", "presence"] {
            m.regions
                .iter_mut()
                .for_each(|r| r.diff_db = if r.key == key { 8.0 } else { 0.0 });
            let text: String = findings(&m, &m).into_iter().map(|f| f.text + "\n").collect();
            assert!(text.contains("strong") || text.contains("full"), "{text}");
            for word in ["honk", "boomy", "harsh", "Sounds nasal"] {
                assert!(!text.contains(word), "{text}");
            }
        }
    }

    #[test]
    fn bad_takes_are_sent_back() {
        let redo = |x: &[f32], quiet: f32| -> Vec<String> {
            let (seg, m) = measured(x, quiet);
            check(&m, &seg)
                .into_iter()
                .filter(|p| p.redo)
                .map(|p| p.text)
                .collect()
        };
        // Talking from the first second, though the take starts with "quiet".
        let early = redo(&voice(150.0, 15.0, None), 3.0);
        assert!(early.iter().any(|t| t.contains("quiet start")), "{early:?}");
        // Far too quiet.
        let soft: Vec<f32> = after_quiet(voice(150.0, 12.0, None))
            .iter()
            .map(|v| v * 0.003)
            .collect();
        assert!(redo(&soft, 3.0).iter().any(|t| t.contains("Very quiet")));
        // Clipped.
        let hot: Vec<f32> = after_quiet(voice(150.0, 12.0, None))
            .iter()
            .map(|v| (v * 40.0).clamp(-1.0, 1.0))
            .collect();
        assert!(redo(&hot, 3.0).iter().any(|t| t.contains("clipped")));
        // Hardly any talking.
        let short = after_quiet(voice(150.0, 3.0, None));
        assert!(redo(&short, 3.0).iter().any(|t| t.contains("talking found")));
        let none = vec![0.0001; (SR * 5.0) as usize];
        let (_, m) = measured(&none, 0.0);
        assert_eq!(score(&m), f32::INFINITY);
    }

    #[test]
    fn blend_moves_numbers_and_switches_whole_bands() {
        let a = Settings::default();
        let mut b = a;
        b.macros.presence.gain_db = 4.0;
        b.eq[3].on = true;
        b.eq[3].freq_hz = 60.0;
        let half = blend(&a, &b, 0.5);
        assert_eq!(half.macros.presence.gain_db, 2.0);
        assert!(half.eq[3].on);
        assert_eq!(half.eq[3].freq_hz, 60.0, "a band that switches on is not swept");
        assert_eq!(blend(&a, &b, 0.0), a);
        assert_eq!(blend(&a, &b, 1.0), b);
        assert_eq!(blend(&a, &b, 1.5).macros.presence.gain_db, 6.0);
    }

    #[test]
    fn changes_are_checked_and_clamped() {
        let s = Settings::default();
        let ok = apply(
            &s,
            &[Change {
                path: "macros.presence.gain_db".into(),
                value: json!(50),
            }],
        )
        .unwrap();
        assert_eq!(ok.macros.presence.gain_db, 12.0, "clamped");
        let bad = |path: &str, value: Value| {
            apply(
                &s,
                &[Change {
                    path: path.into(),
                    value,
                }],
            )
            .is_err()
        };
        assert!(bad("nope", json!(1)));
        assert!(bad("hpf_hz", json!("high")));
        assert!(bad("eq.9.gain_db", json!(1)));
        assert!(bad("denoise.mode", json!("magic")));
        let band = apply(
            &s,
            &[Change {
                path: "eq.2".into(),
                value: json!({"on": true, "kind": "notch", "freq_hz": 60, "gain_db": 0, "q": 8}),
            }],
        )
        .unwrap();
        assert!(band.eq[2].on);
        let d = diff(&s, &ok);
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].0, "macros.presence.gain_db");
    }
}
