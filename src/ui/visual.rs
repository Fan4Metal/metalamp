//! The player bar's display: one of the visualizations (`Visual`, a
//! setting), chosen by the right button on it, the next one by a click.
//! All of them are fed the samples heard at this moment (`audio::vis::Tap`,
//! mid and, for stereo displays, side): the spectrum analyzer (`spectrum`)
//! as bars, LEDs, a curve or left and right about the middle line; ridges
//! (the analyzer's levels across the display every
//! 50 ms, the newest line in front at the bottom and the older ones
//! behind it, higher, narrower and fainter, each hiding what is behind
//! it, as the cover of "Unknown Pleasures"); a waveform rolling from the
//! right as DJ software draws a track (`waveform`: the bass, the middle
//! and the treble as layers of their own colours), an oscilloscope (`scope`:
//! 25 ms of the wave as a tube's trace with an afterglow, held still on a
//! tone), a spectrogram (the analyzer's bands as a column of colours
//! every 20 ms, the loud ones bright, rolling left out of the live
//! spectrum drawn as bars on the right; brighter on the beats), three
//! scenes: a
//! synthwave flight (`synthwave`) and lightning striking on the beats
//! (`lightning`) of the analyzer's levels, a vortex of the waves heard
//! (`vortex`, a picture with feedback as MilkDrop's), strata (`strata`:
//! a string per band held at a nut on the left, the levels running right
//! along them as vibrating swells, plucked by the beats), and
//! the notes (`notes`): the twelve pitch classes as trails (a chromagram)
//! or a piano's keys lit by their notes with a bar over each. The
//! waveform, the ridges, the strata and the spectrogram count the frames
//! heard since the frame before (the tap's `end`), so they roll with the
//! sound, whatever the frame rate; paused, they stand; stopped, they roll
//! silence until they are empty. None ("No visualization"), the display shows the app icon
//! and the name, and the app repaints only as the time needs; switched
//! off in the settings, nothing is painted (`player_bar::visual_display`).

use std::collections::VecDeque;
use std::time::Instant;

use egui::epaint::PathStroke;
use egui::{
    Align2, Color32, ColorImage, FontId, Mesh, Painter, Pos2, Rect, Shape, Stroke, TextureOptions,
    Vec2, pos2,
};

use crate::audio::vis::Heard;
use crate::palette;
use crate::settings::Visual;
use crate::ui::aurora::{self, Aurora};
use crate::audio::analysis::onset::Beat;
use super::draw::level_at;
use crate::ui::cloth::{self, Cloth};
use crate::ui::fire::{self, Fire};
use crate::ui::goniometer::Goniometer;
use crate::ui::harp::Harp;
use crate::ui::hyperspace::{self, Hyperspace};
use crate::ui::lightning::{self, Lightning};
use crate::ui::notes::{self, Notes};
use crate::ui::ribbons::{self, Ribbons};
use crate::ui::ripples::{self, Ripples};
use crate::ui::sand::{self, Sand};
use crate::ui::scope::Scope;
use crate::ui::fireworks::{self, Fireworks};
use crate::ui::spectrum::{self, Analyzer};
use crate::ui::strata::Strata;
use crate::ui::strings::Strings;
use crate::ui::synthwave::{self, Synthwave};
use crate::ui::vortex::{self, Vortex};
use crate::ui::waveform::{self, Waveform};

/// The frames asked of the tap each frame: the analyzer's window, and
/// what is heard between two frames at 50 frames a second up to 192 kHz.
pub const FETCH: usize = 8192;
/// The most time owed to a scene standing without new sound: a few of the
/// device clock's steps, so a pause owes it no jump when it plays on.
const UNSPENT_MOST: f32 = 0.05;

/// The time a scene that stands while nothing new is heard (paused) moves
/// by in a frame of `dt`: a frame that hears nothing new (`waiting`) keeps
/// its time in `unspent`, and the next one that hears something takes it.
/// The device's clock moves every 10 ms or so, and the frames the pointer
/// asks for between its steps were time lost, the scene slowing while the
/// pointer moved.
fn spend(unspent: &mut f32, waiting: bool, dt: f32) -> f32 {
    if waiting {
        *unspent = (*unspent + dt).min(UNSPENT_MOST);
        dt
    } else {
        (dt + std::mem::take(unspent)).min(0.1)
    }
}
/// The time of a column of the spectrogram, and its width in points.
const COLUMN_S: f32 = 0.02;
const GRAM_PITCH: f32 = 2.0;
/// The spectrogram's colours: a level's place among the ground, the
/// analyzer's foot, its top and its peaks.
const GRAM_STOPS: [f32; 4] = [0.0, 0.4, 0.75, 1.0];
const GRAM_CONTRAST: f32 = 1.62;
/// The last 3.2 seconds of notes stream up from their names.
const NOTE_STEP: f32 = 0.04;
const NOTE_ROWS: usize = 80;
/// The spectrogram's live spectrum on the right (the bands now, as bars
/// from the history's edge, which it flows out of): its share of the
/// width (within `GRAM_EMITTER`), rows a bar (one of them a gap), the
/// bars falling the whole way in `GRAM_FALL_S`, their peaks held
/// `GRAM_HOLD_S` and falling in `GRAM_PEAK_FALL_S`.
const GRAM_EMITTER_SHARE: f32 = 0.09;
const GRAM_EMITTER: [f32; 2] = [20.0, 64.0];
const GRAM_BAR: usize = 3;
const GRAM_FALL_S: f32 = 0.5;
const GRAM_HOLD_S: f32 = 0.4;
const GRAM_PEAK_FALL_S: f32 = 0.9;
/// A beat (`onset::Beat`) brightens the columns written while its kick
/// lasts by this share, and lights the live spectrum.
const GRAM_KICK: f32 = 0.25;
/// The share of the history's width on the left over which it fades.
const GRAM_FADE: f32 = 0.2;
/// The ridges: a line every `RIDGE_S`, points across every `RIDGE_PITCH`,
/// a line every `RIDGE_SPACING` points of height; the front line's height
/// as a share of the display's, the levels raised to `RIDGE_POWER` (music
/// fills the upper half of the analyzer's range), the share of the width
/// at each end that slopes down to the base line, and how much narrower,
/// lower and fainter the line furthest back is.
const RIDGE_S: f32 = 0.05;
const RIDGE_PITCH: f32 = 4.0;
const RIDGE_SPACING: f32 = 4.5;
const RIDGE_HEIGHT: f32 = 0.5;
const RIDGE_POWER: f32 = 2.0;
const RIDGE_EDGE: f32 = 0.12;
const RIDGE_NARROWER: f32 = 0.3;
const RIDGE_LOWER: f32 = 0.35;
const RIDGE_FAINTER: f32 = 0.75;
/// The piano's white keys are at least this wide; the keys take this
/// share of the height, under the bars; a black key's width and length
/// as shares of a white one's; a key's level from which it starts to
/// light, and over which share of the scale it lights fully.
const PIANO_WHITE: f32 = 9.0;
const PIANO_KEYS: f32 = 0.5;
const PIANO_BLACK_WIDTH: f32 = 0.6;
const PIANO_BLACK_LENGTH: f32 = 0.62;
const PIANO_LIGHT_FROM: f32 = 0.35;
const PIANO_LIGHT_SPAN: f32 = 0.4;

pub struct Visualizer {
    analyzer: Analyzer,
    notes: Notes,
    chroma: VecDeque<[f32; 12]>,
    lightning: Lightning,
    synthwave: Synthwave,
    vortex: Vortex,
    fire: Fire,
    fireworks: Fireworks,
    hyperspace: Hyperspace,
    aurora: Aurora,
    cloth: Cloth,
    ripples: Ripples,
    sand: Sand,
    ribbons: Ribbons,
    goniometer: Goniometer,
    strings: Strings,
    harp: Harp,
    /// The ridges' lines, oldest first: the levels across, the lowest
    /// band first.
    ridges: VecDeque<Vec<f32>>,
    /// The ridges' line heard now (the front one, not kept yet), and the
    /// share of the way the lines have moved on to their next places.
    ridge_live: Vec<f32>,
    ridge_moved: f32,
    strata: Strata,
    /// Columns (or lines) owed to the history shown (fractions carried
    /// on).
    owed: f32,
    waveform: Waveform,
    /// The spectrogram's columns, oldest first: the bands' levels, the
    /// lowest band first.
    gram: VecDeque<Vec<f32>>,
    gram_texture: Option<egui::TextureHandle>,
    /// What the texture shows: changed columns, colours or width make it
    /// anew.
    gram_drawn: Option<(u64, palette::VisualPalette, Color32, usize)>,
    gram_count: u64,
    /// The spectrogram's beat, its live spectrum and the live peaks (level,
    /// time left held).
    gram_beat: Beat,
    gram_live: Vec<f32>,
    gram_peaks: Vec<(f32, f32)>,
    scope: Scope,
    /// The tap's end at the frame before (`None`: nothing heard then).
    end: Option<u64>,
    /// Silence owed while nothing is heard, in seconds.
    idle: f32,
    /// The time of frames that heard nothing new while playing, owed to
    /// the scenes that stand without it (`UNSPENT_MOST` at most).
    unspent: f32,
    last: Instant,
    shown: Visual,
    /// The app icon shown while off.
    icon: Option<egui::TextureHandle>,
}

impl Default for Visualizer {
    fn default() -> Self {
        Self::new()
    }
}

