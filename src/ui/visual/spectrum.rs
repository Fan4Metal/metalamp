//! The spectrum analyzer on the right of the player bar:
//! bars over log-spaced bands with peaks that hold and fall, the bands'
//! levels those of the analysis (`audio::analysis::spectrum`).

use std::collections::VecDeque;
use std::time::Instant;

use egui::{Color32, Mesh, Painter, Pos2, Rect, pos2, vec2};

use crate::audio::analysis::spectrum::{self as analysis, Fft};
pub use crate::audio::analysis::spectrum::N;
use crate::palette::{self, VisualPalette};
use super::draw::{ellipse, glow, haze, quad, ribbon};
use super::scene::{Beat, Scene, Sound};
use crate::settings::Visual;

/// A bar falls the whole height in this many seconds.
const FALL_S: f32 = 0.45;
/// A peak stays this long, then falls with a growing speed.
const PEAK_HOLD_S: f32 = 0.5;
const PEAK_GRAVITY: f32 = 6.0;
/// Points per bar, and the gap within them.
pub const BAR_PITCH: f32 = 7.0;
const BAR_GAP: f32 = 2.0;
const PEAK_HEIGHT: f32 = 2.0;
/// The floor the bars stand on, as a share of the display's height from its
/// bottom, in one at least `FLOOR_FROM` high; how strongly it mirrors.
const FLOOR: f32 = 0.13;
const FLOOR_FROM: f32 = 60.0;
const MIRRORED: f32 = 0.42;
/// A bar's light at its foot beside its top, and the light top's height.
const FOOT: f32 = 0.3;
const CAP: f32 = 1.5;
/// A band's flash: from a rise of its level by `STRUCK`, full `STRUCK_SPAN`
/// over it, gone in about `FLASH_S`.
const STRUCK: f32 = 0.07;
const STRUCK_SPAN: f32 = 0.22;
const FLASH_S: f32 = 0.16;
/// How much of a mirrored bar's height the seam's light reaches.
const SEAM: f32 = 0.16;
/// An LED's afterglow falls the whole height in this long.
const EMBER_S: f32 = 1.3;
/// The curve's echoes.
const ECHOES: usize = 5;
const ECHO_S: f32 = 0.06;
/// The bars' heights are the levels to this power: dense music filled the
/// display with a wall of bars alike.
const SPREAD: f32 = 1.5;
/// The LED spectrum's bars and their diodes.
const LED_PANEL: Diodes = Diodes { pitch: 11.0, height: 3.8, gap: 1.4, between: 2.4 };
/// Those of a display under `FLOOR_FROM` high: with the larger ones the
/// narrow bar's had seven rows.
const LED_SMALL: Diodes = Diodes { pitch: 9.0, height: 3.0, gap: 1.0, between: 2.0 };
/// An unlit diode's share of its colour, the light a lit column casts about
/// it, what a wave lights of an unlit diode, and how strongly the floor
/// mirrors them.
const LED_UNLIT: f32 = 0.1;
const LED_SHINE: f32 = 0.09;
const LED_WAVE: f32 = 0.6;
const LED_MIRRORED: f32 = 0.55;
/// A beat's wave crosses the panel in this many seconds, going out on its
/// way; its front and the trail behind it, as shares of the width.
const WAVE_S: f32 = 0.75;
const WAVE_FRONT: f32 = 0.018;
const WAVE_TRAIL: f32 = 0.05;
/// Points per band of the curve.
pub const CURVE_PITCH: f32 = 4.0;

pub struct Analyzer {
    fft: Fft,
    magnitudes: Vec<f32>,
    /// The bars' heights, 0 to 1.
    bars: Vec<f32>,
    /// Each peak's height and how long it has been falling (negative:
    /// still holding).
    peaks: Vec<(f32, f32)>,
    /// The light of each bar just struck, 0 to 1.
    flashes: Vec<f32>,
    /// Each bar's afterglow (the LEDs going out), falling slower than it.
    embers: Vec<f32>,
    /// The bars as they were, `ECHO_S` apart, the latest first (the
    /// curve's), and how long ago the latest was.
    echoes: VecDeque<Vec<f32>>,
    echoed: f32,
    last: Instant,
}

impl Default for Analyzer {
    fn default() -> Self {
        Self::new()
    }
}

impl Analyzer {
    pub fn new() -> Analyzer {
        Analyzer {
            fft: Fft::new(),
            magnitudes: Vec::with_capacity(N / 2),
            bars: Vec::new(),
            peaks: Vec::new(),
            flashes: Vec::new(),
            embers: Vec::new(),
            echoes: VecDeque::new(),
            echoed: 0.0,
            last: Instant::now(),
        }
    }

    /// How many bars of `pitch` points fit in `width` points.
    pub fn bands_for(width: f32, pitch: f32) -> usize {
        ((width / pitch) as usize).clamp(8, 256)
    }

    /// Moves the bars on with the levels of the `bands` bands heard now
    /// (`Analysis::levels`; `None`: silence).
    pub fn feed(&mut self, levels: Option<Vec<f32>>, bands: usize) {
        let now = Instant::now();
        let dt = now.duration_since(self.last).as_secs_f32().min(0.1);
        self.last = now;
        let levels = levels.filter(|l| l.len() == bands).unwrap_or_else(|| vec![0.0; bands]);
        self.update_bars(levels, dt);
    }

