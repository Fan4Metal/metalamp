//! Goniometer: a studio's panel for the stereo field. In the middle a
//! round tube: each frame heard is a point, up by its mid (the channels
//! added), across by its side (their difference), the left channel alone
//! along the upper left diagonal and the right along the upper right; a
//! mono sound is a line straight up, a wide one a cloud, and channels out
//! of phase lie across. The beam runs through the points on a curve and
//! lights the phosphor by the time it stays, so turns are hot and leaps
//! faint; the light fades, with a bloom round it. The picture is scaled to
//! the loudness heard of late (up to `MOST_GAIN` times), so quiet music
//! fills it too.
//!
//! Beside it, as room allows, instruments with needles: the level of each
//! channel, as a VU meter swings (`Needle`), against the loudness of the
//! music itself (`Goniometer::reference`), so quiet music moves them too;
//! and between them and the tube the balance of the channels and their
//! correlation (+1: one sound, 0: two unrelated, -1: out of phase). The
//! left is of one colour and the right of another, on the tube as on the
//! instruments. Paused, all stands; stopped, the light fades and the
//! needles fall back.

use std::f32::consts::TAU;

use egui::{
    Align2, Color32, ColorImage, FontId, Mesh, Painter, Pos2, Rect, Stroke, StrokeKind, TextureHandle,
    TextureOptions, Vec2, pos2, vec2,
};

use super::draw::{ellipse, glow, ribbon};
use super::scene::{Beat, Scene, Sound};
use super::scope::{SHADES, Shades, blur};
use crate::palette;
use crate::settings::Visual;

/// The picture's side in pixels at most.
const MOST_SIDE: f32 = 420.0;
/// The light halves this often.
const HALF_S: f32 = 0.07;
/// The light 20 ms of sound leave, in the picture's sides; and it shows by
/// this power, else a leap would not be seen beside a turn.
const LIGHT: f32 = 0.34;
const SHOWN: f32 = 0.5;
/// The beam goes from a frame to the next in so many pieces of a curve.
const PIECES: usize = 4;
/// The bloom's cells (points) and how bright it is.
const CELL: f32 = 2.4;
const BLOOM: f32 = 1.3;
/// The loudness followed falls by half in `PEAK_HALF_S`; the picture is
/// scaled up to `MOST_GAIN` times to fill `FILL` of it.
const PEAK_HALF_S: f32 = 1.5;
const MOST_GAIN: f32 = 6.0;
const FILL: f32 = 0.88;
/// The balance and the correlation follow in about this long.
const METER_S: f32 = 0.3;
/// 0 VU is the music's own loudness, followed over `REFERENCE_S`, but
/// between these (an RMS): silence is not blown up.
const REFERENCE_S: f32 = 6.0;
const REFERENCE: (f32, f32) = (0.03, 0.35);
/// A needle's spring: how fast it swings (radians a second) and how much
/// it is damped, so that it takes 0.3 s to a level and just passes it.
const SWING: f32 = 13.5;
const DAMPING: f32 = 0.81;
/// 0 VU stands at this share of the scale, +3 at its end.
const ZERO: f32 = 0.708;
/// The marks of a VU meter's scale, those named with their names.
const MARKS: [(f32, &str); 11] = [
    (-20.0, "20"),
    (-10.0, "10"),
    (-7.0, ""),
    (-5.0, "5"),
    (-3.0, ""),
    (-2.0, ""),
    (-1.0, ""),
    (0.0, "0"),
    (1.0, ""),
    (2.0, ""),
    (3.0, "+3"),
];
/// An instrument's width in its heights at least and at most, the gap
/// between them (points), and from what height they carry names.
const WIDE: (f32, f32) = (1.05, 1.5);
const GAP: f32 = 8.0;
const NAMED: f32 = 60.0;

/// An instrument's needle, 0 to 1 along its scale, on a spring.
#[derive(Clone, Copy, Debug, Default)]
struct Needle {
    at: f32,
    speed: f32,
}

