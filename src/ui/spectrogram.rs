//! The spectrogram: the spectrum's bands as a column of colours every
//! `COLUMN_S`, rolling left out of the live spectrum, a flame on the right.
//! What stands out of the bands about it is bright (`heat`), so the notes
//! are threads of light in the dark, and the start of a sound has a bright
//! edge; the loud glow (dark themes), most of all fresh out of the seam
//! and on a beat, whose columns are written brighter. Each column is taken
//! at its own place in the tap, so a short sound between two frames
//! survives; the history rolls with the frames heard, moved left by the
//! share of the next column due, so it rolls smoothly.

use std::collections::VecDeque;

use egui::{Color32, ColorImage, Mesh, Painter, Pos2, Rect, Shape, TextureHandle, TextureOptions, Vec2, pos2, vec2};

use super::draw::{columns, glow, quad, ribbon, smoothed};
use super::scene::{Roll, Scene, Sound};
use super::spectrum::{self, Analyzer};
use crate::palette;
use crate::settings::Visual;

/// The time of a column of the spectrogram, and its width in points.
const COLUMN_S: f32 = 0.02;
const GRAM_PITCH: f32 = 2.0;
/// The heats the colours are worked out for (`gram_colours`), and the
/// heat by which the ground has turned into the floor's colour.
const SHADES: usize = 128;
const GRAM_FLOOR: f32 = 0.12;
/// The live spectrum on the right (the bands now, from the history's
/// edge, which it flows out of): its share of the width (within
/// `GRAM_EMITTER`), the levels raised to `GRAM_CONTRAST`, falling the
/// whole way in `GRAM_FALL_S`, their peaks held `GRAM_HOLD_S` and falling
/// in `GRAM_PEAK_FALL_S`.
const GRAM_EMITTER_SHARE: f32 = 0.09;
const GRAM_EMITTER: [f32; 2] = [20.0, 64.0];
const GRAM_CONTRAST: f32 = 1.62;
const GRAM_FALL_S: f32 = 0.5;
const GRAM_HOLD_S: f32 = 0.4;
const GRAM_PEAK_FALL_S: f32 = 0.9;
/// A beat (`Analysis::kick_at`) brightens the columns written while its
/// kick lasts by this share, and lights the live spectrum.
const GRAM_KICK: f32 = 0.25;
/// The history fades into the ground on the left: how much of it is gone
/// at these shares of its width.
const GRAM_FADE: [(f32, f32); 4] = [(0.0, 1.0), (0.1, 0.55), (0.24, 0.15), (0.4, 0.0)];
/// The glow is worked out for squares of this many of the picture's
/// pixels; what is fresh glows more, over this share of the width.
const GLOW_CELL: usize = 4;
const GLOW_FRESH: f32 = 0.22;

/// A band's colours by its heat.
type Shades = [Color32; SHADES];

pub struct Spectrogram {
    /// The levels of a column's bands at its own place in the tap.
    analyzer: Analyzer,
    /// The columns, oldest first: the bands' levels, the lowest band
    /// first; and as bright as they are shown (`heat`).
    pub history: VecDeque<Vec<f32>>,
    heats: VecDeque<Vec<f32>>,
    roll: Roll,
    /// The history's picture and its glow.
    texture: Option<TextureHandle>,
    glow: Option<TextureHandle>,
    /// What the textures show: changed columns, colours or width make
    /// them anew.
    drawn: Option<(u64, palette::VisualPalette, Color32, usize)>,
    /// The colours worked out (`gram_colours`), and what for.
    colours: Vec<Shades>,
    coloured: Option<(palette::VisualPalette, Color32, usize)>,
    count: u64,
    /// The live spectrum and the live peaks (level, time left held).
    pub live: Vec<f32>,
    peaks: Vec<(f32, f32)>,
    /// The beat's kick and whether anything is heard, at the last frame.
    kick: f32,
    heard: bool,
}