impl Visualizer {
    pub fn new() -> Visualizer {
        Visualizer {
            analyzer: Analyzer::new(),
            notes: Notes::new(),
            chroma: VecDeque::new(),
            lightning: Lightning::new(),
            synthwave: Synthwave::new(),
            vortex: Vortex::new(),
            fire: Fire::new(),
            fireworks: Fireworks::new(),
            hyperspace: Hyperspace::new(),
            aurora: Aurora::new(),
            cloth: Cloth::new(),
            ripples: Ripples::new(),
            sand: Sand::default(),
            ribbons: Ribbons::new(),
            goniometer: Goniometer::new(),
            strings: Strings::new(),
            harp: Harp::new(),
            ridges: VecDeque::new(),
            ridge_live: Vec::new(),
            ridge_moved: 0.0,
            strata: Strata::new(),
            owed: 0.0,
            waveform: Waveform::default(),
            gram: VecDeque::new(),
            gram_texture: None,
            gram_drawn: None,
            gram_count: 0,
            gram_beat: Beat::default(),
            gram_live: Vec::new(),
            gram_peaks: Vec::new(),
            scope: Scope::default(),
            end: None,
            idle: 0.0,
            unspent: 0.0,
            last: Instant::now(),
            shown: Visual::default(),
            icon: None,
        }
    }

    /// Moves `visual` on with the `FETCH` frames heard now (`None`:
    /// nothing is heard) and, for the stereo displays, their side,
    /// for a display of `size` (`None`: none shown).
    pub fn feed(
        &mut self,
        visual: Visual,
        heard: Option<(&[f32], Heard)>,
        side: Option<&[f32]>,
        size: Option<Vec2>,
    ) {
        let now = Instant::now();
        let dt = now.duration_since(self.last).as_secs_f32().min(0.1);
        self.last = now;
        if visual != self.shown {
            // Another one: the last one's state goes.
            *self = Visualizer {
                gram_texture: self.gram_texture.take(),
                icon: self.icon.take(),
                shown: visual,
                last: now,
                ..Visualizer::new()
            };
        }
        let heard = heard.filter(|(s, h)| s.len() >= spectrum::N && h.rate > 0);
        // The frames new since the frame before.
        let new = match (heard, self.end) {
            (Some((s, h)), Some(end)) if h.end >= end => ((h.end - end) as usize).min(s.len()),
            _ => 0,
        };
        self.end = heard.map(|(_, h)| h.end);
        let dt_heard = spend(&mut self.unspent, heard.is_some() && new == 0, dt);
        let Some(size) = size else {
            return;
        };
        let rate = heard.map_or(0, |(_, h)| h.rate);
        let elapsed = if rate == 0 { dt } else { new as f32 / rate as f32 };
        match visual {
            Visual::Mirror => {
                let mid = heard.map(|(s, _)| &s[s.len() - spectrum::N..]);
                let side = side.filter(|d| heard.is_some_and(|(s, _)| d.len() == s.len()))
                    .map(|d| &d[d.len() - spectrum::N..]);
                let bands = Analyzer::bands_for(size.x, spectrum::BAR_PITCH);
                self.analyzer.feed_mirror(mid, side, rate, bands, elapsed);
            }
            Visual::Spectrum | Visual::Led | Visual::Curve => {
                let window = heard.map(|(s, _)| &s[s.len() - spectrum::N..]);
                let bands = match visual {
                    Visual::Led => Analyzer::bands_for(size.x, spectrum::LED_PITCH),
                    Visual::Curve => Analyzer::bands_for(size.x, spectrum::CURVE_PITCH),
                    _ => Analyzer::bands_for(size.x, spectrum::BAR_PITCH),
                };
                self.analyzer.feed(window, rate, bands);
            }
            Visual::Lightning => {
                let levels = heard.map(|(s, h)| {
                    self.analyzer
                        .levels(&s[s.len() - spectrum::N..], h.rate, lightning::BANDS)
                });
                self.lightning.feed(levels.as_deref(), new > 0, dt_heard, size);
            }
            Visual::Synthwave => {
                let row = heard.map(|(s, h)| {
                    let levels =
                        self.analyzer
                            .levels(&s[s.len() - spectrum::N..], h.rate, synthwave::BANDS);
                    (smoothed(&levels), new as f32 / h.rate as f32)
                });
                self.synthwave.feed(row, dt);
            }
            Visual::Vortex => {
                let heard = heard.map(|(s, h)| {
                    let levels =
                        self.analyzer
                            .levels(&s[s.len() - spectrum::N..], h.rate, vortex::BANDS);
                    let span = ((h.rate as f32 * vortex::WAVE_S) as usize).clamp(16, s.len());
                    let side = side
                        .filter(|d| d.len() == s.len())
                        .map(|d| &d[d.len() - span..]);
                    (&s[s.len() - span..], side, levels)
                });
                let heard = heard.as_ref().map(|(wave, side, levels)| vortex::Sound {
                    wave,
                    side: *side,
                    levels,
                });
                self.vortex.feed(heard, new > 0, dt_heard, size);
            }
            Visual::Chroma | Visual::Piano | Visual::Strings | Visual::Sand => {
                let window = heard
                    .filter(|(s, _)| s.len() >= notes::N)
                    .map(|(s, _)| &s[s.len() - notes::N..]);
                self.notes.feed(window, rate, elapsed);
                if visual == Visual::Sand {
                    let levels = heard.map(|(s, h)| {
                        self.analyzer.levels(&s[s.len() - spectrum::N..], h.rate, sand::BANDS)
                    });
                    let sound = levels.as_deref().map(|l| (l, &self.notes.chroma));
                    self.sand.feed(sound, elapsed, size);
                }
                if visual == Visual::Chroma {
                    let shown = heard.is_some() || self.notes.active()
                        || self.chroma.iter().flatten().any(|&v| v > 0.0);
                    match self.due(rate, new, NOTE_STEP, dt, shown) {
                        Some(due) => {
                            for _ in 0..due.min(NOTE_ROWS) {
                                if self.chroma.len() == NOTE_ROWS {
                                    self.chroma.pop_front();
                                }
                                self.chroma.push_back(self.notes.chroma);
                            }
                        }
                        None => self.chroma.clear(),
                    }
                }
                if visual == Visual::Strings {
                    self.strings
                        .feed(&self.notes.keys, heard.is_none() || new > 0, dt_heard, size.x);
                }
            }
            Visual::Fire | Visual::Fireworks | Visual::Hyperspace | Visual::Aurora => {
                let bands = match visual {
                    Visual::Fire => fire::BANDS,
                    Visual::Fireworks => fireworks::BANDS,
                    Visual::Hyperspace => hyperspace::BANDS,
                    _ => aurora::BANDS,
                };
                let levels = heard.map(|(s, h)| {
                    self.analyzer
                        .levels(&s[s.len() - spectrum::N..], h.rate, bands)
                });
                let levels = levels.as_deref();
                let moved = new > 0;
                match visual {
                    Visual::Fire => self.fire.feed(levels, moved, dt_heard, size),
                    Visual::Fireworks => self.fireworks.feed(levels, moved, dt_heard, size),
                    Visual::Hyperspace => self.hyperspace.feed(levels, moved, dt_heard, size),
                    _ => self.aurora.feed(levels.map(smoothed).as_deref(), moved, dt_heard),
                }
            }
            Visual::Goniometer => {
                let both = heard
                    .zip(side)
                    .filter(|((s, _), side)| s.len() == side.len());
                let fresh = both.map(|((s, _), side)| {
                    let n = new.min(s.len());
                    (&s[s.len() - n..], &side[side.len() - n..])
                });
                self.goniometer.feed(fresh, new > 0, dt_heard, size);
            }
            Visual::Ridges => {
                let cap = ridge_lines(size.y);
                let points = ((size.x / RIDGE_PITCH) as usize).clamp(24, 160);
                if self.ridges.front().is_some_and(|l| l.len() != points) {
                    self.ridges.clear();
                }
                let shown = self.ridges.iter().any(|l| l.iter().any(|&v| v > 0.0));
                // The line heard now, every frame: the front one, coming
                // up into its place until it is kept.
                let line = match heard {
                    Some((s, h)) => smoothed(&self.analyzer.levels(
                        &s[s.len() - spectrum::N..],
                        h.rate,
                        points,
                    )),
                    None => vec![0.0; points],
                };
                match self.due(rate, new, RIDGE_S, dt, shown) {
                    Some(due) => {
                        for _ in 0..due.min(cap) {
                            self.ridges.push_back(line.clone());
                        }
                        while self.ridges.len() > cap {
                            self.ridges.pop_front();
                        }
                        // How far the lines have moved on to their next
                        // places.
                        self.ridge_moved = if rate > 0 { self.owed } else { self.idle };
                        self.ridge_live = line;
                    }
                    None => {
                        self.ridges.clear();
                        self.ridge_live.clear();
                        self.ridge_moved = 0.0;
                    }
                }
            }
            Visual::Harp => {
                let bands = Harp::strings(size.x);
                let levels = heard.map(|(s, h)| {
                    let levels = self
                        .analyzer
                        .levels(&s[s.len() - spectrum::N..], h.rate, bands);
                    (levels, new as f32 / h.rate as f32)
                });
                let heard = levels.as_ref().map(|(l, seconds)| (l.as_slice(), *seconds));
                self.harp.feed(heard, dt, size.x);
            }
            Visual::Ribbons => {
                let levels = heard.map(|(s, h)| {
                    let levels =
                        self.analyzer
                            .levels(&s[s.len() - spectrum::N..], h.rate, ribbons::BANDS);
                    (levels, new as f32 / h.rate as f32)
                });
                let heard = levels.as_ref().map(|(l, seconds)| (l.as_slice(), *seconds));
                self.ribbons.feed(heard, dt, size.x);
            }
            Visual::Ripples => {
                let levels = heard.map(|(s, h)| {
                    let levels =
                        self.analyzer
                            .levels(&s[s.len() - spectrum::N..], h.rate, ripples::BANDS);
                    (levels, new as f32 / h.rate as f32)
                });
                let heard = levels.as_ref().map(|(l, seconds)| (l.as_slice(), *seconds));
                self.ripples.feed(heard, dt, size.x);
            }
            Visual::Cloth => {
                let levels = heard.map(|(s, h)| {
                    let levels =
                        self.analyzer
                            .levels(&s[s.len() - spectrum::N..], h.rate, cloth::BANDS);
                    (smoothed(&levels), new as f32 / h.rate as f32)
                });
                let heard = levels.as_ref().map(|(l, seconds)| (l.as_slice(), *seconds));
                self.cloth.feed(heard, dt);
            }
            Visual::Strata => {
                let bands = Strata::lines(size.y);
                let levels = heard.map(|(s, h)| {
                    let levels = self
                        .analyzer
                        .levels(&s[s.len() - spectrum::N..], h.rate, bands);
                    (levels, new as f32 / h.rate as f32)
                });
                let heard = levels.as_ref().map(|(l, seconds)| (l.as_slice(), *seconds));
                self.strata.feed(heard, dt, size);
            }
            Visual::Waveform => {
                let cap = columns(size.x, waveform::PITCH);
                let fresh = heard.map(|(s, h)| (&s[s.len() - new..], h.rate));
                self.waveform.feed(fresh, dt, cap);
            }
            Visual::Spectrogram => {
                let cap = columns(size.x - gram_emitter(size.x), GRAM_PITCH);
                let rows = (size.y.round() as usize).clamp(16, 256);
                if self.gram.front().is_some_and(|c| c.len() != rows) {
                    self.gram.clear();
                }
                // Nothing new heard (paused, or a frame between two steps
                // of the device's clock): all stands. The frame's time is
                // kept in `unspent` and taken by the next one that hears
                // something (`dt_heard`), so the live spectrum falls and
                // its peaks hold as long at any frame rate.
                if heard.is_some() && new == 0 && self.gram_live.len() == rows {
                    return;
                }
                // The live spectrum falls, then takes the column heard.
                self.gram_live.resize(rows, 0.0);
                self.gram_peaks.resize(rows, (0.0, 0.0));
                for l in &mut self.gram_live {
                    *l = (*l - dt_heard / GRAM_FALL_S).max(0.0);
                }
                let shown = self.gram.iter().any(|c| c.iter().any(|&l| l > 0.0));
                match self.due(rate, new, COLUMN_S, dt, shown) {
                    Some(due) => {
                        // Work backwards from the tap's end to each
                        // column boundary and feed them in time order.
                        // Repeating the latest spectrum missed short
                        // attacks between two display updates.
                        for back in (0..due.min(cap)).rev() {
                            let mut column = match heard {
                                Some((s, h)) => {
                                    let ago = (back as f32 + self.owed) * COLUMN_S * h.rate as f32;
                                    let end = s.len().saturating_sub(ago.round() as usize).max(spectrum::N);
                                    self.analyzer.levels(&s[end - spectrum::N..end], h.rate, rows)
                                }
                                None => vec![0.0; rows],
                            };
                            let heard_now = heard.is_some().then_some(column.as_slice());
                            self.gram_beat.feed(heard_now, COLUMN_S);
                            for (l, &c) in self.gram_live.iter_mut().zip(&column) {
                                *l = l.max(c);
                            }
                            // Written brighter while a kick lasts.
                            let boost = 1.0 + GRAM_KICK * self.gram_beat.kick;
                            for l in &mut column {
                                *l = (*l * boost).min(1.0);
                            }
                            self.gram.push_back(column);
                            self.gram_count += 1;
                        }
                        while self.gram.len() > cap {
                            self.gram.pop_front();
                        }
                    }
                    None => {
                        self.gram.clear();
                        self.gram_beat = Beat::default();
                    }
                }
                for (p, &l) in self.gram_peaks.iter_mut().zip(&self.gram_live) {
                    if l >= p.0 {
                        *p = (l, GRAM_HOLD_S);
                    } else if p.1 > 0.0 {
                        p.1 -= dt_heard;
                    } else {
                        p.0 = (p.0 - dt_heard / GRAM_PEAK_FALL_S).max(0.0);
                    }
                }
            }
            Visual::Off => {}
            Visual::Scope => {
                let heard = heard.map(|(s, h)| (s, h.rate));
                self.scope.feed(heard, new > 0, dt_heard, size.x);
            }
        }
    }

