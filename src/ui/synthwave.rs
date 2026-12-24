//! Synthwave: a flight over a grid receding to the horizon, as the
//! genre's pictures draw it. A row of the analyzer's levels comes in at
//! the horizon every `ROW_S` and moves towards the viewer, row by row,
//! smoothly between them (the share of the next row due); the rows are
//! drawn in perspective (a row at depth `z` lies `1/z` of the floor's
//! height under the horizon, its width `1/z` of the world's), the bands
//! mirrored from the middle outwards, a flat road in the middle and
//! mountains on both sides as high as their bands are loud. The rows are
//! drawn from the furthest: each fills the room under its mountains with
//! the display's ground, hiding what is behind, then the lines to the row
//! behind it and its own line. Further rows fade into the dark. Each
//! beat sends a wave of light along the grid towards the viewer. Over the
//! horizon a striped sun, behind the mountains, its stripes sinking as the
//! road goes by, its light on the road, and stars that twinkle with the
//! treble, now and then one falling on a beat. Palms stand along the road,
//! a pair on each beat; a car drives ahead, its tail lights flaring on the
//! beats. Paused, it stands; stopped, flat rows come in until the
//! mountains are gone.
//!
//! While the tempo is sure (`BeatInfo::locked`) the flight keeps to it:
//! `ROWS_PER_BEAT` rows a beat (the speed eased to the tempo over
//! `FOLLOW_S`), the row coming in on a beat of the bar drawn brighter, so
//! the beats cross the horizon and come on as lines; a wave of light, sent
//! by `BeatInfo::hit`, takes a beat to cross the grid.

use std::collections::VecDeque;

use egui::epaint::PathStroke;
use egui::{Color32, Mesh, Painter, Pos2, Rect, Shape, Stroke, Vec2, pos2, vec2};

use super::draw::{Rng, blob, ellipse, glow, quad, ribbon, smoothed};
use super::scene::{Beat, Scene, Sound};
use crate::palette;

/// The bands of a row.
pub const BANDS: usize = 24;
/// A row comes in this often; this many are shown.
const ROW_S: f32 = 0.06;
const ROWS: usize = 28;
/// The nearest row's depth as it leaves, the furthest's as it comes.
const NEAR: f32 = 0.9;
const FAR: f32 = 12.0;
/// Time for a beat's light to cross the grid, and the half width of
/// the lit band as a fraction of that journey.
const WAVE_S: f32 = 0.48;
const WAVE_WIDTH: f32 = 0.18;
/// The tempo sure: rows a beat, and the seconds a row takes at the
/// fastest and the slowest; the speed follows the tempo in about
/// `FOLLOW_S`. A wave then crosses in a beat, within `WAVE_RANGE_S`.
const ROWS_PER_BEAT: f32 = 8.0;
const ROW_RANGE_S: (f32, f32) = (0.035, 0.12);
const FOLLOW_S: f32 = 1.0;
const WAVE_RANGE_S: (f32, f32) = (0.3, 1.0);
/// The horizon, as a share of the display's height from its top.
const HORIZON: f32 = 0.48;
/// The world's width at depth 1, in display widths.
const WIDTH: f32 = 5.0;
/// A full band's mountain, in floor heights at depth 1; levels raised to
/// `POWER`; the road's half width, and where the mountains are whole, as
/// shares of the half width.
const MOUNTAIN: f32 = 4.0;
const POWER: f32 = 1.6;
const ROAD: f32 = 0.06;
const SLOPES: f32 = 0.25;
/// The sun's radius, as a share of the sky's height; its stripes' pitch
/// as a share of its radius.
const SUN: f32 = 0.85;
const STRIPES: f32 = 0.16;
/// The stripes sink by one in this many rows.
const STRIPE_ROWS: f32 = 16.0;
/// The palms: a pair on the row of a beat, else after this many rows (the
/// tempo sure, after `PALMS_LATE`: a beat was missed); how far from the
/// middle, as a share of the half width, and how high, in floor heights
/// at depth 1.
const PALM_ROWS: usize = 8;
const PALMS_LATE: usize = 12;
const PALM_AT: f32 = 0.2;
const PALM: f32 = 1.15;
/// The stars, and the least seconds between two falling, each for
/// `FALL_S`.
const STARS: usize = 90;
const FALLS_EVERY_S: f32 = 7.0;
const FALL_S: f32 = 0.8;
/// The car shows in a display at least this many points high.
const CAR_FROM: f32 = 60.0;

/// A star: its place in the sky (shares of its width and height), size
/// and the phase of its twinkle.
struct Star {
    at: Vec2,
    size: f32,
    phase: f32,
}

pub struct Synthwave {
    /// The rows, the nearest (oldest) first: the bands' levels; beside
    /// them, whether each came in on a beat of the bar.
    rows: VecDeque<Vec<f32>>,
    accents: VecDeque<bool>,
    /// A beat of the bar heard, for the next row to come in.
    accent_due: bool,
    /// Rows owed (the fraction: how far towards the next one), and the
    /// seconds a row takes now.
    due: f32,
    row_s: f32,
    /// The beat heard and the tempo (`scene::Beat`), set before each feed.
    pub beat: Beat,
    /// Distance travelled and strength of each pulse still on the grid.
    waves: Vec<(f32, f32)>,
    /// Beside the rows, whether a pair of palms stands on each; the rows
    /// since the last pair.
    palms: VecDeque<bool>,
    unplanted: usize,
    /// The rows flown over (round again at `ROUND`), and the seconds heard
    /// (at `ROUND` too): what sinks the stripes and twinkles.
    flown: f32,
    time: f32,
    stars: Vec<Star>,
    /// The star falling: where from (shares of the sky), which way across
    /// and how long since; the seconds since the last one.
    falling: Option<(Vec2, f32, f32)>,
    unfallen: f32,
    rng: Rng,
}

