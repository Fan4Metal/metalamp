//! Lightning: a ball of it in the middle of the display (`Ball`), a
//! plasma globe that swells with the bass and flares with each strike:
//! threads from its heart to its wavering skin, clouds of light turning in
//! it, short tendrils off it as many as the treble is loud; faint arcs
//! flickering from it to both ends
//! while there is sound, drawn anew every `ARC_S`; and on each beat
//! (`Pulse`, the analysis's beat) bolts striking from it
//! to the display's edges, as real lightning does: a leader grows from the
//! ball's skin to the edge in `LEADER_S` with a bright tip, its branches growing
//! from it as it passes (and branches of branches), then the return
//! stroke lights the whole channel white-hot, lights the sky about it,
//! throws sparks where it hits the edge, and flickers once or twice more
//! along the same channel (`Bolt::pulses`) before its glow fades. What
//! is left of the channel (`Trace`) rises, breaks up into beads and
//! crackles with short discharges (`Kind::Spur`), others creeping along
//! the edge it hit; a strong beat sends a ring of light out from the ball
//! (`waves`). Sharp
//! accents above the bass make smaller strikes, and a loud passage
//! without either strikes now and then too. A bolt is a path of
//! midpoint displacement: each span's middle moved across it by a random
//! share of its length, `DEPTH` times over. Painted as ribbons narrowing
//! to their tips: a wide soft halo, a coloured glow, a hot core, added to
//! the ground on a dark theme (`draw::glow`), so where they cross they
//! brighten. Fed the analysis's levels (`Analysis::levels`).
//!
//! While the tempo is sure (`BeatInfo::locked`) the bolts strike on the
//! beats of the bar (`BeatInfo::hit`), every fourth beat `DOWNBEAT`
//! stronger, a loud passage strikes no more of its own, and the ball's
//! tendrils gather towards each beat (by `CHARGE` and the square of the
//! phase), a charge building up to the strike.

use egui::{Color32, Mesh, Painter, Pos2, Rect, Vec2, pos2, vec2};
use std::f32::consts::TAU;

use crate::palette;
use crate::audio::analysis::{Needs, OnsetLayout};
use super::scene::{Beat, Scene, Sound};
use super::draw::{Rng, blob, ellipse, glow, ribbon, ring};

/// The bands of the levels fed.
pub const BANDS: usize = 32;
/// The arcs are drawn anew this often; under this overall level there
/// are none.
const ARC_S: f32 = 0.07;
const ARC_FROM: f32 = 0.15;
/// The ball's tendrils are drawn anew this often, at most `TENDRILS` of
/// them with the treble loud, none under `TENDRIL_FROM`.
const TENDRIL_S: f32 = 0.05;
const TENDRILS: f32 = 7.0;
const TENDRIL_FROM: f32 = 0.12;
/// An accent: a note starting in the upper two thirds of the spectrum
/// (`ACCENTS`' second group, over about 300 Hz: the analysis's flux,
/// `flux::Starts`); it strikes at `ACCENT_SHARE` of its strength,
/// `ACCENT_GAP_S` after the last strike, leaving the main stroke room
/// before a snare or cymbal.
const ACCENTS: OnsetLayout = OnsetLayout { bands: 3, groups: 2 };
const ACCENT_SHARE: f32 = 0.6;
const ACCENT_GAP_S: f32 = 0.25;
/// A passage louder than `LOUD` with neither a beat nor an accent
/// strikes every `LOUD_S` anyway, so dense music without clear attacks
/// is not left without lightning.
const LOUD: f32 = 0.55;
const LOUD_S: f32 = 0.7;
/// The tempo sure: the strength added on every fourth beat, and the
/// tendrils' share at a beat's start and how much more they grow to its
/// end (by the square of the phase).
const DOWNBEAT: f32 = 0.3;
const CHARGE: (f32, f32) = (0.5, 1.0);
/// How many times a bolt's spans are halved, and how far a span's middle
/// moves across it, as a share of its length.
const DEPTH: u32 = 5;
const ROUGHNESS: f32 = 0.22;
/// The leader reaches the edge in this long; then the return stroke.
const LEADER_S: f32 = 0.04;
/// A stroke's white-hot light halves in about `PULSE_S` × 0.7.
const PULSE_S: f32 = 0.045;
/// The sky's light about a stroke, as a share of its own.
const SKY: f32 = 0.3;
/// Sparks thrown where a bolt hits: at most `SPARKS` for the strongest,
/// falling at `GRAVITY` points a second² (at the reference height),
/// slowed by `DRAG` a second; never more than `MOST_SPARKS` at once.
const SPARKS: f32 = 18.0;
const GRAVITY: f32 = 420.0;
const DRAG: f32 = 2.5;
const MOST_SPARKS: usize = 240;
/// What a stroke leaves of its channel glows this long, breaking up into
/// beads; at most `MOST_TRACES` of them.
const TRACE_S: (f32, f32) = (0.8, 1.3);
const MOST_TRACES: usize = 14;
/// The beads are this far apart at least; a display lower than
/// `BEAD_HEIGHT` has none (they would fill it).
const BEAD_GAP: f32 = 9.0;
const BEAD_HEIGHT: f32 = 40.0;
/// The discharges left about it: a chance of one this often.
const CRACKLE_S: f32 = 0.045;
/// The ball in the middle: its radius, a share of the display's height,
/// how long it takes to grow and to go out when nothing is heard, the
/// threads from its heart to its skin, and the points of the skin.
const BALL: f32 = 0.22;
const BALL_GROWS_S: f32 = 0.4;
const THREADS: usize = 11;
const SKIN: usize = 48;
/// A beat at least `WAVE_FROM` strong sends a ring of light out from the
/// ball, spreading and fading in `WAVE_S`, `WAVE_GAP_S` after the last.
const WAVE_FROM: f32 = 0.6;
const WAVE_S: f32 = 0.5;
const WAVE_GAP_S: f32 = 1.4;
/// The full bar's display height, which the widths and speeds are for.
const REFERENCE_HEIGHT: f32 = 118.0;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Strike,
    Arc,
    Tendril,
    /// A short discharge: what is left about a channel or creeps along
    /// the edge it hit, and those the ball throws at an accent.
    Spur,
}

struct Path {
    /// In points from the display's top left.
    points: Vec<Pos2>,
    /// When the leader starts down it, seconds after the strike.
    start: f32,
    /// Its width where it starts, a share of the main path's.
    width: f32,
}

struct Bolt {
    kind: Kind,
    /// The main path first, then its branches.
    paths: Vec<Path>,
    /// The leader's time from one point to the next.
    step: f32,
    age: f32,
    life: f32,
    strength: f32,
    /// The strokes along the channel: seconds after the return stroke,
    /// and their light (the first at 0, at 1).
    pulses: Vec<(f32, f32)>,
    /// Where the main path meets the edge and the way into the display:
    /// sparks are thrown there at the return stroke.
    hit: Option<(Pos2, Vec2)>,
    struck: bool,
}

