//! Parametric EQ: free bands plus named "emphasis" macros, each a biquad whose
//! parameters glide toward their targets so live edits do not click or zipper.
//!
//! Placement is automatic: cuts and filters run before the dynamics (so the
//! compressor does not react to energy that is removed anyway), boosts run after
//! them (so a boost does not drive gain reduction).

use super::biquad::{Biquad, Coefs, Kind};
use serde::{Deserialize, Serialize};

/// Free bands in the EQ.
pub const MAX_BANDS: usize = 8;
/// Named macros (see `Macros`).
pub const N_MACROS: usize = 6;
const N: usize = MAX_BANDS + N_MACROS;
/// Parameter glide time constant, seconds.
const GLIDE: f32 = 0.03;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Band {
    pub on: bool,
    pub kind: Kind,
    pub freq_hz: f32,
    pub gain_db: f32,
    pub q: f32,
}

impl Default for Band {
    fn default() -> Self {
        Self {
            on: false,
            kind: Kind::Peak,
            freq_hz: 1000.0,
            gain_db: 0.0,
            q: 1.0,
        }
    }
}

impl Band {
    pub fn new(kind: Kind, freq_hz: f32, gain_db: f32, q: f32) -> Self {
        Self {
            on: true,
            kind,
            freq_hz,
            gain_db,
            q,
        }
    }

    fn has_gain(&self) -> bool {
        matches!(self.kind, Kind::Peak | Kind::LowShelf | Kind::HighShelf)
    }

    /// Boosts go after the dynamics, everything else before.
    pub fn is_post(&self) -> bool {
        self.has_gain() && self.gain_db > 0.0
    }

    /// Clamp to safe ranges (imported profiles are untrusted).
    pub fn clamped(mut self) -> Self {
        self.freq_hz = sane(self.freq_hz, 1000.0).clamp(20.0, 20000.0);
        self.gain_db = sane(self.gain_db, 0.0).clamp(-24.0, 18.0);
        self.q = sane(self.q, 1.0).clamp(0.1, 30.0);
        self
    }
}

fn sane(v: f32, fallback: f32) -> f32 {
    if v.is_finite() { v } else { fallback }
}

/// One emphasis control: a gain at an adjustable centre.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Macro {
    pub gain_db: f32,
    pub freq_hz: f32,
}

impl Default for Macro {
    fn default() -> Self {
        Self {
            gain_db: 0.0,
            freq_hz: 1000.0,
        }
    }
}

/// "Highlight what matters to you": each is one band at a voice region.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Macros {
    /// Chest and body. + fuller, − leaner.
    pub warmth: Macro,
    /// Low-mid thickness. − clearer.
    pub mud: Macro,
    /// Small-room "cardboard" sound. − more open.
    pub boxy: Macro,
    /// Honk. − less nasal.
    pub nasal: Macro,
    /// Consonants and intelligibility. + more forward.
    pub presence: Macro,
    /// Top-end openness (high shelf). + brighter.
    pub air: Macro,
}

impl Default for Macros {
    fn default() -> Self {
        let m = |f| Macro {
            gain_db: 0.0,
            freq_hz: f,
        };
        Self {
            warmth: m(180.0),
            mud: m(300.0),
            boxy: m(550.0),
            nasal: m(1000.0),
            presence: m(3500.0),
            air: m(10000.0),
        }
    }
}

impl Macros {
    pub fn bands(&self) -> [Band; N_MACROS] {
        let b = |kind, m: Macro, q| Band {
            on: m.gain_db != 0.0,
            ..Band::new(kind, m.freq_hz, m.gain_db, q)
        };
        [
            b(Kind::Peak, self.warmth, 0.9),
            b(Kind::Peak, self.mud, 1.2),
            b(Kind::Peak, self.boxy, 1.5),
            b(Kind::Peak, self.nasal, 2.0),
            b(Kind::Peak, self.presence, 1.0),
            b(Kind::HighShelf, self.air, 0.707),
        ]
    }
}

/// Serde for the band array: files may list 0 to `MAX_BANDS` bands; missing ones are off.
pub mod band_list {
    use super::{Band, MAX_BANDS};
    use serde::de::Error;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer>(b: &[Band; MAX_BANDS], s: S) -> Result<S::Ok, S::Error> {
        b.as_slice().serialize(s)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<[Band; MAX_BANDS], D::Error> {
        let v: Vec<Band> = Vec::deserialize(d)?;
        if v.len() > MAX_BANDS {
            return Err(D::Error::custom(format!("at most {MAX_BANDS} EQ bands")));
        }
        let mut out = [Band::default(); MAX_BANDS];
        out[..v.len()].copy_from_slice(&v);
        Ok(out)
    }
}

/// All bands the EQ runs, free bands first, then macros.
pub fn all_bands(bands: &[Band; MAX_BANDS], macros: &Macros) -> [Band; N] {
    let mut out = [Band::default(); N];
    out[..MAX_BANDS].copy_from_slice(bands);
    out[MAX_BANDS..].copy_from_slice(&macros.bands());
    out
}

#[derive(Clone, Copy)]
struct Live {
    /// Where the band is now (glides toward the target).
    cur: Band,
    bq: Biquad,
    /// Running at all (a gain band that was switched off keeps running until it reaches 0 dB).
    active: bool,
    post: bool,
    dirty: bool,
}

pub struct Eq {
    sr: f32,
    live: [Live; N],
}

impl Eq {
    pub fn new(sr: f32) -> Self {
        Self {
            sr,
            live: [Live {
                cur: Band::default(),
                bq: Biquad::default(),
                active: false,
                post: false,
                dirty: true,
            }; N],
        }
    }

