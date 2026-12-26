//! Ribbons: five satin ribbons, from the bass to the treble, winding across
//! the display through and round one another. Each is a band wound about an
//! axis of its own that sways slowly: it shows its face as it passes in
//! front, its edge at the top and the bottom, its back, of another colour,
//! behind. The bass winds in long broad waves, the treble in close curls,
//! seen a little from the side, so that they close into loops.
//!
//! The bands' levels come in on the left and flow right along the ribbons:
//! where it is loud a ribbon winds wider, is broader and brighter. A beat
//! sends a bend with an extra turn in it along every other ribbon (a bar's
//! first beat along all), and shakes sparks off them.
//!
//! The satin is lit by two lamps, a white one and one of a neighbouring
//! colour, whose sheen slides along the folds as they turn; the hems are
//! lighter. The windings lie one within another (`LAYERS`), the treble's
//! outermost: in front it passes over the others, behind it under them, so
//! ribbons never cut through one another; the nearer throws a soft shadow
//! on the further. Paused, all stands; stopped, they fade.

use std::collections::VecDeque;
use std::f32::consts::TAU;

use egui::{Color32, Mesh, Painter, Pos2, Rect, Vec2, pos2, vec2};

use super::draw::{Rng, glow, haze, lerp, smoothstep, spot};
use super::noise::noise;
use super::scene::{Beat, Scene, Sound};
use crate::palette;
use crate::settings::Visual;

/// The bands of the levels fed; the ribbons' shares of them.
pub const BANDS: usize = 24;
const COUNT: usize = 5;
const SHARES: [(usize, usize); COUNT] = [(0, 4), (4, 8), (8, 13), (13, 18), (18, 24)];
/// A band's level counts from `FROM`, raised to `POWER`.
const FROM: f32 = 0.3;
const POWER: f32 = 1.2;
/// A column of levels comes in every `COLUMN_S` and flows `PITCH` points
/// right.
const COLUMN_S: f32 = 0.02;
const PITCH: f32 = 3.0;

/// The ribbons from the bass to the treble. Lengths are in display heights,
/// up is positive; the rates in cycles a second.
struct Ribbon {
    /// The axis's height, how far it sways, over what length and how fast.
    at: f32,
    sway: f32,
    sway_len: f32,
    sway_hz: f32,
    /// The winding's radius at no level and at full, its length, its rate.
    calm: f32,
    loud: f32,
    turn: f32,
    turn_hz: f32,
    /// Half the band's width at no level and at full.
    thin: f32,
    wide: f32,
}

const RIBBONS: [Ribbon; COUNT] = [
    Ribbon { at: -0.10, sway: 0.05, sway_len: 5.1, sway_hz: 0.05, calm: 0.13, loud: 0.31, turn: 4.4, turn_hz: 0.24, thin: 0.085, wide: 0.155 },
    Ribbon { at: 0.10, sway: 0.06, sway_len: 4.3, sway_hz: 0.07, calm: 0.12, loud: 0.31, turn: 3.3, turn_hz: 0.31, thin: 0.070, wide: 0.125 },
    Ribbon { at: -0.02, sway: 0.09, sway_len: 3.7, sway_hz: 0.06, calm: 0.11, loud: 0.32, turn: 2.5, turn_hz: 0.40, thin: 0.055, wide: 0.100 },
    Ribbon { at: 0.12, sway: 0.09, sway_len: 3.1, sway_hz: 0.09, calm: 0.11, loud: 0.28, turn: 1.75, turn_hz: 0.50, thin: 0.042, wide: 0.075 },
    Ribbon { at: -0.12, sway: 0.10, sway_len: 4.7, sway_hz: 0.08, calm: 0.10, loud: 0.27, turn: 1.15, turn_hz: 0.62, thin: 0.030, wide: 0.055 },
];
/// The eye is off to the side and a little above: what is nearer by a
/// height stands `LEAN` heights further right and `RAISE` lower, and is
/// `NEARER` larger.
const LEAN: f32 = 0.55;
const RAISE: f32 = 0.24;
/// The way to the eye: what lies along it is seen at one place.
const EYE: V3 = [-LEAN, RAISE, 1.0];
/// How far out each ribbon is wound, of the others.
const LAYERS: [f32; COUNT] = [3.0, 1.0, 2.0, 4.0, 5.0];
const NEARER: f32 = 0.35;
/// The ribbons go on `BEYOND` heights past the sides.
const BEYOND: f32 = 0.6;

