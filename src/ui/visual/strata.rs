//! Strata: a string per band of the analyzer, the bass in front at the
//! bottom and the higher bands behind it, higher and fainter, all held
//! at a nut on the left, where they gather, and fanning out to the right,
//! a veil hanging from each. Each column of levels comes in at the nut
//! and runs right along the strings, as a wave sent down a rope: the loud
//! moments travel away as swells, the strings waving under them together,
//! a layer a little after the one before it, so they flow as silk (the
//! treble also trembles, short and quick). What is loud is bright, what
//! is quiet a dim thread, and a note struck runs along its string as a
//! light. A beat flares at the nut and plucks the strings: a bump of
//! light runs to the free end, on the bass strings most. The columns
//! move by the sound heard (a share of a column at a time, so they
//! glide); paused, all stands; stopped, silence comes in until the
//! strings are still, then they go.

use std::collections::VecDeque;
use std::f32::consts::TAU;

use egui::{Color32, Mesh, Painter, Pos2, Rect, Shape, Vec2, pos2, vec2};

use super::draw::{ellipse, glow, haze, ribbon, smoothed};
use super::scene::{Beat, Scene, Sound};
use crate::palette;
use crate::settings::Visual;

/// A column of levels comes in every `COLUMN_S` and moves `PITCH`
/// points along the strings.
const COLUMN_S: f32 = 0.02;
const PITCH: f32 = 2.0;
/// A string every `SPACING` points at the free end, in the lower `ROOM`
/// of the display (`FEWEST`–`MOST` strings), over a `FOOT` of the height
/// kept for the lowest one's swing (points at most).
const SPACING: f32 = 4.0;
const ROOM: f32 = 0.7;
const FEWEST: usize = 6;
const MOST: usize = 32;
const FOOT: (f32, f32) = (0.07, 8.0);
/// At the nut the strings take `FAN` of the room they take at the free
/// end; they spread over the first `SPREAD` of the width.
const FAN: f32 = 0.22;
const SPREAD: f32 = 0.4;
/// A string is still at the nut and swings fully from `ANCHOR` of the
/// width on.
const ANCHOR: f32 = 0.1;
/// A swell at full level rises `RISE` spacings (levels raised to
/// `POWER`), `LIFT` of it a rise and the rest a swing either way.
const RISE: f32 = 6.5;
const POWER: f32 = 2.0;
const LIFT: f32 = 0.35;
/// The wave they all go by: `WAVE_LONG` points long on the bass, down to
/// `WAVE_SHORT` on the treble, `HZ` times a second, each string `LAG` of
/// a turn after the one in front; the treble's tremble, `TREMBLE` of the
/// swing at the back, `TREMBLE_LONG` points long, `TREMBLE_HZ`.
const WAVE_LONG: f32 = 190.0;
const WAVE_SHORT: f32 = 95.0;
const HZ: f32 = 1.3;
const LAG: f32 = 0.07;
const TREMBLE: f32 = 0.22;
const TREMBLE_LONG: f32 = 31.0;
const TREMBLE_HZ: f32 = 4.2;
/// A pluck runs `PLUCK_SPEED` widths a second, `PLUCK_WIDTH` of the width
/// wide, `PLUCK` spacings high at full strength on the lowest string,
/// and goes once past `PLUCK_END` of the width.
const PLUCK_SPEED: f32 = 1.5;
const PLUCK_WIDTH: f32 = 0.05;
const PLUCK: f32 = 3.5;
const PLUCK_END: f32 = 1.3;
/// The strings fade to `1 - FADE` of their light at the free end; the
/// one furthest back is `FAINTER` fainter.
const FADE: f32 = 0.6;
const FAINTER: f32 = 0.35;
/// The string's width, and how much wider the loudest and a pluck are.
const WIDTH: f32 = 0.9;
const WIDER: f32 = 0.9;
/// The veil hangs this many points down from its string and hides
/// `VEILS` of what is behind it.
const VEIL: f32 = 20.0;
const VEILS: f32 = 0.86;