impl Needle {
    fn follow(&mut self, to: f32, dt: f32) {
        // Small steps: the same at any frame rate, near enough.
        let steps = (dt / 0.004).ceil().clamp(1.0, 100.0);
        let dt = (dt / steps).min(0.01);
        for _ in 0..steps as usize {
            self.speed += (SWING * SWING * (to - self.at) - 2.0 * DAMPING * SWING * self.speed) * dt;
            self.at += self.speed * dt;
            // The pins at the ends.
            if !(0.0..=1.06).contains(&self.at) {
                self.at = self.at.clamp(0.0, 1.06);
                self.speed = 0.0;
            }
        }
    }
}

pub struct Goniometer {
    /// The light, row by row from the top.
    pixels: Vec<f32>,
    side: usize,
    /// Pixels a point, as last painted.
    scale: f32,
    /// The last frames of the sound drawn, for the curve to go on from.
    before: [Vec2; 3],
    peak: f32,
    /// The correlation (-1 to 1) and the balance (-1: left, 1: right).
    correlation: f32,
    balance: f32,
    /// The music's loudness, and the channels' needles.
    reference: f32,
    needles: [Needle; 2],
    /// The beat heard (`scene::Beat`), set before each feed.
    pub beat: Beat,
    lit: bool,
    trace: Option<TextureHandle>,
    bloom: Option<TextureHandle>,
    changed: bool,
    drawn: Option<palette::VisualPalette>,
}

impl Default for Goniometer {
    fn default() -> Self {
        Self::new()
    }
}

impl Goniometer {
    pub fn new() -> Goniometer {
        Goniometer {
            pixels: Vec::new(),
            side: 0,
            scale: 1.0,
            before: [Vec2::ZERO; 3],
            peak: 0.0,
            correlation: 0.0,
            balance: 0.0,
            reference: 0.0,
            needles: [Needle::default(); 2],
            beat: Beat::new(),
            lit: false,
            trace: None,
            bloom: None,
            changed: false,
            drawn: None,
        }
    }

    /// Moves on by `dt` seconds with the frames heard since the frame
    /// before (their mid and side; `None`: nothing heard; `moved` false:
    /// paused, it stands) for a display of `size`.
    pub fn feed(&mut self, heard: Option<(&[f32], &[f32])>, moved: bool, dt: f32, size: Vec2) {
        let side = (size.x.min(size.y) * self.scale).clamp(0.0, MOST_SIDE) as usize;
        if side != self.side {
            self.side = side;
            self.pixels = vec![0.0; side * side];
            self.lit = false;
            self.changed = true;
        }
        if side < 8 || (heard.is_some() && !moved) {
            return;
        }
        if dt <= 0.0 {
            return;
        }
        self.beat.follow(heard.is_some(), dt);
        if self.lit {
            let dim = 0.5f32.powf(dt / HALF_S);
            let mut lit = false;
            for p in &mut self.pixels {
                *p *= dim;
                if *p < 1e-3 {
                    *p = 0.0;
                } else {
                    lit = true;
                }
            }
            self.lit = lit;
            self.changed = true;
        }
        self.peak *= 0.5f32.powf(dt / PEAK_HALF_S);
        let follow = 1.0 - (-dt / METER_S).exp();
        let Some((mid, wide)) = heard.filter(|(m, s)| !m.is_empty() && m.len() == s.len()) else {
            self.correlation -= self.correlation * follow;
            self.balance -= self.balance * follow;
            self.needles.iter_mut().for_each(|n| n.follow(0.0, dt));
            return;
        };
        let loudest = mid.iter().zip(wide).map(|(m, s)| m.hypot(*s)).fold(0.0, f32::max);
        self.peak = self.peak.max(loudest);
        let (mut lr, mut ll, mut rr) = (0.0f32, 0.0f32, 0.0f32);
        for (&m, &s) in mid.iter().zip(wide) {
            let (l, r) = (m + s, m - s);
            lr += l * r;
            ll += l * l;
            rr += r * r;
        }
        let count = mid.len() as f32;
        let audible = (ll + rr) / count > 1e-10;
        let (correlation, balance) = if audible {
            let correlation = if ll * rr > 1e-12 {
                lr / (ll * rr).sqrt()
            } else {
                // One channel silent: unrelated.
                0.0
            };
            (correlation.clamp(-1.0, 1.0), (rr - ll) / (ll + rr))
        } else {
            (0.0, 0.0)
        };
        self.correlation += (correlation - self.correlation) * follow;
        self.balance += (balance - self.balance) * follow;
        let loud = ((ll + rr) / (2.0 * count)).sqrt();
        self.reference = if self.reference == 0.0 {
            loud
        } else {
            self.reference + (loud - self.reference) * (1.0 - (-dt / REFERENCE_S).exp())
        };
        let zero = self.reference.clamp(REFERENCE.0, REFERENCE.1);
        for (needle, power) in self.needles.iter_mut().zip([ll, rr]) {
            needle.follow(((power / count).sqrt() / zero * ZERO).min(1.06), dt);
        }
        if audible {
            self.draw(mid, wide, dt);
        } else {
            self.before = [Vec2::ZERO; 3];
        }
    }

