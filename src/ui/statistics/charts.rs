//! The statistics' plain charts, drawn with the painter: columns, bars,
//! meters, the growth's area, the genres' map (`treemap`) and the shares
//! as a strip (`strip`). Each mark shows its numbers under the pointer.

use crate::ui::font;
use std::f32::consts::{FRAC_PI_2, TAU};

use egui::{
    Align2, Color32, CornerRadius, FontId, Id, Pos2, Rect, Sense, Shape, Stroke, Ui, Vec2, pos2, vec2,
};

use super::{ROW, month_name, tracks};
use crate::format;
use crate::palette;
use crate::ui::elided;
use crate::ui::icons::{self, Icon};

/// The ground of the mark under the pointer: a faint band.
pub(super) fn hover_band() -> Color32 {
    palette::text_weak().gamma_multiply(0.10)
}

/// The numbers of the mark under the pointer, by the pointer, at once:
/// egui's own tooltips wait half a second and for the pointer to stand
/// still, and take that from the style of the whole program only.
pub(super) fn tip(resp: &egui::Response, add: impl FnOnce(&mut Ui)) {
    if resp.hovered() {
        egui::Tooltip::for_widget(resp).at_pointer().gap(12.0).show(add);
    }
}

/// A card's chart left empty: why, in the middle of its first 120 points
/// (a card beside a taller one is taller than its chart).
pub(super) fn empty(ui: &Ui, rect: Rect, text: &str) {
    let rect = Rect::from_min_size(rect.min, vec2(rect.width(), rect.height().min(120.0)));
    let painter = ui.painter();
    let g = painter.layout(
        text.to_owned(),
        FontId::proportional(font::NOTE),
        palette::text_weak(),
        (rect.width() - 40.0).max(80.0),
    );
    let at = rect.center() - g.size() / 2.0;
    painter.galley(at, g, palette::text_weak());
}

/// The steps of a count axis up to `max`: its top and the step between
/// its lines, 1, 2 or 5 times a power of ten (2.5 past ten), about four.
pub(super) fn ticks(max: u64) -> (u64, u64) {
    let max = max.max(1);
    let raw = (max as f64 / 4.0).max(1.0);
    let magnitude = 10f64.powf(raw.log10().floor());
    let steps: &[f64] = if magnitude >= 10.0 {
        &[1.0, 2.0, 2.5, 5.0, 10.0]
    } else {
        &[1.0, 2.0, 5.0, 10.0]
    };
    let step = steps
        .iter()
        .map(|m| m * magnitude)
        .find(|s| *s >= raw)
        .unwrap_or(10.0 * magnitude);
    let step = (step.round() as u64).max(1);
    (max.div_ceil(step) * step, step)
}

pub(super) struct Column {
    /// Under it on the axis, if any.
    pub label: Option<String>,
    pub value: u64,
    pub tip: String,
}

