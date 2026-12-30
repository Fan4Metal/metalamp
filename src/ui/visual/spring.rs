//! Spring garden: boughs of a cherry across the display at dawn, their
//! blossom the spectrum. The flowers of a twig open as its band is loud (the
//! bass on the left), a note lights them; a beat is a gust from the left,
//! which bends the twigs and carries petals off over the lawn with its
//! tulips. The petals fall thicker as the music is louder; now and then a
//! strong beat brings two swallows. Paused, it all stands; stopped, the
//! blossom closes and the last petals come down.
//!
//! The garden has colours of its own; the blossom's are the palette's
//! (`palette::visual_for`).

use egui::{Color32, Mesh, Painter, Pos2, Rect, Vec2, pos2, vec2};

use super::draw::{Rng, blob, ellipse, glow, lerp, ribbon, smoothstep, spot};
use super::noise::{crag, noise};
use super::scene::{Scene, Sound};
use super::season::{Bloom, Loose, Place, Season, Step, bird, disc, flower, leaf, needs, rgb, scale_of};
use crate::audio::analysis::Needs;
use crate::palette::{self, VisualPalette};

/// The blossom opens and closes in about so many seconds.
const SPEEDS: (f32, f32) = (0.06, 0.4);
/// The swallows cross in `GUEST_S`.
const GUEST_S: f32 = 5.0;
/// At most so many petals in the air; a second's worth of them in the quiet
/// and at the loudest, on a full bar's display.
const PETALS: usize = 320;
const CALM: f32 = 5.0;
const LOUD: f32 = 34.0;
/// The lawn's edge, a share of the height, and where the petals lie down.
const LAWN: f32 = 0.86;

const WOOD: Color32 = rgb(0x2c1a30);
const BARK: Color32 = rgb(0x8a5a78);
const GREEN: Color32 = rgb(0x6fce8a);
const FERN: Color32 = rgb(0x1d6a5e);
const NIGHT: Color32 = rgb(0x2a2458);

const CHERRY: Bloom = Bloom { petals: 5, full: 0.94, notch: 0.16 };

/// A twig of the boughs with its blossom, in points.
struct Twig {
    from: Pos2,
    tip: Pos2,
    /// Its place across, for its band.
    u: f32,
    seed: u64,
}

/// The left bough or the right one at `t` of its way in.
fn bough(right: bool, t: f32, size: Vec2) -> Pos2 {
    let (w, h) = (size.x, size.y);
    if right {
        pos2(w * (1.02 - 0.53 * t), h * (0.13 + 0.12 * t + 0.045 * (7.0 * t + 1.0).sin()))
    } else {
        pos2(w * (-0.02 + 0.66 * t), h * (0.42 - 0.27 * t + 0.05 * (7.5 * t).sin()))
    }
}

/// The twigs of a display of `size`: the same ones at every start.
fn twigs(size: Vec2) -> Vec<Twig> {
    let s = scale_of(size);
    let mut rng = Rng::of(404);
    let many = ((size.x / (12.5 * s)) as usize).clamp(3, 90);
    (0..many)
        .map(|i| {
            let u = (i as f32 + rng.between(0.2, 0.8)) / many as f32;
            // Where the boughs cross, both have twigs.
            let right = if (0.5..0.62).contains(&u) { i % 2 == 0 } else { u > 0.56 };
            let t = if right { (1.02 - u) / 0.53 } else { (u + 0.02) / 0.66 };
            let from = bough(right, t.clamp(0.0, 1.0), size);
            let hangs = i % 3 != 1;
            let long = if hangs { rng.between(10.0, 27.0) } else { -rng.between(5.0, 12.0) };
            let tip = from + vec2(rng.between(-6.0, 6.0), long) * s;
            Twig { from, tip, u, seed: 1000 + i as u64 }
        })
        .collect()
}

pub struct Spring {
    pub season: Season,
    petals: Vec<Loose>,
    /// The share of the next petal due.
    owed: f32,
}

impl Default for Spring {
    fn default() -> Self {
        Self::new()
    }
}

impl Spring {
    pub fn new() -> Spring {
        Spring { season: Season::new(GUEST_S), petals: Vec::new(), owed: 0.0 }
    }

