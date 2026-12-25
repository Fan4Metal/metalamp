//! Vortex: a picture with feedback, as Winamp's MilkDrop and Geiss drew
//! theirs. Each frame the picture before is drawn again moved as the scene
//! in play says (grown from the middle, faster towards the edges or the
//! middle, stretched, turned steadily, wound up about the middle, drifted,
//! rippled with the bass, stirred by running sines), and dimmed; then the
//! sound heard now is drawn in the scene's shape (`Shape`: the arms of a
//! vortex, the wave on a carrier across the middle, two of them, rings
//! flying out of a tunnel, a kaleidoscope's strings, rays from the middle)
//! in the display's colours, brighter the louder. So every wave leaves
//! trails that fly, swirl and fade. The round scenes are laid out in a
//! space `ROUND` times as wide as high and stretched over the display, a
//! whirl seen at a slant. The picture shown may have an echo of itself
//! mixed in, zoomed and mirrored (MilkDrop's video echo), which makes it
//! symmetric, or be folded into the sectors of a kaleidoscope. The scenes
//! (`SCENES`) follow one another: the first is the vortex; after
//! `SCENE_LEAST` of sound another comes on a beat, after `SCENE_MOST`
//! anyway, in a random order of its own each time (a shuffled round of the
//! others: each shown before any comes again, never the same one twice
//! running; the clock's seed, so not the same order at every start, which
//! looked like the scenes going in turn), blended over `BLEND_S` (every
//! number of the two mixed, both shapes drawn, both echoes shown). On each
//! beat (a sharp rise in the bass) the picture is thrown outwards faster,
//! the wave flares, drawn towards white, and sparks are flung out ahead of
//! the picture, leaving streaks on it. The move is worked out at the
//! corners of cells of `CELL` pixels and spread between them, as MilkDrop's
//! mesh. The picture is a buffer of at most `PIXELS` pixels (premultiplied
//! colour and coverage, floats so the dimming does not stall at a dark grey
//! as it would in bytes), shown (`developed`) with a glow about its lights
//! as a texture stretched over the display with linear filtering. Paused,
//! it stands; stopped, it moves on and fades until nothing is left.
//!
//! While the tempo is sure (`BeatInfo::locked`) the vortex breathes with
//! the beats of the bar: it draws in towards each (its growth less
//! `BREATH` by the square of the phase) and surges out on it
//! (`BeatInfo::hit`); a scene past `SCENE_LEAST` gives way on every fourth
//! beat.

use std::borrow::Cow;
use std::f32::consts::{PI, TAU};

use egui::{Color32, ColorImage, Painter, Rect, TextureHandle, TextureOptions, Vec2, pos2};

use crate::palette::{self, VisualPalette};
use super::draw::Rng;
use super::scene::{self, Beat};

/// The wave drawn each frame: the last so many seconds heard.
pub const WAVE_S: f32 = 0.025;
/// The picture's pixels at most, and its width at most (a pixel a point
/// up to them: stretched, it blurs).
const PIXELS: f32 = 120_000.0;
const MAX_WIDTH: f32 = 1024.0;
/// The move is worked out every so many pixels across and down.
const CELL: usize = 8;
/// `CUT` a second is taken off the light besides its halving, so faint
/// light goes soon (the blur of the sampling gathers in it) and the last
/// of it with `active`.
const CUT: f32 = 0.2;
/// A kick grows the picture this much more a second at its height, a
/// surge forwards fading in `KICK_S` (it turned the picture too, each
/// kick the other way: the user found it rocking).
const KICK_ZOOM: f32 = 1.2;
const KICK_S: f32 = 0.5;
/// The tempo sure, the growth taken off just before a beat (the square of
/// the phase of it): the picture draws in, then surges out on the beat.
const BREATH: f32 = 0.5;
/// The ripple's waves per half height, and per second.
const RIPPLE_K: f32 = 5.0;
const RIPPLE_HZ: f32 = 1.0;
/// The stir's waves per half height.
const STIR_K: f32 = 2.2;
/// The line's carrier: this high (a share of the half height), so many
/// waves across the display, running so many a second to the right.
const CARRIER: f32 = 0.25;
const CARRIER_WAVES: f32 = 1.5;
const CARRIER_HZ: f32 = 0.8;
/// The line's swing as a share of the half height, and the light it
/// leaves at full level.
const WAVE_HEIGHT: f32 = 0.4;
const GAIN: f32 = 1.0;
/// A round scene is laid out in a space so many half heights to the side,
/// stretched over the display (never squeezed): round, it kept to the
/// middle third of a display six times as wide as high; stretched, it is
/// a whirl seen at a slant.
const ROUND: f32 = 2.4;
/// The whirl is half as fast this far from the middle.
const WHIRL_R: f32 = 0.45;
/// The tunnel's rings: one on each beat and one every `RING_S` without,
/// from `RING_FROM` out till past the display's corners (`RING_TO`), of
/// so many points, swinging with the wave of its birth by so much of its
/// radius; the light of one born without a beat and at the strongest.
const RING_S: f32 = 0.42;
const RING_FROM: f32 = 0.07;
const RING_TO: f32 = 2.8;
const RING_POINTS: usize = 144;
const RING_SWING: f32 = 0.16;
const RING_LIGHT: f32 = 0.5;
const RING_BEAT: f32 = 1.3;
/// Two rings are born at least this far apart.
const RING_GAP_S: f32 = 0.16;
/// The light a pixel of a stroke leaves (of a step of up to `RUN` pixels;
/// a longer leap leaves no more, spread along it, as a beam's).
const STEP_LIGHT: f32 = 0.3;
const RUN: f32 = 3.0;
/// The vortex's arms: so many, from the eye's edge out to so far, wound
/// so many radians for each e-fold out, turning so many a second, and
/// swinging with the wave by so much of the radius.
const ARMS: usize = 3;
const EYE: f32 = 0.09;
const ARM_TO: f32 = 1.9;
const ARM_WIND: f32 = 1.5;
const ARM_TURN: f32 = 1.3;
const ARM_SWING: f32 = 0.2;
/// The kaleidoscope: so many sectors, each mirrored in itself, and twice
/// as many strings from the middle out, one always in the sector shown,
/// swinging with the wave by so many radians and turning.
const SECTORS: usize = 6;
const PETAL_SWING: f32 = 0.3;
const PETAL_TURN: f32 = 0.35;
/// The rays: so many, from so far out and so long at the peak (the square
/// root of a share of it: between the kicks the peaks are small), and the
/// light a pixel of them leaves.
const RAYS: usize = 28;
const RAY_FROM: f32 = 0.12;
const RAY_LONG: f32 = 1.1;
const RAY_LIGHT: f32 = 0.36;
/// A whirl bends the rays into blades: only so many, by so many radians
/// for each e-fold out and each radian a second of it, turning with it.
const BLADES: usize = 9;
const RAY_BEND: f32 = 0.9;
/// A beat flings so many sparks at its strongest, each for `SPARK_S`,
/// moving so many times as fast as the picture (so it draws a streak on
/// it) and so bright; at most `MOST_SPARKS` at once.
const SPARKS: f32 = 26.0;
const SPARK_S: f32 = 1.1;
const SPARK_AHEAD: f32 = 1.9;
/// It grows no slower than this, or a still scene would have dots.
const SPARK_LEAST: f32 = 0.7;
const SPARK_LIGHT: f32 = 0.6;
const MOST_SPARKS: usize = 90;
/// The glow about the lights: the picture shrunk so many times, blurred
/// `BLUR` of those pixels each way twice, this much of it added.
const SHRINK: usize = 4;
const BLUR: usize = 2;
const BLOOM: f32 = 0.7;
/// The samples are drawn as shares of their peak, which falls by e in
/// `PEAK_S`, from `PEAK_LEAST` up.
const PEAK_S: f32 = 1.0;
const PEAK_LEAST: f32 = 0.05;
/// A scene plays at least so many seconds of sound before a beat brings
/// the next, at most so many, and blends into the next over `BLEND_S`.
const SCENE_LEAST: f32 = 14.0;
const SCENE_MOST: f32 = 30.0;
const BLEND_S: f32 = 2.5;

/// What a scene draws the sound as.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Shape {
    /// The wave on a carrier across the middle.
    Line,
    /// The left channel's wave over the middle, the right's under it, on
    /// carriers mirrored.
    Lines,
    /// Rings flying out, each the wave of its birth.
    Ring,
    /// The vortex's arms, wound out of its eye, swinging with the wave.
    Arms,
    /// Strings from the middle out, swinging with the wave: the
    /// kaleidoscope's petals.
    Petals,
    /// Rays from the middle, each as long as the peak of its stretch of
    /// the wave, turning slowly.
    Rays,
}