/// A column chart from a base line: the counts' lines and their numbers
/// on the left, a column per value (at most 24 points thick, rounded at
/// the top), its label under it, its count over it when `caps` and it
/// fits; the column under the pointer lit, with its tip.
pub(super) fn columns(ui: &Ui, rect: Rect, id: Id, cols: &[Column], caps: bool) {
    let painter = ui.painter();
    let font = FontId::proportional(font::MARK);
    let (top, step) = ticks(cols.iter().map(|c| c.value).max().unwrap_or(0));
    let axis = painter
        .layout_no_wrap(format::compact(top), font.clone(), palette::text_weak())
        .size()
        .x
        + 10.0;
    let labels = cols.iter().any(|c| c.label.is_some());
    let plot = Rect::from_min_max(
        pos2(
            rect.left() + axis,
            rect.top() + if caps { 16.0 } else { 6.0 },
        ),
        pos2(
            rect.right(),
            rect.bottom() - if labels { 20.0 } else { 0.0 },
        ),
    );
    if plot.height() < 10.0 || plot.width() < 10.0 {
        return;
    }
    let y_of = |v: u64| plot.bottom() - v as f32 / top as f32 * plot.height();
    let mut v = 0;
    while v <= top {
        let y = y_of(v).round() + 0.5;
        painter.hline(plot.x_range(), y, Stroke::new(1.0, palette::line()));
        painter.text(
            pos2(plot.left() - 8.0, y),
            Align2::RIGHT_CENTER,
            format::compact(v),
            font.clone(),
            palette::text_weak(),
        );
        v += step;
    }
    let n = cols.len().max(1);
    let slot = plot.width() / n as f32;
    let bar_w = if slot < 4.0 {
        (slot - 1.0).max(1.0)
    } else {
        (slot * 0.62).clamp(2.0, 24.0)
    };
    let (accent, lit) = (palette::accent(), palette::accent_hover());
    for (i, c) in cols.iter().enumerate() {
        let cx = plot.left() + slot * (i as f32 + 0.5);
        let band = Rect::from_x_y_ranges(
            cx - slot / 2.0..=cx + slot / 2.0,
            rect.top()..=plot.bottom(),
        );
        let resp = ui.interact(band, id.with(i), Sense::hover());
        let hovered = resp.hovered();
        if hovered {
            painter.rect_filled(band, 4.0, hover_band());
        }
        let h = plot.bottom() - y_of(c.value);
        if c.value > 0 {
            let bar = Rect::from_min_max(
                pos2(cx - bar_w / 2.0, plot.bottom() - h.max(1.5)),
                pos2(cx + bar_w / 2.0, plot.bottom()),
            );
            let r = (bar_w / 2.0).min(4.0).min(h).floor() as u8;
            let corners = CornerRadius {
                nw: r,
                ne: r,
                sw: 0,
                se: 0,
            };
            painter.rect_filled(bar, corners, if hovered { lit } else { accent });
            if caps {
                let g =
                    painter.layout_no_wrap(format::number(c.value), font.clone(), palette::text());
                if g.size().x <= slot - 2.0 {
                    let at = pos2(cx - g.size().x / 2.0, bar.top() - g.size().y - 2.0);
                    painter.galley(at, g, palette::text());
                }
            }
        }
        if let Some(label) = &c.label {
            // Smaller where it would not fit between its neighbours.
            let g = painter.layout_no_wrap(label.clone(), font.clone(), palette::text_weak());
            let labelled = |j: &usize| cols[*j].label.is_some();
            let before = (0..i).rev().find(labelled).map_or(n, |j| i - j);
            let after = (i + 1..n).find(labelled).map_or(n, |j| j - i);
            let room = slot * before.min(after) as f32;
            let size = if g.size().x > room - 4.0 && n > 1 {
                (11.0 * (room - 4.0) / g.size().x).max(8.5)
            } else {
                11.0
            };
            painter.text(
                pos2(cx, plot.bottom() + 5.0),
                Align2::CENTER_TOP,
                label,
                FontId::proportional(size),
                if hovered {
                    palette::text()
                } else {
                    palette::text_weak()
                },
            );
        }
        tip(&resp, |ui| {
            ui.label(&c.tip);
        });
    }
}

pub(super) struct Row {
    /// Its label: that many stars.
    pub stars: u8,
    pub value: u64,
    /// The value as shown at the bar's end.
    pub text: String,
    pub tip: String,
}