pub struct Strata {
    /// The columns, newest first (at the nut): the bands' levels, the
    /// lowest band first.
    columns: VecDeque<Vec<f32>>,
    /// The share of the next column already in: the columns stand that
    /// far right of their places.
    due: f32,
    /// The sound heard, in seconds: the vibration's clock.
    time: f32,
    /// The beat heard and the tempo (`scene::Beat`), set before each feed.
    pub beat: Beat,
    /// The plucks running: their place (a share of the width from the
    /// nut) and strength.
    plucks: Vec<(f32, f32)>,
}

impl Default for Strata {
    fn default() -> Self {
        Self::new()
    }
}

impl Strata {
    pub fn new() -> Strata {
        Strata {
            columns: VecDeque::new(),
            due: 0.0,
            time: 0.0,
            beat: Beat::new(),
            plucks: Vec::new(),
        }
    }

    /// How many strings a display `height` points high shows: the bands
    /// of the levels fed.
    pub fn lines(height: f32) -> usize {
        ((height * ROOM / SPACING) as usize).clamp(FEWEST, MOST)
    }

    /// Moves on with `heard`: the levels heard now (`lines` bands) and the
    /// seconds of sound heard since the frame before (0: paused, all
    /// stands); `None`: nothing is heard, and silence comes in for `dt`
    /// seconds. `size` is the display's.
    pub fn feed(&mut self, heard: Option<(&[f32], f32)>, dt: f32, size: Vec2) {
        let bands = Self::lines(size.y);
        let cap = ((size.x / PITCH) as usize).clamp(8, 2048) + 2;
        if self.columns.front().is_some_and(|c| c.len() != bands) {
            self.columns.clear();
        }
        let (column, seconds) = match heard {
            Some((levels, seconds)) => {
                if self.columns.is_empty() {
                    // Still strings across from the start.
                    self.columns = VecDeque::from(vec![vec![0.0; bands]; cap]);
                }
                let mut column = levels.to_vec();
                column.resize(bands, 0.0);
                (column, seconds)
            }
            None if !self.still() => (vec![0.0; bands], dt),
            None => {
                *self = Strata::new();
                return;
            }
        };
        if seconds <= 0.0 {
            return;
        }
        self.time += seconds;
        let struck = self.beat.struck();
        for pluck in &mut self.plucks {
            pluck.0 += PLUCK_SPEED * seconds;
        }
        self.plucks.retain(|p| p.0 < PLUCK_END);
        if let Some(strength) = struck {
            self.plucks.push((0.0, strength));
        }
        self.due += seconds / COLUMN_S;
        let new = self.due as usize;
        self.due -= new as f32;
        for _ in 0..new.min(cap) {
            self.columns.push_front(column.clone());
        }
        while self.columns.len() > cap {
            self.columns.pop_back();
        }
    }

    /// Nothing moves the strings any more.
    fn still(&self) -> bool {
        self.plucks.is_empty() && self.columns.iter().all(|c| c.iter().all(|&l| l <= 0.0))
    }

    /// Something still shows: keep repainting.
    pub fn active(&self) -> bool {
        !self.columns.is_empty()
    }

    /// How far string `band` of `bands` stands off its base line at `x`
    /// points from the nut in a display `width` wide, at `level` (0–1)
    /// there: the swell's rise and swing, and the plucks passing.
    fn offset(&self, band: usize, bands: usize, x: f32, width: f32, level: f32) -> f32 {
        let depth = band as f32 / (bands - 1).max(1) as f32;
        let u = x / width.max(1.0);
        let hold = smoothstep(u / ANCHOR);
        let h = level.clamp(0.0, 1.0).powf(POWER);
        let wave = lerp(WAVE_LONG, WAVE_SHORT, depth);
        // In turns kept small: the clock runs for hours.
        let turn = |long: f32, hz: f32| x / long - (hz * self.time).fract();
        let swing = (TAU * (turn(wave, HZ) - LAG * band as f32)).sin();
        let tremble = (TAU * (turn(TREMBLE_LONG, TREMBLE_HZ) + 0.27 * band as f32)).sin();
        let swing = swing + TREMBLE * depth * (tremble - swing);
        let swell = RISE * SPACING * h * (LIFT + (1.0 - LIFT) * swing);
        let pluck = PLUCK * SPACING * (1.0 - depth).powf(1.5) * self.pluck_at(u);
        hold * (swell + pluck)
    }