    /// The columns (or lines) of `period` seconds due to a history now:
    /// those of the `new` frames heard at `rate`, the fractions carried
    /// on; nothing heard, silent ones by the clock while something still
    /// `shown`, else `None`: the history goes.
    fn due(&mut self, rate: u32, new: usize, period: f32, dt: f32, shown: bool) -> Option<usize> {
        if rate > 0 {
            self.idle = 0.0;
            self.owed += new as f32 / (rate as f32 * period);
            let due = self.owed as usize;
            self.owed -= due as f32;
            Some(due)
        } else if shown {
            Some(self.idle_lines(dt, period))
        } else {
            None
        }
    }

    /// Silent columns (or lines) of `period` seconds owed for `dt` seconds
    /// of nothing heard.
    fn idle_lines(&mut self, dt: f32, period: f32) -> usize {
        self.idle += dt / period;
        let due = self.idle as usize;
        self.idle -= due as f32;
        due
    }

    /// Something still shows: keep repainting.
    pub fn active(&self) -> bool {
        match self.shown {
            Visual::Spectrum | Visual::Led | Visual::Curve | Visual::Mirror => {
                self.analyzer.active()
            }
            Visual::Lightning => self.lightning.active(),
            Visual::Synthwave => self.synthwave.active(),
            Visual::Vortex => self.vortex.active(),
            Visual::Ridges => !self.ridges.is_empty(),
            Visual::Strata => self.strata.active(),
            Visual::Chroma => self.notes.active() || !self.chroma.is_empty(),
            Visual::Piano => self.notes.active(),
            Visual::Strings => self.strings.active(),
            Visual::Harp => self.harp.active(),
            Visual::Fire => self.fire.active(),
            Visual::Fireworks => self.fireworks.active(),
            Visual::Hyperspace => self.hyperspace.active(),
            Visual::Aurora => self.aurora.active(),
            Visual::Cloth => self.cloth.active(),
            Visual::Ripples => self.ripples.active(),
            Visual::Sand => self.sand.active(),
            Visual::Ribbons => self.ribbons.active(),
            Visual::Goniometer => self.goniometer.active(),
            Visual::Waveform => self.waveform.active(),
            Visual::Spectrogram => {
                !self.gram.is_empty() || self.gram_live.iter().any(|&l| l > 0.0)
            }
            Visual::Scope => self.scope.active(),
            Visual::Off => false,
        }
    }

    /// Paints the visualization in `rect`.
    pub fn paint(&mut self, painter: &Painter, rect: Rect) {
        match self.shown {
            Visual::Spectrum => self.analyzer.paint(painter, rect),
            Visual::Led => self.analyzer.paint_led(painter, rect),
            Visual::Curve => self.analyzer.paint_curve(painter, rect),
            Visual::Mirror => self.analyzer.paint_mirror(painter, rect),
            Visual::Lightning => self.lightning.paint(painter, rect),
            Visual::Synthwave => self.synthwave.paint(painter, rect),
            Visual::Vortex => self.vortex.paint(painter, rect),
            Visual::Fire => self.fire.paint(painter, rect),
            Visual::Fireworks => self.fireworks.paint(painter, rect),
            Visual::Hyperspace => self.hyperspace.paint(painter, rect),
            Visual::Aurora => self.aurora.paint(painter, rect),
            Visual::Cloth => self.cloth.paint(painter, rect),
            Visual::Ripples => self.ripples.paint(painter, rect),
            Visual::Sand => self.sand.paint(painter, rect),
            Visual::Ribbons => self.ribbons.paint(painter, rect),
            Visual::Goniometer => self.goniometer.paint(painter, rect),
            Visual::Strings => self.strings.paint(painter, rect),
            Visual::Harp => self.harp.paint(painter, rect),
            Visual::Ridges => self.paint_ridges(painter, rect),
            Visual::Strata => self.strata.paint(painter, rect),
            Visual::Chroma => self.paint_chroma(painter, rect),
            Visual::Piano => self.paint_piano(painter, rect),
            Visual::Waveform => self.waveform.paint(painter, rect),
            Visual::Spectrogram => self.paint_gram(painter, rect),
            Visual::Scope => self.scope.paint(painter, rect),
            Visual::Off => self.paint_logo(painter, rect),
        }
    }

