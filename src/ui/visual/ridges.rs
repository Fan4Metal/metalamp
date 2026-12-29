//! Ridges: the spectrum's levels across the display every `RIDGE_S`, the
//! newest line in front at the bottom and the older ones behind it,
//! higher, narrower, closer to one another and fainter, each hiding what
//! is behind it, as the cover of "Unknown Pleasures", but lit: slopes
//! with a side in the light and one in the shadow, and a beat's light
//! running over the crests to the horizon. The lines glide on to their
//! next places as the sound is heard; paused, they stand; stopped, silent
//! lines push them out.

use std::collections::VecDeque;

use egui::{Mesh, Painter, Pos2, Rect, Shape, Vec2, pos2};

use super::draw::{glow, haze, level_at, quad, ribbon, smoothed};
use super::scene::{Beat, Roll, Scene, Sound};
use crate::palette;
use crate::settings::Visual;

/// The ridges: a line every `RIDGE_S`, points across every `RIDGE_PITCH`,
/// a line every `RIDGE_SPACING` points of height; the front line's height
/// as a share of the display's and the share all of them stand on; the
/// share of the width at each end that slopes down to the base line, how
/// much narrower and fainter the line furthest back is, and how far the
/// land goes (the more, the closer the far lines stand to one another).
const RIDGE_S: f32 = 0.05;
const RIDGE_PITCH: f32 = 4.0;
const RIDGE_SPACING: f32 = 4.5;
const RIDGE_HEIGHT: f32 = 0.62;
const RIDGE_ROOM: f32 = 0.52;
const RIDGE_EDGE: f32 = 0.12;
const RIDGE_NARROWER: f32 = 0.26;
const RIDGE_FAINTER: f32 = 0.7;
const RIDGE_FAR: f32 = 1.2;

/// The bass is one hump: whole up to the first of these shares of the
/// width, gone into the peaks' relief by the second; how wide a mean its
/// levels take, as a share of the width.
const BASS: (f32, f32) = (0.16, 0.4);
const BASS_MEAN: f32 = 0.019;

/// A beat's light runs over the crests from the front to the horizon in
/// `WAVE_S`, `WAVE_WIDE` of the way long, and lights the sky there, which
/// goes dark in `SKY_S`.
const WAVE_S: f32 = 0.55;
const WAVE_WIDE: f32 = 0.13;
const SKY_S: f32 = 0.5;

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
    beat: Beat,
    /// The lights running to the horizon: how far (0: the front, 1: the
    /// horizon) and how strong; and the light of the sky.
    waves: Vec<(f32, f32)>,
    sky: f32,
}

/// How far up its room a line stands `depth` of the way back (0: the
/// front, 1: the horizon), in perspective.
fn risen(depth: f32) -> f32 {
    (1.0 - 1.0 / (1.0 + RIDGE_FAR * depth)) * (1.0 + RIDGE_FAR) / RIDGE_FAR
}

/// The heights of a line's `levels` (0..1): what stands out of its
/// neighbourhood stands higher, so dense music is a range of peaks, not
/// one plateau; but the bass (`bass`) by its level alone: a hump as wide as
/// the neighbourhood was cut by it into teeth.
fn relief(levels: &[f32]) -> Vec<f32> {
    let n = levels.len();
    let reach = (n / 12).max(2);
    let mut sums = vec![0.0; n + 1];
    for (i, &l) in levels.iter().enumerate() {
        sums[i + 1] = sums[i] + l.clamp(0.0, 1.0);
    }
    (0..n)
        .map(|i| {
            let (from, to) = (i.saturating_sub(reach), (i + reach + 1).min(n));
            let about = (sums[to] - sums[from]) / (to - from) as f32;
            let l = levels[i].clamp(0.0, 1.0);
            let h = 0.6 * l * l + 2.6 * l * (l - about);
            // Down to the plain in a curve, not cut off by it.
            let h = 0.5 * (h + (h * h + 0.03 * l * l).sqrt());
            let u = i as f32 / (n - 1).max(1) as f32;
            let h = h + (0.95 * l * l - h) * bass(u);
            let edge = (u.min(1.0 - u) / RIDGE_EDGE).min(1.0);
            // Bent towards the top, never cut off flat.
            (1.0 - (-1.35 * h).exp()) * edge * edge * (3.0 - 2.0 * edge)
        })
        .collect()
}

