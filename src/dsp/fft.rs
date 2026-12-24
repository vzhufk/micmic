//! Small in-place radix-2 FFT. Only for analysis off the audio thread, so it
//! favours being short over being fast.

/// In-place complex FFT. `re.len()` must be a power of two and equal `im.len()`.
pub fn fft(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    assert!(n.is_power_of_two() && im.len() == n);
    // Bit-reversal permutation.
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let ang = -2.0 * std::f64::consts::PI / len as f64;
        let (wr, wi) = (ang.cos(), ang.sin());
        for start in (0..n).step_by(len) {
            let (mut cr, mut ci) = (1.0f64, 0.0f64);
            for k in 0..len / 2 {
                let (a, b) = (start + k, start + k + len / 2);
                let tr = re[b] as f64 * cr - im[b] as f64 * ci;
                let ti = re[b] as f64 * ci + im[b] as f64 * cr;
                re[b] = (re[a] as f64 - tr) as f32;
                im[b] = (im[a] as f64 - ti) as f32;
                re[a] = (re[a] as f64 + tr) as f32;
                im[a] = (im[a] as f64 + ti) as f32;
                (cr, ci) = (cr * wr - ci * wi, cr * wi + ci * wr);
            }
        }
        len <<= 1;
    }
}

/// Power per bin (0..n/2) of a Hann-windowed real frame, scaled so that summing the
/// bins of a band gives that band's mean power (a full-scale sine sums to 0.5).
pub fn power_spectrum(frame: &[f32], re: &mut Vec<f32>, im: &mut Vec<f32>, out: &mut Vec<f32>) {
    let n = frame.len();
    re.clear();
    im.clear();
    let mut wsum = 0.0f32;
    for (i, &v) in frame.iter().enumerate() {
        let w = 0.5 - 0.5 * (2.0 * std::f32::consts::PI * i as f32 / n as f32).cos();
        wsum += w * w;
        re.push(v * w);
        im.push(0.0);
    }
    fft(re, im);
    out.clear();
    let scale = 2.0 / (n as f32 * wsum);
    for k in 0..=n / 2 {
        out.push((re[k] * re[k] + im[k] * im[k]) * scale);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_a_direct_dft() {
        let n = 64;
        let x: Vec<f32> = (0..n).map(|i| ((i * 7 % 13) as f32 - 6.0) / 6.0).collect();
        let (mut re, mut im) = (x.clone(), vec![0.0; n]);
        fft(&mut re, &mut im);
        for k in [0, 1, 5, 31, 32] {
            let (mut r, mut i) = (0.0f64, 0.0f64);
            for (t, &v) in x.iter().enumerate() {
                let a = -2.0 * std::f64::consts::PI * (k * t) as f64 / n as f64;
                r += v as f64 * a.cos();
                i += v as f64 * a.sin();
            }
            assert!(
                (re[k] as f64 - r).abs() < 1e-3 && (im[k] as f64 - i).abs() < 1e-3,
                "bin {k}"
            );
        }
    }

    #[test]
    fn a_full_scale_sine_has_half_power() {
        let n = 4096;
        let sr = 48000.0;
        let x: Vec<f32> = (0..n)
            .map(|i| (2.0 * std::f32::consts::PI * 1000.0 * i as f32 / sr).sin())
            .collect();
        let (mut re, mut im, mut p) = (Vec::new(), Vec::new(), Vec::new());
        power_spectrum(&x, &mut re, &mut im, &mut p);
        let total: f32 = p.iter().sum();
        assert!((total - 0.5).abs() < 0.02, "{total}");
    }
}
