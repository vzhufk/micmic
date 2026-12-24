//! Chooses which mic to use: the one with the best speech-to-noise ratio,
//! with hysteresis so it does not flip back and forth.

pub struct Picker {
    scores: Vec<f32>,
    active: usize,
    candidate: usize,
    held: f32,
}

impl Picker {
    /// Score must lead by this many dB ...
    const MARGIN_DB: f32 = 4.0;
    /// ... for this many seconds before switching.
    const HOLD_SECS: f32 = 0.3;

    pub fn new(n: usize) -> Self {
        Self {
            scores: vec![0.0; n],
            active: 0,
            candidate: 0,
            held: 0.0,
        }
    }

    #[cfg(test)]
    pub fn active(&self) -> usize {
        self.active
    }

    /// `snr_db[i]` is mic i's block level minus its noise floor; only mics with `allowed[i]` can be
    /// picked, and leaving the active one out switches at once. `dt` is the block length in seconds.
    pub fn update(&mut self, snr_db: &[f32], allowed: &[bool], dt: f32) -> usize {
        let a = 1.0 - (1.0f32 - 0.1).powf(dt / 0.01);
        for ((s, v), ok) in self.scores.iter_mut().zip(snr_db).zip(allowed) {
            *s = if *ok { *s + (v.max(0.0) - *s) * a } else { -1.0 };
        }
        let best = self
            .scores
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .map(|(i, _)| i)
            .unwrap_or(0);
        if !allowed.get(self.active).copied().unwrap_or(true) && allowed.get(best) == Some(&true) {
            self.active = best;
            self.held = 0.0;
            return best;
        }
        if best != self.active && self.scores[best] - self.scores[self.active] > Self::MARGIN_DB {
            if self.candidate == best {
                self.held += dt;
            } else {
                self.candidate = best;
                self.held = dt;
            }
            if self.held >= Self::HOLD_SECS {
                self.active = best;
                self.held = 0.0;
            }
        } else {
            self.held = 0.0;
        }
        self.active
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_the_clearest_mic() {
        let mut p = Picker::new(3);
        for _ in 0..300 {
            p.update(&[5.0, 8.0, 30.0], &[true; 3], 0.01);
        }
        assert_eq!(p.active(), 2);
    }

    #[test]
    fn short_blips_do_not_switch() {
        let mut p = Picker::new(2);
        for _ in 0..100 {
            p.update(&[20.0, 5.0], &[true; 2], 0.01);
        }
        for _ in 0..8 {
            p.update(&[5.0, 40.0], &[true; 2], 0.01);
        }
        for _ in 0..100 {
            p.update(&[20.0, 5.0], &[true; 2], 0.01);
        }
        assert_eq!(p.active(), 0);
    }

    #[test]
    fn mics_left_out_are_never_picked() {
        let mut p = Picker::new(3);
        for _ in 0..300 {
            p.update(&[5.0, 20.0, 30.0], &[true, true, false], 0.01);
        }
        assert_eq!(p.active(), 1);
        // Leaving out the active mic switches at once, without the hold.
        p.update(&[5.0, 20.0, 30.0], &[true, false, false], 0.01);
        assert_eq!(p.active(), 0);
        // Back in, the clearest mic wins again after the hold.
        for _ in 0..300 {
            p.update(&[5.0, 20.0, 30.0], &[true; 3], 0.01);
        }
        assert_eq!(p.active(), 2);
    }

    #[test]
    fn small_differences_do_not_switch() {
        let mut p = Picker::new(2);
        for _ in 0..500 {
            p.update(&[20.0, 22.0], &[true; 2], 0.01);
        }
        assert_eq!(p.active(), 0);
    }
}
