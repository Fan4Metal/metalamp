//! The media library view: a search field over three panes,
//! the artists on the left ("All" first), the albums at the top right (a
//! grid of covers or a table), the tracks under them. Choosing an artist
//! narrows the albums, an album the tracks; the search narrows all three
//! as it is typed (every word must be in the track's artist, album, title,
//! genre or year). The left column lists the genres by their families
//! or the years by their decades instead when its switch says so (`Browse`,
//! `ui/genres.rs`, `ui/years.rs`).
//!
//! What is shown is a [`View`], built only when the library, the view's
//! filter (`library::filter`, chosen in the row under the artists), the
//! search, the choice or a sort changed (a few milliseconds for 5000
//! tracks): the panes then only paint the rows in sight.

use crate::ui::font;
use crate::ui::genres::{self, Pick};
use crate::ui::playlists;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::{Align2, FontId, Key, Modifiers, Rect, Sense, Shape, Stroke, Ui, pos2, vec2};

use crate::format::{self, natural_cmp};
use crate::keymap::{Cmd, with_key};
use crate::library::covers::Covers;
use crate::library::favorites::Favorites;
use crate::library::filter::{Filter, ViewIcon};
use crate::library::genres::{Family, Genres, Own};
use crate::library::mix::Source;
use crate::library::stats::Stats;
use crate::player::playlists::Shelf;
use crate::library::{AlbumId, ArtistId, Library, TrackId, unknown_artist};
use crate::palette;
use crate::settings::{AlbumView, Browse, Settings};
use crate::ui::icons::{self, Icon};
use crate::ui::table::{self, Column, Sort, Table};

const TOP_BAR: f32 = 36.0;
/// The search's field, and the least it is left before the switch beside
/// it goes to icons.
const SEARCH: f32 = 320.0;
const LEAST_SEARCH: f32 = 130.0;
/// The row under the artists naming the view in use.
const VIEW_ROW: f32 = 26.0;
const SPLITTER: f32 = 5.0;
/// An album's cell in the grid, and its cover's side.
/// The side of a cover in the grid: `settings.cover_size` within these;
/// its cell is 16 points wider and 48 taller (the two lines of text).
pub const MIN_COVER: f32 = 96.0;
pub const MAX_COVER: f32 = 256.0;
/// What Ctrl and a wheel notch over the grid change the side by.
const COVER_STEP: f32 = 16.0;
/// The sizes the covers' button offers by the right button (English and
/// Russian names, the side).
const COVER_PRESETS: [((&str, &str), f32); 4] = [
    (("Small", "Мелкие"), 112.0),
    (("Medium", "Средние"), 152.0),
    (("Large", "Крупные"), 208.0),
    (("Largest", "Самые крупные"), 256.0),
];