/// Horizontal bars: the labels on the left (`labels` of the width), a bar
/// per row from a common start (at most 12 points thick, rounded at its
/// end) with its value after it; the row under the pointer lit, with its
/// tip.
pub(super) fn hbars(ui: &Ui, rect: Rect, id: Id, rows: &[Row], labels: f32) {
    let painter = ui.painter();
    let font = FontId::proportional(font::NOTE);
    let row_h = (rect.height() / rows.len().max(1) as f32).min(ROW);
    let label_w = (rect.width() * labels).clamp(70.0, 200.0f32.max(rect.width() * labels.min(0.6)));
    let value_w = rows
        .iter()
        .map(|r| {
            painter
                .layout_no_wrap(r.text.clone(), font.clone(), palette::text())
                .size()
                .x
        })
        .fold(0.0, f32::max)
        + 12.0;
    let max = rows
        .iter()
        .map(|r| r.value)
        .max()
        .unwrap_or(0)
        .max(1);
    let bar_left = rect.left() + label_w + 10.0;
    let room = (rect.right() - value_w - bar_left).max(10.0);
    let (accent, lit) = (palette::accent(), palette::accent_hover());
    for (i, r) in rows.iter().enumerate() {
        let row = Rect::from_min_size(
            pos2(rect.left(), rect.top() + i as f32 * row_h),
            vec2(rect.width(), row_h),
        );
        let area = row.expand2(vec2(8.0, 0.0));
        let resp = ui.interact(area, id.with(i), Sense::hover());
        let hovered = resp.hovered();
        if hovered {
            painter.rect_filled(area, 5.0, hover_band());
        }
        let y = row.center().y;
        for k in 0..r.stars {
            icons::paint(
                painter,
                Icon::StarFilled,
                pos2(row.left() + 6.0 + f32::from(k) * 14.0, y),
                12.0,
                palette::text(),
                palette::card_bg(),
            );
        }
        let w = if r.value == 0 {
            0.0
        } else {
            (r.value as f32 / max as f32 * room).max(2.0)
        };
        let thick = (row_h * 0.46).min(12.0);
        if w > 0.0 {
            let radius = (w / 2.0).min(4.0).floor() as u8;
            painter.rect_filled(
                Rect::from_min_size(pos2(bar_left, y - thick / 2.0), vec2(w, thick)),
                CornerRadius {
                    nw: 0,
                    sw: 0,
                    ne: radius,
                    se: radius,
                },
                if hovered { lit } else { accent },
            );
        }
        painter.text(
            pos2(bar_left + w + 6.0, y),
            Align2::LEFT_CENTER,
            &r.text,
            font.clone(),
            if hovered {
                palette::text()
            } else {
                palette::text_weak()
            },
        );
        tip(&resp, |ui| {
            ui.label(&r.tip);
        });
    }
}

pub(super) struct Meter {
    pub label: String,
    pub part: u64,
    pub whole: u64,
    pub tip: String,
}

/// Shares as meters: the label, a track filled in the accent as far as
/// the share goes, the share in percent.
pub(super) fn meters(ui: &Ui, rect: Rect, id: Id, rows: &[Meter]) {
    let painter = ui.painter();
    let font = FontId::proportional(font::NOTE);
    let row_h = (rect.height() / rows.len().max(1) as f32).min(ROW + 4.0);
    let label_w = (rect.width() * 0.36).clamp(70.0, 200.0);
    let value_w = 52.0;
    let left = rect.left() + label_w + 10.0;
    let room = (rect.right() - value_w - left).max(10.0);
    for (i, m) in rows.iter().enumerate() {
        let row = Rect::from_min_size(
            pos2(rect.left(), rect.top() + i as f32 * row_h),
            vec2(rect.width(), row_h),
        );
        let area = row.expand2(vec2(8.0, 0.0));
        let resp = ui.interact(area, id.with(i), Sense::hover());
        if resp.hovered() {
            painter.rect_filled(area, 5.0, hover_band());
        }
        let y = row.center().y;
        let g = elided(
            painter,
            m.label.clone(),
            font.clone(),
            palette::text(),
            label_w,
        );
        painter.galley(pos2(row.left(), y - g.size().y / 2.0), g, palette::text());
        let track = Rect::from_min_size(pos2(left, y - 4.0), vec2(room, 8.0));
        painter.rect_filled(track, 4.0, palette::track());
        let share = if m.whole == 0 {
            0.0
        } else {
            m.part as f32 / m.whole as f32
        };
        if share > 0.0 {
            let filled = Rect::from_min_size(track.min, vec2((room * share).max(8.0), 8.0));
            painter.rect_filled(filled, 4.0, palette::accent());
        }
        painter.text(
            pos2(rect.right(), y),
            Align2::RIGHT_CENTER,
            format::percent(m.part, m.whole),
            font.clone(),
            palette::text(),
        );
        tip(&resp, |ui| {
            ui.label(&m.tip);
        });
    }
}