/// A beat's bend: `BEND` heights at full strength, `BEND_WIDTH` of the
/// width wide, running `BEND_SPEED` widths a second from `BEND_START`, gone
/// past `BEND_END`; its turn takes `CURL` heights.
const BEND: f32 = 0.15;
const BEND_WIDTH: f32 = 0.09;
const BEND_SPEED: f32 = 1.0;
const BEND_START: f32 = -0.12;
const BEND_END: f32 = 1.35;
const CURL: f32 = 1.5;
/// The ribbons come in over `APPEAR_S` and fade over `FADE_S` once
/// nothing is heard.
const APPEAR_S: f32 = 0.4;
const FADE_S: f32 = 1.0;

/// Sparks: a beat shakes off up to `SHAKEN`, at most `SPARKS` fly, each
/// for up to `SPARK_S`.
const SHAKEN: f32 = 22.0;
const SPARKS: usize = 110;
const SPARK_S: f32 = 1.5;

/// Where across the band its points lie (-1 to 1), closer at the hems; the
/// band is bowed by `BOW` (radians at the edge).
const ACROSS: [f32; 9] = [-1.0, -0.9, -0.82, -0.45, 0.0, 0.45, 0.82, 0.9, 1.0];
const BOW: f32 = 0.5;
/// The points of one place along: those across and a feather each side.
const ROW: u32 = ACROSS.len() as u32 + 2;
const FEATHER: f32 = 0.8;
/// A shadow falls `SHADOW_OFF` heights off, soft for `SHADOW_SOFT` more.
const SHADOW_OFF: Vec2 = vec2(0.03, 0.055);
const SHADOW_SOFT: f32 = 0.05;

type V3 = [f32; 3];

fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn unit(a: V3) -> V3 {
    let n = dot(a, a).sqrt().max(1e-6);
    a.map(|v| v / n)
}

/// `a` and `b` in shares.
fn mixed(a: V3, s: f32, b: V3, t: f32) -> V3 {
    std::array::from_fn(|k| a[k] * s + b[k] * t)
}

/// A bend running along the ribbons.
struct Bend {
    /// Its place (a share of the width), strength and way (up or down).
    at: f32,
    strength: f32,
    way: f32,
    /// It runs along all the ribbons, else along every other one.
    all: bool,
}

impl Bend {
    fn on(&self, r: usize) -> bool {
        self.all || r.is_multiple_of(2) == (self.way > 0.0)
    }
}

/// A spark shaken off a ribbon (heights from the left and up).
struct Spark {
    at: Vec2,
    speed: Vec2,
    age: f32,
    life: f32,
    size: f32,
    place: f32,
}

pub struct Ribbons {
    /// The ribbons' levels, newest first (at the left edge).
    columns: VecDeque<[f32; COUNT]>,
    /// The share of the next column already in.
    due: f32,
    /// The sound heard, in seconds: the waves' clock.
    time: f32,
    /// The beat heard and the tempo (`scene::Beat`), set before each feed.
    pub beat: Beat,
    bends: Vec<Bend>,
    sparks: Vec<Spark>,
    rng: Rng,
    /// The display's width in heights.
    aspect: f32,
    /// How much the ribbons show, 0–1.
    presence: f32,
}

/// The point of a ribbon's middle line.
struct Point {
    /// Across in heights, up, towards the eye.
    at: V3,
    /// The way out from the axis: the face's.
    out: V3,
}

