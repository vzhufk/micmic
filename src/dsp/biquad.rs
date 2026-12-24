//! RBJ "Audio EQ Cookbook" biquads. Coefficients and state are f64: low-frequency,
//! high-Q filters put their poles close to z = 1, where f32 state loses precision.

use serde::{Deserialize, Serialize};
use std::f64::consts::PI;

/// Filter shapes the EQ and the fixed stages use.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    #[default]
    Peak,
    LowShelf,
    HighShelf,
    HighPass,
    LowPass,
    Notch,
    /// Constant 0 dB peak gain band-pass (detectors).
    BandPass,
}

/// Normalised coefficients (a0 = 1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Coefs {
    pub b: [f64; 3],
    pub a: [f64; 2],
}

impl Coefs {
    pub const IDENTITY: Coefs = Coefs {
        b: [1.0, 0.0, 0.0],
        a: [0.0, 0.0],
    };

    /// `q` is clamped to 0.1..40, `freq` to 10 Hz..0.45·sr. `gain_db` only matters for peak and shelves.
    pub fn new(kind: Kind, sr: f32, freq: f32, q: f32, gain_db: f32) -> Self {
        let sr = sr as f64;
        let f = (freq as f64).clamp(10.0, sr * 0.45);
        let q = (q as f64).clamp(0.1, 40.0);
        let w = 2.0 * PI * f / sr;
        let (s, c) = w.sin_cos();
        let alpha = s / (2.0 * q);
        let amp = 10f64.powf(gain_db as f64 / 40.0);
        let (b, a0, a) = match kind {
            Kind::LowPass => (
                [(1.0 - c) / 2.0, 1.0 - c, (1.0 - c) / 2.0],
                1.0 + alpha,
                [-2.0 * c, 1.0 - alpha],
            ),
            Kind::HighPass => (
                [(1.0 + c) / 2.0, -(1.0 + c), (1.0 + c) / 2.0],
                1.0 + alpha,
                [-2.0 * c, 1.0 - alpha],
            ),
            Kind::Notch => ([1.0, -2.0 * c, 1.0], 1.0 + alpha, [-2.0 * c, 1.0 - alpha]),
            Kind::BandPass => ([alpha, 0.0, -alpha], 1.0 + alpha, [-2.0 * c, 1.0 - alpha]),
            Kind::Peak => (
                [1.0 + alpha * amp, -2.0 * c, 1.0 - alpha * amp],
                1.0 + alpha / amp,
                [-2.0 * c, 1.0 - alpha / amp],
            ),
            Kind::LowShelf => {
                let sq = 2.0 * amp.sqrt() * alpha;
                (
                    [
                        amp * ((amp + 1.0) - (amp - 1.0) * c + sq),
                        2.0 * amp * ((amp - 1.0) - (amp + 1.0) * c),
                        amp * ((amp + 1.0) - (amp - 1.0) * c - sq),
                    ],
                    (amp + 1.0) + (amp - 1.0) * c + sq,
                    [
                        -2.0 * ((amp - 1.0) + (amp + 1.0) * c),
                        (amp + 1.0) + (amp - 1.0) * c - sq,
                    ],
                )
            }
            Kind::HighShelf => {
                let sq = 2.0 * amp.sqrt() * alpha;
                (
                    [
                        amp * ((amp + 1.0) + (amp - 1.0) * c + sq),
                        -2.0 * amp * ((amp - 1.0) + (amp + 1.0) * c),
                        amp * ((amp + 1.0) + (amp - 1.0) * c - sq),
                    ],
                    (amp + 1.0) - (amp - 1.0) * c + sq,
                    [
                        2.0 * ((amp - 1.0) - (amp + 1.0) * c),
                        (amp + 1.0) - (amp - 1.0) * c - sq,
                    ],
                )
            }
        };
        Coefs {
            b: [b[0] / a0, b[1] / a0, b[2] / a0],
            a: [a[0] / a0, a[1] / a0],
        }
    }

    /// Gain of this filter at `freq`, dB.
    #[cfg(test)]
    pub fn magnitude_db(&self, sr: f32, freq: f32) -> f64 {
        let w = 2.0 * PI * freq as f64 / sr as f64;
        // H(e^jw) with z^-1 = cos w - j sin w.
        let (c1, s1) = (w.cos(), -w.sin());
        let (c2, s2) = ((2.0 * w).cos(), -(2.0 * w).sin());
        let nr = self.b[0] + self.b[1] * c1 + self.b[2] * c2;
        let ni = self.b[1] * s1 + self.b[2] * s2;
        let dr = 1.0 + self.a[0] * c1 + self.a[1] * c2;
        let di = self.a[0] * s1 + self.a[1] * s2;
        10.0 * ((nr * nr + ni * ni) / (dr * dr + di * di)).max(1e-30).log10()
    }
}

