//! Fire: flames rising from the spectrum along the display's bottom, with
//! fireballs, explosions and sparks. The picture is a fine grid of heat (a
//! pixel `POINTS` points wide); at least `STEP_HZ` times a second the heat
//! rises `RISE` rows, each pixel a mean of the pixel that far under it
//! (the most), its two neighbours and the ones a row nearer and further
//! (less: sideways they blurred the flames), less
//! a cooling read from a map of soft blobs that rises with the flames
//! (`cooling_map`; Hugo Elias's fire, with a finer octave for ragged
//! edges and wisps), more the higher: where a blob passes, a tongue thins
//! and breaks off, so the flames lick upwards smoothly rather than as
//! Doom's coarse grains (the user found those low in resolution). Each row
//! is first moved aside by a gust, and each pixel further by a swirl that
//! rises slower than the flames (`shifted`, `swirl_map`), so the tongues
//! sway and each bends and curls on its own. Every destination is written,
//! leaving no old heat
//! floating between the flames. The bottom rows are the source: each
//! column the heat of the analyzer's band at its place across (the bass on
//! the left: how loud it is, and how far over its own recent course, so
//! the flames leap with the music rather than stand at its loudness), with
//! streaks (`FUEL`: hot threads in the flames) and travelling ripples that break it into tongues, going from
//! the last frame's level to this one's over the frame's steps. Beats
//! speed up the rise and reduce cooling, throwing the flames higher.
//!
//! A strong beat sends a fireball up out of the flames (`Ball`): a blob that
//! puts its heat into the grid wherever it is, so flames trail from it as
//! they would from something burning, under a glow of its own. A strong
//! beat's ball bursts at the top of its climb (`Blast`): a flash over the
//! display, a shock ring, a burst of heat that billows up as flames,
//! burning fragments thrown out in arcs (small balls, their trails
//! flames too) and sparks. Embers rise from the flames all the while, as
//! many as the sound is loud, swaying and carried about by the swirl,
//! cooling to red, a bent streak behind each; a note starting cracks a coal
//! under its band, and a spray of sparks flies up (`crackle`).
//!
//! Along the bottom lies a bed of coals (`coal_bed`), dark lumps whose
//! cracks glow with the bands over them and cool slowly after them; over
//! the flames rises a little smoke lit by them.
//!
//! Shown as a texture over the display, the heat in the visualization's
//! colours, the hottest drawn towards white; a blurred glow of it added
//! over it (`bloom_image`), the flames lighting the air; the glows, rings
//! and sparks over it in one mesh, added to the ground. Paused, it stands;
//! stopped, it burns out.
//!
//! While the tempo is sure (`BeatInfo::locked`) the fire keeps to the beats
//! of the bar: its beats are `BeatInfo::hit` (the balls, the heat, the
//! speed), embers gather towards each beat (`GATHER_EMBERS` a second by the
//! square of the phase), and the flames rise with the tempo (`STEP_HZ` by
//! its share of `TEMPO_AT`, within `TEMPO_SPEED`).

use egui::{
    Color32, ColorImage, Mesh, Painter, Pos2, Rect, TextureHandle, TextureOptions, Vec2, pos2,
    vec2,
};
use std::f32::consts::TAU;

use super::scene::{Beat, Scene, Sound};
use super::draw::{Rng, ellipse, glow, level_at, ribbon, ring};
use crate::audio::analysis::{Needs, OnsetLayout};
use crate::palette;

/// The bands of the levels fed.
pub const BANDS: usize = 48;
/// Points a pixel of the fire, and its pixels at most across.
const POINTS: f32 = 1.0;
const MAX_WIDTH: usize = 1200;
/// The heat rises `RISE` pixels at least this many times a second, faster
/// with the sound and especially on beats. A row a step, the flames took a
/// quarter of a second to reach their height, peaking as the next beat
/// came; a step costs the same whatever it moves.
const STEP_HZ: f32 = 210.0;
const RISE: usize = 2;
/// The cooling map's blobs: their radius across and down in pixels (three
/// box blurs of it), and how much more the strongest cool than the mean
/// (the blurred noise raised to `COOL_CONTRAST`).
const COOL_ACROSS: usize = 3;
const COOL_DOWN: usize = 6;
const COOL_CONTRAST: f32 = 2.0;
/// The cooling of heat near nothing, and how much less that of full heat.
const COOL_EDGE: f32 = 1.5;
const COOL_CORE: f32 = 0.95;
/// A finer octave of it, `FINE_SHARE` of the cooling: ragged edges and
/// thin wisps breaking off the tongues.
const FINE_ACROSS: usize = 1;
const FINE_DOWN: usize = 2;
const FINE_SHARE: f32 = 0.35;
/// The swirl: a field of sideways pushes (blobs `SWIRL_ACROSS` by
/// `SWIRL_DOWN` pixels), up to `SWIRL` pixels a row risen at the top and a
/// quarter of it at the base, rising `SWIRL_RISE` of a row for each row
/// the heat rises (slower than the flames, so each tongue bends and curls
/// on its own).
const SWIRL_ACROSS: usize = 6;
const SWIRL_DOWN: usize = 10;
const SWIRL: f32 = 0.7;
const SWIRL_RISE: f32 = 0.55;
/// The fuel: streaks `FUEL_ACROSS` by `FUEL_DOWN` pixels in the source's
/// heat, hotter and cooler by `FUEL` of it, that rise with the flames as
/// the hot threads in them; each pixel of it by chance, as it was, left a
/// base of coarse grains and flames of one colour inside.
const FUEL_ACROSS: usize = 1;
const FUEL_DOWN: usize = 7;
const FUEL: f32 = 0.3;
/// The heat is shown as much hotter or cooler than its surroundings as it
/// is, this much more: the threads and the dark hollows between.
const CONTRAST: f32 = 0.9;
/// The coals along the bottom, this much of the height and at most so many
/// pixels, none in a display lower than `COALS_FROM`: their seams glow
/// with the bands' heat over them, catching in `COAL_WARM_S` and cooling
/// in `COAL_COOL_S`; the bed comes in `BED_IN_S` and goes in `BED_OUT_S`
/// once nothing burns.
const COALS: f32 = 0.13;
const COALS_MOST: f32 = 20.0;
const COALS_FROM: usize = 50;
const COAL_WARM_S: f32 = 0.08;
const COAL_COOL_S: f32 = 1.4;
const BED_IN_S: f32 = 0.3;
const BED_OUT_S: f32 = 2.2;
/// The smoke, lit by the flames: in blocks of `BLOOM` pixels, rising
/// `SMOKE_RISE` heights a second, thinning by e in `SMOKE_S`,
/// `SMOKE_LIGHT` of the light at its thickest.
const SMOKE_RISE: f32 = 0.55;
const SMOKE_S: f32 = 0.9;
const SMOKE_LIGHT: f32 = 0.24;
/// The glow about the flames: the heat in pixels of `BLOOM` by `BLOOM`
/// blurred, added at `BLOOM_LIGHT`.
const BLOOM: usize = 4;
const BLOOM_LIGHT: f32 = 0.4;
/// The places across the colours are worked out for, once per palette.
const PLACES: usize = 32;
const KICK_SPEED: f32 = 0.8;
const LEVEL_SPEED: f32 = 0.2;
/// A beat reduces heat loss so its plume reaches higher too.
const KICK_REACH: f32 = 0.4;
/// The source's full heat reaches this share of the height on average.
const REACH: f32 = 0.95;
/// A level under this lights nothing; over it the source's heat grows to
/// full at 1, raised to `POWER`.
const FROM: f32 = 0.25;
const POWER: f32 = 0.65;
/// A beat's height adds this much heat to the whole source.
const KICK_HEAT: f32 = 0.35;
/// The source's heat falls the whole way in this long.
const FALL_S: f32 = 0.15;
/// It rises the whole way in up to `CATCH_S`, and falls in 0.6 to 1.4 of
/// `FALL_S`, each place (patches of `CATCH_ACROSS` pixels) at its own
/// pace: all at once, a band's leap rose as a flat-topped slab.
const CATCH_S: f32 = 0.06;
const CATCH_ACROSS: usize = 4;
/// Each band's level against its own recent course: its mean and mean
/// deviation over `FOLLOW_S` (the deviation at least `LEAST_SWING`); a
/// level at the mean gives `AT_MEAN` of the band's heat, each deviation
/// over it `PER_SWING` more. The levels are decibels over a range of 60:
/// loud music stays within a tenth of it, and the flames read from the
/// level alone stood at four fifths of the height whatever was played.
const FOLLOW_S: f32 = 1.2;
const LEAST_SWING: f32 = 0.03;
const AT_MEAN: f32 = 0.42;
const PER_SWING: f32 = 0.32;
/// The heat a band's level gives at the least: how loud it is against
/// `FROM` alone, while the course gives the rest.
const STEADY: f32 = 0.15;