impl Ribbons {
    pub fn new() -> Ribbons {
        Ribbons {
            columns: VecDeque::new(),
            due: 0.0,
            time: 0.0,
            beat: Beat::new(),
            bends: Vec::new(),
            sparks: Vec::new(),
            rng: Rng::default(),
            aspect: 1.0,
            presence: 0.0,
        }
    }

    /// Moves on with `heard`: the levels heard now (`BANDS`) and the
    /// seconds of sound heard since the frame before (0: paused, all
    /// stands); `None`: nothing is heard, and the ribbons fade for `dt`
    /// seconds. `size` is the display's.
    pub fn feed(&mut self, heard: Option<(&[f32], f32)>, dt: f32, size: Vec2) {
        let cap = ((size.x / PITCH) as usize).clamp(8, 2048) + 2;
        let (column, seconds) = match heard {
            Some((levels, seconds)) => {
                if seconds <= 0.0 {
                    return;
                }
                self.presence = (self.presence + seconds / APPEAR_S).min(1.0);
                (shares(levels), seconds)
            }
            None if self.presence > 0.0 => {
                self.presence = (self.presence - dt / FADE_S).max(0.0);
                if self.presence <= 0.0 {
                    *self = Ribbons::new();
                    return;
                }
                ([0.0; COUNT], dt)
            }
            None => return,
        };
        self.aspect = (size.x / size.y.max(1.0)).max(0.5);
        if self.columns.is_empty() {
            self.columns = VecDeque::from(vec![[0.0; COUNT]; cap]);
        }
        self.beat.follow(heard.is_some(), seconds);
        self.time += seconds;
        for bend in &mut self.bends {
            bend.at += BEND_SPEED * seconds;
        }
        self.bends.retain(|b| b.at < BEND_END);
        for spark in &mut self.sparks {
            spark.age += seconds;
            spark.speed *= (-1.6 * seconds).exp();
            spark.speed.y -= 0.10 * seconds;
            spark.at += spark.speed * seconds;
        }
        self.sparks.retain(|s| s.age < s.life);
        self.due += seconds / COLUMN_S;
        let new = self.due as usize;
        self.due -= new as f32;
        for _ in 0..new.min(cap) {
            self.columns.push_front(column);
        }
        self.columns.truncate(cap);
        self.columns.resize(cap, [0.0; COUNT]);
        if let Some(strength) = self.beat.struck() {
            // Up and down by turns.
            let way = self.bends.last().map_or(1.0, |b| -b.way);
            let all = self.beat.downbeat();
            self.bends.push(Bend { at: BEND_START, strength, way, all });
            self.shake(strength);
        }
    }

    /// Something still shows: keep repainting.
    pub fn active(&self) -> bool {
        self.presence > 0.0
    }

    /// Sparks fly off the ribbons, more where they are loud.
    fn shake(&mut self, strength: f32) {
        let folds: Vec<Vec<f32>> = (0..COUNT).map(|r| self.folds(r, 12.0)).collect();
        for _ in 0..(SHAKEN * strength.clamp(0.0, 1.0)) as usize {
            let r = (self.rng.unit() * COUNT as f32) as usize % COUNT;
            let x = self.rng.unit() * self.aspect;
            let level = self.level(&folds[r], x);
            if self.sparks.len() >= SPARKS || self.rng.unit() > 0.25 + level {
                continue;
            }
            let from = self.point(r, x, level);
            let away = self.rng.between(0.10, 0.45);
            self.sparks.push(Spark {
                at: vec2(from.at[0] + from.at[2] * LEAN, from.at[1] - from.at[2] * RAISE),
                speed: vec2(0.25 + self.rng.between(-0.2, 0.3), away * from.out[1] + self.rng.between(-0.1, 0.16)),
                age: 0.0,
                life: self.rng.between(0.5, 1.0) * SPARK_S,
                size: self.rng.between(0.6, 1.5),
                place: r as f32 / (COUNT - 1) as f32,
            });
        }
    }

