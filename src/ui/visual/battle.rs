//! Space battle: a dogfight seen from a cockpit (the user's idea: coloured
//! lasers flying out of the middle). Fighters weave ahead of the viewer;
//! as notes start in the bands (`Analysis::starts`) twin bolts fly out of
//! the middle, from a fleet too far to see, past the viewer, each band in its colour, and the
//! bands' levels keep up a crossfire far off. A beat is a hit: a fighter
//! blows up (a flash, a shock ring, debris, a flare across the display).
//! While the tempo is sure the viewer's four guns at the corners fire
//! before the beat (`BeatInfo::next_in`), so the salvo reaches the fighter
//! as the beat is heard; without it they fire on the beat itself. A strong
//! beat also strikes the viewer's shield, a wave of light running over its
//! hexagons from the hit. Behind it all a planet's lit rim, brighter with
//! the bass, faint stars and a nebula; the ship rolls slowly and shakes
//! on the beats. Everything is kept in shares of the display and a depth,
//! so a resize moves nothing. Paused, all stands; stopped, it fades away.

use std::f32::consts::{PI, TAU};

use egui::{Color32, Mesh, Painter, Pos2, Rect, Vec2, pos2, vec2};

use super::draw::{Rng, ellipse, glow, level_at, ribbon};
use super::scene::{Beat, Scene, Sound};
use crate::audio::analysis::{Needs, OnsetLayout};
use crate::palette::{self, VisualPalette};
use crate::settings::Visual;

/// The bands of the levels fed.
pub const BANDS: usize = 20;
/// The bands gathered into this many for the notes, two to a colour.
pub const GROUPS: usize = 10;
const COLOURS: usize = 5;
/// A group fires at most this often; at most `MOST_BOLTS` fly at once.
const FIRE_GAP_S: f32 = 0.1;
const MOST_BOLTS: usize = 64;
/// The far crossfire: this many bolts a second of a group at its full
/// level (squared), at this depth.
const CROSSFIRE: f32 = 1.6;
const CROSSFIRE_Z: f32 = 3.2;
/// A bolt past the viewer flies this long, from depth `FROM_Z` to `TO_Z`,
/// and is this share of its flight long.
const FLIGHT_S: f32 = 0.6;
const FROM_Z: f32 = 2.2;
const TO_Z: f32 = 0.22;
const LENGTH: f32 = 0.17;
/// The guns' salvo takes this long to its target: fired as long before a
/// beat known to come.
const SALVO_S: f32 = 0.2;
/// A beat this much before the one a salvo is fired for is another one.
const EARLY_S: f32 = 0.07;
/// Two beats within this are one (a beat of the bar, then its drum a
/// little late): the second takes the same fighter, if it is the stronger.
const SAME_S: f32 = 0.12;
/// The guns, in shares of the half size as seen, and their depth.
const GUNS: [Vec2; 4] = [
    vec2(-0.97, 0.9),
    vec2(0.97, 0.9),
    vec2(-0.97, -0.9),
    vec2(0.97, -0.9),
];
const GUNS_Z: f32 = 0.45;
/// Fighters at once: in a display wider than `WIDE` heights and in a
/// narrower one.
const FIGHTERS: [usize; 2] = [4, 2];
const WIDE: f32 = 5.0;
/// A fighter comes in over `ENTER_S`; it is destroyed by a beat from
/// `KILL` once it is in, at most one every `KILL_GAP_S`; else only hit.
const ENTER_S: f32 = 0.7;
const KILL: f32 = 0.5;
const KILL_GAP_S: f32 = 0.35;
/// A blast is over after this long.
const BLAST_S: f32 = 1.1;
/// A beat from `STRONG` strikes the shield, at most every `SHIELD_GAP_S`;
/// its wave lasts `SHIELD_S`.
const STRONG: f32 = 0.8;
const SHIELD_GAP_S: f32 = 1.7;
const SHIELD_S: f32 = 0.9;
/// The stars, all of them seen in a full bar's display, fewer in a smaller
/// one (one for `PER_STAR` square points), at least `LEAST_STARS`.
const STARS: usize = 110;
const PER_STAR: f32 = 600.0;
const LEAST_STARS: usize = 20;
/// The stars' drift outwards, in depths a second.
const DRIFT: f32 = 0.05;
/// The scene comes in over `APPEAR_S` and fades over `FADE_S` once nothing
/// is heard.
const APPEAR_S: f32 = 0.4;
const FADE_S: f32 = 1.2;
/// The bands' levels fall the whole way in this long.
const FALL_S: f32 = 0.35;
/// The most of a frame taken (after a stall the scene does not jump).
const MOST_DT: f32 = 0.1;
/// The widths are for a display this high (the full bar's).
const REFERENCE_HEIGHT: f32 = 118.0;

/// A place ahead of the viewer: shares of the half size at depth 1, and
/// the depth.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Place {
    x: f32,
    y: f32,
    z: f32,
}

impl Place {
    /// The place seen at `at` (shares of the half size) at depth `z`.
    fn seen(at: Vec2, z: f32) -> Place {
        Place { x: at.x * z, y: at.y * z, z }
    }

    /// Where it is seen, in shares of the half size.
    fn screen(self) -> Vec2 {
        vec2(self.x, self.y) / self.z.max(0.05)
    }

