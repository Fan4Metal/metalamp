//! Autumn grove: trees by still water at dusk, their crowns the spectrum.
//! A crown glows from below as high as its band is loud (the bass on the
//! left), a note flares over it; a beat is a gust from the left, which
//! bends the trees and carries leaves off. They whirl, lie down on the
//! water, each with a ring, and float. The water shows the grove upside
//! down, shivering. Now and then a strong beat brings a wedge of cranes.
//! Paused, it all stands; stopped, the crowns go dim.
//!
//! The grove has colours of its own; the leaves' are the palette's
//! (`palette::visual_for`).

use egui::{Color32, Mesh, Painter, Pos2, Rect, Vec2, pos2, vec2};

use super::draw::{Rng, blob, ellipse, glow, lerp, quad, ribbon, ring, smoothstep};
use super::noise::{crag, noise};
use super::scene::{Scene, Sound};
use super::season::{Loose, Place, Season, Step, bird, leaf, maple, needs, rgb, scale_of};
use crate::audio::analysis::Needs;
use crate::palette::{self, VisualPalette};

/// The crowns light up and go dim in about so many seconds.
const SPEEDS: (f32, f32) = (0.05, 0.38);
/// The cranes cross in `GUEST_S`.
const GUEST_S: f32 = 11.0;
/// At most so many leaves in the air and on the water, where one floats
/// for `FLOAT_S`; a second's worth in the quiet and at the loudest.
const LEAVES: usize = 200;
const AFLOAT: usize = 70;
const FLOAT_S: f32 = 5.0;
const CALM: f32 = 2.5;
const LOUD: f32 = 16.0;
/// Where the trees stand and where the water begins, shares of the height;
/// how flat the grove lies in it.
const GROUND: f32 = 0.775;
const WATER: f32 = 0.82;
const FLAT: f32 = 0.42;
/// The leaves of a crown.
const CROWN: usize = 56;

const TRUNK: Color32 = rgb(0x24142c);
const BIRCH: Color32 = rgb(0xcabbd6);
const DUSK: Color32 = rgb(0x2a1a44);

/// A tree, in points.
struct Tree {
    foot: Pos2,
    /// The middle of its crown and the crown's halves.
    crown: Pos2,
    half: Vec2,
    /// Its place across, for its band.
    u: f32,
    birch: bool,
    seed: u64,
}

/// The trees of a display of `size`, the far ones first: the same ones at
/// every start.
fn grove(size: Vec2) -> Vec<Tree> {
    let s = scale_of(size);
    let (w, h) = (size.x, size.y);
    let mut rng = Rng::of(909);
    let many = ((w / (33.0 * s)) as usize).clamp(2, 40);
    let mut all: Vec<Tree> = (0..many)
        .map(|i| {
            let u = (i as f32 + 0.5 + rng.between(-0.24, 0.24)) / many as f32;
            let birch = i % 3 == 1;
            let near = if i % 2 == 0 { 1.0 } else { 0.0 };
            let foot = pos2(u * w, h * (GROUND + 0.018 * near));
            let ry = h * rng.between(0.235, 0.28);
            let rx = s * if birch { rng.between(13.0, 16.0) } else { rng.between(19.0, 24.0) };
            let crown = foot + vec2(rng.between(-3.0, 3.0) * s, -h * rng.between(0.12, 0.17) - ry);
            Tree { foot, crown, half: vec2(rx, ry), u, birch, seed: 3000 + i as u64 }
        })
        .collect();
    all.sort_by(|a, b| a.foot.y.total_cmp(&b.foot.y));
    all
}

/// A leaf on the water.
#[derive(Clone, Copy, Debug)]
struct Afloat {
    at: Pos2,
    age: f32,
    place: f32,
    size: f32,
    turn: f32,
}

pub struct Autumn {
    pub season: Season,
    leaves: Vec<Loose>,
    afloat: Vec<Afloat>,
    /// The share of the next leaf due.
    owed: f32,
}

impl Default for Autumn {
    fn default() -> Self {
        Self::new()
    }
}

impl Autumn {
    pub fn new() -> Autumn {
        Autumn { season: Season::new(GUEST_S), leaves: Vec::new(), afloat: Vec::new(), owed: 0.0 }
    }

