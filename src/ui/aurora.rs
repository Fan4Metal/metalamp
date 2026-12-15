//! Aurora: curtains of light over the display, three of them one before
//! the other, their lower edges swaying slowly and the light rising from
//! each as high as the analyzer's level at its place across (the bass on
//! the left), streaked by rays drifting along. The light is brightest at
//! the edge and fades upwards, in the visualization's colours: the edge
//! a colour's top, the light above it a colour further across. On a dark
//! theme it is added to the ground, over a few faint stars. The levels
//! rise in a tenth of a second and fall in half a second, raised to a power so the
//! upper part of the range, where music sits, moves the light; the louder
//! the music, the faster the curtains sway and the rays drift. A beat
//! makes them flash and leap, and sends a surge of light across from the
//! bass. Paused, it stands; stopped, it fades.
//!
//! While the tempo is sure (`BeatInfo::locked`) the surges come on the
//! beats of the bar (`BeatInfo::hit`) and the curtains rise and fall with
//! each beat (`SWAY` of `BeatInfo::swell`), the flash fading in `KICK_S`.

use std::f32::consts::TAU;

use egui::{Color32, Mesh, Painter, Rect, Vec2, pos2};

use crate::audio::analysis::{BeatInfo, Pulse};
use super::draw::{glow, level_at, smoothed};
use super::scene::{Scene, Sound};
use crate::palette;

/// The bands of the levels fed.
pub const BANDS: usize = 40;
/// The levels rise in about `RISE_S` and fall in about `FALL_S`.
const RISE_S: f32 = 0.1;
const FALL_S: f32 = 0.5;
/// A level under `FROM` lights nothing; over it, raised to `POWER`, so
/// the upper part of the range, where music sits, moves the light.
const FROM: f32 = 0.25;
const POWER: f32 = 1.8;
/// The curtains sway and their rays drift at `CALM` of their speed in
/// silence, up to `CALM` + `LIVELY` at full level, a kick adding `KICKED`.
const CALM: f32 = 0.5;
const LIVELY: f32 = 0.9;
const KICKED: f32 = 0.6;
/// A beat lights the curtains up to `FLASH` more and raises them up to
/// `LEAP` of the height, and sends a surge of light across from the bass
/// at `SURGE_SPEED` widths a second, `SURGE_WIDTH` wide.
const FLASH: f32 = 0.5;
const LEAP: f32 = 0.04;
const SURGE_SPEED: f32 = 1.0;
const SURGE_WIDTH: f32 = 0.12;
/// The tempo sure: the beat the curtains sway by (at most) and a hit's
/// flash fading in `KICK_S`.
const SWAY: f32 = 0.45;
const KICK_S: f32 = 0.3;
/// A column of the curtains every so many points.
const PITCH: f32 = 3.0;
/// The curtains, the furthest first: the height of their edge (a share
/// of the display's from the top), their light, how much further across
/// the colours their light takes.
const CURTAINS: [(f32, f32, f32); 3] = [(0.58, 0.45, 0.35), (0.68, 0.65, 0.2), (0.8, 0.9, 0.1)];
/// The stars: how many, and their light at most.
const STARS: usize = 48;
const STAR_LIGHT: f32 = 0.35;

pub struct Aurora {
    levels: Vec<f32>,
    /// The curtains' clock, running faster as the music is louder.
    time: f32,
    /// The beat heard, and the tempo and the beats of the bar, set by the
    /// visualizer before each feed (`Analysis::pulse`, `Analysis::rhythm`).
    pub beat: Pulse,
    pub rhythm: BeatInfo,
    /// The tempo sure, the beats of the bar's kick, fading (`hear` sets
    /// `beat` anew each frame, so it is kept apart).
    surge: f32,
    /// The surges running across: their place (a share of the width) and
    /// strength.
    surges: Vec<(f32, f32)>,
}

impl Default for Aurora {
    fn default() -> Self {
        Self::new()
    }
}

impl Aurora {
    pub fn new() -> Aurora {
        Aurora {
            levels: vec![0.0; BANDS],
            time: 0.0,
            beat: Pulse::default(),
            rhythm: BeatInfo::default(),
            surge: 0.0,
            surges: Vec::new(),
        }
    }

