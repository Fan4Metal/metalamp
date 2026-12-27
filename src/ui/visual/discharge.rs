//! A discharge through the logo, one of its effects (`logo`), as its name
//! and its bolt ask for: the lights go down, the bolt draws a charge in
//! out of the air, arcs crawling over it, and goes off. Lightning bursts
//! out of it, the current leaps from letter to letter to the last and out
//! into the air, and each is left white-hot, cooling through azure, violet
//! and rose, sparks falling off it; a few last arcs, and the lights come
//! up. The shapes are the metal ones of `relief`, lit by it all, and throw
//! their shadows in the flash.

use egui::{Color32, Mesh, Painter, Pos2, TextureHandle, Vec2, pos2, vec2};

use super::draw::{Rng, ellipse, glow, jagged, lerp, ribbon, ring, smoothstep, spot};
use super::relief::{Relief, swapped};

/// How long it lasts.
pub const LASTS_S: f64 = 5.0;

// In seconds from its start:
const DOWN: (f32, f32) = (0.16, 1.0);
const CHARGE: f32 = 0.35;
const BURST: f32 = 1.55;
/// The current reaches the first letter and the last.
const RUN: (f32, f32) = (1.60, 2.15);
const UP: (f32, f32) = (2.7, 4.75);
/// The burst's strokes: when, after it, and how strong.
const STROKES: [(f32, f32); 3] = [(0.0, 1.0), (0.13, 0.45), (0.21, 0.75)];
/// An arc keeps its shape this long.
const FLICKER_S: f32 = 0.05;
/// The heat falls by e in this.
const COOL_S: f32 = 0.62;

/// How much of the shapes is seen with the lights down.
const DIM: f32 = 0.22;
/// The picture reaches this far past the logo's ends, in its icon's sides.
pub const PAST: f32 = 3.0;
const SPARKS: usize = 130;
const DRAWN_IN: usize = 60;

const AZURE: [f32; 3] = [0.45, 0.80, 1.0];
const VIOLET: [f32; 3] = [0.62, 0.42, 1.0];
/// What is hot, from the coolest that glows to the hottest.
const HEATS: [(f32, [f32; 3]); 5] = [
    (0.0, [1.0, 0.34, 0.50]),
    (0.16, [1.0, 0.36, 0.62]),
    (0.36, VIOLET),
    (0.64, AZURE),
    (0.90, [1.0, 1.0, 1.0]),
];

pub struct Discharge {
    relief: Relief,
    /// The shapes blurred, near and far: their glow.
    halo: Vec<f32>,
    texture: Option<TextureHandle>,
    seed: f32,
}

/// The colour of what is `heat` hot (0 to 1).
fn hot(heat: f32) -> [f32; 3] {
    let i = HEATS.windows(2).position(|w| heat <= w[1].0).unwrap_or(HEATS.len() - 2);
    let ((a, ca), (b, cb)) = (HEATS[i], HEATS[i + 1]);
    let t = ((heat - a) / (b - a)).clamp(0.0, 1.0);
    std::array::from_fn(|k| lerp(ca[k], cb[k], t))
}

fn colour([r, g, b]: [f32; 3]) -> Color32 {
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    Color32::from_rgb(byte(r), byte(g), byte(b))
}

/// How far the lights are down, `s` seconds in.
fn dark(s: f32) -> f32 {
    smoothstep((s - DOWN.0) / (DOWN.1 - DOWN.0)) * (1.0 - smoothstep((s - UP.0) / (UP.1 - UP.0)))
}

/// How far the lights are down at `t` of the effect (0 to 1).
pub fn down(t: f32) -> f32 {
    dark(t * LASTS_S as f32)
}

/// The bolt's charge: growing, gone with the burst.
fn charge(s: f32) -> f32 {
    if s < BURST { ((s - CHARGE) / (BURST - CHARGE)).clamp(0.0, 1.0).powf(1.6) } else { 0.0 }
}

/// The burst's light.
fn flash(s: f32) -> f32 {
    STROKES
        .iter()
        .filter(|&&(at, _)| s >= BURST + at)
        .map(|&(at, strong)| strong * (-(s - BURST - at) / 0.085).exp())
        .fold(0.0, f32::max)
}