impl Default for Spectrogram {
    fn default() -> Self {
        Spectrogram {
            analyzer: Analyzer::new(),
            history: VecDeque::new(),
            heats: VecDeque::new(),
            roll: Roll::default(),
            texture: None,
            glow: None,
            drawn: None,
            colours: Vec::new(),
            coloured: None,
            count: 0,
            live: Vec::new(),
            peaks: Vec::new(),
            kick: 0.0,
            heard: false,
        }
    }
}

/// How bright a column's `levels` are shown (0 to 1): the loud, more what
/// is louder than the bands about it (a note in a wall of guitars) and
/// what is louder than in the column `before`, a moment ago.
fn heat(levels: &[f32], before: Option<&Vec<f32>>) -> Vec<f32> {
    let n = levels.len();
    let reach = (n / 12).max(2);
    let soft = |l: &[f32], i: usize| {
        (l[i.saturating_sub(1)] + 2.0 * l[i] + l[(i + 1).min(n - 1)]) / 4.0
    };
    let mut sums = vec![0.0; n + 1];
    for (i, l) in levels.iter().enumerate() {
        sums[i + 1] = sums[i] + l;
    }
    (0..n)
        .map(|i| {
            let (from, to) = (i.saturating_sub(reach), (i + reach + 1).min(n));
            let about = (sums[to] - sums[from]) / (to - from) as f32;
            let l = soft(levels, i);
            let rose = before.map_or(0.0, |b| (l - soft(b, i) - 0.04).max(0.0));
            let h = 0.42 * l.powi(4) + 2.9 * l * (l - about) + 1.1 * l * rose;
            // Down to the dark in a curve, and never quite to the top.
            let h = 0.5 * (h + (h * h + 0.01 * l * l).sqrt());
            1.0 - (-2.1 * h).exp()
        })
        .collect()
}

/// The colours of each band's heats, `SHADES` of them from the ground up:
/// through the floor's to the top's and the peaks' at the band's place
/// (a rainbow from the bass up), or along the level's when the colours
/// tell it.
fn gram_colours(visual: palette::VisualPalette, ground: Color32, rows: usize) -> Vec<Shades> {
    (0..rows)
        .map(|band| {
            let place = band as f32 / (rows - 1).max(1) as f32;
            std::array::from_fn(|i| {
                let heat = i as f32 / (SHADES - 1) as f32;
                let up = (heat - GRAM_FLOOR) / (1.0 - GRAM_FLOOR);
                // On a light ground the floor's dark colour is the loudest
                // of all: there the quiet is a tint.
                if !visual.is_dark() {
                    let c = visual.at((0.25 + 0.75 * heat).min(1.0), place);
                    return ground.lerp_to_gamma(c, (1.7 * heat * heat.sqrt()).min(1.0));
                }
                if up < 0.0 {
                    let floor = visual.at(0.0, place);
                    ground.lerp_to_gamma(floor, heat / GRAM_FLOOR)
                } else if visual.by_level() {
                    visual.at(up, place)
                } else if up < 0.7 {
                    visual.at(up / 0.7, place)
                } else {
                    visual.at(1.0, place).lerp_to_gamma(visual.peak(place), (up - 0.7) / 0.3)
                }
            })
        })
        .collect()
}

fn shade(shades: &Shades, heat: f32) -> Color32 {
    shades[(heat.clamp(0.0, 1.0) * (SHADES - 1) as f32).round() as usize]
}

