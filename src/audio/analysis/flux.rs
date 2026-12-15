//! Attacks found by spectral flux (SuperFlux: Böck and Widmer, "Maximum
//! filter vibrato suppression for onset detection", DAFx 2013), on steps
//! of `FINE_S`.
//!
//! A step's bins (`spectrum::Fft::magnitudes`) are gathered into bands of
//! `BANDS_PER_OCTAVE` from `F_LOW` (`Bank`), each band's mean magnitude
//! compressed as `log10(1 + GAMMA * amplitude)`. `GAMMA` is low, so the
//! compression is mild: SuperFlux's strong one (each band by the ratio of
//! its levels) made a snare's quiet burst of noise in an empty bass as
//! great a rise as a kick (`bench`: the kicks' F-measure 0.78 at 1000,
//! 0.88 at 10); the gain is left to `Picker`. The flux of a band is how far it rose
//! over the loudest of it and its neighbours `LAG_S` before (the maximum
//! across neighbours keeps a vibrato or a glide from counting as attacks),
//! only rises counted, averaged over the bands of each of the `GROUPS`
//! (`Flux`).
//!
//! `Picker` finds the attacks in such a function (`Tuning`): a step whose
//! value is the greatest of the last `pre_max_s` and of the `CONFIRM` steps
//! after it (so an attack is told `CONFIRM` steps late), over the mean of
//! the last `pre_avg_s` by `delta` of the recent peaks and reaching
//! `least_share` of them (`env`, the gain control: the greatest value
//! lately, falling by `env_release_s`), `gap_s` after the attack before.
//! Its strength (0.4 to 1) is its share of `env`. Nothing is absolute but
//! `env_least`, under which the function stays quiet.

use std::collections::VecDeque;

use super::spectrum::N;

/// A step, in seconds.
pub const FINE_S: f32 = 0.005;
/// How far back a band's level is compared, in seconds (the window of `N`
/// frames moves on slowly: a step back it has hardly changed).
pub(super) const LAG_S: f32 = 0.03;
/// The bands: so many an octave from `F_LOW` up to `F_HIGH` (or near
/// Nyquist), each at least a bin wide.
const BANDS_PER_OCTAVE: f32 = 12.0;
const F_LOW: f32 = 30.0;
const F_HIGH: f32 = 16_000.0;
/// The compression: an amplitude of `1 / GAMMA` (-20 dB) adds log10(2);
/// quieter, a band is nearly linear.
pub(super) const GAMMA: f32 = 10.0;
/// The groups' upper edges, in hertz: the bass (a kick's body), the low
/// middle (a kick's and a bass's upper part), the middle and the treble.
pub const GROUPS: usize = 4;
const GROUP_EDGES: [f32; GROUPS - 1] = [120.0, 300.0, 2500.0];

/// The bins of each band, and its group, for a sample rate.
struct Bank {
    rate: u32,
    /// The first and the last bin of each band.
    bands: Vec<(usize, usize)>,
    group: Vec<usize>,
    counts: [usize; GROUPS],
}

impl Bank {
    fn new(rate: u32) -> Bank {
        let bin_hz = rate as f32 / N as f32;
        let top = F_HIGH.min(rate as f32 * 0.45);
        let (mut bands, mut group) = (Vec::new(), Vec::new());
        let mut counts = [0; GROUPS];
        let mut lo = F_LOW;
        let mut first = (lo / bin_hz).ceil().max(1.0) as usize;
        while lo < top {
            let hi = (lo * 2f32.powf(1.0 / BANDS_PER_OCTAVE)).min(top);
            let last = (hi / bin_hz).floor() as usize;
            if last >= first && last < N / 2 {
                let centre = (first + last) as f32 / 2.0 * bin_hz;
                let g = GROUP_EDGES.iter().take_while(|&&e| centre >= e).count();
                bands.push((first, last));
                group.push(g);
                counts[g] += 1;
                first = last + 1;
            }
            lo = hi;
        }
        Bank { rate, bands, group, counts }
    }
}

/// The spectral flux of each group, step by step.
pub struct Flux {
    /// The compression (`GAMMA`) and the lag (`LAG_S`).
    gamma: f32,
    lag_s: f32,
    bank: Option<Bank>,
    /// The compressed bands of the last steps, the newest last.
    past: VecDeque<Vec<f32>>,
    /// Each band's flux at the last step.
    bands: Vec<f32>,
}

impl Default for Flux {
    fn default() -> Self {
        Flux::new(GAMMA, LAG_S)
    }
}

