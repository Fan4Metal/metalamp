//! Harp: a string per band of the analyzer across the display, the bass
//! on the left, each held at both ends between a lacquered soundbox
//! rising to the right and a curved neck, so the bass strings are long
//! and the treble ones short; a pillar with a scroll and a shoulder close
//! the frame (`Shape`). A string is plucked when its band rises sharply
//! over its recent mean (a note starting, not a level held), at a place
//! of its own, and rings as a string does: its first three modes, each
//! as the pluck's place excites it, the long strings slower and ringing
//! longer; a band held loud keeps its string shimmering. All the places
//! it swings through show at once, as the eye sees them (`Harp::spread`),
//! its light lies in the lacquer and in the air about it. A spark marks
//! where it was plucked and travels to both ends, and motes of light fly
//! off and rise (`Mote`). The soundbox carries a pulse from bass to
//! treble on a beat.
//! Paused, all stands; stopped, the strings ring out and the harp goes.
//!
//! While the tempo is sure (`BeatInfo::locked`) the pulse comes on the
//! beats of the bar (`BeatInfo::hit`) and crosses the soundboard in one
//! beat, by the phase, reaching the treble as the next beat comes.

use std::f32::consts::{PI, TAU};

use egui::{Color32, Mesh, Painter, Pos2, Rect, Vec2, vec2};

use crate::audio::analysis::onset::ONSET_FROM;
use super::scene::{Beat, Scene, Sound};
use crate::audio::analysis::{Needs, OnsetLayout};
use super::draw::{Rng, blob, ellipse, glow, lerp, ribbon, spot};
use crate::palette;
use crate::settings::Visual;

/// A string every `PITCH` points, `FEWEST` to `MOST` of them.
const PITCH: f32 = 20.0;
const FEWEST: usize = 10;
const MOST: usize = 32;
/// A string swings `HZ_LONG` times a second on the bass to `HZ_SHORT`
/// on the treble and rings out in `RING_LONG` to `RING_SHORT` seconds.
const HZ_LONG: f32 = 2.6;
const HZ_SHORT: f32 = 8.0;
const RING_LONG: f32 = 0.78;
const RING_SHORT: f32 = 0.29;
/// A pluck at full strength swings `SWING` spacings; a band held at full
/// level shimmers `SHIMMER` of that.
const SWING: f32 = 0.32;
const SHIMMER: f32 = 0.15;
/// The modes rung.
const MODES: usize = 3;
/// A spark fades in `SPARK_S`.
const SPARK_S: f32 = 0.32;
const SWEEP_S: f32 = 0.46;
/// Points along a string.
const SEGMENTS: usize = 28;
/// Under this a string is still.
const STILL: f32 = 0.01;
/// The light in the air about a string that rings.
const AIR: f32 = 0.16;
/// A pluck at full strength sheds so many motes of light, that rise and go
/// out in `MOTE_S`; at most `MOST_MOTES` fly.
const SHED: f32 = 5.0;
const MOTE_S: (f32, f32) = (0.7, 1.8);
const MOST_MOTES: usize = 160;

#[derive(Clone, Copy, Default)]
struct Wire {
    /// The band's level now (over `ONSET_FROM`, 0–1).
    level: f32,
    /// Seconds since the last pluck, its place along the string (0: the
    /// soundboard) and the swing left of it.
    age: f32,
    at: f32,
    swing: f32,
    spark: f32,
}

/// A mote of light shed by a string: the string's place across the harp,
/// where along it it was shed, how far it flew (in the display's heights).
#[derive(Clone, Copy)]
struct Mote {
    place: f32,
    along: f32,
    off: Vec2,
    speed: Vec2,
    age: f32,
    life: f32,
    size: f32,
    twinkle: f32,
}

pub struct Harp {
    wires: Vec<Wire>,
    motes: Vec<Mote>,
    /// The notes started in each band since the frame before, set by
    /// the visualizer before each feed (`Analysis::starts`).
    pub starts: Vec<f32>,
    /// The beat heard and the tempo (`scene::Beat`), set before each feed.
    pub beat: Beat,
    sweep: f32,
    pulse: f32,
    rng: Rng,
    /// Something was heard since the strings last went still.
    shown: bool,
}

impl Default for Harp {
    fn default() -> Self {
        Self::new()
    }
}

impl Harp {
    pub fn new() -> Harp {
        Harp {
            wires: Vec::new(),
            motes: Vec::new(),
            starts: Vec::new(),
            beat: Beat::new(),
            sweep: 0.0,
            pulse: 0.0,
            rng: Rng::default(),
            shown: false,
        }
    }

