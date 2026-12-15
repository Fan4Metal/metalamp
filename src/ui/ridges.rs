//! Ridges: the spectrum's levels across the display every `RIDGE_S`, the
//! newest line in front at the bottom and the older ones behind it,
//! higher, narrower and fainter, each hiding what is behind it, as the
//! cover of "Unknown Pleasures". The lines glide on to their next places
//! as the sound is heard; paused, they stand; stopped, silent lines push
//! them out.

use std::collections::VecDeque;

use egui::epaint::PathStroke;
use egui::{Mesh, Painter, Pos2, Rect, Shape, Vec2, pos2};

use super::draw::{level_at, smoothed};
use super::scene::{Roll, Scene, Sound};
use crate::palette;
use crate::settings::Visual;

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

#[derive(Default)]
pub struct Ridges {
    /// The lines kept, oldest first: the levels across, the lowest band
    /// first.
    pub lines: VecDeque<Vec<f32>>,
    /// The line heard now (the front one, not kept yet), and the share of
    /// the way the lines have moved on to their next places.
    pub live: Vec<f32>,
    pub moved: f32,
    pub roll: Roll,
}

impl Ridges {
    /// The ridges, the oldest line first: each fills the room down to its
    /// base line with the display's ground, hiding the lines behind it,
    /// then draws its line.
    pub fn paint(&self, painter: &Painter, rect: Rect) {
        let Some(points) = self.lines.back().map(Vec::len) else {
            return;
        };
        if points < 2 {
            return;
        }
        let lines = ridge_lines(rect.height());
        let n = self.lines.len();
        let height = rect.height() * RIDGE_HEIGHT;
        let spacing = (rect.height() - height - 2.0) / (lines - 1).max(1) as f32;
        let ground = palette::list_bg();
        let colours = palette::visual_for(Visual::Ridges);
        let cx = rect.center().x;
        let painter = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
        // Each line a share of the way on to its next place, so they glide
        // up between the lines kept; in front the line heard now, coming
        // up from under the bottom into the front place.
        let moved = self.moved;
        let live = Some(&self.live).filter(|l| l.len() == points);
        let all = self
            .lines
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
}

impl Scene for Ridges {
    fn hear(&mut self, sound: &Sound, size: Vec2) {
        let (rate, new, dt) = (sound.clock.rate, sound.clock.new, sound.clock.dt);
        let cap = ridge_lines(size.y);
        let points = ((size.x / RIDGE_PITCH) as usize).clamp(24, 160);
        if self.lines.front().is_some_and(|l| l.len() != points) {
            self.lines.clear();
        }
        let shown = self.lines.iter().any(|l| l.iter().any(|&v| v > 0.0));
        // The line heard now, every frame: the front one, coming
        // up into its place until it is kept.
        let line = match sound.levels(points) {
            Some(levels) => smoothed(&levels),
            None => vec![0.0; points],
        };
        match self.roll.due(rate, new, RIDGE_S, dt, shown) {
            Some(due) => {
                for _ in 0..due.min(cap) {
                    self.lines.push_back(line.clone());
                }
                while self.lines.len() > cap {
                    self.lines.pop_front();
                }
                // How far the lines have moved on to their next
                // places.
                self.moved = self.roll.part(rate > 0);
                self.live = line;
            }
            None => {
                self.lines.clear();
                self.live.clear();
                self.moved = 0.0;
            }
        }
    }

    fn paint(&mut self, painter: &Painter, rect: Rect) {
        Ridges::paint(self, painter, rect)
    }

    fn active(&self) -> bool {
        !self.lines.is_empty()
    }
}

/// How many ridges a display `height` points high shows.
pub fn ridge_lines(height: f32) -> usize {
    ((height / RIDGE_SPACING) as usize).clamp(6, 32)
}
