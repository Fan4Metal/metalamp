//! The playlist on the right: a search field over the list,
//! "N. Artist – Title" and the length of each, the entry playing in the
//! accent, the total at the bottom. Rows are selected as in the tables
//! (Ctrl, Shift), dragged to another place, removed with Delete; a double
//! click or Enter plays one; the right button opens a menu. The playlists'
//! button lists the saved playlists and those of the library's folders (a
//! click opens one, the cross deletes or takes it out). Under the list,
//! the cover of the track playing (a button in the bar hides it; a click
//! on it opens the file info), or in its place the track's lyrics (the
//! microphone's button, `ui/lyrics.rs`).

use crate::ui::font;
use std::collections::BTreeSet;
use std::sync::Arc;

use egui::emath::GuiRounding as _;
use egui::{Align2, FontId, Key, Modifiers, Rect, Sense, TextureHandle, Ui, pos2, vec2};

use crate::keymap::{Cmd, with_key};
use crate::library::Library;
use crate::library::outside::Loose;
use crate::player::Player;
use crate::settings::UnderShows;
use crate::ui::icons::{self, Icon};
use crate::ui::table::{self, ROW_HEIGHT};
use crate::{format, palette};

const HEADER: f32 = 36.0;
const FOOTER: f32 = 24.0;
/// The row over the list that says it is a mix.
const MIX: f32 = 24.0;
/// The cover under the list: its largest side, its margins, and the
/// least the list keeps above it (else the cover is left out).
const COVER_MAX: f32 = 360.0;
const COVER_PAD: f32 = 10.0;
const COVER_MIN_LIST: f32 = 4.0 * ROW_HEIGHT;
/// The room round the playlists' list in their menu, and the rows it shows
/// before it scrolls.
const SAVED_MARGIN: f32 = 4.0;
const MENU_ROWS: f32 = 12.0;
/// The playlists' menu's width.
const MENU_WIDTH: f32 = 320.0;
/// How long the saved playlists' names are kept before the folder is read
/// again (they change when saved or deleted here, or by hand).
const SAVED_FOR: std::time::Duration = std::time::Duration::from_secs(1);

#[derive(Default)]
pub struct PlaylistView {
    pub query: String,
    /// Selected entries, as indices into the playlist.
    selected: BTreeSet<usize>,
    anchor: Option<usize>,
    /// The playlist takes the keys (it was clicked last).
    pub focused: bool,
    /// Rows being dragged: where the drag started.
    dragging: bool,
    /// Shift+arrows: the entry the range grows from and the one the keys
    /// left it at (the anchor then; a click elsewhere starts anew).
    shift_range: Option<(usize, usize)>,
    scroll_to: Option<usize>,
    /// The playlist's revision the selection belongs to.
    revision: u64,
    /// The rows as last built.
    rows: Option<Arc<Rows>>,
    /// The tracks of the entries the library does not hold.
    pub loose: Loose,
    /// The longer side of the cover under the list in the frame before, in
    /// the screen's pixels; 0 when it was not shown.
    pub cover_px: u32,
    /// The name typed in the playlists' menu to save the list under.
    save_name: String,
    /// The search field takes the focus (Ctrl+F without the library).
    pub focus_search: bool,
    /// The window shows no library (the player and playlist layout): its
    /// "Go to" items are left out.
    pub no_library: bool,
    /// The rows: their line's template (`title_format`), and whether the
    /// numbers and the lengths are shown (the settings', set by the app).
    pub format: String,
    pub numbers: bool,
    pub lengths: bool,
    /// The playlists of the section and when they were listed: the saved
    /// ones, then those in the library's folders; each file's number of
    /// tracks, with the time of the file it was counted in (read again only
    /// when the file changed).
    saved: Vec<Listed>,
    counts: std::collections::HashMap<std::path::PathBuf, (Option<std::time::SystemTime>, usize)>,
    saved_at: Option<std::time::Instant>,
    /// The panel under the list set to `UnderShows::Auto` shows the
    /// lyrics: the track has some (while they are looked for, what it
    /// showed stays, so a track's start does not blink).
    auto_lyrics: bool,
}

/// A playlist of the section: its name, its file, and whether it is saved
/// here (else one of the library's folders, which is not deleted here).
struct Listed {
    name: String,
    path: std::path::PathBuf,
    own: bool,
}

/// The rows' text and what the search leaves, built again only when the
/// playlist, the library, the search or the template changed: for every
/// entry each frame, it was a lookup and a string or two (a long list at
/// 50 frames a second while playing).
struct Rows {
    /// The playlist's revision, the library's generation, the search, the
    /// template and the revision of the files outside the library.
    key: (u64, u64, String, String, u64),
    /// Each entry's line (by the template) and length.
    lines: Vec<(String, Option<u32>)>,
    /// The entries the search leaves.
    shown: Vec<usize>,
    /// The length of them all, in ms.
    total: u64,
}

impl Rows {
    fn of(
        key: (u64, u64, String, String, u64),
        player: &Player,
        library: &Library,
        loose: &mut Loose,
        ctx: &egui::Context,
    ) -> Rows {
        let words = crate::library::query_words(&key.2);
        let entries = player.queue.entries();
        let paths: std::collections::HashSet<&std::path::Path> =
            entries.iter().map(|e| e.path.as_path()).collect();
        loose.retain(|p| paths.contains(p));
        let described: Vec<(String, String, Option<u32>)> = entries
            .iter()
            .map(|e| describe(library, loose, ctx, &e.path, &key.3))
            .collect();
        // The search finds the line, and the artist, the title and the
        // album whatever the line shows.
        let shown = (0..described.len())
            .filter(|&i| {
                words.is_empty() || {
                    let text = crate::library::search_form(&described[i].1);
                    words.iter().all(|w| text.contains(w.as_str()))
                }
            })
            .collect();
        let lines: Vec<(String, Option<u32>)> =
            described.into_iter().map(|(line, _, ms)| (line, ms)).collect();
        let total = lines.iter().filter_map(|l| l.1).map(u64::from).sum();
        Rows {
            key,
            lines,
            shown,
            total,
        }
    }
}

impl PlaylistView {
    /// The section's playlists listed again in the next frame (one saved,
    /// deleted, taken out or put back).
    pub fn list_playlists_again(&mut self) {
        self.saved_at = None;
    }

    /// The playlist is not shown: the keys go back to the library, and a
    /// drag under way is given up.
    pub fn hidden(&mut self) {
        self.focused = false;
        self.dragging = false;
        self.cover_px = 0;
    }