    /// The ridges, the oldest line first: each fills the room down to its
    /// base line with the display's ground, hiding the lines behind it,
    /// then draws its line.
    fn paint_ridges(&self, painter: &Painter, rect: Rect) {
        let Some(points) = self.ridges.back().map(Vec::len) else {
            return;
        };
        if points < 2 {
            return;
        }
        let lines = ridge_lines(rect.height());
        let n = self.ridges.len();
        let height = rect.height() * RIDGE_HEIGHT;
        let spacing = (rect.height() - height - 2.0) / (lines - 1).max(1) as f32;
        let ground = palette::list_bg();
        let colours = palette::visual_for(Visual::Ridges);
        let cx = rect.center().x;
        let painter = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
        // Each line a share of the way on to its next place, so they glide
        // up between the lines kept; in front the line heard now, coming
        // up from under the bottom into the front place.
        let moved = self.ridge_moved;
        let live = Some(&self.ridge_live).filter(|l| l.len() == points);
        let all = self
            .ridges
            .iter()
            .enumerate()
            .map(|(i, line)| ((n - 1 - i) as f32 + moved, line))
            .chain(live.map(|line| (moved - 1.0, line)));
        let mut previous: Option<&Vec<f32>> = None;
        for (age, line) in all {
            let depth = (age / (lines - 1).max(1) as f32).clamp(0.0, 1.0);
            let base = rect.bottom() - 1.0 - spacing * age;
            let width = rect.width() * (1.0 - RIDGE_NARROWER * depth);
            let tall = height * (1.0 - RIDGE_LOWER * depth);
            // The oldest fades as it goes.
            let leaving = (lines as f32 - age).clamp(0.0, 1.0);
            let shown: Vec<Pos2> = line
                .iter()
                .enumerate()
                .map(|(j, &level)| {
                    let u = j as f32 / (points - 1) as f32;
                    let edge = (u.min(1.0 - u) / RIDGE_EDGE).min(1.0);
                    let taper = edge * edge * (3.0 - 2.0 * edge);
                    let h = level.clamp(0.0, 1.0).powf(RIDGE_POWER) * taper;
                    pos2(cx + (u - 0.5) * width, base - tall * h)
                })
                .collect();
            let mut mesh = Mesh::default();
            for w in shown.windows(2) {
                let (a, b) = (w[0], w[1]);
                let i = mesh.vertices.len() as u32;
                // A point under the base line: the line behind does not
                // show through the seam.
                for p in [a, b, pos2(b.x, base + 1.0), pos2(a.x, base + 1.0)] {
                    mesh.colored_vertex(p, ground);
                }
                mesh.add_triangle(i, i + 1, i + 2);
                mesh.add_triangle(i, i + 2, i + 3);
            }
            painter.add(mesh);
            let fade = (1.0 - RIDGE_FAINTER * depth) * leaving;
            let left = cx - width / 2.0;
            // The attack belongs to this pair of rows, so its highlight
            // recedes with the peak when newer audio enters the history.
            let attacks: Vec<f32> = previous.into_iter().flat_map(|older| {
                line.iter().zip(older).map(|(now, then)| {
                    ((now - then - 0.035) * 7.0).clamp(0.0, 1.0)
                })
            }).collect();
            previous = Some(line);
            painter.add(Shape::line(
                shown,
                PathStroke::new_uv(1.2, move |_, p| {
                    let level = ((base - p.y) / tall.max(1.0)).clamp(0.0, 1.0).sqrt();
                    let place = ((p.x - left) / width).clamp(0.0, 1.0);
                    let accent = level_at(&attacks, place) * (1.0 - 0.55 * depth);
                    colours.at(level.max(0.3), place)
                        .lerp_to_gamma(colours.peak(place), accent)
                        .gamma_multiply(fade)
                }),
            ));
        }
    }

    /// Each pitch leaves a trail above its name. Width and brightness
    /// show its strength, length shows how long it has been sounding.
    fn paint_chroma(&self, painter: &Painter, rect: Rect) {
        if rect.width() < 24.0 || rect.height() < 8.0 {
            return;
        }
        let painter = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
        let pitch = rect.width() / 12.0;
        let compact = pitch < 20.0 || rect.height() < 50.0;
        let font = FontId::proportional(if compact { 9.5 } else { 12.0 });
        let labels = pitch >= 12.5 && rect.height() >= 26.0;
        let label_h = if labels { font.size + 3.0 } else { 0.0 };
        let floor = rect.bottom() - label_h;
        let room = floor - rect.top();
        let colours = palette::visual_for(Visual::Chroma);
        let half = (pitch * 0.38).min(23.0);
        let moved = if self.end.is_some() { self.owed } else { self.idle };
        let mut mesh = Mesh::default();
        for (c, &level) in self.notes.chroma.iter().enumerate() {
            let x = rect.left() + pitch * (c as f32 + 0.5);
            let place = c as f32 / 11.0;
            let colour = colours.at(1.0, place);
            let width = |v: f32| half * v * (0.4 + 0.6 * v);
            let mut last = None;
            // A short triangular filter rounds the trail without
            // delaying the leading edge of a fresh note.
            let rows = std::iter::once((0.0, level)).chain(
                self.chroma.iter().enumerate().rev().map(|(i, row)| {
                    let newer = self.chroma.get(i + 1).map_or(level, |r| r[c]);
                    let older = self.chroma[i.saturating_sub(1)][c];
                    let age = (self.chroma.len() - 1 - i) as f32 + moved;
                    (age / NOTE_ROWS as f32, 0.5 * row[c] + 0.25 * (older + newer))
                })
            );
            for (age, v) in rows {
                let w = width(v);
                let y = floor - room * age;
                let ink = colour.gamma_multiply((0.18 + 0.78 * v) * (1.0 - age));
                if let Some((prev_y, prev_w, prev_ink)) = last
                    && (w > 0.0 || prev_w > 0.0)
                {
                    let i = mesh.vertices.len() as u32;
                    mesh.colored_vertex(pos2(x - prev_w, prev_y), prev_ink);
                    mesh.colored_vertex(pos2(x + prev_w, prev_y), prev_ink);
                    mesh.colored_vertex(pos2(x + w, y), ink);
                    mesh.colored_vertex(pos2(x - w, y), ink);
                    mesh.add_triangle(i, i + 1, i + 2);
                    mesh.add_triangle(i, i + 2, i + 3);
                }
                last = Some((y, w, ink));
            }
            // A bright edge and a coloured name mark the notes heard now.
            let w = width(level).max(half * 0.16);
            let ink = colour.lerp_to_gamma(colours.peak(place), 0.55 * level);
            mesh.add_colored_rect(
                Rect::from_min_max(pos2(x - w, floor - 1.0 - level), pos2(x + w, floor)),
                ink.gamma_multiply(0.22 + 0.78 * level),
            );
            if labels {
                let text = palette::text_weak().lerp_to_gamma(colour, level * level);
                painter.text(
                    pos2(x, rect.bottom() - label_h / 2.0),
                    Align2::CENTER_CENTER, notes::NAMES[c], font.clone(), text,
                );
            }
        }
        painter.add(mesh);
    }

    /// A piano's keys at the bottom, lit by their notes' levels, and a bar
    /// over each key; as many octaves about middle C as fit.
    fn paint_piano(&self, painter: &Painter, rect: Rect) {
        let octaves = ((rect.width() / (7.0 * PIANO_WHITE)) as u8).clamp(2, 7);
        let lowest = 60 - 12 * (octaves / 2);
        let highest = lowest + 12 * octaves;
        let whites = 7 * usize::from(octaves) + 1;
        let white_w = rect.width() / whites as f32;
        let keys_top = rect.bottom() - (rect.height() * PIANO_KEYS).max(8.0);
        let floor = keys_top - 2.0;
        let room = (floor - rect.top()).max(1.0);
        let colours = palette::visual_for(Visual::Piano);
        let level = |m: u8| {
            self.notes
                .keys
                .get(usize::from(m.saturating_sub(notes::LOWEST)))
                .copied()
                .unwrap_or(0.0)
        };
        let place = |m: u8| f32::from(m - lowest) / f32::from(highest - lowest);
        let light = |l: f32| {
            ((l - PIANO_LIGHT_FROM) / PIANO_LIGHT_SPAN)
                .clamp(0.0, 1.0)
                .powf(1.5)
        };
        let white_key = palette::list_bg().lerp_to_gamma(palette::text_weak(), 0.28);
        let black_key = palette::list_bg().lerp_to_gamma(Color32::BLACK, 0.35);
        // Each note's key: its rect and whether it is black.
        let keys: Vec<(u8, Rect, bool)> = {
            let mut white = 0usize;
            (lowest..=highest)
                .map(|m| {
                    let black = notes::is_black(usize::from(m % 12));
                    let r = if black {
                        let x = rect.left() + white_w * white as f32;
                        let w = white_w * PIANO_BLACK_WIDTH;
                        let bottom = keys_top + (rect.bottom() - keys_top) * PIANO_BLACK_LENGTH;
                        Rect::from_min_max(pos2(x - w / 2.0, keys_top), pos2(x + w / 2.0, bottom))
                    } else {
                        let x = rect.left() + white_w * white as f32;
                        white += 1;
                        Rect::from_min_max(
                            pos2(x + 0.5, keys_top),
                            pos2(x + white_w - 0.5, rect.bottom()),
                        )
                    };
                    (m, r, black)
                })
                .collect()
        };
        let mut mesh = Mesh::default();
        // The bars, at the keys' middles.
        let bar_w = (white_w * 0.4).max(1.0);
        for &(m, r, _) in &keys {
            let l = level(m);
            if l <= 0.0 {
                continue;
            }
            let x = r.center().x;
            let top = floor - room * l;
            let (tip, foot) = (colours.at(l, place(m)), colours.at(0.0, place(m)));
            let i = mesh.vertices.len() as u32;
            mesh.colored_vertex(pos2(x - bar_w / 2.0, top), tip);
            mesh.colored_vertex(pos2(x + bar_w / 2.0, top), tip);
            mesh.colored_vertex(pos2(x + bar_w / 2.0, floor), foot);
            mesh.colored_vertex(pos2(x - bar_w / 2.0, floor), foot);
            mesh.add_triangle(i, i + 1, i + 2);
            mesh.add_triangle(i, i + 2, i + 3);
        }
        // The white keys, then the black ones over them.
        for black in [false, true] {
            for &(m, r, is_black) in keys.iter().filter(|k| k.2 == black) {
                let base = if is_black { black_key } else { white_key };
                let lit = colours.at(1.0, place(m));
                mesh.add_colored_rect(r, base.lerp_to_gamma(lit, light(level(m))));
            }
        }
        painter.add(mesh);
    }

