//! What the scenes of the seasons share (`spring`, `summer`,
//! `autumn`; `disco` takes some of it too): how they follow the music (`Season`: the bands'
//! levels, the notes, the gusts of wind the beats send across, the swing
//! with the tempo, a rare guest in the sky), what flies in the air
//! (`Loose`), the place they are painted in (`Place`) and the shapes: a
//! flower, a leaf, a bird.

use std::f32::consts::{PI, TAU};

use egui::{Color32, Mesh, Pos2, Rect, Vec2, pos2, vec2};

use super::draw::{Rng, level_at, quad, ribbon, smoothed};
use super::noise::noise;
use super::scene::{Beat, Sound};
use crate::audio::analysis::{Needs, OnsetLayout};

/// The bands of the levels fed, and the groups of them whose notes are told.
pub const BANDS: usize = 36;
pub const GROUPS: usize = 12;
/// A level under `FROM` shows nothing; over it, raised to `POWER`.
const FROM: f32 = 0.25;
const POWER: f32 = 1.4;
/// The scene wakes in `ON_S` as the music starts, falls asleep in `OFF_S`.
const ON_S: f32 = 0.3;
const OFF_S: f32 = 0.7;
/// A note's light fades in `NOTE_S`.
const NOTE_S: f32 = 0.5;
/// A beat's gust: widths a second, how wide it is, how far it bends what
/// stands in it.
const GUST_SPEED: f32 = 1.15;
const GUST_WIDE: f32 = 0.13;
const GUST_BEND: f32 = 0.13;
/// How far the beats of the bar swing all of it, the breeze without a
/// tempo, and how quickly it follows.
const SWING: f32 = 0.055;
const BREEZE: f32 = 0.02;
const FOLLOW_S: f32 = 0.1;
/// The guest comes on a beat stronger than `GUEST_FROM`, one in
/// `GUEST_ONE_IN` of them, `GUEST_GAP_S` after the last one at least.
const GUEST_FROM: f32 = 0.5;
const GUEST_ONE_IN: f32 = 6.0;
const GUEST_GAP_S: f32 = 24.0;