    /// The entries selected, in the list's order.
    pub fn selection(&self) -> Vec<usize> {
        self.selected.iter().copied().collect()
    }

    /// The entry selected last, if any.
    pub fn selected_entry(&self) -> Option<usize> {
        self.anchor
            .filter(|a| self.selected.contains(a))
            .or_else(|| self.selected.first().copied())
    }
}

/// What the playlist asks the app for.
pub enum PlaylistAction {
    Play(usize),
    ShowInFolder(usize),
    /// Open the file info window for an entry.
    Info(usize),
    /// The cover clicked: the file info window for the track playing.
    InfoPlaying,
    /// "Go to album" (`true`) or "Go to artist" in the library for an
    /// entry.
    GoTo(usize, bool),
    /// The tag editor for entries.
    EditTags(Vec<usize>),
    /// A mix of an entry's genre, from it.
    MixLike(usize),
    /// The entries' files rated.
    Rate(Vec<usize>, u8),
    /// Entries moved right after the current one.
    PlayNext(Vec<usize>),
    /// Stop after the track heard, or not.
    StopAfter,
    /// Save the list under a name.
    SaveAs(String),
    /// Open (and play) a playlist, a saved one or one of the library's
    /// folders, by its file.
    OpenFile(std::path::PathBuf),
    /// Take a playlist of the library's folders out of the section (the
    /// file stays), or put back all those taken out.
    Hide(std::path::PathBuf),
    ShowHidden,
    /// Delete a saved playlist, by its file.
    Delete(std::path::PathBuf),
    /// Save the list to a file of one's choice.
    Export,
    /// The lyrics' menu: the lyrics looked for again this way.
    Lyrics(crate::library::lyrics::How),
    /// The lyrics' menu: LRCLIB's lyrics written into the file's tag.
    SaveLyrics,
}

/// The panel under the list (the layout with the library): shown, and
/// what it shows, the cover of the track playing or its lyrics in the
/// cover's place (the settings' `playlist_under_shown`, `playlist_under`).
pub struct Under<'a> {
    pub cover: Option<&'a TextureHandle>,
    pub shown: &'a mut bool,
    pub shows: &'a mut UnderShows,
    /// Without the library (the player and playlist layout) the lyrics
    /// are in a window of their own: the microphone's button opens it.
    pub lyrics_window: &'a mut bool,
    pub lyrics: &'a crate::library::lyrics::State,
    /// LRCLIB may be asked (the setting).
    pub online: bool,
}

/// What the panel under the playlist shows, as radio items at the top of
/// its menus (the cover's and the lyrics'), then a line: the one chosen.
pub fn shows_items(ui: &mut Ui, current: UnderShows) -> Option<UnderShows> {
    let mut chosen = None;
    for s in UnderShows::ALL {
        if ui.radio(current == s, s.label()).clicked() {
            chosen = Some(s);
        }
    }
    ui.separator();
    chosen
}

/// The room of the cross that clears the search, its gap with it.
const CLEAR: f32 = 34.0;
/// The corner button's side and its room from the corner.
const SWITCH: f32 = 26.0;
const SWITCH_MARGIN: f32 = 6.0;
/// How much the corner button's ground and its icon cover, until the
/// pointer is on it.
const SWITCH_GROUND: f32 = 0.45;
const SWITCH_INK: f32 = 0.7;

