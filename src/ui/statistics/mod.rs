//! The library's statistics: a window over the library. On top the headline
//! (how much music there is, over a slanted wall of its covers), under it
//! the tiles of the listening (plays, time heard, albums heard, the
//! artist heard most) and the cards, in two columns (one in a narrow
//! window) or across: the albums by year piled up of their covers, the
//! tracks and artists played most, the year's listening from the log of
//! the plays (a calendar, the months' albums, the hours, the year summed up), a shelf of albums not heard yet, the
//! artists by their tracks, the genres as a map, the formats as a
//! ring, the bit and sample rates as strips, growth, lengths, the last
//! plays, ratings and tags. Every mark shows its numbers under the pointer; a
//! click on an album, an artist or a track goes to it in the library
//! (`LibraryAction::GoTo`) and closes the window.
//!
//! `walls` draws what is made of covers (`atlas`: many small ones in a
//! texture), `charts` the plain charts, `listening` the log's cards. The numbers are
//! `library::summary`'s, worked out again only when the library or the
//! plays changed. Marks are the accent, stronger for more; the formats
//! alone are categorical, a fixed colour per format from the dataviz
//! skill's reference palette, with their legend.

mod atlas;
mod charts;
mod listening;
mod walls;

use crate::ui::font;
use std::time::{Duration, Instant};

use egui::{Align2, Color32, FontId, Id, Margin, Rect, Sense, Stroke, Ui, Vec2, pos2, vec2};

use self::charts::{
    Column, Group, Meter, Patch, Row, STRIP, Seg, columns, donut, empty, growth, hbars, legend, meters,
    step_colour, strip, treemap,
};
use self::walls::{Headline, Item, LIST_ROW, Pictures, Piles};
use super::icons::{self, Icon};
use super::library::LibraryAction;
use crate::format;
use crate::i18n::{Lang, lang, ru_plural};
use crate::library::covers::Covers;
use crate::library::diary::{Diary, Period};
use crate::library::genres::{Family, Own};
use crate::library::stats::Stats;
use crate::library::summary::{self, BITRATE_LOSSLESS, Summary};
use crate::library::{AlbumId, Library, TrackId};
use crate::palette;

/// The window's size when the program's window holds it.
const SIZE: Vec2 = vec2(1060.0, 780.0);
const RADIUS: u8 = 10;
/// The header's height and the content's margins.
const HEADER: f32 = 64.0;
const PAD: f32 = 22.0;
/// Between the tiles and the cards.
const GAP: f32 = 14.0;
const TILE: f32 = 92.0;
/// A card's title and note over its chart.
const CARD_HEAD: f32 = 62.0;
/// Beside a card's chart.
const CARD_SIDE: f32 = 18.0;
/// A bar's row at most.
const ROW: f32 = 26.0;
/// Two columns of cards from this width.
const TWO_COLUMNS: f32 = 720.0;
/// The headline's height, and a card's round its chart, over and under it.
const HERO: f32 = 218.0;
const CARD_ROUND: f32 = CARD_HEAD + 4.0 + 16.0;
/// The genres on their map at most, and the least of a patch in square
/// points: smaller ones are shown as one.
const GENRES: usize = 28;
const LEAST_PATCH: f32 = 1100.0;
/// The share of a card's width for the labels of its bars.
const LABELS: f32 = 0.36;

#[derive(Default)]
pub struct StatisticsView {
    pub open: bool,
    /// Opened this frame: the key that opened it must not close it.
    fresh: bool,
    /// The numbers, of (library generation, plays revision).
    summary: Option<(u64, u64, Summary)>,
    /// The listening of the period chosen, of (library generation, plays
    /// revision, period, today).
    diary: Option<((u64, u64, Period, i64), Diary)>,
    period: Period,
    /// When they were worked out (Unix seconds).
    now: u64,
    /// The covers shown; gone with the window.
    pictures: Option<Pictures>,
    /// The years' albums not heard dimmed.
    heard: bool,
    /// The CUE sheets' image formats read, and the library generation
    /// they were read in (`summary::SheetFormats`).
    sheet_formats: (u64, summary::SheetFormats),
    took: Duration,
    /// Scrolled to this offset at start (`METALAMP_STATISTICS=<offset>`).
    scroll: Option<f32>,
}

/// Where a click takes the library.
#[derive(Clone, Copy)]
enum Go {
    Artist(AlbumId),
    Album(AlbumId),
    Track(AlbumId, TrackId),
    /// A genre, by its place in `Summary::genres`.
    Genre(usize),
}

/// What the cards are drawn from, and what they change.
struct Cx<'a> {
    s: &'a Summary,
    library: &'a Library,
    /// The user's own families of the genres.
    families: &'a Own,
    now: u64,
    pictures: &'a mut Pictures,
    covers: &'a mut Covers,
    heard: &'a mut bool,
    d: &'a Diary,
    period: &'a mut Period,
    go: Going,
}

/// Where the row clicked leads.
struct Going {
    to: Option<Go>,
}

impl Go {
    fn action(self, s: &Summary) -> LibraryAction {
        match self {
            Go::Genre(i) => LibraryAction::GoToGenre(s.genres[i].0.clone()),
            Go::Artist(album) => LibraryAction::GoTo {
                album,
                track: None,
                to_album: false,
            },
            Go::Album(album) => LibraryAction::GoTo {
                album,
                track: None,
                to_album: true,
            },
            Go::Track(album, track) => LibraryAction::GoTo {
                album,
                track: Some(track),
                to_album: true,
            },
        }
    }
}

impl StatisticsView {
    /// Open at start with `METALAMP_STATISTICS=<scroll offset>` (GUI
    /// checks: `0` the top).
    pub fn from_env() -> StatisticsView {
        let wanted = std::env::var("METALAMP_STATISTICS").ok();
        StatisticsView {
            open: wanted.is_some(),
            scroll: wanted.and_then(|w| w.trim().parse().ok()),
            ..StatisticsView::default()
        }
    }

    pub fn toggle(&mut self) {
        self.open = !self.open;
        self.fresh = self.open;
    }

