//! The library's left column as groups: the switch over it (artists,
//! genres, years or playlists, `settings.browse`) and the pane of the genres and of
//! the years, a tree of two levels: the families
//! (`library::genres::Family`) unfold to their genres, the decades
//! (`ui::years`) to their years. A group or one of its rows chosen narrows
//! the albums and the tracks as an artist does; a genre's menu puts it in
//! another family (kept in the settings, the tags untouched).

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use egui::{Color32, FontId, Key, Rect, Sense, Ui, pos2, vec2};

use crate::format::natural_cmp;
use crate::library::genres::{Family, Genres};
use crate::library::mix::Source;
use crate::library::{Library, TrackId};
use crate::palette;
use crate::settings::{Browse, Settings};
use crate::ui::font;
use crate::ui::icons::{self, Icon};
use crate::ui::library::{
    LibraryAction, LibraryView, MenuChoice, Pane, View, arrangement, context_menu, favorites_label,
    page, pane_ui, store_arrangement, store_sort, type_ahead, widths,
};
use crate::ui::table::{self, Column, Sort, Table, Twig};

/// The switch's width when it shows icons.
pub const SWITCH_ICONS: f32 = 112.0;
/// Between the switch's names, or its icons.
const SWITCH_GAP: f32 = 16.0;
/// Between an icon of the switch and its name.
const SWITCH_ICON_GAP: f32 = 6.0;
/// The mix's button under the genres.
pub(super) const MIX_ROW: f32 = 38.0;

/// What is chosen: a whole family or decade, one genre (lower-case name) or
/// year, or a playlist. The years are the albums' (`Album::year`), 0 for
/// those without.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Pick {
    Family(Family),
    Genre(String),
    /// By its first year.
    Decade(u16),
    Year(u16),
    /// By its file (`ui::playlists`).
    Playlist(PathBuf),
}

impl Pick {
    /// Whether `track` is of it; `genres`: the library's, while they are
    /// what is listed. Never of a playlist, whose tracks the view knows.
    pub fn holds(&self, library: &Library, genres: Option<&Genres>, track: TrackId) -> bool {
        let genre = |is: &dyn Fn(&crate::library::genres::Genre) -> bool| {
            genres.is_some_and(|all| all.of_track(track).iter().any(|&g| is(&all.list[usize::from(g)])))
        };
        match self {
            Pick::Family(f) => genre(&|g| g.family == *f),
            Pick::Genre(key) => genre(&|g| g.key == *key),
            Pick::Decade(d) => library.year_of(track) / 10 * 10 == *d,
            Pick::Year(y) => library.year_of(track) == *y,
            Pick::Playlist(_) => false,
        }
    }
}

/// A row of the tree: how many albums have a track of it, how many tracks
/// are.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub pick: Pick,
    pub name: String,
    pub albums: u32,
    pub tracks: u32,
}

impl Row {
    /// By `sort`, a column of the pane.
    pub(super) fn by_column(&self, other: &Row, sort: Sort) -> Ordering {
        let by_name = || natural_cmp(&self.name, &other.name);
        let o = match sort.column {
            1 => self.albums.cmp(&other.albums),
            2 => self.tracks.cmp(&other.tracks),
            _ => by_name(),
        };
        if sort.descending { o.reverse() } else { o }.then_with(by_name)
    }
}

/// A family with its genres, or a decade with its years (none for the
/// tracks without one).
#[derive(Debug, PartialEq)]
pub struct Group {
    pub row: Row,
    pub items: Vec<Row>,
}

/// Counts tracks and, once each, their albums.
#[derive(Clone, Default)]
struct Count {
    albums: u32,
    tracks: u32,
    /// The album and the track counted last, plus one.
    last: (usize, usize),
}

impl Count {
    fn add(&mut self, album: usize, track: usize) {
        if self.last.1 != track + 1 {
            self.tracks += 1;
        }
        if self.last.0 != album + 1 {
            self.albums += 1;
        }
        self.last = (album + 1, track + 1);
    }
}

