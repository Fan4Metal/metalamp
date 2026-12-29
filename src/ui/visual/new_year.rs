//! Winter night (New Year's Eve at first): a snowy glade at night with a village behind it, where
//! the firs are the spectrum. Each small fir shows the level at its place
//! across (the bass on the left): its garland is lit from the foot as high
//! as its band is loud, and a note starting there sets the star on its top
//! alight. The great fir in the middle has the whole spectrum: the bass in
//! the lowest turns of its garland, the treble in the highest. A beat flares
//! its star and sends a wave of light out from it both ways, over the snow,
//! the garlands and the flakes in the air, which it tosses up, and shakes
//! the snow off the boughs. While the tempo is sure the firs sway with it
//! from side to side. The snow falls faster as the music is louder; now and
//! then a strong beat sends a sleigh across the sky. Paused, it all stands;
//! stopped, the lights go out and the snow settles.
//!
//! The snow, the firs and the village have colours of their own; the
//! lights are the palette's (`palette::visual_for`).

use std::f32::consts::{PI, TAU};

use egui::{Color32, Mesh, Painter, Pos2, Rect, Vec2, pos2, vec2};

use super::draw::{Rng, blob, ellipse, glow, lerp, level_at, quad, ribbon, smoothed, smoothstep, spot};
use super::noise::noise;
use super::scene::{Beat, Scene, Sound};
use crate::audio::analysis::{Needs, OnsetLayout};
use crate::palette::{self, VisualPalette};

/// The bands of the levels fed, and the groups of them whose notes light
/// the stars.
pub const BANDS: usize = 36;
pub const GROUPS: usize = 12;
/// The levels rise in about `RISE_S` and fall in about `FALL_S`.
const RISE_S: f32 = 0.05;
const FALL_S: f32 = 0.35;
/// A level under `FROM` lights nothing; over it, raised to `POWER`.
const FROM: f32 = 0.25;
const POWER: f32 = 1.4;
/// The lights come on in `ON_S` as the music starts, go in `OFF_S`.
const ON_S: f32 = 0.3;
const OFF_S: f32 = 0.7;
/// A star lit by a note fades in `STAR_S`.
const STAR_S: f32 = 0.5;
/// A beat's wave of light: half widths a second, its width (a share of the
/// half width), and how high it tosses the flakes (points at `scale` 1).
const WAVE_SPEED: f32 = 1.25;
const WAVE_WIDE: f32 = 0.13;
const TOSS: f32 = 7.0;
/// How far the tops of the firs swing with the beats (a share of their
/// height), in the wind, and how quickly they follow.
const SWING: f32 = 0.05;
const BREEZE: f32 = 0.012;
const FOLLOW_S: f32 = 0.09;

/// The flakes: one to so many square points at `scale` 1, at most `FLAKES`;
/// the first `CRYSTALS` of them are seen as six-armed crystals.
const FLAKE_ROOM: f32 = 210.0;
const FLAKES: usize = 520;
const CRYSTALS: usize = 11;
/// The snow shaken off the boughs: at most so many clumps, for so long.
const POWDERS: usize = 150;
const POWDER_S: f32 = 1.0;

/// The sleigh flies on a beat stronger than `SLEIGH_FROM`, one in
/// `SLEIGH_ONE_IN` of them, `SLEIGH_GAP_S` apart at least, for `SLEIGH_S`;
/// only over a display this tall.
const SLEIGH_FROM: f32 = 0.55;
const SLEIGH_ONE_IN: f32 = 6.0;
const SLEIGH_GAP_S: f32 = 22.0;
const SLEIGH_S: f32 = 7.0;
const SLEIGH_SKY: f32 = 60.0;

/// The far snow's edge, the glade's and the near drift's (shares of the
/// height).
const FAR: f32 = 0.72;
const GLADE: f32 = 0.82;
const DRIFT: f32 = 0.95;
/// The moon: its place and its radius (shares of the width, the height).
const MOON: (f32, f32, f32) = (0.285, 0.25, 0.1);

