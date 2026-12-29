//! Voice effects: pitch and formant ("voice size") shifting, reverb and echo.
//! All buffers are allocated in `new`; `process` does not allocate.

use super::fft::fft;
use serde::{Deserialize, Serialize};
use std::f32::consts::{PI, TAU};

const N: usize = 1024;
const HOP: usize = N / 4;
const HALF: usize = N / 2 + 1;
/// Longest echo, ms.
pub const MAX_ECHO_MS: f32 = 1000.0;
/// Samples the pitch and formant shifter holds the signal back.
pub const LATENCY: usize = N;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Fx {
    /// Pitch shift in semitones.
    pub pitch_st: f32,
    /// Formant shift ("voice size") in semitones: down sounds bigger.
    pub formant_st: f32,
    pub reverb_pct: f32,
    pub echo_pct: f32,
    pub echo_ms: f32,
}

impl Default for Fx {
    fn default() -> Self {
        Self {
            pitch_st: 0.0,
            formant_st: 0.0,
            reverb_pct: 0.0,
            echo_pct: 0.0,
            echo_ms: 250.0,
        }
    }
}

impl Fx {
    pub fn clamped(self) -> Self {
        let d = Fx::default();
        let c = |v: f32, def: f32, lo: f32, hi: f32| if v.is_finite() { v.clamp(lo, hi) } else { def };
        Self {
            pitch_st: c(self.pitch_st, 0.0, -12.0, 12.0),
            formant_st: c(self.formant_st, 0.0, -6.0, 6.0),
            reverb_pct: c(self.reverb_pct, 0.0, 0.0, 100.0),
            echo_pct: c(self.echo_pct, 0.0, 0.0, 100.0),
            echo_ms: c(self.echo_ms, d.echo_ms, 20.0, MAX_ECHO_MS),
        }
    }

    fn shifts(&self) -> bool {
        self.pitch_st != 0.0 || self.formant_st != 0.0
    }

    /// Samples these effects delay the voice.
    pub fn latency(&self) -> usize {
        if self.shifts() { LATENCY } else { 0 }
    }
}

/// Phase vocoder: the spectrum is split into its envelope (formants) and what is
/// left (harmonics), and each is moved on its own.
struct Shifter {
    window: Vec<f32>,
    input: Vec<f32>,
    ola: Vec<f32>,
    ready: Vec<f32>,
    fill: usize,
    re: Vec<f32>,
    im: Vec<f32>,
    mag: Vec<f32>,
    freq: Vec<f32>,
    env: Vec<f32>,
    flat: Vec<f32>,
    to: Vec<f32>,
    last_phase: Vec<f32>,
    sum_phase: Vec<f32>,
}

impl Shifter {
    fn new() -> Self {
        Self {
            window: (0..N)
                .map(|i| 0.5 - 0.5 * (TAU * i as f32 / N as f32).cos())
                .collect(),
            input: vec![0.0; N],
            ola: vec![0.0; N],
            ready: vec![0.0; HOP],
            fill: 0,
            re: vec![0.0; N],
            im: vec![0.0; N],
            mag: vec![0.0; HALF],
            freq: vec![0.0; HALF],
            env: vec![0.0; HALF],
            flat: vec![0.0; HALF],
            to: vec![0.0; HALF],
            last_phase: vec![0.0; HALF],
            sum_phase: vec![0.0; HALF],
        }
    }

    fn process(&mut self, x: &mut [f32], sr: f32, pitch: f32, formant: f32) {
        for v in x {
            self.input[N - HOP + self.fill] = *v;
            *v = self.ready[self.fill];
            self.fill += 1;
            if self.fill == HOP {
                self.fill = 0;
                self.frame(sr, pitch, formant);
            }
        }
    }

    /// Smooth envelope of `mag` into `env`: keep the slow part of the log spectrum
    /// (the cepstrum below the shortest pitch period).
    fn envelope(&mut self, sr: f32) {
        for k in 0..N {
            let m = self.mag[if k < HALF { k } else { N - k }];
            self.re[k] = (m + 1e-9).ln();
            self.im[k] = 0.0;
        }
        fft(&mut self.re, &mut self.im);
        let keep = ((sr / 600.0) as usize).clamp(8, N / 4);
        for k in 0..N {
            let q = k.min(N - k);
            self.re[k] = if q < keep { self.re[k] / N as f32 } else { 0.0 };
            self.im[k] = 0.0;
        }
        fft(&mut self.re, &mut self.im);
        for (e, v) in self.env.iter_mut().zip(&self.re) {
            *e = v.exp();
        }
    }