/// The families with tracks among those `shown`, and their genres: by
/// `sort` (a column of the pane), else those of the most albums first; the
/// genres of no family and the tracks without a genre always last.
pub fn families(library: &Library, genres: &Genres, shown: &[bool], sort: Option<Sort>) -> Vec<Group> {
    let mut of_genre = vec![Count::default(); genres.list.len()];
    let mut of_family: HashMap<Family, Count> = HashMap::new();
    for (a, album) in library.albums.iter().enumerate() {
        for &t in album.tracks.iter().filter(|&&t| shown[t as usize]) {
            for &g in genres.of_track(t) {
                let g = usize::from(g);
                of_genre[g].add(a, t as usize);
                of_family.entry(genres.list[g].family).or_default().add(a, t as usize);
            }
        }
    }
    let order = |a: &Row, b: &Row| match sort {
        Some(s) => a.by_column(b, s),
        None => (b.albums, b.tracks)
            .cmp(&(a.albums, a.tracks))
            .then_with(|| natural_cmp(&a.name, &b.name)),
    };
    let last = |f: Family| match f {
        Family::Unnamed => 2,
        Family::Other => 1,
        _ => 0,
    };
    let mut rows: Vec<(Family, Group)> = of_family
        .into_iter()
        .map(|(family, n)| {
            let row = Row {
                pick: Pick::Family(family),
                name: family.name().to_owned(),
                albums: n.albums,
                tracks: n.tracks,
            };
            (family, Group { row, items: Vec::new() })
        })
        .collect();
    for (genre, n) in genres.list.iter().zip(&of_genre) {
        if n.tracks > 0
            && genre.family != Family::Unnamed
            && let Some((_, group)) = rows.iter_mut().find(|(f, _)| *f == genre.family)
        {
            group.items.push(Row {
                pick: Pick::Genre(genre.key.clone()),
                name: genre.name.clone(),
                albums: n.albums,
                tracks: n.tracks,
            });
        }
    }
    rows.sort_by(|(f, a), (g, b)| last(*f).cmp(&last(*g)).then_with(|| order(&a.row, &b.row)));
    rows.into_iter()
        .map(|(_, mut group)| {
            group.items.sort_by(order);
            group
        })
        .collect()
}

/// Whether `pick` is among `groups`.
pub fn has(groups: &[Group], pick: &Pick) -> bool {
    groups
        .iter()
        .any(|g| g.row.pick == *pick || g.items.iter().any(|i| i.pick == *pick))
}

/// A row of the pane: "All", "Favourites", a group (its place) or a row of
/// one (the group's place and its own).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Line {
    All,
    Favorites,
    Group(usize),
    Item(usize, usize),
}

/// The rows shown while the groups `open` are unfolded.
fn lines(view: &View, open: &HashSet<Pick>) -> Vec<Line> {
    let mut out = vec![Line::All];
    if view.artists_offset() > 1 {
        out.push(Line::Favorites);
    }
    for (i, g) in view.groups.iter().enumerate() {
        out.push(Line::Group(i));
        if open.contains(&g.row.pick) {
            out.extend((0..g.items.len()).map(|n| Line::Item(i, n)));
        }
    }
    out
}

/// The row chosen: one in a group folded, its group's.
pub fn current_row(view: &View, open: &HashSet<Pick>) -> usize {
    let Some(pick) = &view.pick else {
        return usize::from(view.in_favorites);
    };
    let lines = lines(view, open);
    let of = |f: &dyn Fn(&Line) -> bool| lines.iter().position(f);
    of(&|l| match *l {
        Line::Group(i) => view.groups[i].row.pick == *pick,
        Line::Item(i, n) => view.groups[i].items[n].pick == *pick,
        _ => false,
    })
    .or_else(|| {
        of(&|l| matches!(l, Line::Group(i) if view.groups[*i].items.iter().any(|r| r.pick == *pick)))
    })
    .unwrap_or(0)
}

/// What a mix from the pane is of: what is chosen in it.
fn source_of(view: &View) -> Source {
    match &view.pick {
        Some(Pick::Family(family)) => Source::Family(*family),
        Some(pick @ Pick::Genre(key)) => {
            let mut genres = view.groups.iter().flat_map(|g| &g.items);
            let name = genres.find(|g| g.pick == *pick).map(|g| g.name.clone());
            Source::Genre(name.unwrap_or_else(|| key.clone()))
        }
        Some(Pick::Decade(d)) => Source::Decade(*d),
        Some(Pick::Year(y)) => Source::Year(*y),
        None if view.in_favorites => Source::Favorites,
        None | Some(Pick::Playlist(_)) => Source::All,
    }
}