const fn rgb(c: u32) -> Color32 {
    Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

/// Snow in the moonlight and in the shade, the boughs, the wood.
const SNOW: Color32 = rgb(0xd4e2ff);
const SHADE: Color32 = rgb(0x1a2348);
const BOUGH: Color32 = rgb(0x1f7350);
const DEEP: Color32 = rgb(0x041a18);
const WOOD: Color32 = rgb(0x2a1a1e);
/// A lamp behind a window, a coat and a scarf, a carrot.
const LAMP: Color32 = rgb(0xffb27a);
const RED: Color32 = rgb(0xe8304a);
const CARROT: Color32 = rgb(0xff8a4a);

/// A fir of the glade, in points of a display with its corner at 0.
#[derive(Clone, Copy, Debug)]
struct Fir {
    x: f32,
    foot: f32,
    tall: f32,
    /// How near it stands, 0 to 1: the far ones are dimmer.
    near: f32,
    seed: u32,
    great: bool,
}

impl Fir {
    fn half(&self) -> f32 {
        self.tall * if self.great { 0.36 } else { 0.32 }
    }

    /// `dx` from its trunk and `up` from its foot, its top swung aside by
    /// `lean` of its height.
    fn at(&self, dx: f32, up: f32, lean: f32) -> Pos2 {
        let bent = (up / self.tall).max(0.0).powf(1.6) * lean * self.tall;
        pos2(self.x + dx + bent, self.foot - up)
    }
}

/// The scale of what is drawn: 1 on a full bar's display.
fn scale_of(size: Vec2) -> f32 {
    (size.y / 89.0).min(size.x / 180.0).clamp(0.2, 2.2)
}

/// The firs of a display of `size`, the furthest first, the great one
/// among them: the same ones at every start.
fn grove(size: Vec2) -> Vec<Fir> {
    let (w, h) = (size.x, size.y);
    let s = scale_of(size);
    let mut rng = Rng::of(2027);
    let great = Fir {
        x: 0.5 * w,
        foot: 0.93 * h,
        tall: (0.8 * h).min(0.95 * w),
        near: 1.0,
        seed: 1,
        great: true,
    };
    let clear = great.half() * 0.95;
    let slots = ((w / (41.0 * s)) as usize).clamp(2, 48);
    let mut firs = Vec::with_capacity(slots + 1);
    for i in 0..slots {
        let x = w * (i as f32 + rng.between(0.25, 0.75)) / slots as f32;
        // Near and far in turn, so none hides the next.
        let near = if i % 2 == 0 { rng.between(0.6, 0.95) } else { rng.between(0.0, 0.35) };
        let tall = (89.0 * s).min(h) * lerp(0.4, 0.56, near) * rng.between(0.88, 1.14);
        if (x - great.x).abs() < clear {
            continue;
        }
        let foot = h * lerp(GLADE + 0.01, 0.92, near);
        firs.push(Fir { x, foot, tall, near, seed: 10 + i as u32, great: false });
    }
    firs.push(great);
    firs.sort_by(|a, b| a.foot.total_cmp(&b.foot));
    firs
}

/// The middles of the gaps between the firs at least `room` points wide.
fn clearings(firs: &[Fir], room: f32) -> Vec<f32> {
    let mut stands: Vec<_> = firs.iter().map(|f| (f.x, 0.8 * f.half())).collect();
    stands.sort_by(|a, b| a.0.total_cmp(&b.0));
    stands
        .windows(2)
        .map(|w| (w[0].0 + w[0].1, w[1].0 - w[1].1))
        .filter(|(from, to)| to - from >= room)
        .map(|(from, to)| 0.5 * (from + to))
        .collect()
}

/// A flake in the air: its place (shares of the display), how near it is
/// (0 to 1) and where in its swaying.
struct Flake {
    u: f32,
    v: f32,
    near: f32,
    phase: f32,
}

/// A clump of snow falling off a bough, in points.
struct Powder {
    at: Pos2,
    way: Vec2,
    age: f32,
}

pub struct NewYear {
    levels: Vec<f32>,
    /// The scene's clock, faster as the music is louder.
    time: f32,
    /// How far the lights are on.
    lit: f32,
    /// The beat heard and the tempo (`scene::Beat`), set before each feed.
    pub beat: Beat,
    /// The notes started since the last feed, by group, set before each.
    pub starts: Vec<f32>,
    /// The stars' light, by group.
    stars: Vec<f32>,
    /// The waves of light running out: their distance from the middle (a
    /// share of the half width) and strength.
    waves: Vec<(f32, f32)>,
    lean: f32,
    flakes: Vec<Flake>,
    powder: Vec<Powder>,
    /// The sleigh's age, and whether it flies to the right.
    sleigh: Option<(f32, bool)>,
    since_sleigh: f32,
    rng: Rng,
}

impl Default for NewYear {
    fn default() -> Self {
        Self::new()
    }
}

impl NewYear {
    pub fn new() -> NewYear {
        let mut rng = Rng::default();
        let flakes = (0..FLAKES)
            .map(|i| Flake {
                u: rng.unit(),
                v: rng.unit(),
                // Most are far.
                near: if i < CRYSTALS { rng.between(0.7, 1.0) } else { rng.unit().powi(2) },
                phase: rng.unit() * TAU,
            })
            .collect();
        NewYear {
            levels: vec![0.0; BANDS],
            time: 0.0,
            lit: 0.0,
            beat: Beat::new(),
            starts: Vec::new(),
            stars: vec![0.0; GROUPS],
            waves: Vec::new(),
            lean: 0.0,
            flakes,
            powder: Vec::new(),
            sleigh: None,
            since_sleigh: 0.0,
            rng,
        }
    }

    /// Moves on by `dt` seconds with the levels heard now (`None`:
    /// nothing; `moved` false: paused, it stands) on a display of `size`.
    pub fn feed(&mut self, levels: Option<&[f32]>, moved: bool, dt: f32, size: Vec2) {
        if levels.is_some() && !moved {
            return;
        }
        let sounding = levels.is_some();
        self.beat.follow(sounding, dt);
        let struck = self.beat.struck().filter(|_| sounding);
        let (wanted, speed) = if sounding { (1.0, ON_S) } else { (0.0, OFF_S) };
        self.lit += (wanted - self.lit) * (1.0 - (-dt / speed).exp());
        if !sounding && self.lit < 0.01 {
            self.lit = 0.0;
        }
        for (i, shown) in self.levels.iter_mut().enumerate() {
            let wanted = levels.map_or(0.0, |l| {
                let level = level_at(l, i as f32 / (BANDS - 1) as f32);
                ((level - FROM) / (1.0 - FROM)).clamp(0.0, 1.0).powf(POWER)
            });
            let speed = if wanted > *shown { RISE_S } else { FALL_S };
            *shown += (wanted - *shown) * (1.0 - (-dt / speed).exp());
            if *shown < 0.002 {
                *shown = 0.0;
            }
        }
        let overall = self.overall();
        self.time += dt * self.lit * (0.8 + 0.6 * overall);

        let starts = std::mem::take(&mut self.starts);
        for (g, star) in self.stars.iter_mut().enumerate() {
            *star = (*star - dt / STAR_S).max(0.0);
            if sounding {
                *star = star.max(starts.get(g).copied().unwrap_or(0.0).min(1.0));
            }
        }
        for wave in &mut self.waves {
            wave.0 += WAVE_SPEED * dt;
        }
        self.waves.retain(|w| w.0 < 1.0 + 2.5 * WAVE_WIDE);
        if let Some(strength) = struck {
            self.waves.push((0.0, strength));
            self.shake(strength, size);
        }
        self.swing(overall, dt);
        self.snow(overall, dt, size);
        self.fly(struck, dt);
    }

    fn overall(&self) -> f32 {
        self.levels.iter().sum::<f32>() / BANDS as f32
    }

    /// The firs lean from side to side, furthest on the beats of the bar;
    /// the tempo unsure, the wind alone moves them.
    fn swing(&mut self, overall: f32, dt: f32) {
        let wanted = if self.beat.locked() {
            let r = &self.beat.rhythm;
            let half_turns = (r.count % 2) as f32 + r.phase.clamp(0.0, 1.0);
            SWING * (0.35 + 0.65 * overall) * (PI * half_turns).cos()
        } else {
            BREEZE * (self.time * 0.9).sin()
        };
        self.lean += (wanted * self.lit - self.lean) * (1.0 - (-dt / FOLLOW_S).exp());
    }

    /// The flakes fall and drift, the clumps drop.
    fn snow(&mut self, overall: f32, dt: f32, size: Vec2) {
        let s = scale_of(size);
        let (w, h) = (size.x.max(1.0), size.y.max(1.0));
        let wind = 26.0 * (noise(self.time * 0.17, 5) - 0.35);
        let pace = dt * self.lit * s;
        for f in &mut self.flakes {
            f.v += pace * (8.0 + 22.0 * f.near) * (0.6 + 1.1 * overall) / h;
            f.u = (f.u + pace * wind * (0.4 + 0.6 * f.near) / w).rem_euclid(1.0);
            if f.v > 1.06 {
                f.v = -0.06;
                f.u = self.rng.unit();
            }
        }
        for p in &mut self.powder {
            p.age += dt;
            p.way.y += 46.0 * s * dt;
            p.at += p.way * dt;
        }
        self.powder.retain(|p| p.age < POWDER_S);
    }

    /// A beat shakes snow off some of the boughs.
    fn shake(&mut self, strength: f32, size: Vec2) {
        let firs = grove(size);
        let s = scale_of(size);
        let clumps = (2.0 + 12.0 * strength) as usize;
        for _ in 0..clumps {
            if self.powder.len() >= POWDERS {
                return;
            }
            let fir = &firs[(self.rng.next() % firs.len() as u64) as usize];
            let up = self.rng.between(0.2, 0.85);
            let dx = fir.half() * (1.0 - up) * self.rng.between(-1.0, 1.0);
            let at = fir.at(dx, up * fir.tall, self.lean);
            let way = vec2(self.rng.between(-7.0, 7.0), self.rng.between(-6.0, 4.0)) * s;
            // Not all at once.
            self.powder.push(Powder { at, way, age: self.rng.between(-0.08, 0.1) });
        }
    }

    /// The sleigh flies on, or a beat sends it out.
    fn fly(&mut self, struck: Option<f32>, dt: f32) {
        self.since_sleigh += dt;
        if let Some((age, _)) = &mut self.sleigh {
            *age += dt;
            if *age > SLEIGH_S {
                self.sleigh = None;
            }
        }
        let strong = struck.is_some_and(|s| s > SLEIGH_FROM);
        if strong
            && self.sleigh.is_none()
            && self.since_sleigh > SLEIGH_GAP_S
            && self.rng.unit() * SLEIGH_ONE_IN < 1.0
        {
            self.sleigh = Some((0.0, self.rng.unit() < 0.5));
            self.since_sleigh = 0.0;
        }
    }

    /// Something still moves: keep repainting.
    pub fn active(&self) -> bool {
        self.lit > 0.0
            || self.levels.iter().any(|&l| l > 0.0)
            || !self.waves.is_empty()
            || !self.powder.is_empty()
            || self.sleigh.is_some()
    }

    /// The waves' light at `u` across.
    fn wave_at(&self, u: f32) -> f32 {
        let out = (u - 0.5).abs() * 2.0;
        self.waves
            .iter()
            .map(|&(at, strength)| {
                let d = (out - at) / WAVE_WIDE;
                strength * (-d * d).exp() * (1.0 - 0.45 * at)
            })
            .sum::<f32>()
            .clamp(0.0, 1.0)
    }

    /// The light of the lamps on the snow at `u` across.
    fn snow_light(&self, u: f32) -> f32 {
        let level = level_at(&self.levels, u.clamp(0.0, 1.0));
        (0.6 * level + 1.1 * self.wave_at(u)).min(1.0)
    }

    pub fn paint(&self, painter: &Painter, rect: Rect) {
        if rect.width() < 4.0 || rect.height() < 4.0 {
            return;
        }
        let painter = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
        let view = View {
            scene: self,
            rect,
            size: rect.size(),
            s: scale_of(rect.size()),
            colours: palette::visual_for(crate::settings::Visual::NewYear),
        };
        let mut mesh = Mesh::default();
        view.sky(&mut mesh);
        view.sleigh(&mut mesh);
        let firs = grove(view.size);
        view.village(&mut mesh, &firs);
        view.pools(&mut mesh, &firs);
        for fir in &firs {
            if fir.great {
                view.snowman(&mut mesh, fir);
            }
            view.fir(&mut mesh, fir);
            if fir.great {
                view.gifts(&mut mesh, fir);
            }
        }
        view.drift(&mut mesh);
        view.air(&mut mesh);
        painter.add(mesh);
    }
}

/// The scene as it is painted; the painting is in points of a display with
/// its corner at 0, put in its place by `to`.
struct View<'a> {
    scene: &'a NewYear,
    rect: Rect,
    size: Vec2,
    s: f32,
    colours: VisualPalette,
}

