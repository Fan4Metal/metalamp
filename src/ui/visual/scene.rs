//! The visualizations as scenes: each a `Scene` that takes the sound heard
//! (`Sound`: the clock, the samples and what the analysis found in them)
//! and paints itself, the visualizer (`visual::Visualizer`) holding the one
//! shown. A new visualization is a type implementing `Scene` (with a
//! `Beat` if it moves on the beat) and a line in `settings::visuals!`
//! where the menu should show it; the compiler then asks for its name
//! (`Visual::label`), its colours (`palette::scheme`) and its arm in
//! `scene_for`.

use std::any::Any;

use egui::{Painter, Rect, Vec2};

use crate::audio::analysis::notes::Notes;
use crate::audio::analysis::{Analysis, BeatInfo, Clock, Needs, Pulse};
use crate::audio::vis::Heard;
use crate::settings::Visual;

/// The sound heard at a frame of the display, as a scene sees it.
pub struct Sound<'a> {
    pub clock: Clock,
    /// The `FETCH` frames heard now and where they end (`None`: nothing is
    /// heard).
    pub heard: Option<(&'a [f32], Heard)>,
    /// The side of the frames heard, as many, for a scene that is
    /// `stereo` (`None`: not known, or nothing is heard).
    pub side: Option<&'a [f32]>,
    pub analysis: &'a Analysis,
}

impl<'a> Sound<'a> {
    /// The frames heard since the frame before, the last of the window,
    /// and their rate (`None`: nothing is heard).
    pub fn fresh(&self) -> Option<(&'a [f32], u32)> {
        self.heard.map(|(s, h)| (&s[s.len() - self.clock.new.min(s.len())..], h.rate))
    }

    /// The last `n` frames heard and their side (`None` when not known),
    /// `n` at most the window (`None`: nothing is heard).
    pub fn last(&self, n: usize) -> Option<(&'a [f32], Option<&'a [f32]>)> {
        self.heard.map(|(s, _)| {
            let n = n.min(s.len());
            (&s[s.len() - n..], self.side.map(|d| &d[d.len() - n..]))
        })
    }

    /// The levels of `bands` bands heard now (`None`: nothing is heard).
    pub fn levels(&self, bands: usize) -> Option<Vec<f32>> {
        self.heard.map(|_| self.analysis.levels(bands))
    }

    /// The levels of `bands` bands heard now and the seconds heard since
    /// the frame before (`None`: nothing is heard).
    pub fn levels_heard(&self, bands: usize) -> Option<(Vec<f32>, f32)> {
        self.levels(bands).map(|l| (l, self.clock.elapsed()))
    }

    /// The notes heard, worked out for a scene that asks for them
    /// (`Needs::notes`).
    pub fn notes(&self) -> &'a Notes {
        self.analysis.notes()
    }

    /// The beat (`Analysis::pulse`).
    pub fn pulse(&self) -> Pulse {
        self.analysis.pulse()
    }

    /// The tempo and the beats of the bar (`Analysis::rhythm`).
    pub fn rhythm(&self) -> BeatInfo {
        self.analysis.rhythm()
    }

    /// The notes started in each group of the scene's `Needs::onsets`
    /// since the frame before, as many as its groups (0: none).
    pub fn starts(&self, groups: usize) -> Vec<f32> {
        let mut starts = self.analysis.starts().to_vec();
        starts.resize(groups, 0.0);
        starts
    }
}

/// The beat a scene moves by: the analysis's beat (`pulse`: the attacks,
/// the bass and the level) and the tempo (`rhythm`), set each frame by
/// `hear`; while the tempo is sure and there is sound (`follow`), the
/// beats of the bar lead in the attacks' place (`struck`, `kick`). A
/// scene keeps one, calls `hear` in its `Scene::hear` and `follow` where
/// it moves on (a scene that never calls `follow` goes by the attacks);
/// its tests set `pulse` and `rhythm` as they please.
#[derive(Clone, Copy, Debug)]
pub struct Beat {
    pub pulse: Pulse,
    pub rhythm: BeatInfo,
    /// The kick fades in `fade_s`; `own`: also between the attacks
    /// (`Pulse::kick_with`), else there as the analysis fades it.
    fade_s: f32,
    own: bool,
    locked: bool,
    /// The beats of the bar's kick, fading (`pulse` is set anew each
    /// frame, so it is kept apart).
    kick: f32,
}

impl Default for Beat {
    fn default() -> Self {
        Self::new()
    }
}

impl Beat {
    /// The kick fading as the analysis's does (`onset::KICK_S`).
    pub fn new() -> Beat {
        Beat {
            pulse: Pulse::default(),
            rhythm: BeatInfo::default(),
            fade_s: crate::audio::analysis::onset::KICK_S,
            own: false,
            locked: false,
            kick: 0.0,
        }
    }

    /// The kick fading in the scene's own `fade_s` seconds.
    pub fn fading(fade_s: f32) -> Beat {
        Beat { fade_s, own: true, ..Beat::new() }
    }

    /// Takes the beat and the tempo heard at this frame.
    pub fn hear(&mut self, sound: &Sound) {
        self.pulse = sound.pulse();
        self.rhythm = sound.rhythm();
    }

    /// Moves on by `dt` seconds, `sounding` whether anything is heard:
    /// the beats of the bar lead while the tempo is sure.
    pub fn follow(&mut self, sounding: bool, dt: f32) {
        let r = &self.rhythm;
        self.locked = r.locked && r.bpm > 0.0 && sounding;
        self.kick = if self.locked { r.kick(self.kick, dt, self.fade_s) } else { 0.0 };
    }