    /// Off: the app icon and the name in the middle of the display,
    /// "AMP" in the accent, over a faint glow of it; the icon alone when
    /// the name does not fit.
    fn paint_logo(&mut self, painter: &Painter, rect: Rect) {
        let side = (rect.height() * 0.62).clamp(16.0, 64.0);
        let size = (side * 0.52).max(12.0);
        let mut job = egui::text::LayoutJob::default();
        let (name, amp) = crate::APP_NAME.split_at(crate::APP_NAME.len() - 3);
        for (text, colour) in [(name, palette::text_bright()), (amp, palette::accent())] {
            job.append(
                text,
                0.0,
                egui::TextFormat::simple(egui::FontId::proportional(size), colour),
            );
        }
        let galley = painter.layout_job(job);
        let gap = side * 0.22;
        let with_name = side + gap + galley.size().x <= rect.width() - 16.0;
        let width = if with_name {
            side + gap + galley.size().x
        } else {
            side
        };
        let left = rect.center().x - width / 2.0;
        // The glow: the accent fading out from behind the logo to the
        // display's ends.
        let glow = palette::accent().gamma_multiply(0.10);
        let clear = glow.gamma_multiply(0.0);
        let mut mesh = Mesh::default();
        let (cx, half) = (rect.center().x, (width * 0.9).max(rect.height()));
        for (x0, x1, c0, c1) in [(cx - half, cx, clear, glow), (cx, cx + half, glow, clear)] {
            let (x0, x1) = (x0.max(rect.left()), x1.min(rect.right()));
            let i = mesh.vertices.len() as u32;
            mesh.colored_vertex(pos2(x0, rect.top()), c0);
            mesh.colored_vertex(pos2(x1, rect.top()), c1);
            mesh.colored_vertex(pos2(x1, rect.bottom()), c1);
            mesh.colored_vertex(pos2(x0, rect.bottom()), c0);
            mesh.add_triangle(i, i + 1, i + 2);
            mesh.add_triangle(i, i + 2, i + 3);
        }
        painter.add(mesh);
        let icon = crate::ui::app_icon(painter.ctx(), side, &mut self.icon);
        let icon_rect = Rect::from_min_size(
            pos2(left, rect.center().y - side / 2.0),
            egui::vec2(side, side),
        );
        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        painter.image(icon.id(), icon_rect, uv, Color32::WHITE);
        if with_name {
            let pos = pos2(
                icon_rect.right() + gap,
                rect.center().y - galley.size().y / 2.0,
            );
            painter.galley(pos, galley, palette::text_bright());
        }
    }

    /// The spectrogram: the history rolling left out of the live spectrum
    /// on the right (the bands now as bars from the history's edge, with
    /// their peaks), moving smoothly between columns, fading out on the
    /// left; the columns heard on a beat brighter, the live spectrum lit.
    fn paint_gram(&mut self, painter: &Painter, rect: Rect) {
        let Some(rows) = self.gram.front().map(Vec::len).or_else(|| {
            let n = self.gram_live.len();
            (n > 0).then_some(n)
        }) else {
            return;
        };
        let painter = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
        let emitter = gram_emitter(rect.width());
        let edge = rect.right() - emitter;
        let cap = columns(rect.width() - emitter, GRAM_PITCH);
        let visual = palette::visual_for(Visual::Spectrogram);
        let ground = palette::list_bg();
        // Each band's colours, from the ground up: the floor's, the top's
        // and the peaks' at its place (a rainbow from the bass up), or
        // along the level's when the colours tell it.
        let colours: Vec<[Color32; 4]> = (0..rows)
            .map(|band| {
                let place = band as f32 / (rows - 1).max(1) as f32;
                if visual.by_level() {
                    [
                        ground,
                        visual.at(0.0, place),
                        visual.at(0.6, place),
                        visual.at(1.0, place),
                    ]
                } else {
                    [
                        ground,
                        visual.at(0.0, place),
                        visual.at(1.0, place),
                        visual.peak(place),
                    ]
                }
            })
            .collect();
        if !self.gram.is_empty() {
            // Also the width: resized while paused, it is drawn anew.
            let drawn = (self.gram_count, visual, ground, cap);
            if self.gram_drawn != Some(drawn) || self.gram_texture.is_none() {
                // Right-aligned: the newest column at the right edge, the
                // top row the highest band.
                let mut image = ColorImage::filled([cap, rows], ground);
                let skip = cap.saturating_sub(self.gram.len());
                for (i, column) in self.gram.iter().enumerate().take(cap) {
                    for (band, &level) in column.iter().enumerate().take(rows) {
                        let y = rows - 1 - band;
                        image.pixels[y * cap + skip + i] = gram_colour(level, &colours[band]);
                    }
                }
                match &mut self.gram_texture {
                    Some(t) => t.set(image, TextureOptions::LINEAR),
                    None => {
                        self.gram_texture = Some(painter.ctx().load_texture(
                            "spectrogram",
                            image,
                            TextureOptions::LINEAR,
                        ));
                    }
                }
                self.gram_drawn = Some(drawn);
            }
            if let Some(t) = &self.gram_texture {
                // Moved left by the share of the next column due, so it
                // rolls smoothly rather than a column at a time.
                let part = if self.end.is_some() { self.owed } else { self.idle };
                let right = edge - part.clamp(0.0, 1.0) * GRAM_PITCH;
                let image = Rect::from_min_max(
                    pos2(right - cap as f32 * GRAM_PITCH, rect.top()),
                    pos2(right, rect.bottom()),
                );
                let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                painter
                    .with_clip_rect(painter.clip_rect().intersect(Rect::from_min_max(
                        rect.min,
                        pos2(edge, rect.bottom()),
                    )))
                    .image(t.id(), image, uv, Color32::WHITE);
            }
            // The oldest fade into the ground on the left.
            let fade = Rect::from_min_max(
                rect.min,
                pos2(rect.left() + (edge - rect.left()) * GRAM_FADE, rect.bottom()),
            );
            let mut mesh = Mesh::default();
            mesh.colored_vertex(fade.left_top(), ground);
            mesh.colored_vertex(fade.right_top(), Color32::TRANSPARENT);
            mesh.colored_vertex(fade.right_bottom(), Color32::TRANSPARENT);
            mesh.colored_vertex(fade.left_bottom(), ground);
            mesh.add_triangle(0, 1, 2);
            mesh.add_triangle(0, 2, 3);
            painter.add(mesh);
        }
        // The live spectrum: a bar a few rows, from the edge to the right.
        let kick = self.gram_beat.kick;
        let dark = visual.is_dark();
        let row_h = rect.height() / rows as f32;
        let mut mesh = Mesh::default();
        if kick > 0.0 {
            let lit = visual.peak(0.5).gamma_multiply(0.14 * kick);
            let lit = if dark {
                Color32::from_rgba_premultiplied(lit.r(), lit.g(), lit.b(), 0)
            } else {
                lit
            };
            let glow = Rect::from_min_max(pos2(edge, rect.top()), rect.max);
            mesh.colored_vertex(glow.left_top(), lit);
            mesh.colored_vertex(glow.right_top(), Color32::TRANSPARENT);
            mesh.colored_vertex(glow.right_bottom(), Color32::TRANSPARENT);
            mesh.colored_vertex(glow.left_bottom(), lit);
            mesh.add_triangle(0, 1, 2);
            mesh.add_triangle(0, 2, 3);
        }
        let length = emitter - 3.0;
        for first in (0..rows).step_by(GRAM_BAR) {
            let last = (first + GRAM_BAR - 1).min(rows);
            let band = first + (last - first) / 2;
            let level = self.gram_live[first..last.max(first + 1)]
                .iter()
                .copied()
                .fold(0.0, f32::max);
            let peak = self.gram_peaks[first..last.max(first + 1)]
                .iter()
                .map(|p| p.0)
                .fold(0.0, f32::max);
            // The rows from the top: the highest band first.
            let y1 = rect.bottom() - first as f32 * row_h;
            let y0 = rect.bottom() - last as f32 * row_h;
            let shown = level.powf(GRAM_CONTRAST);
            if shown > 0.01 {
                let colour = gram_colour(level, &colours[band]);
                let tip = colour.lerp_to_gamma(colours[band][3], 0.35 + 0.4 * kick);
                let bar = Rect::from_min_max(pos2(edge, y0), pos2(edge + shown * length, y1));
                let i = mesh.vertices.len() as u32;
                mesh.colored_vertex(bar.left_top(), colour);
                mesh.colored_vertex(bar.right_top(), tip);
                mesh.colored_vertex(bar.right_bottom(), tip);
                mesh.colored_vertex(bar.left_bottom(), colour);
                mesh.add_triangle(i, i + 1, i + 2);
                mesh.add_triangle(i, i + 2, i + 3);
            }
            let peak_shown = peak.powf(GRAM_CONTRAST);
            if peak_shown > 0.05 {
                let x = edge + peak_shown * length;
                mesh.add_colored_rect(
                    Rect::from_min_max(pos2(x, y0), pos2(x + 1.5, y1)),
                    colours[band][3].gamma_multiply(0.85),
                );
            }
        }
        painter.add(mesh);
        // The seam the history flows out of.
        painter.vline(
            edge,
            rect.y_range(),
            Stroke::new(1.0, visual.at(0.5, 0.5).gamma_multiply(0.6 + 0.4 * kick)),
        );
    }
}