/// How the echo is turned over.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mirror {
    None,
    /// Left for right.
    Across,
    /// Top for bottom.
    Down,
    /// Both: half a turn.
    Both,
    /// A kaleidoscope: one of `SECTORS` sectors in all of them, every
    /// other one mirrored.
    Fold,
}

/// How the picture moves and what is drawn on it. The middle stays put
/// and every scene flies forwards, turning steadily if at all: the middle
/// wandering and the turn swinging one way and the other, the user found
/// the picture rocking.
#[derive(Clone, Copy, Debug)]
struct Scene {
    shape: Shape,
    /// Stretched over the display (1), or as wide as high (0).
    wide: f32,
    /// The picture grows this share a second...
    zoom: f32,
    /// ...times this at the edge and its inverse in the middle (MilkDrop's
    /// zoom exponent: over 1 a tunnel, under 1 a bulge).
    edge: f32,
    /// More growth a second across and down.
    stretch: Vec2,
    /// The turn, in radians a second (anticlockwise on the screen when
    /// over 0).
    swirl: f32,
    /// More turn about the middle, half of it at `WHIRL_R`: it winds what
    /// is drawn into a spiral.
    whirl: f32,
    /// The picture moves so many half heights a second.
    drift: Vec2,
    /// The ripple and the stir, in half heights a second.
    ripple: f32,
    stir: f32,
    /// The light halves this often.
    half_s: f32,
    /// The echo mixed into the picture shown, its zoom (at least 1: a
    /// smaller one shows the picture's edges as a frame) and its turn. A
    /// `Fold` is no echo but the whole picture (1).
    echo: f32,
    echo_zoom: f32,
    mirror: Mirror,
    /// The colours' places run on so many times a second.
    hue: f32,
}

/// The wave across, as the vortex was before the scenes, held steady.
const CLASSIC: Scene = Scene {
    shape: Shape::Line,
    wide: 0.0,
    zoom: 0.7,
    edge: 1.0,
    stretch: Vec2::ZERO,
    swirl: 0.12,
    whirl: 0.0,
    drift: Vec2::ZERO,
    ripple: 0.3,
    stir: 0.0,
    half_s: 0.3,
    echo: 0.0,
    echo_zoom: 1.0,
    mirror: Mirror::None,
    hue: 0.0,
};

const SCENES: [Scene; 9] = [
    // The vortex: arms wound out of an eye, the middle turning faster
    // than the edges.
    Scene {
        shape: Shape::Arms,
        wide: 1.0,
        zoom: 0.8,
        edge: 1.2,
        swirl: 0.15,
        whirl: 1.6,
        ripple: 0.0,
        half_s: 0.4,
        hue: 0.04,
        ..CLASSIC
    },
    CLASSIC,
    // A tunnel: rings flying out, faster at the edges, each of a colour of
    // its own.
    Scene {
        shape: Shape::Ring,
        wide: 1.0,
        zoom: 1.1,
        edge: 1.4,
        swirl: 0.1,
        ripple: 0.0,
        half_s: 0.28,
        hue: 0.03,
        ..CLASSIC
    },
    // A butterfly: two vortices turning against each other, left and
    // right alike.
    Scene {
        shape: Shape::Arms,
        wide: 1.0,
        zoom: 0.9,
        edge: 1.3,
        swirl: 0.3,
        ripple: 0.0,
        half_s: 0.35,
        echo: 0.5,
        mirror: Mirror::Across,
        hue: 0.05,
        ..CLASSIC
    },
    // Smoke: two waves flying out wide, rising a little and stirred.
    Scene {
        shape: Shape::Lines,
        zoom: 0.5,
        stretch: Vec2::new(0.3, 0.0),
        swirl: 0.0,
        drift: Vec2::new(0.0, -0.15),
        ripple: 0.0,
        stir: 0.25,
        half_s: 0.45,
        ..CLASSIC
    },
    // A kaleidoscope.
    Scene {
        shape: Shape::Petals,
        wide: 1.0,
        zoom: 0.7,
        edge: 1.1,
        swirl: 0.2,
        ripple: 0.0,
        half_s: 0.22,
        echo: 1.0,
        mirror: Mirror::Fold,
        hue: 0.06,
        ..CLASSIC
    },
    // A starburst, with a larger echo of it about it.
    Scene {
        shape: Shape::Rays,
        wide: 1.0,
        zoom: 1.2,
        edge: 1.5,
        swirl: 0.1,
        ripple: 0.0,
        stir: 0.1,
        half_s: 0.25,
        echo: 0.3,
        echo_zoom: 1.5,
        hue: 0.05,
        ..CLASSIC
    },
    // A whirlpool: the rays wound up like a turbine's blades, half a turn
    // of it over itself.
    Scene {
        shape: Shape::Rays,
        wide: 1.0,
        zoom: 0.9,
        edge: 1.4,
        swirl: -0.2,
        whirl: -1.3,
        ripple: 0.0,
        half_s: 0.25,
        echo: 0.35,
        echo_zoom: 1.25,
        mirror: Mirror::Both,
        hue: 0.12,
        ..CLASSIC
    },
    // A corridor: the two waves flying out to both sides, faster across
    // than down, the top and the bottom alike.
    Scene {
        shape: Shape::Lines,
        zoom: 0.3,
        stretch: Vec2::new(0.6, 0.0),
        swirl: 0.0,
        ripple: 0.0,
        half_s: 0.4,
        echo: 0.4,
        mirror: Mirror::Down,
        ..CLASSIC
    },
];

impl Scene {
    /// `self` and `other` mixed, `t` of the way to `other` (the shape and
    /// the mirror are `self`'s: both are drawn and shown apart).
    fn mix(&self, other: &Scene, t: f32) -> Scene {
        let m = |a: f32, b: f32| a + (b - a) * t;
        let v = |a: Vec2, b: Vec2| a + (b - a) * t;
        Scene {
            shape: self.shape,
            wide: m(self.wide, other.wide),
            zoom: m(self.zoom, other.zoom),
            edge: m(self.edge, other.edge),
            stretch: v(self.stretch, other.stretch),
            swirl: m(self.swirl, other.swirl),
            whirl: m(self.whirl, other.whirl),
            drift: v(self.drift, other.drift),
            ripple: m(self.ripple, other.ripple),
            stir: m(self.stir, other.stir),
            half_s: m(self.half_s, other.half_s),
            echo: m(self.echo, other.echo),
            echo_zoom: m(self.echo_zoom, other.echo_zoom),
            mirror: self.mirror,
            hue: m(self.hue, other.hue),
        }
    }

    /// How many times as wide as high the scene is laid out in a display
    /// of this aspect.
    fn lens(&self, aspect: f32) -> f32 {
        1.0 + ((aspect / ROUND).max(1.0) - 1.0) * self.wide
    }

    /// The turn a second `r` from the middle.
    fn turn(&self, r: f32) -> f32 {
        self.swirl + self.whirl / (1.0 + (r / WHIRL_R).powi(2))
    }

    /// The growth a second (`zoom`, with the beat in it) `r` from the
    /// middle of a picture reaching `reach`.
    fn grow(&self, zoom: f32, r: f32, reach: f32) -> f32 {
        zoom * (self.edge.max(0.01).ln() * (2.0 * (r / reach).min(1.0) - 1.0)).exp()
    }
}

/// A ring of the tunnel: its radius, the wave of its birth (closed),
/// its colour's place, its turn and its light.
#[derive(Clone, Debug)]
struct Ring {
    r: f32,
    wave: Vec<f32>,
    place: f32,
    spin: f32,
    light: f32,
}

/// A spark flung out by a beat: where it is (half heights from the
/// middle, on the screen), its colour's place and the seconds it has
/// flown.
#[derive(Clone, Copy, Debug)]
struct Spark {
    at: Vec2,
    place: f32,
    age: f32,
    /// How long it lives and how bright it is, of the most.
    share: f32,
}

/// The sound heard now: the last `WAVE_S` of it (mono) and their side
/// when known.
#[derive(Clone, Copy)]
pub struct Sound<'a> {
    pub wave: &'a [f32],
    pub side: Option<&'a [f32]>,
}

/// An echo shown: its share, zoom and turn.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Echo {
    share: f32,
    zoom: f32,
    mirror: Mirror,
}

/// What a wave is drawn with.
#[derive(Clone, Copy)]
struct Ink {
    colours: VisualPalette,
    bright: Color32,
    /// Towards `bright` by a kick.
    flare: f32,
    /// The level, 0 to 1, and the light a point leaves.
    light: f32,
    weight: f32,
    /// How far the colours' places have run.
    hue: f32,
}