    /// The plucks' height at `u` (a share of the width from the nut),
    /// each fading as it runs.
    fn pluck_at(&self, u: f32) -> f32 {
        self.plucks
            .iter()
            .map(|&(at, strength)| {
                let d = (u - at) / PLUCK_WIDTH;
                strength * (-d * d).exp() * (1.0 - 0.6 * (at / PLUCK_END))
            })
            .sum()
    }

    /// The strings, the highest band first, each with its veil, which
    /// hides most of what is behind it, its glow over that and itself.
    /// The light they come from at the nut lies over them.
    pub fn paint(&self, painter: &Painter, rect: Rect) {
        let Some(bands) = self.columns.front().map(Vec::len) else {
            return;
        };
        if bands == 0 || rect.width() < 8.0 || rect.height() < 8.0 {
            return;
        }
        let painter = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
        let ground = palette::list_bg();
        let colours = palette::visual_for(Visual::Strata);
        let dark = colours.is_dark();
        let (width, left) = (rect.width(), rect.left());
        let bottom = rect.bottom() - 1.0 - (rect.height() * FOOT.0).min(FOOT.1);
        let full = SPACING * (bands - 1) as f32;
        let middle = bottom - full / 2.0;
        let kick = self.beat.kick();
        // The places along the strings: the nut, then each column's,
        // a share of a column further right than its own.
        let places: Vec<f32> = std::iter::once(0.0)
            .chain(
                (0..self.columns.len())
                    .map(|i| (i as f32 + self.due) * PITCH)
                    .filter(|&x| x > 0.0),
            )
            .take_while(|&x| x <= width + PITCH)
            .collect();
        let mut mesh = Mesh::default();
        for band in (0..bands).rev() {
            let depth = band as f32 / (bands - 1).max(1) as f32;
            let own = bottom - SPACING * band as f32;
            let levels: Vec<f32> = self.columns.iter().map(|c| c[band]).collect();
            let levels = smoothed(&levels);
            // The nut takes the newest column's level, and each column
            // after it its own.
            let level_at = |j: usize| levels[j.min(levels.len() - 1)];
            let points: Vec<Pos2> = places
                .iter()
                .enumerate()
                .map(|(j, &x)| {
                    let base = middle + (own - middle) * spread(x / width);
                    let level = level_at(j.saturating_sub(1));
                    pos2(left + x, base - self.offset(band, bands, x, width, level))
                })
                .collect();
            // The light at each point: the loudness there, more where a
            // note starts (it is louder than what is ahead of it) and
            // under a pluck; and how pale it is.
            let back = 1.0 - FAINTER * depth;
            let lights: Vec<(Color32, f32, f32)> = places
                .iter()
                .enumerate()
                .map(|(j, &x)| {
                    let u = (x / width).min(1.0);
                    let j = j.saturating_sub(1);
                    let h = level_at(j).clamp(0.0, 1.0).powf(POWER);
                    let rose = ((level_at(j) - level_at(j + 4) - 0.02) * 5.0).clamp(0.0, 1.0);
                    let pluck = (self.pluck_at(u) * (1.0 - depth).powf(1.2)).clamp(0.0, 1.0);
                    let struck = (rose * h.sqrt() + 0.8 * pluck).min(1.0);
                    let lit = 0.16 + 0.95 * h.powf(0.75) + 0.6 * struck;
                    let fade = back * (1.0 - FADE * u.powf(1.3));
                    let c = colours
                        .at((0.35 + h.sqrt()).min(1.0), depth)
                        .lerp_to_gamma(colours.peak(depth), (0.75 * struck + 0.25 * h * h).min(1.0));
                    (c, lit.min(1.0) * fade, struck)
                })
                .collect();
            Self::veil(&mut mesh, &points, ground, |j| {
                let u = places[j] / width;
                // Silk shines where it faces the light, at the nut.
                let (a, b) = (points[j.saturating_sub(3)], points[(j + 3).min(points.len() - 1)]);
                let steep = (a.y - b.y) / (b.x - a.x).max(1e-3);
                let sheen = 0.5 - 0.5 * (steep * 1.6).clamp(-1.0, 1.0);
                (
                    (VEIL * spread(u)).min(rect.height() * 0.3),
                    colours.at(0.9, depth),
                    lights[j].1 * (0.12 + 0.42 * sheen),
                )
            });
            if dark {
                // Blurred anyway: every other point does.
                let sparse: Vec<Pos2> = points.iter().copied().step_by(2).collect();
                haze(&mut mesh, &sparse, 5.0, |i, _| {
                    let (c, lit, struck) = lights[2 * i];
                    glow(c, lit * (0.22 * lit + 0.3 * struck), true)
                });
            }
            ribbon(
                &mut mesh,
                &points,
                |j| (WIDTH + WIDER * (lights[j].1 * 0.6 + lights[j].2 * 0.4)) / 2.0,
                |j, _| lights[j].0.gamma_multiply(lights[j].1),
                false,
            );
        }
        // The nut: the light the strings come out of, flaring on a beat.
        let half = full * FAN / 2.0 + 4.0;
        let nut = pos2(left, middle);
        for (depth, reach, light) in [
            (0.45, vec2(26.0 + 50.0 * kick, half * (1.7 + 1.3 * kick)), 0.2 + 0.4 * kick),
            (0.2, vec2(5.0 + 9.0 * kick, half * 1.15), 0.5 + 0.5 * kick),
        ] {
            let c = colours.at(1.0, depth).lerp_to_gamma(colours.peak(depth), 0.5 * kick);
            ellipse(&mut mesh, nut, reach, glow(c, light, dark));
        }
        painter.add(Shape::mesh(mesh));
    }

