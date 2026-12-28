//! The statistics' cards drawn from the log of the plays
//! (`library::diary`): the year as a calendar of days, the album of each
//! month, the hours and the days of the week, and the year summed up. All
//! four show the one period, chosen on the calendar's card.

use std::f32::consts::{FRAC_PI_2, TAU};

use egui::{
    Align2, Color32, CornerRadius, CursorIcon, FontId, Id, Pos2, Rect, Sense, Shape, Stroke,
    StrokeKind, Ui, Vec2, pos2, vec2,
};

use super::charts::{empty, hover_band, tip};
use super::walls::{album_tip, blank, cover, held};
use super::{CARD_ROUND, CARD_SIDE, Cx, Go, Kind, artist_name, card_frame, counted_apart, date_name, month_name, plays, span};
use crate::format;
use crate::library::diary::{Diary, Month, Most, Period, weekday};
use crate::library::summary::civil;
use crate::palette;
use crate::ui::font;
use crate::ui::icons::{self, Icon};
use crate::ui::elided;

/// The calendar: the names of the days beside it, of the months over it
/// and the legend under it; a week's width at most.
const DAYS_NAMES: f32 = 26.0;
const MONTHS_NAMES: f32 = 18.0;
const LEGEND: f32 = 28.0;
const WEEK: f32 = 18.0;
/// The months' covers: the largest, the smallest, the gap between two, the
/// month's name over one and the titles under it.
const MONTH_LARGEST: f32 = 120.0;
const MONTH_LEAST: f32 = 62.0;
const MONTH_GAP: f32 = 12.0;
const MONTH_HEAD: f32 = 20.0;
const MONTH_TEXT: f32 = 38.0;
/// The hours' and the year's cards.
const PAIR: f32 = 300.0;
/// The numbers over what was heard most, and the covers there.
const NUMBERS: f32 = 54.0;
const BEST_COVER: f32 = 42.0;

/// The cards of `d` in a page whose cards are `inner` points wide inside:
/// their kinds, whether across the page, and their heights.
pub fn cards(d: &Diary, inner: f32) -> Vec<(Kind, bool, f32)> {
    if d.since.is_none() {
        return vec![(Kind::Calendar, true, 150.0)];
    }
    let (_, week) = weeks(d, inner);
    let mut out = vec![(
        Kind::Calendar,
        true,
        CARD_ROUND + MONTHS_NAMES + 7.0 * week + LEGEND,
    )];
    // The one month's album is the period's, in the sum.
    if d.months.iter().filter(|m| m.album.is_some()).count() > 1 {
        let (_, side) = months_fit(d.months.len(), inner);
        out.push((
            Kind::Months,
            true,
            CARD_ROUND + MONTH_HEAD + side + MONTH_TEXT,
        ));
    }
    if d.plays > 0 {
        out.push((Kind::Hours, false, PAIR));
        out.push((Kind::Totals, false, PAIR));
    }
    out
}

/// One of the four cards.
pub fn draw(ui: &mut Ui, cx: &mut Cx<'_>, kind: Kind, rect: Rect, id: Id) {
    match kind {
        Kind::Calendar => calendar(ui, cx, rect, id),
        Kind::Months => months(ui, cx, rect, id),
        Kind::Hours => hours(ui, cx.d, rect, id),
        _ => totals(ui, cx, rect, id),
    }
}

/// The calendar's weeks and the width of one.
fn weeks(d: &Diary, inner: f32) -> (usize, f32) {
    let n = (weekday(d.first) + d.days.len()).div_ceil(7).max(1);
    (n, ((inner - DAYS_NAMES) / n as f32).clamp(2.0, WEEK))
}

/// How many of `n` months are shown, and a cover's side.
fn months_fit(n: usize, inner: f32) -> (usize, f32) {
    let fit = ((inner + MONTH_GAP) / (MONTH_LEAST + MONTH_GAP)) as usize;
    let shown = n.min(fit.max(1));
    let side = (inner + MONTH_GAP) / shown.max(1) as f32 - MONTH_GAP;
    (shown, side.min(MONTH_LARGEST))
}

/// A day of the log in words: `January 12, 2027`.
fn day_name(day: i64) -> String {
    let (y, m, d) = civil(day);
    date_name(y as u16, m as u16, d as u16)
}

/// A month's name without its year, short or whole.
fn month_word(month: i32, short: bool) -> String {
    let name = month_name(month);
    let name = name.split(' ').next().unwrap_or_default();
    if short {
        name.chars().take(3).collect()
    } else {
        name.to_owned()
    }
}

fn weekday_names() -> [&'static str; 7] {
    tr!(
        [
            "Monday",
            "Tuesday",
            "Wednesday",
            "Thursday",
            "Friday",
            "Saturday",
            "Sunday"
        ],
        [
            "понедельник",
            "вторник",
            "среда",
            "четверг",
            "пятница",
            "суббота",
            "воскресенье"
        ]
    )
}