impl Flux {
    pub fn new(gamma: f32, lag_s: f32) -> Flux {
        Flux { gamma, lag_s, bank: None, past: VecDeque::new(), bands: Vec::new() }
    }

    /// Each band's flux at the last step (none before the first).
    pub fn bands(&self) -> &[f32] {
        &self.bands
    }

    /// The bands' centres in hertz, and the rate they are for (none before
    /// the first step).
    fn centres(&self) -> Option<(u32, Vec<f32>)> {
        let bank = self.bank.as_ref()?;
        let bin_hz = bank.rate as f32 / N as f32;
        Some((bank.rate, bank.bands.iter().map(|&(a, b)| (a + b) as f32 / 2.0 * bin_hz).collect()))
    }

    /// The flux of each group at a step of `hop` frames at `rate` whose
    /// bins are `magnitudes` (0 until the steps `LAG_S` back are known).
    pub fn feed(&mut self, magnitudes: &[f32], rate: u32, hop: usize) -> [f32; GROUPS] {
        if self.bank.as_ref().is_none_or(|b| b.rate != rate) {
            self.bank = Some(Bank::new(rate));
            self.past.clear();
        }
        let bank = self.bank.as_ref().expect("made above");
        let lag = ((self.lag_s * rate as f32 / hop as f32).round() as usize).max(1);
        // A full-scale sine: amplitude 1 (`spectrum::levels`).
        let scale = self.gamma * 4.0 / N as f32;
        let now: Vec<f32> = bank
            .bands
            .iter()
            .map(|&(a, b)| {
                let mean = magnitudes[a..=b].iter().sum::<f32>() / (b - a + 1) as f32;
                (1.0 + scale * mean).log10()
            })
            .collect();
        let mut flux = [0.0; GROUPS];
        self.bands.clear();
        self.bands.resize(now.len(), 0.0);
        if self.past.len() >= lag {
            let then = &self.past[self.past.len() - lag];
            let n = then.len();
            for (k, &level) in now.iter().enumerate() {
                let near = then[k.saturating_sub(1)..(k + 2).min(n)].iter().copied().fold(0.0, f32::max);
                let rise = (level - near).max(0.0);
                self.bands[k] = rise;
                flux[bank.group[k]] += rise;
            }
            for (f, &count) in flux.iter_mut().zip(&bank.counts) {
                *f /= count.max(1) as f32;
            }
        }
        self.past.push_back(now);
        while self.past.len() > lag {
            self.past.pop_front();
        }
        flux
    }
}

/// The steps an attack is confirmed after (it must stay the greatest).
pub const CONFIRM: usize = 2;

/// How `Picker` tells an attack.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tuning {
    /// The time an attack must be the greatest value of, before it.
    pub pre_max_s: f32,
    /// The time of the mean an attack must rise over.
    pub pre_avg_s: f32,
    /// How far over the mean, as a share of the recent peaks (`env`).
    pub delta: f32,
    /// The least share of the recent peaks an attack reaches.
    pub least_share: f32,
    /// The recent peaks fall to 1/e in this time.
    pub env_release_s: f32,
    /// The least the recent peaks count as: a function under it stays
    /// quiet (silence, dither, a fade's tail).
    pub env_least: f32,
    /// The least time between two attacks.
    pub gap_s: f32,
    /// The function is averaged over this time first.
    pub smooth_s: f32,
    /// Nothing is told before the function has been seen so long (the
    /// recent peaks learnt).
    pub warm_s: f32,
    /// The share of `env` a weakest attack has, which is strength 0.4, and
    /// a strongest, which is 1.
    pub weak: f32,
    pub strong: f32,
}

impl Tuning {
    /// For the notes starting in a band (`Starts`).
    pub fn notes() -> Tuning {
        Tuning { gap_s: 0.12, ..Tuning::default() }
    }
}

impl Default for Tuning {
    fn default() -> Self {
        Tuning {
            pre_max_s: 0.03,
            pre_avg_s: 0.1,
            delta: 0.18,
            least_share: 0.45,
            env_release_s: 3.0,
            env_least: 0.01,
            gap_s: 0.07,
            smooth_s: 0.02,
            warm_s: 0.3,
            weak: 0.3,
            strong: 0.9,
        }
    }
}