impl Spectrogram {
    /// The spectrogram: the history rolling left out of the live spectrum
    /// on the right, moving smoothly between columns, fading out on the
    /// left, its glow over it.
    pub fn paint(&mut self, painter: &Painter, rect: Rect) {
        let Some(rows) = self.history.front().map(Vec::len).or_else(|| {
            let n = self.live.len();
            (n > 0).then_some(n)
        }) else {
            return;
        };
        let painter = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
        let emitter = gram_emitter(rect.width());
        let edge = rect.right() - emitter;
        let cap = columns(rect.width() - emitter, GRAM_PITCH);
        let visual = palette::visual_for(Visual::Spectrogram);
        let dark = visual.is_dark();
        let ground = palette::list_bg();
        let coloured = Some((visual, ground, rows));
        if self.coloured != coloured {
            self.colours = gram_colours(visual, ground, rows);
            self.coloured = coloured;
        }
        // Lent out while the rest is drawn.
        let colours = std::mem::take(&mut self.colours);
        if !self.heats.is_empty() {
            // Also the width: resized while paused, it is drawn anew.
            let drawn = (self.count, visual, ground, cap);
            if self.drawn != Some(drawn) || self.texture.is_none() {
                self.draw(&painter, &colours, ground, cap, dark);
                self.drawn = Some(drawn);
            }
            // Moved left by the share of the next column due, so it rolls
            // smoothly rather than a column at a time.
            let part = self.roll.part(self.heard);
            let right = edge - part.clamp(0.0, 1.0) * GRAM_PITCH;
            let left = right - cap as f32 * GRAM_PITCH;
            let history = painter.with_clip_rect(
                painter
                    .clip_rect()
                    .intersect(Rect::from_min_max(rect.min, pos2(edge, rect.bottom()))),
            );
            // The picture from `from` of its width on, its light changing
            // from `a` to `b`.
            let picture = |t: &TextureHandle, from: f32, a: Color32, b: Color32| {
                let mut mesh = Mesh::with_texture(t.id());
                for (u, v, tint) in [(from, 0.0, a), (1.0, 0.0, b), (1.0, 1.0, b), (from, 1.0, a)] {
                    mesh.vertices.push(egui::epaint::Vertex {
                        pos: pos2(left + (right - left) * u, rect.top() + rect.height() * v),
                        uv: pos2(u, v),
                        color: tint,
                    });
                }
                mesh.add_triangle(0, 1, 2);
                mesh.add_triangle(0, 2, 3);
                history.add(Shape::mesh(mesh));
            };
            if let Some(t) = &self.texture {
                picture(t, 0.0, Color32::WHITE, Color32::WHITE);
            }
            if let Some(t) = self.glow.as_ref().filter(|_| dark) {
                picture(t, 0.0, Color32::from_gray(150), Color32::from_gray(150));
                let fresh = Color32::WHITE.gamma_multiply(0.55 + 0.45 * self.kick);
                picture(t, 1.0 - GLOW_FRESH, Color32::TRANSPARENT, fresh);
            }
            // The oldest fade into the ground on the left.
            let mut mesh = Mesh::default();
            for w in GRAM_FADE.windows(2) {
                let x = |share: f32| rect.left() + (edge - rect.left()) * share;
                let [(from, a), (to, b)] = [w[0], w[1]];
                let (a, b) = (ground.gamma_multiply(a), ground.gamma_multiply(b));
                let (x0, x1) = (x(from), x(to));
                quad(
                    &mut mesh,
                    [
                        pos2(x0, rect.top()),
                        pos2(x1, rect.top()),
                        pos2(x1, rect.bottom()),
                        pos2(x0, rect.bottom()),
                    ],
                    [a, b, b, a],
                );
            }
            painter.add(Shape::mesh(mesh));
        }
        self.paint_live(&painter, rect, edge, emitter, &colours, dark);
        self.colours = colours;
    }