impl Discharge {
    pub fn new(relief: Relief, seed: f32) -> Discharge {
        let side = relief.shapes.side();
        let far = relief.blurred(0.15 * side);
        let halo = relief.blurred(0.045 * side).iter().zip(&far).map(|(n, f)| 0.55 * n + 1.1 * f).collect();
        Discharge { relief, halo, texture: None, seed }
    }

    pub fn relief(&self) -> &Relief {
        &self.relief
    }

    /// The icon's right side and the name's end, in the picture.
    fn way(&self) -> (f32, f32) {
        let from = self.relief.shapes.icon.right() - self.relief.place.left();
        let to = self.relief.shapes.ends().1 - self.relief.place.left();
        (from, to.max(from))
    }

    /// When the current reaches `x`.
    fn reached(&self, x: f32) -> f32 {
        let (from, to) = self.way();
        if x <= from || to - from < 1.0 {
            return BURST;
        }
        lerp(RUN.0, RUN.1, ((x - from) / (to - from)).min(1.3))
    }

    /// How hot the metal at `x` is.
    fn heat(&self, x: f32, s: f32) -> f32 {
        let since = s - self.reached(x);
        if since < 0.0 { 0.0 } else { (since / 0.03).min(1.0) * (-since / COOL_S).exp() }
    }

    /// The bolt's middle, in the picture.
    fn heart(&self) -> Pos2 {
        self.relief.shapes.icon.center() - self.relief.place.min.to_vec2()
    }

    /// The whole shakes as it goes off: from side to side, as the light on
    /// the wall reaches the picture's top and foot.
    fn shake(&self, s: f32) -> Vec2 {
        let since = s - BURST;
        if since < 0.0 {
            return Vec2::ZERO;
        }
        let far = 0.045 * self.relief.shapes.side() * (-since / 0.13).exp();
        if far < 0.1 { Vec2::ZERO } else { vec2((since * 97.0).cos() * far, 0.0) }
    }

    /// The numbers an arc's shape is drawn from: another set each
    /// `FLICKER_S`.
    fn rng(&self, s: f32, kind: u64) -> Rng {
        Rng::of((u64::from(self.seed.to_bits()) << 24) | (((s / FLICKER_S) as u64) << 8) | kind)
    }