fn weekday_short() -> [&'static str; 7] {
    tr!(
        ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"],
        ["Пн", "Вт", "Ср", "Чт", "Пт", "Сб", "Вс"]
    )
}

/// `n`'s step of four on a calendar whose busy days have `top`.
fn level(n: u32, top: u32) -> usize {
    if n == 0 {
        return 0;
    }
    (n * 4).div_ceil(top.max(1)).clamp(1, 4) as usize
}

/// The plays of a busy day: of twenty days with music only one has more,
/// so that a single day of a party does not make all the others faint.
fn busy(d: &Diary) -> u32 {
    let mut all: Vec<u32> = d.days.iter().map(|d| d.plays).filter(|n| *n > 0).collect();
    all.sort_unstable();
    let at = (all.len() * 19 / 20).min(all.len().saturating_sub(1));
    all.get(at).copied().unwrap_or(1)
}

/// The ground of a day by its step.
fn day_colour(level: usize) -> Color32 {
    match level {
        0 => palette::card_bg().lerp_to_gamma(palette::text_weak(), 0.16),
        n => palette::card_bg()
            .lerp_to_gamma(palette::accent(), [0.34, 0.55, 0.77, 1.0][n.min(4) - 1]),
    }
}

/// The year chosen, between the arrows to the one before and after; none
/// while there is only one to show.
fn chooser(ui: &mut Ui, cx: &mut Cx<'_>, card: Rect) {
    let periods = cx.d.periods();
    if periods.len() < 2 {
        return;
    }
    let at = periods
        .iter()
        .position(|p| *p == *cx.period)
        .unwrap_or(periods.len() - 1);
    let corner = Rect::from_min_max(
        pos2(card.right() - CARD_SIDE - 210.0, card.top() + 11.0),
        pos2(card.right() - CARD_SIDE + 6.0, card.top() + 35.0),
    );
    let mut side = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(corner)
            .layout(egui::Layout::right_to_left(egui::Align::Center)),
    );
    side.spacing_mut().item_spacing.x = 2.0;
    let later = tr!("Later", "Позже");
    if crate::ui::settings::tool(&mut side, later, at + 1 < periods.len(), Icon::Next).clicked() {
        *cx.period = periods[at + 1];
    }
    // As wide whatever it says: the arrows stay under the pointer.
    let (rect, _) = side.allocate_exact_size(vec2(140.0, 24.0), Sense::hover());
    let name = match periods[at] {
        Period::Last => tr!("The last 12 months", "Последние 12 месяцев").to_owned(),
        Period::Year(y) => y.to_string(),
    };
    side.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        name,
        FontId::proportional(font::NOTE),
        palette::text(),
    );
    let earlier = tr!("Earlier", "Раньше");
    if crate::ui::settings::tool(&mut side, earlier, at > 0, Icon::Prev).clicked() {
        *cx.period = periods[at - 1];
    }
}