    /// Ribbon `r`'s levels along it, evened out over `span` points both
    /// ways, so that a fold stays centred on the notes that raised it.
    fn folds(&self, r: usize, span: f32) -> Vec<f32> {
        let mut folds: Vec<f32> = self.columns.iter().map(|column| column[r]).collect();
        let follow = 1.0 - (-PITCH / span).exp();
        let mut level = folds.first().copied().unwrap_or(0.0);
        for value in &mut folds {
            level += (*value - level) * follow;
            *value = level;
        }
        for value in folds.iter_mut().rev() {
            level += (*value - level) * follow;
            *value = level;
        }
        folds
    }

    /// The level of `folds` at `x` (heights).
    fn level(&self, folds: &[f32], x: f32) -> f32 {
        let last = folds.len().saturating_sub(1);
        let columns = last.saturating_sub(1) as f32;
        let at = (x / self.aspect * columns - self.due).clamp(0.0, last as f32);
        let a = at as usize;
        lerp(folds[a], folds[(a + 1).min(last)], at - a as f32)
    }

    /// How far ribbon `r` is wound at `x` (radians): 0 in front, showing
    /// its face. A bend carries one more turn along; behind it the ribbon
    /// is as it was.
    fn wound(&self, r: usize, x: f32) -> f32 {
        let ribbon = &RIBBONS[r];
        let bends = self.bends.iter().filter(|b| b.on(r));
        let curls: f32 = bends.map(|b| smoothstep((b.at * self.aspect - x) / CURL + 0.5)).sum();
        // Not wound evenly: here closer, there looser.
        let uneven = 0.7 * (TAU * (x / 6.3 - 0.06 * self.time) + 1.7 * r as f32).sin();
        TAU * (x / ribbon.turn - ribbon.turn_hz * self.time - curls) + 2.3 * r as f32 + uneven
    }

    /// Ribbon `r`'s axis's height at `x`: its sway and the bends passing.
    fn rise(&self, r: usize, x: f32) -> f32 {
        let ribbon = &RIBBONS[r];
        let sway = (TAU * (x / ribbon.sway_len - ribbon.sway_hz * self.time) + 1.3 * r as f32).sin();
        let bends: f32 = self
            .bends
            .iter()
            .map(|b| {
                let d = (x / self.aspect - b.at) / BEND_WIDTH;
                let share = if b.on(r) { 1.0 } else { 0.35 };
                share * b.way * b.strength * (-d * d).exp() * (1.0 - 0.4 * b.at.max(0.0) / BEND_END)
            })
            .sum();
        ribbon.at + ribbon.sway * sway + BEND * bends
    }

    fn point(&self, r: usize, x: f32, level: f32) -> Point {
        let ribbon = &RIBBONS[r];
        let radius = lerp(ribbon.calm, ribbon.loud, level);
        let (sin, cos) = self.wound(r, x).sin_cos();
        Point {
            at: [x, self.rise(r, x) + radius * sin, radius * cos],
            out: [0.0, sin, cos],
        }
    }