/// A fireball climbs for `BALL_RISE_S` (the least, and the most for the
/// strongest beat) to `BALL_APEX` of the height under the top (from the
/// highest to the lowest), its radius `BALL_RADIUS` of the height plus
/// as much again for the strongest beat, growing by `BALL_GROW` over the
/// climb. A ball not bursting dies down over `FIZZLE_S` after the top.
/// At most `MOST_BALLS` at once, `BALL_GAP_S` apart, from beats of
/// `BALL_FROM` up: a ball on every beat of a rock song left the display
/// full of their flames, standing whatever was played.
const BALL_RISE_S: (f32, f32) = (0.42, 0.62);
const BALL_APEX: (f32, f32) = (0.1, 0.42);
const BALL_RADIUS: f32 = 0.055;
const BALL_GROW: f32 = 0.6;
const FIZZLE_S: f32 = 0.3;
const MOST_BALLS: usize = 4;
const BALL_GAP_S: f32 = 0.6;
const BALL_FROM: f32 = 0.55;
/// A beat this strong bursts its ball; one over `TWIN` sends two.
const BURST: f32 = 0.75;
const TWIN: f32 = 0.95;
/// A burst: the flash and the shock ring last `BLAST_S`; the ring runs
/// out to `RING_REACH` of the height (times 0.6–1 by the strength); the
/// heat put in reaches `BLAST_HEAT_RADIUS` times the ball's radius.
const BLAST_S: f32 = 0.35;
const RING_REACH: f32 = 0.65;
const BLAST_HEAT_RADIUS: f32 = 2.4;
/// Burning fragments thrown by a burst: up to `FRAGMENTS` more for the
/// strongest, at `FRAGMENT_SPEED` heights a second, falling at
/// `FRAGMENT_FALL` heights a second².
const FRAGMENTS: (f32, f32) = (5.0, 5.0);
const FRAGMENT_SPEED: (f32, f32) = (0.9, 1.8);
const FRAGMENT_FALL: f32 = 2.4;
/// Sparks thrown by a burst, as many again for the strongest.
const BURST_SPARKS: f32 = 16.0;
/// A note starting in one of `CRACKLES` stretches of the bands, at least
/// `CRACKLE_GAP_S` after its last, cracks a coal there: a spray of sparks,
/// up to so many more for the strongest.
const CRACKLES: usize = 12;
const CRACKLE_GAP_S: f32 = 0.18;
const CRACKLE_SPARKS: (f32, f32) = (3.0, 6.0);
/// A spark keeps where it was `TRAIL` times, `TRAIL_S` apart: the streak
/// behind it bends as it flew.
const TRAIL: usize = 5;
const TRAIL_S: f32 = 0.014;
/// Embers rising from the flames: `EMBERS` a second with the whole source
/// at full heat,
/// `BEAT_EMBERS` more on a beat; at most `MOST_SPARKS` sparks at once.
const EMBERS: f32 = 45.0;
const BEAT_EMBERS: f32 = 10.0;
/// The tempo sure: embers a second rising towards a beat (by the square
/// of its phase), and the flames' speed by the tempo's share of
/// `TEMPO_AT`, within `TEMPO_SPEED`.
const GATHER_EMBERS: f32 = 80.0;
const TEMPO_AT: f32 = 120.0;
const TEMPO_SPEED: (f32, f32) = (0.8, 1.3);
const MOST_SPARKS: usize = 420;

/// A ball of fire in the grid's pixels, flying up (or out of a burst).
struct Ball {
    at: Pos2,
    /// Where it was the frame before: the steps between put its heat
    /// along the way (stamped only where it is, its trail was beads).
    was: Pos2,
    speed: Vec2,
    /// Down, pixels a second².
    fall: f32,
    radius: f32,
    heat: f32,
    age: f32,
    /// When it reaches the top of its climb: it bursts, or dies down.
    top: f32,
    bursts: bool,
    strength: f32,
    /// A burst's fragment: no glow of its own beyond a small one.
    fragment: bool,
    /// Its own sway.
    seed: f32,
}

impl Ball {
    fn life(&self) -> f32 {
        self.top + if self.bursts { 0.0 } else { FIZZLE_S }
    }

    /// Its heat now, dying down after the top unless it bursts there.
    fn burning(&self) -> f32 {
        let over = (self.age - self.top).max(0.0);
        self.heat * (1.0 - over / FIZZLE_S).clamp(0.0, 1.0)
    }

    fn radius_now(&self) -> f32 {
        let climb = (self.age / self.top).min(1.0);
        self.radius * (1.0 + BALL_GROW * climb)
    }
}

/// A ball bursting: its flash and shock ring, in the grid's pixels.
struct Blast {
    at: Pos2,
    age: f32,
    strength: f32,
    radius: f32,
}

struct Spark {
    at: Pos2,
    /// Where it was, the latest first, and the time since the latest.
    trail: [Pos2; TRAIL],
    since: f32,
    speed: Vec2,
    age: f32,
    life: f32,
    /// Down, pixels a second² (negative: it rises).
    fall: f32,
    /// Slowed this much a second.
    drag: f32,
    /// How much it sways, pixels a second; and its own phase.
    sway: f32,
    seed: f32,
    size: f32,
}

/// A pixel of the bed of coals: how much of it is coal, how much a seam
/// between two, how readily its coal glows and when it breathes.
#[derive(Clone, Copy, Default)]
struct Coal {
    cover: f32,
    seam: f32,
    glows: f32,
    phase: f32,
}

pub struct Fire {
    /// The heat, 0 to 1, row by row from the top; the next step's.
    heat: Vec<f32>,
    next: Vec<f32>,
    /// Each row moved aside by its gust, a pixel more either side.
    shifted: Vec<f32>,
    /// The cooling map (`width` × `cool_rows`, a mean of 1), and how far
    /// it has risen.
    cooling: Vec<f32>,
    cool_rows: usize,
    scroll: usize,
    /// The swirl (`width` × `cool_rows`, a mean of 0 and a spread of
    /// 1), and how far it has risen.
    swirl: Vec<f32>,
    swirl_scroll: f32,
    /// The fuel's streaks (`width` × `cool_rows`, a mean of 0 and a
    /// spread of 1).
    fuel: Vec<f32>,
    /// The bed of coals, its lowest rows; each column's glow; and how much
    /// of the bed there is (0: none).
    coals: Vec<Coal>,
    glow: Vec<f32>,
    bed: f32,
    /// The heat in blocks of `BLOOM` pixels (their mean), the smoke in the
    /// same blocks and the room its next frame is made in.
    blocks: Vec<f32>,
    smoke: Vec<f32>,
    drift: Vec<f32>,
    /// The notes started in each of `CRACKLES` stretches of the bands, set
    /// before each feed; the seconds since each cracked last.
    pub starts: Vec<f32>,
    since_crackle: [f32; CRACKLES],
    width: usize,
    height: usize,
    /// The colours by place and heat, and the palette and ground they are
    /// for.
    lut: Vec<Color32>,
    /// The bottom row's heat before its flicker, and as it was the frame
    /// before: the steps of a frame go from one to the other (set once a
    /// frame, it rose as a band every frame's steps high).
    source: Vec<f32>,
    was: Vec<f32>,
    /// How slowly each column catches, 0 to 1 (`CATCH_S`).
    catch: Vec<f32>,
    /// Each band's mean level and mean deviation (`FOLLOW_S`), and its heat
    /// this frame.
    mean: Vec<f32>,
    swing: Vec<f32>,
    bands: Vec<f32>,
    /// Steps owed (fractions carried on).
    owed: f32,
    /// The simulation clock, frozen along with the flame when paused.
    time: f32,
    /// The beat heard and the tempo (`scene::Beat`), set before each feed.
    pub beat: Beat,
    rng: Rng,
    lit: bool,
    balls: Vec<Ball>,
    /// Since the last ball was sent up.
    since_ball: f32,
    blasts: Vec<Blast>,
    sparks: Vec<Spark>,
    /// Embers owed (fractions carried on).
    embers_owed: f32,
    texture: Option<TextureHandle>,
    /// The glow's texture.
    bloom: Option<TextureHandle>,
    /// The heat changed since the texture was set; the colours it was
    /// set in.
    changed: bool,
    drawn: Option<(palette::VisualPalette, Color32)>,
}

impl Default for Fire {
    fn default() -> Self {
        Self::new()
    }
}

impl Fire {
    pub fn new() -> Fire {
        Fire {
            heat: Vec::new(),
            next: Vec::new(),
            shifted: Vec::new(),
            cooling: Vec::new(),
            cool_rows: 0,
            scroll: 0,
            swirl: Vec::new(),
            swirl_scroll: 0.0,
            fuel: Vec::new(),
            coals: Vec::new(),
            glow: Vec::new(),
            bed: 0.0,
            blocks: Vec::new(),
            smoke: Vec::new(),
            drift: Vec::new(),
            starts: Vec::new(),
            since_crackle: [CRACKLE_GAP_S; CRACKLES],
            width: 0,
            height: 0,
            lut: Vec::new(),
            source: Vec::new(),
            was: Vec::new(),
            catch: Vec::new(),
            mean: Vec::new(),
            swing: Vec::new(),
            bands: Vec::new(),
            owed: 0.0,
            time: 0.0,
            beat: Beat::new(),
            rng: Rng::default(),
            lit: false,
            balls: Vec::new(),
            since_ball: BALL_GAP_S,
            blasts: Vec::new(),
            sparks: Vec::new(),
            embers_owed: 0.0,
            texture: None,
            bloom: None,
            changed: false,
            drawn: None,
        }
    }

