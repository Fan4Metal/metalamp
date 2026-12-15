//! The analysis of the sound heard that every visualization reads: the
//! spectrum (`spectrum`), the beat (`flux`) and the notes starting
//! (`onset`), on the sound's own time line.
//!
//! `Analysis::feed_ahead` takes, each frame of the display, the window of
//! samples heard now (the tap's), where it ends and the frames written
//! after it (what the device plays next, final). The detectors run on steps
//! of `flux::FINE_S` laid on the frames' count (a step ends on a multiple
//! of its frames), every step written since the frame before in turn, so
//! what they find does not depend on the display's frame rate. A beat is
//! told some time after its kick (`TELL_S`: the window, the lag, the
//! confirmation); found in what is written ahead, it is held until the
//! kick is heard. One beat (`Pulse`) serves every scene; the notes starting
//! in the bands (`starts`) follow the bands the scene showing asks for
//! (`OnsetLayout`). The levels shown are those of the window ending where
//! the sound heard ends (`levels`), worked out once a frame for every scene.

pub mod notes;
#[cfg(test)]
mod bench;
pub mod flux;
pub mod onset;
pub mod spectrum;
#[cfg(test)]
mod tempo;

use std::collections::VecDeque;

use crate::audio::vis::Heard;
use flux::{Flux, Picker};
use notes::Notes;
use onset::{KICK_S, Onsets};
use spectrum::{Fft, N};

/// The frames asked of the tap each frame: the analyzer's window, and
/// what is heard between two frames at 50 frames a second up to 192 kHz.
pub const FETCH: usize = 8192;
/// The most written ahead of the sound heard the analysis looks into, in
/// seconds: the device holds about `audio::WRITE_AHEAD` (60 ms).
pub const AHEAD_S: f32 = 0.08;
/// How long after its kick a beat is told (the window, the lag, the
/// smoothing and the confirmation): a beat found ahead is struck this much
/// before the step it was told at, when the kick is heard. `bench`: the
/// scenes struck 3-12 ms after the kicks at 50 frames a second looking
/// `AHEAD_S` ahead (59-66 ms with nothing ahead; 0.045 here gave 12-25).
const TELL_S: f32 = 0.055;
/// The notes' detectors (`onset`) run every so many of the flux's steps:
/// 20 ms, the display's 50 frames a second, which their thresholds were
/// set at.
const FINE_PER_HOP: u64 = 4;
/// The bands of the pulse's bass and level (`onset::bass_and_level`).
pub const BEAT_BANDS: usize = 48;
/// The beats kept for `kick_at`, in seconds.
const BEATS_KEPT_S: f32 = 1.0;
/// The most time owed to a scene standing without new sound: a few of the
/// device clock's steps, so a pause owes it no jump when it plays on.
const UNSPENT_MOST: f32 = 0.05;

/// The time of a frame of the display.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Clock {
    /// The frame's time, in seconds (at most 0.1).
    pub dt: f32,
    /// The time a scene that stands while nothing new is heard moves by
    /// (`spend`).
    pub dt_heard: f32,
    /// The frames heard since the frame before.
    pub new: usize,
    /// The sample rate of what is heard; 0: nothing is.
    pub rate: u32,
}

impl Clock {
    pub fn heard(&self) -> bool {
        self.rate > 0
    }

    /// Something new was heard since the frame before.
    pub fn moved(&self) -> bool {
        self.new > 0
    }

    /// The seconds heard since the frame before; nothing heard, the
    /// frame's.
    pub fn elapsed(&self) -> f32 {
        if self.rate == 0 {
            self.dt
        } else {
            self.new as f32 / self.rate as f32
        }
    }
}

/// The beat as the scenes see it at a frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pulse {
    /// The bass (the lowest sixth of `BEAT_BANDS`) and the overall level
    /// heard now, falling the whole way in `onset::FALL_S`.
    pub bass: f32,
    pub level: f32,
    /// The last beat's strength, fading to 0 in `KICK_S`.
    pub kick: f32,
    /// The strength (0.4–1) of a beat heard since the frame before.
    pub struck: Option<f32>,
    /// The last beat's strength and the seconds heard since it (with the
    /// time nothing was heard), for a scene's own fade (`kick_with`).
    last: f32,
    since: f32,
}