    /// Moves on by `dt` seconds with the levels heard now (`None`:
    /// nothing; `moved` false: paused, it stands).
    pub fn feed(&mut self, levels: Option<&[f32]>, moved: bool, dt: f32) {
        if levels.is_some() && !moved {
            return;
        }
        let r = self.rhythm;
        let locked = r.locked && levels.is_some();
        let struck = if locked { r.hit } else { self.beat.struck };
        self.surge = if locked { r.kick(self.surge, dt, KICK_S) } else { 0.0 };
        if locked {
            self.beat.kick = self.surge.max(SWAY * r.swell());
        }
        let overall = self.levels.iter().sum::<f32>() / BANDS as f32;
        self.time += dt * (CALM + LIVELY * overall + KICKED * self.beat.kick);
        for surge in &mut self.surges {
            surge.0 += SURGE_SPEED * dt;
        }
        self.surges.retain(|s| s.0 < 1.0 + 3.0 * SURGE_WIDTH);
        if let Some(strength) = struck {
            self.surges.push((-SURGE_WIDTH, strength));
        }
        for (i, shown) in self.levels.iter_mut().enumerate() {
            let wanted = levels.map_or(0.0, |l| {
                let place = i as f32 / (BANDS - 1) as f32;
                ((level_at(l, place) - FROM) / (1.0 - FROM))
                    .clamp(0.0, 1.0)
                    .powf(POWER)
            });
            let speed = if wanted > *shown { RISE_S } else { FALL_S };
            *shown += (wanted - *shown) * (1.0 - (-dt / speed).exp());
            if *shown < 0.002 {
                *shown = 0.0;
            }
        }
    }

    /// Some light still shows: keep repainting.
    pub fn active(&self) -> bool {
        self.levels.iter().any(|&l| l > 0.0) || !self.surges.is_empty()
    }

    /// The surges' light at `u` across.
    fn surge_at(&self, u: f32) -> f32 {
        self.surges
            .iter()
            .map(|&(at, strength)| {
                let d = (u - at) / SURGE_WIDTH;
                strength * (-d * d).exp()
            })
            .sum::<f32>()
            .min(1.0)
    }

