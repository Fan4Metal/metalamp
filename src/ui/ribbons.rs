//! Ribbons: three ribbons of light, the bass, the middle and the treble,
//! flowing across the display and winding through one another. Each
//! bends along a wave running right and turns about its length, showing
//! its face, then its edge, then its back (darker), its face catching a
//! sheen as silk does. Its band's level comes in on the left and flows
//! right along it, catching the light. A broad average of those levels
//! opens up the folds; a beat sends a bend along all three. At crossings
//! the nearer fabric shades the one behind it.
//! Paused, all stands; stopped, they fade away.

use std::collections::VecDeque;
use std::f32::consts::TAU;

use egui::{Color32, Mesh, Painter, Rect, pos2};

use crate::audio::analysis::Pulse;
use super::scene::{Scene, Sound};
use crate::palette;
use crate::settings::Visual;

/// The bands of the levels fed; the ribbons' shares of them.
pub const BANDS: usize = 24;
const SHARES: [(usize, usize); 3] = [(0, 4), (5, 13), (14, 24)];
/// A band's level counts from `FROM`, raised to `POWER`.
const FROM: f32 = 0.3;
const POWER: f32 = 1.2;
/// A column of levels comes in every `COLUMN_S` and flows `PITCH` points
/// right; a point of the ribbons every `STEP` points.
const COLUMN_S: f32 = 0.02;
const PITCH: f32 = 3.0;
const STEP: f32 = 3.0;
/// Wave and turn lengths are in display widths; their rates are in cycles
/// per second. Long folds can therefore turn at the original musical pace.
/// The ribbons are ordered from bass to treble.
const RIBBONS: [Ribbon; 3] = [
    Ribbon {
        wave: 1.45,
        wave_hz: 0.12,
        turn: 1.30,
        turn_hz: 0.25,
        swing: 0.31,
        bend: 1.0,
    },
    Ribbon {
        wave: 1.12,
        wave_hz: 0.20,
        turn: 1.05,
        turn_hz: 0.40,
        swing: 0.29,
        bend: 0.65,
    },
    Ribbon {
        wave: 0.86,
        wave_hz: 0.32,
        turn: 0.82,
        turn_hz: 0.60,
        swing: 0.25,
        bend: 0.4,
    },
];
/// A ribbon's half width: `THIN` of the height, and `WIDE` more at full
/// level; it swings `CALM` of its swing at no level.
const THIN: f32 = 0.057;
const WIDE: f32 = 0.062;
const CALM: f32 = 0.35;
/// A beat's bend: `BEND` of the height at full strength, `BEND_WIDTH` of
/// the width wide, running `BEND_SPEED` widths a second, gone past
/// `BEND_END`.
const BEND: f32 = 0.24;
const BEND_WIDTH: f32 = 0.10;
const BEND_SPEED: f32 = 1.1;
const BEND_END: f32 = 1.3;
/// The ribbons come in over `APPEAR_S` and fade over `FADE_S` once
/// nothing is heard.
const APPEAR_S: f32 = 0.4;
const FADE_S: f32 = 1.0;

struct Ribbon {
    wave: f32,
    wave_hz: f32,
    turn: f32,
    turn_hz: f32,
    swing: f32,
    bend: f32,
}

pub struct Ribbons {
    /// The ribbons' levels, newest first (at the left edge).
    columns: VecDeque<[f32; 3]>,
    /// The share of the next column already in.
    due: f32,
    /// The sound heard, in seconds: the waves' clock.
    time: f32,
    /// The beat heard, set by the visualizer before each feed
    /// (`Analysis::pulse`).
    pub beat: Pulse,
    /// The bends running: their place (a share of the width), strength
    /// and way (up or down).
    bends: Vec<(f32, f32, f32)>,
    /// How much the ribbons show, 0–1.
    presence: f32,
}

impl Default for Ribbons {
    fn default() -> Self {
        Self::new()
    }
}

impl Ribbons {
    pub fn new() -> Ribbons {
        Ribbons {
            columns: VecDeque::new(),
            due: 0.0,
            time: 0.0,
            beat: Pulse::default(),
            bends: Vec::new(),
            presence: 0.0,
        }
    }

    /// Moves on with `heard`: the levels heard now (`BANDS`) and the
    /// seconds of sound heard since the frame before (0: paused, all
    /// stands); `None`: nothing is heard, and the ribbons fade for `dt`
    /// seconds. `width` is the display's.
    pub fn feed(&mut self, heard: Option<(&[f32], f32)>, dt: f32, width: f32) {
        let cap = ((width / PITCH) as usize).clamp(8, 2048) + 2;
        let (column, seconds) = match heard {
            Some((levels, seconds)) => {
                if seconds <= 0.0 {
                    return;
                }
                self.presence = (self.presence + seconds / APPEAR_S).min(1.0);
                (shares(levels), seconds)
            }
            None if self.presence > 0.0 => {
                self.presence = (self.presence - dt / FADE_S).max(0.0);
                if self.presence <= 0.0 {
                    *self = Ribbons::new();
                    return;
                }
                ([0.0; 3], dt)
            }
            None => return,
        };
        if self.columns.is_empty() {
            self.columns = VecDeque::from(vec![[0.0; 3]; cap]);
        }
        self.time += seconds;
        for bend in &mut self.bends {
            bend.0 += BEND_SPEED * seconds;
        }
        self.bends.retain(|b| b.0 < BEND_END);
        if let Some(strength) = self.beat.struck {
            // Up and down by turns.
            let way = if self.bends.len().is_multiple_of(2) {
                1.0
            } else {
                -1.0
            };
            self.bends.push((0.0, strength, way));
        }
        self.due += seconds / COLUMN_S;
        let new = self.due as usize;
        self.due -= new as f32;
        for _ in 0..new.min(cap) {
            self.columns.push_front(column);
        }
        while self.columns.len() > cap {
            self.columns.pop_back();
        }
    }