/// The tracks added over the months as an area: the running total as a
/// line over a faint wash, the years along the bottom, the total at its
/// end; under the pointer a line across the month, its point and its
/// numbers.
pub(super) fn growth(ui: &Ui, rect: Rect, id: Id, added: &[(i32, u64)]) {
    let painter = ui.painter();
    let font = FontId::proportional(font::MARK);
    let mut total = 0;
    let running: Vec<u64> = added
        .iter()
        .map(|(_, n)| {
            total += n;
            total
        })
        .collect();
    let (top, step) = ticks(total);
    let axis = painter
        .layout_no_wrap(format::compact(top), font.clone(), palette::text_weak())
        .size()
        .x
        + 10.0;
    let plot = Rect::from_min_max(
        pos2(rect.left() + axis, rect.top() + 16.0),
        pos2(rect.right() - 6.0, rect.bottom() - 20.0),
    );
    if plot.height() < 10.0 || plot.width() < 10.0 || added.len() < 2 {
        return;
    }
    let y_of = |v: u64| plot.bottom() - v as f32 / top as f32 * plot.height();
    let x_of = |i: usize| plot.left() + i as f32 / (added.len() - 1) as f32 * plot.width();
    let mut v = 0;
    while v <= top {
        let y = y_of(v).round() + 0.5;
        painter.hline(plot.x_range(), y, Stroke::new(1.0, palette::line()));
        painter.text(
            pos2(plot.left() - 8.0, y),
            Align2::RIGHT_CENTER,
            format::compact(v),
            font.clone(),
            palette::text_weak(),
        );
        v += step;
    }
    // The years at their Januaries, as many apart as leave room.
    let per_year = plot.width() / (added.len() as f32 / 12.0);
    let every = [1, 2, 5, 10, 20]
        .into_iter()
        .find(|&k| per_year * k as f32 >= 44.0)
        .unwrap_or(50);
    let mut labelled = false;
    for (i, (month, _)) in added.iter().enumerate() {
        let year = month.div_euclid(12);
        if month.rem_euclid(12) == 0 && year % every == 0 {
            let x = x_of(i);
            painter.vline(
                x,
                plot.bottom()..=plot.bottom() + 3.0,
                Stroke::new(1.0, palette::line()),
            );
            painter.text(
                pos2(x, plot.bottom() + 5.0),
                Align2::CENTER_TOP,
                year.to_string(),
                font.clone(),
                palette::text_weak(),
            );
            labelled = true;
        }
    }
    if !labelled {
        painter.text(
            pos2(plot.left(), plot.bottom() + 5.0),
            Align2::LEFT_TOP,
            month_name(added[0].0),
            font.clone(),
            palette::text_weak(),
        );
    }

    let accent = palette::accent();
    let points: Vec<Pos2> = running
        .iter()
        .enumerate()
        .map(|(i, &v)| pos2(x_of(i), y_of(v)))
        .collect();
    let mut wash = egui::Mesh::default();
    let fill = accent.gamma_multiply(0.14);
    for pair in points.windows(2) {
        let base = wash.vertices.len() as u32;
        wash.colored_vertex(pair[0], fill);
        wash.colored_vertex(pair[1], fill);
        wash.colored_vertex(pos2(pair[0].x, plot.bottom()), fill);
        wash.colored_vertex(pos2(pair[1].x, plot.bottom()), fill);
        wash.add_triangle(base, base + 1, base + 2);
        wash.add_triangle(base + 2, base + 1, base + 3);
    }
    painter.add(wash);
    painter.add(Shape::line(points.clone(), Stroke::new(2.0, accent)));
    let end = *points.last().expect("two at least");
    let dot = |at: Pos2| {
        painter.circle_filled(at, 6.0, palette::card_bg());
        painter.circle_filled(at, 4.0, accent);
    };
    dot(end);
    painter.text(
        end - vec2(8.0, 8.0),
        Align2::RIGHT_BOTTOM,
        format::number(total),
        font.clone(),
        palette::text(),
    );

    let resp = ui.interact(plot.expand2(vec2(4.0, 12.0)), id, Sense::hover());
    if let Some(p) = resp.hover_pos() {
        let t = ((p.x - plot.left()) / plot.width()).clamp(0.0, 1.0);
        let i = (t * (added.len() - 1) as f32).round() as usize;
        let at = points[i];
        painter.vline(
            at.x,
            plot.y_range(),
            Stroke::new(1.0, palette::text_weak().gamma_multiply(0.6)),
        );
        dot(at);
        let (month, n) = added[i];
        let text = format!(
            "{}\n{}\n{}",
            month_name(month),
            tr!(
                format!("Added: {}", tracks(n)),
                format!("Добавлено: {}", tracks(n))
            ),
            tr!(
                format!("In all: {}", tracks(running[i])),
                format!("Всего: {}", tracks(running[i]))
            )
        );
        tip(&resp, |ui| {
            ui.label(text);
        });
    }
}

