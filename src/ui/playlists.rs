//! The playlists in the library's left column (`Browse::Playlists`), as
//! Winamp's library has them: the saved ones, then those of the library's
//! folders (`player::playlists::Shelf`), with their tracks and length. One
//! chosen shows its albums and, in its order, its tracks; a double click
//! opens it whole in place of the playlist. Under the list, the button that
//! saves the playlist under a name or to a file.

use std::path::{Path, PathBuf};

use egui::{Align2, FontId, Key, Rect, Sense, Ui, pos2, vec2};

use crate::format::{self, natural_cmp};
use crate::library::{Library, TrackId};
use crate::palette;
use crate::player::playlists::Shelf;
use crate::settings::Settings;
use crate::ui::font;
use crate::ui::genres::Pick;
use crate::ui::icons::{self, Icon};
use crate::ui::library::{
    LibraryAction, LibraryView, Pane, arrangement, page, pane_ui, store_arrangement, store_sort,
    type_ahead, widths,
};
use crate::ui::table::{self, Column, Sort, Table};

/// The row of the button under the list, and of the words over it.
const FOOT: f32 = 38.0;
const NOTE: f32 = 20.0;

/// What a playlist's menu does with it, whole: the files the library does
/// not hold too.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Do {
    /// In place of the playlist, and play it.
    Open,
    PlayNext,
    Enqueue,
    /// A saved one, into the recycle bin.
    Delete,
    /// One of the library's folders out of the list; its file stays.
    Hide,
}

/// A playlist of the column.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub name: String,
    pub path: PathBuf,
    /// Saved here, not found in the library's folders.
    pub own: bool,
    /// Its tracks (with a search or a view, those it leaves), and the
    /// length of those the library holds.
    pub tracks: u32,
    pub length_ms: u64,
    /// Its files that are not in the library.
    pub outside: u32,
}

/// The library's tracks at `path`, an entry of a playlist: one, or all of a
/// FLAC with a sheet of its own, listed as one file; none if it is not the
/// library's.
fn known(library: &Library, path: &Path) -> Vec<TrackId> {
    if let Some(t) = library.track_at(path) {
        return vec![t];
    }
    (1..=99)
        .map_while(|n| library.track_at(&crate::library::cue::track_path(path, n)))
        .collect()
}

/// The library's tracks of the playlist at `path`, in its order.
pub fn tracks(library: &Library, shelf: &Shelf, path: &Path) -> Vec<TrackId> {
    let entries = shelf.entries(path).iter();
    entries.flat_map(|e| known(library, e)).collect()
}

/// The playlists: `all` of them, or those with tracks among those `shown`;
/// by `sort` (a column of the pane), else the saved ones first.
pub fn rows(
    library: &Library,
    shelf: &Shelf,
    shown: &[bool],
    all: bool,
    sort: Option<Sort>,
) -> Vec<Row> {
    let mut rows: Vec<Row> = shelf
        .listed
        .iter()
        .filter_map(|l| {
            let (mut outside, mut n, mut length_ms) = (0, 0, 0);
            for entry in shelf.entries(&l.path) {
                let of = known(library, entry);
                outside += u32::from(of.is_empty());
                for t in of.into_iter().filter(|&t| shown[t as usize]) {
                    n += 1;
                    length_ms += u64::from(library.tracks[t as usize].duration_ms);
                }
            }
            (all || n > 0).then(|| Row {
                name: l.name.clone(),
                path: l.path.clone(),
                own: l.own,
                tracks: if all { n + outside } else { n },
                length_ms,
                outside,
            })
        })
        .collect();
    if let Some(sort) = sort {
        rows.sort_by(|a, b| {
            let by_name = || natural_cmp(&a.name, &b.name);
            let o = match sort.column {
                1 => a.tracks.cmp(&b.tracks),
                2 => a.length_ms.cmp(&b.length_ms),
                _ => by_name(),
            };
            if sort.descending { o.reverse() } else { o }.then_with(by_name)
        });
    }
    rows
}

