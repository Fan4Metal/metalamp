//! The spectrogram: the spectrum's bands as a column of colours every
//! `COLUMN_S`, the loud ones bright, rolling left out of the live spectrum
//! drawn as bars on the right; the columns written on a beat brighter.
//! Each column is taken at its own place in the tap, so a short sound
//! between two frames survives; the history rolls with the frames heard,
//! moved left by the share of the next column due, so it rolls smoothly.

use std::collections::VecDeque;

use egui::{Color32, ColorImage, Mesh, Painter, Rect, Stroke, TextureOptions, Vec2, pos2};

use super::draw::columns;
use super::scene::{Roll, Scene, Sound};
use super::spectrum::{self, Analyzer};
use crate::palette;
use crate::settings::Visual;

/// The time of a column of the spectrogram, and its width in points.
const COLUMN_S: f32 = 0.02;
const GRAM_PITCH: f32 = 2.0;
/// The spectrogram's colours: a level's place among the ground, the
/// analyzer's foot, its top and its peaks.
const GRAM_STOPS: [f32; 4] = [0.0, 0.4, 0.75, 1.0];
const GRAM_CONTRAST: f32 = 1.62;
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
/// A beat (`Analysis::kick_at`) brightens the columns written while its
/// kick lasts by this share, and lights the live spectrum.
const GRAM_KICK: f32 = 0.25;
/// The share of the history's width on the left over which it fades.
const GRAM_FADE: f32 = 0.2;

pub struct Spectrogram {
    /// The levels of a column's bands at its own place in the tap.
    analyzer: Analyzer,
    /// The columns, oldest first: the bands' levels, the lowest band
    /// first.
    pub history: VecDeque<Vec<f32>>,
    roll: Roll,
    texture: Option<egui::TextureHandle>,
    /// What the texture shows: changed columns, colours or width make it
    /// anew.
    drawn: Option<(u64, palette::VisualPalette, Color32, usize)>,
    count: u64,
    /// The live spectrum and the live peaks (level, time left held).
    pub live: Vec<f32>,
    peaks: Vec<(f32, f32)>,
    /// The beat's kick and whether anything is heard, at the last frame.
    kick: f32,
    heard: bool,
}

impl Default for Spectrogram {
    fn default() -> Self {
        Spectrogram {
            analyzer: Analyzer::new(),
            history: VecDeque::new(),
            roll: Roll::default(),
            texture: None,
            drawn: None,
            count: 0,
            live: Vec::new(),
            peaks: Vec::new(),
            kick: 0.0,
            heard: false,
        }
    }
}