/// How much of the bass's hump there is at `place` (0..1) across.
fn bass(place: f32) -> f32 {
    let t = ((place - BASS.0) / (BASS.1 - BASS.0)).clamp(0.0, 1.0);
    1.0 - t * t * (3.0 - 2.0 * t)
}

/// `line` with its bass rounded: there the FFT's bins are wider than the
/// points, and the kick, the bass and their harmonics stand as teeth apart.
fn rounded(mut line: Vec<f32>) -> Vec<f32> {
    let n = line.len();
    let levels = line.clone();
    let wide = BASS_MEAN * n as f32;
    let reach = (3.0 * wide).ceil() as usize;
    for (i, out) in line.iter_mut().enumerate() {
        let share = bass(i as f32 / (n - 1).max(1) as f32);
        if share <= 0.0 {
            break;
        }
        let from = i.saturating_sub(reach);
        let (mut sum, mut weight) = (0.0, 0.0);
        for (j, l) in levels.iter().enumerate().take(i + reach + 1).skip(from) {
            let off = (j as f32 - i as f32) / wide;
            let w = (-0.5 * off * off).exp();
            sum += w * l;
            weight += w;
        }
        *out += (sum / weight - *out) * share;
    }
    line
}

/// `line` with a point more between each two, on the curve through them.
fn finer(line: &[f32]) -> Vec<f32> {
    let n = line.len();
    let mut out = Vec::with_capacity(2 * n);
    for i in 0..n {
        out.push(line[i]);
        if i + 1 < n {
            let (a, b) = (line[i.saturating_sub(1)], line[(i + 2).min(n - 1)]);
            out.push(((9.0 * (line[i] + line[i + 1]) - a - b) / 16.0).max(0.0));
        }
    }
    out
}

