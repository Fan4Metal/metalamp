//! Star gate: the passage at the end of "2001: A Space Odyssey" (the
//! user's idea), its corridor of light filmed through a slit. The slit is
//! in the middle; what is heard at each moment is a line of light on it
//! (the bands along the slit, the bass at its middle), and the lines fly
//! apart from it over two walls in perspective, faster and longer the
//! nearer they are: the sound's last seconds seen as a corridor. A beat
//! sends a bright front out and turns the colours after it. The acts
//! (`ACTS`): walls to the left and right, planes above and below, a flight
//! over mountains the sound raises on the horizon, in false colours, and an
//! eye, its iris the sound flying out of the pupil, that blinks and
//! changes its colours. Between them the black monolith (1 : 4 : 9) comes
//! up out of the middle and swallows the view, and the next act opens on a
//! beat. Worked out a pixel at a time into a texture. Paused, all stands;
//! stopped, the last light flies out and fades.

use std::collections::VecDeque;
use std::f32::consts::{PI, TAU};

use egui::{Color32, ColorImage, Painter, Rect, TextureHandle, TextureOptions, Vec2, pos2, vec2};
use rayon::prelude::*;

use super::draw::{level_at, smoothstep};
use super::noise::fbm;
use super::scene::{Beat, Scene, Sound};
use crate::palette::{self, VisualPalette};
use crate::settings::Visual;

/// The bands of the levels fed, along the slit from its middle out.
pub const BANDS: usize = 24;
/// The lines of light a second, and how long one flies from the slit to
/// the display's edge.
const RATE: f32 = 100.0;
const FLIGHT_S: f32 = 1.7;
/// The longest dash of light, in lines: as many are kept past the edge, so
/// a dash is lit to its end by what was heard at its start.
const LONGEST: f32 = 40.0;
/// The lines kept: the land's flight is the longest.
const LINES: usize = (RATE * LAND_S + LONGEST) as usize + 8;
/// The land: what is heard rises on the horizon and comes to the viewer
/// in `LAND_S`, from depth 1 to `LAND_NEAR`; the horizon is this far down
/// from the middle, the eye this high over the sea.
const LAND_S: f32 = 5.0;
const LAND_NEAR: f32 = 0.05;
const HORIZON: f32 = -0.12;
const EYE_HEIGHT: f32 = 0.056;
/// The steps a column of the land is looked through in, near to far, and
/// the depth they begin at (a little of the land passed is kept).
const LAND_STEPS: usize = 230;
const LAND_FROM: f32 = 0.022;
/// The perspective: how near the slit's depth is halved (a share of the
/// way to the edge), for the walls and the planes, and how much what is
/// on them spreads on its way.
const DEEP: [f32; 2] = [0.2, 0.3];
const FAN: [f32; 2] = [0.9, 2.2];
/// A row of the walls is this high at the slit, in points, a plane's this
/// wide.
const ROW: f32 = 4.0;
const COLUMN: f32 = 9.0;
/// A band's level counts from `FROM`, raised to `POWER`.
const FROM: f32 = 0.15;
const POWER: f32 = 1.1;
/// The colours across what is seen at once (a share of the palette), how
/// far a beat turns them, and how fast they turn by themselves.
const SPREAD: f32 = 0.3;
const TURN: f32 = 0.16;
const TURNING: f32 = 0.025;
/// A beat's front fades over this many lines behind it.
const FRONT: f32 = 7.0;
/// After `ACT_LEAST` seconds of sound a beat calls the monolith, after
/// `ACT_MOST` it comes anyway; it takes about `APPROACH_S`, to a beat
/// while the tempo is sure. The next act opens over `OPEN_S`.
const ACT_LEAST: f32 = 16.0;
const ACT_MOST: f32 = 26.0;
const APPROACH_S: f32 = 2.8;
const OPEN_S: f32 = 0.7;
/// The monolith's half height as it appears, in half heights of the
/// display; its width is 4/9 of it.
const FAR_OFF: f32 = 0.05;
const SLAB: f32 = 4.0 / 9.0;
/// The eye: its half length, its lids' and its iris's half height, in half
/// heights of the display; a blink's length and the beats between two.
const EYE: Vec2 = vec2(2.9, 0.95);
const IRIS: f32 = 0.88;
const FIBRES: f32 = 120.0;
const BLINK_S: f32 = 0.26;
const BLINK_BEATS: u32 = 8;
/// The scene comes in over `APPEAR_S` and fades over `FADE_S`.
const APPEAR_S: f32 = 0.4;
const FADE_S: f32 = 1.4;
/// The most of a frame taken (after a stall the scene does not jump).
const MOST_DT: f32 = 0.1;
/// The most pixels worked out; a larger display is stretched.
const PIXELS: f32 = 150_000.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum View {
    /// Walls to the left and right of an upright slit.
    Walls,
    /// Planes above and below a level one.
    Planes,
    /// A flight over mountains in false colours.
    Land,
    Eye,
}

/// What the light on the walls is cut into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cut {
    /// Dashes of all lengths, a row each.
    Dashes,
    /// A net of lozenges.
    Lozenges,
}

const ACTS: [(View, Cut); 6] = [
    (View::Walls, Cut::Dashes),
    (View::Planes, Cut::Dashes),
    (View::Land, Cut::Dashes),
    (View::Eye, Cut::Dashes),
    (View::Walls, Cut::Lozenges),
    (View::Planes, Cut::Lozenges),
];

/// A line of light: what was heard as it left the slit.
#[derive(Clone, Copy, Debug)]
struct Line {
    levels: [f32; BANDS],
    /// Where the colours were (runs on; `along` folds it).
    hue: f32,
    /// A beat's front, 0–1.
    front: f32,
}

/// The light of a pixel.
#[derive(Clone, Copy, Debug, Default)]
struct Light {
    /// The level its colour is taken at, and its place across.
    level: f32,
    place: f32,
    /// How bright, and how much of it is white-hot.
    bright: f32,
    hot: f32,
    /// How much of what is under it is black first (the pupil).
    black: f32,
}

