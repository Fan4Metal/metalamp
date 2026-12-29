//! The library's left column as genres: the switch over it (artists or
//! genres, `settings.browse`) and the genres' pane, the families
//! (`library::genres::Family`) with their albums and tracks, each
//! unfolding to its genres. A family or a genre chosen narrows the albums
//! and the tracks as an artist does; a genre's menu puts it in another
//! family (kept in the settings, the tags untouched).

use std::collections::{BTreeSet, HashMap};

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
pub const SWITCH_ICONS: f32 = 52.0;
/// Between the switch's names, or its icons.
const SWITCH_GAP: f32 = 16.0;
/// Between an icon of the switch and its name.
const SWITCH_ICON_GAP: f32 = 6.0;
/// The mix's button under the genres.
const MIX_ROW: f32 = 38.0;

/// What is chosen: a whole family, or one genre (lower-case name).
#[derive(Clone, Debug, PartialEq)]
pub enum Pick {
    Family(Family),
    Genre(String),
}

impl Pick {
    /// Whether `track` is of it.
    pub fn holds(&self, genres: &Genres, track: TrackId) -> bool {
        genres.of_track(track).iter().any(|&g| {
            let genre = &genres.list[usize::from(g)];
            match self {
                Pick::Family(f) => genre.family == *f,
                Pick::Genre(key) => genre.key == *key,
            }
        })
    }
}

/// A genre: how many albums have a track of it, how many tracks are.
#[derive(Debug, PartialEq)]
pub struct GenreRow {
    pub name: String,
    pub key: String,
    pub albums: u32,
    pub tracks: u32,
}

/// A family and its genres (none for the tracks without one).
#[derive(Debug, PartialEq)]
pub struct FamilyRow {
    pub family: Family,
    pub albums: u32,
    pub tracks: u32,
    pub genres: Vec<GenreRow>,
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
pub fn families(library: &Library, genres: &Genres, shown: &[bool], sort: Option<Sort>) -> Vec<FamilyRow> {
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
    let order = |a: (&str, u32, u32), b: (&str, u32, u32)| {
        let by_name = || natural_cmp(a.0, b.0);
        match sort {
            Some(s) => {
                let o = match s.column {
                    1 => a.1.cmp(&b.1),
                    2 => a.2.cmp(&b.2),
                    _ => by_name(),
                };
                if s.descending { o.reverse() } else { o }.then_with(by_name)
            }
            None => (b.1, b.2).cmp(&(a.1, a.2)).then_with(by_name),
        }
    };
    let mut rows: Vec<FamilyRow> = of_family
        .into_iter()
        .map(|(family, n)| FamilyRow {
            family,
            albums: n.albums,
            tracks: n.tracks,
            genres: Vec::new(),
        })
        .collect();
    for (genre, n) in genres.list.iter().zip(&of_genre) {
        if n.tracks > 0
            && genre.family != Family::Unnamed
            && let Some(row) = rows.iter_mut().find(|r| r.family == genre.family)
        {
            row.genres.push(GenreRow {
                name: genre.name.clone(),
                key: genre.key.clone(),
                albums: n.albums,
                tracks: n.tracks,
            });
        }
    }
    let last = |f: Family| match f {
        Family::Unnamed => 2,
        Family::Other => 1,
        _ => 0,
    };
    rows.sort_by(|a, b| {
        last(a.family).cmp(&last(b.family)).then_with(|| {
            order(
                (a.family.name(), a.albums, a.tracks),
                (b.family.name(), b.albums, b.tracks),
            )
        })
    });
    for row in &mut rows {
        row.genres
            .sort_by(|a, b| order((&a.name, a.albums, a.tracks), (&b.name, b.albums, b.tracks)));
    }
    rows
}

/// Whether `pick` is among `families`.
pub fn has(families: &[FamilyRow], pick: &Pick) -> bool {
    families.iter().any(|f| match pick {
        Pick::Family(family) => f.family == *family,
        Pick::Genre(key) => f.genres.iter().any(|g| g.key == *key),
    })
}

/// A row of the pane: "All", "Favourites", a family (its place) or a genre
/// (its family's place and its own).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Line {
    All,
    Favorites,
    Family(usize),
    Genre(usize, usize),
}

