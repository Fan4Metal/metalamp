//! Wings: a pair of wings of light, spread over the display from a heart
//! in the middle. Each feather is a band of the analyzer, the bass along
//! the leading edge at the top, the longest, the higher bands under it,
//! shorter and shorter, a veil hanging from each over the ones behind it
//! (kin of the strata, `strata.rs`). The sound comes in at the heart and
//! runs out along the feathers as swells, to the tips; each wing leans to
//! its channel. The wings beat with the tempo, the stroke down on a beat
//! and the tips after the shoulders; they open as the music is loud and
//! fold as it goes quiet. A beat flares the heart, runs out along the
//! feathers as a light and shakes sparks off them; the beats also charge
//! the heart, which full lets an aura go, a sphere of light growing from it
//! through the wings.
//! All of it goes by the sound heard: paused, it stands; stopped, the wings
//! fold and go out.

use std::collections::VecDeque;
use std::f32::consts::{PI, TAU};

use egui::{Color32, Mesh, Painter, Pos2, Rect, Shape, Vec2, pos2, vec2};

use super::draw::{Rng, ellipse, glow, haze, lerp, ribbon, ring, smoothed, smoothstep, spot};
use super::scene::{Beat, Scene, Sound};
use crate::palette;
use crate::settings::Visual;

/// A column of levels comes in every `COLUMN_S` and moves `PITCH` points
/// out along the feathers.
const COLUMN_S: f32 = 0.02;
const PITCH: f32 = 2.4;
/// A feather every `SPACING` points of the display's height
/// (`FEWEST`–`MOST` of them).
const SPACING: f32 = 5.6;
const FEWEST: usize = 6;
const MOST: usize = 26;
/// The heart's place, a share of the height from the top.
const HEART: f32 = 0.7;
/// How high the first and the last feather arch (shares of the height),
/// where along them (a share of the longest), and how long they are
/// (shares of half the width).
const ARCH: (f32, f32) = (0.47, -0.2);
const WRIST: f32 = 0.42;
const REACH: (f32, f32) = (0.99, 0.4);
/// Folded, the wings arch this share of what they do open.
const FOLDED: f32 = 0.3;
/// The wings beat `FLAP` of the height up and down at the tips, which
/// come `FLAP_LAG` of a turn after the shoulders; `FLAP_HZ` times a second
/// with no tempo, at most `FLAP_FAST` with one.
const FLAP: f32 = 0.2;
const FLAP_LAG: f32 = 0.2;
const FLAP_HZ: f32 = 0.4;
const FLAP_FAST: f32 = 0.85;
/// They open in `OPEN_S` and fold in `FOLD_S`.
const OPEN_S: f32 = 0.5;
const FOLD_S: f32 = 1.6;
/// A feather is still at the heart and swings fully from `ANCHOR` on.
const ANCHOR: f32 = 0.22;
/// A swell at full level is `RISE` of the height (levels raised to
/// `POWER`), `LIFT` of it a rise and the rest a swing either way, in
/// waves from `WAVE_LONG` points at the bass to `WAVE_SHORT` at the
/// treble, `HZ` a second, each feather `LAG` of a turn after the one over
/// it.
const RISE: f32 = 0.2;
const POWER: f32 = 2.0;
const LIFT: f32 = 0.35;
const WAVE_LONG: f32 = 170.0;
const WAVE_SHORT: f32 = 85.0;
const HZ: f32 = 1.2;
const LAG: f32 = 0.07;
/// A beat's light runs `RUN_SPEED` wings a second, `RUN_WIDTH` wide, and
/// lifts the feathers `RUN` of the height at full strength.
const RUN_SPEED: f32 = 1.5;
const RUN_WIDTH: f32 = 0.09;
const RUN: f32 = 0.09;
const RUN_END: f32 = 1.3;
/// The beats charge the heart, a strong one more, one louder than the music
/// of the last `USUAL_S` seconds up to `1 + AURA_LOUD` times as much; full,
/// `AURA_FULL`, it lets an aura go on a beat of `AURA_BEAT` or more,
/// `AURA_GAP` seconds after the last one at the soonest. Evenly loud music
/// has at least `USUAL_LEAST` of a deviation. (By each strong beat the auras
/// came 26 times a minute, by the loud ones alone 9; so they are 15.)
const AURA_FULL: f32 = 8.0;
const AURA_LOUD: f32 = 2.5;
const AURA_BEAT: f32 = 0.55;
const AURA_GAP: f32 = 2.5;
const USUAL_S: f32 = 6.0;
const USUAL_LEAST: f32 = 0.04;
/// It grows for `AURA_S` to `AURA_REACH` (a share of the width, and of the
/// height, whichever is less).
const AURA_S: f32 = 1.5;
const AURA_REACH: (f32, f32) = (0.44, 2.7);
/// The most a wing gains or loses by its channel.
const LEAN: f32 = 0.45;
/// The veil hides this much of what is behind it.
const VEILS: f32 = 0.86;
/// At most this many sparks, a beat's `SPARKS_A_BEAT`, each `SPARK_S`
/// seconds.
const SPARKS: usize = 90;
const SPARKS_A_BEAT: f32 = 16.0;
const SPARK_S: f32 = 1.5;