pub struct StarGate {
    /// The beat heard and the tempo (`scene::Beat`), set before each feed.
    pub beat: Beat,
    /// The lines in flight, the newest last, and how many have left the
    /// slit (the fraction: the share of the next).
    lines: VecDeque<Line>,
    flown: f64,
    levels: [f32; BANDS],
    hue: f32,
    front: f32,
    act: usize,
    /// Since the act opened.
    acted: f32,
    /// The monolith's approach: the seconds gone and the whole.
    slab: Option<(f32, f32)>,
    /// Since the last blink began, and the beats since.
    blink: f32,
    beats: u32,
    presence: f32,
    changed: bool,
    drawn: Option<(VisualPalette, Color32, [usize; 2])>,
    texture: Option<TextureHandle>,
}

impl Default for StarGate {
    fn default() -> Self {
        Self::new()
    }
}

impl StarGate {
    pub fn new() -> StarGate {
        StarGate {
            beat: Beat::new(),
            lines: VecDeque::with_capacity(LINES + 1),
            flown: 0.0,
            levels: [0.0; BANDS],
            hue: 0.0,
            front: 0.0,
            act: 0,
            acted: 0.0,
            slab: None,
            blink: BLINK_S,
            beats: 0,
            presence: 0.0,
            changed: true,
            drawn: None,
            texture: None,
        }
    }

    /// Moves on by `dt` seconds with the levels heard now (`None`:
    /// nothing, the light flies out and fades; `moved` false: paused, all
    /// stands).
    pub fn feed(&mut self, levels: Option<&[f32]>, moved: bool, dt: f32) {
        if levels.is_some() && !moved {
            return;
        }
        let dt = dt.min(MOST_DT);
        if levels.is_some() {
            self.presence = (self.presence + dt / APPEAR_S).min(1.0);
        } else if self.presence > 0.0 {
            self.presence = (self.presence - dt / FADE_S).max(0.0);
            if self.presence <= 0.0 {
                let texture = self.texture.take();
                *self = StarGate { texture, ..StarGate::new() };
                return;
            }
        } else {
            return;
        }
        self.changed = true;
        self.beat.follow(levels.is_some(), dt);
        let struck = self.beat.struck();
        self.hue += TURNING * dt;
        self.blink += dt;
        if let Some(strength) = struck {
            self.hue += TURN * (0.5 + 0.5 * strength);
            self.front = self.front.max(strength);
            self.beats += 1;
            if self.beats >= BLINK_BEATS {
                self.beats = 0;
                self.blink = 0.0;
            }
        }
        self.emit(levels, dt);
        if levels.is_some() {
            self.go_on(struck.is_some(), dt);
        }
    }

    /// The lines that leave the slit in `dt`, from the levels before to
    /// those heard now.
    fn emit(&mut self, levels: Option<&[f32]>, dt: f32) {
        let before = self.levels;
        let now: [f32; BANDS] = std::array::from_fn(|k| {
            levels.map_or(0.0, |l| shaped(level_at(l, k as f32 / (BANDS - 1) as f32)))
        });
        let from = self.flown.floor();
        self.flown += f64::from(dt * RATE);
        let count = (self.flown.floor() - from) as usize;
        for i in 1..=count {
            let t = i as f32 / count as f32;
            self.lines.push_back(Line {
                levels: std::array::from_fn(|k| before[k] + (now[k] - before[k]) * t),
                hue: self.hue,
                front: self.front,
            });
            self.front = (self.front - 1.0 / FRONT).max(0.0);
        }
        // Nothing left the slit: the levels wait for the next line.
        if count > 0 {
            self.levels = now;
        }
        while self.lines.len() > LINES {
            self.lines.pop_front();
        }
    }

    /// The acts and the monolith between them.
    fn go_on(&mut self, struck: bool, dt: f32) {
        self.acted += dt;
        match &mut self.slab {
            Some((gone, whole)) => {
                *gone += dt;
                // With a beat about due, on it.
                let due = *gone >= *whole || (struck && *gone >= *whole - 0.08);
                if due {
                    self.slab = None;
                    self.act = (self.act + 1) % ACTS.len();
                    self.acted = 0.0;
                    self.front = 1.0;
                }
            }
            None if self.acted >= ACT_MOST || (struck && self.acted >= ACT_LEAST) => {
                let r = &self.beat.rhythm;
                let whole = if self.beat.locked() && struck {
                    let period = 60.0 / r.bpm;
                    period * (APPROACH_S / period).round().max(1.0)
                } else {
                    APPROACH_S
                };
                self.slab = Some((0.0, whole));
            }
            None => {}
        }
    }

    /// Something still shows: keep repainting.
    pub fn active(&self) -> bool {
        self.presence > 0.0
    }

    /// Plays act `act`, `acted` seconds after it opened (`slab`: with the
    /// monolith that share of its way up), to look at.
    #[cfg(test)]
    pub fn play(&mut self, act: usize, slab: Option<f32>) {
        self.act = act;
        self.acted = OPEN_S;
        self.slab = slab.map(|s| (s * APPROACH_S, APPROACH_S));
    }

    pub fn paint(&mut self, painter: &Painter, rect: Rect) {
        if self.presence <= 0.0 || rect.width() < 8.0 || rect.height() < 8.0 {
            return;
        }
        let colours = palette::visual_for(Visual::StarGate);
        let ground = palette::list_bg();
        let size = pixels_for(rect.size() * painter.ctx().pixels_per_point());
        if self.changed || self.drawn != Some((colours, ground, size)) {
            let image = self.picture(size, rect.height(), colours, ground);
            match &mut self.texture {
                Some(t) => t.set(image, TextureOptions::LINEAR),
                None => {
                    self.texture = Some(painter.ctx().load_texture(
                        "star_gate",
                        image,
                        TextureOptions::LINEAR,
                    ));
                }
            }
            self.changed = false;
            self.drawn = Some((colours, ground, size));
        }
        if let Some(t) = &self.texture {
            let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            painter.image(t.id(), rect, uv, Color32::WHITE);
        }
    }