impl Ink {
    /// The colour of a point at `place` (0 to 1 across the display, or
    /// along a round shape), whose sample swings `swing`.
    fn rgb(&self, swing: f32, place: f32) -> [f32; 3] {
        let level = if self.colours.by_level() {
            swing.abs().min(1.0)
        } else {
            // Not down to the dark shades: faint already, they were grey.
            0.5 + 0.5 * self.light
        };
        // Run on and back, so the colours never jump.
        let x = (place * 0.5 + self.hue).rem_euclid(1.0);
        let place = 1.0 - (1.0 - 2.0 * x).abs();
        let c = self
            .colours
            .at(level, place)
            .lerp_to_gamma(self.bright, self.flare);
        [c.r(), c.g(), c.b()].map(|c| f32::from(c) / 255.0)
    }
}

pub struct Vortex {
    /// The picture, row by row from the top: premultiplied colour and
    /// coverage; and the room the next one is made in.
    pixels: Vec<[f32; 4]>,
    scratch: Vec<[f32; 4]>,
    /// Where each corner of the cells takes its colour from, and a row of
    /// them between two rows of corners.
    mesh: Vec<[f32; 2]>,
    row: Vec<[f32; 2]>,
    width: usize,
    height: usize,
    /// Something is lit.
    lit: bool,
    time: f32,
    /// How far the colours' places have run.
    hue: f32,
    /// The beat heard and the tempo (`scene::Beat`), set before each feed.
    pub beat: Beat,
    /// The tempo sure: the growth taken off before the next beat
    /// (`BREATH`).
    breath: f32,
    /// The samples' peak followed.
    peak: f32,
    /// The scene playing, the one it blends from, how far (1: done), and
    /// the seconds of sound it has played.
    scene: usize,
    from: usize,
    blend: f32,
    played: f32,
    rng: Rng,
    /// The scenes still to come in this round, the next last.
    round: Vec<usize>,
    /// The echoes shown, of the two scenes.
    echoes: [Echo; 2],
    sparks: Vec<Spark>,
    rings: Vec<Ring>,
    /// The seconds since the last ring.
    ringless: f32,
    /// Where each pixel of the kaleidoscope takes its colour from, for the
    /// picture of `folded` pixels.
    fold: Vec<[f32; 2]>,
    folded: (usize, usize),
    texture: Option<TextureHandle>,
    /// The picture changed since the texture was set, and the ground it
    /// was set over.
    changed: bool,
    ground: Color32,
}

impl Default for Vortex {
    fn default() -> Self {
        Self::new()
    }
}

impl Vortex {
    pub fn new() -> Vortex {
        let none = Echo {
            share: 0.0,
            zoom: 1.0,
            mirror: Mirror::None,
        };
        Vortex {
            pixels: Vec::new(),
            scratch: Vec::new(),
            mesh: Vec::new(),
            row: Vec::new(),
            width: 0,
            height: 0,
            lit: false,
            time: 0.0,
            hue: 0.0,
            beat: Beat::fading(KICK_S),
            breath: 0.0,
            peak: PEAK_LEAST,
            scene: 0,
            from: 0,
            blend: 1.0,
            played: 0.0,
            rng: Rng::from_clock(),
            round: Vec::new(),
            echoes: [none; 2],
            sparks: Vec::new(),
            rings: Vec::new(),
            ringless: RING_S,
            fold: Vec::new(),
            folded: (0, 0),
            texture: None,
            changed: false,
            ground: Color32::TRANSPARENT,
        }
    }

    /// Moves on by `dt` seconds with the sound heard now (`None`: nothing
    /// heard; `moved` false: paused, nothing new heard) in a display of
    /// `size` points.
    pub fn feed(&mut self, heard: Option<Sound<'_>>, moved: bool, dt: f32, size: Vec2) {
        let (w, h) = pixels_for(size);
        if (w, h) != (self.width, self.height) {
            self.width = w;
            self.height = h;
            self.pixels = vec![[0.0; 4]; w * h];
            self.scratch = self.pixels.clone();
            self.sparks.clear();
            self.lit = false;
            self.changed = true;
        }
        if w < 8 || h < 8 || (heard.is_some() && !moved) {
            return;
        }
        self.beat.follow(heard.is_some(), dt);
        let kicked;
        if self.beat.locked() {
            let phase = self.beat.rhythm.phase;
            self.breath = BREATH * phase * phase;
            // A new scene on every fourth beat of the bar.
            kicked = self.beat.downbeat();
        } else {
            kicked = self.beat.struck().is_some();
            self.breath = 0.0;
        }
        if heard.is_none() && !self.lit {
            return;
        }
        if heard.is_some() {
            self.played += dt;
            if self.blend >= 1.0
                && (self.played > SCENE_MOST || (kicked && self.played > SCENE_LEAST))
            {
                self.next_scene();
            }
        }
        self.blend = (self.blend + dt / BLEND_S).min(1.0);
        let t = smooth(self.blend);
        let (from, to) = (SCENES[self.from], SCENES[self.scene]);
        let look = from.mix(&to, t);
        self.time += dt;
        self.hue += look.hue * dt;
        self.echoes = [(from, 1.0 - t), (to, t)].map(|(s, k)| Echo {
            share: s.echo * k,
            zoom: s.echo_zoom,
            mirror: s.mirror,
        });
        if self.echoes.iter().any(|e| e.mirror == Mirror::Fold && e.share > 0.0) {
            self.lay_fold();
        }
        self.warp(dt, &look);
        if heard.is_some()
            && let Some(strength) = self.beat.struck()
        {
            self.fling(strength, &look);
        }
        self.fly(dt, &look);
        if let Some(sound) = heard {
            let peak = sound.wave.iter().fold(0.0f32, |m, s| m.max(s.abs()));
            self.peak = peak.max(self.peak * (-dt / PEAK_S).exp()).max(PEAK_LEAST);
            self.ring(sound.wave, dt, &look);
            if t < 1.0 {
                self.draw(&from, sound, 1.0 - t);
            }
            if t > 0.0 {
                self.draw(&to, sound, t);
            }
        }
        self.changed = true;
    }

    /// Something still shows: keep repainting.
    pub fn active(&self) -> bool {
        self.lit
    }

    /// The scenes there are, and the `i`th played from now on, blended
    /// into from none (frames to look at).
    #[cfg(test)]
    pub const SCENES: usize = SCENES.len();
    #[cfg(test)]
    pub fn play_scene(&mut self, i: usize) {
        self.scene = i;
        self.from = i;
        self.blend = 1.0;
        self.played = f32::MIN;
    }

    /// Another scene than the one playing, blended into from it: the next
    /// of a round of the others in a random order, a new round once it is
    /// done (picked at random each time, two scenes came back in turn).
    fn next_scene(&mut self) {
        if self.round.is_empty() {
            self.round = (0..SCENES.len()).filter(|&i| i != self.scene).collect();
            self.rng.shuffle(&mut self.round);
        }
        let Some(next) = self.round.pop() else {
            return;
        };
        self.from = self.scene;
        self.scene = next;
        self.blend = 0.0;
        self.played = 0.0;
    }

    /// The middle the picture moves about and the shapes are drawn round,
    /// in pixels.
    fn middle(&self) -> (f32, f32) {
        (self.width as f32 / 2.0, self.height as f32 / 2.0)
    }