/// The levels heard at once, the lowest band first, and the side they
/// lean to (-1: the left, 1: the right).
struct Column {
    levels: Vec<f32>,
    lean: f32,
}

/// A spark shaken off a feather: from the heart, in points.
struct Spark {
    at: Vec2,
    way: Vec2,
    age: f32,
    size: f32,
    band: f32,
}

pub struct Wings {
    /// The columns, newest first (at the heart), and the share of the
    /// next one already in.
    columns: VecDeque<Column>,
    due: f32,
    /// The sound heard, in seconds.
    time: f32,
    pub beat: Beat,
    /// The wings' beat, in turns (0: the stroke down at its quickest), and
    /// how far they are open (0..1).
    flap: f32,
    open: f32,
    /// The beats' lights running out: their place (a share of the longest
    /// feather) and strength.
    runs: Vec<(f32, f32)>,
    /// The auras growing: their age in seconds and strength.
    auras: Vec<(f32, f32)>,
    /// The loudness of the last seconds, its mean and variance, and how
    /// long ago the last aura was.
    usual: Option<(f32, f32)>,
    since_aura: f32,
    /// The heart's charge, and the share of it seen, easing after it.
    charge: f32,
    charge_shown: f32,
    sparks: Vec<Spark>,
    rng: Rng,
}

impl Default for Wings {
    fn default() -> Self {
        Self::new()
    }
}

impl Wings {
    pub fn new() -> Wings {
        Wings {
            columns: VecDeque::new(),
            due: 0.0,
            time: 0.0,
            beat: Beat::new(),
            flap: 0.0,
            open: 0.0,
            runs: Vec::new(),
            auras: Vec::new(),
            usual: None,
            since_aura: AURA_GAP,
            charge: 0.0,
            charge_shown: 0.0,
            sparks: Vec::new(),
            rng: Rng::default(),
        }
    }

    /// How many feathers a wing has in a display `height` points high.
    pub fn feathers(height: f32) -> usize {
        ((height / SPACING) as usize).clamp(FEWEST, MOST)
    }

    /// Moves on with `heard`: the levels heard now, the side they lean to
    /// and the seconds heard since the frame before (0: paused); `None`:
    /// nothing is heard, silence comes in for `dt` seconds.
    fn feed(&mut self, heard: Option<(&[f32], f32, f32)>, dt: f32, size: Vec2) {
        let bands = Self::feathers(size.y);
        let cap = ((size.x / 2.0 / PITCH) as usize).clamp(8, 2048) + 2;
        if self.columns.front().is_some_and(|c| c.levels.len() != bands) {
            self.columns.clear();
        }
        let (levels, lean, seconds) = match heard {
            Some((levels, lean, seconds)) => {
                let mut levels = levels.to_vec();
                levels.resize(bands, 0.0);
                (levels, lean, seconds)
            }
            None if self.still() => {
                *self = Wings::new();
                return;
            }
            None => (vec![0.0; bands], 0.0, dt),
        };
        while self.columns.len() < cap {
            self.columns.push_back(Column { levels: vec![0.0; bands], lean: 0.0 });
        }
        if seconds <= 0.0 {
            return;
        }
        self.time += seconds;
        let loud = levels.iter().sum::<f32>() / bands as f32;
        let wanted = smoothstep(loud * 2.4);
        let ease = if wanted > self.open { OPEN_S } else { FOLD_S };
        self.open += (wanted - self.open) * (1.0 - (-seconds / ease).exp());
        self.beat_wings(seconds);
        for run in &mut self.runs {
            run.0 += RUN_SPEED * seconds;
        }
        self.runs.retain(|r| r.0 < RUN_END);
        for aura in &mut self.auras {
            aura.0 += seconds;
        }
        self.auras.retain(|a| a.0 < AURA_S);
        for s in &mut self.sparks {
            s.age += seconds;
            s.way.y += 16.0 * seconds;
            s.way *= (-0.9 * seconds).exp();
            s.at += s.way * seconds;
        }
        self.sparks.retain(|s| s.age < SPARK_S);
        self.due += seconds / COLUMN_S;
        let new = self.due as usize;
        self.due -= new as f32;
        for _ in 0..new.min(cap) {
            self.columns.push_front(Column { levels: levels.clone(), lean });
        }
        self.columns.truncate(cap);
        if heard.is_some() && self.charged(loud, &levels, seconds) {
            // In a quiet piece it is fainter.
            self.auras.push((0.0, lerp(0.35, 1.0, smoothstep(loud * 2.0))));
        }
        if heard.is_some()
            && let Some(strength) = self.beat.struck()
        {
            let strength = strength.clamp(0.0, 1.0);
            self.runs.push((0.0, strength));
            self.shake(strength, size);
        }
    }