    /// The picture of `size` pixels for a display `points` high, the rows
    /// shared among the cores.
    fn picture(
        &self,
        size: [usize; 2],
        points: f32,
        colours: VisualPalette,
        ground: Color32,
    ) -> ColorImage {
        let [w, h] = size;
        let aspect = w as f32 / h as f32;
        let inks = Inks::new(colours, ground);
        let frame = Frame::of(self, aspect, points, h as f32);
        let land = match frame.view {
            View::Land => frame.land(size),
            _ => Vec::new(),
        };
        let mut image = ColorImage::filled(size, ground);
        image.pixels.par_chunks_mut(w).enumerate().for_each(|(j, row)| {
            let y = (j as f32 + 0.5) / h as f32 * 2.0 - 1.0;
            for (i, pixel) in row.iter_mut().enumerate() {
                let x = ((i as f32 + 0.5) / w as f32 * 2.0 - 1.0) * aspect;
                // The land is laid down by columns.
                let ground = land.get(i * h + j).copied().flatten();
                *pixel = frame.pixel(vec2(x, y), ground, &inks);
            }
        });
        image
    }
}

/// The land seen at a pixel.
#[derive(Clone, Copy, Debug)]
struct Ground {
    depth: f32,
    /// Its height over the sea (0: the sea), and how it rises to the right.
    height: f32,
    slope: f32,
    /// Right under a crest with something far behind it, 0-1.
    crest: f32,
}

/// The land at a depth, all across.
struct Stretch {
    depth: f32,
    levels: [f32; BANDS],
    wind: f32,
    run: f32,
    near: f32,
}

impl Stretch {
    /// The land's height at `x` across: a valley between mountains,
    /// winding, higher where its band was louder.
    fn height(&self, x: f32) -> f32 {
        // Off to the sides a step goes far across: no detail finer than
        // it, else the crests are saws.
        let fine = 1.0 - smoothstep((x.abs() / self.depth - 0.6) / 2.4);
        let x = x + self.wind;
        let side = smoothstep((x.abs() - 0.03) / 0.16);
        let level = level_at(&self.levels, (x.abs() * 1.6).min(1.0));
        let coarse = fbm(x * 13.0, self.run * 13.0, 2);
        let noise = if fine > 0.0 {
            coarse + (fbm(x * 13.0, self.run * 13.0, 4) - coarse) * fine
        } else {
            coarse
        };
        let rough = (0.5 + 0.9 * noise).max(0.0);
        (rough * (0.018 + side * (0.035 + 0.12 * level)) * self.near - 0.008).max(0.0)
    }

    /// How the land rises to the right there, its `height` known.
    fn slope(&self, x: f32, height: f32) -> f32 {
        (self.height(x + 0.004) - height) / 0.004
    }
}

/// A frame of the scene as its pixels read it. Places are in half heights
/// of the display from its middle.
struct Frame<'a> {
    lines: &'a VecDeque<Line>,
    /// The lines that have left the slit.
    flown: f64,
    view: View,
    cut: Cut,
    aspect: f32,
    /// The rows of light in a half height, and a pixel's size.
    rows: f32,
    columns: f32,
    pixel: f32,
    /// The act opening, the light within this share of the way out.
    open: f32,
    presence: f32,
    bass: f32,
    kick: f32,
    hue: f32,
    /// The slit's slow lean: its cosine and sine.
    lean: Vec2,
    /// The eye's lids, 0 (shut) to 1.
    lids: f32,
    /// The monolith's half height, and how far it has come.
    slab: Option<(f32, f32)>,
}