/// What the library asks the app to do.
#[derive(Debug)]
pub enum LibraryAction {
    /// Replace the playlist with `tracks` and play the one at `start`.
    Play {
        tracks: Vec<TrackId>,
        start: usize,
    },
    /// Add `tracks` to the playlist's end.
    Enqueue(Vec<TrackId>),
    /// Put `tracks` right after the playlist's current entry.
    PlayNext(Vec<TrackId>),
    Rescan,
    /// Read every file's tags again, changed or not.
    ReadAll,
    AddFolder,
    RemoveFolder(usize),
    /// Open the file info window for a track.
    Info(TrackId),
    /// Open the settings window.
    Settings,
    /// Open the library's statistics.
    Statistics,
    /// Open the view editor for a new view.
    NewView,
    /// Open the view editor for the view of this name.
    EditView(String),
    /// Rate tracks: 0 (none) to 5 stars.
    Rate(Vec<TrackId>, u8),
    /// Star an album (true) or take its star away.
    Favorite(AlbumId, bool),
    /// Open the tag editor for tracks.
    EditTags(Vec<TrackId>),
    /// Open the file info on an album's tracks, all of them at once.
    AlbumInfo(Vec<TrackId>),
    /// Prepare an album (`ui::prepare`).
    Prepare(AlbumId),
    /// Look for an album's cover on the internet (`ui::cover_search`).
    FindCover(AlbumId),
    /// The albums without a cover gone through one after another.
    FindCovers,
    /// Choose a folder and prepare its album.
    PrepareFolder,
    /// Put the tags' genres in order, on the genre named if any
    /// (`ui::genre_order`).
    GenreOrder(Option<String>),
    /// Play a mix, which goes on by itself.
    Mix(crate::library::mix::Source),
    /// Play a mix of a track's genre, from the track itself (true) or not.
    MixLike(TrackId, bool),
    /// Something done with a playlist, whole, by its file.
    Playlist(PathBuf, crate::ui::playlists::Do),
    /// Save the playlist under a name.
    SavePlaylist(String),
    /// Save it to a file of one's choice.
    ExportPlaylist,
    /// Put back the playlists of the library's folders taken out.
    ShowHiddenPlaylists,
    /// Show a genre, as the tags spell it, in the genres' column.
    GoToGenre(String),
    /// "Go to album" (`to_album`) or "Go to artist": `album`'s, from
    /// `track` if a track's menu asked (it is selected there then).
    GoTo {
        album: AlbumId,
        track: Option<TrackId>,
        to_album: bool,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Pane {
    #[default]
    Artists,
    Albums,
    Tracks,
}

/// An artist in the view: how many of its albums and tracks the search
/// leaves.
pub struct ArtistRow {
    pub id: ArtistId,
    pub albums: u32,
    pub tracks: u32,
}

/// What the panes show.
pub struct View {
    pub artists: Vec<ArtistRow>,
    pub albums: Vec<AlbumId>,
    pub tracks: Vec<TrackId>,
    /// The sums of `tracks`, for the status line.
    pub length_ms: u64,
    pub bytes: u64,
    /// How long building the view took, shown in the status line.
    pub took: Duration,
    /// The chosen artist's and album's rows in `artists` and `albums`.
    pub artist_row: Option<usize>,
    pub album_row: Option<usize>,
    /// Albums in all the view's artists (the "All" row).
    pub all_albums: usize,
    /// The starred albums the view's filter and the search leave, newest
    /// first: the "Favourites" row under "All" while there are any.
    pub favorites: Vec<AlbumId>,
    /// Their tracks the filter and the search leave.
    pub(super) favorite_tracks: u32,
    /// The "Favourites" row is chosen (`artist_row` is none then).
    pub in_favorites: bool,
    /// What the left column listed as the view was built.
    pub browse: Browse,
    /// The genres by their families, or the years by their decades, when
    /// the left column lists them.
    pub groups: Vec<genres::Group>,
    /// The playlists, when it lists them.
    pub playlists: Vec<playlists::Row>,
    /// The one chosen among them.
    pub pick: Option<Pick>,
    /// Each track: left by the view's filter, the search and what is
    /// chosen among the groups.
    shown: Vec<bool>,
}

impl View {
    /// The artists' table's rows before the first artist: "All", and
    /// "Favourites" while any starred album is shown.
    pub(super) fn artists_offset(&self) -> usize {
        1 + usize::from(!self.favorites.is_empty())
    }

    fn is_favorite(&self, album: AlbumId) -> bool {
        self.favorites.contains(&album)
    }

    /// The tracks of `album` the view's filter and the search leave, in
    /// the album's order.
    fn album_tracks(&self, library: &Library, album: AlbumId) -> Vec<TrackId> {
        library.albums[album as usize]
            .tracks
            .iter()
            .copied()
            .filter(|&t| self.shown.get(t as usize).copied().unwrap_or(false))
            .collect()
    }
}

#[derive(Clone, PartialEq)]
struct ViewKey {
    /// `Library::generation`.
    library: u64,
    /// The view's filter, if one is in use.
    filter: Option<Filter>,
    /// `Stats::revision`: the plays and ratings the view was built on.
    stats: u64,
    /// `Favorites::revision`: the albums starred.
    favorites: u64,
    query: String,
    /// The "Favourites" row chosen.
    in_favorites: bool,
    artist: Option<String>,
    album: Option<String>,
    /// What the left column lists; the genre or year chosen in it.
    browse: Browse,
    pick: Option<Pick>,
    /// The user's families, while the genres are listed.
    own: Own,
    /// `Shelf::revision`, while the playlists are listed.
    shelf: u64,
    /// The artists', albums', tracks' and the groups' (or playlists')
    /// tables'.
    sorts: [Option<Sort>; 4],
}

pub struct LibraryView {
    pub query: String,
    /// The chosen artist (lower-case name) and album (`Album::key`): kept
    /// by name, so a choice survives a new scan.
    artist: Option<String>,
    album: Option<String>,
    /// The "Favourites" row chosen (no artist then).
    in_favorites: bool,
    /// The genre, year or group of them chosen (no artist then).
    pick: Option<Pick>,
    /// The families and decades unfolded in the left column.
    pub(super) open_groups: HashSet<Pick>,
    /// The name typed to save the playlist under, in the playlists' column.
    pub(super) save_name: String,
    /// The playlist has something to save (set by the app).
    pub can_save: bool,
    /// The library's genres and what they were read from (its generation,
    /// the user's families).
    genres: Option<(u64, Own, Genres)>,
    pub view: Option<View>,
    key: Option<ViewKey>,
    /// Selected rows of the tracks' table, and where a Shift range starts.
    selected: BTreeSet<usize>,
    anchor: Option<usize>,
    /// Shift+arrows: the row the range grows from and the row the keys
    /// left it at (the anchor then; a click elsewhere starts anew).
    shift_range: Option<(usize, usize)>,
    /// The pane the arrow keys move in.
    pub focus: Pane,
    pub covers: Covers,
    /// Focus the search field in the next frame (Ctrl+F).
    pub focus_search: bool,
    /// Rows to scroll into sight in the next frame.
    pub(super) scroll: [Option<usize>; 3],
    /// The tracks' table's first row after a new album or artist.
    reset_tracks: bool,
    /// Play every track shown once the view is built (an artist double
    /// clicked).
    pub(super) play_shown: bool,
    /// The artists' pane in the frame before, for `pointer_over_artists`.
    pub(super) artists_rect: Option<Rect>,
    /// Letters typed over the artists' pane go to an artist (set by the
    /// app before its own keys, which then leave the letters alone).
    pub letters: bool,
    pub(super) typed: TypeAhead,
    /// A "Go to" to finish once the view is built for it: the rows to
    /// scroll into sight, the track to select.
    going: Option<Option<TrackId>>,
}

/// The letters typed in a row, as in Windows' lists: each within
/// `TypeAhead::PAUSE` of the one before adds to the text looked for.
#[derive(Default)]
pub(super) struct TypeAhead {
    pub(super) text: String,
    at: Option<Instant>,
}

impl TypeAhead {
    const PAUSE: Duration = Duration::from_secs(1);

    /// Letters typed within `PAUSE`: a space goes to the text looked for,
    /// not to the player.
    fn under_way(&self) -> bool {
        !self.text.is_empty() && self.at.is_some_and(|at| at.elapsed() <= Self::PAUSE)
    }

    /// Takes the letters typed this frame; true when there were any. Not
    /// with Shift: Shift and a letter are the player's keys (Shift+V).
    pub(super) fn feed(&mut self, ui: &Ui) -> bool {
        let typed: String = ui.input(|i| {
            if i.modifiers.alt || i.modifiers.command || i.modifiers.shift {
                return String::new();
            }
            i.events
                .iter()
                .filter_map(|e| match e {
                    egui::Event::Text(t) => Some(t.as_str()),
                    _ => None,
                })
                .collect()
        });
        // A space only within a name ("iron maiden"), not to begin one.
        let under_way = self.under_way();
        let typed = if under_way {
            &typed
        } else {
            typed.trim_start()
        };
        if typed.is_empty() {
            return false;
        }
        let now = Instant::now();
        if !under_way {
            self.text.clear();
        }
        self.at = Some(now);
        self.text.extend(typed.chars().flat_map(char::to_lowercase));
        true
    }
}

/// The place among `names` (lower-case, in the order shown) that typing
/// `typed` (lower-case) goes to: the first name starting with it; one
/// letter typed again and again goes on through the names starting with
/// it, as in Windows' lists.
pub(super) fn type_ahead(names: &[String], typed: &str) -> Option<usize> {
    let mut chars = typed.chars();
    let first = chars.next()?;
    let repeats = chars.clone().count();
    if repeats > 0 && chars.all(|c| c == first) {
        let starting: Vec<usize> = (0..names.len())
            .filter(|&i| names[i].starts_with(first))
            .collect();
        if starting.is_empty() {
            return None;
        }
        return Some(starting[repeats % starting.len()]);
    }
    names.iter().position(|n| n.starts_with(typed))
}

impl LibraryView {
    pub fn new(ctx: &egui::Context) -> LibraryView {
        LibraryView {
            query: String::new(),
            artist: None,
            album: None,
            in_favorites: false,
            pick: None,
            open_groups: HashSet::new(),
            save_name: String::new(),
            can_save: false,
            genres: None,
            view: None,
            key: None,
            selected: BTreeSet::new(),
            anchor: None,
            shift_range: None,
            focus: Pane::Artists,
            covers: Covers::new(ctx),
            focus_search: false,
            scroll: [None; 3],
            reset_tracks: false,
            play_shown: false,
            artists_rect: None,
            letters: false,
            typed: TypeAhead::default(),
            going: None,
        }
    }

    /// "Go to album" (`to_album`) or "Go to artist" for `album`: its
    /// artist chosen, and the album too for the album; once the view is
    /// built, both scrolled into sight and `track` selected. A search or a
    /// view of the library that hides them is given up (the search
    /// cleared, the whole library shown). True when the settings changed.
    #[allow(clippy::too_many_arguments)]
    pub fn go_to(
        &mut self,
        library: &Library,
        stats: &Stats,
        settings: &mut Settings,
        album: AlbumId,
        track: Option<TrackId>,
        to_album: bool,
    ) -> bool {
        let Some(target) = go_to_target(
            library,
            stats,
            settings,
            &self.query,
            album,
            track,
            to_album,
        ) else {
            return false;
        };
        if target.clear_query {
            self.query.clear();
        }
        // The artist is among the artists: the genres give way.
        let changed = target.clear_view || settings.browse != Browse::Artists;
        if target.clear_view {
            settings.view.clear();
        }
        settings.browse = Browse::Artists;
        self.pick = None;
        self.artist = Some(target.artist);
        self.album = target.album;
        self.in_favorites = false;
        self.focus = if to_album {
            Pane::Albums
        } else {
            Pane::Artists
        };
        self.going = Some(track);
        changed
    }

    /// The genre `name` (of the statistics' map) chosen in the genres'
    /// column, its family unfolded, the whole library shown.
    pub fn go_to_genre(&mut self, settings: &mut Settings, name: &str) {
        let key = name.trim().to_lowercase();
        let family = settings
            .genre_families
            .get(&key)
            .copied()
            .unwrap_or_else(|| Family::of(&key));
        self.query.clear();
        settings.view.clear();
        settings.browse = Browse::Genres;
        if family == Family::Unnamed {
            self.choose_group(Pick::Family(family));
        } else {
            self.open_groups.insert(Pick::Family(family));
            self.choose_group(Pick::Genre(key));
        }
        self.focus = Pane::Artists;
        self.going = Some(None);
    }

    /// The rows of a "Go to" scrolled into sight and its track selected,
    /// in the first frame its view is built.
    fn finish_going(&mut self, settings: &Settings) {
        let Some(track) = self.going.take() else {
            return;
        };
        let Some(view) = &self.view else { return };
        if view.pick.is_some() {
            self.scroll[0] = Some(genres::current_row(view, &self.open_groups));
        }
        if let Some(r) = view.artist_row {
            self.scroll[0] = Some(r + view.artists_offset());
        }
        if let Some(r) = view.album_row {
            // The table has "All" first, the grid not.
            self.scroll[1] = Some(match settings.album_view {
                AlbumView::Grid => r,
                AlbumView::Table => r + 1,
            });
        }
        if let Some(row) = track.and_then(|t| view.tracks.iter().position(|&x| x == t)) {
            self.selected = BTreeSet::from([row]);
            self.anchor = Some(row);
            self.scroll[2] = Some(row);
            self.reset_tracks = false;
        }
    }

    /// Letters are being typed over the artists: Space goes to them too.
    pub fn typing_a_name(&self) -> bool {
        self.letters && self.typed.under_way()
    }

    /// Whether the pointer is over the artists' pane (with nothing laid
    /// over it there), where typed letters go to an artist.
    pub fn pointer_over_artists(&self, ctx: &egui::Context) -> bool {
        let (Some(rect), Some(pos)) = (self.artists_rect, ctx.pointer_hover_pos()) else {
            return false;
        };
        rect.contains(pos)
            && ctx
                .layer_id_at(pos)
                .is_none_or(|l| l.order == egui::Order::Background)
    }

    /// The track selected last in the tracks' table, if the view is of
    /// `library` (a scan may have swapped it since the view was built:
    /// the ids would name other tracks).
    pub fn selected_track_of(&self, library: &Arc<Library>) -> Option<TrackId> {
        self.key
            .as_ref()
            .filter(|k| k.library == library.generation)?;
        self.selected_track()
    }

    /// The tracks selected in the tracks' table, if the view is of
    /// `library` (see `selected_track_of`).
    pub fn selected_tracks_of(&self, library: &Arc<Library>) -> Vec<TrackId> {
        let (Some(key), Some(view)) = (&self.key, &self.view) else {
            return Vec::new();
        };
        if key.library != library.generation {
            return Vec::new();
        }
        self.selected
            .iter()
            .filter_map(|&r| view.tracks.get(r).copied())
            .collect()
    }

    /// The tracks whose tags Ctrl+E edits, by the pane that has the keys:
    /// the tracks' table's selection (none: the album's or the artist's
    /// tracks shown, when one is chosen); the album chosen's tracks; the
    /// artist chosen's. "All" alone gives none (the whole library is not
    /// edited by a key).
    pub fn tracks_to_edit(&self, library: &Arc<Library>) -> Vec<TrackId> {
        let selected = self.selected_tracks_of(library);
        if self.focus == Pane::Tracks && !selected.is_empty() {
            return selected;
        }
        let chosen = match self.focus {
            Pane::Artists => self.artist.is_some(),
            Pane::Albums | Pane::Tracks => self.album.is_some() || self.artist.is_some(),
        };
        match (&self.key, &self.view) {
            (Some(key), Some(view)) if chosen && key.library == library.generation => {
                view.tracks.clone()
            }
            _ => Vec::new(),
        }
    }

    /// The tracks of the album chosen, for the key that shows its info, in
    /// the album's order, if the view is of `library`; none while a track
    /// is selected, unless the albums have the keys: the track's then.
    pub fn album_to_show(&self, library: &Arc<Library>) -> Option<Vec<TrackId>> {
        if self.focus != Pane::Albums && !self.selected.is_empty() {
            return None;
        }
        self.key.as_ref().filter(|k| k.library == library.generation)?;
        let view = self.view.as_ref()?;
        Some(view.album_tracks(library, *view.albums.get(view.album_row?)?))
    }

    /// Esc: the tracks selected are let go, then the album chosen (with the
    /// albums having the keys, both at once); the artist, a filter more than
    /// a selection, stays. False when there was nothing to let go.
    pub fn deselect(&mut self) -> bool {
        self.shift_range = None;
        let tracks = !std::mem::take(&mut self.selected).is_empty();
        if tracks && self.focus != Pane::Albums {
            return true;
        }
        let album = self.album.take().is_some();
        self.reset_tracks |= album;
        tracks || album
    }

    /// The track selected last in the tracks' table, if any.
    pub fn selected_track(&self) -> Option<TrackId> {
        let row = self
            .anchor
            .filter(|a| self.selected.contains(a))
            .or_else(|| self.selected.first().copied())?;
        self.view.as_ref()?.tracks.get(row).copied()
    }

    /// The view for `library` as the search, the choice and the sorts are
    /// now; built again only when one of them changed.
    fn refresh(
        &mut self,
        library: &Arc<Library>,
        settings: &Settings,
        stats: &Stats,
        favorites: &Favorites,
        shelf: &Shelf,
    ) {
        let listed = settings.browse == Browse::Genres;
        if listed {
            let same = self
                .genres
                .as_ref()
                .is_some_and(|(g, own, _)| *g == library.generation && *own == settings.genre_families);
            if !same {
                let own = settings.genre_families.clone();
                let of = Genres::of(library, &own);
                self.genres = Some((library.generation, own, of));
            }
        }
        // One not of the list (a genre among the years) `build` gives up.
        match settings.browse {
            Browse::Artists => self.pick = None,
            Browse::Genres | Browse::Years => self.artist = None,
            Browse::Playlists => {
                self.artist = None;
                self.in_favorites = false;
            }
        }
        let lists = (settings.browse == Browse::Playlists).then_some(shelf);
        let key = ViewKey {
            library: library.generation,
            filter: settings.current_view().cloned(),
            stats: stats.revision,
            favorites: favorites.revision,
            query: self.query.clone(),
            in_favorites: self.in_favorites,
            artist: self.artist.clone(),
            album: self.album.clone(),
            browse: settings.browse,
            pick: self.pick.clone(),
            own: if listed {
                settings.genre_families.clone()
            } else {
                Own::default()
            },
            shelf: lists.map_or(0, |s| s.revision),
            sorts: [
                settings.sorts.get("artists").copied(),
                settings.sorts.get(&settings.browse.sort_key("albums")).copied(),
                settings.sorts.get(&settings.browse.sort_key("tracks")).copied(),
                settings.sorts.get(settings.browse.key()).copied(),
            ],
        };
        if self.key.as_ref() == Some(&key) {
            return;
        }
        let same_tracks = self.key.as_ref().is_some_and(|k| {
            k.library == key.library
                && k.filter == key.filter
                && k.query == key.query
                && k.in_favorites == key.in_favorites
                && k.favorites == key.favorites
                && k.artist == key.artist
                && k.pick == key.pick
                && k.own == key.own
                && k.shelf == key.shelf
                && k.album == key.album
        });
        let starred: Vec<&str> = favorites.keys().collect();
        let of = self.genres.as_ref().filter(|_| listed).map(|(.., g)| g);
        let view = build(library, stats, &starred, of, lists, &key);
        // A choice the search or a new scan took away is dropped (the
        // last star taken away: "All").
        if view.artist_row.is_none() {
            self.artist = None;
        }
        if view.pick.is_none() {
            self.pick = None;
        }
        if !view.in_favorites {
            self.in_favorites = false;
        }
        if view.album_row.is_none() {
            self.album = None;
        }
        if same_tracks {
            // Another sort: the same tracks in another order, and the
            // selection goes with them.
            if let Some(old) = &self.view {
                let row_of: HashMap<TrackId, usize> = view
                    .tracks
                    .iter()
                    .enumerate()
                    .map(|(r, &t)| (t, r))
                    .collect();
                let moved = |r: usize| old.tracks.get(r).and_then(|t| row_of.get(t)).copied();
                self.selected = self.selected.iter().filter_map(|&r| moved(r)).collect();
                self.anchor = self.anchor.and_then(moved);
            }
        } else {
            self.selected.clear();
            self.anchor = None;
        }
        self.shift_range = None;
        self.view = Some(view);
        self.key = Some(ViewKey {
            artist: self.artist.clone(),
            album: self.album.clone(),
            pick: self.pick.clone(),
            in_favorites: self.in_favorites,
            ..key
        });
    }

    pub(super) fn choose_group(&mut self, pick: Pick) {
        self.pick = Some(pick);
        self.artist = None;
        self.album = None;
        self.in_favorites = false;
        self.reset_tracks = true;
    }

    /// The "All" row of any list.
    pub(super) fn choose_all(&mut self) {
        self.pick = None;
        self.artist = None;
        self.album = None;
        self.in_favorites = false;
        self.reset_tracks = true;
    }

    fn choose_artist(&mut self, library: &Library, artist: Option<ArtistId>) {
        self.artist = artist.map(|a| library.artists[a as usize].name.to_lowercase());
        self.album = None;
        self.in_favorites = false;
        self.reset_tracks = true;
    }

    /// The "Favourites" row: the starred albums, of every artist.
    pub(super) fn choose_favorites(&mut self) {
        self.artist = None;
        self.pick = None;
        self.album = None;
        self.in_favorites = true;
        self.reset_tracks = true;
    }

    fn choose_album(&mut self, library: &Library, album: Option<AlbumId>) {
        self.album = album.map(|a| library.albums[a as usize].key.clone());
        self.reset_tracks = true;
    }
}

/// Where a "Go to" goes: the artist and album to choose (lower-case name,
/// `Album::key`) and whether the search and the library's view must be
/// given up for them to be shown.
#[derive(Debug, PartialEq)]
struct GoToTarget {
    artist: String,
    album: Option<String>,
    clear_query: bool,
    clear_view: bool,
}

fn go_to_target(
    library: &Library,
    stats: &Stats,
    settings: &Settings,
    query: &str,
    album: AlbumId,
    track: Option<TrackId>,
    to_album: bool,
) -> Option<GoToTarget> {
    let a = library.albums.get(album as usize)?;
    let artist = library
        .artists
        .iter()
        .find(|ar| ar.albums.contains(&album))?;
    // What has to stay in sight: the track, else the album or the artist.
    let wanted: Vec<TrackId> = match track {
        Some(t) => vec![t],
        None if to_album => a.tracks.clone(),
        None => artist
            .albums
            .iter()
            .flat_map(|&al| library.albums[al as usize].tracks.iter().copied())
            .collect(),
    };
    let clear_view = settings.current_view().is_some_and(|f| {
        let f = f.compile(unix_now());
        !wanted.iter().any(|&t| {
            let track = &library.tracks[t as usize];
            f.matches(track, &stats.get(&track.path))
        })
    });
    let words = crate::library::query_words(query);
    let clear_query = !words.is_empty() && !wanted.iter().any(|&t| library.matches(t, &words));
    Some(GoToTarget {
        artist: artist.name.to_lowercase(),
        album: to_album.then(|| a.key.clone()),
        clear_query,
        clear_view,
    })
}

/// Unix seconds now, for the days since a file was added.
fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Builds the view: the tracks the view's filter and the search leave,
/// the artists and albums that have any of them, each sorted; `starred`:
/// the favourite albums' keys, newest first; `genres`: the library's, when
/// the left column lists them; `shelf`: the playlists, likewise.
fn build(
    library: &Library,
    stats: &Stats,
    starred: &[&str],
    genres: Option<&Genres>,
    shelf: Option<&Shelf>,
    key: &ViewKey,
) -> View {
    let start = Instant::now();
    let words = crate::library::query_words(&key.query);
    let filter = key.filter.as_ref().map(|f| f.compile(unix_now()));
    let shown: Vec<bool> = library
        .tracks
        .iter()
        .enumerate()
        .map(|(t, track)| {
            filter
                .as_ref()
                .is_none_or(|f| f.matches(track, &stats.get(&track.path)))
                && (words.is_empty() || library.matches(t as TrackId, &words))
        })
        .collect();
    let in_album: Vec<u32> = library
        .albums
        .iter()
        .map(|a| a.tracks.iter().filter(|&&t| shown[t as usize]).count() as u32)
        .collect();

    let mut artists: Vec<ArtistRow> = library
        .artists
        .iter()
        .enumerate()
        .filter_map(|(id, a)| {
            let albums = a
                .albums
                .iter()
                .filter(|&&al| in_album[al as usize] > 0)
                .count() as u32;
            let tracks: u32 = a.albums.iter().map(|&al| in_album[al as usize]).sum();
            (tracks > 0).then_some(ArtistRow {
                id: id as ArtistId,
                albums,
                tracks,
            })
        })
        .collect();
    if let Some(sort) = key.sorts[0] {
        artists.sort_by(|a, b| {
            let o = match sort.column {
                1 => a.albums.cmp(&b.albums),
                2 => a.tracks.cmp(&b.tracks),
                _ => natural_cmp(
                    &library.artists[a.id as usize].name,
                    &library.artists[b.id as usize].name,
                ),
            };
            if sort.descending { o.reverse() } else { o }
        });
    }
    // The starred albums shown, newest first (an album gone from the
    // library is not).
    let favorites: Vec<AlbumId> = if starred.is_empty() {
        Vec::new()
    } else {
        let by_key: HashMap<&str, AlbumId> = library
            .albums
            .iter()
            .enumerate()
            .map(|(i, a)| (a.key.as_str(), i as AlbumId))
            .collect();
        starred
            .iter()
            .filter_map(|k| by_key.get(k).copied())
            .filter(|&a| in_album[a as usize] > 0)
            .collect()
    };
    let favorite_tracks = favorites.iter().map(|&a| in_album[a as usize]).sum();
    let in_favorites = key.in_favorites && !favorites.is_empty();
    let artist_row = key.artist.as_ref().filter(|_| !in_favorites).and_then(|name| {
        artists
            .iter()
            .position(|a| library.artists[a.id as usize].name.to_lowercase() == *name)
    });
    let all_albums = in_album.iter().filter(|&&n| n > 0).count();

    // The genres or years shown; the one chosen narrows the tracks, so the
    // albums that have one of them.
    let groups = match (key.browse, genres) {
        (Browse::Genres, Some(g)) => genres::families(library, g, &shown, key.sorts[3]),
        (Browse::Years, _) => crate::ui::years::decades(library, &shown, key.sorts[3]),
        _ => Vec::new(),
    };
    let playlists = shelf.map_or_else(Vec::new, |s| {
        let all = filter.is_none() && words.is_empty();
        playlists::rows(library, s, &shown, all, key.sorts[3])
    });
    // The playlist chosen: its tracks, in its order.
    let listed: Option<Vec<TrackId>> = match (&key.pick, shelf) {
        (Some(Pick::Playlist(path)), Some(s)) if playlists.iter().any(|p| p.path == *path) => {
            Some(playlists::tracks(library, s, path))
        }
        _ => None,
    };
    let pick = key
        .pick
        .clone()
        .filter(|p| listed.is_some() || (!in_favorites && genres::has(&groups, p)));
    let (shown, in_album) = match &pick {
        Some(pick) => {
            let of_list: Option<HashSet<TrackId>> =
                listed.as_ref().map(|l| l.iter().copied().collect());
            let holds = |t: TrackId| match &of_list {
                Some(l) => l.contains(&t),
                None => pick.holds(library, genres, t),
            };
            let shown: Vec<bool> = shown
                .iter()
                .enumerate()
                .map(|(t, &s)| s && holds(t as TrackId))
                .collect();
            let in_album = library
                .albums
                .iter()
                .map(|a| a.tracks.iter().filter(|&&t| shown[t as usize]).count() as u32)
                .collect();
            (shown, in_album)
        }
        None => (shown, in_album),
    };

    let mut albums: Vec<AlbumId> = match artist_row {
        Some(row) => library.artists[artists[row].id as usize]
            .albums
            .iter()
            .copied()
            .filter(|&a| in_album[a as usize] > 0)
            .collect(),
        None if in_favorites => favorites.clone(),
        None => {
            // The artists' order, each one's albums by year.
            let mut all = Vec::with_capacity(all_albums);
            for a in &library.artists {
                all.extend(
                    a.albums
                        .iter()
                        .copied()
                        .filter(|&al| in_album[al as usize] > 0),
                );
            }
            all
        }
    };
    if let Some(sort) = key.sorts[1] {
        // By the star: the favourites first, newest first, then the rest in
        // the library's order (the artists', each one's albums by year).
        let (starred_at, place): (HashMap<AlbumId, usize>, HashMap<AlbumId, usize>) =
            if sort.column == STAR_COLUMN {
                (
                    favorites.iter().enumerate().map(|(i, &a)| (a, i)).collect(),
                    albums.iter().enumerate().map(|(i, &a)| (a, i)).collect(),
                )
            } else {
                Default::default()
            };
        let rank = |album: AlbumId| starred_at.get(&album).copied().unwrap_or(usize::MAX);
        albums.sort_by(|&x, &y| {
            if sort.column == STAR_COLUMN {
                let o = rank(x).cmp(&rank(y)).then_with(|| place[&x].cmp(&place[&y]));
                return if sort.descending { o.reverse() } else { o };
            }
            let (a, b) = (&library.albums[x as usize], &library.albums[y as usize]);
            let o = match sort.column {
                1 => natural_cmp(&a.title, &b.title),
                2 => a.year.cmp(&b.year),
                // As the column shows it: the album's, as its length and size.
                3 => a.tracks.len().cmp(&b.tracks.len()),
                4 => natural_cmp(&a.genre, &b.genre),
                5 => a.length_ms.cmp(&b.length_ms),
                6 => a.size.cmp(&b.size),
                _ => natural_cmp(&a.artist, &b.artist),
            }
            .then_with(|| a.year.cmp(&b.year))
            .then_with(|| natural_cmp(&a.title, &b.title));
            if sort.descending { o.reverse() } else { o }
        });
    }
    let album_row = key.album.as_ref().and_then(|k| {
        albums
            .iter()
            .position(|&a| library.albums[a as usize].key == *k)
    });

    let mut tracks: Vec<TrackId> = Vec::new();
    let from: Vec<AlbumId> = match album_row {
        Some(row) => vec![albums[row]],
        None => albums.clone(),
    };
    if let Some(listed) = listed {
        // As the playlist has them, one listed twice too.
        let of = |t: TrackId| album_row.is_none() || library.album_of[t as usize] == from[0];
        tracks.extend(listed.into_iter().filter(|&t| shown[t as usize] && of(t)));
    } else {
        for a in from {
            tracks.extend(
                library.albums[a as usize]
                    .tracks
                    .iter()
                    .copied()
                    .filter(|&t| shown[t as usize]),
            );
        }
    }
    if let Some(sort) = key.sorts[2] {
        tracks.sort_by(|&x, &y| {
            let (a, b) = (&library.tracks[x as usize], &library.tracks[y as usize]);
            let o = match sort.column {
                0 => (a.disc, a.track).cmp(&(b.disc, b.track)),
                1 => natural_cmp(&a.title, &b.title),
                2 => a.duration_ms.cmp(&b.duration_ms),
                3 => natural_cmp(&a.album, &b.album),
                4 => a.year.cmp(&b.year),
                5 => natural_cmp(&a.artist, &b.artist),
                6 => natural_cmp(&a.genre, &b.genre),
                7 => a.bitrate.cmp(&b.bitrate),
                // The statistics, then the album's order among equals.
                col => {
                    let (sa, sb) = (stats.get(&a.path), stats.get(&b.path));
                    match col {
                        8 => sa.rating.cmp(&sb.rating),
                        9 => sa.plays.cmp(&sb.plays),
                        10 => sa.last.cmp(&sb.last),
                        _ => a.added_or_mtime().cmp(&b.added_or_mtime()),
                    }
                }
            };
            if sort.descending { o.reverse() } else { o }
        });
    }
    let length_ms = tracks
        .iter()
        .map(|&t| u64::from(library.tracks[t as usize].duration_ms))
        .sum();
    let bytes = tracks
        .iter()
        .map(|&t| library.tracks[t as usize].size)
        .sum();
    View {
        artists,
        albums,
        tracks,
        length_ms,
        bytes,
        took: start.elapsed(),
        artist_row,
        album_row,
        all_albums,
        favorites,
        favorite_tracks,
        in_favorites,
        browse: key.browse,
        groups,
        playlists,
        pick,
        shown,
    }
}

/// The name shown for an artist or album without one.
fn shown_name(name: &str, unknown: &str) -> String {
    if name.is_empty() {
        unknown.to_owned()
    } else {
        name.to_owned()
    }
}

pub(super) fn unknown_album() -> &'static str {
    tr!("Unknown album", "Неизвестный альбом")
}

/// The artists' row of the starred albums.
pub(super) fn favorites_label() -> &'static str {
    tr!("Favourites", "Избранное")
}