    /// The heart's charge moves on by `seconds`: true when a beat lets it go
    /// as an aura. The bass counts twice in the loudness, as it is felt.
    fn charged(&mut self, loud: f32, levels: &[f32], seconds: f32) -> bool {
        self.since_aura += seconds;
        let full = (self.charge / AURA_FULL).min(1.0);
        self.charge_shown += (full - self.charge_shown) * (1.0 - (-seconds / 0.12).exp());
        let low = &levels[..(levels.len() / 6).max(1)];
        let now = loud + 0.4 * low.iter().sum::<f32>() / low.len() as f32;
        // Broken samples would stay in the mean for good.
        if !now.is_finite() {
            return false;
        }
        let (mean, spread) = self.usual.unwrap_or((now, USUAL_LEAST * USUAL_LEAST));
        let part = 1.0 - (-seconds / USUAL_S).exp();
        let off = now - mean;
        self.usual = Some((mean + off * part, spread + (off * off - spread) * part));
        let Some(strength) = self.beat.struck().filter(|_| loud > 0.1) else {
            return false;
        };
        let strength = strength.clamp(0.0, 1.0);
        let over = off / spread.max(0.0).sqrt().max(USUAL_LEAST);
        self.charge += strength * strength * (1.0 + over.clamp(0.0, AURA_LOUD));
        let out = self.charge >= AURA_FULL && strength >= AURA_BEAT && self.since_aura >= AURA_GAP;
        if out {
            self.charge = 0.0;
            self.since_aura = 0.0;
        }
        out
    }

    /// The wings' beat moves on by `seconds`: with the tempo, a stroke
    /// down on every beat, second or fourth, whichever is not too quick
    /// for wings.
    fn beat_wings(&mut self, seconds: f32) {
        let r = &self.beat.rhythm;
        if !self.beat.locked() {
            self.flap = (self.flap + FLAP_HZ * seconds).fract();
            return;
        }
        let hz = r.bpm / 60.0;
        let every = [1u32, 2, 4].into_iter().find(|&n| hz / n as f32 <= FLAP_FAST).unwrap_or(4);
        let due = ((r.count % every) as f32 + r.phase.clamp(0.0, 1.0)) / every as f32;
        self.flap += hz / every as f32 * seconds;
        // Eased to where the tempo has them, the nearer way round.
        let off = due - self.flap;
        self.flap += (off - off.round()) * (1.0 - (-3.0 * seconds).exp());
        self.flap = self.flap.rem_euclid(1.0);
    }

    /// Sparks off the feathers, more for a stronger beat.
    fn shake(&mut self, strength: f32, size: Vec2) {
        let bands = Self::feathers(size.y);
        let wide = (size.x / 760.0).clamp(0.2, 2.0);
        for _ in 0..(SPARKS_A_BEAT * strength * wide).ceil() as usize {
            if self.sparks.len() >= SPARKS {
                break;
            }
            let side = if self.rng.unit() < 0.5 { -1.0 } else { 1.0 };
            let band = (self.rng.unit().powf(1.4) * bands as f32) as usize;
            let depth = band as f32 / (bands - 1) as f32;
            let u = self.rng.between(0.25, 0.9) * lerp(REACH.0, REACH.1, depth);
            let x = u * size.x / 2.0;
            let up = self.pose(u, depth) * size.y;
            self.sparks.push(Spark {
                at: vec2(side * x, -up),
                way: vec2(side * self.rng.between(14.0, 60.0), -self.rng.between(4.0, 34.0)),
                age: SPARK_S * self.rng.between(0.0, 0.4),
                size: self.rng.between(0.9, 1.9),
                band: depth,
            });
        }
    }

