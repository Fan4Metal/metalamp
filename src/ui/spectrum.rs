//! The spectrum analyzer on the right of the player bar:
//! bars over log-spaced bands with peaks that hold and fall. The samples
//! heard now (`audio::vis::Tap`) go through a Hann window and a radix-2
//! FFT of `N` points; a band's level is the loudest bin in it, in
//! decibels of full scale, tilted up towards the high end (music is
//! pink: without the tilt the right half would lie flat), over
//! `RANGE_DB`.

use crate::audio::dsp::fft::fft;
use std::f32::consts::PI;
use std::time::Instant;

use egui::epaint::PathStroke;
use egui::{Color32, Mesh, Painter, Pos2, Rect, Shape, pos2};

use crate::palette;
use crate::ui::beat::{glow, ribbon};

/// The window: 2048 frames, 46 ms at 44.1 kHz; bins of 21.5 Hz.
pub const N: usize = 2048;
/// The band edges, in hertz.
const F_LO: f32 = 40.0;
const F_HI: f32 = 16000.0;
/// The floor of the bars in decibels of full scale, and the level of a
/// full bar (music is mastered a few dB under full scale).
const RANGE_DB: f32 = 60.0;
const TOP_DB: f32 = -6.0;
/// Decibels added per octave above `TILT_REF_HZ` (taken away below).
const TILT_DB_PER_OCTAVE: f32 = 3.0;
const TILT_REF_HZ: f32 = 500.0;
/// A bar falls the whole height in this many seconds.
const FALL_S: f32 = 0.45;
/// A peak stays this long, then falls with a growing speed.
const PEAK_HOLD_S: f32 = 0.5;
const PEAK_GRAVITY: f32 = 6.0;
/// Points per bar, and the gap within them.
pub const BAR_PITCH: f32 = 7.0;
const BAR_GAP: f32 = 2.0;
const PEAK_HEIGHT: f32 = 2.0;
/// The LED spectrum's bars and their segments: a segment and the gap
/// under it, an unlit one's share of its colour.
pub const LED_PITCH: f32 = 9.0;
const LED_SEGMENT: f32 = 3.0;
const LED_GAP: f32 = 1.0;
const LED_UNLIT: f32 = 0.09;
/// Points per band of the curve.
pub const CURVE_PITCH: f32 = 4.0;

pub struct Analyzer {
    window: Vec<f32>,
    /// The twiddles: `(cos, sin)` of `-2π k / N`.
    twiddles: Vec<(f32, f32)>,
    re: Vec<f32>,
    im: Vec<f32>,
    /// The bars' heights, 0 to 1.
    bars: Vec<f32>,
    /// Each peak's height and how long it has been falling (negative:
    /// still holding).
    peaks: Vec<(f32, f32)>,
    last: Instant,
}

impl Default for Analyzer {
    fn default() -> Self {
        Self::new()
    }
}

impl Analyzer {
    pub fn new() -> Analyzer {
        let window = (0..N)
            .map(|i| 0.5 - 0.5 * (2.0 * PI * i as f32 / N as f32).cos())
            .collect();
        let twiddles = (0..N / 2)
            .map(|k| {
                let a = -2.0 * PI * k as f32 / N as f32;
                (a.cos(), a.sin())
            })
            .collect();
        Analyzer {
            window,
            twiddles,
            re: vec![0.0; N],
            im: vec![0.0; N],
            bars: Vec::new(),
            peaks: Vec::new(),
            last: Instant::now(),
        }
    }

    /// How many bars of `pitch` points fit in `width` points.
    pub fn bands_for(width: f32, pitch: f32) -> usize {
        ((width / pitch) as usize).clamp(8, 256)
    }

    /// Moves the bars on with the samples heard now (`N` of them at
    /// `rate`; `None`: silence) for `bands` bars.
    pub fn feed(&mut self, samples: Option<&[f32]>, rate: u32, bands: usize) {
        let now = Instant::now();
        let dt = now.duration_since(self.last).as_secs_f32().min(0.1);
        self.last = now;
        let levels = match samples {
            Some(s) if s.len() == N && rate > 0 => self.levels(s, rate, bands),
            _ => vec![0.0; bands],
        };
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
        let levels = if let Some(side) = side.filter(|s| s.len() == N) {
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
        };
        self.update_bars(levels, dt);
    }