/// The whole library pane: the bar with the search, then the three panes.
#[allow(clippy::too_many_arguments)]
pub fn show(
    ui: &mut Ui,
    lv: &mut LibraryView,
    library: &Arc<Library>,
    settings: &mut Settings,
    stats: &Stats,
    favorites: &Favorites,
    shelf: &mut Shelf,
    scanning: bool,
    playing: Option<TrackId>,
    keys: bool,
) -> (Vec<LibraryAction>, bool) {
    let mut actions = Vec::new();
    let mut changed = false;
    if settings.browse == Browse::Playlists {
        shelf.refresh(library, &settings.hidden_playlists);
    }
    lv.refresh(library, settings, stats, favorites, shelf);
    lv.finish_going(settings);
    if std::mem::take(&mut lv.play_shown)
        && let Some(view) = &lv.view
        && !view.tracks.is_empty()
    {
        actions.push(LibraryAction::Play {
            tracks: view.tracks.clone(),
            start: 0,
        });
    }
    let full = ui.available_rect_before_wrap();
    ui.painter().rect_filled(full, 0.0, palette::panel_bg());

    let bar = Rect::from_min_size(full.min, vec2(full.width(), TOP_BAR));
    let width = settings
        .artists_width
        .clamp(160.0, (full.width() * 0.5).max(160.0));
    // The view is of the list in use when the frame began.
    let list = settings.browse;
    let column = (!library.tracks.is_empty()).then_some(width);
    top_bar(ui, bar, column, lv, settings, &mut actions, &mut changed);

    let rest = Rect::from_min_max(pos2(full.left(), bar.bottom()), full.max);
    if library.tracks.is_empty() {
        let text = if scanning {
            tr!("Reading the library…", "Чтение библиотеки…")
        } else {
            tr!(
                "No music found in the library's folders",
                "В папках библиотеки нет музыки"
            )
        };
        ui.painter().text(
            rest.center(),
            Align2::CENTER_CENTER,
            text,
            FontId::proportional(font::LIST),
            palette::text_weak(),
        );
        // No artists' pane for letters to go to.
        lv.artists_rect = None;
        ui.advance_cursor_after_rect(full);
        return (actions, changed);
    }

    // The artists on the left, the albums over the tracks on the right,
    // with strips between them that move the borders.
    let left = Rect::from_min_size(rest.min, vec2(width, rest.height()));
    // The view's row under the artists.
    let views = Rect::from_min_max(pos2(left.left(), left.bottom() - VIEW_ROW), left.max);
    let left = Rect::from_min_max(left.min, pos2(left.right(), views.top()));
    let split_v = Rect::from_min_size(
        pos2(left.right(), rest.top()),
        vec2(SPLITTER, rest.height()),
    );
    let right = Rect::from_min_max(pos2(split_v.right(), rest.top()), rest.max);
    let least = match settings.album_view {
        AlbumView::Grid => least_covers(right.height(), settings.cover_size),
        AlbumView::Table => LEAST_ALBUMS,
    };
    let height = settings
        .tracks_height
        .clamp(100.0, (right.height() - SPLITTER - least).max(100.0));
    let albums = Rect::from_min_max(
        right.min,
        pos2(right.right(), right.bottom() - height - SPLITTER),
    );
    let split_h = Rect::from_min_max(
        pos2(right.left(), albums.bottom()),
        pos2(right.right(), albums.bottom() + SPLITTER),
    );
    let tracks = Rect::from_min_max(pos2(right.left(), split_h.bottom()), right.max);

    if let Some(d) = splitter(ui, split_v, "split_artists", true) {
        settings.artists_width = (width + d).max(160.0);
        changed = true;
    }
    if let Some(d) = splitter(ui, crate::ui::frameless::off_right_edge(ui.ctx(), split_h), "split_tracks", false) {
        settings.tracks_height = (height - d).max(100.0);
        changed = true;
    }

    let keys_free = keys && !ui.ctx().memory(|m| m.focused().is_some());
    let list = match list {
        Browse::Artists => artists_pane,
        Browse::Genres | Browse::Years => genres::pane,
        Browse::Playlists => playlists::pane,
    };
    list(
        ui,
        left,
        lv,
        library,
        settings,
        keys_free,
        &mut actions,
        &mut changed,
    );
    view_row(ui, views, settings, &mut actions, &mut changed);
    match settings.album_view {
        AlbumView::Grid => albums_grid(
            ui,
            albums,
            lv,
            library,
            settings,
            keys_free,
            &mut actions,
            &mut changed,
        ),
        AlbumView::Table => albums_table(
            ui,
            albums,
            lv,
            library,
            settings,
            keys_free,
            &mut actions,
            &mut changed,
        ),
    }
    tracks_pane(
        ui,
        tracks,
        lv,
        library,
        stats,
        settings,
        keys_free,
        playing,
        &mut actions,
        &mut changed,
    );
    ui.advance_cursor_after_rect(full);
    (actions, changed)
}

/// The least height of the albums' pane.
const LEAST_ALBUMS: f32 = 140.0;

/// The covers' least height in a library `height` high: in a low window (its
/// least size) one whole row, the tracks giving way, for the height kept
/// for them left half a cover; the higher the window, the less is asked
/// for, so that there the border goes where it is dragged.
fn least_covers(height: f32, cover: f32) -> f32 {
    let row = table::HEADER_HEIGHT + cover.clamp(MIN_COVER, MAX_COVER) + 56.0;
    let low = ((600.0 - height) / 200.0).clamp(0.0, 1.0);
    egui::lerp(LEAST_ALBUMS..=row.max(LEAST_ALBUMS), low)
}

/// The row under the artists: the view in use (the whole library, or one
/// of `settings.views`) with a funnel, lit in the accent while a view
/// narrows the library; a click opens the menu of the views, "New view…"
/// and "Edit…" for the one in use.
fn view_row(
    ui: &mut Ui,
    rect: Rect,
    settings: &mut Settings,
    actions: &mut Vec<LibraryAction>,
    changed: &mut bool,
) {
    let painter = ui.painter().clone();
    let resp = ui.interact(rect, ui.id().with("view_row"), Sense::click());
    let ground = if resp.hovered() {
        palette::hover()
    } else {
        palette::header_bg()
    };
    painter.rect_filled(rect, 0.0, ground);
    painter.hline(
        rect.x_range(),
        rect.top() + 0.5,
        Stroke::new(1.0, palette::line()),
    );
    let whole = tr!("Whole library", "Вся библиотека");
    // The view's icon in its colour (the accent's by default) while it
    // narrows the library; the library's own, weak, for the whole of it.
    let (name, icon, icon_colour) = match settings.current_view() {
        Some(v) => (
            v.name.clone(),
            view_icon(v.icon),
            palette::icon_colour(v.colour),
        ),
        None => (whole.to_owned(), Icon::Library, palette::text_weak()),
    };
    let cy = rect.center().y;
    icons::paint(
        &painter,
        icon,
        pos2(rect.left() + 16.0, cy),
        icons::SIZE,
        icon_colour,
        ground,
    );
    // A small triangle at the right end: the row opens a menu.
    let cx = rect.right() - 13.0;
    painter.add(Shape::convex_polygon(
        vec![
            pos2(cx - 4.0, cy - 2.0),
            pos2(cx + 4.0, cy - 2.0),
            pos2(cx, cy + 2.5),
        ],
        palette::text_weak(),
        Stroke::NONE,
    ));
    let text_left = rect.left() + 30.0;
    let galley = crate::ui::elided(
        &painter,
        name,
        FontId::proportional(font::TEXT),
        palette::text(),
        cx - 10.0 - text_left,
    );
    painter.galley(
        pos2(text_left, cy - galley.size().y / 2.0),
        galley,
        palette::text(),
    );

    let mut pick: Option<String> = None;
    egui::Popup::menu(&resp)
        .align(egui::RectAlign::TOP_START)
        .show(|ui| {
            ui.set_min_width(VIEW_MENU_WIDTH);
            let current = settings.current_view().map(|v| v.name.as_str());
            let items = std::iter::once((None, Icon::Library, None)).chain(
                settings
                    .views
                    .iter()
                    .map(|v| (Some(v.name.as_str()), view_icon(v.icon), v.colour)),
            );
            for (i, (name, icon, colour)) in items.enumerate() {
                let shortcut = (i < 9)
                    .then(|| crate::keymap::shortcut(Cmd::View(i as u8)))
                    .filter(|k| !k.is_empty());
                let own = colour.map(|c| palette::icon_colour(Some(c)));
                let item = ViewItem {
                    icon,
                    own,
                    name: name.unwrap_or(whole),
                    on: name == current,
                    shortcut,
                };
                if view_item(ui, item) {
                    pick = Some(name.unwrap_or("").to_owned());
                    ui.close();
                }
            }
            ui.separator();
            if ui
                .button(tr!("New view…", "Новое представление…"))
                .clicked()
            {
                actions.push(LibraryAction::NewView);
                ui.close();
            }
            if let Some(name) = current
                && ui
                    .button(tr!(
                        format!("Edit “{name}”…"),
                        format!("Изменить «{name}»…")
                    ))
                    .clicked()
            {
                actions.push(LibraryAction::EditView(name.to_owned()));
                ui.close();
            }
        });
    if let Some(name) = pick
        && settings.view != name
    {
        settings.view = name;
        *changed = true;
    }
    let (first, last) = (
        crate::keymap::shortcut(Cmd::View(0)),
        crate::keymap::shortcut(Cmd::View(8)),
    );
    let text = tr!("The library's views", "Представления библиотеки");
    resp.on_hover_text(if first.is_empty() || last.is_empty() {
        text.to_owned()
    } else {
        format!("{text} ({first}…{last})")
    });
}

/// The painted icon of a view's `ViewIcon`.
pub fn view_icon(icon: ViewIcon) -> Icon {
    match icon {
        ViewIcon::Note => Icon::Note,
        ViewIcon::Film => Icon::Film,
        ViewIcon::Bolt => Icon::Bolt,
        ViewIcon::Heart => Icon::Heart,
        ViewIcon::Star => Icon::StarFilled,
        ViewIcon::Clock => Icon::Clock,
        ViewIcon::Disc => Icon::Disc,
        ViewIcon::Mic => Icon::Mic,
        ViewIcon::Headphones => Icon::Headphones,
        ViewIcon::Globe => Icon::Globe,
        ViewIcon::Folder => Icon::Folder,
    }
}

