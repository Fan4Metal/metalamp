//! Hyperspace: a flight through the stars that jumps to light speed and
//! back, as in the films. In open space (`Phase::Space`) the stars drift
//! out of a point ahead past far nebulae, quicker with the level, a beat
//! surging them. Once the music is loud for a while the ship gathers
//! itself (`Charge`): the stars stretch, the light ahead grows; and on a
//! beat it jumps (`Tunnel`): the stars are long streaks along a tunnel of
//! light, each beat a ring of it running out along the walls. After a
//! while, or when the music falls quiet, it drops back among the stars.
//! Quiet music never jumps. Each star's band, and each stretch of the
//! tunnel's wall's, is its way out from the middle (the bass at the
//! bottom, the treble at the top), its light and colour that band's
//! level. The point ahead sways slowly, as a ship steering. On a dark
//! theme the streaks are white-hot at their heads and their light adds
//! up. Paused, all stands; stopped, the flight slows and the stars fade
//! away.

use std::f32::consts::{PI, TAU};

use egui::{Color32, Mesh, Painter, Pos2, Rect, Vec2, vec2};

use super::scene::{Beat, Scene, Sound};
use super::draw::{Rng, ellipse, glow, level_at, ribbon};
use super::marble::fbm;
use crate::palette;
use crate::settings::Visual;

/// The bands of the levels fed.
pub const BANDS: usize = 32;
/// A band's level counts from `FROM`, raised to `POWER`; it falls the
/// whole way in `FALL_S`.
const FROM: f32 = 0.3;
const POWER: f32 = 1.4;
const FALL_S: f32 = 0.3;
/// A star for this many square points of the display, within `STARS`.
const PER_STAR: f32 = 150.0;
const STARS: [usize; 2] = [120, 600];
/// The stars' depths: they come in at `FAR` and are gone by `NEAR` (a
/// star at depth `z` is `1/z` of its way to the display's edge, so at
/// `FAR` it is within the middle third). They fade in over the first
/// `FADE_IN` of the way.
const FAR: f32 = 3.0;
const NEAR: f32 = 0.04;
const FADE_IN: f32 = 0.25;
/// No star comes in within this share of the half size of the point
/// ahead (it would stand there for long).
const CLEAR: f32 = 0.05;
/// They come in over this many half sizes at depth 1: within one, they
/// were a crowd in the middle third with an edge to it.
const SPAN: f32 = 1.9;
/// The speed in depths a second in open space: cruising, more with the
/// level squared, more with a beat's surge squared (fading in `SURGE_S`);
/// the flight takes up a faster speed in `RISE_S` and slows in `SLOW_S`.
const CRUISE: f32 = 0.16;
const LEVEL_SPEED: f32 = 0.35;
const SURGE_SPEED: f32 = 1.6;
const SURGE_S: f32 = 0.4;
const RISE_S: f32 = 0.08;
const SLOW_S: f32 = 0.6;
/// In the tunnel: at least, with the level, with a surge; and the jump's
/// own burst, fading in `BURST_S`.
const TUNNEL_SPEED: [f32; 3] = [1.6, 1.4, 3.0];
const BURST_SPEED: f32 = 9.0;
const BURST_S: f32 = 0.7;
/// A streak is where the star was this long ago, in open space and in the
/// tunnel; before a jump the stars stretch by `STRETCH` depths more.
const TRAIL_S: [f32; 2] = [0.05, 0.13];
const STRETCH: f32 = 0.9;
/// The level kept over `ENERGY_S`: from `LOUD` a jump may come, under
/// `QUIET` the ship drops out of the tunnel.
const ENERGY_S: f32 = 1.5;
const LOUD: f32 = 0.22;
const QUIET: f32 = 0.1;
/// Open space for at least this long, then a beat gathers the ship for
/// about `CHARGE_S`, to a beat; the tunnel for between these, ended by a
/// beat; `SETTLE_S` at least before the quiet ends it.
const SPACE_S: f32 = 6.0;
const CHARGE_S: f32 = 2.0;
const TUNNEL_S: [f32; 2] = [14.0, 24.0];
const SETTLE_S: f32 = 3.0;
/// The tunnel comes in over `OPEN_S` and goes in `CLOSE_S`.
const OPEN_S: f32 = 0.25;
const CLOSE_S: f32 = 0.7;
/// The tunnel's wall is a net of so many rings and sectors, from this far
/// from the middle to that (shares of the way to the edge).
const RINGS: usize = 40;
const SECTORS: usize = 220;
const WALL: [f32; 2] = [0.035, 1.75];
/// The nebulae's clouds, and their speed, a share of the stars'.
const CLOUDS: usize = 7;
const CLOUD_SPEED: f32 = 0.35;
/// One star in so many is a bright one.
const BRIGHT: f32 = 0.06;
/// The stars come in over `APPEAR_S` and fade over `FADE_S` once nothing
/// is heard.
const APPEAR_S: f32 = 0.5;
const FADE_S: f32 = 1.5;
/// The point ahead sways this far (shares of the half size) at these
/// rates (a second).
const DRIFT: Vec2 = vec2(0.05, 0.14);
const DRIFT_HZ: [f32; 2] = [0.045, 0.07];
/// The most of a frame taken (after a stall the stars do not leap).
const MOST_DT: f32 = 0.1;
/// The widths are for a display this high (the full bar's).
const REFERENCE_HEIGHT: f32 = 118.0;