/// `values` (the largest first) as rects that fill `rect`, each as large as
/// its share and as near a square as they come (Bruls, Huizing and van
/// Wijk's squarified treemap).
pub(super) fn squarify(values: &[f64], rect: Rect) -> Vec<Rect> {
    let sum: f64 = values.iter().sum();
    let mut out = Vec::with_capacity(values.len());
    if sum <= 0.0 {
        return out;
    }
    let scale = f64::from(rect.area()) / sum;
    let areas: Vec<f64> = values.iter().map(|v| v * scale).collect();
    let mut left = rect;
    let mut i = 0;
    while i < areas.len() {
        let side = f64::from(left.width().min(left.height())).max(1e-3);
        // The worst of a row's proportions: the row grows while it gets
        // better.
        let worst = |row: &[f64]| {
            let s: f64 = row.iter().sum();
            let thick = s / side;
            row.iter()
                .map(|a| (a / thick / thick).max(thick * thick / a.max(1e-9)))
                .fold(0.0, f64::max)
        };
        let mut n = 1;
        while i + n < areas.len() && worst(&areas[i..=i + n]) <= worst(&areas[i..i + n]) {
            n += 1;
        }
        let row = &areas[i..i + n];
        let thick = (row.iter().sum::<f64>() / side) as f32;
        let across = left.width() >= left.height();
        let mut at = 0.0;
        for a in row {
            let long = (*a / f64::from(thick.max(1e-3))) as f32;
            out.push(if across {
                Rect::from_min_size(left.min + vec2(0.0, at), vec2(thick, long))
            } else {
                Rect::from_min_size(left.min + vec2(at, 0.0), vec2(long, thick))
            });
            at += long;
        }
        if across {
            left.min.x = (left.min.x + thick).min(left.max.x);
        } else {
            left.min.y = (left.min.y + thick).min(left.max.y);
        }
        i += n;
    }
    out
}

/// A genre on the map: its name, its tracks and its tip; `go`: its place
/// among the genres, a click's answer (none: the small ones as one).
pub(super) struct Patch {
    pub name: String,
    pub value: u64,
    pub tip: String,
    pub go: Option<usize>,
}

/// Patches that lie together in one colour.
pub(super) struct Group {
    pub colour: Color32,
    pub patches: Vec<Patch>,
}

/// A map of shares: a patch each, the more the larger, those of a group
/// side by side and the groups a little apart; its name and count in it
/// where they fit. The patch clicked.
pub(super) fn treemap(ui: &Ui, rect: Rect, id: Id, groups: &[Group]) -> Option<usize> {
    let mut clicked = None;
    let painter = ui.painter();
    let sum = |g: &Group| g.patches.iter().map(|p| p.value as f64).sum::<f64>();
    // The gaps are taken from the patches, not at the edges: 2 points
    // between those of a group, 4 between the groups.
    let regions = squarify(&groups.iter().map(sum).collect::<Vec<_>>(), rect.expand(2.0));
    let places = groups.iter().zip(regions).flat_map(|(g, region)| {
        let values: Vec<f64> = g.patches.iter().map(|p| p.value as f64).collect();
        let places = squarify(&values, region.shrink(1.0));
        g.patches.iter().zip(places).map(|(p, place)| (p, g.colour, place))
    });
    for (i, (p, fill, place)) in places.enumerate() {
        let place = place.shrink(1.0);
        if place.width() < 1.0 || place.height() < 1.0 {
            continue;
        }
        let sense = if p.go.is_some() { Sense::click() } else { Sense::hover() };
        let mut resp = ui.interact(place, id.with(i), sense);
        if p.go.is_some() {
            resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
        }
        if resp.clicked() {
            clicked = p.go;
        }
        let hovered = resp.hovered();
        let fill = if hovered {
            fill.lerp_to_gamma(palette::text_bright(), 0.14)
        } else {
            fill
        };
        painter.rect_filled(place, 4.0, fill);
        let room = place.width() - 14.0;
        if room >= 26.0 && place.height() >= 20.0 {
            // Smaller where the name would be cut.
            let size = (place.area().sqrt() / 9.0).clamp(11.0, 17.0);
            let wide = painter
                .layout_no_wrap(p.name.clone(), FontId::proportional(size), Color32::WHITE)
                .size()
                .x;
            let size = (size * (room / wide.max(1.0)).min(1.0)).max(10.5);
            let g = elided(
                painter,
                p.name.clone(),
                FontId::proportional(size),
                palette::text_bright(),
                room,
            );
            let (h, two) = (g.size().y, place.height() >= g.size().y + 28.0);
            let y = if two {
                place.top() + 6.0
            } else {
                place.center().y - h / 2.0
            };
            painter.galley(pos2(place.left() + 7.0, y), g, palette::text_bright());
            if two {
                painter.text(
                    pos2(place.left() + 7.0, y + h + 1.0),
                    Align2::LEFT_TOP,
                    format::number(p.value),
                    FontId::proportional(font::NOTE),
                    palette::text_bright().gamma_multiply(0.7),
                );
            }
        }
        tip(&resp, |ui| {
            ui.label(&p.tip);
        });
    }
    clicked
}