    /// Moves on by `dt` seconds with the levels heard now (`None`:
    /// nothing; `moved` false: paused, it stands) in a display of `size`.
    pub fn feed(&mut self, levels: Option<&[f32]>, moved: bool, dt: f32, size: Vec2) {
        let (w, h) = pixels_for(size);
        if (w, h) != (self.width, self.height) {
            self.width = w;
            self.height = h;
            self.heat = vec![0.0; w * h];
            self.next = vec![0.0; w * h];
            self.shifted = vec![0.0; (w + 2) * h];
            self.cool_rows = (2 * h).max(64);
            self.cooling = cooling_map(&mut self.rng, w, self.cool_rows);
            self.scroll = 0;
            self.swirl = swirl_map(&mut self.rng, w, self.cool_rows);
            self.swirl_scroll = 0.0;
            self.fuel = streaks(&mut self.rng, w, self.cool_rows, FUEL_ACROSS, FUEL_DOWN);
            self.coals = coal_bed(&mut self.rng, w, h);
            self.glow = vec![0.0; w];
            self.bed = 0.0;
            self.blocks = vec![0.0; w.div_ceil(BLOOM) * h.div_ceil(BLOOM)];
            self.smoke = self.blocks.clone();
            self.drift = self.blocks.clone();
            self.source = vec![0.0; w];
            self.was = vec![0.0; w];
            self.catch = streaks(&mut self.rng, w, 8, CATCH_ACROSS, 1);
            self.catch.truncate(w);
            for c in &mut self.catch {
                *c = (0.5 + 0.4 * *c).clamp(0.0, 1.0);
            }
            self.lit = false;
            self.changed = true;
            self.balls.clear();
            self.blasts.clear();
            self.sparks.clear();
        }
        if w < 4 || h < 4 || (levels.is_some() && !moved) {
            return;
        }
        // The tempo sure, its beats of the bar are the fire's beats.
        self.beat.follow(levels.is_some(), dt);
        let (r, locked, struck) = (self.beat.rhythm, self.beat.locked(), self.beat.struck());
        let kick = self.beat.kick() * KICK_HEAT;
        self.follow(levels, dt);
        self.was.clone_from(&self.source);
        for (x, s) in self.source.iter_mut().enumerate() {
            let wanted = levels.map_or(0.0, |_| {
                let heat = level_at(&self.bands, x as f32 / (w - 1) as f32);
                (heat + kick * heat.sqrt()).min(1.0)
            });
            let slow = self.catch[x];
            let rise = dt / (CATCH_S * slow).max(1e-3);
            let fall = dt / (FALL_S * (0.6 + 0.8 * slow));
            *s = wanted.clamp((*s - fall).max(0.0), *s + rise);
        }
        self.smoulder(dt);
        self.fly(dt);
        self.crackle(dt);
        self.since_ball += dt;
        let room = self.room() * (w as f32 / 400.0).min(1.0);
        if let Some(strength) = struck.filter(|_| self.source.iter().any(|&s| s > 0.05)) {
            if strength >= BALL_FROM && self.since_ball >= BALL_GAP_S {
                self.since_ball = 0.0;
                self.launch(strength);
                if strength > TWIN {
                    self.launch(strength * 0.8);
                }
            }
            self.throw_embers(BEAT_EMBERS * strength * room);
        }
        let burning = self.source.iter().sum::<f32>() / w as f32;
        let gather = if locked { GATHER_EMBERS * r.phase * r.phase * burning.sqrt() } else { 0.0 };
        self.embers_owed += (EMBERS * burning + gather) * room * dt;
        let embers = self.embers_owed.floor();
        self.embers_owed -= embers;
        self.throw_embers(embers);
        if !self.lit && self.balls.is_empty() && self.source.iter().all(|&s| s <= 0.0) {
            return;
        }
        let tempo = if locked { (r.bpm / TEMPO_AT).clamp(TEMPO_SPEED.0, TEMPO_SPEED.1) } else { 1.0 };
        let hz = STEP_HZ * tempo * (1.0 + KICK_SPEED * self.beat.kick() + LEVEL_SPEED * self.beat.pulse.level);
        self.owed += dt * hz;
        // The UI caps dt at 0.1 s: enough steps for a beat on most
        // a slow frame, instead of slowing the flame down to four rows.
        let steps = (self.owed as usize).min(40);
        self.owed -= self.owed.floor();
        for i in 0..steps {
            self.step(1.0 / hz, (i + 1) as f32 / steps as f32);
        }
        self.gather();
        self.smoke(dt);
        self.changed |= steps > 0;
    }

    /// How many of the sparks there is room for: as many in a low or a
    /// narrow display, they were a snow.
    fn room(&self) -> f32 {
        (self.height as f32 / 80.0).min(1.0)
    }

    /// The coals' glow after the source's heat over them, and the bed.
    fn smoulder(&mut self, dt: f32) {
        let mut burning = false;
        for (g, &s) in self.glow.iter_mut().zip(&self.source) {
            burning |= s > 0.05;
            let over = if s > *g { COAL_WARM_S } else { COAL_COOL_S };
            *g += (s - *g) * (1.0 - (-dt / over).exp());
        }
        let was = self.bed;
        self.bed = if burning { was + dt / BED_IN_S } else { was - dt / BED_OUT_S }.clamp(0.0, 1.0);
        self.changed |= was > 0.0 || self.bed > 0.0;
    }

    /// The notes started crack coals: sprays of sparks up from them.
    fn crackle(&mut self, dt: f32) {
        let mut starts = std::mem::take(&mut self.starts);
        starts.resize(CRACKLES, 0.0);
        let (w, h) = (self.width as f32, self.height as f32);
        for (g, strength) in starts.into_iter().enumerate() {
            self.since_crackle[g] += dt;
            if strength <= 0.0 || self.since_crackle[g] < CRACKLE_GAP_S {
                continue;
            }
            let x = (g as f32 + self.rng.between(0.1, 0.9)) / CRACKLES as f32 * w;
            if self.source[(x as usize).min(self.width - 1)] < 0.05 {
                continue;
            }
            self.since_crackle[g] = 0.0;
            let n = (CRACKLE_SPARKS.0 + CRACKLE_SPARKS.1 * strength.min(1.0)) * self.room();
            let lean = self.rng.between(-0.35, 0.35);
            for _ in 0..n as usize {
                let a = lean + self.rng.between(-0.75, 0.75);
                let speed = self.rng.between(0.9, 3.2) * h * (0.7 + 0.4 * strength.min(1.0));
                let (size, life) = (self.rng.between(0.5, 1.0), self.rng.between(0.4, 0.95));
                self.sparks.push(Spark {
                    life,
                    fall: 2.0 * h,
                    drag: 1.4,
                    sway: 0.15 * h,
                    seed: self.rng.unit() * TAU,
                    size,
                    ..Spark::new(pos2(x + 6.0 * a.sin(), h * 0.94), vec2(a.sin(), -a.cos()) * speed)
                });
            }
        }
        self.cap_sparks();
    }

    /// The heat gathered into blocks.
    fn gather(&mut self) {
        let (w, bw) = (self.width, self.width.div_ceil(BLOOM));
        self.blocks.fill(0.0);
        for (y, row) in self.heat.chunks(w).enumerate() {
            let out = &mut self.blocks[y / BLOOM * bw..][..bw];
            for (part, o) in row.chunks(BLOOM).zip(out) {
                *o += part.iter().sum::<f32>() / part.len() as f32;
            }
        }
        for (y, row) in self.blocks.chunks_mut(bw).enumerate() {
            let rows = (self.height - y * BLOOM).min(BLOOM) as f32;
            for v in row {
                *v /= rows;
            }
        }
    }

    /// The smoke moved on: up, curling as the flames do, off the flames'
    /// cooler parts.
    fn smoke(&mut self, dt: f32) {
        let (w, h) = (self.width, self.height);
        let (bw, bh) = (w.div_ceil(BLOOM), h.div_ceil(BLOOM));
        let up = SMOKE_RISE * h as f32 / BLOOM as f32 * dt;
        let left = (-dt / SMOKE_S).exp();
        for y in 0..bh {
            // The swirl's rows as wide apart as the smoke's, rising slower.
            let row = (y * BLOOM * 2 + self.swirl_scroll as usize) % self.cool_rows;
            let swirl = &self.swirl[row * w..][..w];
            let fy = (y as f32 + up).min((bh - 1) as f32);
            let (y0, ty) = (fy as usize, fy.fract());
            let y1 = (y0 + 1).min(bh - 1);
            for x in 0..bw {
                let s = swirl[(x * BLOOM).min(w - 1)];
                let fx = (x as f32 + s * up * 0.9).clamp(0.0, (bw - 1) as f32);
                let (x0, tx) = (fx as usize, fx.fract());
                let x1 = (x0 + 1).min(bw - 1);
                let at = |x: usize, y: usize| self.smoke[y * bw + x];
                let over = at(x0, y0) + (at(x1, y0) - at(x0, y0)) * tx;
                let under = at(x0, y1) + (at(x1, y1) - at(x0, y1)) * tx;
                let heat = self.blocks[y * bw + x];
                // Off the flames' thin parts, in puffs.
                let given = 5.0 * heat * (1.0 - heat) * (0.2 + 0.8 * s).max(0.0) * dt;
                self.drift[y * bw + x] = ((over + (under - over) * ty) * left + given).min(1.0);
            }
        }
        std::mem::swap(&mut self.smoke, &mut self.drift);
    }

    /// Each band's heat from its level: how loud it is (over `FROM`), and
    /// how far over or under its own recent course, so the flames leap
    /// with what the band does rather than stand at its loudness.
    fn follow(&mut self, levels: Option<&[f32]>, dt: f32) {
        let Some(levels) = levels else {
            self.bands.clear();
            return;
        };
        if self.bands.is_empty() || self.mean.len() != levels.len() {
            // Start the flame one deviation above its initial course.
            // Opening on a loud passage supplies heat even before the
            // first drum stroke, without launching a fireball.
            self.mean = levels.iter().map(|&l| (l - LEAST_SWING).max(0.0)).collect();
            self.swing = vec![LEAST_SWING; levels.len()];
        }
        let k = (dt / FOLLOW_S).min(1.0);
        self.bands.clear();
        for ((&level, mean), swing) in levels.iter().zip(&mut self.mean).zip(&mut self.swing) {
            let loud = ((level - FROM) / (1.0 - FROM)).clamp(0.0, 1.0).powf(POWER);
            let course = (AT_MEAN + PER_SWING * (level - *mean) / swing.max(LEAST_SWING))
                .clamp(0.0, 1.0);
            self.bands.push(loud * (STEADY + (1.0 - STEADY) * course));
            *swing += ((level - *mean).abs() - *swing) * k;
            *mean += (level - *mean) * k;
        }
    }