#[derive(Clone, Copy, Debug)]
struct Star {
    /// Its way out from the point ahead at depth 1: shares of the half
    /// width and height.
    u: f32,
    v: f32,
    z: f32,
    /// Its band's place (0: the bass, at the bottom; 1: the treble, at
    /// the top).
    place: f32,
    /// How white it burns, 0–1; under `BRIGHT`, a bright star.
    tone: f32,
}

/// A nebula's cloud: its way out as a star's, its size and its colour's
/// place.
#[derive(Clone, Copy, Debug)]
struct Cloud {
    at: Vec2,
    z: f32,
    size: f32,
    place: f32,
}

/// A ring of light running out along the tunnel.
#[derive(Clone, Copy, Debug)]
struct Ring {
    z: f32,
    strength: f32,
}

/// Where the ship is.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    Space,
    /// Gathering for a jump, over so many seconds.
    Charge(f32),
    Tunnel,
}

pub struct Hyperspace {
    stars: Vec<Star>,
    clouds: Vec<Cloud>,
    rings: Vec<Ring>,
    phase: Phase,
    /// Since the phase began.
    since: f32,
    /// The level kept for the jumps (`ENERGY_S`).
    energy: f32,
    /// The jump's burst fading, 0–1, and how much of the tunnel shows.
    burst: f32,
    tunnel: f32,
    /// How far the ship has flown, in depths.
    flown: f32,
    /// The bands' levels shown, shaped and falling.
    levels: Vec<f32>,
    /// The beat heard and the tempo (`scene::Beat`), set before each feed.
    pub beat: Beat,
    speed: f32,
    surge: f32,
    /// The sound heard, in seconds: the sway's clock.
    time: f32,
    /// How much the scene shows, 0–1.
    presence: f32,
    rng: Rng,
}

impl Default for Hyperspace {
    fn default() -> Self {
        Self::new()
    }
}

impl Hyperspace {
    pub fn new() -> Hyperspace {
        Hyperspace {
            stars: Vec::new(),
            clouds: Vec::new(),
            rings: Vec::new(),
            phase: Phase::Space,
            since: 0.0,
            energy: 0.0,
            burst: 0.0,
            tunnel: 0.0,
            flown: 0.0,
            levels: vec![0.0; BANDS],
            beat: Beat::new(),
            surge: 0.0,
            speed: 0.0,
            time: 0.0,
            presence: 0.0,
            rng: Rng::default(),
        }
    }

