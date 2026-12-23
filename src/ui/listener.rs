//! The notes heard told apart from the keys' levels
//! (`audio::analysis::notes`), for the scenes that play them: the stave
//! (`staff`), the piano (`piano`) and the guitar (`strings`). `pick` finds
//! the notes sounding at a moment, `Listener` follows each from its start
//! to its end.

use std::collections::VecDeque;
use std::ops::RangeInclusive;

use crate::audio::analysis::notes;

/// The notes told, MIDI: C2 to C7.
pub const LOWEST: u8 = 36;
pub const HIGHEST: u8 = 96;
/// A note is heard from this level, from this far under the loudest and
/// from this far over the mean of the keys up to `ABOUT` semitones either
/// side (a drum lights them all alike).
const FROM: f32 = 0.38;
const UNDER: f32 = 0.22;
const OVER: f32 = 0.13;
const ABOUT: u8 = 5;
/// The overtones of a note, in semitones over it: one no louder than
/// `OVERTONE` over its note is not a note of its own.
const OVERTONES: [u8; 7] = [12, 19, 24, 28, 31, 34, 36];
const OVERTONE: f32 = 0.04;
/// A note starts once heard this long and ends once not heard this long;
/// it is struck anew when this much louder than it had fallen to, this
/// long after its start.
const START_S: f32 = 0.055;
const END_S: f32 = 0.11;
const AGAIN: f32 = 0.09;
/// A note told goes on, louder ones or not, while its key is over its
/// neighbours and at least this share of its first level.
const HOLD: f32 = 0.62;
const AGAIN_S: f32 = 0.16;

fn level_of(keys: &[f32], midi: u8) -> f32 {
    midi.checked_sub(notes::LOWEST)
        .and_then(|k| keys.get(usize::from(k)))
        .copied()
        .unwrap_or(0.0)
}

/// The notes heard in the keys' levels (from `notes::LOWEST`): those
/// standing out of their neighbours, not far under the loudest, without the
/// overtones of a lower one; of those in `range`, `most` at most. The
/// loudest first.
pub fn pick(keys: &[f32], range: &RangeInclusive<u8>, most: usize) -> Vec<(u8, f32)> {
    let level = |m: u8| level_of(keys, m);
    let mut heard: Vec<(u8, f32)> = (LOWEST..=HIGHEST)
        .map(|m| (m, level(m)))
        .filter(|&(m, l)| l > FROM && l >= level(m - 1) && l > level(m + 1))
        .filter(|&(m, l)| {
            let about: f32 = (1..=ABOUT).map(|d| level(m - d) + level(m + d)).sum();
            l > about / f32::from(2 * ABOUT) + OVER
        })
        .collect();
    heard.sort_by(|a, b| b.1.total_cmp(&a.1));
    let Some(&(_, loudest)) = heard.first() else { return heard };
    let all = heard.clone();
    heard.retain(|&(m, l)| {
        range.contains(&m)
            && l > loudest - UNDER
            && !all.iter().any(|&(low, under)| {
                m > low && OVERTONES.contains(&(m - low)) && l < under + OVERTONE
            })
    });
    heard.truncate(most);
    heard
}

#[derive(Clone, Debug)]
pub struct Note {
    pub midi: u8,
    /// When it started and ended (`None`: it sounds), and was last heard,
    /// by the listener's clock.
    pub born: f64,
    pub ended: Option<f64>,
    seen: f64,
    pub level: f32,
    first: f32,
    /// The least loud it has been since it started.
    low: f32,
}

impl Note {
    pub fn sounds(&self) -> bool {
        self.ended.is_none()
    }
}

#[derive(Default)]
pub struct Listener {
    /// Oldest first.
    pub notes: VecDeque<Note>,
    /// How long each MIDI note not started yet has been heard.
    coming: Vec<f32>,
    /// The seconds heard, and passed once stopped.
    pub clock: f64,
}

impl Listener {
    /// Moves on by `dt` seconds heard, starting, holding and ending the
    /// notes by the keys' levels; those started are the last of `notes`,
    /// as many as returned.
    pub fn hear(&mut self, keys: &[f32], dt: f32, range: RangeInclusive<u8>, most: usize) -> usize {
        self.coming.resize(128, 0.0);
        self.clock += f64::from(dt);
        let now = self.clock;
        let heard = pick(keys, &range, most);
        for (m, time) in self.coming.iter_mut().enumerate() {
            if !heard.iter().any(|h| usize::from(h.0) == m) {
                *time = 0.0;
            }
        }
        let mut started = 0;
        for &(midi, level) in &heard {
            let sounding = self.notes.iter_mut().find(|n| n.midi == midi && n.sounds());
            if let Some(note) = sounding {
                let age = (now - note.born) as f32;
                // Its attack still grows in the analysis's window.
                note.low = if age < AGAIN_S { level } else { note.low.min(level) };
                note.seen = now;
                note.level = level;
                if level <= note.low + AGAIN {
                    continue;
                }
                note.ended = Some(now - 0.03);
            } else {
                let time = &mut self.coming[usize::from(midi)];
                *time += dt;
                if *time < START_S {
                    continue;
                }
            }
            self.coming[usize::from(midi)] = 0.0;
            self.notes.push_back(Note { midi, born: now, ended: None, seen: now, level, first: level, low: level });
            started += 1;
        }
        for note in self.notes.iter_mut().filter(|n| n.sounds() && n.seen < now) {
            let l = level_of(keys, note.midi);
            let beside = level_of(keys, note.midi - 1).max(level_of(keys, note.midi + 1));
            if l >= beside && l > HOLD * note.first {
                note.seen = now;
                note.level = l;
                note.low = note.low.min(l);
            }
        }
        for note in &mut self.notes {
            if note.sounds() && now - note.seen > f64::from(END_S) {
                note.ended = Some(note.seen);
            }
        }
        started
    }