    /// The beam's way through the frames into the picture, on from the
    /// frames before.
    fn draw(&mut self, mid: &[f32], wide: &[f32], dt: f32) {
        let n = self.side;
        let half = n as f32 / 2.0;
        let gain = (FILL / self.peak.max(1e-4)).clamp(1.0, MOST_GAIN) * half;
        // Match the exposure to the phosphor decay, relative to 50 Hz.
        // Brightness then stays the same at different frame rates, as
        // well as at different audio sample rates.
        let exposure = (1.0 - 0.5f32.powf(dt / HALF_S)) / (1.0 - 0.5f32.powf(0.02 / HALF_S));
        let light = LIGHT * n as f32 / (mid.len() * PIECES) as f32 * exposure;
        let [mut a, mut b, mut c] = self.before;
        let mut from = vec2(half, half) - b * gain;
        for (&m, &s) in mid.iter().zip(wide) {
            // The left channel alone up the left diagonal.
            let d = vec2(s, m);
            for k in 1..=PIECES {
                let t = k as f32 / PIECES as f32;
                // A curve through the frames (Catmull-Rom).
                let at = b + ((c - a) + ((a * 2.0 - b * 5.0 + c * 4.0 - d) + ((b - c) * 3.0 + d - a) * t) * t) * (0.5 * t);
                let to = vec2(half, half) - at * gain;
                let way = to - from;
                let steps = (way.abs().max_elem().ceil() as usize).clamp(1, n);
                for j in 1..=steps {
                    self.splat(from + way * (j as f32 / steps as f32), light / steps as f32);
                }
                from = to;
            }
            (a, b, c) = (b, c, d);
        }
        self.before = [a, b, c];
        self.lit = true;
        self.changed = true;
    }

    /// `light` at `at`, shared among the four pixels about it.
    fn splat(&mut self, at: Vec2, light: f32) {
        let n = self.side as isize;
        let at = at - Vec2::splat(0.5);
        let (x0, y0) = (at.x.floor(), at.y.floor());
        let (tx, ty) = (at.x - x0, at.y - y0);
        let (x, y) = (x0 as isize, y0 as isize);
        if x < 0 || y < 0 || x + 1 >= n || y + 1 >= n {
            return;
        }
        let i = (y * n + x) as usize;
        let n = n as usize;
        self.pixels[i] += light * (1.0 - tx) * (1.0 - ty);
        self.pixels[i + 1] += light * tx * (1.0 - ty);
        self.pixels[i + n] += light * (1.0 - tx) * ty;
        self.pixels[i + n + 1] += light * tx * ty;
    }

    /// Something still glows or moves: keep repainting.
    pub fn active(&self) -> bool {
        self.lit
            || self.correlation.abs() > 0.01
            || self.balance.abs() > 0.01
            || self.needles.iter().any(|n| n.at > 0.005)
    }

