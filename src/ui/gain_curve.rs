//! What the enhancer does to the sound now, with the equalizer after it
//! while that is on, over the frequencies: a line in dB, up where it raises and down where it lowers, moving with the
//! music, and faintly behind it how far it moved in the last seconds. In
//! the sound tuning window, over the enhancer's controls, which may be
//! folded away.

use egui::{Align2, Color32, FontId, Mesh, Pos2, Rect, Response, Sense, Shape, Stroke, Ui, pos2, vec2};

use crate::audio::dsp::enhancer::{GAIN_POINTS, gain_hz};
use crate::audio::dsp::eq;
use crate::ui::font;
use crate::{format, palette};

/// Of the plot and of the frequencies' row under it, in points.
const HEIGHT: f32 = 96.0;
const FOOT: f32 = 16.0;
/// The decibels' column at the left.
const SIDE: f32 = 30.0;
/// What the plot shows, in dB (on music it moves within -7 to 20 at the
/// Loud preset), and its lines.
const LOW: f32 = -13.0;
const HIGH: f32 = 24.0;
const LINES: [f32; 4] = [-10.0, 0.0, 10.0, 20.0];
/// The frequencies named under it.
const NAMED_HZ: [f32; 9] = [
    63.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0,
];
/// Seconds: the line follows the gains (they change hop by hop), and the
/// range behind it closes in on the line.
const FOLLOW_S: f32 = 0.07;
const RANGE_S: f32 = 1.5;
/// Straight pieces between two points of the line.
const PIECES: usize = 4;

/// The curve as shown, fed each frame.
#[derive(Default)]
pub struct GainCurve {
    line: [f32; GAIN_POINTS],
    high: [f32; GAIN_POINTS],
    low: [f32; GAIN_POINTS],
    fed: f64,
    moving: bool,
    /// The equalizer's preamp and bands while it is heard, and what they
    /// add at the points (worked out when they change).
    eq: Option<(f32, [f32; 10])>,
    eq_db: [f32; GAIN_POINTS],
    /// Kept as it is, whatever it is fed: for a picture of it.
    #[cfg(test)]
    pub still: bool,
}

impl GainCurve {
    /// The enhancer's gains now (dB, at `gain_hz`) and the equalizer's
    /// preamp and bands (none: off, or not heard), at `now` seconds;
    /// nothing plays: zeros, and the curve settles to the equalizer's
    /// alone, or to its line of none.
    pub fn feed(
        &mut self,
        gains: &[f32; GAIN_POINTS],
        eq: Option<(f32, [f32; 10])>,
        now: f64,
    ) {
        #[cfg(test)]
        if self.still {
            return;
        }
        if self.eq != eq {
            self.eq = eq;
            self.eq_db = eq.map_or([0.0; GAIN_POINTS], |(preamp, bands)| {
                // At 48 kHz, as the sliders' line.
                let response = eq::Response::new(48000, preamp, &bands);
                std::array::from_fn(|i| response.gain_db(gain_hz(i)))
            });
        }
        let dt = (now - self.fed).max(0.0) as f32;
        self.fed = now;
        let follow = 1.0 - (-dt / FOLLOW_S).exp();
        let close = 1.0 - (-dt / RANGE_S).exp();
        self.moving = false;
        for (i, (&gain, eq)) in gains.iter().zip(self.eq_db).enumerate() {
            let gain = gain + eq;
            let line = &mut self.line[i];
            *line += follow * (gain - *line);
            self.high[i] = line.max(self.high[i] + close * (*line - self.high[i]));
            self.low[i] = line.min(self.low[i] + close * (*line - self.low[i]));
            self.moving |= (gain - *line).abs() > 0.05 || self.high[i] - self.low[i] > 0.1;
        }
    }

    /// Not yet settled: to be painted on, with nothing playing too.
    pub fn moving(&self) -> bool {
        self.moving
    }
}

/// `250 Hz`, `1.2 kHz`: two figures are as many as the pointer tells.
fn hz_text(hz: f32) -> String {
    let unit = 10f32.powf(hz.log10().floor() - 1.0);
    let hz = (hz / unit).round() * unit;
    if hz < 1000.0 {
        format!("{hz:.0}{}", tr!(" Hz", " Гц"))
    } else {
        let digits = usize::from(hz < 9950.0);
        let khz = format::decimal(&format!("{:.digits$}", hz / 1000.0));
        format!("{khz}{}", tr!(" kHz", " кГц"))
    }
}