    /// Draws the window while it is open; closed by the cross, Esc, Enter
    /// or a click outside. A click on an artist or a track closes it and
    /// returns where to go.
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        library: &Library,
        stats: &Stats,
        families: &Own,
        covers: &mut Covers,
    ) -> Option<LibraryAction> {
        if !self.open {
            self.pictures = None;
            return None;
        }
        let fresh = std::mem::take(&mut self.fresh);
        let key = (library.generation, stats.revision);
        if self
            .summary
            .as_ref()
            .is_none_or(|(g, r, _)| (*g, *r) != key)
        {
            let start = Instant::now();
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs());
            if self.sheet_formats.0 != key.0 {
                self.sheet_formats = (key.0, summary::SheetFormats::new());
            }
            let sheets = &mut self.sheet_formats.1;
            self.summary = Some((key.0, key.1, Summary::of_with(library, stats, now, sheets)));
            self.took = start.elapsed();
            self.now = now;
            log::debug!("library statistics in {:?}", self.took);
        }
        let summary = &self.summary.as_ref().expect("set above").2;
        let today = today();
        let of = (key.0, key.1, self.period, today);
        if self.diary.as_ref().is_none_or(|(d, _)| *d != of) {
            // The log is read from the disk the first time.
            let plays = stats.history.plays();
            self.diary = Some((of, Diary::of(library, plays, self.period, today)));
        }
        let diary = &self.diary.as_ref().expect("set above").1;
        // Over the first frames: the first ones do not know the content's
        // height yet, to which the offset is held.
        let scroll = self.scroll.filter(|_| ctx.cumulative_frame_nr() < 20);
        let pictures = self
            .pictures
            .get_or_insert_with(|| Pictures::new(crate::library::covers::thumbs_dir()));
        pictures.follow(library, summary, self.now / 86_400);
        let mut cx = Cx {
            s: summary,
            library,
            families,
            now: self.now,
            pictures,
            covers,
            heard: &mut self.heard,
            d: diary,
            period: &mut self.period,
            go: Going { to: None },
        };
        let mut close = false;
        let modal = egui::Modal::new(Id::new("statistics"))
            .frame(
                egui::Frame::popup(&ctx.style_of(egui::Theme::Dark))
                    .fill(palette::panel_bg())
                    .corner_radius(RADIUS)
                    .inner_margin(Margin::ZERO),
            )
            .show(ctx, |ui| {
                close = page(ui, &mut cx, self.took, scroll);
            });
        close |= !fresh
            && (modal.backdrop_response.clicked()
                || !egui::Popup::is_any_open(ctx)
                    && ctx.input_mut(|i| {
                        i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)
                            || i.consume_key(egui::Modifiers::NONE, egui::Key::Enter)
                    }));
        let to = cx.go.to.map(|go| go.action(summary));
        if close || to.is_some() {
            self.open = false;
            self.pictures = None;
        }
        to
    }
}

/// The local day, counted from 1970-01-01.
fn today() -> i64 {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let play = crate::library::history::Play {
        at: now,
        zone: crate::win::local_zone(now),
        ..Default::default()
    };
    play.day()
}

/// The window: the header with the cross, the cards in a scroll area.
/// True when the cross was clicked.
fn page(
    ui: &mut Ui,
    cx: &mut Cx<'_>,
    took: Duration,
    scroll: Option<f32>,
) -> bool {
    let size = super::modal_size(ui.ctx(), SIZE, 12.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let header = Rect::from_min_size(rect.min, vec2(rect.width(), HEADER));
    {
        let painter = ui.painter();
        let accent = palette::accent();
        let badge = Rect::from_center_size(
            pos2(header.left() + PAD + 17.0, header.center().y),
            Vec2::splat(34.0),
        );
        painter.rect_filled(badge, 9.0, accent.gamma_multiply(0.16));
        icons::paint(
            painter,
            Icon::Chart,
            badge.center(),
            18.0,
            accent,
            palette::panel_bg(),
        );
        let x = badge.right() + 12.0;
        painter.text(
            pos2(x, header.center().y - 1.0),
            Align2::LEFT_BOTTOM,
            tr!("Library statistics", "Статистика библиотеки"),
            FontId::proportional(18.0),
            palette::text_bright(),
        );
        let note = tr!(
            format!(
                "The whole library · worked out in {}",
                format::millis_in(Lang::En, took.as_secs_f64())
            ),
            format!(
                "Вся библиотека · подсчитано за {}",
                format::millis_in(Lang::Ru, took.as_secs_f64())
            )
        );
        painter.text(
            pos2(x, header.center().y + 3.0),
            Align2::LEFT_TOP,
            note,
            FontId::proportional(font::NOTE),
            palette::text_weak(),
        );
        painter.hline(
            rect.x_range(),
            header.bottom() - 0.5,
            Stroke::new(1.0, palette::line()),
        );
    }
    let corner = Rect::from_min_size(
        pos2(header.right() - PAD - 20.0, header.center().y - 12.0),
        vec2(24.0, 24.0),
    );
    let closed = super::close_cross(&mut ui.new_child(egui::UiBuilder::new().max_rect(corner)));

    let body = Rect::from_min_max(pos2(rect.left(), header.bottom()), rect.max);
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(body)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    let mut area = egui::ScrollArea::vertical().auto_shrink([false, false]);
    if let Some(y) = scroll {
        area = area.vertical_scroll_offset(y);
    }
    area.show(&mut child, |ui| {
        egui::Frame::NONE
            .inner_margin(Margin::symmetric(PAD as i8, 18))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                content(ui, cx);
            });
    });
    closed
}

/// The headline, the tiles and the cards, laid out in the content's width.
fn content(ui: &mut Ui, cx: &mut Cx<'_>) {
    let s = cx.s;
    if s.tracks == 0 {
        ui.add_space(80.0);
        ui.vertical_centered(|ui| {
            ui.label(
                egui::RichText::new(tr!("The library is empty", "Библиотека пуста"))
                    .size(16.0)
                    .color(palette::text_weak()),
            );
        });
        ui.add_space(80.0);
        return;
    }
    let width = ui.available_width();
    ui.spacing_mut().item_spacing.y = 0.0;
    let (rect, _) = ui.allocate_exact_size(vec2(width, HERO), Sense::hover());
    if ui.is_rect_visible(rect) {
        let text = headline(s, cx.now);
        walls::hero(ui, cx, rect, &text);
    }
    ui.add_space(GAP);
    tiles(ui, s);
    ui.add_space(GAP);
    let two = width >= TWO_COLUMNS;
    let cards = cards(s, cx.d, width);
    let mut i = 0;
    while i < cards.len() {
        let card = cards[i];
        let pair = two && !card.wide && cards.get(i + 1).is_some_and(|c| !c.wide);
        let height = if pair {
            card.height.max(cards[i + 1].height)
        } else {
            card.height
        };
        let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
        // Out of sight, nothing is laid out for it.
        let seen = ui.is_rect_visible(rect);
        if pair {
            let half = (width - GAP) / 2.0;
            let left = Rect::from_min_size(rect.min, vec2(half, height));
            let right =
                Rect::from_min_size(pos2(rect.right() - half, rect.top()), vec2(half, height));
            if seen {
                draw(ui, cx, card.kind, left);
                draw(ui, cx, cards[i + 1].kind, right);
            }
            i += 2;
        } else {
            if seen {
                draw(ui, cx, card.kind, rect);
            }
            i += 1;
        }
        ui.add_space(GAP);
    }
}