/// The year as squares of days, a column a week, the stronger the more was
/// played; under the pointer the day's numbers and its album, to which a
/// click goes.
fn calendar(ui: &mut Ui, cx: &mut Cx<'_>, rect: Rect, id: Id) {
    let d = cx.d;
    let title = tr!("Listening calendar", "Календарь прослушиваний");
    let Some(since) = d.since else {
        let plot = card_frame(
            ui,
            rect,
            title,
            tr!("The log of the plays has begun", "Журнал прослушиваний начат"),
        );
        let text = tr!(
            "The days with music, the favourite hours and the album of each month will be here from the first track counted: after half of it or four minutes",
            "Дни с музыкой, любимые часы и альбомы месяцев появятся здесь с первым засчитанным треком: после его половины или четырёх минут"
        );
        empty(ui, plot, text);
        return;
    };
    let mut note = match d.busiest() {
        Some((day, most)) => {
            let day = day_name(day);
            let n = format::number(u64::from(most.plays));
            tr!(
                format!("Plays by day · the most on {day}: {n}"),
                format!("Прослушивания по дням · больше всего {day}: {n}")
            )
        }
        None => tr!("No plays then", "Прослушиваний тогда не было").to_owned(),
    };
    if since >= d.first {
        let day = day_name(since);
        note += &tr!(
            format!(" · the log is kept since {day}"),
            format!(" · журнал ведётся с {day}")
        );
    }
    let plot = card_frame(ui, rect, title, &note);
    chooser(ui, cx, rect);

    let (count, week) = weeks(d, plot.width());
    let lead = weekday(d.first);
    let grid = Rect::from_min_size(
        plot.min + vec2(DAYS_NAMES, MONTHS_NAMES),
        vec2(count as f32 * week, 7.0 * week),
    );
    let gap = if week >= 9.0 { 3.0 } else { 1.0 };
    let radius = if week >= 9.0 { 3.0 } else { 1.0 };
    let place = |i: usize| {
        let i = i + lead;
        let min = grid.min + vec2((i / 7) as f32, (i % 7) as f32) * week;
        Rect::from_min_size(min, Vec2::splat(week - gap))
    };
    let painter = ui.painter();
    let font = FontId::proportional(font::MARK);
    if week >= 8.0 {
        for (row, name) in weekday_short().iter().enumerate().step_by(2) {
            painter.text(
                pos2(plot.left(), grid.top() + (row as f32 + 0.5) * week - gap / 2.0),
                Align2::LEFT_CENTER,
                name,
                font.clone(),
                palette::text_weak(),
            );
        }
    }
    let top = busy(d);
    let mut free = plot.left();
    for (i, day) in d.days.iter().enumerate() {
        let at = d.first + i as i64;
        let (y, m, first) = civil(at);
        let cell = place(i);
        if first == 1 && cell.left() >= free {
            let g = painter.layout_no_wrap(
                month_word(y * 12 + m as i32 - 1, true),
                font.clone(),
                palette::text_weak(),
            );
            free = cell.left() + g.size().x + 6.0;
            if free - 6.0 <= rect.right() - 4.0 {
                painter.galley(pos2(cell.left(), plot.top()), g, palette::text_weak());
            }
        }
        // Not known (before the log) or yet to come: hardly there.
        let colour = if at < since || at > d.today {
            day_colour(0).gamma_multiply(0.35)
        } else {
            day_colour(level(day.plays, top))
        };
        painter.rect_filled(cell, radius, colour);
        if at == d.today {
            painter.rect_stroke(
                cell,
                radius,
                Stroke::new(1.0, palette::text()),
                StrokeKind::Outside,
            );
        }
    }

    // Less to more, under the calendar's right end.
    let y = grid.bottom() + 17.0;
    let g = painter.layout_no_wrap(
        tr!("more", "больше").to_owned(),
        font.clone(),
        palette::text_weak(),
    );
    let mut x = grid.right() - gap - g.size().x;
    painter.galley(pos2(x, y - g.size().y / 2.0), g, palette::text_weak());
    x -= 6.0;
    for step in (0..5).rev() {
        x -= 11.0;
        painter.rect_filled(
            Rect::from_min_size(pos2(x, y - 5.5), Vec2::splat(11.0)),
            3.0,
            day_colour(step),
        );
        x -= 3.0;
    }
    painter.text(
        pos2(x - 3.0, y),
        Align2::RIGHT_CENTER,
        tr!("less", "меньше"),
        font,
        palette::text_weak(),
    );

    let resp = ui.interact(grid, id, Sense::click());
    let Some(p) = resp.hover_pos() else {
        return;
    };
    let v = (p - grid.min) / week;
    let i = (v.x.max(0.0) as usize * 7 + (v.y.max(0.0) as usize).min(6)).wrapping_sub(lead);
    let Some(day) = d.days.get(i) else {
        return;
    };
    let at = d.first + i as i64;
    if at > d.today || at < since {
        return;
    }
    ui.painter().rect_stroke(
        place(i),
        radius,
        Stroke::new(1.5, palette::text_bright()),
        StrokeKind::Outside,
    );
    let album = day.album.as_ref();
    let mut resp = resp;
    if let Some(album) = album.and_then(|a| a.album) {
        resp = resp.on_hover_cursor(CursorIcon::PointingHand);
        if resp.clicked() {
            cx.go.to = Some(Go::Album(album));
        }
    }
    tip(&resp, |ui| {
        let name = weekday_names()[weekday(at)];
        ui.label(
            egui::RichText::new(format!("{}, {name}", day_name(at)))
                .color(palette::text_bright()),
        );
        if day.plays == 0 {
            ui.label(tr!("No plays", "Без музыки"));
            return;
        }
        ui.label(format!("{} · {}", plays(u64::from(day.plays)), span(day.ms)));
        if let Some(album) = album {
            ui.add_space(4.0);
            tip_album(ui, cx, album);
        }
    });
}

/// In a day's tip: the album heard most, with its cover.
fn tip_album(ui: &mut Ui, cx: &mut Cx<'_>, album: &Most) {
    const SIDE: f32 = 48.0;
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(SIDE), Sense::hover());
        let texture = album
            .album
            .and_then(|a| cx.covers.get(ui.ctx(), cx.library, &cx.library.albums[a as usize]));
        match texture {
            Some(texture) => {
                // Cut to its middle square.
                let size = texture.size_vec2();
                let part = Vec2::splat(size.min_elem()) / size.max(Vec2::splat(1.0));
                let uv = Rect::from_center_size(pos2(0.5, 0.5), part);
                ui.painter().add(
                    egui::epaint::RectShape::filled(rect, 4.0, Color32::WHITE)
                        .with_texture(texture.id(), uv),
                );
            }
            None => crate::ui::no_cover(ui.painter(), rect, 4.0),
        }
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            ui.label(egui::RichText::new(title(album)).color(palette::text_bright()));
            ui.label(artist_name(&album.artist));
            ui.label(
                egui::RichText::new(plays(u64::from(album.plays))).color(palette::text_weak()),
            );
        });
    });
}