/// The width of the spectrogram's live spectrum in a display `width`
/// points wide.
fn gram_emitter(width: f32) -> f32 {
    (width * GRAM_EMITTER_SHARE).clamp(GRAM_EMITTER[0], GRAM_EMITTER[1])
}

/// `levels` each averaged with its neighbours (1 2 3 2 1), so a ridge
/// is a range of hills, not a saw.
pub(super) fn smoothed(levels: &[f32]) -> Vec<f32> {
    const KERNEL: [f32; 5] = [1.0, 2.0, 3.0, 2.0, 1.0];
    let n = levels.len() as isize;
    (0..n)
        .map(|i| {
            let (mut sum, mut weight) = (0.0, 0.0);
            for (k, w) in KERNEL.iter().enumerate() {
                let j = i + k as isize - 2;
                if (0..n).contains(&j) {
                    sum += levels[j as usize] * w;
                    weight += w;
                }
            }
            sum / weight
        })
        .collect()
}

/// How many ridges a display `height` points high shows.
fn ridge_lines(height: f32) -> usize {
    ((height / RIDGE_SPACING) as usize).clamp(6, 32)
}

/// How many columns of `pitch` points fit in `width`.
fn columns(width: f32, pitch: f32) -> usize {
    ((width / pitch) as usize).clamp(8, 2048)
}