    /// Moves on by `dt` seconds with the levels heard now (`None`:
    /// nothing, the flight slows and fades; `moved` false: paused, all
    /// stands) in a display of `size`.
    pub fn feed(&mut self, levels: Option<&[f32]>, moved: bool, dt: f32, size: Vec2) {
        if size.x < 8.0 || size.y < 8.0 {
            self.stars.clear();
            return;
        }
        if levels.is_some() && !moved {
            return;
        }
        let dt = dt.min(MOST_DT);
        match levels {
            Some(_) => self.presence = (self.presence + dt / APPEAR_S).min(1.0),
            None if self.presence > 0.0 => {
                self.presence = (self.presence - dt / FADE_S).max(0.0);
                if self.presence <= 0.0 {
                    *self = Hyperspace::new();
                    return;
                }
            }
            None => return,
        }
        for (k, shown) in self.levels.iter_mut().enumerate() {
            let place = k as f32 / (BANDS - 1) as f32;
            let heard = levels.map_or(0.0, |l| shaped(level_at(l, place)));
            *shown = heard.max(*shown - dt / FALL_S);
        }
        self.beat.follow(levels.is_some(), dt);
        // The surges go by the drums themselves, the jumps by the bar.
        if let Some(strength) = self.beat.pulse.struck {
            self.surge = self.surge.max(strength);
            if self.phase == Phase::Tunnel {
                self.rings.push(Ring { z: 1.0 / WALL[0], strength });
            }
        }
        self.surge = (self.surge - dt / SURGE_S).max(0.0);
        self.burst = (self.burst - dt / BURST_S).max(0.0);
        let level = shaped(self.beat.pulse.level);
        let heard = if levels.is_some() { level } else { 0.0 };
        self.energy += (heard - self.energy) * (1.0 - (-dt / ENERGY_S).exp());
        self.steer(levels.is_some(), dt);
        let inside = self.phase == Phase::Tunnel;
        self.tunnel = if inside {
            (self.tunnel + dt / OPEN_S).min(1.0)
        } else {
            (self.tunnel - dt / CLOSE_S).max(0.0)
        };
        let surge = self.surge * self.surge;
        let target = if levels.is_none() {
            0.0
        } else if inside {
            let [least, by_level, by_surge] = TUNNEL_SPEED;
            least + by_level * level + by_surge * surge + BURST_SPEED * self.burst * self.burst
        } else {
            CRUISE + LEVEL_SPEED * level * level + SURGE_SPEED * surge
        };
        let follow = if target > self.speed { RISE_S } else { SLOW_S };
        self.speed += (target - self.speed) * (1.0 - (-dt / follow).exp());
        self.time += dt;
        self.flown += self.speed * dt;

        let count = ((size.x * size.y / PER_STAR) as usize).clamp(STARS[0], STARS[1]);
        self.stars.truncate(count);
        while self.stars.len() < count {
            let star = self.spawn(true);
            self.stars.push(star);
        }
        for r in &mut self.rings {
            // Even in proportion, so it is seen running all the way.
            r.z *= (-dt * (3.2 + 0.8 * self.speed)).exp();
        }
        self.rings.retain(|r| r.z > 1.0 / (1.5 * WALL[1]));
        while self.clouds.len() < CLOUDS {
            let z = self.rng.between(0.5, FAR);
            let cloud = self.cloud(z);
            self.clouds.push(cloud);
        }
        for i in 0..self.clouds.len() {
            self.clouds[i].z -= CLOUD_SPEED * self.speed.min(1.5) * dt;
            if self.clouds[i].z < 0.35 {
                self.clouds[i] = self.cloud(FAR);
            }
        }
        let tail = self.tail();
        for i in 0..self.stars.len() {
            let s = &mut self.stars[i];
            s.z -= self.speed * dt;
            // Gone once its tail is past the edge (the sway's room kept).
            let reach = s.u.abs().max(s.v.abs());
            if s.z < NEAR || reach / (s.z + tail) > 1.0 + DRIFT.y {
                self.stars[i] = self.spawn(false);
            }
        }
    }

    /// Between open space and the tunnel.
    fn steer(&mut self, sounding: bool, dt: f32) {
        self.since += dt;
        let struck = self.beat.struck();
        let next = match self.phase {
            Phase::Space => {
                let ready = sounding && self.since >= SPACE_S && self.energy >= LOUD;
                (ready && struck.is_some()).then(|| {
                    let r = &self.beat.rhythm;
                    // The jump on a beat, once they are known.
                    Phase::Charge(if self.beat.locked() {
                        let period = 60.0 / r.bpm;
                        period * (CHARGE_S / period).round().max(1.0)
                    } else {
                        CHARGE_S
                    })
                })
            }
            Phase::Charge(whole) => {
                let due = self.since >= whole + 0.1 || (struck.is_some() && self.since >= whole - 0.1);
                due.then(|| {
                    self.burst = 1.0;
                    self.surge = 1.0;
                    self.rings.push(Ring { z: 1.0 / WALL[0], strength: 1.6 });
                    Phase::Tunnel
                })
            }
            Phase::Tunnel => {
                let quiet = self.since >= SETTLE_S && self.energy < QUIET;
                let over = self.since >= TUNNEL_S[1] || (struck.is_some() && self.since >= TUNNEL_S[0]);
                (quiet || over || !sounding).then(|| {
                    self.burst = 0.0;
                    Phase::Space
                })
            }
        };
        if let Some(phase) = next {
            self.phase = phase;
            self.since = 0.0;
        }
    }