impl Pulse {
    /// The last beat's strength fading to 0 in `decay` seconds.
    pub fn kick_with(&self, decay: f32) -> f32 {
        (self.last - self.since / decay).max(0.0)
    }

    /// A beat of `strength` struck now (for a scene's tests).
    #[cfg(test)]
    pub fn beat(strength: f32) -> Pulse {
        Pulse {
            kick: strength,
            struck: Some(strength),
            last: strength,
            ..Pulse::default()
        }
    }
}

/// The bands a scene wants notes starting in: the spectrum's `bands`
/// gathered into `groups` (each the loudest of its bands; as many groups as
/// bands: each its own).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OnsetLayout {
    pub bands: usize,
    pub groups: usize,
}

impl OnsetLayout {
    pub fn bands(bands: usize) -> OnsetLayout {
        OnsetLayout { bands, groups: bands }
    }
}

/// What a scene wants of the analysis beyond the levels and the beat.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Needs {
    /// The notes starting in these bands (`Analysis::starts`).
    pub onsets: Option<OnsetLayout>,
    /// The notes heard (`Analysis::notes`).
    pub notes: bool,
}

pub struct Analysis {
    fft: Fft,
    /// The bins of the window heard now (empty: nothing heard).
    magnitudes: Vec<f32>,
    /// A step's bins.
    step: Vec<f32>,
    clock: Clock,
    /// The tap's end at the frame before (`None`: nothing heard then).
    end: Option<u64>,
    /// The time of frames that heard nothing new while playing, owed to
    /// the scenes that stand without it (`UNSPENT_MOST` at most).
    unspent: f32,
    /// The rate the steps are laid at, and the end of the next step
    /// (`None`: the detectors start again from the sound heard).
    rate: u32,
    next: Option<u64>,
    /// The spectral flux of the steps and the beats found in it.
    flux: Flux,
    picker: Picker,
    /// The beats found and not heard yet: the frame they are struck at
    /// and the strength.
    coming: VecDeque<(u64, f32)>,
    /// The beats struck, the frame and the strength, `BEATS_KEPT_S`.
    beats: VecDeque<(u64, f32)>,
    layout: Option<OnsetLayout>,
    onsets: Onsets,
    /// The notes started in the steps not heard yet: the step's end and
    /// each group's.
    coming_starts: VecDeque<(u64, Vec<f32>)>,
    /// The strongest note started in each group since the frame before.
    starts: Vec<f32>,
    pulse: Pulse,
    /// The notes heard, worked out while a scene wants them (`notes_on`).
    notes: Notes,
    notes_on: bool,
}

impl Default for Analysis {
    fn default() -> Self {
        Self::new()
    }
}

impl Analysis {
    pub fn new() -> Analysis {
        Analysis {
            fft: Fft::new(),
            magnitudes: Vec::with_capacity(N / 2),
            step: Vec::with_capacity(N / 2),
            clock: Clock::default(),
            end: None,
            unspent: 0.0,
            rate: 0,
            next: None,
            flux: Flux::default(),
            picker: Picker::default(),
            coming: VecDeque::new(),
            beats: VecDeque::new(),
            layout: None,
            onsets: Onsets::default(),
            coming_starts: VecDeque::new(),
            starts: Vec::new(),
            pulse: Pulse::default(),
            notes: Notes::new(),
            notes_on: false,
        }
    }

    /// Moves on by a frame of `dt` seconds with the samples heard now and
    /// where they end (`None`: nothing is heard; at least `N` of them),
    /// finding what the scene shown `needs`.
    #[cfg(test)]
    pub fn feed(&mut self, heard: Option<(&[f32], Heard)>, dt: f32, needs: Needs) {
        self.feed_ahead(heard, 0, dt, needs);
    }