    /// Draws the history's picture and its glow into their textures,
    /// right-aligned: the newest column at the right edge, the top row the
    /// highest band.
    fn draw(
        &mut self,
        painter: &Painter,
        colours: &[Shades],
        ground: Color32,
        cap: usize,
        dark: bool,
    ) {
        let rows = colours.len();
        let mut image = ColorImage::filled([cap, rows], ground);
        let (wide, high) = (cap.div_ceil(GLOW_CELL), rows.div_ceil(GLOW_CELL));
        let mut light = vec![[0.0f32; 3]; wide * high];
        let skip = cap.saturating_sub(self.heats.len());
        for (i, column) in self.heats.iter().enumerate().take(cap) {
            let x = skip + i;
            for (band, &heat) in column.iter().enumerate().take(rows) {
                let y = rows - 1 - band;
                let c = shade(&colours[band], heat);
                image.pixels[y * cap + x] = c;
                if dark && heat > 0.3 {
                    let strength = (heat - 0.3) / (GLOW_CELL * GLOW_CELL) as f32;
                    let cell = &mut light[(y / GLOW_CELL) * wide + x / GLOW_CELL];
                    for (l, c) in cell.iter_mut().zip([c.r(), c.g(), c.b()]) {
                        *l += f32::from(c) * strength;
                    }
                }
            }
        }
        show(&mut self.texture, painter, "spectrogram", image);
        if dark {
            for _ in 0..2 {
                blur(&mut light, wide, high);
            }
            let pixels = light
                .iter()
                .map(|l| {
                    let [r, g, b] = l.map(|l| (l * 1.5).min(255.0) as u8);
                    // No coverage: added to what is under it.
                    Color32::from_rgba_premultiplied(r, g, b, 0)
                })
                .collect();
            show(&mut self.glow, painter, "spectrogram glow", ColorImage::new([wide, high], pixels));
        }
    }

    /// The live spectrum: a flame from the seam to the right, a bright
    /// line along its tips and a faint one along the peaks held; and the
    /// seam the history flows out of, alight where the sound is.
    fn paint_live(
        &self,
        painter: &Painter,
        rect: Rect,
        edge: f32,
        emitter: f32,
        colours: &[Shades],
        dark: bool,
    ) {
        let rows = colours.len();
        let kick = self.kick;
        let length = emitter - 4.0;
        let live: Vec<f32> = smoothed(&self.live).iter().map(|l| l.powf(GRAM_CONTRAST)).collect();
        let held: Vec<f32> = self.peaks.iter().map(|p| p.0).collect();
        let held: Vec<f32> = smoothed(&smoothed(&held)).iter().map(|l| l.powf(GRAM_CONTRAST)).collect();
        // Every other band, from the bottom edge to the top one.
        let bands: Vec<usize> = (0..rows).step_by(2).collect();
        let step = rect.height() / (bands.len() - 1).max(1) as f32;
        let along = |out: &dyn Fn(usize) -> f32| -> Vec<Pos2> {
            let y = |i: usize| rect.bottom() - i as f32 * step;
            bands.iter().enumerate().map(|(i, &b)| pos2(edge + out(b), y(i))).collect()
        };
        let (tip, held_tip) = (along(&|b| live[b] * length), along(&|b| held[b] * length));
        let colour = |b: usize, more: f32| shade(&colours[b], live[b] * 0.75 + more);
        let mut mesh = Mesh::default();
        for (i, w) in bands.windows(2).enumerate() {
            let (a, b) = (w[0], w[1]);
            let (pa, pb) = (tip[i], tip[i + 1]);
            let (ca, cb) = (colour(a, 0.25 + 0.2 * kick), colour(b, 0.25 + 0.2 * kick));
            let on = |b: usize| (live[b] * 8.0).min(1.0);
            quad(
                &mut mesh,
                [pos2(edge, pa.y), pa, pb, pos2(edge, pb.y)],
                [
                    colour(a, 0.05).gamma_multiply(0.45 * on(a)),
                    ca.gamma_multiply(on(a)),
                    cb.gamma_multiply(on(b)),
                    colour(b, 0.05).gamma_multiply(0.45 * on(b)),
                ],
            );
            if dark {
                // Its light on the dark beyond the tips.
                let reach = vec2(9.0 + 8.0 * kick, 0.0);
                let light = 0.4 + 0.3 * kick;
                quad(
                    &mut mesh,
                    [pa, pa + reach, pb + reach, pb],
                    [
                        glow(ca, light * live[a], true),
                        Color32::TRANSPARENT,
                        Color32::TRANSPARENT,
                        glow(cb, light * live[b], true),
                    ],
                );
            }
        }
        ribbon(
            &mut mesh,
            &held_tip,
            |_| 0.3,
            |i, _| shade(&colours[bands[i]], 0.7).gamma_multiply(0.5 * (held[bands[i]] * 8.0).min(1.0)),
            false,
        );
        ribbon(
            &mut mesh,
            &tip,
            |i| 0.35 + 0.4 * live[bands[i]],
            |i, _| {
                let b = bands[i];
                colour(b, 0.45 + 0.3 * kick).gamma_multiply((live[b] * 8.0).min(1.0))
            },
            false,
        );
        // The seam: a dim thread, alight where the sound is.
        let seam = along(&|_| 0.0);
        ribbon(
            &mut mesh,
            &seam,
            |i| 2.0 + 4.0 * live[bands[i]] * (1.0 + kick),
            |i, _| {
                let b = bands[i];
                glow(colour(b, 0.3), 0.1 + 0.45 * live[b] + 0.2 * kick, dark)
            },
            true,
        );
        ribbon(
            &mut mesh,
            &seam,
            |_| 0.4,
            |i, _| colour(bands[i], 0.4 + 0.3 * kick).gamma_multiply(0.55 + 0.45 * live[bands[i]]),
            false,
        );
        painter.add(Shape::mesh(mesh));
    }
}