impl View<'_> {
    fn to(&self, p: Pos2) -> Pos2 {
        self.rect.min + p.to_vec2()
    }

    /// The lights' colour at `u` across, lit.
    fn light(&self, u: f32) -> Color32 {
        self.colours.at(1.0, u.clamp(0.0, 1.0))
    }

    fn moon(&self) -> (Pos2, f32) {
        let (u, v, r) = MOON;
        (pos2(u * self.size.x, v * self.size.y), (r * self.size.y).min(0.08 * self.size.x))
    }

    /// The night, the stars and the moon.
    fn sky(&self, mesh: &mut Mesh) {
        let (w, h) = (self.size.x, self.size.y);
        // Deep blue overhead, violet towards the snow.
        let rows = [
            (0.0, glow(rgb(0x16246e), 0.26)),
            (0.45, glow(rgb(0x2c2f8c), 0.34)),
            (FAR + 0.06, glow(rgb(0x6a4cae), 0.42)),
        ];
        for pair in rows.windows(2) {
            let ((a, top), (b, bottom)) = (pair[0], pair[1]);
            let at = |x: f32, v: f32| self.to(pos2(x, v * h));
            quad(mesh, [at(0.0, a), at(w, a), at(w, b), at(0.0, b)], [top, top, bottom, bottom]);
        }
        let mut rng = Rng::of(77);
        let stars = ((w * h / 520.0) as usize).min(300);
        for k in 0..stars {
            let (x, y) = (rng.unit() * w, rng.unit().powf(1.3) * 0.68 * h);
            let size = rng.unit().powi(3);
            let twinkle = 0.6 + 0.4 * (self.scene.time * rng.between(1.0, 3.0) + k as f32).sin();
            let c = glow(SNOW, (0.2 + 0.7 * size) * twinkle);
            spot(mesh, self.to(pos2(x, y)), 0.8 + 0.7 * size, c);
        }
        let (at, r) = self.moon();
        let at = self.to(at);
        let kick = self.scene.beat.kick() * self.scene.lit;
        ellipse(mesh, at, Vec2::splat(6.5 * r), glow(rgb(0x8fa4ff), 0.16 + 0.07 * kick));
        ellipse(mesh, at, Vec2::splat(2.4 * r), glow(SNOW, 0.26));
        blob(mesh, at, Vec2::splat(r), 0.0, rgb(0xeaf0ff));
        // Its seas.
        for (x, y, size) in [(-0.3, -0.25, 0.34), (0.25, 0.2, 0.42), (-0.2, 0.42, 0.24), (0.38, -0.38, 0.2)] {
            let c = rgb(0xa9b6e0).gamma_multiply(0.55);
            ellipse(mesh, at + vec2(x, y) * r, Vec2::splat(size * r), c);
        }
    }

    /// The far hills with their woods and the village before them, and the
    /// glade.
    fn village(&self, mesh: &mut Mesh, firs: &[Fir]) {
        let (w, h, s) = (self.size.x, self.size.y, self.s);
        let hill = |x: f32| h * (FAR - 0.09 * noise(x / (95.0 * s), 61) - 0.02 * noise(x / (23.0 * s), 62));
        // The woods on the hills: many small dark firs, their snow pale.
        let mut rng = Rng::of(5);
        let mut x = 0.0;
        while x < w {
            let tall = s * rng.between(6.0, 14.0);
            let foot = pos2(x, hill(x) + 2.0 * s);
            let c = SHADE.lerp_to_gamma(rgb(0x3a4688), rng.unit() * 0.7);
            let tip = c.lerp_to_gamma(SNOW, 0.28);
            for (from, to, half) in [(0.0, 0.62, 0.24), (0.36, 1.0, 0.16)] {
                let at = |dx: f32, up: f32| self.to(foot + vec2(dx * tall, -up * tall));
                quad(mesh, [at(0.0, to), at(half, from), at(0.0, from + 0.07), at(-half, from)], [tip, c, c, c]);
            }
            x += s * rng.between(3.0, 9.0);
        }
        self.slope(mesh, hill, h * (GLADE + 0.05), rgb(0x36468f), rgb(0x1a2150), 0.2);
        // The houses, seen between the firs.
        if h >= 50.0 {
            let mut rng = Rng::of(19);
            for x in clearings(firs, 24.0 * s) {
                self.house(mesh, pos2(x, hill(x) + 0.075 * h), s * rng.between(0.85, 1.15), x / w, &mut rng);
            }
        }
        let glade = |x: f32| h * (GLADE - 0.045 * noise(x / (70.0 * s) + 3.0, 63));
        self.slope(mesh, glade, h + 1.0, rgb(0x6a7dcc), rgb(0x222c60), 0.5);
    }

    /// Snow from its edge (`top`) down to `bottom`, in the light of the
    /// lamps by `share`.
    fn slope(&self, mesh: &mut Mesh, top: impl Fn(f32) -> f32, bottom: f32, crest: Color32, foot: Color32, share: f32) {
        let w = self.size.x;
        let columns = (w / 4.0).ceil().clamp(4.0, 500.0) as u32;
        let base = mesh.vertices.len() as u32;
        for i in 0..=columns {
            let u = i as f32 / columns as f32;
            let (x, y) = (u * w, top(u * w));
            let lamp = share * self.scene.snow_light(u);
            let c = crest.lerp_to_gamma(self.light(u), lamp);
            let low = foot.lerp_to_gamma(self.light(u), 0.45 * lamp);
            mesh.colored_vertex(self.to(pos2(x, y - 0.7)), Color32::TRANSPARENT);
            mesh.colored_vertex(self.to(pos2(x, y)), c);
            mesh.colored_vertex(self.to(pos2(x, y + 0.3 * (bottom - y))), c.lerp_to_gamma(low, 0.7));
            mesh.colored_vertex(self.to(pos2(x, bottom)), low);
            if i > 0 {
                strip(mesh, base + 4 * i, 4);
            }
        }
    }

    /// A house of the village at `foot`, its windows lit by the band at
    /// `u`, smoke over its chimney.
    fn house(&self, mesh: &mut Mesh, foot: Pos2, s: f32, u: f32, rng: &mut Rng) {
        let (half, wall, roof) = (7.5 * s * rng.between(0.8, 1.2), 6.0 * s, 6.5 * s);
        let at = |dx: f32, up: f32| self.to(foot + vec2(dx, -up));
        let level = level_at(&self.scene.levels, u);
        let lamp = (0.3 + 0.35 * self.scene.lit + 0.5 * level).min(1.0);
        let c = rgb(0x231c3e);
        // The smoke, drifting off.
        let pipe = half * 0.45;
        for i in 0..7 {
            let up = (i as f32 + (self.scene.time * 0.5 + u * 9.0).fract()) / 7.0;
            let drift = 9.0 * s * up * up + 1.6 * s * (up * 5.0 + self.scene.time * 0.4 + u * 20.0).sin();
            let light = 0.2 * (1.0 - up) * (up * 6.0).min(1.0);
            ellipse(mesh, at(pipe + drift, wall + roof + 13.0 * s * up), Vec2::splat(s * (1.4 + 3.2 * up)), glow(rgb(0xb4bcec), light));
        }
        quad(mesh, [at(pipe - 1.0 * s, wall + roof), at(pipe + 1.0 * s, wall + roof), at(pipe + 1.0 * s, wall), at(pipe - 1.0 * s, wall)], [c; 4]);
        quad(mesh, [at(-half, wall), at(half, wall), at(half, -1.0), at(-half, -1.0)], [c; 4]);
        // The roof under its snow, hanging over the walls.
        let (snow, shade) = (rgb(0xa9baf4), rgb(0x5a6cb8));
        let over = half + 1.8 * s;
        quad(mesh, [at(-half * 0.5, wall + roof), at(half * 0.5, wall + roof), at(over, wall - 0.4 * s), at(-over, wall - 0.4 * s)], [snow, snow, shade, shade]);
        for k in [-0.5, 0.5] {
            let (x, r) = (k * half, 1.25 * s);
            ellipse(mesh, at(x, 0.5 * wall), vec2(6.0, 5.0) * s, glow(LAMP, 0.42 * lamp));
            let glass = c.lerp_to_gamma(LAMP, lamp);
            quad(mesh, [at(x - r, 0.5 * wall + 1.4 * r), at(x + r, 0.5 * wall + 1.4 * r), at(x + r, 0.5 * wall - r), at(x - r, 0.5 * wall - r)], [glass; 4]);
        }
        // Their light on the snow.
        ellipse(mesh, at(0.0, -2.2 * s), vec2(1.3 * half, 2.6 * s), glow(LAMP, 0.3 * lamp));
    }

    /// The colour of a fir's bulb `k`: about its place across, so the glade
    /// is not a rainbow from side to side; the great one has them all.
    fn bulb_place(&self, fir: &Fir, k: u32) -> f32 {
        let step = (k as f32 * 0.382 + fir.seed as f32 * 0.17).fract();
        if fir.great {
            step
        } else {
            let u = fir.x / self.size.x;
            (u + 0.7 * (step - 0.5)).clamp(0.0, 1.0)
        }
    }

    /// The level a fir shows, and how high its garland is lit.
    fn level(&self, fir: &Fir) -> f32 {
        if fir.great {
            self.scene.overall()
        } else {
            level_at(&self.scene.levels, fir.x / self.size.x)
        }
    }

    /// The light of the garlands on the snow under the firs, and the firs'
    /// shadows in it.
    fn pools(&self, mesh: &mut Mesh, firs: &[Fir]) {
        for fir in firs {
            let level = self.level(fir);
            let wave = self.scene.wave_at(fir.x / self.size.x);
            let place = if fir.great { 0.12 } else { fir.x / self.size.x };
            let light = (0.12 * self.scene.lit + 0.5 * level + 0.3 * wave).min(0.8);
            let half = fir.half();
            let at = self.to(pos2(fir.x, fir.foot + 0.02 * fir.tall));
            ellipse(mesh, at, vec2(2.3 * half, 0.42 * half), glow(self.light(place), 0.6 * light));
            ellipse(mesh, at, vec2(1.05 * half, 0.2 * half), SHADE.gamma_multiply(0.75));
        }
    }

    /// A fir: its boughs in tiers from the lowest up, each with snow at its
    /// tips and a turn of the garland, and the star on its top.
    fn fir(&self, mesh: &mut Mesh, fir: &Fir) {
        let scene = self.scene;
        let (tall, half, lean) = (fir.tall, fir.half(), scene.lean * if fir.great { 0.6 } else { 1.0 });
        let at = |dx: f32, up: f32| self.to(fir.at(dx, up, lean));
        let u = fir.x / self.size.x;
        let (level, wave) = (self.level(fir), scene.wave_at(u));
        // The far ones sink into the night.
        let dim = lerp(0.55, 1.0, fir.near);
        let night = |c: Color32| rgb(0x222c66).lerp_to_gamma(c, dim);
        let trunk = tall * 0.022;
        quad(mesh, [at(-trunk, 0.16 * tall), at(trunk, 0.16 * tall), at(1.3 * trunk, -0.01 * tall), at(-1.3 * trunk, -0.01 * tall)], [WOOD; 4]);
        let tiers = (tall / (8.6 * self.s.max(0.5))).clamp(4.0, 9.0) as u32;
        let step = 0.92 / tiers as f32;
        let mut bulbs = 0;
        for i in 0..tiers {
            let from = 0.07 + step * i as f32;
            let top = if i + 1 == tiers { 1.0 } else { from + 1.85 * step };
            let wide = half * (1.0 - 0.93 * from).powf(0.92);
            // The lower edge hangs lower in the middle, its ends turned up,
            // toothed by the boughs' tips.
            let teeth = (wide / (1.9 * self.s.max(0.5))).clamp(3.0, 14.0) as u32 * 2;
            let edge = |x: f32| from - 0.32 * step * (1.0 - x * x);
            let base = mesh.vertices.len() as u32;
            for j in 0..=teeth {
                let x = 2.0 * j as f32 / teeth as f32 - 1.0;
                let grain = noise(j as f32 * 1.7 + 9.0 * i as f32, fir.seed);
                let tip = j % 2 == 0;
                let low = edge(x) + if tip { -0.1 * step } else { step * lerp(0.1, 0.26, grain) };
                // The moon lights them from the left.
                let moon = 0.62 - 0.38 * x;
                let bough = DEEP.lerp_to_gamma(BOUGH, moon * (0.6 + 0.4 * grain));
                let snowy = if tip { 0.5 } else { 0.1 } * (0.35 + 0.65 * moon) * (0.5 + 0.7 * grain);
                let rim = bough.lerp_to_gamma(SNOW, snowy.min(0.85));
                let c = |c: Color32| night(c);
                mesh.colored_vertex(at(x * wide * 0.1, top * tall), c(DEEP.lerp_to_gamma(BOUGH, 0.3 * moon)));
                mesh.colored_vertex(at(x * wide * 0.6, lerp(low, top, 0.42) * tall), c(DEEP.lerp_to_gamma(bough, 0.7)));
                mesh.colored_vertex(at(x * wide * 0.9, lerp(low, top, 0.1) * tall), c(rim));
                mesh.colored_vertex(at(x * wide, low * tall), c(DEEP.lerp_to_gamma(rim, 0.55)));
                mesh.colored_vertex(at(x * wide * 1.02, low * tall - 0.8), Color32::TRANSPARENT);
                if j > 0 {
                    strip(mesh, base + 5 * j, 5);
                }
            }
            // The garland's turn, slanting across it.
            let many = ((1.7 * wide / (5.4 * self.s.max(0.45))) as u32).max(1);
            for k in 0..many {
                let x = if many == 1 { 0.0 } else { 0.86 * (2.0 * k as f32 / (many - 1) as f32 - 1.0) };
                let up = lerp(edge(x), top, 0.2) + 0.2 * step * x;
                let on = if fir.great {
                    // Its turn's band: the bass lowest.
                    level_at(&scene.levels, up).powf(0.7)
                } else {
                    // Lit as high as the band is loud.
                    smoothstep((1.12 * level - up) / 0.16 + 0.5) * (0.55 + 0.45 * level)
                };
                let twinkle = 0.75 + 0.25 * (scene.time * 5.0 + 2.4 * bulbs as f32).sin();
                let light = ((0.13 + 0.95 * on) * twinkle + 0.75 * wave).min(1.0) * scene.lit;
                // The great one's many lamps together would burn out white.
                let halo = if fir.great { 0.42 } else { 0.7 };
                self.bulb(mesh, at(x * wide * 0.93, up * tall), self.bulb_place(fir, bulbs), light, dim, halo);
                bulbs += 1;
            }
        }
        // The light of its garland in its boughs.
        let glowing = 0.13 * (level + 0.6 * wave) * scene.lit;
        let place = if fir.great { 0.1 } else { u };
        ellipse(mesh, at(0.0, 0.36 * tall), vec2(1.5 * half, 0.6 * tall), glow(self.light(place), glowing));
        if fir.great {
            self.baubles(mesh, fir, lean);
            self.great_star(mesh, at(0.0, tall));
        } else {
            let group = ((u * GROUPS as f32) as usize).min(GROUPS - 1);
            self.star(mesh, at(0.0, tall), scene.stars[group].max(0.6 * wave) * scene.lit, u, dim);
        }
    }

    /// A lamp of a garland, `halo` the light about it.
    fn bulb(&self, mesh: &mut Mesh, at: Pos2, place: f32, light: f32, dim: f32, halo: f32) {
        let s = self.s.max(0.45);
        let c = self.colours.at(1.0, place);
        if light > 0.3 {
            spot(mesh, at, s * (3.6 + 3.6 * light), glow(c, halo * light * dim));
        }
        let glass = rgb(0x1a2030).lerp_to_gamma(c, (0.35 + 0.8 * light).min(1.0));
        let core = glass.lerp_to_gamma(self.colours.peak(place), (light - 0.45).clamp(0.0, 0.5));
        disc(mesh, at, s * (0.55 + 0.5 * light), core.gamma_multiply(dim));
    }

    /// Glass balls on the great fir.
    fn baubles(&self, mesh: &mut Mesh, fir: &Fir, lean: f32) {
        let r = 0.026 * fir.tall;
        for (i, (x, up)) in [
            (-0.62, 0.16), (0.3, 0.13), (0.7, 0.24), (-0.18, 0.27), (-0.6, 0.38), (0.25, 0.4),
            (0.62, 0.5), (-0.28, 0.54), (0.1, 0.66), (-0.4, 0.71), (0.35, 0.78),
        ]
        .into_iter()
        .enumerate()
        {
            let dx = x * fir.half() * (1.0 - up) * 0.9;
            let swing = 0.4 * r * (self.scene.time * 2.2 + 1.9 * i as f32).sin();
            let at = self.to(fir.at(dx + swing, up * fir.tall, lean));
            let c = if i % 2 == 0 { RED } else { rgb(0xb9c8f4) };
            let lamp = level_at(&self.scene.levels, up);
            blob(mesh, at, Vec2::splat(r), 0.0, c.lerp_to_gamma(DEEP, 0.38 - 0.3 * lamp));
            ellipse(mesh, at + vec2(0.3, 0.35) * r, Vec2::splat(0.8 * r), DEEP.gamma_multiply(0.5));
            spot(mesh, at - vec2(0.32, 0.36) * r, 0.62 * r, glow(Color32::WHITE, 0.6 + 0.4 * lamp));
        }
    }

    /// The great fir's star, flaring on the beats.
    fn great_star(&self, mesh: &mut Mesh, top: Pos2) {
        let kick = self.scene.beat.kick().max(0.4 * self.scene.beat.swell()) * self.scene.lit;
        let light = 0.45 + 0.55 * self.scene.lit;
        let r = 5.2 * self.s * (1.0 + 0.16 * kick);
        let at = top - vec2(0.0, 0.35 * r);
        let (warm, pale) = (self.light(0.0), self.colours.peak(0.0));
        // Two, one in the other: a single one's edge showed as a disc's.
        for (wide, share) in [(1.0, 0.5), (0.5, 0.9)] {
            let wide = wide * r * (4.6 + 3.0 * kick);
            ellipse(mesh, at, Vec2::splat(wide), glow(warm, share * (0.24 + 0.32 * kick) * light));
        }
        // Rays, turning slowly.
        let turn = 0.12 * (self.scene.time * 0.7).sin();
        for i in 0..8 {
            let long = r * if i % 2 == 0 { 2.6 + 4.2 * kick } else { 1.7 + 1.9 * kick };
            let way = Vec2::angled(TAU * i as f32 / 8.0 + turn);
            let c = glow(pale, (0.35 + 0.6 * kick) * light);
            ribbon(mesh, &[at, at + way * long], |j| if j == 0 { 0.24 * r } else { 0.05 }, |j, _| if j == 0 { c } else { Color32::TRANSPARENT }, true);
        }
        let base = mesh.vertices.len() as u32;
        let body = warm.lerp_to_gamma(pale, 0.55 + 0.45 * kick);
        mesh.colored_vertex(at, pale);
        for i in 0..10 {
            let out = if i % 2 == 0 { r } else { 0.42 * r };
            let c = if i % 2 == 0 { body } else { body.lerp_to_gamma(warm, 0.5) };
            mesh.colored_vertex(at + Vec2::angled(TAU * i as f32 / 10.0 - PI / 2.0) * out, c);
            mesh.add_triangle(base, base + 1 + i, base + 1 + (i + 1) % 10);
        }
    }

    /// The star on a small fir, lit by a note.
    fn star(&self, mesh: &mut Mesh, top: Pos2, light: f32, u: f32, dim: f32) {
        let s = self.s.max(0.45);
        let (c, pale) = (self.light(u), self.colours.peak(u));
        spot(mesh, top, 1.7 * s, SNOW.lerp_to_gamma(pale, light).gamma_multiply((0.4 + 0.6 * light) * dim));
        if light < 0.03 {
            return;
        }
        ellipse(mesh, top, Vec2::splat(s * (4.0 + 9.0 * light)), glow(c, 0.6 * light * dim));
        for i in 0..4 {
            let long = s * if i % 2 == 0 { 3.0 + 7.0 * light } else { 3.0 + 10.0 * light };
            let way = Vec2::angled(TAU * i as f32 / 4.0);
            let ray = glow(pale, light * dim);
            ribbon(mesh, &[top, top + way * long], |j| if j == 0 { 1.1 * s } else { 0.05 }, |j, _| if j == 0 { ray } else { Color32::TRANSPARENT }, true);
        }
    }

    /// The snowman left of the great fir, hopping a little on the beats.
    fn snowman(&self, mesh: &mut Mesh, fir: &Fir) {
        if self.size.y < 50.0 || self.size.x < 5.0 * fir.half() {
            return;
        }
        let r = 0.075 * fir.tall;
        let scene = self.scene;
        let hop = 0.5 * r * scene.beat.kick() * scene.lit;
        let foot = pos2(fir.x - 1.5 * fir.half(), fir.foot + 0.3 * r);
        let u = foot.x / self.size.x;
        let tilt = 2.2 * scene.lean;
        // `up` radii over the snow, `dx` to the right.
        let at = |dx: f32, up: f32| self.to(foot + vec2((dx + tilt * up) * r, -up * r - hop));
        ellipse(mesh, self.to(foot), vec2(1.9, 0.5) * r, SHADE.gamma_multiply(0.7));
        let lamp = 0.25 * scene.snow_light(u);
        let white = rgb(0xdfe8ff).lerp_to_gamma(self.light(0.1), lamp);
        let shade = rgb(0x5262a8).lerp_to_gamma(self.light(0.1), lamp);
        for (up, size) in [(0.85, 1.0), (2.2, 0.74), (3.3, 0.55)] {
            blob(mesh, at(0.0, up), vec2(size, size * 0.96) * r, 0.0, shade);
            blob(mesh, at(-0.1 * size, up + 0.1 * size), Vec2::splat(0.84 * size * r), 0.0, shade.lerp_to_gamma(white, 0.55));
            ellipse(mesh, at(-0.22 * size, up + 0.24 * size), Vec2::splat(0.85 * size * r), white);
        }
        let line = |mesh: &mut Mesh, a: Pos2, b: Pos2, half: f32, c: Color32| {
            ribbon(mesh, &[a, b], |_| half * r, |_, _| c, false);
        };
        // Arms of twigs, thrown up on the kick.
        let up = 2.7 + 0.9 * scene.beat.kick() * scene.lit;
        line(mesh, at(-0.6, 2.3), at(-1.7, up), 0.05, WOOD);
        line(mesh, at(0.6, 2.3), at(1.7, up), 0.05, WOOD);
        line(mesh, at(-0.5, 2.82), at(0.5, 2.82), 0.15, RED);
        line(mesh, at(0.3, 2.8), at(0.5, 1.9), 0.13, RED);
        for (x, y) in [(-0.2, 3.45), (0.2, 3.45), (0.0, 2.35), (0.0, 1.95)] {
            spot(mesh, at(x, y), 0.13 * r, DEEP);
        }
        ribbon(mesh, &[at(0.0, 3.3), at(0.62, 3.2)], |j| r * if j == 0 { 0.12 } else { 0.02 }, |_, _| CARROT, false);
        let hat = rgb(0x251c4a);
        line(mesh, at(-0.62, 3.76), at(0.62, 3.76), 0.07, hat);
        quad(mesh, [at(-0.36, 4.5), at(0.36, 4.5), at(0.4, 3.76), at(-0.4, 3.76)], [hat; 4]);
        line(mesh, at(-0.38, 3.92), at(0.38, 3.92), 0.08, RED);
    }

    /// Presents under the great fir.
    fn gifts(&self, mesh: &mut Mesh, fir: &Fir) {
        let r = 0.07 * fir.tall;
        for (dx, wide, tall, place, tie) in [
            (-0.5, 1.0, 0.9, 0.55, 0.0), (0.62, 1.15, 0.75, 0.0, 0.75),
            (0.24, 0.8, 1.15, 0.8, 0.1), (-0.14, 0.7, 0.65, 0.2, 0.7),
        ] {
            let foot = pos2(fir.x + dx * fir.half(), fir.foot + 0.45 * r);
            let at = |x: f32, up: f32| self.to(foot + vec2(x, -up) * r);
            let lamp = 0.25 * self.scene.lit + 0.35 * self.level(fir) + 0.3 * self.scene.beat.kick() * self.scene.lit;
            let paint = |place: f32| rgb(0x1c1a40).lerp_to_gamma(self.light(place), (0.45 + lamp).min(1.0));
            let (paper, bow) = (paint(place), paint(tie).lerp_to_gamma(SNOW, 0.35));
            let dark = paper.lerp_to_gamma(DEEP, 0.45);
            quad(mesh, [at(-wide, 2.0 * tall), at(wide, 2.0 * tall), at(wide, 0.0), at(-wide, 0.0)], [paper, paper, dark, dark]);
            quad(mesh, [at(-0.16, 2.0 * tall), at(0.16, 2.0 * tall), at(0.16, 0.0), at(-0.16, 0.0)], [bow; 4]);
            for way in [-1.0, 1.0] {
                let loop_at = at(0.28 * way, 2.0 * tall + 0.18);
                blob(mesh, loop_at, vec2(0.34, 0.17) * r, -0.5 * way, bow);
            }
        }
    }

    /// The near drift along the bottom, glittering.
    fn drift(&self, mesh: &mut Mesh) {
        let (w, h, s) = (self.size.x, self.size.y, self.s);
        let edge = |x: f32| h * (DRIFT - 0.05 * noise(x / (120.0 * s) + 7.0, 64)) + 0.01 * h;
        self.slope(mesh, edge, h + 1.0, rgb(0x9db1f4), rgb(0x3a4a94), 0.6);
        let mut rng = Rng::of(41);
        for k in 0..((w / (4.0 * s)) as usize).min(500) {
            let u = rng.unit();
            let y = lerp(h * GLADE, h, rng.unit().sqrt());
            let on = (self.scene.time * rng.between(0.8, 2.6) + k as f32 * 1.7).sin().max(0.0).powi(6);
            let light = on * (0.35 + 0.65 * self.scene.snow_light(u));
            if light > 0.04 {
                let c = self.colours.peak((u + 0.3 * rng.unit()).min(1.0));
                spot(mesh, self.to(pos2(u * w, y)), 1.2 * s.max(0.5), glow(c, light));
            }
        }
    }

    /// The snow off the boughs and the snow falling, tossed up by the
    /// waves.
    fn air(&self, mesh: &mut Mesh) {
        let (w, h, s) = (self.size.x, self.size.y, self.s);
        for p in &self.scene.powder {
            let light = (1.0 - p.age / POWDER_S) * ((p.age + 0.1) * 12.0).clamp(0.0, 1.0);
            let spread = s * (1.0 + 2.6 * p.age.max(0.0));
            spot(mesh, self.to(p.at), spread, SNOW.gamma_multiply((0.75 * light).clamp(0.0, 1.0)));
        }
        let many = ((w * h / (FLAKE_ROOM * s * s)) as usize).clamp(6, FLAKES);
        // Few crystals over a small display.
        let crystals = ((w / (66.0 * s)) as usize).min(CRYSTALS);
        for (i, f) in self.scene.flakes.iter().enumerate().take(many) {
            let wave = self.scene.wave_at(f.u);
            let out = if f.u < 0.5 { -1.0 } else { 1.0 };
            let sway = (self.scene.time * (0.9 + 0.5 * f.near) + f.phase).sin() * (1.0 + 3.0 * f.near);
            let toss = TOSS * wave * (0.4 + 0.6 * f.near);
            let at = pos2(f.u * w + (sway + 0.5 * out * toss) * s, f.v * h - toss * s);
            let c = SNOW.lerp_to_gamma(self.light(f.u), 0.55 * wave);
            if i < crystals {
                let turn = f.phase + self.scene.time * if i % 2 == 0 { 0.5 } else { -0.4 };
                self.crystal(mesh, self.to(at), s * (3.4 + 3.2 * (f.near - 0.7) / 0.3), turn, glow(c, 0.5 + 0.5 * wave));
            } else {
                let r = s.max(0.6) * (0.75 + 1.25 * f.near) * (1.0 + 0.4 * wave);
                spot(mesh, self.to(at), r, c.gamma_multiply((0.36 + 0.5 * f.near + 0.4 * wave).min(1.0)));
            }
        }
    }

    /// A snow crystal: six arms, each with two pairs of twigs.
    fn crystal(&self, mesh: &mut Mesh, at: Pos2, r: f32, turn: f32, c: Color32) {
        let half = 0.55 * self.s.max(0.6);
        for arm in 0..6 {
            let angle = turn + TAU * arm as f32 / 6.0;
            let way = Vec2::angled(angle);
            ribbon(mesh, &[at, at + way * r], |_| half, |_, _| c, true);
            for (from, long) in [(0.45, 0.36), (0.72, 0.24)] {
                let knot = at + way * (from * r);
                let ends = [-1.0, 1.0].map(|side| knot + Vec2::angled(angle + side * PI / 3.0) * (long * r));
                ribbon(mesh, &[ends[0], knot, ends[1]], |_| 0.8 * half, |_, _| c, true);
            }
        }
    }

    /// Where the sleigh is at `age` (it leaves the display at `SLEIGH_S`).
    fn sleigh_at(&self, age: f32, right: bool) -> Pos2 {
        let t = age / SLEIGH_S;
        let u = if right { t } else { 1.0 - t };
        let past = 60.0 * self.s;
        let y = 0.3 - 0.14 * (PI * t).sin() + 0.03 * (TAU * 2.0 * t).sin();
        pos2(lerp(-past, self.size.x + past, u), y * self.size.y)
    }

    /// The sleigh, its three deer before it and the glitter behind.
    fn sleigh(&self, mesh: &mut Mesh) {
        let Some((age, right)) = self.scene.sleigh else { return };
        if self.size.y < SLEIGH_SKY {
            return;
        }
        let s = 1.15 * self.s;
        let way = if right { 1.0 } else { -1.0 };
        const TRAIL: usize = 70;
        let mut rng = Rng::of(3);
        for i in 0..TRAIL {
            let back = (i as f32 + rng.unit()) / TRAIL as f32;
            let then = self.sleigh_at(age - 1.5 * back, right);
            let fall = vec2(rng.between(-2.0, 2.0), rng.between(-1.5, 3.0) + 9.0 * back * back) * s;
            let on = 0.5 + 0.5 * (self.scene.time * 9.0 + 2.1 * i as f32).sin();
            let c = self.colours.peak(rng.unit()).lerp_to_gamma(self.light(rng.unit()), 0.5);
            spot(mesh, self.to(then + fall), s * rng.between(0.9, 1.9), glow(c, (1.0 - back) * (0.35 + 0.65 * on)));
        }
        let at = self.sleigh_at(age, right);
        // Pale on the sky, dark over the moon.
        let (moon, r) = self.moon();
        let shade = |p: Pos2, c: Color32| c.lerp_to_gamma(SHADE, smoothstep(2.2 - 1.4 * p.distance(moon) / r));
        let put = |p: Pos2, dx: f32, up: f32| self.to(p + vec2(way * dx, -up) * s);
        let line = |mesh: &mut Mesh, points: &[Pos2], half: f32, c: Color32| {
            ribbon(mesh, points, |_| half * s, |_, _| c, false);
        };
        let pale = rgb(0xc9d4ff);
        for i in 0..3 {
            let ahead = 11.0 + 9.0 * i as f32;
            let stride = age * 11.0 + 1.3 * i as f32;
            let deer = at + vec2(way * ahead, -1.2 - 0.7 * stride.sin()) * s;
            let c = shade(deer, pale);
            line(mesh, &[put(at, 3.5, 1.2), put(deer, 0.0, 0.6)], 0.05, c.gamma_multiply(0.5));
            blob(mesh, put(deer, 0.0, 0.0), vec2(2.5, 1.05) * s, -0.1 * way, c);
            for (x, off) in [(1.8, 0.0), (1.4, 0.7), (-1.6, PI), (-2.0, PI + 0.7)] {
                let swing = 1.5 * (stride + off).sin();
                line(mesh, &[put(deer, x, -0.5), put(deer, x + 0.6 * swing, -1.8), put(deer, x + swing - 0.3, -3.0)], 0.22, c);
            }
            line(mesh, &[put(deer, 1.8, 0.4), put(deer, 3.1, 2.2)], 0.5, c);
            blob(mesh, put(deer, 3.6, 2.4), vec2(1.0, 0.5) * s, 0.25 * way, c);
            line(mesh, &[put(deer, 3.0, 2.7), put(deer, 2.5, 4.0), put(deer, 3.0, 4.9)], 0.14, c);
            line(mesh, &[put(deer, 2.6, 3.6), put(deer, 3.6, 4.3)], 0.14, c);
            line(mesh, &[put(deer, -2.4, 0.5), put(deer, -3.0, 1.0)], 0.25, c);
            if i == 2 {
                // The first one's nose.
                spot(mesh, put(deer, 4.6, 2.2), 1.8 * s, glow(RED, 0.9));
            }
        }
        let c = shade(at, pale);
        line(mesh, &[put(at, -4.2, -2.4), put(at, 3.4, -2.4), put(at, 4.8, -1.4), put(at, 4.6, -0.4)], 0.22, c);
        for x in [-2.6, 1.8] {
            line(mesh, &[put(at, x, -2.4), put(at, x, -1.0)], 0.2, c);
        }
        let red = shade(at, RED);
        quad(mesh, [put(at, -4.6, 2.0), put(at, 3.6, 0.8), put(at, 2.6, -1.2), put(at, -3.6, -1.2)], [red; 4]);
        line(mesh, &[put(at, -4.6, 2.0), put(at, -2.8, 1.0), put(at, 2.0, 0.7), put(at, 3.8, 1.3)], 0.3, c);
        // The sack and the driver.
        blob(mesh, put(at, -2.3, 2.1), vec2(1.7, 1.5) * s, 0.0, shade(at, rgb(0x8a6a9a)));
        blob(mesh, put(at, 0.8, 2.0), vec2(1.2, 1.6) * s, 0.0, red);
        blob(mesh, put(at, 1.1, 3.8), Vec2::splat(0.85 * s), 0.0, c);
        quad(mesh, [put(at, 0.0, 5.6), put(at, 1.9, 4.2), put(at, 0.3, 4.0), put(at, 0.2, 4.2)], [red; 4]);
        spot(mesh, put(at, -0.1, 5.6), 0.7 * s, c);
    }
}