    /// How many strings a display `width` points wide holds: the bands of
    /// the levels fed.
    pub fn strings(width: f32) -> usize {
        ((width / PITCH) as usize).clamp(FEWEST, MOST)
    }

    /// Moves on with `heard`: the levels heard now (one a string) and the
    /// seconds of sound heard since the frame before (0: paused, all
    /// stands); `None`: nothing is heard, and the strings ring out for
    /// `dt` seconds. `width` is the display's.
    pub fn feed(&mut self, heard: Option<(&[f32], f32)>, dt: f32, width: f32) {
        let n = Self::strings(width);
        if self.wires.len() != n {
            self.wires = vec![Wire::default(); n];
        }
        let (levels, seconds) = match heard {
            Some((levels, seconds)) => {
                if seconds <= 0.0 {
                    return;
                }
                self.shown = true;
                (Some(levels), seconds)
            }
            None if self.shown => (None, dt),
            None => return,
        };
        let mut plucks = std::mem::take(&mut self.starts);
        plucks.resize(n, 0.0);
        self.beat.follow(levels.is_some(), seconds);
        let struck = self.beat.struck();
        if self.beat.locked() {
            self.sweep = self.beat.rhythm.phase;
        } else {
            self.sweep += seconds / SWEEP_S;
            if struck.is_some() {
                self.sweep = 0.0;
            }
        }
        if let Some(strength) = struck {
            self.pulse = strength;
        }
        for m in &mut self.motes {
            m.age += seconds;
            // Thrown aside, slowed by the air, borne up.
            m.speed.x *= (-seconds / 0.35).exp();
            m.speed.y += (-0.16 - m.speed.y) * (1.0 - (-seconds / 0.5).exp());
            m.off += m.speed * seconds;
        }
        self.motes.retain(|m| m.age < m.life);
        for (k, &strength) in plucks.iter().enumerate() {
            let place = k as f32 / (n - 1) as f32;
            let w = &mut self.wires[k];
            w.age += seconds;
            w.swing *= (-seconds / lerp(RING_LONG, RING_SHORT, place)).exp();
            w.spark *= (-seconds / 0.19).exp();
            let raw = levels.and_then(|l| l.get(k)).copied().unwrap_or(0.0);
            w.level = ((raw - ONSET_FROM) / (1.0 - ONSET_FROM)).clamp(0.0, 1.0);
            // A broad attack has one bright centre. The strings either
            // side resonate more softly, leaving room between the sparks.
            if strength > 0.0 {
                let strongest = (k == 0 || plucks[k - 1] < strength)
                    && (k + 1 == n || plucks[k + 1] <= strength);
                let gain = if strongest { strength } else { strength * 0.32 };
                w.swing = w.swing.max(gain);
                w.age = 0.0;
                w.at = self.rng.between(0.2, 0.8);
                w.spark = gain;
                let (along, shed) = (w.at, (SHED * gain + self.rng.unit()) as usize);
                for _ in 0..shed.min(MOST_MOTES.saturating_sub(self.motes.len())) {
                    self.motes.push(Mote {
                        place: (k as f32 + 0.5) / n as f32,
                        along,
                        off: Vec2::ZERO,
                        speed: vec2(self.rng.between(-0.5, 0.5), self.rng.between(-0.25, 0.2)),
                        age: 0.0,
                        life: self.rng.between(MOTE_S.0, MOTE_S.1),
                        size: self.rng.between(0.5, 1.0),
                        twinkle: self.rng.between(9.0, 22.0),
                    });
                }
            }
        }
        if levels.is_none() && self.wires.iter().all(|w| w.swing < STILL && w.spark < STILL) {
            *self = Harp::new();
        }
    }

    /// Something still shows: keep repainting.
    pub fn active(&self) -> bool {
        self.shown
    }

    /// How far string `k` stands off its rest at `s` along it (0: the
    /// soundboard, 1: the neck), in spacings: its modes as its last pluck
    /// excited them, ringing; the shimmer of a band held loud.
    fn offset(&self, k: usize, s: f32) -> f32 {
        let w = &self.wires[k];
        let place = k as f32 / (self.wires.len() - 1).max(1) as f32;
        let hz = lerp(HZ_LONG, HZ_SHORT, place);
        self.modes(k, |m, shape| shape * (m * PI * s).sin() * (TAU * m * hz * w.age).cos())
    }

    /// How far it swings there at most, either way.
    fn spread(&self, k: usize, s: f32) -> f32 {
        self.modes(k, |m, shape| (shape * (m * PI * s).sin()).abs())
    }