/// Puts `image` into `texture`, made the first time.
fn show(texture: &mut Option<TextureHandle>, painter: &Painter, name: &str, image: ColorImage) {
    match texture {
        Some(t) => t.set(image, TextureOptions::LINEAR),
        None => *texture = Some(painter.ctx().load_texture(name, image, TextureOptions::LINEAR)),
    }
}

/// Each cell of a picture `wide` by `high` averaged with those about it.
fn blur(cells: &mut Vec<[f32; 3]>, wide: usize, high: usize) {
    const KERNEL: [f32; 5] = [1.0, 3.0, 4.0, 3.0, 1.0];
    let pass = |from: &[[f32; 3]], across: bool| -> Vec<[f32; 3]> {
        let mut to = vec![[0.0; 3]; from.len()];
        for y in 0..high {
            for x in 0..wide {
                let sum = &mut to[y * wide + x];
                for (k, w) in KERNEL.iter().enumerate() {
                    let near = |i: usize, n: usize| (i + k).saturating_sub(2).min(n - 1);
                    let i = if across { y * wide + near(x, wide) } else { near(y, high) * wide + x };
                    for (s, c) in sum.iter_mut().zip(from[i]) {
                        *s += c * w / 12.0;
                    }
                }
            }
        }
        to
    };
    *cells = pass(&pass(cells, true), false);
}