    /// In the tunnel now, for the bench of its cost.
    #[cfg(test)]
    pub fn jump(&mut self) {
        self.phase = Phase::Tunnel;
        self.since = 0.0;
        self.energy = 1.0;
    }

    /// How far gathered for the jump the ship is, 0–1.
    fn charge(&self) -> f32 {
        match self.phase {
            Phase::Charge(whole) => (self.since / whole).clamp(0.0, 1.0),
            _ => 0.0,
        }
    }

    /// The streaks' length in depths.
    fn tail(&self) -> f32 {
        let trail = TRAIL_S[0] + (TRAIL_S[1] - TRAIL_S[0]) * self.tunnel;
        let charge = self.charge();
        self.speed * trail + STRETCH * charge * charge * charge
    }

    fn cloud(&mut self, z: f32) -> Cloud {
        let a = self.rng.between(0.0, TAU);
        let out = self.rng.between(0.45, 1.1);
        Cloud {
            at: vec2(a.cos(), a.sin()) * out,
            z,
            size: self.rng.between(0.7, 1.5),
            place: self.rng.unit(),
        }
    }

    /// A star coming in at `FAR`, or (`scattered`) anywhere on its way,
    /// for the first stars.
    fn spawn(&mut self, scattered: bool) -> Star {
        let (u, v) = loop {
            let u = self.rng.between(-SPAN, SPAN);
            let v = self.rng.between(-SPAN, SPAN);
            if u * u + v * v > CLEAR * CLEAR {
                break (u, v);
            }
        };
        let reach = u.abs().max(v.abs());
        let z = if scattered {
            self.rng.between(reach + 0.05, FAR)
        } else {
            FAR - 0.15 * self.rng.unit()
        };
        Star {
            u,
            v,
            z,
            place: place_of(u, v),
            tone: self.rng.unit(),
        }
    }

    /// Something still shows: keep repainting.
    pub fn active(&self) -> bool {
        self.presence > 0.0
    }