    fn update_bars(&mut self, levels: Vec<f32>, dt: f32) {
        let bands = levels.len();
        if self.bars.len() != bands {
            self.bars = vec![0.0; bands];
            self.peaks = vec![(0.0, 0.0); bands];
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
    }

    /// Something still shows: keep repainting.
    pub fn active(&self) -> bool {
        self.bars.iter().any(|&b| b > 0.0) || self.peaks.iter().any(|&(p, _)| p > 0.0)
    }

    /// The bands' levels, 0 to 1, of `samples` at `rate`.
    pub fn levels(&mut self, samples: &[f32], rate: u32, bands: usize) -> Vec<f32> {
        for ((re, im), (s, w)) in self
            .re
            .iter_mut()
            .zip(&mut self.im)
            .zip(samples.iter().zip(&self.window))
        {
            *re = s * w;
            *im = 0.0;
        }
        fft(&mut self.re, &mut self.im, &self.twiddles);
        let bin_hz = rate as f32 / N as f32;
        let f_hi = F_HI.min(rate as f32 / 2.0 * 0.9);
        let ratio = f_hi / F_LO;
        let magnitude = |k: usize| (self.re[k] * self.re[k] + self.im[k] * self.im[k]).sqrt();
        (0..bands)
            .map(|b| {
                let lo = F_LO * ratio.powf(b as f32 / bands as f32);
                let hi = F_LO * ratio.powf((b + 1) as f32 / bands as f32);
                let (k0, k1) = (lo / bin_hz, hi / bin_hz);
                let mag = if k1 - k0 < 1.0 {
                    // Narrower than a bin: between the two bins around its
                    // centre, so neighbouring bands do not step.
                    let c = (k0 + k1) / 2.0;
                    let k = (c as usize).min(N / 2 - 2);
                    let t = c - k as f32;
                    magnitude(k) * (1.0 - t) + magnitude(k + 1) * t
                } else {
                    let first = (k0.ceil() as usize).min(N / 2 - 1);
                    let last = (k1.floor() as usize).clamp(first, N / 2 - 1);
                    (first..=last).map(magnitude).fold(0.0, f32::max)
                };
                // A Hann window halves a sine's peak; the FFT gives N/2 of
                // it: a full-scale sine is 0 dB.
                let amplitude = mag * 4.0 / N as f32;
                let db = 20.0 * amplitude.max(1e-9).log10();
                let tilt = TILT_DB_PER_OCTAVE * ((lo * hi).sqrt() / TILT_REF_HZ).log2();
                ((db + tilt - TOP_DB + RANGE_DB) / RANGE_DB).clamp(0.0, 1.0)
            })
            .collect()
    }

    /// Paints the bars in `rect`.
    pub fn paint(&self, painter: &Painter, rect: Rect) {
        let bands = self.bars.len();
        if bands == 0 || rect.height() <= PEAK_HEIGHT {
            return;
        }
        let pitch = rect.width() / bands as f32;
        let bar_w = (pitch - BAR_GAP).max(1.0);
        let top_room = rect.height() - PEAK_HEIGHT;
        let colours = palette::visual_for(crate::settings::Visual::Spectrum);
        let mut mesh = Mesh::default();
        for (b, (&h, &(peak, _))) in self.bars.iter().zip(&self.peaks).enumerate() {
            let x0 = rect.left() + pitch * b as f32 + (pitch - bar_w) / 2.0;
            let x1 = x0 + bar_w;
            // The band's place among them, for a rainbow.
            let place = b as f32 / (bands - 1).max(1) as f32;
            if h > 0.0 {
                let foot = rect.bottom();
                bar(&mut mesh, x0, x1, foot, -top_room, h, |l| colours.at(l, place));
            }
            if peak > 0.0 {
                let y = rect.bottom() - top_room * peak - PEAK_HEIGHT;
                let colour = colours.peak(place);
                let i = mesh.vertices.len() as u32;
                mesh.colored_vertex(pos2(x0, y), colour);
                mesh.colored_vertex(pos2(x1, y), colour);
                mesh.colored_vertex(pos2(x1, y + PEAK_HEIGHT), colour);
                mesh.colored_vertex(pos2(x0, y + PEAK_HEIGHT), colour);
                mesh.add_triangle(i, i + 1, i + 2);
                mesh.add_triangle(i, i + 2, i + 3);
            }
        }
        painter.add(mesh);
    }

    /// Paints the bars as columns of segments in `rect`: lit up to the
    /// bar, each in the colour of its height, the peak's segment lit in the
    /// peaks' colour, the rest faint.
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
        let mut mesh = Mesh::default();
        for (b, (&h, &(peak, _))) in self.bars.iter().zip(&self.peaks).enumerate() {
            let x0 = rect.left() + pitch * b as f32 + (pitch - bar_w) / 2.0;
            let place = b as f32 / (bands - 1).max(1) as f32;
            let lit = (h * count as f32).round() as usize;
            let peak_at =
                (peak > 0.0).then(|| ((peak * count as f32).ceil() as usize).clamp(1, count) - 1);
            for i in 0..count {
                let y1 = rect.bottom() - step * i as f32;
                let colour = if i < lit {
                    colours.at((i as f32 + 0.5) / count as f32, place)
                } else if peak_at == Some(i) {
                    colours.peak(place)
                } else {
                    colours
                        .at((i as f32 + 0.5) / count as f32, place)
                        .gamma_multiply(LED_UNLIT)
                };
                mesh.add_colored_rect(
                    Rect::from_min_max(pos2(x0, y1 - step + LED_GAP), pos2(x0 + bar_w, y1)),
                    colour,
                );
            }
        }
        painter.add(mesh);
    }