    /// The picture moved by `dt` seconds' worth of `look` and dimmed: each
    /// pixel of the new one takes the old one's colour where it came from
    /// (sampled between four pixels), that place worked out at the cells'
    /// corners and spread between them.
    fn warp(&mut self, dt: f32, look: &Scene) {
        let (w, h) = (self.width, self.height);
        let half = h as f32 / 2.0;
        let t = self.time;
        let (cx, cy) = self.middle();
        let aspect = w as f32 / h as f32;
        let lens = look.lens(aspect);
        let across = half * lens;
        let reach = (aspect / lens).sqrt();
        let zoom = self.zoom(look);
        let ripple = look.ripple * (0.3 + 0.7 * self.beat.pulse.bass) * dt;
        let stir = look.stir * dt;
        let drift = look.drift * dt;
        let (nx, ny) = ((w - 1) / CELL + 2, (h - 1) / CELL + 2);
        self.mesh.clear();
        for gy in 0..ny {
            let py = ((gy * CELL) as f32 + 0.5 - cy) / half;
            for gx in 0..nx {
                let px = ((gx * CELL) as f32 + 0.5 - cx) / across;
                let rx = px + ripple * (py * RIPPLE_K + t * RIPPLE_HZ * TAU).sin();
                let ry = py + ripple * (px * RIPPLE_K * 0.7 + t * RIPPLE_HZ * 1.3 * TAU).sin();
                let r = (px * px + py * py).sqrt();
                let grow = look.grow(zoom, r, reach);
                let (sn, cs) = (-look.turn(r) * dt).sin_cos();
                let mut sx = (rx * cs - ry * sn) * (-(grow + look.stretch.x) * dt).exp();
                let mut sy = (rx * sn + ry * cs) * (-(grow + look.stretch.y) * dt).exp();
                if stir > 0.0 {
                    let (ux, uy) = stirred(px, py, t);
                    sx += stir * ux;
                    sy += stir * uy;
                }
                self.mesh.push([
                    (sx - drift.x) * across + cx - 0.5,
                    (sy - drift.y) * half + cy - 0.5,
                ]);
            }
        }
        let dim = 0.5f32.powf(dt / look.half_s.max(0.01));
        let cut = CUT * dt;
        let mut lit = false;
        self.row.resize(nx, [0.0; 2]);
        let cell = CELL as f32;
        for (y, out_row) in self.scratch.chunks_mut(w).enumerate() {
            let (gy, fy) = (y / CELL, (y % CELL) as f32 / cell);
            let (above, below) = (
                &self.mesh[gy * nx..][..nx],
                &self.mesh[(gy + 1) * nx..][..nx],
            );
            for ((r, a), b) in self.row.iter_mut().zip(above).zip(below) {
                *r = [a[0] + (b[0] - a[0]) * fy, a[1] + (b[1] - a[1]) * fy];
            }
            for (x, out) in out_row.iter_mut().enumerate() {
                let (gx, fx) = (x / CELL, (x % CELL) as f32 / cell);
                let (a, b) = (self.row[gx], self.row[gx + 1]);
                let mut p = sample(
                    &self.pixels,
                    w,
                    h,
                    a[0] + (b[0] - a[0]) * fx,
                    a[1] + (b[1] - a[1]) * fx,
                );
                if p[3] > 0.0 {
                    // Dimmed, the colour kept.
                    let left = (p[3] * dim - cut).max(0.0);
                    let f = left / p[3];
                    for c in &mut p {
                        *c *= f;
                    }
                    lit |= left > 0.0;
                }
                *out = p;
            }
        }
        std::mem::swap(&mut self.pixels, &mut self.scratch);
        self.lit = lit;
    }

    /// The growth a second with the beat in it.
    fn zoom(&self, look: &Scene) -> f32 {
        look.zoom + KICK_ZOOM * self.beat.kick() - self.breath
    }

    /// The kaleidoscope's map: the angle about the middle folded into half
    /// a sector, in the round scenes' space.
    fn lay_fold(&mut self) {
        let (w, h) = (self.width, self.height);
        if self.folded == (w, h) {
            return;
        }
        self.folded = (w, h);
        let half = h as f32 / 2.0;
        let (cx, cy) = self.middle();
        let across = half * (w as f32 / h as f32 / ROUND).max(1.0);
        let sector = TAU / SECTORS as f32;
        self.fold.clear();
        for y in 0..h {
            for x in 0..w {
                let p = Vec2::new((x as f32 + 0.5 - cx) / across, (y as f32 + 0.5 - cy) / half);
                let a = (p.angle() + sector / 2.0).rem_euclid(sector) - sector / 2.0;
                let q = Vec2::angled(a.abs()) * p.length();
                self.fold.push([q.x * across + cx - 0.5, q.y * half + cy - 0.5]);
            }
        }
    }

    /// The tunnel's rings moved on with the picture, and another born on a
    /// beat or once the last is far enough.
    fn ring(&mut self, wave: &[f32], dt: f32, look: &Scene) {
        let plays = [self.from, self.scene].map(|i| SCENES[i].shape == Shape::Ring);
        if wave.is_empty() || plays == [false; 2] || (!plays[1] && self.blend >= 1.0) {
            self.rings.clear();
            self.ringless = RING_S;
            return;
        }
        let aspect = self.width as f32 / self.height as f32;
        let reach = (aspect / look.lens(aspect)).sqrt();
        let zoom = self.zoom(look);
        for ring in &mut self.rings {
            ring.r *= (look.grow(zoom, ring.r, reach) * dt).exp();
            ring.spin += look.turn(ring.r) * dt;
        }
        self.rings.retain(|r| r.r < RING_TO);
        self.ringless += dt;
        let struck = self.beat.struck().filter(|_| self.ringless >= RING_GAP_S);
        if struck.is_none() && self.ringless < RING_S {
            return;
        }
        self.ringless = 0.0;
        let n = wave.len();
        // The last tenth of the wave blends into its start, so the ring
        // closes; the samples of a point averaged, or metal tears it.
        let at = |f: f32| {
            let i = ((f * n as f32) as usize).min(n - 1);
            let part = &wave[i..(i + (n / 50).max(1)).min(n)];
            part.iter().sum::<f32>() / part.len() as f32 / self.peak
        };
        let wave = (0..RING_POINTS)
            .map(|i| {
                let f = i as f32 / RING_POINTS as f32;
                let k = 0.5 - 0.5 * (PI * (f / 0.15).min(1.0)).cos();
                at((f + 1.0) / 1.15) * (1.0 - k) + at(f / 1.15) * k
            })
            .collect();
        self.rings.push(Ring {
            r: RING_FROM,
            wave,
            place: self.rng.unit(),
            spin: TAU * self.rng.unit(),
            light: RING_LIGHT + RING_BEAT * struck.unwrap_or(0.0),
        });
    }

    /// Sparks flung out by a beat of `strength`: from about the eye of a
    /// round scene, else from about the middle all across.
    fn fling(&mut self, strength: f32, look: &Scene) {
        let aspect = self.width as f32 / self.height as f32;
        let lens = look.lens(aspect);
        // Fewer where there is little room for them.
        let room = (self.height as f32 / 80.0).min(1.0);
        let most = (SPARKS * strength.clamp(0.3, 1.0) * room) as usize;
        for _ in 0..most.min(MOST_SPARKS.saturating_sub(self.sparks.len())) {
            let a = TAU * self.rng.unit();
            let r = self.rng.between(0.12, 0.5);
            let across = lens * (1.0 - look.wide) * aspect * self.rng.between(-0.9, 0.9);
            self.sparks.push(Spark {
                at: Vec2::new(a.cos() * r * lens + across, a.sin() * r),
                place: self.rng.unit(),
                age: 0.0,
                share: self.rng.between(0.5, 1.0),
            });
        }
    }

    /// The sparks moved on ahead of the picture and drawn on it, each a
    /// streak as long as its way.
    fn fly(&mut self, dt: f32, look: &Scene) {
        if self.sparks.is_empty() {
            return;
        }
        let (w, h) = (self.width, self.height);
        let half = h as f32 / 2.0;
        let (cx, cy) = self.middle();
        let aspect = w as f32 / h as f32;
        let lens = look.lens(aspect);
        let reach = (aspect / lens).sqrt();
        let zoom = self.zoom(look);
        let ink = Ink {
            flare: 0.25,
            light: 1.0,
            weight: SPARK_LIGHT,
            ..self.ink(1.0)
        };
        let mut sparks = std::mem::take(&mut self.sparks);
        for s in &mut sparks {
            let from = s.at;
            let p = Vec2::new(s.at.x / lens, s.at.y);
            let r = p.length();
            let grow = look.grow(zoom, r, reach).max(SPARK_LEAST);
            let grow = (look.stretch + Vec2::splat(grow)) * SPARK_AHEAD * dt;
            let (sn, cs) = (look.turn(r) * SPARK_AHEAD * dt).sin_cos();
            let q = Vec2::new(p.x * cs - p.y * sn, p.x * sn + p.y * cs) 
                * Vec2::new(grow.x.exp(), grow.y.exp());
            s.at = Vec2::new(q.x * lens, q.y);
            s.age += dt;
            let left = (1.0 - s.age / (SPARK_S * s.share)).max(0.0);
            let ink = Ink {
                weight: ink.weight * left.sqrt() * s.share,
                ..ink
            };
            let way = [from, s.at].map(|p| (cx + p.x * half, cy + p.y * half, 1.0, s.place));
            self.stroke(&way, &ink, 1.0);
        }
        sparks.retain(|s| {
            s.age < SPARK_S * s.share && s.at.y.abs() < 1.1 && s.at.x.abs() < aspect * 1.05
        });
        self.sparks = sparks;
        self.lit = true;
    }

    /// What the sound is drawn with now, its light `share` of the whole.
    fn ink(&self, share: f32) -> Ink {
        let light = ((self.beat.pulse.level - 0.1) / 0.8).clamp(0.0, 1.0);
        Ink {
            colours: palette::visual_for(crate::settings::Visual::Vortex),
            bright: palette::text_bright(),
            flare: self.beat.kick() * 0.3,
            light,
            weight: GAIN * (0.25 + 0.75 * light) * share,
            hue: self.hue,
        }
    }