    pub fn paint(&self, painter: &Painter, rect: Rect) {
        if self.presence <= 0.0 || self.stars.is_empty() {
            return;
        }
        let painter = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
        let colours = palette::visual_for(Visual::Hyperspace);
        let dark = colours.is_dark();
        // Glows lie over a light ground rather than adding to it: softer.
        let haze = if dark { 1.0 } else { 0.5 };
        let half = rect.size() * 0.5;
        let h = rect.height();
        let t = self.time;
        let centre = rect.center()
            + vec2(
                DRIFT.x * half.x * (TAU * DRIFT_HZ[0] * t).sin(),
                DRIFT.y * half.y * (TAU * DRIFT_HZ[1] * t + 1.0).sin(),
            );
        let thin = (h / REFERENCE_HEIGHT).clamp(0.6, 1.6);
        let presence = self.presence;
        // How white-hot the heads burn: with the speed.
        let hot = (self.speed / (TUNNEL_SPEED[0] + TUNNEL_SPEED[1])).min(1.0);
        let bass = self.levels[..BANDS / 6].iter().sum::<f32>() / (BANDS / 6) as f32;
        let charge = self.charge();
        let tunnel = smoothstep(self.tunnel);
        let mut mesh = Mesh::default();
        // The nebulae, going out as the ship gathers and jumps.
        let clear = presence * (1.0 - tunnel) * (1.0 - 0.7 * charge);
        for c in &self.clouds {
            let near = 1.0 - c.z / FAR;
            let fade = smoothstep(near / 0.3) * smoothstep((c.z - 0.35) / 0.5);
            let light = clear * fade * haze * (0.1 + 0.13 * level_at(&self.levels, c.place));
            let p = centre + c.at * half * (1.0 / c.z);
            let size = c.size * h * (0.45 + 0.5 / c.z);
            // Three lights a little apart, a shade between them.
            for (k, (dx, dy, r)) in [(0.0, 0.0, 1.0), (0.7, -0.25, 0.7), (-0.6, 0.3, 0.6)].iter().enumerate() {
                let colour = colours.at(0.85, (c.place + 0.14 * k as f32).min(1.0));
                let at = p + vec2(*dx, *dy) * size;
                ellipse(&mut mesh, at, vec2(1.7, 0.8) * size * *r, glow(colour, light, dark));
            }
        }
        if tunnel > 0.0 {
            self.wall(&mut mesh, centre, half, tunnel * presence, colours);
        }
        if self.burst > 0.0 {
            // The jump's flash, over at once.
            let a = 0.55 * self.burst.powi(4) * presence * haze;
            mesh.add_colored_rect(rect, glow(colours.peak(0.4), a, dark));
        }
        // The light ahead: soft lights one in another, so it has no edge,
        // swelling with the bass, the surge and before a jump.
        let swell = 0.55 + 0.3 * bass + 0.4 * self.surge + 0.9 * charge * charge + self.burst;
        let bright = (0.3 + 0.3 * bass + 0.4 * self.surge + 0.6 * charge + 0.4 * tunnel) * presence * haze;
        for (size, share, white) in [(1.5, 0.12, 0.0), (0.85, 0.2, 0.0), (0.42, 0.35, 0.25), (0.17, 0.8, 0.8)] {
            let colour = colours.at(1.0, 0.4).lerp_to_gamma(colours.peak(0.4), white);
            let radii = vec2(1.7, 0.75) * size * h * swell;
            ellipse(&mut mesh, centre, radii, glow(colour, share * bright, dark));
        }
        // And its flare across the display.
        let flare = (0.35 * self.surge * self.surge + 0.6 * charge * charge + self.burst) * presence * haze;
        if flare > 0.01 {
            let colour = colours.at(1.0, 0.3).lerp_to_gamma(colours.peak(0.4), 0.4);
            ellipse(&mut mesh, centre, vec2(half.x * (0.5 + 0.7 * flare.min(1.0)), 0.035 * h), glow(colour, 0.8 * flare, dark));
        }
        let tail = self.tail();
        let at = |u: f32, v: f32, z: f32| centre + vec2(u * half.x, v * half.y) / z;
        for s in &self.stars {
            let level = level_at(&self.levels, s.place);
            let near = 1.0 - s.z / FAR;
            let fade = smoothstep(near / FADE_IN);
            let light = fade
                * (0.2 + 0.8 * near)
                * (0.35 + 0.65 * level + 0.2 * s.tone).min(1.0)
                * presence;
            if light < 0.01 {
                continue;
            }
            let head = at(s.u, s.v, s.z);
            let back = at(s.u, s.v, s.z + tail);
            let bright = s.tone < BRIGHT;
            let light = if bright { (1.6 * light).min(1.0) } else { light };
            let width = thin * (0.3 + 1.5 / (1.0 + 2.2 * s.z)) * if bright { 1.9 } else { 1.0 };
            let colour = colours.at(0.45 + 0.55 * level, s.place);
            // The tail falls behind in colour, towards the bass's.
            let behind = colours.at(0.7, (s.place - 0.3).max(0.0));
            let core = if dark {
                colour.lerp_to_gamma(Color32::WHITE, 0.25 + 0.3 * hot * s.tone + if bright { 0.35 } else { 0.0 })
            } else {
                colour
            };
            let points = [head, back];
            if (head - back).length() > 1.0 {
                // A soft glow along it, then the streak narrowing to its
                // tail.
                ribbon(
                    &mut mesh,
                    &points,
                    |i| if i == 0 { 3.0 * width } else { 1.2 * width },
                    |i, _| {
                        if i == 0 {
                            glow(colour, 0.3 * light * haze, dark)
                        } else {
                            Color32::TRANSPARENT
                        }
                    },
                    true,
                );
                ribbon(
                    &mut mesh,
                    &points,
                    |i| if i == 0 { 0.5 * width } else { 0.12 * width },
                    |i, _| {
                        if i == 0 {
                            glow(core, light, dark)
                        } else {
                            glow(behind, (0.1 + 0.3 * tunnel + 0.3 * charge) * light, dark)
                        }
                    },
                    false,
                );
            }
            if bright {
                let radius = 5.5 * width * (1.0 + 0.6 * self.surge);
                ellipse(&mut mesh, head, Vec2::splat(radius), glow(colour, 0.5 * light * haze, dark));
            } else if near > 0.5 {
                // Near: a halo about the head.
                let halo = 2.0 * near - 1.0;
                ellipse(
                    &mut mesh,
                    head,
                    Vec2::splat(3.5 * width),
                    glow(colour, 0.25 * halo * light * haze, dark),
                );
            }
            dot(&mut mesh, head, 0.7 * width, glow(core, light, dark));
        }
        painter.add(mesh);
    }
}

