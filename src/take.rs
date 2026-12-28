//! A recorded take: raw audio per mic, as `micmic doctor` records it, played back
//! through the mixer offline (`engine::render`), and written out as WAV.

use std::sync::Arc;

/// Fade at the start and end of the take, so the edges do not click.
const FADE_SECS: f32 = 0.02;

#[derive(Default, Clone)]
pub struct Clip {
    pub mics: Vec<Vec<f32>>,
    /// Device names; settings are looked up by name when the take is played.
    pub names: Vec<String>,
    pub sr: f32,
    /// Each mic's own sample rate before resampling to `sr` (empty when unknown).
    pub rates: Vec<u32>,
}

impl Clip {
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn len(&self) -> usize {
        self.mics.first().map_or(0, Vec::len)
    }
}

/// Plays a clip block by block, once.
pub struct ClipReader {
    clip: Arc<Clip>,
    pos: usize,
    fade: usize,
}

impl ClipReader {
    pub fn new(clip: Arc<Clip>) -> Self {
        let fade = (FADE_SECS * clip.sr) as usize;
        Self { clip, pos: 0, fade }
    }

    pub fn mics(&self) -> usize {
        self.clip.mics.len()
    }

    /// Mic `i`'s next `out.len()` samples: silence past the end, fades at both edges.
    pub fn read(&self, i: usize, out: &mut [f32]) {
        let src = &self.clip.mics[i];
        let len = src.len();
        for (k, o) in out.iter_mut().enumerate() {
            let p = self.pos + k;
            *o = if p < len {
                let edge = p.min(len - 1 - p);
                let g = if edge < self.fade {
                    edge as f32 / self.fade as f32
                } else {
                    1.0
                };
                src[p] * g
            } else {
                0.0
            };
        }
    }

    pub fn advance(&mut self, frames: usize) {
        self.pos += frames;
    }
}

/// 16-bit mono PCM WAV.
pub fn wav(samples: &[f32], sr: u32) -> Vec<u8> {
    let data = (samples.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + data as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&sr.to_le_bytes());
    out.extend_from_slice(&(sr * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data.to_le_bytes());
    for s in samples {
        out.extend_from_slice(&((s.clamp(-1.0, 1.0) * 32767.0).round() as i16).to_le_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reader_fades_edges_and_ends_in_silence() {
        let c = Arc::new(Clip {
            mics: vec![vec![1.0; 250]],
            names: vec!["m".into()],
            sr: 1000.0,
            ..Default::default()
        });
        let mut r = ClipReader::new(c);
        let mut out = vec![0.0; 100];
        r.read(0, &mut out);
        assert_eq!(out[0], 0.0, "starts from silence");
        assert_eq!(out[50], 1.0);
        r.advance(300);
        r.read(0, &mut out);
        assert!(out.iter().all(|v| *v == 0.0));
    }

    #[test]
    fn wav_header_is_valid() {
        let w = wav(&[0.0, 1.0, -1.0], 48000);
        assert_eq!(&w[0..4], b"RIFF");
        assert_eq!(&w[8..16], b"WAVEfmt ");
        assert_eq!(u32::from_le_bytes(w[24..28].try_into().unwrap()), 48000);
        assert_eq!(u32::from_le_bytes(w[40..44].try_into().unwrap()), 6);
        assert_eq!(i16::from_le_bytes([w[46], w[47]]), 32767);
        assert_eq!(w.len(), 50);
    }
}