    /// What `each` makes of the modes of string `k` (its number, how much
    /// the pluck excited it), added, at the swing left.
    fn modes(&self, k: usize, each: impl Fn(f32, f32) -> f32) -> f32 {
        let w = &self.wires[k];
        let at = if w.at == 0.0 { 0.5 } else { w.at };
        let excite = |m: f32| (m * PI * at).sin() / (m * m);
        let norm = (1..=MODES)
            .map(|m| excite(m as f32) * (m as f32 * PI * at).sin())
            .sum::<f32>()
            .max(0.2);
        let shape: f32 = (1..=MODES)
            .map(|m| each(m as f32, excite(m as f32)))
            .sum::<f32>()
            / norm;
        let amount = w.swing + SHIMMER * w.level * w.level;
        SWING * amount * shape
    }

    /// A glint runs up to the neck and down to the soundboard.
    fn pulses(w: &Wire) -> [f32; 2] {
        let travel = (w.age / SPARK_S).min(1.0);
        [w.at * (1.0 - travel), w.at + (1.0 - w.at) * travel]
    }

    fn sweep_at(&self, place: f32) -> f32 {
        self.pulse * (1.0 - ((self.sweep - place) / 0.18).abs()).max(0.0).powi(2)
    }

    /// The harp's frame in `rect`, its strings' ends along it.
    fn shape(rect: Rect) -> Shape {
        let size = rect.size();
        let scale = (size.y / 86.0).sqrt().clamp(0.6, 1.4);
        let side = 11.0 * scale;
        Shape {
            rect,
            scale,
            pillar: rect.left() + side,
            post: rect.right() - 7.0 * scale,
            feet: (rect.left() + side + 0.025 * size.x, rect.right() - side - 0.022 * size.x),
            heads: (rect.left() + side + 0.062 * size.x, rect.right() - side - 0.040 * size.x),
        }
    }