    pub fn paint(&mut self, painter: &Painter, rect: Rect) {
        let high = rect.height().min(rect.width());
        if high < 8.0 {
            return;
        }
        self.scale = painter.ctx().pixels_per_point();
        let colours = palette::visual_for(Visual::Goniometer);
        self.tube(painter, Rect::from_center_size(rect.center(), Vec2::splat(high)), colours);

        // The instruments either side, as many as there is room for: the
        // levels first, then the balance and the correlation.
        let room = (rect.width() - high) / 2.0 - GAP;
        let each = [2.0, 1.0]
            .map(|n| (n, (room - (n - 1.0) * GAP) / n))
            .into_iter()
            .find(|(_, wide)| *wide >= WIDE.0 * high);
        let Some((n, wide)) = each else {
            return;
        };
        let size = vec2(wide.min(WIDE.1 * high), high - 2.0);
        let step = size.x + GAP;
        let first = high / 2.0 + GAP + size.x / 2.0;
        let place = |k: f32| Rect::from_center_size(rect.center() + vec2(k.signum() * (first + (k.abs() - 1.0) * step), 0.0), size);
        let kick = self.beat.kick();
        for (k, name, side) in [(-n, "L", 0), (n, "R", 1)] {
            let needle = self.needles[side].at;
            let over = ((needle - ZERO) / (1.0 - ZERO) * 2.0).clamp(0.0, 1.0);
            instrument(painter, place(k), colours, Dial {
                name,
                place: side as f32,
                needle,
                light: 0.35 + 0.5 * needle + 0.15 * kick,
                lamp: Some(over),
            });
        }
        if n > 1.0 {
            for (k, name, value) in [
                (-1.0, tr!("Balance", "Баланс"), self.balance),
                (1.0, tr!("Correlation", "Корреляция"), self.correlation),
            ] {
                let needle = 0.5 + 0.5 * value.clamp(-1.0, 1.0);
                instrument(painter, place(k), colours, Dial {
                    name,
                    place: 0.5,
                    needle,
                    light: 0.45 + 0.15 * kick,
                    lamp: None,
                });
            }
        }
    }

    /// The round tube in `square`: its glass and guides, the trace.
    fn tube(&mut self, painter: &Painter, square: Rect, colours: palette::VisualPalette) {
        let dark = colours.is_dark();
        let (c, r) = (square.center(), square.width() / 2.0 - 1.0);
        let weak = palette::text_weak();
        let mut glass = Mesh::default();
        for (share, light) in [(1.0, 0.10), (0.6, 0.08)] {
            ellipse(&mut glass, c, Vec2::splat(r * share), glow(colours.at(0.5, 0.5), light * if dark { 1.0 } else { 0.6 }, dark));
        }
        painter.add(glass);
        // The guides: the mid's line up and the side's across, the
        // channels' diagonals, half of full scale, ticks on the rim.
        let line = weak.gamma_multiply(0.30);
        painter.circle_stroke(c, r, Stroke::new(1.2, weak.gamma_multiply(0.55)));
        painter.circle_stroke(c, r * 0.5, Stroke::new(1.0, line.gamma_multiply(0.6)));
        let along = |turn: f32| vec2((TAU * turn).sin(), -(TAU * turn).cos());
        for (turn, strong) in [(0.0, 1.0), (0.25, 0.6), (0.125, 1.0), (0.375, 1.0)] {
            painter.line_segment([c - along(turn) * r, c + along(turn) * r], Stroke::new(1.0, line.gamma_multiply(strong)));
        }
        for k in 0..24 {
            let way = along(k as f32 / 24.0);
            let long = if k % 3 == 0 { 0.09 } else { 0.05 };
            painter.line_segment([c + way * r * (1.0 - long), c + way * r], Stroke::new(1.0, weak.gamma_multiply(0.45)));
        }
        if r * 2.0 >= 40.0 {
            for (turn, name, place) in [(-0.125, "L", 0.0), (0.125, "R", 1.0)] {
                let at = c + along(turn) * r * 0.78 + along(turn).rot90() * if place > 0.5 { 7.0 } else { -7.0 };
                let colour = weak.lerp_to_gamma(colours.at(0.9, place), 0.7);
                painter.text(at, Align2::CENTER_CENTER, name, FontId::proportional(10.0), colour);
            }
        }

        let n = self.side;
        if n < 8 {
            return;
        }
        if self.changed || self.trace.is_none() || self.drawn != Some(colours) {
            self.light_up(painter, square.width(), colours);
        }
        let uv = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
        for t in [&self.bloom, &self.trace].into_iter().flatten() {
            painter.image(t.id(), square, uv, Color32::WHITE);
        }
    }