/// While the pointer is over the panel under the playlist, in its top
/// right corner: one round button for the other of the two, the lyrics'
/// microphone over the cover, the cover's picture over the lyrics
/// (`lyrics_here`); three segments with "Auto" the user found bulky, and
/// "Auto" is in the menu. What it chose.
fn corner_switch(ui: &mut Ui, panel: Rect, lyrics_here: bool) -> Option<UnderShows> {
    if !ui.rect_contains_pointer(panel) {
        return None;
    }
    let rect = Rect::from_min_size(
        pos2(
            panel.right() - SWITCH_MARGIN - SWITCH,
            panel.top() + SWITCH_MARGIN,
        ),
        vec2(SWITCH, SWITCH),
    );
    let (other, icon, tip) = if lyrics_here {
        (
            UnderShows::Cover,
            Icon::Image,
            tr!("Show the cover", "Показать обложку"),
        )
    } else {
        (
            UnderShows::Lyrics,
            Icon::Mic,
            tr!("Show the lyrics", "Показать текст"),
        )
    };
    let resp = ui
        .interact(rect, egui::Id::new("under_switch"), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let fill = if resp.is_pointer_button_down_on() {
        palette::pressed()
    } else if resp.hovered() {
        palette::hover()
    } else {
        palette::card_bg()
    };
    // See-through until the pointer is on it: it lay over the lyrics'
    // first lines.
    let (ground, ink) = if resp.hovered() {
        (0.94, 1.0)
    } else {
        (SWITCH_GROUND, SWITCH_INK)
    };
    let fill = fill.gamma_multiply(ground);
    let painter = ui.painter();
    let centre = rect.center();
    painter.circle_filled(centre, SWITCH / 2.0, fill);
    painter.circle_stroke(
        centre,
        SWITCH / 2.0 - 0.5,
        egui::Stroke::new(1.0, palette::line().gamma_multiply(ground)),
    );
    let colour = if resp.hovered() {
        palette::text_bright()
    } else {
        palette::text().gamma_multiply(ink)
    };
    icons::paint(painter, icon, centre, 13.0, colour, fill);
    resp.on_hover_text(tip).clicked().then_some(other)
}

/// The line of an entry by `template` from the library or the file's tags
/// (`loose`, once read), else the file's name; what the search looks in
/// (the line, the artist, the title, the album); and its length, if known.
fn describe(
    library: &Library,
    loose: &mut Loose,
    ctx: &egui::Context,
    path: &std::path::Path,
    template: &str,
) -> (String, String, Option<u32>) {
    let track = match library.track_at(path) {
        Some(id) => library.tracks.get(id as usize),
        None => loose.track(ctx, path),
    };
    match track {
        Some(t) => {
            let line = crate::player::title_format::line(template, t);
            let search = format!("{line} {} {} {}", t.artist, t.title, t.album);
            (line, search, Some(t.duration_ms))
        }
        None => {
            let name = path
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            (name.clone(), name, None)
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn show(
    ui: &mut Ui,
    pv: &mut PlaylistView,
    player: &mut Player,
    library: &Library,
    keys: bool,
    under: Under,
    hidden: &[std::path::PathBuf],
) -> Vec<PlaylistAction> {
    let Under {
        cover,
        shown: panel_shown,
        shows,
        lyrics_window,
        lyrics,
        online,
    } = under;
    let mut actions = Vec::new();
    if pv.saved_at.is_none_or(|at| at.elapsed() >= SAVED_FOR) {
        let own = crate::player::playlists::list().into_iter().map(|(name, path)| {
            Listed {
                name,
                path,
                own: true,
            }
        });
        let found = library
            .playlists
            .iter()
            .filter(|p| !hidden.contains(p))
            .map(|path| Listed {
                name: path
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                path: path.clone(),
                own: false,
            });
        pv.saved = own.chain(found).collect();
        pv.saved_at = Some(std::time::Instant::now());
        let mut counts = std::mem::take(&mut pv.counts);
        counts.retain(|path, _| pv.saved.iter().any(|l| &l.path == path));
        for listed in &pv.saved {
            let modified = crate::player::playlists::modified(&listed.path);
            if counts
                .get(&listed.path)
                .is_none_or(|(at, _)| *at != modified)
            {
                let n = crate::player::playlists::tracks_in(&listed.path).map_or(0, |p| p.len());
                counts.insert(listed.path.clone(), (modified, n));
            }
        }
        pv.counts = counts;
    }
    if pv.revision != player.queue.revision {
        // The list changed elsewhere: indices no longer mean the same rows,
        // unless only more of the mix came after them.
        let grew = player.queue.grew_at;
        if grew != player.queue.revision || grew != pv.revision + 1 {
            pv.selected.clear();
            pv.anchor = None;
            pv.shift_range = None;
        }
        pv.revision = player.queue.revision;
    }
    let full = ui.available_rect_before_wrap();
    let painter = ui.painter().clone();
    painter.rect_filled(full, 0.0, palette::panel_bg());
    painter.line_segment(
        [full.left_top(), full.left_bottom()],
        egui::Stroke::new(1.0, palette::line()),
    );

    // The search field and Clear.
    let header = Rect::from_min_size(full.min, vec2(full.width(), HEADER));
    let mut bar = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(header.shrink2(vec2(8.0, 4.0)))
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    let clear = crate::ui::icon_button(
        &mut bar,
        Icon::Delete,
        false,
        &format!(
            "{}\n{}",
            tr!("Clear the playlist", "Очистить плейлист"),
            with_key(
                tr!("It can be brought back", "Его можно вернуть"),
                Cmd::UndoPlaylist
            ),
        ),
    );
    if clear.clicked() {
        player.clear_playlist();
    }
    // Without the library the list is the window, with nothing under it:
    // the microphone opens the lyrics' window. With it, one button shows
    // or hides the panel under the list; what it shows is chosen in the
    // panel's corner and its menu.
    if pv.no_library {
        if crate::ui::icon_button(
            &mut bar,
            Icon::Mic,
            *lyrics_window,
            tr!("The lyrics of the track playing", "Текст играющего трека"),
        )
        .clicked()
        {
            *lyrics_window = !*lyrics_window;
        }
    } else if crate::ui::icon_button(
        &mut bar,
        Icon::Image,
        *panel_shown,
        tr!(
            "The cover or the lyrics of the track playing under the playlist",
            "Обложка или текст играющего трека под плейлистом"
        ),
    )
    .clicked()
    {
        *panel_shown = !*panel_shown;
    }
    playlists_menu(
        &mut bar,
        pv,
        !player.queue.is_empty(),
        hidden.len(),
        &mut actions,
    );
    // Less the cross that clears it.
    let width = if pv.query.is_empty() {
        f32::INFINITY
    } else {
        (bar.available_width() - CLEAR).max(40.0)
    };
    let edit = egui::TextEdit::singleline(&mut pv.query)
        .hint_text(tr!("Search in the playlist", "Поиск в плейлисте"))
        .desired_width(width)
        // Its own whatever its width: the focus stays as the cross comes.
        .id(bar.id().with("playlist_search"));
    let resp = bar.add(edit);
    if std::mem::take(&mut pv.focus_search) {
        resp.request_focus();
    }
    // egui lets the field go at Esc before it is drawn.
    let escape =
        (resp.has_focus() || resp.lost_focus()) && bar.input(|i| i.key_pressed(Key::Escape));
    super::take_leaving_key(&bar, &resp);
    if escape {
        pv.query.clear();
        resp.surrender_focus();
    }
    if !pv.query.is_empty()
        && crate::ui::icon_button(
            &mut bar,
            Icon::Clear,
            false,
            tr!("Clear the search", "Очистить поиск"),
        )
        .clicked()
    {
        pv.query.clear();
    }

    // The rows the search leaves, as indices into the playlist.
    pv.loose.take_read();
    let key = (
        player.queue.revision,
        library.generation,
        pv.query.clone(),
        pv.format.clone(),
        pv.loose.revision,
    );
    if pv.rows.as_ref().is_none_or(|r| r.key != key) {
        let ctx = ui.ctx().clone();
        pv.rows = Some(Arc::new(Rows::of(key, player, library, &mut pv.loose, &ctx)));
    }
    let Some(rows) = pv.rows.clone() else {
        return actions;
    };
    let (lines, shown) = (&rows.lines, &rows.shown);
    let count = lines.len();
    // Rows are dragged only in the whole list.
    let whole = rows.key.2.trim().is_empty();
    // With a search, only the entries shown stay selected: Delete, the
    // menu and Ctrl+E act on the selection.
    if !whole {
        pv.selected.retain(|i| shown.binary_search(i).is_ok());
        if pv.anchor.is_some_and(|a| shown.binary_search(&a).is_err()) {
            pv.anchor = None;
        }
    }
    let current = player.queue.current();
    let playing = player
        .playing
        .and_then(|id| player.queue.index_of(id))
        .or(current);

    // The cover (or the lyrics) under the list, when it is shown and the
    // list keeps enough rows above it. The lyrics are as tall as the cover
    // would be, as wide as the panel.
    let side = (full.width() - 2.0 * COVER_PAD).min(COVER_MAX);
    let cover_h = side + COVER_PAD;
    let mix = player.queue.mix().map(|s| s.name());
    let mix_h = if mix.is_some() { MIX } else { 0.0 };
    let list_h = full.height() - HEADER - mix_h - FOOTER;
    let wanted = *panel_shown && !pv.no_library;
    match lyrics {
        crate::library::lyrics::State::Found(_) => pv.auto_lyrics = true,
        crate::library::lyrics::State::Looking => {}
        _ => pv.auto_lyrics = false,
    }
    // Not while they are in their window: the cover here then.
    let lyrics_here = !*lyrics_window
        && match *shows {
            UnderShows::Auto => pv.auto_lyrics,
            UnderShows::Cover => false,
            UnderShows::Lyrics => true,
        };
    let under_rect = (wanted && side > 40.0 && list_h - cover_h >= COVER_MIN_LIST).then(|| {
        let width = if lyrics_here {
            full.width() - 2.0 * COVER_PAD
        } else {
            side
        };
        Rect::from_center_size(
            pos2(full.center().x, full.bottom() - FOOTER - cover_h / 2.0),
            vec2(width, side),
        )
    });
    let body = Rect::from_min_max(
        pos2(full.left(), header.bottom() + mix_h),
        pos2(
            full.right(),
            full.bottom() - FOOTER - under_rect.map_or(0.0, |_| cover_h + COVER_PAD),
        ),
    );
    painter.rect_filled(body, 0.0, palette::list_bg());
    if let Some(name) = mix {
        let row = Rect::from_min_size(header.left_bottom(), vec2(full.width(), MIX));
        if mix_row(ui, row, &name) {
            player.queue.end_mix();
        }
    }
    let lyrics_rect = under_rect.filter(|_| lyrics_here);
    let cover_rect = under_rect.filter(|_| !lyrics_here);
    let mut chosen = None;
    if let Some(r) = lyrics_rect {
        let acts = crate::ui::lyrics::show(
            ui,
            r,
            egui::Id::new("playlist_lyrics"),
            lyrics,
            player.lyrics_at(),
            online,
            crate::ui::lyrics::Place::Panel(*shows),
        );
        for act in acts {
            match act {
                crate::ui::lyrics::Act::Seek(ms) => player.seek(ms),
                crate::ui::lyrics::Act::Shows(s) => chosen = Some(s),
                crate::ui::lyrics::Act::Hide => *panel_shown = false,
                crate::ui::lyrics::Act::ToPanel => {}
                // Moved into a window: the cover comes back here.
                crate::ui::lyrics::Act::ToWindow => *lyrics_window = true,
                crate::ui::lyrics::Act::Ask(how) => actions.push(PlaylistAction::Lyrics(how)),
                crate::ui::lyrics::Act::SaveToTag => actions.push(PlaylistAction::SaveLyrics),
            }
        }
    }
    let ppp = ui.ctx().pixels_per_point();
    let cover_px = cover_rect.map_or(0, |r| (r.width() * ppp).round() as u32);
    if pv.cover_px != cover_px {
        pv.cover_px = cover_px;
        // The cover is asked for in this size in the next frame.
        ui.ctx().request_repaint();
    }
    if let Some(r) = cover_rect {
        match cover {
            Some(t) => {
                // Pixel on pixel when the picture is of the size shown
                // (`covers::Sharp`): between them it would be blurred.
                let [w, h] = t.size();
                let scale = cover_px as f32 / w.max(h) as f32 / ppp;
                let size = vec2(w as f32 * scale, h as f32 * scale);
                let at = Rect::from_center_size(r.center(), size).min;
                let fit = Rect::from_min_size(at.round_to_pixels(ppp), size);
                egui::Image::new(egui::load::SizedTexture::new(t.id(), fit.size()))
                    .corner_radius(6.0)
                    .paint_at(ui, fit);
            }
            None => super::no_cover(&painter, r, 6.0),
        }
        let resp = ui.interact(r, egui::Id::new("playlist_cover"), Sense::click());
        if cover.is_some() {
            let resp = resp
                .clone()
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(with_key(tr!("File info", "Сведения о файле"), Cmd::Info));
            if resp.clicked() {
                actions.push(PlaylistAction::InfoPlaying);
            }
        }
        egui::Popup::context_menu(&resp)
            .id(egui::Id::new("playlist_cover_menu"))
            .show(|ui| {
                if let Some(s) = shows_items(ui, *shows) {
                    chosen = Some(s);
                    ui.close();
                }
                if !*lyrics_window
                    && ui
                        .button(tr!("Open the lyrics in a window", "Открыть текст в отдельном окне"))
                        .clicked()
                {
                    *lyrics_window = true;
                    ui.close();
                }
                ui.separator();
                if ui.button(tr!("Hide the panel", "Скрыть панель")).clicked() {
                    *panel_shown = false;
                    ui.close();
                }
            });
    }
    if let Some(r) = under_rect
        && let Some(s) = corner_switch(ui, r, lyrics_here)
    {
        chosen = Some(s);
    }
    if let Some(s) = chosen {
        *shows = s;
        // The lyrics chosen here leave their window for the panel.
        if s == UnderShows::Lyrics {
            *lyrics_window = false;
        }
    }
    // Off the window's right edge, which resizes it: the rows (they drag)
    // and the scroll bar would take its presses.
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(crate::ui::frameless::inside_edges(ui.ctx(), body))
            .id_salt("playlist_rows"),
    );
    let mut scroll = egui::ScrollArea::vertical()
        .id_salt("playlist_scroll")
        .auto_shrink([false, false]);
    if let Some(i) = pv.scroll_to.take()
        && let Some(row) = shown.iter().position(|&s| s == i)
    {
        let offset = ui
            .ctx()
            .data(|d| d.get_temp::<f32>(egui::Id::new("playlist_offset")))
            .unwrap_or(0.0);
        let top = row as f32 * ROW_HEIGHT;
        if top < offset {
            scroll = scroll.vertical_scroll_offset(top);
        } else if top + ROW_HEIGHT > offset + body.height() {
            scroll = scroll.vertical_scroll_offset(top + ROW_HEIGHT - body.height());
        }
    }
    let modifiers = ui.input(|i| i.modifiers);
    let mut clicked_row = None;
    let mut double_row = None;
    let mut secondary_row = None;
    let mut drop_slot = None;
    // Tracks dragged from the library: let go over the list, they are put
    // in at the slot (with a search, before the entry shown there).
    let from_library = egui::DragAndDrop::has_payload_of_type::<crate::ui::DraggedTracks>(ui.ctx());
    // The numbers' column, none when they are not shown.
    let number_w = if pv.numbers {
        format!("{}.", count.max(1)).len() as f32 * 7.5 + 8.0
    } else {
        0.0
    };
    let lengths = pv.lengths;
    let numbers = pv.numbers;
    let out = scroll.show_viewport(&mut child, |ui, viewport| {
        let height = (shown.len() as f32 * ROW_HEIGHT).max(viewport.height());
        // The viewport's width: less the scroll bar's.
        let width = viewport.width();
        let (area, area_resp) = ui.allocate_exact_size(vec2(width, height), Sense::click());
        let first = (viewport.top() / ROW_HEIGHT).floor().max(0.0) as usize;
        let last = ((viewport.bottom() / ROW_HEIGHT).ceil() as usize).min(shown.len());
        let painter = ui.painter();
        let font = FontId::proportional(font::TEXT);
        for (row, &i) in shown.iter().enumerate().take(last).skip(first) {
            let r = Rect::from_min_size(
                pos2(area.left(), area.top() + row as f32 * ROW_HEIGHT),
                vec2(width, ROW_HEIGHT),
            );
            let resp = ui.interact(
                r,
                egui::Id::new(("playlist_row", row)),
                Sense::click_and_drag(),
            );
            let selected = pv.selected.contains(&i);
            if selected {
                painter.rect_filled(r, 0.0, palette::selected_bg());
            } else if resp.hovered() {
                painter.rect_filled(r, 0.0, palette::hover());
            }
            let color = if Some(i) == playing {
                palette::playing()
            } else if selected {
                palette::selected_text()
            } else {
                palette::list_text()
            };
            let (text, length) = &lines[i];
            let length = length
                .filter(|_| lengths)
                .map(|ms| format::time(u64::from(ms)))
                .unwrap_or_default();
            if numbers {
                let num = painter.layout_no_wrap(
                    format!("{}.", i + 1),
                    font.clone(),
                    palette::text_weak(),
                );
                painter.galley(
                    pos2(
                        r.left() + 6.0 + number_w - num.size().x - 6.0,
                        r.center().y - num.size().y / 2.0,
                    ),
                    num,
                    palette::text_weak(),
                );
            }
            let len = painter.layout_no_wrap(length, font.clone(), color);
            let len_x = r.right() - 8.0 - len.size().x;
            let text_left = r.left() + 6.0 + number_w;
            let clip = Rect::from_min_max(pos2(text_left, r.top()), pos2(len_x - 8.0, r.bottom()));
            // Too long: cut with "…", whole in a tooltip.
            let g = crate::ui::elided(painter, text.clone(), font.clone(), color, clip.width());
            if g.elided {
                resp.clone().on_hover_text(text);
            }
            painter
                .with_clip_rect(clip.intersect(ui.clip_rect()))
                .galley(pos2(text_left, r.center().y - g.size().y / 2.0), g, color);
            painter.galley(pos2(len_x, r.center().y - len.size().y / 2.0), len, color);

            if crate::ui::double_clicked(&resp) {
                double_row = Some(i);
            } else if resp.clicked() {
                clicked_row = Some(i);
            }
            if resp.secondary_clicked() {
                secondary_row = Some(i);
            }
            if resp.drag_started() && whole {
                if !pv.selected.contains(&i) {
                    table::click_select(&mut pv.selected, &mut pv.anchor, i, Modifiers::NONE);
                }
                pv.dragging = true;
            }
        }
        // While dragging over the list: the slot under the pointer, shown
        // as a line (let go elsewhere, nothing moves); near its top or
        // bottom edge the list scrolls.
        if (pv.dragging || from_library)
            && let Some(p) = ui.ctx().pointer_latest_pos()
            && body.x_range().contains(p.x)
        {
            if body.contains(p) {
                let slot =
                    (((p.y - area.top()) / ROW_HEIGHT).round().max(0.0) as usize).min(shown.len());
                let y = area.top() + slot as f32 * ROW_HEIGHT;
                painter.line_segment(
                    [pos2(area.left(), y), pos2(area.right(), y)],
                    egui::Stroke::new(2.0, palette::accent()),
                );
                drop_slot = Some(slot);
            }
            let step = if p.y < body.top() + ROW_HEIGHT {
                6.0
            } else if p.y > body.bottom() - ROW_HEIGHT {
                -6.0
            } else {
                0.0
            };
            if step != 0.0 {
                ui.scroll_with_delta(vec2(0.0, step));
                ui.ctx().request_repaint();
            }
        }
        area_resp
    });
    ui.ctx()
        .data_mut(|d| d.insert_temp(egui::Id::new("playlist_offset"), out.state.offset.y));
    // Esc gives the drag up.
    if pv.dragging && ui.input(|i| i.key_pressed(Key::Escape)) {
        pv.dragging = false;
    }
    if from_library
        && ui.input(|i| i.pointer.any_released())
        && let Some(slot) = drop_slot
        && let Some(dragged) = egui::DragAndDrop::take_payload::<crate::ui::DraggedTracks>(ui.ctx())
    {
        let at = shown.get(slot).copied().unwrap_or(count);
        let paths = dragged.0.clone();
        let n = paths.len();
        let at = player.insert(at, paths, false);
        pv.revision = player.queue.revision;
        pv.selected = (at..at + n).collect();
        pv.anchor = Some(at);
        pv.focused = true;
    }
    if pv.dragging && ui.input(|i| i.pointer.any_released()) {
        pv.dragging = false;
        if let Some(slot) = drop_slot {
            let indices: Vec<usize> = pv.selected.iter().copied().collect();
            let n = indices.len();
            let at = player.queue.move_to(&indices, slot);
            player.refresh_preload();
            pv.revision = player.queue.revision;
            pv.selected = (at..at + n).collect();
            pv.anchor = Some(at);
        }
    }

    if let Some(i) = clicked_row.or(secondary_row.filter(|i| !pv.selected.contains(i))) {
        let place = |e: usize| shown.binary_search(&e).ok();
        match pv.anchor.and_then(place).zip(place(i)) {
            // Shift with a search: the range among the entries shown.
            Some((a, b)) if !whole && modifiers.shift => {
                if !modifiers.command {
                    pv.selected.clear();
                }
                pv.selected.extend(&shown[a.min(b)..=a.max(b)]);
            }
            _ => table::click_select(&mut pv.selected, &mut pv.anchor, i, modifiers),
        }
    }
    if let Some(i) = double_row {
        actions.push(PlaylistAction::Play(i));
    }
    let open_menu = secondary_row.is_some() || out.inner.secondary_clicked();
    egui::Popup::context_menu(&out.inner)
        .id(egui::Id::new("playlist_menu"))
        .open_memory(open_menu.then_some(egui::SetOpenCommand::Bool(true)))
        .show(|ui| {
            ui.set_min_width(200.0);
            let first = pv.selected.first().copied();
            if ui
                .add_enabled(
                    first.is_some(),
                    egui::Button::new(tr!("Play", "Воспроизвести")),
                )
                .clicked()
                && let Some(i) = first
            {
                actions.push(PlaylistAction::Play(i));
                ui.close();
            }
            if ui
                .add_enabled(
                    first.is_some(),
                    egui::Button::new(super::library::play_next_label()),
                )
                .clicked()
            {
                actions.push(PlaylistAction::PlayNext(pv.selection()));
                ui.close();
            }
            if ui
                .add_enabled(
                    !pv.selected.is_empty(),
                    super::menu_item_key(tr!("Remove", "Убрать"), "Delete"),
                )
                .clicked()
            {
                remove_selected(pv, player);
                ui.close();
            }
            // As the library's tracks' menu from here on.
            // To the library, for an entry it holds.
            let entry = pv.selected_entry();
            let known = entry
                .and_then(|i| player.queue.entries().get(i))
                .is_some_and(|e| library.track_at(&e.path).is_some());
            ui.separator();
            let go_to = if pv.no_library {
                Vec::new()
            } else {
                vec![
                    (true, super::library::go_to_album()),
                    (false, super::library::go_to_artist()),
                ]
            };
            for (to_album, label) in go_to {
                if ui.add_enabled(known, label).clicked()
                    && let Some(i) = entry
                {
                    actions.push(PlaylistAction::GoTo(i, to_album));
                    ui.close();
                }
            }
            let genre = entry
                .and_then(|i| player.queue.entries().get(i))
                .and_then(|e| library.track_at(&e.path))
                .is_some_and(|t| crate::library::genres::named(&library.tracks[t as usize].genre));
            if ui
                .add_enabled(genre, egui::Button::new(super::library::mix_like_label()))
                .clicked()
                && let Some(i) = entry
            {
                actions.push(PlaylistAction::MixLike(i));
                ui.close();
            }
            ui.add_enabled_ui(first.is_some(), |ui| {
                if let Some(n) = super::library::rating_menu(ui) {
                    actions.push(PlaylistAction::Rate(pv.selection(), n));
                    ui.close();
                }
            });
            ui.separator();
            if ui
                .add_enabled(
                    first.is_some(),
                    super::menu_item(
                        tr!("Show in folder", "Показать в папке"),
                        Cmd::ShowInFolder,
                    ),
                )
                .clicked()
                && let Some(i) = first
            {
                actions.push(PlaylistAction::ShowInFolder(i));
                ui.close();
            }
            if ui
                .add_enabled(
                    first.is_some(),
                    super::library::edit_tags(),
                )
                .clicked()
            {
                actions.push(PlaylistAction::EditTags(pv.selection()));
                ui.close();
            }
            if ui
                .add_enabled(
                    first.is_some(),
                    super::menu_item(tr!("File info…", "Сведения о файле…"), Cmd::Info),
                )
                .clicked()
                && let Some(i) = pv.selected_entry()
            {
                actions.push(PlaylistAction::Info(i));
                ui.close();
            }
            ui.separator();
            let mut stop_after = player.stop_after;
            if ui
                .add(super::menu_tick(
                    &mut stop_after,
                    tr!("Stop after the current track", "Стоп после текущего трека"),
                    Cmd::StopAfter,
                ))
                .clicked()
            {
                actions.push(PlaylistAction::StopAfter);
                ui.close();
            }
            if ui
                .button(tr!("Clear the playlist", "Очистить плейлист"))
                .clicked()
            {
                player.clear_playlist();
                ui.close();
            }
            if ui
                .add_enabled(
                    player.queue.can_undo(),
                    super::menu_item(undo_label(), Cmd::UndoPlaylist),
                )
                .clicked()
            {
                player.undo_playlist();
                ui.close();
            }
        });
    // Emptied: the way back at hand.
    if count == 0 && player.queue.can_undo() {
        let size = vec2((body.width() - 16.0).min(270.0), 26.0);
        let place = Rect::from_center_size(body.center(), size);
        let label = with_key(undo_label(), Cmd::UndoPlaylist);
        if ui.put(place, egui::Button::new(label).truncate()).clicked() {
            player.undo_playlist();
        }
    }

    // Keys, while the playlist has them.
    let keys_free = keys && !ui.ctx().memory(|m| m.focused().is_some());
    if pv.focused && keys_free {
        let rows = shown.len();
        let at = pv.anchor.and_then(|a| shown.iter().position(|&s| s == a));
        let page = ((body.height() / ROW_HEIGHT) as usize).max(1);
        if let Some(row) = table::key_move(ui, at, rows, page) {
            let i = shown[row];
            // Shift+arrows grow a range from where it started, as in the
            // tables.
            let start = match pv.shift_range {
                Some((start, end)) if pv.anchor == Some(end) => Some(start),
                _ => pv.anchor,
            }
            .and_then(|s| shown.iter().position(|&e| e == s));
            match start {
                Some(from) if modifiers.shift => {
                    let (lo, hi) = (from.min(row), from.max(row));
                    pv.selected = shown[lo..=hi].iter().copied().collect();
                    pv.shift_range = Some((shown[from], i));
                    pv.anchor = Some(i);
                }
                _ => {
                    table::click_select(&mut pv.selected, &mut pv.anchor, i, Modifiers::NONE);
                }
            }
            pv.scroll_to = Some(i);
        }
        if ui.input(|i| i.key_pressed(Key::Enter))
            && let Some(&i) = pv.selected.first()
        {
            actions.push(PlaylistAction::Play(i));
        }
        if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Delete)) {
            remove_selected(pv, player);
        }
        if ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::A)) {
            pv.selected = shown.iter().copied().collect();
        }
    }

    // The total, in the last FOOTER points (the cover may sit between
    // the list and it).
    let footer = Rect::from_min_max(pos2(full.left(), full.bottom() - FOOTER), full.max);
    let total = rows.total;
    let text = format!(
        "{} [{}]",
        crate::i18n::count(
            count as u64,
            ["track", "tracks"],
            ["трек", "трека", "треков"]
        ),
        format::total_duration(total)
    );
    painter.text(
        pos2(footer.left() + 10.0, footer.center().y),
        Align2::LEFT_CENTER,
        text,
        FontId::proportional(font::NOTE),
        palette::text_weak(),
    );
    if let Some(i) = playing {
        // Where the entry playing is: a click on the footer shows it.
        let r = Rect::from_center_size(
            pos2(footer.right() - 18.0, footer.center().y),
            vec2(24.0, 20.0),
        );
        let resp = ui.interact(r, egui::Id::new("playlist_locate"), Sense::click());
        if resp.hovered() {
            painter.rect_filled(r, 3.0, palette::hover());
        }
        icons::paint(
            &painter,
            Icon::Play,
            r.center(),
            10.0,
            palette::accent(),
            palette::panel_bg(),
        );
        if resp
            .on_hover_text(tr!("Show the track playing", "Показать играющий трек"))
            .clicked()
        {
            pv.query.clear();
            pv.scroll_to = Some(i);
        }
    }
    ui.advance_cursor_after_rect(full);
    actions
}