    pub fn paint(&mut self, painter: &Painter, t: f32) {
        let s = t * LASTS_S as f32;
        let relief = &self.relief;
        let side = relief.shapes.side();
        let heart = self.heart();
        let room = lerp(1.0, DIM, dark(s));
        let charge = charge(s);
        // Beating faster as it grows.
        let charged = charge * (0.80 + 0.20 * (s * (14.0 + 16.0 * charge)).sin());
        let flash = flash(s);
        let (from, to) = self.way();
        // The current's head, and its light.
        let run = (s - RUN.0) / (RUN.1 - RUN.0);
        let head = pos2(lerp(from, to, run.clamp(0.0, 1.0)), heart.y - 0.1 * side);
        let running = smoothstep((s - BURST) / 0.05) * (1.0 - smoothstep((s - RUN.1) / 0.25));
        // The light on the wall ends before the picture does.
        let wide = relief.place.width();
        let within = |x: f32| smoothstep(x.min(wide - x) / (1.6 * side));
        let image = relief.picture(swapped(t), |i, p| {
            let c = relief.cover[i];
            let heat = self.heat(p.x, s);
            let near = |to: Pos2, reach: f32| 1.0 / (1.0 + (p - to).length_sq() / (reach * side).powi(2));
            let mut added = [0.0f32; 3];
            if c < 1.0 {
                let open = 1.0 - c;
                // What glows lights the air about it.
                let halo = self.halo[i];
                if heat > 0.01 && halo > 0.0 {
                    let colour = hot(heat * 0.8);
                    let light = 0.75 * halo * heat.sqrt() * open;
                    added = colour.map(|v| v * light);
                }
                let bolt = halo * charged * (1.0 - smoothstep((p.x - from) / (0.2 * side)));
                // The wall in the burst's light, the shapes' shadows on it.
                let lit = if flash > 0.01 {
                    0.36 * flash * near(heart, 2.0) * within(p.x) * (1.0 - 0.9 * relief.hidden(p, heart, 0.12))
                } else {
                    0.0
                };
                for k in 0..3 {
                    added[k] += open * (0.8 * bolt * AZURE[k] + lit * lerp(VIOLET[k], 1.0, 0.35));
                }
            }
            if c <= 0.0 {
                return (added, [0.0; 3]);
            }
            let own = relief.colour[i];
            let mut lit = own.map(|v| v * room);
            let mut lamp = |at: Pos2, out: f32, light: f32, tint: [f32; 3]| {
                if light > 0.01 {
                    let f = relief.facing(i, p, at, out * side);
                    for k in 0..3 {
                        lit[k] += light * tint[k] * (own[k] * (0.3 + 0.7 * f.faces + 0.5 * f.sheen) + 1.2 * f.gloss);
                    }
                }
            };
            lamp(heart, 1.0, 1.3 * flash * near(heart, 3.0), [0.92, 0.88, 1.0]);
            lamp(head, 0.45, running * near(head, 0.6), [0.75, 0.86, 1.0]);
            if p.x <= from {
                // Charged, the bolt brightens to white from within.
                for k in 0..3 {
                    lit[k] += charged * (0.55 * own[k] + 0.40 * AZURE[k]);
                }
            }
            if heat > 0.0 {
                // It glows by its own shades, and rounded: the light of what
                // is hot is less at its sides.
                let glows = smoothstep(heat / 0.30);
                let bright = own[0].max(own[1]).max(own[2]);
                let shades = 0.35 * own[0] + 0.45 * own[1] + 0.20 * own[2];
                let round = relief.facing(i, p, p - vec2(0.35, 0.55) * side, 0.7 * side).faces;
                let shade = (0.45 + 0.45 * shades / bright.max(0.01) + 0.45 * round).min(1.2);
                let shade = lerp(shade, 1.0, smoothstep((heat - 0.6) / 0.35));
                let colour = hot(heat);
                for k in 0..3 {
                    lit[k] = lerp(lit[k], colour[k] * shade, glows);
                }
            }
            (added, lit)
        });
        let shift = self.shake(s);
        relief.show(painter, &mut self.texture, image, shift);

        let mut mesh = Mesh::default();
        self.draw_in(&mut mesh, s, charge);
        self.arcs(&mut mesh, s, charge, running);
        self.sparks(&mut mesh, s);
        let since = s - BURST;
        if (0.0..0.45).contains(&since) {
            // The burst: a glare over the bolt and a ring running out.
            let left = 1.0 - since / 0.45;
            ellipse(&mut mesh, heart, vec2(2.4, 1.3) * side, glow(colour(VIOLET), 0.45 * flash));
            ellipse(&mut mesh, heart, vec2(1.0, 0.9) * side, glow(Color32::WHITE, 0.55 * flash));
            let out = side * (0.4 + 3.4 * (1.0 - left.powi(2)));
            ring(&mut mesh, heart, out, 0.05 * side, glow(colour(AZURE), 0.50 * left * left));
            ring(&mut mesh, heart, 0.97 * out, 0.22 * side, glow(colour(VIOLET), 0.20 * left * left));
        }
        mesh.translate(self.relief.place.min.to_vec2() + shift);
        painter.add(mesh);
    }

    /// The charge drawn in out of the air: streaks falling to the bolt.
    fn draw_in(&self, mesh: &mut Mesh, s: f32, charge: f32) {
        if charge <= 0.0 {
            return;
        }
        let side = self.relief.shapes.side();
        let heart = self.heart();
        let mut rng = Rng::of((u64::from(self.seed.to_bits()) << 8) | 1);
        for _ in 0..DRAWN_IN {
            let born = rng.between(CHARGE - 0.1, BURST - 0.25);
            let life = rng.between(0.35, 0.6);
            let angle = rng.between(0.0, std::f32::consts::TAU);
            let far = rng.between(0.9, 2.4) * side;
            let turn = rng.between(0.4, 1.0);
            let cool = rng.unit();
            let age = (s - born) / life;
            if !(0.0..1.0).contains(&age) {
                continue;
            }
            let at = |age: f32| {
                let left = 1.0 - age.clamp(0.0, 1.0).powi(2);
                let way = Vec2::angled(angle + turn * (1.0 - left));
                heart + vec2(way.x, 0.62 * way.y) * (0.22 * side + far * left)
            };
            let line: Vec<Pos2> = (0..5).map(|k| at(age - 0.045 * k as f32)).collect();
            let light = (std::f32::consts::PI * age).sin();
            let tint = colour(std::array::from_fn(|k| lerp(AZURE[k], VIOLET[k], cool)));
            ribbon(mesh, &line, |i| side * 0.016 * (1.0 - 0.2 * i as f32), |i, _| glow(tint, light * (1.0 - 0.24 * i as f32)), true);
            spot(mesh, line[0], side * 0.045, glow(tint, 0.7 * light));
            spot(mesh, line[0], side * 0.014, glow(Color32::WHITE, light));
        }
    }