    fn frame(&mut self, sr: f32, pitch: f32, formant: f32) {
        for i in 0..N {
            self.re[i] = self.input[i] * self.window[i];
            self.im[i] = 0.0;
        }
        fft(&mut self.re, &mut self.im);
        let step = TAU * HOP as f32 / N as f32;
        for k in 0..HALF {
            let (re, im) = (self.re[k], self.im[k]);
            self.mag[k] = (re * re + im * im).sqrt();
            let phase = im.atan2(re);
            let d = phase - self.last_phase[k] - k as f32 * step;
            self.last_phase[k] = phase;
            let d = d - TAU * ((d + PI) / TAU).floor();
            self.freq[k] = k as f32 + d / step;
        }
        self.envelope(sr);

        self.flat.fill(0.0);
        self.to.fill(0.0);
        for k in 0..HALF {
            let j = (k as f32 * pitch).round() as usize;
            if j < HALF {
                self.flat[j] += self.mag[k] / self.env[k].max(1e-9);
                self.to[j] = self.freq[k] * pitch;
            }
        }
        for j in 0..HALF {
            let at = (j as f32 / formant).min((HALF - 1) as f32);
            let a = at as usize;
            let b = (a + 1).min(HALF - 1);
            let env = self.env[a] + (self.env[b] - self.env[a]) * (at - a as f32);
            let mag = self.flat[j] * env;
            let p = self.sum_phase[j] + self.to[j] * step;
            self.sum_phase[j] = p - TAU * (p / TAU).floor();
            let (s, c) = self.sum_phase[j].sin_cos();
            self.re[j] = mag * c;
            self.im[j] = mag * s;
        }
        // Inverse transform as the forward one of the conjugate spectrum.
        self.im[..HALF].iter_mut().for_each(|v| *v = -*v);
        for j in HALF..N {
            self.re[j] = self.re[N - j];
            self.im[j] = -self.im[N - j];
        }
        fft(&mut self.re, &mut self.im);
        // Squared Hann windows a quarter apart add up to 1.5.
        let scale = 1.0 / (N as f32 * 1.5);
        for i in 0..N {
            self.ola[i] += self.re[i] * self.window[i] * scale;
        }
        self.ready.copy_from_slice(&self.ola[..HOP]);
        self.ola.copy_within(HOP.., 0);
        self.ola[N - HOP..].fill(0.0);
        self.input.copy_within(HOP.., 0);
    }
}

/// A feedback delay. `damp` softens each repeat.
struct Line {
    buf: Vec<f32>,
    pos: usize,
    low: f32,
}

impl Line {
    fn new(len: usize) -> Self {
        Self {
            buf: vec![0.0; len.max(1)],
            pos: 0,
            low: 0.0,
        }
    }

    fn comb(&mut self, x: f32, feedback: f32, damp: f32) -> f32 {
        let y = self.buf[self.pos];
        self.low = y + (self.low - y) * damp;
        self.buf[self.pos] = x + self.low * feedback;
        self.pos = (self.pos + 1) % self.buf.len();
        y
    }

    fn allpass(&mut self, x: f32) -> f32 {
        let y = self.buf[self.pos];
        self.buf[self.pos] = x + y * 0.5;
        self.pos = (self.pos + 1) % self.buf.len();
        y - x
    }

    /// The sample `delay` ago, then `x` plus a share of it is stored.
    fn echo(&mut self, x: f32, delay: usize, feedback: f32) -> f32 {
        let cap = self.buf.len();
        let y = self.buf[(self.pos + cap - delay.clamp(1, cap - 1)) % cap];
        self.buf[self.pos] = x + y * feedback;
        self.pos = (self.pos + 1) % cap;
        y
    }
}

/// Freeverb's delay lengths at 44.1 kHz.
const COMBS: [usize; 4] = [1116, 1277, 1422, 1557];
const ALLPASSES: [usize; 2] = [556, 225];