    /// As `feed`, the samples followed by `ahead` frames written after
    /// those heard (`Heard::end` is the end of those heard).
    pub fn feed_ahead(&mut self, heard: Option<(&[f32], Heard)>, ahead: usize, dt: f32, needs: Needs) {
        let layout = needs.onsets;
        let all = heard.filter(|(s, h)| s.len() >= N + ahead && h.rate > 0);
        let ahead = if all.is_some() { ahead } else { 0 };
        // The frames heard, without those ahead.
        let heard = all.map(|(s, h)| (&s[..s.len() - ahead], h));
        let new = match (heard, self.end) {
            (Some((s, h)), Some(end)) if h.end >= end => ((h.end - end) as usize).min(s.len()),
            _ => 0,
        };
        self.end = heard.map(|(_, h)| h.end);
        let dt_heard = spend(&mut self.unspent, heard.is_some() && new == 0, dt);
        self.clock = Clock {
            dt,
            dt_heard,
            new,
            rate: heard.map_or(0, |(_, h)| h.rate),
        };
        if layout != self.layout {
            self.layout = layout;
            self.onsets = Onsets::default();
            self.coming_starts.clear();
        }
        self.starts.clear();
        self.starts.resize(layout.map_or(0, |l| l.groups), 0.0);
        self.pulse.struck = None;
        match (all, heard) {
            (Some((samples, h)), Some((heard, _))) => {
                self.steps(samples, h, ahead);
                self.strike(h);
                self.fft.magnitudes(&heard[heard.len() - N..], &mut self.magnitudes);
                // Paused (or between two steps of the device's clock):
                // the pulse stands, as the scenes do.
                if new > 0 {
                    let now = spectrum::levels(&self.magnitudes, h.rate, BEAT_BANDS);
                    self.show(Some(&now), dt_heard, new as f32 / h.rate as f32);
                }
            }
            _ => {
                // The first sound after nothing only sets the means.
                self.next = None;
                self.restart();
                self.magnitudes.clear();
                self.show(None, dt, dt);
            }
        }
        if needs.notes {
            if !self.notes_on {
                self.notes = Notes::new();
                self.notes_on = true;
            }
            let window = heard
                .filter(|(s, _)| s.len() >= notes::N)
                .map(|(s, _)| &s[s.len() - notes::N..]);
            self.notes.feed(window, self.clock.rate, self.clock.elapsed());
        } else {
            self.notes_on = false;
        }
    }

    /// A frame with nothing shown: only the clock moves on, and the
    /// detectors start again from the sound heard when one is shown.
    pub fn skip(&mut self, heard: Option<Heard>, dt: f32) {
        let new = match (heard, self.end) {
            (Some(h), Some(end)) if h.end >= end => (h.end - end) as usize,
            _ => 0,
        };
        self.end = heard.map(|h| h.end);
        let dt_heard = spend(&mut self.unspent, heard.is_some() && new == 0, dt);
        self.clock = Clock {
            dt,
            dt_heard,
            new,
            rate: heard.map_or(0, |h| h.rate),
        };
        self.next = None;
        self.coming.clear();
        self.coming_starts.clear();
        self.pulse.struck = None;
        self.starts.fill(0.0);
    }