    /// Nothing is heard: every note ends, and the clock goes on by `dt`.
    pub fn rest(&mut self, dt: f32) {
        for note in &mut self.notes {
            note.ended.get_or_insert(self.clock);
        }
        self.coming.fill(0.0);
        self.clock += f64::from(dt);
    }

    /// Drops the notes that ended more than `seconds` ago.
    pub fn forget(&mut self, seconds: f32) {
        let gone = self.clock - f64::from(seconds);
        self.notes.retain(|n| n.ended.is_none_or(|t| t > gone));
    }
}

/// The keys' levels with these notes heard, for the tests.
#[cfg(test)]
pub fn keys(heard: &[(u8, f32)]) -> Vec<f32> {
    let mut keys = vec![0.0; usize::from(notes::HIGHEST - notes::LOWEST) + 1];
    for &(m, l) in heard {
        keys[usize::from(m - notes::LOWEST)] = l;
    }
    keys
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: RangeInclusive<u8> = LOWEST..=HIGHEST;

    #[test]
    fn a_chord_is_picked_without_its_overtones() {
        let chord = keys(&[
            (48, 0.9), (49, 0.7), (55, 0.85), (60, 0.8), (64, 0.88), (67, 0.75), (70, 0.4),
        ]);
        let picked = |range, most| {
            let mut heard: Vec<u8> = pick(&chord, &range, most).iter().map(|h| h.0).collect();
            heard.sort_unstable();
            heard
        };
        // C3's neighbour, its octave, G3's octave and the far weaker go.
        assert_eq!(picked(ALL, 5), [48, 55, 64]);
        assert_eq!(picked(ALL, 2), [48, 64]);
        // The overtones of a note out of the range are still not notes.
        assert_eq!(picked(56..=80, 5), [64]);
        assert!(pick(&keys(&[(60, 0.2)]), &ALL, 5).is_empty());
        // A drum's noise, every key about as loud, is no note.
        let noise: Vec<(u8, f32)> = (notes::LOWEST..=notes::HIGHEST)
            .map(|m| (m, 0.6 + 0.05 * f32::from(m % 3)))
            .collect();
        assert!(pick(&keys(&noise), &ALL, 5).is_empty());
    }

    #[test]
    fn a_note_starts_lasts_is_struck_anew_and_ends() {
        let mut l = Listener::default();
        let mut play = |level: f32, frames: usize| {
            let started: usize =
                (0..frames).map(|_| l.hear(&keys(&[(69, level)]), 0.02, ALL, 5)).sum();
            let notes: Vec<(bool, f32)> = l
                .notes
                .iter()
                .map(|n| (n.sounds(), (n.ended.unwrap_or(l.clock) - n.born) as f32))
                .collect();
            (started, notes)
        };
        // A blink is no note.
        assert_eq!(play(0.8, 1).0, 0);
        assert_eq!(play(0.0, 5).0, 0);
        assert_eq!(play(0.8, 20).0, 1);
        assert_eq!(play(0.6, 10).0, 0);
        // Louder again: the same note struck anew.
        let (started, notes) = play(0.8, 5);
        assert_eq!((started, notes[0].0, notes[1].0), (1, false, true));
        let (_, notes) = play(0.0, 10);
        assert!(notes.iter().all(|n| !n.0) && (notes[0].1 - 0.6).abs() < 0.1, "{notes:?}");
        // A louder one beside it does not end a note held.
        for (heard, sounding) in [(vec![(50, 0.6)], 1), (vec![(50, 0.5), (57, 0.9)], 2), (vec![(57, 0.9)], 1)] {
            for _ in 0..15 {
                l.hear(&keys(&heard), 0.02, ALL, 5);
            }
            assert_eq!(l.notes.iter().filter(|n| n.sounds()).count(), sounding, "{heard:?}");
        }
        l.rest(0.5);
        l.forget(0.2);
        assert!(l.notes.is_empty());
    }
}