pub const fn rgb(c: u32) -> Color32 {
    Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

/// The scale of what is drawn: 1 on a full bar's display.
pub fn scale_of(size: Vec2) -> f32 {
    (size.y / 89.0).min(size.x / 180.0).clamp(0.2, 2.2)
}

/// What a scene of a season wants of the analysis.
pub fn needs() -> Needs {
    Needs {
        onsets: Some(OnsetLayout { bands: BANDS, groups: GROUPS }),
        notes: false,
    }
}

/// How a season follows the music.
pub struct Season {
    pub levels: Vec<f32>,
    /// The scene's clock, faster as the music is louder.
    pub time: f32,
    /// How far it is awake, 0 to 1.
    pub lit: f32,
    /// The beat heard and the tempo, set before each feed.
    pub beat: Beat,
    /// The notes started since the last feed, by group, set before each.
    pub starts: Vec<f32>,
    /// The notes' light, by group.
    pub notes: Vec<f32>,
    /// The gusts: how far across they are (shares of the width) and how
    /// strong.
    gusts: Vec<(f32, f32)>,
    /// How far everything leans, to the right over 0.
    lean: f32,
    /// The guest's age, and whether it goes to the right; how long it stays.
    pub guest: Option<(f32, bool)>,
    guest_s: f32,
    since_guest: f32,
    pub rng: Rng,
}

/// A guest at all times, for a look at the frames with it
/// (`METALAMP_GUEST`, tests only).
fn always_guest() -> bool {
    cfg!(test) && std::env::var_os("METALAMP_GUEST").is_some()
}

/// What a feed brought.
pub struct Step {
    pub dt: f32,
    pub sounding: bool,
    /// The beat's strength, one struck.
    pub struck: Option<f32>,
    /// The groups whose notes started, and how strong.
    pub started: Vec<(usize, f32)>,
}

impl Season {
    /// A season whose guest stays `guest_s` seconds.
    pub fn new(guest_s: f32) -> Season {
        Season {
            levels: vec![0.0; BANDS],
            time: 0.0,
            lit: 0.0,
            beat: Beat::new(),
            starts: Vec::new(),
            notes: vec![0.0; GROUPS],
            gusts: Vec::new(),
            lean: 0.0,
            guest: None,
            guest_s,
            since_guest: 0.0,
            rng: Rng::default(),
        }
    }

    /// Takes the sound heard at this frame.
    pub fn hear(&mut self, sound: &Sound, speeds: (f32, f32)) -> Option<Step> {
        self.beat.hear(sound);
        self.starts = sound.starts(GROUPS);
        let levels = sound.levels(BANDS).map(|l| smoothed(&l));
        self.feed(levels.as_deref(), sound.clock.moved(), sound.clock.dt_heard, speeds)
    }

    /// Moves on by `dt` seconds with the levels heard now (`None`:
    /// nothing), which rise and fall in about `speeds` seconds. `None`:
    /// paused (`moved` false), it all stands.
    pub fn feed(&mut self, levels: Option<&[f32]>, moved: bool, dt: f32, speeds: (f32, f32)) -> Option<Step> {
        let sounding = levels.is_some();
        if sounding && !moved {
            return None;
        }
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
            let speed = if wanted > *shown { speeds.0 } else { speeds.1 };
            *shown += (wanted - *shown) * (1.0 - (-dt / speed).exp());
            if *shown < 0.002 {
                *shown = 0.0;
            }
        }
        self.time += dt * self.lit * (0.8 + 0.6 * self.overall());

        let starts = std::mem::take(&mut self.starts);
        let mut started = Vec::new();
        for (g, light) in self.notes.iter_mut().enumerate() {
            *light = (*light - dt / NOTE_S).max(0.0);
            let strength = starts.get(g).copied().unwrap_or(0.0).min(1.0);
            if sounding && strength > 0.0 {
                *light = light.max(strength);
                started.push((g, strength));
            }
        }
        for gust in &mut self.gusts {
            gust.0 += GUST_SPEED * dt;
        }
        self.gusts.retain(|g| g.0 < 1.0 + 2.5 * GUST_WIDE);
        if let Some(strength) = struck {
            self.gusts.push((-GUST_WIDE, strength.min(1.0)));
        }
        self.swing(dt);
        self.visit(struck, dt);
        Some(Step { dt, sounding, struck, started })
    }

    pub fn overall(&self) -> f32 {
        self.levels.iter().sum::<f32>() / BANDS as f32
    }

    /// Everything leans from side to side, furthest on the beats of the
    /// bar; the tempo unsure, the breeze alone moves it.
    fn swing(&mut self, dt: f32) {
        let wanted = if self.beat.locked() {
            let r = &self.beat.rhythm;
            let half_turns = (r.count % 2) as f32 + r.phase.clamp(0.0, 1.0);
            SWING * (0.35 + 0.65 * self.overall()) * (PI * half_turns).cos()
        } else {
            BREEZE * (self.time * 0.9).sin()
        };
        self.lean += (wanted * self.lit - self.lean) * (1.0 - (-dt / FOLLOW_S).exp());
    }

    /// The guest goes on, or a beat brings one.
    fn visit(&mut self, struck: Option<f32>, dt: f32) {
        self.since_guest += dt;
        if let Some((age, _)) = &mut self.guest {
            *age += dt;
            if *age > self.guest_s {
                self.guest = None;
                self.since_guest = 0.0;
            }
        }
        if struck.is_some_and(|s| s > GUEST_FROM)
            && self.guest.is_none()
            && self.since_guest > GUEST_GAP_S
            && self.rng.unit() * GUEST_ONE_IN < 1.0
        {
            self.guest = Some((0.0, self.rng.unit() < 0.5));
        }
        if self.guest.is_none() && always_guest() {
            self.guest = Some((0.0, true));
        }
    }

    /// How far the guest has come across, 0 to 1, and its way (1: to the
    /// right).
    pub fn guest_way(&self) -> Option<(f32, f32)> {
        self.guest
            .map(|(age, right)| (age / self.guest_s, if right { 1.0 } else { -1.0 }))
    }

    /// The level shown at `u` across.
    pub fn level(&self, u: f32) -> f32 {
        level_at(&self.levels, u)
    }

    /// The light of the notes at `u` across.
    pub fn note(&self, u: f32) -> f32 {
        let group = ((u.clamp(0.0, 1.0) * GROUPS as f32) as usize).min(GROUPS - 1);
        self.notes[group] * self.lit
    }

    /// The gusts at `u` across, 0 to 1.
    pub fn gust(&self, u: f32) -> f32 {
        self.gusts
            .iter()
            .map(|&(at, strength)| {
                let d = (u - at) / GUST_WIDE;
                strength * (-d * d).exp()
            })
            .sum::<f32>()
            .min(1.0)
    }

    /// How far what stands at `u` is bent, a share of its height: the swing,
    /// the gusts, and a little of its own.
    pub fn bend(&self, u: f32) -> f32 {
        let own = 0.018 * (self.time * 1.7 + 23.0 * u).sin() * self.lit;
        self.lean + GUST_BEND * self.gust(u) + own
    }

    /// The wind at `u`, in points a second at the scale 1.
    pub fn wind(&self, u: f32) -> f32 {
        14.0 * (noise(self.time * 0.2, 5) - 0.2) + 95.0 * self.gust(u)
    }

    /// Something of it still moves.
    pub fn active(&self) -> bool {
        self.lit > 0.0
            || self.levels.iter().any(|&l| l > 0.0)
            || !self.gusts.is_empty()
            || self.guest.is_some()
    }
}