/// A line of the views' menu: the icon, the name, the shortcut on the
/// The views' menu's width.
const VIEW_MENU_WIDTH: f32 = 280.0;

/// right; the one in use on the selection's ground. True when clicked.
struct ViewItem<'a> {
    icon: Icon,
    /// The view's own colour, its icon always in it.
    own: Option<egui::Color32>,
    name: &'a str,
    on: bool,
    shortcut: Option<String>,
}

fn view_item(ui: &mut Ui, item: ViewItem) -> bool {
    let ViewItem {
        icon,
        own,
        name,
        on,
        shortcut,
    } = item;
    // The menu's width: a popup offers all the window.
    let width = ui.available_width().min(VIEW_MENU_WIDTH);
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 24.0), Sense::click());
    let painter = ui.painter();
    let ground = if on {
        palette::selected_bg()
    } else if resp.hovered() {
        palette::hover()
    } else {
        egui::Color32::TRANSPARENT
    };
    painter.rect_filled(rect, 4.0, ground);
    let text = if on {
        palette::selected_text()
    } else {
        palette::text()
    };
    let cy = rect.center().y;
    let icon_colour = match own {
        Some(c) => c,
        None if on => palette::accent(),
        None => text,
    };
    icons::paint(
        painter,
        icon,
        pos2(rect.left() + 13.0, cy),
        icons::SIZE,
        icon_colour,
        ground,
    );
    let mut right = rect.right() - 6.0;
    if let Some(keys) = shortcut {
        let g = painter.layout_no_wrap(keys, FontId::proportional(font::NOTE), palette::text_weak());
        right -= g.size().x;
        painter.galley(pos2(right, cy - g.size().y / 2.0), g, palette::text_weak());
        right -= 16.0;
    }
    let left = rect.left() + 28.0;
    let g = crate::ui::elided(
        painter,
        name.to_owned(),
        FontId::proportional(font::LIST),
        text,
        right - left,
    );
    painter.galley(pos2(left, cy - g.size().y / 2.0), g, text);
    resp.clicked()
}

/// Ctrl+1…9: the whole library (1) or a view by its place in the menu
/// (2…). True when the view changed.
pub fn choose_view(settings: &mut Settings, n: usize) -> bool {
    let name = match n {
        0 => String::new(),
        i => match settings.views.get(i - 1) {
            Some(v) => v.name.clone(),
            None => return false,
        },
    };
    if settings.view == name {
        return false;
    }
    settings.view = name;
    true
}

/// A strip between two panes; how far it was dragged this frame.
fn splitter(ui: &mut Ui, rect: Rect, id: &str, vertical: bool) -> Option<f32> {
    let resp = ui.interact(rect, ui.id().with(id), Sense::drag());
    if resp.hovered() || resp.dragged() {
        ui.ctx().set_cursor_icon(if vertical {
            egui::CursorIcon::ResizeHorizontal
        } else {
            egui::CursorIcon::ResizeVertical
        });
    }
    let d = resp.drag_delta();
    let d = if vertical { d.x } else { d.y };
    (resp.dragged() && d != 0.0).then_some(d)
}

/// The bar: the switch of the left column, `column` points wide (none
/// without a library), the search beside it over the albums, the buttons at
/// the right end.
fn top_bar(
    ui: &mut Ui,
    bar: Rect,
    column: Option<f32>,
    lv: &mut LibraryView,
    settings: &mut Settings,
    actions: &mut Vec<LibraryAction>,
    changed: &mut bool,
) {
    let inner = bar.shrink2(vec2(10.0, 4.0));
    let mut buttons = ui.new_child(
        egui::UiBuilder::new()
            .id_salt("bar_buttons")
            .max_rect(inner)
            .layout(egui::Layout::right_to_left(egui::Align::Center)),
    );
    bar_buttons(&mut buttons, settings, actions, changed);
    // What the buttons leave is the switch's and the search's.
    let mut inner = inner.with_max_x(buttons.min_rect().left() - 10.0);
    if let Some(width) = column {
        let place = bar.shrink2(vec2(6.0, 5.0));
        // As wide as the column, and the search begins where the albums do.
        let whole = place.with_max_x(bar.left() + width);
        let search = whole.right() + SPLITTER + 10.0;
        // The lens, and the cross that clears the field.
        let room = inner.right() - search - 2.0 * 28.0;
        let whole = if room < LEAST_SEARCH {
            place.with_max_x(place.left() + genres::SWITCH_ICONS)
        } else {
            whole
        };
        *changed |= genres::switch(ui, whole, &mut settings.browse);
        inner.min.x = whole.right() + SPLITTER + 10.0;
    }
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .id_salt("bar_search")
            .max_rect(inner)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    let ui = &mut child;
    let (r, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
    icons::paint(
        ui.painter(),
        Icon::Search,
        r.center(),
        icons::SIZE,
        palette::text_weak(),
        palette::panel_bg(),
    );
    let edit = egui::TextEdit::singleline(&mut lv.query)
        .hint_text(with_key(tr!("Search", "Поиск"), Cmd::Search))
        .desired_width((ui.available_width() - 28.0).clamp(40.0, SEARCH))
        .id(ui.id().with("library_search"));
    let resp = ui.add(edit);
    if std::mem::take(&mut lv.focus_search) {
        resp.request_focus();
    }
    // egui lets the field go at Esc before it is drawn.
    let escape =
        (resp.has_focus() || resp.lost_focus()) && ui.input(|i| i.key_pressed(Key::Escape));
    super::take_leaving_key(ui, &resp);
    if escape {
        lv.query.clear();
        resp.surrender_focus();
    }
    if !lv.query.is_empty()
        && crate::ui::icon_button(
            ui,
            Icon::Clear,
            false,
            tr!("Clear the search", "Очистить поиск"),
        )
        .clicked()
    {
        lv.query.clear();
    }
}

/// The bar's buttons, from its right end.
fn bar_buttons(ui: &mut Ui, settings: &mut Settings, actions: &mut Vec<LibraryAction>, changed: &mut bool) {
    if crate::ui::icon_button(
        ui,
        Icon::Settings,
        false,
        &with_key(tr!("Settings", "Настройки"), Cmd::Settings),
    )
    .clicked()
    {
        actions.push(LibraryAction::Settings);
    }
    if crate::ui::icon_button(
        ui,
        Icon::Chart,
        false,
        &with_key(
            tr!("Library statistics", "Статистика библиотеки"),
            Cmd::Statistics,
        ),
    )
    .clicked()
    {
        actions.push(LibraryAction::Statistics);
    }
    ui.add_space(8.0);
    let folders = crate::ui::icon_button(
        ui,
        Icon::Library,
        false,
        tr!("The library's folders", "Папки библиотеки"),
    );
    egui::Popup::menu(&folders).show(|ui| {
        ui.set_min_width(260.0);
        for (i, folder) in settings.library_folders.iter().enumerate() {
            ui.horizontal(|ui| {
                if crate::ui::icon_button(
                    ui,
                    Icon::Close,
                    false,
                    tr!("Remove from the library", "Убрать из библиотеки"),
                )
                .clicked()
                {
                    actions.push(LibraryAction::RemoveFolder(i));
                    ui.close();
                }
                ui.label(folder.display().to_string());
            });
        }
        if !settings.library_folders.is_empty() {
            ui.separator();
        }
        if ui
            .add(crate::ui::menu_item(
                tr!("Add a folder…", "Добавить папку…"),
                Cmd::AddFolder,
            ))
            .clicked()
        {
            actions.push(LibraryAction::AddFolder);
            ui.close();
        }
        if !settings.library_folders.is_empty()
            && ui
                .button(tr!("Read all the tags again", "Перечитать все теги"))
                .on_hover_text(tr!(
                    "Every file, also those whose size and time did not change (a tagger that keeps the files' time)",
                    "Все файлы, и те, у которых не изменились размер и время (теггер, сохраняющий время файлов)"
                ))
                .clicked()
        {
            actions.push(LibraryAction::ReadAll);
            ui.close();
        }
        ui.separator();
        if ui
            .button(tr!("Prepare an album from a folder…", "Подготовить альбом из папки…"))
            .on_hover_text(tr!(
                "Tags, cover, file and folder names of a folder's album, as the preparation's profile says (a download, before it goes into the library)",
                "Теги, обложка, имена файлов и папки альбома в папке — по профилю подготовки (например, скачанный альбом, ещё не перенесённый в библиотеку)"
            ))
            .clicked()
        {
            actions.push(LibraryAction::PrepareFolder);
            ui.close();
        }
        if ui
            .button(tr!("Albums without a cover…", "Альбомы без обложек…"))
            .on_hover_text(tr!(
                "The library's albums without a cover, or with a small one, gone through one after another, each looked for on iTunes and Deezer",
                "Альбомы библиотеки без обложки или с мелкой — подряд, с поиском каждой в iTunes и Deezer"
            ))
            .clicked()
        {
            actions.push(LibraryAction::FindCovers);
            ui.close();
        }
    });
    if crate::ui::icon_button(
        ui,
        Icon::Refresh,
        false,
        &with_key(
            tr!("Read the folders again", "Перечитать папки"),
            Cmd::Rescan,
        ),
    )
    .clicked()
    {
        actions.push(LibraryAction::Rescan);
    }
    if crate::ui::icon_button(
        ui,
        Icon::Contents,
        settings.playlist_visible,
        &with_key(tr!("The playlist", "Плейлист"), Cmd::Playlist),
    )
    .clicked()
    {
        settings.playlist_visible = !settings.playlist_visible;
        *changed = true;
    }
    ui.add_space(8.0);
    // One button for the albums' view: its icon the view shown, a click
    // the other one; the right button: both, and the covers' size.
    let table = settings.album_view == AlbumView::Table;
    let (icon, tip) = if table {
        (
            Icon::List,
            tr!(
                "Albums as a table. A click: as covers; the right button: the covers' size",
                "Альбомы таблицей. Щелчок: обложками; правая кнопка: размер обложек"
            ),
        )
    } else {
        (
            Icon::Gallery,
            tr!(
                "Albums as covers. A click: as a table; the right button: their size",
                "Альбомы обложками. Щелчок: таблицей; правая кнопка: их размер"
            ),
        )
    };
    let view = crate::ui::icon_button(ui, icon, false, tip);
    if view.clicked() {
        settings.album_view = if table {
            AlbumView::Grid
        } else {
            AlbumView::Table
        };
        *changed = true;
    }
    // An id of its own: the default one is the tooltip's, and with the
    // tooltip shown the right button's click closed the menu it opened.
    egui::Popup::context_menu(&view)
        .id(view.id.with("covers_menu"))
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            ui.set_min_width(220.0);
            for (shown, label) in [
                (AlbumView::Grid, tr!("Albums as covers", "Альбомы обложками")),
                (AlbumView::Table, tr!("Albums as a table", "Альбомы таблицей")),
            ] {
                if ui
                    .selectable_label(settings.album_view == shown, label)
                    .clicked()
                {
                    settings.album_view = shown;
                    *changed = true;
                    ui.close();
                }
            }
            ui.separator();
            for (name, size) in COVER_PRESETS {
                let on = (settings.cover_size - size).abs() < 0.5;
                if ui
                    .selectable_label(on, format!("{} · {size:.0}", tr!(name.0, name.1)))
                    .clicked()
                {
                    settings.cover_size = size;
                    settings.album_view = AlbumView::Grid;
                    *changed = true;
                    ui.close();
                }
            }
            ui.separator();
            ui.horizontal(|ui| {
                ui.label(tr!("Size", "Размер"));
                ui.spacing_mut().slider_width = 130.0;
                if ui
                    .add(
                        egui::Slider::new(&mut settings.cover_size, MIN_COVER..=MAX_COVER)
                            .step_by(8.0)
                            .fixed_decimals(0),
                    )
                    .changed()
                {
                    settings.album_view = AlbumView::Grid;
                    *changed = true;
                }
            });
        });
}

/// A pane's table in `rect`, the widths and sort kept under `name`.
pub(super) fn pane_ui(ui: &mut Ui, rect: Rect, name: &str) -> Ui {
    ui.new_child(egui::UiBuilder::new().max_rect(rect).id_salt(name))
}

/// The widths of table `name`'s columns as saved: those of a version with
/// fewer or more columns kept as far as they go, the rest the defaults; a
/// width that makes no sense (hand-edited) the column's least.
pub(super) fn widths(settings: &mut Settings, name: &str, default: &[f32]) -> Vec<f32> {
    let saved = settings.columns.get(name).map_or(&[][..], Vec::as_slice);
    default
        .iter()
        .enumerate()
        .map(|(i, &d)| match saved.get(i) {
            Some(&w) if w.is_finite() => w.max(table::MIN_WIDTH),
            _ => d,
        })
        .collect()
}

/// Rows a screen holds in a table of `rect`.
pub(super) fn page(rect: Rect) -> usize {
    ((rect.height() - table::HEADER_HEIGHT) / table::ROW_HEIGHT).max(1.0) as usize
}

