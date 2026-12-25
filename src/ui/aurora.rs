//! Aurora: curtains of light in a night sky over a lake. Three of them, one
//! before the other, each a band gathered in soft folds (brighter where it
//! is seen edge on, in the folds), made of fine upright rays, each of its
//! own length, that drift along it. The
//! light rises from the lower edge as high as the analyzer's level at its
//! place across (the bass on the left): the edge a colour's top with a thin
//! hem of the last colour under it, the light above going over to colours
//! further across. The levels rise in a tenth of a second and fall in half a
//! second, raised to a power so the upper part of the range, where music
//! sits, moves the light; the louder the music, the faster the curtains fold
//! and the rays drift. A note starting lights a shaft of rays at its place;
//! a beat makes the curtains flash and leap, and sends a surge of light
//! across from the bass. Paused, it stands; stopped, it fades.
//!
//! While the tempo is sure (`BeatInfo::locked`) the surges come on the
//! beats of the bar (`BeatInfo::hit`) and the curtains rise and fall with
//! each beat (`SWAY` of `BeatInfo::swell`).
//!
//! Under the sky, where the display is tall enough (`LAND_FROM`), snowy
//! mountains catching the light, a forest, the lake with the curtains in
//! it, and firs and a tent lit from inside on its near shore. A strong beat
//! now and then lets a star fall.

use std::f32::consts::TAU;

use egui::{Color32, Mesh, Painter, Pos2, Rect, Vec2, pos2, vec2};

use super::draw::{Rng, ellipse, glow, level_at, quad, ribbon, smoothed, spot};
use super::scene::{Beat, Scene, Sound};
use crate::audio::analysis::{Needs, OnsetLayout};
use crate::palette;

/// The bands of the levels fed, and the groups of them whose notes light
/// the shafts.
pub const BANDS: usize = 40;
pub const GROUPS: usize = 10;
/// The levels rise in about `RISE_S` and fall in about `FALL_S`.
const RISE_S: f32 = 0.1;
const FALL_S: f32 = 0.5;
/// A level under `FROM` lights nothing; over it, raised to `POWER`, so
/// the upper part of the range, where music sits, moves the light.
const FROM: f32 = 0.25;
const POWER: f32 = 1.8;
/// The curtains fold and their rays drift at `CALM` of their speed in
/// silence, up to `CALM` + `LIVELY` at full level, a kick adding `KICKED`.
const CALM: f32 = 0.5;
const LIVELY: f32 = 0.9;
const KICKED: f32 = 0.6;
/// A beat lights the curtains up to `FLASH` more and raises them up to
/// `LEAP` of the height, and sends a surge of light across from the bass
/// at `SURGE_SPEED` widths a second, `SURGE_WIDTH` wide.
const FLASH: f32 = 0.5;
const LEAP: f32 = 0.04;
const SURGE_SPEED: f32 = 1.0;
const SURGE_WIDTH: f32 = 0.12;
/// The tempo sure: the beat the curtains sway by (at most).
const SWAY: f32 = 0.45;
/// A note's shaft: lit in `SHAFT_RISE_S`, fading in `SHAFT_S`, `SHAFT_WIDE`
/// points either side of its middle and widening by `SHAFT_SPREAD` points a
/// second; `MOST_SHAFTS` at once. A note of the same group within
/// `SHAFT_GAP_S` lights the shaft it has, not another beside it.
const SHAFT_RISE_S: f32 = 0.05;
const SHAFT_S: f32 = 0.45;
const SHAFT_WIDE: f32 = 7.0;
const SHAFT_SPREAD: f32 = 14.0;
const SHAFT_GAP_S: f32 = 0.18;
const MOST_SHAFTS: usize = 40;

/// A curtain: the height of its lower edge and how far that goes up and
/// down with the folds (shares of the sky's), how tall and how light it is,
/// how many points one fold takes, and how much further across the colours
/// its upper light goes.
struct Curtain {
    edge: f32,
    depth: f32,
    tall: f32,
    light: f32,
    fold: f32,
    further: f32,
}

impl Curtain {
    /// The folds across a display `w` points wide.
    fn folds(&self, w: f32) -> f32 {
        (w / self.fold).max(FOLDS)
    }

    /// How far it runs on past the display's sides (a share of the width),
    /// so that no fold draws its end in.
    fn past(&self, w: f32) -> f32 {
        0.04 + (CURL + SMALL) / (TAU * self.folds(w))
    }
}

/// The furthest first: lower in the sky, shorter, its folds closer.
const CURTAINS: [Curtain; 3] = [
    Curtain { edge: 0.8, depth: 0.05, tall: 0.6, light: 0.5, fold: 120.0, further: 0.5 },
    Curtain { edge: 0.7, depth: 0.09, tall: 0.85, light: 0.75, fold: 210.0, further: 0.45 },
    Curtain { edge: 0.62, depth: 0.13, tall: 1.05, light: 0.9, fold: 330.0, further: 0.4 },
];
/// A column of a curtain every so many points along it.
const PITCH: f32 = 2.0;
/// The folds across the display at least, however narrow it is.
const FOLDS: f32 = 1.6;
/// How closely a curtain gathers in its folds: with the small ones under 1,
/// where it would turn back over itself. Turned back, its folds looked like
/// cups of light standing apart.
const CURL: f32 = 0.78;
/// The small folds on the large ones, as `CURL`, and how many to one.
const SMALL: f32 = 0.14;
const SMALLER: f32 = 2.7;
/// The light up a ray: the share of its length, the light there, how far
/// it has gone over to the upper colour.
const RAY: [(f32, f32, f32); 7] = [
    (0.0, 1.0, 0.0),
    (0.05, 0.72, 0.0),
    (0.14, 0.5, 0.12),
    (0.3, 0.33, 0.45),
    (0.52, 0.19, 0.85),
    (0.76, 0.07, 1.0),
    (1.0, 0.0, 1.0),
];