/// A petal, a leaf, a seed in the air, in points.
#[derive(Clone, Copy, Debug)]
pub struct Loose {
    pub at: Pos2,
    pub way: Vec2,
    pub age: f32,
    pub turn: f32,
    pub spin: f32,
    /// Where across it came from (its colour), and how large it is.
    pub place: f32,
    pub size: f32,
}

impl Loose {
    /// One let go at `at`, tumbling.
    pub fn off(at: Pos2, place: f32, size: f32, rng: &mut Rng) -> Loose {
        Loose {
            at,
            way: Vec2::ZERO,
            age: 0.0,
            turn: rng.unit() * TAU,
            spin: rng.between(-4.0, 4.0),
            place,
            size,
        }
    }

    /// Flutters on by `dt` in the `wind`, falling by `fall` points a second,
    /// both at the scale `s` of 1.
    pub fn blow(&mut self, dt: f32, s: f32, wind: f32, fall: f32) {
        self.age += dt;
        self.turn += self.spin * dt;
        let (a, b) = (self.age * 2.3 + 40.0 * self.place, self.age * 3.1 + 70.0 * self.place);
        let wanted = vec2(wind + 9.0 * a.sin(), fall * (0.75 + 0.5 * b.cos())) * s;
        self.way += (wanted - self.way) * (1.0 - (-dt / 0.3).exp());
        self.at += self.way * dt;
    }

    /// How wide its flat side is seen as it tumbles, 0.2 to 1.
    pub fn seen(&self) -> f32 {
        0.2 + 0.8 * (self.turn * 1.3 + 20.0 * self.place).sin().abs()
    }
}

/// Where a scene is painted, in points of a display with its corner at 0.
#[derive(Clone, Copy)]
pub struct Place {
    pub rect: Rect,
    pub size: Vec2,
    pub s: f32,
}

impl Place {
    pub fn of(rect: Rect) -> Place {
        Place { rect, size: rect.size(), s: scale_of(rect.size()) }
    }

    pub fn to(&self, p: Pos2) -> Pos2 {
        self.rect.min + p.to_vec2()
    }

    /// The sky: colours at heights (shares) from the top down.
    pub fn sky(&self, mesh: &mut Mesh, rows: &[(f32, Color32)]) {
        let (w, h) = (self.size.x, self.size.y);
        let at = |x: f32, v: f32| self.to(pos2(x, v * h));
        for pair in rows.windows(2) {
            let ((a, top), (b, low)) = (pair[0], pair[1]);
            quad(mesh, [at(0.0, a), at(w, a), at(w, b), at(0.0, b)], [top, top, low, low]);
        }
    }