#[allow(clippy::too_many_arguments)]
fn artists_pane(
    ui: &mut Ui,
    rect: Rect,
    lv: &mut LibraryView,
    library: &Library,
    settings: &mut Settings,
    keys_free: bool,
    actions: &mut Vec<LibraryAction>,
    changed: &mut bool,
) {
    lv.artists_rect = Some(rect);
    let Some(view) = &lv.view else { return };
    // A mix of what is chosen, under the list as under the genres.
    let source = match view.artist_row {
        Some(row) => Source::Artist(library.artists[view.artists[row].id as usize].name.clone()),
        None if view.in_favorites => Source::Favorites,
        None => Source::All,
    };
    let foot = rect.with_min_y(rect.bottom() - genres::MIX_ROW);
    let rect = rect.with_max_y(foot.top());
    ui.painter().rect_filled(foot, 0.0, palette::list_bg());
    if genres::mix_button(ui, foot.shrink2(vec2(8.0, 5.0)), &source) {
        actions.push(LibraryAction::Mix(source.clone()));
    }
    let columns = [
        Column::left(tr!("Artist", "Исполнитель")),
        Column::right(tr!("Albums", "Альбомы")),
        Column::right(tr!("Tracks", "Треки")),
    ];
    let mut w = widths(settings, "artists", &[150.0, 55.0, 55.0]);
    let mut sort = settings.sorts.get("artists").copied();
    let mut arranged = arrangement(settings, "artists");
    // "All", "Favourites" while any starred album is shown, the artists.
    let offset = view.artists_offset();
    let rows = view.artists.len() + offset;
    let current = match view.artist_row {
        Some(r) => r + offset,
        None if view.in_favorites => 1,
        None => 0,
    };
    let mut ui = pane_ui(ui, rect, "artists");
    let total_tracks: u32 = view.artists.iter().map(|a| a.tracks).sum();
    let resp = Table {
        id: egui::Id::new("artists"),
        columns: &columns,
        widths: &mut w,
        sort: &mut sort,
        arrangement: &mut arranged,
        rows,
        scroll_to: lv.scroll[0].take(),
        drag: false,
        tree: None,
    }
    .show(
        &mut ui,
        &mut |row, col| {
            if row == 0 {
                return match col {
                    0 => tr!(
                        format!("All ({} artists)", view.artists.len()),
                        format!(
                            "Все ({})",
                            crate::i18n::count(
                                view.artists.len() as u64,
                                ["artist", "artists"],
                                ["исполнитель", "исполнителя", "исполнителей"]
                            )
                        )
                    ),
                    1 => view.all_albums.to_string(),
                    _ => total_tracks.to_string(),
                };
            }
            if row < offset {
                return match col {
                    0 => format!("★ {}", favorites_label()),
                    1 => view.favorites.len().to_string(),
                    _ => view.favorite_tracks.to_string(),
                };
            }
            let a = &view.artists[row - offset];
            match col {
                0 => shown_name(&library.artists[a.id as usize].name, unknown_artist()),
                1 => a.albums.to_string(),
                _ => a.tracks.to_string(),
            }
        },
        &|row| (row == current, false),
    );
    if resp.focused {
        lv.focus = Pane::Artists;
    }
    let mut choose = resp.clicked.or(resp.double_clicked).or(resp.secondary);
    match context_menu(resp.area.as_ref(), resp.secondary.is_some(), "artists", &[MenuChoice::Mix]) {
        Some(MenuChoice::Mix) => actions.push(LibraryAction::Mix(source)),
        Some(MenuChoice::Play) => lv.play_shown = true,
        Some(MenuChoice::Enqueue) => actions.push(LibraryAction::Enqueue(view.tracks.clone())),
        Some(MenuChoice::PlayNext) => actions.push(LibraryAction::PlayNext(view.tracks.clone())),
        // The artist's own folder, shown in its parent; it showed the first
        // album's first track.
        Some(MenuChoice::ShowInFolder) => show_folder_of_all(library, &view.tracks, &settings.library_folders),
        _ => {}
    }
    if keys_free
        && lv.focus == Pane::Artists
        && let Some(row) = table::key_move(&ui, Some(current), rows, page(rect))
        && row != current
    {
        choose = Some(row);
        lv.scroll[0] = Some(row);
    }
    // Letters typed over the pane: the first artist starting with them.
    if lv.letters && lv.typed.feed(&ui) {
        let names: Vec<String> = view
            .artists
            .iter()
            .map(|a| {
                shown_name(&library.artists[a.id as usize].name, unknown_artist()).to_lowercase()
            })
            .collect();
        if let Some(i) = type_ahead(&names, &lv.typed.text) {
            choose = Some(i + offset);
            lv.scroll[0] = Some(i + offset);
            lv.focus = Pane::Artists;
        }
    }
    let enter = keys_free && lv.focus == Pane::Artists && ui.input(|i| i.key_pressed(Key::Enter));
    // The tracks of the artist chosen are known once the view is built
    // for it, in the next frame.
    let play = resp.double_clicked.is_some() || enter;
    match choose {
        Some(0) => lv.choose_artist(library, None),
        Some(row) if row < offset => lv.choose_favorites(),
        Some(row) => lv.choose_artist(library, Some(view.artists[row - offset].id)),
        None => {}
    }
    if play {
        lv.play_shown = true;
    }
    if resp.sorted {
        store_sort(settings, "artists", sort);
        *changed = true;
    }
    if resp.resized {
        settings.columns.insert("artists".into(), w);
        *changed = true;
    }
    if resp.arranged {
        store_arrangement(settings, "artists", arranged, columns.len());
        *changed = true;
    }
}

/// The table `name`'s columns as the settings arrange them; the albums'
/// star first unless placed elsewhere.
pub(super) fn arrangement(settings: &Settings, name: &str) -> table::Arrangement {
    let mut a = settings.arrangements.get(name).cloned().unwrap_or_default();
    if name == "albums" {
        a.lead = vec![STAR_COLUMN];
    }
    a
}

/// Keeps a table's arrangement of its `n` columns; none when as they were.
pub(super) fn store_arrangement(settings: &mut Settings, name: &str, mut a: table::Arrangement, n: usize) {
    if a.is_default(n) {
        settings.arrangements.remove(name);
    } else {
        a.lead.clear();
        settings.arrangements.insert(name.into(), a);
    }
}

pub(super) fn store_sort(settings: &mut Settings, name: &str, sort: Option<Sort>) {
    match sort {
        Some(s) => settings.sorts.insert(name.into(), s),
        None => settings.sorts.remove(name),
    };
}

/// The albums' columns; the star (a favourite) is listed last, after the
/// widths and sorts saved by place, and shown first (`arrangement`).
fn album_columns() -> [Column; 8] {
    [
        Column::left(tr!("Artist", "Исполнитель")),
        Column::left(tr!("Album", "Альбом")),
        Column::right(tr!("Year", "Год")),
        Column::right(tr!("Tracks", "Треки")),
        Column::left(tr!("Genre", "Жанр")),
        Column::right(tr!("Length", "Длительность")),
        Column::right(tr!("Size", "Размер")),
        Column::center("★"),
    ]
}

/// The albums' column of the favourites' star.
const STAR_COLUMN: usize = 7;

const ALBUM_WIDTHS: [f32; 8] = [150.0, 200.0, 50.0, 50.0, 100.0, 80.0, 80.0, 38.0];

#[allow(clippy::too_many_arguments)]
fn albums_table(
    ui: &mut Ui,
    rect: Rect,
    lv: &mut LibraryView,
    library: &Library,
    settings: &mut Settings,
    keys_free: bool,
    actions: &mut Vec<LibraryAction>,
    changed: &mut bool,
) {
    let Some(view) = &lv.view else { return };
    let columns = album_columns();
    let mut w = widths(settings, "albums", &ALBUM_WIDTHS);
    let sort_key = view.browse.sort_key("albums");
    let mut sort = settings.sorts.get(&sort_key).copied();
    let mut arranged = arrangement(settings, "albums");
    let rows = view.albums.len() + 1;
    let current = view.album_row.map_or(0, |r| r + 1);
    let mut ui = pane_ui(ui, rect, "albums");
    let resp = Table {
        id: egui::Id::new("albums"),
        columns: &columns,
        widths: &mut w,
        sort: &mut sort,
        arrangement: &mut arranged,
        rows,
        scroll_to: lv.scroll[1].take(),
        drag: true,
        tree: None,
    }
    .show(
        &mut ui,
        &mut |row, col| album_cell(library, view, row, col),
        &|row| (row == current, false),
    );
    if resp.focused {
        lv.focus = Pane::Albums;
    }
    let mut choose = resp.clicked.or(resp.double_clicked).or(resp.secondary);
    if let Some(row) = resp.drag_started {
        let album = (row > 0).then(|| view.albums[row - 1]);
        drag_tracks(&ui, library, &album_tracks(library, view, album));
    }
    let menu_album = view.album_row.map(|r| view.albums[r]);
    album_menu(
        library,
        view,
        menu_album,
        context_menu(
            resp.area.as_ref(),
            resp.secondary.is_some(),
            "albums",
            &album_extras(library, view, menu_album),
        ),
        &settings.library_folders,
        actions,
    );
    if keys_free
        && lv.focus == Pane::Albums
        && let Some(row) = table::key_move(&ui, Some(current), rows, page(rect))
        && row != current
    {
        choose = Some(row);
        lv.scroll[1] = Some(row);
    }
    let album_of = |row: usize| (row > 0).then(|| view.albums[row - 1]);
    let enter = keys_free && lv.focus == Pane::Albums && ui.input(|i| i.key_pressed(Key::Enter));
    if let Some(row) = resp.double_clicked {
        actions.push(play_albums(library, view, album_of(row)));
    } else if enter {
        actions.push(play_albums(library, view, album_of(current)));
    }
    if let Some(row) = choose {
        let id = album_of(row);
        lv.choose_album(library, id);
    }
    if resp.sorted {
        store_sort(settings, &sort_key, sort);
        *changed = true;
    }
    if resp.resized {
        settings.columns.insert("albums".into(), w);
        *changed = true;
    }
    if resp.arranged {
        store_arrangement(settings, "albums", arranged, columns.len());
        *changed = true;
    }
}

/// What an album's context menu asked for: `album`, or every album
/// shown.
fn album_menu(
    library: &Library,
    view: &View,
    album: Option<AlbumId>,
    choice: Option<MenuChoice>,
    roots: &[PathBuf],
    actions: &mut Vec<LibraryAction>,
) {
    match choice {
        Some(MenuChoice::Play) => actions.push(play_albums(library, view, album)),
        Some(MenuChoice::Enqueue) => {
            if let LibraryAction::Play { tracks, .. } = play_albums(library, view, album) {
                actions.push(LibraryAction::Enqueue(tracks));
            }
        }
        Some(MenuChoice::PlayNext) => {
            if let LibraryAction::Play { tracks, .. } = play_albums(library, view, album) {
                actions.push(LibraryAction::PlayNext(tracks));
            }
        }
        // The album's folder (a disc's folders' parent), shown in its
        // parent; "All", the artist's. It showed the first track.
        Some(MenuChoice::ShowInFolder) => {
            let tracks = match album {
                Some(a) => &library.albums[a as usize].tracks,
                None => &view.tracks,
            };
            show_folder_of_all(library, tracks, roots);
        }
        Some(MenuChoice::GoToArtist) => {
            if let Some(album) = album {
                actions.push(LibraryAction::GoTo {
                    album,
                    track: None,
                    to_album: false,
                });
            }
        }
        // The file info showing the album's tracks at once (its Edit
        // edits them all: no "Edit the album's tags" beside it).
        Some(MenuChoice::Info) if album.is_some() => {
            actions.push(LibraryAction::AlbumInfo(album_tracks(library, view, album)));
        }
        Some(MenuChoice::MixLike) => {
            if let Some(track) = album.and_then(|a| album_genre_track(library, a)) {
                actions.push(LibraryAction::MixLike(track, false));
            }
        }
        Some(MenuChoice::Prepare) => {
            if let Some(album) = album {
                actions.push(LibraryAction::Prepare(album));
            }
        }
        Some(MenuChoice::FindCover) => actions.extend(album.map(LibraryAction::FindCover)),
        Some(c @ (MenuChoice::Star | MenuChoice::Unstar)) => {
            if let Some(album) = album {
                actions.push(LibraryAction::Favorite(album, c == MenuChoice::Star));
            }
        }
        _ => {}
    }
}

/// An album's menu goes to its artist, stars it or takes its star away,
/// prepares it (not an album of a CUE sheet, whose tracks are no files to
/// tag and rename), looks for its cover and shows its tracks' info; the menu of every album
/// shown, none of them.
fn album_extras(library: &Library, view: &View, album: Option<AlbumId>) -> Vec<MenuChoice> {
    let Some(a) = album else { return Vec::new() };
    let of_sheet = library.albums.get(a as usize).is_some_and(|album| {
        album
            .tracks
            .iter()
            .any(|&t| crate::library::cue::is_track(&library.tracks[t as usize].path))
    });
    let mut extras = vec![MenuChoice::GoToArtist, MenuChoice::FindCover, MenuChoice::Info];
    extras.push(if view.is_favorite(a) {
        MenuChoice::Unstar
    } else {
        MenuChoice::Star
    });
    if !of_sheet {
        extras.push(MenuChoice::Prepare);
    }
    if album_genre_track(library, a).is_some() {
        extras.push(MenuChoice::MixLike);
    }
    extras
}

/// The first of an album's tracks that has a genre.
fn album_genre_track(library: &Library, album: AlbumId) -> Option<TrackId> {
    let tracks = &library.albums.get(album as usize)?.tracks;
    tracks
        .iter()
        .copied()
        .find(|&t| crate::library::genres::named(&library.tracks[t as usize].genre))
}

/// `tracks` picked up for the playlist (egui's drag and drop).
fn drag_tracks(ui: &Ui, library: &Library, tracks: &[TrackId]) {
    if tracks.is_empty() {
        return;
    }
    let paths = tracks
        .iter()
        .map(|&t| library.tracks[t as usize].path.clone())
        .collect();
    egui::DragAndDrop::set_payload(ui.ctx(), crate::ui::DraggedTracks(paths));
}

/// The tracks of `album`, or of every album shown ("All").
fn album_tracks(library: &Library, view: &View, album: Option<AlbumId>) -> Vec<TrackId> {
    match album {
        Some(a) => view.album_tracks(library, a),
        None => view.tracks.clone(),
    }
}

fn show_folder_of(library: &Library, track: TrackId) {
    crate::win::show_in_folder(&library.tracks[track as usize].path);
}

/// An artist's or an album's "Show in folder": the folder all of `tracks`
/// are under, shown in its parent (`common_folder`); else the first
/// track, as it always was.
fn show_folder_of_all(library: &Library, tracks: &[TrackId], roots: &[PathBuf]) {
    let paths = tracks.iter().map(|&t| library.tracks[t as usize].path.as_path());
    match common_folder(paths, roots) {
        Some(folder) => crate::win::show_in_folder(&folder),
        None => {
            if let Some(&t) = tracks.first() {
                show_folder_of(library, t);
            }
        }
    }
}

/// The folder all of the files are under: an artist's (`D:\Music\Battle
/// Beast` for its albums' folders), an album's (its discs' folders'
/// parent); none when that is a library folder or above one, or a drive:
/// the files lie in several places (or loose in a library folder).
fn common_folder<'a>(mut paths: impl Iterator<Item = &'a Path>, roots: &[PathBuf]) -> Option<PathBuf> {
    let mut common = paths.next()?.parent()?.to_path_buf();
    for path in paths {
        let dir = path.parent()?;
        while !dir.starts_with(&common) {
            common = common.parent()?.to_path_buf();
        }
    }
    let folded = |p: &Path| p.to_string_lossy().trim_end_matches('\\').to_lowercase();
    let at_or_above_a_root = roots.iter().any(|r| {
        let (r, c) = (folded(r), folded(&common));
        r == c || r.starts_with(&format!("{c}\\"))
    });
    (common.parent().is_some() && !at_or_above_a_root).then_some(common)
}

/// Play `album`, or every album shown.
fn play_albums(library: &Library, view: &View, album: Option<AlbumId>) -> LibraryAction {
    let tracks = album_tracks(library, view, album);
    LibraryAction::Play { tracks, start: 0 }
}

/// The albums table's cell of `row` (0: "All") and `col`.
fn album_cell(library: &Library, view: &View, row: usize, col: usize) -> String {
    if row == 0 {
        return if col == 0 {
            tr!(
                format!("All ({} albums)", view.albums.len()),
                format!(
                    "Все ({})",
                    crate::i18n::count(
                        view.albums.len() as u64,
                        ["album", "albums"],
                        ["альбом", "альбома", "альбомов"]
                    )
                )
            )
        } else {
            String::new()
        };
    }
    let a = &library.albums[view.albums[row - 1] as usize];
    match col {
        0 => shown_name(&a.artist, unknown_artist()),
        1 => shown_name(&a.title, unknown_album()),
        2 => year(a.year),
        3 => a.tracks.len().to_string(),
        4 => a.genre.clone(),
        5 => format::time(a.length_ms),
        6 => format::size(a.size),
        _ if view.is_favorite(view.albums[row - 1]) => "★".to_owned(),
        _ => String::new(),
    }
}

/// A rating as stars: as many as it has, none for 0.
pub fn stars(n: u8) -> String {
    "★".repeat(usize::from(n.min(5)))
}

fn year(y: u16) -> String {
    if y == 0 { String::new() } else { y.to_string() }
}