    fn arcs(&self, mesh: &mut Mesh, s: f32, charge: f32, running: f32) {
        let side = self.relief.shapes.side();
        let heart = self.heart();
        let edges = &self.relief.edges;
        let pick = |rng: &mut Rng, shape: usize| -> Option<Pos2> {
            let points = edges.get(shape)?;
            (!points.is_empty()).then(|| points[rng.next() as usize % points.len()])
        };
        // Crawling over the bolt and feeling about it as it charges.
        if charge > 0.05 {
            let mut rng = self.rng(s, 2);
            for k in 0..5 {
                let (Some(a), Some(b)) = (pick(&mut rng, 0), pick(&mut rng, 0)) else {
                    break;
                };
                if rng.unit() > charge * 1.1 {
                    continue;
                }
                let away = (a - heart).normalized() * side * rng.between(0.25, 0.65) * (0.5 + 0.5 * charge);
                let to = if k % 2 == 0 { b } else { a + away };
                arc(mesh, &jagged(&mut rng, a, to, 4, 0.24, None), side, 0.42, 0.35 + 0.65 * charge);
            }
        }
        // The burst: bolts out of it every way, forked.
        let since = s - BURST;
        for (k, &(at, strong)) in STROKES.iter().enumerate() {
            let age = since - at;
            if !(0.0..0.22).contains(&age) {
                continue;
            }
            let left = (1.0 - age / 0.22).powf(0.7) * strong;
            let mut rng = Rng::of((u64::from(self.seed.to_bits()) << 8) | (16 + k as u64));
            let ways = 7;
            for i in 0..ways {
                let angle = std::f32::consts::TAU * (i as f32 + rng.between(-0.35, 0.35)) / ways as f32;
                let way = vec2(1.25 * angle.cos(), 0.62 * angle.sin());
                let long = side * rng.between(1.2, 2.3) * (0.7 + 0.3 * strong);
                let path = jagged(&mut rng, heart + way * 0.32 * side, heart + way * long, 5, 0.17, None);
                arc(mesh, &path, side, 0.95, left);
                for _ in 0..2 {
                    let from = path[path.len() / 4 + rng.next() as usize % (path.len() / 2)];
                    let fork = Vec2::angled(angle + rng.between(-0.9, 0.9)) * side * rng.between(0.3, 0.8);
                    arc(mesh, &jagged(&mut rng, from, from + fork, 4, 0.2, None), side, 0.5, 0.7 * left);
                }
            }
        }
        // The current: from the bolt through an edge of each letter it has
        // reached, two strands of it.
        if running > 0.0 && edges.len() > 1 {
            for strand in 0..2 {
                let mut rng = self.rng(s, 4 + strand);
                let (first, _) = self.way();
                let mut path = vec![pos2(first - 0.06 * side, heart.y - 0.05 * side)];
                for (shape, corner) in (1..edges.len()).zip(self.relief.corners.iter().skip(1)) {
                    if self.reached(corner.x) > s {
                        break;
                    }
                    let Some(to) = pick(&mut rng, shape) else {
                        continue;
                    };
                    let from = path[path.len() - 1];
                    path.extend(jagged(&mut rng, from, to, 3, 0.26, None).into_iter().skip(1));
                }
                if s < RUN.1 {
                    // Its head, feeling for the next one.
                    let from = path[path.len() - 1];
                    let to = from + vec2(rng.between(0.25, 0.5), rng.between(-0.35, 0.35)) * side;
                    path.extend(jagged(&mut rng, from, to, 3, 0.26, None).into_iter().skip(1));
                }
                arc(mesh, &path, side, if strand == 0 { 0.62 } else { 0.38 }, running);
            }
        }
        // Out of the last letter into the air.
        let out = s - RUN.1;
        if (0.0..0.28).contains(&out) {
            let mut rng = self.rng(s, 6);
            let left = 1.0 - out / 0.28;
            for i in 0..4 {
                let Some(from) = pick(&mut rng, edges.len() - 1) else {
                    break;
                };
                let way = Vec2::angled(-0.75 + 0.5 * i as f32 + rng.between(-0.2, 0.2));
                let to = from + way * side * rng.between(0.6, 1.7);
                arc(mesh, &jagged(&mut rng, from, to, 5, 0.19, None), side, 0.62, left.sqrt());
            }
        }
        // The last of it, here and there between neighbours.
        let after = (s - RUN.1 - 0.15) / 1.5;
        if (0.0..1.0).contains(&after) {
            let mut rng = self.rng(s, 7);
            for _ in 0..3 {
                if rng.unit() > 0.55 * (1.0 - after) {
                    continue;
                }
                let shape = rng.next() as usize % edges.len();
                let next = (shape + rng.next() as usize % 2).min(edges.len() - 1);
                if let (Some(a), Some(b)) = (pick(&mut rng, shape), pick(&mut rng, next)) {
                    arc(mesh, &jagged(&mut rng, a, b, 4, 0.28, None), side, 0.34, 0.9 - 0.5 * after);
                }
            }
        }
    }