    /// The sound as `look`'s shape, its light `share` of the whole (two
    /// shapes share it while the scenes blend).
    fn draw(&mut self, look: &Scene, sound: Sound<'_>, share: f32) {
        let (w, h) = (self.width, self.height);
        let wave = sound.wave;
        if wave.is_empty() || w < 2 {
            return;
        }
        let ink = self.ink(share);
        let mid = h as f32 / 2.0;
        // The channels, as shares of their peak.
        let norm = 1.0 / self.peak;
        let side = sound.side.filter(|s| s.len() == wave.len());
        let left = |i: usize| (wave[i] + side.map_or(0.0, |s| s[i])) * norm;
        let right = |i: usize| (wave[i] - side.map_or(0.0, |s| s[i])) * norm;
        let (cx, cy) = self.middle();
        let half = mid;
        let across = half * look.lens(w as f32 / h as f32);
        let n = wave.len();
        // The wave at `f` (0 to 1 of it), the samples within `span` of the
        // wave averaged: at each point's own sample, metal tore a round
        // shape to shreds.
        let soft = |f: f32, span: f32| {
            let from = ((f - span / 2.0).max(0.0) * n as f32) as usize;
            let to = (((f + span / 2.0) * n as f32) as usize).clamp(from + 1, n.max(from + 1));
            let (from, to) = (from.min(n - 1), to.min(n));
            wave[from..to].iter().sum::<f32>() / (to - from) as f32 * norm
        };
        match look.shape {
            Shape::Line => {
                self.line(|i| wave[i], n, mid, 1.0, WAVE_HEIGHT * mid, &ink);
            }
            Shape::Lines => {
                let ink = Ink {
                    weight: ink.weight * 0.7,
                    ..ink
                };
                let swing = 0.3 * mid * self.peak;
                self.line(|i| left(i) * 0.5, n, mid * 0.6, 1.0, swing, &ink);
                self.line(|i| right(i) * 0.5, n, mid * 1.4, -1.0, swing, &ink);
            }
            Shape::Ring => {
                let rings = std::mem::take(&mut self.rings);
                for ring in &rings {
                    let line: Vec<_> = (0..=RING_POINTS)
                        .map(|i| {
                            let s = ring.wave[i % RING_POINTS];
                            let f = i as f32 / RING_POINTS as f32;
                            let r = ring.r * (1.0 + RING_SWING * s);
                            let a = TAU * f + ring.spin;
                            // A shade or two about the ring's own.
                            let place = ring.place + 0.35 * (2.0 * f - 1.0).abs();
                            (cx + r * a.cos() * across, cy + r * a.sin() * half, s, place)
                        })
                        .collect();
                    // Out of the dark in the middle; outside, where it
                    // passes a pixel sooner, more light at once.
                    let light = ring.light * ((ring.r / 0.3).min(1.0) * (0.35 + 0.4 * ring.r));
                    self.stroke(&line, &ink, light);
                }
                self.rings = rings;
            }
            Shape::Arms => {
                let long = (ARM_TO / EYE).ln();
                let steps = ((ARM_TO * across * 0.8) as usize).clamp(24, 400);
                let spin = self.time * ARM_TURN;
                for k in 0..ARMS {
                    let share = k as f32 / ARMS as f32;
                    let arm: Vec<_> = (0..=steps)
                        .map(|j| {
                            let f = j as f32 / steps as f32;
                            // Evenly along it, more or less, not in the
                            // angle: the outer turns are the long ones.
                            let r = EYE + (ARM_TO - EYE) * f.powf(1.4);
                            let u = (r / EYE).ln();
                            let s = soft((share + f / ARMS as f32).min(1.0), 0.006);
                            let r = r * (1.0 + ARM_SWING * s);
                            let a = spin + TAU * share - ARM_WIND * u;
                            let place = 1.3 * share + 0.6 * u / long;
                            (cx + r * a.cos() * across, cy + r * a.sin() * half, s, place)
                        })
                        .collect();
                    // Fading outwards.
                    for (i, part) in arm.chunks(16).enumerate() {
                        let from = i * 16;
                        let f = from as f32 / steps as f32;
                        let end = (from + part.len()).min(steps);
                        self.stroke(&arm[from..=end], &ink, STEP_LIGHT * 4.0 * (1.0 - 0.7 * f));
                    }
                }
            }
            Shape::Petals => {
                let strings = SECTORS * 2;
                let long = w as f32 / 2.0 / across;
                let steps = ((long * across * 0.7) as usize).clamp(16, 300);
                let spin = self.time * PETAL_TURN;
                for k in 0..strings {
                    let share = k as f32 / strings as f32;
                    let string: Vec<_> = (0..=steps)
                        .map(|j| {
                            let f = j as f32 / steps as f32;
                            let r = 0.04 + long * f;
                            // Each the whole wave: they are one string seen
                            // in the mirrors.
                            let s = soft(f, 0.015);
                            let a = TAU * share + spin + PETAL_SWING * s + 0.5 * f;
                            (cx + r * a.cos() * across, cy + r * a.sin() * half, s, f)
                        })
                        .collect();
                    // Fainter where they all meet: a white blot there.
                    for (i, part) in string.chunks(8).enumerate() {
                        let from = i * 8;
                        let f = (from + 4) as f32 / steps as f32;
                        let end = (from + part.len()).min(steps);
                        let light = STEP_LIGHT * 2.3 * (0.12 + f * 2.5).min(1.0);
                        self.stroke(&string[from..=end], &ink, light);
                    }
                }
            }
            Shape::Rays => {
                // Each ray a stretch of the wave, as long as its peak.
                let blades = look.whirl != 0.0;
                let rays = if blades { BLADES } else { RAYS };
                let turn = if blades { look.whirl * 0.8 } else { 0.3 };
                let light = if blades { RAY_LIGHT * 1.8 } else { RAY_LIGHT };
                let spin = self.time * turn;
                let stretch = (n / rays).max(1);
                for k in 0..rays {
                    let from = (k * n / rays).min(n - 1);
                    let peak = (from..(from + stretch).min(n))
                        .map(|i| left(i).abs().max(right(i).abs()))
                        .fold(0.0f32, f32::max)
                        .min(1.5);
                    let share = k as f32 / rays as f32;
                    let (r0, r1) = (RAY_FROM, RAY_FROM + RAY_LONG * peak.sqrt());
                    let steps = (((r1 - r0) * across / 4.0) as usize).max(1);
                    let ray: Vec<_> = (0..=steps)
                        .map(|j| {
                            let r = r0 + (r1 - r0) * j as f32 / steps as f32;
                            let place = (2.0 * share - 1.0).abs();
                            let bend = RAY_BEND * look.whirl * (r / r0).ln();
                            let (sn, cs) = (TAU * share + spin - bend).sin_cos();
                            (cx + r * cs * across, cy + r * sn * half, peak, place)
                        })
                        .collect();
                    self.stroke(&ray, &ink, light);
                }
            }
        }
        self.lit = true;
    }

    /// A wave on a carrier across, a column a pixel: from the column
    /// before's height to this one's, the light spread along the run, a
    /// pixel wide. `at(i)` is the `i`th of `n` samples; the carrier runs
    /// about `base`, turned over by `turn` (1 or -1).
    fn line(
        &mut self,
        at: impl Fn(usize) -> f32,
        n: usize,
        base: f32,
        turn: f32,
        swing: f32,
        ink: &Ink,
    ) {
        let (w, h) = (self.width, self.height);
        let mid = h as f32 / 2.0;
        let mut last = None;
        for x in 0..w {
            let s = at(x * n / w).clamp(-1.0, 1.0);
            let place = x as f32 / (w - 1) as f32;
            let carrier = (TAU * (CARRIER_WAVES * place - CARRIER_HZ * self.time)).sin();
            let y = base + turn * CARRIER * mid * carrier - s * swing;
            let rgb = ink.rgb(s, place);
            let from = last.unwrap_or(y);
            let steps = ((y - from).abs().ceil() as usize).max(1);
            let k = ink.weight / steps as f32;
            for j in 0..steps {
                let yy = from + (y - from) * (j as f32 + 0.5) / steps as f32;
                splat(&mut self.pixels, w, h, x as f32, yy - 0.5, rgb, k);
            }
            last = Some(y);
        }
    }