    /// The steps written since the frame before through the detectors:
    /// `samples` end `ahead` frames after `h.end`.
    fn steps(&mut self, samples: &[f32], h: Heard, ahead: usize) {
        if h.rate != self.rate {
            self.rate = h.rate;
            self.next = None;
        }
        let fine = ((h.rate as f32 * flux::FINE_S).round() as u64).max(1);
        let hop = fine * FINE_PER_HOP;
        let written = h.end + ahead as u64;
        let start = written - samples.len() as u64;
        // The first step with its whole window in what was given.
        let first = start + N as u64;
        // Steps missed (nothing shown for a while) or the count started
        // again (another device, a stop, a seek): the detectors start
        // again, the steps in the window only setting their means.
        let warming = !self.next.is_some_and(|next| next >= first && next <= written + fine);
        if warming {
            self.next = Some(first.div_ceil(fine) * fine);
            self.restart();
        }
        let seconds = hop as f32 / h.rate as f32;
        let fine_s = fine as f32 / h.rate as f32;
        let tell = (TELL_S * h.rate as f32) as u64;
        let mut next = self.next.unwrap_or(first);
        while next <= written {
            let at = (next - start) as usize;
            self.fft.magnitudes(&samples[at - N..at], &mut self.step);
            let flux = self.flux.feed(&self.step, h.rate, fine as usize);
            if let Some(strength) = self.picker.feed(flux::beat_function(&flux), fine_s)
                && !warming
            {
                self.coming.push_back((next.saturating_sub(tell), strength));
            }
            if next.is_multiple_of(hop)
                && let Some(layout) = self.layout
            {
                let levels = spectrum::levels(&self.step, h.rate, layout.bands);
                let groups = grouped(&levels, layout.groups);
                let starts = self.onsets.feed(Some(&groups), layout.groups, seconds);
                if !warming && starts.iter().any(|&s| s > 0.0) {
                    self.coming_starts.push_back((next, starts));
                }
            }
            next += fine;
        }
        self.next = Some(next);
    }

    /// The beats and the notes started that are heard by now (`h.end`)
    /// struck; those older than `BEATS_KEPT_S` forgotten.
    fn strike(&mut self, h: Heard) {
        while let Some(&(at, strength)) = self.coming.front()
            && at <= h.end
        {
            self.coming.pop_front();
            self.beats.push_back((at, strength));
            let p = &mut self.pulse;
            p.struck = Some(p.struck.map_or(strength, |s| s.max(strength)));
            p.last = strength;
            p.since = (h.end - at) as f32 / h.rate as f32;
        }
        while let Some((at, _)) = self.coming_starts.front()
            && *at <= h.end
        {
            let (_, starts) = self.coming_starts.pop_front().expect("looked at");
            for (shown, s) in self.starts.iter_mut().zip(starts) {
                *shown = shown.max(s);
            }
        }
        let kept = (BEATS_KEPT_S * h.rate as f32) as u64;
        while self.beats.front().is_some_and(|&(at, _)| at + kept < h.end) {
            self.beats.pop_front();
        }
    }

    /// The detectors start again: the steps next only set their means.
    fn restart(&mut self) {
        self.onsets = Onsets::default();
        self.flux = Flux::default();
        self.picker = Picker::default();
        self.coming.clear();
        self.coming_starts.clear();
        self.beats.clear();
    }

    /// The pulse moved on by `dt` with the levels heard now; `elapsed`:
    /// the seconds heard (or not) since the frame before.
    fn show(&mut self, levels: Option<&[f32]>, dt: f32, elapsed: f32) {
        let (bass, level) = levels.map_or((0.0, 0.0), onset::bass_and_level);
        let p = &mut self.pulse;
        p.bass = bass.max(p.bass - dt / onset::FALL_S).max(0.0);
        p.level = level.max(p.level - dt / onset::FALL_S).max(0.0);
        if p.struck.is_none() {
            p.since += elapsed;
        }
        p.kick = p.kick_with(KICK_S);
    }

    pub fn clock(&self) -> Clock {
        self.clock
    }

    pub fn pulse(&self) -> Pulse {
        self.pulse
    }

    /// The notes heard (while a scene wants them, `Needs::notes`).
    pub fn notes(&self) -> &Notes {
        &self.notes
    }

    /// The strongest note started in each of the layout's groups since
    /// the frame before (0: none).
    pub fn starts(&self) -> &[f32] {
        &self.starts
    }

    /// The levels of `bands` bands heard now (zero: nothing heard).
    pub fn levels(&self, bands: usize) -> Vec<f32> {
        spectrum::levels(&self.magnitudes, self.clock.rate, bands)
    }