    pub fn paint(&self, painter: &Painter, rect: Rect) {
        if self.presence <= 0.0 || self.columns.is_empty() || rect.width() < 16.0 || rect.height() < 8.0 {
            return;
        }
        let painter = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
        let colours = palette::visual_for(Visual::Ribbons);
        let dark = colours.is_dark();
        let h = rect.height();
        let step = (h * 0.026).clamp(1.4, 3.0);
        let along = ((rect.width() / h + 2.0 * BEYOND) * h / step).ceil() as usize;
        // The narrow player's folds are as broad as its display is.
        let span = (rect.width() * 0.045).clamp(9.0, 48.0);

        let mut behind = Mesh::default();
        let mut mesh = Mesh::default();
        // The pieces of ribbon and of shadow: how near, their first vertex.
        // How near goes by the ribbon, not by the piece's own depth: two
        // ribbons of a depth would change places halfway across a crossing.
        let mut pieces: Vec<(f32, u32, bool)> = Vec::with_capacity(2 * COUNT * along);
        for r in 0..COUNT {
            let (folds, bright) = (self.folds(r, span), self.folds(r, 7.0));
            let place = r as f32 / (COUNT - 1) as f32;
            let satin = Satin::new(colours, place);
            // How much of its face each point shows (below 0: its back).
            let mut faces: Vec<f32> = Vec::with_capacity(along + 1);
            let layer = |face: f32| if face > 0.0 { LAYERS[r] } else { -LAYERS[r] };
            let points: Vec<(Point, f32, f32)> = (0..=along)
                .map(|i| {
                    let x = i as f32 * step / h - BEYOND;
                    let fold = self.level(&folds, x);
                    (self.point(r, x, fold), fold, self.level(&bright, x))
                })
                .collect();
            let shown = |at: V3| {
                let near = 1.0 + NEARER * at[2];
                pos2(rect.left() + (at[0] + at[2] * LEAN) * h, rect.center().y - (at[1] * near - at[2] * RAISE) * h)
            };
            let line: Vec<Pos2> = points.iter().map(|(p, ..)| shown(p.at)).collect();
            if dark {
                let light = satin.peak.lerp_to_gamma(colours.at(1.0, place), 0.8);
                let axis: Vec<Pos2> = points.iter().map(|(p, ..)| shown([p.at[0], self.rise(r, p.at[0]), 0.0])).collect();
                haze(&mut behind, &axis, 0.42 * h, |i, _| {
                    glow(light, (0.03 + 0.13 * points[i].1) * self.presence, true)
                });
            }
            let first = mesh.vertices.len() as u32;
            for (i, (point, fold, bright)) in points.iter().enumerate() {
                let (before, after) = (&points[i.saturating_sub(1)].0, &points[(i + 1).min(along)].0);
                let way = unit(mixed(after.at, 1.0, before.at, -1.0));
                let side = unit(cross(way, point.out));
                let out = cross(side, way);
                let face = dot(out, EYE);
                faces.push(face);
                let near = 1.0 + NEARER * point.at[2];
                let half = lerp(RIBBONS[r].thin, RIBBONS[r].wide, *fold) * near * h;

                // The band across, as seen; edge on it is still a thread.
                let across = vec2(side[0] + side[2] * LEAN, side[2] * RAISE - side[1]) * half;
                let run = line[(i + 1).min(along)] - line[i.saturating_sub(1)];
                let mut level = run.normalized().rot90();
                if level.dot(across) < 0.0 {
                    level = -level;
                }
                let thin = level.dot(across);
                let across = across + level * (0.9 - thin).max(0.0);

                // Small creases in the satin, drifting along it.
                let crease = 0.5 * (noise(point.at[0] * 2.6 - 0.5 * self.time + 40.0, r as u32) - 0.5)
                    + 0.22 * (noise(point.at[0] * 7.0 - 0.8 * self.time + 90.0, r as u32 + 9) - 0.5);
                let centre = line[i];
                let mut row = [Color32::TRANSPARENT; ACROSS.len()];
                for (k, colour) in row.iter_mut().enumerate() {
                    let a = ACROSS[k];
                    let (sin, cos) = (BOW * a).sin_cos();
                    let bowed = mixed(out, cos, side, sin);
                    let normal = unit(mixed(bowed, 1.0, way, crease));
                    *colour = satin.shade(normal, face < 0.0, *bright, a).gamma_multiply(self.presence);
                }
                mesh.colored_vertex(centre - across - level * FEATHER, Color32::TRANSPARENT);
                for (a, colour) in ACROSS.iter().zip(row) {
                    mesh.colored_vertex(centre + across * *a, colour);
                }
                mesh.colored_vertex(centre + across + level * FEATHER, Color32::TRANSPARENT);
                if i > 0 {
                    let z = 0.5 * (point.at[2] + points[i - 1].0.at[2]);
                    pieces.push((layer(face + faces[i - 1]) + 0.1 * z, first + (i as u32 - 1) * ROW, false));
                }
            }
            let first = mesh.vertices.len() as u32;
            let shade = Color32::BLACK.gamma_multiply(if dark { 0.5 } else { 0.16 } * self.presence);
            // Edge on a ribbon throws next to none.
            let shade = |face: f32| shade.gamma_multiply(smoothstep(face.abs() * 1.8));
            let mut before = Vec2::ZERO;
            for (i, &centre) in line.iter().enumerate() {
                // As wide as the band is seen, whichever way it is turned.
                let row = (first - (along as u32 + 1) * ROW + i as u32 * ROW) as usize;
                let edge = mesh.vertices[row + ACROSS.len()].pos - centre;
                let run = line[(i + 1).min(along)] - line[i.saturating_sub(1)];
                let mut level = run.normalized().rot90();
                if level.dot(before) < 0.0 {
                    level = -level;
                }
                before = level;
                let edge = level * (level.dot(edge).abs() + SHADOW_SOFT * h);
                let centre = centre + SHADOW_OFF * h;
                mesh.colored_vertex(centre - edge, Color32::TRANSPARENT);
                mesh.colored_vertex(centre, shade(faces[i]));
                mesh.colored_vertex(centre + edge, Color32::TRANSPARENT);
                if i > 0 {
                    // Under all of its own ribbon that is as near.
                    pieces.push((layer(faces[i] + faces[i - 1]) - 0.5, first + (i as u32 - 1) * 3, true));
                }
            }
        }
        // The furthest first, the ribbons through one another.
        pieces.sort_by(|a, b| a.0.total_cmp(&b.0));
        mesh.indices.reserve(pieces.len() * 6 * ROW as usize);
        for (_, a, shadow) in pieces {
            let stride = if shadow { 3 } else { ROW };
            for a in a..a + stride - 1 {
                mesh.indices.extend([a, a + 1, a + stride + 1, a, a + stride + 1, a + stride]);
            }
        }
        painter.add(behind);
        painter.add(mesh);

        let mut sparks = Mesh::default();
        for spark in &self.sparks {
            let left = 1.0 - spark.age / spark.life;
            // Each flickers as it turns.
            let turn = 0.55 + 0.45 * (spark.age * 17.0 + spark.size * 40.0).sin();
            let at = pos2(rect.left() + spark.at.x * h, rect.center().y - spark.at.y * h);
            let light = (left * 1.6).min(1.0) * turn * self.presence;
            let size = spark.size * (h / 118.0).clamp(0.6, 1.4);
            let colour = colours.at(1.0, spark.place);
            spot(&mut sparks, at, 4.5 * size, glow(colour, 0.45 * light, dark));
            spot(&mut sparks, at, 1.5 * size, glow(if dark { colours.peak(spark.place) } else { colour }, light, dark));
        }
        painter.add(sparks);
    }
}

