//! Voice chain, in order:
//! input gain → high-pass → de-popper → noise suppression → EQ cuts → expander → auto-level → compressor →
//! EQ boosts → de-esser → effects → output level → soft limiter.
//! Works on mono blocks of any size; time constants are scaled by block duration.
//! Dynamics compute one gain per block from the block's RMS and ramp it across the block.

pub mod biquad;
pub mod denoise;
pub mod eq;
pub mod fft;
pub mod fx;
pub mod resample;

use biquad::{Biquad, Coefs, Filter, Kind};
use denoise::{DenoiseCfg, Denoiser};
use eq::{Band, Eq, MAX_BANDS, Macros};
use fx::{Effects, Fx};
use serde::{Deserialize, Serialize};

pub fn db(x: f32) -> f32 {
    20.0 * x.max(1e-9).log10()
}

pub fn lin(d: f32) -> f32 {
    10f32.powf(d / 20.0)
}

pub fn rms_db(x: &[f32]) -> f32 {
    if x.is_empty() {
        return -120.0;
    }
    let sum: f32 = x.iter().map(|v| v * v).sum();
    db((sum / x.len() as f32).sqrt())
}

/// One-pole smoothing factor for a time constant in ms over a block of `dt` seconds.
fn tc(ms: f32, dt: f32) -> f32 {
    1.0 - (-dt * 1000.0 / ms.max(0.1)).exp()
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct DeEss {
    pub on: bool,
    /// Centre of the sibilance band.
    pub freq_hz: f32,
    /// Sibilance-band energy relative to the whole signal above which it acts, dB.
    pub thresh_db: f32,
    /// Most reduction, dB.
    pub max_db: f32,
}

impl Default for DeEss {
    fn default() -> Self {
        Self {
            on: false,
            freq_hz: 6500.0,
            thresh_db: -12.0,
            max_db: 6.0,
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct DePop {
    pub on: bool,
    /// Energy under 100 Hz relative to the whole signal above which it acts, dB.
    pub thresh_db: f32,
    /// Most reduction of the lows, dB.
    pub max_db: f32,
}

impl Default for DePop {
    fn default() -> Self {
        Self {
            on: false,
            thresh_db: -8.0,
            max_db: 12.0,
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Settings {
    /// Gain before everything else.
    pub input_gain_db: f32,
    /// Level after everything but the limiter.
    pub output_gain_db: f32,
    pub depop: DePop,
    pub fx: Fx,
    /// Loudness the voice is levelled to: its active speech level (power mean over
    /// speech only, as in ITU-T P.56), dBFS RMS.
    pub target_db: f32,
    /// Most gain the auto-level may add.
    pub max_gain_db: f32,
    /// Most the auto-level may turn a loud voice down.
    pub max_cut_db: f32,
    /// How far above the noise floor a block must be to count as speech.
    pub gate_margin_db: f32,
    /// Blocks quieter than this are never treated as speech, whatever the floor says.
    pub min_speech_db: f32,
    /// Most attenuation the expander applies to non-speech.
    pub gate_depth_db: f32,
    /// Expander ratio below its threshold (1 = off; large = hard gate).
    pub expander_ratio: f32,
    pub comp_thresh_db: f32,
    pub comp_ratio: f32,
    pub comp_knee_db: f32,
    pub comp_attack_ms: f32,
    pub comp_release_ms: f32,
    /// Output peak ceiling, dBFS.
    pub ceiling_db: f32,
    pub hpf_hz: f32,
    #[serde(with = "eq::band_list")]
    pub eq: [Band; MAX_BANDS],
    pub macros: Macros,
    pub deess: DeEss,
    pub denoise: DenoiseCfg,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            input_gain_db: 0.0,
            output_gain_db: 0.0,
            depop: DePop::default(),
            fx: Fx::default(),
            target_db: -20.0,
            max_gain_db: 24.0,
            max_cut_db: 12.0,
            gate_margin_db: 10.0,
            min_speech_db: -52.0,
            gate_depth_db: 12.0,
            expander_ratio: 3.0,
            comp_thresh_db: -16.0,
            comp_ratio: 3.0,
            comp_knee_db: 6.0,
            comp_attack_ms: 10.0,
            comp_release_ms: 150.0,
            ceiling_db: -1.5,
            hpf_hz: 80.0,
            eq: [Band::default(); MAX_BANDS],
            macros: Macros::default(),
            deess: DeEss::default(),
            denoise: DenoiseCfg::default(),
        }
    }
}

impl Settings {
    /// Every value forced into a safe range; non-numbers fall back to the default.
    pub fn clamped(&self) -> Self {
        let d = Settings::default();
        let c = |v: f32, def: f32, lo: f32, hi: f32| if v.is_finite() { v.clamp(lo, hi) } else { def };
        let m = |x: eq::Macro, def: eq::Macro| eq::Macro {
            gain_db: c(x.gain_db, 0.0, -12.0, 12.0),
            freq_hz: c(x.freq_hz, def.freq_hz, 40.0, 16000.0),
        };
        let (mm, dm) = (self.macros, d.macros);
        Self {
            input_gain_db: c(self.input_gain_db, 0.0, -24.0, 24.0),
            output_gain_db: c(self.output_gain_db, 0.0, -24.0, 12.0),
            depop: DePop {
                on: self.depop.on,
                thresh_db: c(self.depop.thresh_db, d.depop.thresh_db, -30.0, 0.0),
                max_db: c(self.depop.max_db, d.depop.max_db, 0.0, 24.0),
            },
            fx: self.fx.clamped(),
            target_db: c(self.target_db, d.target_db, -40.0, -6.0),
            max_gain_db: c(self.max_gain_db, d.max_gain_db, 0.0, 40.0),
            max_cut_db: c(self.max_cut_db, d.max_cut_db, 0.0, 30.0),
            gate_margin_db: c(self.gate_margin_db, d.gate_margin_db, 0.0, 30.0),
            min_speech_db: c(self.min_speech_db, d.min_speech_db, -80.0, -20.0),
            gate_depth_db: c(self.gate_depth_db, d.gate_depth_db, 0.0, 40.0),
            expander_ratio: c(self.expander_ratio, d.expander_ratio, 1.0, 20.0),
            comp_thresh_db: c(self.comp_thresh_db, d.comp_thresh_db, -40.0, 0.0),
            comp_ratio: c(self.comp_ratio, d.comp_ratio, 1.0, 20.0),
            comp_knee_db: c(self.comp_knee_db, d.comp_knee_db, 0.0, 12.0),
            comp_attack_ms: c(self.comp_attack_ms, d.comp_attack_ms, 1.0, 100.0),
            comp_release_ms: c(self.comp_release_ms, d.comp_release_ms, 20.0, 1000.0),
            ceiling_db: c(self.ceiling_db, d.ceiling_db, -12.0, 0.0),
            hpf_hz: c(self.hpf_hz, d.hpf_hz, 20.0, 300.0),
            eq: self.eq.map(Band::clamped),
            macros: Macros {
                warmth: m(mm.warmth, dm.warmth),
                mud: m(mm.mud, dm.mud),
                boxy: m(mm.boxy, dm.boxy),
                nasal: m(mm.nasal, dm.nasal),
                presence: m(mm.presence, dm.presence),
                air: m(mm.air, dm.air),
            },
            deess: DeEss {
                on: self.deess.on,
                freq_hz: c(self.deess.freq_hz, d.deess.freq_hz, 3000.0, 12000.0),
                thresh_db: c(self.deess.thresh_db, d.deess.thresh_db, -40.0, 0.0),
                max_db: c(self.deess.max_db, d.deess.max_db, 0.0, 20.0),
            },
            denoise: DenoiseCfg {
                mode: self.denoise.mode,
                amount: c(self.denoise.amount, d.denoise.amount, 0.0, 100.0),
            },
        }
    }
}

/// Minimum tracker: drops instantly to quieter blocks, creeps up slowly.
pub struct NoiseFloor {
    pub db: f32,
}

impl Default for NoiseFloor {
    fn default() -> Self {
        Self::new()
    }
}

impl NoiseFloor {
    const RISE_DB_PER_SEC: f32 = 3.0;
    const MIN_DB: f32 = -80.0;

    pub fn new() -> Self {
        Self { db: -60.0 }
    }

    pub fn update(&mut self, level_db: f32, dt: f32) {
        if level_db < self.db {
            self.db = level_db.max(Self::MIN_DB);
        } else {
            self.db += Self::RISE_DB_PER_SEC * dt;
        }
    }
}

/// Per-stage readings. Gains are dB (reductions negative).
#[derive(Clone, Copy, Default, Debug, Serialize)]
pub struct ChainMeter {
    pub level_db: f32,
    /// Sum of expander, auto-level and compressor.
    pub gain_db: f32,
    pub speech: bool,
    pub floor_db: f32,
    pub expander_db: f32,
    pub agc_db: f32,
    pub comp_db: f32,
    pub deess_db: f32,
    /// Output peak of the block, dBFS.
    pub out_peak_db: f32,
    /// What noise suppression is running, and how much it took off (smoothed, dB).
    pub denoise: denoise::Running,
    pub denoise_db: f32,
}

/// Dynamic-EQ de-esser: a bell at the sibilance band whose cut follows how much
/// of the signal's energy sits in that band. Relative, so input level does not matter.
struct DeEsser {
    detect: Biquad,
    bell: Biquad,
    key: (f32, f32),
    cut_db: f32,
    applied_db: f32,
}

impl DeEsser {
    const ATTACK_MS: f32 = 2.0;
    const RELEASE_MS: f32 = 60.0;

    fn new() -> Self {
        Self {
            detect: Biquad::default(),
            bell: Biquad::default(),
            key: (0.0, 0.0),
            cut_db: 0.0,
            applied_db: 0.0,
        }
    }

    fn process(&mut self, x: &mut [f32], sr: f32, d: &DeEss, dt: f32) -> f32 {
        if self.key != (sr, d.freq_hz) {
            self.key = (sr, d.freq_hz);
            self.detect
                .set(Coefs::new(Kind::BandPass, sr, d.freq_hz, 1.4, 0.0));
        }
        let (mut band, mut all) = (0.0f64, 0.0f64);
        for &v in x.iter() {
            let b = self.detect.tick(v) as f64;
            band += b * b;
            all += (v as f64) * (v as f64);
        }
        let ratio_db = if all > 1e-12 {
            10.0 * (band / all).max(1e-12).log10() as f32
        } else {
            -100.0
        };
        let want = if d.on {
            -((ratio_db - d.thresh_db).max(0.0) * 0.75).min(d.max_db)
        } else {
            0.0
        };
        let a = tc(
            if want < self.cut_db {
                Self::ATTACK_MS
            } else {
                Self::RELEASE_MS
            },
            dt,
        );
        self.cut_db += (want - self.cut_db) * a;
        if self.cut_db < -0.05 || self.applied_db < -0.05 {
            if (self.cut_db - self.applied_db).abs() > 0.01 {
                self.bell
                    .set(Coefs::new(Kind::Peak, sr, d.freq_hz, 1.0, self.cut_db));
                self.applied_db = self.cut_db;
            }
            self.bell.process(x);
        }
        self.cut_db
    }
}

/// Turns the lows down for the length of a "p" or "b" air blast.
struct DePopper {
    detect: Filter,
    shelf: Biquad,
    cut_db: f32,
    applied_db: f32,
    scratch: [f32; 256],
}

impl DePopper {
    const RELEASE_MS: f32 = 80.0;
    const DETECT_HZ: f32 = 100.0;
    const SHELF_HZ: f32 = 150.0;

    fn new() -> Self {
        Self {
            detect: Filter::default(),
            shelf: Biquad::default(),
            cut_db: 0.0,
            applied_db: 0.0,
            scratch: [0.0; 256],
        }
    }

    fn process(&mut self, x: &mut [f32], sr: f32, d: &DePop, dt: f32) {
        self.detect.set(Kind::LowPass, sr, Self::DETECT_HZ, 0.707, 0.0);
        let (mut low, mut all) = (0.0f64, 0.0f64);
        for part in x.chunks(self.scratch.len()) {
            let s = &mut self.scratch[..part.len()];
            s.copy_from_slice(part);
            self.detect.process(s);
            low += s.iter().map(|v| (*v as f64).powi(2)).sum::<f64>();
            all += part.iter().map(|v| (*v as f64).powi(2)).sum::<f64>();
        }
        // Silence has no ratio; -90 dBFS is under anything a blast would be.
        let ratio_db = if all > 1e-9 * x.len() as f64 {
            10.0 * (low / all).max(1e-12).log10() as f32
        } else {
            -100.0
        };
        let want = if d.on {
            -((ratio_db - d.thresh_db).max(0.0) * 2.0).min(d.max_db)
        } else {
            0.0
        };
        // At once: a blast is over in a few blocks.
        if want < self.cut_db {
            self.cut_db = want;
        } else {
            self.cut_db += (want - self.cut_db) * tc(Self::RELEASE_MS, dt);
        }
        if self.cut_db < -0.05 || self.applied_db < -0.05 {
            if (self.cut_db - self.applied_db).abs() > 0.01 {
                self.shelf
                    .set(Coefs::new(Kind::LowShelf, sr, Self::SHELF_HZ, 0.707, self.cut_db));
                self.applied_db = self.cut_db;
            }
            self.shelf.process(x);
        }
    }
}

fn apply_gain(x: &mut [f32], db: f32) {
    if db != 0.0 {
        let g = lin(db);
        x.iter_mut().for_each(|v| *v *= g);
    }
}

pub struct Chain {
    sr: f32,
    depop: DePopper,
    fx: Effects,
    hpf: Filter,
    denoise: Denoiser,
    denoise_db: f32,
    eq: Eq,
    deess: DeEsser,
    nf: NoiseFloor,
    gate_db: f32,
    hold: f32,
    /// Running active speech power (linear), 0 until the first speech.
    speech_pow: f32,
    agc_db: f32,
    comp_db: f32,
    last_total_db: f32,
}

impl Chain {
    /// How long the expander stays open after speech, seconds.
    const HOLD: f32 = 0.12;
    /// Time constant of the speech level estimate, counted over speech only.
    const SPEECH_AVG_MS: f32 = 1500.0;
    /// Fastest the auto-level lifts (WebRTC AGC2's default) and cuts, dB per second.
    const LIFT_DB_S: f32 = 6.0;
    const CUT_DB_S: f32 = 15.0;

    pub fn new(sr: f32) -> Self {
        Self {
            sr,
            depop: DePopper::new(),
            fx: Effects::new(sr),
            hpf: Filter::default(),
            denoise: Denoiser::new(sr),
            denoise_db: 0.0,
            eq: Eq::new(sr),
            deess: DeEsser::new(),
            nf: NoiseFloor::new(),
            gate_db: 0.0,
            hold: 0.0,
            speech_pow: 0.0,
            agc_db: 0.0,
            comp_db: 0.0,
            last_total_db: 0.0,
        }
    }

    pub fn process(&mut self, x: &mut [f32], s: &Settings) -> ChainMeter {
        if x.is_empty() {
            return ChainMeter::default();
        }
        let dt = x.len() as f32 / self.sr;
        apply_gain(x, s.input_gain_db);
        self.hpf.set(Kind::HighPass, self.sr, s.hpf_hz, 0.707, 0.0);
        self.hpf.process(x);
        self.depop.process(x, self.sr, &s.depop, dt);
        let before = rms_db(x);
        let denoise = self.denoise.process(x, &s.denoise);
        let cut = if denoise == denoise::Running::Off {
            0.0
        } else {
            (rms_db(x) - before).min(0.0)
        };
        self.denoise_db += (cut - self.denoise_db) * tc(300.0, dt);
        self.eq.update(&eq::all_bands(&s.eq, &s.macros), dt);
        self.eq.process(x, false);

        let level = rms_db(x);
        self.nf.update(level, dt);
        let thresh = self.nf.db + s.gate_margin_db;
        let speech = level > thresh && level > s.min_speech_db;

        // Downward expander: below the threshold, every dB under becomes `ratio` dB
        // under, down to the depth. Opens fast, holds, then releases slowly.
        let gate_target = if speech {
            self.hold = Self::HOLD;
            0.0
        } else if self.hold > 0.0 {
            self.hold -= dt;
            0.0
        } else {
            let under = (thresh.max(s.min_speech_db) - level).max(0.0);
            -(under * (s.expander_ratio - 1.0)).min(s.gate_depth_db)
        };
        let a = tc(if gate_target > self.gate_db { 5.0 } else { 200.0 }, dt);
        self.gate_db += (gate_target - self.gate_db) * a;

        // Auto-level, after WebRTC AGC2's adaptive digital gain: estimate the active
        // speech level (power mean over speech blocks, ITU-T P.56 style), aim the gain
        // at `target - level` within [-max_cut, +max_gain], and move it at a capped
        // rate. It holds still in pauses, so room noise is never chased up; syllable
        // peaks are left to the compressor and limiter.
        if speech {
            let p = 10f32.powf(level / 10.0);
            if self.speech_pow <= 0.0 {
                self.speech_pow = p;
            } else {
                self.speech_pow += (p - self.speech_pow) * tc(Self::SPEECH_AVG_MS, dt);
            }
            let speech_db = 10.0 * self.speech_pow.max(1e-12).log10();
            let desired = (s.target_db - speech_db).clamp(-s.max_cut_db, s.max_gain_db);
            let step = (desired - self.agc_db).clamp(-Self::CUT_DB_S * dt, Self::LIFT_DB_S * dt);
            self.agc_db += step;
        }

        // Compressor on the levelled signal, soft knee.
        let over = level + self.agc_db - s.comp_thresh_db;
        let k = s.comp_knee_db.max(0.0);
        let excess = if 2.0 * over <= -k {
            0.0
        } else if 2.0 * over.abs() < k {
            (over + k / 2.0).powi(2) / (2.0 * k)
        } else {
            over
        };
        let comp_target = -excess * (1.0 - 1.0 / s.comp_ratio.max(1.0));
        let a = tc(
            if comp_target < self.comp_db {
                s.comp_attack_ms
            } else {
                s.comp_release_ms
            },
            dt,
        );
        self.comp_db += (comp_target - self.comp_db) * a;

        let total_db = self.gate_db + self.agc_db + self.comp_db;
        let (g0, g1) = (lin(self.last_total_db), lin(total_db));
        self.last_total_db = total_db;
        let n = x.len() as f32;
        for (i, v) in x.iter_mut().enumerate() {
            *v *= g0 + (g1 - g0) * (i as f32 / n);
        }

        self.eq.process(x, true);
        let deess_db = self.deess.process(x, self.sr, &s.deess, dt);
        self.fx.process(x, &s.fx);
        apply_gain(x, s.output_gain_db);

        let ceil = lin(s.ceiling_db);
        let knee = 0.7 * ceil;
        let mut peak = 0.0f32;
        for v in x.iter_mut() {
            *v = soft_limit(*v, knee, ceil);
            peak = peak.max(v.abs());
        }
        ChainMeter {
            level_db: level,
            gain_db: total_db,
            speech,
            floor_db: self.nf.db,
            expander_db: self.gate_db,
            agc_db: self.agc_db,
            comp_db: self.comp_db,
            deess_db,
            out_peak_db: db(peak),
            denoise,
            denoise_db: self.denoise_db,
        }
    }
}

fn soft_limit(y: f32, knee: f32, ceil: f32) -> f32 {
    let a = y.abs();
    if a <= knee {
        y
    } else {
        y.signum() * (knee + (ceil - knee) * ((a - knee) / (ceil - knee)).tanh())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(amp: f32, n: usize, sr: f32) -> Vec<f32> {
        (0..n)
            .map(|i| amp * (2.0 * std::f32::consts::PI * 300.0 * i as f32 / sr).sin())
            .collect()
    }

    fn noise(amp: f32, n: usize, seed: &mut u32) -> Vec<f32> {
        (0..n)
            .map(|_| {
                *seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                amp * ((*seed >> 8) as f32 / 8388608.0 - 1.0)
            })
            .collect()
    }

    #[test]
    fn quiet_voice_is_lifted_to_target() {
        let sr = 48000.0;
        let s = Settings::default();
        let mut c = Chain::new(sr);
        let mut seed = 1;
        // Settle the noise floor with a quiet room first.
        for _ in 0..100 {
            let mut b = noise(0.0005, 480, &mut seed);
            c.process(&mut b, &s);
        }
        // A quiet voice, about -40 dBFS RMS, for 6 seconds.
        let mut last = 0.0;
        for _ in 0..600 {
            let mut b = sine(0.014, 480, sr);
            c.process(&mut b, &s);
            last = rms_db(&b);
        }
        assert!(last > -26.0 && last < -16.0, "levelled to {last} dBFS");
    }

    #[test]
    fn loud_voice_is_turned_down_to_target() {
        let sr = 48000.0;
        let s = Settings::default();
        let mut c = Chain::new(sr);
        let mut seed = 1;
        for _ in 0..100 {
            let mut b = noise(0.0005, 480, &mut seed);
            c.process(&mut b, &s);
        }
        // A loud voice, about -9 dBFS RMS, for 6 seconds.
        let mut m = ChainMeter::default();
        let mut last = 0.0;
        for _ in 0..600 {
            let mut b = sine(0.5, 480, sr);
            m = c.process(&mut b, &s);
            last = rms_db(&b);
        }
        assert!(m.agc_db < -8.0, "auto-level cut {} dB", m.agc_db);
        assert!(last > -24.0 && last < -16.0, "levelled to {last} dBFS");
    }

    #[test]
    fn auto_level_moves_at_a_capped_rate_and_holds_in_pauses() {
        let sr = 48000.0;
        let s = Settings::default();
        let mut c = Chain::new(sr);
        let mut seed = 1;
        for _ in 0..100 {
            let mut b = noise(0.0005, 480, &mut seed);
            c.process(&mut b, &s);
        }
        // One second of a very quiet voice: the lift is capped near 6 dB.
        let mut m = ChainMeter::default();
        for _ in 0..100 {
            let mut b = sine(0.005, 480, sr);
            m = c.process(&mut b, &s);
        }
        assert!(m.agc_db > 4.0 && m.agc_db < 6.5, "lifted {} dB in 1 s", m.agc_db);
        // Room tone afterwards leaves the gain where it was.
        let held = m.agc_db;
        for _ in 0..300 {
            let mut b = noise(0.0005, 480, &mut seed);
            m = c.process(&mut b, &s);
        }
        assert!(
            (m.agc_db - held).abs() < 1e-3,
            "gain moved in a pause: {held} -> {}",
            m.agc_db
        );
    }

    #[test]
    fn output_never_passes_the_ceiling() {
        let sr = 48000.0;
        let s = Settings::default();
        let mut c = Chain::new(sr);
        let ceil = lin(s.ceiling_db);
        for _ in 0..200 {
            let mut b = sine(1.0, 480, sr);
            c.process(&mut b, &s);
            assert!(b.iter().all(|v| v.abs() <= ceil + 1e-4));
        }
    }

    #[test]
    fn room_noise_is_not_raised() {
        let sr = 48000.0;
        let s = Settings::default();
        let mut c = Chain::new(sr);
        let mut seed = 7;
        let before = 20.0 * 0.001f32.log10();
        let mut after = 0.0;
        for _ in 0..500 {
            let mut b = noise(0.002, 480, &mut seed);
            c.process(&mut b, &s);
            after = rms_db(&b);
        }
        assert!(after < before, "noise went from {before} to {after} dBFS");
    }

    #[test]
    fn highpass_kills_rumble() {
        let sr = 48000.0;
        let mut h = Filter::default();
        h.set(Kind::HighPass, sr, 80.0, 0.707, 0.0);
        let mut x: Vec<f32> = (0..4800)
            .map(|i| (2.0 * std::f32::consts::PI * 20.0 * i as f32 / sr).sin())
            .collect();
        h.process(&mut x);
        assert!(rms_db(&x[2400..]) < -15.0);
    }

    #[test]
    fn block_size_does_not_change_the_result_much() {
        let sr = 48000.0;
        let s = Settings::default();
        let mut results = vec![];
        for n in [240usize, 480, 1024] {
            let mut c = Chain::new(sr);
            let mut seed = 3;
            for _ in 0..(48000 / n) {
                let mut b = noise(0.0005, n, &mut seed);
                c.process(&mut b, &s);
            }
            let mut last = 0.0;
            for _ in 0..(6 * 48000 / n) {
                let mut b = sine(0.014, n, sr);
                c.process(&mut b, &s);
                last = rms_db(&b);
            }
            results.push(last);
        }
        let (lo, hi) = results
            .iter()
            .fold((f32::MAX, f32::MIN), |(l, h), v| (l.min(*v), h.max(*v)));
        assert!(hi - lo < 3.0, "{results:?}");
    }
}

#[cfg(test)]
mod notch_tests {
    use super::*;

    fn tone(f: f32, sr: f32, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| (2.0 * std::f32::consts::PI * f * i as f32 / sr).sin())
            .collect()
    }

    #[test]
    fn notch_removes_its_frequency_and_keeps_others() {
        let sr = 48000.0;
        let mut n = Filter::default();
        n.set(Kind::Notch, sr, 1000.0, 10.0, 0.0);
        let mut a = tone(1000.0, sr, 9600);
        n.process(&mut a);
        assert!(rms_db(&a[4800..]) < -40.0);
        let mut n = Filter::default();
        n.set(Kind::Notch, sr, 1000.0, 10.0, 0.0);
        let mut b = tone(300.0, sr, 9600);
        n.process(&mut b);
        assert!(rms_db(&b[4800..]) > -4.0);
    }
}

#[cfg(test)]
mod chain_tests {
    use super::*;

    const SR: f32 = 48000.0;

    fn tone(f: f32, amp: f32, n: usize, start: usize) -> Vec<f32> {
        (start..start + n)
            .map(|i| amp * (2.0 * std::f32::consts::PI * f * i as f32 / SR).sin())
            .collect()
    }

    #[test]
    fn expander_lowers_pauses_by_up_to_its_depth() {
        let s = Settings {
            gate_depth_db: 15.0,
            ..Default::default()
        };
        let mut c = Chain::new(SR);
        let mut m = ChainMeter::default();
        for k in 0..300 {
            let mut b = tone(300.0, 0.0005, 480, k * 480);
            m = c.process(&mut b, &s);
        }
        assert!(!m.speech);
        assert!(
            m.expander_db < -10.0 && m.expander_db >= -15.01,
            "{}",
            m.expander_db
        );
    }

    #[test]
    fn expander_off_when_ratio_is_one() {
        let s = Settings {
            expander_ratio: 1.0,
            ..Default::default()
        };
        let mut c = Chain::new(SR);
        let mut m = ChainMeter::default();
        for k in 0..300 {
            let mut b = tone(300.0, 0.0005, 480, k * 480);
            m = c.process(&mut b, &s);
        }
        assert!(m.expander_db.abs() < 0.01);
    }

    #[test]
    fn de_esser_cuts_hiss_but_not_vowels() {
        let s = Settings {
            deess: DeEss {
                on: true,
                ..Default::default()
            },
            ..Default::default()
        };
        let run = |f: f32| {
            let mut c = Chain::new(SR);
            let mut m = ChainMeter::default();
            for k in 0..100 {
                let mut b = tone(f, 0.05, 480, k * 480);
                m = c.process(&mut b, &s);
            }
            m.deess_db
        };
        assert!(run(6500.0) < -4.0, "sibilance not reduced");
        assert!(run(300.0) > -0.1, "vowel was reduced");
    }

    #[test]
    fn soft_knee_starts_compressing_below_threshold() {
        let s = Settings {
            comp_thresh_db: -20.0,
            comp_knee_db: 10.0,
            comp_ratio: 4.0,
            max_gain_db: 0.0,
            ..Default::default()
        };
        // About -22 dBFS RMS: inside the knee, so a little reduction.
        let mut c = Chain::new(SR);
        let mut m = ChainMeter::default();
        for k in 0..200 {
            let mut b = tone(300.0, 0.112, 480, k * 480);
            m = c.process(&mut b, &s);
        }
        assert!(m.comp_db < -0.1 && m.comp_db > -2.0, "{}", m.comp_db);
    }

    #[test]
    fn de_popper_cuts_a_low_blast_but_not_a_voice_tone() {
        let s = Settings {
            depop: DePop {
                on: true,
                ..Default::default()
            },
            hpf_hz: 20.0,
            max_gain_db: 0.0,
            expander_ratio: 1.0,
            ..Default::default()
        };
        let run = |f: f32, s: &Settings| {
            let mut c = Chain::new(SR);
            let mut last = 0.0;
            for k in 0..100 {
                let mut b = tone(f, 0.05, 480, k * 480);
                c.process(&mut b, s);
                last = rms_db(&b);
            }
            last
        };
        let off = Settings {
            depop: DePop::default(),
            ..s
        };
        assert!(run(60.0, &s) < run(60.0, &off) - 6.0);
        assert!((run(400.0, &s) - run(400.0, &off)).abs() < 0.5);
    }

    #[test]
    fn clamped_settings_are_finite_and_in_range() {
        let mut s = Settings {
            comp_ratio: 0.0,
            hpf_hz: f32::INFINITY,
            target_db: f32::NAN,
            ..Default::default()
        };
        s.macros.air.gain_db = 99.0;
        let c = s.clamped();
        assert_eq!(c.comp_ratio, 1.0);
        assert_eq!(c.hpf_hz, Settings::default().hpf_hz);
        assert_eq!(c.target_db, Settings::default().target_db);
        assert_eq!(c.macros.air.gain_db, 12.0);
    }
}