/// The title of an album, or the word for none.
fn title(album: &Most) -> String {
    if album.title.trim().is_empty() {
        tr!("Unknown album", "Неизвестный альбом").to_owned()
    } else {
        album.title.trim().to_owned()
    }
}

/// The cover of an album of the log, or the place of one not in the
/// library.
fn cover_or_disc(ui: &Ui, atlas: &super::atlas::Atlas, album: Option<u32>, rect: Rect, radius: f32) {
    match album {
        Some(album) => cover(ui, atlas, album, rect, radius),
        None => {
            ui.painter().rect_filled(rect, radius, blank());
            icons::paint(
                ui.painter(),
                Icon::Disc,
                rect.center(),
                rect.width() * 0.4,
                palette::text_weak(),
                blank(),
            );
        }
    }
}

/// The album heard most in each month, its cover under the month's name.
fn months(ui: &mut Ui, cx: &mut Cx<'_>, rect: Rect, id: Id) {
    let d = cx.d;
    let plot = card_frame(
        ui,
        rect,
        tr!("Albums of the months", "Альбомы месяцев"),
        tr!(
            "Heard most in each month · a click goes to the album",
            "Чаще всего звучали в каждом месяце · щелчок — к альбому"
        ),
    );
    let (n, side) = months_fit(d.months.len(), plot.width());
    // Where not all fit, the last ones with music.
    let heard = d.months.iter().rposition(|m| m.plays > 0).map_or(0, |i| i + 1);
    let end = heard.max(n);
    let shown: &[Month] = &d.months[end - n..end];
    let albums: Vec<u32> = shown
        .iter()
        .filter_map(|m| m.album.as_ref()?.album)
        .collect();
    let p = &mut *cx.pictures;
    let atlas = held(
        &mut p.month_covers,
        ui,
        (cx.library, cx.covers, &p.dir),
        &albums,
        super::atlas::side_for(side * ui.ctx().pixels_per_point()),
    );
    let mut under = None;
    for (i, m) in shown.iter().enumerate() {
        let left = plot.left() + i as f32 * (side + MONTH_GAP);
        let whole = Rect::from_min_size(
            pos2(left, plot.top()),
            vec2(side, MONTH_HEAD + side + MONTH_TEXT),
        );
        let at = Rect::from_min_size(pos2(left, plot.top() + MONTH_HEAD), Vec2::splat(side));
        let resp = ui.interact(whole, id.with(i), Sense::click());
        let hovered = resp.hovered();
        // The year where it begins, and at the first.
        let name = if i == 0 || m.month.rem_euclid(12) == 0 {
            format!("{} {}", month_word(m.month, true), m.month.div_euclid(12))
        } else {
            month_word(m.month, false)
        };
        let line = |y: f32, text: String, colour: Color32| {
            let g = elided(
                ui.painter(),
                text,
                FontId::proportional(font::NOTE),
                colour,
                side,
            );
            ui.painter().galley(pos2(left, y), g, colour);
        };
        let Some(album) = &m.album else {
            line(plot.top(), name, palette::text_weak().gamma_multiply(0.6));
            ui.painter().rect_filled(at, 6.0, blank().gamma_multiply(0.35));
            continue;
        };
        line(plot.top(), name, palette::text_weak());
        cover_or_disc(ui, atlas, album.album, at, 6.0);
        if hovered {
            ui.painter().rect_stroke(
                at,
                6.0,
                Stroke::new(2.0, palette::accent()),
                StrokeKind::Outside,
            );
        }
        let bright = if hovered {
            palette::text_bright()
        } else {
            palette::text()
        };
        line(at.bottom() + 6.0, title(album), bright);
        line(at.bottom() + 22.0, artist_name(&album.artist), palette::text_weak());
        let mut resp = resp;
        if let Some(a) = album.album {
            resp = resp.on_hover_cursor(CursorIcon::PointingHand);
            if resp.clicked() {
                cx.go.to = Some(Go::Album(a));
            }
        }
        if hovered {
            let small = album
                .album
                .and_then(|a| atlas.cover(ui.ctx(), a))
                .map(|(uv, _)| (atlas.id(), uv));
            under = Some((resp, m, album, small));
        }
    }
    if let Some((resp, m, album, small)) = under {
        tip(&resp, |ui| {
            match album.album {
                Some(a) => album_tip(ui, cx, a, small),
                None => {
                    ui.label(egui::RichText::new(title(album)).color(palette::text_bright()));
                    ui.label(artist_name(&album.artist));
                }
            }
            ui.add_space(4.0);
            let (month, n, all) = (
                month_name(m.month),
                format::number(u64::from(album.plays)),
                plays(u64::from(m.plays)),
            );
            ui.label(tr!(
                format!("{month}: {n} of {all}"),
                format!("{month}: {n} из {all}")
            ));
        });
    }
}