    /// Moves on as `hear` does, by levels given.
    #[cfg(test)]
    fn feed(&mut self, levels: Option<&[f32]>, moved: bool, dt: f32, size: Vec2) {
        let step = self.season.feed(levels, moved, dt, SPEEDS);
        self.fall(step, size);
    }

    /// The leaves come off, whirl, and lie down on the water.
    fn fall(&mut self, step: Option<Step>, size: Vec2) {
        let Some(step) = step else { return };
        let s = scale_of(size);
        let (w, h) = (size.x.max(1.0), size.y.max(1.0));
        if step.sounding {
            let wide = (w / (760.0 * s)).clamp(0.1, 3.0);
            self.owed += step.dt * wide * lerp(CALM, LOUD, self.season.overall());
            let mut due = self.owed.floor();
            self.owed -= due;
            due += (step.struck.unwrap_or(0.0) * 13.0 * wide).floor();
            let all = if due > 0.0 { grove(size) } else { Vec::new() };
            for _ in 0..due as usize {
                if self.leaves.len() >= LEAVES {
                    break;
                }
                // Of two trees, the louder one lets it go.
                let rng = &mut self.season.rng;
                let (a, b) = (rng.next() as usize % all.len(), rng.next() as usize % all.len());
                let i = if self.season.level(all[a].u) > self.season.level(all[b].u) { a } else { b };
                let rng = &mut self.season.rng;
                let tree = &all[i];
                let out = Vec2::angled(rng.unit() * 6.3) * rng.unit().sqrt();
                let r = rng.between(1.9, 3.5);
                let mut one = Loose::off(tree.crown + out * tree.half, tree.u, r, rng);
                one.way = vec2(rng.between(5.0, 40.0), rng.between(-22.0, 4.0)) * s;
                self.leaves.push(one);
            }
        }
        for p in &mut self.leaves {
            let u = p.at.x / w;
            p.blow(step.dt, s, self.season.wind(u), 17.0 - 22.0 * self.season.gust(u));
            // Each comes down on a place of its own.
            let down = h * (WATER + 0.03 + 0.13 * (p.place * 91.0 + p.size * 37.0).fract());
            if p.at.y >= down {
                p.age = f32::INFINITY;
                if self.afloat.len() < AFLOAT {
                    self.afloat.push(Afloat { at: pos2(p.at.x, down), age: 0.0, place: p.place, size: p.size, turn: p.turn });
                }
            }
        }
        self.leaves.retain(|p| p.age.is_finite() && p.at.x < w + 8.0 * s);
        for a in &mut self.afloat {
            a.age += step.dt;
            a.at.x += 2.5 * s * step.dt;
            a.turn += 0.25 * step.dt;
        }
        self.afloat.retain(|a| a.age < FLOAT_S);
    }

    pub fn active(&self) -> bool {
        self.season.active() || !self.leaves.is_empty() || !self.afloat.is_empty()
    }

    pub fn paint(&self, painter: &Painter, rect: Rect) {
        if rect.width() < 4.0 || rect.height() < 4.0 {
            return;
        }
        let painter = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
        let view = View {
            scene: self,
            season: &self.season,
            place: Place::of(rect),
            colours: palette::visual_for(crate::settings::Visual::Autumn),
        };
        let mut mesh = Mesh::default();
        view.dusk(&mut mesh);
        let from = (mesh.vertices.len(), mesh.indices.len());
        view.far(&mut mesh);
        view.trees(&mut mesh);
        view.cranes(&mut mesh);
        view.water(&mut mesh, from);
        view.air(&mut mesh);
        painter.add(mesh);
    }
}

struct View<'a> {
    scene: &'a Autumn,
    season: &'a Season,
    place: Place,
    colours: VisualPalette,
}