/// The clocks go round here, a whole number of stripes and of twinkles.
const ROUND: f32 = 1024.0;

impl Default for Synthwave {
    fn default() -> Self {
        Self::new()
    }
}

impl Synthwave {
    pub fn new() -> Synthwave {
        // The same sky each time.
        let mut sky = Rng::default();
        let stars = (0..STARS)
            .map(|_| Star {
                at: vec2(sky.unit(), sky.unit().powf(1.3)),
                size: 0.35 + 0.6 * sky.unit().powi(3),
                phase: sky.unit(),
            })
            .collect();
        Synthwave {
            rows: VecDeque::new(),
            accents: VecDeque::new(),
            accent_due: false,
            due: 0.0,
            row_s: ROW_S,
            beat: Beat::new(),
            waves: Vec::new(),
            palms: VecDeque::new(),
            unplanted: 0,
            flown: 0.0,
            time: 0.0,
            stars,
            falling: None,
            unfallen: 0.0,
            rng: Rng::from_clock(),
        }
    }

    /// Moves on with `heard`: the levels heard now and the seconds of
    /// sound heard since the frame before; `None`: nothing is heard, and
    /// flat rows come in for `dt` seconds.
    pub fn feed(&mut self, heard: Option<(Vec<f32>, f32)>, dt: f32) {
        let sounding = heard.is_some();
        let (row, seconds) = match heard {
            Some((levels, seconds)) => {
                if self.rows.is_empty() {
                    // A flat field to fly over from the start.
                    self.rows = VecDeque::from(vec![vec![0.0; levels.len()]; ROWS]);
                    self.accents = VecDeque::from(vec![false; ROWS]);
                    self.palms = (0..ROWS).map(|j| j % PALM_ROWS == PALM_ROWS / 2).collect();
                }
                (levels, seconds)
            }
            None => {
                let mountains = self.rows.iter().any(|r| r.iter().any(|&l| l > 0.0));
                if self.waves.is_empty() && !mountains {
                    *self = Self::new();
                    return;
                }
                let width = self.rows.back().map_or(BANDS, Vec::len);
                (vec![0.0; width], dt)
            }
        };
        if seconds <= 0.0 {
            return;
        }
        // The tempo sure, the flight and the waves keep to its beat.
        self.beat.follow(sounding, seconds);
        let (r, locked) = (self.beat.rhythm, self.beat.locked());
        let beat_s = if locked { 60.0 / r.bpm } else { 0.0 };
        let target = if locked { (beat_s / ROWS_PER_BEAT).clamp(ROW_RANGE_S.0, ROW_RANGE_S.1) } else { ROW_S };
        self.row_s += (target - self.row_s) * (1.0 - (-seconds / FOLLOW_S).exp());
        let wave_s = if locked { beat_s.clamp(WAVE_RANGE_S.0, WAVE_RANGE_S.1) } else { WAVE_S };
        // A stroke can fall between two rows. Follow the audio clock,
        // including its pauses, independently of the landscape's speed.
        for (distance, _) in &mut self.waves {
            *distance += seconds / wave_s;
        }
        self.waves.retain(|&(d, _)| d < 1.0 + WAVE_WIDTH);
        let kick = self.beat.struck();
        if let Some(strength) = kick {
            self.waves.push((0.0, strength));
        }
        self.accent_due |= locked && r.struck;
        self.time = (self.time + seconds) % ROUND;
        self.flown = (self.flown + seconds / self.row_s) % ROUND;
        self.unfallen += seconds;
        self.falling = self
            .falling
            .map(|(from, way, since)| (from, way, since + seconds))
            .filter(|f| f.2 < FALL_S);
        if kick.is_some_and(|k| k > 0.5) && self.unfallen > FALLS_EVERY_S {
            // Away from the sun, on either side.
            let way = if self.rng.unit() < 0.5 { -1.0 } else { 1.0 };
            let x = 0.5 + way * self.rng.between(0.1, 0.32);
            self.falling = Some((vec2(x, self.rng.between(0.02, 0.35)), way, 0.0));
            self.unfallen = -self.rng.between(0.0, FALLS_EVERY_S);
        }
        self.due += seconds / self.row_s;
        let new = self.due as usize;
        self.due -= new as f32;
        for _ in 0..new.min(ROWS) {
            self.rows.push_back(row.clone());
            let accent = std::mem::take(&mut self.accent_due);
            self.accents.push_back(accent);
            self.unplanted += 1;
            let late = if locked { PALMS_LATE } else { PALM_ROWS };
            let plant = sounding && (accent || self.unplanted >= late);
            if plant {
                self.unplanted = 0;
            }
            self.palms.push_back(plant);
        }
        while self.rows.len() > ROWS {
            self.rows.pop_front();
        }
        while self.accents.len() > self.rows.len() {
            self.accents.pop_front();
        }
        while self.palms.len() > self.rows.len() {
            self.palms.pop_front();
        }
    }

    /// Something still shows: keep repainting.
    pub fn active(&self) -> bool {
        !self.rows.is_empty()
    }

    /// Equal steps in log depth spread the light across more of the
    /// visible road. At constant world speed it would spend most of
    /// its time bunched up on the horizon.
    fn light(&self, z: f32) -> f32 {
        if self.waves.is_empty() {
            return 0.0;
        }
        let distance = (FAR / z).ln() / (FAR / NEAR).ln();
        self.waves
            .iter()
            .map(|&(front, strength)| {
                let x = (distance - front) / WAVE_WIDTH;
                strength * (1.0 - x * x).max(0.0).powi(2)
            })
            .fold(0.0, f32::max)
    }