    /// Two spectra, left first. Both share the scale and the elapsed
    /// time, but the bars and the peak holds of each fall independently.
    pub fn feed_mirror(
        &mut self,
        mid: Option<&[f32]>,
        side: Option<&[f32]>,
        rate: u32,
        bands: usize,
        dt: f32,
    ) {
        let Some(mid) = mid.filter(|m| m.len() == N && rate > 0) else {
            self.update_bars(vec![0.0; 2 * bands], dt);
            return;
        };
        let levels = self.stereo_levels(mid, side, rate, bands);
        self.update_bars(levels, dt);
    }

    /// The levels of `bands` bands of the left channel then the right,
    /// made again from the mid and the side of the same `N` frames (the
    /// mid twice without a side); for the mirrored spectrum.
    pub fn stereo_levels(&mut self, mid: &[f32], side: Option<&[f32]>, rate: u32, bands: usize) -> Vec<f32> {
        if let Some(side) = side.filter(|s| s.len() == N) {
            let mut channel = [0.0; N];
            let mut both = Vec::with_capacity(2 * bands);
            for sign in [1.0, -1.0] {
                for i in 0..N {
                    channel[i] = mid[i] + sign * side[i];
                }
                both.extend(self.levels(&channel, rate, bands));
            }
            both
        } else {
            self.levels(mid, rate, bands).repeat(2)
        }
    }

    fn update_bars(&mut self, levels: Vec<f32>, dt: f32) {
        let bands = levels.len();
        if self.bars.len() != bands {
            self.bars = vec![0.0; bands];
            self.peaks = vec![(0.0, 0.0); bands];
            self.flashes = vec![0.0; bands];
            self.embers = vec![0.0; bands];
            self.echoes.clear();
        }
        self.echoed += dt;
        if self.echoed >= ECHO_S {
            self.echoed = 0.0;
            self.echoes.truncate(ECHOES - 1);
            self.echoes.push_front(self.bars.clone());
        }
        for ((flash, bar), level) in self.flashes.iter_mut().zip(&self.bars).zip(&levels) {
            let struck = ((level - bar - STRUCK) / STRUCK_SPAN).clamp(0.0, 1.0);
            *flash = struck.max(*flash * (-dt / FLASH_S).exp());
        }
        for ((bar, (peak, age)), level) in self.bars.iter_mut().zip(&mut self.peaks).zip(levels) {
            let fallen = (*bar - dt / FALL_S).max(0.0);
            *bar = level.max(fallen);
            if *bar >= *peak {
                *peak = *bar;
                *age = -PEAK_HOLD_S;
            } else {
                *age += dt;
                if *age > 0.0 {
                    *peak = (*peak - PEAK_GRAVITY * *age * dt).max(*bar);
                }
            }
        }
        for (ember, bar) in self.embers.iter_mut().zip(&self.bars) {
            *ember = (*ember - dt / EMBER_S).max(*bar);
        }
    }

    /// Something still shows: keep repainting.
    pub fn active(&self) -> bool {
        self.bars.iter().chain(&self.embers).any(|&b| b > 0.0) || self.peaks.iter().any(|&(p, _)| p > 0.0)
    }

    /// The bands' levels, 0 to 1, of `samples` at `rate`.
    pub fn levels(&mut self, samples: &[f32], rate: u32, bands: usize) -> Vec<f32> {
        self.fft.magnitudes(samples, &mut self.magnitudes);
        analysis::levels(&self.magnitudes, rate, bands)
    }