    /// The balls, the blasts and the sparks moved on by `dt`; the balls at
    /// the top of their climb burst.
    fn fly(&mut self, dt: f32) {
        let h = self.height as f32;
        let mut bursting = Vec::new();
        for b in &mut self.balls {
            b.age += dt;
            b.was = b.at;
            b.speed.y += b.fall * dt;
            let sway = if b.fragment {
                0.0
            } else {
                (b.age * 7.0 + b.seed).sin() * 0.25 * h
            };
            b.at += (b.speed + vec2(sway, 0.0)) * dt;
            if b.bursts && b.age >= b.top {
                bursting.push((b.at, b.radius_now(), b.strength));
            }
        }
        self.balls.retain(|b| b.age < b.life());
        for (at, radius, strength) in bursting {
            self.burst(at, radius, strength);
        }
        for b in &mut self.blasts {
            b.age += dt;
        }
        self.blasts.retain(|b| b.age < BLAST_S);
        let (w, rows, scroll) = (self.width, self.cool_rows, self.swirl_scroll as usize);
        for s in &mut self.sparks {
            s.age += dt;
            s.since += dt;
            if s.since >= TRAIL_S {
                s.since = 0.0;
                s.trail.rotate_right(1);
                s.trail[0] = s.at;
            }
            s.speed.y += s.fall * dt;
            s.speed *= (1.0 - s.drag * dt).max(0.0);
            // Its own sway, and carried about by the flames' swirl.
            let row = (s.at.y.max(0.0) as usize + scroll) % rows;
            let swirl = self.swirl[row * w + (s.at.x.max(0.0) as usize).min(w - 1)];
            let sway = ((s.age * 5.0 + s.seed).sin() + 1.2 * swirl) * s.sway;
            s.at += (s.speed + vec2(sway, 0.0)) * dt;
        }
        let (w, h) = (self.width as f32, self.height as f32);
        self.sparks.retain(|s| {
            s.age < s.life && s.at.y > -0.2 * h && s.at.x > -0.1 * w && s.at.x < 1.1 * w
        });
    }

    /// A random column, the hotter ones of the source more often.
    fn hot_column(&mut self) -> f32 {
        let w = self.width;
        let mut best = (0.0, -1.0);
        for _ in 0..4 {
            let x = self.rng.unit() * w as f32;
            let s = self.source[(x as usize).min(w - 1)] + 0.15 * self.rng.unit();
            if s > best.1 {
                best = (x, s);
            }
        }
        best.0
    }

    /// A fireball sent up from a hot column.
    fn launch(&mut self, strength: f32) {
        if self.balls.iter().filter(|b| !b.fragment).count() >= MOST_BALLS {
            return;
        }
        let h = self.height as f32;
        let x = self.hot_column();
        let from = pos2(x, h - 1.0);
        // Higher for the stronger beats.
        let apex = h * (BALL_APEX.1 - (BALL_APEX.1 - BALL_APEX.0) * strength)
            + self.rng.between(-0.05, 0.05) * h;
        let rise = self.rng.between(BALL_RISE_S.0, BALL_RISE_S.1);
        // Slowing to a stop at the top: up at 2d/T, falling at 2d/T².
        let climb = (from.y - apex).max(1.0);
        self.balls.push(Ball {
            at: from,
            was: from,
            speed: vec2(self.rng.between(-0.3, 0.3) * h, -2.0 * climb / rise),
            fall: 2.0 * climb / (rise * rise),
            radius: h * BALL_RADIUS * (1.0 + strength),
            heat: 1.0,
            age: 0.0,
            top: rise,
            bursts: strength >= BURST,
            strength,
            fragment: false,
            seed: self.rng.unit() * TAU,
        });
    }

    /// A ball bursting at `at`: the flash and the ring, a burst of heat,
    /// burning fragments and sparks.
    fn burst(&mut self, at: Pos2, radius: f32, strength: f32) {
        let h = self.height as f32;
        self.blasts.push(Blast {
            at,
            age: 0.0,
            strength,
            radius,
        });
        stamp(
            &mut self.heat,
            self.width,
            self.height,
            at,
            radius * BLAST_HEAT_RADIUS,
            1.0,
        );
        self.changed = true;
        let n = (FRAGMENTS.0 + FRAGMENTS.1 * strength) as usize;
        for i in 0..n {
            let a = TAU * (i as f32 + self.rng.unit() * 0.8) / n as f32;
            let speed = self.rng.between(FRAGMENT_SPEED.0, FRAGMENT_SPEED.1) * h;
            self.balls.push(Ball {
                at,
                was: at,
                speed: vec2(a.cos() * 1.6, a.sin()) * speed - vec2(0.0, 0.4 * h),
                fall: FRAGMENT_FALL * h,
                radius: h * self.rng.between(0.025, 0.045),
                heat: self.rng.between(0.75, 1.0),
                age: 0.0,
                top: self.rng.between(0.3, 0.6),
                bursts: false,
                strength,
                fragment: true,
                seed: 0.0,
            });
        }
        for _ in 0..(BURST_SPARKS * (1.0 + strength) * self.room()) as usize {
            let a = self.rng.unit() * TAU;
            let speed = self.rng.between(1.2, 3.6) * h;
            self.sparks.push(Spark {
                life: self.rng.between(0.35, 0.9),
                fall: 1.4 * h,
                drag: 2.5,
                sway: 0.1 * h,
                seed: self.rng.unit() * TAU,
                size: self.rng.between(0.7, 1.3),
                ..Spark::new(at, vec2(a.cos() * 1.5, a.sin()) * speed)
            });
        }
        self.cap_sparks();
    }

    /// `n` embers rising from hot columns.
    fn throw_embers(&mut self, n: f32) {
        let h = self.height as f32;
        for _ in 0..n as usize {
            let x = self.hot_column();
            let heat = self.source[(x as usize).min(self.width - 1)];
            let at = pos2(x, h * (1.0 - self.rng.between(0.05, 0.35) * (0.5 + heat)));
            let up = vec2(self.rng.between(-0.3, 0.3) * h, -self.rng.between(0.6, 1.5) * h);
            // Many small, a few large flakes.
            let size = 0.45 + 0.9 * self.rng.unit().powi(4);
            self.sparks.push(Spark {
                life: self.rng.between(0.7, 1.8),
                fall: -0.3 * h,
                drag: 0.8,
                sway: self.rng.between(0.15, 0.4) * h,
                seed: self.rng.unit() * TAU,
                size,
                ..Spark::new(at, up)
            });
        }
        self.cap_sparks();
    }

    fn cap_sparks(&mut self) {
        if self.sparks.len() > MOST_SPARKS {
            let over = self.sparks.len() - MOST_SPARKS;
            self.sparks.drain(..over);
        }
    }

    /// The heat risen a pixel: each pixel the mean of the one under it, its
    /// neighbours and the one under that, less the cooling map's there
    /// (which rises with it). Every destination is written, from the rows
    /// under it only, so no old heat is left floating. Then the source and
    /// the balls put theirs in.
    fn step(&mut self, dt: f32, along: f32) {
        self.time += dt;
        let (w, h) = (self.width, self.height);
        let pw = w + 2;
        // A mean of 1 a pixel lost on each row: full heat reaches `REACH`
        // of the height.
        let cooling = RISE as f32 / (REACH * h as f32) * (1.0 - KICK_REACH * self.beat.kick());
        // Each row moved aside by a gust shared along it, so whole tongues
        // sway, more the higher they reach, and each pixel further by the
        // swirl there, so each tongue bends on its own; between pixels,
        // smoothly.
        let rows = self.cool_rows;
        self.scroll = (self.scroll + RISE) % rows;
        self.swirl_scroll = (self.swirl_scroll + SWIRL_RISE * RISE as f32) % rows as f32;
        let swirl_at = self.swirl_scroll as usize;
        let last = w as isize - 1;
        for y in 0..h {
            let rise = 1.0 - y as f32 / h as f32;
            let wind = (self.time * 1.3).sin() * 0.22
                + (self.time * 3.1 + rise * 4.0).sin() * 0.3 * rise
                + (self.time * 0.7).sin() * 0.12;
            let push = RISE as f32 * SWIRL * (0.25 + 0.75 * rise);
            let swirl = &self.swirl[((y + swirl_at) % rows) * w..][..w];
            let row = &self.heat[y * w..(y + 1) * w];
            let out = &mut self.shifted[y * pw..(y + 1) * pw];
            // Kept positive by `PAD`, so a cast floors it (the hot loop:
            // `floor` and two clamps doubled the step's cost).
            const PAD: f32 = 64.0;
            let start = RISE as f32 * wind - 1.0 + PAD;
            for (i, o) in out.iter_mut().enumerate() {
                let along = swirl[(i.saturating_sub(1)).min(w - 1)];
                let from = (i as f32 + start + along * push).max(0.0);
                let whole = from as usize;
                let blend = from - whole as f32;
                let x = (whole as isize - PAD as isize).clamp(0, last) as usize;
                let next = (x + 1).min(w - 1);
                *o = row[x] + (row[next] - row[x]) * blend;
            }
        }
        // Two rows a step: each pixel mostly the one two under it, with
        // its neighbours, and some of the ones a row nearer and further
        // (moving two rows on average), which ties the odd rows to the
        // even ones: alone, each half rose apart and the flames striped.
        const _: () = assert!(RISE == 2);
        for y in 0..h - RISE {
            let from = y + RISE;
            let row = |r: usize| &self.shifted[r * pw..(r + 1) * pw];
            let (nearer, here, below) = (row(from - 1), row(from), row((from + 1).min(h - 1)));
            let cool = &self.cooling[((from + self.scroll) % rows) * w..][..w];
            let out = &mut self.next[y * w..(y + 1) * w];
            // Cooling more the higher: a hot base, the tongues thinning to
            // their tips.
            let rise = 1.0 - from as f32 / h as f32;
            let cooling = cooling * (0.4 + 1.2 * rise);
            for x in 0..w {
                let v = 0.5 * here[x + 1]
                    + 0.07 * (here[x] + here[x + 2])
                    + 0.18 * (nearer[x + 1] + below[x + 1]);
                // The cooler faster: the edges burn away, the tongues taper.
                out[x] = (v - cool[x] * cooling * (COOL_EDGE - COOL_CORE * v)).max(0.0);
            }
        }
        std::mem::swap(&mut self.heat, &mut self.next);
        let streaks = &self.fuel[self.scroll * w..][..w];
        for (x, streak) in streaks.iter().enumerate() {
            // Coherent patches of hot and cool fuel travel across the
            // base. Even sustained notes produce growing and shrinking
            // tongues, with fine flicker only over that larger motion.
            // In units of 3 points, the size the ripples were made for.
            let place = x as f32 * POINTS / 3.0;
            // Two ripples of lengths that do not divide, the second the
            // other way: one alone set the tongues out evenly, a fence.
            let broad = 0.6 * (place * 0.28 - self.time * 6.0).sin()
                + 0.4 * (place * 0.113 + self.time * 2.3).sin();
            let fine = (place * 0.72 + self.time * 13.0 + broad * 1.4).sin();
            // Streaks in the fuel: the base is not one even band, nor is a
            // beat's heat.
            let fuel = self.was[x] + (self.source[x] - self.was[x]) * along;
            let flicker = (0.8 + 0.3 * broad + 0.18 * fine) * (0.95 + FUEL * streak).max(0.4);
            let v = (fuel * flicker).min(1.0);
            for y in h - RISE..h {
                self.heat[y * w + x] = v;
            }
        }
        for b in &self.balls {
            let at = b.was + (b.at - b.was) * along;
            stamp(&mut self.heat, w, h, at, b.radius_now(), b.burning());
        }
        self.lit = self.heat.iter().any(|&v| v > 0.003);
    }