/// A ribbon's satin: its colours by the light on it.
struct Satin {
    face: Vec<[f32; 3]>,
    back: Vec<[f32; 3]>,
    /// The white lamp's sheen and the other's.
    sheen: [f32; 3],
    other: [f32; 3],
    peak: Color32,
}

const SHADES: usize = 33;

fn rgb(c: Color32) -> [f32; 3] {
    [c.r() as f32, c.g() as f32, c.b() as f32]
}

impl Satin {
    fn new(colours: palette::VisualPalette, place: f32) -> Satin {
        // The back is of a colour further on, towards the middle.
        let back = if place < 0.5 { place + 0.3 } else { place - 0.3 };
        let row = |place: f32, most: f32| {
            (0..SHADES)
                .map(|k| rgb(colours.at(k as f32 / (SHADES - 1) as f32 * most, place)))
                .collect()
        };
        let peak = colours.peak(place);
        Satin {
            face: row(place, 1.0),
            back: row(back, 0.62),
            sheen: if colours.is_dark() { rgb(peak) } else { [255.0; 3] },
            other: rgb(colours.at(1.0, back)),
            peak,
        }
    }

    /// The colour where the satin's face looks along `normal`, seen from
    /// `behind` or not, `bright` the level there, `a` across it (-1 to 1).
    fn shade(&self, normal: V3, behind: bool, bright: f32, a: f32) -> Color32 {
        // The lamps over the left shoulder and low on the right, the ways
        // half between them and the eye.
        const LAMP: V3 = [-0.36, 0.62, 0.70];
        const HALF: V3 = [-0.195, 0.336, 0.921];
        const OTHER: V3 = [0.40, -0.36, 0.843];
        let n = if behind { normal.map(|v| -v) } else { normal };
        let lit = dot(n, LAMP).max(0.0);
        let tone = 0.10 + 0.52 * lit + 0.38 * bright * (0.35 + 0.65 * lit);
        let row = if behind { &self.back } else { &self.face };
        let base = row[(tone.clamp(0.0, 1.0) * (SHADES - 1) as f32 + 0.5) as usize];
        let gloss = if behind { 0.45 } else { 1.0 };
        let near = dot(n, HALF).max(0.0);
        let sheen = gloss * ((0.18 + 0.28 * bright) * near.powi(10) + (0.30 + 0.50 * bright) * near.powi(60));
        let other = gloss * 0.40 * dot(n, OTHER).max(0.0).powi(14);
        let hem = if (0.8..0.95).contains(&a.abs()) { 0.16 + 0.14 * bright } else { 0.0 };
        let to = (sheen + hem).min(0.92);
        let c: [f32; 3] = std::array::from_fn(|k| {
            let c = base[k] + (self.other[k] - base[k]) * other;
            c + (self.sheen[k] - c) * to
        });
        Color32::from_rgb(c[0] as u8, c[1] as u8, c[2] as u8)
    }
}