/// The menu's and the pencil's words.
pub fn order_label() -> &'static str {
    tr!("Genres in order…", "Порядок в жанрах…")
}

enum Foot {
    Mix,
    Order,
}

/// The row under the groups: a mix of what is chosen, and under the genres
/// the pencil that opens the window of their order.
fn foot_row(ui: &mut Ui, rect: Rect, source: &Source, genres: bool) -> Option<Foot> {
    ui.painter().rect_filled(rect, 0.0, palette::list_bg());
    let all = rect.shrink2(vec2(8.0, 5.0));
    if !genres {
        return mix_button(ui, all, source).then_some(Foot::Mix);
    }
    let pencil = all.with_min_x(all.right() - all.height());
    let mix = all.with_max_x(pencil.left() - 6.0);
    let resp = ui.interact(pencil, ui.id().with("genre_order"), Sense::click());
    let ground = if resp.hovered() {
        palette::hover()
    } else {
        palette::header_bg()
    };
    ui.painter().rect_filled(pencil, 5.0, ground);
    let colour = if resp.hovered() {
        palette::text_bright()
    } else {
        palette::text_weak()
    };
    icons::paint(ui.painter(), Icon::Edit, pencil.center(), 14.0, colour, ground);
    if resp.on_hover_text(order_label()).clicked() {
        return Some(Foot::Order);
    }
    mix_button(ui, mix, source).then_some(Foot::Mix)
}

/// The button that plays a mix of what is chosen (under the artists too).
pub(super) fn mix_button(ui: &mut Ui, button: Rect, source: &Source) -> bool {
    let painter = ui.painter().clone();
    let resp = ui.interact(button, ui.id().with("mix_row"), Sense::click());
    let ground = if resp.hovered() {
        palette::hover()
    } else {
        palette::header_bg()
    };
    painter.rect_filled(button, 5.0, ground);
    icons::paint(
        &painter,
        Icon::Shuffle,
        pos2(button.left() + 16.0, button.center().y),
        icons::SIZE,
        palette::accent(),
        ground,
    );
    let left = button.left() + 32.0;
    let name = source.name();
    let text = tr!(format!("Mix: {name}"), format!("Подборка: {name}"));
    let galley = crate::ui::elided(
        &painter,
        text,
        FontId::proportional(font::TEXT),
        palette::text_bright(),
        button.right() - 8.0 - left,
    );
    let y = button.center().y - galley.size().y / 2.0;
    painter.galley(pos2(left, y), galley, palette::text_bright());
    let clicked = resp.clicked();
    resp.on_hover_text(if matches!(source, Source::Artist(_)) {
        tr!(
            "Plays a playlist picked from the artist's albums that goes on by itself: what is rated \
             high and the favourites oftener, some not heard yet, the albums in turns",
            "Играет плейлист, подобранный из альбомов исполнителя, и сам его пополняет: чаще — с \
             высокой оценкой и из избранного, иногда — ещё не слушанное, альбомы чередуются"
        )
    } else {
        tr!(
            "Plays a playlist picked from this that goes on by itself: what is rated high and the \
             favourites oftener, some not heard yet, no artist twice in a row",
            "Играет плейлист, подобранный из этого, и сам его пополняет: чаще — с высокой оценкой \
             и из избранного, иногда — ещё не слушанное, один исполнитель не идёт подряд"
        )
    });
    clicked
}