    /// Something still shows: keep repainting.
    pub fn active(&self) -> bool {
        self.presence > 0.0
    }

    /// Ribbon `r`'s middle line's height off the display's middle (in
    /// heights, up) at `u` across (a share of the width), at `level`
    /// there: its wave and the bends passing.
    fn rise(&self, r: usize, u: f32, level: f32) -> f32 {
        let ribbon = &RIBBONS[r];
        let phase = r as f32 * 2.1;
        let across = u / ribbon.wave;
        let cycles = ribbon.wave_hz * self.time;
        let forward = (TAU * (across - cycles) + phase).sin();
        let returning = (TAU * (2.3 * across + 1.7 * cycles) + phase * 1.6).sin();
        let wave = 0.7 * forward + 0.3 * returning;
        let bends: f32 = self
            .bends
            .iter()
            .map(|&(at, strength, way)| {
                let d = (u - at) / BEND_WIDTH;
                way * strength * (-d * d).exp() * (1.0 - 0.5 * at / BEND_END)
            })
            .sum();
        ribbon.swing * (CALM + (1.0 - CALM) * level) * wave + BEND * ribbon.bend * bends
    }

    /// How ribbon `r` is turned at `u`: 1 its face, 0 its edge, −1 its
    /// back.
    fn facing(&self, r: usize, u: f32) -> f32 {
        let ribbon = &RIBBONS[r];
        (TAU * (u / ribbon.turn - ribbon.turn_hz * self.time) + r as f32).cos()
    }

    /// Draw the fabric back to front. Geometry follows broad changes in the
    /// band; the local level can brighten the silk without pinching its outline.
    pub fn paint(&self, painter: &Painter, rect: Rect) {
        if self.presence <= 0.0 || self.columns.is_empty() || rect.width() < 16.0 {
            return;
        }
        let painter = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
        let colours = palette::visual_for(Visual::Ribbons);
        let ground = palette::list_bg();
        let (w, h) = (rect.width(), rect.height());
        let segments = (w / STEP).ceil() as usize;
        for r in (0..3).rev() {
            let place = r as f32 / 2.0;
            let mut folds: Vec<f32> = self.columns.iter().map(|column| column[r]).collect();
            // Filter in both directions so a fold stays centred on the notes
            // that raised it. Its span scales down in the compact player.
            let span = (w * 0.045).clamp(9.0, 48.0);
            let follow = 1.0 - (-PITCH / span).exp();
            let mut level = folds[0];
            for value in &mut folds {
                level += (*value - level) * follow;
                *value = level;
            }
            for value in folds.iter_mut().rev() {
                level += (*value - level) * follow;
                *value = level;
            }

            let mut mesh = Mesh::default();
            for i in 0..=segments {
                let u = i as f32 / segments as f32;
                let x = rect.left() + u * w;
                let at = (u * w / PITCH - self.due).clamp(0.0, (folds.len() - 1) as f32);
                let a = at as usize;
                let b = (a + 1).min(folds.len() - 1);
                let blend = at - a as f32;
                let fold = folds[a] + blend * (folds[b] - folds[a]);
                let local = self.columns[a][r] + blend * (self.columns[b][r] - self.columns[a][r]);

                let facing = self.facing(r, u);
                let face = 0.5 + 0.5 * facing;
                let centre = rect.center().y + h * (0.085 * (1.0 - r as f32) - self.rise(r, u, fold));
                // The edge-on fold still has the thickness of a thread.
                let half = (h * (THIN + WIDE * fold) * facing).hypot(0.65);
                let top = centre - half;
                let bottom = centre + half;
                let silk = colours.at(0.48 + 0.52 * local, place);
                let base = ground.lerp_to_gamma(silk, 0.30 + 0.42 * face);
                let lit = silk.lerp_to_gamma(colours.peak(place), 0.12 + 0.42 * local);
                let sheen = base.lerp_to_gamma(lit, 0.30 + 0.56 * face);
                let edge = base.lerp_to_gamma(lit, 0.24 + 0.22 * face);
                // An off-centre highlight rolls across the face. Feather just
                // the silhouette so the folded edge reads at small heights.
                let ridge = centre - 0.43 * half * facing;
                let sections = [
                    (top - 0.65, Color32::TRANSPARENT),
                    (top, edge),
                    (ridge, sheen),
                    (bottom, base),
                    (bottom + 0.65, Color32::TRANSPARENT),
                ];
                let start = mesh.vertices.len() as u32;
                let stride = sections.len() as u32;
                for (y, colour) in sections {
                    mesh.colored_vertex(pos2(x, y), colour.gamma_multiply(self.presence));
                }
                if i > 0 {
                    for j in start..start + stride - 1 {
                        mesh.add_triangle(j - stride, j, j + 1);
                        mesh.add_triangle(j - stride, j + 1, j + 1 - stride);
                    }
                }
            }
            painter.add(mesh);
        }
    }
}