/// The colours' names in lines at the bottom of `rect`, a swatch before
/// each, over as many lines as they take; what is left over them.
pub(super) fn legend(ui: &Ui, rect: Rect, names: &[(Color32, &str)]) -> Rect {
    const LINE: f32 = 18.0;
    let painter = ui.painter();
    let mut at = Vec::with_capacity(names.len());
    let (mut x, mut line) = (0.0, 0);
    for (colour, name) in names {
        let font = FontId::proportional(font::NOTE);
        let g = elided(painter, (*name).to_owned(), font, palette::text_weak(), rect.width() - 14.0);
        let wide = 14.0 + g.size().x;
        if x > 0.0 && x + wide > rect.width() {
            x = 0.0;
            line += 1;
        }
        at.push((x, line, *colour, g));
        x += wide + 14.0;
    }
    let top = rect.bottom() - LINE * (line + 1) as f32;
    for (x, line, colour, g) in at {
        let mid = pos2(rect.left() + x, top + LINE * (line as f32 + 0.5));
        let swatch = Rect::from_center_size(mid + vec2(4.5, 0.0), vec2(9.0, 9.0));
        painter.rect_filled(swatch, 2.0, colour);
        painter.galley(pos2(mid.x + 14.0, mid.y - g.size().y / 2.0), g, palette::text_weak());
    }
    rect.with_max_y(top - 6.0)
}

/// A part of a strip.
pub(super) struct Seg {
    pub name: String,
    pub value: u64,
    pub tip: String,
    pub colour: Color32,
}

/// The parts of `room` that `shares` (1 in all) take, none under `least`:
/// what the small ones take more is taken from the others.
fn raised(shares: &[f32], room: f32, least: f32) -> Vec<f32> {
    let more: f32 = shares.iter().map(|s| (least - s * room).max(0.0)).sum();
    let over: f32 = shares.iter().map(|s| (s * room - least).max(0.0)).sum();
    shares
        .iter()
        .map(|s| {
            let part = s * room;
            part.max(least) - (part - least).max(0.0) / over.max(1e-6) * more
        })
        .collect()
}