/// The row that says what the list is a mix of, with a cross to have no
/// more added to it; true when that was clicked.
fn mix_row(ui: &mut Ui, rect: Rect, name: &str) -> bool {
    let painter = ui.painter().clone();
    let y = rect.center().y;
    let ground = palette::panel_bg();
    let icon = pos2(rect.left() + 18.0, y);
    icons::paint(&painter, Icon::Shuffle, icon, 13.0, palette::accent(), ground);
    let cross = Rect::from_center_size(pos2(rect.right() - 18.0, y), vec2(24.0, 20.0));
    let left = rect.left() + 32.0;
    let galley = crate::ui::elided(
        &painter,
        tr!(format!("Mix: {name}"), format!("Подборка: {name}")),
        FontId::proportional(font::TEXT),
        palette::text(),
        cross.left() - 6.0 - left,
    );
    painter.galley(pos2(left, y - galley.size().y / 2.0), galley, palette::text());
    let words = ui.interact(rect.with_max_x(cross.left()), egui::Id::new("playlist_mix"), Sense::hover());
    words.on_hover_text(tr!(
        "The playlist is a mix: more tracks come by themselves while it plays",
        "Плейлист — подборка: пока он играет, новые треки добавляются сами"
    ));
    let resp = ui.interact(cross, egui::Id::new("playlist_mix_end"), Sense::click());
    if resp.hovered() {
        painter.rect_filled(cross, 3.0, palette::hover());
    }
    let colour = if resp.hovered() {
        palette::text_bright()
    } else {
        palette::text_weak()
    };
    icons::paint(&painter, Icon::Close, cross.center(), 11.0, colour, ground);
    resp.on_hover_text(tr!(
        "Add no more; the list stays",
        "Больше не пополнять; список останется"
    ))
    .clicked()
}