    /// The trace's picture and its bloom's.
    fn light_up(&mut self, painter: &Painter, wide: f32, colours: palette::VisualPalette) {
        let n = self.side;
        let shades = Shades::new(colours);
        let mut trace = ColorImage::filled([n, n], Color32::TRANSPARENT);
        let cells = ((wide / CELL).ceil() as usize).max(2);
        let mut bloom = vec![0.0f32; cells * cells];
        let share = (cells * cells) as f32 / (n * n) as f32;
        for (y, (row, lights)) in trace.pixels.chunks_mut(n).zip(self.pixels.chunks(n)).enumerate() {
            for (x, (pixel, &light)) in row.iter_mut().zip(lights).enumerate() {
                if light > 0.0 {
                    let shown = light.min(1.0).powf(SHOWN);
                    // Left and right are told apart soon off the middle.
                    let place = 0.5 + 1.5 * (x as f32 / n as f32 - 0.5);
                    *pixel = shades.row(place)[(shown * (SHADES - 1) as f32) as usize];
                    bloom[y * cells / n * cells + x * cells / n] += shown * share;
                }
            }
        }
        for _ in 0..2 {
            blur(&mut bloom, cells, cells);
        }
        let mut haze = ColorImage::filled([cells, cells], Color32::TRANSPARENT);
        for (i, (pixel, light)) in haze.pixels.iter_mut().zip(&bloom).enumerate() {
            let place = 0.5 + 1.5 * ((i % cells) as f32 / (cells - 1) as f32 - 0.5);
            *pixel = glow(colours.at(0.6, place.clamp(0.0, 1.0)), (BLOOM * light).min(0.7), colours.is_dark());
        }
        let ctx = painter.ctx();
        for (kept, image, name) in [(&mut self.trace, trace, "goniometer"), (&mut self.bloom, haze, "goniometer bloom")] {
            match kept {
                Some(t) => t.set(image, TextureOptions::LINEAR),
                None => *kept = Some(ctx.load_texture(name, image, TextureOptions::LINEAR)),
            }
        }
        self.changed = false;
        self.drawn = Some(colours);
    }
}

/// What an instrument shows.
struct Dial<'a> {
    name: &'a str,
    /// Its colour's place.
    place: f32,
    /// The needle, 0 to 1 along the scale, and the light behind it.
    needle: f32,
    light: f32,
    /// A level's: its scale is a VU meter's, and the lamp lights as it
    /// passes 0 (0 to 1); none: a scale with its zero in the middle.
    lamp: Option<f32>,
}