    /// The kick (`Pulse::kick`) as it was at frame `at` of the tap's count:
    /// the last beat by then, faded for the time since.
    pub fn kick_at(&self, at: u64) -> f32 {
        if self.rate == 0 {
            return 0.0;
        }
        self.beats
            .iter()
            .rev()
            .find(|&&(t, _)| t <= at)
            .map_or(0.0, |&(t, s)| (s - (at - t) as f32 / self.rate as f32 / KICK_S).max(0.0))
    }

    /// The beats struck, the frame (in the tap's count) and the strength,
    /// the last `BEATS_KEPT_S`.
    #[cfg(test)]
    pub fn beats(&self) -> impl Iterator<Item = (u64, f32)> + '_ {
        self.beats.iter().copied()
    }
}

/// The time a scene that stands while nothing new is heard (paused) moves
/// by in a frame of `dt`: a frame that hears nothing new (`waiting`) keeps
/// its time in `unspent`, and the next one that hears something takes it.
/// The device's clock moves every 10 ms or so, and the frames the pointer
/// asks for between its steps were time lost, the scene slowing while the
/// pointer moved.
pub fn spend(unspent: &mut f32, waiting: bool, dt: f32) -> f32 {
    if waiting {
        *unspent = (*unspent + dt).min(UNSPENT_MOST);
        dt
    } else {
        (dt + std::mem::take(unspent)).min(0.1)
    }
}

/// `levels` gathered into `groups`, each the loudest of its bands.
pub fn grouped(levels: &[f32], groups: usize) -> Vec<f32> {
    let n = levels.len();
    if groups == n {
        return levels.to_vec();
    }
    (0..groups)
        .map(|g| {
            if n == 0 {
                return 0.0;
            }
            let a = (g * n / groups).min(n - 1);
            let b = ((g + 1) * n / groups).clamp(a + 1, n);
            levels[a..b].iter().copied().fold(0.0, f32::max)
        })
        .collect()
}

/// What the analysis gives a scene, worked out from the levels a scene's
/// test feeds it, as the scene's own detectors did before: for the scenes'
/// tests (`Driven`).
///
/// A beat is struck on the frame its bass rises (`onset::Attack`), as the
/// analysis strikes one looking ahead: on the frame its kick is heard.
#[cfg(test)]
#[derive(Default)]
pub struct Driver {
    bass: Option<onset::Attack>,
    onsets: Onsets,
    pulse: Pulse,
}

#[cfg(test)]
impl Driver {
    /// The pulse and the notes started in `groups` groups of `levels` heard
    /// for `seconds` (`None`: nothing heard).
    pub fn hear(&mut self, levels: Option<&[f32]>, seconds: f32, groups: usize) -> (Pulse, Vec<f32>) {
        let p = &mut self.pulse;
        p.struck = None;
        let starts = match levels {
            Some(l) => {
                let (bass, _) = onset::bass_and_level(l);
                p.struck = match &mut self.bass {
                    Some(attack) => attack.feed(bass, seconds, 0.16, 0.045),
                    None => {
                        self.bass = Some(onset::Attack::at(bass));
                        None
                    }
                };
                self.onsets.feed(Some(&grouped(l, groups)), groups, seconds)
            }
            None => {
                *self = Driver { pulse: *p, ..Driver::default() };
                self.pulse.struck = None;
                vec![0.0; groups]
            }
        };
        let p = &mut self.pulse;
        let (bass, level) = levels.map_or((0.0, 0.0), onset::bass_and_level);
        p.bass = bass.max(p.bass - seconds / onset::FALL_S).max(0.0);
        p.level = level.max(p.level - seconds / onset::FALL_S).max(0.0);
        match p.struck {
            Some(s) => (p.last, p.since) = (s, 0.0),
            None => p.since += seconds,
        }
        p.kick = p.kick_with(KICK_S);
        (*p, starts)
    }
}