    /// Move each band toward its target and refresh coefficients. Call once per block.
    pub fn update(&mut self, targets: &[Band; N], dt: f32) {
        let a = 1.0 - (-dt / GLIDE).exp();
        for (l, t) in self.live.iter_mut().zip(targets) {
            let t = t.clamped();
            // A gain band that is off glides to 0 dB; filters switch at once.
            let want_gain = if t.on { t.gain_db } else { 0.0 };
            if t.kind != l.cur.kind || (!l.active && t.on) {
                // New shape, or waking up: start from the target (gain from 0 dB) to avoid a sweep.
                l.cur = Band {
                    gain_db: if t.has_gain() { 0.0 } else { t.gain_db },
                    ..t
                };
                l.bq.reset();
                l.dirty = true;
            }
            l.active = if t.has_gain() {
                t.on || l.cur.gain_db.abs() > 0.01
            } else {
                t.on
            };
            if !l.active {
                continue;
            }
            let next = Band {
                on: true,
                kind: t.kind,
                // Glide frequency on a log scale.
                freq_hz: (l.cur.freq_hz.ln() + (t.freq_hz.ln() - l.cur.freq_hz.ln()) * a).exp(),
                gain_db: l.cur.gain_db + (want_gain - l.cur.gain_db) * a,
                q: l.cur.q + (t.q - l.cur.q) * a,
            };
            let moved = (next.freq_hz / l.cur.freq_hz - 1.0).abs() > 1e-4
                || (next.gain_db - l.cur.gain_db).abs() > 1e-3
                || (next.q - l.cur.q).abs() > 1e-4;
            if moved || l.dirty {
                l.cur = next;
                l.bq.set(Coefs::new(
                    l.cur.kind,
                    self.sr,
                    l.cur.freq_hz,
                    l.cur.q,
                    l.cur.gain_db,
                ));
                l.dirty = false;
            }
            // Decide placement from the target so a band does not hop while gliding through 0 dB.
            l.post = Band {
                gain_db: want_gain,
                ..t
            }
            .is_post();
        }
    }

    /// Run the bands of one placement: `post` = after the dynamics.
    pub fn process(&mut self, x: &mut [f32], post: bool) {
        for l in self.live.iter_mut().filter(|l| l.active && l.post == post) {
            l.bq.process(x);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsp::rms_db;

    const SR: f32 = 48000.0;

    fn tone(f: f32, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| 0.5 * (2.0 * std::f32::consts::PI * f * i as f32 / SR).sin())
            .collect()
    }

    /// Gain in dB the EQ applies to a tone, after settling.
    fn gain_at(targets: &[Band; N], f: f32) -> f32 {
        let mut eq = Eq::new(SR);
        let input = tone(f, 48000);
        let mut out = input.clone();
        for (blk, inp) in out.chunks_mut(480).zip(input.chunks(480)) {
            let _ = inp;
            eq.update(targets, 0.01);
            eq.process(blk, false);
            eq.process(blk, true);
        }
        rms_db(&out[24000..]) - rms_db(&input[24000..])
    }

    #[test]
    fn a_band_reaches_its_gain_after_gliding() {
        let mut bands = [Band::default(); MAX_BANDS];
        bands[0] = Band::new(Kind::Peak, 1000.0, 6.0, 1.0);
        let t = all_bands(&bands, &Macros::default());
        assert!((gain_at(&t, 1000.0) - 6.0).abs() < 0.1);
        assert!(gain_at(&t, 100.0).abs() < 0.3);
    }

    #[test]
    fn macros_shape_their_region() {
        let m = Macros {
            presence: Macro {
                gain_db: 4.0,
                freq_hz: 3500.0,
            },
            mud: Macro {
                gain_db: -3.0,
                freq_hz: 300.0,
            },
            ..Default::default()
        };
        let t = all_bands(&[Band::default(); MAX_BANDS], &m);
        assert!((gain_at(&t, 3500.0) - 4.0).abs() < 0.3);
        assert!((gain_at(&t, 300.0) + 3.0).abs() < 0.3);
    }

    #[test]
    fn cuts_run_before_and_boosts_after_the_dynamics() {
        assert!(!Band::new(Kind::Peak, 300.0, -3.0, 1.0).is_post());
        assert!(Band::new(Kind::Peak, 3000.0, 3.0, 1.0).is_post());
        assert!(!Band::new(Kind::HighPass, 80.0, 0.0, 0.7).is_post());
    }

    #[test]
    fn a_big_jump_does_not_click() {
        // Step a band from 0 to +12 dB mid-tone: the largest sample-to-sample change
        // must stay close to what the tone itself does.
        let mut bands = [Band::default(); MAX_BANDS];
        let mut eq = Eq::new(SR);
        let mut x = tone(200.0, 48000);
        let max_step_in = x.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
        for (k, blk) in x.chunks_mut(256).enumerate() {
            if k == 40 {
                bands[0] = Band::new(Kind::Peak, 200.0, 12.0, 1.0);
            }
            eq.update(&all_bands(&bands, &Macros::default()), 256.0 / SR);
            eq.process(blk, false);
            eq.process(blk, true);
        }
        let max_step_out = x.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
        // +12 dB is x4 in amplitude; allow that plus a margin, but no spike.
        assert!(
            max_step_out < max_step_in * 4.5,
            "{max_step_out} vs {max_step_in}"
        );
    }

    #[test]
    fn hostile_values_are_clamped() {
        let b = Band {
            freq_hz: f32::NAN,
            gain_db: 1e9,
            q: -1.0,
            ..Band::new(Kind::Peak, 1.0, 0.0, 1.0)
        }
        .clamped();
        assert_eq!(b.freq_hz, 1000.0);
        assert_eq!(b.gain_db, 18.0);
        assert_eq!(b.q, 0.1);
    }
}