/// One biquad section, transposed direct form II.
#[derive(Clone, Copy, Debug)]
pub struct Biquad {
    pub c: Coefs,
    z: [f64; 2],
}

impl Default for Biquad {
    fn default() -> Self {
        Self::new(Coefs::IDENTITY)
    }
}

impl Biquad {
    pub fn new(c: Coefs) -> Self {
        Self { c, z: [0.0; 2] }
    }

    /// Change coefficients and keep the state, so a parameter move does not click.
    pub fn set(&mut self, c: Coefs) {
        self.c = c;
    }

    pub fn reset(&mut self) {
        self.z = [0.0; 2];
    }

    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        let i = x as f64;
        let Coefs { b, a } = self.c;
        let o = b[0] * i + self.z[0];
        self.z[0] = b[1] * i - a[0] * o + self.z[1];
        self.z[1] = b[2] * i - a[1] * o;
        o as f32
    }

    pub fn process(&mut self, x: &mut [f32]) {
        for v in x.iter_mut() {
            *v = self.tick(*v);
        }
    }
}

/// A biquad that only recomputes its coefficients when its parameters change.
#[derive(Clone, Copy, Debug)]
pub struct Filter {
    bq: Biquad,
    key: (Kind, f32, f32, f32, f32),
}

impl Default for Filter {
    fn default() -> Self {
        Self {
            bq: Biquad::default(),
            key: (Kind::Peak, 0.0, 0.0, 0.0, f32::NAN),
        }
    }
}

impl Filter {
    pub fn set(&mut self, kind: Kind, sr: f32, freq: f32, q: f32, gain_db: f32) {
        let key = (kind, sr, freq, q, gain_db);
        if key != self.key {
            self.key = key;
            self.bq.set(Coefs::new(kind, sr, freq, q, gain_db));
        }
    }

    pub fn process(&mut self, x: &mut [f32]) {
        self.bq.process(x);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsp::rms_db;

    const SR: f32 = 48000.0;

    fn tone_through(c: Coefs, f: f32) -> f32 {
        let mut bq = Biquad::new(c);
        let mut x: Vec<f32> = (0..SR as usize)
            .map(|i| (2.0 * std::f32::consts::PI * f * i as f32 / SR).sin())
            .collect();
        bq.process(&mut x);
        // Sine RMS is -3.01 dB; report the filter's gain.
        rms_db(&x[SR as usize / 2..]) + 3.0103
    }

    #[test]
    fn peak_has_its_gain_at_the_centre() {
        let c = Coefs::new(Kind::Peak, SR, 1000.0, 1.0, 6.0);
        assert!((c.magnitude_db(SR, 1000.0) - 6.0).abs() < 0.01);
        assert!((tone_through(c, 1000.0) - 6.0).abs() < 0.1);
        assert!(c.magnitude_db(SR, 50.0).abs() < 0.3);
    }

    #[test]
    fn shelves_reach_their_gain_far_from_the_corner() {
        let lo = Coefs::new(Kind::LowShelf, SR, 200.0, 0.707, -4.0);
        assert!((lo.magnitude_db(SR, 30.0) + 4.0).abs() < 0.2);
        assert!(lo.magnitude_db(SR, 5000.0).abs() < 0.2);
        let hi = Coefs::new(Kind::HighShelf, SR, 8000.0, 0.707, 3.0);
        assert!((hi.magnitude_db(SR, 18000.0) - 3.0).abs() < 0.3);
        assert!(hi.magnitude_db(SR, 300.0).abs() < 0.2);
    }

    #[test]
    fn magnitude_formula_matches_the_running_filter() {
        for (k, f, q, g, probe) in [
            (Kind::HighPass, 80.0, 0.707, 0.0, 40.0),
            (Kind::LowPass, 9000.0, 0.707, 0.0, 12000.0),
            (Kind::Peak, 300.0, 1.4, -5.0, 260.0),
            (Kind::Notch, 60.0, 10.0, 0.0, 66.0),
        ] {
            let c = Coefs::new(k, SR, f, q, g);
            let want = c.magnitude_db(SR, probe) as f32;
            let got = tone_through(c, probe);
            assert!(
                (want - got).abs() < 0.2,
                "{k:?}: formula {want} vs measured {got}"
            );
        }
    }

    #[test]
    fn low_frequency_highpass_is_stable_and_flat_above() {
        let c = Coefs::new(Kind::HighPass, SR, 30.0, 0.707, 0.0);
        assert!(tone_through(c, 1000.0).abs() < 0.05);
        assert!(tone_through(c, 10.0) < -15.0);
    }
}