    /// Lines through `points` (x and y in pixels, the sample's swing, the
    /// colour's place), a pixel of them leaving `light` times the ink's
    /// weight, a step longer than `RUN` no more than one of it.
    fn stroke(&mut self, points: &[(f32, f32, f32, f32)], ink: &Ink, light: f32) {
        let (w, h) = (self.width, self.height);
        let most = (w + h) as f32;
        for pair in points.windows(2) {
            let (x0, y0, _, _) = pair[0];
            let (x1, y1, s, place) = pair[1];
            let rgb = ink.rgb(s, place);
            let span = (x1 - x0).abs().max((y1 - y0).abs()).min(most);
            let steps = (span.ceil() as usize).max(1);
            let k = ink.weight * light * span.min(RUN) / steps as f32;
            for j in 0..steps {
                let f = (j as f32 + 0.5) / steps as f32;
                splat(
                    &mut self.pixels,
                    w,
                    h,
                    x0 + (x1 - x0) * f - 0.5,
                    y0 + (y1 - y0) * f - 0.5,
                    rgb,
                    k,
                );
            }
        }
    }

    /// The picture as shown: with the echoes mixed in.
    fn shown(&self) -> Cow<'_, [[f32; 4]]> {
        let (w, h) = (self.width, self.height);
        let echoes: Vec<Echo> = self
            .echoes
            .iter()
            .copied()
            .filter(|e| e.share > 0.001)
            .collect();
        if echoes.is_empty() {
            return Cow::Borrowed(&self.pixels);
        }
        let keep = 1.0 - echoes.iter().map(|e| e.share).sum::<f32>();
        let (mx, my) = (w as f32 / 2.0, h as f32 / 2.0);
        let mut out = Vec::with_capacity(w * h);
        for y in 0..h {
            for x in 0..w {
                let mut p = self.pixels[y * w + x].map(|c| c * keep);
                for e in &echoes {
                    let (mut fx, mut fy) = (x as f32, y as f32);
                    if matches!(e.mirror, Mirror::Across | Mirror::Both) {
                        fx = (w - 1) as f32 - fx;
                    }
                    if matches!(e.mirror, Mirror::Down | Mirror::Both) {
                        fy = (h - 1) as f32 - fy;
                    }
                    let mut ex = (fx + 0.5 - mx) / e.zoom + mx - 0.5;
                    let mut ey = (fy + 0.5 - my) / e.zoom + my - 0.5;
                    if e.mirror == Mirror::Fold
                        && let Some(&[x, y]) = self.fold.get(y * w + x)
                    {
                        (ex, ey) = (x, y);
                    }
                    let q = sample(&self.pixels, w, h, ex, ey);
                    for (c, q) in p.iter_mut().zip(q) {
                        *c += q * e.share;
                    }
                }
                out.push(p);
            }
        }
        Cow::Owned(out)
    }

    pub fn paint(&mut self, painter: &Painter, rect: Rect) {
        let (w, h) = (self.width, self.height);
        if w == 0 || h == 0 {
            return;
        }
        let ground = palette::list_bg();
        if self.changed || self.texture.is_none() || self.ground != ground {
            let image = developed(&self.shown(), w, h, ground, palette::text_bright());
            match &mut self.texture {
                Some(t) => t.set(image, TextureOptions::LINEAR),
                None => {
                    self.texture = Some(painter.ctx().load_texture(
                        "vortex",
                        image,
                        TextureOptions::LINEAR,
                    ));
                }
            }
            self.changed = false;
            self.ground = ground;
        }
        if let Some(t) = &self.texture {
            let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            painter.image(t.id(), rect, uv, Color32::WHITE);
        }
    }
}

/// The picture `shown` as it is seen over `ground`: with a glow about its
/// lights, dense light covering the ground by and by and turning to
/// `bright` (cut off at full, it lay in flat blots).
fn developed(
    shown: &[[f32; 4]],
    w: usize,
    h: usize,
    ground: Color32,
    bright: Color32,
) -> ColorImage {
    let mut image = ColorImage::filled([w, h], ground);
    let (bloom, bw, bh) = bloomed(shown, w, h);
    let of = |c: Color32| [c.r(), c.g(), c.b()].map(f32::from);
    let (ground, bright) = (of(ground), of(bright));
    // Where a pixel lies between those of the glow.
    let between = |i: usize, n: usize| {
        let f = ((i as f32 + 0.5) / SHRINK as f32 - 0.5).clamp(0.0, (n - 1) as f32);
        let i = f as usize;
        (i, (i + 1).min(n - 1), f - i as f32)
    };
    let columns: Vec<_> = (0..w).map(|x| between(x, bw)).collect();
    let mut row = vec![[0.0f32; 4]; bw];
    for (y, (out, line)) in image.pixels.chunks_mut(w).zip(shown.chunks(w)).enumerate() {
        let (above, below, t) = between(y, bh);
        for (x, r) in row.iter_mut().enumerate() {
            let (a, b) = (bloom[above * bw + x], bloom[below * bw + x]);
            *r = std::array::from_fn(|i| (a[i] + (b[i] - a[i]) * t) * BLOOM);
        }
        for ((out, p), &(l, r, t)) in out.iter_mut().zip(line).zip(&columns) {
            let (a, b) = (row[l], row[r]);
            let p: [f32; 4] = std::array::from_fn(|i| p[i] + a[i] + (b[i] - a[i]) * t);
            let light = p[3];
            if light <= 0.002 {
                continue;
            }
            // About 1 - e^-1.5l.
            let x = 1.5 * light;
            let cover = 1.0 - 1.0 / (1.0 + x + 0.48 * x * x + 0.235 * x * x * x);
            let hot = ((light - 0.9) / 3.0).clamp(0.0, 0.75);
            let c = |i: usize| {
                let own = p[i] / light * 255.0;
                let own = own + (bright[i] - own) * hot;
                (ground[i] + (own - ground[i]) * cover + 0.5).clamp(0.0, 255.0) as u8
            };
            *out = Color32::from_rgb(c(0), c(1), c(2));
        }
    }
    image
}

/// The picture shrunk `SHRINK` times and blurred, and its width and
/// height.
fn bloomed(shown: &[[f32; 4]], w: usize, h: usize) -> (Vec<[f32; 4]>, usize, usize) {
    let (bw, bh) = (w.div_ceil(SHRINK), h.div_ceil(SHRINK));
    let mut small = vec![[0.0f32; 4]; bw * bh];
    for (y, line) in shown.chunks(w).enumerate() {
        let out = &mut small[y / SHRINK * bw..][..bw];
        for (p, out) in line.chunks(SHRINK).zip(out) {
            for p in p {
                for (o, p) in out.iter_mut().zip(p) {
                    *o += p / (SHRINK * SHRINK) as f32;
                }
            }
        }
    }
    let mut other = small.clone();
    for _ in 0..2 {
        blur(&small, &mut other, bw, bh, 1, bw);
        blur(&other, &mut small, bh, bw, bw, 1);
    }
    (small, bw, bh)
}

/// `from` averaged over `BLUR` either way along its lines of `n`, `step`
/// apart, `lines` of them `next` apart; nothing outside it.
fn blur(from: &[[f32; 4]], to: &mut [[f32; 4]], n: usize, lines: usize, step: usize, next: usize) {
    let part = 1.0 / (2 * BLUR + 1) as f32;
    for line in 0..lines {
        let at = |i: usize| line * next + i * step;
        for i in 0..n {
            let mut sum = [0.0f32; 4];
            for j in i.saturating_sub(BLUR)..=(i + BLUR).min(n - 1) {
                for (s, p) in sum.iter_mut().zip(&from[at(j)]) {
                    *s += p;
                }
            }
            to[at(i)] = sum.map(|s| s * part);
        }
    }
}

/// 0 to 1 eased in and out.
fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The stir at (`px`, `py`) (half heights from the middle) at `t`:
/// MilkDrop's warp, four sines running across at their own speeds.
fn stirred(px: f32, py: f32, t: f32) -> (f32, f32) {
    let k = STIR_K;
    let x = (t * 0.333 + k * (px - py * 0.7)).sin()
        + (t * 0.753 - k * 1.4 * (px * 0.8 - py * 1.2)).cos();
    let y = (t * 0.375 - k * (px * 0.9 + py * 1.1)).cos()
        + (t * 0.825 + k * 1.4 * (px * 1.3 + py * 0.6)).sin();
    (x, y)
}

/// The picture's pixels for a display of `size` points: the display's
/// shape, within `PIXELS` and `MAX_WIDTH`.
fn pixels_for(size: Vec2) -> (usize, usize) {
    if size.x < 1.0 || size.y < 1.0 {
        return (0, 0);
    }
    let scale = (PIXELS / (size.x * size.y))
        .sqrt()
        .min(MAX_WIDTH / size.x)
        .min(1.0);
    (
        (size.x * scale).round().max(1.0) as usize,
        (size.y * scale).round().max(1.0) as usize,
    )
}