/// The switch over the column, at the search's level: what it lists. Icons
/// with words from where the list's text begins, the chosen one's icon and a
/// line under it in the accent, as the tabs of the album's preparing; in a
/// narrower column only the chosen one has its word, in one too narrow for
/// the longest and where the search has no room none has. Whether it was
/// changed.
pub fn switch(ui: &mut Ui, rect: Rect, browse: &mut Browse) -> bool {
    let painter = ui.painter().clone();
    let by_icons = rect.width() <= SWITCH_ICONS;
    // The colour is known once the pointer is: laid out without it.
    let items = [
        (Browse::Artists, Icon::Mic, tr!("Artists", "Исполнители")),
        (Browse::Genres, Icon::Note, tr!("Genres", "Жанры")),
        (Browse::Years, Icon::Calendar, tr!("Years", "Годы")),
        (Browse::Playlists, Icon::Playlists, tr!("Playlists", "Плейлисты")),
    ]
    .map(|(which, icon, label)| {
        let font = FontId::proportional(font::LIST);
        let name = painter.layout_no_wrap(label.to_owned(), font, Color32::PLACEHOLDER);
        (which, icon, label, name)
    });
    let beside = |name: &egui::Galley| SWITCH_ICON_GAP + name.size().x;
    let bare = items.len() as f32 * (icons::SIZE + SWITCH_GAP) - SWITCH_GAP;
    let words: f32 = items.iter().map(|(.., name)| beside(name)).sum();
    let longest = items.iter().map(|(.., name)| beside(name)).fold(0.0, f32::max);
    // The longest, not the chosen one: the same at every choice.
    let every_word = !by_icons && bare + words <= rect.width();
    let chosen_word = !by_icons && bare + longest <= rect.width();
    // Set after all are drawn: a frame of two chosen otherwise.
    let mut chosen = None;
    let mut x = rect.left();
    for (which, icon, label, name) in items {
        let on = *browse == which;
        let named = every_word || (chosen_word && on);
        let width = icons::SIZE + if named { beside(&name) } else { 0.0 };
        let mark = Rect::from_x_y_ranges(x..=x + width, rect.y_range());
        x = mark.right() + SWITCH_GAP;
        // Half the gap on either side is the word's too, not the window's edge.
        let zone = mark.expand2(vec2(SWITCH_GAP / 2.0, 0.0));
        let resp = ui.interact(
            zone.with_min_x(zone.left().max(rect.left())),
            ui.id().with(("browse", which as u8)),
            Sense::click(),
        );
        let colour = if on {
            palette::text_bright()
        } else if resp.hovered() {
            palette::text()
        } else {
            palette::text_weak()
        };
        let at = pos2(mark.left() + icons::SIZE / 2.0, mark.center().y);
        let tint = if on { palette::accent() } else { colour };
        icons::paint(&painter, icon, at, icons::SIZE, tint, palette::panel_bg());
        if named {
            let at = pos2(mark.right() - name.size().x, mark.center().y - name.size().y / 2.0);
            painter.galley(at, name, colour);
        }
        if on {
            painter.hline(
                mark.x_range(),
                rect.bottom() + 1.0,
                egui::Stroke::new(2.0, palette::accent()),
            );
        }
        resp.widget_info(|| {
            egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, on, label)
        });
        if resp.clicked() && !on {
            chosen = Some(which);
        }
        let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
        if !named {
            resp.on_hover_text(label);
        }
    }
    if let Some(which) = chosen {
        *browse = which;
    }
    chosen.is_some()
}

/// A genre's menu: the families, the one it is in marked; the one chosen.
pub fn family_menu(ui: &mut Ui, now: Family) -> Option<Family> {
    let mut chosen = None;
    ui.menu_button(tr!("Belongs to", "Относится к"), |ui| {
        for family in Family::ALL {
            if ui.selectable_label(family == now, family.name()).clicked() {
                chosen = Some(family);
                ui.close();
            }
        }
    });
    chosen.filter(|f| *f != now)
}

/// Puts the genre `key` in `family`; the one its words say is not kept.
fn put_in(settings: &mut Settings, key: &str, family: Family) {
    if Family::of(key) == family {
        settings.genre_families.remove(key);
    } else {
        settings.genre_families.insert(key.to_owned(), family);
    }
}

/// The group or its row at `line`.
fn row_at(view: &View, line: Line) -> Option<&Row> {
    match line {
        Line::Group(i) => Some(&view.groups[i].row),
        Line::Item(i, n) => Some(&view.groups[i].items[n]),
        _ => None,
    }
}