    /// The beats of the bar lead (as of the last `follow`).
    pub fn locked(&self) -> bool {
        self.locked
    }

    /// A beat since the frame before and its strength: locked,
    /// `BeatInfo::hit`; else the attack (`Pulse::struck`).
    pub fn struck(&self) -> Option<f32> {
        if self.locked { self.rhythm.hit } else { self.pulse.struck }
    }

    /// The last beat's strength, fading.
    pub fn kick(&self) -> f32 {
        if self.locked {
            self.kick
        } else if self.own {
            self.pulse.kick_with(self.fade_s)
        } else {
            self.pulse.kick
        }
    }

    /// The swell on the beats of the bar (`BeatInfo::swell`), 0 unless
    /// locked.
    pub fn swell(&self) -> f32 {
        if self.locked { self.rhythm.swell() } else { 0.0 }
    }

    /// A beat of the bar starting a bar of four, locked.
    pub fn downbeat(&self) -> bool {
        self.locked && self.rhythm.struck && self.rhythm.count.is_multiple_of(4)
    }
}

/// The rows of a history (columns, lines) owed to it as the sound is heard:
/// those of the frames heard, the fractions carried on; nothing heard,
/// silent ones by the clock while it still shows something.
#[derive(Default)]
pub struct Roll {
    /// The share of the next row owed while sound is heard.
    pub owed: f32,
    /// The share of the next silent row owed while nothing is heard.
    pub idle: f32,
}

impl Roll {
    /// The rows of `period` seconds due now: those of the `new` frames
    /// heard at `rate`; nothing heard (`rate` 0), silent ones for the
    /// frame's `dt` while something is still `shown`, else `None`: the
    /// history goes.
    pub fn due(&mut self, rate: u32, new: usize, period: f32, dt: f32, shown: bool) -> Option<usize> {
        if rate > 0 {
            self.idle = 0.0;
            self.owed += new as f32 / (rate as f32 * period);
            let due = self.owed as usize;
            self.owed -= due as f32;
            Some(due)
        } else if shown {
            self.idle += dt / period;
            let due = self.idle as usize;
            self.idle -= due as f32;
            Some(due)
        } else {
            None
        }
    }

    /// The share of the next row due, sound `heard` or not: how far the
    /// rows shown have moved on to their next places.
    pub fn part(&self, heard: bool) -> f32 {
        if heard { self.owed } else { self.idle }
    }
}

/// A visualization.
pub trait Scene: Any {
    /// What the scene wants of the analysis, for a display of `size`.
    fn needs(&self, _size: Vec2) -> Needs {
        Needs::default()
    }

    /// The scene wants the side of the samples heard (`Sound::side`).
    fn stereo(&self) -> bool {
        false
    }

    /// Moves on with the sound heard at this frame, for a display of
    /// `size`.
    fn hear(&mut self, sound: &Sound, size: Vec2);

    /// Paints the scene in `rect`.
    fn paint(&mut self, painter: &Painter, rect: Rect);

    /// Something still shows: keep repainting.
    fn active(&self) -> bool;
}

/// The scene of `visual`.
pub fn scene_for(visual: Visual) -> Box<dyn Scene> {
    use super::*;
    match visual {
        Visual::Aurora => Box::new(aurora::Aurora::new()),
        Visual::Battle => Box::new(battle::Battle::new()),
        Visual::Chroma => Box::new(staff::Staff::default()),
        Visual::Cloth => Box::new(cloth::Cloth::new()),
        Visual::Disco => Box::new(disco::Disco::new()),
        Visual::Fire => Box::new(fire::Fire::new()),
        Visual::Goniometer => Box::new(goniometer::Goniometer::new()),
        Visual::Fireworks => Box::new(fireworks::Fireworks::new()),
        Visual::Harp => Box::new(harp::Harp::new()),
        Visual::Hyperspace => Box::new(hyperspace::Hyperspace::new()),
        Visual::Lightning => Box::new(lightning::Lightning::new()),
        Visual::Piano => Box::new(piano::Piano::default()),
        Visual::Ribbons => Box::new(ribbons::Ribbons::new()),
        Visual::Ripples => Box::new(ripples::Ripples::new()),
        Visual::Sand => Box::new(sand::Sand::default()),
        Visual::Marble => Box::new(marble::Marble::poured()),
        Visual::NewYear => Box::new(new_year::NewYear::new()),
        Visual::Spring => Box::new(spring::Spring::new()),
        Visual::Summer => Box::new(summer::Summer::new()),
        Visual::Autumn => Box::new(autumn::Autumn::new()),
        Visual::Scope => Box::new(scope::Scope::default()),
        Visual::StarGate => Box::new(star_gate::StarGate::new()),
        Visual::Strata => Box::new(strata::Strata::new()),
        Visual::Strings => Box::new(strings::Strings::new()),
        Visual::Synthwave => Box::new(synthwave::Synthwave::new()),
        Visual::Vortex => Box::new(vortex::Vortex::new()),
        Visual::Wings => Box::new(wings::Wings::new()),
        Visual::Waveform => Box::new(waveform::Waveform::default()),
        Visual::Spectrum | Visual::Led | Visual::Curve | Visual::Mirror => {
            Box::new(spectrum::Spectrum::new(visual))
        }
        Visual::Ridges => Box::new(ridges::Ridges::default()),
        Visual::Spectrogram => Box::new(spectrogram::Spectrogram::default()),
        Visual::Off => Box::new(logo::Logo::default()),
    }
}