    /// Paints the bars in `rect`, standing on a floor that mirrors them:
    /// each dim at its foot and lit towards its top, the top itself light,
    /// flashing as the band is struck; `kick` (0 to 1) lights the floor.
    pub fn paint(&self, painter: &Painter, rect: Rect, kick: f32) {
        let bands = self.bars.len();
        if bands == 0 || rect.height() <= PEAK_HEIGHT {
            return;
        }
        let pitch = rect.width() / bands as f32;
        let bar_w = (pitch - BAR_GAP).max(1.0);
        // A low display has no room for the floor.
        let sunk = if rect.height() < FLOOR_FROM { 0.0 } else { (rect.height() * FLOOR).round() };
        let floor = rect.bottom() - sunk;
        let top_room = floor - rect.top() - PEAK_HEIGHT;
        let colours = palette::visual_for(crate::settings::Visual::Spectrum);
        let mut mesh = Mesh::default();
        for (b, ((&bar_h, &(peak, age)), &flash)) in self.bars.iter().zip(&self.peaks).zip(&self.flashes).enumerate() {
            let x0 = rect.left() + pitch * b as f32 + (pitch - bar_w) / 2.0;
            let x1 = x0 + bar_w;
            // The band's place among them, for a rainbow.
            let place = b as f32 / (bands - 1).max(1) as f32;
            let h = spread(bar_h);
            if h > 0.0 {
                let shape = LitBar { x0, x1, foot: floor, room: -top_room, h, flash, place, seam: 0.0 };
                shape.paint(&mut mesh, colours, pitch.min(rect.height() * 0.08));
                let tip = colours.at(h, place);
                if sunk > 0.0 {
                    let deep = (top_room * h).min(sunk);
                    let near = colours.at(0.0, place).lerp_to_gamma(tip, 0.6);
                    let near = near.gamma_multiply(MIRRORED * (0.5 + 0.5 * h + 0.5 * flash).min(1.3));
                    quad(
                        &mut mesh,
                        [pos2(x0, floor + 0.5), pos2(x1, floor + 0.5), pos2(x1, floor + deep), pos2(x0, floor + deep)],
                        [near, near, Color32::TRANSPARENT, Color32::TRANSPARENT],
                    );
                }
            }
            if peak > 0.0 {
                let y = floor - top_room * spread(peak) - PEAK_HEIGHT;
                let thin = PEAK_HEIGHT * 0.75;
                mesh.add_colored_rect(
                    Rect::from_min_max(pos2(x0, y), pos2(x1, y + thin)),
                    colours.peak(place).gamma_multiply(held(age)),
                );
            }
        }
        if sunk > 0.0 && kick > 0.0 {
            // The beat runs along the floor from the bass.
            let far = (0.35 + 0.5 * kick) * rect.width();
            let line: Vec<Pos2> = (0..=16).map(|i| pos2(rect.left() + far * i as f32 / 16.0, floor + 0.5)).collect();
            let fade = |i: usize| (1.0 - i as f32 / 16.0) * kick;
            let light = |p: Pos2| colours.at(0.8, (p.x - rect.left()) / rect.width());
            ribbon(&mut mesh, &line, |_| 9.0, |i, p| glow(light(p), 0.4 * fade(i)), true);
            ribbon(&mut mesh, &line, |_| 1.0, |i, p| glow(light(p), 0.9 * fade(i)), true);
        }
        painter.add(mesh);
    }