    /// Off each shape as the current strikes it: thrown up, falling,
    /// bouncing off the display's foot, cooling as the metal does.
    fn sparks(&self, mesh: &mut Mesh, s: f32) {
        if s < BURST {
            return;
        }
        let side = self.relief.shapes.side();
        let floor = self.relief.place.height() - 0.03 * side;
        let edges = &self.relief.edges;
        let mut rng = Rng::of((u64::from(self.seed.to_bits()) << 8) | 3);
        // Fewer about a small logo, whose sparks are no smaller than a pixel.
        let count = (SPARKS as f32 * (side / 64.0).min(1.0)) as usize;
        for i in 0..count {
            // A good part of them off the bolt.
            let shape = if i % 3 == 0 { 0 } else { rng.next() as usize % edges.len() };
            let points = &edges[shape];
            let (pick, late) = (rng.next() as usize, 0.12 * rng.unit());
            let speed = vec2(rng.between(-1.0, 1.2), rng.between(-1.9, 0.25)) * 1.5 * side;
            let (life, size) = (rng.between(0.5, 1.5), rng.between(0.6, 1.3));
            if points.is_empty() {
                continue;
            }
            let from = points[pick % points.len()];
            let age = s - self.reached(from.x) - late;
            if !(0.0..life).contains(&age) {
                continue;
            }
            let at = |age: f32| {
                let age = age.max(0.0);
                let gone = 0.5 * (1.0 - (-age / 0.5).exp());
                let mut p = from + speed * gone + vec2(0.0, 1.5 * side * age * age);
                if p.y > floor {
                    p.y = floor - 0.30 * (p.y - floor).min(1.2 * side);
                }
                p
            };
            let left = 1.0 - age / life;
            let tint = colour(hot(left));
            let light = left.sqrt();
            let line = [at(age), at(age - 0.018), at(age - 0.036)];
            let r = 0.011 * side * size;
            ribbon(mesh, &line, |i| r * (1.6 - 0.5 * i as f32), |i, _| glow(tint, light * (1.0 - 0.4 * i as f32)), true);
            spot(mesh, line[0], 4.0 * r, glow(tint, 0.35 * light));
            spot(mesh, line[0], 1.3 * r, glow(colour(hot((left + 0.4).min(1.0))), light));
        }
    }
}

/// An electric arc along `path`, `wide` of a full one's width, `light` of
/// it: a violet air about it, an azure glow, a white core.
fn arc(mesh: &mut Mesh, path: &[Pos2], side: f32, wide: f32, light: f32) {
    let n = path.len().max(2) - 1;
    // Narrowing to its end.
    let taper = |i: usize| 1.0 - 0.55 * i as f32 / n as f32;
    let unit = side / 64.0 * wide;
    ribbon(mesh, path, |i| 9.0 * unit * taper(i), |_, _| glow(colour(VIOLET), 0.22 * light), true);
    ribbon(mesh, path, |i| 3.0 * unit * taper(i), |_, _| glow(colour(AZURE), 0.60 * light), true);
    ribbon(mesh, path, |i| 1.1 * unit * taper(i), |_, _| glow(Color32::WHITE, light), true);
}