    /// Moves on as `hear` does, by levels given.
    #[cfg(test)]
    fn feed(&mut self, levels: Option<&[f32]>, moved: bool, dt: f32, size: Vec2) {
        let step = self.season.feed(levels, moved, dt, SPEEDS);
        self.blow(step, size);
    }

    /// The petals come off and drift on.
    fn blow(&mut self, step: Option<Step>, size: Vec2) {
        let Some(step) = step else { return };
        let s = scale_of(size);
        let (w, h) = (size.x.max(1.0), size.y.max(1.0));
        let mut due = 0.0;
        if step.sounding {
            let wide = (w / (760.0 * s)).clamp(0.1, 3.0);
            self.owed += step.dt * wide * lerp(CALM, LOUD, self.season.overall());
            due = self.owed.floor();
            self.owed -= due;
            due += (step.struck.unwrap_or(0.0) * 16.0 * wide).floor();
        }
        if due > 0.0 {
            let all = twigs(size);
            for _ in 0..due as usize {
                if self.petals.len() >= PETALS {
                    break;
                }
                // Of a few twigs, the one most in blossom lets it go.
                let rng = &mut self.season.rng;
                let picks: [usize; 3] = std::array::from_fn(|_| (rng.next() % all.len() as u64) as usize);
                let i = picks
                    .into_iter()
                    .max_by(|&a, &b| self.season.level(all[a].u).total_cmp(&self.season.level(all[b].u)))
                    .unwrap_or(0);
                let rng = &mut self.season.rng;
                let at = all[i].from.lerp(all[i].tip, rng.unit()) + vec2(rng.between(-4.0, 4.0), rng.between(-3.0, 3.0)) * s;
                let size = rng.between(1.5, 2.9);
                let mut petal = Loose::off(at, all[i].u, size, rng);
                petal.way = vec2(rng.between(0.0, 24.0), rng.between(-10.0, 6.0)) * s;
                self.petals.push(petal);
            }
        }
        for p in &mut self.petals {
            let wind = self.season.wind(p.at.x / w);
            p.blow(step.dt, s, wind, 19.0 - 9.0 * self.season.gust(p.at.x / w));
        }
        self.petals.retain(|p| p.at.y < h * 1.02 && p.at.x < w + 8.0 * s && p.age < 14.0);
    }

    pub fn active(&self) -> bool {
        self.season.active() || !self.petals.is_empty()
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
            colours: palette::visual_for(crate::settings::Visual::Spring),
        };
        let mut mesh = Mesh::default();
        view.dawn(&mut mesh);
        view.swallows(&mut mesh);
        view.lawn(&mut mesh);
        view.boughs(&mut mesh);
        view.air(&mut mesh);
        painter.add(mesh);
    }
}

struct View<'a> {
    scene: &'a Spring,
    season: &'a Season,
    place: Place,
    colours: VisualPalette,
}