    /// Something still burns or flies: keep repainting.
    pub fn active(&self) -> bool {
        self.lit
            || self.source.iter().any(|&s| s > 0.0)
            || !self.balls.is_empty()
            || !self.blasts.is_empty()
            || !self.sparks.is_empty()
            || self.bed > 0.0
    }

    pub fn paint(&mut self, painter: &Painter, rect: Rect) {
        let (w, h) = (self.width, self.height);
        if w == 0 || h == 0 {
            return;
        }
        let colours = palette::visual_for(crate::settings::Visual::Fire);
        let ground = palette::list_bg();
        let bright = Color32::from_rgb(255, 246, 220);
        if self.drawn != Some((colours, ground)) {
            self.lut = colour_table(colours, ground, bright);
        }
        if self.changed || self.texture.is_none() || self.drawn != Some((colours, ground)) {
            let mut image = ColorImage::filled([w, h], ground);
            let across = (PLACES - 1) as f32 / (w - 1).max(1) as f32;
            let (bw, bh) = (w.div_ceil(BLOOM), h.div_ceil(BLOOM));
            let between = |i: usize, n: usize| {
                let f = ((i as f32 + 0.5) / BLOOM as f32 - 0.5).clamp(0.0, (n - 1) as f32);
                (f as usize, (f as usize + 1).min(n - 1), f.fract())
            };
            let columns: Vec<_> = (0..w).map(|x| between(x, bw)).collect();
            for (y, (out, heat)) in image.pixels.chunks_mut(w).zip(self.heat.chunks(w)).enumerate() {
                let (above, below, t) = between(y, bh);
                let (above, below) = (&self.blocks[above * bw..][..bw], &self.blocks[below * bw..][..bw]);
                for (x, (out, &v)) in out.iter_mut().zip(heat).enumerate() {
                    if v <= 0.01 {
                        continue;
                    }
                    let (l, r, s) = columns[x];
                    let (a, b) = (above[l] + (above[r] - above[l]) * s, below[l] + (below[r] - below[l]) * s);
                    let about = a + (b - a) * t;
                    let v = (v + CONTRAST * (v - about)).clamp(0.0, 1.0);
                    let place = (x as f32 * across).round() as usize;
                    *out = self.lut[place * 256 + (v * 255.0) as usize];
                }
            }
            if self.bed > 0.0 {
                self.lay_coals(&mut image, colours, ground);
            }
            match &mut self.texture {
                Some(t) => t.set(image, TextureOptions::LINEAR),
                None => {
                    self.texture = Some(painter.ctx().load_texture(
                        "fire",
                        image,
                        TextureOptions::LINEAR,
                    ));
                }
            }
            let image = bloom_image(&self.blocks, &self.smoke, w, h, colours);
            match &mut self.bloom {
                Some(t) => t.set(image, TextureOptions::LINEAR),
                None => {
                    self.bloom = Some(painter.ctx().load_texture(
                        "fire glow",
                        image,
                        TextureOptions::LINEAR,
                    ));
                }
            }
            self.changed = false;
            self.drawn = Some((colours, ground));
        }
        let painter = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
        let mut mesh = Mesh::default();
        let (sx, sy) = (rect.width() / w as f32, rect.height() / h as f32);
        let to_screen = |p: Pos2| rect.min + vec2((p.x + 0.5) * sx, (p.y + 0.5) * sy);
        let place = |p: Pos2| (p.x / w as f32).clamp(0.0, 1.0);
        let hot = |p: f32, heat: f32| colours.at(1.0, p).lerp_to_gamma(bright, heat);

        // The flames' light on the air above them, and a burst's over the
        // whole display.
        let burning = self.source.iter().sum::<f32>() / w as f32;
        let flash = self
            .blasts
            .iter()
            .map(|b| b.strength * (1.0 - b.age / (0.5 * BLAST_S)).max(0.0))
            .fold(0.0, f32::max);
        let warm = glow(colours.at(0.55, 0.5), 0.12 * burning + 0.1 * flash);
        let i = mesh.vertices.len() as u32;
        let top = rect.top() + rect.height() * 0.3 * (1.0 - flash);
        mesh.colored_vertex(pos2(rect.left(), top), Color32::TRANSPARENT);
        mesh.colored_vertex(pos2(rect.right(), top), Color32::TRANSPARENT);
        mesh.colored_vertex(rect.right_bottom(), warm);
        mesh.colored_vertex(rect.left_bottom(), warm);
        mesh.add_triangle(i, i + 1, i + 2);
        mesh.add_triangle(i, i + 2, i + 3);

        // The bursts: a flash about the place, the shock ring running out.
        for b in &self.blasts {
            let t = b.age / BLAST_S;
            let at = to_screen(b.at);
            let fade = 1.0 - t;
            let r = b.radius * sy;
            ellipse(
                &mut mesh,
                at,
                Vec2::splat(r * (2.0 + 4.0 * t)),
                glow(hot(place(b.at), 0.6), 0.55 * fade * fade),
            );
            let reach = RING_REACH * rect.height() * (0.6 + 0.4 * b.strength);
            let out = 1.0 - (1.0 - t) * (1.0 - t);
            // A heat wave: hot at first, then in the flames' colours,
            // thinning and gone well before it would hang about.
            let wave = colours
                .at(1.0 - 0.4 * t, place(b.at))
                .lerp_to_gamma(bright, 0.5 * fade);
            ring(
                &mut mesh,
                at,
                r + reach * out,
                (3.0 + 8.0 * t) * sy / POINTS,
                glow(wave, 0.4 * fade * fade * fade * b.strength),
            );
        }

        // The fireballs: a glow about each, a hot heart.
        for b in &self.balls {
            let heat = b.burning();
            if heat <= 0.01 {
                continue;
            }
            let at = to_screen(b.at);
            let r = b.radius_now() * sy;
            let p = place(b.at);
            let (outer, inner) = if b.fragment { (3.0, 0.7) } else { (3.2, 0.85) };
            ellipse(
                &mut mesh,
                at,
                Vec2::splat(r * outer),
                glow(colours.at(0.65, p), 0.32 * heat),
            );
            ellipse(
                &mut mesh,
                at,
                Vec2::splat(r * inner),
                glow(hot(p, 0.7), 0.9 * heat),
            );
        }

        // The sparks: short streaks along their flight, cooling from white
        // through the colours to their floor, a glow about the hot ones.
        for s in &self.sparks {
            let t = s.age / s.life;
            // Flickering as it tumbles.
            let flicker = 0.75 + 0.25 * (s.age * 31.0 + s.seed * 5.0).sin();
            let light = (1.0 - t * t) * (1.0 - t).sqrt() * flicker * (s.age / 0.05).min(1.0);
            if light <= 0.01 {
                continue;
            }
            let p = place(s.at);
            let colour = if t < 0.2 {
                colours.at(0.9 - 0.5 * t, p)
            } else {
                colours.at(0.8 - (t - 0.2) * 0.65, p)
            };
            let head = to_screen(s.at);
            let width = s.size * sy / POINTS;
            let mut way = [head; TRAIL + 1];
            for (w, &p) in way[1..].iter_mut().zip(&s.trail) {
                *w = to_screen(p);
            }
            let share = |i: usize| 1.0 - i as f32 / TRAIL as f32;
            ribbon(
                &mut mesh,
                &way,
                |i| width * (0.35 + 0.75 * share(i)),
                |i, _| glow(colour, 0.9 * light * share(i) * share(i)),
                true,
            );
            spot(&mut mesh, head, 1.5 * width, glow(colour, light));
            if t < 0.6 {
                spot(&mut mesh, head, 5.0 * width, glow(colour, 0.2 * light));
            }
        }
        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        if let Some(t) = &self.texture {
            painter.image(t.id(), rect, uv, Color32::WHITE);
        }
        // The flames' light on the air about them, added over them.
        if let Some(t) = &self.bloom {
            painter.image(t.id(), rect, uv, Color32::WHITE);
        }
        painter.add(mesh);
    }
}

impl Spark {
    fn new(at: Pos2, speed: Vec2) -> Spark {
        Spark {
            at,
            trail: [at; TRAIL],
            since: 0.0,
            speed,
            age: 0.0,
            life: 1.0,
            fall: 0.0,
            drag: 0.0,
            sway: 0.0,
            seed: 0.0,
            size: 1.0,
        }
    }
}

