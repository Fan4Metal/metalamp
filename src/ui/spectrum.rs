//! The spectrum analyzer on the right of the player bar:
//! bars over log-spaced bands with peaks that hold and fall, the bands'
//! levels those of the analysis (`audio::analysis::spectrum`).

use std::collections::VecDeque;
use std::time::Instant;

use egui::{Color32, Mesh, Painter, Pos2, Rect, pos2, vec2};

use crate::audio::analysis::spectrum::{self as analysis, Fft};
pub use crate::audio::analysis::spectrum::N;
use crate::palette::{self, VisualPalette};
use super::draw::{ellipse, glow, quad, ribbon};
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
/// The LED spectrum's bars and their segments: a segment and the gap
/// under it, an unlit one's share of its colour.
pub const LED_PITCH: f32 = 9.0;
const LED_SEGMENT: f32 = 3.0;
const LED_GAP: f32 = 1.0;
const LED_UNLIT: f32 = 0.09;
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
        let dark = colours.is_dark();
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
            ribbon(&mut mesh, &line, |_| 9.0, |i, p| glow(light(p), 0.4 * fade(i), dark), true);
            ribbon(&mut mesh, &line, |_| 1.0, |i, p| glow(light(p), 0.9 * fade(i), dark), true);
        }
        painter.add(mesh);
    }

    /// Paints the bars as columns of segments in `rect`: lit up to the
    /// bar, each in the colour of its height, those just left going out
    /// slowly over it, the peak's segment lit in the peaks' colour, the
    /// rest faint; a band struck lights up its column's top.
    pub fn paint_led(&self, painter: &Painter, rect: Rect) {
        let bands = self.bars.len();
        if bands == 0 || rect.height() < LED_SEGMENT {
            return;
        }
        let pitch = rect.width() / bands as f32;
        let bar_w = (pitch - BAR_GAP).max(1.0);
        let count = ((rect.height() + LED_GAP) / (LED_SEGMENT + LED_GAP)).max(1.0) as usize;
        // The segments stretched to fill the height.
        let step = (rect.height() + LED_GAP) / count as f32;
        let colours = palette::visual_for(crate::settings::Visual::Led);
        let dark = colours.is_dark();
        let mut mesh = Mesh::default();
        for (b, (&bar_h, &(peak, age))) in self.bars.iter().zip(&self.peaks).enumerate() {
            let (h, embers, flash) = (spread(bar_h), spread(self.embers[b]), self.flashes[b]);
            let x0 = rect.left() + pitch * b as f32 + (pitch - bar_w) / 2.0;
            let place = b as f32 / (bands - 1).max(1) as f32;
            let lit = (h * count as f32).round() as usize;
            let glowing = ((embers * count as f32).round() as usize).max(lit);
            let peak_at = (peak > 0.0)
                .then(|| ((spread(peak) * count as f32).ceil() as usize).clamp(1, count) - 1);
            for i in 0..count {
                let y1 = rect.bottom() - step * i as f32;
                let colour = colours.at((i as f32 + 0.5) / count as f32, place);
                let colour = if i < lit {
                    // Nearer the top, brighter.
                    let near = (i + 1) as f32 / lit as f32;
                    let hot = if dark { 0.25 * flash * near.powi(3) } else { 0.0 };
                    colour.lerp_to_gamma(Color32::WHITE, hot).gamma_multiply(0.5 + 0.5 * near.powf(1.5))
                } else if peak_at == Some(i) {
                    colours.peak(place).gamma_multiply(held(age).max(0.45))
                } else if i < glowing {
                    let left = (glowing - i) as f32 / (glowing - lit) as f32;
                    colour.gamma_multiply(LED_UNLIT + 0.4 * left)
                } else {
                    colour.gamma_multiply(LED_UNLIT)
                };
                mesh.add_colored_rect(
                    Rect::from_min_max(pos2(x0, y1 - step + LED_GAP), pos2(x0 + bar_w, y1)),
                    colour,
                );
            }
            if lit > 0 && flash > 0.02 {
                let at = pos2(x0 + bar_w / 2.0, rect.bottom() - step * (lit as f32 - 0.5));
                let size = pitch.min(rect.height() * 0.08) * (1.2 + 1.6 * flash);
                let tip = colours.at(h, place);
                ellipse(&mut mesh, at, vec2(size, size * 1.2), glow(tip, 0.26 * flash, dark));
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
        let dark = colours.is_dark();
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
        ribbon(&mut mesh, &line, |_| wide, |i, p| glow(light(p), (0.18 + 0.4 * kick) * loud(i), dark), true);
        ribbon(&mut mesh, &line, |_| 0.8, |i, p| glow(light(p), (0.5 + 0.5 * kick) * loud(i), dark), true);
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
        let dark = colours.is_dark();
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
            ribbon(&mut mesh, &old, |_| 1.1, |_, p| glow(tube(p), alpha, dark), true);
        }
        // The neon tube: a wide soft glow and a narrower one about it, added
        // to the ground on a dark theme.
        let thin = if dark { 1.0 } else { 0.45 };
        let size = (rect.height() / 90.0).min(1.0);
        for (half, alpha) in [(8.0 + 9.0 * kick, 0.2 + 0.14 * kick), (3.0, 0.45)] {
            haze(&mut mesh, &line, half * size, |p| glow(tube(p), alpha * thin, dark));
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
        // The tube's core: its colour drawn towards white on a dark ground.
        let core = |p: Pos2| {
            let c = tube(p);
            if dark { c.lerp_to_gamma(Color32::WHITE, 0.35 + 0.3 * kick) } else { c }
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
        let dark = colours.is_dark();
        let colour = |l: f32| {
            let near = (l / h).clamp(0.0, 1.0);
            let c = colours.at(l, place);
            let c = if dark { c.lerp_to_gamma(Color32::WHITE, 0.35 * flash * near) } else { c };
            let lit = FOOT + (1.0 - FOOT) * near.powf(1.35);
            c.gamma_multiply(lit.max(seam * (1.0 - l / SEAM)))
        };
        bar(mesh, x0, x1, foot, room, h, colour);
        let tip = colours.at(h, place);
        let y = foot + room * h;
        let halo = vec2(1.5 + 1.8 * flash, 1.3 + 2.2 * flash) * size;
        ellipse(mesh, pos2((x0 + x1) / 2.0, y), halo, glow(tip, 0.05 + 0.3 * flash, dark));
        let cap = tip.lerp_to_gamma(colours.peak(place), 0.35 + 0.5 * flash);
        let thick = CAP.min((room * h).abs());
        mesh.add_colored_rect(Rect::from_two_pos(pos2(x0, y), pos2(x1, y - room.signum() * thick)), cap);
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

/// A soft light `half` points above and below a line running to the right:
/// a `ribbon` that wide folds over itself at the line's sharp turns and
/// leaves bright spurs there.
fn haze(mesh: &mut Mesh, line: &[Pos2], half: f32, colour: impl Fn(Pos2) -> Color32) {
    let base = mesh.vertices.len() as u32;
    let last = line.len().saturating_sub(1);
    for (i, &p) in line.iter().enumerate() {
        let way = line[(i + 1).min(last)] - line[i.saturating_sub(1)];
        // As thick across a steep piece as across a level one, to a point.
        let tall = half * (way.length() / way.x.max(1e-3)).min(2.0);
        mesh.colored_vertex(p - vec2(0.0, tall), Color32::TRANSPARENT);
        mesh.colored_vertex(p, colour(p));
        mesh.colored_vertex(p + vec2(0.0, tall), Color32::TRANSPARENT);
    }
    for i in 0..last as u32 {
        let (a, b) = (base + 3 * i, base + 3 * (i + 1));
        for k in 0..2 {
            mesh.add_triangle(a + k, a + k + 1, b + k + 1);
            mesh.add_triangle(a + k, b + k + 1, b + k);
        }
    }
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
    visual: Visual,
}

impl Spectrum {
    pub fn new(visual: Visual) -> Spectrum {
        Spectrum {
            analyzer: Analyzer::new(),
            beat: Beat::default(),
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
        self.beat.follow(sound.heard.is_some(), sound.clock.elapsed());
        let pitch = match self.visual {
            Visual::Led => LED_PITCH,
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
            Visual::Led => self.analyzer.paint_led(painter, rect),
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
    fn a_soft_light_never_folds() {
        let line = [pos2(0.0, 50.0), pos2(1.0, 5.0), pos2(2.0, 60.0), pos2(3.0, 50.0)];
        let mut mesh = Mesh::default();
        haze(&mut mesh, &line, 8.0, |_| Color32::WHITE);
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