impl Ridges {
    /// The sky over the horizon, then the ridges, the oldest line first:
    /// each a slope lit from its left, down to its base line, hiding the
    /// lines behind it, with its crest over it.
    pub fn paint(&self, painter: &Painter, rect: Rect) {
        let Some(points) = self.lines.back().map(Vec::len) else {
            return;
        };
        if points < 2 {
            return;
        }
        let lines = ridge_lines(rect.height());
        let n = self.lines.len();
        let (height, room) = (rect.height() * RIDGE_HEIGHT, rect.height() * RIDGE_ROOM);
        let ground = palette::list_bg();
        let colours = palette::visual_for(Visual::Ridges);
        let painter = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
        let mut mesh = Mesh::default();
        self.paint_sky(&mut mesh, rect, rect.bottom() - 1.0 - room);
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
            let depth = (age / (lines - 1).max(1) as f32).min(1.0);
            let back = depth.max(0.0);
            let near = 1.0 / (1.0 + RIDGE_FAR * depth);
            let base = rect.bottom() - 1.0 - room * risen(depth);
            let width = rect.width() * (1.0 - RIDGE_NARROWER * risen(back));
            let tall = height * (0.3 + 0.7 * near);
            let left = rect.center().x - width / 2.0;
            // The oldest fades as it goes.
            let fade = (1.0 - RIDGE_FAINTER * back) * (lines as f32 - age).clamp(0.0, 1.0);
            let mut heights = relief(line);
            // The near ones are seen well enough to be smooth.
            if near > 0.62 {
                heights = finer(&heights);
            }
            let last = heights.len() - 1;
            let crest: Vec<Pos2> = heights
                .iter()
                .enumerate()
                .map(|(j, h)| pos2(left + width * j as f32 / last as f32, base - tall * h))
                .collect();
            // The attack belongs to this pair of rows, so its highlight
            // recedes with the peak when newer audio enters the history.
            let attacks: Vec<f32> = previous
                .into_iter()
                .flat_map(|older| {
                    line.iter()
                        .zip(older)
                        .map(|(now, then)| ((now - then - 0.035) * 7.0).clamp(0.0, 1.0))
                })
                .collect();
            previous = Some(line);
            let wave = self.wave(back);
            // The crest's colour and light at its points: what lies flat
            // is dim, a peak bright, a struck one and the wave's pale.
            let lights: Vec<_> = heights
                .iter()
                .enumerate()
                .map(|(j, h)| {
                    let place = j as f32 / last as f32;
                    let up = h.sqrt();
                    let struck = level_at(&attacks, place) * (1.0 - 0.55 * back);
                    let wave = wave * (0.25 + up).min(1.0);
                    let lit = (0.24 + 1.15 * up + 0.5 * struck + 0.6 * wave).min(1.0);
                    let pale = (0.85 * struck + 0.5 * wave).min(1.0);
                    let c = colours
                        .at((1.1 * up).clamp(0.35, 1.0), place)
                        .lerp_to_gamma(colours.peak(place), pale);
                    (c, lit * fade)
                })
                .collect();
            // The slope: the side to the left in the light, the other in
            // the shadow, both down to the ground's dark at the base.
            let first = mesh.vertices.len() as u32;
            let foot = base + 1.0;
            // The way the slope faces, over a few points about: the light
            // turns into the shadow round a peak, not at an edge.
            let reach = if last >= points { 5 } else { 2 };
            for (j, &p) in crest.iter().enumerate() {
                let (a, b) = (crest[j.saturating_sub(reach)], crest[(j + reach).min(last)]);
                let steep = (a.y - b.y) / (b.x - a.x).max(1e-3);
                let side = 0.5 + 0.5 * (steep * 1.8).clamp(-1.0, 1.0);
                // In its own colour, struck or not: a pale slope is grey.
                let lit = lights[j].1;
                let c = colours.at(1.0, j as f32 / last as f32);
                let up = heights[j].sqrt();
                let shine = ((0.05 + (0.12 + 0.95 * side * side + 0.3 * wave) * up) * lit).min(0.7);
                let middle = pos2(p.x, p.y + (foot - p.y) * 0.55);
                mesh.colored_vertex(p, ground.lerp_to_gamma(c, shine));
                mesh.colored_vertex(middle, ground.lerp_to_gamma(c, 0.35 * shine));
                mesh.colored_vertex(pos2(p.x, foot), ground);
            }
            for j in 0..last as u32 {
                let (a, b) = (first + 3 * j, first + 3 * (j + 1));
                for k in 0..2 {
                    mesh.add_triangle(a + k, a + k + 1, b + k + 1);
                    mesh.add_triangle(a + k, b + k + 1, b + k);
                }
            }
            if near > 0.5 {
                haze(&mut mesh, &crest, 5.0 * near, |j, _| {
                    let (c, lit) = lights[j];
                    glow(c, (0.3 * heights[j] + 0.25 * wave) * lit)
                });
            }
            let half = 0.25 + 0.4 * near;
            ribbon(
                &mut mesh,
                &crest,
                |j| half * (0.7 + 0.5 * heights[j]),
                |j, _| lights[j].0.gamma_multiply(lights[j].1),
                false,
            );
        }
        painter.add(Shape::mesh(mesh));
    }

    /// The beats' light on the crests `depth` of the way back.
    fn wave(&self, depth: f32) -> f32 {
        self.waves
            .iter()
            .map(|&(at, strength)| {
                let off = (depth - at) / WAVE_WIDE;
                strength * (-off * off).exp() * (1.0 - 0.3 * at.max(0.0))
            })
            .sum::<f32>()
            .min(1.0)
    }

    /// The light of the sky over the `horizon`: a little of the sound that
    /// goes there, and the beats that got there.
    fn paint_sky(&self, mesh: &mut Mesh, rect: Rect, horizon: f32) {
        const PIECES: usize = 24;
        let Some(gone) = self.lines.front() else {
            return;
        };
        let colours = palette::visual_for(Visual::Ridges);
        let up = (horizon - rect.top()) * 0.95;
        let at = |i: usize| {
            let u = i as f32 / PIECES as f32;
            let edge = (u.min(1.0 - u) * 2.6).min(1.0);
            let edge = edge * edge * (3.0 - 2.0 * edge);
            let light = 0.12 * level_at(gone, u) + 0.3 * self.sky;
            (rect.left() + rect.width() * u, colours.at(0.75, u), light * edge)
        };
        for i in 0..PIECES {
            let ((x0, c0, l0), (x1, c1, l1)) = (at(i), at(i + 1));
            // Fading as light does: quickly, then slowly.
            let (mut y, mut share) = (horizon + 8.0, 0.0);
            for (to, next) in [(0.0, 1.0), (0.35, 0.4), (0.7, 0.1), (1.0, 0.0)] {
                let above = horizon - up * to;
                quad(
                    mesh,
                    [pos2(x0, y), pos2(x1, y), pos2(x1, above), pos2(x0, above)],
                    [
                        glow(c0, l0 * share),
                        glow(c1, l1 * share),
                        glow(c1, l1 * next),
                        glow(c0, l0 * next),
                    ],
                );
                (y, share) = (above, next);
            }
        }
    }

    /// Moves the beats' light on by `dt` seconds.
    fn shine(&mut self, dt: f32) {
        self.sky *= (-dt / SKY_S).exp();
        for wave in &mut self.waves {
            let before = wave.0;
            wave.0 += dt / WAVE_S;
            if before < 1.0 && wave.0 >= 1.0 {
                self.sky = self.sky.max(wave.1);
            }
        }
        self.waves.retain(|w| w.0 < 1.0 + 2.0 * WAVE_WIDE);
        if let Some(strength) = self.beat.struck() {
            self.waves.push((-WAVE_WIDE, strength.clamp(0.0, 1.0)));
        }
    }
}