    fn to(self, other: Place, t: f32) -> Place {
        let mix = |a: f32, b: f32| a + (b - a) * t;
        Place {
            x: mix(self.x, other.x),
            y: mix(self.y, other.y),
            z: mix(self.z, other.z),
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Bolt {
    from: Place,
    to: Place,
    age: f32,
    flight: f32,
    /// Its place in the colours across, and its light and width (1: full).
    place: f32,
    power: f32,
}

impl Bolt {
    /// The shares of the way its tail and its head are at (`None`: gone).
    fn span(&self) -> Option<(f32, f32)> {
        let p = self.age / self.flight.max(1e-3);
        (p < 1.0 + LENGTH).then(|| ((p - LENGTH).max(0.0), p.min(1.0)))
    }
}

/// A fighter weaving ahead: its place is a function of its age, so a
/// salvo can be aimed at where it will be.
#[derive(Clone, Copy, Debug)]
struct Fighter {
    age: f32,
    /// The middle of its weaving, as seen, and its reach about it.
    about: Vec2,
    reach: Vec2,
    rate: Vec2,
    phase: Vec2,
    depth: f32,
    /// The side it comes in from (-1 or 1).
    side: f32,
    place: f32,
}

impl Fighter {
    fn at(&self, age: f32) -> Place {
        let weave = |k: usize| (self.rate[k] * age + self.phase[k]).sin();
        let mut seen = self.about + self.reach * vec2(weave(0), weave(1));
        let left = 1.0 - (age / ENTER_S).clamp(0.0, 1.0);
        seen.x += self.side * 1.6 * left * left;
        let z = self.depth * (1.0 + 0.25 * (0.6 * self.rate.x * age + self.phase.y).sin());
        Place::seen(seen, z)
    }
}

#[derive(Clone, Copy, Debug)]
struct Debris {
    way: Vec2,
    reach: f32,
    life: f32,
}

#[derive(Clone, Debug)]
struct Blast {
    at: Place,
    age: f32,
    place: f32,
    /// Its size (1: a fighter destroyed by a full beat).
    power: f32,
    /// The shock ring's tilt and how flat it is seen.
    tilt: f32,
    flat: f32,
    debris: Vec<Debris>,
}

/// A hit on the viewer's shield.
#[derive(Clone, Copy, Debug)]
struct Hit {
    at: Vec2,
    age: f32,
    power: f32,
    place: f32,
}

/// A salvo in flight for a beat to come: the fighter and the seconds left.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Aim {
    fighter: usize,
    due: f32,
}

#[derive(Clone, Copy, Debug)]
struct Star {
    at: Vec2,
    z: f32,
    light: f32,
}

pub struct Battle {
    /// The beat heard and the tempo (`scene::Beat`), set before each feed.
    pub beat: Beat,
    /// The notes started in each group since the frame before, set before
    /// each feed.
    pub starts: Vec<f32>,
    levels: Vec<f32>,
    bolts: Vec<Bolt>,
    fighters: Vec<Fighter>,
    blasts: Vec<Blast>,
    hits: Vec<Hit>,
    stars: Vec<Star>,
    aim: Option<Aim>,
    /// Since each group last fired, and its share of the next bolt of the
    /// crossfire.
    since: [f32; GROUPS],
    owed: [f32; GROUPS],
    since_kill: f32,
    since_shield: f32,
    /// The fighter hit last, so the next beat takes another, the beat's
    /// strength and the time since.
    last: usize,
    last_strength: f32,
    since_strike: f32,
    /// The ship's roll and the one it leans to, in radians.
    roll: f32,
    lean: f32,
    /// The sound heard, in seconds: the sway's clock.
    time: f32,
    /// How much the scene shows, 0–1.
    presence: f32,
    rng: Rng,
}

impl Default for Battle {
    fn default() -> Self {
        Self::new()
    }
}

impl Battle {
    pub fn new() -> Battle {
        let mut rng = Rng::default();
        let stars = (0..STARS)
            .map(|_| Star {
                at: vec2(rng.between(-1.6, 1.6), rng.between(-1.6, 1.6)),
                z: rng.between(0.7, 2.0),
                light: rng.between(0.15, 0.8),
            })
            .collect();
        Battle {
            beat: Beat::new(),
            starts: Vec::new(),
            levels: vec![0.0; GROUPS],
            bolts: Vec::new(),
            fighters: Vec::new(),
            blasts: Vec::new(),
            hits: Vec::new(),
            stars,
            aim: None,
            since: [FIRE_GAP_S; GROUPS],
            owed: [0.0; GROUPS],
            since_kill: KILL_GAP_S,
            since_shield: SHIELD_GAP_S,
            last: 0,
            last_strength: 0.0,
            since_strike: SAME_S,
            roll: 0.0,
            lean: 0.03,
            time: 0.0,
            presence: 0.0,
            rng,
        }
    }

    /// Moves on by `dt` seconds with the levels heard now (`None`:
    /// nothing, the battle fades; `moved` false: paused, all stands) in a
    /// display of `size`.
    pub fn feed(&mut self, levels: Option<&[f32]>, moved: bool, dt: f32, size: Vec2) {
        if size.x < 8.0 || size.y < 8.0 || (levels.is_some() && !moved) {
            return;
        }
        let dt = dt.min(MOST_DT);
        if levels.is_some() {
            self.presence = (self.presence + dt / APPEAR_S).min(1.0);
        } else if self.presence > 0.0 {
            self.presence = (self.presence - dt / FADE_S).max(0.0);
            if self.presence <= 0.0 {
                *self = Battle::new();
                return;
            }
        } else {
            return;
        }
        self.beat.follow(levels.is_some(), dt);
        self.advance(dt, size);
        for (g, shown) in self.levels.iter_mut().enumerate() {
            let heard = levels.map_or(0.0, |l| level_at(l, g as f32 / (GROUPS - 1) as f32));
            *shown = heard.max(*shown - dt / FALL_S);
        }
        if levels.is_none() {
            self.aim = None;
            return;
        }
        let mut starts = std::mem::take(&mut self.starts);
        starts.resize(GROUPS, 0.0);
        for (g, &strength) in starts.iter().enumerate() {
            if strength > 0.0 && self.since[g] >= FIRE_GAP_S {
                self.since[g] = 0.0;
                self.fire(g, strength);
            }
            self.owed[g] += CROSSFIRE * self.levels[g] * self.levels[g] * dt;
            if self.owed[g] >= 1.0 {
                self.owed[g] = self.rng.between(0.0, 0.5);
                self.crossfire(g);
            }
        }
        if let Some(strength) = self.beat.struck() {
            self.strike(strength);
        }
        let next = self.beat.rhythm.next_in;
        if self.beat.locked() && self.aim.is_none() && next > 0.5 * SALVO_S && next <= SALVO_S {
            let fighter = self.target();
            let f = &self.fighters[fighter];
            let to = f.at(f.age + next);
            self.salvo(to, next, 1.0);
            self.aim = Some(Aim { fighter, due: next });
        }
    }

    /// What is in flight moves on by `dt`.
    fn advance(&mut self, dt: f32, size: Vec2) {
        self.time += dt;
        for s in &mut self.since {
            *s += dt;
        }
        self.since_kill += dt;
        self.since_strike += dt;
        self.since_shield += dt;
        self.roll += (self.lean - self.roll) * (1.0 - (-dt / 0.6).exp());
        for b in &mut self.bolts {
            b.age += dt;
        }
        self.bolts.retain(|b| b.span().is_some());
        for b in &mut self.blasts {
            b.age += dt;
        }
        self.blasts.retain(|b| b.age < BLAST_S);
        for h in &mut self.hits {
            h.age += dt;
        }
        self.hits.retain(|h| h.age < SHIELD_S);
        for f in &mut self.fighters {
            f.age += dt;
        }
        let count = FIGHTERS[usize::from(size.x < WIDE * size.y)];
        self.fighters.truncate(count);
        while self.fighters.len() < count {
            let fighter = self.fighter();
            self.fighters.push(fighter);
        }
        if let Some(aim) = &mut self.aim {
            aim.due -= dt;
            // The beat never came (the tempo lost), or its fighter is gone
            // with a narrower display.
            if aim.due < -EARLY_S || aim.fighter >= count {
                self.aim = None;
            }
        }
        for s in &mut self.stars {
            s.z -= DRIFT * dt;
            let seen = s.at / s.z.max(0.1);
            if seen.x.abs().max(seen.y.abs()) > 1.3 && s.z < 1.2 {
                s.z = 2.0;
                s.at = vec2(self.rng.between(-1.6, 1.6), self.rng.between(-1.6, 1.6));
            }
        }
    }

    fn side(&mut self) -> f32 {
        if self.rng.unit() < 0.5 { -1.0 } else { 1.0 }
    }

    fn fighter(&mut self) -> Fighter {
        let side = self.side();
        Fighter {
            age: 0.0,
            about: vec2(side * self.rng.between(0.1, 0.5), self.rng.between(-0.2, 0.15)),
            reach: vec2(self.rng.between(0.12, 0.32), self.rng.between(0.2, 0.42)),
            rate: vec2(self.rng.between(0.9, 1.7), self.rng.between(1.3, 2.4)),
            phase: vec2(self.rng.between(0.0, TAU), self.rng.between(0.0, TAU)),
            depth: self.rng.between(1.1, 1.9),
            side,
            place: self.rng.next().is_multiple_of(2) as u8 as f32 * 0.5 + 0.25,
        }
    }

    /// The fighter the next beat takes: one in already, not the last hit.
    fn target(&mut self) -> usize {
        let n = self.fighters.len();
        let from = (self.rng.next() % n as u64) as usize;
        (0..n)
            .map(|i| (from + i) % n)
            .find(|&i| i != self.last && self.fighters[i].age > ENTER_S)
            .unwrap_or(from)
    }

    fn push(&mut self, bolt: Bolt) {
        if self.bolts.len() < MOST_BOLTS {
            self.bolts.push(bolt);
        }
    }

    /// A note started in group `g`: twin bolts from the fleet far ahead, in
    /// the middle, past the viewer.
    fn fire(&mut self, g: usize, strength: f32) {
        let seen = vec2(self.rng.between(-0.2, 0.2), self.rng.between(-0.3, 0.3));
        let from = Place::seen(seen, FROM_Z);
        // Out to the side they start on, mostly: they fan out.
        let side = if self.rng.unit() < 0.8 { from.x.signum() } else { self.side() };
        let out = vec2(side * self.rng.between(0.5, 1.9), self.rng.between(-1.7, 1.7));
        // Within the display for long, past its edge at the end.
        let to = Place::seen(out * 1.3, TO_Z);
        let apart = 0.035;
        for k in [-1.0, 1.0] {
            let aside = |p: Place| Place { x: p.x + 0.3 * k * apart, y: p.y + k * apart, z: p.z };
            self.push(Bolt {
                from: aside(from),
                to: aside(to),
                age: 0.0,
                flight: FLIGHT_S,
                place: colour_of(g),
                power: 0.55 + 0.45 * strength.min(1.0),
            });
        }
    }

    /// A bolt far off, across the display one way or the other.
    fn crossfire(&mut self, g: usize) {
        let side = self.side();
        let from = vec2(-side * self.rng.between(0.2, 1.0), self.rng.between(-0.8, 0.4));
        let to = from + vec2(side * self.rng.between(0.7, 1.1), self.rng.between(-0.35, 0.35));
        let bolt = Bolt {
            from: Place::seen(from, CROSSFIRE_Z),
            to: Place::seen(to, CROSSFIRE_Z),
            age: 0.0,
            flight: 0.55,
            place: colour_of(g),
            power: 0.5,
        };
        self.push(bolt);
    }

    /// The viewer's four guns fire at `to`, reaching it in `flight`.
    fn salvo(&mut self, to: Place, flight: f32, power: f32) {
        for gun in GUNS {
            // Over the most in flight: a salvo is never left out.
            self.bolts.push(Bolt {
                from: Place::seen(gun, GUNS_Z),
                to,
                age: 0.0,
                flight,
                place: 0.0,
                power,
            });
        }
    }

    /// A beat of `strength`: a fighter hit, the one a salvo was fired at
    /// if this is its beat; a strong one strikes the shield too.
    fn strike(&mut self, strength: f32) {
        let again = self.since_strike < SAME_S;
        if again && strength <= self.last_strength {
            return;
        }
        self.since_strike = 0.0;
        self.last_strength = strength;
        let aimed = self.aim.filter(|a| a.due <= EARLY_S);
        let fighter = match aimed {
            Some(aim) => {
                self.aim = None;
                aim.fighter
            }
            None if again => self.last,
            None => self.target(),
        };
        let f = self.fighters[fighter];
        let mut at = f.at(f.age);
        let full = 0.55 + 0.45 * strength;
        // Destroyed already by the first of two beats in one: its blast
        // grows (another fighter is coming in in its place).
        let gone = again && fighter == self.last && self.since_kill < SAME_S;
        if gone && let Some(blast) = self.blasts.last_mut() {
            blast.power = blast.power.max(full);
            at = blast.at;
        } else {
            let killed = strength >= KILL && self.since_kill >= KILL_GAP_S && f.age > ENTER_S;
            if killed {
                self.since_kill = 0.0;
                self.fighters[fighter] = self.fighter();
            }
            self.blast(at, f.place, if killed { full } else { 0.3 });
        }
        self.last = fighter;
        if aimed.is_none() && !again && !self.beat.locked() {
            // No beat foretold: the guns answer it.
            let deep = Place::seen(at.screen() * 0.6, 4.0);
            self.salvo(deep, 1.4 * SALVO_S, 0.8);
        }
        let strong = strength >= STRONG || self.beat.downbeat();
        if strong && self.since_shield >= SHIELD_GAP_S {
            self.since_shield = 0.0;
            // Away from the blast, so both are seen.
            let side = -at.x.signum();
            self.lean = -side * self.rng.between(0.02, 0.05);
            let at = vec2(side * self.rng.between(0.35, 0.8), self.rng.between(-0.4, 0.4));
            let place = colour_of((self.rng.next() % GROUPS as u64) as usize);
            self.hits.push(Hit { at, age: 0.0, power: strength.max(0.7), place });
        }
    }

    fn blast(&mut self, at: Place, place: f32, power: f32) {
        let count = (10.0 + 34.0 * power) as usize;
        let debris = (0..count)
            .map(|_| {
                let a = self.rng.between(0.0, TAU);
                Debris {
                    way: vec2(a.cos(), a.sin()),
                    reach: self.rng.between(0.35, 1.25),
                    life: self.rng.between(0.45, 1.0),
                }
            })
            .collect();
        let blast = Blast {
            at,
            age: 0.0,
            place,
            power,
            tilt: self.rng.between(-0.45, 0.45),
            flat: self.rng.between(0.22, 0.5),
            debris,
        };
        self.blasts.push(blast);
    }

    /// Something still shows: keep repainting.
    pub fn active(&self) -> bool {
        self.presence > 0.0
    }

    pub fn paint(&self, painter: &Painter, rect: Rect) {
        if self.presence <= 0.0 || rect.width() < 8.0 || rect.height() < 8.0 {
            return;
        }
        let painter = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
        let colours = palette::visual_for(Visual::Battle);
        let dark = colours.is_dark();
        let h = rect.height();
        let t = self.time;
        let kick = self.beat.kick() * self.beat.kick();
        let shake = vec2((61.0 * t).sin(), (47.0 * t).cos()) * 0.018 * h * kick;
        let sway = vec2(0.05 * (0.31 * t).sin(), 0.12 * (0.43 * t + 1.0).sin());
        let half = rect.size() * 0.5;
        let roll = self.roll + 0.02 * (0.27 * t).sin();
        let mut pen = Pen {
            mesh: Mesh::default(),
            colours,
            dark,
            light: self.presence,
            haze: if dark { 1.0 } else { 0.55 },
            thin: (h / REFERENCE_HEIGHT).clamp(0.45, 1.6),
            h,
            rect,
            centre: rect.center() + sway * half + shake,
            half,
            turn: vec2(roll.cos(), roll.sin()),
        };
        self.paint_sky(&mut pen);
        for b in &self.bolts {
            pen.bolt(b);
        }
        for f in &self.fighters {
            pen.fighter(f);
        }
        for b in &self.blasts {
            pen.blast(b);
        }
        for hit in &self.hits {
            pen.shield(hit);
        }
        painter.add(pen.mesh);
    }

    /// The nebula, the stars and the planet's rim.
    fn paint_sky(&self, pen: &mut Pen) {
        let h = pen.h;
        let bass = self.levels[..2].iter().sum::<f32>() / 2.0;
        let treble = self.levels[GROUPS - 3..].iter().sum::<f32>() / 3.0;
        for (at, radii, place, light) in [
            (vec2(-0.55, -0.25), vec2(2.1, 0.75), 0.95, 0.07 + 0.09 * treble),
            (vec2(-0.1, 0.35), vec2(1.7, 0.6), 0.75, 0.06 + 0.08 * bass),
            (vec2(0.6, -0.4), vec2(1.9, 0.7), 0.0, 0.04 + 0.08 * bass),
        ] {
            let at = pen.seen(at);
            let c = pen.tint(place, 0.6);
            let c = pen.lit(c, light * pen.haze);
            ellipse(&mut pen.mesh, at, radii * h, c);
        }
        // The planet: a great circle, most of it under the display, its
        // rim lit from the left.
        let radius = 2.4 * h;
        let middle = pen.seen(vec2(0.5, 0.45)) + vec2(0.0, radius);
        let count = ((pen.rect.area() / PER_STAR) as usize).clamp(LEAST_STARS, STARS);
        for s in &self.stars[..count] {
            let p = pen.seen(s.at / s.z);
            if !pen.rect.contains(p) || (p - middle).length() < radius {
                continue;
            }
            let near = (2.0 - s.z).clamp(0.0, 0.3) / 0.3;
            let c = pen.colours.peak(0.7);
            let c = pen.lit(c, s.light * near);
            pen.dot(p, (0.55 + 0.5 * s.light) * pen.thin.max(0.7), c);
        }
        const STEPS: usize = 40;
        let light = (0.45 + 0.55 * bass) * pen.haze;
        let edge = pen.tint(0.75, 1.0);
        let hot = edge.lerp_to_gamma(pen.colours.peak(0.75), 0.6);
        // From the rim: how far (heights, out positive) and how lit.
        let rings = [
            (0.2, edge, 0.0),
            (0.06, edge, 0.16),
            (0.012, edge, 0.5),
            (0.0, hot, 0.9),
            (-0.012, edge, 0.42),
            (-0.1, edge, 0.13),
            (-0.4, edge, 0.0),
        ];
        let base = pen.mesh.vertices.len() as u32;
        for i in 0..=STEPS {
            let across = i as f32 / STEPS as f32 * 2.0 - 1.0;
            let a = 1.1 * across;
            let way = vec2(a.sin(), -a.cos());
            let lit = (0.5 - 0.55 * across).clamp(0.05, 1.0).powf(1.3);
            for (out, colour, share) in rings {
                let c = pen.lit(colour, share * lit * light);
                pen.mesh.colored_vertex(middle + way * (radius + out * h), c);
            }
        }
        let n = rings.len() as u32;
        for i in 0..STEPS as u32 {
            for k in 0..n - 1 {
                let a = base + i * n + k;
                pen.mesh.add_triangle(a, a + 1, a + n + 1);
                pen.mesh.add_triangle(a, a + n + 1, a + n);
            }
        }
    }
}

/// The colour's place of group `g`: two groups to each of `COLOURS`.
fn colour_of(g: usize) -> f32 {
    (g * COLOURS / GROUPS) as f32 / (COLOURS - 1) as f32
}

/// What paints a frame: the mesh and the view.
struct Pen {
    mesh: Mesh,
    colours: VisualPalette,
    dark: bool,
    /// How much the scene shows.
    light: f32,
    /// Glows lie over a light ground rather than adding to it: softer.
    haze: f32,
    thin: f32,
    h: f32,
    rect: Rect,
    centre: Pos2,
    half: Vec2,
    /// The ship's roll: its cosine and sine.
    turn: Vec2,
}

impl Pen {
    /// The point of the display where `at` (shares of the half size) is
    /// seen.
    fn seen(&self, at: Vec2) -> Pos2 {
        let v = at * self.half;
        let Vec2 { x: c, y: s } = self.turn;
        self.centre + vec2(v.x * c - v.y * s, v.x * s + v.y * c)
    }

    /// The colour of `place`; a palette telling the level by its colours
    /// is read by the place too, so the bands still differ.
    fn tint(&self, place: f32, power: f32) -> Color32 {
        if self.colours.by_level() {
            self.colours.at(0.4 + 0.6 * place, place)
        } else {
            self.colours.at(0.75 + 0.25 * power, place)
        }
    }

    fn lit(&self, colour: Color32, alpha: f32) -> Color32 {
        glow(colour, alpha * self.light, self.dark)
    }

    /// `colour` white-hot by `share` on a dark theme.
    fn hot(&self, colour: Color32, share: f32) -> Color32 {
        if self.dark { colour.lerp_to_gamma(Color32::WHITE, share) } else { colour }
    }

    fn dot(&mut self, at: Pos2, r: f32, colour: Color32) {
        let base = self.mesh.vertices.len() as u32;
        for d in [vec2(0.0, -r), vec2(r, 0.0), vec2(0.0, r), vec2(-r, 0.0)] {
            self.mesh.colored_vertex(at + d, colour);
        }
        self.mesh.add_triangle(base, base + 1, base + 2);
        self.mesh.add_triangle(base, base + 2, base + 3);
    }

    fn bolt(&mut self, b: &Bolt) {
        let Some((tail, head)) = b.span() else {
            return;
        };
        let colour = self.tint(b.place, b.power);
        let start = self.seen(b.from.screen());
        if b.age < 0.12 {
            // The muzzle's flash.
            let fade = 1.0 - b.age / 0.12;
            let r = self.h * (0.1 + 0.05 / b.from.z) * b.power;
            let c = self.lit(self.hot(colour, 0.4), 0.7 * fade * self.haze);
            ellipse(&mut self.mesh, start, Vec2::splat(r), c);
        }
        // Close together at the ends, where it narrows and fades.
        const ALONG: [f32; 8] = [0.0, 0.05, 0.14, 0.38, 0.62, 0.86, 0.95, 1.0];
        const ROUND: [f32; 8] = [0.0, 0.5, 0.85, 1.0, 1.0, 1.0, 0.75, 0.0];
        const LAST: usize = ALONG.len() - 1;
        let mut points = [Pos2::ZERO; LAST + 1];
        let mut widths = [0.0f32; LAST + 1];
        for (i, along) in ALONG.iter().enumerate() {
            let p = b.from.to(b.to, tail + (head - tail) * along);
            points[i] = self.seen(p.screen());
            widths[i] = self.thin * b.power * (1.9 / p.z.max(0.1).powf(0.65)).min(4.2);
        }
        // Too short to see, or out of sight altogether.
        let bounds = Rect::from_points(&points).expand(30.0);
        if (points[LAST] - points[0]).length() < 0.5 || !bounds.intersects(self.rect) {
            return;
        }
        // The halo, the coloured body and the white-hot core.
        let halo = self.lit(colour, 0.45 * b.power * self.haze);
        let body = self.lit(colour, 0.95);
        let core = self.lit(self.hot(colour, 0.85), 0.9);
        ribbon(
            &mut self.mesh,
            &points,
            |i| 4.4 * widths[i] * (0.35 + 0.65 * ROUND[i]),
            |i, _| halo.gamma_multiply(ROUND[i]),
            true,
        );
        ribbon(&mut self.mesh, &points, |i| 0.8 * widths[i] * ROUND[i], |_, _| body, false);
        ribbon(&mut self.mesh, &points, |i| 0.3 * widths[i] * ROUND[i], |_, _| core, false);
        ellipse(&mut self.mesh, points[LAST - 1], Vec2::splat(4.0 * widths[LAST]), halo);
    }

    fn fighter(&mut self, f: &Fighter) {
        let at = f.at(f.age);
        let here = self.seen(at.screen());
        let before = self.seen(f.at((f.age - 0.04).max(0.0)).screen());
        let after = self.seen(f.at(f.age + 0.04).screen());
        let way = after - before;
        let ahead = if way.length() > 1e-3 { way.normalized() } else { vec2(1.0, 0.0) };
        let aside = ahead.rot90();
        let size = 0.145 * self.h / at.z;
        let colour = self.tint(f.place, 1.0);
        // Its engine's trail.
        const TRAIL: usize = 9;
        let mut trail = [here; TRAIL];
        for (k, p) in trail.iter_mut().enumerate() {
            let back = (f.age - 0.035 * k as f32).max(0.0);
            *p = self.seen(f.at(back).screen()) - ahead * 0.4 * size;
        }
        let share = |k: usize| 1.0 - k as f32 / (TRAIL - 1) as f32;
        let shine = self.lit(colour, 0.75 * self.haze);
        ribbon(
            &mut self.mesh,
            &trail,
            |k| 0.3 * size * share(k),
            |k, _| shine.gamma_multiply(share(k)),
            true,
        );
        let engine = trail[0];
        let c = self.lit(self.hot(colour, 0.35), 0.8 * self.haze);
        ellipse(&mut self.mesh, engine, Vec2::splat(0.9 * size), c);
        // The hull: a slim body and swept wings with their guns, the wings
        // narrower as it banks in its weaving.
        let bank = 0.4 + 0.6 * (f.rate.y * f.age + f.phase.y).cos().abs();
        let (near, far) = if self.dark {
            (Color32::from_rgb(176, 188, 208), Color32::from_rgb(54, 61, 78))
        } else {
            (Color32::from_rgb(96, 104, 122), Color32::from_rgb(44, 50, 66))
        };
        let (near, far) = (near.gamma_multiply(self.light), far.gamma_multiply(self.light));
        let point = |x: f32, y: f32| here + (ahead * x + aside * y * bank) * size;
        for side in [-1.0, 1.0] {
            // The upper side catches the light.
            let lit = if (aside * side).y < 0.0 { near } else { far.lerp_to_gamma(near, 0.35) };
            let base = self.mesh.vertices.len() as u32;
            for (x, y, c) in [
                (0.35, 0.12, lit),
                (-0.45, 1.0, lit),
                (-0.75, 1.0, far),
                (-0.4, 0.12, far),
                // The gun at the wing's tip.
                (0.3, 0.97, lit),
                (-0.75, 0.88, far),
                (-0.75, 1.06, far),
            ] {
                self.mesh.colored_vertex(point(x, y * side), c);
            }
            self.mesh.add_triangle(base, base + 1, base + 2);
            self.mesh.add_triangle(base, base + 2, base + 3);
            self.mesh.add_triangle(base + 4, base + 5, base + 6);
        }
        let base = self.mesh.vertices.len() as u32;
        for (x, y, c) in [
            (1.2, 0.0, near),
            (0.0, 0.24, near),
            (-0.55, 0.14, far),
            (-0.55, -0.14, far),
            (0.0, -0.24, near),
        ] {
            self.mesh.colored_vertex(point(x, y), c);
        }
        for k in 1..4 {
            self.mesh.add_triangle(base, base + k, base + k + 1);
        }
        let c = self.lit(self.hot(colour, 0.8), 1.0);
        self.dot(engine, (0.2 * size).max(0.8), c);
    }

    fn blast(&mut self, b: &Blast) {
        let at = self.seen(b.at.screen());
        let size = self.h * 0.62 * b.power / b.at.z.max(0.8).sqrt();
        let colour = self.tint(b.place, 1.0);
        let fire = self.tint(0.25, 1.0);
        let left = 1.0 - b.age / BLAST_S;
        // Quick at first, then hanging.
        let open = 1.0 - (-5.0 * b.age).exp();
        let flash = (1.0 - b.age / 0.22).max(0.0);
        if b.power > 0.5 && flash > 0.0 {
            // The whole display lit for an instant.
            let c = self.lit(colour, 0.1 * flash * flash * b.power * self.haze);
            self.mesh.add_colored_rect(self.rect, c);
        }
        // The fireball, its glow in the fighter's colour.
        let c = self.lit(colour, 0.38 * left * left * self.haze);
        ellipse(&mut self.mesh, at, Vec2::splat(size * (0.7 + 0.8 * open)), c);
        let c = self.lit(self.hot(fire, 0.25), 0.85 * left.powi(3) * self.haze);
        ellipse(&mut self.mesh, at, Vec2::splat(size * (0.35 + 0.4 * open)), c);
        let c = self.lit(self.hot(fire, 0.9), flash.sqrt());
        ellipse(&mut self.mesh, at, Vec2::splat(size * 0.6), c);
        // The flare across the display, as an anamorphic lens's.
        let flare = (1.0 - b.age / 0.4).max(0.0).powi(2) * b.power;
        if flare > 0.01 {
            let c = self.lit(colour, 0.6 * flare * self.haze);
            ellipse(&mut self.mesh, at, vec2(4.5 * size, 0.09 * size), c);
            let c = self.lit(self.hot(colour, 0.7), 0.9 * flare * self.haze);
            ellipse(&mut self.mesh, at, vec2(2.4 * size, 0.035 * size), c);
        }
        if b.power > 0.5 {
            self.shock(b, at, size, colour);
        }
        for d in &b.debris {
            let p = b.age / d.life;
            if p >= 1.0 {
                continue;
            }
            let far = |age: f32| size * 1.5 * d.reach * (1.0 - (-4.0 * age).exp());
            let head = at + d.way * far(b.age);
            let tail = at + d.way * far((b.age - 0.07).max(0.0));
            let light = (1.0 - p) * (1.0 - p);
            let c = self.lit(self.hot(fire, 0.75 * (1.0 - p)), light.sqrt());
            let width = self.thin * (0.25 + 0.5 * (1.0 - p));
            if (head - tail).length() > 1.0 {
                ribbon(
                    &mut self.mesh,
                    &[head, tail],
                    |i| if i == 0 { width } else { 0.15 * width },
                    |i, _| if i == 0 { c } else { c.gamma_multiply(0.05) },
                    false,
                );
            } else {
                self.dot(head, width, c);
            }
        }
    }

    /// A blast's shock ring: a circle seen aslant, bright at its outer
    /// edge, fading inwards.
    fn shock(&mut self, b: &Blast, at: Pos2, size: f32, colour: Color32) {
        const SIDES: u32 = 56;
        const LIFE_S: f32 = 0.75;
        let left = 1.0 - b.age / LIFE_S;
        if left <= 0.0 {
            return;
        }
        let radius = size * 2.9 * (1.0 - (-3.2 * b.age).exp());
        let turn = Vec2::angled(b.tilt);
        let hot = self.hot(colour, 0.6 * left);
        let base = self.mesh.vertices.len() as u32;
        let rings = [
            (1.05, Color32::TRANSPARENT),
            (1.0, self.lit(hot, 0.85 * left * left)),
            (0.93, self.lit(colour, 0.35 * left * left * self.haze)),
            (0.6, Color32::TRANSPARENT),
        ];
        for i in 0..SIDES {
            let a = TAU * i as f32 / SIDES as f32;
            let way = turn * a.cos() + turn.rot90() * b.flat * a.sin();
            for (out, c) in rings {
                self.mesh.colored_vertex(at + way * radius * out, c);
            }
        }
        let n = rings.len() as u32;
        for i in 0..SIDES {
            let (a, c) = (base + n * i, base + n * ((i + 1) % SIDES));
            for k in 0..n - 1 {
                self.mesh.add_triangle(a + k, a + k + 1, c + k + 1);
                self.mesh.add_triangle(a + k, c + k + 1, c + k);
            }
        }
    }

    /// The shield about a hit: hexagons lit by a wave running out from it.
    /// The shield is the viewer's own: it neither rolls nor sways.
    fn shield(&mut self, hit: &Hit) {
        let at = self.rect.center() + hit.at * self.half;
        let left = 1.0 - hit.age / SHIELD_S;
        let colour = self.tint(0.75, 1.0);
        let struck = self.tint(hit.place, 1.0);
        let flash = (1.0 - hit.age / 0.18).max(0.0);
        let c = self.lit(self.hot(struck, 0.7), 0.9 * flash * self.haze);
        ellipse(&mut self.mesh, at, Vec2::splat(0.5 * self.h), c);
        // The cells: pointed up, `cell` from the middle to a corner.
        let cell = (self.h / 9.0).max(5.0);
        let reach = 1.7 * self.h;
        let front = reach * (1.0 - (-3.0 * hit.age).exp());
        let (dx, dy) = (cell * 3f32.sqrt(), cell * 1.5);
        let origin = self.rect.center();
        let row = |y: f32| ((y - origin.y) / dy).round() as i32;
        let rows = row((at.y - reach).max(self.rect.top() - cell))
            ..=row((at.y + reach).min(self.rect.bottom() + cell));
        for j in rows {
            let shift = if j.rem_euclid(2) == 1 { 0.5 } else { 0.0 };
            let col = |x: f32| ((x - origin.x) / dx - shift).round() as i32;
            let cols = col((at.x - reach).max(self.rect.left() - cell))
                ..=col((at.x + reach).min(self.rect.right() + cell));
            for i in cols {
                let p = pos2(origin.x + (i as f32 + shift) * dx, origin.y + j as f32 * dy);
                let r = (p - at).length();
                let off = (r - front) / (0.22 * self.h);
                let wave = (-off * off).exp();
                // What the wave has passed glows on, less far out.
                let after = if r < front { 0.3 * (1.0 - r / reach) } else { 0.0 };
                let edge = (1.0 - r / reach).clamp(0.0, 1.0).sqrt();
                let light = (wave + after) * edge * left * hit.power;
                if light < 0.02 {
                    continue;
                }
                let near = (1.0 - r / (0.6 * reach)).clamp(0.0, 1.0);
                let c = colour.lerp_to_gamma(struck, near);
                self.hexagon(p, 0.92 * cell, self.lit(c, light), 0.22);
            }
        }
    }

    fn hexagon(&mut self, at: Pos2, r: f32, colour: Color32, fill: f32) {
        let corner = |k: usize| at + Vec2::angled(PI / 6.0 + PI / 3.0 * k as f32) * r;
        let base = self.mesh.vertices.len() as u32;
        // Clear in the middle, filling towards the edge.
        self.mesh.colored_vertex(at, colour.gamma_multiply(0.3 * fill));
        for k in 0..6 {
            self.mesh.colored_vertex(corner(k), colour.gamma_multiply(fill));
        }
        for k in 0..6 {
            self.mesh.add_triangle(base, base + 1 + k, base + 1 + (k + 1) % 6);
        }
        let outline: [Pos2; 7] = std::array::from_fn(corner);
        ribbon(&mut self.mesh, &outline, |_| 1.1, |_, _| colour, true);
    }
}

impl Scene for Battle {
    fn needs(&self, _size: Vec2) -> Needs {
        Needs {
            onsets: Some(OnsetLayout { bands: BANDS, groups: GROUPS }),
            notes: false,
        }
    }

    fn hear(&mut self, sound: &Sound, size: Vec2) {
        self.beat.hear(sound);
        self.starts = sound.starts(GROUPS);
        let levels = sound.levels(BANDS);
        self.feed(levels.as_deref(), sound.clock.moved(), sound.clock.dt_heard, size);
    }

    fn paint(&mut self, painter: &Painter, rect: Rect) {
        Battle::paint(self, painter, rect);
    }

    fn active(&self) -> bool {
        Battle::active(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::analysis::{BeatInfo, Pulse};

    const SIZE: Vec2 = vec2(760.0, 118.0);
    const QUIET: [f32; BANDS] = [0.0; BANDS];

    /// A battle whose fighters are all in, nothing fired yet.
    fn joined() -> Battle {
        let mut b = Battle::new();
        for _ in 0..50 {
            b.feed(Some(&QUIET), true, 0.02, SIZE);
        }
        assert!(b.bolts.is_empty() && b.blasts.is_empty());
        b
    }

    fn beat(b: &mut Battle, strength: f32) {
        b.beat.pulse = Pulse::beat(strength);
        b.feed(Some(&QUIET), true, 0.02, SIZE);
        b.beat.pulse = Pulse::default();
    }

    #[test]
    fn a_note_fires_twin_bolts_of_its_bands_colour_out_of_the_middle() {
        let mut b = joined();
        b.starts = vec![0.0; GROUPS];
        b.starts[GROUPS - 1] = 0.8;
        b.feed(Some(&QUIET), true, 0.02, SIZE);
        assert_eq!(b.bolts.len(), 2);
        assert!(b.bolts.iter().all(|b| b.place == 1.0));
        for bolt in &b.bolts {
            let (from, to) = (bolt.from.screen(), bolt.to.screen());
            assert!(to.length() > from.length() && bolt.to.z < bolt.from.z);
        }
        // Gone past the viewer.
        for _ in 0..40 {
            b.feed(Some(&QUIET), true, 0.02, SIZE);
        }
        assert!(b.bolts.is_empty());
        assert_eq!(colour_of(0), 0.0);
        assert_eq!(colour_of(1), 0.0);
        assert_eq!(colour_of(2), 0.25);
    }

    #[test]
    fn a_beat_destroys_a_fighter_a_weak_one_only_hits() {
        let mut b = joined();
        beat(&mut b, 0.4);
        assert_eq!(b.blasts.len(), 1);
        assert!(b.fighters.iter().all(|f| f.age > ENTER_S));
        assert!(b.hits.is_empty());
        let hit = b.last;
        // Its drum, a little late: the same fighter, now destroyed; a
        // weaker echo is nothing.
        beat(&mut b, 0.9);
        assert_eq!(b.last, hit);
        beat(&mut b, 0.5);
        assert_eq!(b.blasts.len(), 2);
        assert_eq!(b.fighters.iter().filter(|f| f.age < ENTER_S).count(), 1);
        assert_eq!(b.hits.len(), 1);
        // The next strong one takes another fighter and leaves the shield,
        // struck lately, alone.
        for _ in 0..20 {
            b.feed(Some(&QUIET), true, 0.02, SIZE);
        }
        beat(&mut b, 0.9);
        assert_ne!(b.last, hit);
        assert_eq!(b.hits.len(), 1);
    }

    #[test]
    fn a_stronger_beat_right_after_a_kill_grows_its_blast() {
        let mut b = joined();
        beat(&mut b, 0.5);
        let power = b.blasts[0].power;
        beat(&mut b, 0.9);
        assert_eq!(b.blasts.len(), 1);
        assert!(b.blasts[0].power > power);
        assert_eq!(b.fighters.iter().filter(|f| f.age < ENTER_S).count(), 1);
    }

    #[test]
    fn the_salvo_reaches_its_fighter_as_the_beat_is_heard() {
        let mut b = joined();
        let mut rhythm = BeatInfo { bpm: 120.0, locked: true, ..BeatInfo::default() };
        for i in (1..=20).rev() {
            rhythm.next_in = i as f32 * 0.02;
            b.beat.rhythm = rhythm;
            b.feed(Some(&QUIET), true, 0.02, SIZE);
            // Fired once, `SALVO_S` ahead.
            let fired = rhythm.next_in <= SALVO_S + 1e-4;
            assert_eq!(b.bolts.len(), if fired { 4 } else { 0 }, "{}", rhythm.next_in);
        }
        let aim = b.aim.unwrap();
        let to = b.bolts[0].to.screen();
        assert!(b.blasts.is_empty());
        b.beat.rhythm = BeatInfo { hit: Some(0.7), struck: true, next_in: 0.5, count: 1, ..rhythm };
        b.feed(Some(&QUIET), true, 0.02, SIZE);
        assert!(b.aim.is_none());
        assert_eq!(b.last, aim.fighter);
        assert!((b.blasts[0].at.screen() - to).length() < 0.02);
        assert!(b.bolts.iter().all(|b| b.age / b.flight > 0.95));
    }

    #[test]
    fn paused_it_stands_stopped_it_fades() {
        let mut b = joined();
        beat(&mut b, 0.9);
        let (time, age) = (b.time, b.blasts[0].age);
        b.feed(Some(&QUIET), false, 0.02, SIZE);
        assert_eq!((time, age), (b.time, b.blasts[0].age));
        b.feed(None, true, 0.02, SIZE);
        assert!(b.active());
        for _ in 0..70 {
            b.feed(None, true, 0.02, SIZE);
        }
        assert!(!b.active() && b.bolts.is_empty());
    }
}
