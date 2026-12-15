//! The notes heard (`audio::analysis::notes`) two ways: the twelve pitch
//! classes as trails rising from their names (a chromagram, `Chroma`), and
//! a piano's keys lit by their notes with a bar over each (`Piano`).
//! Paused, the trails stand; stopped, they roll out.

use std::collections::VecDeque;

use egui::{Align2, Color32, FontId, Mesh, Painter, Rect, Vec2, pos2};

use super::scene::{Roll, Scene, Sound};
use crate::audio::analysis::{Needs, notes};
use crate::palette;
use crate::settings::Visual;

/// The last 3.2 seconds of notes stream up from their names.
const NOTE_STEP: f32 = 0.04;
pub const NOTE_ROWS: usize = 80;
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

/// The chromagram: a row of the twelve classes every `NOTE_STEP`, the last
/// `NOTE_ROWS` kept.
#[derive(Default)]
pub struct Chroma {
    /// The rows kept, oldest first: each class's level, C first.
    pub rows: VecDeque<[f32; 12]>,
    roll: Roll,
    /// The classes heard now, whether anything is heard, and whether a
    /// note still sounds.
    now: [f32; 12],
    heard: bool,
    sounding: bool,
}

impl Chroma {
    /// Each pitch leaves a trail above its name. Width and brightness
    /// show its strength, length shows how long it has been sounding.
    pub fn paint(&self, painter: &Painter, rect: Rect) {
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
        let moved = self.roll.part(self.heard);
        let mut mesh = Mesh::default();
        for (c, &level) in self.now.iter().enumerate() {
            let x = rect.left() + pitch * (c as f32 + 0.5);
            let place = c as f32 / 11.0;
            let colour = colours.at(1.0, place);
            let width = |v: f32| half * v * (0.4 + 0.6 * v);
            let mut last = None;
            // A short triangular filter rounds the trail without
            // delaying the leading edge of a fresh note.
            let rows = std::iter::once((0.0, level)).chain(
                self.rows.iter().enumerate().rev().map(|(i, row)| {
                    let newer = self.rows.get(i + 1).map_or(level, |r| r[c]);
                    let older = self.rows[i.saturating_sub(1)][c];
                    let age = (self.rows.len() - 1 - i) as f32 + moved;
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
}

impl Scene for Chroma {
    fn needs(&self, _size: Vec2) -> Needs {
        Needs { notes: true, ..Needs::default() }
    }

    fn hear(&mut self, sound: &Sound, _size: Vec2) {
        let notes = sound.notes();
        self.now = notes.chroma;
        self.heard = sound.clock.heard();
        self.sounding = notes.active();
        let shown = sound.heard.is_some() || self.sounding
            || self.rows.iter().flatten().any(|&v| v > 0.0);
        let clock = sound.clock;
        match self.roll.due(clock.rate, clock.new, NOTE_STEP, clock.dt, shown) {
            Some(due) => {
                for _ in 0..due.min(NOTE_ROWS) {
                    if self.rows.len() == NOTE_ROWS {
                        self.rows.pop_front();
                    }
                    self.rows.push_back(self.now);
                }
            }
            None => self.rows.clear(),
        }
    }

    fn paint(&mut self, painter: &Painter, rect: Rect) {
        Chroma::paint(self, painter, rect)
    }

    fn active(&self) -> bool {
        self.sounding || !self.rows.is_empty()
    }
}

/// The piano: the keys' levels heard now.
#[derive(Default)]
pub struct Piano {
    /// The levels of the notes from `notes::LOWEST` up.
    keys: Vec<f32>,
    sounding: bool,
}

impl Piano {
    /// A piano's keys at the bottom, lit by their notes' levels, and a bar
    /// over each key; as many octaves about middle C as fit.
    pub fn paint(&self, painter: &Painter, rect: Rect) {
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
            self.keys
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
}

impl Scene for Piano {
    fn needs(&self, _size: Vec2) -> Needs {
        Needs { notes: true, ..Needs::default() }
    }

    fn hear(&mut self, sound: &Sound, _size: Vec2) {
        let notes = sound.notes();
        self.keys.clone_from(&notes.keys);
        self.sounding = notes.active();
    }

    fn paint(&mut self, painter: &Painter, rect: Rect) {
        Piano::paint(self, painter, rect)
    }

    fn active(&self) -> bool {
        self.sounding
    }
}