/// A level's colour among `colours` at `GRAM_STOPS`; raised to
/// `GRAM_CONTRAST` first, so only the loud bands are bright (most of
/// music's bands sit in the upper half of the analyzer's range).
fn gram_colour(level: f32, colours: &[Color32; 4]) -> Color32 {
    let level = level.clamp(0.0, 1.0).powf(GRAM_CONTRAST);
    let i = GRAM_STOPS
        .windows(2)
        .position(|w| level <= w[1])
        .unwrap_or(GRAM_STOPS.len() - 2);
    let t = (level - GRAM_STOPS[i]) / (GRAM_STOPS[i + 1] - GRAM_STOPS[i]);
    let c = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * t).round() as u8;
    let (a, b) = (colours[i], colours[i + 1]);
    Color32::from_rgb(c(a.r(), b.r()), c(a.g(), b.g()), c(a.b(), b.b()))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::f32::consts::PI;

    /// Frames at 144 a second, a third of them between the device clock's
    /// steps: the scenes standing without new sound still move by the
    /// time passed; a pause owes them at most `UNSPENT_MOST`.
    #[test]
    fn frames_without_new_sound_keep_their_time() {
        let dt = 1.0 / 144.0;
        let mut unspent = 0.0;
        let mut moved = 0.0;
        for i in 0..144 {
            let waiting = i % 3 == 1;
            let d = spend(&mut unspent, waiting, dt);
            if !waiting {
                moved += d;
            }
        }
        moved += unspent;
        assert!((moved - 1.0).abs() < 1e-4, "{moved}");
        // Paused for a second, then playing on.
        let mut unspent = 0.0;
        for _ in 0..50 {
            spend(&mut unspent, true, 0.02);
        }
        let d = spend(&mut unspent, false, 0.02);
        assert!((d - (0.02 + UNSPENT_MOST)).abs() < 1e-6, "{d}");
        assert_eq!(unspent, 0.0);
    }

    /// The analyzer's `bands` levels of 20 s of a real file
    /// (`METALAMP_SAMPLE`, from `METALAMP_FROM` s, 60 by default), 50 a
    /// second: for checking by hand how a scene follows music.
    pub(crate) fn real_file_levels(bands: usize) -> Vec<Vec<f32>> {
        let (mono, rate) = real_file_mono();
        let mut analyzer = Analyzer::new();
        let step = rate as usize / 50;
        (spectrum::N..=mono.len())
            .step_by(step)
            .map(|end| analyzer.levels(&mono[end - spectrum::N..end], rate, bands))
            .collect()
    }

    /// 20 s of a real file mixed to mono, and its rate (`METALAMP_SAMPLE`,
    /// from `METALAMP_FROM` s, 60 by default).
    pub(crate) fn real_file_mono() -> (Vec<f32>, u32) {
        let (mid, _, rate) = real_file_stereo();
        (mid, rate)
    }

    fn real_file_stereo() -> (Vec<f32>, Vec<f32>, u32) {
        use crate::audio::decoder::{Decoder, SECOND};
        let path = std::env::var_os("METALAMP_SAMPLE").expect("METALAMP_SAMPLE");
        let from: f32 = std::env::var("METALAMP_FROM")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(60.0);
        let _com = crate::audio::mf::com_init_mta();
        let _mf = crate::audio::mf::Mf::start().unwrap();
        let mut decoder = Decoder::open(std::path::Path::new(&path)).unwrap();
        decoder.seek((from * SECOND as f32) as i64).unwrap();
        let (rate, channels) = (decoder.rate, usize::from(decoder.channels.max(1)));
        let mut mono = Vec::new();
        let mut side = Vec::new();
        while mono.len() < rate as usize * 20 {
            let Some(block) = decoder.next().unwrap() else {
                break;
            };
            for f in block.chunks_exact(channels) {
                mono.push(f.iter().sum::<f32>() / channels as f32);
                side.push((f[0] - f.get(1).copied().unwrap_or(f[0])) / channels as f32);
            }
        }
        (mono, side, rate)
    }

    /// When sound sand changes its figure, fed `music` (its chord changes
    /// each bar: A, D, B, G) or `METALAMP_SAMPLE`: the time, the figure's
    /// root and the seconds since the last kick (0: on a kick).
    /// `cargo test --release sand_figures -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn sand_figures() {
        let (sound, rate) = if std::env::var_os("METALAMP_SAMPLE").is_some() {
            real_file_mono()
        } else {
            ((0..FETCH + 48_000 * 16).map(music).collect(), 48_000)
        };
        let step = rate as usize / 50;
        let mut v = Visualizer::new();
        let size = Vec2::new(760.0, 118.0);
        let mut last = usize::MAX;
        let mut end = FETCH;
        while end + step <= sound.len() {
            end += step;
            let s = &sound[end - FETCH..end];
            v.last = Instant::now() - std::time::Duration::from_millis(20);
            v.feed(Visual::Sand, Some((s, Heard { rate, end: end as u64 })), None, Some(size));
            let (figure, since_kick) = v.sand.figure();
            if figure != last {
                let t = end as f32 / rate as f32;
                println!("{t:6.2} s  {:2}  kick {since_kick:.2} s before", notes::NAMES[figure]);
                last = figure;
            }
        }
    }

    fn sine(f: f32, rate: u32, n: usize, offset: usize) -> Vec<f32> {
        (offset..offset + n)
            .map(|i| 0.5 * (2.0 * PI * f * i as f32 / rate as f32).sin())
            .collect()
    }

    /// What a frame of each visualization costs in a full bar's display,
    /// filled: the feed, the painting and egui's tessellation. Run with
    /// `cargo test --release paint_costs -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn paint_costs() {
        use std::time::{Duration, Instant};
        let rate = 48000;
        let rect = Rect::from_min_size(pos2(0.0, 0.0), Vec2::new(760.0, 118.0));
        // Many bands lit: sines across the range, a little noise.
        let mut seed = 1u32;
        let sound = |offset: usize, seed: &mut u32| -> Vec<f32> {
            (offset..offset + FETCH)
                .map(|i| {
                    *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    let noise = (*seed >> 8) as f32 / (1 << 24) as f32 - 0.5;
                    let t = i as f32 / rate as f32;
                    [55.0, 110.0, 220.0, 440.0, 880.0, 1760.0, 3520.0, 7040.0]
                        .iter()
                        .map(|f| 0.08 * (2.0 * PI * f * t).sin())
                        .sum::<f32>()
                        + 0.05 * noise
                })
                .collect()
        };
        for visual in [
            Visual::Ridges,
            Visual::Strata,
            Visual::Vortex,
            Visual::Lightning,
            Visual::Spectrum,
            Visual::Fire,
            Visual::Fireworks,
            Visual::Hyperspace,
            Visual::Aurora,
            Visual::Cloth,
            Visual::Ripples,
            Visual::Sand,
            Visual::Chroma,
            Visual::Mirror,
            Visual::Ribbons,
            Visual::Goniometer,
            Visual::Strings,
            Visual::Harp,
            Visual::Waveform,
            Visual::Spectrogram,
            Visual::Scope,
        ] {
            let mut v = Visualizer::new();
            let ctx = egui::Context::default();
            let mut end = 10_000u64;
            // Filled: a few seconds of frames at 50 a second.
            for _ in 0..300 {
                end += 960;
                let s = sound(end as usize, &mut seed);
                // The scene must advance by 20 ms even in this tight
                // loop; otherwise fire and fireworks stay nearly empty.
                v.last = Instant::now() - Duration::from_millis(20);
                v.feed(
                    visual,
                    Some((&s, Heard { rate, end })),
                    Some(&s),
                    Some(rect.size()),
                );
            }
            let (mut feed, mut paint, mut tess) = (Duration::ZERO, Duration::ZERO, Duration::ZERO);
            let (mut vertices, frames) = (0, 100);
            for _ in 0..frames {
                end += 960;
                let s = sound(end as usize, &mut seed);
                v.last = Instant::now() - Duration::from_millis(20);
                let t = Instant::now();
                v.feed(
                    visual,
                    Some((&s, Heard { rate, end })),
                    Some(&s),
                    Some(rect.size()),
                );
                feed += t.elapsed();
                let mut painted = Duration::ZERO;
                let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                    let t = Instant::now();
                    v.paint(ui.painter(), rect);
                    painted = t.elapsed();
                });
                paint += painted;
                // This benchmark ends at tessellation, without a GPU upload.
                out.textures_delta.clear();
                let t = Instant::now();
                let prims = ctx.tessellate(out.shapes, out.pixels_per_point);
                tess += t.elapsed();
                vertices = prims
                    .iter()
                    .map(|p| match &p.primitive {
                        egui::epaint::Primitive::Mesh(m) => m.vertices.len(),
                        _ => 0,
                    })
                    .sum();
            }
            let ms = |d: Duration| d.as_secs_f64() * 1000.0 / frames as f64;
            println!(
                "{:<12} feed {:.3} ms, paint {:.3} ms, tessellate {:.3} ms, {} vertices",
                format!("{visual:?}"),
                ms(feed),
                ms(paint),
                ms(tess),
                vertices
            );
        }
    }

    #[test]
    fn the_waveform_rolls_with_the_frames_heard() {
        let mut v = Visualizer::new();
        let rate = 48000;
        let size = Some(Vec2::new(200.0, 80.0));
        let s = sine(1000.0, rate, FETCH, 0);
        v.feed(
            Visual::Waveform,
            Some((&s, Heard { rate, end: 10_000 })),
            None,
            size,
        );
        // The first frame only learns where the sound is.
        assert!(v.waveform.columns.is_empty());
        // 100 ms later: five columns of 20 ms, each peaking at 0.5 with
        // the RMS of a sine.
        v.feed(
            Visual::Waveform,
            Some((&s, Heard { rate, end: 14_800 })),
            None,
            size,
        );
        assert_eq!(v.waveform.columns.len(), 5);
        for c in &v.waveform.columns {
            assert!((c.peak - 0.5).abs() < 0.01, "{}", c.peak);
            assert!((c.rms - 0.5 / 2f32.sqrt()).abs() < 0.01, "{}", c.rms);
        }
        // Paused: the same end, nothing new.
        v.feed(
            Visual::Waveform,
            Some((&s, Heard { rate, end: 14_800 })),
            None,
            size,
        );
        assert_eq!(v.waveform.columns.len(), 5);
        assert!(v.active());
        // Another visualization starts afresh.
        v.feed(Visual::Spectrum, None, None, size);
        assert!(v.waveform.columns.is_empty());
    }

    #[test]
    fn the_ridges_add_a_line_every_50_ms_and_roll_out_when_stopped() {
        let mut v = Visualizer::new();
        let rate = 48000;
        let size = Some(Vec2::new(400.0, 90.0));
        let s = sine(1000.0, rate, FETCH, 0);
        v.feed(
            Visual::Ridges,
            Some((&s, Heard { rate, end: 10_000 })),
            None,
            size,
        );
        assert!(v.ridges.is_empty());
        // 100 ms: two lines of 100 points, the band of 1 kHz loudest (its
        // neighbours averaged in).
        v.feed(
            Visual::Ridges,
            Some((&s, Heard { rate, end: 14_800 })),
            None,
            size,
        );
        assert_eq!(v.ridges.len(), 2);
        assert_eq!(v.ridges[0].len(), 100);
        assert!(v.ridges[0].iter().any(|&l| l > 0.5));
        // 25 ms more: half the way on to the next places, the line heard
        // now coming up in front.
        v.feed(
            Visual::Ridges,
            Some((&s, Heard { rate, end: 16_000 })),
            None,
            size,
        );
        assert_eq!(v.ridges.len(), 2);
        assert!((v.ridge_moved - 0.5).abs() < 0.01, "{}", v.ridge_moved);
        assert_eq!(v.ridge_live.len(), 100);
        // Never more than the display holds.
        for i in 1..20 {
            let end = 14_800 + i * 8000;
            v.feed(Visual::Ridges, Some((&s, Heard { rate, end })), None, size);
        }
        assert_eq!(v.ridges.len(), ridge_lines(90.0));
        // Stopped: silent lines push the sound out, then nothing is left.
        for _ in 0..ridge_lines(90.0) + 2 {
            v.idle = 1.0;
            v.feed(Visual::Ridges, None, None, size);
        }
        assert!(!v.active());
    }

    #[test]
    fn the_scope_shows_a_sweep_then_its_afterglow_fades() {
        let mut v = Visualizer::new();
        let rate = 48000;
        let s = sine(1000.0, rate, FETCH, 7);
        // The first frame only learns where the sound is; the next one,
        // with frames new, sweeps.
        for end in [FETCH as u64, FETCH as u64 + 960] {
            v.feed(
                Visual::Scope,
                Some((&s, Heard { rate, end })),
                None,
                Some(Vec2::new(300.0, 80.0)),
            );
        }
        assert!(v.active());
        // Stopped: the afterglow fades.
        for _ in 0..20 {
            v.last = Instant::now() - std::time::Duration::from_millis(20);
            v.feed(Visual::Scope, None, None, Some(Vec2::new(300.0, 80.0)));
        }
        assert!(!v.active());
    }

    #[test]
    fn the_spectrogram_adds_a_column_every_20_ms() {
        let mut v = Visualizer::new();
        let rate = 44100;
        let size = Some(Vec2::new(100.0, 40.0));
        let s = sine(1000.0, rate, FETCH, 0);
        v.feed(
            Visual::Spectrogram,
            Some((&s, Heard { rate, end: 50_000 })),
            None,
            size,
        );
        v.feed(
            Visual::Spectrogram,
            Some((
                &s,
                Heard {
                    rate,
                    end: 50_000 + 2205,
                },
            )),
            None,
            size,
        );
        assert_eq!(v.gram.len(), 2);
        let column = &v.gram[0];
        assert_eq!(column.len(), 40);
        // The loudest row is the band of 1 kHz, about 3/5 of the way up
        // the bands of 40 Hz to 16 kHz.
        let (loudest, _) = column
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .unwrap();
        assert!((20..28).contains(&loudest), "{loudest}");
        assert_eq!(
            gram_colour(
                0.0,
                &[Color32::BLACK, Color32::RED, Color32::GREEN, Color32::WHITE]
            ),
            Color32::BLACK
        );
        assert_eq!(
            gram_colour(
                1.0,
                &[Color32::BLACK, Color32::RED, Color32::GREEN, Color32::WHITE]
            ),
            Color32::WHITE
        );
    }

    #[test]
    fn the_spectrogram_keeps_attacks_between_display_updates() {
        let mut v = Visualizer::new();
        let rate = 48_000;
        let size = Some(Vec2::new(300.0, 40.0));
        let mut sound = vec![0.0; FETCH + 5040];
        sound[FETCH + 960..FETCH + 1920].copy_from_slice(&sine(70.0, rate, 960, 0));
        // 105 ms elapse in a single frame, covering a 20 ms hit.
        for end in [FETCH, sound.len()] {
            let heard = Heard { rate, end: end as u64 };
            v.feed(Visual::Spectrogram, Some((&sound[end - FETCH..end], heard)), None, size);
        }
        assert_eq!(v.gram.len(), 5);
        assert!(v.gram[0].iter().all(|&l| l == 0.0));
        assert!(v.gram[2].iter().any(|&l| l > 0.5));
        assert!(v.gram[4].iter().all(|&l| l == 0.0));
        assert!(v.gram_beat.kick > 0.0);
    }

    /// Frames between two steps of the device's clock hear nothing new:
    /// the live spectrum falls as far at 100 frames a second, every other
    /// frame such, as at 50.
    #[test]
    fn the_live_spectrogram_falls_alike_at_any_frame_rate() {
        let rate = 48_000;
        let size = Some(Vec2::new(300.0, 40.0));
        let tone = sine(70.0, rate, FETCH, 0);
        let silence = vec![0.0; FETCH];
        let run = |every_ms: u64, per_step: u64| {
            let mut v = Visualizer::new();
            let mut end = FETCH as u64;
            for _ in 0..2 {
                v.feed(Visual::Spectrogram, Some((&tone, Heard { rate, end })), None, size);
                end += 960;
            }
            let lit = v.gram_live.iter().copied().fold(0.0, f32::max);
            // 200 ms of silence, the clock moving 20 ms at a time.
            for i in 1..=200 / every_ms {
                if i % per_step == 0 {
                    end += 960;
                }
                v.last = Instant::now() - std::time::Duration::from_millis(every_ms);
                v.feed(Visual::Spectrogram, Some((&silence, Heard { rate, end })), None, size);
            }
            (lit, v.gram_live.iter().copied().fold(0.0, f32::max))
        };
        let (lit, at_50) = run(20, 1);
        let (_, at_100) = run(10, 2);
        assert!(lit > 0.5 && at_50 > 0.0 && at_50 < lit - 0.3, "{lit} {at_50}");
        assert!((at_50 - at_100).abs() < 0.03, "{at_50} {at_100}");
    }

    #[test]
    fn a_note_leaves_a_timed_trail_that_freezes_on_pause_and_clears_on_stop() {
        let mut v = Visualizer::new();
        let sound = sine(440.0, 48000, FETCH, 0);
        let size = Some(Vec2::new(164.0, 36.0));
        for i in 0..=200 {
            let h = Heard { rate: 48000, end: FETCH as u64 + i * 960 };
            v.feed(Visual::Chroma, Some((&sound, h)), None, size);
        }
        assert_eq!(v.chroma.len(), NOTE_ROWS);
        assert!(v.chroma.iter().all(|row| row[9] == 1.0));
        let before = v.chroma.clone();
        let h = Heard { rate: 48000, end: v.end.unwrap() };
        v.feed(Visual::Chroma, Some((&sound, h)), None, size);
        assert_eq!(before, v.chroma);
        for _ in 0..40 {
            v.last = Instant::now() - std::time::Duration::from_millis(100);
            v.feed(Visual::Chroma, None, None, size);
        }
        assert!(!v.active());
    }

    /// A few bars of made-up music at 48 kHz, sample `i`: a kick on every
    /// beat (125 a minute), a snare on two and four, hi-hats on the eighths,
    /// a bass line and a chord changing every bar.
    fn music(i: usize) -> f32 {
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

    /// 125 BPM gives one kick every 480 ms. The first window sets the
    /// background. The following sixteen kicks should each register
    /// once, even at low gain or when the display updates less often.
    #[test]
    fn beats_follow_the_kicks_in_music() {
        let sound: Vec<_> = (0..48_000 * 8).map(music).collect();
        let mut analyzer = Analyzer::new();
        for gain in [1.0, 0.025] {
            let samples: Vec<_> = sound.iter().map(|s| s * gain).collect();
            for step in [480, 960, 1600] {
                let mut beat = Beat::default();
                let mut hits = Vec::new();
                for end in (spectrum::N..=sound.len()).step_by(step) {
                    let levels = analyzer.levels(&samples[end - spectrum::N..end], 48_000, 24);
                    if beat.feed(Some(&levels), step as f32 / 48_000.0).is_some() {
                        hits.push(end / 48);
                    }
                }
                assert_eq!(hits.len(), 16, "gain {gain}, step {step}: {hits:?}");
                for (i, &hit) in hits.iter().enumerate() {
                    let expected = (i + 1) * 480;
                    assert!((expected..=expected + 60).contains(&hit), "{hits:?}");
                }
            }
        }
    }

    fn music_noise(i: usize) -> f32 {
        let mut x = (i as u32).wrapping_mul(0x9e37_79b9) ^ 0x85eb_ca6b;
        x ^= x >> 15;
        x = x.wrapping_mul(0x2c1b_3c6d);
        x ^= x >> 12;
        (x >> 8) as f32 / (1 << 24) as f32 * 2.0 - 1.0
    }

    /// Every visualization fed music, paused and stopped in displays from a
    /// point to a wide window's, at a low rate and the usual one, painted
    /// and tessellated: nothing panics (a display squeezed by the narrow
    /// bar, the mini player's least window, a strip being resized).
    #[test]
    fn every_visualization_takes_any_size() {
        use std::time::Duration;
        let sizes = [
            Vec2::new(1.0, 1.0),
            Vec2::new(7.0, 3.0),
            Vec2::new(40.0, 12.0),
            Vec2::new(176.0, 58.0),
            Vec2::new(30.0, 300.0),
            Vec2::new(1600.0, 160.0),
        ];
        const FRAMES: usize = 36;
        let ctx = egui::Context::default();
        for rate in [8000u32, 48_000] {
            let step = rate as usize / 50;
            // Playing for 20 frames, then paused (the same frames), then
            // stopped (none).
            let sound: Vec<f32> = (0..FETCH + 20 * step)
                .map(|i| music(i * 48_000 / rate as usize))
                .collect();
            for visual in Visual::ALL {
                for size in sizes {
                    let rect = Rect::from_min_size(pos2(5.0, 5.0), size);
                    let mut v = Visualizer::new();
                    for frame in 0..FRAMES {
                        let end = FETCH + frame.min(20) * step;
                        let s = &sound[end - FETCH..end];
                        let heard = (frame < 28).then_some((
                            s,
                            Heard {
                                rate,
                                end: end as u64,
                            },
                        ));
                        v.last = Instant::now() - Duration::from_millis(20);
                        v.feed(visual, heard, heard.map(|h| h.0), Some(size));
                        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                            v.paint(ui.painter(), rect);
                        });
                        out.textures_delta.clear();
                        ctx.tessellate(out.shapes, out.pixels_per_point);
                    }
                }
            }
        }
    }

    /// Frames of a visualization fed `music`, drawn by hand into a PNG
    /// sheet to look at: `METALAMP_FRAMES=<file.png>
    /// METALAMP_VISUAL=<settings name> cargo test --release visual_frames --
    /// --ignored` (`METALAMP_THEME=light` for the light theme,
    /// `METALAMP_SCHEME=#low,#middle,#high[,#light]` for one's own scheme).
    #[test]
    #[ignore]
    fn visual_frames() {
        use std::time::Duration;
        let out = std::env::var("METALAMP_FRAMES").expect("METALAMP_FRAMES=<file.png>");
        let name = std::env::var("METALAMP_VISUAL").unwrap_or_else(|_| "waveform".into());
        let visual: Visual = serde_json::from_str(&format!("\"{name}\"")).unwrap();
        let mut look = palette::Look::default();
        if std::env::var("METALAMP_THEME").is_ok_and(|t| t == "light") {
            look.theme = palette::Theme::Light;
        }
        // METALAMP_SCHEME=#low,#middle,#high[,#light]: the own scheme.
        if let Ok(scheme) = std::env::var("METALAMP_SCHEME") {
            let colours: Vec<u32> = scheme
                .split(',')
                .filter_map(|c| palette::parse_hex(c.trim()))
                .map(|[r, g, b]| u32::from_be_bytes([0, r, g, b]))
                .collect();
            assert!(colours.len() >= 3, "METALAMP_SCHEME=#low,#middle,#high[,#light]");
            look.visual = palette::VisualColours::Scheme;
            look.scheme = palette::VisualScheme {
                low: colours[0],
                middle: colours[1],
                high: colours[2],
                peak: colours.get(3).copied(),
            };
        }
        palette::set(look);
        // METALAMP_SAMPLE=<file>: its sound (from METALAMP_FROM s) in place
        // of the made-up music.
        let (sound, side, rate) = if std::env::var_os("METALAMP_SAMPLE").is_some() {
            real_file_stereo()
        } else {
            let len = FETCH + 960 * 401;
            ((0..len).map(music).collect(), vec![0.0; len], 48_000)
        };
        let step = rate as usize / 50;
        let size = match std::env::var("METALAMP_DISPLAY").as_deref() {
            Ok("narrow") => Vec2::new(164.0, 36.0),
            Ok("full") => Vec2::new(760.0, 89.0),
            _ => Vec2::new(760.0, 118.0),
        };
        let rect = Rect::from_min_size(pos2(0.0, 0.0), size);
        // METALAMP_FRAMES_EVERY=<n>: seven frames n apart (20 ms each; 25
        // by default), to see a quick move such as a lightning's stroke.
        let every: usize = std::env::var("METALAMP_FRAMES_EVERY")
            .ok()
            .and_then(|n| n.parse().ok())
            .filter(|&n| n > 0)
            .unwrap_or(25);
        let mut v = Visualizer::new();
        let mut renderer = crate::ui::raster::Renderer::new(2.0);
        let mut frames = Vec::new();
        let mut end = FETCH as u64;
        for frame in 0..=250 + 6 * every {
            end += step as u64;
            if end as usize > sound.len() {
                break;
            }
            let s = &sound[end as usize - FETCH..end as usize];
            v.last = Instant::now() - Duration::from_millis(20);
            let d = &side[end as usize - FETCH..end as usize];
            v.feed(visual, Some((s, Heard { rate, end })), Some(d), Some(size));
            if frame >= 250 && (frame - 250) % every == 0 {
                frames.push(renderer.frame(rect, palette::list_bg(), |p| v.paint(p, rect)));
            }
        }
        crate::ui::raster::save(&out, &frames, renderer.pixels(size));
    }

    /// Two frames of each of the vortex's scenes fed `music`, drawn by
    /// hand into a PNG sheet: `METALAMP_FRAMES=<file.png> cargo test
    /// --release vortex_scenes -- --ignored` (`METALAMP_THEME=light` for
    /// the light theme).
    #[test]
    #[ignore]
    fn vortex_scenes() {
        use std::time::Duration;
        let out = std::env::var("METALAMP_FRAMES").expect("METALAMP_FRAMES=<file.png>");
        if std::env::var("METALAMP_THEME").is_ok_and(|t| t == "light") {
            palette::set(palette::Look {
                theme: palette::Theme::Light,
                ..Default::default()
            });
        }
        let rate = 48_000;
        let size = Vec2::new(760.0, 118.0);
        let rect = Rect::from_min_size(pos2(0.0, 0.0), size);
        let mut renderer = crate::ui::raster::Renderer::new(2.0);
        let mut frames = Vec::new();
        for scene in 0..Vortex::SCENES {
            let mut v = Visualizer::new();
            let mut end = FETCH as u64;
            for frame in 0..=300 {
                end += 960;
                let s: Vec<f32> = (end as usize - FETCH..end as usize).map(music).collect();
                // A little of the bass on one side only.
                let side: Vec<f32> = s.iter().map(|x| x * 0.2).collect();
                v.last = Instant::now() - Duration::from_millis(20);
                v.feed(Visual::Vortex, Some((&s, Heard { rate, end })), Some(&side), Some(size));
                if frame == 0 {
                    v.vortex.play_scene(scene);
                }
                if frame == 250 || frame == 300 {
                    frames.push(renderer.frame(rect, palette::list_bg(), |p| v.paint(p, rect)));
                }
            }
        }
        crate::ui::raster::save(&out, &frames, renderer.pixels(size));
    }
}