impl Scene for Spectrogram {
    fn hear(&mut self, sound: &Sound, size: Vec2) {
        let clock = sound.clock;
        let (new, rate, dt, dt_heard) = (clock.new, clock.rate, clock.dt, clock.dt_heard);
        let heard = sound.heard;
        self.kick = sound.pulse().kick;
        self.heard = clock.heard();
        let cap = columns(size.x - gram_emitter(size.x), GRAM_PITCH);
        let rows = (size.y.round() as usize).clamp(16, 256);
        if self.history.front().is_some_and(|c| c.len() != rows) {
            self.history.clear();
            self.heats.clear();
        }
        // Nothing new heard (paused, or a frame between two steps
        // of the device's clock): all stands. The frame's time is
        // kept by the analysis and taken by the next one that hears
        // something (`dt_heard`), so the live spectrum falls and
        // its peaks hold as long at any frame rate.
        if heard.is_some() && new == 0 && self.live.len() == rows {
            return;
        }
        // The live spectrum falls, then takes the column heard.
        self.live.resize(rows, 0.0);
        self.peaks.resize(rows, (0.0, 0.0));
        for l in &mut self.live {
            *l = (*l - dt_heard / GRAM_FALL_S).max(0.0);
        }
        let shown = self.history.iter().any(|c| c.iter().any(|&l| l > 0.0));
        match self.roll.due(rate, new, COLUMN_S, dt, shown) {
            Some(due) => {
                // Work backwards from the tap's end to each
                // column boundary and feed them in time order.
                // Repeating the latest spectrum missed short
                // attacks between two display updates.
                for back in (0..due.min(cap)).rev() {
                    let (mut column, kick) = match heard {
                        Some((s, h)) => {
                            let ago = (back as f32 + self.roll.owed) * COLUMN_S * h.rate as f32;
                            let end = s.len().saturating_sub(ago.round() as usize).max(spectrum::N);
                            let at = h.end - (s.len() - end) as u64;
                            (
                                self.analyzer.levels(&s[end - spectrum::N..end], h.rate, rows),
                                sound.analysis.kick_at(at),
                            )
                        }
                        None => (vec![0.0; rows], 0.0),
                    };
                    for (l, &c) in self.live.iter_mut().zip(&column) {
                        *l = l.max(c);
                    }
                    // Written brighter while a kick lasts.
                    let boost = 1.0 + GRAM_KICK * kick;
                    for l in &mut column {
                        *l = (*l * boost).min(1.0);
                    }
                    // Against the column 40 ms ago.
                    let before = self.history.len().checked_sub(2);
                    self.heats.push_back(heat(&column, before.map(|i| &self.history[i])));
                    self.history.push_back(column);
                    self.count += 1;
                }
                while self.history.len() > cap {
                    self.history.pop_front();
                    self.heats.pop_front();
                }
            }
            None => {
                self.history.clear();
                self.heats.clear();
            }
        }
        for (p, &l) in self.peaks.iter_mut().zip(&self.live) {
            if l >= p.0 {
                *p = (l, GRAM_HOLD_S);
            } else if p.1 > 0.0 {
                p.1 -= dt_heard;
            } else {
                p.0 = (p.0 - dt_heard / GRAM_PEAK_FALL_S).max(0.0);
            }
        }
    }

    fn paint(&mut self, painter: &Painter, rect: Rect) {
        Spectrogram::paint(self, painter, rect)
    }

    fn active(&self) -> bool {
        !self.history.is_empty() || self.live.iter().any(|&l| l > 0.0)
    }
}

/// The width of the spectrogram's live spectrum in a display `width`
/// points wide.
fn gram_emitter(width: f32) -> f32 {
    (width * GRAM_EMITTER_SHARE).clamp(GRAM_EMITTER[0], GRAM_EMITTER[1])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_note_stands_out_of_a_wall_and_its_start_is_bright() {
        let mut wall = vec![0.6; 100];
        wall[40] = 0.85;
        let h = heat(&wall, Some(&wall));
        assert!(h[40] > 1.8 * h[70], "{} {}", h[40], h[70]);
        // Just started, it is brighter; silence is dark.
        let started = heat(&wall, Some(&vec![0.0; 100]));
        assert!(started[70] > 1.3 * h[70], "{} {}", started[70], h[70]);
        assert!(started.iter().all(|h| (0.0..1.0).contains(h)));
        assert!(heat(&[0.0; 40], None).iter().all(|&h| h == 0.0));
    }

    #[test]
    fn the_colours_go_from_the_ground_to_the_brightest() {
        let ground = palette::list_bg();
        let visual = palette::visual_for(Visual::Spectrogram);
        let colours = gram_colours(visual, ground, 8);
        assert_eq!(colours.len(), 8);
        assert_eq!(shade(&colours[3], 0.0), ground);
        assert_eq!(shade(&colours[3], 1.0), visual.at(1.0, 3.0 / 7.0));
    }

    #[test]
    fn the_glow_spreads_and_keeps_its_light() {
        let mut cells = vec![[0.0; 3]; 15 * 9];
        cells[4 * 15 + 7] = [100.0, 50.0, 0.0];
        blur(&mut cells, 15, 9);
        let sum: f32 = cells.iter().map(|c| c[0]).sum();
        assert!((sum - 100.0).abs() < 0.1, "{sum}");
        assert!(cells[4 * 15 + 7][0] < 30.0 && cells[3 * 15 + 6][0] > 1.0);
    }
}