    pub fn paint(&self, painter: &Painter, rect: Rect) {
        let n = self.wires.len();
        if !self.shown || n < 2 || rect.width() < 32.0 || rect.height() < 24.0 {
            return;
        }
        let painter = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
        let colours = palette::visual_for(Visual::Harp);
        let dark = colours.is_dark();
        let harp = Harp::shape(rect);
        let scale = harp.scale;
        let spacing = (rect.width() / n as f32).min(rect.height() * 0.35);
        let mut mesh = Mesh::default();

        let strings: Vec<Drawn> = self.wires.iter().enumerate().map(|(k, w)| {
            let place = (k as f32 + 0.5) / n as f32;
            let hit = self.sweep_at(place);
            let ringing = (w.swing + 0.38 * w.level * w.level + 0.32 * hit).min(1.0);
            Drawn {
                foot: harp.foot(place),
                head: harp.head(place),
                hit,
                ringing,
                tint: colours.at(0.55 + 0.45 * ringing, place),
                peak: colours.peak(place),
            }
        }).collect();

        // The air behind: the light of the strings that ring, one string's
        // running into the next one's.
        for d in &strings {
            let line = [d.foot, d.foot.lerp(d.head, 0.5), d.head];
            let light = AIR * d.ringing * if dark { 1.0 } else { 0.7 };
            ribbon(&mut mesh, &line, |_| 1.9 * spacing, |i, _| glow(d.tint, light * [0.5, 1.0, 0.4][i], dark), true);
        }

        self.body(&mut mesh, &harp, colours);
        // The strings mirrored in the soundbox's lacquer.
        for (k, d) in strings.iter().enumerate() {
            let t = (k as f32 + 0.5) / n as f32;
            let deep = harp.thick(t) * 0.86;
            let line: Vec<Pos2> = (0..=6).map(|i| {
                let s = i as f32 / 6.0;
                let lean = (d.foot.x - d.head.x) / (d.head.y - d.foot.y) * deep * s;
                d.foot + vec2(-lean + self.offset(k, 0.45 * s) * spacing, deep * s)
            }).collect();
            let light = 0.16 + 0.75 * d.ringing;
            ribbon(&mut mesh, &line, |_| scale * (1.2 + 2.0 * d.ringing),
                |i, _| glow(d.tint, light * (1.0 - i as f32 / 6.0).powf(1.4), dark), true);
        }
        // The beat's light runs along the soundbox's edge.
        let (from, to) = harp.soundbox();
        let place = |i: usize| lerp(from, to, i as f32 / 96.0);
        let edge: Vec<Pos2> = (0..=96).map(|i| harp.foot(place(i))).collect();
        // Out at the very ends.
        let run = |i: usize| self.sweep_at(place(i)) * (i.min(96 - i) as f32 / 4.0).min(1.0);
        ribbon(&mut mesh, &edge, |_| 9.0 * scale, |i, _| glow(colours.at(1.0, place(i)), 0.6 * run(i), dark), true);
        ribbon(&mut mesh, &edge[1..96], |i| scale * (0.4 + 0.5 * run(i + 1)), |i, _| {
            let (i, t) = (i + 1, place(i + 1));
            colours.at(0.75, t).lerp_to_gamma(colours.peak(t), 0.8 * run(i)).gamma_multiply(0.55 + 0.45 * run(i))
        }, false);

        for (k, (w, d)) in self.wires.iter().zip(&strings).enumerate() {
            let rest = |s: f32| d.foot + (d.head - d.foot) * s;
            let at = |s: f32| rest(s) + vec2(self.offset(k, s) * spacing, 0.0);
            // All the places the string swings through, as the eye sees
            // them at once: brighter at the ends of the swing.
            if w.swing + w.level > 0.05 {
                let base = mesh.vertices.len() as u32;
                let edge = glow(d.tint, 0.42 * d.ringing, dark);
                let middle = glow(d.tint, 0.17 * d.ringing, dark);
                for i in 0..=SEGMENTS {
                    let s = i as f32 / SEGMENTS as f32;
                    let (p, wide) = (rest(s), self.spread(k, s) * spacing);
                    for (x, colour) in [
                        (-wide - 1.3, Color32::TRANSPARENT),
                        (-wide, edge),
                        (0.0, middle),
                        (wide, edge),
                        (wide + 1.3, Color32::TRANSPARENT),
                    ] {
                        mesh.colored_vertex(p + vec2(x, 0.0), colour);
                    }
                }
                strips(&mut mesh, base, SEGMENTS as u32, 5);
            }
            let points: Vec<_> = (0..=SEGMENTS).map(|i| at(i as f32 / SEGMENTS as f32)).collect();
            let sparks = Self::pulses(w);
            let light = |i: usize| {
                let s = i as f32 / SEGMENTS as f32;
                let distance = (sparks[0] - s).abs().min((sparks[1] - s).abs());
                (1.0 - 4.0 * distance).max(0.0) * w.spark
            };
            // A soft halo around a fine core. The strongest part travels
            // along the vibrating string.
            ribbon(&mut mesh, &points, |i| scale * (2.6 + 4.0 * d.ringing + 4.0 * light(i)),
                |i, _| glow(d.tint, 0.30 * d.ringing * d.ringing + 0.56 * light(i), dark), true);
            ribbon(&mut mesh, &points, |_| scale * (0.25 + 0.42 * d.ringing),
                |i, _| d.tint.lerp_to_gamma(d.peak, (0.45 * d.ringing + light(i)).min(1.0))
                    .gamma_multiply(0.42 + 0.58 * d.ringing), false);
            ellipse(&mut mesh, d.foot, vec2(10.0, 6.0) * scale, glow(d.tint, 0.5 * d.ringing + d.hit, dark));
            if w.spark > 0.05 {
                for s in sparks {
                    glint(&mut mesh, at(s), scale, w.spark, d.tint, d.peak, dark);
                }
            }
        }

        self.neck(&mut mesh, &harp, colours, &strings);
        for m in &self.motes {
            let p = harp.foot(m.place).lerp(harp.head(m.place), m.along) + m.off * rect.height();
            // It flares up, twinkles and goes out.
            let left = 1.0 - m.age / m.life;
            let light = left * (m.age / 0.05).min(1.0) * (0.75 + 0.25 * (m.age * m.twinkle).sin());
            let r = scale * m.size * (0.6 + 0.4 * left);
            spot(&mut mesh, p, 4.2 * r, glow(colours.at(1.0, m.place), 0.55 * light, dark));
            spot(&mut mesh, p, 1.5 * r, colours.peak(m.place).gamma_multiply(light));
        }
        painter.add(mesh);
    }