/// The rows shown while the families `open` are unfolded.
fn lines(view: &View, open: &BTreeSet<Family>) -> Vec<Line> {
    let mut out = vec![Line::All];
    if view.artists_offset() > 1 {
        out.push(Line::Favorites);
    }
    for (i, f) in view.families.iter().enumerate() {
        out.push(Line::Family(i));
        if open.contains(&f.family) {
            out.extend((0..f.genres.len()).map(|g| Line::Genre(i, g)));
        }
    }
    out
}

/// The row chosen: a genre's in a family folded, its family's.
pub fn current_row(view: &View, open: &BTreeSet<Family>) -> usize {
    let lines = lines(view, open);
    let of = |f: &dyn Fn(&Line) -> bool| lines.iter().position(f).unwrap_or(0);
    match &view.genre {
        Some(Pick::Family(family)) => {
            of(&|l| matches!(l, Line::Family(i) if view.families[*i].family == *family))
        }
        Some(Pick::Genre(key)) => {
            let genre = of(&|l| matches!(l, Line::Genre(i, g) if view.families[*i].genres[*g].key == *key));
            if genre > 0 {
                return genre;
            }
            of(&|l| {
                matches!(l, Line::Family(i) if view.families[*i].genres.iter().any(|g| g.key == *key))
            })
        }
        None if view.in_favorites => 1,
        None => 0,
    }
}