impl Scene for Ridges {
    fn hear(&mut self, sound: &Sound, size: Vec2) {
        let (rate, new, dt) = (sound.clock.rate, sound.clock.new, sound.clock.dt);
        let cap = ridge_lines(size.y);
        self.beat.hear(sound);
        self.beat.follow(sound.heard.is_some(), sound.clock.elapsed());
        self.shine(sound.clock.elapsed());
        let points = ((size.x / RIDGE_PITCH) as usize).clamp(24, 160);
        if self.lines.front().is_some_and(|l| l.len() != points) {
            self.lines.clear();
        }
        let shown = self.lines.iter().any(|l| l.iter().any(|&v| v > 0.0));
        // The line heard now, every frame: the front one, coming
        // up into its place until it is kept.
        let line = match sound.levels(points) {
            Some(levels) => rounded(smoothed(&levels)),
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
                self.waves.clear();
                self.sky = 0.0;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peaks_stand_out_of_dense_music() {
        // A plateau with a peak a little over it, as dense music is.
        let mut levels = vec![0.6; 100];
        levels[50] = 0.8;
        let h = relief(&levels);
        assert!(h[50] > 1.8 * h[30], "{} {}", h[50], h[30]);
        assert!(h.iter().all(|h| (0.0..1.0).contains(h)));
        assert_eq!((h[0], h[99]), (0.0, 0.0));
        // Silence is the plain, the loudest still under the top.
        assert!(relief(&[0.0; 40]).iter().all(|&h| h == 0.0));
        assert!(relief(&[1.0; 40]).iter().all(|&h| h < 1.0));
        // The points between keep those they stand between.
        let fine = finer(&h);
        assert_eq!(fine.len(), 199);
        assert_eq!(fine[100], h[50]);
    }

    #[test]
    fn the_bass_is_one_hump() {
        // A kick, a bass note and its harmonic, with dips between them.
        let mut levels = vec![0.3; 160];
        for (i, l) in levels.iter_mut().enumerate().take(48) {
            *l = 0.7 + 0.1 * (i as f32 * std::f32::consts::TAU / 11.0).cos();
        }
        let h = relief(&rounded(levels.clone()));
        // Past the slope at the edge, before the peaks' relief.
        let dips = |h: &[f32]| {
            let (low, high) = h[20..34].iter().fold((1.0f32, 0.0f32), |(a, b), &v| (a.min(v), b.max(v)));
            high - low
        };
        assert!(dips(&h) < 0.12, "{}", dips(&h));
        // The treble is as it was.
        assert_eq!(rounded(levels.clone())[80..], levels[80..]);
        assert!(rounded(vec![0.0; 24]).iter().all(|&l| l == 0.0));
    }

    #[test]
    fn a_beat_runs_to_the_horizon_and_lights_the_sky() {
        let mut r = Ridges::default();
        r.beat.pulse.struck = Some(1.0);
        r.shine(0.01);
        r.beat.pulse.struck = None;
        r.shine(0.2);
        let front = r.wave(0.0);
        assert!(r.wave(0.25) > 0.5 && front < 0.3, "{} {front}", r.wave(0.25));
        assert_eq!(r.sky, 0.0);
        for _ in 0..5 {
            r.shine(0.1);
        }
        assert!(r.sky > 0.5, "{}", r.sky);
        for _ in 0..30 {
            r.shine(0.1);
        }
        assert!(r.waves.is_empty() && r.sky < 0.05);
        // Perspective: the front at the bottom, the horizon at the top,
        // the far lines closer to one another.
        assert!(risen(0.0) == 0.0 && (risen(1.0) - 1.0).abs() < 1e-5);
        assert!(risen(0.1) > 1.5 * (risen(1.0) - risen(0.9)));
    }
}