impl Fire {
    /// The bed of coals over the flames' foot: dark lumps, the seams
    /// between them glowing with the heat of the band over them.
    fn lay_coals(&self, image: &mut ColorImage, colours: palette::VisualPalette, ground: Color32) {
        let w = self.width;
        let from = self.height * w - self.coals.len();
        let coal = ground.lerp_to_gamma(Color32::BLACK, 0.45);
        for (i, (out, c)) in image.pixels[from..].iter_mut().zip(&self.coals).enumerate() {
            if c.cover <= 0.0 {
                continue;
            }
            let x = i % w;
            let breath = 0.85 + 0.15 * (self.time * 2.3 + c.phase).sin();
            let heat = self.glow[x].sqrt() * breath;
            let seam = c.seam * (1.0 + 0.4 * self.beat.kick());
            let g = (heat * (1.5 * seam + 0.4 * c.glows)).min(1.0);
            let level = 0.12 + 0.7 * g;
            let hot = colours.at(level, x as f32 / (w - 1).max(1) as f32);
            let colour = coal.lerp_to_gamma(hot, (1.8 * g).min(1.0));
            *out = out.lerp_to_gamma(colour, c.cover * self.bed);
        }
    }
}

/// A small round light: an `ellipse` of fewer sides, for the many sparks.
fn spot(mesh: &mut Mesh, centre: Pos2, radius: f32, colour: Color32) {
    const SIDES: u32 = 8;
    let base = mesh.vertices.len() as u32;
    mesh.colored_vertex(centre, colour);
    for i in 0..SIDES {
        let way = Vec2::angled(TAU * i as f32 / SIDES as f32);
        mesh.colored_vertex(centre + way * radius, Color32::TRANSPARENT);
        mesh.add_triangle(base, base + 1 + i, base + 1 + (i + 1) % SIDES);
    }
}

/// The bed of coals for a picture of `w` by `h` pixels: its lowest rows,
/// lumps of all sizes (cells about scattered points, their edges bent)
/// heaped unevenly; none where there is no room for it.
fn coal_bed(rng: &mut Rng, w: usize, h: usize) -> Vec<Coal> {
    if h < COALS_FROM {
        return Vec::new();
    }
    let rows = (h as f32 * COALS).min(COALS_MOST) as usize;
    let (pitch, tall) = (rows as f32 * 0.75, rows as f32 * 0.5);
    let (nx, ny) = ((w as f32 / pitch) as usize + 4, 4);
    struct Lump {
        at: Vec2,
        size: f32,
        glows: f32,
        phase: f32,
    }
    let lumps: Vec<_> = (0..nx * ny)
        .map(|i| {
            let (gx, gy) = ((i % nx) as f32 - 1.0, (i / nx) as f32);
            Lump {
                at: vec2(
                    (gx + rng.between(0.0, 1.0) + 0.5 * (gy % 2.0)) * pitch,
                    (gy + rng.between(0.2, 1.0)) * tall,
                ),
                size: rng.between(0.0, 0.45) * pitch,
                glows: rng.unit(),
                phase: rng.unit() * TAU,
            }
        })
        .collect();
    let bend = streaks(rng, w, rows.max(8), 1, 1);
    // The heaps: how far under the bed's top the coals begin.
    let heaps = streaks(rng, w, 8, rows, 1);
    let mut bed = vec![Coal::default(); w * rows];
    for (i, c) in bed.iter_mut().enumerate() {
        let (x, y) = (i % w, i / w);
        let off = vec2(bend[i], bend[y * w + (x + w / 2) % w]) * 0.7;
        let p = vec2(x as f32, y as f32) + off;
        let near = (x as f32 / pitch) as usize;
        let (mut first, mut second) = ((f32::MAX, 0), (f32::MAX, 0));
        for gx in near.saturating_sub(1)..(near + 4).min(nx) {
            for gy in 0..ny {
                let k = gy * nx + gx;
                let d = ((p - lumps[k].at) * vec2(1.0, 1.2)).length() - lumps[k].size;
                if d < first.0 {
                    second = first;
                    first = (d, k);
                } else if d < second.0 {
                    second = (d, k);
                }
            }
        }
        let (a, b) = (&lumps[first.1], &lumps[second.1]);
        let top = rows as f32 * (0.36 + 0.2 * heaps[x]).clamp(0.05, 0.75);
        // Round lumps on top of the heap, a pixel or two of soft edge.
        let round = 0.5 * (first.0 + a.size - 0.4 * pitch).max(0.0);
        let gap = (second.0 - first.0).max(0.0);
        *c = Coal {
            cover: ((y as f32 - top - round) / 1.8 + 0.5).clamp(0.0, 1.0),
            // Brightest in the crack, reddening the lumps' flanks; some
            // cracks dark, deeper ones hotter.
            seam: (-gap / 1.7).exp()
                * (0.1 + 0.9 * (a.glows * b.glows).sqrt())
                * (0.55 + 0.45 * y as f32 / rows as f32),
            glows: (a.glows - 0.72).max(0.0) / 0.28,
            phase: a.phase,
        };
    }
    bed
}

/// The flames' colour for each of `PLACES` places across and 256 heats:
/// the colours' floor for the cooler half, their top for the hot core,
/// then towards `bright`, fading into the ground where it is cool.
fn colour_table(colours: palette::VisualPalette, ground: Color32, bright: Color32) -> Vec<Color32> {
    let mut lut = Vec::with_capacity(PLACES * 256);
    for p in 0..PLACES {
        let place = p as f32 / (PLACES - 1) as f32;
        for i in 0..256 {
            let v = i as f32 / 255.0;
            let level = v.powf(0.65);
            let mut c = colours.at(level, place);
            if v > 0.7 {
                c = c.lerp_to_gamma(bright, (v - 0.7) / 0.3 * 0.7);
            }
            // Fading into the ground over a narrow band of heat: crisp
            // edges to the tongues.
            let a = ((v - 0.03) / 0.22).clamp(0.0, 1.0);
            lut.push(ground.lerp_to_gamma(c, a * a * (3.0 - 2.0 * a)));
        }
    }
    lut
}

/// The cooling map: noise gathered into soft blobs taller than wide, the
/// contrast raised, with a finer octave of it over them; a mean of 1.
fn cooling_map(rng: &mut Rng, w: usize, rows: usize) -> Vec<f32> {
    let coarse = cooling_blobs(rng, w, rows, COOL_ACROSS, COOL_DOWN);
    let fine = cooling_blobs(rng, w, rows, FINE_ACROSS, FINE_DOWN);
    coarse
        .iter()
        .zip(&fine)
        .map(|(c, f)| c * (1.0 - FINE_SHARE) + f * FINE_SHARE)
        .collect()
}

/// Noise gathered into blobs `across` by `down` pixels (three box blurs,
/// wrapping both ways, so it tiles as it rises), spread to 0–1 and raised
/// to `COOL_CONTRAST`: a few strong blobs breaking the tongues, gentle
/// cooling between them; a mean of 1.
fn cooling_blobs(rng: &mut Rng, w: usize, rows: usize, across: usize, down: usize) -> Vec<f32> {
    let mut map = blobs(rng, w, rows, across, down);
    let (lo, hi) = map
        .iter()
        .fold((f32::MAX, f32::MIN), |(lo, hi), &v| (lo.min(v), hi.max(v)));
    for v in &mut map {
        let t = if hi > lo { (*v - lo) / (hi - lo) } else { 0.5 };
        *v = t.powf(COOL_CONTRAST);
    }
    let mean = map.iter().sum::<f32>() / map.len() as f32;
    if mean > 0.0 {
        for v in &mut map {
            *v /= mean;
        }
    }
    map
}

/// The swirl: noise gathered into wide soft blobs, a mean of 0 and a
/// spread (root mean square) of 1.
fn swirl_map(rng: &mut Rng, w: usize, rows: usize) -> Vec<f32> {
    streaks(rng, w, rows, SWIRL_ACROSS, SWIRL_DOWN)
}

/// Noise gathered into blobs `across` by `down` pixels, a mean of 0 and a
/// spread of 1.
fn streaks(rng: &mut Rng, w: usize, rows: usize, across: usize, down: usize) -> Vec<f32> {
    let mut map = blobs(rng, w, rows, across, down);
    let mean = map.iter().sum::<f32>() / map.len() as f32;
    let spread = (map.iter().map(|v| (v - mean) * (v - mean)).sum::<f32>() / map.len() as f32)
        .sqrt();
    for v in &mut map {
        *v = if spread > 0.0 { (*v - mean) / spread } else { 0.0 };
    }
    map
}

/// White noise blurred three times by boxes `across` by `down` pixels,
/// wrapping both ways.
fn blobs(rng: &mut Rng, w: usize, rows: usize, across: usize, down: usize) -> Vec<f32> {
    let mut map: Vec<f32> = (0..w * rows).map(|_| rng.unit()).collect();
    let mut tmp = vec![0.0; w * rows];
    for _ in 0..3 {
        blur(&map, &mut tmp, w, rows, across, true);
        blur(&tmp, &mut map, w, rows, down, false);
    }
    map
}