impl Bolt {
    /// Seconds since the return stroke (none: the leader still grows).
    fn after(&self) -> Option<f32> {
        match self.kind {
            Kind::Strike => (self.age >= LEADER_S).then_some(self.age - LEADER_S),
            _ => Some(self.age),
        }
    }

    /// The white-hot light of the channel now (0–1).
    fn hot(&self) -> f32 {
        match (self.kind, self.after()) {
            (Kind::Strike, None) => 0.35,
            (Kind::Strike, Some(t)) => self
                .pulses
                .iter()
                .filter(|(at, _)| t >= *at)
                .map(|(at, h)| h * (-(t - at) / PULSE_S).exp())
                .fold(0.0, f32::max),
            _ => 1.0 - self.age / self.life,
        }
    }

    /// The channel's afterglow, in its colour, fading over the bolt's
    /// life (0–1; none while the leader grows).
    fn rest(&self) -> f32 {
        match (self.kind, self.after()) {
            (Kind::Strike, Some(t)) => {
                let rest = (1.0 - t / (self.life - LEADER_S)).max(0.0);
                rest * rest
            }
            _ => 0.0,
        }
    }
}

struct Spark {
    at: Pos2,
    speed: Vec2,
    age: f32,
    life: f32,
    /// Its place across the display, for its colour.
    place: f32,
}

/// What a stroke leaves of a path of its channel: a glow that rises and
/// breaks up into beads, as each point of it lasts its own time.
struct Trace {
    points: Vec<Pos2>,
    /// How long each point lasts, a share of `life`.
    lasts: Vec<f32>,
    /// Each point's own drift, in points a second.
    drift: Vec<Vec2>,
    /// Where the main path hit the edge, as the bolt's.
    hit: Option<(Pos2, Vec2)>,
    age: f32,
    life: f32,
    strength: f32,
    width: f32,
}

/// The ball of lightning in the middle.
#[derive(Default)]
struct Ball {
    /// How much of it there is: grows to 1, falls to 0 in silence.
    grown: f32,
    /// The time its skin and its clouds move by, faster with the sound.
    sway: f32,
    /// The light of a strike from it, fading.
    flare: f32,
    /// The ways its threads go, and the threads, in its radii.
    ways: Vec<f32>,
    threads: Vec<Vec<Pos2>>,
}

pub struct Lightning {
    rng: Rng,
    /// The beat heard and the tempo (`scene::Beat`), set before each feed.
    pub beat: Beat,
    /// The accent heard since the frame before (0: none), set by the
    /// visualizer before each feed (`Analysis::starts`).
    pub accent: f32,
    bolts: Vec<Bolt>,
    sparks: Vec<Spark>,
    traces: Vec<Trace>,
    ball: Ball,
    /// The rings of light sent out by the ball: their ages.
    waves: Vec<f32>,
    /// The display's height, which the bolts keep within.
    height: f32,
    since_crackle: f32,
    since_wave: f32,
    /// The treble shown (falling as the beat's levels do).
    treble: f32,
    since_strike: f32,
    since_arcs: f32,
    since_tendrils: f32,
    /// The side the next bolt strikes: the right one when true.
    right: bool,
}

impl Default for Lightning {
    fn default() -> Self {
        Self::new()
    }
}

impl Lightning {
    pub fn new() -> Lightning {
        Lightning {
            rng: Rng::default(),
            beat: Beat::new(),
            accent: 0.0,
            bolts: Vec::new(),
            sparks: Vec::new(),
            traces: Vec::new(),
            ball: Ball::default(),
            waves: Vec::new(),
            height: 0.0,
            since_crackle: 0.0,
            since_wave: WAVE_GAP_S,
            treble: 0.0,
            since_strike: 0.0,
            since_arcs: 0.0,
            since_tendrils: 0.0,
            right: true,
        }
    }

    /// Moves on by `dt` seconds with the levels heard now (`None`:
    /// nothing; `moved` false: paused, all stands) in a display of
    /// `size`.
    pub fn feed(&mut self, levels: Option<&[f32]>, moved: bool, dt: f32, size: Vec2) {
        if levels.is_some() && !moved {
            return;
        }
        self.height = size.y;
        for b in &mut self.bolts {
            b.age += dt;
        }
        self.bolts.retain(|b| b.age < b.life);
        let scale = (size.y / REFERENCE_HEIGHT).clamp(0.6, 1.5);
        for s in &mut self.sparks {
            s.age += dt;
            s.at += s.speed * dt;
            s.speed.y += GRAVITY * scale * dt;
            s.speed *= (1.0 - DRAG * dt).max(0.0);
        }
        self.sparks.retain(|s| s.age < s.life);
        // The return strokes struck since the frame before throw sparks.
        for i in 0..self.bolts.len() {
            let b = &self.bolts[i];
            if b.kind == Kind::Strike && !b.struck && b.age >= LEADER_S {
                let (hit, strength) = (b.hit, b.strength);
                self.bolts[i].struck = true;
                self.leave_traces(i, scale);
                self.ball.flare = self.ball.flare.max(strength);
                if let Some((at, inward)) = hit {
                    self.throw_sparks(at, inward, strength, size, scale);
                }
            }
        }
        self.since_strike += dt;
        self.since_arcs += dt;
        self.since_tendrils += dt;
        self.since_crackle += dt;
        self.since_wave += dt;
        self.crackle(dt, scale);
        // The tempo sure, its beats of the bar are the strikes.
        self.beat.follow(levels.is_some(), dt);
        let (r, locked) = (self.beat.rhythm, self.beat.locked());
        let downbeat = if self.beat.downbeat() { DOWNBEAT } else { 0.0 };
        let struck = self.beat.struck().map(|h| (h + downbeat).min(1.0));
        let bands = levels.unwrap_or_default();
        let mean = |s: &[f32]| s.iter().sum::<f32>() / s.len().max(1) as f32;
        let accent = Some(std::mem::take(&mut self.accent)).filter(|&a| a > 0.0 && levels.is_some());
        let treble = mean(&bands[bands.len() * 2 / 3..]);
        self.treble = treble.max(self.treble - dt / 0.3).max(0.0);
        let level = mean(bands);
        self.move_ball(levels.is_some(), dt);
        if struck.is_some_and(|s| s >= WAVE_FROM) && self.since_wave >= WAVE_GAP_S {
            self.since_wave = 0.0;
            self.waves.push(0.0);
        }
        if bands.is_empty() || size.x < 8.0 || size.y < 8.0 {
            return;
        }
        let secondary = accent
            .filter(|_| self.since_strike >= ACCENT_GAP_S)
            .map(|s| s * ACCENT_SHARE);
        let loud = (!locked && level > LOUD && self.since_strike > LOUD_S).then_some(0.4);
        if let Some(strength) = struck.or(secondary).or(loud) {
            self.strike(size, strength);
            self.since_strike = 0.0;
        } else if let Some(strength) = accent {
            // Too soon after a strike for another: a small discharge.
            self.spit(size, strength, scale);
        }
        if self.since_arcs >= ARC_S {
            self.since_arcs = 0.0;
            self.bolts.retain(|b| b.kind != Kind::Arc);
            if level > ARC_FROM {
                for right in [false, true] {
                    self.arc(size, right, level);
                }
            }
        }
        if self.since_tendrils >= TENDRIL_S {
            self.since_tendrils = 0.0;
            self.bolts.retain(|b| b.kind != Kind::Tendril);
            if treble > TENDRIL_FROM && level > ARC_FROM {
                let charge = if locked { CHARGE.0 + CHARGE.1 * r.phase * r.phase } else { 1.0 };
                let n = (treble * TENDRILS * charge).round() as usize;
                for _ in 0..n.max(1) {
                    self.tendril(size, treble);
                }
            }
        }
    }

