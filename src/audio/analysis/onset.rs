//! Attacks in the levels of the spectrum's bands (`spectrum::levels`): the
//! beat in the bass (`Beat`) and a note starting in each band (`Onsets`),
//! both from `Attack`, a level rising over its running means.

/// A transient must stand out both from the last few frames and from
/// the surrounding passage. The levels cover 60 dB, so a rise of
/// 0.045 is 2.7 dB, even on a quiet track.
const FAST_S: f32 = 0.04;
const SLOW_S: f32 = 0.24;
const GAP_S: f32 = 0.12;
const RISE: f32 = 0.045;
const LEAST: f32 = 0.16;
pub const KICK_S: f32 = 0.3;
/// The levels shown fall the whole way in this long.
const FALL_S: f32 = 0.3;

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

#[derive(Default)]
pub struct Beat {
    /// The bass and the overall level shown, falling at `FALL_S`.
    pub bass: f32,
    pub level: f32,
    /// The last beat's height, fading to 0 in `KICK_S`.
    pub kick: f32,
    attack: Attack,
    bands: usize,
}

impl Beat {
    /// Moves on by `dt` seconds with the levels heard now (`None`:
    /// nothing): the strength of a beat struck now (0.4–1), if one is.
    pub fn feed(&mut self, levels: Option<&[f32]>, dt: f32) -> Option<f32> {
        self.feed_with_decay(levels, dt, KICK_S)
    }

    pub fn feed_with_decay(
        &mut self,
        levels: Option<&[f32]>,
        dt: f32,
        decay: f32,
    ) -> Option<f32> {
        let levels = levels.unwrap_or_default();
        let low = (levels.len() / 6).max(1).min(levels.len());
        let mean = |s: &[f32]| s.iter().sum::<f32>() / s.len().max(1) as f32;
        let bass = mean(&levels[..low]);
        let level = mean(levels);
        self.bass = bass.max(self.bass - dt / FALL_S).max(0.0);
        self.level = level.max(self.level - dt / FALL_S).max(0.0);
        self.kick = (self.kick - dt / decay).max(0.0);

        // The next sixth (roughly 110–300 Hz) catches the start of
        // a drum stroke even over a sustained low bass note. Count up
        // to 6 dB above the low bass. At one third weight this can add
        // 2 dB to a flat spectrum, too little to trigger a kick alone.
        let upper = levels.get(low..2 * low).map_or(bass, mean);
        let drum = (2.0 * bass + upper.min(bass + 0.1)) / 3.0;
        if self.bands != levels.len() {
            // Opening a scene or resizing its spectrum isn't a beat.
            self.bands = levels.len();
            self.attack = Attack::at(drum);
            return None;
        }
        let strength = self.attack.feed(drum, dt, LEAST, RISE)?;
        self.kick = strength;
        Some(strength)
    }
}

/// Individual bands fluctuate more than the bass as a whole.
pub const ONSET_FROM: f32 = 0.22;
const ONSET_RISE: f32 = 0.07;

/// The notes starting in each band of the levels (the harp's
/// plucks, the ripples' drops, the fireworks' rockets).
#[derive(Default)]
pub struct Onsets {
    attacks: Vec<Attack>,
}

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
    fn a_beat_is_the_bass_rising() {
        let mut beat = Beat::default();
        let quiet = vec![0.1; 24];
        for _ in 0..30 {
            assert_eq!(beat.feed(Some(&quiet), 0.02), None);
        }
        let mut loud = vec![0.3; 24];
        loud[..4].fill(0.9);
        assert!(beat.feed(Some(&loud), 0.02).is_some());
        assert!(beat.kick > 0.0);
        // Not again at once.
        assert_eq!(beat.feed(Some(&loud), 0.02), None);
        // Nothing heard: no beats, the levels fall.
        for _ in 0..30 {
            assert_eq!(beat.feed(None, 0.02), None);
        }
        assert_eq!((beat.bass, beat.level, beat.kick), (0.0, 0.0, 0.0));
    }

    #[test]
    fn held_bass_a_slow_swell_and_a_resize_do_not_pulse() {
        let mut beat = Beat::default();
        for i in 0..=100 {
            let level = 0.25 + 0.005 * i as f32;
            assert_eq!(beat.feed(Some(&[level; 24]), 0.02), None);
        }
        assert!(beat.feed(Some(&[0.95; 24]), 0.02).is_some());
        for _ in 0..50 {
            assert_eq!(beat.feed(Some(&[0.95; 24]), 0.02), None);
        }
        assert_eq!(beat.kick, 0.0);
        assert_eq!(beat.feed(Some(&[1.0; 8]), 0.02), None);
    }

    #[test]
    fn a_quiet_repeated_attack_cuts_through_a_held_bass() {
        let mut beat = Beat::default();
        let mut bed = [0.1; 24];
        bed[..4].fill(0.25);
        beat.feed(Some(&bed), 0.02);
        let mut stroke = bed;
        stroke[4..8].fill(0.34);
        let weak = beat.feed(Some(&stroke), 0.02).unwrap();
        for _ in 0..8 {
            assert_eq!(beat.feed(Some(&bed), 0.02), None);
        }
        stroke[..4].fill(0.45);
        let strong = beat.feed(Some(&stroke), 0.02).unwrap();
        assert!(weak < strong && strong <= 1.0);
    }

    #[test]
    fn treble_and_low_level_noise_do_not_trigger_bass_beats() {
        let mut beat = Beat::default();
        for i in 0..50 {
            let mut levels = [0.0; 24];
            if i % 10 == 1 {
                levels[..8].fill(0.12);
                levels[8..].fill(1.0);
            }
            assert_eq!(beat.feed(Some(&levels), 0.02), None);
        }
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
