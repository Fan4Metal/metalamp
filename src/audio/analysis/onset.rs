//! Attacks in the levels of the spectrum's bands (`spectrum::levels`):
//! `Attack`, a level rising over its running means, which the scenes' own
//! detectors (the lightning's, the waves') and the scenes' tests use, and
//! `Onsets` (tests: the notes the scenes' tests feed them); the bass and the
//! level shown (`bass_and_level`). The beat and the notes the analysis
//! gives the scenes are the flux's (`flux`).

/// A transient must stand out both from the last few frames and from
/// the surrounding passage. The levels cover 60 dB, so a rise of
/// 0.07 is 4.2 dB, even on a quiet track.
const FAST_S: f32 = 0.04;
const SLOW_S: f32 = 0.24;
const GAP_S: f32 = 0.12;
/// A beat's kick fades to nothing in this long.
pub const KICK_S: f32 = 0.3;
/// The levels shown fall the whole way in this long.
pub const FALL_S: f32 = 0.3;

/// Two exponential averages of a logarithmic level. The fast one
/// rejects gradual swells, the slow one rejects a brief dip and return.
#[derive(Default)]
pub struct Attack {
    fast: f32,
    slow: f32,
    wait: f32,
}

impl Attack {
    /// Means already at `level`: it is no attack.
    pub fn at(level: f32) -> Self {
        Self { fast: level, slow: level, wait: 0.0 }
    }

    pub fn feed(&mut self, level: f32, dt: f32, floor: f32, threshold: f32) -> Option<f32> {
        if dt <= 0.0 {
            return None;
        }
        let rise = level - self.fast.max(self.slow);
        self.fast += (level - self.fast) * (1.0 - (-dt / FAST_S).exp());
        self.slow += (level - self.slow) * (1.0 - (-dt / SLOW_S).exp());
        self.wait = (self.wait - dt).max(0.0);
        if level > floor && rise > threshold && self.wait == 0.0 {
            // A sustained note has only one attack, even if it stays
            // above the slow average for several beats.
            self.fast = level;
            self.wait = GAP_S;
            return Some((0.4 + (rise - threshold) * 6.0).min(1.0));
        }
        None
    }
}

/// The bass (the lowest sixth of the bands) and the mean of all of
/// `levels`.
pub fn bass_and_level(levels: &[f32]) -> (f32, f32) {
    let low = (levels.len() / 6).max(1).min(levels.len());
    (mean(&levels[..low]), mean(levels))
}

fn mean(s: &[f32]) -> f32 {
    s.iter().sum::<f32>() / s.len().max(1) as f32
}

/// The level a band counts from (the harp's strings light over it).
/// Individual bands fluctuate more than the bass as a whole.
pub const ONSET_FROM: f32 = 0.22;
#[cfg(test)]
const ONSET_RISE: f32 = 0.07;

/// The notes starting in each band of the levels: what the analysis gave
/// the scenes before the flux's (`flux::Starts`), now for the scenes'
/// tests, which feed levels.
#[cfg(test)]
#[derive(Default)]
pub struct Onsets {
    attacks: Vec<Attack>,
}

#[cfg(test)]
impl Onsets {
    /// Moves on by `seconds` with the `n` bands' levels heard now (`None`:
    /// nothing, the means fall): the strength (0.4–1) of a note starting
    /// now in each band, 0 where none does. The first levels, or a count
    /// of bands other than the last, only set the means, so not every
    /// band starts a note at once.
    pub fn feed(&mut self, levels: Option<&[f32]>, n: usize, seconds: f32) -> Vec<f32> {
        let level = |k: usize| levels.and_then(|l| l.get(k)).copied().unwrap_or(0.0);
        if self.attacks.len() != n {
            self.attacks = (0..n).map(|k| Attack::at(level(k))).collect();
            return vec![0.0; n];
        }
        self.attacks
            .iter_mut()
            .enumerate()
            .map(|(k, a)| a.feed(level(k), seconds, ONSET_FROM, ONSET_RISE).unwrap_or(0.0))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bass_is_the_lowest_sixth() {
        let mut loud = vec![0.3; 24];
        loud[..4].fill(0.9);
        let (bass, level) = bass_and_level(&loud);
        assert!((bass - 0.9).abs() < 1e-6 && (level - 0.4).abs() < 1e-6);
        assert_eq!(bass_and_level(&[]), (0.0, 0.0));
    }

    #[test]
    fn a_note_starts_once_where_its_band_rises() {
        let mut o = Onsets::default();
        let quiet = vec![0.5; 8];
        // The first levels only set the means.
        assert!(o.feed(Some(&quiet), 8, 0.02).iter().all(|&s| s == 0.0));
        for _ in 0..20 {
            assert!(o.feed(Some(&quiet), 8, 0.02).iter().all(|&s| s == 0.0));
        }
        let mut note = quiet.clone();
        note[3] = 0.9;
        let starts = o.feed(Some(&note), 8, 0.02);
        assert!(starts[3] >= 0.4);
        assert!(starts.iter().enumerate().all(|(k, &s)| k == 3 || s == 0.0));
        // Held: not again.
        for _ in 0..50 {
            assert_eq!(o.feed(Some(&note), 8, 0.02)[3], 0.0);
        }
        // Nothing heard: nothing starts.
        assert!(o.feed(None, 8, 0.02).iter().all(|&s| s == 0.0));
    }
}