    /// Something still shows: keep repainting.
    pub fn active(&self) -> bool {
        !self.bolts.is_empty()
            || !self.sparks.is_empty()
            || !self.traces.is_empty()
            || !self.waves.is_empty()
            || self.ball.grown > 0.0
            || self.beat.pulse.bass > 0.0
            || self.beat.pulse.level > 0.0
    }

    /// Where the ball's skin is on the way from the middle to `target`.
    fn skin(&self, size: Vec2, target: Pos2) -> Pos2 {
        let centre = pos2(size.x / 2.0, size.y / 2.0);
        centre + (target - centre).normalized() * size.y * BALL * 0.9
    }

    /// Bolts from the ball to the edges, more of them the stronger.
    fn strike(&mut self, size: Vec2, strength: f32) {
        let centre = pos2(size.x / 2.0, size.y / 2.0);
        for _ in 0..1 + (strength * 2.0) as usize {
            self.right = !self.right;
            let side = if self.right { 1.0 } else { -1.0 };
            // Mostly to the end of the display, else to its top or bottom
            // edge far from the middle.
            let (target, inward) = if self.rng.unit() < 0.6 {
                (
                    pos2(
                        centre.x + side * size.x / 2.0,
                        size.y * self.rng.between(0.1, 0.9),
                    ),
                    vec2(-side, 0.0),
                )
            } else {
                let top = self.rng.unit() < 0.5;
                (
                    pos2(
                        centre.x + side * size.x * self.rng.between(0.25, 0.48),
                        if top { 0.0 } else { size.y },
                    ),
                    vec2(0.0, if top { 1.0 } else { -1.0 }),
                )
            };
            // It leaves the ball where it will, not straight at its aim.
            let way = target + vec2(0.0, size.y * self.rng.between(-1.2, 1.2));
            let from = self.skin(size, way);
            let main = self.path(from, target, DEPTH, ROUGHNESS);
            let step = LEADER_S / (main.len() - 1) as f32;
            let mut paths = vec![Path {
                points: main,
                start: 0.0,
                width: 1.0,
            }];
            for _ in 0..1 + (strength * 2.0 + self.rng.unit() * 1.5) as usize {
                let (at, branch) = self.branch(&paths[0].points, 0.15, 0.75, 0.3, 0.55, DEPTH - 1);
                let start = at as f32 * step;
                // A branch of the branch, now and then.
                if self.rng.unit() < 0.55 {
                    let (sub_at, sub) = self.branch(&branch, 0.25, 0.7, 0.35, 0.7, DEPTH - 2);
                    paths.push(Path {
                        points: sub,
                        start: start + sub_at as f32 * step,
                        width: 0.3,
                    });
                }
                paths.push(Path {
                    points: branch,
                    start,
                    width: 0.55,
                });
            }
            // The strokes along the channel: the return stroke, then
            // once or twice more for the stronger ones.
            let life = 0.22 + 0.24 * strength;
            let mut pulses = vec![(0.0, 1.0)];
            if self.rng.unit() < 0.35 + 0.55 * strength {
                pulses.push((self.rng.between(0.07, 0.14), self.rng.between(0.6, 0.9)));
                if self.rng.unit() < 0.5 * strength {
                    pulses.push((self.rng.between(0.17, 0.24), self.rng.between(0.45, 0.7)));
                }
            }
            self.bolts.push(Bolt {
                kind: Kind::Strike,
                paths,
                step,
                age: 0.0,
                life: LEADER_S + life,
                strength,
                pulses,
                hit: Some((target, inward)),
                struck: false,
            });
        }
    }

    /// A branch off `path`: from a point `from`–`to` of the way along,
    /// turned 15–50° from the way to its end, `least`–`most` of that long.
    /// Its first point's index on `path`, and its points.
    fn branch(
        &mut self,
        path: &[Pos2],
        from: f32,
        to: f32,
        least: f32,
        most: f32,
        depth: u32,
    ) -> (usize, Vec<Pos2>) {
        let n = path.len();
        let at = ((n as f32 * self.rng.between(from, to)) as usize).min(n - 2);
        let start = path[at];
        let way = path[n - 1] - start;
        let turn = self.rng.between(15.0, 50.0).to_radians()
            * if self.rng.unit() < 0.5 { -1.0 } else { 1.0 };
        let (sin, cos) = turn.sin_cos();
        let length = self.rng.between(least, most);
        let mut end = start + vec2(way.x * cos - way.y * sin, way.x * sin + way.y * cos) * length;
        end.y = end.y.clamp(0.0, self.height.max(0.0));
        (at, self.path(start, end, depth, ROUGHNESS * 1.1))
    }

    /// A faint arc from the middle to one end.
    fn arc(&mut self, size: Vec2, right: bool, level: f32) {
        let centre = pos2(size.x / 2.0, size.y / 2.0);
        let turn = self.rng.between(-0.8, 0.8);
        let x = if right { size.x } else { 0.0 };
        let target = pos2(x, centre.y + size.y * 0.6 * (self.rng.unit() - 0.5));
        let side = if right { 1.0 } else { -1.0 };
        let from = self.skin(size, centre + vec2(side, turn));
        let path = self.path(from, target, DEPTH, ROUGHNESS * 0.8);
        self.bolts.push(Bolt {
            kind: Kind::Arc,
            paths: vec![Path {
                points: path,
                start: 0.0,
                width: 0.45,
            }],
            step: 0.0,
            age: 0.0,
            life: ARC_S * 1.6,
            strength: (level * 0.6).min(0.5),
            pulses: Vec::new(),
            hit: None,
            struck: true,
        });
    }