impl Hyperspace {
    /// The tunnel's wall: threads of light running out along it, turning
    /// slowly, each way out lit by its band, with the beats' rings.
    fn wall(&self, mesh: &mut Mesh, centre: Pos2, half: Vec2, light: f32, colours: palette::VisualPalette) {
        const ROUND: f32 = 60.0;
        let dark = colours.is_dark();
        let haze = if dark { 1.0 } else { 0.6 };
        let ways = around(half.x / half.y.max(1.0));
        let base = mesh.vertices.len() as u32;
        let grow = (WALL[1] / WALL[0]).ln();
        for i in 0..=RINGS {
            let r = WALL[0] * (grow * i as f32 / RINGS as f32).exp();
            let z = 1.0 / r;
            // By the middle the threads are too fine for the net.
            let clear = smoothstep((r - 0.05) / 0.3);
            let along = 0.8 * (z.min(8.0) + self.flown);
            let turn = 0.05 * self.time + 0.035 * z.min(8.0);
            let ring: f32 = self
                .rings
                .iter()
                .map(|g| {
                    let off = (g.z.ln() - z.ln()) / 0.2;
                    // Sharp in front, a glow behind.
                    let wide = if off < 0.0 { 0.5 } else { 1.6 };
                    g.strength * (-(off / wide) * (off / wide)).exp()
                })
                .sum();
            for (j, &way) in ways.iter().enumerate() {
                let round = j as f32 / SECTORS as f32;
                let place = place_of(way.x, way.y);
                let level = level_at(&self.levels, place);
                let on = (round + turn).rem_euclid(1.0);
                // The noise's two ends round the tunnel joined.
                let mut n = fbm(on * ROUND, along, 2);
                let join = smoothstep((on - 0.85) / 0.15);
                if join > 0.0 {
                    n += (fbm((on - 1.0) * ROUND, along, 2) - n) * join;
                }
                let thread = smoothstep((n + 0.02) / 0.38);
                let body = clear * (0.05 + 0.08 * level + (0.12 + 0.6 * level) * thread * thread);
                let lit = body + ring * (0.12 + 0.35 * thread) * (0.35 + 0.65 * clear);
                let colour = colours
                    .at(0.55 + 0.45 * level, (place + 0.25 * n).clamp(0.0, 1.0))
                    .lerp_to_gamma(colours.peak(place), (0.45 * ring * thread).min(0.8));
                mesh.colored_vertex(centre + way * half * r, glow(colour, lit * light * haze, dark));
            }
        }
        let n = SECTORS as u32;
        for i in 0..RINGS as u32 {
            for j in 0..n {
                let (a, b) = (base + i * n + j, base + i * n + (j + 1) % n);
                mesh.add_triangle(a, b, b + n);
                mesh.add_triangle(a, b + n, a + n);
            }
        }
    }
}