/// A ring of shares with its legend on the right: a 2-point gap between
/// the slices, none thinner than can be seen, the slice under the pointer (or its legend's row) grown;
/// the total in the middle.
pub(super) fn donut(
    ui: &Ui,
    rect: Rect,
    id: Id,
    slices: &[Seg],
    total: u64,
    centre: (String, String),
) {
    let painter = ui.painter();
    let total = total.max(1);
    let d = rect.height().min(rect.width() * 0.45);
    let outer = d / 2.0 - 5.0;
    let inner = outer * 0.62;
    let c = pos2(rect.left() + d / 2.0, rect.center().y);
    let gap = if slices.len() > 1 {
        2.0 / ((inner + outer) / 2.0)
    } else {
        0.0
    };
    let least = gap + 4.0 / ((inner + outer) / 2.0);
    let shares: Vec<f32> = slices
        .iter()
        .map(|s| s.value as f32 / total as f32)
        .collect();
    let sweeps = raised(&shares, TAU, least);

    // The slice under the pointer: on the ring, or its legend's row.
    let ring = ui.interact(
        Rect::from_center_size(c, Vec2::splat(d)),
        id,
        Sense::hover(),
    );
    let mut hovered = None;
    if let Some(p) = ring.hover_pos() {
        let v = p - c;
        if (inner..=outer + 6.0).contains(&v.length()) {
            let mut a = v.y.atan2(v.x) + FRAC_PI_2;
            if a < 0.0 {
                a += TAU;
            }
            let mut start = 0.0;
            for (i, sweep) in sweeps.iter().enumerate() {
                if a < start + sweep {
                    hovered = Some(i);
                    break;
                }
                start += sweep;
            }
        }
    }
    let legend_left = c.x + d / 2.0 + 24.0;
    let lh = 26.0;
    let legend_top = rect.center().y - lh * slices.len() as f32 / 2.0;
    let rows: Vec<Rect> = (0..slices.len())
        .map(|i| {
            Rect::from_min_max(
                pos2(legend_left, legend_top + i as f32 * lh),
                pos2(rect.right(), legend_top + (i + 1) as f32 * lh),
            )
        })
        .collect();
    let legend: Vec<egui::Response> = rows
        .iter()
        .enumerate()
        .map(|(i, r)| {
            ui.interact(
                r.expand2(vec2(6.0, 0.0)),
                id.with(("legend", i)),
                Sense::hover(),
            )
        })
        .collect();
    if let Some(i) = legend.iter().position(egui::Response::hovered) {
        hovered = Some(i);
    }

    let mut start = -FRAC_PI_2;
    for (i, (s, sweep)) in slices.iter().zip(&sweeps).enumerate() {
        let (a0, a1) = (start + gap / 2.0, start + sweep - gap / 2.0);
        start += sweep;
        if a1 <= a0 {
            continue;
        }
        let grow = if hovered == Some(i) { 5.0 } else { 0.0 };
        let (r_in, r_out) = (inner, outer + grow);
        let mid = (r_in + r_out) / 2.0;
        let steps = ((a1 - a0) / TAU * 160.0).ceil().max(2.0) as usize;
        let points: Vec<Pos2> = (0..=steps)
            .map(|k| {
                let a = a0 + (a1 - a0) * k as f32 / steps as f32;
                c + mid * vec2(a.cos(), a.sin())
            })
            .collect();
        painter.add(Shape::line(points, Stroke::new(r_out - r_in, s.colour)));
    }
    painter.text(
        c - vec2(0.0, 7.0),
        Align2::CENTER_CENTER,
        &centre.0,
        FontId::proportional(20.0),
        palette::text_bright(),
    );
    painter.text(
        c + vec2(0.0, 13.0),
        Align2::CENTER_CENTER,
        &centre.1,
        FontId::proportional(font::NOTE),
        palette::text_weak(),
    );
    if let Some(i) = hovered
        && ring.hovered()
    {
        tip(&ring, |ui| {
            ui.label(&slices[i].tip);
        });
    }

    let font = FontId::proportional(font::NOTE);
    for ((s, row), resp) in slices.iter().zip(&rows).zip(legend) {
        let lit = resp.hovered();
        if lit {
            painter.rect_filled(row.expand2(vec2(6.0, 0.0)), 5.0, hover_band());
        }
        let y = row.center().y;
        painter.circle_filled(pos2(row.left() + 5.0, y), 5.0, s.colour);
        painter.text(
            pos2(row.left() + 18.0, y),
            Align2::LEFT_CENTER,
            &s.name,
            font.clone(),
            palette::text(),
        );
        painter.text(
            pos2(row.right(), y),
            Align2::RIGHT_CENTER,
            format!(
                "{} · {}",
                format::number(s.value),
                format::percent(s.value, total)
            ),
            font.clone(),
            if lit {
                palette::text()
            } else {
                palette::text_weak()
            },
        );
        tip(&resp, |ui| {
            ui.label(&s.tip);
        });
    }
}

/// The height of a strip with its title and legend.
pub(super) const STRIP: f32 = 72.0;