    /// The soundbox under the strings, lacquered, and the pillar.
    fn body(&self, mesh: &mut Mesh, harp: &Shape, colours: palette::VisualPalette) {
        let dark = colours.is_dark();
        let scale = harp.scale;
        let (from, to) = harp.soundbox();
        let pillar: Vec<Pos2> = (0..=16).map(|i| {
            let s = i as f32 / 16.0;
            let y = lerp(harp.foot(from).y + 0.1 * harp.thick(0.0), harp.top(), s);
            egui::pos2(harp.pillar - 3.0 * scale * (PI * s).sin(), y)
        }).collect();
        bar(mesh, &pillar, |i| scale * (3.4 + 2.2 * ((i as f32 / 8.0 - 1.0).abs()).powi(6)), |_, across| {
            // Fluted: fine grooves along it.
            let gloss = (1.0 - ((across + 0.35) / 0.3).abs()).max(0.0) * 0.55 + 0.08 * (across * 14.0).cos();
            lacquer(colours, 0.0, across, gloss, dark)
        });

        // The soundbox's ends are round: its rows lie closer there.
        let long = harp.foot(to).x - harp.foot(from).x;
        let round = 5.0 * scale / long;
        let along: Vec<f32> = (0..=72).map(|i| match i {
            0..=8 => round * (1.0 - (PI / 2.0 * i as f32 / 8.0).cos()),
            64..=72 => 1.0 - round * (1.0 - (PI / 2.0 * (72 - i) as f32 / 8.0).cos()),
            _ => lerp(round, 1.0 - round, (i - 8) as f32 / 56.0),
        }).collect();
        let t = |i: usize| lerp(from, to, along[i]);
        let half = |i: usize| {
            let inward = 1.0 - (along[i].min(1.0 - along[i]) / round).min(1.0);
            // The corners rounded, not the whole end.
            harp.thick(t(i)) / 2.0 - 5.0 * scale * (1.0 - (1.0 - inward * inward).sqrt())
        };
        let path: Vec<Pos2> = (0..=72).map(|i| harp.foot(t(i)) + vec2(0.0, harp.thick(t(i)) / 2.0)).collect();
        bar(mesh, &path, |i| half(i).max(0.5), |i, across| {
            let t = t(i).clamp(0.0, 1.0);
            // Lit by the beat that runs over it, and by itself along a
            // streak under the edge.
            let gloss = (1.0 - ((across + 0.62) / 0.22).abs()).max(0.0) * 0.30 + 0.35 * self.sweep_at(t) * (0.5 - 0.5 * across);
            lacquer(colours, t, across, gloss, dark)
        });
    }

    /// The neck over the strings' upper ends with its pins, the shoulder
    /// down to the soundbox, the scroll over the pillar.
    fn neck(&self, mesh: &mut Mesh, harp: &Shape, colours: palette::VisualPalette, strings: &[Drawn]) {
        let dark = colours.is_dark();
        let scale = harp.scale;
        let from = harp.head_at(harp.pillar);
        let mut path: Vec<Pos2> = (0..=64).map(|i| harp.head(lerp(from, 1.0, i as f32 / 64.0))).collect();
        // The shoulder: a bend from the neck's end to the soundbox's.
        let a = harp.head(1.0);
        let end = egui::pos2(harp.post, harp.foot(1.0).y + 0.25 * harp.thick(1.0));
        let way = (a - harp.head(0.98)).normalized();
        let (b, c) = (a + way * (harp.post - a.x) * 0.95, egui::pos2(harp.post + 2.0 * scale, lerp(a.y, end.y, 0.35)));
        for i in 1..=20 {
            let t = i as f32 / 20.0;
            let (p, q, r) = (a.lerp(b, t), b.lerp(c, t), c.lerp(end, t));
            path.push(p.lerp(q, t).lerp(q.lerp(r, t), t));
        }
        let place = |i: usize| (i as f32 / 64.0).min(1.0);
        bar(mesh, &path, |i| scale * lerp(4.6, 2.7, place(i)), |i, across| {
            let gloss = (1.0 - ((across + 0.4) / 0.3).abs()).max(0.0) * 0.55;
            lacquer(colours, place(i), across, gloss, dark)
        });
        // The pins the strings go round, each lit by its string.
        for d in strings {
            ellipse(mesh, d.head, vec2(7.0, 6.0) * scale, glow(d.tint, 0.55 * d.ringing, dark));
            let pin = if dark { d.peak } else { Color32::WHITE };
            blob(mesh, d.head, vec2(1.3, 1.3) * scale, 0.0, d.tint.lerp_to_gamma(pin, 0.4 + 0.6 * d.ringing));
        }
        let scroll = egui::pos2(harp.pillar, harp.top());
        let r = 8.0 * scale;
        blob(mesh, scroll, vec2(r, r), 0.0, lacquer(colours, 0.0, 0.2, 0.0, dark));
        let spiral: Vec<Pos2> = (0..=48).map(|i| {
            let t = i as f32 / 48.0;
            scroll + egui::Vec2::angled(TAU * (0.25 + 1.75 * t)) * r * (1.0 - 0.88 * t)
        }).collect();
        ribbon(mesh, &spiral, |i| scale * lerp(0.9, 0.5, i as f32 / 48.0), |_, _| lacquer(colours, 0.0, 0.0, 0.75, dark), false);
    }
}