/// The pane of the genres, or of the years: what the view is of.
#[allow(clippy::too_many_arguments)]
pub fn pane(
    ui: &mut Ui,
    rect: Rect,
    lv: &mut LibraryView,
    _library: &Library,
    settings: &mut Settings,
    keys_free: bool,
    actions: &mut Vec<LibraryAction>,
    changed: &mut bool,
) {
    lv.artists_rect = Some(rect);
    let Some(view) = &lv.view else { return };
    let source = source_of(view);
    // Its key in the settings, and its ids.
    let list = view.browse.key();
    let genres = view.browse == Browse::Genres;
    let foot = rect.with_min_y(rect.bottom() - MIX_ROW);
    let rect = rect.with_max_y(foot.top());
    match foot_row(ui, foot, &source, genres) {
        Some(Foot::Mix) => actions.push(LibraryAction::Mix(source.clone())),
        Some(Foot::Order) => actions.push(LibraryAction::GenreOrder(None)),
        None => {}
    }
    let columns = [
        Column::left(if genres { tr!("Genre", "Жанр") } else { tr!("Year", "Год") }),
        Column::right(tr!("Albums", "Альбомы")),
        Column::right(tr!("Tracks", "Треки")),
    ];
    let mut w = widths(settings, list, &[175.0, 62.0, 55.0]);
    let mut sort = settings.sorts.get(list).copied();
    let mut arranged = arrangement(settings, list);
    let shown = lines(view, &lv.open_groups);
    let current = current_row(view, &lv.open_groups);
    let total_tracks: u32 = view.artists.iter().map(|a| a.tracks).sum();
    let count: usize = view.groups.iter().map(|g| g.items.len()).sum();
    let mut ui = pane_ui(ui, rect, list);
    let resp = Table {
        id: egui::Id::new(list),
        columns: &columns,
        widths: &mut w,
        sort: &mut sort,
        arrangement: &mut arranged,
        rows: shown.len(),
        scroll_to: lv.scroll[0].take(),
        drag: false,
        tree: Some(&|row| match shown[row] {
            Line::All | Line::Favorites => Twig::default(),
            Line::Group(i) => Twig {
                depth: 0,
                open: (!view.groups[i].items.is_empty())
                    .then(|| lv.open_groups.contains(&view.groups[i].row.pick)),
            },
            Line::Item(..) => Twig { depth: 1, open: None },
        }),
    }
    .show(
        &mut ui,
        &mut |row, col| {
            let (name, albums, tracks) = match shown[row] {
                Line::All => {
                    let words = if genres {
                        (["genre", "genres"], ["жанр", "жанра", "жанров"])
                    } else {
                        (["year", "years"], ["год", "года", "лет"])
                    };
                    let count = crate::i18n::count(count as u64, words.0, words.1);
                    let name = tr!(format!("All ({count})"), format!("Все ({count})"));
                    (name, view.all_albums as u32, total_tracks)
                }
                Line::Favorites => (
                    format!("★ {}", favorites_label()),
                    view.favorites.len() as u32,
                    view.favorite_tracks,
                ),
                Line::Group(_) | Line::Item(..) => {
                    let row = row_at(view, shown[row]).expect("a group's row");
                    (row.name.clone(), row.albums, row.tracks)
                }
            };
            match col {
                0 => name,
                1 => albums.to_string(),
                _ => tracks.to_string(),
            }
        },
        &|row| (row == current, false),
    );
    if resp.focused {
        lv.focus = Pane::Artists;
    }
    let mut toggle = resp.toggled.and_then(|row| match shown[row] {
        Line::Group(i) => Some(view.groups[i].row.pick.clone()),
        _ => None,
    });
    let mut choose = resp.clicked.or(resp.double_clicked).or(resp.secondary);
    // The genre the menu is of (the one chosen: the right button chooses).
    let menu_genre = match shown[current] {
        Line::Item(i, n) => match (&view.groups[i].items[n].pick, &view.groups[i].row.pick) {
            (Pick::Genre(key), Pick::Family(family)) => Some((key, *family)),
            _ => None,
        },
        _ => None,
    };
    let mut extras = vec![MenuChoice::Mix];
    extras.extend(menu_genre.iter().map(|(_, f)| MenuChoice::Family(*f)));
    match context_menu(resp.area.as_ref(), resp.secondary.is_some(), list, &extras) {
        Some(MenuChoice::Play) => lv.play_shown = true,
        Some(MenuChoice::Enqueue) => actions.push(LibraryAction::Enqueue(view.tracks.clone())),
        Some(MenuChoice::PlayNext) => actions.push(LibraryAction::PlayNext(view.tracks.clone())),
        Some(MenuChoice::GenreOrder) => {
            let genre = match &source {
                Source::Genre(name) => Some(name.clone()),
                _ => None,
            };
            actions.push(LibraryAction::GenreOrder(genre));
        }
        Some(MenuChoice::Mix) => actions.push(LibraryAction::Mix(source)),
        Some(MenuChoice::PutIn(family)) => {
            if let Some((key, _)) = menu_genre {
                put_in(settings, key, family);
                lv.open_groups.insert(Pick::Family(family));
                *changed = true;
            }
        }
        _ => {}
    }
    let focused = keys_free && lv.focus == Pane::Artists;
    if focused {
        if let Some(row) = table::key_move(&ui, Some(current), shown.len(), page(rect))
            && row != current
        {
            choose = Some(row);
            lv.scroll[0] = Some(row);
        }
        // Right unfolds the group, Left folds it (from a row of it too, the
        // group chosen then).
        let (left, right) = ui.input(|i| {
            let key = |k| i.modifiers.is_none() && i.key_pressed(k);
            (key(Key::ArrowLeft), key(Key::ArrowRight))
        });
        if let Line::Group(i) | Line::Item(i, _) = shown[current] {
            let group = &view.groups[i].row.pick;
            let open = lv.open_groups.contains(group);
            if (left && open) || (right && !open) {
                toggle = Some(group.clone());
            }
        }
    }
    // Letters typed over the pane: the first row starting with them.
    if lv.letters && lv.typed.feed(&ui) {
        let offset = view.artists_offset();
        let names: Vec<String> = shown[offset..]
            .iter()
            .map(|&l| row_at(view, l).map_or_else(String::new, |r| r.name.to_lowercase()))
            .collect();
        if let Some(i) = type_ahead(&names, &lv.typed.text) {
            choose = Some(i + offset);
            lv.scroll[0] = Some(i + offset);
            lv.focus = Pane::Artists;
        }
    }
    let play = resp.double_clicked.is_some() || (focused && ui.input(|i| i.key_pressed(Key::Enter)));
    let mut picked = choose.map(|row| shown[row]);
    if let Some(group) = toggle
        && !lv.open_groups.remove(&group)
    {
        lv.open_groups.insert(group);
    } else if let Line::Item(i, _) = shown[current]
        && !lv.open_groups.contains(&view.groups[i].row.pick)
    {
        // Folded with one of its rows chosen: the group is.
        picked = Some(Line::Group(i));
    }
    match picked.map(|line| (line, row_at(view, line).map(|r| r.pick.clone()))) {
        Some((_, Some(pick))) => lv.choose_group(pick),
        Some((Line::Favorites, _)) => lv.choose_favorites(),
        Some(_) => lv.choose_all(),
        None => {}
    }
    if play {
        lv.play_shown = true;
    }
    if resp.sorted {
        store_sort(settings, list, sort);
        *changed = true;
    }
    if resp.resized {
        settings.columns.insert(list.into(), w);
        *changed = true;
    }
    if resp.arranged {
        store_arrangement(settings, list, arranged, columns.len());
        *changed = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::Track;
    use crate::library::genres::Own;

    /// A list is chosen by a click on its name or its icon, none by one
    /// past them.
    #[test]
    fn the_switch_goes_by_its_words() {
        for width in [SWITCH_ICONS, 154.0, 220.0, 480.0] {
            let rect = Rect::from_min_size(pos2(6.0, 5.0), vec2(width, 26.0));
            let mut renderer = crate::ui::raster::Renderer::new(1.0);
            let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(500.0, 36.0));
            let mut click = |x: f32| {
                let pos = pos2(x, rect.center().y);
                let mut browse = Browse::Artists;
                let mut changed = false;
                for pressed in [None, Some(true), Some(false)] {
                    renderer.events.push(egui::Event::PointerMoved(pos));
                    if let Some(pressed) = pressed {
                        renderer.events.push(egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        });
                    }
                    renderer.frame_ui(screen, palette::panel_bg(), |ui| {
                        changed |= switch(ui, rect, &mut browse);
                    });
                }
                assert_eq!(changed, browse != Browse::Artists);
                browse
            };
            assert!(click(rect.left() + 4.0) == Browse::Artists, "the chosen one, {width}");
            // From the left: each of the others, in their order.
            let mut met = Vec::new();
            let mut x = rect.left();
            while x < rect.right() {
                let browse = click(x);
                if met.last() != Some(&browse) {
                    met.push(browse);
                }
                x += 6.0;
            }
            // Past the names it stays as it was.
            met.dedup();
            let past = if width == 480.0 { &[Browse::Artists][..] } else { &[] };
            let all = [Browse::Artists, Browse::Genres, Browse::Years, Browse::Playlists];
            assert!(met.starts_with(&all), "{width}: {met:?}");
            assert!(met.ends_with(past), "{width}: {met:?}");
        }
    }

    fn lib() -> Library {
        let t = |path: &str, artist: &str, album: &str, genre: &str| Track {
            path: path.into(),
            title: path.into(),
            artist: artist.into(),
            album: album.into(),
            genre: genre.into(),
            ..Track::default()
        };
        Library::new(vec![
            t("a/1.mp3", "Edguy", "Mandrake", "Power Metal"),
            t("a/2.mp3", "Edguy", "Mandrake", "Power Metal"),
            t("b/1.mp3", "Destinia", "Metal Souls", "Heavy/Power Metal"),
            t("c/1.mp3", "Кино", "Группа крови", "Рок"),
            t("c/2.mp3", "Кино", "Группа крови", "Рок"),
            t("c/3.mp3", "Кино", "Группа крови", "Рок"),
            t("d/1.mp3", "Aqua", "Aquarium", "Other"),
            t("e/1.mp3", "Someone", "Something", "Audiobook"),
        ])
    }

    /// Each family with its albums and tracks, and its genres'.
    fn told(rows: &[Group]) -> Vec<String> {
        rows.iter()
            .map(|g| {
                let genres: Vec<String> = g
                    .items
                    .iter()
                    .map(|i| format!("{} {}/{}", i.name.to_lowercase(), i.albums, i.tracks))
                    .collect();
                let Pick::Family(family) = g.row.pick else { panic!("{:?}", g.row) };
                format!("{family:?} {}/{}: {}", g.row.albums, g.row.tracks, genres.join(", "))
            })
            .collect()
    }

    #[test]
    fn families_with_their_albums_and_tracks() {
        let lib = lib();
        let genres = Genres::of(&lib, &Own::new());
        let all = vec![true; lib.tracks.len()];
        // A track of two genres of one family counts once in it.
        assert_eq!(
            told(&families(&lib, &genres, &all, None)),
            [
                "Metal 2/3: power metal 2/3, heavy metal 1/1",
                "Rock 1/3: рок 1/3",
                "Other 1/1: audiobook 1/1",
                "Unnamed 1/1: ",
            ]
        );
        // By the tracks, the fewest first; the last two stay last.
        let sort = Sort { column: 2, descending: false };
        let rows = families(&lib, &genres, &all, Some(sort));
        assert_eq!(told(&rows)[0], "Metal 2/3: heavy metal 1/1, power metal 2/3");
        assert_eq!(rows[3].row.pick, Pick::Family(Family::Unnamed));
        // Only what is shown.
        let shown: Vec<bool> = lib.tracks.iter().map(|t| t.artist == "Destinia").collect();
        let rows = families(&lib, &genres, &shown, None);
        assert_eq!(told(&rows), ["Metal 1/1: heavy metal 1/1, power metal 1/1"]);
        assert!(has(&rows, &Pick::Genre("heavy metal".into())));
        assert!(!has(&rows, &Pick::Family(Family::Rock)));
    }

    #[test]
    fn a_pick_holds_its_tracks() {
        let lib = lib();
        let genres = Genres::of(&lib, &Own::new());
        let held = |p: Pick| {
            (0..lib.tracks.len())
                .filter(|&t| p.holds(&lib, Some(&genres), t as TrackId))
                .map(|t| lib.tracks[t].artist.as_str())
                .collect::<Vec<_>>()
        };
        assert_eq!(held(Pick::Family(Family::Metal)).len(), 3);
        assert_eq!(held(Pick::Genre("heavy metal".into())), ["Destinia"]);
        assert_eq!(held(Pick::Family(Family::Unnamed)), ["Aqua"]);
    }

    #[test]
    fn a_family_of_ones_own_is_kept_only_when_it_differs() {
        let mut s = Settings::default();
        put_in(&mut s, "ethno", Family::Ambient);
        assert_eq!(s.genre_families["ethno"], Family::Ambient);
        put_in(&mut s, "ethno", Family::Folk);
        assert!(s.genre_families.is_empty());
    }
}