/// The row over the covers: what they are sorted by, a click opening the
/// list (the albums' table's columns and the library's own order: the two
/// views share the sort), the direction, a click turning it round, and how
/// many albums there are. Whether the sort changed. (The table's header was
/// here: its columns stood over nothing.)
fn covers_header(ui: &mut Ui, rect: Rect, sort: &mut Option<Sort>, albums: usize) -> bool {
    let before = *sort;
    let painter = ui.painter().clone();
    painter.rect_filled(rect, 0.0, palette::header_bg());
    let cy = rect.center().y;
    let text = |text: String, color| painter.layout_no_wrap(text, FontId::proportional(font::TEXT), color);
    let at = |x: f32, galley: std::sync::Arc<egui::Galley>| {
        painter.galley(pos2(x, cy - galley.size().y / 2.0), galley, palette::header_text());
    };
    let names = || {
        album_columns().into_iter().enumerate().map(|(i, c)| {
            let star = i == STAR_COLUMN;
            let favourites = || tr!("Favourites", "Избранное").to_owned();
            (i, if star { favourites() } else { c.title })
        })
    };
    let own = tr!("the library's order", "порядок библиотеки");
    let by = sort
        .and_then(|s| names().find(|(i, _)| *i == s.column))
        .map_or(own.to_owned(), |(_, name)| name);
    let label = text(tr!("Sorted by:", "Сортировка:").to_owned(), palette::text_weak());
    let by = text(by, palette::header_text());
    let left = rect.left() + 12.0;
    let by_left = left + label.size().x + 6.0;
    let open = Rect::from_min_max(
        pos2(left - 6.0, rect.top()),
        pos2(by_left + by.size().x + 20.0, rect.bottom()),
    );
    let resp = ui.interact(open, ui.id().with("covers_sort"), Sense::click());
    if resp.hovered() {
        painter.rect_filled(open, 0.0, palette::hover());
    }
    let tip = pos2(open.right() - 10.0, cy);
    at(left, label);
    at(by_left, by);
    painter.add(Shape::convex_polygon(
        vec![
            tip + vec2(-4.0, -2.0),
            tip + vec2(4.0, -2.0),
            tip + vec2(0.0, 2.5),
        ],
        palette::text_weak(),
        Stroke::NONE,
    ));
    egui::Popup::menu(&resp).show(|ui| {
        ui.set_min_width(180.0);
        if ui
            .radio(sort.is_none(), tr!("The library's order", "Порядок библиотеки"))
            .clicked()
        {
            *sort = None;
            ui.close();
        }
        ui.separator();
        for (column, name) in names() {
            if ui.radio(sort.is_some_and(|s| s.column == column), name).clicked() {
                // The direction stays, turned beside; the favourites first
                // is what sorting by them is for.
                let descending = column != STAR_COLUMN && sort.is_some_and(|s| s.descending);
                *sort = Some(Sort { column, descending });
                ui.close();
            }
        }
    });
    if let Some(s) = sort {
        let turn = Rect::from_min_size(pos2(open.right(), rect.top()), vec2(24.0, rect.height()));
        let resp = ui.interact(turn, ui.id().with("covers_sort_turn"), Sense::click());
        let ground = if resp.hovered() {
            painter.rect_filled(turn, 0.0, palette::hover());
            palette::hover()
        } else {
            palette::header_bg()
        };
        let icon = if s.descending { Icon::Down } else { Icon::Up };
        icons::paint(&painter, icon, turn.center(), 13.0, palette::header_text(), ground);
        if resp
            .on_hover_text(if s.descending {
                tr!("Descending; a click: ascending", "По убыванию; щелчок — по возрастанию")
            } else {
                tr!("Ascending; a click: descending", "По возрастанию; щелчок — по убыванию")
            })
            .clicked()
        {
            s.descending = !s.descending;
        }
    }
    let count = crate::i18n::count(
        albums as u64,
        ["album", "albums"],
        ["альбом", "альбома", "альбомов"],
    );
    let count = text(count, palette::text_weak());
    at(rect.right() - 12.0 - count.size().x, count);
    *sort != before
}

#[allow(clippy::too_many_arguments)]
fn albums_grid(
    ui: &mut Ui,
    rect: Rect,
    lv: &mut LibraryView,
    library: &Library,
    settings: &mut Settings,
    keys_free: bool,
    actions: &mut Vec<LibraryAction>,
    changed: &mut bool,
) {
    let Some(view) = &lv.view else { return };
    let ctx = ui.ctx().clone();
    let header = Rect::from_min_size(rect.min, vec2(rect.width(), table::HEADER_HEIGHT));
    let sort_key = view.browse.sort_key("albums");
    let mut sort = settings.sorts.get(&sort_key).copied();
    if covers_header(ui, header, &mut sort, view.albums.len()) {
        store_sort(settings, &sort_key, sort);
        *changed = true;
    }

    let body = Rect::from_min_max(pos2(rect.left(), header.bottom()), rect.max);
    ui.painter().rect_filled(body, 0.0, palette::list_bg());
    // Off the window's right edge, as the tables.
    let body = crate::ui::frameless::off_right_edge(&ctx, body);
    // Ctrl and the wheel over the grid: larger or smaller covers (egui
    // keeps a scroll area still while Ctrl is held).
    if ui.rect_contains_pointer(body) && ui.input(|i| i.modifiers.command) {
        let notches = crate::ui::wheel_notches(ui);
        if notches != 0 {
            settings.cover_size =
                (settings.cover_size + COVER_STEP * notches as f32).clamp(MIN_COVER, MAX_COVER);
            *changed = true;
        }
    }
    let cover_side = settings.cover_size.clamp(MIN_COVER, MAX_COVER);
    let cell_size = vec2(cover_side + 16.0, cover_side + 48.0);
    // Room for the scroll bar, so that no cell goes under it.
    let bar = ui.spacing().scroll.allocated_width();
    let per_row = ((body.width() - 8.0 - bar) / cell_size.x).floor().max(1.0) as usize;
    let n = view.albums.len();
    let rows = n.div_ceil(per_row);
    let current = view.album_row;

    let mut moved = None;
    if keys_free && lv.focus == Pane::Albums && n > 0 {
        ui.input(|i| {
            let at = current.unwrap_or(0) as isize;
            let step = if i.key_pressed(Key::ArrowRight) {
                1
            } else if i.key_pressed(Key::ArrowLeft) {
                -1
            } else if i.key_pressed(Key::ArrowDown) {
                per_row as isize
            } else if i.key_pressed(Key::ArrowUp) {
                -(per_row as isize)
            } else if i.key_pressed(Key::Home) {
                -at
            } else if i.key_pressed(Key::End) {
                n as isize - 1 - at
            } else {
                0
            };
            if step != 0 || (current.is_none() && i.key_pressed(Key::ArrowDown)) {
                moved = Some((at + step).clamp(0, n as isize - 1) as usize);
            }
        });
    }
    let scroll_to = lv.scroll[1].take().or(moved);

    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(body).id_salt("albums_grid"));
    let mut area = egui::ScrollArea::vertical()
        .id_salt("albums_grid_scroll")
        .auto_shrink([false, false]);
    if let Some(i) = scroll_to {
        let top = (i / per_row) as f32 * cell_size.y;
        let offset = ctx
            .data(|d| d.get_temp::<f32>(egui::Id::new("albums_grid_offset")))
            .unwrap_or(0.0);
        if top < offset {
            area = area.vertical_scroll_offset(top);
        } else if top + cell_size.y > offset + body.height() {
            area = area.vertical_scroll_offset(top + cell_size.y - body.height());
        }
    }
    let mut clicked: Option<Option<usize>> = None;
    let mut double: Option<usize> = None;
    let mut focused = false;
    let mut secondary = false;
    let out = area.show_viewport(&mut child, |ui, viewport| {
        let height = (rows as f32 * cell_size.y + 8.0).max(viewport.height());
        let (space, area_resp) =
            ui.allocate_exact_size(vec2(viewport.width(), height), Sense::click());
        if area_resp.clicked() {
            clicked = Some(None);
            focused = true;
        }
        let first_row = (viewport.top() / cell_size.y).floor().max(0.0) as usize;
        let last_row = ((viewport.bottom() / cell_size.y).ceil() as usize).min(rows);
        let painter = ui.painter().clone();
        for row in first_row..last_row {
            for col in 0..per_row {
                let i = row * per_row + col;
                if i >= n {
                    break;
                }
                let album_id = view.albums[i];
                let album = &library.albums[album_id as usize];
                let cell = Rect::from_min_size(
                    space.min
                        + vec2(
                            8.0 + col as f32 * cell_size.x,
                            8.0 + row as f32 * cell_size.y,
                        ),
                    cell_size - vec2(8.0, 8.0),
                );
                let resp = ui.interact(
                    cell,
                    egui::Id::new(("album_cell", album_id)),
                    Sense::click_and_drag(),
                );
                if resp.drag_started() {
                    drag_tracks(ui, library, &view.album_tracks(library, album_id));
                }
                let selected = current == Some(i);
                if selected {
                    painter.rect_filled(cell, 4.0, palette::selected_bg());
                } else if resp.hovered() {
                    painter.rect_filled(cell, 4.0, palette::hover());
                }
                let cover = Rect::from_min_size(
                    pos2(cell.center().x - cover_side / 2.0, cell.top() + 4.0),
                    vec2(cover_side, cover_side),
                );
                match lv.covers.get(&ctx, library, album) {
                    Some(texture) => {
                        let [w, h] = texture.size();
                        // Not square: fit inside, centred.
                        let scale = cover_side / (w.max(h) as f32);
                        let size = vec2(w as f32 * scale, h as f32 * scale);
                        let r = Rect::from_center_size(cover.center(), size);
                        painter.image(
                            texture.id(),
                            r,
                            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                            egui::Color32::WHITE,
                        );
                    }
                    None => {
                        painter.rect_filled(cover, 3.0, palette::card_bg());
                        if lv.covers.is_missing(library, album) {
                            icons::paint(
                                &painter,
                                Icon::Play,
                                cover.center(),
                                28.0,
                                palette::text_weak(),
                                palette::card_bg(),
                            );
                        }
                    }
                }
                if selected {
                    painter.rect_stroke(
                        cover,
                        3.0,
                        egui::Stroke::new(2.0, palette::accent()),
                        egui::StrokeKind::Outside,
                    );
                }
                if view.is_favorite(album_id) {
                    favorite_badge(&painter, cover);
                }
                let text_w = cell.width() - 8.0;
                let title = shown_name(&album.title, unknown_album());
                let second = if view.artist_row.is_some() {
                    year(album.year)
                } else {
                    let artist = shown_name(&album.artist, unknown_artist());
                    if album.year > 0 {
                        format!("{artist} · {}", album.year)
                    } else {
                        artist
                    }
                };
                let line = |text: String, size: f32, color| {
                    let mut job = egui::text::LayoutJob::simple_singleline(
                        text,
                        FontId::proportional(size),
                        color,
                    );
                    job.wrap = egui::text::TextWrapping::truncate_at_width(text_w);
                    ui.fonts_mut(|f| f.layout_job(job))
                };
                let g1 = line(
                    title,
                    13.0,
                    if selected {
                        palette::selected_text()
                    } else {
                        palette::list_text()
                    },
                );
                let g2 = line(second, font::NOTE, palette::text_weak());
                let y = cover.bottom() + 6.0;
                painter.galley(
                    pos2(cell.center().x - g1.size().x / 2.0, y),
                    g1,
                    palette::list_text(),
                );
                painter.galley(
                    pos2(cell.center().x - g2.size().x / 2.0, y + 17.0),
                    g2,
                    palette::text_weak(),
                );
                if crate::ui::double_clicked(&resp) {
                    double = Some(i);
                    focused = true;
                } else if resp.clicked() {
                    clicked = Some(Some(i));
                    focused = true;
                }
                if resp.secondary_clicked() {
                    clicked = Some(Some(i));
                    secondary = true;
                    focused = true;
                }
                resp.on_hover_text(format!(
                    "{}\n{}",
                    shown_name(&album.title, unknown_album()),
                    shown_name(&album.artist, unknown_artist())
                ));
            }
        }
        area_resp
    });
    ctx.data_mut(|d| d.insert_temp(egui::Id::new("albums_grid_offset"), out.state.offset.y));
    let menu_album = match clicked {
        Some(choice) => choice.map(|i| view.albums[i]),
        None => current.map(|i| view.albums[i]),
    };
    album_menu(
        library,
        view,
        menu_album,
        context_menu(
            Some(&out.inner),
            secondary,
            "albums_grid",
            &album_extras(library, view, menu_album),
        ),
        &settings.library_folders,
        actions,
    );
    if focused {
        lv.focus = Pane::Albums;
    }
    if let Some(i) = moved {
        clicked = Some(Some(i));
    }
    let enter = keys_free && lv.focus == Pane::Albums && ui.input(|i| i.key_pressed(Key::Enter));
    if let Some(i) = double {
        actions.push(play_albums(library, view, Some(view.albums[i])));
        clicked = Some(Some(i));
    } else if enter {
        actions.push(play_albums(library, view, current.map(|i| view.albums[i])));
    }
    if let Some(choice) = clicked {
        let id = choice.map(|i| view.albums[i]);
        lv.choose_album(library, id);
    }
}

/// A starred album's mark on its cover: a star in the accent on a dark
/// disc in the top right corner, seen on light and dark covers alike.
fn favorite_badge(painter: &egui::Painter, cover: Rect) {
    let r = 11.0;
    let c = pos2(cover.right() - r - 4.0, cover.top() + r + 4.0);
    painter.circle_filled(c, r, egui::Color32::from_black_alpha(170));
    icons::paint(
        painter,
        Icon::StarFilled,
        c,
        15.0,
        palette::accent(),
        egui::Color32::TRANSPARENT,
    );
}