/// Taking back the playlist's last change.
fn undo_label() -> &'static str {
    tr!("Bring the last list back", "Вернуть прежний список")
}

fn remove_selected(pv: &mut PlaylistView, player: &mut Player) {
    if pv.selected.is_empty() {
        return;
    }
    let indices: Vec<usize> = pv.selected.iter().copied().collect();
    let playing_removed = player
        .playing
        .and_then(|id| player.queue.index_of(id))
        .is_some_and(|i| pv.selected.contains(&i));
    let first = indices[0];
    let next = player.queue.remove(&indices);
    if playing_removed {
        // The entry heard was removed: what came after it plays on, or,
        // paused, is the one Play starts.
        let was_playing = player.status == crate::player::Status::Playing;
        player.stop();
        match next {
            Some(i) if was_playing => player.play_index(i),
            next => player.queue.set_current(next),
        }
    } else {
        player.refresh_preload();
    }
    pv.revision = player.queue.revision;
    pv.selected.clear();
    if first < player.queue.len() {
        pv.selected.insert(first);
        pv.anchor = Some(first);
    } else {
        pv.anchor = None;
    }
}

/// The playlists' button and its menu: the list saved under a name typed
/// in, the saved playlists (a click opens one, the cross deletes it), the
/// list saved to a file of one's choice.
fn playlists_menu(
    ui: &mut Ui,
    pv: &mut PlaylistView,
    any: bool,
    hidden: usize,
    actions: &mut Vec<PlaylistAction>,
) {
    let button = crate::ui::icon_button(
        ui,
        Icon::Playlists,
        false,
        tr!(
            "Playlists: open one, save this one",
            "Плейлисты: открыть, сохранить этот"
        ),
    );
    // `METALAMP_PLAYLISTS_MENU`: open at start (GUI checks).
    if ui.ctx().cumulative_frame_nr() == 2 && std::env::var_os("METALAMP_PLAYLISTS_MENU").is_some()
    {
        egui::Popup::open_id(ui.ctx(), egui::Popup::default_response_id(&button));
    }
    egui::Popup::menu(&button)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            ui.set_min_width(MENU_WIDTH);
            ui.label(
                egui::RichText::new(tr!("Save the list as", "Сохранить список как"))
                    .small()
                    .color(palette::text_weak()),
            );
            ui.horizontal(|ui| {
                let field = ui.add(
                    egui::TextEdit::singleline(&mut pv.save_name)
                        .char_limit(crate::player::playlists::MAX_NAME)
                        .hint_text(tr!("Name", "Название"))
                        .desired_width(200.0),
                );
                let enter = super::take_leaving_key(ui, &field);
                let name = pv.save_name.trim().to_owned();
                let ok = any && !name.is_empty();
                if ui
                    .add_enabled(ok, egui::Button::new(tr!("Save", "Сохранить")))
                    .clicked()
                    || (enter && ok)
                {
                    actions.push(PlaylistAction::SaveAs(name));
                    pv.save_name.clear();
                    ui.close();
                }
            });
            if !pv.saved.is_empty() {
                ui.separator();
                ui.label(
                    egui::RichText::new(tr!("Playlists", "Плейлисты"))
                        .small()
                        .color(palette::text_weak()),
                );
                if playlist_rows(ui, pv, actions) {
                    ui.close();
                }
            }
            ui.separator();
            if ui
                .add_enabled(
                    any,
                    egui::Button::new(tr!("Save to a file…", "Сохранить в файл…")),
                )
                .clicked()
            {
                actions.push(PlaylistAction::Export);
                ui.close();
            }
            // The library's playlists taken out of the section, put back:
            // here, as the section is gone once all are.
            if hidden > 0 {
                ui.separator();
                let text = tr!(
                    format!("Put back the playlists taken out ({hidden})"),
                    format!("Вернуть убранные плейлисты ({hidden})")
                );
                if ui.button(text).clicked() {
                    actions.push(PlaylistAction::ShowHidden);
                    ui.close();
                }
            }
        });
}