    /// Paints the bars as a panel of diodes in `rect`: lit up to the bar,
    /// each in the colour of its height with a hot middle, shining on what
    /// is about them, those just left going out slowly over it, the peak's
    /// one in the peaks' colour, the rest faint; a band struck lights up
    /// its column's top, and the beats' `waves` run through the panel, its
    /// unlit diodes glimmering as they pass. The lowest rows are mirrored
    /// in the floor.
    pub fn paint_led(&self, painter: &Painter, rect: Rect, waves: &[Wave]) {
        let bands = self.bars.len();
        let Diodes { height: segment, gap, between, .. } = Diodes::of(rect.height());
        if bands == 0 || rect.height() < segment {
            return;
        }
        let pitch = rect.width() / bands as f32;
        let bar_w = (pitch - between).max(1.0);
        let sunk = if rect.height() < FLOOR_FROM { 0.0 } else { (rect.height() * FLOOR).round() };
        let floor = rect.bottom() - sunk;
        let height = floor - rect.top();
        let count = ((height + gap) / (segment + gap)).max(1.0) as usize;
        // The segments stretched to fill the height.
        let step = (height + gap) / count as f32;
        let colours = palette::visual_for(crate::settings::Visual::Led);
        let mut mesh = Mesh::default();
        // The light the lit columns cast on the panel, under the diodes.
        for (b, &bar_h) in self.bars.iter().enumerate() {
            let h = spread(bar_h);
            if h <= 0.0 {
                continue;
            }
            let x = rect.left() + pitch * (b as f32 + 0.5);
            let place = b as f32 / (bands - 1).max(1) as f32;
            let flash = self.flashes[b];
            let pieces = (h * 8.0).ceil().max(1.0) as usize;
            let light = |k: usize| {
                let near = k as f32 / pieces as f32;
                glow(colours.at(h * near, place), LED_SHINE * (0.35 + 0.65 * near * near) * (1.0 + flash))
            };
            for k in 0..pieces {
                let y = |k: usize| floor - height * h * k as f32 / pieces as f32;
                let (low, high) = (light(k), light(k + 1));
                for side in [-1.0, 1.0] {
                    let far = x + side * 1.5 * pitch;
                    quad(
                        &mut mesh,
                        [pos2(x, y(k)), pos2(x, y(k + 1)), pos2(far, y(k + 1)), pos2(far, y(k))],
                        [low, high, Color32::TRANSPARENT, Color32::TRANSPARENT],
                    );
                }
            }
            let size = pitch.min(rect.height() * 0.09) * (1.2 + 1.2 * flash);
            let tip = glow(colours.at(h, place), 0.12 + 0.22 * flash);
            ellipse(&mut mesh, pos2(x, floor - height * h), vec2(size, size), tip);
        }
        let mirrored = ((sunk / step).ceil() as usize).min(count);
        for (b, (&bar_h, &(peak, age))) in self.bars.iter().zip(&self.peaks).enumerate() {
            let (h, embers, flash) = (spread(bar_h), spread(self.embers[b]), self.flashes[b]);
            let x0 = rect.left() + pitch * b as f32 + (pitch - bar_w) / 2.0;
            let x1 = x0 + bar_w;
            let place = b as f32 / (bands - 1).max(1) as f32;
            let panel = colours.at(0.45, place);
            // The floor's light: the column's, short of the top's red.
            let deep = colours.at(h.min(0.6), place);
            let lit = (h * count as f32).round() as usize;
            let glowing = ((embers * count as f32).round() as usize).max(lit);
            let peak_at = (peak > 0.0)
                .then(|| ((spread(peak) * count as f32).ceil() as usize).clamp(1, count) - 1);
            for i in 0..count {
                let y1 = floor - step * i as f32;
                let y0 = y1 - step + gap;
                let across = (x0 + bar_w / 2.0 - rect.left()) / rect.width();
                let up = (floor - (y0 + y1) / 2.0) / rect.width();
                let wave = waves.iter().map(|w| w.at(across, up)).fold(0.0, f32::max);
                let colour = colours.at((i as f32 + 0.5) / count as f32, place);
                let (edge, middle) = if i < lit {
                    // Nearer the top, brighter.
                    let near = (i + 1) as f32 / lit as f32;
                    let light = (0.66 + 0.34 * near.powf(1.6) + 0.25 * wave).min(1.0);
                    let hot = 0.12 + 0.3 * near.powi(6) + 0.3 * flash * near.powi(3) + 0.25 * wave;
                    let middle = colour.lerp_to_gamma(Color32::WHITE, hot.min(0.8));
                    (colour.gamma_multiply(0.8 * light), middle.gamma_multiply(light))
                } else if peak_at == Some(i) {
                    // Falling, it goes back to its diode's own colour.
                    let falls = (age.max(0.0) / 0.35).min(1.0);
                    let c = colours.peak(place).lerp_to_gamma(colour, 0.85 * falls);
                    let light = 1.0 - 0.35 * falls;
                    (c.gamma_multiply(0.7 * light), c.gamma_multiply(light))
                } else {
                    let left = if i < glowing {
                        0.4 * (glowing - i) as f32 / (glowing - lit) as f32
                    } else {
                        0.0
                    };
                    // The panel at rest and the wave in its colour at half
                    // its height: a red top's diodes unlit were a muddy
                    // brown, a wave there an alarm.
                    let light = LED_UNLIT + left + LED_WAVE * wave;
                    let c = panel.lerp_to_gamma(colour, left / light);
                    (c.gamma_multiply(0.75 * light), c.gamma_multiply(1.2 * light))
                };
                diode(&mut mesh, x0, x1, y0, y1, edge, middle);
                if i < mirrored {
                    // In the floor upside down, going out with the depth.
                    let top = floor + gap + step * i as f32;
                    let bottom = (top + step - gap).min(rect.bottom());
                    let fade = LED_MIRRORED * (1.0 - (top - floor) / sunk).max(0.0);
                    if bottom > top {
                        // The whole column's light, not its dim foot's.
                        let c = if i < lit { colour.lerp_to_gamma(deep, 0.5) } else { edge };
                        let c = c.gamma_multiply(fade * (0.8 + 0.4 * flash).min(1.0));
                        mesh.add_colored_rect(Rect::from_min_max(pos2(x0, top), pos2(x1, bottom)), c);
                    }
                }
            }
        }
        painter.add(mesh);
    }

    /// Paints the bars up and down from the middle line of `rect`, each
    /// half as the plain spectrum's bar, the peaks on both sides; the line
    /// is a seam of light, brighter on a beat of `kick`.
    pub fn paint_mirror(&self, painter: &Painter, rect: Rect, kick: f32) {
        let bands = self.bars.len() / 2;
        if bands == 0 || rect.height() <= 2.0 * PEAK_HEIGHT + 2.0 {
            return;
        }
        let pitch = rect.width() / bands as f32;
        let bar_w = (pitch - BAR_GAP).max(1.0);
        let cy = rect.center().y;
        let room = rect.height() / 2.0 - PEAK_HEIGHT - 0.5;
        let colours = palette::visual_for(crate::settings::Visual::Mirror);
        let mut mesh = Mesh::default();
        let size = pitch.min(rect.height() * 0.06);
        for b in 0..bands {
            let x0 = rect.left() + pitch * b as f32 + (pitch - bar_w) / 2.0;
            let x1 = x0 + bar_w;
            let place = b as f32 / (bands - 1).max(1) as f32;
            for (i, side) in [(b, -1.0), (b + bands, 1.0)] {
                let h = spread(self.bars[i]);
                let (peak, age) = self.peaks[i];
                if h > 0.0 {
                    let flash = self.flashes[i];
                    let seam = 0.7 + 0.3 * kick;
                    LitBar { x0, x1, foot: cy, room: side * room, h, flash, place, seam }
                        .paint(&mut mesh, colours, size);
                }
                if peak > 0.0 {
                    let y = cy + side * room * spread(peak);
                    mesh.add_colored_rect(
                        Rect::from_two_pos(pos2(x0, y), pos2(x1, y + side * PEAK_HEIGHT * 0.75)),
                        colours.peak(place).gamma_multiply(held(age)),
                    );
                }
            }
        }
        // The seam, as bright as the bands over it are loud.
        let loud = |i: usize| spread(self.bars[i].max(self.bars[i + bands])).sqrt();
        let line: Vec<Pos2> = (0..bands).map(|b| pos2(rect.left() + pitch * (b as f32 + 0.5), cy)).collect();
        let light = |p: Pos2| colours.at(0.0, (p.x - rect.left()) / rect.width());
        let wide = rect.height() * (0.05 + 0.09 * kick);
        ribbon(&mut mesh, &line, |_| wide, |i, p| glow(light(p), (0.18 + 0.4 * kick) * loud(i)), true);
        ribbon(&mut mesh, &line, |_| 0.8, |i, p| glow(light(p), (0.5 + 0.5 * kick) * loud(i)), true);
        painter.add(mesh);
    }