/// The ways out of the tunnel's sectors in a display `aspect` times as wide
/// as high, about evenly along its wall as seen: even by the angle, those
/// at the top and the bottom are smeared over the width.
fn around(aspect: f32) -> Vec<Vec2> {
    const FINE: usize = 4 * SECTORS;
    let wide = aspect.max(0.05).powf(0.7);
    let at = |i: usize| TAU * i as f32 / FINE as f32;
    let step = |i: usize| vec2(wide * at(i).sin(), at(i).cos()).length();
    let whole: f32 = (0..FINE).map(step).sum();
    let mut ways = Vec::with_capacity(SECTORS);
    let mut gone = 0.0;
    for i in 0..FINE {
        if ways.len() < SECTORS && gone >= whole * ways.len() as f32 / SECTORS as f32 {
            ways.push(Vec2::angled(at(i)));
        }
        gone += step(i);
    }
    // Rounding may leave the last out.
    ways.resize(SECTORS, Vec2::angled(at(FINE - 1)));
    ways
}

/// A level over `FROM`, raised to `POWER`.
fn shaped(level: f32) -> f32 {
    ((level - FROM) / (1.0 - FROM)).clamp(0.0, 1.0).powf(POWER)
}

/// The band's place of a star going out along (`u`, `v`) (down is
/// positive): 0 straight down (the bass), 1 straight up (the treble), a
/// half to the sides.
fn place_of(u: f32, v: f32) -> f32 {
    let mut d = (v.atan2(u) - PI / 2.0).abs();
    if d > PI {
        d = TAU - d;
    }
    d / PI
}

