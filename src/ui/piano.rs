//! A piano's keys lit by the notes heard (`audio::analysis::notes`), with
//! a bar over each.

use egui::{Color32, Mesh, Painter, Rect, Vec2, pos2};

use super::scene::{Scene, Sound};
use crate::audio::analysis::{Needs, notes};
use crate::palette;
use crate::settings::Visual;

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