impl<'a> Frame<'a> {
    fn of(gate: &'a StarGate, aspect: f32, points: f32, pixels: f32) -> Frame<'a> {
        let (view, cut) = ACTS[gate.act % ACTS.len()];
        let lean = match view {
            View::Walls => 0.16 * (0.4 * gate.acted).sin(),
            // The flight's bank.
            View::Land => 0.035 * (0.5 * gate.acted).sin(),
            _ => 0.0,
        };
        let blink = (gate.blink / BLINK_S).min(1.0);
        let slab = gate.slab.map(|(gone, whole)| {
            let t = (gone / whole.max(0.1)).clamp(0.0, 1.0);
            // Its width covers the display at the end.
            let most = 1.15 * (aspect / SLAB).max(1.0);
            (FAR_OFF * (most / FAR_OFF).powf(t.powf(1.15)), t)
        });
        Frame {
            lines: &gate.lines,
            flown: gate.flown,
            view,
            cut,
            aspect,
            rows: (0.5 * points / ROW).max(5.0),
            columns: (0.5 * points / COLUMN).max(2.5),
            pixel: 2.0 / pixels,
            open: smoothstep(gate.acted / OPEN_S),
            presence: smoothstep(gate.presence),
            bass: gate.levels[..BANDS / 6].iter().sum::<f32>() / (BANDS / 6) as f32,
            kick: gate.beat.kick(),
            hue: gate.hue,
            lean: vec2(lean.cos(), lean.sin()),
            lids: 1.0 - (PI * blink).sin(),
            slab,
        }
    }

    /// The line that left the slit `age` lines ago: its band's level at
    /// `along` (0: the slit's middle, 1: its end), the hue, the front.
    fn line(&self, age: f32, along: f32) -> (f32, f32, f32) {
        // The newest is `flown`'s fraction old.
        let back = age - self.flown.fract() as f32;
        let n = self.lines.len();
        if n == 0 || back > (n - 1) as f32 {
            return (0.0, self.hue, 0.0);
        }
        let back = back.max(0.0);
        let i = n - 1 - back as usize;
        let t = back.fract();
        let a = &self.lines[i];
        let b = &self.lines[i.saturating_sub(1)];
        let mix = |a: f32, b: f32| a + (b - a) * t;
        (
            mix(level_at(&a.levels, along), level_at(&b.levels, along)),
            mix(a.hue, b.hue),
            mix(a.front, b.front),
        )
    }

    fn pixel(&self, p: Vec2, ground: Option<Ground>, inks: &Inks) -> Color32 {
        let mut light = match self.view {
            View::Walls => {
                let q = vec2(
                    p.x * self.lean.x + p.y * self.lean.y,
                    p.y * self.lean.x - p.x * self.lean.y,
                );
                // The slit leans; what is on the walls keeps level.
                let y = p.y + (q.y - p.y) * 0.5;
                self.wall(q.x.abs() / self.aspect.max(1.0), y, 0)
            }
            View::Planes => {
                let side = f32::from(u8::from(p.y > 0.0));
                self.wall(p.y.abs(), p.x + 0.5 * side / self.columns, 1)
            }
            View::Land => self.landscape(p, ground),
            View::Eye => self.eye(p),
        };
        light.bright *= self.presence;
        light.black *= self.presence;
        let mut c = inks.shown(light);
        if let Some((half, t)) = self.slab {
            c = self.monolith(p, half, t, c, inks);
        }
        c
    }

    /// How many lines ago the land at `depth` left the horizon.
    fn land_age(depth: f32) -> f32 {
        RATE * LAND_S * (1.0 - (depth - LAND_NEAR) / (1.0 - LAND_NEAR))
    }

    /// What all the land at `depth` shares.
    fn stretch(&self, depth: f32) -> Stretch {
        let age = Self::land_age(depth);
        let line = (self.flown - f64::from(age)) as f32;
        // The viewer keeps to the valley's middle.
        let wind = |line: f32| 0.05 * (line / 130.0).sin() + 0.03 * (line / 57.0).sin();
        Stretch {
            depth,
            // The levels about then: a line alone is a spike.
            levels: std::array::from_fn(|k| {
                let along = k as f32 / (BANDS - 1) as f32;
                let near = [-7.0, 0.0, 7.0].map(|d| self.line((age + d).max(0.0), along).0);
                near.iter().sum::<f32>() / 3.0
            }),
            wind: wind(line) - wind(self.flown as f32 - RATE * LAND_S),
            // As far across as along: a line is this much of the depth.
            run: line * (1.0 - LAND_NEAR) / (RATE * LAND_S),
            // Going under as it is passed, else the nearest slope hides all.
            near: smoothstep((depth - 0.5 * LAND_FROM) / 0.09),
        }
    }

    /// The land each pixel of a picture of `size` sees (`None`: the sky),
    /// column by column: each looked through from near to far, what is
    /// behind showing only over what is before it.
    fn land(&self, size: [usize; 2]) -> Vec<Option<Ground>> {
        let [w, h] = size;
        let row = |y: f32| (y + 1.0) * 0.5 * h as f32;
        let steps: Vec<Stretch> = (0..=LAND_STEPS)
            .map(|k| self.stretch(LAND_FROM.powf(1.0 - k as f32 / LAND_STEPS as f32)))
            .collect();
        let mut seen = vec![None; w * h];
        seen.par_chunks_mut(h).enumerate().for_each(|(i, column)| {
            let across = ((i as f32 + 0.5) / w as f32 * 2.0 - 1.0) * self.aspect;
            let tilt = across * self.lean.y;
            // The rows from `top` down are laid.
            let mut top = h;
            // The step before: its row, depth and height, and its slope once
            // it is asked for (most steps are out of sight).
            let mut before: Option<(f32, f32, f32, Option<f32>)> = None;
            for step in &steps {
                let x = across * step.depth;
                let height = step.height(x);
                let at = row(HORIZON + tilt + (EYE_HEIGHT - height) / step.depth);
                let mut now = (at, step.depth, height, None);
                let to = at.clamp(0.0, h as f32) as usize;
                if to < top {
                    let slope = step.slope(x, height);
                    now.3 = Some(slope);
                    // The land between the two steps, evenly.
                    let was = before.unwrap_or(now);
                    let gap = (was.0 - at).max(1e-3);
                    for (j, pixel) in column.iter_mut().enumerate().take(top).skip(to) {
                        let t = ((was.0 - j as f32) / gap).clamp(0.0, 1.0);
                        let mix = |a: f32, b: f32| a + (b - a) * t;
                        *pixel = Some(Ground {
                            depth: mix(was.1, step.depth),
                            height: mix(was.2, height),
                            slope: mix(was.3.unwrap_or(slope), slope),
                            crest: 0.0,
                        });
                    }
                    top = to;
                }
                before = Some(now);
                if top == 0 {
                    break;
                }
            }
            // The crests: a pixel with the sky or land far off over it.
            for j in 1..h {
                let over = column[j - 1].map_or(1.6, |g: Ground| g.depth);
                if let Some(g) = &mut column[j] {
                    g.crest = smoothstep((over / g.depth - 1.12) / 0.5);
                }
            }
        });
        seen
    }

    /// The land in false colours, banded by its height as a film turned
    /// negative in part, the sea in another colour, the sky in a third.
    fn landscape(&self, p: Vec2, ground: Option<Ground>) -> Light {
        let horizon = HORIZON + p.x * self.lean.y;
        let off = (p.y - horizon).abs();
        let open = smoothstep((self.open * 1.3 - off) / 0.25);
        let glow = (-off / (0.14 + 0.2 * self.bass)).exp() * (0.45 + 0.55 * self.bass + 0.4 * self.kick);
        let Some(g) = ground else {
            // The sky: bands closer together towards the horizon.
            let up = (off + 0.05).ln() * 2.6 - 0.15 * (p.x * 1.3 + 0.002 * self.flown as f32).sin();
            let band = up.floor();
            let within = up - band;
            return Light {
                level: 0.55 + 0.45 * glow.min(1.0),
                place: self.hue + 0.45 + 0.09 * band,
                bright: ((0.16 + 0.2 * within) * (0.7 + 0.5 * self.bass) + 0.75 * glow) * open,
                hot: 0.75 * glow * glow,
                black: 0.0,
            };
        };
        let age = Self::land_age(g.depth);
        let along = (p.x * g.depth).abs().min(0.62) * 1.6;
        let (level, hue, front) = self.line(age, along);
        // Far off, it goes into the horizon's glow.
        let far = smoothstep((g.depth - 0.25) / 0.75);
        let sweep = 0.6 * front * front;
        if g.height <= 0.0 {
            // The sea: glints lying across it.
            let line = self.flown - f64::from(age);
            let down = line / 1.8;
            let wave = down.floor();
            let across = f64::from(p.x * g.depth) * 110.0 + f64::from(hash(wave as i64, 3));
            let cell = across.floor();
            let round = |x: f64| (1.0 - (2.0 * x as f32 - 1.0).powi(2)).max(0.0);
            let shape = round(down - wave) * round(across - cell);
            let glint = hash(wave as i64, cell as i64);
            let lit = smoothstep((glint - 0.72 + 0.35 * level) / 0.15) * shape * (1.0 - far);
            return Light {
                level: 0.5 + 0.5 * level,
                place: hue + 0.55,
                bright: (0.22 + 0.3 * level + 0.8 * lit + sweep + 0.6 * far * glow) * open,
                hot: 0.4 * lit + 0.6 * sweep + 0.4 * far * glow,
                black: 0.0,
            };
        }
        let bands = g.height * 52.0;
        let band = bands.floor();
        let within = bands - band;
        // Bright, dark and bright again within a band, as solarised.
        let turned = (2.0 * within - 1.0).abs();
        let sun = (0.65 + 0.35 * (g.slope * 1.6)).clamp(0.2, 1.25);
        let tone = hash(band as i64, 6);
        Light {
            level: 0.45 + 0.55 * level.max(turned * 0.6),
            place: hue + 0.11 * band.min(9.0) + 0.06 * tone,
            bright: ((0.2 + 0.75 * turned) * sun * (0.55 + 0.6 * level) * (1.0 - 0.45 * far)
                + 0.7 * g.crest * (1.0 - 0.5 * far)
                + sweep
                + 0.45 * far * glow)
                * open,
            hot: 0.55 * g.crest + 0.6 * sweep + 0.3 * far * glow,
            black: 0.0,
        }
    }

    /// The light on a wall `a` of the way from the slit to the edge, `b`
    /// along the slit (as seen at `a`); `way`: 0 the walls, 1 the planes.
    fn wall(&self, a: f32, b: f32, way: usize) -> Light {
        let deep = DEEP[way];
        // How much of its flight a line there has done: even in depth.
        let done = (1.0 - deep / (a + deep)) * (1.0 + deep);
        let flight = RATE * FLIGHT_S;
        let age = done * flight;
        // The lines passing within a pixel there.
        let across = if way == 0 { self.pixel / self.aspect.max(1.0) } else { self.pixel };
        let dense = flight * deep * (1.0 + deep) / ((a + deep) * (a + deep)) * across;
        let v = b / (1.0 + FAN[way] * a);
        let (rows, reach) = if way == 0 {
            (self.rows, 1.0)
        } else {
            (self.columns, self.aspect.max(1.0))
        };
        let along = (v.abs() / reach).min(1.0);
        let (level, hue, front) = self.line(age, along);
        let at = v * rows;
        let when = self.flown - f64::from(age);
        let (cut, tone) = match self.cut {
            Cut::Dashes => {
                // Fine dashes over broad ones, fainter, and a veil of the
                // band's light behind them.
                let (fine, tone) = self.dashes(at, when, age, dense, along, 0);
                let (broad, _) = self.dashes(at * 0.37 + 0.5, when, age, dense, along, 1);
                (fine + 0.45 * broad + 0.22 * level, tone)
            }
            Cut::Lozenges => {
                let u = (when / 22.0).rem_euclid(1.0) as f32;
                let net = (TAU * u).cos() * (PI * at * 0.5).cos();
                let blur = (dense / 11.0).min(1.0);
                // Wider the louder the band, their rims alone when quiet.
                let on = smoothstep((net.abs() - 0.75 + 0.7 * level) / 0.12);
                let rim = 1.0 - ((net.abs() - 0.75 + 0.7 * level) / 0.1).abs().min(1.0);
                let shape = (0.75 * on + 0.9 * rim) * (0.35 + 0.65 * level.sqrt()) + 0.15 * level;
                (shape + (0.6 * level - shape) * blur, if net > 0.0 { 0.2 } else { 0.9 })
            }
        };
        // The slit itself, and the light about it.
        let slit = a * if way == 0 { self.aspect.max(1.0) } else { 1.0 };
        let glow = (-slit / (0.1 + 0.16 * self.bass)).exp() * (0.4 + 0.6 * self.bass + 0.5 * self.kick);
        let core = bell(slit / (0.014 + 0.5 * self.pixel)) * (0.55 + 0.45 * self.bass);
        let near = 0.5 + 0.5 * smoothstep(a * 3.0);
        let body = cut * (0.6 + 0.7 * level) * near * (1.0 + 0.35 * self.kick);
        let sweep = front * front * (0.15 + 0.6 * cut.min(1.0));
        // The act opens from the slit out.
        let open = smoothstep((self.open * 1.2 - a) / 0.2);
        Light {
            level: (0.45 + 0.55 * level + 0.3 * glow).min(1.0),
            place: hue + SPREAD * (0.6 * along + 0.4 * tone.min(1.0)),
            bright: ((body + sweep) * open + glow + core).min(1.8),
            hot: (core + 0.35 * glow + 0.5 * sweep * open + 0.4 * (body - 0.7).max(0.0)).min(1.0),
            black: 0.0,
        }
    }

    /// The dashes of a layer at row `at`, `when` on the slit's time line and
    /// `age` lines after it (`dense` of them within a pixel): how lit, and
    /// the dash's own tone. A dash is lit by the level at its start, and is
    /// a streak of one light all its way.
    fn dashes(&self, at: f32, when: f64, age: f32, dense: f32, along: f32, layer: i64) -> (f32, f32) {
        let row = at.floor();
        let from_middle = (2.0 * (at - row) - 1.0).abs();
        let key = row as i64 * 2 + layer;
        let long = 7.0 + (LONGEST - 7.0) * hash(key, 1);
        let place = when / f64::from(long) + f64::from(hash(key, 2));
        let cell = place.floor();
        let within = (place - cell) as f32;
        let lit = hash(key, 10 + cell as i64);
        let (level, _, _) = self.line(age + within * long, along);
        // The louder the band, the more of them are lit, and brighter.
        let share = 0.2 + 0.8 * level;
        let on = smoothstep((share - lit) / 0.05) * (0.35 + 0.65 * level) * (0.55 + 0.45 * hash(key, 20 + cell as i64));
        // Bright at the head, fading to the tail.
        let head = within * long / (0.7 + dense);
        let tail = (1.0 - within) * long / (0.7 + dense);
        let ends = head.min(tail).min(1.0) * (0.35 + 0.65 * within);
        // Too dense to tell apart by the slit: their mean.
        let blur = (dense * 1.6 / long).min(1.0);
        let shape = on * ends;
        let mean = 0.5 * share * (0.35 + 0.65 * level);
        let across = 1.0 - from_middle * from_middle * from_middle;
        ((shape + (mean - shape) * blur) * (0.1 + 1.3 * across), hash(key, 30 + cell as i64))
    }

    /// The eye: the iris of fibres the sound flies out along, the pupil,
    /// the lids' edges, and the skin about them in bands that run outwards.
    fn eye(&self, p: Vec2) -> Light {
        let length = EYE.x.min(0.92 * self.aspect);
        let lid = |x: f32| EYE.y * (1.0 - (x / length) * (x / length));
        let shut = self.lids * self.open;
        let edge = if p.x.abs() < length { lid(p.x) * shut } else { lid(p.x) };
        let inside = edge - p.y.abs();
        let rim = bell(inside / (0.035 + self.pixel)) * smoothstep((length * 1.1 - p.x.abs()) / 0.4);
        if inside > 0.0 {
            let r = p.length();
            let pupil = 0.24 + 0.12 * self.bass + 0.06 * self.kick;
            let shade = smoothstep(inside / 0.3) * 0.6 + 0.4;
            if r < IRIS {
                let ring = (r - pupil) / (IRIS - pupil);
                if ring < 0.0 {
                    // The pupil: the gate's slit mirrored in it.
                    let glint = bell(p.x / 0.025) * smoothstep((0.7 * pupil - p.y.abs()) / 0.06);
                    let edge = bell(ring / 0.1);
                    return Light {
                        level: 1.0,
                        place: self.hue + 0.5,
                        bright: 0.8 * glint * (0.3 + self.bass) + 0.5 * edge + rim,
                        hot: glint,
                        black: smoothstep(-ring / 0.08),
                    };
                }
                let angle = p.x.abs().atan2(p.y) / PI;
                let at = angle * FIBRES * 0.5;
                let key = at.floor() as i64;
                let (level, hue, front) = self.line(0.55 * RATE * ring, 1.0 - angle);
                let across = (2.0 * (at - at.floor()) - 1.0).abs();
                // Fibres of their own lengths, some from the outer rim.
                let own = hash(key, 3);
                let reach = 0.4 + 0.7 * level.max(own * 0.8);
                let fibre = (1.0 - across * across * 0.8) * smoothstep((reach - ring) / 0.2 + 0.5);
                let outer = smoothstep((1.0 - ring) / 0.12);
                let collar = bell((ring - 0.28) / 0.1) * 0.35;
                return Light {
                    level: 0.5 + 0.5 * level,
                    place: hue + SPREAD * (ring + 0.4 * own),
                    bright: ((0.25 + 1.2 * fibre * (0.4 + 0.6 * level) + collar) * outer
                        + 0.6 * front * outer)
                        * shade
                        + rim,
                    hot: 0.35 * fibre * level + 0.4 * front,
                    black: 0.0,
                };
            }
            // The white of the eye, solarised: another colour altogether.
            let (level, hue, _) = self.line(0.55 * RATE + 14.0 * (r - IRIS), 0.5);
            let vein = bell(((p.y * 9.0 + (p.x * 5.0).sin()).sin()) / 0.25);
            return Light {
                level: 0.7,
                place: hue + 0.55,
                bright: (0.42 + 0.4 * level + 0.15 * vein) * shade * smoothstep((r - IRIS) / 0.08) + rim,
                hot: 0.0,
                black: 0.0,
            };
        }
        // The skin: bands along the lids, posterised.
        let out = -inside / (1.0 + 0.55 * p.x.abs());
        let (level, hue, front) = self.line(70.0 * out + 8.0, (out * 0.9).min(1.0));
        let folds = out * 9.0;
        let fold = folds.floor();
        let across = folds - fold;
        let step = hash(fold as i64, 5);
        let crease = 1.0 - bell(across / 0.14) * 0.75;
        Light {
            level: 0.35 + 0.65 * level,
            place: hue + SPREAD * 0.5 * step + 0.12 * fold,
            bright: (0.16 + 0.95 * level * (0.5 + 0.5 * step) + 0.45 * front * front)
                * crease
                * self.open
                * (1.0 - 0.3 * across)
                + rim,
            hot: 0.8 * rim * self.kick + 0.3 * front,
            black: 0.0,
        }
    }

    /// The monolith over the colour `under`: black, a thin light about it,
    /// stars in it as it nears.
    fn monolith(&self, p: Vec2, half: f32, t: f32, under: Color32, inks: &Inks) -> Color32 {
        let d = vec2(p.x.abs() - half * SLAB, p.y.abs() - half);
        // The distance to its edge, negative in it.
        let outside = vec2(d.x.max(0.0), d.y.max(0.0)).length() + d.x.max(d.y).min(0.0);
        if outside > 0.0 {
            let near = (-outside / (0.08 + 0.05 * half.min(2.0))).exp();
            let halo = Light {
                level: 1.0,
                place: self.hue + 0.1,
                bright: 0.75 * near * self.presence * smoothstep(t / 0.1),
                hot: 0.7 * near,
                black: 0.0,
            };
            // Anti-aliased along the edge.
            return inks.over(under, halo);
        }
        let solid = smoothstep(-outside / (1.5 * self.pixel)) * smoothstep(t / 0.08) * self.presence;
        let mut c = under.lerp_to_gamma(inks.black, solid);
        // Stars, spreading as it comes nearer.
        let scale = 26.0 / (1.0 + 1.6 * t * t);
        let cell = (p * scale).floor();
        let (i, j) = (cell.x as i64, cell.y as i64);
        if half > 0.6 && hash(i * 7919 + j, 7) > 0.93 {
            let at = vec2(
                0.25 + 0.5 * hash(i * 7919 + j, 8),
                0.25 + 0.5 * hash(i * 7919 + j, 9),
            );
            let off = (p * scale - cell - at).length() / scale;
            let star = bell(off / (0.012 + 0.5 * self.pixel))
                * smoothstep((half - 0.6) / 1.5)
                * hash(i * 7919 + j, 11)
                * self.presence;
            c = c.lerp_to_gamma(Color32::WHITE, star);
        }
        c
    }
}

/// The colours ready to be read a pixel at a time.
struct Inks {
    /// By the level, then the place.
    shades: Vec<[f32; 3]>,
    peaks: Vec<[f32; 3]>,
    ground: Color32,
    black: Color32,
    dark: bool,
}

const LEVELS: usize = 12;
const PLACES: usize = 96;

impl Inks {
    fn new(colours: VisualPalette, ground: Color32) -> Inks {
        let dark = colours.is_dark();
        let rgb = |c: Color32| [f32::from(c.r()), f32::from(c.g()), f32::from(c.b())];
        let place = |j: usize| j as f32 / (PLACES - 1) as f32;
        Inks {
            shades: (0..LEVELS * PLACES)
                .map(|k| rgb(colours.at((k / PLACES) as f32 / (LEVELS - 1) as f32, place(k % PLACES))))
                .collect(),
            peaks: (0..PLACES)
                .map(|j| {
                    let c = colours.peak(place(j));
                    rgb(if dark { c.lerp_to_gamma(Color32::WHITE, 0.5) } else { c })
                })
                .collect(),
            ground,
            black: if dark { Color32::from_rgb(2, 2, 4) } else { Color32::from_rgb(16, 17, 22) },
            dark,
        }
    }