    /// Paints the bars' tops as a neon tube over a fill fading from it, with
    /// where it just was as fainter lines behind (`echoes`), the peaks a
    /// thin line over it, all mirrored in the floor; a beat of `kick`
    /// widens the tube's glow.
    pub fn paint_curve(&self, painter: &Painter, rect: Rect, kick: f32) {
        let bands = self.bars.len();
        if bands < 2 || rect.height() <= 2.0 {
            return;
        }
        let pitch = rect.width() / bands as f32;
        let sunk = if rect.height() < FLOOR_FROM { 0.0 } else { (rect.height() * FLOOR).round() };
        let floor = rect.bottom() - sunk;
        let room = floor - rect.top() - 2.0;
        let colours = palette::visual_for(crate::settings::Visual::Curve);
        let place = |p: Pos2| ((p.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
        let level = |p: Pos2| ((floor - p.y) / room).clamp(0.0, 1.0);
        // The bands' levels as a smooth line out to the edges.
        let through = |levels: &mut dyn Iterator<Item = f32>| {
            let mut tops: Vec<Pos2> = levels
                .enumerate()
                .map(|(b, l)| pos2(rect.left() + pitch * (b as f32 + 0.5), floor - room * spread(l)))
                .collect();
            tops.insert(0, pos2(rect.left(), tops[0].y));
            tops.push(pos2(rect.right(), tops[tops.len() - 1].y));
            smooth(&tops, rect.top(), floor)
        };
        let line = through(&mut self.bars.iter().copied());
        let mut mesh = Mesh::default();
        let fill = |p: Pos2, alpha: f32| colours.at(level(p), place(p)).gamma_multiply(alpha);
        for w in line.windows(2) {
            let (a, b) = (w[0], w[1]);
            // Most of its light close under the line.
            let (ma, mb) = (a.lerp(pos2(a.x, floor), 0.45), b.lerp(pos2(b.x, floor), 0.45));
            let (fa, fb) = (pos2(a.x, floor), pos2(b.x, floor));
            quad(&mut mesh, [a, b, mb, ma], [fill(a, 0.6), fill(b, 0.6), fill(b, 0.22), fill(a, 0.22)]);
            quad(&mut mesh, [ma, mb, fb, fa], [fill(a, 0.22), fill(b, 0.22), fill(b, 0.07), fill(a, 0.07)]);
            if sunk > 0.0 {
                let down = |p: Pos2| pos2(p.x, floor + (floor - p.y).min(sunk));
                let clear = Color32::TRANSPARENT;
                let near = |p: Pos2| fill(p, 0.2 * level(p).sqrt());
                quad(&mut mesh, [fa, fb, down(b), down(a)], [near(a), near(b), clear, clear]);
            }
        }
        let tube = |p: Pos2| colours.at(1.0, place(p));
        for (k, echo) in self.echoes.iter().enumerate().filter(|(_, e)| e.len() == bands) {
            let old = through(&mut echo.iter().copied());
            let alpha = 0.42 * (1.0 - k as f32 / ECHOES as f32);
            ribbon(&mut mesh, &old, |_| 1.1, |_, p| glow(tube(p), alpha), true);
        }
        // The neon tube: a wide soft glow and a narrower one about it, added
        // to the ground.
        let size = (rect.height() / 90.0).min(1.0);
        for (half, alpha) in [(8.0 + 9.0 * kick, 0.2 + 0.14 * kick), (3.0, 0.45)] {
            haze(&mut mesh, &line, half * size, |_, p| glow(tube(p), alpha));
        }
        // The peaks a thin line in the tube's colour (pale tints of it read
        // as grey).
        let peaks = through(&mut self.peaks.iter().map(|&(p, _)| p));
        ribbon(
            &mut mesh,
            &peaks,
            |_| 0.6,
            |_, p| if level(p) > 0.0 { tube(p).gamma_multiply(0.55) } else { Color32::TRANSPARENT },
            true,
        );
        // The tube's core: its colour drawn towards white.
        let core = |p: Pos2| {
            let c = tube(p);
            c.lerp_to_gamma(Color32::WHITE, 0.35 + 0.3 * kick)
        };
        ribbon(&mut mesh, &line, |_| 0.9, |_, p| core(p), false);
        painter.add(mesh);
    }
}

/// A bar of light from `foot` to `h` of `room` (points, signed: negative
/// up): dim at its foot (but for `seam`, the light there), lit towards its
/// top, the top itself light, a halo about it as the band is struck.
struct LitBar {
    x0: f32,
    x1: f32,
    foot: f32,
    room: f32,
    h: f32,
    flash: f32,
    place: f32,
    seam: f32,
}

impl LitBar {
    /// `size`: the halo's scale in points.
    fn paint(&self, mesh: &mut Mesh, colours: VisualPalette, size: f32) {
        let LitBar { x0, x1, foot, room, h, flash, place, seam } = *self;
        let colour = |l: f32| {
            let near = (l / h).clamp(0.0, 1.0);
            let c = colours.at(l, place);
            let c = c.lerp_to_gamma(Color32::WHITE, 0.35 * flash * near);
            let lit = FOOT + (1.0 - FOOT) * near.powf(1.35);
            c.gamma_multiply(lit.max(seam * (1.0 - l / SEAM)))
        };
        bar(mesh, x0, x1, foot, room, h, colour);
        let tip = colours.at(h, place);
        let y = foot + room * h;
        let halo = vec2(1.5 + 1.8 * flash, 1.3 + 2.2 * flash) * size;
        ellipse(mesh, pos2((x0 + x1) / 2.0, y), halo, glow(tip, 0.05 + 0.3 * flash));
        let cap = tip.lerp_to_gamma(colours.peak(place), 0.35 + 0.5 * flash);
        let thick = CAP.min((room * h).abs());
        mesh.add_colored_rect(Rect::from_two_pos(pos2(x0, y), pos2(x1, y - room.signum() * thick)), cap);
    }
}

/// The sizes of the LEDs, in points: a bar with the gap beside it, a diode,
/// the gap under it and the one between two bars.
struct Diodes {
    pitch: f32,
    height: f32,
    gap: f32,
    between: f32,
}

impl Diodes {
    /// Those of a display `height` high.
    fn of(height: f32) -> Diodes {
        if height < FLOOR_FROM { LED_SMALL } else { LED_PANEL }
    }
}

/// A beat's wave of light through the LEDs, from the bass outwards.
#[derive(Clone, Copy, Debug)]
pub struct Wave {
    /// Seconds since the beat, and its strength (0 to 1).
    age: f32,
    strength: f32,
}

impl Wave {
    /// Its light `across` and `up` the panel, both as shares of its width.
    fn at(&self, across: f32, up: f32) -> f32 {
        const FROM: f32 = 0.06;
        let far = ((across - FROM).powi(2) + up * up).sqrt();
        let past = self.age / WAVE_S - far;
        let wide = if past < 0.0 { WAVE_FRONT } else { WAVE_TRAIL };
        let left = (1.0 - self.age / WAVE_S).max(0.0);
        self.strength * left.sqrt() * (-(past / wide).powi(2)).exp()
    }
}

/// A diode: a lens lit in its `middle`, darker to its `edge`.
fn diode(mesh: &mut Mesh, x0: f32, x1: f32, y0: f32, y1: f32, edge: Color32, middle: Color32) {
    let i = mesh.vertices.len() as u32;
    mesh.colored_vertex(pos2((x0 + x1) / 2.0, (y0 + y1) / 2.0), middle);
    for p in [pos2(x0, y0), pos2(x1, y0), pos2(x1, y1), pos2(x0, y1)] {
        mesh.colored_vertex(p, edge);
    }
    for k in 0..4 {
        mesh.add_triangle(i, i + 1 + k, i + 1 + (k + 1) % 4);
    }
}

/// A peak's light `age` seconds into its fall: bright while it holds.
fn held(age: f32) -> f32 {
    0.85 * (1.0 - 0.65 * (age.max(0.0) / 0.4).min(1.0))
}

/// A bar's height for its band's `level`.
fn spread(level: f32) -> f32 {
    level.max(0.0).powf(SPREAD)
}

/// A Catmull-Rom spline through `points` (left to right), four points a
/// span, kept between `top` and `bottom`.
fn smooth(points: &[Pos2], top: f32, bottom: f32) -> Vec<Pos2> {
    const STEPS: usize = 4;
    let n = points.len();
    let mut out = Vec::with_capacity(n * STEPS);
    for i in 0..n.saturating_sub(1) {
        let p0 = points[i.saturating_sub(1)];
        let (p1, p2) = (points[i], points[i + 1]);
        let p3 = points[(i + 2).min(n - 1)];
        for s in 0..STEPS {
            let t = s as f32 / STEPS as f32;
            let (t2, t3) = (t * t, t * t * t);
            let y = 0.5
                * (2.0 * p1.y
                    + (p2.y - p0.y) * t
                    + (2.0 * p0.y - 5.0 * p1.y + 4.0 * p2.y - p3.y) * t2
                    + (3.0 * p1.y - p0.y - 3.0 * p2.y + p3.y) * t3);
            out.push(pos2(p1.x + (p2.x - p1.x) * t, y.clamp(top, bottom)));
        }
    }
    if let Some(&last) = points.last() {
        out.push(last);
    }
    out
}

/// A bar from `foot` to `h` of `room` (points, signed: negative up), in
/// pieces of at most `BAR_PIECE` of the height, each from the colour at
/// its lower level to the one at its upper: a gradient of several colours
/// (Winamp's green, yellow, red) is not one blend from the foot to the
/// top, which went through a muddy olive.
fn bar(
    mesh: &mut Mesh,
    x0: f32,
    x1: f32,
    foot: f32,
    room: f32,
    h: f32,
    colour: impl Fn(f32) -> Color32,
) {
    const BAR_PIECE: f32 = 1.0 / 15.0;
    let pieces = (h / BAR_PIECE).ceil().max(1.0) as usize;
    for k in 0..pieces {
        let (a, b) = (k as f32 * BAR_PIECE, ((k + 1) as f32 * BAR_PIECE).min(h));
        let (ya, yb) = (foot + room * a, foot + room * b);
        let (ca, cb) = (colour(a), colour(b));
        let i = mesh.vertices.len() as u32;
        mesh.colored_vertex(pos2(x0, yb), cb);
        mesh.colored_vertex(pos2(x1, yb), cb);
        mesh.colored_vertex(pos2(x1, ya), ca);
        mesh.colored_vertex(pos2(x0, ya), ca);
        mesh.add_triangle(i, i + 1, i + 2);
        mesh.add_triangle(i, i + 2, i + 3);
    }
}

/// The spectrum as a scene: the analyzer's bars (`Visual::Spectrum`), LEDs,
/// curve, or the left and right channels about the middle line
/// (`Visual::Mirror`, stereo).
pub struct Spectrum {
    analyzer: Analyzer,
    beat: Beat,
    /// The beats' waves through the LEDs, the latest last.
    waves: Vec<Wave>,
    visual: Visual,
}

impl Spectrum {
    pub fn new(visual: Visual) -> Spectrum {
        Spectrum {
            analyzer: Analyzer::new(),
            beat: Beat::default(),
            waves: Vec::new(),
            visual,
        }
    }
}

impl Scene for Spectrum {
    fn stereo(&self) -> bool {
        self.visual == Visual::Mirror
    }

    fn hear(&mut self, sound: &Sound, size: egui::Vec2) {
        self.beat.hear(sound);
        let elapsed = sound.clock.elapsed();
        self.beat.follow(sound.heard.is_some(), elapsed);
        if self.visual == Visual::Led {
            for wave in &mut self.waves {
                wave.age += elapsed;
            }
            self.waves.retain(|w| w.age < WAVE_S);
            if let Some(strength) = self.beat.struck().filter(|_| sound.heard.is_some()) {
                self.waves.push(Wave { age: 0.0, strength: strength.clamp(0.0, 1.0) });
            }
        }
        let pitch = match self.visual {
            Visual::Led => Diodes::of(size.y).pitch,
            Visual::Curve => CURVE_PITCH,
            _ => BAR_PITCH,
        };
        let bands = Analyzer::bands_for(size.x, pitch);
        if self.visual == Visual::Mirror {
            let (mid, side) = sound.last(N).unzip();
            let (rate, elapsed) = (sound.clock.rate, sound.clock.elapsed());
            self.analyzer.feed_mirror(mid, side.flatten(), rate, bands, elapsed);
        } else {
            self.analyzer.feed(sound.levels(bands), bands);
        }
    }

    fn paint(&mut self, painter: &Painter, rect: Rect) {
        match self.visual {
            Visual::Led => self.analyzer.paint_led(painter, rect, &self.waves),
            Visual::Curve => self.analyzer.paint_curve(painter, rect, self.beat.kick()),
            Visual::Mirror => self.analyzer.paint_mirror(painter, rect, self.beat.kick()),
            _ => self.analyzer.paint(painter, rect, self.beat.kick()),
        }
    }

    fn active(&self) -> bool {
        self.analyzer.active()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silence_shows_nothing() {
        let mut a = Analyzer::new();
        assert!(a.levels(&vec![0.0; N], 44100, 32).iter().all(|&l| l == 0.0));
        a.feed(None, 32);
        assert!(!a.active());
    }

    #[test]
    fn mirror_separates_channels_and_keeps_mono_symmetric() {
        let wave: Vec<_> = (0..N).map(|i| (i as f32 * 0.1).sin() * 0.25).collect();
        let opposite: Vec<_> = wave.iter().map(|s| -s).collect();
        for (side, silent) in [(&wave, 1), (&opposite, 0)] {
            let mut a = Analyzer::new();
            a.feed_mirror(Some(&wave), Some(side), 48000, 32, 0.02);
            for (i, channel) in a.bars.chunks(32).enumerate() {
                assert_eq!(channel.iter().any(|&v| v > 0.7), i != silent);
                let peaks = &a.peaks[i * 32..(i + 1) * 32];
                assert_eq!(peaks.iter().any(|p| p.0 > 0.7), i != silent);
            }
            for _ in 0..20 {
                a.feed_mirror(None, None, 0, 32, 0.1);
            }
            assert!(!a.active());
        }
        let mut a = Analyzer::new();
        a.feed_mirror(Some(&wave), None, 48000, 32, 0.02);
        assert_eq!(a.bars[..32], a.bars[32..]);
    }

    #[test]
    fn a_band_struck_flashes_and_goes_dim() {
        let mut a = Analyzer::new();
        a.update_bars(vec![0.0, 0.5], 0.02);
        a.update_bars(vec![0.6, 0.52], 0.02);
        // The second hardly rose: it had flashed as it appeared.
        assert!(a.flashes[0] > 0.99 && a.flashes[1] < 0.95, "{:?}", a.flashes);
        for _ in 0..40 {
            a.update_bars(vec![0.6, 0.52], 0.02);
        }
        assert!(a.flashes.iter().all(|&f| f < 0.02), "{:?}", a.flashes);
    }

    #[test]
    fn an_afterglow_and_echoes_follow_the_bars() {
        let mut a = Analyzer::new();
        a.update_bars(vec![1.0; 4], 0.02);
        for _ in 0..15 {
            a.update_bars(vec![0.0; 4], 0.02);
        }
        assert!(a.embers[0] > a.bars[0] + 0.2, "{} {}", a.embers[0], a.bars[0]);
        assert!(!a.echoes.is_empty() && a.echoes.len() <= ECHOES);
        assert!(a.echoes.iter().all(|e| e.len() == 4 && e[0] >= a.bars[0]));
        for _ in 0..200 {
            a.update_bars(vec![0.0; 4], 0.02);
        }
        assert!(!a.active() && a.echoes.len() == ECHOES);
        // Another width: no lines of the old one.
        a.update_bars(vec![0.0; 6], 0.02);
        assert!(a.echoes.iter().all(|e| e.len() == 6));
    }

    #[test]
    fn a_wave_runs_outwards_and_goes_out() {
        let at = |age: f32, across: f32| Wave { age, strength: 1.0 }.at(across, 0.0);
        let top = |age: f32| {
            let light = (0..=100).map(|i| at(age, i as f32 / 100.0));
            light.enumerate().max_by(|a, b| a.1.total_cmp(&b.1)).expect("light")
        };
        let (near, far) = (top(0.15), top(0.45));
        assert!(near.0 < far.0 && near.1 > far.1 && far.1 > 0.5, "{near:?} {far:?}");
        // Nothing far before its front, and nothing left at its end.
        assert!(at(0.15, 0.5) < 0.001);
        assert!((0..=100).all(|i| at(WAVE_S, i as f32 / 100.0) == 0.0));
    }

    /// Any size a display may have, with bars, peaks and a wave: painted,
    /// all of it within the display's height but for the soft light.
    #[test]
    fn the_leds_fit_any_display() {
        let mut a = Analyzer::new();
        a.update_bars(vec![1.0, 0.7, 0.3, 0.0, 0.9, 0.5, 0.2, 1.0], 0.02);
        a.update_bars(vec![0.4; 8], 0.05);
        let wave = [Wave { age: 0.2, strength: 1.0 }];
        for height in [1.0, 5.0, 24.0, 59.0, 60.0, 118.0, 700.0] {
            let rect = Rect::from_min_size(pos2(10.0, 20.0), vec2(90.0, height));
            let ctx = egui::Context::default();
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                a.paint_led(&ui.ctx().debug_painter(), rect, &wave);
            });
            out.textures_delta.clear();
            let meshes = out.shapes.iter().filter_map(|s| match &s.shape {
                egui::Shape::Mesh(mesh) => Some(mesh),
                _ => None,
            });
            let mut diodes = 0;
            for v in meshes.flat_map(|m| &m.vertices).filter(|v| v.color.a() > 0) {
                assert!(v.pos.y >= rect.top() - 0.01 && v.pos.y <= rect.bottom() + 0.01, "{height}: {:?}", v.pos);
                diodes += 1;
            }
            assert_eq!(diodes > 0, height >= LED_SMALL.height, "{height}");
        }
    }

    #[test]
    fn a_soft_light_never_folds() {
        let line = [pos2(0.0, 50.0), pos2(1.0, 5.0), pos2(2.0, 60.0), pos2(3.0, 50.0)];
        let mut mesh = Mesh::default();
        haze(&mut mesh, &line, 8.0, |_, _| Color32::WHITE);
        for (row, p) in mesh.vertices.chunks(3).zip(line) {
            assert!(row.iter().all(|v| v.pos.x == p.x));
            assert!(row[0].pos.y <= p.y - 8.0 && row[0].pos.y >= p.y - 16.0);
        }
    }

    #[test]
    fn bars_fall_and_peaks_hold() {
        let mut a = Analyzer::new();
        a.feed(None, 4);
        a.bars = vec![1.0; 4];
        a.peaks = vec![(1.0, -PEAK_HOLD_S); 4];
        // A frame of 0.1 s of silence: the bars fall, the peaks hold.
        a.last = Instant::now() - std::time::Duration::from_millis(100);
        a.feed(None, 4);
        assert!(a.bars[0] < 0.8 && a.bars[0] > 0.7, "{}", a.bars[0]);
        assert_eq!(a.peaks[0].0, 1.0);
        assert!(a.active());
    }
}