/// `+7.3 dB`, `−2.0 dB`, `0.0 dB`.
fn db_text(db: f32) -> String {
    // No sign on what is shown as none.
    let db = if db.abs() < 0.05 { 0.0 } else { db };
    let sign = if db > 0.0 {
        "+"
    } else if db < 0.0 {
        "\u{2212}"
    } else {
        ""
    };
    let number = format::decimal(&format!("{:.1}", db.abs()));
    format!("{sign}{number}{}", tr!(" dB", " дБ"))
}

/// The value at `at` (0 to 1 over the points), smooth through them.
fn smooth(values: &[f32; GAIN_POINTS], at: f32) -> f32 {
    let x = at.clamp(0.0, 1.0) * (GAIN_POINTS - 1) as f32;
    let i = (x as usize).min(GAIN_POINTS - 2);
    let t = x - i as f32;
    let v = |k: usize| values[k.min(GAIN_POINTS - 1)];
    let (a, b, c, d) = (v(i.saturating_sub(1)), v(i), v(i + 1), v(i + 2));
    b + 0.5 * t * (c - a + t * (2.0 * a - 5.0 * b + 4.0 * c - d + t * (3.0 * (b - c) + d - a)))
}

/// The curve in the width there is; `on`: the enhancer is heard, else the
/// line of none is drawn, weak.
pub fn show(ui: &mut Ui, curve: &GainCurve, on: bool) -> Response {
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), HEIGHT + FOOT), Sense::hover());
    let plot = Rect::from_min_max(
        pos2(rect.left() + SIDE, rect.top()),
        pos2(rect.right(), rect.top() + HEIGHT),
    );
    let painter = ui.painter();
    painter.rect_filled(plot, 6.0, palette::track());
    let y = |db: f32| {
        egui::remap_clamp(db, LOW..=HIGH, plot.bottom() - 1.0..=plot.top() + 1.0)
    };
    let small = FontId::proportional(font::MARK);
    for db in LINES {
        let alpha = if db == 0.0 { 0.45 } else { 0.14 };
        let stroke = Stroke::new(1.0, palette::text_weak().gamma_multiply(alpha));
        painter.hline(plot.x_range(), y(db), stroke);
        let text = match db {
            0.0 => "0".to_owned(),
            db if db > 0.0 => format!("+{db:.0}"),
            db => format!("\u{2212}{:.0}", -db),
        };
        painter.text(
            pos2(plot.left() - 6.0, y(db)),
            Align2::RIGHT_CENTER,
            text,
            small.clone(),
            palette::text_weak(),
        );
    }
    let (first, last) = (gain_hz(0), gain_hz(GAIN_POINTS - 1));
    let place = |hz: f32| (hz / first).ln() / (last / first).ln();
    for hz in NAMED_HZ {
        let text = if hz < 1000.0 {
            format!("{hz:.0}")
        } else {
            // As the equalizer's.
            format!("{:.0}k", hz / 1000.0)
        };
        painter.text(
            pos2(egui::lerp(plot.x_range(), place(hz)), rect.bottom()),
            Align2::CENTER_BOTTOM,
            text,
            small.clone(),
            palette::text_weak(),
        );
    }
    let steps = (GAIN_POINTS - 1) * PIECES;
    let along = |values: &[f32; GAIN_POINTS]| -> Vec<Pos2> {
        (0..=steps)
            .map(|s| {
                let at = s as f32 / steps as f32;
                pos2(egui::lerp(plot.x_range(), at), y(smooth(values, at)))
            })
            .collect()
    };
    if on {
        let line = along(&curve.line);
        let none: Vec<Pos2> = line.iter().map(|p| pos2(p.x, y(0.0))).collect();
        let accent = palette::accent();
        painter.add(between(&along(&curve.high), &along(&curve.low), accent.gamma_multiply(0.16)));
        painter.add(between(&line, &none, accent.gamma_multiply(0.24)));
        painter.add(Shape::line(line, Stroke::new(2.0, accent)));
    } else {
        let stroke = Stroke::new(2.0, palette::text_weak().gamma_multiply(0.5));
        painter.hline(plot.x_range(), y(0.0), stroke);
    }
    if on && curve.eq.is_some() {
        painter.text(
            plot.left_top() + vec2(8.0, 5.0),
            Align2::LEFT_TOP,
            tr!("with the equalizer", "вместе с эквалайзером"),
            small,
            palette::text_weak(),
        );
    }
    if on
        && let Some(pointer) = response.hover_pos().filter(|p| plot.contains(*p))
    {
        let at = (pointer.x - plot.left()) / plot.width();
        painter.vline(
            pointer.x,
            plot.y_range(),
            Stroke::new(1.0, palette::text_weak().gamma_multiply(0.5)),
        );
        let hz = first * (last / first).powf(at);
        painter.text(
            plot.right_top() + vec2(-8.0, 5.0),
            Align2::RIGHT_TOP,
            format!("{}   {}", hz_text(hz), db_text(smooth(&curve.line, at))),
            FontId::proportional(font::NOTE),
            palette::text(),
        );
    }
    response.on_hover_text(tr!(
        "What the enhancer does to the sound now, with the equalizer while it is on: above the line of 0 dB it raises these frequencies, under it it lowers them. The faint band shows how far it moved in the last seconds.",
        "Что улучшение делает со звуком сейчас, вместе с эквалайзером, если он включён: выше линии 0 дБ эти частоты поднимаются, ниже — опускаются. Бледная полоса показывает, как далеко кривая уходила за последние секунды."
    ))
}

