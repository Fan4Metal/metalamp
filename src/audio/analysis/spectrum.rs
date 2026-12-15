//! The spectrum every visualization reads: a Hann window and a radix-2
//! FFT of `N` points over the samples heard (`Fft::magnitudes`), and the
//! levels of log-spaced bands from them (`levels`): a band's level is the
//! loudest bin in it, in decibels of full scale, tilted up towards the high
//! end (music is pink: without the tilt the right half would lie flat),
//! over `RANGE_DB`.

use crate::audio::dsp::fft::fft;
use std::f32::consts::PI;

/// The window: 2048 frames, 46 ms at 44.1 kHz; bins of 21.5 Hz.
pub const N: usize = 2048;
/// The band edges, in hertz.
pub const F_LO: f32 = 40.0;
pub const F_HI: f32 = 16000.0;
/// The floor of the levels in decibels of full scale, and the level of a
/// full band (music is mastered a few dB under full scale).
const RANGE_DB: f32 = 60.0;
const TOP_DB: f32 = -6.0;
/// Decibels added per octave above `TILT_REF_HZ` (taken away below).
const TILT_DB_PER_OCTAVE: f32 = 3.0;
const TILT_REF_HZ: f32 = 500.0;

/// The window, the twiddles and the buffers of one `N`-point transform.
pub struct Fft {
    window: Vec<f32>,
    /// `(cos, sin)` of `-2π k / N`.
    twiddles: Vec<(f32, f32)>,
    re: Vec<f32>,
    im: Vec<f32>,
}

impl Default for Fft {
    fn default() -> Self {
        Self::new()
    }
}

impl Fft {
    pub fn new() -> Fft {
        let window = (0..N)
            .map(|i| 0.5 - 0.5 * (2.0 * PI * i as f32 / N as f32).cos())
            .collect();
        let twiddles = (0..N / 2)
            .map(|k| {
                let a = -2.0 * PI * k as f32 / N as f32;
                (a.cos(), a.sin())
            })
            .collect();
        Fft {
            window,
            twiddles,
            re: vec![0.0; N],
            im: vec![0.0; N],
        }
    }

    /// The magnitudes of the bins below Nyquist (`N / 2` of them) of the
    /// `N` `samples`, windowed, into `out`.
    pub fn magnitudes(&mut self, samples: &[f32], out: &mut Vec<f32>) {
        debug_assert_eq!(samples.len(), N);
        for ((re, im), (s, w)) in self
            .re
            .iter_mut()
            .zip(&mut self.im)
            .zip(samples.iter().zip(&self.window))
        {
            *re = s * w;
            *im = 0.0;
        }
        fft(&mut self.re, &mut self.im, &self.twiddles);
        out.clear();
        out.extend((0..N / 2).map(|k| (self.re[k] * self.re[k] + self.im[k] * self.im[k]).sqrt()));
    }
}

/// The levels, 0 to 1, of `bands` log-spaced bands from the bins'
/// magnitudes (`Fft::magnitudes`) of a window at `rate`.
pub fn levels(magnitudes: &[f32], rate: u32, bands: usize) -> Vec<f32> {
    if magnitudes.len() < N / 2 || rate == 0 {
        return vec![0.0; bands];
    }
    let bin_hz = rate as f32 / N as f32;
    let f_hi = F_HI.min(rate as f32 / 2.0 * 0.9);
    let ratio = f_hi / F_LO;
    let magnitude = |k: usize| magnitudes[k];
    (0..bands)
        .map(|b| {
            let lo = F_LO * ratio.powf(b as f32 / bands as f32);
            let hi = F_LO * ratio.powf((b + 1) as f32 / bands as f32);
            let (k0, k1) = (lo / bin_hz, hi / bin_hz);
            let mag = if k1 - k0 < 1.0 {
                // Narrower than a bin: between the two bins around its
                // centre, so neighbouring bands do not step.
                let c = (k0 + k1) / 2.0;
                let k = (c as usize).min(N / 2 - 2);
                let t = c - k as f32;
                magnitude(k) * (1.0 - t) + magnitude(k + 1) * t
            } else {
                let first = (k0.ceil() as usize).min(N / 2 - 1);
                let last = (k1.floor() as usize).clamp(first, N / 2 - 1);
                (first..=last).map(magnitude).fold(0.0, f32::max)
            };
            // A Hann window halves a sine's peak; the FFT gives N/2 of
            // it: a full-scale sine is 0 dB.
            let amplitude = mag * 4.0 / N as f32;
            let db = 20.0 * amplitude.max(1e-9).log10();
            let tilt = TILT_DB_PER_OCTAVE * ((lo * hi).sqrt() / TILT_REF_HZ).log2();
            ((db + tilt - TOP_DB + RANGE_DB) / RANGE_DB).clamp(0.0, 1.0)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fft_finds_a_sine() {
        let mut f = Fft::new();
        let bin = 100;
        // A cosine of amplitude A under a Hann window: A·N/4 in its bin.
        let wave: Vec<f32> = (0..N)
            .map(|i| 0.5 * (2.0 * PI * bin as f32 * i as f32 / N as f32).cos())
            .collect();
        let mut mags = Vec::new();
        f.magnitudes(&wave, &mut mags);
        assert_eq!(mags.len(), N / 2);
        let (peak, &m) = mags
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .unwrap();
        assert_eq!(peak, bin);
        assert!((m - 0.5 * N as f32 / 4.0).abs() < 1.0, "{m}");
        assert!(mags[bin + 10] < 0.01 * m);
    }

    #[test]
    fn a_full_scale_sine_fills_its_band_and_silence_none() {
        let mut f = Fft::new();
        let rate = 44100;
        let hz = 1000.0;
        let sine: Vec<f32> = (0..N)
            .map(|i| (2.0 * PI * hz * i as f32 / rate as f32).sin())
            .collect();
        let mut mags = Vec::new();
        f.magnitudes(&sine, &mut mags);
        let levels = levels(&mags, rate, 32);
        let (loudest, &l) = levels
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .unwrap();
        // 1 kHz among 32 bands of 40 Hz to 16 kHz: band 17.
        let ratio: f32 = F_HI / F_LO;
        let expected = ((hz / F_LO).ln() / ratio.ln() * 32.0) as usize;
        assert_eq!(loudest, expected);
        assert!(l > 0.95, "{l}");
        assert!(levels[0] < 0.2 && levels[31] < 0.2, "{levels:?}");
        f.magnitudes(&vec![0.0; N], &mut mags);
        assert!(super::levels(&mags, rate, 32).iter().all(|&l| l == 0.0));
        assert!(super::levels(&[], rate, 4).iter().all(|&l| l == 0.0));
    }
}