fn smoothstep(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// A small solid diamond at `centre`.
fn dot(mesh: &mut Mesh, centre: Pos2, radius: f32, colour: Color32) {
    let radius = radius.max(0.6);
    let base = mesh.vertices.len() as u32;
    for d in [
        vec2(0.0, -1.0),
        vec2(1.0, 0.0),
        vec2(0.0, 1.0),
        vec2(-1.0, 0.0),
    ] {
        mesh.colored_vertex(centre + d * radius, colour);
    }
    mesh.add_triangle(base, base + 1, base + 2);
    mesh.add_triangle(base, base + 2, base + 3);
}

impl Scene for Hyperspace {
    fn hear(&mut self, sound: &Sound, size: Vec2) {
        let _ = size;
        self.beat.hear(sound);
        let levels = sound.levels(BANDS);
        self.feed(levels.as_deref(), sound.clock.moved(), sound.clock.dt_heard, size);
    }

    fn paint(&mut self, painter: &Painter, rect: Rect) {
        Hyperspace::paint(self, painter, rect);
    }

    fn active(&self) -> bool {
        Hyperspace::active(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::analysis::{Driven, Pulse};

    impl Driven<Hyperspace> {
        /// As the visualizer feeds it.
        fn feed(&mut self, levels: Option<&[f32]>, moved: bool, dt: f32, size: Vec2) {
            if levels.is_none() || moved {
                let (beat, starts) = self.driver.hear(levels, dt, 0);
                self.scene.beat.pulse = beat;
                let _ = starts;
            } else {
                self.scene.beat.pulse.struck = None;
            }
            self.scene.feed(levels, moved, dt, size);
        }
    }


    const SIZE: Vec2 = vec2(760.0, 118.0);

    /// A flight fed `level` in every band for a second.
    fn flying(level: f32) -> Driven<Hyperspace> {
        let mut h = Driven::new(Hyperspace::new());
        let levels = [level; BANDS];
        for _ in 0..50 {
            h.feed(Some(&levels), true, 0.02, SIZE);
        }
        h
    }

    /// Each star's way out to the edge (1: at it).
    fn reaches(h: &Hyperspace) -> Vec<f32> {
        h.stars
            .iter()
            .map(|s| s.u.abs().max(s.v.abs()) / s.z)
            .collect()
    }

    #[test]
    fn the_stars_fly_out_from_the_point_ahead() {
        let mut h = flying(0.5);
        assert_eq!(h.stars.len(), STARS[1].min((SIZE.x * SIZE.y / PER_STAR) as usize));
        assert!(h.speed > 0.9 * CRUISE);
        let before = reaches(&h);
        h.feed(Some(&[0.5; BANDS]), true, 0.02, SIZE);
        let after = reaches(&h);
        let out = before.iter().zip(&after).filter(|(b, a)| a > b).count();
        // All but the few gone and come in anew.
        assert!(out * 10 > before.len() * 9, "{out} of {}", before.len());
    }

    #[test]
    fn a_beat_surges_the_flight() {
        let mut h = flying(0.1);
        let cruising = h.speed;
        let mut beat = [0.2; BANDS];
        beat[..BANDS / 6].fill(1.0);
        h.feed(Some(&beat), true, 0.02, SIZE);
        assert!(h.surge > 0.0);
        for _ in 0..5 {
            h.feed(Some(&[0.2; BANDS]), true, 0.02, SIZE);
        }
        assert!(h.speed > 3.0 * cruising, "{} {cruising}", h.speed);
        // It calms down again.
        for _ in 0..150 {
            h.feed(Some(&[0.1; BANDS]), true, 0.02, SIZE);
        }
        assert!(h.speed < 1.2 * cruising);
    }

    /// Fed `level` for `seconds`, a beat every half a second.
    fn beating(h: &mut Hyperspace, level: f32, seconds: f32) {
        for i in 0..(seconds * 50.0) as usize {
            h.beat.pulse = if i % 25 == 0 { Pulse::beat(0.9) } else { Pulse::default() };
            h.beat.pulse.level = level;
            h.feed(Some(&[level; BANDS]), true, 0.02, SIZE);
        }
    }

    #[test]
    fn loud_music_jumps_and_drops_out_again_quiet_never_does() {
        let mut h = Hyperspace::new();
        beating(&mut h, 0.4, 30.0);
        assert!(h.phase == Phase::Space && h.tunnel == 0.0);
        let open = h.speed;
        // Loud: it gathers itself, the stars stretching, then jumps.
        let short = h.tail();
        beating(&mut h, 0.95, 1.0);
        assert!(matches!(h.phase, Phase::Charge(_)), "{:?} {}", h.phase, h.energy);
        beating(&mut h, 0.95, CHARGE_S - 0.8);
        assert!(h.tail() > short + 0.1, "{} {short}", h.tail());
        beating(&mut h, 0.95, 3.0);
        assert!(h.phase == Phase::Tunnel && h.tunnel == 1.0);
        assert!(h.speed > 3.0 * open && !h.rings.is_empty());
        // Out by itself in the end, and at once when the music dies down.
        beating(&mut h, 0.95, TUNNEL_S[0]);
        assert!(h.phase == Phase::Space);
        beating(&mut h, 0.95, SPACE_S + CHARGE_S + 2.0);
        assert!(h.phase == Phase::Tunnel);
        beating(&mut h, 0.2, SETTLE_S + 4.0);
        assert!(h.phase == Phase::Space && h.tunnel == 0.0);
    }

    #[test]
    fn paused_it_stands_stopped_it_slows_and_goes() {
        let mut h = flying(0.6);
        let at: Vec<f32> = h.stars.iter().map(|s| s.z).collect();
        h.feed(Some(&[0.6; BANDS]), false, 0.02, SIZE);
        assert_eq!(at, h.stars.iter().map(|s| s.z).collect::<Vec<_>>());
        let mut slower = h.speed;
        for _ in 0..20 {
            h.feed(None, true, 0.02, SIZE);
            assert!(h.speed <= slower);
            slower = h.speed;
        }
        assert!(h.active());
        for _ in 0..100 {
            h.feed(None, true, 0.02, SIZE);
        }
        assert!(!h.active() && h.stars.is_empty());
    }

    #[test]
    fn the_tunnels_sectors_go_once_round() {
        for aspect in [0.1, 1.0, 6.4, 20.0] {
            let ways = around(aspect);
            assert_eq!(ways.len(), SECTORS);
            let mut turned = 0.0;
            for (j, way) in ways.iter().enumerate() {
                let next = ways[(j + 1) % SECTORS];
                let by = (next.angle() - way.angle()).rem_euclid(TAU);
                assert!(by < 0.5, "{aspect} {j} {by}");
                turned += by;
            }
            assert!((turned - TAU).abs() < 1e-3, "{aspect} {turned}");
        }
    }

    #[test]
    fn the_bass_is_at_the_bottom_the_treble_at_the_top() {
        assert!(place_of(0.0, 1.0) < 1e-6);
        assert!((place_of(0.0, -1.0) - 1.0).abs() < 1e-6);
        assert!((place_of(1.0, 0.0) - 0.5).abs() < 1e-6);
        assert!((place_of(-1.0, 0.0) - 0.5).abs() < 1e-6);
        assert!((place_of(-0.5, 0.5) - 0.25).abs() < 1e-6);
    }
}