    /// The veil hanging from the string through `points`: at every other
    /// one `hang(j)` tells how far down, its colour and its light.
    fn veil(
        mesh: &mut Mesh,
        points: &[Pos2],
        ground: Color32,
        hang: impl Fn(usize) -> (f32, Color32, f32),
    ) {
        let first = mesh.vertices.len() as u32;
        let mut rows = 0;
        for (j, &p) in points.iter().enumerate().step_by(2) {
            let (down, colour, light) = hang(j);
            for (at, veiled, lit) in [(0.0, 1.0, 1.0), (0.45, 0.85, 0.4), (1.0, 0.0, 0.0)] {
                let c = ground.lerp_to_gamma(colour, light * lit);
                mesh.colored_vertex(p + vec2(0.0, down * at), c.gamma_multiply(VEILS * veiled));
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
    }
}

/// The share of their room the strings take at `u` of the width.
fn spread(u: f32) -> f32 {
    let t = 1.0 - (u / SPREAD).min(1.0);
    FAN + (1.0 - FAN) * (1.0 - t * t)
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// 0 below 0, 1 above 1, an S between.
fn smoothstep(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

impl Scene for Strata {
    fn hear(&mut self, sound: &Sound, size: Vec2) {
        self.beat.hear(sound);
        let levels = sound.levels_heard(Strata::lines(size.y));
        let heard = levels.as_ref().map(|(l, seconds)| (l.as_slice(), *seconds));
        self.feed(heard, sound.clock.dt, size);
    }

    fn paint(&mut self, painter: &Painter, rect: Rect) {
        Strata::paint(self, painter, rect);
    }

    fn active(&self) -> bool {
        Strata::active(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::analysis::Driven;

    impl Driven<Strata> {
        /// As the visualizer feeds it.
        fn feed(&mut self, heard: Option<(&[f32], f32)>, dt: f32, size: Vec2) {
            match heard {
                Some((_, seconds)) if seconds <= 0.0 => self.scene.beat.pulse.struck = None,
                _ => {
                    let (levels, seconds) = heard.map_or((None, dt), |(l, s)| (Some(l), s));
                    let (beat, starts) = self.driver.hear(levels, seconds, 0);
                    self.scene.beat.pulse = beat;
                    let _ = starts;
                }
            }
            self.scene.feed(heard, dt, size);
        }
    }


    const SIZE: Vec2 = Vec2::new(400.0, 90.0);

    fn loud() -> Vec<f32> {
        vec![0.9; Strata::lines(SIZE.y)]
    }

    #[test]
    fn a_column_every_20_ms_gliding_between() {
        let mut s = Strata::new();
        let levels = loud();
        s.feed(Some((&levels, 0.0)), 0.02, SIZE);
        // Still strings across from the start.
        let cap = s.columns.len();
        assert_eq!(cap, (400.0 / PITCH) as usize + 2);
        assert!(s.columns.iter().all(|c| c.iter().all(|&l| l == 0.0)));
        // 50 ms: two columns and half of the next.
        s.feed(Some((&levels, 0.05)), 0.05, SIZE);
        assert_eq!(s.columns.len(), cap);
        assert!(s.columns[0][0] > 0.5 && s.columns[1][0] > 0.5);
        assert_eq!(s.columns[2][0], 0.0);
        assert!((s.due - 0.5).abs() < 1e-4, "{}", s.due);
        // Paused: nothing moves.
        let time = s.time;
        s.feed(Some((&levels, 0.0)), 0.5, SIZE);
        assert!((s.due - 0.5).abs() < 1e-4);
        assert_eq!(s.time, time);
        // Another height: other bands, started anew.
        s.feed(Some((&loud(), 0.02)), 0.02, Vec2::new(400.0, 200.0));
        assert_eq!(s.columns[0].len(), Strata::lines(200.0));
    }

    #[test]
    fn the_strings_are_held_at_the_nut() {
        let mut s = Strata::new();
        let levels = loud();
        for _ in 0..50 {
            s.feed(Some((&levels, 0.02)), 0.02, SIZE);
        }
        let bands = Strata::lines(SIZE.y);
        for band in 0..bands {
            assert_eq!(s.offset(band, bands, 0.0, 400.0, 1.0), 0.0);
        }
        // Further along a loud string swings, now up, now down.
        let along: Vec<f32> = (40..400)
            .map(|x| s.offset(0, bands, x as f32, 400.0, 1.0))
            .collect();
        assert!(along.iter().any(|&o| o > SPACING * 2.0));
        assert!(along.iter().any(|&o| o < 0.0));
        // A quiet one does not, with no pluck passing (the loud start
        // struck beats).
        s.plucks.clear();
        assert!(s.offset(0, bands, 200.0, 400.0, 0.0).abs() < 1e-3);
    }

    #[test]
    fn the_strings_flow_together() {
        let mut s = Strata::new();
        let bands = Strata::lines(118.0);
        // Hours in, too.
        for time in [0.0, 3.3, 40_000.7] {
            s.time = time;
            let (mut apart, mut swing) = (0.0f32, 0.0f32);
            for x in (60..760).step_by(5) {
                let at = |band| s.offset(band, bands, x as f32, 760.0, 1.0);
                apart = apart.max((at(3) - at(4)).abs());
                swing = swing.max(at(3).abs());
            }
            assert!(swing > 15.0 && apart < 0.8 * swing, "{time}: {apart} of {swing}");
        }
    }

    #[test]
    fn a_beat_plucks_and_the_pluck_runs_off() {
        let mut s = Driven::new(Strata::new());
        let bands = Strata::lines(SIZE.y);
        let quiet = vec![0.1; bands];
        for _ in 0..30 {
            s.feed(Some((&quiet, 0.02)), 0.02, SIZE);
        }
        assert!(s.plucks.is_empty());
        let mut kick = vec![0.3; bands];
        kick[..bands / 6 + 1].fill(0.95);
        s.feed(Some((&kick, 0.02)), 0.02, SIZE);
        assert_eq!(s.plucks.len(), 1);
        // It runs right: the bass string stands up where it is.
        s.feed(Some((&quiet, 0.2)), 0.2, SIZE);
        let at = s.plucks[0].0;
        assert!(at > 0.25, "{at}");
        assert!(s.offset(0, bands, at * 400.0, 400.0, 0.0) > SPACING);
        // And goes past the end.
        for _ in 0..60 {
            s.feed(Some((&quiet, 0.02)), 0.02, SIZE);
        }
        assert!(s.plucks.is_empty());
    }

    #[test]
    fn stopped_the_strings_still_and_go() {
        let mut s = Strata::new();
        let levels = loud();
        for _ in 0..20 {
            s.feed(Some((&levels, 0.02)), 0.02, SIZE);
        }
        assert!(s.active());
        for _ in 0..400 {
            s.feed(None, 0.05, SIZE);
        }
        assert!(!s.active());
    }
}