    /// A short crackling tendril off the ball's skin.
    fn tendril(&mut self, size: Vec2, treble: f32) {
        let centre = pos2(size.x / 2.0, size.y / 2.0);
        let angle = self.rng.unit() * TAU;
        let reach = size.y.min(size.x) * self.rng.between(0.14, 0.36) * (0.6 + 0.6 * treble);
        let from = self.skin(size, centre + Vec2::angled(angle));
        let lean = Vec2::angled(angle + self.rng.between(-0.5, 0.5));
        let end = from + vec2(lean.x * 1.4, lean.y) * reach;
        let path = self.path(from, end, 3, 0.3);
        self.bolts.push(Bolt {
            kind: Kind::Tendril,
            paths: vec![Path {
                points: path,
                start: 0.0,
                width: 0.4,
            }],
            step: 0.0,
            age: 0.0,
            life: TENDRIL_S * self.rng.between(1.0, 1.8),
            strength: (0.25 + 0.6 * treble).min(0.7),
            pulses: Vec::new(),
            hit: None,
            struck: true,
        });
    }

    /// A short discharge from `a` to `b`.
    fn spur(&mut self, a: Pos2, b: Pos2, width: f32, life: f32, strength: f32) {
        // Spans of about 5 points.
        let depth = ((b - a).length() / 5.0).max(2.0).log2().round().clamp(2.0, 5.0) as u32;
        let path = self.path(a, b, depth, 0.3);
        self.bolts.push(Bolt {
            kind: Kind::Spur,
            paths: vec![Path { points: path, start: 0.0, width }],
            step: 0.0,
            age: 0.0,
            life,
            strength,
            pulses: Vec::new(),
            hit: None,
            struck: true,
        });
    }

    /// The traces left by the channel of bolt `i`: its main path and its
    /// own branches, not theirs.
    fn leave_traces(&mut self, i: usize, scale: f32) {
        let b = &self.bolts[i];
        let (strength, hit) = (b.strength, b.hit);
        for (k, path) in b.paths.iter().enumerate().filter(|(_, p)| p.width > 0.5) {
            // The points between last less, each its own time.
            let rng = &mut self.rng;
            let lasts = path.points.iter().map(|_| 0.3 + 0.7 * rng.unit().powi(2)).collect();
            let drift = path
                .points
                .iter()
                .map(|_| vec2(rng.between(-5.0, 5.0), rng.between(-13.0, -2.0)) * scale)
                .collect();
            self.traces.push(Trace {
                points: path.points.clone(),
                lasts,
                drift,
                hit: hit.filter(|_| k == 0),
                age: 0.0,
                life: rng.between(TRACE_S.0, TRACE_S.1) * (0.6 + 0.4 * strength),
                strength,
                width: path.width,
            });
        }
        let over = self.traces.len().saturating_sub(MOST_TRACES);
        self.traces.drain(..over);
    }

    /// The traces and the waves move on; short discharges run along the
    /// traces, leap off them and creep along the edges hit, fewer as they
    /// fade.
    fn crackle(&mut self, dt: f32, scale: f32) {
        for t in &mut self.traces {
            t.age += dt;
            for (p, d) in t.points.iter_mut().zip(&t.drift) {
                *p += *d * dt;
            }
        }
        self.traces.retain(|t| t.age < t.life);
        for age in &mut self.waves {
            *age += dt;
        }
        self.waves.retain(|age| *age < WAVE_S);
        if self.since_crackle < CRACKLE_S {
            return;
        }
        self.since_crackle = 0.0;
        for i in 0..self.traces.len() {
            let t = &self.traces[i];
            let left = 1.0 - t.age / t.life;
            // The stroke itself outshines them.
            if t.age < 0.1 || left < 0.2 {
                continue;
            }
            let (strength, n, hit) = (t.strength, t.points.len(), t.hit);
            if self.rng.unit() < 0.55 * left * (0.4 + 0.6 * strength) {
                let from = (self.rng.unit() * (n - 1) as f32) as usize;
                let a = self.traces[i].points[from];
                let b = if self.rng.unit() < 0.5 {
                    let on = 2 + (self.rng.unit() * 5.0) as usize;
                    self.traces[i].points[(from + on).min(n - 1)]
                } else {
                    a + Vec2::angled(self.rng.unit() * TAU) * self.rng.between(9.0, 24.0) * scale
                };
                let life = self.rng.between(0.05, 0.11);
                self.spur(a, b, 0.45, life, 0.45 + 0.5 * left);
            }
            if let Some((at, inward)) = hit
                && self.rng.unit() < 1.1 * left
            {
                let way = if self.rng.unit() < 0.5 { -1.0 } else { 1.0 };
                let end = at
                    + inward.rot90() * way * self.rng.between(14.0, 60.0) * scale * left
                    + inward * self.rng.between(1.0, 9.0) * scale;
                let life = self.rng.between(0.05, 0.1);
                self.spur(at + inward, end, 0.55, life, 0.4 + 0.6 * left);
            }
        }
    }

    /// The ball grows while there is sound and goes out without; its
    /// threads wander and are drawn anew every `TENDRIL_S`.
    fn move_ball(&mut self, sounding: bool, dt: f32) {
        let b = &mut self.ball;
        let grows = if sounding { 1.0 } else { -1.0 };
        b.grown = (b.grown + grows * dt / BALL_GROWS_S).clamp(0.0, 1.0);
        b.sway += dt * (0.7 + 1.6 * self.beat.pulse.bass);
        b.flare *= (-dt / 0.14).exp();
        if b.ways.is_empty() {
            b.ways = (0..THREADS).map(|i| TAU * i as f32 / THREADS as f32).collect();
        }
        for w in &mut b.ways {
            *w += self.rng.between(-3.4, 3.8) * dt;
        }
        if b.threads.is_empty() || self.since_tendrils >= TENDRIL_S {
            b.threads.clear();
            for w in &b.ways {
                let end = Vec2::angled(*w).to_pos2();
                b.threads.push(jagged(&mut self.rng, Pos2::ZERO, end, 3, 0.26, None));
            }
        }
    }

    /// The ball throws a small discharge to the top or the bottom.
    fn spit(&mut self, size: Vec2, strength: f32, scale: f32) {
        let up = self.rng.unit() < 0.5;
        let x = size.x / 2.0 + size.y * self.rng.between(-1.1, 1.1);
        let end = pos2(x, if up { 0.0 } else { size.y });
        let life = self.rng.between(0.12, 0.2);
        self.spur(self.skin(size, end), end, 0.7, life, 0.5 + 0.5 * strength);
        self.ball.flare = self.ball.flare.max(0.4 * strength);
        let inward = vec2(0.0, if up { 1.0 } else { -1.0 });
        self.throw_sparks(end, inward, 0.1, size, scale);
    }