    /// Paints the bars up and down from the middle line of `rect`, each
    /// half as the plain spectrum's bar, the peaks on both sides.
    pub fn paint_mirror(&self, painter: &Painter, rect: Rect) {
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
        for b in 0..bands {
            let x0 = rect.left() + pitch * b as f32 + (pitch - bar_w) / 2.0;
            let x1 = x0 + bar_w;
            let place = b as f32 / (bands - 1).max(1) as f32;
            for (i, side) in [(b, -1.0), (b + bands, 1.0)] {
                let h = self.bars[i];
                let peak = self.peaks[i].0;
                // From the middle (half a point off it) outwards.
                let foot = cy + side * 0.5;
                if h > 0.0 {
                    bar(&mut mesh, x0, x1, foot, side * room, h, |l| colours.at(l, place));
                }
                if peak > 0.0 {
                    let y = foot + side * room * peak;
                    mesh.add_colored_rect(
                        Rect::from_two_pos(pos2(x0, y), pos2(x1, y + side * PEAK_HEIGHT)),
                        colours.peak(place),
                    );
                }
            }
        }
        painter.add(mesh);
    }

    /// Paints the bars' tops as a smooth line over a fill fading to the
    /// floor's colour, and the peaks as a faint line over it.
    pub fn paint_curve(&self, painter: &Painter, rect: Rect) {
        let bands = self.bars.len();
        if bands < 2 || rect.height() <= 2.0 {
            return;
        }
        let pitch = rect.width() / bands as f32;
        let room = rect.height() - 1.0;
        let at = |b: usize, h: f32| {
            pos2(
                rect.left() + pitch * (b as f32 + 0.5),
                rect.bottom() - room * h,
            )
        };
        let mut tops: Vec<Pos2> = self
            .bars
            .iter()
            .enumerate()
            .map(|(b, &h)| at(b, h))
            .collect();
        // Out to the edges, level with the outer bands.
        tops.insert(0, pos2(rect.left(), tops[0].y));
        tops.push(pos2(rect.right(), tops[tops.len() - 1].y));
        let line = smooth(&tops, rect.top(), rect.bottom());
        let colours = palette::visual_for(crate::settings::Visual::Curve);
        let place = move |p: Pos2| ((p.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
        let level = move |p: Pos2| ((rect.bottom() - p.y) / room).clamp(0.0, 1.0);
        let mut mesh = Mesh::default();
        for w in line.windows(2) {
            let (a, b) = (w[0], w[1]);
            let (fa, fb) = (pos2(a.x, rect.bottom()), pos2(b.x, rect.bottom()));
            quad(
                &mut mesh,
                [a, b, fb, fa],
                [
                    colours.at(level(a), place(a)).gamma_multiply(0.7),
                    colours.at(level(b), place(b)).gamma_multiply(0.7),
                    colours.at(0.0, place(b)).gamma_multiply(0.3),
                    colours.at(0.0, place(a)).gamma_multiply(0.3),
                ],
            );
        }
        // A neon tube along the tops: a wide soft glow and a narrower one
        // about it, added to the ground on a dark theme.
        let dark = colours.is_dark();
        let tube = |p: Pos2| colours.at(1.0, place(p));
        let haze = if dark { 1.0 } else { 0.45 };
        for (half, alpha) in [(7.0, 0.22), (3.0, 0.45)] {
            ribbon(
                &mut mesh,
                &line,
                |_| half,
                |_, p| glow(tube(p), alpha * haze, dark),
                true,
            );
        }
        painter.add(mesh);
        let peaks: Vec<Pos2> = self
            .peaks
            .iter()
            .enumerate()
            .filter(|(_, (p, _))| *p > 0.0)
            .map(|(b, &(p, _))| at(b, p) - egui::vec2(0.0, PEAK_HEIGHT))
            .collect();
        // The peaks a thin line in the tube's colour below them (pale tints
        // of it read as grey).
        if peaks.len() > 1 {
            painter.add(Shape::line(
                peaks,
                PathStroke::new_uv(1.0, move |_, p| colours.at(1.0, place(p)).gamma_multiply(0.7)),
            ));
        }
        // The tube's core: its colour drawn towards white on a dark ground.
        let core = move |p: Pos2| {
            let c = colours.at(1.0, place(p));
            if dark { c.lerp_to_gamma(Color32::WHITE, 0.3) } else { c }
        };
        painter.add(Shape::line(
            line,
            PathStroke::new_uv(1.8, move |_, p| core(p)),
        ));
    }
}

/// A quad of `corners` (clockwise) in `colours`.
fn quad(mesh: &mut Mesh, corners: [Pos2; 4], colours: [Color32; 4]) {
    let i = mesh.vertices.len() as u32;
    for (p, c) in corners.into_iter().zip(colours) {
        mesh.colored_vertex(p, c);
    }
    mesh.add_triangle(i, i + 1, i + 2);
    mesh.add_triangle(i, i + 2, i + 3);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fft_finds_a_sine() {
        let a = Analyzer::new();
        let bin = 100;
        let mut re: Vec<f32> = (0..N)
            .map(|i| 0.5 * (2.0 * PI * bin as f32 * i as f32 / N as f32).cos())
            .collect();
        let mut im = vec![0.0; N];
        fft(&mut re, &mut im, &a.twiddles);
        let mags: Vec<f32> = (0..N / 2)
            .map(|k| (re[k] * re[k] + im[k] * im[k]).sqrt())
            .collect();
        let (peak, &m) = mags
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .unwrap();
        assert_eq!(peak, bin);
        // A cosine of amplitude A gives A·N/2 in its bin.
        assert!((m - 0.5 * N as f32 / 2.0).abs() < 1.0, "{m}");
        assert!(mags[bin + 10] < 0.01 * m);
    }

    #[test]
    fn a_full_scale_sine_fills_its_band_and_silence_none() {
        let mut a = Analyzer::new();
        let rate = 44100;
        let f = 1000.0;
        let sine: Vec<f32> = (0..N)
            .map(|i| (2.0 * PI * f * i as f32 / rate as f32).sin())
            .collect();
        let levels = a.levels(&sine, rate, 32);
        let (loudest, &l) = levels
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .unwrap();
        // 1 kHz among 32 bands of 40 Hz to 16 kHz: band 17.
        let ratio: f32 = F_HI / F_LO;
        let expected = ((f / F_LO).ln() / ratio.ln() * 32.0) as usize;
        assert_eq!(loudest, expected);
        assert!(l > 0.95, "{l}");
        assert!(levels[0] < 0.2 && levels[31] < 0.2, "{levels:?}");
        let silence = a.levels(&vec![0.0; N], rate, 32);
        assert!(silence.iter().all(|&l| l == 0.0));
        a.feed(None, 0, 32);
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
    fn bars_fall_and_peaks_hold() {
        let mut a = Analyzer::new();
        a.feed(None, 0, 4);
        a.bars = vec![1.0; 4];
        a.peaks = vec![(1.0, -PEAK_HOLD_S); 4];
        // A frame of 0.1 s of silence: the bars fall, the peaks hold.
        a.last = Instant::now() - std::time::Duration::from_millis(100);
        a.feed(None, 0, 4);
        assert!(a.bars[0] < 0.8 && a.bars[0] > 0.7, "{}", a.bars[0]);
        assert_eq!(a.peaks[0].0, 1.0);
        assert!(a.active());
    }
}