    fn shown(&self, light: Light) -> Color32 {
        self.over(self.ground, light)
    }

    /// `light` added to `under` on a dark ground, laid over it on a light
    /// one.
    fn over(&self, under: Color32, light: Light) -> Color32 {
        let level = (light.level.clamp(0.0, 1.0) * (LEVELS - 1) as f32).round() as usize;
        let place = (along(light.place) * (PLACES - 1) as f32).round() as usize;
        let (c, hot) = (self.shades[level * PLACES + place], self.peaks[place]);
        let t = light.hot.clamp(0.0, 1.0);
        let bright = light.bright.max(0.0);
        let under = if light.black > 0.0 {
            under.lerp_to_gamma(self.black, light.black.min(1.0))
        } else {
            under
        };
        let mix = |k: usize, under: u8| {
            let c = c[k] + (hot[k] - c[k]) * t;
            let under = f32::from(under);
            let v = if self.dark {
                under + c * bright
            } else {
                under + (c - under) * bright.min(1.0)
            };
            v.clamp(0.0, 255.0) as u8
        };
        Color32::from_rgb(mix(0, under.r()), mix(1, under.g()), mix(2, under.b()))
    }
}

/// The pixels worked out for a display of `size` physical ones.
fn pixels_for(size: Vec2) -> [usize; 2] {
    let share = (PIXELS / (size.x * size.y).max(1.0)).sqrt().min(1.0);
    let side = |v: f32| ((v * share).round() as usize).clamp(4, 4096);
    [side(size.x), side(size.y)]
}

/// The colours' place of a hue running on: there and back.
fn along(hue: f32) -> f32 {
    let on = hue.rem_euclid(2.0);
    if on > 1.0 { 2.0 - on } else { on }
}

/// A level over `FROM`, raised to `POWER`.
fn shaped(level: f32) -> f32 {
    ((level - FROM) / (1.0 - FROM)).clamp(0.0, 1.0).powf(POWER)
}

fn bell(x: f32) -> f32 {
    (-x * x).exp()
}

/// A number in 0..1 of a pair, always the same.
fn hash(a: i64, b: i64) -> f32 {
    let mut x = (a as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15)
        ^ (b as u64).wrapping_mul(0xc2b2_ae3d_27d4_eb4f);
    x = (x ^ (x >> 29)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x ^= x >> 32;
    (x & 0xff_ffff) as f32 / 16_777_216.0
}

impl Scene for StarGate {
    fn hear(&mut self, sound: &Sound, _size: Vec2) {
        self.beat.hear(sound);
        let levels = sound.levels(BANDS);
        self.feed(levels.as_deref(), sound.clock.moved(), sound.clock.dt_heard);
    }

    fn paint(&mut self, painter: &Painter, rect: Rect) {
        StarGate::paint(self, painter, rect);
    }

    fn active(&self) -> bool {
        StarGate::active(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::analysis::{BeatInfo, Pulse};

    const LOUD: [f32; BANDS] = [0.9; BANDS];

    fn played(seconds: f32) -> StarGate {
        let mut g = StarGate::new();
        for _ in 0..(seconds * 50.0).round() as usize {
            g.feed(Some(&LOUD), true, 0.02);
        }
        g
    }

    fn beat(g: &mut StarGate) {
        g.beat.pulse = Pulse::beat(1.0);
        g.feed(Some(&LOUD), true, 0.02);
        g.beat.pulse = Pulse::default();
    }

    #[test]
    fn the_sound_flies_from_the_slit_to_the_edge() {
        let mut g = played(0.0);
        // A moment of sound, then silence.
        for _ in 0..5 {
            g.feed(Some(&LOUD), true, 0.02);
        }
        let front = |g: &StarGate| {
            let frame = Frame::of(g, 6.4, 118.0, 118.0);
            (0..200)
                .filter(|&k| {
                    let a = k as f32 / 200.0;
                    let done = (1.0 - DEEP[0] / (a + DEEP[0])) * (1.0 + DEEP[0]);
                    frame.line(done * RATE * FLIGHT_S, 0.5).0 > 0.3
                })
                .max()
                .unwrap_or(0)
        };
        let mut last = front(&g);
        for _ in 0..4 {
            for _ in 0..15 {
                g.feed(Some(&[0.0; BANDS]), true, 0.02);
            }
            let now = front(&g);
            assert!(now > last, "{now} {last}");
            last = now;
        }
        for _ in 0..40 {
            g.feed(Some(&[0.0; BANDS]), true, 0.02);
        }
        assert_eq!(front(&g), 0);
        assert!(g.lines.len() <= LINES);
    }

    #[test]
    fn a_beat_turns_the_colours_and_sends_a_front() {
        let mut g = played(1.0);
        let hue = g.hue;
        beat(&mut g);
        assert!(g.hue > hue + 0.9 * TURN);
        let front = |g: &StarGate| g.lines.iter().rposition(|l| l.front > 0.9);
        let at = g.lines.len() - 1 - front(&g).unwrap();
        g.feed(Some(&LOUD), true, 0.02);
        assert_eq!(g.lines.len() - 1 - front(&g).unwrap(), at + 2);
    }

    #[test]
    fn the_monolith_comes_on_a_beat_and_the_next_act_opens_on_one() {
        let mut g = played(ACT_LEAST - 1.0);
        beat(&mut g);
        assert!(g.slab.is_none());
        for _ in 0..60 {
            g.feed(Some(&LOUD), true, 0.02);
        }
        // At 100 a minute: five beats of 0.6 s come nearest `APPROACH_S`.
        g.beat.rhythm = BeatInfo {
            bpm: 100.0,
            locked: true,
            hit: Some(0.8),
            struck: true,
            ..BeatInfo::default()
        };
        g.feed(Some(&LOUD), true, 0.02);
        let (_, whole) = g.slab.unwrap();
        assert!((whole - 3.0).abs() < 1e-3, "{whole}");
        g.beat.rhythm.hit = None;
        for _ in 0..148 {
            g.feed(Some(&LOUD), true, 0.02);
        }
        assert_eq!(g.act, 0);
        // It covers the display by then.
        let frame = Frame::of(&g, 6.4, 118.0, 118.0);
        assert!(frame.slab.unwrap().0 * SLAB > 6.0);
        g.beat.rhythm.hit = Some(0.8);
        g.feed(Some(&LOUD), true, 0.02);
        assert!(g.act == 1 && g.slab.is_none() && g.acted == 0.0);
        // No beats: it comes in the end anyway.
        g.beat.rhythm = BeatInfo::default();
        for _ in 0..(ACT_MOST * 50.0) as usize + 2 {
            g.feed(Some(&LOUD), true, 0.02);
        }
        assert!(g.slab.is_some());
    }

    #[test]
    fn the_land_rises_with_the_sound_and_comes_nearer() {
        let highest = |g: &StarGate| {
            let frame = Frame::of(g, 6.4, 118.0, 118.0);
            let there = frame.stretch(0.5);
            let heights = (0..60).map(|k| there.height(k as f32 * 0.01 - 0.3));
            heights.fold(0.0, f32::max)
        };
        // Loud long enough to reach the land halfway here, and silence.
        let loud = played(LAND_S);
        let mut quiet = StarGate::new();
        for _ in 0..(LAND_S * 50.0) as usize {
            quiet.feed(Some(&[0.0; BANDS]), true, 0.02);
        }
        assert!(highest(&loud) > 1.5 * highest(&quiet), "{} {}", highest(&loud), highest(&quiet));
        // The sky over the horizon, land at the bottom, the nearer the lower.
        let mut g = loud;
        g.play(2, None);
        let (w, h) = (160, 60);
        let land = Frame::of(&g, 6.4, 118.0, h as f32).land([w, h]);
        assert!((0..w).any(|i| land[i * h].is_none()));
        for column in land.chunks(h) {
            assert!(column[h - 1].is_some());
            let depths: Vec<f32> = column.iter().flatten().map(|g| g.depth).collect();
            assert!(depths.windows(2).all(|d| d[1] <= d[0] + 1e-4));
        }
    }

    #[test]
    fn paused_it_stands_stopped_it_fades() {
        let mut g = played(1.0);
        let flown = g.flown;
        g.changed = false;
        g.feed(Some(&LOUD), false, 0.02);
        assert!(g.flown == flown && !g.changed);
        g.feed(None, true, 0.02);
        assert!(g.active());
        for _ in 0..75 {
            g.feed(None, true, 0.02);
        }
        assert!(!g.active() && g.lines.is_empty());
    }
}