/// Attacks in a function of steps (a group's flux).
#[derive(Default)]
pub struct Picker {
    tuning: Tuning,
    /// The last values, the newest last.
    values: VecDeque<f32>,
    /// The last values fed, for the average (`smooth_s`).
    raw: VecDeque<f32>,
    env: f32,
    /// Steps since the last attack (`None`: none yet).
    since: Option<usize>,
    /// Steps seen.
    seen: usize,
}

impl Picker {
    pub fn new(tuning: Tuning) -> Picker {
        Picker { tuning, ..Picker::default() }
    }

    /// The attack confirmed with this step's `value`, `step_s` seconds a
    /// step: its strength (0.4 to 1); it was `CONFIRM` steps ago.
    pub fn feed(&mut self, value: f32, step_s: f32) -> Option<f32> {
        let t = self.tuning;
        let pre_max = (t.pre_max_s / step_s).round() as usize;
        let pre_avg = ((t.pre_avg_s / step_s).round() as usize).max(1);
        let kept = pre_avg.max(pre_max) + CONFIRM + 1;
        let smooth = ((t.smooth_s / step_s).round() as usize).max(1);
        self.raw.push_back(value);
        while self.raw.len() > smooth {
            self.raw.pop_front();
        }
        let value = self.raw.iter().sum::<f32>() / self.raw.len() as f32;
        self.values.push_back(value);
        while self.values.len() > kept {
            self.values.pop_front();
        }
        self.env = value.max(self.env * (-step_s / t.env_release_s).exp()).max(t.env_least);
        self.since = self.since.map(|s| s + 1);
        self.seen += 1;
        if self.values.len() < kept || (self.seen as f32) < t.warm_s / step_s {
            return None;
        }
        let n = self.values.len();
        let c = n - 1 - CONFIRM;
        let v = self.values[c];
        // Over those before it, at least those after (a flat top is told
        // at its first step).
        let greatest = (c - pre_max..n).all(|i| match i.cmp(&c) {
            std::cmp::Ordering::Less => self.values[i] < v,
            std::cmp::Ordering::Equal => true,
            std::cmp::Ordering::Greater => self.values[i] <= v,
        });
        let mean = (c - pre_avg..c).map(|i| self.values[i]).sum::<f32>() / pre_avg as f32;
        let gap = (t.gap_s / step_s).round() as usize;
        let apart = self.since.is_none_or(|s| s >= gap + CONFIRM);
        if greatest && apart && v >= mean + t.delta * self.env && v >= t.least_share * self.env {
            self.since = Some(CONFIRM);
            let share = v / self.env;
            Some(0.4 + 0.6 * ((share - t.weak) / (t.strong - t.weak)).clamp(0.0, 1.0))
        } else {
            None
        }
    }
}

/// The function the beat is found in: the bass and half the low middle (a
/// stroke heard over a held bass note), as `onset::Beat` weighed them.
pub fn beat_function(flux: &[f32; GROUPS]) -> f32 {
    flux[0] + 0.5 * flux[1]
}

/// The notes starting in a scene's bands (the harp's strings, the
/// ripples', the fireworks' groups): the flux of the bank's bands whose
/// centres lie in each of `spectrum::levels`' `bands` gathered into
/// `groups` (as `super::grouped` gathers the levels), averaged, and a
/// `Picker` on each; a group narrower than the bank's bands there (the low
/// strings, a bin wide at 23 Hz) takes the nearest.
pub struct Starts {
    bands: usize,
    groups: usize,
    /// The rate the members are for, and each group's bands of the bank.
    rate: u32,
    members: Vec<Vec<usize>>,
    pickers: Vec<Picker>,
}

impl Starts {
    pub fn new(bands: usize, groups: usize) -> Starts {
        Starts { bands, groups, rate: 0, members: Vec::new(), pickers: Vec::new() }
    }

    /// The strength (0.4 to 1) of a note starting in each group at the
    /// flux's last step of `step_s` seconds, 0 where none does; told
    /// `CONFIRM` steps late, as the beat.
    pub fn feed(&mut self, flux: &Flux, step_s: f32) -> Vec<f32> {
        let Some((rate, centres)) = flux.centres() else {
            return vec![0.0; self.groups];
        };
        if rate != self.rate {
            self.rate = rate;
            self.members = members(&centres, rate, self.bands, self.groups);
            self.pickers = (0..self.groups).map(|_| Picker::new(Tuning::notes())).collect();
        }
        let bands = flux.bands();
        self.members
            .iter()
            .zip(&mut self.pickers)
            .map(|(m, p)| {
                let value = m.iter().map(|&k| bands.get(k).copied().unwrap_or(0.0)).sum::<f32>() / m.len().max(1) as f32;
                p.feed(value, step_s).unwrap_or(0.0)
            })
            .collect()
    }
}