/// The glow about the flames: `heat`, in blocks of `BLOOM` pixels, spread
/// three times to their neighbours (not wrapping: the hot base would
/// light the top), in the colours' upper part, premultiplied with no
/// coverage so it is added to what is under it; and the smoke, in the same
/// blocks, lit from under it.
fn bloom_image(
    heat: &[f32],
    smoke: &[f32],
    w: usize,
    h: usize,
    colours: palette::VisualPalette,
) -> ColorImage {
    let (bw, bh) = (w.div_ceil(BLOOM), h.div_ceil(BLOOM));
    let mut blocks = heat.to_vec();
    let mut tmp = vec![0.0; bw * bh];
    for _ in 0..3 {
        for y in 0..bh {
            for x in 0..bw {
                let at = |x: usize| blocks[y * bw + x];
                let (l, r) = (at(x.saturating_sub(1)), at((x + 1).min(bw - 1)));
                tmp[y * bw + x] = 0.25 * l + 0.5 * at(x) + 0.25 * r;
            }
        }
        for y in 0..bh {
            for x in 0..bw {
                let at = |y: usize| tmp[y * bw + x];
                let (u, d) = (at(y.saturating_sub(1)), at((y + 1).min(bh - 1)));
                blocks[y * bw + x] = 0.25 * u + 0.5 * at(y) + 0.25 * d;
            }
        }
    }
    let mut image = ColorImage::filled([bw, bh], Color32::TRANSPARENT);
    let across = 1.0 / (bw - 1).max(1) as f32;
    for (i, out) in image.pixels.iter_mut().enumerate() {
        let v = blocks[i];
        let place = (i % bw) as f32 * across;
        if v > 0.005 {
            *out = glow(colours.at(0.5, place), BLOOM_LIGHT * v.sqrt());
        }
        // The smoke redder near the fire, greyer above it.
        let up = 1.0 - (i / bw) as f32 / bh as f32;
        let grey = Color32::from_gray(150);
        let lit = glow(
            colours.at(0.5, place).lerp_to_gamma(grey, 0.35 + 0.45 * up),
            SMOKE_LIGHT * smoke[i],
        );
        let add = |a: u8, b: u8| a.saturating_add(b);
        *out = Color32::from_rgba_premultiplied(
            add(out.r(), lit.r()),
            add(out.g(), lit.g()),
            add(out.b(), lit.b()),
            0,
        );
    }
    image
}

/// A box blur of `from` into `to`, `radius` pixels either way across or
/// down, wrapping. The box's sum slides on, a pixel in and one out: summed
/// anew at each pixel, the maps took 70 ms, in every frame of a window being
/// resized.
fn blur(from: &[f32], to: &mut [f32], w: usize, rows: usize, radius: usize, across: bool) {
    let count = (2 * radius + 1) as f32;
    // The place `k` pixels before `i` of `n`, round the edge.
    let before = |i: usize, k: usize, n: usize| (i + n * k - k) % n;
    if across {
        for (from, to) in from.chunks_exact(w).zip(to.chunks_exact_mut(w)) {
            let mut sum: f32 = (0..=2 * radius).map(|k| from[before(k, radius, w)]).sum();
            for (x, to) in to.iter_mut().enumerate() {
                *to = sum / count;
                sum += from[(x + radius + 1) % w] - from[before(x, radius, w)];
            }
        }
        return;
    }
    let row = |y: usize| &from[y * w..(y + 1) * w];
    let mut sums = vec![0.0f32; w];
    for k in 0..=2 * radius {
        for (sum, v) in sums.iter_mut().zip(row(before(k, radius, rows))) {
            *sum += v;
        }
    }
    for (y, to) in to.chunks_exact_mut(w).enumerate() {
        let (enters, leaves) = (row((y + radius + 1) % rows), row(before(y, radius, rows)));
        for (((to, sum), enters), leaves) in to.iter_mut().zip(&mut sums).zip(enters).zip(leaves) {
            *to = *sum / count;
            *sum += enters - leaves;
        }
    }
}

/// Heat put into the grid about `at`, `heat` in the middle falling to
/// nothing at `radius`, where there is less.
fn stamp(grid: &mut [f32], w: usize, h: usize, at: Pos2, radius: f32, heat: f32) {
    if heat <= 0.0 || radius <= 0.0 {
        return;
    }
    let (x0, x1) = ((at.x - radius).floor().max(0.0), (at.x + radius).ceil());
    let (y0, y1) = ((at.y - radius).floor().max(0.0), (at.y + radius).ceil());
    for y in y0 as usize..(y1 as usize + 1).min(h) {
        for x in x0 as usize..(x1 as usize + 1).min(w) {
            let d = (pos2(x as f32, y as f32) - at).length() / radius;
            if d < 1.0 {
                let v = heat * (1.0 - d * d);
                let cell = &mut grid[y * w + x];
                *cell = cell.max(v);
            }
        }
    }
}

/// The fire's pixels for a display of `size` points.
fn pixels_for(size: Vec2) -> (usize, usize) {
    if size.x < 1.0 || size.y < 1.0 {
        return (0, 0);
    }
    (
        ((size.x / POINTS).round() as usize).clamp(1, MAX_WIDTH),
        ((size.y / POINTS).round() as usize).max(1),
    )
}

impl Scene for Fire {
    fn needs(&self, _size: Vec2) -> Needs {
        Needs {
            onsets: Some(OnsetLayout { bands: BANDS, groups: CRACKLES }),
            notes: false,
        }
    }

    fn hear(&mut self, sound: &Sound, size: Vec2) {
        let _ = size;
        self.beat.hear(sound);
        self.starts = sound.starts(CRACKLES);
        let levels = sound.levels(BANDS);
        self.feed(levels.as_deref(), sound.clock.moved(), sound.clock.dt_heard, size);
    }

    fn paint(&mut self, painter: &Painter, rect: Rect) {
        Fire::paint(self, painter, rect);
    }