impl Spectrogram {
    /// The spectrogram: the history rolling left out of the live spectrum
    /// on the right (the bands now as bars from the history's edge, with
    /// their peaks), moving smoothly between columns, fading out on the
    /// left; the columns heard on a beat brighter, the live spectrum lit.
    pub fn paint(&mut self, painter: &Painter, rect: Rect) {
        let Some(rows) = self.history.front().map(Vec::len).or_else(|| {
            let n = self.live.len();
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
        if !self.history.is_empty() {
            // Also the width: resized while paused, it is drawn anew.
            let drawn = (self.count, visual, ground, cap);
            if self.drawn != Some(drawn) || self.texture.is_none() {
                // Right-aligned: the newest column at the right edge, the
                // top row the highest band.
                let mut image = ColorImage::filled([cap, rows], ground);
                let skip = cap.saturating_sub(self.history.len());
                for (i, column) in self.history.iter().enumerate().take(cap) {
                    for (band, &level) in column.iter().enumerate().take(rows) {
                        let y = rows - 1 - band;
                        image.pixels[y * cap + skip + i] = gram_colour(level, &colours[band]);
                    }
                }
                match &mut self.texture {
                    Some(t) => t.set(image, TextureOptions::LINEAR),
                    None => {
                        self.texture = Some(painter.ctx().load_texture(
                            "spectrogram",
                            image,
                            TextureOptions::LINEAR,
                        ));
                    }
                }
                self.drawn = Some(drawn);
            }
            if let Some(t) = &self.texture {
                // Moved left by the share of the next column due, so it
                // rolls smoothly rather than a column at a time.
                let part = self.roll.part(self.heard);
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
        let kick = self.kick;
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
            let level = self.live[first..last.max(first + 1)]
                .iter()
                .copied()
                .fold(0.0, f32::max);
            let peak = self.peaks[first..last.max(first + 1)]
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

impl Scene for Spectrogram {
    fn hear(&mut self, sound: &Sound, size: Vec2) {
        let clock = sound.clock;
        let (new, rate, dt, dt_heard) = (clock.new, clock.rate, clock.dt, clock.dt_heard);
        let heard = sound.heard;
        self.kick = sound.pulse().kick;
        self.heard = clock.heard();
        let cap = columns(size.x - gram_emitter(size.x), GRAM_PITCH);
        let rows = (size.y.round() as usize).clamp(16, 256);
        if self.history.front().is_some_and(|c| c.len() != rows) {
            self.history.clear();
        }
        // Nothing new heard (paused, or a frame between two steps
        // of the device's clock): all stands. The frame's time is
        // kept by the analysis and taken by the next one that hears
        // something (`dt_heard`), so the live spectrum falls and
        // its peaks hold as long at any frame rate.
        if heard.is_some() && new == 0 && self.live.len() == rows {
            return;
        }
        // The live spectrum falls, then takes the column heard.
        self.live.resize(rows, 0.0);
        self.peaks.resize(rows, (0.0, 0.0));
        for l in &mut self.live {
            *l = (*l - dt_heard / GRAM_FALL_S).max(0.0);
        }
        let shown = self.history.iter().any(|c| c.iter().any(|&l| l > 0.0));
        match self.roll.due(rate, new, COLUMN_S, dt, shown) {
            Some(due) => {
                // Work backwards from the tap's end to each
                // column boundary and feed them in time order.
                // Repeating the latest spectrum missed short
                // attacks between two display updates.
                for back in (0..due.min(cap)).rev() {
                    let (mut column, kick) = match heard {
                        Some((s, h)) => {
                            let ago = (back as f32 + self.roll.owed) * COLUMN_S * h.rate as f32;
                            let end = s.len().saturating_sub(ago.round() as usize).max(spectrum::N);
                            let at = h.end - (s.len() - end) as u64;
                            (
                                self.analyzer.levels(&s[end - spectrum::N..end], h.rate, rows),
                                sound.analysis.kick_at(at),
                            )
                        }
                        None => (vec![0.0; rows], 0.0),
                    };
                    for (l, &c) in self.live.iter_mut().zip(&column) {
                        *l = l.max(c);
                    }
                    // Written brighter while a kick lasts.
                    let boost = 1.0 + GRAM_KICK * kick;
                    for l in &mut column {
                        *l = (*l * boost).min(1.0);
                    }
                    self.history.push_back(column);
                    self.count += 1;
                }
                while self.history.len() > cap {
                    self.history.pop_front();
                }
            }
            None => self.history.clear(),
        }
        for (p, &l) in self.peaks.iter_mut().zip(&self.live) {
            if l >= p.0 {
                *p = (l, GRAM_HOLD_S);
            } else if p.1 > 0.0 {
                p.1 -= dt_heard;
            } else {
                p.0 = (p.0 - dt_heard / GRAM_PEAK_FALL_S).max(0.0);
            }
        }
    }

    fn paint(&mut self, painter: &Painter, rect: Rect) {
        Spectrogram::paint(self, painter, rect)
    }

    fn active(&self) -> bool {
        !self.history.is_empty() || self.live.iter().any(|&l| l > 0.0)
    }
}

/// The width of the spectrogram's live spectrum in a display `width`
/// points wide.
fn gram_emitter(width: f32) -> f32 {
    (width * GRAM_EMITTER_SHARE).clamp(GRAM_EMITTER[0], GRAM_EMITTER[1])
}

/// A level's colour among `colours` at `GRAM_STOPS`; raised to
/// `GRAM_CONTRAST` first, so only the loud bands are bright (most of
/// music's bands sit in the upper half of the analyzer's range).
pub fn gram_colour(level: f32, colours: &[Color32; 4]) -> Color32 {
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
