//! Noise suppression stage, after the high-pass.
//!
//! - `Rnnoise`: the RNNoise network (via `nnnoiseless`), 480-sample frames, 48 kHz only.
//! - `Spectral`: a light Wiener filter with a per-bin minimum-tracking noise estimate;
//!   good for steady fan or hum noise, works at any rate.
//!
//! Both add one frame of latency (10 ms and about 11 ms). Buffers are allocated in
//! `new`; `process` and `reset` do not allocate.

use super::lin;
use nnnoiseless::DenoiseState;
use rustfft::num_complex::Complex32;
use rustfft::{Fft, FftPlanner};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    #[default]
    Off,
    Rnnoise,
    Spectral,
}

impl Mode {
    /// What runs at `sr`: RNNoise needs 48 kHz.
    fn running(self, sr: f32) -> Running {
        match self {
            Mode::Off => Running::Off,
            Mode::Rnnoise if (sr - 48000.0).abs() < 1.0 => Running::Rnnoise,
            Mode::Rnnoise => Running::SpectralFallback,
            Mode::Spectral => Running::Spectral,
        }
    }

    /// Samples the output lags the input at `sr`.
    pub fn latency(self, sr: f32) -> usize {
        match self.running(sr) {
            Running::Off => 0,
            Running::Rnnoise => RNN_FRAME,
            Running::Spectral | Running::SpectralFallback => SPEC_N,
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct DenoiseCfg {
    pub mode: Mode,
    /// 0–100 %. RNNoise: share of the denoised signal in the mix. Spectral: most
    /// reduction per frequency, up to `MAX_CUT_DB`.
    pub amount: f32,
}

impl Default for DenoiseCfg {
    fn default() -> Self {
        Self {
            mode: Mode::Off,
            amount: 80.0,
        }
    }
}

/// Deepest cut the spectral mode makes at 100 %.
const MAX_CUT_DB: f32 = 24.0;
const RNN_FRAME: usize = nnnoiseless::DenoiseState::FRAME_SIZE;
const SPEC_N: usize = 512;
const SPEC_HOP: usize = SPEC_N / 2;
/// The most any mode lags.
pub const MAX_LATENCY: usize = if SPEC_N > RNN_FRAME { SPEC_N } else { RNN_FRAME };

/// What the stage is doing, for the meters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Running {
    #[default]
    Off,
    Rnnoise,
    Spectral,
    /// RNNoise was asked for but the rate is not 48 kHz; spectral runs instead.
    SpectralFallback,
}

pub struct Denoiser {
    sr: f32,
    rnn: Rnn,
    spec: Spectral,
    last: Running,
}

impl Denoiser {
    pub fn new(sr: f32) -> Self {
        Self {
            sr,
            rnn: Rnn::new(),
            spec: Spectral::new(),
            last: Running::Off,
        }
    }

    pub fn reset(&mut self) {
        self.rnn.reset();
        self.spec.reset();
    }

    /// Denoise `x` in place. Returns what ran.
    pub fn process(&mut self, x: &mut [f32], cfg: &DenoiseCfg) -> Running {
        let amount = (cfg.amount / 100.0).clamp(0.0, 1.0);
        let run = cfg.mode.running(self.sr);
        if run != self.last {
            // Switching changes the latency; start the new path from silence.
            self.reset();
            self.last = run;
        }
        match run {
            Running::Off => {}
            Running::Rnnoise => self.rnn.process(x, amount),
            Running::Spectral | Running::SpectralFallback => self.spec.process(x, lin(-MAX_CUT_DB * amount)),
        }
        run
    }
}

/// Feeds RNNoise whole frames; output lags input by one frame.
struct Rnn {
    state: Box<DenoiseState<'static>>,
    inbuf: [f32; RNN_FRAME],
    /// The previous frame's input, lined up with `outbuf` for the dry share.
    dry: [f32; RNN_FRAME],
    outbuf: [f32; RNN_FRAME],
    scaled: [f32; RNN_FRAME],
    pos: usize,
}

impl Rnn {
    fn new() -> Self {
        Self {
            state: DenoiseState::new(),
            inbuf: [0.0; RNN_FRAME],
            dry: [0.0; RNN_FRAME],
            outbuf: [0.0; RNN_FRAME],
            scaled: [0.0; RNN_FRAME],
            pos: 0,
        }
    }

    fn reset(&mut self) {
        self.inbuf.fill(0.0);
        self.dry.fill(0.0);
        self.outbuf.fill(0.0);
        self.pos = 0;
    }

    fn process(&mut self, x: &mut [f32], wet: f32) {
        for v in x.iter_mut() {
            self.inbuf[self.pos] = *v;
            *v = self.outbuf[self.pos] * wet + self.dry[self.pos] * (1.0 - wet);
            self.pos += 1;
            if self.pos == RNN_FRAME {
                self.pos = 0;
                // RNNoise works on 16-bit-scaled samples.
                for (s, i) in self.scaled.iter_mut().zip(&self.inbuf) {
                    *s = i * 32768.0;
                }
                self.state.process_frame(&mut self.outbuf, &self.scaled);
                for o in self.outbuf.iter_mut() {
                    *o /= 32768.0;
                }
                self.dry = self.inbuf;
            }
        }
    }
}

/// Short-time Wiener filter: 512-point frames, hop 256, sqrt-Hann in and out.
struct Spectral {
    fwd: Arc<dyn Fft<f32>>,
    inv: Arc<dyn Fft<f32>>,
    scratch: Vec<Complex32>,
    win: [f32; SPEC_N],
    /// The last `SPEC_N` input samples.
    hist: [f32; SPEC_N],
    /// Overlap-add accumulator; the first `SPEC_HOP` are ready to play.
    acc: [f32; SPEC_N],
    out: [f32; SPEC_HOP],
    buf: Vec<Complex32>,
    /// Per-bin smoothed power, noise estimate, previous clean-power estimate.
    pow: [f32; SPEC_N / 2 + 1],
    noise: [f32; SPEC_N / 2 + 1],
    prev_clean: [f32; SPEC_N / 2 + 1],
    pos: usize,
    frames: usize,
}

impl Spectral {
    /// Noise estimate rises about 3 dB a second when the signal stays above it.
    const RISE: f32 = 1.0 + 0.7 / (48000.0 / SPEC_HOP as f32);
    /// Decision-directed smoothing (higher: less "musical noise", more smearing).
    const DD: f32 = 0.96;
    const BIAS: f32 = 2.0;

    fn new() -> Self {
        let mut p = FftPlanner::new();
        let fwd = p.plan_fft_forward(SPEC_N);
        let inv = p.plan_fft_inverse(SPEC_N);
        let scratch_len = fwd.get_inplace_scratch_len().max(inv.get_inplace_scratch_len());
        let mut win = [0.0; SPEC_N];
        for (i, w) in win.iter_mut().enumerate() {
            // Periodic Hann, square-rooted: in and out together sum to one at 50 % overlap.
            let h = 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / SPEC_N as f32).cos();
            *w = h.sqrt();
        }
        Self {
            fwd,
            inv,
            scratch: vec![Complex32::default(); scratch_len],
            win,
            hist: [0.0; SPEC_N],
            acc: [0.0; SPEC_N],
            out: [0.0; SPEC_HOP],
            buf: vec![Complex32::default(); SPEC_N],
            pow: [0.0; SPEC_N / 2 + 1],
            noise: [0.0; SPEC_N / 2 + 1],
            prev_clean: [0.0; SPEC_N / 2 + 1],
            pos: 0,
            frames: 0,
        }
    }

    fn reset(&mut self) {
        self.hist.fill(0.0);
        self.acc.fill(0.0);
        self.out.fill(0.0);
        self.pow.fill(0.0);
        self.noise.fill(0.0);
        self.prev_clean.fill(0.0);
        self.pos = 0;
        self.frames = 0;
    }

    fn process(&mut self, x: &mut [f32], floor: f32) {
        for v in x.iter_mut() {
            self.hist[SPEC_N - SPEC_HOP + self.pos] = *v;
            *v = self.out[self.pos];
            self.pos += 1;
            if self.pos == SPEC_HOP {
                self.pos = 0;
                self.frame(floor);
                self.hist.copy_within(SPEC_HOP.., 0);
            }
        }
    }

    fn frame(&mut self, floor: f32) {
        for ((b, h), w) in self.buf.iter_mut().zip(&self.hist).zip(&self.win) {
            *b = Complex32::new(h * w, 0.0);
        }
        self.fwd.process_with_scratch(&mut self.buf, &mut self.scratch);
        self.frames += 1;
        for k in 0..=SPEC_N / 2 {
            let p = self.buf[k].norm_sqr();
            self.pow[k] = if self.frames == 1 {
                p
            } else {
                0.6 * self.pow[k] + 0.4 * p
            };
            let s = self.pow[k];
            // Minimum tracking: follow drops at once, creep up slowly.
            self.noise[k] = if self.frames == 1 || s < self.noise[k] {
                s
            } else {
                self.noise[k] * Self::RISE
            };
            // The minimum of a fluctuating power sits below its mean: scale it up.
            let n = (Self::BIAS * self.noise[k]).max(1e-12);
            let post = p / n;
            let prio = Self::DD * self.prev_clean[k] / n + (1.0 - Self::DD) * (post - 1.0).max(0.0);
            let g = (prio / (1.0 + prio)).max(floor);
            self.prev_clean[k] = g * g * p;
            self.buf[k] *= g;
            if k > 0 && k < SPEC_N / 2 {
                self.buf[SPEC_N - k] = self.buf[k].conj();
            }
        }
        self.inv.process_with_scratch(&mut self.buf, &mut self.scratch);
        let scale = 1.0 / SPEC_N as f32;
        for ((a, b), w) in self.acc.iter_mut().zip(&self.buf).zip(&self.win) {
            *a += b.re * scale * w;
        }
        self.out.copy_from_slice(&self.acc[..SPEC_HOP]);
        self.acc.copy_within(SPEC_HOP.., 0);
        self.acc[SPEC_N - SPEC_HOP..].fill(0.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsp::rms_db;

    fn noise(n: usize, amp: f32, seed: &mut u32) -> Vec<f32> {
        (0..n)
            .map(|_| {
                *seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                amp * ((*seed >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0)
            })
            .collect()
    }

    /// Low-passed noise, closer to a fan or room hum than white noise.
    fn fan(n: usize, amp: f32, seed: &mut u32) -> Vec<f32> {
        let mut lp = 0.0;
        noise(n, 1.0, seed)
            .into_iter()
            .map(|w| {
                lp += 0.05 * (w - lp);
                amp * 4.0 * lp
            })
            .collect()
    }

    fn tone(n: usize, f: f32, amp: f32, sr: f32) -> Vec<f32> {
        (0..n)
            .map(|i| amp * (std::f32::consts::TAU * f * i as f32 / sr).sin())
            .collect()
    }

    fn run(d: &mut Denoiser, x: &[f32], cfg: &DenoiseCfg) -> Vec<f32> {
        let mut out = Vec::new();
        for c in x.chunks(441) {
            let mut b = c.to_vec();
            d.process(&mut b, cfg);
            out.extend_from_slice(&b);
        }
        out
    }

    #[test]
    fn off_passes_through() {
        let mut d = Denoiser::new(48000.0);
        let x = tone(4800, 300.0, 0.3, 48000.0);
        assert_eq!(run(&mut d, &x, &DenoiseCfg::default()), x);
    }

    #[test]
    fn spectral_with_no_reduction_is_transparent_after_its_latency() {
        let mut d = Denoiser::new(44100.0);
        let x = tone(44100, 440.0, 0.3, 44100.0);
        let cfg = DenoiseCfg {
            mode: Mode::Spectral,
            amount: 0.0,
        };
        let y = run(&mut d, &x, &cfg);
        // Output lags by one window.
        let err: f32 = x[..x.len() - SPEC_N]
            .iter()
            .zip(&y[SPEC_N..])
            .skip(SPEC_N)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f32::max);
        assert!(err < 1e-3, "max error {err}");
    }

    #[test]
    fn spectral_cuts_steady_noise_and_keeps_a_tone() {
        let sr = 48000.0;
        let mut seed = 1;
        let n = noise(sr as usize * 3, 0.01, &mut seed);
        let mut d = Denoiser::new(sr);
        let cfg = DenoiseCfg {
            mode: Mode::Spectral,
            amount: 100.0,
        };
        let y = run(&mut d, &n, &cfg);
        let cut = rms_db(&n[48000..]) - rms_db(&y[48000..]);
        assert!(cut > 12.0, "noise only cut by {cut:.1} dB");

        // A tone that starts after a second of noise keeps its level.
        let mut t = tone(n.len(), 1000.0, 0.2, sr);
        t[..48000].fill(0.0);
        let mix: Vec<f32> = t.iter().zip(&n).map(|(a, b)| a + b).collect();
        let mut d = Denoiser::new(sr);
        let y = run(&mut d, &mix, &cfg);
        let kept = rms_db(&y[96000..]) - rms_db(&t[96000..]);
        assert!(kept.abs() < 1.0, "tone changed by {kept:.1} dB");
    }

    #[test]
    fn rnnoise_cuts_noise_at_48k_and_falls_back_elsewhere() {
        let mut seed = 7;
        let n = fan(48000 * 2, 0.02, &mut seed);
        let mut d = Denoiser::new(48000.0);
        let cfg = DenoiseCfg {
            mode: Mode::Rnnoise,
            amount: 100.0,
        };
        let y = run(&mut d, &n, &cfg);
        let cut = rms_db(&n[24000..]) - rms_db(&y[24000..]);
        assert!(cut > 20.0, "RNNoise only cut {cut:.1} dB");
        let mut d = Denoiser::new(44100.0);
        let mut b = vec![0.0; 441];
        assert_eq!(d.process(&mut b, &cfg), Running::SpectralFallback);
    }
}