/// A scene fed by a test as the visualizer feeds it: its `feed` (defined
/// beside each scene's tests) gives it the pulse and the notes started that
/// a `Driver` finds in the levels fed.
#[cfg(test)]
pub struct Driven<T> {
    pub scene: T,
    pub driver: Driver,
}

#[cfg(test)]
impl<T> Driven<T> {
    pub fn new(scene: T) -> Driven<T> {
        Driven { scene, driver: Driver::default() }
    }
}

#[cfg(test)]
impl<T> std::ops::Deref for Driven<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.scene
    }
}

#[cfg(test)]
impl<T> std::ops::DerefMut for Driven<T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.scene
    }
}

#[cfg(test)]
pub(crate) mod music {
    use std::f32::consts::PI;

    /// A few bars of made-up music at 48 kHz, sample `i`: a kick on every
    /// beat (125 a minute), a snare on two and four, hi-hats on the eighths,
    /// a bass line and a chord changing every bar.
    pub fn music(i: usize) -> f32 {
        let rate = 48_000.0;
        let t = i as f32 / rate;
        let beat = 60.0 / 125.0;
        let in_beat = t % beat;
        let beat_no = (t / beat) as usize;
        let bar = beat_no / 4;
        let noise = music_noise(i);
        let kick = {
            let f = 50.0 + 90.0 * (-in_beat * 30.0).exp();
            (2.0 * PI * f * in_beat).sin() * (-in_beat * 7.0).exp() * 0.7
        };
        let snare = if beat_no % 2 == 1 {
            (noise * 0.5 + (2.0 * PI * 190.0 * in_beat).sin() * 0.3) * (-in_beat * 14.0).exp()
        } else {
            0.0
        };
        let in_eighth = t % (beat / 2.0);
        // Noise less its neighbour's: mostly treble.
        let hat = (noise - music_noise(i + 1)) * (-in_eighth * 45.0).exp() * 0.18;
        let roots = [55.0, 73.4, 61.7, 49.0];
        let root = roots[bar % 4];
        let bass = ((t * root).fract() * 2.0 - 1.0) * 0.18 * (0.6 + 0.4 * (-in_beat * 4.0).exp());
        let chord: f32 = [4.0, 5.0, 6.0]
            .iter()
            .map(|k| (2.0 * PI * root * k * t).sin() * 0.06)
            .sum();
        kick + snare + hat + bass + chord
    }

    pub fn music_noise(i: usize) -> f32 {
        let mut x = (i as u32).wrapping_mul(0x9e37_79b9) ^ 0x85eb_ca6b;
        x ^= x >> 15;
        x = x.wrapping_mul(0x2c1b_3c6d);
        x ^= x >> 12;
        (x >> 8) as f32 / (1 << 24) as f32 * 2.0 - 1.0
    }
}

#[cfg(test)]
mod tests {
    use super::music::music;
    use super::*;

    /// The analysis after playing, the beats struck (the frame's end and
    /// the strength) and the notes started (the frame's end and each
    /// group's).
    type Played = (Analysis, Vec<(usize, f32)>, Vec<(usize, Vec<f32>)>);

    /// `sound` at 48 kHz fed as the display would at frames of `step`
    /// frames, the tap's window of `FETCH` ending at each; what each frame
    /// saw: the beat struck and the onsets of `layout`.
    fn play(sound: &[f32], step: usize, onsets: Option<OnsetLayout>) -> Played {
        let needs = Needs { onsets, notes: false };
        let mut a = Analysis::new();
        let (mut struck, mut starts) = (Vec::new(), Vec::new());
        for end in (FETCH..=sound.len()).step_by(step) {
            let heard = Heard { rate: 48_000, end: end as u64 };
            a.feed(Some((&sound[end - FETCH..end], heard)), step as f32 / 48_000.0, needs);
            if let Some(s) = a.pulse().struck {
                struck.push((end, s));
            }
            if a.starts().iter().any(|&s| s > 0.0) {
                starts.push((end, a.starts().to_vec()));
            }
        }
        (a, struck, starts)
    }