    /// Nothing is left to be seen.
    fn still(&self) -> bool {
        self.runs.is_empty()
            && self.auras.is_empty()
            && self.sparks.is_empty()
            && self.open < 0.02
            && self.columns.iter().all(|c| c.levels.iter().all(|&l| l <= 0.0))
    }

    /// How high the feather `depth` of the way from the first to the last
    /// is over the heart at `u` of the longest feather's length, with no
    /// sound in it (a share of the height).
    fn pose(&self, u: f32, depth: f32) -> f32 {
        // Up from the heart to the wrist, then gently down to the tip.
        let along = u / WRIST;
        let arch = lerp(ARCH.0, ARCH.1, depth.powf(0.85)) * along * (1.0 - along).exp();
        let turn = TAU * (self.flap - FLAP_LAG * u);
        // Quicker down than up.
        let stroke = -(turn + 0.4 * turn.sin()).sin();
        arch * lerp(FOLDED, 1.0, self.open)
            + FLAP * stroke * u.powf(1.3) * (1.0 - 0.45 * depth) * lerp(0.25, 1.0, self.open)
    }

    /// How far the sound lifts the feather there, `x` points out (a share
    /// of the height).
    fn swell(&self, x: f32, u: f32, band: usize, depth: f32, level: f32) -> f32 {
        let hold = smoothstep(u / ANCHOR);
        // In turns kept small: the clock runs for hours.
        let turn = x / lerp(WAVE_LONG, WAVE_SHORT, depth) - (HZ * self.time).fract();
        let swing = (TAU * (turn - LAG * band as f32)).sin();
        let swell = RISE * (1.0 - 0.35 * depth) * level.powf(POWER) * (LIFT + (1.0 - LIFT) * swing);
        hold * (swell + RUN * (1.0 - 0.6 * depth) * self.run_at(u))
    }

    /// The beats' light at `u`, fading as it runs.
    fn run_at(&self, u: f32) -> f32 {
        self.runs
            .iter()
            .map(|&(at, strength)| {
                let d = (u - at) / RUN_WIDTH;
                strength * (-d * d).exp() * (1.0 - 0.5 * at / RUN_END)
            })
            .sum()
    }

    /// The auras' radii in a display of `size`, and their light: growing
    /// quickly at first, as a blast does, and fading.
    fn spheres(&self, size: Vec2) -> impl Iterator<Item = (f32, f32)> {
        let reach = (AURA_REACH.0 * size.x).min(AURA_REACH.1 * size.y);
        self.auras.iter().map(move |&(age, strength)| {
            let part = (age / AURA_S).clamp(0.0, 1.0);
            let grown = 1.0 - (1.0 - part).powf(2.2);
            (reach * lerp(0.06, 1.0, grown), strength * (1.0 - part).powf(1.3))
        })
    }

    pub fn active(&self) -> bool {
        !self.columns.is_empty()
    }

    pub fn paint(&self, painter: &Painter, rect: Rect) {
        let Some(bands) = self.columns.front().map(|c| c.levels.len()) else {
            return;
        };
        if bands < 2 || rect.width() < 8.0 || rect.height() < 8.0 {
            return;
        }
        let painter = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
        let heart = pos2(rect.center().x, rect.top() + HEART * rect.height());
        let kick = self.beat.kick();
        let mut mesh = Mesh::default();
        self.halo(&mut mesh, rect, heart, kick);
        self.paint_auras(&mut mesh, rect, heart, 1.0);
        for band in 0..bands {
            for side in [-1.0, 1.0] {
                self.feather(&mut mesh, rect, heart, band, bands, side);
            }
        }
        // Over the wings too, fainter: the sphere holds them.
        self.paint_auras(&mut mesh, rect, heart, 0.4);
        self.heart(&mut mesh, rect, heart, kick);
        self.paint_sparks(&mut mesh, heart);
        painter.add(Shape::mesh(mesh));
    }