pub struct Effects {
    sr: f32,
    shifter: Shifter,
    shifting: bool,
    combs: Vec<Line>,
    allpasses: Vec<Line>,
    echo: Line,
}

impl Effects {
    pub fn new(sr: f32) -> Self {
        let scaled = |n: usize| (n as f32 * sr / 44100.0) as usize;
        Self {
            sr,
            shifter: Shifter::new(),
            shifting: false,
            combs: COMBS.map(|n| Line::new(scaled(n))).into(),
            allpasses: ALLPASSES.map(|n| Line::new(scaled(n))).into(),
            echo: Line::new((sr * MAX_ECHO_MS / 1000.0) as usize + 1),
        }
    }

    pub fn process(&mut self, x: &mut [f32], fx: &Fx) {
        if fx.shifts() {
            if !self.shifting {
                // Start from silence, not from what was said when it was last on.
                let s = &mut self.shifter;
                for b in [&mut s.input, &mut s.ola, &mut s.ready] {
                    b.fill(0.0);
                }
                s.fill = 0;
            }
            let ratio = |st: f32| 2f32.powf(st / 12.0);
            self.shifter
                .process(x, self.sr, ratio(fx.pitch_st), ratio(fx.formant_st));
        }
        self.shifting = fx.shifts();

        if fx.echo_pct > 0.0 {
            let delay = (fx.echo_ms * self.sr / 1000.0) as usize;
            let wet = fx.echo_pct / 100.0;
            for v in x.iter_mut() {
                *v += self.echo.echo(*v, delay, 0.35) * wet;
            }
        }
        if fx.reverb_pct > 0.0 {
            let wet = fx.reverb_pct / 100.0;
            for v in x.iter_mut() {
                let dry = *v * 0.25;
                let mut y: f32 = self.combs.iter_mut().map(|c| c.comb(dry, 0.8, 0.3)).sum();
                for a in &mut self.allpasses {
                    y = a.allpass(y);
                }
                *v += y * wet * 0.5;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48000.0;

    /// Power of `x` at `hz` (Goertzel).
    fn power(x: &[f32], hz: f32) -> f32 {
        let c = 2.0 * (TAU * hz / SR).cos();
        let (mut a, mut b) = (0.0f32, 0.0f32);
        for v in x {
            (a, b) = (v + c * a - b, a);
        }
        a * a + b * b - c * a * b
    }

    fn run(fx: Fx, mut x: Vec<f32>) -> Vec<f32> {
        let mut e = Effects::new(SR);
        for b in x.chunks_mut(480) {
            e.process(b, &fx);
        }
        x
    }

    #[test]
    fn an_octave_up_doubles_the_pitch() {
        let fx = Fx {
            pitch_st: 12.0,
            ..Default::default()
        };
        // A buzz with a flat spectrum, as a voice has harmonics under its formants.
        let buzz: Vec<f32> = (0..24000)
            .map(|i| {
                (1..=20)
                    .map(|h| (TAU * 220.0 * h as f32 * i as f32 / SR).sin() * 0.03)
                    .sum()
            })
            .collect();
        let y = run(fx, buzz.clone());
        let tail = &y[12000..];
        assert!(power(tail, 440.0) > 20.0 * power(tail, 220.0));
        assert!(power(tail, 440.0) > 20.0 * power(tail, 660.0));
        let gap = super::super::rms_db(tail) - super::super::rms_db(&buzz[12000..]);
        assert!(gap.abs() < 6.0, "{gap}");
    }

    #[test]
    fn echo_repeats_after_its_delay() {
        let fx = Fx {
            echo_pct: 50.0,
            echo_ms: 100.0,
            ..Default::default()
        };
        let mut x = vec![0.0; 9600];
        x[0] = 1.0;
        let y = run(fx, x);
        assert!((y[4800] - 0.5).abs() < 1e-3);
        assert!(y[2400].abs() < 1e-6);
    }

    #[test]
    fn reverb_leaves_a_tail_and_off_changes_nothing() {
        let mut x = vec![0.0; 9600];
        x[0] = 1.0;
        let fx = Fx {
            reverb_pct: 50.0,
            ..Default::default()
        };
        assert!(run(fx, x.clone())[2000..].iter().any(|v| v.abs() > 1e-3));
        assert_eq!(run(Fx::default(), x.clone()), x);
    }
}