/// The playlists in the playlists' menu: the saved ones, then those of
/// the library's folders (an M3U/M3U8 badge), each with its number, name,
/// number of tracks and a cross; a click on one opens it in place of the
/// list and plays it (`Open`, `OpenFile`; whether one was), the cross
/// deletes a saved one (`Delete`) or takes one of the library's out of the
/// list (`Hide`, the file staying).
fn playlist_rows(ui: &mut Ui, pv: &PlaylistView, actions: &mut Vec<PlaylistAction>) -> bool {
    let mut opened = false;
    let height = (pv.saved.len() as f32 * ROW_HEIGHT).min(MENU_ROWS * ROW_HEIGHT);
    // As wide as the menu's other rows: a popup offers all the window.
    let width = MENU_WIDTH;
    let (frame, _) =
        ui.allocate_exact_size(vec2(width, height + 2.0 * SAVED_MARGIN), Sense::hover());
    ui.painter().rect_filled(frame, 4.0, palette::list_bg());
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(frame.shrink(SAVED_MARGIN))
            .id_salt("saved_playlists"),
    );
    // Rows of `ROW_HEIGHT` with no gap, as the height counts them.
    child.spacing_mut().item_spacing.y = 0.0;
    let number_w = format!("{}.", pv.saved.len()).len() as f32 * 7.5 + 8.0;
    egui::ScrollArea::vertical()
        .id_salt("saved_playlists_scroll")
        .auto_shrink([false, false])
        .max_height(height)
        .show_rows(&mut child, ROW_HEIGHT, pv.saved.len(), |ui, range| {
            for i in range {
                let listed = &pv.saved[i];
                let name = &listed.name;
                let (r, resp) =
                    ui.allocate_exact_size(vec2(ui.available_width(), ROW_HEIGHT), Sense::click());
                let cross = Rect::from_center_size(
                    pos2(r.right() - 12.0, r.center().y),
                    vec2(20.0, ROW_HEIGHT),
                );
                // The cross deletes a saved one; one of the library's
                // folders, the user's file, is only taken out of the list.
                let delete =
                    Some(ui.interact(cross, egui::Id::new(("saved_delete", i)), Sense::click()));
                let delete_hovered = delete.as_ref().is_some_and(|d| d.hovered());
                let painter = ui.painter();
                if resp.hovered() || delete_hovered {
                    painter.rect_filled(r, 2.0, palette::hover());
                }
                let font = FontId::proportional(font::TEXT);
                let num = painter.layout_no_wrap(
                    format!("{}.", i + 1),
                    font.clone(),
                    palette::text_weak(),
                );
                painter.galley(
                    pos2(
                        r.left() + number_w - num.size().x,
                        r.center().y - num.size().y / 2.0,
                    ),
                    num,
                    palette::text_weak(),
                );
                // The number of its tracks, right of the name.
                let tracks = pv.counts.get(&listed.path).map_or(0, |(_, n)| *n);
                let count = painter.layout_no_wrap(
                    tracks.to_string(),
                    FontId::proportional(font::NOTE),
                    palette::text_weak(),
                );
                let mut count_x = cross.left() - 6.0 - count.size().x;
                painter.galley(
                    pos2(count_x, r.center().y - count.size().y / 2.0),
                    count,
                    palette::text_weak(),
                );
                // One of the library's folders: its type in a badge.
                if !listed.own {
                    let kind = listed
                        .path
                        .extension()
                        .map(|e| e.to_string_lossy().to_uppercase())
                        .unwrap_or_default();
                    let label = painter.layout_no_wrap(
                        kind,
                        FontId::proportional(font::MARK),
                        palette::text_weak(),
                    );
                    let badge = Rect::from_center_size(
                        pos2(count_x - 8.0 - label.size().x / 2.0 - 4.0, r.center().y),
                        vec2(label.size().x + 8.0, 15.0),
                    );
                    painter.rect_stroke(
                        badge,
                        3.0,
                        egui::Stroke::new(1.0, palette::line()),
                        egui::StrokeKind::Inside,
                    );
                    painter.galley(
                        badge.center() - label.size() / 2.0,
                        label,
                        palette::text_weak(),
                    );
                    count_x = badge.left() + 2.0;
                }
                let text_left = r.left() + number_w + 6.0;
                let g = crate::ui::elided(
                    painter,
                    name.clone(),
                    font,
                    palette::list_text(),
                    count_x - 8.0 - text_left,
                );
                painter.galley(
                    pos2(text_left, r.center().y - g.size().y / 2.0),
                    g,
                    palette::list_text(),
                );
                if let Some(delete) = delete {
                    let colour = if delete.hovered() {
                        palette::text_bright()
                    } else {
                        palette::text_weak()
                    };
                    icons::paint(
                        painter,
                        Icon::Close,
                        cross.center(),
                        10.0,
                        colour,
                        palette::list_bg(),
                    );
                    let tip = if listed.own {
                        tr!("Delete this playlist (into the recycle bin)", "Удалить этот плейлист (в корзину)")
                    } else {
                        tr!(
                            "Take out of the list (the file stays)",
                            "Убрать из списка (файл остаётся на месте)"
                        )
                    };
                    if delete.on_hover_text(tip).clicked() {
                        actions.push(if listed.own {
                            PlaylistAction::Delete(listed.path.clone())
                        } else {
                            PlaylistAction::Hide(listed.path.clone())
                        });
                        continue;
                    }
                }
                let tip = if listed.own {
                    tr!(
                        "Open in place of the list and play",
                        "Открыть вместо списка и воспроизвести"
                    )
                    .to_owned()
                } else {
                    format!(
                        "{}\n{}",
                        listed.path.display(),
                        tr!(
                            "Open in place of the list and play",
                            "Открыть вместо списка и воспроизвести"
                        )
                    )
                };
                if resp.on_hover_text(tip).clicked() {
                    actions.push(PlaylistAction::OpenFile(listed.path.clone()));
                    opened = true;
                }
            }
        });
    opened
}