    /// The light behind the wings.
    fn halo(&self, mesh: &mut Mesh, rect: Rect, heart: Pos2, kick: f32) {
        let colours = palette::visual_for(Visual::Wings);
        let light = self.open * (0.1 + 0.16 * kick);
        // Gone before the display's bottom, or it is seen cut off there.
        let at = heart - vec2(0.0, 0.26 * rect.height());
        for (place, wide, tall, share) in [(0.45, 0.42, 0.54, 1.0), (0.85, 0.2, 0.5, 0.9)] {
            let radii = vec2(wide * rect.width() * (1.0 + 0.12 * kick), tall * rect.height());
            ellipse(mesh, at, radii, glow(colours.at(0.8, place), light * share));
        }
    }

    /// The auras: spheres of light, faint inside and brightest at the rim,
    /// where the eye looks along the shell, with a soft glow about it.
    fn paint_auras(&self, mesh: &mut Mesh, rect: Rect, heart: Pos2, share: f32) {
        const SIDES: u32 = 72;
        // From the middle out: the share of the radius, the light, the
        // colour's place (rose inside, azure at the rim).
        const SHELL: [(f32, f32, f32); 7] = [
            (0.0, 0.1, 0.9),
            (0.45, 0.13, 0.8),
            (0.75, 0.24, 0.65),
            (0.92, 0.52, 0.5),
            (1.0, 0.85, 0.3),
            (1.06, 0.3, 0.15),
            (1.22, 0.0, 0.05),
        ];
        let colours = palette::visual_for(Visual::Wings);
        let rings = SHELL.len() as u32;
        for (radius, light) in self.spheres(rect.size()) {
            let first = mesh.vertices.len() as u32;
            for i in 0..SIDES {
                let way = Vec2::angled(TAU * i as f32 / SIDES as f32);
                for (at, lit, place) in SHELL {
                    let c = colours.at(1.0, place).lerp_to_gamma(colours.peak(place), 0.5 * lit * light);
                    mesh.colored_vertex(heart + way * radius * at, glow(c, 0.75 * lit * light * share));
                }
            }
            for i in 0..SIDES {
                let (a, b) = (first + rings * i, first + rings * ((i + 1) % SIDES));
                for k in 0..rings - 1 {
                    mesh.add_triangle(a + k, a + k + 1, b + k + 1);
                    mesh.add_triangle(a + k, b + k + 1, b + k);
                }
            }
        }
    }