/// The stars: one to so many square points, and their light at most.
const STAR_ROOM: f32 = 700.0;
const STAR_LIGHT: f32 = 0.55;
/// A star falls on a beat stronger than `FALLS_FROM`, one in `FALLS_ONE_IN`
/// of them and `FALLS_GAP_S` apart at least, for `FALLS_S`.
const FALLS_FROM: f32 = 0.6;
const FALLS_ONE_IN: f32 = 5.0;
const FALLS_GAP_S: f32 = 9.0;
const FALLS_S: f32 = 0.8;

/// The land under the sky only on a display this tall, its lake from
/// `SHORE` of the height down.
const LAND_FROM: f32 = 60.0;
const SHORE: f32 = 0.81;
/// The mountains' height and the forest's before them (shares of the
/// display's).
const PEAKS: f32 = 0.42;
const FOREST: f32 = 0.045;
/// The lake shows the sky so much flatter, and so much of its light.
const FLAT: f32 = 0.34;
const MIRROR: f32 = 0.65;
/// The near shore: so far in from either side (points, at most a share of
/// the width), and its height (a share of the display's).
const BANK: f32 = 170.0;
const BANK_SHARE: f32 = 0.24;
const BANK_TALL: f32 = 0.1;

/// A note's shaft of light.
struct Shaft {
    group: usize,
    /// Its place across.
    place: f32,
    strength: f32,
    age: f32,
}

impl Shaft {
    fn light(&self) -> f32 {
        self.strength * (self.age / SHAFT_RISE_S).min(1.0) * (-self.age / SHAFT_S).exp()
    }
}

pub struct Aurora {
    levels: Vec<f32>,
    /// The curtains' clock, running faster as the music is louder.
    time: f32,
    /// The beat heard and the tempo (`scene::Beat`), set before each feed.
    pub beat: Beat,
    /// The notes started since the last feed, by group, set before each.
    pub starts: Vec<f32>,
    /// The surges running across: their place (a share of the width) and
    /// strength.
    surges: Vec<(f32, f32)>,
    shafts: Vec<Shaft>,
    /// The star falling: where from (shares of the sky) and its age.
    falling: Option<(Pos2, f32)>,
    /// The seconds heard since the last one.
    since_fall: f32,
    rng: Rng,
}

impl Default for Aurora {
    fn default() -> Self {
        Self::new()
    }
}

impl Aurora {
    pub fn new() -> Aurora {
        Aurora {
            levels: vec![0.0; BANDS],
            time: 0.0,
            beat: Beat::new(),
            starts: Vec::new(),
            surges: Vec::new(),
            shafts: Vec::new(),
            falling: None,
            since_fall: 0.0,
            rng: Rng::default(),
        }
    }

    /// Moves on by `dt` seconds with the levels heard now (`None`:
    /// nothing; `moved` false: paused, it stands).
    pub fn feed(&mut self, levels: Option<&[f32]>, moved: bool, dt: f32) {
        if levels.is_some() && !moved {
            return;
        }
        self.beat.follow(levels.is_some(), dt);
        let struck = self.beat.struck();
        let overall = self.overall();
        self.time += dt * (CALM + LIVELY * overall + KICKED * self.kick());
        for surge in &mut self.surges {
            surge.0 += SURGE_SPEED * dt;
        }
        self.surges.retain(|s| s.0 < 1.0 + 3.0 * SURGE_WIDTH);
        if let Some(strength) = struck {
            self.surges.push((-SURGE_WIDTH, strength));
        }
        self.fall(struck, dt);
        for (i, shown) in self.levels.iter_mut().enumerate() {
            let wanted = levels.map_or(0.0, |l| {
                let place = i as f32 / (BANDS - 1) as f32;
                ((level_at(l, place) - FROM) / (1.0 - FROM))
                    .clamp(0.0, 1.0)
                    .powf(POWER)
            });
            let speed = if wanted > *shown { RISE_S } else { FALL_S };
            *shown += (wanted - *shown) * (1.0 - (-dt / speed).exp());
            if *shown < 0.002 {
                *shown = 0.0;
            }
        }
        for shaft in &mut self.shafts {
            shaft.age += dt;
        }
        self.shafts.retain(|s| s.age < SHAFT_RISE_S || s.light() > 0.01);
        let starts = std::mem::take(&mut self.starts);
        if let Some(levels) = levels {
            for (g, &strength) in starts.iter().enumerate().take(GROUPS) {
                if strength > 0.0 {
                    self.light_shaft(g, strength, levels);
                }
            }
        }
    }

    /// The note started in group `g` lights a shaft at its loudest band.
    fn light_shaft(&mut self, g: usize, strength: f32, levels: &[f32]) {
        let lit = |s: &&mut Shaft| s.group == g && s.age < SHAFT_GAP_S;
        if let Some(shaft) = self.shafts.iter_mut().rev().find(lit) {
            shaft.strength = shaft.strength.max(strength);
            return;
        }
        let wide = BANDS / GROUPS;
        let loudest = (g * wide..(g + 1) * wide)
            .max_by(|&a, &b| {
                let at = |i: usize| level_at(levels, i as f32 / (BANDS - 1) as f32);
                at(a).total_cmp(&at(b))
            })
            .unwrap_or(0);
        let place = (loudest as f32 + self.rng.between(0.1, 0.9)) / BANDS as f32;
        if self.shafts.len() >= MOST_SHAFTS {
            self.shafts.remove(0);
        }
        self.shafts.push(Shaft { group: g, place, strength, age: 0.0 });
    }