/// The pane; its first row is the whole library.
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
    let current = match &view.pick {
        Some(Pick::Playlist(path)) => {
            view.playlists.iter().position(|p| p.path == *path).map_or(0, |i| i + 1)
        }
        _ => 0,
    };
    let chosen = current.checked_sub(1).map(|i| &view.playlists[i]);

    // Under the list: what of the playlist is not shown, the button.
    let foot = rect.with_min_y(rect.bottom() - FOOT);
    let mut list = rect.with_max_y(foot.top());
    ui.painter().rect_filled(foot, 0.0, palette::list_bg());
    if let Some(p) = chosen.filter(|p| p.outside > 0) {
        let note = list.with_min_y(list.bottom() - NOTE);
        list.max.y = note.top();
        outside_note(ui, note, p.outside);
    }
    let button = foot.shrink2(vec2(8.0, 5.0));
    actions.extend(save_button(ui, button, &mut lv.save_name, lv.can_save));

    let columns = [
        Column::left(tr!("Playlist", "Плейлист")),
        Column::right(tr!("Tracks", "Треки")),
        Column::right(tr!("Length", "Длит.")),
    ];
    let mut w = widths(settings, "playlists", &[165.0, 52.0, 70.0]);
    let mut sort = settings.sorts.get("playlists").copied();
    let mut arranged = arrangement(settings, "playlists");
    let count = view.playlists.len() + 1;
    let all_tracks: u32 = view.artists.iter().map(|a| a.tracks).sum();
    let mut ui = pane_ui(ui, list, "playlists");
    let resp = Table {
        id: egui::Id::new("playlists"),
        columns: &columns,
        widths: &mut w,
        sort: &mut sort,
        arrangement: &mut arranged,
        rows: count,
        scroll_to: lv.scroll[0].take(),
        drag: false,
        tree: None,
    }
    .show(
        &mut ui,
        &mut |row, col| match (row.checked_sub(1).map(|i| &view.playlists[i]), col) {
            (None, 0) => tr!("Whole library", "Вся библиотека").to_owned(),
            (None, 1) => all_tracks.to_string(),
            (None, _) => String::new(),
            (Some(p), 0) => p.name.clone(),
            (Some(p), 1) => p.tracks.to_string(),
            // Not known of files outside the library: not a length of 0:00.
            (Some(p), _) if p.length_ms == 0 => String::new(),
            (Some(p), _) => format::time(p.length_ms),
        },
        &|row| (row == current, false),
    );
    if view.playlists.is_empty() {
        let text = if lv.query.is_empty() && settings.current_view().is_none() {
            tr!("No playlists yet", "Плейлистов пока нет")
        } else {
            tr!("No playlist has any of these", "Ни в одном плейлисте этого нет")
        };
        let top = list.top() + table::HEADER_HEIGHT + table::ROW_HEIGHT;
        ui.painter().text(
            pos2(list.center().x, top + 28.0),
            Align2::CENTER_CENTER,
            text,
            FontId::proportional(font::TEXT),
            palette::text_weak(),
        );
    }
    if resp.focused {
        lv.focus = Pane::Artists;
    }
    let mut choose = resp.clicked.or(resp.double_clicked).or(resp.secondary);
    let mut play = resp.double_clicked;

    // The menu is of the one chosen: the right button chooses.
    let hidden = settings.hidden_playlists.len();
    match menu(resp.area.as_ref(), resp.secondary.is_some(), chosen, hidden) {
        Some(Choice::Do(what)) => match chosen {
            Some(p) => actions.push(LibraryAction::Playlist(p.path.clone(), what)),
            None => actions.push(match what {
                Do::PlayNext => LibraryAction::PlayNext(view.tracks.clone()),
                Do::Enqueue => LibraryAction::Enqueue(view.tracks.clone()),
                _ => LibraryAction::Play { tracks: view.tracks.clone(), start: 0 },
            }),
        },
        Some(Choice::PutBack) => actions.push(LibraryAction::ShowHiddenPlaylists),
        None => {}
    }
    if keys_free && lv.focus == Pane::Artists {
        if let Some(row) = table::key_move(&ui, Some(current), count, page(list))
            && row != current
        {
            choose = Some(row);
            lv.scroll[0] = Some(row);
        }
        if ui.input(|i| i.key_pressed(Key::Enter)) {
            play = Some(current);
        }
    }
    // Letters typed over the pane: the first playlist starting with them.
    if lv.letters && lv.typed.feed(&ui) {
        let names: Vec<String> = view.playlists.iter().map(|p| p.name.to_lowercase()).collect();
        if let Some(i) = type_ahead(&names, &lv.typed.text) {
            choose = Some(i + 1);
            lv.scroll[0] = Some(i + 1);
            lv.focus = Pane::Artists;
        }
    }
    match play.map(|row| row.checked_sub(1).map(|i| view.playlists[i].path.clone())) {
        Some(Some(path)) => actions.push(LibraryAction::Playlist(path, Do::Open)),
        Some(None) => lv.play_shown = true,
        None => {}
    }
    match choose.map(|row| row.checked_sub(1).map(|i| view.playlists[i].path.clone())) {
        Some(Some(path)) => lv.choose_group(Pick::Playlist(path)),
        Some(None) => lv.choose_all(),
        None => {}
    }
    if resp.sorted {
        store_sort(settings, "playlists", sort);
        *changed = true;
    }
    if resp.resized {
        settings.columns.insert("playlists".into(), w);
        *changed = true;
    }
    if resp.arranged {
        store_arrangement(settings, "playlists", arranged, columns.len());
        *changed = true;
    }
}