    /// The feather `band` of the wing on `side` (-1: the left).
    fn feather(&self, mesh: &mut Mesh, rect: Rect, heart: Pos2, band: usize, bands: usize, side: f32) {
        let colours = palette::visual_for(Visual::Wings);
        let ground = palette::list_bg();
        let depth = band as f32 / (bands - 1) as f32;
        let half = rect.width() / 2.0;
        let reach = lerp(REACH.0, REACH.1, depth);
        let levels: Vec<f32> = self
            .columns
            .iter()
            .map(|c| (c.levels[band] * (1.0 + LEAN * c.lean * side)).clamp(0.0, 1.0))
            .collect();
        let levels = smoothed(&levels);
        let level_at = |j: usize| levels[j.min(levels.len() - 1)];
        // The heart, then each column's place, on to the tip.
        let places: Vec<f32> = std::iter::once(0.0)
            .chain((0..levels.len()).map(|i| (i as f32 + self.due) * PITCH).filter(|&x| x > 0.0))
            .take_while(|&x| x <= reach * half)
            .collect();
        if places.len() < 2 {
            return;
        }
        let points: Vec<Pos2> = places
            .iter()
            .enumerate()
            .map(|(j, &x)| {
                let u = x / half;
                let up = self.pose(u, depth) + self.swell(x, u, band, depth, level_at(j.saturating_sub(1)));
                heart + vec2(side * x, -up * rect.height())
            })
            .collect();
        let shown = smoothstep(self.open * 3.0);
        let spheres: Vec<(f32, f32)> = self.spheres(rect.size()).collect();
        // Each point's colour, light and how struck it is.
        let lights: Vec<(Color32, f32, f32)> = places
            .iter()
            .enumerate()
            .map(|(i, &x)| {
                let (u, j) = (x / half, i.saturating_sub(1));
                let h = level_at(j).powf(POWER);
                let rose = ((level_at(j) - level_at(j + 4) - 0.02) * 5.0).clamp(0.0, 1.0);
                let run = (self.run_at(u) * (1.0 - 0.5 * depth)).clamp(0.0, 1.0);
                // At the heart the feathers lie on one another and their
                // lights add up to a white blot.
                let apart = smoothstep(u / 0.2);
                // An aura's shell lights the feathers where it cuts them.
                let shell: f32 = spheres
                    .iter()
                    .map(|&(radius, light)| {
                        let off = ((points[i] - heart).length() - radius) / (0.1 * rect.height());
                        light * (-off * off).exp()
                    })
                    .sum();
                let struck = (rose * h.sqrt() + 0.8 * run + 0.5 * shell).min(1.0) * (0.25 + 0.75 * apart);
                let lit = (0.2 + 0.95 * h.powf(0.75) + 0.6 * struck).min(1.0);
                // Out at the tip, the last third of the feather.
                let tip = 1.0 - smoothstep((u / reach - 0.62) / 0.38);
                let c = colours
                    .at((0.4 + h.sqrt()).min(1.0), depth)
                    .lerp_to_gamma(colours.peak(depth), (0.75 * struck + 0.25 * h * h).min(1.0));
                let lit = lit * (0.45 + 0.55 * apart);
                (c, lit * tip * (1.0 - 0.3 * u) * shown, struck)
            })
            .collect();
        // The veil: as deep as the feathers stand apart there, and more.
        let first = mesh.vertices.len() as u32;
        let mut rows = 0;
        for (j, &p) in points.iter().enumerate().step_by(2) {
            let u = places[j] / half;
            let (a, b) = (points[j.saturating_sub(3)], points[(j + 3).min(points.len() - 1)]);
            // Lit where it faces the heart.
            let steep = (a.y - b.y) / (b.x - a.x).abs().max(1e-3);
            let sheen = 0.5 - 0.5 * (steep * 1.6).clamp(-1.0, 1.0);
            let down = rect.height() * 0.19 * smoothstep(u / 0.3 + 0.15);
            let tip = 1.0 - smoothstep((u / reach - 0.6) / 0.4);
            let light = lights[j].1 * (0.14 + 0.44 * sheen);
            for (at, veiled, lit) in [(0.0, 1.0, 1.0), (0.45, 0.85, 0.4), (1.0, 0.0, 0.0)] {
                let c = ground.lerp_to_gamma(colours.at(0.9, depth), light * lit);
                mesh.colored_vertex(p + vec2(0.0, down * at), c.gamma_multiply(VEILS * veiled * tip * shown));
            }
            rows += 1;
        }
        for r in 1..rows {
            let (a, b) = (first + 3 * (r - 1), first + 3 * r);
            for k in 0..2 {
                mesh.add_triangle(a + k, a + k + 1, b + k + 1);
                mesh.add_triangle(a + k, b + k + 1, b + k);
            }
        }
        // `haze` wants its line to run right.
        let mut sparse: Vec<(Pos2, Color32)> = points
            .iter()
            .zip(&lights)
            .step_by(2)
            .zip(places.iter().step_by(2))
            .map(|((&p, &(c, lit, struck)), x)| {
                let apart = 0.15 + 0.85 * smoothstep(x / half / 0.2);
                (p, glow(c, apart * lit * (0.22 * lit + 0.3 * struck)))
            })
            .collect();
        if side < 0.0 {
            sparse.reverse();
        }
        let line: Vec<Pos2> = sparse.iter().map(|s| s.0).collect();
        haze(mesh, &line, 5.0, |i, _| sparse[i].1);
        ribbon(
            mesh,
            &points,
            |j| 0.42 + 0.3 * lights[j].1 + 0.2 * lights[j].2,
            |j, _| lights[j].0.gamma_multiply(lights[j].1),
            false,
        );
    }