    /// The falling star falls on, or a beat lets one go.
    fn fall(&mut self, struck: Option<f32>, dt: f32) {
        self.since_fall += dt;
        if let Some((_, age)) = &mut self.falling {
            *age += dt;
            if *age > FALLS_S {
                self.falling = None;
            }
        }
        let strong = struck.is_some_and(|s| s > FALLS_FROM);
        if strong && self.since_fall > FALLS_GAP_S && self.rng.unit() * FALLS_ONE_IN < 1.0 {
            let from = pos2(self.rng.between(0.15, 0.85), self.rng.between(0.02, 0.25));
            self.falling = Some((from, 0.0));
            self.since_fall = 0.0;
        }
    }

    fn overall(&self) -> f32 {
        self.levels.iter().sum::<f32>() / BANDS as f32
    }

    /// The beat's kick; the tempo sure, at least the curtains' sway.
    fn kick(&self) -> f32 {
        self.beat.kick().max(SWAY * self.beat.swell())
    }

    /// Some light still shows: keep repainting.
    pub fn active(&self) -> bool {
        self.levels.iter().any(|&l| l > 0.0) || !self.surges.is_empty() || !self.shafts.is_empty()
    }

    /// The surges' light at `u` across.
    fn surge_at(&self, u: f32) -> f32 {
        self.surges
            .iter()
            .map(|&(at, strength)| {
                let d = (u - at) / SURGE_WIDTH;
                strength * (-d * d).exp()
            })
            .sum::<f32>()
            .min(1.0)
    }

    /// The light of the shafts of curtain `k` at `u` across a display `w`
    /// points wide.
    fn shaft_at(&self, k: usize, u: f32, w: f32) -> f32 {
        self.shafts
            .iter()
            .filter(|s| s.group % CURTAINS.len() == k)
            .map(|s| {
                let d = (u - s.place) * w / (SHAFT_WIDE + SHAFT_SPREAD * s.age);
                if d.abs() > 3.0 { 0.0 } else { s.light() * (-d * d).exp() }
            })
            .sum::<f32>()
            .min(1.0)
    }

    /// Where curtain `k` runs at `s` along it: its place across and the
    /// height of its edge (a share of the sky's), folding as time goes.
    fn run(&self, k: usize, s: f32, w: f32) -> (f32, f32) {
        let c = &CURTAINS[k];
        let (t, k) = (self.time, k as f32);
        let folds = c.folds(w);
        let fold = TAU * s * folds + t * (0.32 - 0.05 * k) + 2.1 * k;
        // The folds are deep in some places, shallow in others.
        let deep = 0.35 + 0.65 * noise(s * folds * 0.6 - t * 0.05 + 9.0 * k, 11);
        let small = TAU * s * folds * SMALLER - t * 0.5 + k;
        let across = s
            + CURL / (TAU * folds) * deep * fold.sin()
            + SMALL / (TAU * folds * SMALLER) * small.sin();
        // Two slow waves carry the whole of it up and down.
        let wave = 0.05 * (TAU * (s * 1.1 + 0.13 * k) + t * 0.21).sin()
            + 0.03 * (TAU * s * 2.3 - t * 0.33 + k).sin();
        let edge = c.edge + wave + c.depth * deep * fold.cos() + 0.012 * small.cos();
        (across, edge)
    }

    /// The curtain `k`: its rays from the edge up, and the same in the lake
    /// from `shore` down (`None`: no lake).
    fn paint_curtain(
        &self,
        k: usize,
        rect: Rect,
        sky: f32,
        colours: palette::VisualPalette,
        shore: Option<f32>,
    ) -> (Mesh, Mesh) {
        let c = &CURTAINS[k];
        let (w, t, kick, dark) = (rect.width(), self.time, self.kick(), colours.is_dark());
        let (mut mesh, mut lake) = (Mesh::default(), Mesh::default());
        let past = c.past(w);
        let whole = 1.0 + 2.0 * past;
        let columns = ((w * whole / PITCH) as usize).clamp(120, 1600);
        let along = |i: f32| -past + whole * i / columns as f32;
        let rows = RAY.len() as u32 + 2;
        // Paler on a light ground, where light is laid over, not added.
        let of = |level: f32, place: f32| {
            let colour = colours.at(level, place);
            if dark { colour } else { colour.lerp_to_gamma(colours.peak(place), 0.15) }
        };
        let mut before = self.run(k, along(-1.0), w).0;
        for i in 0..=columns {
            let s = along(i as f32);
            let (across, edge) = self.run(k, s, w);
            let step = (across - before).abs() * columns as f32 / whole;
            before = across;
            let u = across.clamp(0.0, 1.0);
            let level = level_at(&self.levels, u);
            let (surge, shaft) = (self.surge_at(u), self.shaft_at(k, u, w));
            // The rays: fine ones and broader ones drifting either way, and
            // patches of the curtain brighter than others.
            let p = s * w;
            let kf = 37.0 * k as f32;
            let fine = noise(p / 4.5 + t * 1.1 + kf, 1);
            let broad = noise(p / 15.0 - t * 0.7 + kf, 2);
            let patch = noise(p / 80.0 + t * 0.25 + kf, 3);
            let ray = 0.35 + 0.9 * (0.55 * fine + 0.45 * broad);
            // Seen edge on, in a fold, the light of more of it adds up.
            let edge_on = (1.6 / (step + 0.3)).powf(0.7).min(2.2);
            let bright = (level.powf(0.65) * ray * (0.55 + 0.6 * patch) * (1.0 + FLASH * kick)
                + 0.5 * surge * ray
                + 0.7 * shaft * (0.5 + 0.5 * fine))
                * c.light
                * edge_on;
            // Many layers of it in a fold do not burn out.
            let bright = 1.25 * bright / (1.0 + 0.4 * bright);
            let y = edge * sky - LEAP * rect.height() * (kick + 0.8 * surge);
            let tall = sky
                * c.tall
                * (0.2 + 0.7 * level + 0.2 * surge + 0.3 * shaft)
                * (0.45 + 0.75 * (0.6 * fine + 0.4 * broad));
            // The rays lean together far overhead.
            let lean = -0.28 * (across - 0.5);
            let place = across_colours(u);
            let low = of(0.65 + 0.35 * level, place);
            let high = of(0.85, (place + c.further).min(1.0));
            let rim = low.lerp_to_gamma(colours.peak(place), (0.25 + 0.4 * shaft).min(1.0));
            let hem = of(1.0, 1.0);
            let base = mesh.vertices.len() as u32;
            let x = rect.left() + across * w;
            let mut put = |up: f32, colour: Color32, light: f32| {
                let at = pos2(x + lean * up, rect.top() + y - up);
                let light = bright * light;
                mesh.colored_vertex(at, glow(colour, light, dark));
                if let Some(shore) = shore {
                    // Flatter in the lake, dimmer the higher it stands.
                    let over = (shore - at.y).max(0.0);
                    let water = pos2(at.x, shore + over * FLAT);
                    let light = light * MIRROR * (1.0 - 0.5 * over / sky);
                    lake.colored_vertex(water, glow(colour, light, dark));
                }
            };
            put(-5.0, hem, 0.0);
            put(-1.6, hem, 0.12 + 0.35 * level + 0.3 * kick);
            for (up, light, over) in RAY {
                let colour = if up == 0.0 { rim } else { low.lerp_to_gamma(high, over) };
                put(up * tall, colour, light);
            }
            if i > 0 {
                for j in 0..rows - 1 {
                    let (a, b) = (base - rows + j, base + j);
                    for mesh in [&mut mesh, &mut lake] {
                        if !mesh.vertices.is_empty() {
                            mesh.add_triangle(a, b, a + 1);
                            mesh.add_triangle(a + 1, b, b + 1);
                        }
                    }
                }
            }
        }
        (mesh, lake)
    }

