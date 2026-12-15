//! The analysis of the sound heard that every visualization reads: the
//! spectrum (`spectrum`), the beat and the notes starting in the bands
//! (`flux`), on the sound's own time line.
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
//!
//! The tempo and the beats of the bar (`tempo`) follow the beat's function
//! on the same steps; their beats, found ahead too, are held until heard
//! (`BeatInfo`, `rhythm`). `BeatInfo::hit` is the beat a scene that moves
//! on the beats of the bar takes: once the tempo is sure, an attack weighed
//! by how near it is to one, and a soft one on a beat without an attack.

pub mod notes;
#[cfg(test)]
mod bench;
pub mod flux;
pub mod onset;
pub mod spectrum;
pub mod tempo;

use std::collections::VecDeque;

use crate::audio::vis::Heard;
use flux::{Flux, Picker};
use notes::Notes;
use onset::KICK_S;
#[cfg(test)]
use onset::Onsets;
use spectrum::{Fft, N};
use tempo::Tempo;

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
/// The bands of the pulse's bass and level (`onset::bass_and_level`).
pub const BEAT_BANDS: usize = 48;
/// The beats kept for `kick_at`, in seconds.
const BEATS_KEPT_S: f32 = 1.0;
/// The most time owed to a scene standing without new sound: a few of the
/// device clock's steps, so a pause owes it no jump when it plays on.
const UNSPENT_MOST: f32 = 0.05;
/// An attack off the beats of the bar, the tempo sure, counts this much
/// of its strength (`BeatInfo::hit`).
const OFF_BEAT: f32 = 0.6;
/// The strength of a beat of the bar heard without an attack on it.
const SOFT_BEAT: f32 = 0.4;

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

    /// The seconds heard since the last beat: with `struck`, how long
    /// before the end of the sound heard it was (the waveform's column).
    pub fn since(&self) -> f32 {
        self.since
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

/// The tempo and the beats of the bar as the scenes see them at a frame
/// (`tempo::Tempo`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BeatInfo {
    /// Beats a minute (0: none followed yet).
    pub bpm: f32,
    /// How sure the tempo and the beats are (0-1), and whether that is
    /// enough to go by (with some hysteresis).
    pub confidence: f32,
    pub locked: bool,
    /// From 0 at the last beat heard to 1 at the next.
    pub phase: f32,
    /// The seconds to the next beat (0 once it is due).
    pub next_in: f32,
    /// The beats heard since the tempo was followed anew.
    pub count: u32,
    /// A beat of the bar heard since the frame before.
    pub struck: bool,
    /// The beat for a scene moving on the beats of the bar: locked, an
    /// attack (`Pulse::struck`) on a beat of the bar at its strength and
    /// off one at `OFF_BEAT` of it, and a beat of the bar with no attack
    /// on it at `SOFT_BEAT`; not locked, the attack as it is.
    pub hit: Option<f32>,
}

impl BeatInfo {
    /// The swell the gentle scenes sway by: 1 on each beat of the bar,
    /// easing to 0 halfway to the next and back (a raised cosine of the
    /// phase); 0 while the tempo is unsure.
    pub fn swell(&self) -> f32 {
        if self.locked {
            0.5 + 0.5 * (std::f32::consts::TAU * self.phase).cos()
        } else {
            0.0
        }
    }

    /// How far into a bar of four beats the music is (0-1), the bars
    /// counted from where the tempo was followed anew (not the music's
    /// own downbeat, which is not known).
    pub fn bar(&self) -> f32 {
        ((self.count % 4) as f32 + self.phase.clamp(0.0, 1.0)) / 4.0
    }