    /// The light the feathers come out of, flaring on a beat.
    fn heart(&self, mesh: &mut Mesh, rect: Rect, heart: Pos2, kick: f32) {
        let colours = palette::visual_for(Visual::Wings);
        let (h, shown) = (rect.height(), smoothstep(self.open * 2.0));
        // The charge: a ball of light that grows with each beat, a streak
        // of light through it, trembling when it is nearly full. Only its
        // core whitens: the ball and its rim keep the colours.
        let full = self.charge_shown.clamp(0.0, 1.0);
        if full > 0.01 {
            let tremble = 1.0 + 0.07 * smoothstep((full - 0.6) / 0.4) * (TAU * (7.0 * self.time).fract()).sin();
            let r = (0.05 + 0.17 * full + 0.03 * kick) * tremble * h;
            let shown = shown * smoothstep(full * 6.0);
            let hue = |place: f32, light: f32| glow(colours.at(1.0, place), light * shown);
            ellipse(mesh, heart, vec2(2.4, 1.3) * r, hue(0.45, 0.2 + 0.35 * full));
            ellipse(mesh, heart, vec2(6.0, 0.28) * r, hue(0.7, 0.6 * full * full));
            ring(mesh, heart, 0.5 * r, 0.5 * r, hue(0.75, 0.25 + 0.25 * full));
            ring(mesh, heart, 0.88 * r, 0.14 * r, hue(0.5, 0.2 + 0.4 * full));
            let core = vec2(0.55, 0.55) * r;
            ellipse(mesh, heart, core, glow(colours.peak(0.75), (0.4 + 0.5 * full) * shown));
        }
        for (place, radii, light) in [
            (0.5, vec2(0.7 + 0.6 * kick, 0.25 + 0.04 * kick), 0.18 + 0.22 * kick),
            (0.75, vec2(0.18 + 0.12 * kick, 0.2 + 0.09 * kick), 0.35 + 0.3 * kick),
            (0.75, vec2(0.04 + 0.03 * kick, 0.11 + 0.08 * kick), 0.7 + 0.3 * kick),
        ] {
            let c = colours.at(1.0, place).lerp_to_gamma(colours.peak(place), light);
            ellipse(mesh, heart, radii * h, glow(c, light * shown));
        }
    }

    fn paint_sparks(&self, mesh: &mut Mesh, heart: Pos2) {
        let colours = palette::visual_for(Visual::Wings);
        for s in &self.sparks {
            let part = (s.age / SPARK_S).clamp(0.0, 1.0);
            let twinkle = 0.75 + 0.25 * (s.age * 9.0 * PI + 40.0 * s.band).sin();
            let light = (1.0 - part) * smoothstep(part * 8.0 + 0.3) * twinkle;
            let at = heart + s.at;
            spot(mesh, at, 4.0 * s.size, glow(colours.at(1.0, s.band), 0.3 * light));
            spot(mesh, at, s.size, glow(colours.peak(s.band), light));
        }
    }
}

/// The side the sound heard leans to: from the mid and the side of its
/// samples, -1 only on the left, 1 only on the right.
fn lean(mid: &[f32], side: &[f32]) -> f32 {
    let (mut left, mut right) = (0.0f32, 0.0f32);
    for (m, s) in mid.iter().zip(side) {
        left += (m + s) * (m + s);
        right += (m - s) * (m - s);
    }
    let (left, right) = (left.sqrt(), right.sqrt());
    let all = left + right;
    if all > 1e-4 && all.is_finite() { (right - left) / all } else { 0.0 }
}

impl Scene for Wings {
    fn stereo(&self) -> bool {
        true
    }

    fn hear(&mut self, sound: &Sound, size: Vec2) {
        self.beat.hear(sound);
        self.beat.follow(sound.heard.is_some(), sound.clock.elapsed());
        let side = match sound.last(2048) {
            Some((mid, Some(side))) => lean(mid, side),
            _ => 0.0,
        };
        let levels = sound.levels_heard(Wings::feathers(size.y));
        let heard = levels.as_ref().map(|(l, seconds)| (l.as_slice(), side, *seconds));
        self.feed(heard, sound.clock.dt, size);
    }

    fn paint(&mut self, painter: &Painter, rect: Rect) {
        Wings::paint(self, painter, rect);
    }