    /// The light the sky throws on the land at `u` across.
    fn sky_light(&self, u: f32) -> f32 {
        let level = level_at(&self.levels, u.clamp(0.0, 1.0));
        (level.powf(0.65) * (0.7 + 0.5 * self.kick()) + 0.5 * self.surge_at(u)).min(1.0)
    }

    pub fn paint(&self, painter: &Painter, rect: Rect) {
        let painter = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
        let colours = palette::visual_for(crate::settings::Visual::Aurora);
        let (w, h) = (rect.width(), rect.height());
        if w < 4.0 || h < 4.0 {
            return;
        }
        let shore = (h >= LAND_FROM).then(|| rect.top() + SHORE * h);
        let sky = shore.map_or(h, |s| s - rect.top());
        let mut mesh = Mesh::default();
        self.paint_sky(&mut mesh, rect, sky, colours);
        painter.add(mesh);
        let mut water = Vec::new();
        for k in 0..CURTAINS.len() {
            let (curtain, lake) = self.paint_curtain(k, rect, sky, colours, shore);
            painter.add(curtain);
            water.push(lake);
        }
        if let Some(shore) = shore {
            let land = Land::new(self, rect, shore, colours);
            let mut mesh = Mesh::default();
            land.paint_far(&mut mesh);
            painter.add(mesh);
            for lake in water {
                painter.add(lake);
            }
            let mut mesh = Mesh::default();
            land.paint_near(&mut mesh);
            painter.add(mesh);
        }
    }

    /// The stars, the glow the curtains spread over the sky, and the star
    /// falling.
    fn paint_sky(&self, mesh: &mut Mesh, rect: Rect, sky: f32, colours: palette::VisualPalette) {
        let dark = colours.is_dark();
        let w = rect.width();
        const PARTS: u32 = 31;
        let base = mesh.vertices.len() as u32;
        for i in 0..=PARTS {
            let u = i as f32 / PARTS as f32;
            let x = rect.left() + u * w;
            let light = self.sky_light(u);
            let place = across_colours(u);
            let low = glow(colours.at(0.8, place), 0.2 * light, dark);
            let high = glow(colours.at(0.8, (place + 0.4).min(1.0)), 0.13 * light, dark);
            mesh.colored_vertex(pos2(x, rect.top()), high);
            mesh.colored_vertex(pos2(x, rect.top() + 0.62 * sky), low);
            mesh.colored_vertex(pos2(x, rect.top() + sky), low.gamma_multiply(0.4));
            if i > 0 {
                for j in 0..2 {
                    let (a, b) = (base + 3 * (i - 1) + j, base + 3 * i + j);
                    mesh.add_triangle(a, b, a + 1);
                    mesh.add_triangle(a + 1, b, b + 1);
                }
            }
        }
        if !dark {
            return;
        }
        // Stars at fixed places, twinkling, dimmed under the light.
        let star = palette::text_bright();
        let mut rng = Rng::default();
        let stars = ((w * sky / STAR_ROOM) as usize).min(400);
        for k in 0..stars {
            let (u, v) = (rng.unit(), rng.unit() * 0.9);
            // Most are faint.
            let size = rng.unit().powi(4);
            let twinkle = 0.5 + 0.5 * (self.time * (1.3 + (k % 5) as f32 * 0.4) + k as f32).sin();
            let light = STAR_LIGHT
                * (0.25 + 0.75 * size)
                * (0.55 + 0.45 * twinkle)
                * (1.0 - 0.6 * self.sky_light(u));
            let at = rect.min + vec2(u * w, v * sky);
            spot(mesh, at, 0.9 + 0.9 * size, glow(star, light, dark));
        }
        if let Some((from, age)) = self.falling {
            let gone = age / FALLS_S;
            let way = vec2(if from.x < 0.5 { 1.0 } else { -1.0 }, 0.32) * 150.0;
            let start = rect.min + vec2(from.x * w, from.y * sky);
            let line: Vec<Pos2> =
                (0..8).map(|i| start + way * (gone - 0.05 * i as f32).max(0.0)).collect();
            let light = (1.0 - gone) * (gone * 8.0).min(1.0);
            let c = colours.peak(0.5);
            ribbon(
                mesh,
                &line,
                |i| 1.1 - 0.12 * i as f32,
                |i, _| glow(c, light * (1.0 - i as f32 / 7.0), dark),
                true,
            );
        }
    }
}