    /// 125 BPM gives one kick every 480 ms. The first window sets the
    /// background. The following sixteen kicks should each be struck
    /// once, at the kick give or take 20 ms (looking ahead or not, the
    /// frames struck at being where the kick is heard and not the frames
    /// the beat was found at), even at low gain, whatever
    /// the display's frame rate; the frames they are struck at the same
    /// at any.
    #[test]
    fn beats_follow_the_kicks_in_music() {
        let sound: Vec<_> = (0..48_000 * 8).map(music).collect();
        for gain in [1.0, 0.025] {
            let samples: Vec<_> = sound.iter().map(|s| s * gain).collect();
            let mut found = Vec::new();
            for step in [480, 960, 1600] {
                let mut beats = Vec::new();
                let mut a = Analysis::new();
                for end in (FETCH..=samples.len()).step_by(step) {
                    let heard = Heard { rate: 48_000, end: end as u64 };
                    a.feed(Some((&samples[end - FETCH..end], heard)), 0.02, Needs::default());
                    for b in a.beats() {
                        if beats.last().is_none_or(|&(t, _)| b.0 > t) {
                            beats.push(b);
                        }
                    }
                }
                let hits: Vec<_> = beats.iter().map(|&(t, _)| t as usize / 48).collect();
                assert_eq!(hits.len(), 16, "gain {gain}, step {step}: {hits:?}");
                // The first before the picker has heard a kick: a swell of
                // the bass line 40 ms before it is taken for it.
                for (i, &hit) in hits.iter().enumerate() {
                    let expected = (i + 1) * 480;
                    let early = if i == 0 { 60 } else { 20 };
                    assert!((expected - early..=expected + 20).contains(&hit), "{hits:?}");
                }
                found.push(beats);
            }
            assert!(found.windows(2).all(|w| w[0] == w[1]), "gain {gain}: {found:?}");
        }
    }

    #[test]
    fn each_beat_is_struck_once_and_its_kick_fades() {
        let sound: Vec<_> = (0..48_000 * 4).map(music).collect();
        let (a, struck, _) = play(&sound, 800, None);
        // The kicks after the first, 0.48 s apart (the first of them
        // early: `beats_follow_the_kicks_in_music`).
        assert_eq!(struck.len(), 8, "{struck:?}");
        assert!(struck.windows(2).skip(1).all(|w| (w[1].0 - w[0].0).abs_diff(23_040) <= 2000), "{struck:?}");
        assert!(a.pulse().bass > 0.0 && a.pulse().level > 0.0);
        let kick = a.kick_at(a.beats().last().unwrap().0);
        assert!(kick >= 0.4, "{kick}");
        // Nothing heard: no beat, the pulse fades by the clock.
        let mut a = a;
        for _ in 0..20 {
            a.feed(None, 0.02, Needs::default());
            assert_eq!(a.pulse().struck, None);
        }
        let p = a.pulse();
        assert_eq!((p.bass, p.level, p.kick), (0.0, 0.0, 0.0));
        assert!(!a.clock().heard() && a.levels(8).iter().all(|&l| l == 0.0));
    }

    #[test]
    fn a_pause_stands_and_a_gap_only_sets_the_means() {
        let sound: Vec<_> = (0..48_000 * 4).map(music).collect();
        let mut a = Analysis::new();
        let at = |end: usize| (&sound[end - FETCH..end], Heard { rate: 48_000, end: end as u64 });
        // Played up to the second beat struck, then paused there.
        let mut end = FETCH;
        let mut beats = 0;
        while beats < 2 {
            end += 800;
            a.feed(Some(at(end)), 0.02, Needs::default());
            beats += usize::from(a.pulse().struck.is_some());
        }
        let before = a.pulse();
        for _ in 0..10 {
            a.feed(Some(at(end)), 0.02, Needs::default());
            assert!(!a.clock().moved());
        }
        let p = a.pulse();
        assert_eq!((p.kick, p.bass, p.struck), (before.kick, before.bass, None));
        // Shown again a while later, just after the next beat: what was
        // missed only sets the means, the beat in the window is not struck.
        a.feed(Some(at(end + 23_040)), 0.02, Needs::default());
        assert_eq!(a.pulse().struck, None);
        assert_eq!(a.beats().count(), 0);
    }