    /// Sparks thrown into the display from `at`, where a bolt hit.
    fn throw_sparks(&mut self, at: Pos2, inward: Vec2, strength: f32, size: Vec2, scale: f32) {
        let n = (SPARKS * strength) as usize + 3;
        let along = inward.rot90();
        let place = (at.x / size.x).clamp(0.0, 1.0);
        for _ in 0..n {
            let speed = (inward * self.rng.between(40.0, 220.0)
                + along * self.rng.between(-160.0, 160.0)
                + vec2(0.0, -self.rng.between(0.0, 120.0)))
                * scale;
            self.sparks.push(Spark {
                at,
                speed,
                age: 0.0,
                life: self.rng.between(0.25, 0.6),
                place,
            });
        }
        if self.sparks.len() > MOST_SPARKS {
            let over = self.sparks.len() - MOST_SPARKS;
            self.sparks.drain(..over);
        }
    }

    /// A `jagged` path within the display.
    fn path(&mut self, a: Pos2, b: Pos2, depth: u32, roughness: f32) -> Vec<Pos2> {
        jagged(&mut self.rng, a, b, depth, roughness, Some(self.height))
    }

    pub fn paint(&self, painter: &Painter, rect: Rect) {
        let painter = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
        let colours = palette::visual_for(crate::settings::Visual::Lightning);
        let dark = colours.is_dark();
        // Glows lie over a light ground rather than adding to it: softer.
        let haze = if dark { 1.0 } else { 0.55 };
        let thick = (rect.height() / REFERENCE_HEIGHT).clamp(0.7, 1.4);
        let centre = rect.center();
        let offset = rect.min.to_vec2();
        let place = move |p: Pos2| ((p.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
        // White-hot on a dark ground; the scheme's deepest on a light one.
        let hot = move |p: f32, heat: f32| {
            if dark {
                colours.at(1.0, p).lerp_to_gamma(Color32::WHITE, 0.15 + 0.8 * heat)
            } else {
                colours.peak(p)
            }
        };
        let mut mesh = Mesh::default();

        // The glow across the display, brighter with the bass and the
        // strokes.
        let flash = self
            .bolts
            .iter()
            .filter(|b| b.kind == Kind::Strike && b.after().is_some())
            .map(|b| b.strength * b.hot())
            .fold(0.0, f32::max);
        let wash = colours.at(1.0, 0.5);
        let a = (0.03 + 0.14 * self.beat.pulse.bass + 0.1 * flash) * haze;
        let wash = glow(wash, a, dark);
        for (x0, x1, c0, c1) in [
            (rect.left(), centre.x, Color32::TRANSPARENT, wash),
            (centre.x, rect.right(), wash, Color32::TRANSPARENT),
        ] {
            let i = mesh.vertices.len() as u32;
            mesh.colored_vertex(pos2(x0, rect.top()), c0);
            mesh.colored_vertex(pos2(x1, rect.top()), c1);
            mesh.colored_vertex(pos2(x1, rect.bottom()), c1);
            mesh.colored_vertex(pos2(x0, rect.bottom()), c0);
            mesh.add_triangle(i, i + 1, i + 2);
            mesh.add_triangle(i, i + 2, i + 3);
        }

        let mut shown: Vec<Pos2> = Vec::with_capacity(1 << (DEPTH + 2));
        let shown_at = |shown: &mut Vec<Pos2>, points: &[Pos2], offset: Vec2| {
            shown.clear();
            shown.extend(points.iter().map(|p| *p + offset));
        };

        // The sky lit about each stroke, and the edge where it hit.
        for b in self.bolts.iter().filter(|b| b.kind == Kind::Strike) {
            let Some(t) = b.after() else {
                continue;
            };
            let light = b.hot() * b.strength;
            let main = &b.paths[0].points;
            let (from, to) = (main[0] + offset, main[main.len() - 1] + offset);
            let middle = from + (to - from) * 0.55;
            let reach = (to - from).length();
            ellipse(
                &mut mesh,
                middle,
                vec2(reach * 0.6, rect.height() * 0.9),
                glow(colours.at(0.8, place(middle)), SKY * light * haze, dark),
            );
            let impact = (1.0 - t / 0.3).max(0.0);
            if impact > 0.0 {
                let r = (10.0 + 22.0 * b.strength) * thick * (1.0 + 1.5 * t);
                ellipse(
                    &mut mesh,
                    to,
                    vec2(r, r),
                    glow(hot(place(to), 0.5), 0.5 * impact * impact * haze, dark),
                );
            }
        }

        // What is left of the channels: a glow breaking up into beads.
        for t in &self.traces {
            let k = t.age / t.life;
            // It shows as the stroke's own light goes.
            let shows = (t.age / 0.15).min(1.0) * (0.5 + 0.5 * t.strength);
            let light = |i: usize| ((t.lasts[i] - k) / 0.35).clamp(0.0, 1.0) * shows;
            shown_at(&mut shown, &t.points, offset);
            ribbon(
                &mut mesh,
                &shown,
                |_| (2.2 + 3.0 * k) * t.width * thick,
                |i, p| glow(colours.at(0.9, place(p)), 0.34 * light(i) * haze, dark),
                true,
            );
            // The beads gather once the glow between them goes.
            let beads = ((k - 0.2) / 0.25).clamp(0.0, 1.0);
            let mut last: Option<Pos2> = None;
            for (i, &p) in shown.iter().enumerate().filter(|(i, _)| t.lasts[*i] > 0.6) {
                if rect.height() < BEAD_HEIGHT || last.is_some_and(|l| (p - l).length() < BEAD_GAP * thick) {
                    continue;
                }
                last = Some(p);
                let r = (1.2 + 2.2 * t.lasts[i]) * t.width.sqrt() * thick;
                let l = light(i) * beads;
                ellipse(&mut mesh, p, Vec2::splat(r * 1.9), glow(colours.at(1.0, place(p)), 0.3 * l * haze, dark));
                ellipse(&mut mesh, p, Vec2::splat(r * 0.6), glow(hot(place(p), 0.4), 0.8 * l, dark));
            }
        }

        // The channels: a wide soft halo, a coloured glow, a hot core,
        // each narrowing to the tips.
        for b in &self.bolts {
            let leading = b.after().is_none();
            let strike = b.kind == Kind::Strike;
            // The halo's, the glow's and the core's light, and how
            // white-hot the core is: a stroke's white light cools into
            // the channel's colour, the afterglow fading.
            let (h, r, s) = (b.hot(), b.rest(), b.strength);
            let (halo_light, glow_light, core, heat) = match b.kind {
                Kind::Strike if leading => (0.1, 0.4, 0.55, 0.4),
                Kind::Strike => {
                    let k = 0.6 + 0.4 * s;
                    (
                        0.25 * k * (h + 0.35 * r),
                        k * (0.8 * h + 0.4 * r),
                        k * (1.3 * h + 0.1 * r).min(1.0),
                        h,
                    )
                }
                Kind::Arc => (0.12 * s * h, 0.55 * s * h, 0.45 * s * h, 0.0),
                Kind::Tendril => (0.12 * s * h, 0.55 * s * h, 0.8 * s * h, 0.3),
                Kind::Spur => (0.14 * s * h, 0.6 * s * h, 0.9 * s * h, 0.6 * h),
            };
            let hot_light = if strike { h } else { 0.0 };
            let base = if strike { 1.0 + 0.8 * b.strength } else { 1.0 } * thick;
            for path in &b.paths {
                shown.clear();
                let n = path.points.len();
                if leading {
                    let k = (b.age - path.start) / b.step;
                    if k <= 0.0 {
                        continue;
                    }
                    let whole = k as usize;
                    if whole + 1 >= n {
                        shown.extend(path.points.iter().map(|p| *p + offset));
                    } else {
                        shown.extend(path.points[..=whole].iter().map(|p| *p + offset));
                        let (p, q) = (path.points[whole], path.points[whole + 1]);
                        shown.push(p + (q - p) * k.fract() + offset);
                    }
                } else {
                    shown.extend(path.points.iter().map(|p| *p + offset));
                }
                if shown.len() < 2 {
                    continue;
                }
                let last = (n - 1) as f32;
                let taper = |i: usize| 1.0 - 0.65 * (i as f32 / last).min(1.0);
                let w = base * path.width;
                if halo_light > 0.005 {
                    ribbon(
                        &mut mesh,
                        &shown,
                        |i| 8.0 * w * taper(i),
                        |_, p| glow(colours.at(0.8, place(p)), halo_light * haze, dark),
                        true,
                    );
                }
                ribbon(
                    &mut mesh,
                    &shown,
                    |i| 2.8 * w * taper(i),
                    |_, p| glow(colours.at(1.0, place(p)), glow_light, dark),
                    true,
                );
                if core > 0.01 {
                    ribbon(
                        &mut mesh,
                        &shown,
                        |i| 0.55 * w * taper(i) * (0.7 + 0.6 * hot_light),
                        |_, p| glow(hot(place(p), heat), core, dark),
                        false,
                    );
                }
                // The leader's tip, brighter than the channel behind it.
                if leading && let Some(&tip) = shown.last() {
                    ellipse(
                        &mut mesh,
                        tip,
                        Vec2::splat(5.0 * w),
                        glow(colours.at(1.0, place(tip)), 0.55 * haze, dark),
                    );
                    ellipse(
                        &mut mesh,
                        tip,
                        Vec2::splat(1.6 * w),
                        glow(hot(place(tip), 1.0), 1.0, dark),
                    );
                }
            }
        }

        // The sparks: short streaks along their flight, hot heads.
        for s in &self.sparks {
            let t = s.age / s.life;
            let light = (1.0 - t * t) * (1.0 - t).sqrt();
            let head = s.at + offset;
            // No longer than it has flown.
            let tail = head - s.speed * s.age.min(0.05);
            let c = colours.at(1.0, s.place);
            ribbon(
                &mut mesh,
                &[head, tail],
                |i| if i == 0 { 1.0 * thick } else { 0.5 },
                |i, _| {
                    let c = if i == 0 { hot(s.place, 1.0 - t) } else { c };
                    glow(c, if i == 0 { light } else { 0.0 }, dark)
                },
                true,
            );
            ellipse(
                &mut mesh,
                head,
                vec2(4.0, 4.0) * thick,
                glow(c, 0.3 * light * haze, dark),
            );
        }

        // The rings of light a strong beat sends out from the ball.
        let bass = self.beat.pulse.bass;
        let ball = &self.ball;
        let radius = rect.height() * BALL;
        for age in &self.waves {
            let k = age / WAVE_S;
            let left = (1.0 - k) * (1.0 - k);
            let r = radius * (1.0 + 4.5 * (1.0 - (1.0 - k).powi(2)));
            ring(&mut mesh, centre, r, (2.0 + 9.0 * k) * thick, glow(colours.at(1.0, 0.5), 0.55 * left * haze, dark));
        }

        // The ball: a halo, a dark globe the bolts end at, clouds of light
        // turning in it, threads from its heart to its skin, the skin
        // itself wavering, a hot heart. Going out it shrinks to an ember.
        let (g, f) = (ball.grown, ball.flare);
        let lit = g * (0.55 + 0.45 * bass);
        let r = radius * (0.3 + 0.7 * g) * (0.92 + 0.2 * bass + 0.12 * f);
        let middle = colours.at(1.0, 0.5);
        for (reach, light) in [(5.5, 0.12), (3.0, 0.2), (1.8, 0.3)] {
            let light = light * (0.3 + 0.7 * lit + 0.8 * f) * haze;
            ellipse(&mut mesh, centre, Vec2::splat(r * reach), glow(middle, light, dark));
        }
        // On a light ground a pale globe, or its threads would not show.
        let globe = if dark {
            colours.at(0.1, 0.5).gamma_multiply(0.6 * g)
        } else {
            middle.gamma_multiply(0.14 * g)
        };
        blob(&mut mesh, centre, Vec2::splat(r * 0.96), 0.0, globe);
        ellipse(&mut mesh, centre, Vec2::splat(r * 1.1), glow(middle, (0.2 + 0.3 * lit + 0.25 * f) * haze, dark));
        for i in 0..5 {
            let i = i as f32;
            let turn = ball.sway * (0.8 + 0.23 * i) * if i as i32 % 2 == 0 { 1.0 } else { -1.0 } + 1.7 * i;
            let out = 0.42 + 0.14 * (ball.sway * 0.9 + 2.1 * i).sin();
            let at = centre + vec2(turn.cos(), turn.sin() * 0.85) * r * out;
            let c = colours.at(1.0, if i as i32 % 2 == 0 { 0.12 } else { 0.38 });
            ellipse(&mut mesh, at, Vec2::splat(r * 0.5), glow(c, 0.42 * lit * haze, dark));
        }
        // The skin's radius on the way `a`: waves running round it, taller
        // with the bass.
        let skin = |a: f32| {
            let s = ball.sway * 3.0;
            let wave = 0.5 * (3.0 * a + s).sin() + 0.35 * (5.0 * a - 1.4 * s).sin() + 0.25 * (9.0 * a + 2.2 * s).sin();
            r * (1.0 + (0.025 + 0.05 * bass + 0.05 * f) * wave)
        };
        for (thread, way) in ball.threads.iter().zip(&ball.ways) {
            let long = skin(*way);
            shown.clear();
            shown.extend(thread.iter().map(|p| centre + p.to_vec2() * long));
            ribbon(&mut mesh, &shown, |i| (1.0 + 0.12 * i as f32) * thick, |_, p| glow(colours.at(1.0, place(p)), 0.45 * lit, dark), true);
            ribbon(
                &mut mesh,
                &shown,
                |_| 0.12 * thick,
                |i, _| glow(hot(0.5, 0.4), (0.4 + 0.05 * i as f32) * lit, dark),
                false,
            );
            let touch = shown[shown.len() - 1];
            ellipse(&mut mesh, touch, Vec2::splat(r * 0.2), glow(hot(0.5, 0.4), 0.5 * lit, dark));
        }
        shown.clear();
        shown.extend((0..=SKIN).map(|i| {
            let a = TAU * i as f32 / SKIN as f32;
            centre + Vec2::angled(a) * skin(a)
        }));
        ribbon(&mut mesh, &shown, |_| r * 0.26, |_, _| glow(middle, 0.4 * lit + 0.3 * f, dark), true);
        ribbon(&mut mesh, &shown, |_| 0.9 * thick, |_, _| glow(hot(0.5, 0.3 + 0.5 * f), 0.55 * lit + 0.35 * f, dark), true);
        // Where the bolts leave it.
        for b in self.bolts.iter().filter(|b| b.kind == Kind::Strike) {
            let from = b.paths[0].points[0] + offset;
            let light = b.hot() * (0.5 + 0.5 * b.strength);
            ellipse(&mut mesh, from, Vec2::splat(r * 0.5), glow(hot(0.5, 0.8), light * haze, dark));
        }
        let heart = hot(0.5, 0.5 + 0.5 * f);
        ellipse(&mut mesh, centre, Vec2::splat(r * (0.5 + 0.35 * f)), glow(heart, 0.3 * lit + 0.25 * f, dark));
        ellipse(&mut mesh, centre, Vec2::splat((r * (0.2 + 0.14 * f)).max(2.0)), glow(heart, 0.35 + 0.65 * g, dark));
        painter.add(mesh);
    }
}

/// A jagged path from `a` to `b`: its spans halved `depth` times, each
/// middle moved across its span by up to `roughness` of it; within
/// `height`, moved the other way where it would leave it.
fn jagged(
    rng: &mut Rng,
    a: Pos2,
    b: Pos2,
    depth: u32,
    roughness: f32,
    height: Option<f32>,
) -> Vec<Pos2> {
    let mut points = vec![a, b];
    for _ in 0..depth {
        let mut next = Vec::with_capacity(points.len() * 2);
        for w in points.windows(2) {
            let (p, q) = (w[0], w[1]);
            let span = q - p;
            let across = vec2(-span.y, span.x);
            let shift = (rng.unit() * 2.0 - 1.0) * roughness;
            let mut middle = p + span / 2.0 + across * shift;
            if let Some(h) = height
                && !(h * 0.03..=h * 0.97).contains(&middle.y)
            {
                middle = p + span / 2.0 - across * shift;
                middle.y = middle.y.clamp(0.0, h.max(0.0));
            }
            next.push(p);
            next.push(middle);
        }
        next.push(b);
        points = next;
    }
    points
}

impl Scene for Lightning {
    fn needs(&self, _size: Vec2) -> Needs {
        Needs { onsets: Some(ACCENTS), notes: false }
    }

    fn hear(&mut self, sound: &Sound, size: Vec2) {
        let _ = size;
        self.beat.hear(sound);
        self.accent = sound.starts(ACCENTS.groups)[1];
        let levels = sound.levels(BANDS);
        self.feed(levels.as_deref(), sound.clock.moved(), sound.clock.dt_heard, size);
    }

    fn paint(&mut self, painter: &Painter, rect: Rect) {
        Lightning::paint(self, painter, rect);
    }

    fn active(&self) -> bool {
        Lightning::active(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::analysis::BeatInfo;
    use crate::audio::analysis::Driven;

    impl Driven<Lightning> {
        /// As the visualizer feeds it.
        fn feed(&mut self, levels: Option<&[f32]>, moved: bool, dt: f32, size: Vec2) {
            if levels.is_none() || moved {
                let (beat, starts) = self.driver.hear(levels, dt, ACCENTS.groups);
                self.scene.beat.pulse = beat;
                self.scene.accent = starts[1];
            } else {
                self.scene.beat.pulse.struck = None;
            }
            self.scene.feed(levels, moved, dt, size);
        }
    }


    fn strikes(l: &Lightning) -> impl Iterator<Item = &Bolt> {
        l.bolts.iter().filter(|b| b.kind == Kind::Strike)
    }

    #[test]
    fn a_beat_strikes_and_silence_fades_out() {
        let mut l = Driven::new(Lightning::new());
        let size = vec2(600.0, 90.0);
        // Too quiet for arcs or tendrils, and no beat.
        let quiet = vec![0.1; BANDS];
        for _ in 0..20 {
            l.feed(Some(&quiet), true, 0.02, size);
        }
        assert!(l.bolts.is_empty());
        // The bass jumps: bolts from the middle to an edge.
        let mut beat = vec![0.3; BANDS];
        beat[..BANDS / 6].fill(0.9);
        l.feed(Some(&beat), true, 0.02, size);
        assert!(strikes(&l).count() > 0);
        for b in strikes(&l) {
            let main = &b.paths[0].points;
            assert_eq!(main.len(), (1 << DEPTH) + 1);
            // From the ball's skin.
            let out = (main[0] - pos2(300.0, 45.0)).length();
            assert!((out - 90.0 * BALL * 0.9).abs() < 0.01, "{out}");
            let end = main[main.len() - 1];
            assert!(
                end.x == 0.0 || end.x == 600.0 || end.y == 0.0 || end.y == 90.0,
                "{end:?}"
            );
            assert!(b.paths.len() >= 2);
            assert_eq!(b.hit.map(|h| h.0), Some(end));
            // Each branch starts on the path it grows from.
            for p in &b.paths[1..] {
                assert!(b.paths.iter().any(|q| q.points.contains(&p.points[0])));
            }
        }
        // Loud enough for arcs to both ends, and tendrils for the treble,
        // once they are drawn anew.
        for _ in 0..4 {
            l.feed(Some(&beat), true, 0.02, size);
        }
        assert_eq!(l.bolts.iter().filter(|b| b.kind == Kind::Arc).count(), 2);
        assert!(l.bolts.iter().any(|b| b.kind == Kind::Tendril));
        // Paused: the same levels, nothing new heard, however many frames
        // (the pointer moving over the window): all stands.
        let ages: Vec<f32> = l.bolts.iter().map(|b| b.age).collect();
        let sparks = l.sparks.len();
        for _ in 0..100 {
            l.feed(Some(&beat), false, 0.02, size);
        }
        assert_eq!(l.bolts.iter().map(|b| b.age).collect::<Vec<_>>(), ages);
        assert_eq!(l.sparks.len(), sparks);
        // Nothing heard for a second and a half: all gone, sparks too.
        for _ in 0..75 {
            l.feed(None, false, 0.02, size);
        }
        assert!(!l.active());
    }

    #[test]
    fn an_accent_strikes_smaller_and_waits_its_gap() {
        let mut l = Lightning::new();
        let size = vec2(600.0, 90.0);
        // Under `LOUD`, which strikes now and then by itself.
        let levels = [0.5; BANDS];
        for _ in 0..100 {
            l.feed(Some(&levels), true, 0.02, size);
            assert_eq!(strikes(&l).count(), 0);
        }
        l.accent = 1.0;
        l.feed(Some(&levels), true, 0.02, size);
        // At `ACCENT_SHARE`: two bolts (a full beat strikes three).
        assert_eq!(strikes(&l).count(), 2);
        assert_eq!(l.beat.kick(), 0.0);
        // Another within `ACCENT_GAP_S` waits; the accent is taken once.
        l.accent = 1.0;
        l.feed(Some(&levels), true, 0.1, size);
        l.feed(Some(&levels), true, 0.2, size);
        assert_eq!(strikes(&l).filter(|b| b.age < 0.25).count(), 0);
        l.accent = 1.0;
        l.feed(Some(&levels), true, 0.02, size);
        assert!(strikes(&l).any(|b| b.age == 0.0));
    }
    #[test]
    fn the_bolts_strike_on_the_beats_of_the_bar() {
        let mut l = Lightning::new();
        let size = vec2(600.0, 90.0);
        // Loud enough to strike of its own, with no beat heard.
        let loud = vec![0.7; BANDS];
        let (mut early, mut late) = (0, 0);
        // A beat every 25 frames (120 a minute), the phase running between.
        for frame in 0..500usize {
            let struck = frame % 25 == 0;
            l.beat.rhythm = BeatInfo {
                bpm: 120.0,
                locked: true,
                phase: (frame % 25) as f32 / 25.0,
                count: (frame / 25) as u32,
                struck,
                hit: struck.then_some(0.9),
                ..BeatInfo::default()
            };
            l.feed(Some(&loud), true, 0.02, size);
            let new = strikes(&l).filter(|b| b.age == 0.0).count();
            if frame > 0 && !struck {
                assert_eq!(new, 0, "{frame}");
            }
            if struck {
                // Every fourth beat strikes with more bolts.
                let most = if frame % 100 == 0 { 3 } else { 2 };
                assert_eq!(new, most, "{frame}");
            }
            let tendrils = l.bolts.iter().filter(|b| b.kind == Kind::Tendril).count();
            if (1..8).contains(&(frame % 25)) {
                early += tendrils;
            } else if frame % 25 >= 18 {
                late += tendrils;
            }
        }
        assert!(late > early * 2, "{early} {late}");
    }

    #[test]
    fn a_strike_leaves_beads_and_the_ball_flares() {
        let mut l = Lightning::new();
        let size = vec2(760.0, 118.0);
        let levels = [0.5; BANDS];
        let (mut waves, mut spurs) = (0, 0);
        // Ten seconds, a beat every half.
        for frame in 0..500 {
            let struck = frame % 25 == 0;
            l.beat.pulse.struck = struck.then_some(0.9);
            l.feed(Some(&levels), true, 0.02, size);
            waves += l.waves.iter().filter(|a| **a == 0.0).count();
            spurs += l.bolts.iter().filter(|b| b.kind == Kind::Spur && b.age == 0.0).count();
            assert!(l.traces.len() <= MOST_TRACES);
            // The bolts keep in the display.
            for b in strikes(&l) {
                assert!(b.paths[0].points.iter().all(|p| (0.0..=size.y).contains(&p.y)));
            }
        }
        assert_eq!(l.ball.grown, 1.0);
        assert_eq!(l.ball.threads.len(), THREADS);
        assert!(l.ball.flare > 0.0 && !l.traces.is_empty());
        // One in three beats, `WAVE_GAP_S` apart.
        assert_eq!(waves, 7);
        assert!(spurs >= 30, "{spurs}");
        // Silence: the ball goes out.
        l.beat.pulse = Default::default();
        for _ in 0..75 {
            l.feed(None, false, 0.02, size);
        }
        assert_eq!(l.ball.grown, 0.0);
        assert!(!l.active());
    }

    #[test]
    fn a_loud_passage_without_attacks_strikes_now_and_then() {
        let mut l = Lightning::new();
        let size = vec2(600.0, 90.0);
        let loud = [0.7; BANDS];
        let mut struck = 0;
        // Three seconds: the first frame sets the means, then a strike
        // every `LOUD_S`.
        for _ in 0..150 {
            let before = l.since_strike;
            l.feed(Some(&loud), true, 0.02, size);
            if l.since_strike < before {
                struck += 1;
            }
        }
        assert_eq!(struck, 4, "{struck}");
        assert_eq!(l.beat.kick(), 0.0);
    }

    #[test]
    fn the_leader_grows_then_the_stroke_throws_sparks_and_flickers() {
        let mut l = Driven::new(Lightning::new());
        let size = vec2(600.0, 118.0);
        let quiet = vec![0.0; BANDS];
        for _ in 0..20 {
            l.feed(Some(&quiet), true, 0.02, size);
        }
        let mut beat = vec![0.0; BANDS];
        beat[..BANDS / 6].fill(1.0);
        l.feed(Some(&beat), true, 0.01, size);
        let b = strikes(&l).next().unwrap();
        // The leader: not yet struck, dimmer than the stroke, no sparks.
        assert!(b.after().is_none() && !b.struck);
        assert!(b.hot() < 0.5);
        assert!(l.sparks.is_empty());
        // The stroke: white-hot, the sparks thrown into the display.
        l.feed(Some(&quiet), true, LEADER_S, size);
        let b = strikes(&l).next().unwrap();
        assert!(b.struck);
        assert!(b.hot() > 0.7, "{}", b.hot());
        assert!(!l.sparks.is_empty());
        let (at, inward) = b.hit.unwrap();
        for s in &l.sparks {
            assert!((s.at - at).dot(inward) >= -1e-3);
        }
        // A strong beat's channel strokes again, brighter than just before.
        let mut l = Lightning::new();
        let b = Bolt {
            kind: Kind::Strike,
            paths: Vec::new(),
            step: 0.0,
            age: LEADER_S + 0.099,
            life: LEADER_S + 0.6,
            strength: 1.0,
            pulses: vec![(0.0, 1.0), (0.1, 0.8)],
            hit: None,
            struck: true,
        };
        let before = b.hot();
        l.bolts.push(b);
        l.feed(None, false, 0.002, size);
        assert!(l.bolts[0].hot() > before + 0.4);
        // The sparks fall.
        let mut l = Lightning::new();
        l.throw_sparks(pos2(300.0, 0.0), vec2(0.0, 1.0), 1.0, size, 1.0);
        let start: f32 = l.sparks.iter().map(|s| s.speed.y).sum();
        l.feed(None, false, 0.05, size);
        let later: f32 = l.sparks.iter().map(|s| s.speed.y).sum();
        assert!(later > start * (1.0 - DRAG * 0.05));
    }
}