/// The ribbons' levels: the mean of each one's bands, over `FROM`, raised
/// to `POWER`.
fn shares(levels: &[f32]) -> [f32; COUNT] {
    SHARES.map(|(from, to)| {
        let to = to.min(levels.len());
        if from >= to {
            return 0.0;
        }
        let mean = levels[from..to].iter().sum::<f32>() / (to - from) as f32;
        ((mean - FROM) / (1.0 - FROM)).clamp(0.0, 1.0).powf(POWER)
    })
}

impl Scene for Ribbons {
    fn hear(&mut self, sound: &Sound, size: Vec2) {
        self.beat.hear(sound);
        let levels = sound.levels_heard(BANDS);
        let heard = levels.as_ref().map(|(l, seconds)| (l.as_slice(), *seconds));
        self.feed(heard, sound.clock.dt, size);
    }

    fn paint(&mut self, painter: &Painter, rect: Rect) {
        Ribbons::paint(self, painter, rect);
    }

    fn active(&self) -> bool {
        Ribbons::active(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::analysis::Driven;

    impl Driven<Ribbons> {
        /// As the visualizer feeds it.
        fn feed(&mut self, heard: Option<(&[f32], f32)>, dt: f32, size: Vec2) {
            match heard {
                Some((_, seconds)) if seconds <= 0.0 => self.scene.beat.pulse.struck = None,
                _ => {
                    let (levels, seconds) = heard.map_or((None, dt), |(l, s)| (Some(l), s));
                    self.scene.beat.pulse = self.driver.hear(levels, seconds, 0).0;
                }
            }
            self.scene.feed(heard, dt, size);
        }
    }

    const SIZE: Vec2 = vec2(400.0, 100.0);

    #[test]
    fn the_levels_flow_in_from_the_left() {
        let mut r = Ribbons::new();
        let mut loud = [0.2; BANDS];
        loud[..4].fill(1.0);
        r.feed(Some((&loud, 0.1)), 0.1, SIZE);
        assert!(r.columns[0][0] > 0.9 && r.columns[0][COUNT - 1] == 0.0);
        // A second later the loud columns have flowed 150 points right.
        let quiet = [0.2; BANDS];
        r.feed(Some((&quiet, 1.0)), 1.0, SIZE);
        assert_eq!(r.columns[0][0], 0.0);
        assert!(r.columns[50][0] > 0.9);
        let folds = r.folds(0, 9.0);
        assert!(r.level(&folds, 1.55) > 5.0 * r.level(&folds, 0.5));
        // Paused: all stands.
        let time = r.time;
        r.feed(Some((&quiet, 0.0)), 0.5, SIZE);
        assert_eq!(r.time, time);
    }

    #[test]
    fn a_loud_ribbon_winds_wider_and_shows_its_face_and_its_back() {
        let mut r = Ribbons::new();
        r.aspect = 6.0;
        for (k, ribbon) in RIBBONS.iter().enumerate() {
            let most = |level: f32| {
                (0..600)
                    .map(|i| {
                        let x = i as f32 / 100.0;
                        (r.point(k, x, level).at[1] - r.rise(k, x)).abs()
                    })
                    .fold(0.0f32, f32::max)
            };
            assert!((most(0.0) - ribbon.calm).abs() < 0.01 && (most(1.0) - ribbon.loud).abs() < 0.01);
            // Not off the display, wound its widest.
            assert!(ribbon.at.abs() + ribbon.sway + ribbon.loud < 0.5, "{k}");
            let faces: Vec<f32> = (0..600).map(|i| r.point(k, i as f32 / 100.0, 0.5).out[2]).collect();
            assert!(faces.iter().any(|&f| f > 0.9) && faces.iter().any(|&f| f < -0.9), "{k}");
        }
    }

    #[test]
    fn a_beat_sends_a_bend_with_a_turn_along_every_other_ribbon() {
        let mut r = Driven::new(Ribbons::new());
        for _ in 0..30 {
            r.feed(Some((&[0.1; BANDS], 0.02)), 0.02, SIZE);
        }
        let mut kick = [0.3; BANDS];
        kick[..4].fill(0.95);
        r.feed(Some((&kick, 0.02)), 0.02, SIZE);
        assert_eq!(r.bends.len(), 1);
        for _ in 0..25 {
            r.feed(Some((&[0.1; BANDS], 0.02)), 0.02, SIZE);
        }
        let calm = Ribbons {
            time: r.time,
            aspect: r.aspect,
            ..Ribbons::new()
        };
        let at = r.bends[0].at * r.aspect;
        assert!(r.rise(0, at) - calm.rise(0, at) > 0.05);
        let turned = |k: usize, x: f32| (calm.wound(k, x) - r.wound(k, x)) / TAU;
        // One whole turn behind it, half at it, none before it; the ribbon
        // beside is not turned.
        assert!((turned(0, at - CURL) - 1.0).abs() < 1e-3 && (turned(0, at) - 0.5).abs() < 0.01);
        assert!(turned(0, at + CURL).abs() < 1e-3 && turned(1, at - CURL).abs() < 1e-3);
        for _ in 0..80 {
            r.feed(Some((&[0.1; BANDS], 0.02)), 0.02, SIZE);
        }
        assert!(r.bends.is_empty());
    }

    #[test]
    fn a_beat_shakes_sparks_off_that_go_out() {
        let mut r = Ribbons::new();
        r.feed(Some((&[0.8; BANDS], 0.02)), 0.02, SIZE);
        r.shake(1.0);
        assert!(!r.sparks.is_empty());
        for _ in 0..40 {
            r.shake(1.0);
        }
        assert!(r.sparks.len() <= SPARKS);
        for _ in 0..(SPARK_S / 0.02) as usize + 2 {
            r.feed(Some((&[0.8; BANDS], 0.02)), 0.02, SIZE);
        }
        assert!(r.sparks.is_empty());
    }

    #[test]
    fn stopped_they_fade_away() {
        let mut r = Ribbons::new();
        for _ in 0..30 {
            r.feed(Some((&[0.8; BANDS], 0.02)), 0.02, SIZE);
        }
        assert!(r.active());
        for _ in 0..30 {
            r.feed(None, 0.05, SIZE);
        }
        assert!(!r.active());
        assert!(r.columns.is_empty());
    }
}