impl View<'_> {
    /// The sky after the sunset, long clouds over it.
    fn dusk(&self, mesh: &mut Mesh) {
        let place = &self.place;
        let (w, h, s) = (place.size.x, place.size.y, place.s);
        place.sky(
            mesh,
            &[
                (0.0, rgb(0x141a4c)),
                (0.34, rgb(0x3a3284)),
                (0.6, rgb(0x8a4a94)),
                (0.8, rgb(0xe87a7a)),
                (WATER, rgb(0xf08c78)),
            ],
        );
        let kick = self.season.beat.kick() * self.season.lit;
        ellipse(mesh, place.to(pos2(0.6 * w, 0.8 * h)), vec2(0.4 * w, 0.5 * h), glow(rgb(0xff8a6a), 0.2 + 0.14 * kick));
        let mut rng = Rng::of(91);
        let clouds = ((w / (75.0 * s)) as usize).clamp(1, 30);
        for i in 0..clouds {
            let u = (i as f32 + rng.unit()) / clouds as f32 + 0.004 * self.season.time;
            let v = rng.between(0.1, 0.5);
            let at = pos2(w * (u.rem_euclid(1.14) - 0.07), h * v);
            let c = rgb(0x9a62b4).lerp_to_gamma(rgb(0xff9c8c), (v - 0.1) / 0.4).gamma_multiply(0.3);
            for _ in 0..4 {
                let off = vec2(rng.between(-26.0, 26.0), rng.between(-2.0, 2.0)) * s;
                ellipse(mesh, place.to(at + off), vec2(rng.between(18.0, 38.0), rng.between(1.6, 3.4)) * s, c);
            }
        }
    }

    /// Hills and the forest beyond the grove, in the mist.
    fn far(&self, mesh: &mut Mesh) {
        let place = &self.place;
        let (w, h, s) = (place.size.x, place.size.y, place.s);
        let hill = |x: f32| h * (0.66 - 0.2 * crag(x / (80.0 * s) + 1.0, 92) * noise(x / (150.0 * s) + 6.0, 93));
        place.land(mesh, hill, h * GROUND, |_| (rgb(0x6a4490), rgb(0xb8628e)));
        let edge = |x: f32| h * (0.72 - 0.07 * noise(x / (60.0 * s), 94));
        let mut rng = Rng::of(95);
        let many = ((w / (5.5 * s)) as usize).min(320);
        for i in 0..many {
            let x = w * (i as f32 + rng.unit()) / many as f32;
            let tall = s * rng.between(4.0, 9.0);
            let c = rgb(0x4a2c6c).lerp_to_gamma(rgb(0xa04468), rng.between(0.0, 0.7));
            let at = pos2(x, edge(x));
            if i % 3 == 0 {
                // A fir among them.
                let p = |dx: f32, dy: f32| place.to(at + vec2(dx, dy) * tall);
                let foot = c.lerp_to_gamma(DUSK, 0.4);
                quad(mesh, [p(0.0, -1.3), p(0.0, -1.3), p(0.3, 0.3), p(-0.3, 0.3)], [foot, foot, foot, foot]);
            } else {
                blob(mesh, place.to(at - vec2(0.0, 0.25 * tall)), vec2(0.45, 0.62) * tall, 0.0, c);
            }
        }
        place.land(mesh, edge, h * WATER, |_| (rgb(0x5a3270), rgb(0x3a2050)));
        for i in 0..5 {
            let u = 0.1 + 0.2 * i as f32 + 0.03 * (0.2 * self.season.time + i as f32).sin();
            let mist = rgb(0xff9ca4).gamma_multiply(0.2);
            ellipse(mesh, place.to(pos2(u * w, 0.74 * h)), vec2(0.17 * w, 0.07 * h), mist);
        }
        // The bank.
        let bank = |x: f32| h * (GROUND - 0.014 * noise(x / (22.0 * s), 96));
        place.land(mesh, bank, h * WATER, |u| {
            let light = 0.45 * self.season.level(u) * self.season.lit;
            (rgb(0x5a2448).lerp_to_gamma(self.colours.at(1.0, u), light), rgb(0x24122e))
        });
    }

    fn trees(&self, mesh: &mut Mesh) {
        for tree in &grove(self.place.size) {
            self.tree(mesh, tree);
        }
    }

    /// A tree: its trunk and boughs, its crown lit as high as its band is
    /// loud.
    fn tree(&self, mesh: &mut Mesh, tree: &Tree) {
        let place = &self.place;
        let s = place.s;
        let mut rng = Rng::of(tree.seed);
        let level = self.season.level(tree.u);
        let note = self.season.note(tree.u);
        let (gust, bend, lit) = (self.season.gust(tree.u), self.season.bend(tree.u), self.season.lit);
        let tall = (tree.foot.y - tree.crown.y + tree.half.y).max(1.0);
        // What stands at p leans the more, the higher it is.
        let sway = |p: Pos2| {
            let up = ((tree.foot.y - p.y) / tall).clamp(0.0, 1.2);
            place.to(p + vec2(0.55 * bend * tall * up * up, 0.0))
        };
        let c = self.colours.at(1.0, tree.u);
        let glowing = lit * (0.75 * level + 0.35 * note).min(1.0);
        let middle = tree.crown + vec2(0.0, 0.25 * tree.half.y);
        ellipse(mesh, sway(middle), tree.half * (1.25 + 0.4 * glowing), glow(c, 0.75 * glowing));

        // The crown's depth, then the boughs, then the leaves.
        for k in 0..9 {
            let out = Vec2::angled(0.7 * k as f32 + rng.unit()) * if k == 0 { 0.0 } else { rng.between(0.34, 0.5) };
            let at = tree.crown + out * tree.half;
            let low = lerp(0.5, 0.0, (out.y + 0.6) / 1.2);
            let deep = self.colours.at(0.14 + 0.5 * lit * (level - low).clamp(0.0, 1.0), tree.u).lerp_to_gamma(DUSK, 0.35);
            let r = vec2(0.44 * tree.half.x, 0.4 * tree.half.y);
            blob(mesh, sway(at), r, 0.3 * out.x, deep.gamma_multiply(0.82));
        }
        let (bark, wide) = if tree.birch { (BIRCH, 1.35) } else { (TRUNK, 2.1) };
        let wood = bark.lerp_to_gamma(c, 0.25 * glowing);
        let line: Vec<Pos2> = (0..6)
            .map(|i| {
                let t = i as f32 / 5.0;
                let own = 1.4 * s * (2.6 * t + tree.seed as f32).sin() * t;
                sway(tree.foot.lerp(tree.crown - vec2(0.0, 0.35 * tree.half.y), t) + vec2(own, 0.0))
            })
            .collect();
        ribbon(mesh, &line, |i| s * wide * lerp(1.0, 0.25, i as f32 / 5.0) * if i == 0 { 1.35 } else { 1.0 }, |_, _| wood, false);
        if tree.birch {
            for k in 0..5 {
                let on = tree.foot.lerp(tree.crown, 0.1 + 0.13 * k as f32) + vec2(rng.between(-0.6, 0.6), 0.0) * s;
                blob(mesh, sway(on), vec2(0.75, 0.32) * s, 0.0, TRUNK);
            }
        }
        for k in 0..5 {
            let side = if k % 2 == 0 { 1.0 } else { -1.0 };
            let from = tree.foot.lerp(tree.crown, 0.55 + 0.11 * k as f32);
            let to = tree.crown + vec2(side * rng.between(0.4, 0.75), rng.between(-0.5, 0.35)) * tree.half;
            let knee = from.lerp(to, 0.5) + vec2(0.0, 0.08 * tree.half.y);
            ribbon(mesh, &[sway(from), sway(knee), sway(to)], |i| s * wide * [0.4, 0.28, 0.1][i], |_, _| wood, false);
        }
        let pale = self.colours.peak(tree.u);
        for k in 0..CROWN {
            let angle = rng.unit() * 6.3;
            let far = rng.unit().sqrt();
            // The outline not too round.
            let out = Vec2::angled(angle) * far * (0.94 + 0.14 * (3.0 * angle + tree.seed as f32).sin());
            let shiver = vec2((self.season.time * 9.0 + k as f32).sin(), (self.season.time * 7.0 + 2.0 * k as f32).cos());
            let at = sway(tree.crown + out * tree.half) + shiver * s * (0.25 * lit + 1.3 * gust);
            let height = 0.5 - 0.5 * out.y;
            let light = lit * (smoothstep((1.3 * level - height) / 0.3 + 0.35) * (0.45 + level).min(1.0) + 0.45 * note).min(1.0);
            let own = (tree.u + rng.between(-0.12, 0.12)).clamp(0.0, 1.0);
            let c = self.colours.at(0.4 + 0.6 * light, own);
            let c = c.lerp_to_gamma(pale, 0.4 * light * rng.unit() + 0.3 * note * (1.0 - height));
            let dark = c.lerp_to_gamma(DUSK, 0.32);
            let turn = rng.unit() * 6.3 + 0.5 * gust * shiver.x;
            let r = s * rng.between(2.5, 3.9);
            if !tree.birch && k % 5 == 0 {
                maple(mesh, at, 1.35 * r, turn, 0.9, c, dark);
            } else {
                leaf(mesh, at, r, r * if tree.birch { 0.62 } else { 0.55 }, turn, c, dark);
            }
        }
    }

    /// The water: what the mesh holds after `from` (its vertices and
    /// indices), upside down and shivering, then its shine, the rings and
    /// the leaves afloat.
    fn water(&self, mesh: &mut Mesh, from: (usize, usize)) {
        let place = &self.place;
        let (w, h, s) = (place.size.x, place.size.y, place.s);
        let line = place.rect.top() + WATER * h;
        let at = |x: f32, v: f32| place.to(pos2(x, v * h));
        let (near, deep) = (rgb(0xb05a80), rgb(0x2a2466));
        quad(mesh, [at(0.0, WATER), at(w, WATER), at(w, 1.01), at(0.0, 1.01)], [near, near, deep, deep]);
        // The quad's own four vertices and six indices are left out.
        let (vertices, indices) = (mesh.vertices.len() - 4, mesh.indices.len() - 6);
        let moved = mesh.vertices.len() as u32 - from.0 as u32;
        let time = self.season.time;
        let depth = ((1.0 - WATER) * h).max(1.0);
        mesh.vertices.extend_from_within(from.0..vertices);
        mesh.indices.extend_from_within(from.1..indices);
        for v in &mut mesh.vertices[vertices + 4..] {
            let y = (line - v.pos.y).max(0.0) * FLAT;
            let far = (y / depth).min(1.5);
            v.pos.x += s * (0.4 + 2.0 * far) * (1.3 * y / s + 2.6 * time).sin();
            v.pos.y = line + y;
            v.color = v.color.gamma_multiply(0.72);
        }
        let last = indices + 6;
        for i in &mut mesh.indices[last..] {
            *i += moved;
        }
        let (thin, thick) = (DUSK.gamma_multiply(0.08), DUSK.gamma_multiply(0.5));
        quad(mesh, [at(0.0, WATER), at(w, WATER), at(w, 1.01), at(0.0, 1.01)], [thin, thin, thick, thick]);
        ribbon(mesh, &[at(0.0, WATER), at(w, WATER)], |_| 0.5 * s, |_, _| rgb(0xffb8a8).gamma_multiply(0.4), false);
        let mut rng = Rng::of(97);
        for _ in 0..((w / (30.0 * s)) as usize).min(80) {
            let (x, v) = (rng.unit() * w, lerp(WATER + 0.02, 0.99, rng.unit()));
            let shine = (0.5 + 0.5 * (1.4 * time + 9.0 * rng.unit()).sin()) * (0.25 + 0.4 * self.season.gust(x / w));
            let half = vec2(rng.between(5.0, 13.0), 0.5) * s;
            ellipse(mesh, at(x, v), half, rgb(0xffc8b8).gamma_multiply(shine));
        }
        for a in &self.scene.afloat {
            let fade = ((FLOAT_S - a.age) / 1.5).clamp(0.0, 1.0);
            let to = place.to(a.at);
            if a.age < 1.3 {
                let c = rgb(0xffd8d0).gamma_multiply(0.5 * (1.0 - a.age / 1.3));
                self.ripple(mesh, to, s * (2.0 + 13.0 * a.age), c);
            }
            let c = self.colours.at(0.9, a.place).gamma_multiply(fade);
            let r = a.size * s;
            leaf(mesh, to, r, 0.36 * r, 0.25 * a.turn.sin(), c, c.lerp_to_gamma(DUSK.gamma_multiply(fade), 0.4));
        }
    }

    /// A ring lying on the water.
    fn ripple(&self, mesh: &mut Mesh, at: Pos2, r: f32, c: Color32) {
        let from = mesh.vertices.len();
        ring(mesh, at, r, 0.5 * self.place.s, c);
        for v in &mut mesh.vertices[from..] {
            v.pos.y = at.y + 0.26 * (v.pos.y - at.y);
        }
    }

    /// The leaves in the air.
    fn air(&self, mesh: &mut Mesh) {
        for (i, p) in self.scene.leaves.iter().enumerate() {
            let c = self.colours.at(1.0, p.place).lerp_to_gamma(self.colours.peak(p.place), 0.12);
            let c = c.gamma_multiply((p.age / 0.12).min(1.0));
            let dark = c.lerp_to_gamma(DUSK, 0.3);
            let r = p.size * self.place.s;
            let at = self.place.to(p.at);
            if i % 2 == 0 {
                maple(mesh, at, 1.35 * r, p.turn, p.seen(), c, dark);
            } else {
                leaf(mesh, at, 1.1 * r, 0.65 * r * p.seen(), p.turn, c, dark);
            }
        }
    }

    /// A wedge of cranes high over the grove.
    fn cranes(&self, mesh: &mut Mesh) {
        const EACH: [f32; 9] = [0.0, 1.0, -1.0, 2.0, -2.0, 3.0, -3.0, 4.0, 5.0];
        let Some((t, way)) = self.season.guest_way() else { return };
        let (w, h, s) = (self.place.size.x, self.place.size.y, self.place.s);
        let long = 95.0 * s;
        let lead = lerp(-10.0 * s, w + long, t);
        for (i, place) in EACH.into_iter().enumerate() {
            let back = lead - 15.0 * s * place.abs();
            let x = if way > 0.0 { back } else { w - back };
            let y = h * (0.17 - 0.05 * (t * 5.0).sin()) + 3.3 * s * place;
            let beat = t * GUEST_S * 5.0 - 0.5 * place.abs() + 0.2 * i as f32;
            bird(mesh, self.place.to(pos2(x, y)), 1.15 * s, way, beat, true, rgb(0xf2e4f4));
        }
    }
}