/// The bank's bands (by their `centres`) of each of `groups` of the
/// spectrum's `bands` at `rate`.
fn members(centres: &[f32], rate: u32, bands: usize, groups: usize) -> Vec<Vec<usize>> {
    use super::spectrum::{F_HI, F_LO};
    let ratio = F_HI.min(rate as f32 / 2.0 * 0.9) / F_LO;
    let edge = |b: usize| F_LO * ratio.powf(b as f32 / bands as f32);
    (0..groups)
        .map(|g| {
            let range = super::group_bands(g, bands, groups);
            let (lo, hi) = (edge(range.start), edge(range.end));
            // The lowest group takes the bank's bands under the spectrum's.
            let lo = if g == 0 { 0.0 } else { lo };
            let inside: Vec<usize> = (0..centres.len()).filter(|&k| centres[k] >= lo && centres[k] < hi).collect();
            if !inside.is_empty() || centres.is_empty() {
                return inside;
            }
            let mid = (lo.max(F_LO) * hi).sqrt();
            let nearest = (0..centres.len())
                .min_by(|&a, &b| (centres[a] / mid).ln().abs().total_cmp(&(centres[b] / mid).ln().abs()))
                .expect("not empty");
            vec![nearest]
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::analysis::spectrum::Fft;

    #[test]
    fn the_bank_covers_the_range_in_bins() {
        for rate in [8000, 44_100, 48_000, 192_000] {
            let bank = Bank::new(rate);
            assert!(bank.bands.windows(2).all(|w| w[1].0 == w[0].1 + 1), "{rate}");
            assert!(bank.bands.iter().all(|&(a, b)| a <= b && b < N / 2));
            assert_eq!(bank.counts.iter().sum::<usize>(), bank.bands.len());
            assert!(bank.counts[0] > 0 || rate == 192_000, "{rate}: {:?}", bank.counts);
        }
        // 12 an octave where bins are fine enough.
        let bank = Bank::new(48_000);
        assert!(bank.bands.len() > 70, "{}", bank.bands.len());
    }

    /// A tone that starts gives flux in its group, then none while it
    /// holds; a vibrato a band wide gives little.
    #[test]
    fn a_tone_starting_gives_flux_while_one_held_does_not() {
        let rate = 48_000;
        let hop = 240;
        let tone = |f: f32, i: usize| (std::f32::consts::TAU * f * i as f32 / rate as f32).sin() * 0.5;
        let start = 4800;
        let sound: Vec<f32> = (0..24_000).map(|i| if i >= start { tone(80.0, i) } else { 0.0 }).collect();
        let (mut fft, mut mags, mut flux) = (Fft::new(), Vec::new(), Flux::default());
        let mut bass = Vec::new();
        for end in (N..sound.len()).step_by(hop) {
            fft.magnitudes(&sound[end - N..end], &mut mags);
            bass.push((end, flux.feed(&mags, rate, hop)));
        }
        let rising: f32 = bass.iter().filter(|(e, _)| *e > start && *e < start + N).map(|(_, f)| f[0]).sum();
        let held: f32 = bass.iter().filter(|(e, _)| *e > start + N + 960).map(|(_, f)| f[0]).sum();
        assert!(rising > 0.3 && held < rising / 50.0, "{rising} {held}");
        assert!(bass.iter().all(|(_, f)| f[3] < 0.05));
    }

    #[test]
    fn the_picker_finds_each_peak_once_whatever_the_scale() {
        for scale in [1.0, 0.1] {
            let mut p = Picker::default();
            let mut found = Vec::new();
            for i in 0..2000 {
                // A peak every 0.5 s on a little noise.
                let noise = ((i * 7919) % 13) as f32 / 13.0 * 0.05;
                let peak = if i % 100 == 50 { 1.0 } else if i % 100 == 51 { 0.6 } else { 0.0 };
                // The first peak only teaches the gain (`warm_s`).
                if let Some(s) = p.feed((peak + noise) * scale, FINE_S) {
                    found.push((i - CONFIRM, s));
                }
            }
            assert!(found.len() == 19, "{scale}: {found:?}");
            // Late by the average (`smooth_s`) at most.
            assert!(found.iter().all(|&(i, s)| (50..=54).contains(&(i % 100)) && s > 0.9), "{scale}: {found:?}");
        }
    }
}