/// The picture at (`fx`, `fy`), between the four pixels round it; nothing
/// outside it.
fn sample(pixels: &[[f32; 4]], w: usize, h: usize, fx: f32, fy: f32) -> [f32; 4] {
    if !(fx > -1.0 && fy > -1.0 && fx < w as f32 && fy < h as f32) {
        return [0.0; 4];
    }
    let (x0, y0) = (fx.floor(), fy.floor());
    let (tx, ty) = (fx - x0, fy - y0);
    let (x0, y0) = (x0 as isize, y0 as isize);
    let at = |x: isize, y: isize| {
        if x < 0 || y < 0 || x >= w as isize || y >= h as isize {
            [0.0; 4]
        } else {
            pixels[y as usize * w + x as usize]
        }
    };
    let (a, b, c, d) = (
        at(x0, y0),
        at(x0 + 1, y0),
        at(x0, y0 + 1),
        at(x0 + 1, y0 + 1),
    );
    let mut out = [0.0; 4];
    for (i, o) in out.iter_mut().enumerate() {
        *o = (a[i] * (1.0 - tx) + b[i] * tx) * (1.0 - ty) + (c[i] * (1.0 - tx) + d[i] * tx) * ty;
    }
    out
}

/// `k` of `rgb` added at (`x`, `y`), shared between the four pixels about
/// it.
fn splat(pixels: &mut [[f32; 4]], w: usize, h: usize, x: f32, y: f32, rgb: [f32; 3], k: f32) {
    if !(x > -1.0 && y > -1.0 && x < w as f32 && y < h as f32) {
        return;
    }
    let (x0, y0) = (x.floor(), y.floor());
    let (tx, ty) = (x - x0, y - y0);
    let (x0, y0) = (x0 as isize, y0 as isize);
    for (dx, sx) in [(0, 1.0 - tx), (1, tx)] {
        for (dy, sy) in [(0, 1.0 - ty), (1, ty)] {
            let (px, py) = (x0 + dx, y0 + dy);
            let share = sx * sy;
            if px < 0 || py < 0 || px >= w as isize || py >= h as isize || share <= 0.0 {
                continue;
            }
            let p = &mut pixels[py as usize * w + px as usize];
            let k = k * share;
            p[0] += rgb[0] * k;
            p[1] += rgb[1] * k;
            p[2] += rgb[2] * k;
            p[3] += k;
        }
    }
}

impl scene::Scene for Vortex {
    fn stereo(&self) -> bool {
        true
    }

    fn hear(&mut self, sound: &scene::Sound, size: Vec2) {
        let heard = sound.heard.and_then(|(_, h)| {
            sound.last(((h.rate as f32 * WAVE_S) as usize).max(16))
        });
        let heard = heard.map(|(wave, side)| Sound { wave, side });
        self.beat.hear(sound);
        self.feed(heard, sound.clock.moved(), sound.clock.dt_heard, size);
    }

    fn paint(&mut self, painter: &Painter, rect: Rect) {
        Vortex::paint(self, painter, rect)
    }