    fn active(&self) -> bool {
        Fire::active(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::analysis::BeatInfo;
    use crate::audio::analysis::Driven;

    impl Driven<Fire> {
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


    /// The heat of each row, the top first.
    fn rows(f: &Fire) -> Vec<f32> {
        f.heat
            .chunks(f.width)
            .map(|r| r.iter().sum::<f32>() / f.width as f32)
            .collect()
    }

    #[test]
    fn flames_rise_with_the_sound_and_burn_out() {
        let mut f = Driven::new(Fire::new());
        let size = vec2(300.0, 90.0);
        let loud = vec![0.9; BANDS];
        for _ in 0..60 {
            f.feed(Some(&loud), true, 0.02, size);
        }
        assert!(f.active());
        let r = rows(&f);
        // Hot at the bottom, cooler going up, reaching past the middle
        // (a level held, at its mean: under half the heat its rises give).
        assert!(r[r.len() - 1] > 0.25, "{r:?}");
        assert!(r[r.len() / 2] > 0.05, "{r:?}");
        assert!(r[0] < r[r.len() - 1]);
        // Paused, it stands, the sparks too.
        let before = f.heat.clone();
        let time = f.time;
        let sparks: Vec<Pos2> = f.sparks.iter().map(|s| s.at).collect();
        assert!(!sparks.is_empty());
        f.feed(Some(&loud), false, 0.02, size);
        assert_eq!(f.heat, before);
        assert_eq!(f.time, time);
        assert_eq!(f.sparks.iter().map(|s| s.at).collect::<Vec<_>>(), sparks);
        // Quiet bands light nothing; stopped, it burns out.
        for _ in 0..200 {
            f.feed(None, true, 0.02, size);
        }
        assert!(!f.active());
        let quiet = vec![0.2; BANDS];
        for _ in 0..30 {
            f.feed(Some(&quiet), true, 0.02, size);
        }
        assert!(!f.active());
    }

    /// Loud music moves within a tenth of the levels' range: the flames
    /// leap with it all the same.
    #[test]
    fn flames_leap_with_a_loud_bands_course() {
        let mut f = Fire::new();
        let size = vec2(300.0, 90.0);
        let (mut high, mut low) = (0.0, 0.0);
        for frame in 0..400 {
            let up = frame / 12 % 2 == 0;
            let level = if up { 0.82 } else { 0.72 };
            f.feed(Some(&[level; BANDS]), true, 0.02, size);
            if frame >= 200 && frame % 12 == 11 {
                let mean = f.source.iter().sum::<f32>() / f.width as f32;
                if up {
                    high += mean;
                } else {
                    low += mean;
                }
            }
        }
        assert!(high > 2.5 * low, "{high} {low}");
    }

    #[test]
    fn the_bass_burns_on_the_left() {
        let mut f = Fire::new();
        let size = vec2(300.0, 90.0);
        let mut bass = vec![0.0; BANDS];
        bass[..BANDS / 4].fill(1.0);
        // Allow the flames to settle.
        for _ in 0..120 {
            f.feed(Some(&bass), true, 0.02, size);
        }
        let w = f.width;
        let half = |left: bool| -> f32 {
            f.heat
                .chunks(w)
                .flat_map(|r| if left { &r[..w / 2] } else { &r[w / 2..] })
                .sum()
        };
        assert!(half(true) > 10.0 * half(false).max(0.01));
    }

    #[test]
    fn the_grid_fits() {
        assert_eq!(pixels_for(vec2(300.0, 90.0)), (300, 90));
        assert_eq!(pixels_for(vec2(4000.0, 90.0)).0, MAX_WIDTH);
        assert_eq!(pixels_for(vec2(0.0, 90.0)), (0, 0));
    }

    #[test]
    fn no_old_heat_is_left_between_the_flames() {
        let mut f = Fire::new();
        f.feed(None, true, 0.0, vec2(300.0, 90.0));
        f.heat.fill(1.0);
        for _ in 0..=f.height {
            f.step(1.0 / STEP_HZ, 1.0);
        }
        assert!(f.heat.iter().all(|&v| v == 0.0));
        assert!(!f.active());
    }

    #[test]
    fn the_flame_reaches_the_middle_within_a_fifth_of_a_second() {
        let mut f = Fire::new();
        let size = vec2(300.0, 90.0);
        for _ in 0..10 {
            f.feed(Some(&[0.9; BANDS]), true, 0.02, size);
        }
        assert!(rows(&f)[f.height / 2] > 0.05);
        assert!(f.heat.iter().all(|&v| (0.0..=1.0).contains(&v)));
    }

    #[test]
    fn a_bass_beat_throws_a_plume_above_the_steady_flame() {
        let size = vec2(300.0, 90.0);
        let steady = [0.5; BANDS];
        let mut pulse = steady;
        pulse[..BANDS / 6].fill(0.95);
        let warm = || {
            let mut f = Fire::new();
            for _ in 0..100 {
                f.feed(Some(&steady), true, 0.02, size);
            }
            f
        };
        let (mut calm, mut beat) = (warm(), warm());
        for _ in 0..10 {
            calm.feed(Some(&steady), true, 0.02, size);
            beat.feed(Some(&pulse), true, 0.02, size);
        }
        let high_heat = |f: &Fire| f.heat[..f.width * (f.height / 2)].iter().sum::<f32>();
        assert!(high_heat(&beat) > high_heat(&calm) + 5.0);
    }

    #[test]
    fn a_strong_beat_sends_a_fireball_up_that_bursts() {
        let size = vec2(300.0, 90.0);
        let mut f = Driven::new(Fire::new());
        let steady = [0.5; BANDS];
        // A steady opening should not launch a ball.
        for _ in 0..120 {
            f.feed(Some(&steady), true, 0.02, size);
        }
        assert!(f.balls.is_empty());
        let mut pulse = steady;
        pulse[..BANDS / 6].fill(1.0);
        f.feed(Some(&pulse), true, 0.02, size);
        let ball = f.balls.iter().find(|b| !b.fragment).expect("a fireball");
        assert!(ball.bursts);
        let (start, top) = (ball.at.y, ball.top);
        // It climbs, putting its heat in the grid where it is.
        for _ in 0..10 {
            f.feed(Some(&steady), true, 0.02, size);
        }
        let ball = f.balls.iter().find(|b| !b.fragment).unwrap();
        assert!(ball.at.y < start - 3.0, "{} {start}", ball.at.y);
        let (x, y) = (ball.at.x as usize, ball.at.y as usize);
        assert!(f.heat[y * f.width + x.min(f.width - 1)] > 0.5);
        // At the top it bursts: a blast, fragments, sparks.
        let mut burst = false;
        for _ in 0..((top / 0.02) as usize + 2) {
            f.feed(Some(&steady), true, 0.02, size);
            burst |= !f.blasts.is_empty();
        }
        assert!(burst);
        assert!(f.balls.iter().any(|b| b.fragment));
        assert!(f.sparks.len() > 20);
        // Stopped, all goes.
        for _ in 0..150 {
            f.feed(None, true, 0.02, size);
        }
        assert!(!f.active());
    }

    #[test]
    fn the_fire_keeps_to_the_beats_of_the_bar() {
        let size = vec2(300.0, 90.0);
        let mut f = Driven::new(Fire::new());
        let steady = [0.5; BANDS];
        for _ in 0..120 {
            f.feed(Some(&steady), true, 0.02, size);
        }
        assert!(f.balls.is_empty());
        // The sound stays steady: the beats of the bar alone, one every
        // 25 frames (120 a minute), bring the balls and the embers.
        let (mut early, mut late, mut launched) = (0, 0, Vec::new());
        for frame in 0..500usize {
            let struck = frame % 25 == 0;
            let phase = (frame % 25) as f32 / 25.0;
            f.scene.beat.rhythm = BeatInfo {
                bpm: 120.0,
                locked: true,
                phase,
                count: (frame / 25) as u32,
                struck,
                hit: struck.then_some(0.9),
                ..BeatInfo::default()
            };
            let balls = f.balls.iter().filter(|b| !b.fragment).count();
            f.feed(Some(&steady), true, 0.02, size);
            if f.balls.iter().filter(|b| !b.fragment).count() > balls {
                launched.push(frame);
            }
            if struck {
                assert!(f.beat.kick() >= 0.9, "{frame}");
            }
            let new = f.sparks.iter().filter(|s| s.age == 0.0).count();
            if (1..10).contains(&(frame % 25)) {
                early += new;
            } else if frame % 25 >= 16 {
                late += new;
            }
        }
        assert!(!launched.is_empty());
        assert!(launched.iter().all(|f| f % 25 == 0), "{launched:?}");
        assert!(late > early * 3 / 2, "{early} {late}");
    }

    /// How the flames follow a real file (`METALAMP_SAMPLE`, 20 s from
    /// `METALAMP_FROM` s, 60 by default): the flames' height against the
    /// bass, frame by frame at 50 a second.
    #[test]
    #[ignore]
    fn flames_follow_a_real_file() {
        let mut f = Fire::new();
        let size = vec2(600.0, 100.0);
        let (mut bass, mut height, mut source) = (Vec::new(), Vec::new(), Vec::new());
        for levels in crate::ui::visual::tests::real_file_levels(BANDS) {
            f.feed(Some(&levels), true, 0.02, size);
            bass.push(levels[..8].iter().sum::<f32>() / 8.0);
            // Each column's flame: the highest row over a quarter heat.
            let (w, h) = (f.width, f.height);
            let left = w / 6;
            source.push(f.source[..left].iter().sum::<f32>() / left as f32);
            let tall = (0..left)
                .map(|x| {
                    (0..h)
                        .find(|&y| f.heat[y * w + x] > 0.25)
                        .map_or(0.0, |y| 1.0 - y as f32 / h as f32)
                })
                .sum::<f32>()
                / left as f32;
            height.push(tall);
        }
        let stats = |v: &[f32]| {
            let m = v.iter().sum::<f32>() / v.len() as f32;
            let s = (v.iter().map(|x| (x - m) * (x - m)).sum::<f32>() / v.len() as f32).sqrt();
            (m, s)
        };
        let (bm, bs) = stats(&bass);
        let (hm, hs) = stats(&height);
        let correlation = |lag: usize| {
            let n = bass.len() - lag;
            (0..n)
                .map(|i| (bass[i] - bm) * (height[i + lag] - hm))
                .sum::<f32>()
                / n as f32
                / (bs * hs)
        };
        let (sm, ss) = stats(&source);
        println!("bass {bm:.3} ± {bs:.3}, source {sm:.3} ± {ss:.3}, height {hm:.3} ± {hs:.3}");
        for lag in [0, 2, 4, 6, 8, 10, 15, 20] {
            println!("lag {:3} ms: correlation {:.2}", lag * 20, correlation(lag));
        }
        for i in (0..100).step_by(2) {
            let bar = |v: f32| "#".repeat((v * 40.0) as usize);
            println!(
                "{:5.2} {:<30} {:<30} {}",
                bass[i],
                bar(bass[i] * 0.75),
                bar(source[i] * 0.75),
                bar(height[i] * 0.75)
            );
        }
    }

    #[test]
    fn a_note_cracks_a_coal_and_the_bed_cools() {
        let size = vec2(400.0, 100.0);
        let mut f = Fire::new();
        let steady = [0.7; BANDS];
        for _ in 0..60 {
            f.feed(Some(&steady), true, 0.02, size);
        }
        assert_eq!(f.bed, 1.0);
        assert!(f.glow.iter().all(|&g| g > 0.05));
        assert!(f.coals.iter().any(|c| c.cover > 0.9 && c.seam > 0.5));
        let near = |f: &Fire| {
            let at = 400.0 * 6.5 / CRACKLES as f32;
            f.sparks.iter().filter(|s| s.age < 0.03 && (s.at.x - at).abs() < 40.0).count()
        };
        let before = near(&f);
        f.starts = vec![0.0; CRACKLES];
        f.starts[6] = 1.0;
        f.feed(Some(&steady), true, 0.02, size);
        assert!(near(&f) >= before + 5, "{before} {}", near(&f));
        // Its flight is kept behind each.
        for _ in 0..5 {
            f.feed(Some(&steady), true, 0.02, size);
        }
        assert!(f.sparks.iter().filter(|s| s.age > 0.08).all(|s| s.trail[0].y != s.trail[4].y));
        // Stopped, the bed goes after the flames.
        for _ in 0..50 {
            f.feed(None, true, 0.02, size);
        }
        assert!(f.bed > 0.0 && f.bed < 1.0 && f.active());
        for _ in 0..150 {
            f.feed(None, true, 0.02, size);
        }
        assert!(!f.active());
        // No room for coals in a low display.
        assert!(coal_bed(&mut Rng::default(), 200, 36).is_empty());
    }

    #[test]
    fn the_blur_is_the_mean_of_its_box_round_the_edges() {
        let mut rng = Rng::default();
        for (w, rows, radius) in [(1, 1, 2), (3, 2, 7), (40, 64, 10), (90, 30, 1)] {
            let from: Vec<f32> = (0..w * rows).map(|_| rng.unit()).collect();
            let mut to = vec![0.0; w * rows];
            for across in [true, false] {
                blur(&from, &mut to, w, rows, radius, across);
                for (i, &v) in to.iter().enumerate() {
                    let (x, y) = ((i % w) as isize, (i / w) as isize);
                    let r = radius as isize;
                    let sum: f32 = (-r..=r)
                        .map(|k| {
                            let (x, y) = if across { (x + k, y) } else { (x, y + k) };
                            from[y.rem_euclid(rows as isize) as usize * w + x.rem_euclid(w as isize) as usize]
                        })
                        .sum();
                    let mean = sum / (2 * radius + 1) as f32;
                    assert!((v - mean).abs() < 1e-4, "{w} by {rows}, {radius}: {v} for {mean}");
                }
            }
        }
    }

    #[test]
    fn heat_is_stamped_round_and_within_the_grid() {
        let (w, h) = (20, 10);
        let mut grid = vec![0.0; w * h];
        stamp(&mut grid, w, h, pos2(0.0, 9.0), 4.0, 1.0);
        assert_eq!(grid[9 * w], 1.0);
        assert!(grid[9 * w + 3] > 0.0 && grid[9 * w + 3] < 1.0);
        assert_eq!(grid[9 * w + 4], 0.0);
        assert!(grid.iter().all(|v| (0.0..=1.0).contains(v)));
    }
}
