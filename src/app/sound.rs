//! The sound editor (F4): one layer's settings and the spectrum.

use super::*;
use crate::dsp::Settings;
use crate::dsp::biquad::Kind;
use crate::dsp::fft::power_spectrum;

/// The centres of the eight bands on the Sound screen.
pub const BAND_HZ: [f32; 8] = [80.0, 160.0, 315.0, 630.0, 1200.0, 2400.0, 4200.0, 8000.0];
pub const SPECTRUM_BANDS: usize = 24;
const FFT: usize = 2048;

/// 24 log-spaced bands from 50 Hz to 16 kHz, 0 (-90 dB) to 1 (-10 dB).
pub(super) fn bands(x: &[f32], sr: f32) -> Vec<f32> {
    let mut out = vec![0.0; SPECTRUM_BANDS];
    if x.len() < FFT {
        return out;
    }
    let mut sum = vec![0.0f32; FFT / 2 + 1];
    let mut n = 0;
    let (mut re, mut im, mut power) = (Vec::new(), Vec::new(), Vec::new());
    for frame in x.as_chunks::<FFT>().0 {
        power_spectrum(frame, &mut re, &mut im, &mut power);
        for (s, p) in sum.iter_mut().zip(&power) {
            *s += p;
        }
        n += 1;
    }
    let ratio = (16_000.0f32 / 50.0).powf(1.0 / SPECTRUM_BANDS as f32);
    for (k, v) in out.iter_mut().enumerate() {
        let lo = 50.0 * ratio.powi(k as i32);
        let a = ((lo * FFT as f32 / sr) as usize).min(sum.len() - 1);
        let b = ((lo * ratio * FFT as f32 / sr) as usize).clamp(a + 1, sum.len());
        let power = sum[a..b].iter().sum::<f32>() / n as f32;
        let db = 10.0 * (power + 1e-12).log10();
        *v = ((db + 90.0) / 80.0).clamp(0.0, 1.0);
    }
    out
}

/// Long-term shape of clear speech per band, on the same 0..1 scale as `bands`.
const CLEAR: [f32; SPECTRUM_BANDS] = [
    0.16, 0.25, 0.35, 0.43, 0.49, 0.53, 0.52, 0.51, 0.52, 0.54, 0.53, 0.49, 0.46, 0.44, 0.43, 0.44, 0.46,
    0.47, 0.45, 0.40, 0.35, 0.28, 0.22, 0.17,
];

/// `CLEAR` moved to the loudness of what was heard, so the two shapes compare.
fn target(heard: &[f32]) -> Vec<f32> {
    let mean = |x: &[f32]| x.iter().sum::<f32>() / x.len() as f32;
    let shift = if heard.len() == SPECTRUM_BANDS {
        mean(heard) - mean(&CLEAR)
    } else {
        0.0
    };
    CLEAR.iter().map(|v| (v + shift).clamp(0.0, 1.0)).collect()
}

fn sound(mut s: Settings, ghost: &[f32]) -> Sound {
    for (b, hz) in s.eq.iter_mut().zip(BAND_HZ) {
        if !b.on && b.gain_db == 0.0 {
            (b.kind, b.freq_hz, b.q) = (Kind::Peak, hz, 1.0);
        }
    }
    let bands =
        s.eq.iter()
            .map(|b| EqPoint {
                hz: b.freq_hz,
                db: if b.on { b.gain_db } else { 0.0 },
            })
            .collect();
    let ghost = target(ghost);
    Sound {
        settings: s,
        bands,
        ghost,
    }
}

/// The settings and profile id of `layer` ("mix" or a mic's name) in the draft.
fn read(i: &Inner, layer: &str) -> (Settings, String) {
    if layer == "mix" {
        return (i.draft.settings, i.draft.profile.clone());
    }
    i.draft
        .mics
        .iter()
        .find(|m| m.name == layer)
        .map(|m| (m.settings, m.profile.clone()))
        .unwrap_or_default()
}

impl App {
    pub fn sound_get(&self, layer: &str) -> Result<Sound> {
        let i = self.lock();
        Ok(sound(read(&i, layer).0, &i.ghost))
    }

    /// Put `settings` on the layer of the draft and switch its processing on.
    fn put(&self, layer: &str, settings: Settings) -> Result<Sound> {
        let mut i = self.lock();
        let s = settings.clamped();
        if layer == "mix" {
            (i.draft.settings, i.draft.voice) = (s, true);
        } else {
            let k = App::know(&mut i, layer)?;
            (i.draft.mics[k].settings, i.draft.mics[k].voice) = (s, true);
        }
        i.draft.bypass = false;
        self.sync_monitor(&mut i);
        Ok(sound(s, &i.ghost))
    }

    pub fn sound_set(&self, layer: &str, settings: Settings) -> Result<Sound> {
        self.put(layer, settings)
    }

    /// Back to the layer's profile, or to the defaults without one.
    pub fn sound_reset(&self, layer: &str) -> Result<Sound> {
        let profile = read(&self.lock(), layer).1;
        let voice = self.store.load(&profile).map(|p| p.voice).unwrap_or_default();
        self.put(layer, voice)
    }

    /// The mic in use now.
    pub fn spectrum(&self) -> Result<Vec<f32>> {
        let mut i = self.lock();
        let present = self.devices(&mut i).inputs;
        let levels = self.levels(&mut i, &present);
        let fixed = (!i.draft.auto && !i.draft.blend)
            .then(|| i.draft.mics.get(i.draft.fixed).map(|m| m.name.clone()))
            .flatten();
        let mic = fixed.or_else(|| {
            levels
                .iter()
                .max_by(|a, b| a.rms_db.total_cmp(&b.rms_db))
                .map(|l| l.name.clone())
        });
        let recent = match (&i.meter, mic) {
            (Some((_, _, m)), Some(mic)) => m.recent(&mic),
            _ => Vec::new(),
        };
        let now = bands(&recent, crate::ports::METER_SR as f32);
        if now.iter().any(|v| *v > 0.0) {
            if i.ghost.len() != now.len() {
                i.ghost = now.clone();
            }
            for (g, v) in i.ghost.iter_mut().zip(&now) {
                *g += (v - *g) * 0.02;
            }
        }
        Ok(now)
    }
}