    fn active(&self) -> bool {
        Vortex::active(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::analysis::{BeatInfo, Pulse};
    use egui::vec2;

    fn sound(wave: &[f32]) -> Option<Sound<'_>> {
        Some(Sound { wave, side: None })
    }

    #[test]
    fn the_picture_fits_the_display() {
        assert_eq!(pixels_for(vec2(200.0, 60.0)), (200, 60));
        let (w, h) = pixels_for(vec2(700.0, 118.0));
        assert!((w * h) as f32 <= PIXELS * 1.01, "{w}x{h}");
        assert!((w as f32 / h as f32 - 700.0 / 118.0).abs() < 0.1);
        let (w, _) = pixels_for(vec2(4000.0, 20.0));
        assert!(w as f32 <= MAX_WIDTH);
        assert_eq!(pixels_for(vec2(0.0, 50.0)), (0, 0));
    }

    #[test]
    fn a_wave_leaves_a_trail_that_fades_out() {
        let mut v = Vortex::new();
        v.play_scene(1);
        let size = vec2(200.0, 60.0);
        let flat = vec![0.0; 1000];
        // Nothing new heard: nothing drawn.
        v.feed(sound(&flat), false, 0.02, size);
        assert!(!v.active());
        // A flat wave lights a thin line within the carrier's reach of the
        // middle, and nothing else.
        v.feed(sound(&flat), true, 0.02, size);
        assert!(v.active());
        let lit_rows = |v: &Vortex, x: usize| -> Vec<usize> {
            (0..v.height)
                .filter(|&y| v.pixels[y * v.width + x][3] > 0.0)
                .collect()
        };
        let rows = lit_rows(&v, 100);
        assert!(!rows.is_empty() && rows.len() <= 3, "{rows:?}");
        let reach = (CARRIER * 30.0) as usize + 2;
        assert!(rows.iter().all(|&y| y.abs_diff(30) <= reach), "{rows:?}");
        // Half a second on: the line has run on its carrier and its trail
        // flown outwards: many rows lit.
        for _ in 0..25 {
            v.feed(sound(&flat), true, 0.02, size);
        }
        let rows = lit_rows(&v, 100);
        assert!(rows.len() >= 8, "{rows:?}");
        // Paused, the picture stands.
        let before = v.pixels.clone();
        v.feed(sound(&flat), false, 0.02, size);
        assert_eq!(v.pixels, before);
        // Stopped, it fades until nothing is left.
        let light = |v: &Vortex| v.pixels.iter().map(|p| p[3]).sum::<f32>();
        let lit = light(&v);
        for _ in 0..50 {
            v.feed(None, true, 0.02, size);
        }
        assert!(light(&v) < lit / 2.0);
        for _ in 0..400 {
            v.feed(None, true, 0.02, size);
        }
        assert!(!v.active());
    }

    #[test]
    fn a_beat_kicks() {
        let mut v = Vortex::new();
        let size = vec2(200.0, 60.0);
        let flat = vec![0.0; 1000];
        for _ in 0..20 {
            v.feed(sound(&flat), true, 0.02, size);
        }
        assert_eq!(v.beat.kick(), 0.0);
        v.beat.pulse = Pulse::beat(0.9);
        v.feed(sound(&flat), true, 0.02, size);
        assert!(v.beat.kick() > 0.0);
    }

    /// A sine of `hz` cycles in the wave, at `amp`.
    fn tone(n: usize, hz: f32, amp: f32) -> Vec<f32> {
        (0..n)
            .map(|i| amp * (TAU * hz * i as f32 / n as f32).sin())
            .collect()
    }

    #[test]
    fn every_scene_draws_and_fades() {
        let size = vec2(300.0, 80.0);
        let wave = tone(1200, 7.0, 0.5);
        let side = tone(1200, 3.0, 0.1);
        for (i, scene) in SCENES.iter().enumerate() {
            // A smaller echo would frame the picture with its edges.
            assert!(scene.echo_zoom >= 1.0, "scene {i}");
            let whole = scene.mirror == Mirror::Fold;
            assert!((0.0..=0.5).contains(&scene.echo) || whole, "scene {i}");
            let mut v = Vortex::new();
            v.scene = i;
            v.from = i;
            for _ in 0..100 {
                let s = Sound {
                    wave: &wave,
                    side: Some(&side),
                };
                v.feed(Some(s), true, 0.02, size);
            }
            let lit = v.pixels.iter().filter(|p| p[3] > 0.01).count();
            assert!(lit > 300, "scene {i} ({:?}) lit {lit}", scene.shape);
            assert!(
                v.pixels.iter().flatten().all(|c| c.is_finite()),
                "scene {i}"
            );
            for _ in 0..600 {
                v.feed(None, true, 0.02, size);
            }
            assert!(!v.active(), "scene {i} still lit");
        }
    }

    /// The tempo sure: the vortex draws in towards a beat, surges out on
    /// it, and a scene past `SCENE_LEAST` gives way on every fourth.
    #[test]
    fn the_vortex_breathes_with_the_beats_of_the_bar() {
        let mut v = Vortex::new();
        let size = vec2(200.0, 60.0);
        let wave = tone(1000, 5.0, 0.4);
        let mut changes = Vec::new();
        // A beat every 25 frames (120 a minute), the phase running between.
        for frame in 0..2500usize {
            let struck = frame % 25 == 0;
            v.beat.rhythm = BeatInfo {
                bpm: 120.0,
                locked: true,
                phase: (frame % 25) as f32 / 25.0,
                count: (frame / 25) as u32,
                struck,
                hit: struck.then_some(0.9),
                ..BeatInfo::default()
            };
            let before = v.scene;
            v.feed(sound(&wave), true, 0.02, size);
            if frame % 25 == 24 {
                assert!(v.breath > 0.4 * BREATH && v.beat.kick() < 0.2, "{frame}: {} {}", v.breath, v.beat.kick());
            }
            if struck {
                assert!(v.breath == 0.0 && v.beat.kick() >= 0.9, "{frame}");
            }
            if v.scene != before {
                changes.push(frame);
            }
        }
        assert!(!changes.is_empty());
        assert!(changes.iter().all(|f| f % 100 == 0), "{changes:?}");
        // Not sure: no breath.
        v.beat.rhythm = BeatInfo::default();
        v.feed(sound(&wave), true, 0.02, size);
        assert_eq!(v.breath, 0.0);
    }

    #[test]
    fn scenes_follow_one_another_on_the_beats() {
        let mut v = Vortex::new();
        let size = vec2(200.0, 60.0);
        let wave = tone(1000, 5.0, 0.4);
        let mut seen = vec![0];
        let mut changes = Vec::new();
        // Two minutes at 50 frames a second, a beat every half second.
        for frame in 0..6000 {
            v.beat.pulse = if frame % 25 == 0 { Pulse::beat(0.9) } else { Pulse::default() };
            let before = v.scene;
            v.feed(sound(&wave), true, 0.02, size);
            if v.scene != before {
                assert_ne!(v.scene, before);
                assert_eq!(v.from, before);
                changes.push(frame as f32 * 0.02);
                seen.push(v.scene);
            }
        }
        // Not before `SCENE_LEAST`, and on a beat after it.
        assert!(changes.len() >= 4, "{changes:?}");
        let mut last = 0.0;
        for &at in &changes {
            assert!(at - last >= SCENE_LEAST - 0.05, "{changes:?}");
            assert!(at - last <= SCENE_LEAST + 0.6, "{changes:?}");
            last = at;
        }
        seen.sort_unstable();
        seen.dedup();
        assert!(seen.len() >= 3, "{seen:?}");
        // Paused, no time passes for the scene.
        v.beat.pulse = Pulse::default();
        let played = v.played;
        v.feed(sound(&wave), false, 0.02, size);
        assert_eq!(v.played, played);
    }

    /// The scenes come in rounds of the others in a random order: each
    /// once in a round, never the same twice running.
    #[test]
    fn the_scenes_come_in_rounds() {
        let mut v = Vortex::new();
        let others = SCENES.len() - 1;
        let mut order = Vec::new();
        for _ in 0..3 * others {
            let before = v.scene;
            v.next_scene();
            assert_ne!(v.scene, before);
            assert_eq!(v.from, before);
            order.push(v.scene);
        }
        for round in order.chunks(others) {
            let mut seen = round.to_vec();
            seen.sort_unstable();
            seen.dedup();
            assert_eq!(seen.len(), others, "{order:?}");
        }
    }

    #[test]
    fn without_beats_a_scene_lasts_its_most() {
        let mut v = Vortex::new();
        let size = vec2(200.0, 60.0);
        let wave = tone(1000, 5.0, 0.4);
        let mut at = None;
        for frame in 0..2000 {
            v.feed(sound(&wave), true, 0.02, size);
            if v.scene != 0 {
                at = Some(frame as f32 * 0.02);
                break;
            }
        }
        let at = at.expect("no change");
        assert!((at - SCENE_MOST).abs() < 0.1, "{at}");
    }

    #[test]
    fn a_blend_moves_from_one_scene_to_the_next() {
        let a = SCENES[0];
        let b = SCENES[1];
        let m = a.mix(&b, 0.0);
        assert_eq!((m.zoom, m.edge, m.half_s), (a.zoom, a.edge, a.half_s));
        let m = a.mix(&b, 1.0);
        assert_eq!((m.zoom, m.edge, m.half_s), (b.zoom, b.edge, b.half_s));
        let m = a.mix(&b, 0.5);
        assert!((m.zoom - (a.zoom + b.zoom) / 2.0).abs() < 1e-6);
        assert_eq!(smooth(0.0), 0.0);
        assert_eq!(smooth(1.0), 1.0);
        assert!((smooth(0.5) - 0.5).abs() < 1e-6);
    }

    #[test]
    fn the_kaleidoscope_has_one_sector_in_all() {
        let mut v = Vortex::new();
        let size = vec2(300.0, 100.0);
        v.play_scene(SCENES.iter().position(|s| s.mirror == Mirror::Fold).unwrap());
        let wave = tone(1000, 5.0, 0.5);
        for _ in 0..30 {
            v.feed(sound(&wave), true, 0.02, size);
        }
        let shown = v.shown().into_owned();
        let (w, h) = (v.width, v.height);
        let light: f32 = shown.iter().map(|p| p[3]).sum();
        assert!(light > 10.0, "{light}");
        // Left and right, top and bottom alike.
        for y in 0..h {
            for x in 0..w {
                let p = shown[y * w + x];
                for q in [shown[y * w + w - 1 - x], shown[(h - 1 - y) * w + x]] {
                    assert!((p[3] - q[3]).abs() < 0.02, "({x}, {y}): {p:?} {q:?}");
                }
            }
        }
    }

    #[test]
    fn a_beat_sends_a_ring_and_sparks() {
        let mut v = Vortex::new();
        let size = vec2(300.0, 100.0);
        v.play_scene(SCENES.iter().position(|s| s.shape == Shape::Ring).unwrap());
        let wave = tone(1000, 5.0, 0.5);
        for _ in 0..15 {
            v.feed(sound(&wave), true, 0.02, size);
        }
        assert!(v.rings.len() == 1 && v.sparks.is_empty());
        v.beat.pulse = Pulse::beat(0.9);
        v.feed(sound(&wave), true, 0.02, size);
        assert_eq!(v.rings.len(), 2);
        assert!(v.rings[1].light > v.rings[0].light && v.rings[0].r > v.rings[1].r);
        assert!(!v.sparks.is_empty());
        let far = |v: &Vortex| v.sparks.iter().map(|s| s.at.length()).sum::<f32>();
        let before = far(&v);
        v.beat.pulse = Pulse::default();
        v.feed(sound(&wave), true, 0.02, size);
        assert!(far(&v) > before);
        // They burn out, and the rings fly past the corners.
        for _ in 0..400 {
            v.feed(sound(&wave), true, 0.02, size);
        }
        assert!(v.sparks.is_empty());
        assert!(v.rings.len() < 20 && v.rings.iter().all(|r| r.r < RING_TO));
    }

    /// Dense light keeps shades: it does not cover the ground alike.
    #[test]
    fn dense_light_is_no_flat_blot() {
        let ground = Color32::from_rgb(20, 20, 24);
        let seen = |l: f32| {
            let p = [[0.2 * l, 0.4 * l, 1.0 * l, l]; 64];
            developed(&p, 8, 8, ground, Color32::WHITE).pixels[27]
        };
        assert_eq!(developed(&[[0.0; 4]; 64], 8, 8, ground, Color32::WHITE).pixels[27], ground);
        let shades = [0.05, 0.2, 0.6, 1.2, 2.4].map(|l| seen(l).g());
        assert!(shades.windows(2).all(|s| s[1] > s[0] + 5), "{shades:?}");
    }

    #[test]
    fn a_mirrored_echo_makes_the_picture_symmetric() {
        let mut v = Vortex::new();
        let size = vec2(120.0, 40.0);
        let wave = tone(1000, 4.0, 0.5);
        v.feed(sound(&wave), true, 0.02, size);
        // Something only on the left.
        let (w, h) = (v.width, v.height);
        v.pixels.fill([0.0; 4]);
        v.pixels[10 * w + 5] = [1.0, 0.5, 0.2, 1.0];
        v.echoes[0] = Echo {
            share: 0.5,
            zoom: 1.0,
            mirror: Mirror::Across,
        };
        let shown = v.shown();
        for y in 0..h {
            for x in 0..w {
                let (a, b) = (shown[y * w + x], shown[y * w + w - 1 - x]);
                for i in 0..4 {
                    assert!((a[i] - b[i]).abs() < 1e-5, "({x}, {y}): {a:?} {b:?}");
                }
            }
        }
        assert_eq!(shown[10 * w + 5][3], 0.5);
        // Half a turn: the point shows across the middle too.
        v.echoes[0].mirror = Mirror::Both;
        let shown = v.shown();
        assert_eq!(shown[(h - 1 - 10) * w + w - 1 - 5][3], 0.5);
        // Without an echo, the picture as it is.
        v.echoes[0].share = 0.0;
        assert_eq!(*v.shown(), *v.pixels);
    }
}