    pub fn paint(&self, painter: &Painter, rect: Rect) {
        let painter = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
        let colours = palette::visual_for(crate::settings::Visual::Aurora);
        let dark = colours.is_dark();
        let t = self.time;
        let (w, h) = (rect.width(), rect.height());
        if w < 4.0 || h < 4.0 {
            return;
        }
        let overall = self.levels.iter().sum::<f32>() / BANDS as f32;
        let kick = self.beat.kick;

        if dark {
            // Stars at fixed places, twinkling, dimmed under the light.
            let mut mesh = Mesh::default();
            let mut seed = 0x2545_f491_4f6c_dd1du64;
            let star = palette::text_bright();
            for k in 0..STARS {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                let x = (seed & 0xffff) as f32 / 65535.0;
                let y = ((seed >> 16) & 0xffff) as f32 / 65535.0 * 0.7;
                let twinkle = 0.5 + 0.5 * (t * (1.3 + (k % 5) as f32 * 0.4) + k as f32).sin();
                let light = STAR_LIGHT * (0.3 + 0.7 * twinkle) * (1.0 - overall).max(0.3);
                let at = pos2(rect.left() + x * w, rect.top() + y * h);
                let r = if k % 7 == 0 { 0.9 } else { 0.6 };
                mesh.add_colored_rect(
                    Rect::from_center_size(at, egui::vec2(r, r) * 2.0),
                    glow(star, light, dark),
                );
            }
            painter.add(mesh);
        }

        let columns = ((w / PITCH) as usize).clamp(8, 1024);
        for (k, &(edge, light, further)) in CURTAINS.iter().enumerate() {
            let k = k as f32;
            let mut mesh = Mesh::default();
            for c in 0..=columns {
                let u = c as f32 / columns as f32;
                let x = rect.left() + u * w;
                let level = level_at(&self.levels, (u + 0.035 * k).clamp(0.0, 1.0));
                // The edge sways: two slow waves running either way.
                let sway = 0.1 * (TAU * (u * 1.3 + 0.07 * k) + t * 0.35 * (1.0 + 0.3 * k)).sin()
                    + 0.05 * (TAU * u * 3.1 - t * 0.6 + k).sin();
                // Folds in the hem, with finer detail than the slow
                // sway. The layers drift separately, giving them depth.
                let fold = (TAU * u * (5.0 + k) + t * 0.45 + k * 1.7).sin();
                // A beat raises the curtains; a surge passing, more so.
                let surge = self.surge_at(u);
                let leap = LEAP * (kick + 0.8 * surge);
                let y = rect.top() + h * (edge + sway + fold * 0.018 - leap);
                let tall = h
                    * (0.2 + 0.65 * level + 0.2 * surge)
                    * (0.85 + 0.15 * (TAU * u * 2.0 + t).sin());
                // Rays drifting along.
                let rays = 0.45
                    + 0.55
                        * (0.5 + 0.5 * (TAU * u * 23.0 + t * 1.7 + 2.0 * k).sin())
                        * (0.5 + 0.5 * (TAU * u * 9.3 - t * 0.9 + k).sin());
                let edge_fade = (u * 18.0).min((1.0 - u) * 18.0).min(1.0);
                let bright = (level.powf(0.65) * rays * (1.0 + FLASH * kick) + 0.6 * surge)
                    * light
                    * edge_fade;
                let place = (u * 0.8 + 0.1).min(1.0);
                let low = colours.at(0.6 + 0.4 * level, place);
                let low = if dark {
                    low
                } else {
                    low.lerp_to_gamma(colours.peak(place), 0.3)
                };
                let rim = low.lerp_to_gamma(colours.peak(place), 0.35);
                let high_place = (place + further).min(1.0);
                let high = colours.at(0.8, high_place);
                let high = if dark {
                    high
                } else {
                    high.lerp_to_gamma(colours.peak(high_place), 0.3)
                };
                let clear = Color32::TRANSPARENT;
                let base = mesh.vertices.len() as u32;
                mesh.colored_vertex(pos2(x, y + h * 0.035), clear);
                mesh.colored_vertex(pos2(x, y + 1.0), glow(low, bright * 0.3, dark));
                mesh.colored_vertex(pos2(x, y - 0.5), glow(rim, bright * 1.4, dark));
                mesh.colored_vertex(pos2(x, y - tall * 0.12), glow(low, bright * 0.65, dark));
                mesh.colored_vertex(pos2(x, y - tall * 0.4), glow(high, bright * 0.3, dark));
                mesh.colored_vertex(pos2(x, y - tall), clear);
                if c > 0 {
                    for j in 0..5 {
                        let (a, b) = (base - 6 + j, base + j);
                        mesh.add_triangle(a, b, a + 1);
                        mesh.add_triangle(a + 1, b, b + 1);
                    }
                }
            }
            painter.add(mesh);
        }
    }
}

impl Scene for Aurora {
    fn hear(&mut self, sound: &Sound, _size: Vec2) {
        self.beat = sound.pulse();
        self.rhythm = sound.rhythm();
        let levels = sound.levels(BANDS).map(|l| smoothed(&l));
        self.feed(levels.as_deref(), sound.clock.moved(), sound.clock.dt_heard);
    }

    fn paint(&mut self, painter: &Painter, rect: Rect) {
        Aurora::paint(self, painter, rect);
    }