/// An instrument in `rect`: a lit face, a scale round a pivot under its
/// lower edge, a needle.
fn instrument(painter: &Painter, rect: Rect, colours: palette::VisualPalette, dial: Dial) {
    let dark = colours.is_dark();
    let painter = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
    let (w, h) = (rect.width(), rect.height());
    let named = h >= NAMED;
    let own = colours.at(0.85, dial.place);
    let ink = palette::text_weak();
    let corner = (0.07 * h).min(8.0);
    // The face, lit by a lamp from below.
    let face = palette::list_bg().lerp_to_gamma(colours.at(0.25, dial.place), if dark { 0.30 } else { 0.06 });
    painter.rect_filled(rect, corner, face);
    let mut lamp = Mesh::default();
    let foot = rect.center_bottom();
    let light = dial.light.clamp(0.0, 1.0) * if dark { 0.36 } else { 0.22 };
    ellipse(&mut lamp, foot, vec2(0.62 * w, 1.05 * h), glow(colours.at(0.55, dial.place), light, dark));
    ellipse(&mut lamp, foot, vec2(0.36 * w, 0.60 * h), glow(own, 0.6 * light, dark));
    painter.add(lamp);

    let pivot = foot + vec2(0.0, 0.20 * h);
    let radius = h * if named { 0.88 } else { 0.98 };
    let reach = (0.365 * w / radius).min(0.75).asin();
    let way = |share: f32| Vec2::angled(-TAU / 4.0 + (2.0 * share - 1.0) * reach);
    let arc = |from: f32, to: f32, radius: f32| -> Vec<Pos2> {
        let n = ((to - from) * 40.0).ceil().max(2.0) as usize;
        (0..=n).map(|i| pivot + way(from + (to - from) * i as f32 / n as f32) * radius).collect()
    };
    let mut scale = Mesh::default();
    let font = FontId::proportional((0.085 * h).clamp(7.0, 10.0));
    let tick = |mesh: &mut Mesh, share: f32, long: f32, colour: Color32| {
        let ends = [pivot + way(share) * radius, pivot + way(share) * (radius + long * h)];
        ribbon(mesh, &ends, |_| 0.45, |_, _| colour, false);
    };
    let bright = ink.lerp_to_gamma(palette::text(), 0.4);
    if dial.lamp.is_some() {
        ribbon(&mut scale, &arc(0.0, ZERO, radius), |_| 0.45, |_, _| bright, false);
        ribbon(&mut scale, &arc(ZERO, 1.0, radius + 0.012 * h), |_| 0.016 * h, |_, _| own, false);
        for (vu, name) in MARKS {
            let share = ZERO * 10f32.powf(vu / 20.0);
            let colour = if vu >= 0.0 { own } else { bright };
            tick(&mut scale, share, if name.is_empty() { 0.035 } else { 0.06 }, colour);
            if named && !name.is_empty() {
                painter.text(pivot + way(share) * (radius + 0.12 * h), Align2::CENTER_CENTER, name, font.clone(), colour);
            }
        }
    } else {
        ribbon(&mut scale, &arc(0.0, 1.0, radius), |_| 0.45, |_, _| bright, false);
        for k in 0..=10 {
            tick(&mut scale, k as f32 / 10.0, if k % 5 == 0 { 0.06 } else { 0.035 }, bright);
        }
        if named {
            // The balance's ends are the channels, the correlation's -1, +1.
            let ends = if dial.name == tr!("Balance", "Баланс") { ["L", "0", "R"] } else { ["−1", "0", "+1"] };
            for (k, name) in ends.into_iter().enumerate() {
                painter.text(pivot + way(k as f32 / 2.0) * (radius + 0.12 * h), Align2::CENTER_CENTER, name, font.clone(), bright);
            }
        }
    }
    painter.add(scale);
    if named {
        let font = FontId::proportional((0.10 * h).clamp(8.0, 11.0));
        painter.text(rect.min + vec2(0.07, 0.10) * h, Align2::LEFT_CENTER, dial.name, font, bright);
    }
    if let Some(over) = dial.lamp {
        let at = rect.right_top() + vec2(-0.10 * h, 0.10 * h);
        let size = 0.026 * h;
        painter.circle_filled(at, size, ink.gamma_multiply(0.35));
        if over > 0.0 {
            let mut lamp = Mesh::default();
            ellipse(&mut lamp, at, Vec2::splat(5.0 * size), glow(own, 0.7 * over, dark));
            painter.add(lamp);
            painter.circle_filled(at, size, own.lerp_to_gamma(colours.peak(dial.place), 0.6).gamma_multiply(over));
        }
    }

    // The needle and its shadow on the face.
    let tip = pivot + way(dial.needle) * (radius + 0.045 * h);
    let foot = pivot + way(dial.needle) * 0.2 * h;
    let mut needle = Mesh::default();
    let shadow = Color32::BLACK.gamma_multiply(if dark { 0.45 } else { 0.15 });
    let off = vec2(0.018, 0.022) * h;
    ribbon(&mut needle, &[foot + off, tip + off], |_| 1.4, |_, _| shadow, true);
    let body = if dark { colours.peak(dial.place) } else { palette::text() };
    if dark {
        ribbon(&mut needle, &[foot, tip], |_| 0.035 * h, |_, _| glow(own, 0.35, true), true);
    }
    ribbon(&mut needle, &[foot, tip], |i| if i == 0 { 0.011 * h } else { 0.005 * h }, |_, _| body, false);
    painter.add(needle);
    // The cap over the pivot, the frame.
    painter.circle_filled(pivot, 0.30 * h, palette::list_bg().lerp_to_gamma(ink, if dark { 0.10 } else { 0.25 }));
    painter.circle_stroke(pivot, 0.30 * h, Stroke::new(1.0, own.gamma_multiply(0.35)));
    painter.rect_stroke(rect, corner, Stroke::new(1.0, ink.lerp_to_gamma(own, 0.3).gamma_multiply(0.45)), StrokeKind::Inside);
}