/// The three ribbons' levels: the mean of each one's bands, over `FROM`,
/// raised to `POWER`.
fn shares(levels: &[f32]) -> [f32; 3] {
    SHARES.map(|(from, to)| {
        let to = to.min(levels.len());
        if from >= to {
            return 0.0;
        }
        let mean = levels[from..to].iter().sum::<f32>() / (to - from) as f32;
        ((mean - FROM) / (1.0 - FROM)).clamp(0.0, 1.0).powf(POWER)
    })
}

impl Scene for Ribbons {
    fn hear(&mut self, sound: &Sound, size: egui::Vec2) {
        self.beat = sound.pulse();
        let levels = sound.levels_heard(BANDS);
        let heard = levels.as_ref().map(|(l, seconds)| (l.as_slice(), *seconds));
        self.feed(heard, sound.clock.dt, size.x);
    }

    fn paint(&mut self, painter: &Painter, rect: Rect) {
        Ribbons::paint(self, painter, rect);
    }

    fn active(&self) -> bool {
        Ribbons::active(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::analysis::Driven;

    impl Driven<Ribbons> {
        /// As the visualizer feeds it.
        fn feed(&mut self, heard: Option<(&[f32], f32)>, dt: f32, width: f32) {
            match heard {
                Some((_, seconds)) if seconds <= 0.0 => self.scene.beat.struck = None,
                _ => {
                    let (levels, seconds) = heard.map_or((None, dt), |(l, s)| (Some(l), s));
                    let (beat, starts) = self.driver.hear(levels, seconds, 0);
                    self.scene.beat = beat;
                    let _ = starts;
                }
            }
            self.scene.feed(heard, dt, width);
        }
    }


    const WIDTH: f32 = 400.0;

    #[test]
    fn the_levels_flow_in_from_the_left() {
        let mut r = Ribbons::new();
        let mut loud = [0.2; BANDS];
        loud[..4].fill(1.0);
        r.feed(Some((&loud, 0.1)), 0.1, WIDTH);
        assert!(r.columns[0][0] > 0.9 && r.columns[0][2] == 0.0);
        // A second later the loud columns have flowed 150 points right.
        let quiet = [0.2; BANDS];
        r.feed(Some((&quiet, 1.0)), 1.0, WIDTH);
        assert_eq!(r.columns[0][0], 0.0);
        assert!(r.columns[50][0] > 0.9);
        // Paused: all stands.
        let time = r.time;
        r.feed(Some((&quiet, 0.0)), 0.5, WIDTH);
        assert_eq!(r.time, time);
    }

    #[test]
    fn a_loud_ribbon_swings_further() {
        let r = Ribbons::new();
        let most = |level: f32| {
            (0..100)
                .map(|i| r.rise(0, i as f32 / 100.0, level).abs())
                .fold(0.0f32, f32::max)
        };
        assert!(most(1.0) > most(0.0) * 2.0);
        // It turns: face, edge, back along it.
        let facings: Vec<f32> = (0..100).map(|i| r.facing(0, i as f32 / 100.0)).collect();
        assert!(facings.iter().any(|&f| f > 0.9) && facings.iter().any(|&f| f < -0.9));
    }

    #[test]
    fn a_beat_bends_them_from_the_left_and_the_bend_runs_off() {
        let mut r = Driven::new(Ribbons::new());
        for _ in 0..30 {
            r.feed(Some((&[0.1; BANDS], 0.02)), 0.02, WIDTH);
        }
        let mut kick = [0.3; BANDS];
        kick[..4].fill(0.95);
        r.feed(Some((&kick, 0.02)), 0.02, WIDTH);
        assert_eq!(r.bends.len(), 1);
        r.feed(Some((&[0.1; BANDS], 0.3)), 0.3, WIDTH);
        let at = r.bends[0].0;
        let calm = Ribbons {
            time: r.time,
            ..Ribbons::new()
        };
        assert!((r.rise(0, at, 0.0) - calm.rise(0, at, 0.0)).abs() > 0.15);
        for _ in 0..60 {
            r.feed(Some((&[0.1; BANDS], 0.02)), 0.02, WIDTH);
        }
        assert!(r.bends.is_empty());
    }

    #[test]
    fn stopped_they_fade_away() {
        let mut r = Ribbons::new();
        for _ in 0..30 {
            r.feed(Some((&[0.8; BANDS], 0.02)), 0.02, WIDTH);
        }
        assert!(r.active());
        for _ in 0..30 {
            r.feed(None, 0.05, WIDTH);
        }
        assert!(!r.active());
        assert!(r.columns.is_empty());
    }
}