/// Where the harp stands: its scale, its pillar and its shoulder (x), the
/// strings' lower and upper ends (x of the first and the last).
struct Shape {
    rect: Rect,
    scale: f32,
    pillar: f32,
    post: f32,
    feet: (f32, f32),
    heads: (f32, f32),
}

impl Shape {
    /// A string's lower end, on the soundbox's edge, rising to the treble.
    fn foot(&self, t: f32) -> Pos2 {
        let y = 0.785 - 0.12 * t * t.abs();
        egui::pos2(lerp(self.feet.0, self.feet.1, t), self.rect.top() + self.rect.height() * y)
    }

    /// Its upper end, on the neck: high over the pillar, a swan's neck
    /// down over the middle, level to the shoulder.
    fn head(&self, t: f32) -> Pos2 {
        let y = 0.135 + 0.16 * (0.85 * PI * t.max(0.0)).sin().powi(2) + 0.11 * t;
        egui::pos2(lerp(self.heads.0, self.heads.1, t), self.rect.top() + self.rect.height() * y)
    }

    /// From where to where the soundbox lies.
    fn soundbox(&self) -> (f32, f32) {
        (self.foot_at(self.pillar - 7.5 * self.scale), self.foot_at(self.post + 5.5 * self.scale))
    }

    /// The place along the soundbox and the neck at `x`.
    fn foot_at(&self, x: f32) -> f32 {
        (x - self.feet.0) / (self.feet.1 - self.feet.0)
    }

    fn head_at(&self, x: f32) -> f32 {
        (x - self.heads.0) / (self.heads.1 - self.heads.0)
    }

    /// The pillar's top.
    fn top(&self) -> f32 {
        self.head(self.head_at(self.pillar)).y
    }

    /// How thick the soundbox is.
    fn thick(&self, t: f32) -> f32 {
        self.rect.height() * lerp(0.18, 0.09, t)
    }
}

/// A string as it is drawn: its ends, the beat's light at its foot, how
/// much it rings, its colours.
struct Drawn {
    foot: Pos2,
    head: Pos2,
    hit: f32,
    ringing: f32,
    tint: Color32,
    peak: Color32,
}

/// The lacquer's colour at `place` along the harp and `across` a part of
/// it (-1: the side to the light, 1: the other), `gloss` of light on it.
fn lacquer(colours: palette::VisualPalette, place: f32, across: f32, gloss: f32, dark: bool) -> Color32 {
    let deep = colours.at(0.0, place).lerp_to_gamma(Color32::BLACK, if dark { 0.45 } else { 0.10 });
    let round = (1.0 - across * across).max(0.0).sqrt();
    let lit = deep.lerp_to_gamma(colours.at(0.45, place), 0.12 + 0.30 * round * (0.6 - 0.4 * across));
    // The light from below catches the far edge.
    let rim = ((across - 0.8) / 0.2).clamp(0.0, 1.0) * 0.35;
    lit.lerp_to_gamma(colours.at(1.0, place), (gloss + rim).clamp(0.0, 1.0))
}

/// `rows` + 1 rows of `across` vertices from `base`, joined.
fn strips(mesh: &mut Mesh, base: u32, rows: u32, across: u32) {
    for i in 0..rows {
        let a = base + across * i;
        let b = a + across;
        for k in 0..across - 1 {
            mesh.add_triangle(a + k, a + k + 1, b + k + 1);
            mesh.add_triangle(a + k, b + k + 1, b + k);
        }
    }
}

/// A part of the frame along `path`, `half(i)` of it either side, coloured
/// along and across (-1 to 1), its edges a little soft.
fn bar(mesh: &mut Mesh, path: &[Pos2], half: impl Fn(usize) -> f32, colour: impl Fn(usize, f32) -> Color32) {
    const ACROSS: usize = 14;
    let last = path.len() - 1;
    let base = mesh.vertices.len() as u32;
    for (i, &p) in path.iter().enumerate() {
        let normal = (path[(i + 1).min(last)] - path[i.saturating_sub(1)]).normalized().rot90();
        let h = half(i);
        mesh.colored_vertex(p - normal * (h + 0.7), Color32::TRANSPARENT);
        for k in 0..=ACROSS {
            let across = 2.0 * k as f32 / ACROSS as f32 - 1.0;
            mesh.colored_vertex(p + normal * h * across, colour(i, across));
        }
        mesh.colored_vertex(p + normal * (h + 0.7), Color32::TRANSPARENT);
    }
    strips(mesh, base, last as u32, ACROSS as u32 + 3);
}