    /// Land from its edge (`top`, at x) down to `bottom`; `colours` of the
    /// crest and the foot at `u` across.
    pub fn land(
        &self,
        mesh: &mut Mesh,
        top: impl Fn(f32) -> f32,
        bottom: f32,
        colours: impl Fn(f32) -> (Color32, Color32),
    ) {
        let columns = (self.size.x / 4.0).ceil().clamp(4.0, 500.0) as u32;
        let base = mesh.vertices.len() as u32;
        for i in 0..=columns {
            let u = i as f32 / columns as f32;
            let x = u * self.size.x;
            let y = top(x);
            let (crest, foot) = colours(u);
            mesh.colored_vertex(self.to(pos2(x, y - 0.7)), Color32::TRANSPARENT);
            mesh.colored_vertex(self.to(pos2(x, y)), crest);
            mesh.colored_vertex(self.to(pos2(x, y + 0.35 * (bottom - y))), crest.lerp_to_gamma(foot, 0.6));
            mesh.colored_vertex(self.to(pos2(x, bottom)), foot);
            if i > 0 {
                strip(mesh, base + 4 * i, 4);
            }
        }
    }
}

/// A small solid disc, its edge soft: a `blob` of fewer sides, for the many.
pub fn disc(mesh: &mut Mesh, at: Pos2, r: f32, c: Color32) {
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
pub fn strip(mesh: &mut Mesh, at: u32, rows: u32) {
    for j in 0..rows - 1 {
        let (a, b) = (at - rows + j, at + j);
        mesh.add_triangle(a, b, a + 1);
        mesh.add_triangle(a + 1, b, b + 1);
    }
}

/// The outline `points` about `at` as a fan: `heart` in the middle, each
/// point its own colour, the edge soft.
fn fan(mesh: &mut Mesh, at: Pos2, heart: Color32, points: &[(Vec2, Color32)]) {
    let base = mesh.vertices.len() as u32;
    let n = points.len() as u32;
    mesh.colored_vertex(at, heart);
    for &(out, c) in points {
        mesh.colored_vertex(at + out, c);
        let long = out.length().max(0.01);
        mesh.colored_vertex(at + out * ((long + 0.6) / long), Color32::TRANSPARENT);
    }
    for i in 0..n {
        let (a, b) = (base + 1 + 2 * i, base + 1 + 2 * ((i + 1) % n));
        mesh.add_triangle(base, a, b);
        mesh.add_triangle(a, a + 1, b + 1);
        mesh.add_triangle(a, b + 1, b);
    }
}

/// A flower's kind: how many petals, how much of its room each fills, how
/// deep the notch in its end.
#[derive(Clone, Copy)]
pub struct Bloom {
    pub petals: u32,
    pub full: f32,
    pub notch: f32,
}

/// A flower of `r`, turned by `angle`, seen `squash` as tall as wide:
/// `heart` in the middle, `edge` at the petals' ends.
pub fn flower(mesh: &mut Mesh, at: Pos2, r: f32, angle: f32, squash: f32, bloom: Bloom, [heart, edge]: [Color32; 2]) {
    const PETAL: [(f32, f32); 5] = [(-0.92, 0.6), (-0.6, 0.93), (0.0, 1.0), (0.6, 0.93), (0.92, 0.6)];
    let sector = TAU / bloom.petals as f32;
    let mut points = Vec::with_capacity(6 * bloom.petals as usize);
    let out = |a: f32, long: f32| {
        let v = Vec2::angled(a) * (long * r);
        vec2(v.x, v.y * squash)
    };
    for i in 0..bloom.petals {
        let middle = angle + sector * i as f32;
        points.push((out(middle - 0.5 * sector, 0.26), heart));
        for (k, (x, long)) in PETAL.into_iter().enumerate() {
            let long = if k == 2 { 1.0 - bloom.notch } else { long };
            // Lit from above.
            let v = out(middle + 0.5 * sector * bloom.full * x, long);
            let shade = 0.16 * (v.y / r.max(0.01) + 0.4).max(0.0);
            points.push((v, edge.lerp_to_gamma(heart, if k == 0 || k == 4 { 0.35 } else { shade })));
        }
    }
    fan(mesh, at, heart, &points);
}

/// A leaf or a petal along `angle`, `long` and `wide` its halves: one side
/// of its rib in the light, the other in the shade.
pub fn leaf(mesh: &mut Mesh, at: Pos2, long: f32, wide: f32, angle: f32, light: Color32, dark: Color32) {
    let (along, across) = (Vec2::angled(angle), Vec2::angled(angle).rot90());
    let p = |x: f32, y: f32| along * (x * long) + across * (y * wide);
    let middle = light.lerp_to_gamma(dark, 0.5);
    fan(
        mesh,
        at,
        middle,
        &[
            (p(-1.0, 0.0), middle),
            (p(-0.45, -0.85), light),
            (p(0.15, -0.95), light),
            (p(1.0, 0.0), middle),
            (p(0.15, 0.95), dark),
            (p(-0.45, 0.85), dark),
        ],
    );
}

/// A maple's leaf of `r`, its stalk against `angle`, seen `squash` as wide
/// as it is.
pub fn maple(mesh: &mut Mesh, at: Pos2, r: f32, angle: f32, squash: f32, light: Color32, dark: Color32) {
    // Half of its outline, from the tip to the stalk: the angle, how far.
    const HALF: [(f32, f32); 9] = [
        (0.0, 1.0),
        (0.2, 0.62),
        (0.42, 0.7),
        (0.56, 0.42),
        (0.95, 0.94),
        (1.2, 0.5),
        (1.5, 0.56),
        (1.75, 0.3),
        (2.1, 0.62),
    ];
    let (along, across) = (Vec2::angled(angle), Vec2::angled(angle).rot90());
    let p = |a: f32, long: f32| along * (a.cos() * long * r) + across * (a.sin() * long * r * squash);
    let mut points: Vec<_> = HALF.iter().map(|&(a, l)| (p(a, l), light)).collect();
    points.push((p(PI, 0.24), dark));
    points.extend(HALF.iter().skip(1).rev().map(|&(a, l)| (p(-a, l), dark)));
    let stalk = at + p(PI, 0.95);
    ribbon(mesh, &[at, stalk], |_| 0.05 * r, |_, _| dark, false);
    fan(mesh, at, light.lerp_to_gamma(dark, 0.45), &points);
}

/// A bird seen from the side, going by `way` (1: to the right), its wings
/// at `beat` (radians), about `s` points thick; `neck`: a long one, as a
/// crane's.
pub fn bird(mesh: &mut Mesh, at: Pos2, s: f32, way: f32, beat: f32, neck: bool, c: Color32) {
    let put = |dx: f32, up: f32| at + vec2(way * dx, -up) * s;
    let flap = beat.sin();
    let line = |mesh: &mut Mesh, points: &[Pos2], half: [f32; 3]| {
        ribbon(mesh, points, |i| half[i.min(2)] * s, |_, _| c, false);
    };
    if neck {
        line(mesh, &[put(-4.6, 0.1), put(0.0, 0.0), put(4.8, 0.5)], [0.08, 0.75, 0.1]);
    } else {
        line(mesh, &[put(-1.6, 0.1), put(0.4, 0.1), put(2.2, 0.3)], [0.15, 0.7, 0.15]);
        // The swallow's fork.
        line(mesh, &[put(-1.2, 0.1), put(-3.0, 0.5), put(-4.2, 1.0)], [0.3, 0.14, 0.05]);
        line(mesh, &[put(-1.2, 0.1), put(-3.0, -0.1), put(-4.3, -0.3)], [0.3, 0.14, 0.05]);
    }
    for (side, back) in [(1.0, -0.6), (0.72, 0.5)] {
        let up = 3.4 * flap * side + 0.5;
        line(mesh, &[put(0.4, 0.3), put(-0.2 + back, 0.6 * up + 0.8), put(-2.4 + back, 1.35 * up)], [0.62, 0.5, 0.05]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::analysis::BeatInfo;

    const SPEEDS: (f32, f32) = (0.05, 0.35);

    fn fed(level: f32, frames: usize) -> Season {
        let mut n = Season::new(8.0);
        for _ in 0..frames {
            n.feed(Some(&[level; BANDS]), true, 0.02, SPEEDS);
        }
        n
    }

    #[test]
    fn wakes_stands_on_pause_and_falls_asleep() {
        let mut n = fed(1.0, 60);
        assert!(n.lit > 0.95 && n.levels[0] > 0.95);
        let time = n.time;
        assert!(n.feed(Some(&[1.0; BANDS]), false, 0.02, SPEEDS).is_none());
        assert_eq!(time, n.time);
        for _ in 0..300 {
            n.feed(None, true, 0.02, SPEEDS);
        }
        assert!(!n.active());
        let time = n.time;
        n.feed(None, true, 0.02, SPEEDS);
        assert_eq!(time, n.time);
    }

    #[test]
    fn the_same_at_any_frame_rate() {
        let (mut slow, mut fast) = (Season::new(8.0), Season::new(8.0));
        for _ in 0..10 {
            slow.feed(Some(&[0.8; BANDS]), true, 0.04, SPEEDS);
        }
        for _ in 0..40 {
            fast.feed(Some(&[0.8; BANDS]), true, 0.01, SPEEDS);
        }
        assert!((slow.levels[0] - fast.levels[0]).abs() < 1e-4);
        assert!((slow.lit - fast.lit).abs() < 1e-4);
    }

    #[test]
    fn a_beat_sends_a_gust_from_the_left_to_the_right() {
        let mut n = fed(0.5, 10);
        n.beat.pulse.struck = Some(0.9);
        assert_eq!(n.feed(Some(&[0.5; BANDS]), true, 0.02, SPEEDS).unwrap().struck, Some(0.9));
        n.beat.pulse.struck = None;
        let still = n.gust(0.8);
        for _ in 0..20 {
            n.feed(Some(&[0.5; BANDS]), true, 0.02, SPEEDS);
        }
        assert!(n.gust(0.33) > 0.7 && still < 0.01 && n.gust(0.9) < 0.05);
        assert!(n.bend(0.33) > n.bend(0.9) + 0.05 && n.wind(0.33) > n.wind(0.9));
        for _ in 0..80 {
            n.feed(Some(&[0.5; BANDS]), true, 0.02, SPEEDS);
        }
        assert_eq!(n.gust(0.5), 0.0);
    }

    #[test]
    fn a_note_lights_its_group_and_fades() {
        let mut n = fed(0.5, 40);
        n.starts = (0..GROUPS).map(|g| if g == 4 { 0.8 } else { 0.0 }).collect();
        assert_eq!(n.feed(Some(&[0.5; BANDS]), true, 0.02, SPEEDS).unwrap().started, [(4, 0.8)]);
        assert!(n.note(4.5 / 12.0) > 0.7 && n.note(5.5 / 12.0) == 0.0);
        for _ in 0..30 {
            n.feed(Some(&[0.5; BANDS]), true, 0.02, SPEEDS);
        }
        assert_eq!(n.notes[4], 0.0);
    }

    #[test]
    fn it_swings_from_side_to_side_with_the_beats() {
        let mut n = Season::new(8.0);
        let mut leans = Vec::new();
        for frame in 0..400usize {
            n.beat.rhythm = BeatInfo {
                bpm: 120.0,
                locked: true,
                phase: (frame % 25) as f32 / 25.0,
                count: (frame / 25) as u32,
                ..BeatInfo::default()
            };
            n.feed(Some(&[0.8; BANDS]), true, 0.02, SPEEDS);
            if frame >= 200 && frame % 25 == 4 {
                leans.push(n.lean);
            }
        }
        assert!(leans.windows(2).all(|w| w[0] * w[1] < 0.0), "{leans:?}");
    }

    #[test]
    fn a_guest_comes_now_and_then_on_a_strong_beat() {
        let mut n = Season::new(8.0);
        let (mut came, mut gone) = (0, 0.0);
        for frame in 0..60_000 {
            let struck = (frame % 25 == 0).then_some(0.9);
            let there = n.guest.is_some();
            n.visit(struck, 0.02);
            let now = frame as f32 * 0.02;
            if there && n.guest.is_none() {
                gone = now;
            }
            if !there && n.guest.is_some() {
                assert!(struck.is_some() && now - gone >= GUEST_GAP_S - 0.1, "{now} {gone}");
                came += 1;
            }
        }
        assert!((20..=38).contains(&came), "{came}");
    }

    #[test]
    fn what_is_loose_falls_and_goes_with_the_wind() {
        let mut p = Loose::off(pos2(50.0, 10.0), 0.3, 2.0, &mut Rng::default());
        for _ in 0..100 {
            p.blow(0.02, 1.0, 40.0, 20.0);
        }
        assert!(p.at.x > 90.0 && p.at.y > 25.0, "{p:?}");
        assert!((0.2..=1.0).contains(&p.seen()));
    }
}