/// The headline's words: the length of all the music, until when it would
/// play from `now`, and the library's numbers.
fn headline(s: &Summary, now: u64) -> Headline {
    let (year, month, day) = crate::win::local_date(now + s.length_ms / 1000);
    let until = date_name(year, month, day);
    let number = counted_apart;
    Headline {
        over: tr!("In your library", "В вашей библиотеке").to_owned(),
        length: tr!(
            format!("{} of music", long_span(s.length_ms)),
            format!("{} музыки", long_span(s.length_ms))
        ),
        under: tr!(
            format!("Started now, it would play without a break until {until}"),
            format!("Если включить сейчас, без остановки хватит до {until}")
        ),
        numbers: vec![
            number(s.tracks, ["track", "tracks"], ["трек", "трека", "треков"]),
            number(
                s.albums,
                ["album", "albums"],
                ["альбом", "альбома", "альбомов"],
            ),
            number(
                s.artists,
                ["artist", "artists"],
                ["исполнитель", "исполнителя", "исполнителей"],
            ),
            number(
                s.genres.len() as u64,
                ["genre", "genres"],
                ["жанр", "жанра", "жанров"],
            ),
            (
                format::size(s.bytes),
                tr!("on the disk", "на диске").to_owned(),
            ),
        ],
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Kind {
    Years,
    TopTracks,
    PlayedArtists,
    // From the log of the plays (`listening`).
    Calendar,
    Months,
    Hours,
    Totals,
    Unheard,
    Artists,
    Genres,
    Formats,
    Quality,
    Lengths,
    Added,
    Recency,
    Ratings,
    Tags,
}

#[derive(Clone, Copy)]
struct Card {
    kind: Kind,
    /// Across the whole width.
    wide: bool,
    height: f32,
}

/// The cards the numbers fill, in their order (pairs side by side, of
/// about one height), in a page `width` points wide.
fn cards(s: &Summary, d: &Diary, width: f32) -> Vec<Card> {
    let card = |kind, height| Card {
        kind,
        wide: false,
        height,
    };
    let across = |kind, height| Card {
        kind,
        wide: true,
        height,
    };
    let rows = |n: usize| CARD_ROUND + n.max(1) as f32 * ROW;
    let list = |n: usize| CARD_ROUND + n.max(1) as f32 * LIST_ROW;
    let inner = width - 2.0 * CARD_SIDE;
    let mut out = Vec::new();
    if !s.years.is_empty() {
        let height = Piles::for_years(s, inner).map_or(190.0, Piles::height);
        out.push(across(Kind::Years, CARD_ROUND + height));
    }
    if s.played_artists.is_empty() {
        out.push(across(Kind::TopTracks, 170.0));
    } else {
        out.push(card(Kind::TopTracks, list(s.top_tracks.len())));
        out.push(card(Kind::PlayedArtists, list(s.played_artists.len())));
    }
    out.extend(
        listening::cards(d, inner)
            .into_iter()
            .map(|(kind, wide, height)| Card { kind, wide, height }),
    );
    if s.album_plays.contains(&0) {
        out.push(across(
            Kind::Unheard,
            CARD_ROUND + walls::shelf_height(inner),
        ));
    }
    out.push(card(Kind::Artists, list(s.top_artists.len())));
    if !s.genres.is_empty() {
        out.push(card(Kind::Genres, 340.0));
    }
    out.push(card(Kind::Formats, 270.0));
    out.push(card(Kind::Quality, 270.0));
    if s.added.len() >= 2 {
        out.push(across(Kind::Added, 270.0));
    }
    out.push(card(Kind::Lengths, 270.0));
    if s.played > 0 {
        out.push(card(Kind::Recency, 270.0));
    }
    out.push(card(Kind::Ratings, rows(5)));
    out.push(card(Kind::Tags, rows(5)));
    out
}

/// A count and its word apart.
fn counted_apart(n: u64, en: [&str; 2], ru: [&str; 3]) -> (String, String) {
    let word = match lang() {
        Lang::En => en[usize::from(n != 1)],
        Lang::Ru => ru_plural(n, ru[0], ru[1], ru[2]),
    };
    (format::number(n), word.to_owned())
}

/// A count with its word: `4,942 tracks` / `4 942 трека`.
fn counted(n: u64, en: [&str; 2], ru: [&str; 3]) -> String {
    let number = format::number(n);
    match lang() {
        Lang::En => format!("{number} {}", if n == 1 { en[0] } else { en[1] }),
        Lang::Ru => format!("{number} {}", ru_plural(n, ru[0], ru[1], ru[2])),
    }
}

fn tracks(n: u64) -> String {
    counted(n, ["track", "tracks"], ["трек", "трека", "треков"])
}

fn albums(n: u64) -> String {
    counted(n, ["album", "albums"], ["альбом", "альбома", "альбомов"])
}

fn plays(n: u64) -> String {
    counted(
        n,
        ["play", "plays"],
        ["прослушивание", "прослушивания", "прослушиваний"],
    )
}

/// A long time in days and hours, or hours and minutes: `15 d 16 h`.
fn span(ms: u64) -> String {
    let minutes = ms / 60_000;
    let (d, h, m) = (minutes / 1440, minutes / 60 % 24, minutes % 60);
    if d > 0 {
        tr!(format!("{d} d {h} h"), format!("{d} дн. {h} ч"))
    } else if h > 0 {
        tr!(format!("{h} h {m} min"), format!("{h} ч {m} мин"))
    } else {
        tr!(format!("{m} min"), format!("{m} мин"))
    }
}

/// A long time in words, for the headline: `16 days 10 hours`.
fn long_span(ms: u64) -> String {
    let minutes = ms / 60_000;
    let (d, h, m) = (minutes / 1440, minutes / 60 % 24, minutes % 60);
    let days = || counted(d, ["day", "days"], ["день", "дня", "дней"]);
    let hours = || counted(h, ["hour", "hours"], ["час", "часа", "часов"]);
    let minutes = || counted(m, ["minute", "minutes"], ["минута", "минуты", "минут"]);
    match (d, h, m) {
        (0, 0, _) => minutes(),
        (0, _, 0) => hours(),
        (0, ..) => format!("{} {}", hours(), minutes()),
        (_, 0, _) => days(),
        _ => format!("{} {}", days(), hours()),
    }
}

/// A day in words: `January 12, 2027` / `12 января 2027`.
fn date_name(year: u16, month: u16, day: u16) -> String {
    const RU: [&str; 12] = [
        "января",
        "февраля",
        "марта",
        "апреля",
        "мая",
        "июня",
        "июля",
        "августа",
        "сентября",
        "октября",
        "ноября",
        "декабря",
    ];
    let m = usize::from(month.clamp(1, 12)) - 1;
    match lang() {
        Lang::En => {
            let name = month_name(m as i32);
            let name = name.split(' ').next().unwrap_or_default();
            format!("{name} {day}, {year}")
        }
        Lang::Ru => format!("{day} {} {year}", RU[m]),
    }
}

/// An artist's name, or the word for none.
fn artist_name(name: &str) -> String {
    if name.trim().is_empty() {
        crate::library::unknown_artist().to_owned()
    } else {
        name.trim().to_owned()
    }
}

/// A month (`year * 12 + month - 1`) in words: `March 2021` / `март 2021`.
fn month_name(month: i32) -> String {
    const EN: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    const RU: [&str; 12] = [
        "январь",
        "февраль",
        "март",
        "апрель",
        "май",
        "июнь",
        "июль",
        "август",
        "сентябрь",
        "октябрь",
        "ноябрь",
        "декабрь",
    ];
    let (year, m) = (month.div_euclid(12), month.rem_euclid(12) as usize);
    tr!(format!("{} {year}", EN[m]), format!("{} {year}", RU[m]))
}

/// The tiles: the listening's numbers, four in a row (two in a narrow
/// window).
fn tiles(ui: &mut Ui, s: &Summary) {
    let heard = s.album_plays.iter().filter(|p| **p > 0).count() as u64;
    let nothing = || tr!("nothing yet", "пока ничего").to_owned();
    let items: [(Icon, &str, String, String); 4] = [
        (
            Icon::Play,
            tr!("Plays", "Прослушивания"),
            format::number(s.plays),
            tr!(
                format!(
                    "{}, {} of the library",
                    tracks(s.played),
                    format::percent(s.played, s.tracks)
                ),
                format!(
                    "{}, {} библиотеки",
                    tracks(s.played),
                    format::percent(s.played, s.tracks)
                )
            ),
        ),
        (
            Icon::Headphones,
            tr!("Time heard", "Время прослушивания"),
            span(s.heard_ms),
            match s.heard_ms.checked_div(s.plays).map(format::time) {
                None => nothing(),
                Some(each) => tr!(
                    format!("{each} a play on average"),
                    format!("в среднем {each} за раз")
                ),
            },
        ),
        (
            Icon::Disc,
            tr!("Albums heard", "Прослушано альбомов"),
            format::number(heard),
            tr!(
                format!(
                    "of {}, {}",
                    format::number(s.albums),
                    format::percent(heard, s.albums)
                ),
                format!(
                    "из {}, {}",
                    format::number(s.albums),
                    format::percent(heard, s.albums)
                )
            ),
        ),
        match s.played_artists.first() {
            Some(a) => (
                Icon::Mic,
                tr!("Artist heard most", "Любимый исполнитель"),
                artist_name(&a.name),
                plays(a.plays),
            ),
            None => (
                Icon::Mic,
                tr!("Artist heard most", "Любимый исполнитель"),
                "–".to_owned(),
                nothing(),
            ),
        },
    ];
    let width = ui.available_width();
    let per_row = if width >= 860.0 { 4 } else { 2 };
    let tile_w = (width - GAP * (per_row - 1) as f32) / per_row as f32;
    for row in items.chunks(per_row) {
        let (rect, _) = ui.allocate_exact_size(vec2(width, TILE), Sense::hover());
        for (i, (icon, label, value, note)) in row.iter().enumerate() {
            let tile = Rect::from_min_size(
                pos2(rect.left() + i as f32 * (tile_w + GAP), rect.top()),
                vec2(tile_w, TILE),
            );
            paint_tile(ui, tile, *icon, label, value, note);
        }
        ui.add_space(GAP);
    }
    // The last row's gap is the cards' own.
    ui.add_space(-GAP);
}

fn paint_tile(ui: &Ui, rect: Rect, icon: Icon, label: &str, value: &str, note: &str) {
    let painter = ui.painter();
    painter.rect_filled(rect, 10.0, palette::card_bg());
    let accent = palette::accent();
    let badge = Rect::from_min_size(
        pos2(rect.right() - 16.0 - 30.0, rect.top() + 14.0),
        Vec2::splat(30.0),
    );
    painter.rect_filled(badge, 8.0, accent.gamma_multiply(0.16));
    icons::paint(
        painter,
        icon,
        badge.center(),
        15.0,
        accent,
        palette::card_bg(),
    );
    let left = rect.left() + 16.0;
    let room = badge.left() - 8.0 - left;
    let text = |y: f32, text: &str, size: f32, colour: Color32, width: f32| {
        let g = super::elided(
            painter,
            text.to_owned(),
            FontId::proportional(size),
            colour,
            width,
        );
        painter.galley(pos2(left, y), g, colour);
    };
    text(rect.top() + 14.0, label, font::NOTE, palette::text_weak(), room);
    text(rect.top() + 34.0, value, 23.0, palette::text_bright(), room);
    text(
        rect.top() + 66.0,
        note,
        font::NOTE,
        palette::text_weak(),
        rect.width() - 32.0,
    );
}

/// A card: its ground, title and note; the rect left for its chart.
fn card_frame(ui: &Ui, rect: Rect, title: &str, note: &str) -> Rect {
    let painter = ui.painter();
    painter.rect_filled(rect, 10.0, palette::card_bg());
    let inner = rect.shrink2(vec2(CARD_SIDE, 0.0));
    painter.text(
        pos2(inner.left(), rect.top() + 16.0),
        Align2::LEFT_TOP,
        title,
        FontId::proportional(font::HEAD),
        palette::text_bright(),
    );
    let g = super::elided(
        painter,
        note.to_owned(),
        FontId::proportional(font::NOTE),
        palette::text_weak(),
        inner.width(),
    );
    painter.galley(
        pos2(inner.left(), rect.top() + 38.0),
        g,
        palette::text_weak(),
    );
    Rect::from_min_max(
        pos2(inner.left(), rect.top() + CARD_HEAD + 4.0),
        pos2(inner.right(), rect.bottom() - 16.0),
    )
}

/// The formats' colours, fixed per format so that one keeps its colour
/// whatever the others: the reference palette's categorical slots, in
/// their dark or light steps.
fn format_colour(name: &str, dark: bool) -> Color32 {
    const DARK: [u32; 6] = [0x3987e5, 0xd95926, 0x199e70, 0xc98500, 0xd55181, 0x9085e9];
    const LIGHT: [u32; 6] = [0x2a78d6, 0xeb6834, 0x1baf7a, 0xeda100, 0xe87ba4, 0x6250d6];
    let slot = match name {
        "MP3" => 0,
        "FLAC" => 1,
        "M4A" | "AAC" | "MP4" => 2,
        "WMA" => 3,
        "WAV" => 4,
        _ => 5,
    };
    let hex = if dark { DARK[slot] } else { LIGHT[slot] };
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

/// One card: its title and note, and its chart.
fn draw(ui: &mut Ui, cx: &mut Cx<'_>, kind: Kind, rect: Rect) {
    let id = Id::new("statistics").with(kind);
    let s = cx.s;
    match kind {
        Kind::Calendar | Kind::Months | Kind::Hours | Kind::Totals => {
            listening::draw(ui, cx, kind, rect, id);
        }
        Kind::Formats => {
            let total: u64 = s.formats.iter().map(|f| f.tracks).sum();
            let note = tr!(
                format!("{} kinds of files", s.formats.len()),
                format!("Типов файлов: {}", s.formats.len())
            );
            let plot = card_frame(ui, rect, tr!("Formats", "Форматы"), &note);
            let centre = counted_apart(
                total,
                ["track", "tracks"],
                ["трек", "трека", "треков"],
            );
            donut(ui, plot, id, &format_segs(s), total, centre);
        }
        Kind::Quality => {
            let known: u64 = s.bitrates.iter().sum();
            let [mono, stereo, more] = s.channels;
            let mut note = tr!(
                format!(
                    "Lossless: {} · stereo: {}",
                    format::percent(s.bitrates[BITRATE_LOSSLESS], known),
                    format::percent(stereo, mono + stereo + more)
                ),
                format!(
                    "Без потерь: {} · стерео: {}",
                    format::percent(s.bitrates[BITRATE_LOSSLESS], known),
                    format::percent(stereo, mono + stereo + more)
                )
            );
            if s.no_bitrate > 0 {
                note += &tr!(
                    format!(" · bit rate not known: {}", format::number(s.no_bitrate)),
                    format!(" · битрейт неизвестен: {}", format::number(s.no_bitrate))
                );
            }
            let plot = card_frame(ui, rect, tr!("Quality", "Качество"), &note);
            let strips = [
                (
                    tr!("Bit rate, kbps", "Битрейт, кбит/с"),
                    bitrate_segs(s),
                ),
                (
                    tr!("Sample rate", "Частота дискретизации"),
                    sample_rate_segs(s),
                ),
            ];
            let step = plot.height() / strips.len() as f32;
            for (i, (title, segs)) in strips.iter().enumerate() {
                let at = Rect::from_min_size(
                    pos2(plot.left(), plot.top() + i as f32 * step),
                    vec2(plot.width(), STRIP),
                );
                strip(ui, at, id.with(i), title, segs);
            }
        }
        Kind::Years => {
            let busiest = s
                .years
                .iter()
                .max_by_key(|(y, n)| (*n, std::cmp::Reverse(*y)));
            let mut note = match (s.years.first(), s.years.last(), busiest) {
                (Some((first, _)), Some((last, _)), Some((year, n))) => tr!(
                    format!(
                        "From {first} to {last} · the most in {year}: {}",
                        albums(*n)
                    ),
                    format!(
                        "С {first} по {last} · больше всего в {year}: {}",
                        albums(*n)
                    )
                ),
                _ => String::new(),
            };
            if s.no_year > 0 {
                note += &tr!(
                    format!(" · without a year: {}", format::number(s.no_year)),
                    format!(" · без года: {}", format::number(s.no_year))
                );
            }
            let piles = Piles::for_years(s, rect.width() - 2.0 * CARD_SIDE);
            if piles.is_some() && *cx.heard {
                note = walls::heard_note(s);
            }
            let plot = card_frame(ui, rect, tr!("Albums by year", "Альбомы по годам"), &note);
            if let Some(piles) = piles {
                if s.played > 0 {
                    // The switch at the card's top right.
                    let corner = Rect::from_min_max(
                        pos2(rect.left(), rect.top() + 14.0),
                        pos2(rect.right() - CARD_SIDE, rect.top() + 40.0),
                    );
                    let mut side = ui.new_child(
                        egui::UiBuilder::new()
                            .max_rect(corner)
                            .layout(egui::Layout::right_to_left(egui::Align::Center)),
                    );
                    side.checkbox(cx.heard, tr!("Light up those heard", "Подсветить прослушанные"));
                }
                walls::years(ui, cx, plot, id, piles);
                return;
            }
            let slot = (plot.width() - 40.0) / s.years.len() as f32;
            let step = [1u16, 2, 5, 10, 20, 50]
                .into_iter()
                .find(|&k| slot * f32::from(k) >= 40.0)
                .unwrap_or(100);
            let cols: Vec<Column> = s
                .years
                .iter()
                .map(|&(year, n)| Column {
                    label: (year % step == 0).then(|| year.to_string()),
                    value: n,
                    tip: format!("{year}\n{}", albums(n)),
                })
                .collect();
            columns(ui, plot, id, &cols, slot >= 26.0);
        }
        Kind::Added => {
            let busiest = s
                .added
                .iter()
                .max_by_key(|(m, n)| (*n, std::cmp::Reverse(*m)));
            let note = match busiest {
                Some((m, n)) => tr!(
                    format!(
                        "By when the files came in · the most in {}: {}",
                        month_name(*m),
                        tracks(*n)
                    ),
                    format!(
                        "По времени появления файлов · больше всего — {}: {}",
                        month_name(*m),
                        tracks(*n)
                    )
                ),
                None => String::new(),
            };
            let plot = card_frame(
                ui,
                rect,
                tr!("The library's growth", "Рост библиотеки"),
                &note,
            );
            growth(ui, plot, id, &s.added);
        }
        Kind::Lengths => {
            let note = tr!(
                format!(
                    "Minutes · {} a track on average",
                    format::time(s.length_ms / s.tracks.max(1))
                ),
                format!(
                    "Минуты · в среднем {} на трек",
                    format::time(s.length_ms / s.tracks.max(1))
                )
            );
            let plot = card_frame(ui, rect, tr!("Track lengths", "Длина треков"), &note);
            let b = summary::LENGTHS;
            let cols: Vec<Column> = (0..b.len())
                .map(|i| {
                    let label = if i == 0 {
                        format!("<{}", b[1])
                    } else if i == b.len() - 1 {
                        format!("{}+", b[i])
                    } else {
                        format!("{}–{}", b[i], b[i + 1])
                    };
                    let n = s.lengths[i];
                    let range = tr!(format!("{label} min"), format!("{label} мин"));
                    Column {
                        label: Some(label),
                        value: n,
                        tip: format!("{range}\n{} · {}", tracks(n), format::percent(n, s.tracks)),
                    }
                })
                .collect();
            columns(ui, plot, id, &cols, true);
        }
        Kind::Genres => {
            let mut note = tr!(
                format!(
                    "Tracks by genre · {} genres · a click shows it in the library",
                    format::number(s.genres.len() as u64)
                ),
                format!(
                    "Треки по жанрам · всего жанров: {} · щелчок — в библиотеку",
                    format::number(s.genres.len() as u64)
                )
            );
            if s.no_genre > 0 {
                note += &tr!(
                    format!(" · without one: {}", format::number(s.no_genre)),
                    format!(" · без жанра: {}", format::number(s.no_genre))
                );
            }
            let plot = card_frame(ui, rect, tr!("Genres", "Жанры"), &note);
            // The small ones together are none of the genres.
            let groups = genre_groups(s, cx.families, plot.area());
            let mut names: Vec<(Color32, &str)> = Vec::new();
            for (family, group) in &groups {
                // The families without a colour of their own are one.
                let name = match family {
                    Some(f) if family_colour(Some(*f)) != family_colour(None) => f.name(),
                    Some(_) => tr!("Other families", "Другие направления"),
                    None => continue,
                };
                if !names.iter().any(|(_, n)| *n == name) {
                    names.push((group.colour, name));
                }
            }
            let plot = legend(ui, plot, &names);
            let groups: Vec<Group> = groups.into_iter().map(|(_, g)| g).collect();
            if let Some(i) = treemap(ui, plot, id, &groups) {
                cx.go.to = Some(Go::Genre(i));
            }
        }
        Kind::Artists => {
            let note = tr!(
                "By their tracks · a click goes to the artist",
                "По числу треков · щелчок — к исполнителю"
            );
            let plot = card_frame(ui, rect, tr!("Artists", "Исполнители"), note);
            let items = artist_items(&s.top_artists, |a| u64::from(a.tracks));
            walls::list(ui, cx, plot, id, &items, &listed(s, cx.library));
        }
        Kind::PlayedArtists => {
            let note = tr!(
                "By their plays · a click goes to the artist",
                "По прослушиваниям · щелчок — к исполнителю"
            );
            let plot = card_frame(
                ui,
                rect,
                tr!("Artists heard most", "Самые слушаемые исполнители"),
                note,
            );
            let items = artist_items(&s.played_artists, |a| a.plays);
            walls::list(ui, cx, plot, id, &items, &listed(s, cx.library));
        }
        Kind::Unheard => {
            let n = s.album_plays.iter().filter(|p| **p == 0).count() as u64;
            let note = tr!(
                format!("{} · a click goes to the album", albums(n)),
                format!("{} · щелчок — к альбому", albums(n))
            );
            let plot = card_frame(ui, rect, tr!("Not heard yet", "Ещё не слушали"), &note);
            let corner = Rect::from_min_size(
                pos2(rect.right() - CARD_SIDE - 26.0, rect.top() + 14.0),
                vec2(30.0, 26.0),
            );
            let mut side = ui.new_child(egui::UiBuilder::new().max_rect(corner));
            let others = tr!("Show others", "Показать другие");
            if super::settings::tool(&mut side, others, true, Icon::Shuffle).clicked() {
                cx.pictures.shuffled += 1;
            }
            walls::shelf(ui, cx, plot, id);
        }
        Kind::Recency => {
            let note = tr!(
                "The tracks played, by their last play",
                "Сыгранные треки по последнему прослушиванию"
            );
            let plot = card_frame(ui, rect, tr!("Heard lately", "Как давно слушали"), note);
            let names = [
                tr!("This week", "За неделю"),
                tr!("1–4 weeks", "1–4 недели"),
                tr!("1–12 months", "1–12 месяцев"),
                tr!("Over a year", "Больше года"),
            ];
            let tips = [
                tr!(
                    "Last played within the last week",
                    "Последний раз — за последнюю неделю"
                ),
                tr!(
                    "Last played one to four weeks ago",
                    "Последний раз — от недели до месяца назад"
                ),
                tr!(
                    "Last played one to twelve months ago",
                    "Последний раз — от месяца до года назад"
                ),
                tr!(
                    "Last played over a year ago",
                    "Последний раз — больше года назад"
                ),
            ];
            let cols: Vec<Column> = (0..4)
                .map(|i| Column {
                    label: Some(names[i].to_owned()),
                    value: s.recency[i],
                    tip: format!("{}\n{}", tips[i], tracks(s.recency[i])),
                })
                .collect();
            columns(ui, plot, id, &cols, true);
        }
        Kind::TopTracks => {
            let note = tr!(
                "By their plays · a click goes to the track",
                "По прослушиваниям · щелчок — к треку"
            );
            let plot = card_frame(ui, rect, tr!("Played most", "Чаще всего"), note);
            if s.top_tracks.is_empty() {
                empty(
                    ui,
                    plot,
                    tr!(
                        "Nothing has been played yet: a play counts after half the track or four minutes",
                        "Пока ничего не сыграно: прослушивание засчитывается после половины трека или четырёх минут"
                    ),
                );
            } else {
                let items = track_items(s, cx.library);
                walls::list(ui, cx, plot, id, &items, &listed(s, cx.library));
            }
        }
        Kind::Ratings => {
            let note = tr!(
                format!("Rated: {} of {}", format::number(s.rated), tracks(s.tracks)),
                format!(
                    "С оценкой: {} из {}",
                    format::number(s.rated),
                    tracks(s.tracks)
                )
            );
            let plot = card_frame(ui, rect, tr!("Ratings", "Оценки"), &note);
            let rows: Vec<Row> = (1..=5u8)
                .rev()
                .map(|stars| {
                    let n = s.ratings[usize::from(stars)];
                    Row {
                        stars,
                        value: n,
                        text: format::number(n),
                        tip: format!(
                            "{}\n{} · {}",
                            tr!(format!("{stars} of 5 stars"), format!("{stars} из 5 звёзд")),
                            tracks(n),
                            format::percent(n, s.rated.max(1))
                        ),
                    }
                })
                .collect();
            if s.rated == 0 {
                empty(
                    ui,
                    plot,
                    tr!(
                        "No ratings yet: tracks are rated from their menu in the library",
                        "Оценок пока нет: треки оцениваются из их меню в библиотеке"
                    ),
                );
            } else {
                hbars(ui, plot, id, &rows, LABELS);
            }
        }
        Kind::Tags => {
            let note = tr!(
                "How many tracks have them in their tags",
                "Сколько треков имеют их в тегах"
            );
            let plot = card_frame(ui, rect, tr!("Tags", "Теги"), note);
            let t = s.tagged;
            let meter = |label: &str, part: u64| Meter {
                label: label.to_owned(),
                part,
                whole: s.tracks,
                tip: tr!(
                    format!("{} of {}", format::number(part), tracks(s.tracks)),
                    format!("{} из {}", format::number(part), tracks(s.tracks))
                ),
            };
            let rows = [
                meter(tr!("Year", "Год"), t.year),
                meter(tr!("Genre", "Жанр"), t.genre),
                meter(tr!("Album artist", "Исполнитель альбома"), t.album_artist),
                meter(tr!("Track number", "Номер трека"), t.number),
                meter(tr!("Cover in the tag", "Обложка в теге"), t.cover),
            ];
            meters(ui, plot, id, &rows);
        }
    }
}

/// The tracks by bit rate class, fainter to stronger; the lossless ones
/// past the strongest.
fn bitrate_segs(s: &Summary) -> Vec<Seg> {
    let known: u64 = s.bitrates.iter().sum();
    let bounds = summary::BITRATES;
    (0..=BITRATE_LOSSLESS)
        .map(|i| {
            let n = s.bitrates[i];
            let (name, range) = if i == BITRATE_LOSSLESS {
                (
                    tr!("Lossless", "Без потерь").to_owned(),
                    tr!(
                        "Lossless (FLAC, WAV, ALAC, WMA Lossless)",
                        "Без потерь (FLAC, WAV, ALAC, WMA Lossless)"
                    )
                    .to_owned(),
                )
            } else if i == 0 {
                (
                    "<128".to_owned(),
                    tr!("Under 128 kbps", "Меньше 128 кбит/с").to_owned(),
                )
            } else if i == bounds.len() - 1 {
                (bounds[i].to_string(), format::bitrate(bounds[i]))
            } else {
                let to = bounds[i + 1] - 1;
                (
                    bounds[i].to_string(),
                    tr!(
                        format!("{}–{to} kbps", bounds[i]),
                        format!("{}–{to} кбит/с", bounds[i])
                    ),
                )
            };
            Seg {
                name,
                value: n,
                tip: format!("{range}\n{} · {}", tracks(n), format::percent(n, known)),
                colour: if i == BITRATE_LOSSLESS {
                    palette::accent().lerp_to_gamma(palette::text_bright(), 0.55)
                } else {
                    step_colour(i, bounds.len())
                },
            }
        })
        .collect()
}

/// The formats, five at most and the rest as one.
fn format_segs(s: &Summary) -> Vec<Seg> {
    let total: u64 = s.formats.iter().map(|f| f.tracks).sum();
    let dark = palette::current().dark;
    let tip = |names: &str, n: u64, bytes: u64| {
        format!(
            "{names}\n{} · {}\n{}",
            tracks(n),
            format::percent(n, total),
            format::size(bytes)
        )
    };
    let mut segs: Vec<Seg> = s
        .formats
        .iter()
        .take(5)
        .map(|f| Seg {
            name: f.name.clone(),
            value: f.tracks,
            tip: tip(&f.name, f.tracks, f.bytes),
            colour: format_colour(&f.name, dark),
        })
        .collect();
    if s.formats.len() > 5 {
        let rest = &s.formats[5..];
        let n: u64 = rest.iter().map(|f| f.tracks).sum();
        let bytes: u64 = rest.iter().map(|f| f.bytes).sum();
        let names: Vec<&str> = rest.iter().map(|f| f.name.as_str()).collect();
        segs.push(Seg {
            name: tr!("Other", "Другие").to_owned(),
            value: n,
            tip: tip(&names.join(", "), n, bytes),
            colour: palette::text_weak(),
        });
    }
    segs
}

/// The sample rates, the lowest first.
fn sample_rate_segs(s: &Summary) -> Vec<Seg> {
    let total: u64 = s.sample_rates.iter().map(|(_, n)| n).sum();
    let mut rates = s.sample_rates.clone();
    rates.sort_unstable();
    let steps = rates.len();
    rates
        .into_iter()
        .enumerate()
        .map(|(i, (hz, n))| {
            let name = format::sample_rate(hz);
            Seg {
                tip: format!("{name}\n{} · {}", tracks(n), format::percent(n, total)),
                name,
                value: n,
                // The usual one, mostly the lowest, is the accent.
                colour: palette::accent().lerp_to_gamma(
                    palette::text_bright(),
                    0.6 * i as f32 / (steps.max(2) - 1) as f32,
                ),
            }
        })
        .collect()
}

/// The families' colours on the genres' map, fixed so that one keeps its
/// colour whatever the library: told apart in every pair, also by a colour
/// blind eye, and the text over them read (checked by calculation, as the
/// formats'). More of them could not be, so the families seldom met share
/// a grey (`None` too: the small genres as one).
fn family_colour(family: Option<Family>) -> Color32 {
    const DARK: [u32; 6] = [0x773bab, 0xc54193, 0xaa2614, 0x2e77bd, 0x00845d, 0x976c08];
    const LIGHT: [u32; 6] = [0x896ff2, 0xe468ac, 0xd16927, 0x0badfe, 0x2e9672, 0xd8b00d];
    let slot = match family {
        Some(Family::Metal) => 0,
        Some(Family::Rock) => 1,
        Some(Family::Pop) => 2,
        Some(Family::Electronic) => 3,
        Some(Family::Ambient) => 4,
        Some(Family::Classical) => 5,
        _ => return palette::track(),
    };
    let hex = if palette::current().dark { DARK[slot] } else { LIGHT[slot] };
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

/// The genres' patches by family, the largest family first and the small
/// genres as one (no family) last.
fn genre_groups(s: &Summary, own: &Own, area: f32) -> Vec<(Option<Family>, Group)> {
    let mut groups: Vec<(Option<Family>, Group)> = Vec::new();
    for mut patch in genre_patches(s, area) {
        let family = patch.go.map(|i| {
            let key = s.genres[i].0.to_lowercase();
            own.get(&key).copied().unwrap_or_else(|| Family::of(&key))
        });
        if let Some(f) = family {
            patch.tip += &format!("\n{}", f.name());
        }
        match groups.iter_mut().find(|(f, _)| *f == family) {
            Some((_, g)) => g.patches.push(patch),
            None => groups.push((
                family,
                Group {
                    colour: family_colour(family),
                    patches: vec![patch],
                },
            )),
        }
    }
    let sum = |g: &Group| g.patches.iter().map(|p| p.value).sum::<u64>();
    groups.sort_by_key(|(family, g)| (family.is_none(), std::cmp::Reverse(sum(g))));
    groups
}

/// The genres' patches on a map of `area` square points: those large
/// enough to see, the rest as one.
fn genre_patches(s: &Summary, area: f32) -> Vec<Patch> {
    let all: u64 = s.genres.iter().map(|(_, n)| n).sum();
    let seen = s
        .genres
        .iter()
        .take(GENRES)
        .take_while(|(_, n)| *n as f32 / all.max(1) as f32 * area >= LEAST_PATCH)
        .count();
    // A single one left over is itself, not "1 more genre".
    let seen = if s.genres.len() - seen == 1 {
        s.genres.len()
    } else {
        seen
    };
    let mut patches: Vec<Patch> = s.genres[..seen]
        .iter()
        .enumerate()
        .map(|(i, (name, n))| Patch {
            name: name.clone(),
            value: *n,
            tip: format!("{name}\n{} · {}", tracks(*n), format::percent(*n, s.tracks)),
            go: Some(i),
        })
        .collect();
    let rest = &s.genres[seen..];
    if !rest.is_empty() {
        let n: u64 = rest.iter().map(|(_, n)| n).sum();
        let named: Vec<&str> = rest.iter().take(12).map(|(g, _)| g.as_str()).collect();
        let more = if rest.len() > 12 { ", …" } else { "" };
        patches.push(Patch {
            name: tr!(
                format!("{} more genres", rest.len()),
                format!("Ещё жанров: {}", rest.len())
            ),
            value: n,
            tip: format!("{}{more}\n{}", named.join(", "), tracks(n)),
            go: None,
        });
    }
    patches
}

/// The albums whose covers the lists show, each once: one texture holds
/// them all.
fn listed(s: &Summary, library: &Library) -> Vec<AlbumId> {
    let mut out: Vec<AlbumId> = s
        .top_tracks
        .iter()
        .filter_map(|(t, _)| library.album_of.get(*t as usize).copied())
        .chain(s.played_artists.iter().chain(&s.top_artists).map(|a| a.album))
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// The rows of the tracks played most.
fn track_items(s: &Summary, library: &Library) -> Vec<Item> {
    s.top_tracks
        .iter()
        .filter_map(|&(track, n)| {
            let t = library.tracks.get(track as usize)?;
            let album = library.album_of.get(track as usize).copied()?;
            let title = if t.title.trim().is_empty() {
                t.path
                    .file_stem()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default()
            } else {
                t.title.trim().to_owned()
            };
            let artist = artist_name(&t.artist);
            let of = if t.album.trim().is_empty() {
                String::new()
            } else {
                format!(" — {}", t.album.trim())
            };
            let n = u64::from(n);
            Some(Item {
                album,
                tip: format!("{title}\n{artist}{of}\n{}", plays(n)),
                title,
                note: artist,
                value: n,
                go: Some(Go::Track(album, track)),
            })
        })
        .collect()
}

/// The rows of `artists` by `value`.
fn artist_items(
    artists: &[summary::TopArtist],
    value: impl Fn(&summary::TopArtist) -> u64,
) -> Vec<Item> {
    artists
        .iter()
        .map(|a| {
            let name = artist_name(&a.name);
            let note = format!(
                "{} · {}",
                albums(u64::from(a.albums)),
                tracks(u64::from(a.tracks))
            );
            Item {
                album: a.album,
                tip: format!("{name}\n{note} · {}\n{}", span(a.length_ms), plays(a.plays)),
                title: name,
                note,
                value: value(a),
                go: Some(Go::Artist(a.album)),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The page drawn by hand into a PNG, of the library, the plays and
    /// the thumbnails of the installed program, which are only read (the
    /// thumbnails from a copy, `METALAMP_COVERS=<folder>`):
    /// `METALAMP_FRAMES=<file.png> cargo test statistics_frames --
    /// --ignored` (`METALAMP_THEME=light`, `METALAMP_HEARD=1` the years'
    /// switch on, `METALAMP_WIDTH`, `METALAMP_RU=1`, `METALAMP_POINTER=
    /// <x>,<y>` the pointer there; `METALAMP_LOG=<days>` a log of that many
    /// days made up, `METALAMP_PERIOD=<year>`).
    #[test]
    #[ignore]
    fn statistics_frames() {
        let out = std::env::var("METALAMP_FRAMES").expect("METALAMP_FRAMES=<file.png>");
        let var = |name: &str| std::env::var(name).ok();
        let mut look = palette::Look::default();
        if var("METALAMP_THEME").as_deref() == Some("light") {
            look.theme = palette::Theme::Light;
        }
        if var("METALAMP_RU").is_some() {
            crate::i18n::set_lang(Lang::Ru);
        }
        palette::set(look);
        let library = Library::new(crate::library::index::load().tracks);
        let stats = Stats::load();
        let now = 1_798_365_600;
        let made = var("METALAMP_LOG").map(|days| made_up(&library, now, days.parse().unwrap()));
        let plays = made.as_deref().unwrap_or_else(|| stats.history.plays());
        let mut period =
            var("METALAMP_PERIOD").map_or(Period::Last, |y| Period::Year(y.parse().unwrap()));
        let d = Diary::of(&library, plays, period, now as i64 / 86_400);
        let sheets = &mut summary::SheetFormats::new();
        let s = Summary::of_with(&library, &stats, now, sheets);
        let width: f32 = var("METALAMP_WIDTH").map_or(1016.0, |w| w.parse().unwrap());
        let height: f32 = 100.0
            + HERO
            + 2.0 * TILE
            + cards(&s, &d, width)
                .iter()
                .map(|c| if c.wide || width < TWO_COLUMNS { c.height } else { c.height / 1.8 } + GAP)
                .sum::<f32>();
        let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(width + 2.0 * PAD, height));
        let mut renderer = crate::ui::raster::Renderer::new(1.0);
        renderer.smooth = true;
        let mut covers = Covers::new(&renderer.ctx);
        let kept = var("METALAMP_COVERS").expect("METALAMP_COVERS");
        let mut pictures = Pictures::new(Some(kept.into()));
        pictures.follow(&library, &s, 1);
        let mut heard = var("METALAMP_HEARD").is_some();
        let pointer = var("METALAMP_POINTER").map(|p| {
            let (x, y) = p.split_once(',').expect("x,y");
            pos2(x.parse().unwrap(), y.parse().unwrap())
        });
        let mut done = 0;
        // Until the covers are there and have faded in.
        let start = Instant::now();
        let picture = loop {
            covers.poll(&renderer.ctx);
            let mut cx = Cx {
                s: &s,
                library: &library,
                families: &Own::new(),
                now,
                pictures: &mut pictures,
                covers: &mut covers,
                heard: &mut heard,
                d: &d,
                period: &mut period,
                go: Going { to: None },
            };
            renderer.events = pointer.map(egui::Event::PointerMoved).into_iter().collect();
            let picture = renderer.frame_ui(rect, palette::panel_bg(), |ui| {
                palette::apply(ui.ctx());
                let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink(PAD)));
                content(&mut ui, &mut cx);
            });
            done = if pictures.ready() { done + 1 } else { 0 };
            if done == 1 {
                println!("the covers in {:?}", start.elapsed());
            }
            assert!(start.elapsed() < Duration::from_secs(120), "the covers");
            // egui counts a sixtieth of a second a frame.
            if done > 30 {
                break picture;
            }
            std::thread::sleep(Duration::from_millis(2));
        };
        println!("in {:?}", start.elapsed());
        crate::ui::raster::save(&out, &[picture], renderer.pixels(rect.size()));
    }

    /// A log of `days` days up to `now`: evenings mostly, some days without
    /// music, albums heard whole, a few of them often.
    fn made_up(library: &Library, now: u64, days: u64) -> Vec<crate::library::history::Play> {
        let mut seed = 7u64;
        let mut chance = |below: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % below
        };
        let mut out = Vec::new();
        let albums = library.albums.len() as u64;
        for day in (now / 86_400 + 1 - days)..=now / 86_400 {
            if chance(10) < 3 {
                continue;
            }
            for _ in 0..=chance(3) {
                // A favourite of its fortnight, or any.
                let pick = if chance(2) == 0 { day / 14 * 7919 } else { chance(albums) };
                let album = &library.albums[(pick % albums) as usize];
                let hour = [9, 13, 18, 19, 20, 20, 21, 21, 21, 22, 22, 23][chance(12) as usize];
                let mut at = day * 86_400 + hour * 3600 + chance(3000);
                for &t in &album.tracks {
                    let t = &library.tracks[t as usize];
                    at += u64::from(t.duration_ms) / 1000;
                    out.push(crate::library::history::Play {
                        at,
                        ms: t.duration_ms,
                        path: t.path.clone(),
                        ..Default::default()
                    });
                }
            }
        }
        out
    }

    #[test]
    fn times_and_days_in_words() {
        let hour = 3_600_000;
        assert_eq!(long_span(394 * hour), "16 days 10 hours");
        assert_eq!(long_span(24 * hour), "1 day");
        assert_eq!(long_span(5 * hour + 60_000), "5 hours 1 minute");
        assert_eq!(long_span(0), "0 minutes");
        assert_eq!(date_name(2027, 1, 12), "January 12, 2027");
    }

    #[test]
    fn small_genres_are_one_patch() {
        let genre = |name: &str, n| (name.to_owned(), n);
        let mut s = Summary {
            tracks: 1000,
            genres: vec![genre("Metal", 900), genre("Rock", 96), genre("Pop", 3), genre("Folk", 1)],
            ..Summary::default()
        };
        let names = |s: &Summary| -> Vec<String> {
            genre_patches(s, 100_000.0).into_iter().map(|p| p.name).collect()
        };
        assert_eq!(names(&s), ["Metal", "Rock", "2 more genres"]);
        s.genres.pop();
        assert_eq!(names(&s), ["Metal", "Rock", "Pop"]);
    }

    /// The genres of a family lie together, the largest family first; one
    /// put elsewhere by the user is there.
    #[test]
    fn genres_lie_by_family() {
        let genre = |name: &str, n| (name.to_owned(), n);
        let s = Summary {
            tracks: 1000,
            genres: vec![
                genre("Hard Rock", 300),
                genre("Power Metal", 250),
                genre("Doom Metal", 200),
                genre("Synthwave", 150),
                genre("Folk", 100),
            ],
            ..Summary::default()
        };
        let groups = |own: &Own| -> Vec<(Option<Family>, Vec<usize>)> {
            let groups = genre_groups(&s, own, 100_000.0);
            groups
                .into_iter()
                .map(|(f, g)| (f, g.patches.iter().filter_map(|p| p.go).collect()))
                .collect()
        };
        let of = |f, genres: &[usize]| (Some(f), genres.to_vec());
        assert_eq!(
            groups(&Own::new()),
            [
                of(Family::Metal, &[1, 2]),
                of(Family::Rock, &[0]),
                of(Family::Electronic, &[3]),
                of(Family::Folk, &[4]),
            ]
        );
        let own = Own::from([("hard rock".to_owned(), Family::Metal)]);
        assert_eq!(groups(&own)[0], of(Family::Metal, &[0, 1, 2]));
    }
}