    #[test]
    fn notes_start_in_the_layouts_groups() {
        let sound: Vec<_> = (0..48_000 * 4).map(music).collect();
        let layout = OnsetLayout { bands: 24, groups: 8 };
        let (_, _, starts) = play(&sound, 960, Some(layout));
        assert!(!starts.is_empty());
        assert!(starts.iter().all(|(_, s)| s.len() == 8 && s.iter().all(|&v| v == 0.0 || v >= 0.4)));
        // The kick's low groups start on the beats.
        assert!(starts.iter().filter(|(_, s)| s[0] > 0.0).count() >= 5, "{starts:?}");
        // Another layout starts again: the first steps only set the means.
        let (_, _, again) = play(&sound, 960, Some(OnsetLayout::bands(16)));
        assert!(again.iter().all(|(_, s)| s.len() == 16));
    }

    #[test]
    fn the_clock_counts_the_frames_heard() {
        let sound = vec![0.0; FETCH + 4800];
        let mut a = Analysis::new();
        let heard = |end: usize| Some((&sound[end - FETCH..end], Heard { rate: 48_000, end: end as u64 }));
        a.feed(heard(FETCH), 0.02, Needs::default());
        assert_eq!(a.clock().new, 0);
        a.feed(heard(FETCH + 960), 0.016, Needs::default());
        let c = a.clock();
        assert_eq!((c.new, c.rate, c.dt), (960, 48_000, 0.016));
        assert!(c.moved() && c.heard() && (c.elapsed() - 0.02).abs() < 1e-6);
        // Nothing new: the time is kept for the next frame that hears.
        a.feed(heard(FETCH + 960), 0.016, Needs::default());
        assert_eq!(a.clock().dt_heard, 0.016);
        a.feed(heard(FETCH + 1920), 0.016, Needs::default());
        assert!((a.clock().dt_heard - 0.032).abs() < 1e-6);
        a.feed(None, 0.03, Needs::default());
        assert!(!a.clock().heard() && a.clock().elapsed() == 0.03);
    }

    /// What the analysis costs a frame of the display at 50 a second, at
    /// the usual rates and with the most bands a scene asks onsets in. Run
    /// with `cargo test --release analysis_costs -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn analysis_costs() {
        for rate in [44_100u32, 48_000, 96_000, 192_000] {
            let step = rate as usize / 50;
            let sound: Vec<f32> = (0..FETCH + 500 * step)
                .map(|i| music(i * 48_000 / rate as usize))
                .collect();
            for layout in [None, Some(OnsetLayout::bands(128))] {
                let mut a = Analysis::new();
                let start = std::time::Instant::now();
                let mut frames = 0;
                for end in (FETCH..=sound.len()).step_by(step) {
                    let heard = Heard { rate, end: end as u64 };
                    a.feed(Some((&sound[end - FETCH..end], heard)), 0.02, Needs { onsets: layout, notes: false });
                    frames += 1;
                }
                let us = start.elapsed().as_secs_f64() * 1e6 / frames as f64;
                println!("{rate} Hz, onsets {:?}: {us:.0} us a frame", layout.map(|l| l.bands));
            }
        }
    }

    #[test]
    fn groups_take_their_loudest_band() {
        assert_eq!(grouped(&[0.1, 0.5, 0.2, 0.3], 2), [0.5, 0.3]);
        assert_eq!(grouped(&[0.1, 0.5], 2), [0.1, 0.5]);
        assert_eq!(grouped(&[], 2), [0.0, 0.0]);
        let p = Pulse::beat(0.8);
        assert_eq!((p.struck, p.kick), (Some(0.8), 0.8));
        assert_eq!(Pulse { since: 0.25, ..p }.kick_with(0.5), 0.3);
    }
}