/// The hours of the day as a dial of petals, midnight at the top, and the
/// days of the week as bars beside it.
fn hours(ui: &mut Ui, d: &Diary, rect: Rect, id: Id) {
    let peak = (0..24).rev().max_by_key(|&h| d.hours[h]).unwrap_or(0);
    let day = (0..7).rev().max_by_key(|&w| d.weekdays[w]).unwrap_or(0);
    let on = tr!(
        [
            "Mondays",
            "Tuesdays",
            "Wednesdays",
            "Thursdays",
            "Fridays",
            "Saturdays",
            "Sundays"
        ],
        [
            "понедельникам",
            "вторникам",
            "средам",
            "четвергам",
            "пятницам",
            "субботам",
            "воскресеньям"
        ]
    )[day];
    let to = (peak + 1) % 24;
    let note = tr!(
        format!("Mostly from {peak}:00 to {to}:00 and on {on}"),
        format!("Чаще всего с {peak}:00 до {to}:00 и по {on}")
    );
    let plot = card_frame(
        ui,
        rect,
        tr!("When the music plays", "Когда звучит музыка"),
        &note,
    );
    let painter = ui.painter();
    let mark = FontId::proportional(font::MARK);
    let side = plot.height().min(plot.width() * 0.52);
    let c = pos2(plot.left() + side / 2.0, plot.center().y);
    // The numbers of the dial are round it.
    let outer = side / 2.0 - 15.0;
    let inner = outer * 0.4;
    let slot = TAU / 24.0;
    let dial = ui.interact(
        Rect::from_center_size(c, Vec2::splat(outer * 2.0)),
        id,
        Sense::hover(),
    );
    let under = dial.hover_pos().and_then(|p| {
        let v = p - c;
        (inner..=outer).contains(&v.length()).then(|| {
            let a = (v.y.atan2(v.x) + FRAC_PI_2).rem_euclid(TAU);
            ((a / slot) as usize).min(23)
        })
    });
    let petal = |hour: usize, to: f32, colour: Color32| {
        // The gap between two is as wide near the centre as at the edge.
        let half = |r: f32| slot / 2.0 - 1.2 / r;
        let middle = (hour as f32 + 0.5) * slot - FRAC_PI_2;
        let at = |r: f32, a: f32| c + r * Vec2::angled(middle + a);
        const STEPS: usize = 4;
        let arc = |r: f32| {
            (0..=STEPS).map(move |k| (r, half(r) * (2.0 * k as f32 / STEPS as f32 - 1.0)))
        };
        // A strip of convex quads: a petal's inner edge is hollow.
        let (low, high): (Vec<_>, Vec<_>) = (arc(inner).collect(), arc(to).collect());
        let mut mesh = egui::Mesh::default();
        let mut edge: Vec<Pos2> = high.iter().map(|&(r, a)| at(r, a)).collect();
        for (k, (&(r0, a0), &(r1, a1))) in low.iter().zip(&high).enumerate() {
            mesh.colored_vertex(at(r0, a0), colour);
            mesh.colored_vertex(at(r1, a1), colour);
            if k > 0 {
                let j = 2 * k as u32;
                mesh.add_triangle(j - 2, j - 1, j);
                mesh.add_triangle(j - 1, j + 1, j);
            }
        }
        painter.add(mesh);
        // Its edge smoothed: a mesh is drawn as it is.
        edge.extend(low.iter().rev().map(|&(r, a)| at(r, a)));
        painter.add(Shape::closed_line(edge, Stroke::new(1.0, colour)));
    };
    let top = d.hours.iter().copied().max().unwrap_or(0).max(1);
    for (hour, &n) in d.hours.iter().enumerate() {
        let hovered = under == Some(hour);
        let ground = day_colour(0).gamma_multiply(if hovered { 0.9 } else { 0.45 });
        petal(hour, outer, ground);
        if n > 0 {
            let to = inner + (outer - inner) * (n as f32 / top as f32).max(0.04);
            let colour = if hovered {
                palette::accent_hover()
            } else {
                palette::accent()
            };
            petal(hour, to, colour);
        }
    }
    for hour in [0, 6, 12, 18] {
        let way = Vec2::angled(hour as f32 * slot - FRAC_PI_2);
        painter.text(
            c + way * (outer + 9.0),
            Align2::CENTER_CENTER,
            hour.to_string(),
            mark.clone(),
            palette::text_weak(),
        );
    }
    let shown = under.unwrap_or(peak);
    painter.text(
        c,
        Align2::CENTER_CENTER,
        format!("{shown}:00"),
        FontId::proportional((inner * 0.52).clamp(11.0, 18.0)),
        palette::text_bright(),
    );
    let all = u64::from(d.plays);
    if let Some(hour) = under {
        let n = u64::from(d.hours[hour]);
        tip(&dial, |ui| {
            ui.label(format!(
                "{hour}:00–{}:00\n{} · {}",
                (hour + 1) % 24,
                plays(n),
                format::percent(n, all)
            ));
        });
    }

    let left = c.x + side / 2.0 + 20.0;
    let row_h = (plot.height() / 7.0).min(27.0);
    let from = plot.center().y - row_h * 3.5;
    let bar_left = left + 34.0;
    let room = (plot.right() - 40.0 - bar_left).max(10.0);
    let top = d.weekdays.iter().copied().max().unwrap_or(0).max(1);
    for (w, &n) in d.weekdays.iter().enumerate() {
        let row = Rect::from_min_max(
            pos2(left, from + w as f32 * row_h),
            pos2(plot.right(), from + (w + 1) as f32 * row_h),
        );
        let area = row.expand2(vec2(6.0, 0.0));
        // Not `id.with(w)`: the dial's own tip is `id.with(0)`.
        let resp = ui.interact(area, id.with(("day", w)), Sense::hover());
        let hovered = resp.hovered();
        if hovered {
            painter.rect_filled(area, 5.0, hover_band());
        }
        let y = row.center().y;
        let (ink, fill) = if hovered {
            (palette::text(), palette::accent_hover())
        } else {
            (palette::text_weak(), palette::accent())
        };
        let text = FontId::proportional(font::NOTE);
        painter.text(
            pos2(left, y),
            Align2::LEFT_CENTER,
            weekday_short()[w],
            text.clone(),
            palette::text(),
        );
        let wide = if n == 0 {
            0.0
        } else {
            (n as f32 / top as f32 * room).max(3.0)
        };
        let bar = Rect::from_min_size(pos2(bar_left, y - 5.0), vec2(wide, 10.0));
        painter.rect_filled(bar, CornerRadius::same((wide / 2.0).min(4.0) as u8), fill);
        painter.text(
            pos2(bar.right() + 6.0, y),
            Align2::LEFT_CENTER,
            format::number(u64::from(n)),
            text,
            ink,
        );
        tip(&resp, |ui| {
            let name = weekday_names()[w];
            let n = u64::from(n);
            ui.label(format!("{name}\n{} · {}", plays(n), format::percent(n, all)));
        });
    }
}