/// Says that `n` of the playlist's files are not among the tracks.
fn outside_note(ui: &mut Ui, rect: Rect, n: u32) {
    ui.painter().rect_filled(rect, 0.0, palette::list_bg());
    let text = tr!(format!("Not in the library: {n}"), format!("Не из библиотеки: {n}"));
    ui.painter().text(
        pos2(rect.left() + 10.0, rect.center().y),
        Align2::LEFT_CENTER,
        text,
        FontId::proportional(font::NOTE),
        palette::text_weak(),
    );
    ui.interact(rect, ui.id().with("playlist_outside"), Sense::hover())
        .on_hover_text(tr!(
            "Files of the playlist outside the library's folders, or gone: not among the tracks \
             here, but the playlist opened whole plays those that are there",
            "Файлы плейлиста вне папок библиотеки или пропавшие: среди треков здесь их нет, но \
             открытый целиком плейлист играет те из них, что на месте"
        ));
}

/// The button that saves the playlist (`any`: it has something to save),
/// and its form: the name to save it under, or a file of one's choice.
fn save_button(ui: &mut Ui, button: Rect, name: &mut String, any: bool) -> Option<LibraryAction> {
    let painter = ui.painter().clone();
    let resp = ui.interact(button, ui.id().with("save_playlist"), Sense::click());
    let ground = if resp.hovered() {
        palette::hover()
    } else {
        palette::header_bg()
    };
    painter.rect_filled(button, 5.0, ground);
    let at = pos2(button.left() + 16.0, button.center().y);
    icons::paint(&painter, Icon::Plus, at, icons::SIZE, palette::accent(), ground);
    let left = button.left() + 32.0;
    let galley = crate::ui::elided(
        &painter,
        tr!("Save the current list…", "Сохранить текущий список…").to_owned(),
        FontId::proportional(font::TEXT),
        palette::text_bright(),
        button.right() - 8.0 - left,
    );
    let y = button.center().y - galley.size().y / 2.0;
    painter.galley(pos2(left, y), galley, palette::text_bright());
    let mut saved = None;
    egui::Popup::menu(&resp)
        .align(egui::RectAlign::TOP_START)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            saved = crate::ui::playlist::save_form(ui, name, any).map(LibraryAction::SavePlaylist);
            ui.separator();
            let file = egui::Button::new(tr!("Save to a file…", "Сохранить в файл…"));
            if ui.add_enabled(any, file).clicked() {
                saved = Some(LibraryAction::ExportPlaylist);
            }
            if saved.is_some() {
                ui.close();
            }
        });
    resp.on_hover_text(tr!(
        "Saves the playlist on the right under a name or to a file",
        "Сохраняет плейлист, что справа, под названием или в файл"
    ));
    saved
}

enum Choice {
    Do(Do),
    PutBack,
}

/// The menu of the playlist `chosen` (none: of the whole library), opened
/// where the right button was let go on a row (`open`) or on the pane's
/// free space (`area`); `hidden`: how many were taken out of the list.
fn menu(
    area: Option<&egui::Response>,
    open: bool,
    chosen: Option<&Row>,
    hidden: usize,
) -> Option<Choice> {
    let area = area?;
    let open = (open || area.secondary_clicked()).then_some(egui::SetOpenCommand::Bool(true));
    let mut choice = None;
    egui::Popup::context_menu(area)
        .id(egui::Id::new("menu_playlists"))
        .open_memory(open)
        .show(|ui| {
            ui.set_min_width(200.0);
            let mut item = |ui: &mut Ui, what: Choice, label: &str| {
                if ui.button(label).clicked() {
                    choice = Some(what);
                    ui.close();
                }
            };
            item(ui, Choice::Do(Do::Open), tr!("Play", "Воспроизвести"));
            item(ui, Choice::Do(Do::PlayNext), crate::ui::library::play_next_label());
            item(
                ui,
                Choice::Do(Do::Enqueue),
                tr!("Add to the playlist", "Добавить в плейлист"),
            );
            if let Some(p) = chosen {
                ui.separator();
                if ui.button(tr!("Show in folder", "Показать в папке")).clicked() {
                    crate::win::show_in_folder(&p.path);
                    ui.close();
                }
                if p.own {
                    item(
                        ui,
                        Choice::Do(Do::Delete),
                        tr!("Delete (into the recycle bin)", "Удалить (в корзину)"),
                    );
                } else {
                    item(
                        ui,
                        Choice::Do(Do::Hide),
                        tr!(
                            "Take out of the list (the file stays)",
                            "Убрать из списка (файл остаётся на месте)"
                        ),
                    );
                }
            }
            if hidden > 0 {
                ui.separator();
                let text = tr!(
                    format!("Put back the playlists taken out ({hidden})"),
                    format!("Вернуть убранные плейлисты ({hidden})")
                );
                item(ui, Choice::PutBack, &text);
            }
        });
    choice
}