    fn active(&self) -> bool {
        Wings::active(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: Vec2 = Vec2::new(760.0, 118.0);

    fn play(w: &mut Wings, level: f32, seconds: f32) {
        let levels = vec![level; Wings::feathers(SIZE.y)];
        for _ in 0..(seconds / 0.02) as usize {
            w.feed(Some((&levels, 0.0, 0.02)), 0.02, SIZE);
        }
    }

    #[test]
    fn the_wings_open_with_the_sound_and_fold_when_it_stops() {
        let mut w = Wings::new();
        play(&mut w, 0.6, 3.0);
        assert!(w.open > 0.9, "{}", w.open);
        // The first feather over the last, along the whole wing.
        for i in 1..20 {
            let u = i as f32 / 20.0;
            assert!(w.pose(u, 0.0) > w.pose(u, 0.5) && w.pose(u, 0.5) > w.pose(u, 1.0));
        }
        // Paused, they stand.
        let (time, flap, due) = (w.time, w.flap, w.due);
        w.feed(Some((&[0.6; 21], 0.0, 0.0)), 0.5, SIZE);
        assert_eq!((time, flap, due), (w.time, w.flap, w.due));
        for _ in 0..1000 {
            w.feed(None, 0.02, SIZE);
        }
        assert!(!w.active());
    }

    #[test]
    fn a_beat_runs_to_the_tips_and_shakes_sparks_off() {
        let mut w = Wings::new();
        play(&mut w, 0.5, 1.0);
        assert!(w.runs.is_empty() && w.sparks.is_empty());
        w.beat.pulse.struck = Some(1.0);
        play(&mut w, 0.5, 0.03);
        w.beat.pulse.struck = None;
        assert!(w.runs.len() == 1 && !w.sparks.is_empty());
        play(&mut w, 0.5, 0.3);
        assert!(w.run_at(0.45) > 0.5 && w.run_at(0.0) < 0.1);
        play(&mut w, 0.5, 2.0);
        assert!(w.runs.is_empty() && w.sparks.is_empty());
        w.beat.pulse.struck = Some(1.0);
        play(&mut w, 0.5, 1.0);
        assert!(w.sparks.len() <= SPARKS);
    }

    #[test]
    fn the_beats_charge_an_aura_that_grows_and_goes() {
        // A beat every half a second: how many until the aura.
        let beats = |w: &mut Wings, strength: f32, level: f32| {
            for n in 1..100 {
                w.beat.pulse.struck = Some(strength);
                play(w, level, 0.021);
                w.beat.pulse.struck = None;
                if w.since_aura == 0.0 {
                    return n;
                }
                play(w, 0.5, 0.5);
            }
            100
        };
        let mut w = Wings::new();
        play(&mut w, 0.5, 5.0);
        // As loud as the music: as many as fill it; weak ones never let
        // it go; louder ones sooner.
        assert_eq!(beats(&mut w, 1.0, 0.5), AURA_FULL as i32);
        assert_eq!(w.auras.len(), 1);
        let (radius, light) = w.spheres(SIZE).next().unwrap();
        play(&mut w, 0.5, 0.3);
        let (later, fainter) = w.spheres(SIZE).next().unwrap();
        assert!(later > radius && fainter < light && later < SIZE.x / 2.0);
        play(&mut w, 0.5, AURA_S);
        assert!(w.auras.is_empty());
        play(&mut w, 0.5, AURA_GAP);
        assert!(beats(&mut w, 1.0, 0.7) < AURA_FULL as i32);
        assert_eq!(beats(&mut w, AURA_BEAT - 0.1, 0.5), 100);
        // The charge is seen, and gone with the aura.
        assert!(w.charge_shown > 0.9);
        w.beat.pulse.struck = Some(1.0);
        play(&mut w, 0.5, 0.021);
        w.beat.pulse.struck = None;
        play(&mut w, 0.5, 1.0);
        assert!(w.charge_shown < 0.1);
    }

    #[test]
    fn the_stroke_goes_down_on_the_beat() {
        let mut w = Wings::new();
        w.open = 1.0;
        let hz = 2.0;
        for i in 0..1000 {
            let beats = 0.37 + i as f32 * 0.02 * hz;
            w.beat.rhythm.bpm = 60.0 * hz;
            w.beat.rhythm.locked = true;
            w.beat.rhythm.count = beats as u32;
            w.beat.rhythm.phase = beats.fract();
            w.beat.follow(true, 0.02);
            w.beat_wings(0.02);
        }
        // Two beats a second: a stroke every fourth.
        let due = (0.37 + 1000.0 * 0.02 * hz) / 4.0;
        let off = w.flap - due.fract();
        assert!((off - off.round()).abs() < 0.03, "{off}");
        w.flap = 0.98;
        let before = w.pose(0.1, 0.0);
        w.flap = 0.08;
        assert!(w.pose(0.1, 0.0) < before);
    }

    #[test]
    fn the_sound_leans_to_its_channel() {
        let mid = [0.5, -0.5, 0.25];
        assert!((lean(&mid, &mid) + 1.0).abs() < 1e-5);
        assert!((lean(&mid, &[-0.5, 0.5, -0.25]) - 1.0).abs() < 1e-5);
        assert_eq!(lean(&mid, &[0.0; 3]), 0.0);
        assert_eq!(lean(&[0.0; 3], &[0.0; 3]), 0.0);
        assert_eq!(lean(&[f32::NAN], &[0.0]), 0.0);
    }
}