    fn active(&self) -> bool {
        Aurora::active(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::analysis::Driven;

    impl Driven<Aurora> {
        /// As the visualizer feeds it.
        fn feed(&mut self, levels: Option<&[f32]>, moved: bool, dt: f32) {
            if levels.is_none() || moved {
                let (beat, starts) = self.driver.hear(levels, dt, 0);
                self.scene.beat = beat;
                let _ = starts;
            } else {
                self.scene.beat.struck = None;
            }
            self.scene.feed(levels, moved, dt);
        }
    }


    #[test]
    fn rises_quickly_falls_slowly_and_fades() {
        let mut a = Aurora::new();
        let loud = vec![1.0; BANDS];
        for _ in 0..15 {
            a.feed(Some(&loud), true, 0.02);
        }
        assert!(a.levels[0] > 0.9);
        a.feed(None, true, 0.02);
        assert!(a.levels[0] > 0.85, "{}", a.levels[0]);
        // Paused, it stands.
        let before = a.levels.clone();
        a.feed(Some(&loud), false, 0.02);
        assert_eq!(a.levels, before);
        for _ in 0..400 {
            a.feed(None, true, 0.02);
        }
        assert!(!a.active());
        // Quiet bands light nothing.
        let quiet = vec![0.15; BANDS];
        a.feed(Some(&quiet), true, 0.02);
        assert!(!a.active());
    }

    #[test]
    fn louder_moves_the_light_more_and_faster() {
        let settle = |level: f32| {
            let mut a = Aurora::new();
            for _ in 0..50 {
                a.feed(Some(&[level; BANDS]), true, 0.02);
            }
            a
        };
        let (soft, loud) = (settle(0.6), settle(0.9));
        // 0.6 against 0.9 heard: the light more than twice as high.
        assert!(loud.levels[0] > soft.levels[0] * 2.0);
        // The curtains sway faster.
        assert!(loud.time > soft.time * 1.3);
    }

    #[test]
    fn a_beat_sends_a_surge_across() {
        let mut a = Driven::new(Aurora::new());
        for _ in 0..30 {
            a.feed(Some(&[0.1; BANDS]), true, 0.02);
        }
        let mut kick = [0.3; BANDS];
        kick[..7].fill(0.95);
        a.feed(Some(&kick), true, 0.02);
        assert_eq!(a.surges.len(), 1);
        assert!(a.beat.kick > 0.0);
        a.feed(Some(&[0.1; BANDS]), true, 0.3);
        let at = a.surges[0].0;
        assert!(a.surge_at(at) > 0.4 && a.surge_at((at + 0.5).min(1.0)) < 0.1);
        for _ in 0..80 {
            a.feed(Some(&[0.1; BANDS]), true, 0.02);
        }
        assert!(a.surges.is_empty());
    }

    #[test]
    fn the_curtains_sway_with_the_beats_of_the_bar() {
        let mut a = Aurora::new();
        let steady = [0.6; BANDS];
        // A beat every 25 frames (120 a minute), the phase running between.
        for frame in 0..300usize {
            let struck = frame % 25 == 0;
            let rhythm = BeatInfo {
                bpm: 120.0,
                locked: true,
                phase: (frame % 25) as f32 / 25.0,
                count: (frame / 25) as u32,
                struck,
                hit: struck.then_some(0.9),
                ..BeatInfo::default()
            };
            a.rhythm = rhythm;
            a.feed(Some(&steady), true, 0.02);
            let new = a.surges.iter().any(|s| s.0 == -SURGE_WIDTH);
            assert_eq!(new, struck, "{frame}");
            match frame % 25 {
                0 => assert!(a.beat.kick >= 0.9, "{frame}"),
                12 => assert!(a.beat.kick < 0.15, "{frame}: {}", a.beat.kick),
                24 => assert!(a.beat.kick > 0.8 * SWAY, "{frame}: {}", a.beat.kick),
                _ => {}
            }
        }
    }

    #[test]
    fn the_curtains_breathe_at_the_same_speed_at_different_frame_rates() {
        let mut slow = Aurora::new();
        let mut fast = Aurora::new();
        for _ in 0..5 {
            slow.feed(Some(&[0.8; BANDS]), true, 0.04);
        }
        for _ in 0..20 {
            fast.feed(Some(&[0.8; BANDS]), true, 0.01);
        }
        assert!((slow.levels[0] - fast.levels[0]).abs() < 1e-5);
        slow.feed(None, true, 0.04);
        for _ in 0..4 {
            fast.feed(None, true, 0.01);
        }
        assert!((slow.levels[0] - fast.levels[0]).abs() < 1e-5);
    }
}