#[allow(clippy::too_many_arguments)]
fn tracks_pane(
    ui: &mut Ui,
    rect: Rect,
    lv: &mut LibraryView,
    library: &Library,
    stats: &Stats,
    settings: &mut Settings,
    keys_free: bool,
    playing: Option<TrackId>,
    actions: &mut Vec<LibraryAction>,
    changed: &mut bool,
) {
    if std::mem::take(&mut lv.reset_tracks) {
        lv.scroll[2] = Some(0);
    }
    let Some(view) = &lv.view else { return };
    let columns = [
        Column::right("#"),
        Column::left(tr!("Title", "Название")),
        Column::right(tr!("Length", "Длит.")),
        Column::left(tr!("Album", "Альбом")),
        Column::right(tr!("Year", "Год")),
        Column::left(tr!("Artist", "Исполнитель")),
        Column::left(tr!("Genre", "Жанр")),
        Column::right(tr!("Bit rate", "Битрейт")),
        Column::left(tr!("Rating", "Рейтинг")),
        Column::right(tr!("Plays", "Прослуш.")),
        Column::right(tr!("Last played", "Прослушан")),
        Column::right(tr!("Added", "Добавлен")),
    ];
    let mut w = widths(
        settings,
        "tracks",
        &[
            44.0, 240.0, 60.0, 200.0, 50.0, 160.0, 100.0, 80.0, 70.0, 60.0, 90.0, 90.0,
        ],
    );
    let sort_key = view.browse.sort_key("tracks");
    let mut sort = settings.sorts.get(&sort_key).copied();
    let mut arranged = arrangement(settings, "tracks");
    let rows = view.tracks.len();
    let mut ui = pane_ui(ui, rect, "tracks");
    let selected = &lv.selected;
    let resp = Table {
        id: egui::Id::new("tracks"),
        columns: &columns,
        widths: &mut w,
        sort: &mut sort,
        arrangement: &mut arranged,
        rows,
        scroll_to: lv.scroll[2].take(),
        drag: true,
        tree: None,
    }
    .show(
        &mut ui,
        &mut |row, col| {
            let t = &library.tracks[view.tracks[row] as usize];
            match col {
                0 => library.track_number(view.tracks[row]),
                1 => t.title.clone(),
                2 => format::time(u64::from(t.duration_ms)),
                3 => shown_name(&t.album, unknown_album()),
                4 => year(t.year),
                5 => shown_name(&t.artist, unknown_artist()),
                6 => t.genre.clone(),
                7 => format::bitrate(t.bitrate),
                col => {
                    let st = stats.get(&t.path);
                    match col {
                        8 => stars(st.rating),
                        9 if st.plays > 0 => st.plays.to_string(),
                        10 if st.last > 0 => format::date(st.last),
                        11 => format::date(t.added_or_mtime()),
                        _ => String::new(),
                    }
                }
            }
        },
        &|row| (selected.contains(&row), Some(view.tracks[row]) == playing),
    );
    if resp.focused {
        lv.focus = Pane::Tracks;
    }
    let modifiers = ui.input(|i| i.modifiers);
    if let Some(row) = resp
        .clicked
        .or(resp.secondary.filter(|r| !lv.selected.contains(r)))
        .or(resp.drag_started.filter(|r| !lv.selected.contains(r)))
    {
        table::click_select(&mut lv.selected, &mut lv.anchor, row, modifiers);
    }
    if resp.drag_started.is_some() {
        let tracks: Vec<TrackId> = lv.selected.iter().map(|&r| view.tracks[r]).collect();
        drag_tracks(&ui, library, &tracks);
    }
    let mut extras = Vec::new();
    // The genre of the first one selected.
    let mix_from = lv
        .selected
        .first()
        .map(|&r| view.tracks[r])
        .filter(|&t| crate::library::genres::named(&library.tracks[t as usize].genre));
    if !lv.selected.is_empty() {
        extras.extend([
            MenuChoice::GoToAlbum,
            MenuChoice::GoToArtist,
            MenuChoice::Rating,
            MenuChoice::EditTags,
            MenuChoice::Info,
        ]);
        extras.extend(mix_from.map(|_| MenuChoice::MixLike));
    }
    match context_menu(
        resp.area.as_ref(),
        resp.secondary.is_some(),
        "tracks",
        &extras,
    ) {
        Some(MenuChoice::MixLike) => {
            actions.extend(mix_from.map(|t| LibraryAction::MixLike(t, true)));
        }
        Some(MenuChoice::Play) if !lv.selected.is_empty() => {
            actions.push(play_selection(view, &lv.selected));
        }
        Some(MenuChoice::Enqueue) => {
            let tracks: Vec<TrackId> = lv.selected.iter().map(|&r| view.tracks[r]).collect();
            actions.push(LibraryAction::Enqueue(tracks));
        }
        Some(MenuChoice::PlayNext) => {
            let tracks: Vec<TrackId> = lv.selected.iter().map(|&r| view.tracks[r]).collect();
            actions.push(LibraryAction::PlayNext(tracks));
        }
        Some(MenuChoice::ShowInFolder) => {
            if let Some(&row) = lv.selected.first() {
                show_folder_of(library, view.tracks[row]);
            }
        }
        Some(MenuChoice::Info) => {
            if let Some(t) = lv.selected_track() {
                actions.push(LibraryAction::Info(t));
            }
        }
        Some(MenuChoice::EditTags) => {
            let tracks: Vec<TrackId> = lv.selected.iter().map(|&r| view.tracks[r]).collect();
            actions.push(LibraryAction::EditTags(tracks));
        }
        Some(MenuChoice::Rate(n)) => {
            let tracks: Vec<TrackId> = lv.selected.iter().map(|&r| view.tracks[r]).collect();
            actions.push(LibraryAction::Rate(tracks, n));
        }
        Some(choice @ (MenuChoice::GoToAlbum | MenuChoice::GoToArtist)) => {
            if let Some(t) = lv.selected_track() {
                actions.push(LibraryAction::GoTo {
                    album: library.album_of[t as usize],
                    track: Some(t),
                    to_album: choice == MenuChoice::GoToAlbum,
                });
            }
        }
        _ => {}
    }
    if keys_free && lv.focus == Pane::Tracks {
        let from = lv.anchor;
        if let Some(row) = table::key_move(&ui, from, rows, page(rect)) {
            let m = if modifiers.shift {
                Modifiers::SHIFT
            } else {
                Modifiers::NONE
            };
            if m.shift {
                // Shift+arrows grow the range from where it started, also
                // back over it.
                let start = match lv.shift_range {
                    Some((start, end)) if lv.anchor == Some(end) => start,
                    _ => from.unwrap_or(row),
                };
                let (lo, hi) = if start <= row {
                    (start, row)
                } else {
                    (row, start)
                };
                lv.selected = (lo..=hi).collect();
                lv.anchor = Some(row);
                lv.shift_range = Some((start, row));
            } else {
                table::click_select(&mut lv.selected, &mut lv.anchor, row, m);
            }
            lv.scroll[2] = Some(row);
        }
        if ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::A)) {
            lv.selected = (0..rows).collect();
        }
        if ui.input(|i| i.key_pressed(Key::Enter)) && !lv.selected.is_empty() {
            actions.push(play_selection(view, &lv.selected));
        }
    }
    if let Some(row) = resp.double_clicked {
        lv.selected = std::iter::once(row).collect();
        lv.anchor = Some(row);
        // The whole table goes to the playlist, from this
        // track on.
        actions.push(LibraryAction::Play {
            tracks: view.tracks.clone(),
            start: row,
        });
    }
    if resp.sorted {
        store_sort(settings, &sort_key, sort);
        *changed = true;
    }
    if resp.resized {
        settings.columns.insert("tracks".into(), w);
        *changed = true;
    }
    if resp.arranged {
        store_arrangement(settings, "tracks", arranged, columns.len());
        *changed = true;
    }
}

/// What was chosen in a pane's context menu.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum MenuChoice {
    Play,
    PlayNext,
    Enqueue,
    ShowInFolder,
    Info,
    GoToAlbum,
    GoToArtist,
    /// The rating's submenu (in `extras`).
    Rating,
    /// A rating chosen in it.
    Rate(u8),
    EditTags,
    /// An album's preparation.
    Prepare,
    /// An album's cover looked for on the internet.
    FindCover,
    /// An album starred, or its star taken away.
    Star,
    Unstar,
    /// A mix of what is chosen among the artists, genres or years; one of a track's or an
    /// album's genre.
    Mix,
    MixLike,
    /// The genres' order (the genres' pane).
    GenreOrder,
    /// The families' submenu of a genre in this one (in `extras`), and the
    /// one chosen in it.
    Family(Family),
    PutIn(Family),
}

/// A pane's context menu, opened where the right button was let go on a
/// row (`open`) or on the pane's free space (`area`); any click elsewhere
/// closes it. The right button counts as clicked even if the mouse moved
/// while it was held (`App::raw_input_hook`). Play, Add to the playlist
/// and Show in folder always; of `extras`, "Go to album" and "Go to
/// artist" between them, the file info last (a track's menu).
pub(super) fn context_menu(
    area: Option<&egui::Response>,
    open: bool,
    id: &str,
    extras: &[MenuChoice],
) -> Option<MenuChoice> {
    let area = area?;
    let open = (open || area.secondary_clicked()).then_some(egui::SetOpenCommand::Bool(true));
    // A cell: the items and the rating's submenu both set it.
    let choice = std::cell::Cell::new(None);
    egui::Popup::context_menu(area)
        .id(egui::Id::new(("menu", id)))
        .open_memory(open)
        .show(|ui| {
            ui.set_min_width(200.0);
            let button = |ui: &mut Ui, item: MenuChoice, button: egui::Button| {
                if ui.add(button).clicked() {
                    choice.set(Some(item));
                    ui.close();
                }
            };
            let item = |ui: &mut Ui, item: MenuChoice, label: &str| {
                button(ui, item, egui::Button::new(label));
            };
            item(ui, MenuChoice::Play, tr!("Play", "Воспроизвести"));
            item(ui, MenuChoice::PlayNext, play_next_label());
            item(
                ui,
                MenuChoice::Enqueue,
                tr!("Add to the playlist", "Добавить в плейлист"),
            );
            if extras.contains(&MenuChoice::Mix) {
                item(ui, MenuChoice::Mix, tr!("Mix", "Подборка"));
            }
            if extras.contains(&MenuChoice::MixLike) {
                item(ui, MenuChoice::MixLike, mix_like_label());
            }
            // The keys go from a track, not from an album clicked (the
            // albums' list or their grid).
            let album = id.starts_with("albums");
            let go = if album {
                [
                    (MenuChoice::GoToAlbum, go_to_album()),
                    (
                        MenuChoice::GoToArtist,
                        egui::Button::new(tr!("Go to artist", "Перейти к исполнителю")),
                    ),
                ]
            } else {
                [
                    (MenuChoice::GoToAlbum, go_to_album()),
                    (MenuChoice::GoToArtist, go_to_artist()),
                ]
            };
            if go.iter().any(|(c, _)| extras.contains(c)) {
                ui.separator();
            }
            for (c, label) in go {
                if extras.contains(&c) {
                    button(ui, c, label);
                }
            }
            for (c, label) in [
                (MenuChoice::Star, tr!("Add to favourites", "Добавить в избранное")),
                (
                    MenuChoice::Unstar,
                    tr!("Remove from favourites", "Убрать из избранного"),
                ),
            ] {
                if extras.contains(&c) {
                    item(ui, c, label);
                }
            }
            if extras.contains(&MenuChoice::Rating)
                && let Some(n) = rating_menu(ui)
            {
                choice.set(Some(MenuChoice::Rate(n)));
            }
            if let Some(MenuChoice::Family(now)) =
                extras.iter().find(|e| matches!(e, MenuChoice::Family(_)))
            {
                ui.separator();
                if let Some(family) = genres::family_menu(ui, *now) {
                    choice.set(Some(MenuChoice::PutIn(family)));
                }
            }
            // The tracks of a genre or a year lie in no folder of its own.
            if id == "years" {
                return;
            }
            if id == "genres" {
                ui.separator();
                item(ui, MenuChoice::GenreOrder, genres::order_label());
                return;
            }
            ui.separator();
            // An artist's or an album's is its folder, not what the key
            // shows (the track selected or playing): no key beside it.
            let show = tr!("Show in folder", "Показать в папке");
            let show = if id == "artists" || album {
                egui::Button::new(show)
            } else {
                crate::ui::menu_item(show, Cmd::ShowInFolder)
            };
            button(ui, MenuChoice::ShowInFolder, show);
            if extras.contains(&MenuChoice::EditTags) {
                button(ui, MenuChoice::EditTags, edit_tags());
            }
            if extras.contains(&MenuChoice::Prepare) {
                item(
                    ui,
                    MenuChoice::Prepare,
                    tr!("Prepare the album…", "Подготовить альбом…"),
                );
            }
            if extras.contains(&MenuChoice::FindCover) {
                item(ui, MenuChoice::FindCover, find_cover_label());
            }
            if extras.contains(&MenuChoice::Info) {
                // An album's: all its tracks at once, as the key shows it
                // (the right button chose the album).
                let label = if album {
                    tr!("Album info…", "Сведения об альбоме…")
                } else {
                    tr!("File info…", "Сведения о файле…")
                };
                button(ui, MenuChoice::Info, crate::ui::menu_item(label, Cmd::Info));
            }
        });
    choice.get()
}

/// The menus' "Rating" with its submenu, shared with the playlist's; the
/// rating chosen (0: none).
pub fn rating_menu(ui: &mut Ui) -> Option<u8> {
    let mut chosen = None;
    ui.menu_button(tr!("Rating", "Рейтинг"), |ui| {
        for n in (0..=5).rev() {
            let label = if n == 0 {
                tr!("No rating", "Без рейтинга").to_owned()
            } else {
                stars(n)
            };
            if ui.button(label).clicked() {
                chosen = Some(n);
                ui.close();
            }
        }
    });
    chosen
}

/// The menus' "Play next", shared with the playlist's.
pub fn play_next_label() -> &'static str {
    tr!("Play next", "Воспроизвести следующим")
}

/// The menus' mix of a track's genre, shared with the playlist's.
pub fn mix_like_label() -> &'static str {
    tr!("Mix of this genre", "Подборка в этом жанре")
}

/// The menus' "Find a cover…", shared with the file info's.
pub fn find_cover_label() -> &'static str {
    tr!("Find a cover…", "Найти обложку…")
}

/// The menus' "Edit tags…", shared with the playlist's.
pub fn edit_tags() -> egui::Button<'static> {
    crate::ui::menu_item(tr!("Edit tags…", "Изменить теги…"), Cmd::EditTags)
}

/// The menus' "Go to album", shared with the playlist's.
pub fn go_to_album() -> egui::Button<'static> {
    crate::ui::menu_item(tr!("Go to album", "Перейти к альбому"), Cmd::GoTo(true))
}

/// The menus' "Go to artist", shared with the playlist's.
pub fn go_to_artist() -> egui::Button<'static> {
    crate::ui::menu_item(tr!("Go to artist", "Перейти к исполнителю"), Cmd::GoTo(false))
}