fn glint(mesh: &mut Mesh, p: Pos2, scale: f32, power: f32, tint: Color32, peak: Color32, dark: bool) {
    let r = scale * power.sqrt();
    ellipse(mesh, p, vec2(11.0, 11.0) * r, glow(tint, 0.6 * power, dark));
    ellipse(mesh, p, vec2(8.0, 1.2) * r, glow(peak, 0.7 * power, dark));
    ellipse(mesh, p, vec2(3.2, 3.2) * r, peak.gamma_multiply(power.sqrt()));
}

impl Scene for Harp {
    fn needs(&self, size: egui::Vec2) -> Needs {
        let _ = size;
        Needs {
            onsets: Some(OnsetLayout::bands(Harp::strings(size.x))),
            notes: false,
        }
    }

    fn hear(&mut self, sound: &Sound, size: egui::Vec2) {
        let strings = Harp::strings(size.x);
        self.beat.hear(sound);
        self.starts = sound.starts(strings);
        let levels = sound.levels_heard(strings);
        let heard = levels.as_ref().map(|(l, seconds)| (l.as_slice(), *seconds));
        self.feed(heard, sound.clock.dt, size.x);
    }

    fn paint(&mut self, painter: &Painter, rect: Rect) {
        Harp::paint(self, painter, rect);
    }