/// The ground between two lines of as many points, one above the other.
fn between(a: &[Pos2], b: &[Pos2], colour: Color32) -> Shape {
    let mut mesh = Mesh::default();
    for (i, (&p, &q)) in a.iter().zip(b).enumerate() {
        mesh.colored_vertex(p, colour);
        mesh.colored_vertex(q, colour);
        if i > 0 {
            let n = 2 * i as u32;
            mesh.add_triangle(n - 2, n - 1, n);
            mesh.add_triangle(n - 1, n, n + 1);
        }
    }
    Shape::mesh(mesh)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_curve_follows_and_settles() {
        let mut curve = GainCurve::default();
        curve.feed(&[8.0; GAIN_POINTS], None, 10.0);
        assert!((curve.line[3] - 8.0).abs() < 0.01, "at once after a pause of the window");
        curve.feed(&[0.0; GAIN_POINTS], None, 10.033);
        assert!(curve.line[3] > 2.0 && curve.line[3] < 7.0 && curve.moving());
        assert!(curve.high[3] > curve.line[3] && curve.low[3] <= curve.line[3]);
        for i in 0..600 {
            curve.feed(&[0.0; GAIN_POINTS], None, 10.066 + f64::from(i) / 30.0);
        }
        assert!(!curve.moving() && curve.line[3].abs() < 0.05);
    }

    #[test]
    fn the_equalizer_is_added_while_it_is_heard() {
        let mut curve = GainCurve::default();
        let mut bands = [0.0; 10];
        bands[5] = 6.0;
        let at = |hz: f32| (0..GAIN_POINTS).find(|&i| gain_hz(i) >= hz).unwrap();
        curve.feed(&[4.0; GAIN_POINTS], Some((-2.0, bands)), 10.0);
        assert!((curve.line[at(980.0)] - 8.0).abs() < 0.7, "{:?}", curve.line);
        assert!((curve.line[at(60.0)] - 2.0).abs() < 0.3, "{:?}", curve.line);
        // Another band, then off.
        curve.feed(&[4.0; GAIN_POINTS], Some((0.0, [3.0; 10])), 20.0);
        assert!((curve.line[at(980.0)] - 7.0).abs() < 0.7, "{:?}", curve.line);
        curve.feed(&[4.0; GAIN_POINTS], None, 30.0);
        assert!((curve.line[at(980.0)] - 4.0).abs() < 0.01);
    }

    #[test]
    fn the_line_goes_through_its_points() {
        let values = std::array::from_fn(|i| (i as f32 * 0.7).sin() * 9.0);
        for (i, v) in values.iter().enumerate() {
            let at = i as f32 / (GAIN_POINTS - 1) as f32;
            assert!((smooth(&values, at) - v).abs() < 0.01);
        }
    }

    #[test]
    fn the_readout_is_short() {
        assert_eq!(hz_text(253.0), format!("250{}", tr!(" Hz", " Гц")));
        assert_eq!(hz_text(999.0), format!("{}{}", format::decimal("1.0"), tr!(" kHz", " кГц")));
        assert_eq!(hz_text(12400.0), format!("12{}", tr!(" kHz", " кГц")));
        assert_eq!(db_text(-0.04), format!("{}{}", format::decimal("0.0"), tr!(" dB", " дБ")));
        assert!(db_text(-2.0).starts_with('\u{2212}'));
    }
}