impl Scene for Autumn {
    fn needs(&self, _size: Vec2) -> Needs {
        needs()
    }

    fn hear(&mut self, sound: &Sound, size: Vec2) {
        let step = self.season.hear(sound, SPEEDS);
        self.fall(step, size);
    }

    fn paint(&mut self, painter: &Painter, rect: Rect) {
        Autumn::paint(self, painter, rect);
    }

    fn active(&self) -> bool {
        Autumn::active(self)
    }
}

#[cfg(test)]
mod tests {
    use super::super::season::BANDS;
    use super::*;

    const SIZE: Vec2 = vec2(760.0, 89.0);

    #[test]
    fn a_beat_carries_leaves_off_and_they_lie_down_on_the_water() {
        let mut n = Autumn::new();
        for _ in 0..20 {
            n.feed(Some(&[0.6; BANDS]), true, 0.02, SIZE);
        }
        let before = n.leaves.len();
        n.season.beat.pulse.struck = Some(1.0);
        n.feed(Some(&[0.6; BANDS]), true, 0.02, SIZE);
        assert!(n.leaves.len() >= before + 10);
        n.season.beat.pulse.struck = None;
        for _ in 0..400 {
            n.feed(Some(&[0.9; BANDS]), true, 0.02, SIZE);
            assert!(n.leaves.len() <= LEAVES && n.afloat.len() <= AFLOAT);
        }
        assert!(!n.afloat.is_empty());
        assert!(n.afloat.iter().all(|a| a.at.y > WATER * SIZE.y && a.at.y < SIZE.y), "{:?}", n.afloat);
        for _ in 0..1200 {
            n.feed(None, true, 0.02, SIZE);
        }
        assert!(!n.active());
    }

    #[test]
    fn the_trees_stand_across_the_whole_display() {
        for size in [vec2(1.0, 1.0), vec2(30.0, 300.0), vec2(164.0, 36.0), SIZE, vec2(1600.0, 160.0)] {
            let all = grove(size);
            assert!(all.len() >= 2, "{size:?}");
            for t in &all {
                assert!((0.0..=1.0).contains(&t.u) && t.crown.y - t.half.y > 0.0, "{size:?}");
            }
        }
        assert!(grove(SIZE).len() >= 18);
    }
}