    fn active(&self) -> bool {
        Harp::active(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::analysis::BeatInfo;
    use crate::audio::analysis::Driven;

    impl Driven<Harp> {
        /// As the visualizer feeds it.
        fn feed(&mut self, heard: Option<(&[f32], f32)>, dt: f32, width: f32) {
            match heard {
                Some((_, seconds)) if seconds <= 0.0 => self.scene.beat.pulse.struck = None,
                _ => {
                    let (levels, seconds) = heard.map_or((None, dt), |(l, s)| (Some(l), s));
                    let (beat, starts) = self.driver.hear(levels, seconds, heard.map_or(Harp::strings(width), |h| h.0.len()));
                    self.scene.beat.pulse = beat;
                    self.scene.starts = starts;
                }
            }
            self.scene.feed(heard, dt, width);
        }
    }


    const WIDTH: f32 = 400.0;

    fn quiet() -> Vec<f32> {
        vec![0.4; Harp::strings(WIDTH)]
    }

    #[test]
    fn a_band_rising_plucks_its_string_once() {
        let mut h = Driven::new(Harp::new());
        for _ in 0..30 {
            h.feed(Some((&quiet(), 0.02)), 0.02, WIDTH);
        }
        assert!(h.wires.iter().all(|w| w.swing < STILL));
        let mut note = quiet();
        note[5] = 0.9;
        h.feed(Some((&note, 0.02)), 0.02, WIDTH);
        assert!(h.wires[5].swing > 0.4);
        assert!(
            h.wires
                .iter()
                .enumerate()
                .all(|(k, w)| k == 5 || w.swing < STILL)
        );
        // Held: not plucked again, it rings out.
        let first = h.wires[5].swing;
        for _ in 0..50 {
            h.feed(Some((&note, 0.02)), 0.02, WIDTH);
        }
        assert!(h.wires[5].swing < first * 0.6, "{}", h.wires[5].swing);
        // Paused: all stands.
        let age = h.wires[5].age;
        h.feed(Some((&note, 0.0)), 0.5, WIDTH);
        assert_eq!(h.wires[5].age, age);
    }

    #[test]
    fn a_string_is_held_at_both_ends_and_swings_between() {
        let mut h = Driven::new(Harp::new());
        let mut note = quiet();
        h.feed(Some((&note, 0.02)), 0.02, WIDTH);
        note[0] = 1.0;
        h.feed(Some((&note, 0.02)), 0.02, WIDTH);
        assert_eq!(h.wires[0].age, 0.0);
        // As plucked: out the most at the pluck's place.
        let w = h.wires[0];
        let full = SWING * (w.swing + SHIMMER * w.level * w.level);
        assert!((h.offset(0, w.at) - full).abs() < 1e-3);
        for s in [0.0, 1.0] {
            assert!(h.offset(0, s).abs() < 1e-4);
        }
        // It stays within what is drawn as its swing.
        for step in 0..40 {
            h.wires[0].age = step as f32 * 0.013;
            for i in 0..=20 {
                let s = i as f32 / 20.0;
                assert!(h.offset(0, s).abs() <= h.spread(0, s) + 1e-5);
            }
        }
        h.wires[0].age = 0.0;
        // Half a swing later it is on the other side.
        h.feed(Some((&note, 0.5 / HZ_LONG)), 0.0, WIDTH);
        assert!(h.offset(0, 0.5) < 0.0, "{}", h.offset(0, 0.5));
    }

    #[test]
    fn a_pluck_splits_along_the_string_and_a_beat_lights_the_bridge_inwardorder() {
        let mut h = Driven::new(Harp::new());
        h.feed(Some((&quiet(), 0.02)), 0.02, WIDTH);
        let mut note = quiet();
        note[..3].fill(1.0);
        h.feed(Some((&note, 0.02)), 0.02, WIDTH);
        let at = h.wires[0].at;
        assert_eq!(Harp::pulses(&h.wires[0]), [at, at]);
        assert!(h.sweep_at(0.0) > 0.0 && h.sweep_at(0.5) == 0.0);
        h.feed(Some((&note, SWEEP_S / 2.0)), 0.02, WIDTH);
        let [lo, hi] = Harp::pulses(&h.wires[0]);
        assert!(lo < at && hi > at);
        assert!(h.sweep_at(0.0) == 0.0 && h.sweep_at(0.5) > 0.0);
        h.feed(Some((&note, SWEEP_S / 2.0)), 0.02, WIDTH);
        assert_eq!(Harp::pulses(&h.wires[0]), [0.0, 1.0]);
        assert!(h.sweep_at(1.0) > 0.0);
    }

    #[test]
    fn the_bridge_is_lit_on_the_beats_of_the_bar_and_crosses_inwarda_beat() {
        let mut h = Harp::new();
        // A beat every 25 frames (120 a minute), the phase running between.
        for frame in 0..100usize {
            let struck = frame % 25 == 0;
            let rhythm = BeatInfo {
                bpm: 120.0,
                locked: true,
                phase: (frame % 25) as f32 / 25.0,
                count: (frame / 25) as u32,
                struck,
                hit: struck.then_some(0.4 + 0.1 * (frame / 25) as f32),
                ..BeatInfo::default()
            };
            h.beat.rhythm = rhythm;
            h.feed(Some((&quiet(), 0.02)), 0.02, WIDTH);
            assert_eq!(h.sweep, rhythm.phase);
            if struck {
                assert_eq!(h.pulse, rhythm.hit.unwrap());
                assert!(h.sweep_at(0.0) > 0.0 && h.sweep_at(0.5) == 0.0);
            }
            if frame % 25 == 24 {
                assert!(h.sweep_at(1.0) > 0.0 && h.sweep_at(0.5) == 0.0, "{frame}");
            }
        }
    }

    #[test]
    fn a_pluck_sheds_motes_that_rise_and_go_out() {
        let mut h = Harp::new();
        let n = Harp::strings(WIDTH);
        for _ in 0..200 {
            h.starts = vec![1.0; n];
            h.feed(Some((&quiet(), 0.02)), 0.02, WIDTH);
            assert!(h.motes.len() <= MOST_MOTES);
        }
        assert!(h.motes.len() > MOST_MOTES / 2);
        for _ in 0..30 {
            h.feed(Some((&quiet(), 0.02)), 0.02, WIDTH);
        }
        let risen = h.motes.iter().map(|m| m.off.y).sum::<f32>() / h.motes.len() as f32;
        assert!(risen < -0.03, "{risen}");
        let before = h.motes[0].age;
        h.feed(Some((&quiet(), 0.0)), 0.5, WIDTH);
        assert_eq!(h.motes[0].age, before);
        for _ in 0..100 {
            h.feed(Some((&quiet(), 0.02)), 0.02, WIDTH);
        }
        assert!(h.motes.is_empty());
    }

    #[test]
    fn stopped_the_strings_ring_out_and_the_harp_goes() {
        let mut h = Harp::new();
        let mut note = quiet();
        h.feed(Some((&note, 0.02)), 0.02, WIDTH);
        note.fill(1.0);
        h.feed(Some((&note, 0.02)), 0.02, WIDTH);
        assert!(h.active());
        for _ in 0..200 {
            h.feed(None, 0.05, WIDTH);
        }
        assert!(!h.active());
    }
}