/// Shares of a whole in one line: the title and on the right what most of
/// it is, the parts side by side in proportion (none thinner than can be
/// seen), and under them the legend of the largest, as many as fit.
pub(super) fn strip(ui: &Ui, rect: Rect, id: Id, title: &str, segs: &[Seg]) {
    let painter = ui.painter();
    let total: u64 = segs.iter().map(|s| s.value).sum();
    painter.text(
        rect.left_top(),
        Align2::LEFT_TOP,
        title,
        FontId::proportional(font::NOTE),
        palette::text(),
    );
    if total == 0 {
        return;
    }
    let mut shown: Vec<&Seg> = segs.iter().filter(|s| s.value > 0).collect();
    if let Some(most) = shown.iter().max_by_key(|s| s.value) {
        painter.text(
            rect.right_top(),
            Align2::RIGHT_TOP,
            format!("{} · {}", most.name, format::percent(most.value, total)),
            FontId::proportional(font::NOTE),
            palette::text_bright(),
        );
    }
    const GAP: f32 = 2.0;
    const LEAST: f32 = 4.0;
    let bar = Rect::from_min_size(rect.min + vec2(0.0, 20.0), vec2(rect.width(), 22.0));
    let room = bar.width() - GAP * (shown.len() - 1) as f32;
    let shares: Vec<f32> = shown
        .iter()
        .map(|s| s.value as f32 / total as f32)
        .collect();
    let widths = raised(&shares, room, LEAST);
    let mut x = bar.left();
    let last = shown.len() - 1;
    for (i, (s, w)) in shown.iter().zip(widths).enumerate() {
        let part = Rect::from_min_size(pos2(x, bar.top()), vec2(w, bar.height()));
        x += w + GAP;
        let resp = ui.interact(part.expand2(vec2(1.0, 4.0)), id.with(i), Sense::hover());
        let end = |yes: bool| if yes { (w / 2.0).min(4.0) as u8 } else { 1 };
        let (l, r) = (end(i == 0), end(i == last));
        let corners = CornerRadius {
            nw: l,
            sw: l,
            ne: r,
            se: r,
        };
        let part = if resp.hovered() {
            part.expand2(vec2(0.0, 2.0))
        } else {
            part
        };
        painter.rect_filled(part, corners, s.colour);
        tip(&resp, |ui| {
            ui.label(&s.tip);
        });
    }
    shown.sort_by_key(|s| std::cmp::Reverse(s.value));
    let mut x = rect.left();
    let y = bar.bottom() + 12.0;
    for s in shown {
        let g = painter.layout_no_wrap(
            format!("{} · {}", s.name, format::number(s.value)),
            FontId::proportional(font::MARK),
            palette::text_weak(),
        );
        let w = 12.0 + g.size().x;
        if x + w > rect.right() {
            break;
        }
        painter.circle_filled(pos2(x + 3.5, y), 3.5, s.colour);
        painter.galley(
            pos2(x + 12.0, y - g.size().y / 2.0),
            g,
            palette::text_weak(),
        );
        x += w + 14.0;
    }
}

/// The strength of the `i`th of `n` steps, from faint to the accent.
pub(super) fn step_colour(i: usize, n: usize) -> Color32 {
    let t = i as f32 / (n.max(2) - 1) as f32;
    palette::card_bg().lerp_to_gamma(palette::accent(), 0.3 + 0.7 * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_shares_are_seen() {
        let parts = raised(&[0.99, 0.0065, 0.0035], 100.0, 4.0);
        assert!((parts.iter().sum::<f32>() - 100.0).abs() < 1e-3);
        assert_eq!(parts[1..], [4.0, 4.0]);
        // Large enough all: as they are.
        assert_eq!(raised(&[0.5, 0.5], 10.0, 1.0), [5.0, 5.0]);
    }

    #[test]
    fn a_map_is_filled_in_proportion() {
        let rect = Rect::from_min_size(pos2(10.0, 20.0), vec2(400.0, 250.0));
        let values = [60.0, 25.0, 9.0, 4.0, 1.0, 1.0];
        let places = squarify(&values, rect);
        assert_eq!(places.len(), values.len());
        for (v, p) in values.iter().zip(&places) {
            assert!((p.area() / rect.area() - *v as f32 / 100.0).abs() < 1e-3);
            assert!(rect.expand(0.1).contains_rect(*p), "{p:?}");
        }
        for (i, a) in places.iter().enumerate() {
            for b in &places[i + 1..] {
                assert!(a.shrink(0.1).intersect(b.shrink(0.1)).area() <= 0.0 || !a.shrink(0.1).intersects(b.shrink(0.1)));
            }
        }
        assert!(squarify(&[0.0], rect).is_empty());
    }

    #[test]
    fn axis_steps_are_round() {
        assert_eq!(ticks(0), (1, 1));
        assert_eq!(ticks(1), (1, 1));
        assert_eq!(ticks(10), (10, 5));
        assert_eq!(ticks(23), (30, 10));
        assert_eq!(ticks(4942), (6000, 2000));
        assert_eq!(ticks(90), (100, 25));
        assert_eq!(ticks(7), (8, 2));
    }
}