    /// A kick following the beats of the bar: `was` faded over `fade_s`
    /// in `dt` seconds, raised to a hit's strength.
    pub fn kick(&self, was: f32, dt: f32, fade_s: f32) -> f32 {
        let fading = (was - dt / fade_s).max(0.0);
        self.hit.map_or(fading, |h| h.max(fading))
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
    /// The notes starting in the layout's groups (`flux::Starts`).
    layout: Option<OnsetLayout>,
    note_starts: Option<flux::Starts>,
    /// The notes started in the steps not heard yet: the step's end and
    /// each group's.
    coming_starts: VecDeque<(u64, Vec<f32>)>,
    /// The strongest note started in each group since the frame before.
    starts: Vec<f32>,
    pulse: Pulse,
    /// The tempo followed (`None` until the steps start) and the end of
    /// its first step; its beats not heard yet; the last heard.
    tempo: Option<Tempo>,
    tempo_from: u64,
    coming_rhythm: VecDeque<u64>,
    last_rhythm: Option<u64>,
    rhythm: BeatInfo,
    /// Where the last segment (a track, a place sought) starts, a step past
    /// it starting the tempo anew; and the frame the beats counted start
    /// anew at once it is heard.
    segment: u64,
    recount: Option<u64>,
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
            note_starts: None,
            coming_starts: VecDeque::new(),
            starts: Vec::new(),
            pulse: Pulse::default(),
            tempo: None,
            tempo_from: 0,
            coming_rhythm: VecDeque::new(),
            last_rhythm: None,
            rhythm: BeatInfo::default(),
            segment: 0,
            recount: None,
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
            self.note_starts = layout.map(|l| flux::Starts::new(l.bands, l.groups));
            self.coming_starts.clear();
        }
        self.starts.clear();
        self.starts.resize(layout.map_or(0, |l| l.groups), 0.0);
        self.pulse.struck = None;
        self.rhythm.struck = false;
        self.rhythm.hit = None;
        match (all, heard) {
            (Some((samples, h)), Some((heard, _))) => {
                self.steps(samples, h, ahead);
                self.strike(h);
                self.follow(h);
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

    /// The last segment (another track, gapless too, a place sought)
    /// starts at frame `at` of the tap's count: the tempo is followed anew
    /// from the step past it, the beats counted anew once it is heard.
    pub fn set_segment(&mut self, at: u64) {
        self.segment = at;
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
        self.coming_rhythm.clear();
        self.pulse.struck = None;
        self.rhythm.struck = false;
        self.rhythm.hit = None;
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
        let fine_s = fine as f32 / h.rate as f32;
        let tell = (TELL_S * h.rate as f32) as u64;
        let tell_steps = (TELL_S / fine_s).round() as i64;
        let mut next = self.next.unwrap_or(first);
        while next <= written {
            let at = (next - start) as usize;
            self.fft.magnitudes(&samples[at - N..at], &mut self.step);
            let flux = self.flux.feed(&self.step, h.rate, fine as usize);
            let value = flux::beat_function(&flux);
            // A segment started since the tempo did: what came before is
            // another track's (or another place's) tempo.
            if self.tempo.is_some() && self.segment > self.tempo_from && next >= self.segment {
                self.tempo = None;
                let at = self.segment;
                self.coming_rhythm.retain(|&b| b < at);
                self.recount = Some(at);
            }
            if self.tempo.is_none() {
                self.tempo = Some(Tempo::new(fine_s));
                self.tempo_from = next;
            }
            let tempo = self.tempo.as_mut().expect("made");
            if tempo.feed(value) && !warming {
                self.coming_rhythm.push_back(next);
            }
            if let Some(strength) = self.picker.feed(value, fine_s) {
                tempo.attack(tell_steps);
                if !warming {
                    self.coming.push_back((next.saturating_sub(tell), strength));
                }
            }
            if let Some(s) = &mut self.note_starts {
                let starts = s.feed(&self.flux, fine_s);
                if !warming && starts.iter().any(|&s| s > 0.0) {
                    self.coming_starts.push_back((next.saturating_sub(tell), starts));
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

    /// The beats of the bar heard by now (`h.end`) struck, and what the
    /// scenes see of the tempo (`rhythm`).
    fn follow(&mut self, h: Heard) {
        let attack = self.pulse.struck;
        let mut struck = false;
        let recount = self.recount.filter(|&at| at <= h.end);
        while let Some(&at) = self.coming_rhythm.front()
            && at <= h.end
        {
            // (Those past a segment's start were dropped when the tempo
            // started anew there, and the new one tells none for seconds.)
            self.coming_rhythm.pop_front();
            self.last_rhythm = Some(at);
            self.rhythm.count += 1;
            struck = true;
        }
        if recount.is_some() {
            self.recount = None;
            self.last_rhythm = None;
            self.rhythm.count = 0;
        } else if self.recount.is_some() {
            // The tempo started anew at a segment ahead, not heard yet: the
            // last one's stands until it is.
            self.rhythm.struck = struck;
            self.rhythm.hit = attack;
            return;
        }
        let Some(tempo) = &self.tempo else { return };
        let fine = ((h.rate as f32 * flux::FINE_S).round() as u64).max(1);
        let next = self.coming_rhythm.front().copied().or_else(|| {
            tempo.next_step().map(|s| self.tempo_from.saturating_add_signed(s * fine as i64))
        });
        let rate = h.rate as f32;
        let r = &mut self.rhythm;
        r.bpm = if next.is_some() { tempo.bpm() } else { 0.0 };
        r.confidence = tempo.confidence();
        r.locked = tempo.locked() && next.is_some();
        r.struck = struck;
        r.next_in = next.map_or(0.0, |n| n.saturating_sub(h.end) as f32 / rate);
        r.phase = match (self.last_rhythm, next) {
            (Some(last), Some(next)) if next > last => ((h.end.saturating_sub(last)) as f32 / (next - last) as f32).min(1.0),
            _ => 0.0,
        };
        r.hit = if !r.locked {
            attack
        } else if let Some(strength) = attack {
            // How near the beats of the bar, the last heard and the next.
            let since = self.last_rhythm.map_or(f32::MAX, |l| h.end.saturating_sub(l) as f32 / rate);
            let on = since.min(r.next_in) <= tempo::NEAR_S;
            Some(if on { strength } else { strength * OFF_BEAT })
        } else if struck {
            // No attack on it, before (struck already) or after (found ahead).
            let near = (tempo::NEAR_S * rate) as u64;
            let at = self.last_rhythm.unwrap_or(h.end);
            let before = self.beats.iter().any(|&(b, _)| b + near >= at && b <= at);
            let after = self.coming.iter().any(|&(b, _)| b <= at + near);
            (!before && !after).then_some(SOFT_BEAT)
        } else {
            None
        };
    }

    /// The detectors start again: the steps next only set their means.
    fn restart(&mut self) {
        self.note_starts = self.layout.map(|l| flux::Starts::new(l.bands, l.groups));
        self.flux = Flux::default();
        self.picker = Picker::default();
        self.coming.clear();
        self.coming_starts.clear();
        self.beats.clear();
        self.tempo = None;
        self.coming_rhythm.clear();
        self.last_rhythm = None;
        self.rhythm = BeatInfo::default();
        self.recount = None;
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

    /// The tempo and the beats of the bar heard (`BeatInfo`).
    pub fn rhythm(&self) -> BeatInfo {
        self.rhythm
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
#[cfg(test)]
pub fn grouped(levels: &[f32], groups: usize) -> Vec<f32> {
    let n = levels.len();
    if groups == n {
        return levels.to_vec();
    }
    (0..groups)
        .map(|g| if n == 0 { 0.0 } else { levels[group_bands(g, n, groups)].iter().copied().fold(0.0, f32::max) })
        .collect()
}

/// The bands of group `g` of `bands` gathered into `groups` (`bands` > 0).
fn group_bands(g: usize, bands: usize, groups: usize) -> std::ops::Range<usize> {
    let a = (g * bands / groups).min(bands - 1);
    a..((g + 1) * bands / groups).clamp(a + 1, bands)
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
    fn the_swell_the_bar_and_the_kick_follow_the_beats() {
        let at = |phase: f32, count: u32, hit: Option<f32>| BeatInfo {
            bpm: 120.0,
            locked: true,
            phase,
            count,
            hit,
            ..BeatInfo::default()
        };
        assert!((at(0.0, 0, None).swell() - 1.0).abs() < 1e-6);
        assert!(at(0.5, 0, None).swell() < 1e-6);
        assert!(at(0.25, 0, None).swell() > 0.4 && at(0.25, 0, None).swell() < 0.6);
        assert_eq!(BeatInfo { locked: false, ..at(0.0, 0, None) }.swell(), 0.0);
        assert_eq!(at(0.0, 4, None).bar(), 0.0);
        assert!((at(0.5, 6, None).bar() - 0.625).abs() < 1e-6);
        assert!(at(1.0, 3, None).bar() <= 1.0);
        assert_eq!(at(0.3, 0, Some(0.8)).kick(0.5, 0.1, 0.5), 0.8);
        assert!((at(0.3, 0, None).kick(0.5, 0.1, 0.5) - 0.3).abs() < 1e-6);
        assert_eq!(at(0.3, 0, None).kick(0.1, 0.1, 0.5), 0.0);
    }

    /// The made-up music, 125 a minute, looked into 60 ms ahead: the tempo
    /// followed and sure within 8 s, the beats of the bar heard on the
    /// kicks (each 480 ms) give or take 25 ms, the phase and the time to
    /// the next beat between them; nothing heard, it starts anew.
    #[test]
    fn the_tempo_and_the_beats_of_the_bar_follow_the_music() {
        let sound: Vec<_> = (0..48_000 * 14).map(music).collect();
        let ahead = 2880;
        let mut a = Analysis::new();
        let (mut struck, mut hits, mut phases) = (Vec::new(), Vec::new(), Vec::new());
        for end in (FETCH..=sound.len() - ahead).step_by(960) {
            let heard = Heard { rate: 48_000, end: end as u64 };
            a.feed_ahead(Some((&sound[end - FETCH..end + ahead], heard)), ahead, 0.02, Needs::default());
            let r = a.rhythm();
            if end > 48_000 * 8 {
                assert!(r.locked && (r.bpm - 125.0).abs() <= 2.0, "{end}: {r:?}");
                assert!((0.0..=1.0).contains(&r.phase) && r.next_in <= 0.5, "{r:?}");
                phases.push(r.phase);
                if r.struck {
                    struck.push(end);
                }
                if let Some(h) = r.hit {
                    hits.push((end, h));
                }
            }
        }
        assert!(struck.len() >= 11, "{struck:?}");
        for &end in &struck {
            let off = (end as i64 + 11_520) % 23_040 - 11_520;
            assert!(off.abs() <= 1200 + 960, "{end}: {off}");
        }
        // The kicks are on the beats: a hit at an attack's full strength
        // within a frame or two of each (the attack's frame, not twice).
        for &end in &struck {
            assert!(hits.iter().any(|&(at, h)| at.abs_diff(end) <= 1920 && h >= 0.4), "{end}: {hits:?}");
        }
        assert!(hits.len() <= struck.len() + 2, "{hits:?}");
        // The phase goes from 0 to 1 between the beats.
        assert!(phases.iter().any(|&p| p < 0.1) && phases.iter().any(|&p| p > 0.9));
        a.feed(None, 0.02, Needs::default());
        assert_eq!(a.rhythm(), BeatInfo::default());
    }

    /// A segment starting (another track, a place sought) at 10 s: the
    /// beats counted anew once it is heard, the tempo followed anew (none
    /// told while it warms), and sure again within 8 s.
    #[test]
    fn a_segment_starts_the_tempo_anew() {
        let sound: Vec<_> = (0..48_000 * 20).map(music).collect();
        let ahead = 2880;
        let boundary = 48_000 * 10;
        let mut a = Analysis::new();
        let mut seen = Vec::new();
        for end in (FETCH..=sound.len() - ahead).step_by(960) {
            if end + ahead >= boundary - 48_000 {
                a.set_segment(boundary as u64);
            }
            let heard = Heard { rate: 48_000, end: end as u64 };
            a.feed_ahead(Some((&sound[end - FETCH..end + ahead], heard)), ahead, 0.02, Needs::default());
            seen.push((end, a.rhythm()));
        }
        let at = |t: usize| seen.iter().find(|(end, _)| *end >= t).map(|&(_, r)| r).unwrap();
        let before = at(boundary - 960);
        assert!(before.locked && before.count >= 10, "{before:?}");
        let after = at(boundary + 960);
        assert!(after.count == 0 && !after.locked && after.bpm == 0.0, "{after:?}");
        assert!(seen.iter().filter(|(end, _)| (boundary..boundary + 48_000 * 2).contains(end)).all(|(_, r)| !r.struck));
        let again = at(boundary + 48_000 * 8);
        assert!(again.locked && (again.bpm - 125.0).abs() <= 2.0 && again.count > 0, "{again:?}");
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

    /// The notes started in `layout` playing `sound` at 48 kHz, looking
    /// `AHEAD_S` ahead, at frames of 10 ms: the frame's end in seconds
    /// and each group's.
    fn starts_ahead(sound: &[f32], layout: OnsetLayout) -> Vec<(f32, Vec<f32>)> {
        let ahead = (AHEAD_S * 48_000.0) as usize;
        let step = 480;
        let mut a = Analysis::new();
        let mut out = Vec::new();
        let needs = Needs { onsets: Some(layout), notes: false };
        for end in (FETCH..sound.len() - ahead).step_by(step) {
            let heard = Heard { rate: 48_000, end: end as u64 };
            a.feed_ahead(Some((&sound[end - FETCH..end + ahead], heard)), ahead, step as f32 / 48_000.0, needs);
            if a.starts().iter().any(|&s| s > 0.0) {
                out.push((end as f32 / 48_000.0, a.starts().to_vec()));
            }
        }
        out
    }

    /// The notes started after `from` seconds, counted in every group.
    fn started_after(starts: &[(f32, Vec<f32>)], from: f32) -> usize {
        starts.iter().filter(|(at, _)| *at > from).map(|(_, v)| v.iter().filter(|&&x| x > 0.0).count()).sum()
    }

    /// A plucked note: four harmonics fading, `t` seconds after it starts.
    fn pluck(f: f32, t: f32) -> f32 {
        if t < 0.0 {
            return 0.0;
        }
        let tone: f32 = (1..=4).map(|k| (std::f32::consts::TAU * f * k as f32 * t).sin() / k as f32).sum();
        tone * (-3.0 * t).exp() * (1.0 - (-t / 0.002).exp())
    }

    /// The group of `bands` in `groups` a frequency's band is in.
    fn group_of(f: f32, bands: usize, groups: usize) -> usize {
        let ratio = spectrum::F_HI.min(48_000.0 * 0.45) / spectrum::F_LO;
        let b = ((bands as f32 * (f / spectrum::F_LO).ln() / ratio.ln()) as usize).min(bands - 1);
        (0..groups).find(|&g| group_bands(g, bands, groups).contains(&b)).expect("a group")
    }

    /// Plucked notes 0.2-0.45 s apart at 110-1760 Hz, ringing over each
    /// other: each starts in its fundamental's group, when it is heard
    /// (looking ahead; the levels' detector was 25-32 ms late, at 20 ms
    /// steps), and nothing starts between them. At -20 dB in 8 groups of
    /// 3 bands 30 of the 40 start there (the levels' detector: 39), at
    /// -40 dB hardly any (the levels': 5).
    #[test]
    fn notes_start_when_heard_in_their_groups() {
        let mut rng = 12345u32;
        let mut next = || {
            rng ^= rng << 13;
            rng ^= rng >> 17;
            rng ^= rng << 5;
            rng as f32 / u32::MAX as f32
        };
        let mut notes = Vec::new();
        let mut t = 0.5;
        while t < 14.0 {
            notes.push((t, 110.0 * 16f32.powf(next())));
            t += 0.2 + 0.25 * next();
        }
        let played: Vec<f32> = (0..48_000 * 15)
            .map(|i| {
                let x = i as f32 / 48_000.0;
                notes.iter().filter(|(s, _)| x >= *s && x < s + 2.0).map(|&(s, f)| pluck(f, x - s)).sum::<f32>() * 0.15
            })
            .collect();
        let near = |at: f32, s: f32| at >= s - 0.04 && at <= s + 0.1;
        for (layout, gain, least) in [
            (OnsetLayout::bands(24), 1.0f32, 38),
            (OnsetLayout::bands(24), 0.1, 38),
            (OnsetLayout { bands: 24, groups: 8 }, 1.0, 38),
        ] {
            let sound: Vec<f32> = played.iter().map(|x| x * gain).collect();
            let starts = starts_ahead(&sound, layout);
            let counted: Vec<_> = notes.iter().filter(|(s, _)| *s > 1.5 && *s < 14.0).collect();
            let mut lates: Vec<f32> = counted
                .iter()
                .filter_map(|&&(s, f)| {
                    let g = group_of(f, layout.bands, layout.groups);
                    starts.iter().find(|(at, v)| near(*at, s) && v[g] > 0.0).map(|(at, _)| (at - s) * 1000.0)
                })
                .collect();
            let what = format!("{}/{} at {gain}", layout.bands, layout.groups);
            assert!(lates.len() >= least, "{what}: {} of {}", lates.len(), counted.len());
            lates.sort_by(f32::total_cmp);
            let (median, last) = (lates[lates.len() / 2], lates[lates.len() * 9 / 10]);
            assert!(median.abs() <= 10.0 && last <= 15.0, "{what}: {lates:?}");
            let stray = starts.iter().filter(|(at, _)| *at > 1.5 && !notes.iter().any(|&(s, _)| near(*at, s))).count();
            assert_eq!(stray, 0, "{what}");
        }
    }

    /// What starts no note: a held note's vibrato (a semitone, 6 a second)
    /// starts few (52 in 6.7 s against the levels' 133: the flux of a
    /// band is its rise over its neighbours'), a note swelling over 2 s
    /// none, nor hiss at -60 and -45 dB; a note struck again every 0.15 s
    /// starts again, half the time (the levels' detector: never).
    #[test]
    fn a_vibrato_a_swell_and_hiss_start_few_notes_a_note_again_does() {
        let layout = OnsetLayout::bands(24);
        let tau = std::f32::consts::TAU;
        let vibrato: Vec<f32> = (0..48_000 * 8)
            .map(|i| {
                let x = i as f32 / 48_000.0 - 1.0;
                if x < 0.0 {
                    return 0.0;
                }
                let phase = tau * (440.0 * x - 440.0 * 0.06 / (tau * 6.0) * (tau * 6.0 * x).cos());
                (1..=4).map(|k| (phase * k as f32).sin() / k as f32).sum::<f32>() * 0.15
            })
            .collect();
        let held = started_after(&starts_ahead(&vibrato, layout), 1.3);
        assert!(held < 80, "{held}");
        let swell: Vec<f32> = (0..48_000 * 6)
            .map(|i| {
                let x = i as f32 / 48_000.0;
                let a = ((x - 1.0) / 2.0).clamp(0.0, 1.0);
                (1..=4).map(|k| (tau * 330.0 * k as f32 * x).sin() / k as f32).sum::<f32>() * 0.15 * a * a
            })
            .collect();
        assert_eq!(started_after(&starts_ahead(&swell, layout), 0.0), 0);
        for db in [-60.0f32, -45.0] {
            let hiss: Vec<f32> = (0..48_000 * 8).map(|i| music::music_noise(i) * 10f32.powf(db / 20.0)).collect();
            assert_eq!(started_after(&starts_ahead(&hiss, layout), 1.5), 0, "{db}");
        }
        let again: Vec<f32> = (0..48_000 * 6)
            .map(|i| {
                let x = i as f32 / 48_000.0 - 0.5;
                pluck(220.0, x - (x / 0.15).floor().max(0.0) * 0.15) * 0.15
            })
            .collect();
        let g = group_of(220.0, 24, 24);
        let struck = starts_ahead(&again, layout).iter().filter(|(at, v)| *at > 1.5 && v[g] > 0.0).count();
        assert!(struck >= 12, "{struck} of 29");
    }
}