impl View<'_> {
    /// The sky, clouds in the first light, far mountains and hills.
    fn dawn(&self, mesh: &mut Mesh) {
        let place = &self.place;
        let (w, h, s) = (place.size.x, place.size.y, place.s);
        place.sky(
            mesh,
            &[
                (0.0, rgb(0x0f1a4a)),
                (0.38, rgb(0x263a8c)),
                (0.66, rgb(0x6e54a6)),
                (0.9, rgb(0xd0789c)),
            ],
        );
        let kick = self.season.beat.kick() * self.season.lit;
        ellipse(mesh, place.to(pos2(0.44 * w, 0.8 * h)), vec2(0.42 * w, 0.5 * h), glow(rgb(0xff9ab0), 0.2 + 0.14 * kick));
        let mut rng = Rng::of(31);
        let clouds = ((w / (105.0 * s)) as usize).clamp(1, 24);
        for i in 0..clouds {
            let u = (i as f32 + rng.unit()) / clouds as f32 + 0.004 * self.season.time;
            let at = pos2(w * (u.rem_euclid(1.1) - 0.05), h * rng.between(0.3, 0.62));
            for _ in 0..5 {
                let off = vec2(rng.between(-24.0, 24.0), rng.between(-2.5, 2.5)) * s;
                let r = vec2(rng.between(14.0, 30.0), rng.between(2.0, 4.5)) * s;
                ellipse(mesh, place.to(at + off), r, rgb(0xf0a0cc).gamma_multiply(0.2));
            }
        }
        // Mountains with the last snow, then a hill.
        let far = |x: f32| h * (0.75 - 0.3 * crag(x / (46.0 * s) + 7.0, 12) * (0.35 + 0.65 * noise(x / (150.0 * s) + 2.0, 13)));
        place.land(mesh, far, h * 0.9, |u| {
            let high = ((0.66 * h - far(u * w)) / (0.14 * h)).clamp(0.0, 1.0);
            (rgb(0x6a5fae).lerp_to_gamma(rgb(0xf0c4e0), 0.75 * high), rgb(0x9a6aa6))
        });
        let hill = |x: f32| h * (0.84 - 0.09 * noise(x / (95.0 * s), 14));
        place.land(mesh, hill, h * 0.95, |_| (rgb(0x3f5a94), rgb(0x2c4878)));
        // Orchards on it.
        let trees = ((w / (4.5 * s)) as usize).min(400);
        for _ in 0..trees {
            let x = rng.unit() * w;
            let r = s * rng.between(0.9, 1.9);
            let c = rgb(0x3a5486).lerp_to_gamma(rgb(0xc987b8), rng.between(0.1, 0.6));
            let down = r * 0.3 + 0.05 * h * rng.unit();
            blob(mesh, place.to(pos2(x, hill(x) + down)), vec2(r * 1.2, r), 0.0, c);
        }
    }

    /// The lawn with its tulips, in the light of the blossom.
    fn lawn(&self, mesh: &mut Mesh) {
        let place = &self.place;
        let (w, h, s) = (place.size.x, place.size.y, place.s);
        let edge = |x: f32| h * (LAWN - 0.03 * noise(x / (60.0 * s) + 5.0, 21));
        place.land(mesh, edge, h + 1.0, |u| {
            let light = (0.5 * self.season.level(u) + 0.6 * self.season.gust(u)).min(1.0) * self.season.lit;
            let c = self.colours.at(1.0, u);
            (rgb(0x2f8a74).lerp_to_gamma(c, 0.35 * light), rgb(0x0f3a44).lerp_to_gamma(c, 0.14 * light))
        });
        let mut rng = Rng::of(52);
        let many = ((w / (8.5 * s)) as usize).min(260);
        for i in 0..many {
            let u = (i as f32 + rng.unit()) / many as f32;
            let near = rng.unit();
            let foot = pos2(u * w, h * lerp(LAWN + 0.03, 1.0, near));
            let tall = s * lerp(6.0, 11.0, near) * rng.between(0.85, 1.15);
            let bend = self.season.bend(u) * 1.6;
            let top = foot + vec2(bend * tall, -tall);
            let green = FERN.lerp_to_gamma(GREEN, 0.25 + 0.3 * near);
            for side in [-1.0, 1.0] {
                let way = foot + vec2(side * 0.22 * tall + 0.5 * bend * tall, -0.36 * tall);
                leaf(mesh, place.to(foot.lerp(way, 0.8)), 0.36 * tall, 0.09 * tall, (way - foot).angle(), green, FERN);
            }
            ribbon(mesh, &[place.to(foot), place.to(top)], |_| 0.3 * s, |_, _| green, false);
            let light = (0.35 + 0.3 * near + 0.5 * self.season.note(u) + 0.4 * self.season.gust(u)).min(1.0);
            let c = NIGHT.lerp_to_gamma(self.colours.at(1.0, (u + rng.between(-0.2, 0.2)).clamp(0.0, 1.0)), light);
            let r = 0.26 * tall;
            let at = place.to(top);
            leaf(mesh, at + vec2(-0.35 * r, -0.4 * r), r, 0.5 * r, -1.75, c, c);
            leaf(mesh, at + vec2(0.35 * r, -0.4 * r), r, 0.5 * r, -1.4, c, c.lerp_to_gamma(NIGHT, 0.3));
            leaf(mesh, at + vec2(0.0, -0.35 * r), r, 0.55 * r, -1.57, c.lerp_to_gamma(Color32::WHITE, 0.16), c);
        }
    }

    /// The boughs, their twigs and the blossom.
    fn boughs(&self, mesh: &mut Mesh) {
        const STEPS: usize = 26;
        let place = &self.place;
        let (size, s) = (place.size, place.s);
        let sway = |p: Pos2, share: f32| {
            let bend = self.season.bend(p.x / size.x.max(1.0));
            p + vec2(0.35 * bend, 0.5 * bend.abs()) * (38.0 * s * share)
        };
        for right in [true, false] {
            let line: Vec<Pos2> = (0..=STEPS)
                .map(|i| {
                    let t = i as f32 / STEPS as f32;
                    place.to(sway(bough(right, t, size), t))
                })
                .collect();
            let half = |i: usize| s * lerp(3.1, 0.6, i as f32 / STEPS as f32) * (0.9 + 0.2 * noise(i as f32 * 0.9, 41));
            ribbon(mesh, &line, half, |_, _| WOOD, false);
            // The light on its upper side.
            let top: Vec<Pos2> = line.iter().enumerate().map(|(i, &p)| p - vec2(0.0, 0.5 * half(i))).collect();
            ribbon(mesh, &top, |i| 0.42 * half(i), |_, _| BARK.gamma_multiply(0.6), true);
        }
        let all = twigs(size);
        for twig in &all {
            let (a, b) = (sway(twig.from, 0.6), sway(twig.tip, 1.3));
            let middle = a.lerp(b, 0.5) + vec2(2.0 * s * (twig.seed as f32).sin(), 0.0);
            ribbon(mesh, &[place.to(a), place.to(middle), place.to(b)], |i| s * [0.8, 0.55, 0.3][i], |_, _| WOOD, false);
        }
        for twig in &all {
            self.blossom(mesh, twig, sway(twig.from, 0.6), sway(twig.tip, 1.3));
        }
    }

    /// The flowers of a twig from `a` to `b`: open as its band is loud,
    /// those near the bough first.
    fn blossom(&self, mesh: &mut Mesh, twig: &Twig, a: Pos2, b: Pos2) {
        const FLOWERS: usize = 5;
        let place = &self.place;
        let s = place.s;
        let mut rng = Rng::of(twig.seed);
        let level = self.season.level(twig.u);
        let note = self.season.note(twig.u);
        let c = self.colours.at(1.0, twig.u);
        let pale = self.colours.peak(twig.u);
        let light = self.season.lit * (level + 0.5 * note).min(1.0);
        ellipse(mesh, place.to(a.lerp(b, 0.7)), Vec2::splat(s * (9.0 + 15.0 * light)), glow(c, 0.42 * light));
        for k in 0..2 {
            let at = a.lerp(b, 0.25 + 0.4 * k as f32) + vec2(rng.between(-3.0, 3.0), 0.0) * s;
            let angle = rng.between(0.2, 2.9);
            leaf(mesh, place.to(at + Vec2::angled(angle) * 3.2 * s), 3.0 * s, 1.15 * s, angle, GREEN.lerp_to_gamma(FERN, 0.25), FERN);
        }
        for k in 0..FLOWERS {
            let along = 0.12 + 0.92 * k as f32 / (FLOWERS - 1) as f32;
            let at = a.lerp(b, along) + vec2(rng.between(-4.2, 4.2), rng.between(-3.0, 3.0)) * s;
            let (turn, squash, big) = (rng.unit() * 6.3, rng.between(0.68, 1.0), rng.between(3.9, 5.8));
            let open = smoothstep(1.55 * level - 0.17 * k as f32 + 0.16 + 0.3 * note);
            let at = place.to(at);
            // Asleep it is dusky, awake its own colour, a note's pale.
            let own = NIGHT.lerp_to_gamma(c, 0.5 + 0.5 * (0.3 * self.season.lit + open).min(1.0));
            if open < 0.12 {
                leaf(mesh, at, 2.3 * s, 1.45 * s, 1.57 + 0.5 * turn.sin(), own.lerp_to_gamma(pale, 0.2), own);
                continue;
            }
            let edge = own.lerp_to_gamma(pale, 0.28 + 0.34 * open + 0.3 * note);
            let r = s * big * lerp(0.42, 1.0, open) * (1.0 + 0.12 * note);
            // A shade under it parts it from the one behind.
            ellipse(mesh, at + vec2(0.0, 0.25 * r), Vec2::splat(1.35 * r), rgb(0x3a1238).gamma_multiply(0.42));
            flower(mesh, at, r, turn, squash, CHERRY, [own.lerp_to_gamma(rgb(0xb0205c), 0.42), edge]);
            if r > 2.6 {
                for i in 0..5 {
                    let way = Vec2::angled(turn + 0.6 + 1.257 * i as f32) * 0.4 * r;
                    spot(mesh, at + vec2(way.x, way.y * squash), 0.14 * r, pale);
                }
                disc(mesh, at, 0.1 * r, rgb(0xffe4d0));
            }
        }
    }

    /// The petals in the air, the near ones last.
    fn air(&self, mesh: &mut Mesh) {
        let place = &self.place;
        let h = place.size.y.max(1.0);
        for p in &self.scene.petals {
            let fade = ((1.02 * h - p.at.y) / (0.08 * h)).clamp(0.0, 1.0) * (p.age / 0.15).min(1.0);
            let c = self.colours.at(1.0, p.place).lerp_to_gamma(self.colours.peak(p.place), 0.45);
            let r = p.size * place.s;
            let dark = c.lerp_to_gamma(NIGHT, 0.22);
            leaf(mesh, place.to(p.at), r, 0.72 * r * p.seen(), p.turn, c.gamma_multiply(fade), dark.gamma_multiply(fade));
        }
    }

    /// Two swallows crossing the sky.
    fn swallows(&self, mesh: &mut Mesh) {
        let Some((t, way)) = self.season.guest_way() else { return };
        let (w, h, s) = (self.place.size.x, self.place.size.y, self.place.s);
        for (i, back) in [0.0, 0.055].into_iter().enumerate() {
            let t = t * 1.16 - 0.05 - back;
            let x = if way > 0.0 { t * w } else { (1.0 - t) * w };
            let y = h * (0.6 - 0.1 * (t * 9.0 + 0.8 * i as f32).sin() + 0.05 * i as f32);
            // They beat their wings, then glide.
            let beat = t * GUEST_S * 17.0 + i as f32;
            let beat = if (t * 7.0 + 0.4 * i as f32).fract() < 0.55 { beat } else { 0.35 };
            bird(mesh, self.place.to(pos2(x, y)), 1.5 * s, way, beat, false, rgb(0x161c46));
        }
    }
}