/// Enter on the tracks: one selected plays the table from it, several
/// play themselves.
fn play_selection(view: &View, selected: &BTreeSet<usize>) -> LibraryAction {
    if selected.len() == 1 {
        LibraryAction::Play {
            tracks: view.tracks.clone(),
            start: *selected.first().unwrap_or(&0),
        }
    } else {
        LibraryAction::Play {
            tracks: selected.iter().map(|&r| view.tracks[r]).collect(),
            start: 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::Track;

    #[test]
    fn the_folder_shown_holds_all_the_files() {
        let roots = [PathBuf::from(r"D:\Music")];
        let folder = |paths: &[&str]| common_folder(paths.iter().map(Path::new), &roots);
        // An album of two discs' folders: the album's.
        assert_eq!(
            folder(&[r"D:\Music\Queen\(1991) Hits\CD1\01 - A.mp3", r"D:\Music\Queen\(1991) Hits\CD2\01 - B.mp3"]),
            Some(PathBuf::from(r"D:\Music\Queen\(1991) Hits"))
        );
        // Two albums: the artist's folder.
        assert_eq!(
            folder(&[r"D:\Music\Battle Beast\(2011) Steel\01 - A.mp3", r"D:\Music\Battle Beast\(2013) Battle Beast\01 - B.mp3"]),
            Some(PathBuf::from(r"D:\Music\Battle Beast"))
        );
        // One album: its folder.
        assert_eq!(
            folder(&[r"D:\Music\Amaranthe\(2011) Amaranthe\01 - A.mp3", r"D:\Music\Amaranthe\(2011) Amaranthe\02 - B.mp3"]),
            Some(PathBuf::from(r"D:\Music\Amaranthe\(2011) Amaranthe"))
        );
        // In several places, loose in the library's folder (in any case) or
        // a drive: none.
        assert_eq!(folder(&[r"D:\Music\A\x.mp3", r"D:\Music\B\y.mp3"]), None);
        assert_eq!(folder(&[r"D:\music\x.mp3"]), None);
        assert_eq!(folder(&[r"D:\Music\A\x.mp3", r"E:\Other\y.mp3"]), None);
        assert_eq!(folder(&[]), None);
    }

    #[test]
    fn a_low_window_shows_a_whole_row_of_covers() {
        let row = table::HEADER_HEIGHT + 152.0 + 56.0;
        assert_eq!(least_covers(350.0, 152.0), row);
        assert_eq!(least_covers(700.0, 152.0), LEAST_ALBUMS);
        // Between them without a jump.
        let steps: Vec<f32> = (350..700).map(|h| least_covers(h as f32, 152.0)).collect();
        assert!(steps.windows(2).all(|w| w[1] <= w[0] && w[0] - w[1] < 1.0));
        // Covers under the least height are asked for no less.
        assert_eq!(least_covers(350.0, MIN_COVER).max(LEAST_ALBUMS), least_covers(350.0, MIN_COVER));
    }

    #[test]
    fn typed_letters_go_to_the_first_name_and_then_on() {
        let names: Vec<String> = [
            "all",
            "arion",
            "auri",
            "battle beast",
            "beast in black",
            "billy idol",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        assert_eq!(type_ahead(&names, "b"), Some(3));
        assert_eq!(type_ahead(&names, "be"), Some(4));
        assert_eq!(type_ahead(&names, "bi"), Some(5));
        assert_eq!(type_ahead(&names, "bb"), Some(4));
        assert_eq!(type_ahead(&names, "bbb"), Some(5));
        assert_eq!(type_ahead(&names, "bbbb"), Some(3));
        assert_eq!(type_ahead(&names, "c"), None);
        assert_eq!(type_ahead(&names, "bx"), None);
        assert_eq!(type_ahead(&names, ""), None);
    }

    fn lib() -> Library {
        let t = |path: &str, artist: &str, album: &str, year: u16, n: u16| Track {
            path: path.into(),
            title: format!("{album} {n}"),
            artist: artist.into(),
            album: album.into(),
            year,
            track: n,
            ..Track::default()
        };
        Library::new(vec![
            t("a/1.mp3", "Ария", "Химера", 2001, 1),
            t("a/2.mp3", "Ария", "Химера", 2001, 2),
            t("b/1.mp3", "Ария", "Герой асфальта", 1987, 1),
            t("c/1.mp3", "ABBA", "Gold", 1992, 1),
        ])
    }

    fn key(query: &str, artist: Option<&str>, album: Option<&str>) -> ViewKey {
        ViewKey {
            library: 0,
            filter: None,
            stats: 0,
            favorites: 0,
            query: query.into(),
            in_favorites: false,
            artist: artist.map(Into::into),
            album: album.map(Into::into),
            browse: Browse::Artists,
            pick: None,
            own: Own::default(),
            shelf: 0,
            sorts: [None; 4],
        }
    }

    #[test]
    fn go_to_chooses_and_gives_up_what_hides() {
        let lib = lib();
        let mut settings = Settings::default();
        // "Химера" (album of a/2.mp3), found by its track.
        let t = lib.by_path[&PathBuf::from("a/2.mp3")];
        let album = lib.album_of[t as usize];
        let target =
            go_to_target(&lib, &Stats::default(), &settings, "", album, Some(t), true).unwrap();
        assert_eq!(target.artist, "ария");
        assert_eq!(
            target.album.as_deref(),
            Some(lib.albums[album as usize].key.as_str())
        );
        assert!(!target.clear_query && !target.clear_view);
        let v = build(
            &lib,
            &Stats::default(),
            &[],
            None, None,
            &key("", Some(&target.artist), target.album.as_deref()),
        );
        assert!(v.artist_row.is_some() && v.album_row.is_some());
        assert!(v.tracks.contains(&t));
        // The artist alone.
        let target = go_to_target(
            &lib,
            &Stats::default(),
            &settings,
            "",
            album,
            Some(t),
            false,
        )
        .unwrap();
        assert_eq!(target.album, None);
        // A search that hides the track is cleared; one that shows it not.
        assert!(
            go_to_target(
                &lib,
                &Stats::default(),
                &settings,
                "abba",
                album,
                Some(t),
                true
            )
            .unwrap()
            .clear_query
        );
        assert!(
            !go_to_target(
                &lib,
                &Stats::default(),
                &settings,
                "химера",
                album,
                Some(t),
                true
            )
            .unwrap()
            .clear_query
        );
        // So is a view that hides it.
        settings.views.push(crate::library::filter::Filter {
            name: "ABBA".into(),
            rules: vec![crate::library::filter::Rule {
                field: crate::library::filter::Field::Artist,
                op: crate::library::filter::Op::Is,
                value: "abba".into(),
                to: String::new(),
            }],
            ..Filter::default()
        });
        settings.view = "ABBA".into();
        assert!(
            go_to_target(
                &lib,
                &Stats::default(),
                &settings,
                "",
                album,
                Some(t),
                false
            )
            .unwrap()
            .clear_view
        );
    }

    #[test]
    fn all_then_artist_then_album() {
        let lib = lib();
        let v = build(&lib, &Stats::default(), &[], None, None, &key("", None, None));
        assert_eq!(v.artists.len(), 2);
        assert_eq!(v.albums.len(), 3);
        assert_eq!(v.tracks.len(), 4);
        let v = build(&lib, &Stats::default(), &[], None, None, &key("", Some("ария"), None));
        assert_eq!(v.artist_row, Some(1));
        // By year: Герой асфальта (1987) before Химера (2001).
        assert_eq!(lib.albums[v.albums[0] as usize].title, "Герой асфальта");
        assert_eq!(v.tracks.len(), 3);
        let album = lib.albums[v.albums[1] as usize].key.clone();
        let v = build(
            &lib,
            &Stats::default(),
            &[],
            None, None,
            &key("", Some("ария"), Some(&album)),
        );
        assert_eq!(v.tracks.len(), 2);
    }

    #[test]
    fn the_info_key_shows_the_album_chosen() {
        let track = |artist: &str, album: &str, n: u16| Track {
            path: format!("{artist}/{album}/{n}.mp3").into(),
            artist: artist.into(),
            album: album.into(),
            track: n,
            ..Default::default()
        };
        let tracks = vec![track("A", "one", 1), track("A", "two", 2), track("A", "two", 1)];
        let library = Arc::new(Library::new(tracks));
        let mut lv = LibraryView::new(&egui::Context::default());
        let settings = Settings::default();
        let refresh = |lv: &mut LibraryView| {
            lv.refresh(&library, &settings, &Stats::default(), &Favorites::default(), &Shelf::default());
        };
        refresh(&mut lv);
        assert_eq!(lv.album_to_show(&library), None, "no album chosen");
        let two = library.albums.iter().position(|a| a.title == "two").unwrap();
        lv.choose_album(&library, Some(two as AlbumId));
        lv.focus = Pane::Albums;
        refresh(&mut lv);
        let shown = lv.album_to_show(&library).unwrap();
        assert_eq!(shown, library.albums[two].tracks);
        assert_eq!(shown.len(), 2);
        // A track of it clicked: the track's; the album clicked again.
        lv.selected = BTreeSet::from([0]);
        lv.focus = Pane::Tracks;
        assert_eq!(lv.album_to_show(&library), None);
        lv.focus = Pane::Albums;
        assert!(lv.album_to_show(&library).is_some());
        // Esc: the track let go, then the album; then nothing is left.
        lv.selected = BTreeSet::from([0]);
        lv.focus = Pane::Tracks;
        assert!(lv.deselect());
        refresh(&mut lv);
        assert_eq!(lv.selected_track_of(&library), None);
        assert!(lv.album_to_show(&library).is_some());
        assert!(lv.deselect());
        refresh(&mut lv);
        assert_eq!(lv.album_to_show(&library), None);
        assert!(!lv.deselect());
        // With the albums having the keys, both at once.
        lv.choose_album(&library, Some(two as AlbumId));
        lv.focus = Pane::Albums;
        refresh(&mut lv);
        lv.selected = BTreeSet::from([0]);
        assert!(lv.deselect());
        refresh(&mut lv);
        assert_eq!(lv.album_to_show(&library), None);
        assert_eq!(lv.selected_track_of(&library), None);
        lv.choose_album(&library, Some(two as AlbumId));
        refresh(&mut lv);
        // Of a library read anew the ids would name others.
        let anew = Arc::new(Library::new(Vec::new()));
        assert_eq!(lv.album_to_show(&anew), None);
    }

    #[test]
    fn a_genre_narrows_the_albums_and_tracks_not_the_genres() {
        let mut tracks = lib().tracks;
        for t in &mut tracks {
            t.genre = if t.artist == "ABBA" { "Pop" } else { "Heavy Metal" }.into();
        }
        // One track of an album of another genre: the album is in both.
        tracks[0].genre = "Ballad Rock".into();
        let lib = Library::new(tracks);
        let of = Genres::of(&lib, &Own::new());
        let mut k = key("", None, None);
        k.browse = Browse::Genres;
        k.pick = Some(Pick::Family(Family::Metal));
        let v = build(&lib, &Stats::default(), &[], Some(&of), None, &k);
        assert_eq!(v.pick, k.pick);
        assert_eq!((v.albums.len(), v.tracks.len()), (2, 2));
        assert_eq!((v.groups.len(), v.all_albums), (3, 3));
        // An album's menu plays what is shown of it.
        let mixed = v.albums.iter().find(|&&a| lib.albums[a as usize].tracks.len() == 2);
        assert_eq!(v.album_tracks(&lib, *mixed.unwrap()).len(), 1);
        // One the search leaves out is given up.
        k.query = "gold".into();
        let v = build(&lib, &Stats::default(), &[], Some(&of), None, &k);
        assert_eq!((v.pick, v.groups.len(), v.tracks.len()), (None, 1, 1));
    }

    #[test]
    fn a_decade_narrows_the_albums_and_tracks_not_the_decades() {
        let lib = lib();
        let mut k = key("", None, None);
        k.browse = Browse::Years;
        k.pick = Some(Pick::Decade(1980));
        let v = build(&lib, &Stats::default(), &[], None, None, &k);
        assert_eq!(v.pick, k.pick);
        assert_eq!((v.albums.len(), v.tracks.len()), (1, 1));
        assert_eq!((v.groups.len(), v.all_albums), (3, 3));
        // A genre left from the genres' list is given up.
        k.pick = Some(Pick::Genre("pop".into()));
        let v = build(&lib, &Stats::default(), &[], None, None, &k);
        assert_eq!((v.pick, v.tracks.len()), (None, 4));
    }

    #[test]
    fn a_playlists_tracks_come_in_its_order() {
        let lib = lib();
        let path = |t: usize| lib.tracks[t].path.to_str().unwrap();
        // The last track, the first, the last again, and a file elsewhere.
        let last = lib.tracks.len() - 1;
        let mixed = [path(last), path(0), path(last), "elsewhere.mp3"];
        let shelf = Shelf::of(&[("mixed", &mixed), ("one", &[path(1)]), ("none", &[])]);
        let mut k = key("", None, None);
        k.browse = Browse::Playlists;
        k.pick = Some(Pick::Playlist("mixed.m3u8".into()));
        let of = |k: &ViewKey| build(&lib, &Stats::default(), &[], None, Some(&shelf), k);
        let v = of(&k);
        assert_eq!(v.pick, k.pick);
        assert_eq!(v.tracks, [last as TrackId, 0, last as TrackId]);
        let told: Vec<(&str, u32, u32)> =
            v.playlists.iter().map(|p| (p.name.as_str(), p.tracks, p.outside)).collect();
        assert_eq!(told, [("mixed", 4, 1), ("one", 1, 0), ("none", 0, 0)]);
        // An album of it chosen: its tracks of the playlist.
        k.album = Some(lib.albums[lib.album_of[0] as usize].key.clone());
        assert!(of(&k).tracks.iter().all(|&t| lib.album_of[t as usize] == lib.album_of[0]));
        // The search leaves the playlists that have what it finds.
        k.album = None;
        k.query = lib.tracks[1].title.to_lowercase();
        let v = of(&k);
        assert!(v.playlists.iter().any(|p| p.name == "one" && p.tracks == 1));
        assert!(v.playlists.iter().all(|p| p.name != "none"));
    }

    #[test]
    fn search_narrows_every_pane() {
        let lib = lib();
        // Every word somewhere in the track: the artist and the album.
        let v = build(&lib, &Stats::default(), &[], None, None, &key("ария химера", None, None));
        assert_eq!(v.artists.len(), 1);
        assert_eq!(v.artists[0].tracks, 2);
        assert_eq!(v.albums.len(), 1);
        assert_eq!(v.tracks.len(), 2);
        let v = build(&lib, &Stats::default(), &[], None, None, &key("1987", None, None));
        assert_eq!(v.tracks.len(), 1);
        // A choice the search leaves out is no choice.
        let v = build(&lib, &Stats::default(), &[], None, None, &key("gold", Some("ария"), None));
        assert_eq!(v.artist_row, None);
        assert_eq!(v.tracks.len(), 1);
    }

    #[test]
    fn sorts_by_a_column_either_way() {
        let lib = lib();
        let mut k = key("", None, None);
        k.sorts[1] = Some(Sort {
            column: 2,
            descending: true,
        });
        let v = build(&lib, &Stats::default(), &[], None, None, &k);
        let years: Vec<u16> = v
            .albums
            .iter()
            .map(|&a| lib.albums[a as usize].year)
            .collect();
        assert_eq!(years, [2001, 1992, 1987]);
    }

    #[test]
    fn favorites_newest_first_and_only_while_shown() {
        let lib = lib();
        let key_of = |title: &str| {
            lib.albums
                .iter()
                .find(|a| a.title == title)
                .unwrap()
                .key
                .clone()
        };
        let (gold, hero) = (key_of("Gold"), key_of("Герой асфальта"));
        // An album gone from the library is not shown.
        let starred = [gold.as_str(), "gone\u{1}gone", hero.as_str()];
        let mut k = key("", None, None);
        k.in_favorites = true;
        let v = build(&lib, &Stats::default(), &starred, None, None, &k);
        assert!(v.in_favorites);
        assert_eq!(v.artists_offset(), 2);
        let titles: Vec<&str> = v
            .albums
            .iter()
            .map(|&a| lib.albums[a as usize].title.as_str())
            .collect();
        assert_eq!(titles, ["Gold", "Герой асфальта"]);
        assert_eq!((v.favorite_tracks, v.tracks.len()), (2, 2));
        // The search narrows them; one that leaves none hides the row and
        // gives up the choice.
        k.query = "ария".into();
        let v = build(&lib, &Stats::default(), &starred, None, None, &k);
        assert_eq!(v.albums.len(), 1);
        k.query = "химера".into();
        let v = build(&lib, &Stats::default(), &starred, None, None, &k);
        assert!(!v.in_favorites && v.favorites.is_empty());
        assert_eq!((v.artists_offset(), v.albums.len()), (1, 1));
        // Nothing starred: no row.
        let v = build(&lib, &Stats::default(), &[], None, None, &key("", None, None));
        assert_eq!(v.artists_offset(), 1);
        // Sorted by the star: the favourites first, newest first, then the
        // rest; the other way, the reverse.
        let mut k = key("", None, None);
        k.sorts[1] = Some(Sort {
            column: STAR_COLUMN,
            descending: false,
        });
        let titles = |k: &ViewKey| -> Vec<String> {
            build(&lib, &Stats::default(), &starred, None, None, k)
                .albums
                .iter()
                .map(|&a| lib.albums[a as usize].title.clone())
                .collect()
        };
        assert_eq!(titles(&k), ["Gold", "Герой асфальта", "Химера"]);
        k.sorts[1] = Some(Sort {
            column: STAR_COLUMN,
            descending: true,
        });
        assert_eq!(titles(&k), ["Химера", "Герой асфальта", "Gold"]);
    }
}