/// A small solid disc, its edge soft: a `blob` of fewer sides, for the many
/// lamps.
fn disc(mesh: &mut Mesh, at: Pos2, r: f32, c: Color32) {
    const SIDES: u32 = 6;
    let base = mesh.vertices.len() as u32;
    mesh.colored_vertex(at, c);
    for i in 0..SIDES {
        let way = Vec2::angled(TAU * i as f32 / SIDES as f32);
        mesh.colored_vertex(at + way * r, c);
        mesh.colored_vertex(at + way * (r + 0.7), Color32::TRANSPARENT);
        let (a, b) = (base + 1 + 2 * i, base + 1 + 2 * ((i + 1) % SIDES));
        mesh.add_triangle(base, a, b);
        mesh.add_triangle(a, a + 1, b + 1);
        mesh.add_triangle(a, b + 1, b);
    }
}

/// The last column of `rows` vertices, from `at` on, joined to the one
/// before it.
fn strip(mesh: &mut Mesh, at: u32, rows: u32) {
    for j in 0..rows - 1 {
        let (a, b) = (at - rows + j, at + j);
        mesh.add_triangle(a, b, a + 1);
        mesh.add_triangle(a + 1, b, b + 1);
    }
}

impl Scene for NewYear {
    fn needs(&self, _size: Vec2) -> Needs {
        Needs {
            onsets: Some(OnsetLayout { bands: BANDS, groups: GROUPS }),
            notes: false,
        }
    }