impl Scene for Spring {
    fn needs(&self, _size: Vec2) -> Needs {
        needs()
    }

    fn hear(&mut self, sound: &Sound, size: Vec2) {
        let step = self.season.hear(sound, SPEEDS);
        self.blow(step, size);
    }

    fn paint(&mut self, painter: &Painter, rect: Rect) {
        Spring::paint(self, painter, rect);
    }

    fn active(&self) -> bool {
        Spring::active(self)
    }
}

#[cfg(test)]
mod tests {
    use super::super::season::{BANDS, GROUPS};
    use super::*;

    const SIZE: Vec2 = vec2(760.0, 89.0);

    #[test]
    fn a_gust_carries_petals_off_and_they_come_down() {
        let mut n = Spring::new();
        for _ in 0..20 {
            n.feed(Some(&[0.6; BANDS]), true, 0.02, SIZE);
        }
        let before = n.petals.len();
        n.season.beat.pulse.struck = Some(1.0);
        n.feed(Some(&[0.6; BANDS]), true, 0.02, SIZE);
        assert!(n.petals.len() >= before + 12, "{before} {}", n.petals.len());
        for _ in 0..400 {
            n.feed(Some(&[1.0; BANDS]), true, 0.02, SIZE);
            assert!(n.petals.len() <= PETALS);
        }
        n.season.beat.pulse.struck = None;
        for _ in 0..1000 {
            n.feed(None, true, 0.02, SIZE);
        }
        assert!(n.petals.is_empty() && !n.active());
    }

    #[test]
    fn the_twigs_stand_across_the_whole_display() {
        for size in [vec2(1.0, 1.0), vec2(30.0, 300.0), vec2(164.0, 36.0), SIZE, vec2(1600.0, 160.0)] {
            let all = twigs(size);
            assert!(all.len() >= 3 && all.windows(2).all(|w| w[0].u < w[1].u), "{size:?}");
            for t in &all {
                assert!((t.from.x - t.u * size.x).abs() < 0.03 * size.x + 0.1, "{size:?}");
            }
        }
        assert!(twigs(SIZE).len() >= 2 * GROUPS);
    }
}