/// The year summed up: its numbers, and the album, the artist and the
/// track heard most.
fn totals(ui: &mut Ui, cx: &mut Cx<'_>, rect: Rect, id: Id) {
    let d = cx.d;
    let title = match *cx.period {
        Period::Last => tr!("The 12 months", "Итоги 12 месяцев").to_owned(),
        Period::Year(y) => tr!(format!("The year {y}"), format!("Итоги {y} года")),
    };
    let plot = card_frame(
        ui,
        rect,
        &title,
        tr!(
            "Heard most · a click goes to it",
            "Что звучало чаще всего · щелчок ведёт к нему"
        ),
    );
    let painter = ui.painter();
    let days = counted_apart(
        u64::from(d.active),
        ["day with music", "days with music"],
        ["день с музыкой", "дня с музыкой", "дней с музыкой"],
    );
    let counted = d.counted_days();
    let numbers = [
        counted_apart(
            u64::from(d.plays),
            ["play", "plays"],
            ["прослушивание", "прослушивания", "прослушиваний"],
        ),
        (span(d.ms), tr!("of music", "музыки").to_owned()),
        days,
        counted_apart(
            u64::from(d.streak),
            ["day in a row", "days in a row"],
            ["день подряд", "дня подряд", "дней подряд"],
        ),
    ];
    let tips = [
        None,
        None,
        Some(tr!(
            format!("Of {counted} in the log"),
            format!("Из {counted} в журнале")
        )),
        Some(tr!("The longest run of days with music", "Самая длинная череда дней с музыкой").to_owned()),
    ];
    let step = plot.width() / numbers.len() as f32;
    for (i, ((value, name), about)) in numbers.iter().zip(tips).enumerate() {
        let at = Rect::from_min_size(
            pos2(plot.left() + i as f32 * step, plot.top()),
            vec2(step, NUMBERS - 10.0),
        );
        for (y, text, size, colour) in [
            (0.0, value, 19.0, palette::text_bright()),
            (25.0, name, font::MARK, palette::text_weak()),
        ] {
            let mut g = elided(painter, text.clone(), FontId::proportional(size), colour, step - 6.0);
            if g.elided {
                // Smaller before it is cut.
                g = elided(painter, text.clone(), FontId::proportional(size * 0.8), colour, step - 4.0);
            }
            painter.galley(at.min + vec2(0.0, y), g, colour);
        }
        if let Some(about) = about {
            let resp = ui.interact(at, id.with(("number", i)), Sense::hover());
            tip(&resp, |ui| {
                ui.label(about);
            });
        }
    }

    let best: Vec<(&str, &Most, Option<Go>)> = [
        (tr!("Album", "Альбом"), &d.album),
        (tr!("Artist", "Исполнитель"), &d.artist),
        (tr!("Track", "Трек"), &d.track),
    ]
    .into_iter()
    .enumerate()
    .filter_map(|(i, (what, most))| {
        let most = most.as_ref()?;
        let go = most.album.map(|a| match (i, most.track) {
            (1, _) => Go::Artist(a),
            (2, Some(t)) => Go::Track(a, t),
            _ => Go::Album(a),
        });
        Some((what, most, go))
    })
    .collect();
    let albums: Vec<u32> = best.iter().filter_map(|(_, m, _)| m.album).collect();
    let p = &mut *cx.pictures;
    let atlas = held(
        &mut p.best_covers,
        ui,
        (cx.library, cx.covers, &p.dir),
        &albums,
        super::atlas::side_for(BEST_COVER * ui.ctx().pixels_per_point()),
    );
    let row_h = (plot.height() - NUMBERS) / 3.0;
    let mut to = None;
    for (i, (what, most, go)) in best.iter().enumerate() {
        let row = Rect::from_min_size(
            pos2(plot.left(), plot.top() + NUMBERS + i as f32 * row_h),
            vec2(plot.width(), row_h),
        );
        let area = row.expand2(vec2(8.0, 0.0));
        let resp = ui.interact(area, id.with(i), Sense::click());
        if go.is_some() && resp.hovered() {
            painter.rect_filled(area, 5.0, hover_band());
        }
        let y = row.center().y;
        let at = Rect::from_min_size(
            pos2(row.left(), y - BEST_COVER / 2.0),
            Vec2::splat(BEST_COVER),
        );
        cover_or_disc(ui, atlas, most.album, at, 5.0);
        let left = at.right() + 12.0;
        let name = if i == 0 {
            self::title(most)
        } else if i == 1 {
            artist_name(&most.title)
        } else {
            most.title.trim().to_owned()
        };
        let mut note = format!("{what} · {}", plays(u64::from(most.plays)));
        if i != 1 {
            note = format!("{note} · {}", artist_name(&most.artist));
        }
        for (dy, text, size, colour) in [
            (-17.0, name, font::HEAD, palette::text_bright()),
            (3.0, note, font::NOTE, palette::text_weak()),
        ] {
            let g = elided(
                painter,
                text,
                FontId::proportional(size),
                colour,
                row.right() - left,
            );
            painter.galley(pos2(left, y + dy), g, colour);
        }
        if let Some(go) = go {
            if resp.clicked() {
                to = Some(*go);
            }
            resp.on_hover_cursor(CursorIcon::PointingHand);
        }
    }
    if to.is_some() {
        cx.go.to = to;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::covers::Covers;
    use crate::library::diary::Diary;
    use crate::library::history::Play;
    use crate::library::stats::Stats;
    use crate::library::summary::{Summary, days_of};
    use crate::library::{Library, Track};
    use crate::ui::statistics::walls::Pictures;
    use crate::ui::statistics::{GAP, Going};

    /// The cards drawn one under another with the pointer led over all of
    /// them (two ids alike stop egui there), a click on a day, on a month's
    /// album and on the arrow to the year before.
    #[test]
    fn the_cards_answer_the_pointer() {
        let track = |album: &str| Track {
            path: format!(r"Z:\none\{album}\1.mp3").into(),
            title: format!("{album}'s"),
            artist: "A".into(),
            album: album.into(),
            ..Track::default()
        };
        let library = Library::new(vec![track("One"), track("Two")]);
        let play = |album: &str, day: i64| Play {
            at: day as u64 * 86_400 + 40_000,
            path: format!(r"Z:\none\{album}\1.mp3").into(),
            ..Play::default()
        };
        let today = days_of(2026, 12, 28);
        let gone = Play {
            title: "Gone".into(),
            album: "Three".into(),
            ..play("Three", today - 40)
        };
        let log = [play("One", days_of(2025, 5, 5)), gone, play("Two", today - 1), play("One", today)];
        let s = Summary::of(&library, &Stats::default(), 1_798_365_600);
        const WIDTH: f32 = 1016.0;
        let mut renderer = crate::ui::raster::Renderer::new(1.0);
        let mut covers = Covers::new(&renderer.ctx);
        let mut pictures = Pictures::new(None);
        pictures.follow(&library, &s, 0);
        let mut period = Period::Last;
        let mut frame = |events: Vec<egui::Event>, period: &mut Period| {
            let d = Diary::of(&library, &log, *period, today);
            let mut places = Vec::new();
            let mut y = 0.0;
            for (kind, wide, height) in cards(&d, WIDTH - 2.0 * CARD_SIDE) {
                let width = if wide { WIDTH } else { (WIDTH - GAP) / 2.0 };
                places.push((kind, Rect::from_min_size(pos2(0.0, y), vec2(width, height))));
                y += height + GAP;
            }
            let mut cx = Cx {
                s: &s,
                library: &library,
                families: &Default::default(),
                now: 0,
                pictures: &mut pictures,
                covers: &mut covers,
                heard: &mut false,
                d: &d,
                period,
                go: Going { to: None },
            };
            let whole = Rect::from_min_size(Pos2::ZERO, vec2(WIDTH, y));
            renderer.events = events;
            renderer.frame_ui(whole, Color32::BLACK, |ui| {
                for &(kind, rect) in &places {
                    draw(ui, &mut cx, kind, rect, Id::new("card").with(kind));
                }
            });
            (places, cx.go.to)
        };
        let (places, _) = frame(Vec::new(), &mut period);
        let kinds: Vec<Kind> = places.iter().map(|(k, _)| *k).collect();
        assert_eq!(kinds, [Kind::Calendar, Kind::Months, Kind::Hours, Kind::Totals]);
        for (_, rect) in &places {
            for v in [0.1, 0.35, 0.5, 0.7, 0.9] {
                for u in [0.05, 0.2, 0.3, 0.6, 0.95] {
                    let at = rect.lerp_inside(vec2(u, v));
                    frame(vec![egui::Event::PointerMoved(at)], &mut period);
                }
            }
        }
        let mut click = |at: Pos2, period: &mut Period| {
            let mut to = None;
            let button = |pressed| egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            for events in [vec![egui::Event::PointerMoved(at)], vec![button(true)], vec![button(false)]] {
                to = to.or(frame(events, period).1);
            }
            to.map(|go| match go {
                Go::Album(a) => library.albums[a as usize].title.clone(),
                _ => panic!("not an album"),
            })
        };
        // Yesterday, a Sunday: the last row of the last week but one.
        let (count, week) = {
            let d = Diary::of(&library, &log, Period::Last, today);
            weeks(&d, WIDTH - 2.0 * CARD_SIDE)
        };
        let grid = pos2(CARD_SIDE + DAYS_NAMES, super::super::CARD_HEAD + 4.0 + MONTHS_NAMES);
        let day = |column: usize, row: f32| grid + vec2(column as f32 + 0.4, row + 0.4) * week;
        assert_eq!(click(day(count - 2, 6.0), &mut period).as_deref(), Some("Two"));
        assert_eq!(click(day(count - 1, 0.0), &mut period).as_deref(), Some("One"));
        // To come, and before that without music.
        assert_eq!(click(day(count - 1, 2.0), &mut period), None);
        assert_eq!(click(day(count - 3, 2.0), &mut period), None);
        // November's album is not in the library any more; December's is.
        let months = places[1].1;
        assert_eq!(click(months.right_center() - vec2(110.0, 0.0), &mut period), None);
        assert_eq!(click(months.right_center() - vec2(50.0, 0.0), &mut period).as_deref(), Some("One"));
        // The arrow to the left, twice.
        let arrow = pos2(WIDTH - CARD_SIDE + 6.0 - 2.0 * 26.0 - 140.0, 23.0);
        click(arrow, &mut period);
        assert_eq!(period, Period::Year(2026));
        click(arrow, &mut period);
        assert_eq!(period, Period::Year(2025));
        click(arrow, &mut period);
        assert_eq!(period, Period::Year(2025));
    }

    #[test]
    fn a_day_is_as_strong_as_it_was_busy() {
        assert_eq!(level(0, 20), 0);
        assert_eq!(level(1, 20), 1);
        assert_eq!(level(11, 20), 3);
        assert_eq!(level(20, 20), 4);
        assert_eq!(level(90, 20), 4);
        // One wild day among many does not fade the others.
        let mut d = Diary::default();
        for n in std::iter::repeat_n(10, 60).chain([500]) {
            d.days.push(crate::library::diary::Day {
                plays: n,
                ..Default::default()
            });
        }
        assert_eq!(busy(&d), 10);
    }

    #[test]
    fn months_fit_their_card() {
        for width in [200.0, 420.0, 980.0] {
            for n in 1..=12 {
                let (shown, side) = months_fit(n, width);
                assert!((1..=n).contains(&shown));
                let wide = shown as f32 * (side + MONTH_GAP) - MONTH_GAP;
                assert!(wide <= width + 0.1 && side >= MONTH_LEAST - 0.1, "{width} {n}: {side}");
            }
        }
        assert_eq!(months_fit(12, 980.0).0, 12);
    }
}