    fn hear(&mut self, sound: &Sound, size: Vec2) {
        self.beat.hear(sound);
        self.starts = sound.starts(GROUPS);
        let levels = sound.levels(BANDS).map(|l| smoothed(&l));
        self.feed(levels.as_deref(), sound.clock.moved(), sound.clock.dt_heard, size);
    }

    fn paint(&mut self, painter: &Painter, rect: Rect) {
        NewYear::paint(self, painter, rect);
    }

    fn active(&self) -> bool {
        NewYear::active(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::analysis::BeatInfo;

    const SIZE: Vec2 = vec2(760.0, 89.0);

    fn fed(level: f32, frames: usize) -> NewYear {
        let mut n = NewYear::new();
        for _ in 0..frames {
            n.feed(Some(&[level; BANDS]), true, 0.02, SIZE);
        }
        n
    }

    #[test]
    fn lights_up_stands_on_pause_and_goes_out() {
        let mut n = fed(1.0, 60);
        assert!(n.lit > 0.95 && n.levels[0] > 0.95);
        let (time, flake) = (n.time, n.flakes[0].v);
        n.feed(Some(&[1.0; BANDS]), false, 0.02, SIZE);
        assert_eq!((time, flake), (n.time, n.flakes[0].v));
        for _ in 0..300 {
            n.feed(None, true, 0.02, SIZE);
        }
        assert!(!n.active());
        // Out, nothing moves any more.
        let (time, flake) = (n.time, n.flakes[0].v);
        n.feed(None, true, 0.02, SIZE);
        assert_eq!((time, flake), (n.time, n.flakes[0].v));
    }

    #[test]
    fn the_same_at_any_frame_rate() {
        let (mut slow, mut fast) = (NewYear::new(), NewYear::new());
        for _ in 0..10 {
            slow.feed(Some(&[0.8; BANDS]), true, 0.04, SIZE);
        }
        for _ in 0..40 {
            fast.feed(Some(&[0.8; BANDS]), true, 0.01, SIZE);
        }
        assert!((slow.levels[0] - fast.levels[0]).abs() < 1e-4);
        assert!((slow.lit - fast.lit).abs() < 1e-4);
    }

    #[test]
    fn a_beat_sends_a_wave_out_both_ways_and_shakes_the_snow_off() {
        let mut n = fed(0.5, 10);
        n.beat.pulse.struck = Some(0.9);
        n.feed(Some(&[0.5; BANDS]), true, 0.02, SIZE);
        n.beat.pulse.struck = None;
        assert_eq!(n.waves.len(), 1);
        assert!(!n.powder.is_empty());
        assert!(n.wave_at(0.5) > 0.6 && n.wave_at(0.9) < 0.05);
        for _ in 0..20 {
            n.feed(Some(&[0.5; BANDS]), true, 0.02, SIZE);
        }
        // Out from the middle, alike to the left and the right.
        assert!(n.wave_at(0.25) > 0.4 && n.wave_at(0.5) < 0.05);
        assert!((n.wave_at(0.25) - n.wave_at(0.75)).abs() < 1e-5);
        for _ in 0..80 {
            n.feed(Some(&[0.5; BANDS]), true, 0.02, SIZE);
        }
        assert!(n.waves.is_empty() && n.powder.is_empty());
        // However many beats, never more than the most clumps.
        for _ in 0..200 {
            n.beat.pulse.struck = Some(1.0);
            n.feed(Some(&[0.5; BANDS]), true, 0.005, SIZE);
            assert!(n.powder.len() <= POWDERS);
        }
    }

    #[test]
    fn a_note_lights_its_groups_star_and_fades() {
        let mut n = fed(0.5, 5);
        let mut starts = vec![0.0; GROUPS];
        starts[4] = 0.8;
        n.starts = starts;
        n.feed(Some(&[0.5; BANDS]), true, 0.02, SIZE);
        assert!(n.stars[4] > 0.7 && n.stars[5] == 0.0);
        for _ in 0..30 {
            n.feed(Some(&[0.5; BANDS]), true, 0.02, SIZE);
        }
        assert_eq!(n.stars[4], 0.0);
    }

    #[test]
    fn the_firs_swing_from_side_to_side_with_the_beats() {
        let mut n = NewYear::new();
        let mut leans = Vec::new();
        for frame in 0..400usize {
            n.beat.rhythm = BeatInfo {
                bpm: 120.0,
                locked: true,
                phase: (frame % 25) as f32 / 25.0,
                count: (frame / 25) as u32,
                ..BeatInfo::default()
            };
            n.feed(Some(&[0.8; BANDS]), true, 0.02, SIZE);
            if frame >= 200 && frame % 25 == 4 {
                leans.push(n.lean);
            }
        }
        assert!(leans.windows(2).all(|w| w[0] * w[1] < 0.0), "{leans:?}");
        assert!(leans.iter().all(|l| l.abs() > 0.2 * SWING && l.abs() <= SWING), "{leans:?}");
    }

    #[test]
    fn the_sleigh_flies_now_and_then_on_a_strong_beat() {
        let mut n = NewYear::new();
        let (mut flown, mut last) = (0, 0.0);
        for frame in 0..60_000 {
            let struck = (frame % 25 == 0).then_some(0.9);
            n.fly(struck, 0.02);
            if n.sleigh.is_some_and(|(age, _)| age == 0.0) {
                let now = frame as f32 * 0.02;
                assert!(struck.is_some() && now - last >= SLEIGH_GAP_S - 0.1, "{now} {last}");
                (flown, last) = (flown + 1, now);
            }
        }
        assert!((25..=54).contains(&flown), "{flown}");
        n.sleigh = None;
        for _ in 0..5000 {
            n.fly(Some(0.4), 0.02);
        }
        assert!(n.sleigh.is_none());
    }

    #[test]
    fn the_grove_has_one_great_fir_and_room_about_it() {
        for size in [vec2(1.0, 1.0), vec2(30.0, 300.0), vec2(164.0, 36.0), SIZE, vec2(1600.0, 160.0)] {
            let firs = grove(size);
            let great: Vec<_> = firs.iter().filter(|f| f.great).collect();
            assert_eq!(great.len(), 1, "{size:?}");
            let clear = great[0].half() * 0.95;
            for f in firs.iter().filter(|f| !f.great) {
                assert!((f.x - great[0].x).abs() >= clear, "{size:?}");
                assert!(f.tall < great[0].tall || size.x < 100.0, "{size:?}");
            }
        }
        // Enough of them on a full bar's display to be a spectrum.
        assert!(grove(SIZE).len() >= 12);
    }

    /// The sleigh in three places, drawn by hand: `METALAMP_FRAMES=<file.png>
    /// cargo test new_year_sleigh -- --ignored`.
    #[test]
    #[ignore = "writes a picture file"]
    fn new_year_sleigh() {
        let out = std::env::var("METALAMP_FRAMES").expect("METALAMP_FRAMES=<file.png>");
        let mut n = fed(0.75, 60);
        let mut renderer = crate::ui::raster::Renderer::new(2.0);
        renderer.smooth = true;
        let rect = Rect::from_min_size(Pos2::ZERO, SIZE);
        let mut frames = Vec::new();
        for (age, right) in [(2.1, true), (3.6, true), (5.0, false)] {
            n.sleigh = Some((age, right));
            frames.push(renderer.frame(rect, palette::on_screen(palette::list_bg), |p| {
                palette::on_screen(|| n.paint(p, rect));
            }));
        }
        crate::ui::raster::save(&out, &frames, renderer.pixels(SIZE));
    }
}
