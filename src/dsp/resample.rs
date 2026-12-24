//! Sample-rate conversion for one channel: a Blackman-windowed sinc low-pass below the
//! lower of the two Nyquist frequencies, so a mic above the output rate does not alias
//! and one below it leaves no images. Equal rates pass straight through. The taps are
//! tabled in `new`; `push` only appends to `out`.

/// Sinc zero crossings on each side, counted at the lower rate (16 is about 0.3 ms of
/// delay at 48 kHz).
const ZEROS: f64 = 16.0;
/// Fractional positions in the table; in between is interpolated.
const PHASES: usize = 256;
/// Cut-off as a share of the lower rate (Nyquist is 0.5), leaving room for the roll-off.
const CUTOFF: f64 = 0.45;

pub struct Resampler {
    /// Input samples per output sample.
    step: f64,
    /// Where the next output falls, in input samples.
    pos: f64,
    /// Taps per output sample; 0 when the rates are equal.
    taps: usize,
    /// `PHASES + 1` rows of `taps`, oldest sample first.
    table: Vec<f32>,
    /// The last `taps` input samples, stored twice so they are always one slice.
    hist: Vec<f32>,
    at: usize,
}

impl Resampler {
    pub fn new(from: f64, to: f64) -> Self {
        let ratio = (to / from).min(1.0);
        let half = if from == to {
            0
        } else {
            (ZEROS / ratio).ceil() as usize
        };
        let taps = 2 * half;
        let fc = CUTOFF * ratio;
        let mut table = Vec::with_capacity((PHASES + 1) * taps);
        for p in 0..=PHASES {
            let centre = half as f64 - 1.0 + p as f64 / PHASES as f64;
            let row = table.len();
            for k in 0..taps {
                let t = k as f64 - centre;
                let a = std::f64::consts::TAU * fc * t;
                let sinc = if a.abs() < 1e-9 { 1.0 } else { a.sin() / a };
                let w = std::f64::consts::PI * t / half as f64;
                let window = 0.42 + 0.5 * w.cos() + 0.08 * (2.0 * w).cos();
                table.push((sinc * window) as f32);
            }
            // Unity gain at DC, whatever the fraction.
            let sum: f32 = table[row..].iter().sum();
            for v in &mut table[row..] {
                *v /= sum;
            }
        }
        Self {
            step: from / to,
            pos: 0.0,
            taps,
            table,
            hist: vec![0.0; 2 * taps],
            at: 0,
        }
    }

    /// Take one input sample and append the output samples it completes.
    pub fn push(&mut self, s: f32, out: &mut Vec<f32>) {
        let n = self.taps;
        if n == 0 {
            out.push(s);
            return;
        }
        self.hist[self.at] = s;
        self.hist[self.at + n] = s;
        self.at = (self.at + 1) % n;
        let x = &self.hist[self.at..self.at + n];
        while self.pos < 1.0 {
            let f = self.pos * PHASES as f64;
            let p = (f as usize).min(PHASES - 1);
            let mix = (f - p as f64) as f32;
            let (a, b) = self.table[p * n..(p + 2) * n].split_at(n);
            let mut v = 0.0;
            for ((x, a), b) in x.iter().zip(a).zip(b) {
                v += x * (a + (b - a) * mix);
            }
            out.push(v);
            self.pos += self.step;
        }
        self.pos -= 1.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsp::rms_db;

    fn tone(f: f64, rate: f64) -> Vec<f32> {
        (0..rate as usize)
            .map(|i| 0.5 * (std::f64::consts::TAU * f * i as f64 / rate).sin() as f32)
            .collect()
    }

    fn convert(x: &[f32], from: f64, to: f64) -> Vec<f32> {
        let mut r = Resampler::new(from, to);
        let mut out = Vec::new();
        for &v in x {
            r.push(v, &mut out);
        }
        out
    }

    /// Level change in dB of a one-second tone, ignoring the start.
    fn gain(f: f64, from: f64, to: f64) -> f32 {
        let x = tone(f, from);
        let y = convert(&x, from, to);
        assert!((y.len() as f64 - to).abs() <= 2.0, "{} samples", y.len());
        rms_db(&y[y.len() / 10..]) - rms_db(&x[x.len() / 10..])
    }

    #[test]
    fn keeps_the_voice_band() {
        for (from, to) in [
            (96000.0, 48000.0),
            (192000.0, 48000.0),
            (44100.0, 48000.0),
            (48000.0, 44100.0),
            (16000.0, 48000.0),
        ] {
            for f in [100.0, 1000.0, 6000.0] {
                let g = gain(f, from, to);
                assert!(g.abs() < 0.2, "{f} Hz {from} -> {to}: {g} dB");
            }
        }
    }

    #[test]
    fn removes_what_would_alias() {
        for (from, f) in [
            (96000.0, 30000.0),
            (96000.0, 40000.0),
            (192000.0, 50000.0),
            (88200.0, 30000.0),
        ] {
            let g = gain(f, from, 48000.0);
            assert!(g < -60.0, "{f} Hz at {from}: {g} dB");
        }
    }

    #[test]
    fn equal_rates_are_untouched() {
        let x = tone(1000.0, 48000.0);
        assert_eq!(convert(&x, 48000.0, 48000.0), x);
    }
}