    pub fn paint(&self, painter: &Painter, rect: Rect) {
        let n = self.rows.len();
        if n < 2 || rect.height() < 8.0 {
            return;
        }
        let painter = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
        let colours = palette::visual_for(crate::settings::Visual::Synthwave);
        let ground = palette::list_bg();
        let horizon = rect.top() + rect.height() * HORIZON;
        let floor = rect.bottom() - horizon;
        let cx = rect.center().x;
        let world = WIDTH * rect.width();
        let project = |u: f32, z: f32, h: f32| {
            pos2(
                cx + (u - 0.5) * world / z,
                horizon + floor * (1.0 - h * MOUNTAIN) / z,
            )
        };
        let place = move |p: Pos2| ((p.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
        // The furthest row's bass swells the sun.
        let bass = self.rows.back().map_or(0.0, |r| {
            let low = (r.len() / 6).max(1).min(r.len());
            r[..low].iter().sum::<f32>() / low.max(1) as f32
        });

        let dark = colours.is_dark();
        let kick = self.beat.kick();
        let r = ((horizon - rect.top()) * SUN * (1.0 + 0.06 * bass)).min(rect.width() / 3.0);
        let sun = pos2(cx, horizon);
        let mut mesh = Mesh::default();
        self.paint_sky(&mut mesh, rect, sun, r, colours);
        self.paint_sun(&mut mesh, sun, r, colours);
        // Its light on the road.
        let (near, far) = (rect.bottom(), horizon + 1.0);
        let lit = |half: f32, y: f32, light: f32, mesh: &mut Mesh, to: (f32, f32, f32)| {
            let c = colours.at(0.45, 0.5).lerp_to_gamma(colours.at(1.0, 0.5), 0.4);
            let (a, b) = (glow(c, light, dark), glow(c, to.2, dark));
            for side in [-1.0, 1.0] {
                quad(
                    mesh,
                    [pos2(cx, y), pos2(cx + side * half, y), pos2(cx + side * to.0, to.1), pos2(cx, to.1)],
                    [a, Color32::TRANSPARENT, Color32::TRANSPARENT, b],
                );
            }
        };
        let middle = far + (near - far) * 0.4;
        let light = 0.38 + 0.25 * kick;
        lit(r * 1.05, far, light, &mut mesh, (r * 0.8, middle, light * 0.4));
        lit(r * 0.8, middle, light * 0.4, &mut mesh, (r * 0.6, near, 0.0));
        painter.add(mesh);
        painter.hline(
            rect.x_range(),
            horizon,
            Stroke::new(1.0, colours.at(0.85, 0.5).gamma_multiply(0.8)),
        );

        // The rows, each at its depth, the nearest leaving as the next
        // comes in at the horizon.
        let step = (FAR - NEAR) / ROWS as f32;
        let depth = |j: usize| NEAR + (j as f32 + 1.0 - self.due) * step;
        let fog =
            |z: f32| 0.08 + 0.92 * (1.0 - (z - NEAR) / (FAR - NEAR)).clamp(0.0, 1.0).powf(0.7);
        let grid = move |p: Pos2, shade: f32, light: f32| {
            let at = place(p);
            let base = colours.at(0.85, at);
            if light == 0.0 {
                return base.gamma_multiply(shade);
            }
            base.lerp_to_gamma(colours.peak(at), 0.85 * light)
                .gamma_multiply(shade + (1.0 - shade) * 0.55 * light)
        };
        let rows: Vec<(f32, Vec<Pos2>, Vec<Pos2>)> = self
            .rows
            .iter()
            .enumerate()
            .map(|(j, row)| {
                let z = depth(j);
                let columns = 2 * row.len().max(2) - 1;
                let (mut line, mut flat) =
                    (Vec::with_capacity(columns), Vec::with_capacity(columns));
                for c in 0..columns {
                    let u = c as f32 / (columns - 1) as f32;
                    let d = (u - 0.5).abs() * 2.0;
                    let h = mountain(row, d);
                    line.push(project(u, z, h));
                    flat.push(project(u, z, 0.0));
                }
                (z, line, flat)
            })
            .collect();
        for j in (0..n).rev() {
            let (z, line, flat) = &rows[j];
            if *z < 0.3 {
                continue;
            }
            let shade = fog(*z);
            let light = self.light(*z);
            // Under the mountains, the ground hides what is behind.
            let mut mesh = Mesh::default();
            for c in 0..line.len() - 1 {
                if line[c].y >= flat[c].y && line[c + 1].y >= flat[c + 1].y {
                    continue;
                }
                // A tint under the crests, more the higher they stand.
                let face = |c: usize| {
                    let up = ((flat[c].y - line[c].y) * z / floor / MOUNTAIN).clamp(0.0, 1.0);
                    let tint = (0.06 + 0.2 * up + 0.12 * light) * shade;
                    ground.lerp_to_gamma(colours.at(0.6, place(line[c])), tint)
                };
                quad(
                    &mut mesh,
                    [line[c], line[c + 1], flat[c + 1], flat[c]],
                    [face(c), face(c + 1), ground, ground],
                );
            }
            if light > 0.0 {
                // Follow the crest itself. Nearer mountains will hide
                // this glow just as they hide the grid behind them.
                let half = (floor * (0.03 + 0.09 * shade)).clamp(1.5, 10.0);
                ribbon(
                    &mut mesh,
                    line,
                    |_| half,
                    |_, p| glow(colours.at(0.85, place(p)), 0.32 * light * shade, colours.is_dark()),
                    true,
                );
            }
            painter.add(mesh);
            // The lines to the row behind.
            if let Some((behind, back, _)) = rows.get(j + 1) {
                let mid = (z + behind) / 2.0;
                let shade = fog(mid);
                let light = self.light(mid) * 0.65;
                for (a, b) in line.iter().zip(back) {
                    painter.line_segment(
                        [*a, *b],
                        Stroke::new(1.0, grid(*a, shade, light)),
                    );
                }
            }
            // A row that came in on a beat of the bar: a brighter line.
            let accent = self.accents.get(j).copied().unwrap_or(false);
            let (width, lit) = if accent { (1.8, light.max(0.45)) } else { (1.0, light) };
            painter.add(Shape::line(
                line.clone(),
                PathStroke::new_uv(width + 0.8 * light, move |_, p| grid(p, shade, lit)),
            ));
            if self.palms.get(j).copied().unwrap_or(false) {
                let mut mesh = Mesh::default();
                // Out of the haze at the horizon, not at once.
                let seen = ((FAR - z) / 2.0).clamp(0.0, 1.0);
                for side in [-1.0, 1.0] {
                    let h = mountain(&self.rows[j], PALM_AT);
                    let foot = project(0.5 + side * PALM_AT / 2.0, *z, h);
                    let at = place(foot);
                    let body = ground.lerp_to_gamma(colours.at(0.0, at), 0.7).gamma_multiply(seen);
                    let rim = colours
                        .at(0.6, at)
                        .lerp_to_gamma(colours.peak(at), 0.2 + 0.6 * light)
                        .gamma_multiply(seen * (0.35 + 0.65 * shade));
                    palm(&mut mesh, foot, PALM * floor / z, side, body, rim);
                }
                painter.add(mesh);
            }
        }
        if rect.height() >= CAR_FROM {
            let mut mesh = Mesh::default();
            let half = (rect.height() * 0.25).min(rect.width() * 0.06);
            // Over the bumps of the road.
            let bump = (self.flown * std::f32::consts::TAU / 4.0).sin() * 0.25 + kick * 0.6;
            // From side to side of its lane, slowly.
            let sway = (self.flown * std::f32::consts::TAU / 128.0).sin() * 0.16 * half;
            let at = pos2(cx + sway, rect.bottom() - rect.height() * 0.045 - bump);
            car(&mut mesh, at, half, kick, colours);
            painter.add(mesh);
        }
    }

    /// The sky: its glow over the horizon, the stars and the one falling.
    fn paint_sky(&self, mesh: &mut Mesh, rect: Rect, sun: Pos2, r: f32, colours: palette::VisualPalette) {
        let dark = colours.is_dark();
        let high = sun.y - rect.top();
        let middle = sun.y - high * 0.45;
        let (low, up) = (colours.at(0.45, 0.5), colours.at(0.15, 0.5));
        let (low, up) = (low.gamma_multiply(0.3), up.gamma_multiply(0.3));
        for (y0, y1, a, b) in [(rect.top(), middle, Color32::TRANSPARENT, up), (middle, sun.y, up, low)] {
            quad(
                mesh,
                [
                    pos2(rect.left(), y0),
                    pos2(rect.right(), y0),
                    pos2(rect.right(), y1),
                    pos2(rect.left(), y1),
                ],
                [a, a, b, b],
            );
        }
        if dark {
            let treble = self.rows.back().map_or(0.0, |r| {
                let high = &r[r.len() * 2 / 3..];
                high.iter().sum::<f32>() / high.len().max(1) as f32
            });
            // As thick in a narrow display as in a wide one.
            let shown = (STARS as f32 * rect.width() / 760.0) as usize;
            for star in self.stars.iter().take(shown) {
                let p = pos2(rect.left() + rect.width() * star.at.x, rect.top() + high * star.at.y);
                if (p - sun).length() < r * 1.15 {
                    continue;
                }
                // Whole turns in a `ROUND`.
                let turn = self.time * (0.25 + 0.5 * (star.phase * 4.0).floor() / 4.0) + star.phase;
                let twinkle = 0.5 + 0.5 * (turn * std::f32::consts::TAU).sin();
                let light = (0.35 + (0.4 + 1.2 * treble) * twinkle) * (1.0 - 0.7 * star.at.y);
                let c = colours.peak(star.at.x).lerp_to_gamma(colours.at(0.85, star.at.x), star.phase * 0.7);
                let size = star.size * (1.0 + 0.4 * treble * twinkle);
                ellipse(mesh, p, Vec2::splat(size * 3.2), glow(c, 0.35 * light, true));
                mesh.add_colored_rect(
                    Rect::from_center_size(p, Vec2::splat(size * 1.6)),
                    c.gamma_multiply(light.min(1.0)),
                );
            }
        }
        if let Some((from, way, since)) = self.falling {
            let t = since / FALL_S;
            let reach = rect.height() * 1.3;
            let at = |t: f32| {
                pos2(rect.left() + rect.width() * from.x, rect.top() + high * from.y)
                    + vec2(way * reach * t, high * 0.4 * t)
            };
            // Its tail behind it, both gone at the end.
            let light = (t * 6.0).min(1.0) * (1.0 - t);
            let tail: Vec<Pos2> = (0..8).map(|i| at((t - 0.3 * (1.0 - i as f32 / 7.0)).max(0.0))).collect();
            let c = colours.peak(from.x);
            ribbon(
                mesh,
                &tail,
                |i| 0.1 + 0.6 * i as f32 / 7.0,
                |i, _| c.gamma_multiply(light * (i as f32 / 7.0).powi(2)),
                false,
            );
            ellipse(mesh, at(t), Vec2::splat(5.0), glow(c, 0.7 * light, dark));
        }
    }

    /// The sun on the horizon at `sun`, `r` its radius: a halo that swells
    /// on a beat, and slices of a disc whose lower half is cut by stripes,
    /// wider towards the horizon, sinking.
    fn paint_sun(&self, mesh: &mut Mesh, sun: Pos2, r: f32, colours: palette::VisualPalette) {
        const SLICE: f32 = 0.5;
        const FEATHER: f32 = 0.7;
        let kick = self.beat.kick();
        let halo = r * (1.75 + 0.35 * kick);
        let warm = colours.at(0.45, 0.5).lerp_to_gamma(colours.at(1.0, 0.85), 0.35);
        ellipse(mesh, sun, vec2(halo * 1.25, halo), glow(warm, 0.42 + 0.25 * kick, colours.is_dark()));
        let (top, foot) = (colours.at(1.0, 0.85), colours.at(0.45, 0.0));
        let pitch = (r * STRIPES).max(3.0);
        let sunk = (self.flown / STRIPE_ROWS).fract() * pitch;
        let mut y = sun.y - r;
        while y < sun.y {
            let y1 = (y + SLICE).min(sun.y);
            let up = sun.y - (y + y1) / 2.0;
            let t = 1.0 - up / r;
            let lower = t - 0.5;
            let whole = if lower > 0.0 {
                // How far over the stripe's foot, in points; its edges soft.
                let into = (up + sunk) % pitch;
                let gap = pitch * (0.1 + 0.9 * lower);
                (into - gap).min(pitch - into + 0.5).clamp(0.0, 1.0)
            } else {
                1.0
            };
            if whole > 0.0 {
                let half = (r * r - up * up).max(0.0).sqrt();
                let c = top.lerp_to_gamma(foot, t).gamma_multiply(whole);
                mesh.add_colored_rect(Rect::from_min_max(pos2(sun.x - half, y), pos2(sun.x + half, y1)), c);
                for side in [-1.0, 1.0] {
                    let (a, b) = (sun.x + side * half, sun.x + side * (half + FEATHER));
                    quad(
                        mesh,
                        [pos2(a, y), pos2(b, y), pos2(b, y1), pos2(a, y1)],
                        [c, Color32::TRANSPARENT, Color32::TRANSPARENT, c],
                    );
                }
            }
            y = y1;
        }
    }
}

/// A palm `size` points high on `foot`, leaning over the road from its
/// `side`: a dark `body` with a `rim` of light.
fn palm(mesh: &mut Mesh, foot: Pos2, size: f32, side: f32, body: Color32, rim: Color32) {
    const STEPS: usize = 6;
    if size < 1.5 {
        return;
    }
    let line = 0.25 + 0.007 * size;
    let share = |i: usize| i as f32 / STEPS as f32;
    let trunk: Vec<Pos2> = (0..=STEPS)
        .map(|i| {
            let t = share(i);
            foot + vec2(-side * 0.16 * size * t * t, -size * t)
        })
        .collect();
    ribbon(mesh, &trunk, |i| size * (0.03 - 0.014 * share(i)), |_, _| body, false);
    // The light on the side to the sun.
    let lit: Vec<Pos2> = trunk
        .iter()
        .enumerate()
        .map(|(i, p)| *p + vec2(-side * size * (0.03 - 0.014 * share(i)), 0.0))
        .collect();
    ribbon(mesh, &lit, |_| line, |i, _| rim.gamma_multiply(0.3 + 0.6 * share(i)), false);
    let crown = trunk[STEPS];
    // The leaves: out and up, then hanging; the ones behind first.
    for (angle, long) in [
        (-1.95f32, 0.34),
        (-1.2, 0.34),
        (-2.6, 0.44),
        (-0.55, 0.44),
        (-3.2, 0.44),
        (0.05, 0.44),
        (-3.75, 0.32),
        (0.6, 0.32),
    ] {
        let (way, long) = (Vec2::angled(angle), long * size);
        let leaf: Vec<Pos2> = (0..=STEPS)
            .map(|i| {
                let t = share(i);
                crown + way * long * t + vec2(0.0, 0.62 * long * t * t)
            })
            .collect();
        let half = |i: usize| 0.05 * size * (std::f32::consts::PI * (0.12 + 0.88 * share(i))).sin().max(0.0);
        ribbon(mesh, &leaf, half, |_, _| body, false);
        ribbon(mesh, &leaf, |_| line, |i, _| rim.gamma_multiply(1.0 - 0.6 * share(i)), false);
    }
}

/// A panel of the car, `rows` of it from the top: how high, its half
/// width, its colour in the middle and at the sides, blended between.
fn panel(mesh: &mut Mesh, p: &impl Fn(f32, f32) -> Pos2, rows: &[(f32, f32, Color32, Color32)]) {
    const ACROSS: [f32; 5] = [-1.0, -0.72, 0.0, 0.72, 1.0];
    for w in rows.windows(2) {
        for x in ACROSS.windows(2) {
            let corner = |row: (f32, f32, Color32, Color32), x: f32| {
                let c = row.2.lerp_to_gamma(row.3, x.abs().powi(2));
                (p(x * row.1, row.0), c)
            };
            let c = [corner(w[0], x[0]), corner(w[0], x[1]), corner(w[1], x[1]), corner(w[1], x[0])];
            quad(mesh, c.map(|c| c.0), c.map(|c| c.1));
        }
    }
}

/// The car ahead, a low wide coupe of the eighties seen from behind and a
/// little above, its wheels on `at`, `half` its half width: the sky and
/// the sun on its roof and deck, louvres over the rear window, slatted
/// tail lights across it, flaring on a `kick` as its exhausts flash, and
/// their light on the road.
fn car(mesh: &mut Mesh, at: Pos2, half: f32, kick: f32, colours: palette::VisualPalette) {
    let dark = colours.is_dark();
    let p = |x: f32, y: f32| at + vec2(x * half, -y * half);
    // Its paint, black for the rubber and the grilles, and what lights it.
    let red = colours.at(0.45, 0.5);
    let sunlight = red.lerp_to_gamma(colours.at(1.0, 0.85), 0.55);
    let black = Color32::from_rgb(9, 7, 14);
    let violet = black.lerp_to_gamma(colours.at(0.0, 0.5), 0.75);
    let coat = |light: f32| violet.lerp_to_gamma(red, light);
    let gloss = |light: f32| coat(0.35).lerp_to_gamma(sunlight, light);

    // Its shadow, and the tail lights on the road behind it.
    ellipse(mesh, p(0.0, 0.04), vec2(1.35, 0.3) * half, black.gamma_multiply(0.85));
    ellipse(mesh, p(0.0, -0.06), vec2(1.7, 0.36) * half, glow(red, 0.3 + 0.55 * kick, dark));

    // The wheels: wide, round at the road, a little light on their edge.
    for side in [-1.0, 1.0] {
        let x = side * 0.78;
        quad(mesh, [p(x - 0.17, 0.36), p(x + 0.17, 0.36), p(x + 0.17, 0.08), p(x - 0.17, 0.08)], [black; 4]);
        blob(mesh, p(x, 0.08), vec2(0.17, 0.085) * half, 0.0, black);
        let tread = [p(side * 0.94, 0.3), p(side * 0.945, 0.1), p(side * 0.925, 0.05)];
        ribbon(mesh, &tread, |_| 0.25, |_, _| coat(0.5).gamma_multiply(0.7), false);
    }

    // The cabin: its pillars, the roof with the sky on it, the window.
    panel(mesh, &p, &[
        (0.94, 0.30, gloss(0.75), gloss(0.4)),
        (0.925, 0.40, gloss(0.62), gloss(0.25)),
        (0.88, 0.455, gloss(0.35), coat(0.3)),
        (0.835, 0.485, coat(0.3), coat(0.15)),
        (0.7, 0.60, coat(0.2), coat(0.12)),
        (0.58, 0.74, coat(0.25), coat(0.2)),
    ]);
    let glass = |t: f32| black.lerp_to_gamma(violet, 0.4).lerp_to_gamma(sunlight, t);
    panel(mesh, &p, &[
        (0.825, 0.42, glass(0.42), glass(0.16)),
        (0.74, 0.485, glass(0.16), glass(0.06)),
        (0.605, 0.585, glass(0.04), glass(0.02)),
    ]);
    for y in [0.785f32, 0.735, 0.685, 0.635] {
        let w = 0.45 + (0.785 - y) * 0.75;
        ribbon(mesh, &[p(-w, y), p(w, y)], |_| 0.011 * half, |_, _| black.gamma_multiply(0.9), false);
        ribbon(mesh, &[p(-w, y + 0.018), p(w, y + 0.018)], |_| 0.12, |_, _| gloss(0.3).gamma_multiply(0.7), false);
    }
    // The mirrors.
    for side in [-1.0, 1.0] {
        blob(mesh, p(side * 0.715, 0.655), vec2(0.075, 0.042) * half, 0.0, coat(0.3));
    }

    // The body: the deck with the sun on it, over the wheels to the sides,
    // and the tail, darker towards the road.
    panel(mesh, &p, &[
        (0.605, 0.70, coat(0.3), coat(0.25)),
        (0.59, 0.86, gloss(0.35), coat(0.45)),
        (0.555, 0.95, gloss(0.6), coat(0.5)),
        (0.525, 0.985, gloss(0.8), coat(0.55)),
        (0.51, 0.995, coat(0.28), coat(0.3)),
        (0.44, 1.0, coat(0.18), coat(0.2)),
        (0.3, 1.0, coat(0.16), coat(0.14)),
        (0.27, 0.985, coat(0.42), coat(0.26)),
        (0.21, 0.965, coat(0.14), coat(0.1)),
        (0.15, 0.9, black, black),
        (0.1, 0.78, black, black),
    ]);
    // The tail: a black grille across it, the lights behind its slats.
    panel(mesh, &p, &[(0.485, 0.92, black, black), (0.32, 0.93, black, black)]);
    let hot = red.lerp_to_gamma(colours.peak(0.5), 0.3 + 0.6 * kick);
    for side in [-1.0, 1.0] {
        let lamp = |x: f32, light: f32| {
            let c = black.lerp_to_gamma(red, 0.55 + 0.45 * light).lerp_to_gamma(hot, light);
            (side * x, c)
        };
        let across = [lamp(0.3, 0.25), lamp(0.42, 0.75), lamp(0.66, 1.0), lamp(0.9, 0.7)];
        for w in across.windows(2) {
            let ((x0, a), (x1, b)) = (w[0], w[1]);
            quad(mesh, [p(x0, 0.465), p(x1, 0.465), p(x1, 0.34), p(x0, 0.34)], [a, b, b, a]);
        }
    }
    for y in [0.426f32, 0.38] {
        // Thin, or they put the lights out.
        let (slat, clear) = (black.gamma_multiply(0.6), Color32::TRANSPARENT);
        let thick = 0.016;
        quad(mesh, [p(-0.91, y + thick), p(0.91, y + thick), p(0.91, y), p(-0.91, y)], [clear, clear, slat, slat]);
        quad(mesh, [p(-0.91, y), p(0.91, y), p(0.91, y - thick), p(-0.91, y - thick)], [slat, slat, clear, clear]);
    }
    for side in [-1.0, 1.0] {
        let light = vec2(0.55 + 0.35 * kick, 0.26 + 0.24 * kick) * half;
        ellipse(mesh, p(side * 0.66, 0.4), light, glow(red, 0.4 + 0.5 * kick, dark));
    }
    // The plate, and the exhausts, flashing on a beat.
    let plate = coat(0.55).lerp_to_gamma(colours.peak(0.5), 0.55);
    quad(mesh, [p(-0.15, 0.285), p(0.15, 0.285), p(0.15, 0.2), p(-0.15, 0.2)], [plate; 4]);
    ribbon(mesh, &[p(-0.11, 0.242), p(0.11, 0.242)], |_| 0.1, |_, _| violet.gamma_multiply(0.6), false);
    for x in [-0.46f32, -0.36, 0.36, 0.46] {
        blob(mesh, p(x, 0.14), Vec2::splat(0.034 * half), 0.0, coat(0.75));
        blob(mesh, p(x, 0.14), Vec2::splat(0.02 * half), 0.0, black.lerp_to_gamma(sunlight, kick));
        ellipse(mesh, p(x, 0.13), Vec2::splat(0.13 * half), glow(sunlight, 0.8 * kick * kick, dark));
    }

    // The sun ahead of it draws its outline.
    let side = [
        (0.94f32, 0.0f32),
        (0.94, 0.30),
        (0.925, 0.40),
        (0.88, 0.455),
        (0.835, 0.485),
        (0.7, 0.60),
        (0.615, 0.70),
        (0.59, 0.86),
        (0.555, 0.95),
        (0.51, 0.995),
        (0.44, 1.0),
        (0.3, 1.0),
        (0.21, 0.965),
    ];
    let outline: Vec<Pos2> = side
        .iter()
        .rev()
        .map(|&(y, x)| p(-x, y))
        .chain(side.iter().skip(1).map(|&(y, x)| p(x, y)))
        .collect();
    let rim = colours.at(0.85, 0.0);
    ribbon(
        mesh,
        &outline,
        |_| 0.3,
        |_, q| {
            let up = ((at.y - q.y) / half - 0.2) / 0.74;
            let light = if dark { 0.35 + 0.6 * up } else { 0.8 };
            rim.lerp_to_gamma(sunlight, (up * 1.2).clamp(0.0, 1.0)).gamma_multiply(light.clamp(0.0, 1.0))
        },
        false,
    );
}

/// A row's height `d` from the middle (0) to the side (1): its bands
/// mirrored, the lowest in the middle, raised to `POWER`, flat on the road
/// and rising over the slopes beside it.
fn mountain(row: &[f32], d: f32) -> f32 {
    if row.is_empty() {
        return 0.0;
    }
    let at = d.clamp(0.0, 1.0) * (row.len() - 1) as f32;
    let i = (at as usize).min(row.len() - 1);
    let next = (i + 1).min(row.len() - 1);
    let level = row[i] + (row[next] - row[i]) * (at - i as f32);
    let t = ((d - ROAD) / (SLOPES - ROAD)).clamp(0.0, 1.0);
    level.clamp(0.0, 1.0).powf(POWER) * t * t * (3.0 - 2.0 * t)
}

impl Scene for Synthwave {
    fn hear(&mut self, sound: &Sound, size: egui::Vec2) {
        let _ = size;
        self.beat.hear(sound);
        let row = sound.levels_heard(BANDS).map(|(l, t)| (smoothed(&l), t));
        self.feed(row, sound.clock.dt);
    }

    fn paint(&mut self, painter: &Painter, rect: Rect) {
        Synthwave::paint(self, painter, rect);
    }

    fn active(&self) -> bool {
        Synthwave::active(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::analysis::BeatInfo;
    use crate::audio::analysis::Driven;

    impl Driven<Synthwave> {
        /// As the visualizer feeds it.
        fn feed(&mut self, heard: Option<(Vec<f32>, f32)>, dt: f32) {
            match &heard {
                Some((_, seconds)) if *seconds <= 0.0 => self.scene.beat.pulse.struck = None,
                _ => {
                    let seconds = heard.as_ref().map_or(dt, |h| h.1);
                    let levels = heard.as_ref().map(|h| h.0.as_slice());
                    self.scene.beat.pulse = self.driver.hear(levels, seconds, 0).0;
                }
            }
            self.scene.feed(heard, dt);
        }
    }


    #[test]
    fn rows_come_in_and_fly_out() {
        let mut s = Synthwave::new();
        let loud = vec![0.8; BANDS];
        // The first sound lays a flat field.
        s.feed(Some((loud.clone(), 0.0)), 0.02);
        assert_eq!(s.rows.len(), ROWS);
        assert!(s.rows.iter().all(|r| r.iter().all(|&l| l == 0.0)));
        // 150 ms: two rows in at the horizon, half the way to a third.
        s.feed(Some((loud.clone(), 0.15)), 0.15);
        assert_eq!(s.rows.len(), ROWS);
        assert_eq!(s.rows[ROWS - 1], loud);
        assert_eq!(s.rows[ROWS - 3], vec![0.0; BANDS]);
        assert!((s.due - 0.5).abs() < 1e-4, "{}", s.due);
        // Paused: nothing moves.
        s.feed(Some((loud, 0.0)), 0.5);
        assert!((s.due - 0.5).abs() < 1e-4);
        // Stopped: flat rows push the mountains out, then all is gone.
        for _ in 0..40 {
            s.feed(None, 0.06);
        }
        assert!(!s.active());
    }

    #[test]
    fn a_beat_lights_the_grid_from_the_horizon_to_the_viewer() {
        let mut s = Driven::new(Synthwave::new());
        let quiet = vec![0.1; BANDS];
        let mut hit = quiet.clone();
        hit[..BANDS / 6].fill(0.9);
        s.feed(Some((quiet.clone(), 0.02)), 0.02);
        s.feed(Some((hit.clone(), 0.02)), 0.02);
        // The stroke comes between rows. The sun still sees the same
        // row while the first light arrives at the horizon.
        assert!(s.rows.back().unwrap().iter().all(|&l| l == 0.0));
        assert!(s.light(FAR) > 0.9);
        assert_eq!(s.light(NEAR), 0.0);
        for _ in 0..12 {
            s.feed(Some((hit.clone(), 0.02)), 0.02);
        }
        let middle = (FAR * NEAR).sqrt();
        let light = s.light(middle);
        assert!(light > 0.9 && s.light(FAR) == 0.0);
        s.feed(Some((hit, 0.0)), 1.0);
        assert_eq!(s.light(middle), light);
        for _ in 0..12 {
            s.feed(Some((quiet.clone(), 0.02)), 0.02);
        }
        assert!(s.light(NEAR) > 0.9 && s.light(middle) == 0.0);
        for _ in 0..6 {
            s.feed(None, 0.02);
        }
        assert!(s.waves.is_empty());
    }

    /// The tempo sure at 100 a minute: the rows eased to 8 a beat, the
    /// row coming in on a beat marked, a wave crossing in a beat (0.6 s).
    #[test]
    fn the_flight_keeps_to_the_beats_of_the_bar() {
        let mut s = Synthwave::new();
        let level = vec![0.3; BANDS];
        let rhythm = |struck: bool| BeatInfo {
            bpm: 100.0,
            locked: true,
            struck,
            hit: struck.then_some(0.9),
            ..BeatInfo::default()
        };
        s.beat.rhythm = rhythm(false);
        for _ in 0..300 {
            s.feed(Some((level.clone(), 0.02)), 0.02);
        }
        assert!((s.row_s - 0.6 / ROWS_PER_BEAT).abs() < 0.002, "{}", s.row_s);
        s.beat.rhythm = rhythm(true);
        s.feed(Some((level.clone(), 0.02)), 0.02);
        s.beat.rhythm = rhythm(false);
        for _ in 0..4 {
            s.feed(Some((level.clone(), 0.02)), 0.02);
        }
        assert_eq!(s.accents.len(), s.rows.len());
        assert_eq!(s.accents.iter().filter(|&&a| a).count(), 1);
        // Palms stand on the row of the beat.
        let beat = s.accents.iter().position(|&a| a).unwrap();
        assert!(s.palms.len() == s.rows.len() && s.palms[beat]);
        // The wave: half way across after 0.3 s, gone after a beat and its width.
        for _ in 0..11 {
            s.feed(Some((level.clone(), 0.02)), 0.02);
        }
        assert!((s.waves[0].0 - 0.5).abs() < 0.04, "{:?}", s.waves);
        for _ in 0..25 {
            s.feed(Some((level.clone(), 0.02)), 0.02);
        }
        assert!(s.waves.is_empty());
        // Not sure: the speed goes back to `ROW_S`.
        s.beat.rhythm = BeatInfo::default();
        for _ in 0..300 {
            s.feed(Some((level.clone(), 0.02)), 0.02);
        }
        assert!((s.row_s - ROW_S).abs() < 0.002);
    }

    #[test]
    fn palms_line_the_road_and_a_star_falls_on_a_beat() {
        let mut s = Synthwave::new();
        let level = vec![0.3; BANDS];
        for _ in 0..200 {
            s.feed(Some((level.clone(), 0.02)), 0.02);
        }
        // No tempo: a pair every `PALM_ROWS`.
        let planted: Vec<usize> = (0..ROWS).filter(|&j| s.palms[j]).collect();
        assert!(planted.len() >= 3 && planted.windows(2).all(|w| w[1] - w[0] == PALM_ROWS), "{planted:?}");
        // A strong beat after a while: a star falls, then is gone; not
        // another at the next beat.
        s.unfallen = FALLS_EVERY_S + 1.0;
        s.beat.pulse.struck = Some(0.9);
        s.feed(Some((level.clone(), 0.02)), 0.02);
        assert!(s.falling.is_some());
        s.beat.pulse.struck = None;
        for _ in 0..50 {
            s.feed(Some((level.clone(), 0.02)), 0.02);
        }
        assert!(s.falling.is_none());
        s.beat.pulse.struck = Some(0.9);
        s.feed(Some((level, 0.02)), 0.02);
        assert!(s.falling.is_none());
    }

    #[test]
    fn a_road_in_the_middle_mountains_beside_it() {
        let row = vec![1.0; BANDS];
        assert_eq!(mountain(&row, 0.0), 0.0);
        assert_eq!(mountain(&row, ROAD), 0.0);
        assert_eq!(mountain(&row, 0.9), 1.0);
        assert!(mountain(&row, (ROAD + SLOPES) / 2.0) > 0.2);
    }
}