impl Scene for Goniometer {
    fn stereo(&self) -> bool {
        true
    }

    fn hear(&mut self, sound: &Sound, size: Vec2) {
        self.beat.hear(sound);
        let fresh = sound.fresh().and_then(|(mid, _)| {
            sound.last(mid.len()).and_then(|(mid, side)| side.map(|side| (mid, side)))
        });
        self.feed(fresh, sound.clock.moved(), sound.clock.dt_heard, size);
    }

    fn paint(&mut self, painter: &Painter, rect: Rect) {
        Goniometer::paint(self, painter, rect)
    }

    fn active(&self) -> bool {
        Goniometer::active(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(n: usize, left: f32, right: f32) -> (Vec<f32>, Vec<f32>) {
        (0..n)
            .map(|i| {
                let s = (i as f32 * 0.05).sin() * 0.5;
                let (l, r) = (s * left, s * right);
                ((l + r) / 2.0, (l - r) / 2.0)
            })
            .unzip()
    }

    /// How the lit pixels lie: the mean of their offsets across times
    /// down from the middle (positive: along the upper left diagonal),
    /// and the furthest across.
    fn lit_across(g: &Goniometer) -> (f32, f32) {
        let n = g.side;
        let mid = n as f32 / 2.0;
        let (mut sum, mut weight, mut far) = (0.0, 0.0, 0.0f32);
        for (i, p) in g.pixels.iter().enumerate() {
            if *p > 0.0 {
                let x = (i % n) as f32 + 0.5 - mid;
                let y = (i / n) as f32 + 0.5 - mid;
                sum += x * y * p;
                weight += p;
                far = far.max(x.abs());
            }
        }
        (sum / weight.max(1e-9), far)
    }

    #[test]
    fn mono_stands_up_and_the_left_leans_left() {
        let size = vec2(400.0, 100.0);
        let mut g = Goniometer::new();
        let (m, s) = tone(900, 1.0, 1.0);
        for _ in 0..50 {
            g.feed(Some((&m, &s)), true, 0.02, size);
        }
        let (_, far) = lit_across(&g);
        assert!(far <= 1.5, "mono spreads {far}");
        assert!(g.correlation > 0.9, "{}", g.correlation);
        assert!(g.balance.abs() < 0.05);

        let mut g = Goniometer::new();
        let (m, s) = tone(900, 1.0, 0.0);
        for _ in 0..50 {
            g.feed(Some((&m, &s)), true, 0.02, size);
        }
        // The left alone: on the left diagonal, the balance to the left.
        let (lean, far) = lit_across(&g);
        assert!(far > 10.0, "{far}");
        assert!(lean > 25.0, "{lean}");
        assert!(g.balance < -0.5, "{}", g.balance);
        assert!(g.correlation.abs() < 0.1, "{}", g.correlation);

        let mut g = Goniometer::new();
        let (m, s) = tone(900, 1.0, -1.0);
        for _ in 0..50 {
            g.feed(Some((&m, &s)), true, 0.02, size);
        }
        assert!(g.correlation < -0.9, "{}", g.correlation);
    }

    #[test]
    fn it_stands_paused_and_fades_stopped() {
        let size = vec2(400.0, 100.0);
        let mut g = Goniometer::new();
        let (m, s) = tone(900, 1.0, 0.5);
        g.feed(Some((&m, &s)), true, 0.02, size);
        assert!(g.active());
        let before = g.pixels.clone();
        g.feed(Some((&m, &s)), false, 0.02, size);
        assert_eq!(g.pixels, before);
        for _ in 0..100 {
            g.feed(None, true, 0.02, size);
        }
        assert!(!g.active());
    }

    #[test]
    fn digital_silence_leaves_no_dot_and_releases_the_meters() {
        let mut g = Goniometer::new();
        let size = vec2(400.0, 100.0);
        let (m, s) = tone(960, 1.0, 0.0);
        for _ in 0..50 {
            g.feed(Some((&m, &s)), true, 0.02, size);
        }
        assert!(g.balance < -0.9);
        let silence = vec![0.0; 960];
        for _ in 0..150 {
            g.feed(Some((&silence, &silence)), true, 0.02, size);
        }
        assert!(!g.active());
        assert!(g.pixels.iter().all(|p| *p == 0.0));
    }

    #[test]
    fn exposure_and_decay_follow_time_instead_of_frame_count() {
        let size = vec2(400.0, 100.0);
        let run = |frames: usize| {
            let mut g = Goniometer::new();
            // A fixed point isolates exposure from the trace's geometry.
            let m = [0.25; 960];
            let s = [0.125; 960];
            for _ in 0..frames {
                g.feed(Some((&m, &s)), true, 1.0 / frames as f32, size);
            }
            let light = g.pixels.iter().sum::<f32>();
            (g, light)
        };
        let (mut slow, a) = run(25);
        let (mut fast, b) = run(100);
        assert!((a - b).abs() / a.max(b) < 0.02, "{a} / {b}");
        assert!((slow.balance - fast.balance).abs() < 1e-4);
        for _ in 0..5 {
            slow.feed(None, true, 0.04, size);
        }
        for _ in 0..20 {
            fast.feed(None, true, 0.01, size);
        }
        let light = |g: &Goniometer| g.pixels.iter().sum::<f32>();
        assert!((light(&slow) - light(&fast)).abs() / light(&slow).max(0.001) < 0.02);
    }

    #[test]
    fn the_needles_swing_as_a_vu_meter_s_against_the_music_s_own_loudness() {
        // To a level: in some 0.3 s, just past it, then there.
        let mut needle = Needle::default();
        let mut most = 0.0f32;
        for frame in 0..100 {
            needle.follow(0.7, 0.01);
            most = most.max(needle.at);
            if frame == 14 {
                assert!(needle.at > 0.35 && needle.at < 0.69, "{}", needle.at);
            }
            if frame == 34 {
                assert!((needle.at - 0.7).abs() < 0.02, "{}", needle.at);
            }
        }
        assert!(most > 0.7 && most < 0.72 && (needle.at - 0.7).abs() < 1e-3, "{most}");
        // Quiet music stands about 0 VU as loud music does; a channel
        // silent rests.
        let size = vec2(400.0, 100.0);
        for loud in [0.2, 0.9] {
            let mut g = Goniometer::new();
            let (m, s) = tone(960, loud, 0.0);
            for _ in 0..100 {
                g.feed(Some((&m, &s)), true, 0.02, size);
            }
            // All the power in one channel: √2 of the mean.
            assert!((g.needles[0].at - 1.0).abs() < 0.03, "{}", g.needles[0].at);
            assert!(g.needles[1].at < 0.01);
            for _ in 0..100 {
                g.feed(None, true, 0.02, size);
            }
            assert!(!g.active());
        }
    }
}