/// What a mix from the pane is of: what is chosen in it.
fn source_of(view: &View) -> Source {
    match &view.genre {
        Some(Pick::Family(family)) => Source::Family(*family),
        Some(Pick::Genre(key)) => {
            let mut genres = view.families.iter().flat_map(|f| &f.genres);
            let name = genres.find(|g| g.key == *key).map(|g| g.name.clone());
            Source::Genre(name.unwrap_or_else(|| key.clone()))
        }
        None if view.in_favorites => Source::Favorites,
        None => Source::All,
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

/// The row under the genres: a mix of what is chosen, and the pencil that
/// opens the window of the genres' order.
fn foot_row(ui: &mut Ui, rect: Rect, source: &Source) -> Option<Foot> {
    ui.painter().rect_filled(rect, 0.0, palette::list_bg());
    let all = rect.shrink2(vec2(8.0, 5.0));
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

/// The button that plays a mix of what is chosen.
fn mix_button(ui: &mut Ui, button: Rect, source: &Source) -> bool {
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
    resp.on_hover_text(tr!(
        "Plays a playlist picked from this that goes on by itself: what is rated high and the \
         favourites oftener, some not heard yet, no artist twice in a row",
        "Играет плейлист, подобранный из этого, и сам его пополняет: чаще — с высокой оценкой \
         и из избранного, иногда — ещё не слушанное, один исполнитель не идёт подряд"
    ));
    clicked
}

/// The switch over the column, at the search's level: what it lists,
/// artists or genres. Icons with words from where the list's text begins,
/// the chosen one's icon and a line under it in the accent, as the tabs of
/// the album's preparing; the words alone in a column too narrow for both,
/// the icons alone where the search has no room. Whether it was changed.
pub fn switch(ui: &mut Ui, rect: Rect, browse: &mut Browse) -> bool {
    let painter = ui.painter().clone();
    let by_icons = rect.width() <= SWITCH_ICONS;
    // The colour is known once the pointer is: laid out without it.
    let items = [
        (Browse::Artists, Icon::Mic, tr!("Artists", "Исполнители")),
        (Browse::Genres, Icon::Note, tr!("Genres", "Жанры")),
    ]
    .map(|(which, icon, label)| {
        let font = FontId::proportional(font::LIST);
        let name = painter.layout_no_wrap(label.to_owned(), font, Color32::PLACEHOLDER);
        (which, icon, label, name)
    });
    let beside = icons::SIZE + SWITCH_ICON_GAP;
    let words: f32 = items.iter().map(|(.., name)| name.size().x).sum();
    let with_icons = by_icons || words + 2.0 * beside + SWITCH_GAP <= rect.width();
    let mut changed = false;
    let mut x = rect.left();
    for (which, icon, label, name) in items {
        let width = if by_icons {
            icons::SIZE
        } else if with_icons {
            beside + name.size().x
        } else {
            name.size().x
        };
        let mark = Rect::from_x_y_ranges(x..=x + width, rect.y_range());
        x = mark.right() + SWITCH_GAP;
        // Half the gap on either side is the word's too, not the window's edge.
        let zone = mark.expand2(vec2(SWITCH_GAP / 2.0, 0.0));
        let resp = ui.interact(
            zone.with_min_x(zone.left().max(rect.left())),
            ui.id().with(("browse", which as u8)),
            Sense::click(),
        );
        let on = *browse == which;
        let colour = if on {
            palette::text_bright()
        } else if resp.hovered() {
            palette::text()
        } else {
            palette::text_weak()
        };
        if with_icons {
            let at = pos2(mark.left() + icons::SIZE / 2.0, mark.center().y);
            let colour = if on { palette::accent() } else { colour };
            icons::paint(&painter, icon, at, icons::SIZE, colour, palette::panel_bg());
        }
        if !by_icons {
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
            *browse = which;
            changed = true;
        }
        let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
        if by_icons {
            resp.on_hover_text(label);
        }
    }
    changed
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
    let foot = rect.with_min_y(rect.bottom() - MIX_ROW);
    let rect = rect.with_max_y(foot.top());
    match foot_row(ui, foot, &source) {
        Some(Foot::Mix) => actions.push(LibraryAction::Mix(source.clone())),
        Some(Foot::Order) => actions.push(LibraryAction::GenreOrder(None)),
        None => {}
    }
    let columns = [
        Column::left(tr!("Genre", "Жанр")),
        Column::right(tr!("Albums", "Альбомы")),
        Column::right(tr!("Tracks", "Треки")),
    ];
    let mut w = widths(settings, "genres", &[175.0, 62.0, 55.0]);
    let mut sort = settings.sorts.get("genres").copied();
    let mut arranged = arrangement(settings, "genres");
    let shown = lines(view, &lv.open_families);
    let current = current_row(view, &lv.open_families);
    let total_tracks: u32 = view.artists.iter().map(|a| a.tracks).sum();
    let genres: usize = view.families.iter().map(|f| f.genres.len()).sum();
    let mut ui = pane_ui(ui, rect, "genres");
    let resp = Table {
        id: egui::Id::new("genres"),
        columns: &columns,
        widths: &mut w,
        sort: &mut sort,
        arrangement: &mut arranged,
        rows: shown.len(),
        scroll_to: lv.scroll[0].take(),
        drag: false,
        tree: Some(&|row| match shown[row] {
            Line::All | Line::Favorites => Twig::default(),
            Line::Family(i) => Twig {
                depth: 0,
                open: (!view.families[i].genres.is_empty())
                    .then(|| lv.open_families.contains(&view.families[i].family)),
            },
            Line::Genre(..) => Twig { depth: 1, open: None },
        }),
    }
    .show(
        &mut ui,
        &mut |row, col| {
            let (name, albums, tracks) = match shown[row] {
                Line::All => {
                    let name = tr!(
                        format!("All ({genres} genres)"),
                        format!(
                            "Все ({})",
                            crate::i18n::count(
                                genres as u64,
                                ["genre", "genres"],
                                ["жанр", "жанра", "жанров"]
                            )
                        )
                    );
                    (name, view.all_albums as u32, total_tracks)
                }
                Line::Favorites => (
                    format!("★ {}", favorites_label()),
                    view.favorites.len() as u32,
                    view.favorite_tracks,
                ),
                Line::Family(i) => {
                    let f = &view.families[i];
                    (f.family.name().to_owned(), f.albums, f.tracks)
                }
                Line::Genre(i, g) => {
                    let g = &view.families[i].genres[g];
                    (g.name.clone(), g.albums, g.tracks)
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
        Line::Family(i) => Some(view.families[i].family),
        _ => None,
    });
    let mut choose = resp.clicked.or(resp.double_clicked).or(resp.secondary);
    // The genre the menu is of (the one chosen: the right button chooses).
    let menu_genre = match shown[current] {
        Line::Genre(i, g) => Some((&view.families[i].genres[g].key, view.families[i].family)),
        _ => None,
    };
    let mut extras = vec![MenuChoice::Mix];
    extras.extend(menu_genre.iter().map(|(_, f)| MenuChoice::Family(*f)));
    match context_menu(resp.area.as_ref(), resp.secondary.is_some(), "genres", &extras) {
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
                lv.open_families.insert(family);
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
        // Right unfolds the family, Left folds it (a genre's: its own,
        // which is chosen then).
        let (left, right) = ui.input(|i| {
            let key = |k| i.modifiers.is_none() && i.key_pressed(k);
            (key(Key::ArrowLeft), key(Key::ArrowRight))
        });
        if let Line::Family(i) | Line::Genre(i, _) = shown[current] {
            let family = view.families[i].family;
            let open = lv.open_families.contains(&family);
            if (left && open) || (right && !open) {
                toggle = Some(family);
            }
        }
    }
    // Letters typed over the pane: the first row starting with them.
    if lv.letters && lv.typed.feed(&ui) {
        let offset = view.artists_offset();
        let names: Vec<String> = shown[offset..]
            .iter()
            .map(|l| match *l {
                Line::Family(i) => view.families[i].family.name().to_lowercase(),
                Line::Genre(i, g) => view.families[i].genres[g].key.clone(),
                _ => String::new(),
            })
            .collect();
        if let Some(i) = type_ahead(&names, &lv.typed.text) {
            choose = Some(i + offset);
            lv.scroll[0] = Some(i + offset);
            lv.focus = Pane::Artists;
        }
    }
    let play = resp.double_clicked.is_some() || (focused && ui.input(|i| i.key_pressed(Key::Enter)));
    let mut picked = choose.map(|row| match shown[row] {
        Line::All | Line::Favorites => (shown[row], None),
        Line::Family(i) => (shown[row], Some(Pick::Family(view.families[i].family))),
        Line::Genre(i, g) => {
            let key = view.families[i].genres[g].key.clone();
            (shown[row], Some(Pick::Genre(key)))
        }
    });
    if let Some(family) = toggle
        && !lv.open_families.remove(&family)
    {
        lv.open_families.insert(family);
    } else if let Some(family) = toggle
        && let Line::Genre(i, _) = shown[current]
        && view.families[i].family == family
    {
        // Folded with one of its genres chosen: the family is.
        picked = Some((Line::Family(i), Some(Pick::Family(family))));
    }
    match picked {
        Some((_, Some(pick))) => lv.choose_genre(pick),
        Some((Line::Favorites, _)) => lv.choose_favorites(),
        Some(_) => lv.choose_all(),
        None => {}
    }
    if play {
        lv.play_shown = true;
    }
    if resp.sorted {
        store_sort(settings, "genres", sort);
        *changed = true;
    }
    if resp.resized {
        settings.columns.insert("genres".into(), w);
        *changed = true;
    }
    if resp.arranged {
        store_arrangement(settings, "genres", arranged, columns.len());
        *changed = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::Track;
    use crate::library::genres::Own;

    /// The other list is chosen by a click on its name or its icon, none
    /// by one past them.
    #[test]
    fn the_switch_goes_by_its_words() {
        for width in [SWITCH_ICONS, 154.0, 400.0] {
            let rect = Rect::from_min_size(pos2(6.0, 5.0), vec2(width, 26.0));
            let mut renderer = crate::ui::raster::Renderer::new(1.0);
            let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(420.0, 36.0));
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
                assert_eq!(changed, browse == Browse::Genres);
                changed
            };
            assert!(!click(rect.left() + 4.0), "the chosen one, {width}");
            let mut x = rect.left();
            while x < rect.right() && !click(x) {
                x += 6.0;
            }
            assert!(x < rect.right(), "the other one, {width}");
            if width == 400.0 {
                assert!(!click(rect.right() - 4.0), "past the names");
            }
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
    fn told(rows: &[FamilyRow]) -> Vec<String> {
        rows.iter()
            .map(|f| {
                let genres: Vec<String> = f
                    .genres
                    .iter()
                    .map(|g| format!("{} {}/{}", g.key, g.albums, g.tracks))
                    .collect();
                format!("{:?} {}/{}: {}", f.family, f.albums, f.tracks, genres.join(", "))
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
        assert_eq!(rows[3].family, Family::Unnamed);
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
                .filter(|&t| p.holds(&genres, t as TrackId))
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