/// The land under the sky as it is painted, in the light of the curtains.
struct Land<'a> {
    aurora: &'a Aurora,
    rect: Rect,
    shore: f32,
    colours: palette::VisualPalette,
    /// The colours of the land unlit: the mountains, the forest, the near
    /// shore.
    rock: Color32,
    wood: Color32,
    near: Color32,
    water: Color32,
}

impl<'a> Land<'a> {
    fn new(
        aurora: &'a Aurora,
        rect: Rect,
        shore: f32,
        colours: palette::VisualPalette,
    ) -> Land<'a> {
        let ground = palette::list_bg();
        // Darker than the ground; on a light one a haze of the scene's colour.
        let shade = |dark: f32, light: f32| {
            if colours.is_dark() {
                ground.lerp_to_gamma(Color32::BLACK, dark)
            } else {
                ground.lerp_to_gamma(colours.at(1.0, 0.45).lerp_to_gamma(Color32::BLACK, 0.25), light)
            }
        };
        Land {
            aurora,
            rect,
            shore,
            colours,
            rock: shade(0.12, 0.22),
            wood: shade(0.5, 0.42),
            near: shade(0.75, 0.8),
            water: shade(0.35, 0.08),
        }
    }

    /// The sky's colour on the land at `u` across.
    fn lit(&self, u: f32) -> Color32 {
        self.colours.at(0.8, across_colours(u.clamp(0.0, 1.0)))
    }

    /// The mountains, the forest at their foot, the lake and their dark in
    /// it.
    fn paint_far(&self, mesh: &mut Mesh) {
        let (rect, h) = (self.rect, self.rect.height());
        const STEP: f32 = 2.0;
        let columns = (rect.width() / STEP).ceil() as u32;
        let peaks: Vec<f32> = (0..=columns + 1).map(|i| h * mountain(i as f32 * STEP)).collect();
        let base = mesh.vertices.len() as u32;
        for i in 0..=columns {
            let p = i as f32 * STEP;
            let x = rect.left() + p;
            let u = p / rect.width();
            let (tall, light) = (peaks[i as usize], self.aurora.sky_light(u));
            let lit = self.lit(u);
            // The slopes facing one way catch more of the light; snow lies
            // on the high ones.
            let slope = (peaks[i as usize + 1] - tall) / STEP;
            let facing = (0.45 + 0.6 * slope).clamp(0.08, 1.0);
            let snow = ((tall / (h * PEAKS) - 0.22) * 3.0).clamp(0.0, 1.0);
            let top = self
                .rock
                .lerp_to_gamma(palette::text_bright(), 0.55 * snow * facing)
                .lerp_to_gamma(lit, (0.15 + 0.4 * snow) * facing * light);
            let foot = self.rock.lerp_to_gamma(lit, 0.1 * light);
            let clear = Color32::TRANSPARENT;
            mesh.colored_vertex(pos2(x, self.shore - tall - 0.6), clear);
            mesh.colored_vertex(pos2(x, self.shore - tall), top);
            // The light runs down the slopes aslant.
            let down = pos2(x + 0.35 * tall, self.shore - tall * 0.6);
            mesh.colored_vertex(down, top.lerp_to_gamma(foot, 0.7));
            mesh.colored_vertex(pos2(x, self.shore), foot);
            if i > 0 {
                strip(mesh, base + 4 * i, 4);
            }
        }
        // The lake over what hangs below its far shore.
        const PARTS: u32 = 48;
        let base = mesh.vertices.len() as u32;
        for i in 0..=PARTS {
            let u = i as f32 / PARTS as f32;
            let x = rect.left() + u * rect.width();
            let light = self.aurora.sky_light(u);
            let shone = |share: f32| self.water.lerp_to_gamma(self.lit(u), share * light);
            mesh.colored_vertex(pos2(x, self.shore), shone(0.3));
            mesh.colored_vertex(pos2(x, rect.bottom()), shone(0.1));
            if i > 0 {
                strip(mesh, base + 2 * i, 2);
            }
        }
        // The forest, and the dark of it and the mountains in the lake.
        let base = mesh.vertices.len() as u32;
        for i in 0..=columns {
            let p = i as f32 * STEP;
            let x = rect.left() + p;
            let wood = h * forest(p);
            let clear = Color32::TRANSPARENT;
            mesh.colored_vertex(pos2(x, self.shore - wood - 0.6), clear);
            mesh.colored_vertex(pos2(x, self.shore - wood), self.wood);
            mesh.colored_vertex(pos2(x, self.shore), self.wood);
            mesh.colored_vertex(pos2(x, self.shore + 0.5 * wood), self.wood.gamma_multiply(0.6));
            let dark = self.shore + 0.5 * wood + 0.6 * FLAT * peaks[i as usize];
            mesh.colored_vertex(pos2(x, dark), clear);
            if i > 0 {
                strip(mesh, base + 5 * i, 5);
            }
        }
    }

    /// The ripples on the lake, the near shore, its firs and the tent.
    fn paint_near(&self, mesh: &mut Mesh) {
        let (rect, w, h) = (self.rect, self.rect.width(), self.rect.height());
        let dark = self.colours.is_dark();
        let deep = rect.bottom() - self.shore;
        let t = self.aurora.time;
        let mut rng = Rng::default();
        // Ripples: the closer, the longer; dark ones and ones that catch
        // the light.
        for k in 0..(w / 9.0) as usize {
            let near = rng.unit();
            let y = self.shore + deep * (0.1 + 0.9 * near);
            let u = (rng.unit() + t * 0.004 * (0.5 + near)).fract();
            let long = (3.0 + 11.0 * near) * rng.between(0.6, 1.4);
            let on = 0.5 + 0.5 * (t * rng.between(0.8, 2.0) + k as f32).sin();
            let at = pos2(rect.left() + u * w, y);
            let line = [at - vec2(long, 0.0), at, at + vec2(long, 0.0)];
            let c = if k % 3 == 0 {
                self.water.gamma_multiply(0.7 * on)
            } else {
                let light = 0.45 * on * self.aurora.sky_light(u);
                glow(self.lit(u), light, dark)
            };
            let mid = |i: usize| if i == 1 { c } else { Color32::TRANSPARENT };
            ribbon(mesh, &line, |_| 0.4 + 0.5 * near, |i, _| mid(i), true);
        }
        let side = BANK.min(BANK_SHARE * w);
        let bank = |p: f32| {
            // How far in from the nearer side, 1 at it and 0 at the end.
            let p = p.min(w - p).max(0.0) / side;
            let rise = (1.0 - p).clamp(0.0, 1.0);
            let bumps = 0.8 + 0.4 * noise(p * 5.0, 21);
            h * BANK_TALL * rise * rise.sqrt() * bumps
        };
        for left in [true, false] {
            let from = if left { 0.0 } else { w - side };
            let base = mesh.vertices.len() as u32;
            const PARTS: u32 = 40;
            for i in 0..=PARTS {
                let p = from + side * i as f32 / PARTS as f32;
                let x = rect.left() + p;
                let y = rect.bottom() - bank(p);
                let snow = self.near.lerp_to_gamma(self.lit(p / w), {
                    if dark { 0.1 + 0.3 * self.aurora.sky_light(p / w) } else { 0.0 }
                });
                mesh.colored_vertex(pos2(x, y - 0.6), Color32::TRANSPARENT);
                mesh.colored_vertex(pos2(x, y), snow);
                mesh.colored_vertex(pos2(x, y + 2.5), self.near);
                mesh.colored_vertex(pos2(x, rect.bottom() + 3.0), self.near);
                if i > 0 {
                    strip(mesh, base + 4 * i, 4);
                }
            }
        }
        // Behind the tent and beside it, the tallest at the sides.
        let tent = w - 0.62 * side;
        let mut firs = Vec::new();
        for left in [true, false] {
            let mut p = 1.0;
            while p < 0.8 * side {
                let out = 1.0 - p / side;
                let tall = h * (0.12 + 0.3 * out * out) * rng.between(0.65, 1.2);
                let at = if left { p } else { w - p };
                if (at - tent).abs() > 9.0 {
                    firs.push((at, tall));
                }
                // In clumps.
                let gap = if rng.unit() < 0.3 { 16.0 } else { 5.5 };
                p += gap * rng.between(0.6, 1.4) * (0.6 + 0.6 * p / side);
            }
        }
        // The small ones behind.
        firs.sort_by(|a, b| a.1.total_cmp(&b.1));
        for (p, tall) in firs {
            let foot = pos2(rect.left() + p, rect.bottom() - bank(p) + 0.06 * tall + 1.0);
            let light = 0.35 * self.aurora.sky_light(p / w);
            fir(mesh, foot, tall, self.near, self.near.lerp_to_gamma(self.lit(p / w), light), &mut rng);
        }
        let foot = pos2(rect.left() + tent, rect.bottom() - bank(tent) + 1.0);
        self.paint_tent(mesh, foot, h * 0.085);
    }

    /// The tent, lit from inside, a little brighter on the beat.
    fn paint_tent(&self, mesh: &mut Mesh, foot: Pos2, tall: f32) {
        let dark = self.colours.is_dark();
        let light = 0.75 + 0.25 * self.aurora.kick();
        let lamp = self.colours.at(1.0, 1.0);
        let half = tall * 0.85;
        ellipse(mesh, foot - vec2(0.0, tall * 0.4), vec2(3.2, 2.2) * tall, glow(lamp, 0.22 * light, dark));
        let cloth = self.near.lerp_to_gamma(lamp, 0.55 * light);
        let bright = lamp.lerp_to_gamma(self.colours.peak(1.0), 0.6 * light);
        let top = foot - vec2(0.0, tall);
        let (l, r) = (foot - vec2(half, 0.0), foot + vec2(half, 0.0));
        quad(mesh, [top, r, foot, l], [cloth, cloth, bright, cloth]);
        ribbon(mesh, &[l, top, r], |_| 0.6, |_, _| cloth, true);
        // Its flap, a little open.
        let flap = [foot - vec2(0.0, tall * 0.62), foot + vec2(tall * 0.2, 0.0)];
        ribbon(mesh, &flap, |_| 0.5, |_, _| self.near, true);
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

/// A fir standing at `foot`, `tall` points, its branches in tiers; `lit`
/// the colour at its top.
fn fir(mesh: &mut Mesh, foot: Pos2, tall: f32, colour: Color32, lit: Color32, rng: &mut Rng) {
    let tiers = (tall / 3.5).clamp(4.0, 9.0) as usize;
    let half = tall * rng.between(0.17, 0.23);
    for i in 0..tiers {
        let (from, to) = (i as f32 / tiers as f32, (i + 1) as f32 / tiers as f32);
        let y = |s: f32| foot.y - tall * (1.0 - 0.93 * s);
        let c = lit.lerp_to_gamma(colour, (1.6 * from).min(1.0));
        let wide = half * (0.12 + 0.88 * to);
        let apex = pos2(foot.x, y((from - 0.6 / tiers as f32).max(0.0)));
        let l = pos2(foot.x - wide * rng.between(0.8, 1.15), y(to));
        let r = pos2(foot.x + wide * rng.between(0.8, 1.15), y(to));
        let under = pos2(foot.x, y(to) - 0.25 * tall / tiers as f32);
        quad(mesh, [apex, r, under, l], [c; 4]);
        ribbon(mesh, &[l, apex, r], |_| 0.45, |_, _| c, true);
    }
    let side = vec2((0.025 * tall).max(0.5), 0.0);
    let top = foot - vec2(0.0, 0.12 * tall);
    quad(mesh, [top - side, top + side, foot + side, foot - side], [colour; 4]);
}

/// The colours' place of the curtains' edge at `u` across: the last of them
/// are left to the light above.
fn across_colours(u: f32) -> f32 {
    0.04 + 0.7 * u
}

/// The mountains' height at `p` points across, a share of the display's.
fn mountain(p: f32) -> f32 {
    let range = 0.3 + 0.7 * noise(p / 150.0 + 0.4, 31);
    let crags = 0.55 * crag(p / 38.0, 32) + 0.3 * crag(p / 15.0, 33) + 0.15 * crag(p / 5.0, 34);
    PEAKS * range * crags
}

/// The forest's height at `p` points across, a share of the display's.
fn forest(p: f32) -> f32 {
    FOREST * (0.25 + 0.5 * noise(p / 60.0, 41) + 0.45 * crag(p / 2.6, 42))
}

/// A number in 0..1 of a whole one, always the same.
fn hashed(i: i32, seed: u32) -> f32 {
    let mut x = (i as u32).wrapping_mul(0x9e37_79b1) ^ seed.wrapping_mul(0x85eb_ca77);
    x = (x ^ (x >> 15)).wrapping_mul(0x2c1b_3c6d);
    x = (x ^ (x >> 12)).wrapping_mul(0x297a_2d39);
    ((x ^ (x >> 15)) >> 8) as f32 / (1u32 << 24) as f32
}

/// Smooth noise in 0..1, a bump to a unit of `x`.
fn noise(x: f32, seed: u32) -> f32 {
    let i = x.floor();
    let t = x - i;
    let (a, b) = (hashed(i as i32, seed), hashed(i as i32 + 1, seed));
    a + (b - a) * t * t * (3.0 - 2.0 * t)
}

/// As `noise`, straight between its points: rock.
fn crag(x: f32, seed: u32) -> f32 {
    let i = x.floor();
    let (a, b) = (hashed(i as i32, seed), hashed(i as i32 + 1, seed));
    a + (b - a) * (x - i)
}

impl Scene for Aurora {
    fn needs(&self, _size: Vec2) -> Needs {
        Needs {
            onsets: Some(OnsetLayout { bands: BANDS, groups: GROUPS }),
            notes: false,
        }
    }

    fn hear(&mut self, sound: &Sound, _size: Vec2) {
        self.beat.hear(sound);
        self.starts = sound.starts(GROUPS);
        let levels = sound.levels(BANDS).map(|l| smoothed(&l));
        self.feed(levels.as_deref(), sound.clock.moved(), sound.clock.dt_heard);
    }

    fn paint(&mut self, painter: &Painter, rect: Rect) {
        Aurora::paint(self, painter, rect);
    }

    fn active(&self) -> bool {
        Aurora::active(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::analysis::BeatInfo;
    use crate::audio::analysis::Driven;

    impl Driven<Aurora> {
        /// As the visualizer feeds it.
        fn feed(&mut self, levels: Option<&[f32]>, moved: bool, dt: f32) {
            if levels.is_none() || moved {
                let (beat, starts) = self.driver.hear(levels, dt, GROUPS);
                self.scene.beat.pulse = beat;
                self.scene.starts = starts;
            } else {
                self.scene.beat.pulse.struck = None;
            }
            self.scene.feed(levels, moved, dt);
        }
    }


    #[test]
    fn rises_quickly_falls_slowly_and_fades() {
        let mut a = Aurora::new();
        let loud = vec![1.0; BANDS];
        for _ in 0..15 {
            a.feed(Some(&loud), true, 0.02);
        }
        assert!(a.levels[0] > 0.9);
        a.feed(None, true, 0.02);
        assert!(a.levels[0] > 0.85, "{}", a.levels[0]);
        // Paused, it stands.
        let before = a.levels.clone();
        a.feed(Some(&loud), false, 0.02);
        assert_eq!(a.levels, before);
        for _ in 0..400 {
            a.feed(None, true, 0.02);
        }
        assert!(!a.active());
        // Quiet bands light nothing.
        let quiet = vec![0.15; BANDS];
        a.feed(Some(&quiet), true, 0.02);
        assert!(!a.active());
    }

    #[test]
    fn louder_moves_the_light_more_and_faster() {
        let settle = |level: f32| {
            let mut a = Aurora::new();
            for _ in 0..50 {
                a.feed(Some(&[level; BANDS]), true, 0.02);
            }
            a
        };
        let (soft, loud) = (settle(0.6), settle(0.9));
        // 0.6 against 0.9 heard: the light more than twice as high.
        assert!(loud.levels[0] > soft.levels[0] * 2.0);
        // The curtains sway faster.
        assert!(loud.time > soft.time * 1.3);
    }

    #[test]
    fn a_beat_sends_a_surge_across() {
        let mut a = Driven::new(Aurora::new());
        for _ in 0..30 {
            a.feed(Some(&[0.1; BANDS]), true, 0.02);
        }
        let mut kick = [0.3; BANDS];
        kick[..7].fill(0.95);
        a.feed(Some(&kick), true, 0.02);
        assert_eq!(a.surges.len(), 1);
        assert!(a.beat.kick() > 0.0);
        a.feed(Some(&[0.1; BANDS]), true, 0.3);
        let at = a.surges[0].0;
        assert!(a.surge_at(at) > 0.4 && a.surge_at((at + 0.5).min(1.0)) < 0.1);
        for _ in 0..80 {
            a.feed(Some(&[0.1; BANDS]), true, 0.02);
        }
        assert!(a.surges.is_empty());
    }

    #[test]
    fn a_note_lights_a_shaft_at_its_place_and_fades() {
        let mut a = Aurora::new();
        let mut levels = [0.3; BANDS];
        levels[22] = 0.8;
        let mut starts = vec![0.0; GROUPS];
        starts[5] = 0.9;
        a.starts = starts.clone();
        a.feed(Some(&levels), true, 0.02);
        assert_eq!(a.shafts.len(), 1);
        // In group 5 (bands 20 to 23), at its loudest band.
        let place = a.shafts[0].place;
        assert!((22.0..23.0).contains(&(place * BANDS as f32)), "{place}");
        // Another start of the same note a moment later: the same shaft.
        a.starts = starts.clone();
        a.feed(Some(&levels), true, 0.06);
        assert_eq!(a.shafts.len(), 1);
        let k = 5 % CURTAINS.len();
        let light = a.shaft_at(k, place, 760.0);
        assert!(light > 0.5, "{light}");
        assert_eq!(a.shaft_at(k, place + 0.2, 760.0), 0.0);
        assert_eq!(a.shaft_at(k + 1, place, 760.0), 0.0);
        for _ in 0..150 {
            a.feed(Some(&levels), true, 0.02);
        }
        assert!(a.shafts.is_empty());
        // Never more than the most of them.
        for _ in 0..200 {
            a.starts = vec![1.0; GROUPS];
            a.feed(Some(&levels), true, 0.1);
            assert!(a.shafts.len() <= MOST_SHAFTS);
        }
    }

    #[test]
    fn a_curtain_never_turns_back_over_itself() {
        let mut a = Aurora::new();
        for w in [164.0, 760.0, 1400.0] {
            for i in 0..100 {
                a.time = i as f32 * 1.3;
                for k in 0..CURTAINS.len() {
                    let across = |i: i32| a.run(k, i as f32 / 500.0, w).0;
                    assert!((0..500).all(|i| across(i + 1) > across(i)), "{w} {k} {}", a.time);
                }
            }
        }
    }

    #[test]
    fn a_curtains_ends_stay_out_of_the_display() {
        let mut a = Aurora::new();
        for w in [100.0, 164.0, 400.0, 760.0, 1400.0, 3000.0] {
            for i in 0..200 {
                a.time = i as f32 * 0.7;
                for (k, c) in CURTAINS.iter().enumerate() {
                    let past = c.past(w);
                    let (from, to) = (a.run(k, -past, w).0, a.run(k, 1.0 + past, w).0);
                    assert!(from < 0.0 && to > 1.0, "{w} {k} {}: {from} {to}", a.time);
                }
            }
        }
    }

    #[test]
    fn a_star_falls_on_a_strong_beat_now_and_then() {
        let mut a = Aurora::new();
        let (mut fell, mut last) = (0, -FALLS_GAP_S);
        // A strong beat every half a second, for ten minutes.
        for frame in 0..30_000 {
            let struck = (frame % 25 == 0).then_some(0.9);
            a.fall(struck, 0.02);
            if a.falling.is_some_and(|(_, age)| age == 0.0) {
                let now = frame as f32 * 0.02;
                assert!(struck.is_some() && now - last >= FALLS_GAP_S - 0.1, "{now} {last}");
                (fell, last) = (fell + 1, now);
            }
        }
        assert!((25..=66).contains(&fell), "{fell}");
        // Weak ones let none go.
        a.falling = None;
        for _ in 0..3000 {
            a.fall(Some(0.4), 0.02);
        }
        assert!(a.falling.is_none());
    }

    #[test]
    fn the_curtains_sway_with_the_beats_of_the_bar() {
        let mut a = Aurora::new();
        let steady = [0.6; BANDS];
        // A beat every 25 frames (120 a minute), the phase running between.
        for frame in 0..300usize {
            let struck = frame % 25 == 0;
            let rhythm = BeatInfo {
                bpm: 120.0,
                locked: true,
                phase: (frame % 25) as f32 / 25.0,
                count: (frame / 25) as u32,
                struck,
                hit: struck.then_some(0.9),
                ..BeatInfo::default()
            };
            a.beat.rhythm = rhythm;
            a.feed(Some(&steady), true, 0.02);
            let new = a.surges.iter().any(|s| s.0 == -SURGE_WIDTH);
            assert_eq!(new, struck, "{frame}");
            match frame % 25 {
                0 => assert!(a.kick() >= 0.9, "{frame}"),
                12 => assert!(a.kick() < 0.15, "{frame}: {}", a.kick()),
                24 => assert!(a.kick() > 0.8 * SWAY, "{frame}: {}", a.kick()),
                _ => {}
            }
        }
    }

    #[test]
    fn the_curtains_breathe_at_the_same_speed_at_different_frame_rates() {
        let mut slow = Aurora::new();
        let mut fast = Aurora::new();
        for _ in 0..5 {
            slow.feed(Some(&[0.8; BANDS]), true, 0.04);
        }
        for _ in 0..20 {
            fast.feed(Some(&[0.8; BANDS]), true, 0.01);
        }
        assert!((slow.levels[0] - fast.levels[0]).abs() < 1e-5);
        slow.feed(None, true, 0.04);
        for _ in 0..4 {
            fast.feed(None, true, 0.01);
        }
        assert!((slow.levels[0] - fast.levels[0]).abs() < 1e-5);
    }
}
