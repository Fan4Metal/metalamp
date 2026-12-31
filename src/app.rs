//! The egui window: the eframe `App`. The frameless window with its own
//! title row (`ui/title.rs`), About, the update check and the settings;
//! the library, the player and the playlist come in their own modules.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::{Key, Modifiers};

use crate::library::Library;
use crate::library::genres::Genres;
use crate::library::mix::{self, Source};
use crate::library::scan::{Scan, ScanMsg, Wake};
use crate::settings::{PLAYLIST_SIZE, Settings, Shape, WindowLayout, WindowPlace};
use crate::ui::about::AboutDialog;
use crate::ui::frameless;
use crate::ui::settings::SettingsDialog;
use crate::ui::title::{self, TitleCmd};
use crate::update::Updates;
use crate::win::dialog::{self, Ask};
use crate::{palette, win};

/// How long the window stays cloaked at most while it is being maximized.
const UNCLOAK_TIMEOUT: Duration = Duration::from_secs(1);
/// Frames the window paints, cloaked, before it is shown.
const PAINTED_TO_SHOW: u64 = 3;
/// Paused, the visualization moves on until the frames heard have stood
/// this long: more than the audio thread takes to the pause (a poll of
/// 10 ms) and between its reports of what is heard (2 ms during the fade).
const HEARD_REST: Duration = Duration::from_millis(150);
/// How long the notice of the external input's track waits for its cover
/// (a program may tell it a moment after the title: `sessions` asks again
/// every 0.5 s); then it shows without.
const LIVE_COVER_WAIT: Duration = Duration::from_millis(1500);
/// How long the window must rest after a move or resize before its place
/// is saved: not at every frame of a drag, and not only at exit, which a
/// crash or a logoff may skip.
const PLACE_SAVE_DELAY: Duration = Duration::from_secs(1);

pub struct App {
    settings: Settings,
    settings_dialog: SettingsDialog,
    /// The player bar's visualization and the samples it is fed.
    visual: crate::ui::visual::Visualizer,
    heard: Vec<f32>,
    /// Their side, for the stereo displays.
    heard_side: Vec<f32>,
    /// The cover of what plays into the external input (`win/sessions.rs`):
    /// the session's revision it was made for, the texture, its colours.
    live_cover: Option<(u64, egui::TextureHandle, Option<[egui::Color32; 3]>)>,
    /// That cover shown large over the window (a click on the player
    /// bar's), while it is there.
    live_zoom: bool,
    /// Where the frames heard ended last and when that last changed: a
    /// pause still plays what the device holds and the fade out (about
    /// 90 ms), which the visualization follows to its end.
    heard_moved: (u64, Instant),
    /// The visualization's colours of the cover heard, moving to the next
    /// cover's.
    cover_fade: palette::CoverFade,
    /// The title row and the player bar, as the frame before laid them
    /// out: with the pointer there the arrows seek and set the volume
    /// (the keys are read before the panels are laid out).
    player_area: egui::Rect,
    about: AboutDialog,
    /// The library's statistics (F6, the library bar's chart).
    statistics: crate::ui::statistics::StatisticsView,
    /// The drops being walked, in their order (`take_dropped`).
    dropped: std::collections::VecDeque<std::sync::mpsc::Receiver<Vec<PathBuf>>>,
    updates: Updates,
    /// The window's handle; `None` off Windows.
    hwnd: Option<isize>,
    /// The taskbar button's progress and thumbnail buttons.
    taskbar: Option<crate::win::taskbar::Taskbar>,
    /// Windows' media controls, while the media keys are taken always;
    /// `smtc_failed`: Windows has none, not asked again.
    smtc: Option<crate::win::smtc::Smtc>,
    smtc_failed: bool,
    /// The volume keys' hot keys thread, while they are the player's;
    /// `volume_hook_failed`: it could not start, not tried again until the
    /// setting is turned off and on.
    volume_hook: Option<crate::win::volume_keys::Hook>,
    volume_hook_failed: bool,
    /// The last volume key counted: one press may come two ways.
    last_volume: Option<(win::VolumeKey, win::Via, Instant)>,
    /// The last media key: one press may come more than one way.
    last_media: Option<(win::MediaKey, win::Via, Instant)>,
    /// The window is cloaked until it has painted a few frames (else it
    /// flashed white as it showed), and been maximized when it is to be:
    /// the time it is shown anyway, the frame it was cloaked in, maximized.
    cloak: Option<(Instant, u64, bool)>,
    /// When the window last moved or changed size, or a setting changed,
    /// until the settings are saved.
    place_changed: Option<Instant>,
    /// The app icon of the start screen and of the title row.
    start_icon: Option<egui::TextureHandle>,
    title_icon: Option<egui::TextureHandle>,
    /// The library as last loaded or scanned.
    pub(crate) library: Arc<Library>,
    /// The scan under way, if any.
    scan: Option<Scan>,
    /// What it was started for: from the index (`load_index`) and every
    /// file read (`read_all`); a scan started over it does both too.
    scan_asked: (bool, bool),
    /// The library's folders watched, and when they last changed (a scan
    /// follows once they have rested for `watch::QUIET`).
    watcher: crate::library::watch::Watcher,
    watch_at: Option<Instant>,
    /// Wakes the UI from the scan's thread.
    wake: Wake,
    /// Tags read and of how many, while a scan reads them.
    pub(crate) scan_progress: Option<(usize, usize)>,
    /// The index has been read (the library shown is not just empty).
    pub(crate) loaded: bool,
    pub(crate) library_view: crate::ui::library::LibraryView,
    /// The right button is down (its press held back, `raw_input_hook`).
    right_held: bool,
    pub(crate) player: crate::player::Player,
    /// When files last came from another start (Explorer starts one per
    /// file of a selection: those within 300 ms make one playlist).
    last_received: Option<Instant>,
    /// The library and the list the mix had nothing more for.
    mix_dry: Option<(u64, u64)>,
    playlist_view: crate::ui::playlist::PlaylistView,
    /// The playlists there are, saved and of the library's folders.
    shelf: crate::player::playlists::Shelf,
    /// The playlist's revision and current entry last saved.
    saved_playlist: (u64, Option<usize>),
    /// The file info window (I, Alt+3), and a file to open it for at the
    /// end of the frame.
    file_info: crate::ui::info::InfoView,
    info_request: Option<PathBuf>,
    /// The editor of the library's views.
    view_editor: crate::ui::view_editor::ViewEditor,
    /// The album's preparation window.
    prepare: crate::ui::prepare::PrepareWindow,
    genre_order: crate::ui::genre_order::GenreOrder,
    cover_search: crate::ui::cover_search::CoverSearch,
    /// The file dialog open, on a thread of its own (`win/dialog.rs`).
    dialogs: crate::win::dialog::Dialogs,
    /// The plays and ratings, and the clock of the track heard.
    pub(crate) stats: crate::library::stats::Stats,
    favorites: crate::library::favorites::Favorites,
    listening: crate::library::stats::Listening,
    /// The tag editor.
    /// Over the others and the mini player as last applied to the window
    /// (`None`: not yet).
    applied_modes: Option<(bool, bool)>,
    /// The window layout switched from the mini player: switched once the
    /// whole window is back in its own layout's place.
    layout_after_mini: bool,
    /// The mini player's cover, read large, and the app icon for a track
    /// without one.
    mini_cover: crate::ui::mini::Cover,
    /// The cover under the playlist, read in the size shown.
    sharp_cover: crate::library::covers::Sharp,
    /// The mini player's record: how far it has turned.
    mini_spin: crate::ui::mini::Spin,
    mini_icon: Option<egui::TextureHandle>,
    /// The file heard when the library does not hold it, read.
    outside: crate::library::outside::Outside,
    /// The lyrics of the track heard, looked for while the playlist shows
    /// them.
    lyrics: crate::library::lyrics::Lyrics,
    /// The lyrics' window of the player and playlist layout.
    lyrics_window: crate::ui::lyrics::LyricsWindow,
    /// Back from the mini player, the window not grown yet: the whole
    /// window's panels wait, else the playlist and the library's panes
    /// took the mini player's size as their own (at most 1 s).
    growing: Option<Instant>,
    /// When the settings were last kept for the end of the session.
    kept_for_the_end: Instant,
    /// The window's layout as last applied (`apply_layout`).
    applied_layout: crate::settings::Shape,
    /// The tray icon while the setting is on, and whether the window's
    /// taskbar button is taken away (minimized to it).
    tray: Option<crate::win::tray::Tray>,
    off_taskbar: bool,
    /// The track notice by the notification area (`win/notice.rs`).
    notifier: crate::win::notice::Notifier,
    /// The external input's track (title, artist, album) last noticed, or
    /// first heard (`notify_live_track`); one waiting for its cover.
    live_noticed: Option<(String, String, String)>,
    live_pending: Option<((String, String, String), Instant)>,
    /// The equalizer's window (the player bar's button).
    eq_window: crate::ui::eq_window::EqWindow,
    /// The own scheme's panel (`ui/scheme_window.rs`).
    scheme_window: crate::ui::scheme_window::SchemeWindow,
    /// `METALAMP_VIEW_EDITOR` is set: open the editor once the library is
    /// loaded, for looking at it without a hand on the window (GUI checks).
    env_view_editor: bool,
}

impl App {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        settings: Settings,
        scan: Scan,
        wake: Wake,
        files: Vec<PathBuf>,
    ) -> Self {
        let ctx = &cc.egui_ctx;
        let _ = wake.set(ctx.clone());
        // Before any text is made.
        crate::i18n::set_lang(settings.language.resolve());
        crate::keymap::publish(&settings.keys);
        palette::set(settings.look());
        palette::apply(ctx);
        ctx.options_mut(|o| {
            // Ctrl+plus and Ctrl+minus are the app's, not egui's zoom.
            o.zoom_with_keyboard = false;
            o.input_options.max_double_click_delay = win::double_click_time();
            // A wheel notch scrolls 100 points instead of egui's 40 (as
            // qview and metalmd; Windows and Chromium scroll about that).
            o.input_options.line_scroll_speed = 100.0;
        });

        let hwnd = crate::win::caption::hwnd(cc);
        let mut cloak = None;
        if let Some(hwnd) = hwnd {
            // The window is still hidden (eframe shows it after the first
            // frame): the dark border and the place are set before it is
            // seen.
            crate::win::caption::set_dark(hwnd, settings.theme.is_dark());
            win::round_corners(hwnd);
            // The mini player at start: the whole window is placed hidden
            // and not maximized, and the mini player put over it before
            // it shows (`apply_modes`).
            let maximized = settings.place().is_some_and(|w| w.maximized) && !settings.mini;
            win::cloak(hwnd, true);
            cloak = Some((
                Instant::now() + UNCLOAK_TIMEOUT,
                ctx.cumulative_frame_nr(),
                maximized,
            ));
            if let Some(place) = settings.place() {
                win::place(hwnd, Some(place.normal), settings.default_size(), maximized);
            }
            win::set_least(settings.min_size());
            win::set_most_height(settings.most_height());
            let wake = ctx.clone();
            win::hook_window(hwnd, move || wake.request_repaint());
            crate::win::instance::listen(ctx, hwnd);
            // Explorer's selections, when the file types are this copy's or
            // COM started it for them.
            if crate::win::drop_target::by_com()
                || std::env::current_exe()
                    .is_ok_and(|exe| crate::win::assoc::status(&exe) == crate::win::assoc::Status::Registered)
            {
                crate::win::drop_target::serve();
            }
        }

        let player = crate::player::Player::new(
            ctx,
            settings.volume,
            settings.mute,
            settings.repeat,
            settings.shuffle,
            settings.output_device.clone(),
            settings.dsp.clone(),
        );
        let mut player = player;
        player.set_crossfade(settings.crossfade, settings.crossfade_in_albums);
        player.set_manual_crossfade(settings.crossfade_manual);
        player.set_seek_crossfade(settings.crossfade_seek);
        player.set_line_in_control(settings.line_in_control, settings.line_in_seek);
        let saved_playlist = load_playlist(&mut player, settings.playlist_current);
        // Played where it was left, once Play is pressed.
        if settings.playlist_position > 0
            && let Some(entry) = player.queue.current_entry()
        {
            player.resume = Some((entry.id, settings.playlist_position));
        }
        if let Some(source) = settings.playlist_mix.clone()
            && !player.queue.is_empty()
        {
            player.queue.set_mix(source);
        }
        // Files on the command line (Explorer's Open) play at once.
        let files = expand_playlists(files);
        // The rest of an Explorer selection comes from the other starts
        // as soon as the window listens: added to these, not over them.
        let last_received = (!files.is_empty()).then(Instant::now);
        if !files.is_empty() {
            player.play_paths(files, 0);
        }
        let mut updates = Updates::new(settings.check_updates, settings.last_update_check);
        updates.start_if_due(ctx);
        let about = AboutDialog::default();
        let watcher = crate::library::watch::Watcher::start(&settings.library_folders, &wake);
        let settings_layout = settings.shape();
        Self {
            settings,
            settings_dialog: SettingsDialog::from_env(),
            visual: crate::ui::visual::Visualizer::new(),
            cover_fade: palette::CoverFade::default(),
            heard: Vec::new(),
            heard_side: Vec::new(),
            live_cover: None,
            live_zoom: false,
            heard_moved: (0, Instant::now()),
            player_area: egui::Rect::NOTHING,
            about,
            statistics: crate::ui::statistics::StatisticsView::from_env(),
            dropped: Default::default(),
            updates,
            hwnd,
            taskbar: hwnd.and_then(crate::win::taskbar::Taskbar::new),
            smtc: None,
            smtc_failed: false,
            volume_hook: None,
            volume_hook_failed: false,
            last_volume: None,
            last_media: None,
            cloak,
            place_changed: None,
            start_icon: None,
            title_icon: None,
            library: Arc::new(Library::default()),
            scan: Some(scan),
            // As `main` starts it.
            scan_asked: (true, false),
            watcher,
            watch_at: None,
            wake,
            scan_progress: None,
            loaded: false,
            library_view: crate::ui::library::LibraryView::new(ctx),
            right_held: false,
            file_info: crate::ui::info::InfoView::new(player.releaser()),
            player,
            last_received,
            mix_dry: None,
            playlist_view: crate::ui::playlist::PlaylistView::default(),
            shelf: crate::player::playlists::Shelf::default(),
            saved_playlist,
            info_request: None,
            view_editor: crate::ui::view_editor::ViewEditor::default(),
            prepare: crate::ui::prepare::PrepareWindow::default(),
            genre_order: Default::default(),
            cover_search: Default::default(),
            dialogs: crate::win::dialog::Dialogs::default(),
            stats: crate::library::stats::Stats::load(),
            favorites: crate::library::favorites::Favorites::load(),
            listening: crate::library::stats::Listening::default(),
            eq_window: crate::ui::eq_window::EqWindow::from_env(),
            scheme_window: crate::ui::scheme_window::SchemeWindow::from_env(),
            tray: None,
            off_taskbar: false,
            notifier: crate::win::notice::Notifier::default(),
            live_noticed: None,
            live_pending: None,
            applied_modes: None,
            layout_after_mini: false,
            mini_cover: Default::default(),
            sharp_cover: Default::default(),
            mini_spin: Default::default(),
            outside: Default::default(),
            lyrics: Default::default(),
            lyrics_window: Default::default(),
            mini_icon: None,
            growing: None,
            kept_for_the_end: Instant::now(),
            applied_layout: settings_layout,
            env_view_editor: std::env::var_os("METALAMP_VIEW_EDITOR").is_some(),
        }
    }

    /// The scan's news: the library from the index, the progress, the
    /// library as the folders hold it.
    fn poll_scan(&mut self) {
        let Some(scan) = &self.scan else { return };
        let mut finished = false;
        for msg in scan.poll() {
            match msg {
                ScanMsg::Loaded(library) => {
                    self.library = library;
                    self.loaded = true;
                }
                ScanMsg::Progress { done, total } => self.scan_progress = Some((done, total)),
                ScanMsg::Done(scanned) => {
                    log::info!(
                        "library: {} tracks, {} read, in {} ms",
                        scanned.library.tracks.len(),
                        scanned.read,
                        scanned.took.as_millis()
                    );
                    if scanned.read > 0 {
                        crate::library::covers::prune(Arc::clone(&scanned.library));
                    }
                    self.library_view.covers.look_again();
                    self.favorites.follow(&self.library, &scanned.library);
                    self.library = scanned.library;
                    self.loaded = true;
                    finished = true;
                }
            }
        }
        if finished {
            self.scan = None;
            self.scan_progress = None;
        }
    }

    /// The folders read again once they have rested after a change: a
    /// frame is asked for when the rest is over (a scan under way wakes
    /// the app when it ends).
    fn follow_folders(&mut self, ctx: &egui::Context) {
        if self.watcher.take_changed() {
            self.watch_at = Some(Instant::now());
        }
        let Some(at) = self.watch_at else { return };
        let rested = at.elapsed();
        if rested < crate::library::watch::QUIET {
            ctx.request_repaint_after(crate::library::watch::QUIET - rested);
        } else if !self.scanning() {
            log::debug!("watch: the folders changed, reading them again");
            self.watch_at = None;
            self.rescan();
        }
    }

    /// Scan the library's folders again (the bar's button, a folder added or removed),
    /// keeping the tags of unchanged files. A scan under way is dropped,
    /// what it was started for kept (`start_scan_from`).
    pub(crate) fn rescan(&mut self) {
        self.start_scan(false);
    }

    /// Every file's tags read again (the folders' menu): a tagger may
    /// change a tag and keep the file's size and time.
    fn read_all(&mut self) {
        self.start_scan(true);
    }

    fn start_scan(&mut self, read_all: bool) {
        self.start_scan_from(false, read_all);
    }

    /// A scan from the index (`load_index`, which reads again the MP3s whose
    /// ID3v1 tags it read in another code page) or from the library shown.
    /// A scan under way is dropped, and what it was started for is done
    /// by this one too: a rescan (the bar's button, tags written) during
    /// "Read all the tags again" gave up reading them all.
    fn start_scan_from(&mut self, load_index: bool, read_all: bool) {
        // A scan that has sent its end, not yet taken, is over: what it was
        // started for is done (else a rescan then read every file again).
        self.poll_scan();
        let (load_index, read_all) = match (&self.scan, self.scan_asked) {
            (Some(_), (index, all)) => (load_index || index, read_all || all),
            (None, _) => (load_index, read_all),
        };
        self.scan_asked = (load_index, read_all);
        self.scan_progress = None;
        // The folders as they are now, a disk plugged in since included.
        self.watcher =
            crate::library::watch::Watcher::start(&self.settings.library_folders, &self.wake);
        self.scan = Some(Scan::start(
            self.settings.library_folders.clone(),
            Some(Arc::clone(&self.library)),
            load_index,
            read_all,
            Arc::clone(&self.wake),
        ));
    }

    /// The code page of ID3v1 as the settings have it; changed, the tracks
    /// that may have come of it are read again (as the index's code page,
    /// written by each scan, is not this one).
    fn follow_id3v1_code_page(&mut self, ctx: &egui::Context) {
        let code_page = self.settings.id3v1_encoding.code_page();
        if crate::library::id3v1::set_code_page(code_page) {
            log::debug!("ID3v1 code page {code_page}: the library read again");
            self.start_scan_from(true, false);
            self.outside.read_again(ctx);
            self.playlist_view.loose.forget();
        }
    }

    pub(crate) fn scanning(&self) -> bool {
        self.scan.is_some()
    }

    /// Add `folder` to the library (not one already in it, inside one of
    /// its folders) and scan.
    pub(crate) fn add_folder(&mut self, folder: PathBuf) {
        let inside = |a: &std::path::Path, b: &std::path::Path| {
            let (a, b) = (
                a.to_string_lossy().to_lowercase(),
                b.to_string_lossy().to_lowercase(),
            );
            a == b || a.starts_with(&format!("{}\\", b.trim_end_matches('\\')))
        };
        if self
            .settings
            .library_folders
            .iter()
            .any(|f| inside(&folder, f))
        {
            return;
        }
        // A folder holding ones already listed takes their place.
        self.settings
            .library_folders
            .retain(|f| !inside(f, &folder));
        self.settings.library_folders.push(folder);
        self.sync_settings();
        self.settings.save_in_background();
        self.rescan();
    }

    fn library_action(&mut self, action: crate::ui::library::LibraryAction, ctx: &egui::Context) {
        use crate::ui::library::LibraryAction;
        match action {
            LibraryAction::Rescan => self.rescan(),
            LibraryAction::ReadAll => self.read_all(),
            LibraryAction::AddFolder => self.pick_folder(ctx),
            LibraryAction::RemoveFolder(i) => {
                if i < self.settings.library_folders.len() {
                    self.settings.library_folders.remove(i);
                    self.sync_settings();
                    self.settings.save_in_background();
                    self.rescan();
                }
            }
            LibraryAction::Play { tracks, start } => {
                let paths = self.paths_of(&tracks);
                self.player.play_paths(paths, start);
            }
            LibraryAction::PlayNext(tracks) => {
                let paths = self.paths_of(&tracks);
                self.player.play_next(paths);
            }
            LibraryAction::Enqueue(tracks) => {
                let paths = self.paths_of(&tracks);
                self.player.enqueue(paths);
            }
            LibraryAction::Playlist(path, what) => {
                use crate::ui::playlist::PlaylistAction;
                use crate::ui::playlists::Do;
                let action = match what {
                    Do::Open => PlaylistAction::OpenFile(path),
                    Do::Delete => PlaylistAction::Delete(path),
                    Do::Hide => PlaylistAction::Hide(path),
                    Do::PlayNext => {
                        let paths = self.playlist_entries(path);
                        return self.player.play_next(paths);
                    }
                    Do::Enqueue => {
                        let paths = self.playlist_entries(path);
                        return self.player.enqueue(paths);
                    }
                };
                self.playlist_actions(vec![action], ctx);
            }
            LibraryAction::SavePlaylist(name) => {
                let action = crate::ui::playlist::PlaylistAction::SaveAs(name);
                self.playlist_actions(vec![action], ctx);
            }
            LibraryAction::ExportPlaylist => self.export_playlist(ctx),
            LibraryAction::ShowHiddenPlaylists => {
                let action = crate::ui::playlist::PlaylistAction::ShowHidden;
                self.playlist_actions(vec![action], ctx);
            }
            LibraryAction::Settings => self.settings_dialog.toggle(),
            LibraryAction::Statistics => self.statistics.toggle(),
            LibraryAction::Info(track) => {
                if let Some(t) = self.library.tracks.get(track as usize) {
                    self.info_request = Some(t.path.clone());
                }
            }
            LibraryAction::GoTo {
                album,
                track,
                to_album,
            } => self.go_to(album, track, to_album),
            LibraryAction::GenreOrder(genre) => self.genre_order.open(genre.as_deref()),
            LibraryAction::Mix(source) => self.start_mix(source, None),
            LibraryAction::MixLike(track, from_it) => self.start_mix_like(track, from_it),
            LibraryAction::GoToGenre(name) => {
                self.library_view.go_to_genre(&mut self.settings, &name);
                self.place_changed = Some(Instant::now());
                self.playlist_view.focused = false;
            }
            LibraryAction::EditTags(tracks) => {
                let paths = self.paths_of(&tracks);
                if let Some(ctx) = self.wake.get().cloned() {
                    self.file_info.open(&ctx, paths, true);
                }
            }
            LibraryAction::AlbumInfo(tracks) => {
                let paths = self.paths_of(&tracks);
                if let Some(ctx) = self.wake.get().cloned() {
                    self.file_info.open_all(&ctx, paths);
                }
            }
            LibraryAction::Prepare(album) => self.prepare_album(album, ctx),
            LibraryAction::FindCover(album) => self.find_cover(album, ctx),
            LibraryAction::FindCovers => {
                let priority = self.settings.cover_priority;
                self.cover_search.open_queue(ctx, &self.library, priority);
            }
            LibraryAction::PrepareFolder => self.ask_prepare_folder(ctx),
            LibraryAction::Favorite(album, starred) => {
                if let Some(a) = self.library.albums.get(album as usize) {
                    let now = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map_or(0, |d| d.as_secs());
                    self.favorites.set(&a.key, starred, now);
                }
            }
            LibraryAction::Rate(tracks, n) => {
                let paths = self.paths_of(&tracks);
                self.stats.rate(&paths, n);
            }
            LibraryAction::NewView => self
                .view_editor
                .open_new(&self.library, &self.settings.library_folders),
            LibraryAction::EditView(name) => {
                if let Some(view) = self.settings.views.iter().find(|v| v.name == name) {
                    self.view_editor.open_edit(
                        &self.library,
                        &self.settings.library_folders,
                        view.clone(),
                    );
                }
            }
        }
    }

    fn paths_of(&self, tracks: &[crate::library::TrackId]) -> Vec<PathBuf> {
        tracks
            .iter()
            .filter_map(|&t| self.library.tracks.get(t as usize))
            .map(|t| t.path.clone())
            .collect()
    }

    /// The library's track heard, if it is one.
    fn playing_track(&self) -> Option<crate::library::TrackId> {
        let path = self.player.playing_path()?;
        self.library.track_at(path)
    }

    /// The track heard, else the playlist's current one: the library's,
    /// else the file's as read (`outside`) once it is.
    fn shown_track(&self) -> Option<&crate::library::Track> {
        if self.player.live.is_some() {
            return None;
        }
        let path = self
            .player
            .playing_path()
            .or_else(|| self.player.queue.current_entry().map(|e| &e.path))?;
        match self.library.track_at(path) {
            Some(id) => self.library.tracks.get(id as usize),
            None => self.outside.track(path),
        }
    }

    /// Follows the file heard (or the playlist's current one) when the
    /// library does not hold it.
    fn follow_outside(&mut self, ctx: &egui::Context) {
        let path = self
            .player
            .playing_path()
            .or_else(|| self.player.queue.current_entry().map(|e| &e.path))
            .filter(|p| self.library.track_at(p).is_none())
            .cloned();
        self.outside
            .follow(ctx, path.as_deref(), self.settings.cover_priority);
    }

    /// Looks for the lyrics of the track heard (else the playlist's current
    /// one) while the playlist may show them (the panel under it set to the
    /// lyrics, or to them when there are any) or their window is open.
    fn follow_lyrics(&mut self, ctx: &egui::Context) {
        let wanted = self.settings.lyrics_window
            || (self.settings.window_layout != WindowLayout::Playlist
                && self.settings.playlist_under_shown
                && self.settings.playlist_under != crate::settings::UnderShows::Cover
                && self.settings.playlist_visible);
        if !wanted {
            return;
        }
        // The external input: LRCLIB's, by what its program says it plays
        // (no file: its own lyrics are not looked for, nor written).
        if self.player.live.is_some() {
            let ask = self.player.live_playing().map(|p| crate::library::lyrics::Ask {
                // No file can have it (`<` is not allowed in a name), and
                // its extension is none of a tag's: nothing to write into.
                path: PathBuf::from(format!("<external input>/{} - {}.external", p.artist, p.title)),
                duration_ms: p.timeline.map_or(0, |t| t.length_ms.min(u64::from(u32::MAX)) as u32),
                artist: p.artist,
                title: p.title,
                album: p.album,
                online: self.settings.lyrics_online,
                lrclib_first: true,
            });
            // The track's length, once told, stays what it was asked with:
            // a program may refine it (a browser), and each change would
            // be asked anew. Told after the title, it is asked once more.
            let ask = ask.map(|mut ask| {
                if let Some(before) = self
                    .lyrics
                    .asked()
                    .filter(|b| b.path == ask.path && b.duration_ms != 0)
                {
                    ask.duration_ms = before.duration_ms;
                }
                ask
            });
            match ask {
                Some(ask) => self.lyrics.follow(ctx, Some(ask)),
                None => self.lyrics.clear(),
            }
            return;
        }
        let Some(path) = self.playing_or_current_path() else {
            self.lyrics.clear();
            return;
        };
        let track = self.shown_track();
        let field = |f: fn(&crate::library::Track) -> &String| track.map(f).cloned().unwrap_or_default();
        let mut artist = field(|t| &t.artist);
        if artist.trim().is_empty() {
            artist = field(|t| &t.album_artist);
        }
        let ask = crate::library::lyrics::Ask {
            artist,
            title: field(|t| &t.title),
            album: field(|t| &t.album),
            duration_ms: track.map_or(0, |t| t.duration_ms),
            online: self.settings.lyrics_online,
            lrclib_first: self.settings.lyrics_priority == crate::settings::LyricsPriority::Lrclib,
            path,
        };
        self.lyrics.follow(ctx, Some(ask));
    }

    /// LRCLIB's lyrics shown written into the file's tag, the MP3's other
    /// tags as the settings say (as the file info writes them).
    fn save_lyrics(&mut self, ctx: &egui::Context) {
        let how = crate::library::edit::WriteTags {
            id3v2: self.settings.id3v2_version,
            id3v1: self.settings.id3v1,
            ape: self.settings.ape,
        };
        self.lyrics.save_to_tag(ctx, self.player.releaser(), how);
    }

    /// What the playlist shows under its list.
    fn under_playlist<'a>(
        settings: &'a mut Settings,
        lyrics: &'a crate::library::lyrics::Lyrics,
        cover: Option<&'a egui::TextureHandle>,
    ) -> crate::ui::playlist::Under<'a> {
        crate::ui::playlist::Under {
            cover,
            shown: &mut settings.playlist_under_shown,
            shows: &mut settings.playlist_under,
            lyrics_window: &mut settings.lyrics_window,
            lyrics: lyrics.state(),
            online: settings.lyrics_online,
        }
    }

    /// The title and the second line of the player bar: the track heard,
    /// else the playlist's current one; from the library or the file's
    /// tags, else the file's name.
    fn now_playing(&self) -> (String, String, Option<crate::library::TrackId>) {
        let external = || tr!("External input", "Внешний вход").to_owned();
        // The external input that could not play: why, until another play.
        // What may forbid a recording only when the device did not open.
        if let Some((name, message)) = &self.player.live_failed {
            let why = if message == crate::audio::LIVE_LOOP {
                tr!(
                    format!("{name}: the sound output plays into this input (a loop). Another output can be chosen in the settings, Sound"),
                    format!("{name}: вывод звука играет в этот вход (петля). Другой вывод можно выбрать в настройках, «Звук»")
                )
            } else if let Some(why) = message.strip_prefix(crate::audio::NO_OUTPUT) {
                let why = why.trim_start_matches(':').trim();
                tr!(
                    format!("{name}: no sound output ({why})"),
                    format!("{name}: вывод звука не открылся ({why})")
                )
            } else if let Some(why) = message.strip_prefix(crate::audio::LIVE_LOST) {
                let why = why.trim_start_matches(':').trim();
                tr!(
                    format!("{name}: the recording stopped ({why})"),
                    format!("{name}: запись прервалась ({why})")
                )
            } else {
                tr!(
                    format!("{name}: not opened ({message}). An antivirus or Windows' privacy settings (the microphone) may forbid MetalAMP to record"),
                    format!("{name}: не открылся ({message}). Возможно, запись запретил антивирус или параметры конфиденциальности Windows (микрофон)")
                )
            };
            return (external(), why, None);
        }
        // Opening: the device, or after a while what may hold it.
        if let (Some(name), Some(waited)) = (&self.player.live, self.player.live_opening()) {
            let second = if waited < Duration::from_secs(2) {
                tr!(format!("{name}: opening…"), format!("{name}: открывается…"))
            } else {
                tr!(
                    format!("{name}: waiting to record; an antivirus may be asking to allow MetalAMP"),
                    format!("{name}: ждёт разрешения на запись; возможно, антивирус спрашивает, разрешить ли MetalAMP")
                )
            };
            return (external(), second, None);
        }
        // The external input: what its program says it plays, else
        // "External input" and the device's name.
        if let Some(name) = &self.player.live {
            return match self.player.live_playing() {
                Some(p) => {
                    let second = match (p.artist.is_empty(), p.album.is_empty()) {
                        (false, false) => format!("{} — {}", p.artist, p.album),
                        (false, true) => p.artist,
                        (true, false) => p.album,
                        (true, true) => name.clone(),
                    };
                    (p.title, second, None)
                }
                None => (external(), name.clone(), None),
            };
        }
        let path = self
            .player
            .playing_path()
            .or_else(|| self.player.queue.current_entry().map(|e| &e.path));
        let Some(path) = path else {
            return (String::new(), String::new(), None);
        };
        let id = self.library.track_at(path);
        let track = match id {
            Some(id) => self.library.tracks.get(id as usize),
            None => self.outside.track(path),
        };
        match track {
            Some(t) => {
                let artist = if t.artist.is_empty() {
                    crate::library::unknown_artist().to_owned()
                } else {
                    t.artist.clone()
                };
                let mut second = artist;
                if !t.album.is_empty() {
                    second += &format!(" — {}", t.album);
                    if t.year > 0 {
                        second += &format!(" ({})", t.year);
                    }
                }
                (t.title.clone(), second, id)
            }
            None => (
                path.file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                path.parent()
                    .map(|p| p.display().to_string())
                    .unwrap_or_default(),
                None,
            ),
        }
    }

    /// The album I or Alt+3 shows, all its tracks at once: the one chosen in
    /// the library, unless the playlist's selection has the keys or a track
    /// is selected (`info_path`'s then).
    fn info_album(&self) -> Option<Vec<PathBuf>> {
        let of_playlist = self.playlist_view.focused && self.playlist_view.selected_entry().is_some();
        if of_playlist || self.settings.mini || self.settings.window_layout != WindowLayout::Library {
            return None;
        }
        let tracks = self.library_view.album_to_show(&self.library)?;
        (!tracks.is_empty()).then(|| self.paths_of(&tracks))
    }

    /// Esc: the selection of what has the keys let go, or, with none there,
    /// the other's: the playlist's, the library's (when it is shown).
    fn deselect(&mut self, ctx: &egui::Context) {
        let library = self.settings.window_layout == WindowLayout::Library;
        let first = self.playlist_view.focused && self.playlist_view.deselect();
        if first
            || library && self.library_view.deselect()
            || self.playlist_view.deselect()
        {
            ctx.request_repaint();
        }
    }

    /// The file I or Alt+3 shows: the one selected last, in the playlist when
    /// it was clicked last, else in the library's tracks; else the one
    /// playing (or the playlist's current one).
    fn info_path(&self) -> Option<PathBuf> {
        let entries = self.player.queue.entries();
        if self.playlist_view.focused
            && let Some(e) = self
                .playlist_view
                .selected_entry()
                .and_then(|i| entries.get(i))
        {
            return Some(e.path.clone());
        }
        if let Some(t) = self.library_view.selected_track_of(&self.library) {
            return self.library.tracks.get(t as usize).map(|t| t.path.clone());
        }
        self.player
            .playing_path()
            .or_else(|| self.player.queue.current_entry().map(|e| &e.path))
            .cloned()
    }

    /// The library's track the keys to go to an album or an artist take:
    /// the playlist's selection when it has the keys, the tracks' table's
    /// when it has them, else the track heard (or the playlist's current
    /// one). None when the library does not hold it.
    fn go_to_track(&self) -> Option<crate::library::TrackId> {
        if self.playlist_view.focused {
            let entries = self.player.queue.entries();
            if let Some(e) = self
                .playlist_view
                .selected_entry()
                .and_then(|i| entries.get(i))
            {
                return self.library.track_at(&e.path);
            }
        } else if self.library_view.focus == crate::ui::library::Pane::Tracks
            && let Some(t) = self.library_view.selected_track_of(&self.library)
        {
            return Some(t);
        }
        self.library.track_at(&self.playing_or_current_path()?)
    }

    /// The path of the track heard, else of the playlist's current one.
    fn playing_or_current_path(&self) -> Option<PathBuf> {
        if self.player.live.is_some() {
            return None;
        }
        self.player
            .playing_path()
            .or_else(|| self.player.queue.current_entry().map(|e| &e.path))
            .cloned()
    }

    /// The cover of the track heard (else of the playlist's current one):
    /// the library's thumbnail, else the file's own as read.
    fn playing_cover(&mut self, ctx: &egui::Context) -> Option<egui::TextureHandle> {
        let (_, _, track) = self.now_playing();
        let Some(t) = track else {
            if self.player.live.is_some() {
                return self.live_cover(ctx);
            }
            return self.outside.cover();
        };
        let album = &self.library.albums[self.library.album_of[t as usize] as usize];
        self.library_view.covers.get(ctx, &self.library, album)
    }

    /// `playing_cover` for the panel under the playlist: in the pixels it
    /// takes there.
    fn playlist_cover(&mut self, ctx: &egui::Context) -> Option<egui::TextureHandle> {
        let thumb = self.playing_cover(ctx)?;
        // The external input's is as large as its program gives it.
        if self.player.live.is_some() {
            return Some(thumb);
        }
        let (_, _, track) = self.now_playing();
        let path = self.playing_or_current_path();
        let px = self.playlist_view.cover_px;
        let (library, covers) = (&self.library, &self.library_view.covers);
        let priority = self.settings.cover_priority;
        let sharp = self.sharp_cover.of(ctx, thumb, px, || match track {
            Some(t) => {
                let album = &library.albums[library.album_of[t as usize] as usize];
                Some(covers.source(library, album))
            }
            None => crate::library::covers::Source::file(&path?, priority),
        });
        Some(sharp)
    }

    /// The cover its program gives of what plays into the external input,
    /// made a texture once for each.
    fn live_cover(&mut self, ctx: &egui::Context) -> Option<egui::TextureHandle> {
        let playing = self.player.live_playing();
        let Some((revision, image)) =
            playing.and_then(|p| Some((p.revision, p.cover?)))
        else {
            self.live_cover = None;
            return None;
        };
        if self.live_cover.as_ref().is_none_or(|(r, _, _)| *r != revision) {
            let colours = palette::cover_colours(&image.pixels);
            let options = egui::TextureOptions::LINEAR
                .with_mipmap_mode(Some(egui::TextureFilter::Linear));
            let texture = ctx.load_texture("live_cover", (*image).clone(), options);
            self.live_cover = Some((revision, texture, colours));
        }
        self.live_cover.as_ref().map(|(_, t, _)| t.clone())
    }

    /// The external input's cover large over the window (`live_zoom`), its
    /// album (else its title) and its size under it; it follows the
    /// program's track, and goes when there is no cover any more.
    fn show_live_zoom(&mut self, ctx: &egui::Context) {
        if !self.live_zoom {
            return;
        }
        let texture = match self.player.live {
            Some(_) => self.live_cover(ctx),
            None => None,
        };
        let Some(texture) = texture else {
            self.live_zoom = false;
            return;
        };
        let [w, h] = texture.size();
        let what = self.player.live_playing().map(|p| {
            let named = if p.album.is_empty() { p.title } else { p.album };
            if p.artist.is_empty() { named } else { format!("{} — {named}", p.artist) }
        });
        let note = match what {
            Some(what) => format!("{what} · {w} × {h}"),
            None => format!("{w} × {h}"),
        };
        if crate::ui::cover_zoom(ctx, "live_zoom", &texture, Some(&note), false, true) {
            self.live_zoom = false;
        }
    }

    /// The colours of the cover `playing_cover` shows: `Some(None)` when
    /// it has none, `None` while its thumbnail is not made yet.
    fn playing_cover_colours(&self) -> Option<Option<[egui::Color32; 3]>> {
        let (_, _, track) = self.now_playing();
        if self.player.live.is_some() {
            return Some(self.live_cover.as_ref().and_then(|(_, _, c)| *c));
        }
        match track {
            Some(t) => {
                let album = &self.library.albums[self.library.album_of[t as usize] as usize];
                self.library_view.covers.colours(&self.library, album)
            }
            None if self.playing_or_current_path().is_some() => Some(self.outside.colours()),
            None => Some(None),
        }
    }

    /// The mini player in the whole window.
    fn mini_player(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let (title, artist, _) = self.now_playing();
        let path = self.playing_or_current_path();
        let cover = if self.player.live.is_some() {
            self.live_cover(&ctx)
        } else {
            self.mini_cover
                .of(&ctx, path.as_deref(), self.settings.cover_priority)
        };
        let icon = crate::ui::app_icon(&ctx, 128.0, &mut self.mini_icon);
        let now = self.now_shown(&title, &artist, cover);
        let look = crate::ui::mini::Look {
            names: self.settings.mini_names,
            style: self.settings.mini_style,
        };
        let cmds = crate::ui::mini::show(ui, &now, &icon, look, &mut self.mini_spin);
        self.bar_commands(cmds);
    }

    /// The player bar's layout: the one chosen, or the narrow one of the
    /// player and playlist layout.
    fn bar_layout(&self) -> crate::settings::BarLayout {
        match self.settings.window_layout {
            WindowLayout::Library => self.settings.bar_layout,
            WindowLayout::Playlist => crate::settings::BarLayout::Winamp,
        }
    }

    /// What the player bar and the mini player show.
    fn now_shown<'a>(
        &self,
        title: &'a str,
        artist: &'a str,
        cover: Option<egui::TextureHandle>,
    ) -> crate::ui::player_bar::NowPlaying<'a> {
        let track = self.shown_track();
        let (bitrate, sample_rate, channels) =
            track.map_or((0, 0, 0), |t| (t.bitrate, t.sample_rate, t.channels));
        // "N. Artist – Title", as the playlist has it (its template, its
        // number when it shows them).
        let number = self
            .player
            .queue
            .current()
            .filter(|_| self.settings.playlist_numbers && self.player.live.is_none())
            .map(|i| format!("{}. ", i + 1));
        let heading = match track {
            Some(t) => crate::player::title_format::line(&self.settings.playlist_format, t),
            // What plays into the external input: "Artist – Title".
            None => match self.player.live_playing() {
                Some(p) if !p.artist.is_empty() => format!("{} – {}", p.artist, p.title),
                _ => title.to_owned(),
            },
        };
        let heading = format!("{}{heading}", number.unwrap_or_default());
        crate::ui::player_bar::NowPlaying {
            heading,
            layout: self.bar_layout(),
            visual: self.settings.visual(),
            visual_click: self.settings.visual_click,
            look: self.settings.look(),
            status: self.player.status,
            title,
            artist,
            bitrate,
            sample_rate,
            channels,
            position_ms: self.player.position_ms(),
            duration_ms: self.player.duration_ms(),
            seekable: match self.player.live {
                Some(_) => self.player.live_controls().is_some_and(|c| c.seek),
                None => true,
            },
            wandering: self.player.live.is_some() && self.player.duration_ms() == 0,
            external: self.player.live.is_some(),
            remaining: self.settings.time_remaining,
            volume: self.player.volume,
            mute: self.player.mute,
            shuffle: self.player.queue.shuffle(),
            repeat: self.player.queue.repeat,
            eq: self.settings.dsp.eq,
            enhancer: self.settings.dsp.enhancer,
            stop_after: self.player.stop_after,
            playlist: (self.settings.window_layout == WindowLayout::Playlist)
                .then_some(!self.settings.player_only),
            cover,
        }
    }

    fn player_bar(&mut self, ui: &mut egui::Ui) {
        use crate::ui::player_bar;
        let ctx = ui.ctx().clone();
        let (title, artist, _) = self.now_playing();
        let cover = self.playing_cover(&ctx);
        if self.settings.look().visual == palette::VisualColours::Cover {
            let target = self.playing_cover_colours();
            if self.cover_fade.follow(target) {
                ctx.request_repaint();
            }
        }
        // The visualization: the samples heard now, for its display's size.
        let size = player_bar::visual_size(self.bar_layout(), ui.max_rect());
        let mut heard = std::mem::take(&mut self.heard);
        let mut side = std::mem::take(&mut self.heard_side);
        let visual = self.settings.visual();
        // Only the stereo displays need the side. What the device holds
        // and plays next comes too: the analysis looks ahead into it.
        let stereo = self.visual.wants_stereo(visual);
        self.visual.set_segment(self.player.segment_start());
        let at = self.player.heard_ahead(
            crate::ui::visual::FETCH,
            crate::ui::visual::AHEAD_S,
            &mut heard,
            stereo.then_some(&mut side),
        );
        if let Some((h, _)) = at
            && h.end != self.heard_moved.0
        {
            self.heard_moved = (h.end, Instant::now());
        }
        self.visual.feed_ahead(
            visual,
            at.map(|(h, _)| (heard.as_slice(), h)),
            at.map_or(0, |(_, ahead)| ahead),
            at.filter(|_| stereo).map(|_| side.as_slice()),
            size,
        );
        self.heard = heard;
        self.heard_side = side;
        let now = self.now_shown(&title, &artist, cover);
        let cmds = player_bar::show(ui, &now, &mut self.visual);
        self.bar_commands(cmds);
    }

    /// What a click in the player bar or the mini player asks for.
    fn bar_commands(&mut self, cmds: Vec<crate::ui::player_bar::BarCmd>) {
        use crate::ui::player_bar::BarCmd;
        for cmd in cmds {
            match cmd {
                BarCmd::Whole => {
                    self.settings.mini = false;
                    self.place_changed = Some(Instant::now());
                }
                BarCmd::MiniNames(on) => {
                    self.settings.mini_names = on;
                    self.place_changed = Some(Instant::now());
                }
                BarCmd::MiniStyle(style) => {
                    self.settings.mini_style = style;
                    self.place_changed = Some(Instant::now());
                }
                BarCmd::Previous => self.player.previous(),
                BarCmd::PlayPause => self.player.toggle_pause(),
                BarCmd::Stop => self.player.stop(),
                BarCmd::Next => self.player.next(),
                BarCmd::Shuffle => {
                    let on = !self.player.queue.shuffle();
                    self.player.set_shuffle(on);
                    self.place_changed = Some(Instant::now());
                }
                BarCmd::Repeat => {
                    let next = self.player.queue.repeat.next();
                    self.player.set_repeat(next);
                    self.place_changed = Some(Instant::now());
                }
                BarCmd::Mute => {
                    self.player.toggle_mute();
                    self.place_changed = Some(Instant::now());
                }
                BarCmd::Volume(v) => {
                    self.player.set_volume(v);
                    self.place_changed = Some(Instant::now());
                }
                BarCmd::Seek(ms) => self.player.seek(ms),
                BarCmd::Info => self.info_request = self.playing_or_current_path(),
                BarCmd::Cover => self.live_zoom = true,
                BarCmd::TimeMode => {
                    self.settings.time_remaining = !self.settings.time_remaining;
                    self.place_changed = Some(Instant::now());
                }
                BarCmd::Visual(v) => {
                    self.settings.set_visual(v);
                    self.place_changed = Some(Instant::now());
                }
                BarCmd::VisualColours(c) => {
                    // Only the visualization's colours: egui's own stay.
                    *self.settings.visual_colours_mut() = c;
                    palette::set(self.settings.look());
                    self.place_changed = Some(Instant::now());
                }
                BarCmd::EditScheme(display) => self.scheme_window.open_under(display),
                BarCmd::Equalizer(button) => self.eq_window.toggle(button),
                BarCmd::Playlist => self.fold_playlist(!self.settings.player_only),
            }
        }
    }

    /// The arrows with the pointer over the title row or the player bar
    /// (the mini player): left and right seek, up and down set the volume,
    /// unless a text field has the focus (else they move in the library's
    /// panes).
    fn pointer_keys(&mut self, ctx: &egui::Context, over_player: bool) {
        if !over_player || ctx.memory(|m| m.focused().is_some()) {
            return;
        }
        // The bare arrows only: `consume_key` lets Shift and Alt through,
        // and those chords are the keymap's.
        let pressed =
            |k: Key| ctx.input_mut(|i| i.modifiers.is_none() && i.consume_key(Modifiers::NONE, k));
        let step = self.settings.seek_seconds();
        if pressed(Key::ArrowRight) {
            self.player.seek_by(step);
        }
        if pressed(Key::ArrowLeft) {
            self.player.seek_by(-step);
        }
        if pressed(Key::ArrowUp) {
            self.step_volume(1);
        }
        if pressed(Key::ArrowDown) {
            self.step_volume(-1);
        }
    }

    /// The volume `steps` volume steps up (or down).
    fn step_volume(&mut self, steps: i32) {
        self.change_volume(steps * self.settings.volume_percent());
    }

    /// The volume `percent` up (or down).
    fn change_volume(&mut self, percent: i32) {
        let v = (i32::from(self.player.volume) + percent).clamp(0, 100) as u8;
        self.player.set_volume(v);
        self.place_changed = Some(Instant::now());
    }

    /// What plays of the playlist at `path`, as when one is opened from
    /// Explorer.
    fn playlist_entries(&self, path: PathBuf) -> Vec<PathBuf> {
        expand_playlists(vec![path])
            .into_iter()
            .map(|p| self.library.path_as_known(p))
            .collect()
    }

    /// What the playlist's clicks, keys and menus ask for.
    fn playlist_actions(
        &mut self,
        actions: Vec<crate::ui::playlist::PlaylistAction>,
        ctx: &egui::Context,
    ) {
        for action in actions {
            match action {
                crate::ui::playlist::PlaylistAction::Play(i) => self.player.play_index(i),
                crate::ui::playlist::PlaylistAction::ShowInFolder(i) => {
                    if let Some(e) = self.player.queue.entries().get(i) {
                        win::show_in_folder(&e.path);
                    }
                }
                crate::ui::playlist::PlaylistAction::Info(i) => {
                    self.info_request = self.player.queue.entries().get(i).map(|e| e.path.clone());
                }
                crate::ui::playlist::PlaylistAction::InfoPlaying => {
                    self.info_request = self.playing_or_current_path();
                }
                crate::ui::playlist::PlaylistAction::StopAfter => {
                    self.player.toggle_stop_after();
                }
                crate::ui::playlist::PlaylistAction::PlayNext(indices) => {
                    self.player.move_next(&indices);
                }
                crate::ui::playlist::PlaylistAction::SaveAs(name) => {
                    if let Err(e) = crate::player::playlists::save(&name, &self.playlist_m3u8()) {
                        log::warn!("cannot save the playlist {name}: {e}");
                    }
                    self.shelf.again();
                }
                crate::ui::playlist::PlaylistAction::OpenFile(path) => {
                    let paths = self.playlist_entries(path);
                    if !paths.is_empty() {
                        self.player.play_paths(paths, 0);
                    }
                }
                crate::ui::playlist::PlaylistAction::Delete(path) => {
                    // Into the recycle bin; for good only where there is
                    // none (a portable copy on a stick).
                    let gone = if win::on_fixed_drive(&path) {
                        win::recycle(std::slice::from_ref(&path))
                    } else {
                        std::fs::remove_file(&path).map_err(|e| e.to_string())
                    };
                    if let Err(e) = gone {
                        log::warn!("cannot delete playlist {}: {e}", path.display());
                    }
                    self.shelf.again();
                }
                crate::ui::playlist::PlaylistAction::Hide(path) => {
                    self.settings.hidden_playlists.push(path);
                    self.shelf.again();
                    self.place_changed = Some(Instant::now());
                }
                crate::ui::playlist::PlaylistAction::ShowHidden => {
                    self.settings.hidden_playlists.clear();
                    self.shelf.again();
                    self.place_changed = Some(Instant::now());
                }
                crate::ui::playlist::PlaylistAction::Export => self.export_playlist(ctx),
                crate::ui::playlist::PlaylistAction::Lyrics(how) => self.lyrics.ask_again(how),
                crate::ui::playlist::PlaylistAction::SaveLyrics => self.save_lyrics(ctx),
                crate::ui::playlist::PlaylistAction::EditTags(indices) => {
                    let paths = self.playlist_paths(&indices);
                    self.file_info.open(ctx, paths, true);
                }
                crate::ui::playlist::PlaylistAction::MixLike(i) => {
                    let entry = self.player.queue.entries().get(i);
                    if let Some(t) = entry.and_then(|e| self.library.track_at(&e.path)) {
                        self.start_mix_like(t, true);
                    }
                }
                crate::ui::playlist::PlaylistAction::Rate(indices, n) => {
                    let paths = self.playlist_paths(&indices);
                    self.stats.rate(&paths, n);
                }
                crate::ui::playlist::PlaylistAction::GoTo(i, to_album) => {
                    let track = self
                        .player
                        .queue
                        .entries()
                        .get(i)
                        .and_then(|e| self.library.track_at(&e.path));
                    if let Some(t) = track {
                        let album = self.library.album_of[t as usize];
                        self.go_to(album, Some(t), to_album);
                    }
                }
            }
        }
    }

    /// What a key of the keymap asks for.
    fn run_key(&mut self, cmd: crate::keymap::Cmd, ctx: &egui::Context) {
        use crate::keymap::Cmd;
        match cmd {
            Cmd::PlayPause => self.player.toggle_pause(),
            Cmd::Play => self.player.play(),
            Cmd::Stop => self.player.stop(),
            Cmd::StopAfter => self.player.toggle_stop_after(),
            Cmd::LineIn => self.toggle_line_in(),
            Cmd::Previous => self.player.previous(),
            Cmd::Next => self.player.next(),
            Cmd::Seek(way) => self.player.seek_by(way * self.settings.seek_seconds()),
            Cmd::Repeat => {
                let next = self.player.queue.repeat.next();
                self.player.set_repeat(next);
                self.place_changed = Some(Instant::now());
            }
            Cmd::Shuffle => {
                let on = !self.player.queue.shuffle();
                self.player.set_shuffle(on);
                self.place_changed = Some(Instant::now());
            }
            Cmd::Volume(way) => self.step_volume(i32::from(way)),
            Cmd::Mute => {
                self.player.toggle_mute();
                self.place_changed = Some(Instant::now());
            }
            // Under the player bar's right end, where its button is.
            Cmd::Equalizer => {
                let at = self.player_area.right_bottom() - egui::vec2(16.0, 0.0);
                self.eq_window.toggle(egui::Rect::from_min_max(at, at));
            }
            Cmd::EqualizerOnOff | Cmd::Normalize => {
                if cmd == Cmd::Normalize {
                    self.settings.dsp.normalize = !self.settings.dsp.normalize;
                } else {
                    self.settings.dsp.eq = !self.settings.dsp.eq;
                }
                self.player.set_dsp(&self.settings.dsp);
                self.place_changed = Some(Instant::now());
            }
            Cmd::Mini => {
                self.settings.mini = !self.settings.mini;
                self.place_changed = Some(Instant::now());
            }
            Cmd::OnTop => {
                self.settings.on_top = !self.settings.on_top;
                self.place_changed = Some(Instant::now());
            }
            Cmd::Visualization => {
                self.settings.toggle_visual();
                self.place_changed = Some(Instant::now());
            }
            // From the mini player: the whole window first, back in its
            // layout's place, then the other layout (switched at once, the
            // mini player's square was taken for the layout's place, and
            // the new layout's rectangle for the mini player's).
            Cmd::WindowLayout if self.settings.mini || self.applied_modes.is_some_and(|m| m.1) => {
                self.settings.mini = false;
                self.layout_after_mini = true;
                self.place_changed = Some(Instant::now());
            }
            Cmd::WindowLayout => {
                self.settings.window_layout = match self.settings.window_layout {
                    WindowLayout::Library => WindowLayout::Playlist,
                    WindowLayout::Playlist => WindowLayout::Library,
                };
                self.place_changed = Some(Instant::now());
            }
            // The playlist is the window in the player and playlist layout.
            // The playlist is the window in the player and playlist layout:
            // folded away, the player bar alone; from the mini player, the
            // whole window with the playlist.
            Cmd::Playlist if self.settings.window_layout == WindowLayout::Playlist => {
                let fold = !self.settings.mini && !self.settings.player_only;
                self.settings.mini = false;
                self.fold_playlist(fold);
            }
            Cmd::Playlist => {
                // From the mini player: the whole window with the playlist.
                self.settings.playlist_visible =
                    self.settings.mini || !self.settings.playlist_visible;
                self.settings.mini = false;
                self.place_changed = Some(Instant::now());
            }
            Cmd::Minimize => ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true)),
            // The mini player is not maximized.
            Cmd::Maximize if self.settings.mini || self.settings.shape() == Shape::Player => {}
            Cmd::Maximize => ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(
                !frameless::is_maximized(ctx),
            )),
            Cmd::Close => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            // The playlist's search without the library.
            Cmd::Search if self.settings.window_layout == WindowLayout::Playlist => {
                self.fold_playlist(false);
                self.playlist_view.focus_search = true;
                self.settings.mini = false;
            }
            Cmd::Search => {
                self.library_view.focus_search = true;
                self.settings.mini = false;
            }
            Cmd::Open => self.open_files(ctx),
            Cmd::AddFolder => self.pick_folder(ctx),
            Cmd::UndoPlaylist => self.player.undo_playlist(),
            Cmd::Rescan => self.rescan(),
            Cmd::ShowInFolder => {
                if let Some(path) = self.info_path() {
                    win::show_in_folder(&path);
                }
            }
            Cmd::Info => match self.info_album() {
                Some(paths) => self.file_info.open_all(ctx, paths),
                None => self.info_request = self.info_path(),
            },
            Cmd::Spectrum => {
                if let Some(path) = self.info_path() {
                    let track = match self.library.track_at(&path) {
                        Some(id) => self.library.tracks.get(id as usize),
                        None => self.outside.track(&path),
                    };
                    let (heading, facts) = crate::ui::track_spectrum::about(&path, track);
                    self.file_info.open_spectrum(ctx, &path, heading, facts);
                }
            }
            // The selection of the playlist when it has the keys, else the
            // library pane's that has them (`tracks_to_edit`).
            Cmd::EditTags => {
                let no_library = self.settings.window_layout == WindowLayout::Playlist;
                let paths = if self.playlist_view.focused || no_library {
                    self.playlist_paths(&self.playlist_view.selection())
                } else {
                    let tracks = self.library_view.tracks_to_edit(&self.library);
                    self.paths_of(&tracks)
                };
                self.file_info.open(ctx, paths, true);
            }
            // No library in the player and playlist layout.
            Cmd::GoTo(_) if self.settings.window_layout == WindowLayout::Playlist => {}
            Cmd::GoTo(to_album) => {
                if let Some(t) = self.go_to_track() {
                    let album = self.library.album_of[t as usize];
                    self.go_to(album, Some(t), to_album);
                    self.settings.mini = false;
                }
            }
            Cmd::View(n) => {
                if crate::ui::library::choose_view(&mut self.settings, usize::from(n)) {
                    self.place_changed = Some(Instant::now());
                }
            }
            Cmd::Settings => self.settings_dialog.toggle(),
            // The library's: the player and playlist layout has none.
            Cmd::Statistics => {
                if self.settings.window_layout == WindowLayout::Library {
                    self.statistics.toggle();
                }
            }
            Cmd::About => self.about.toggle(),
        }
    }

    /// The window's title: the track heard, then the program's name.
    fn window_title(&self) -> String {
        let (title, _, _) = self.now_playing();
        if self.player.status == crate::player::Status::Stopped || title.is_empty() {
            return crate::APP_NAME.to_owned();
        }
        let artist = self
            .shown_track()
            .map(|t| t.artist.clone())
            .or_else(|| self.player.live_playing().map(|p| p.artist))
            .filter(|a| !a.is_empty());
        match artist {
            Some(a) => format!("{a} – {title} — {}", crate::APP_NAME),
            None => format!("{title} — {}", crate::APP_NAME),
        }
    }

    /// Files a later start handed over: they replace the playlist and play,
    /// except those coming within 300 ms of the last ones (the rest of an
    /// Explorer selection), which are added.
    fn take_handed_over(&mut self) {
        let received = crate::win::instance::take();
        let Some(&(_, first_at)) = received.first() else {
            return;
        };
        let batch = self.last_received.is_some_and(|last| {
            first_at.saturating_duration_since(last) < Duration::from_millis(300)
        });
        self.last_received = received.last().map(|&(_, at)| at);
        let files = expand_playlists(received.into_iter().map(|(p, _)| p).collect());
        if files.is_empty() {
            return;
        }
        if batch {
            self.player.enqueue(files);
        } else {
            self.player.play_paths(files, 0);
        }
    }

    /// Show a file dialog (`win/dialog.rs`); its answer comes to
    /// [`Self::answer`].
    fn ask(
        &mut self,
        ctx: &egui::Context,
        ask: Ask,
        make: impl FnOnce() -> rfd::FileDialog + Send + 'static,
        run: fn(rfd::FileDialog) -> Vec<PathBuf>,
    ) {
        self.dialogs.start(ctx, self.hwnd, ask, make, run);
    }

    /// What a file dialog's paths were chosen for.
    fn answer(&mut self, answer: dialog::Answer) {
        let Some(path) = answer.paths.first().cloned() else {
            return;
        };
        match answer.ask {
            Ask::Open => {
                let files = expand_playlists(answer.paths);
                self.player.play_paths(files, 0);
            }
            Ask::AddFolder => self.add_folder(path),
            Ask::SavePlaylist => {
                if let Err(e) = std::fs::write(&path, self.playlist_m3u8()) {
                    log::warn!("cannot write {}: {e}", path.display());
                }
            }
            Ask::ViewFolder(rule) => self.view_editor.set_folder(rule, &path),
            Ask::Cover => self.file_info.cover_from(path),
            Ask::Lyrics => self.file_info.lyrics_from(path),
            Ask::Spectrum => self.file_info.spectrum_to(path),
            Ask::PrepareFolder => {
                // The folder around the album's, not the album's own: the
                // next album lies beside it, and the preparation may
                // rename this one.
                let from = path.parent().unwrap_or(&path).to_path_buf();
                if self.settings.prepare_from.as_ref() != Some(&from) {
                    self.settings.prepare_from = Some(from);
                    self.place_changed = Some(Instant::now());
                }
                if let Some(ctx) = self.wake.get().cloned() {
                    self.prepare_folder(&path, &ctx);
                }
            }
        }
    }

    /// Asks for the folder of an album to prepare, from where the last one
    /// was chosen.
    fn ask_prepare_folder(&mut self, ctx: &egui::Context) {
        let from = self.settings.prepare_from.clone();
        let make = move || {
            let dialog = rfd::FileDialog::new().set_title(tr!("The album's folder", "Папка альбома"));
            // Looked for here, on the dialog's thread: a network folder may
            // answer slowly.
            match from.as_deref().and_then(dialog::nearest_folder) {
                Some(folder) => dialog.set_directory(folder),
                None => dialog,
            }
        };
        self.ask(ctx, Ask::PrepareFolder, make, dialog::pick_folder);
    }

    /// Opens the preparation of the album in `folder` (its audio files),
    /// unless it holds an album ripped as one file with a CUE sheet: as the
    /// album's menu, its tracks are no files to tag and rename, and the
    /// preparation would rename the image away from its sheet's `FILE` or
    /// take the `.cue` away as an extra file.
    fn prepare_folder(&mut self, folder: &std::path::Path, ctx: &egui::Context) {
        if holds_image(folder) {
            log::info!("{}: holds a CUE image, not prepared", folder.display());
            win::error_box(
                crate::APP_NAME,
                tr!(
                    "The folder holds an album ripped as one file with a CUE sheet: such an album is not prepared (its file would be renamed or its sheet removed).",
                    "В папке альбом, записанный одним файлом с листом CUE: такой альбом не подготавливается (его файл был бы переименован или лист удалён)."
                ),
            );
            return;
        }
        let files = audio_in_folder(folder);
        if files.is_empty() {
            win::error_box(
                crate::APP_NAME,
                tr!("There are no audio files in the folder.", "В папке нет аудиофайлов."),
            );
            return;
        }
        let title = folder
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let mut known = crate::library::prepare::known(&self.library, &files);
        known.replacements = self.settings.genre_replacements.clone();
        let side = self.prepare_side();
        self.prepare.open(ctx, files, title, known, side);
    }

    /// Opens the preparation of the library's album (all its tracks,
    /// whatever the search leaves).
    fn prepare_album(&mut self, album: crate::library::AlbumId, ctx: &egui::Context) {
        let Some(a) = self.library.albums.get(album as usize) else {
            return;
        };
        let paths = self.paths_of(&a.tracks);
        let title = format!("{} — {}", a.artist, a.title);
        let mut known = crate::library::prepare::known(&self.library, &paths);
        known.replacements = self.settings.genre_replacements.clone();
        let side = self.prepare_side();
        self.prepare.open(ctx, paths, title, known, side);
    }

    /// Opens the search for the cover of the library's album (all its
    /// tracks, whatever the search leaves).
    fn find_cover(&mut self, album: crate::library::AlbumId, ctx: &egui::Context) {
        let Some(a) = self.library.albums.get(album as usize) else {
            return;
        };
        let target = crate::ui::cover_search::Target {
            paths: self.paths_of(&a.tracks),
            query: crate::library::cover_search::Query {
                artist: a.artist.clone(),
                album: a.title.clone(),
            },
            goes: crate::ui::cover_search::Goes::Files,
        };
        self.cover_search.open(ctx, target, self.settings.cover_priority);
    }

    /// The largest side of the cover the preset in use puts into the tags.
    fn prepare_side(&self) -> Option<u32> {
        crate::ui::prepare::profile_in_use(&self.settings).cover_side.pixels()
    }

    /// The preparation window's frame: Apply started (the player stopped
    /// first when it plays a file to be renamed), and what was done taken
    /// in: the plays, ratings, loudness and playlist moved to the new
    /// paths, the folders read again.
    fn show_prepare(&mut self, ctx: &egui::Context) {
        if let Some((profile, plan)) = self.prepare.take_start() {
            let renamed: std::collections::HashSet<String> = plan
                .files
                .iter()
                .filter(|f| f.rename.is_some() || plan.new_folder.is_some())
                .map(|f| f.path.to_string_lossy().to_lowercase())
                .collect();
            if self
                .player
                .playing_path()
                .is_some_and(|p| renamed.contains(&p.to_string_lossy().to_lowercase()))
            {
                self.player.stop();
            }
            let how = crate::library::edit::WriteTags {
                id3v2: self.settings.id3v2_version,
                id3v1: self.settings.id3v1,
                ape: self.settings.ape,
            };
            self.prepare
                .start(ctx, profile, how, self.player.releaser());
        }
        let shown = self.prepare.show(ctx, &mut self.settings);
        if shown.changed {
            self.settings.save_in_background();
        }
        if shown.another {
            self.ask_prepare_folder(ctx);
        }
        if !shown.play.is_empty() {
            self.player.play_paths(shown.play, 0);
        }
        if shown.shelve {
            // As before the files' own renaming.
            let low = |p: &std::path::Path| p.to_string_lossy().to_lowercase();
            let files: Vec<String> = self.prepare.files().iter().map(|p| low(p)).collect();
            if self.player.playing_path().is_some_and(|p| files.contains(&low(p))) {
                self.player.stop();
            }
            self.prepare.shelve(ctx, self.player.releaser());
        }
        if let Some(outcome) = shown.done {
            self.files_moved(ctx, &outcome.moved, outcome.folder.as_ref().map(|(old, _)| old.as_path()));
            self.offer_shelf();
        }
        if !shown.shelved.is_empty() {
            let old = shown.shelved[0].0.parent().map(std::path::Path::to_path_buf);
            self.files_moved(ctx, &shown.shelved, old.as_deref());
        }
    }

    /// Files prepared or moved: the plays, ratings, loudness, playlist and
    /// stars go to their new paths, `old` the folder they were in; the
    /// folders and the files outside the library are read again.
    fn files_moved(&mut self, ctx: &egui::Context, moved: &[(PathBuf, PathBuf)], old: Option<&std::path::Path>) {
        if !moved.is_empty() {
            self.stats.moved(moved, false);
            self.player.moved(moved, false);
            self.favorites.moved(moved);
        }
        if let Some(old) = old {
            self.library_view.covers.look_again_in(&self.library, old);
        }
        self.rescan();
        self.outside.read_again(ctx);
        self.playlist_view.loose.forget();
        self.lyrics.again();
    }

    /// The artist's folder for the album just prepared, offered in the
    /// preparation's window.
    fn offer_shelf(&mut self) {
        self.prepare.shelf = self.prepare.album_now().and_then(|(artist, name, album)| {
            crate::library::shelve::shelf(&self.library, &self.settings.library_folders, &artist, &name, &album)
        });
    }

    /// The genres' window: the files it wrote are read again.
    fn show_genre_order(&mut self, ctx: &egui::Context) {
        let how = crate::library::edit::WriteTags {
            id3v2: self.settings.id3v2_version,
            id3v1: self.settings.id3v1,
            ape: self.settings.ape,
        };
        let player = &self.player;
        let shown = self
            .genre_order
            .show(ctx, &self.library, &mut self.settings, how, || player.releaser());
        if shown.changed {
            self.settings.save_in_background();
        }
        if shown.written {
            self.rescan();
            self.outside.read_again(ctx);
            self.playlist_view.loose.forget();
        }
    }

    /// The search for a cover: asked for by the file info or the album's
    /// preparation, shown, and what
    /// it saved or took.
    fn show_cover_search(&mut self, ctx: &egui::Context) {
        if let Some(target) = self.file_info.find_cover.take().or_else(|| self.prepare.find_cover.take()) {
            self.cover_search.open(ctx, target, self.settings.cover_priority);
        }
        let how = crate::library::edit::WriteTags {
            id3v2: self.settings.id3v2_version,
            id3v1: self.settings.id3v1,
            ape: self.settings.ape,
        };
        let owner = self.file_info.owner().or(self.hwnd);
        let player = &self.player;
        let done = self
            .cover_search
            .show(ctx, owner, &mut self.settings, how, || player.releaser());
        if done.changed {
            self.place_changed = Some(Instant::now());
        }
        if let Some((to, bytes)) = self.cover_search.taken.take() {
            match to {
                crate::ui::cover_search::Goes::Prepare => self.prepare.cover_found(bytes),
                _ => self.file_info.cover_found(bytes),
            }
            ctx.request_repaint();
        }
        if let Some(folder) = &done.folder {
            self.library_view.covers.look_again_in(&self.library, folder);
        }
        if done.written {
            self.rescan();
            self.playlist_view.loose.forget();
        }
        if done.written || done.folder.is_some() {
            self.outside.read_again(ctx);
        }
        self.file_info.covered = self.cover_search.open;
        self.prepare.covered = self.cover_search.open;
    }

    /// Open files to play (Ctrl+O): they replace the playlist.
    fn open_files(&mut self, ctx: &egui::Context) {
        let make = || {
            let mut extensions: Vec<&str> = crate::filetypes::AUDIO_EXTENSIONS.to_vec();
            extensions.extend(["m3u8", "m3u", "cue"]);
            rfd::FileDialog::new()
                .set_title(tr!("Open files", "Открыть файлы"))
                .add_filter(tr!("Audio and playlists", "Аудио и плейлисты"), &extensions)
        };
        self.ask(ctx, Ask::Open, make, dialog::pick_files);
    }

    /// Ask for a folder to add (Ctrl+Shift+O).
    fn pick_folder(&mut self, ctx: &egui::Context) {
        let make = || {
            rfd::FileDialog::new().set_title(tr!("Add a music folder", "Добавить папку с музыкой"))
        };
        self.ask(ctx, Ask::AddFolder, make, dialog::pick_folder);
    }

    /// Files and folders dropped on the window go to the playlist: a
    /// folder as the audio files in it and its subfolders (the library
    /// takes folders only from its own menu, `Ctrl+Shift+O`). Walked on a
    /// thread of their own (a large folder on a cold disk or the network
    /// takes seconds), `follow_dropped` takes them in.
    fn take_dropped(&mut self, ctx: &egui::Context) {
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                // A picture dropped while the file info is open is its cover.
                .filter(|p| !(self.file_info.open && crate::library::covers::is_picture(p)))
                .collect()
        });
        if dropped.is_empty() {
            return;
        }
        let (send, receive) = std::sync::mpsc::channel();
        let ctx = ctx.clone();
        let started = std::thread::Builder::new()
            .name("dropped".into())
            .spawn(move || {
                let _ = send.send(files_of_dropped(dropped));
                ctx.request_repaint();
            });
        match started {
            Ok(_) => self.dropped.push_back(receive),
            Err(e) => log::warn!("cannot walk the files dropped: {e}"),
        }
    }

    /// The files of the drops walked, to the playlist's end in the order
    /// they were dropped (played if stopped).
    fn follow_dropped(&mut self) {
        use std::sync::mpsc::TryRecvError;
        while let Some(walk) = self.dropped.front() {
            match walk.try_recv() {
                Ok(files) => {
                    self.dropped.pop_front();
                    if !files.is_empty() {
                        self.player.enqueue(files);
                    }
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.dropped.pop_front();
                }
            }
        }
    }

    /// Show the window once it is maximized (see `win::place`), or whole
    /// again after the mini player (`apply_modes`).
    fn uncloak(&mut self, ctx: &egui::Context) {
        let Some((until, frame, maximized)) = self.cloak else {
            return;
        };
        // A few frames painted (Windows showed the window white until its
        // first one was), grown and maximized when it is to be.
        let ready = ctx.cumulative_frame_nr() >= frame + PAINTED_TO_SHOW
            && self.growing.is_none()
            && (!maximized || frameless::is_maximized(ctx));
        if ready || Instant::now() >= until {
            if let Some(hwnd) = self.hwnd {
                win::cloak(hwnd, false);
            }
            self.cloak = None;
        } else {
            ctx.request_repaint();
        }
    }

    /// Keep the window's place in the settings, saved once it has rested.
    fn remember_place(&mut self) {
        let Some(hwnd) = self.hwnd else { return };
        // Not while it is being shown maximized: the placement is not final.
        let mini = self.applied_modes.map(|m| m.1);
        if mini == Some(true)
            && self.settings.mini
            && !win::is_minimized(hwnd)
            && let Some(rect) = win::window_rect(hwnd)
            && self.settings.mini_rect != Some(rect)
        {
            self.settings.mini_rect = Some(rect);
            self.place_changed = Some(Instant::now());
        }
        if self.cloak.is_none()
            && !self.settings.mini
            && mini == Some(false)
            && self.applied_layout == self.settings.shape()
            && let Some((normal, maximized)) = win::placement(hwnd)
        {
            let place = WindowPlace { normal, maximized };
            if self.settings.place() != Some(place) {
                *self.settings.place_mut() = Some(place);
                self.place_changed = Some(Instant::now());
            }
        }
        if self
            .place_changed
            .is_some_and(|at| at.elapsed() >= PLACE_SAVE_DELAY)
        {
            self.place_changed = None;
            self.sync_settings();
            self.settings.save_in_background();
        }
    }

    /// "Go to album" or "Go to artist" in the library; the keys go back to
    /// its panes.
    fn go_to(
        &mut self,
        album: crate::library::AlbumId,
        track: Option<crate::library::TrackId>,
        to_album: bool,
    ) {
        if self.library_view.go_to(
            &self.library,
            &self.stats,
            &mut self.settings,
            album,
            track,
            to_album,
        ) {
            self.place_changed = Some(Instant::now());
        }
        self.playlist_view.focused = false;
    }

    /// The clock of the track heard run; its play counted once it has been
    /// heard long enough (`stats::count_after`).
    fn count_play(&mut self) {
        let playing = self.player.status == crate::player::Status::Playing;
        if self.listening.tick(playing, self.player.duration_ms())
            && let Some(path) = self.player.playing_path().cloned()
        {
            let path = self.library.path_as_known(path);
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs());
            let track = match self.library.track_at(&path) {
                Some(id) => self.library.tracks.get(id as usize),
                None => self.outside.track(&path),
            };
            let mut play = crate::library::history::Play {
                at: now,
                zone: crate::win::local_zone(now),
                ms: u32::try_from(self.player.duration_ms()).unwrap_or(u32::MAX),
                path,
                ..Default::default()
            };
            if let Some(t) = track {
                play.title.clone_from(&t.title);
                play.artist.clone_from(&t.artist);
                play.album_artist = t.filed_artist().to_owned();
                play.album.clone_from(&t.album);
            }
            self.stats.heard(play);
        }
    }

    /// The paths of the playlist's entries at `indices`.
    fn playlist_paths(&self, indices: &[usize]) -> Vec<PathBuf> {
        let entries = self.player.queue.entries();
        indices
            .iter()
            .filter_map(|&i| entries.get(i).map(|e| e.path.clone()))
            .collect()
    }

    /// The name of the library view in use, if one narrows the library.
    pub(crate) fn view_name(&self) -> Option<&str> {
        self.settings.current_view().map(|v| v.name.as_str())
    }

    /// Copy what lives elsewhere (the update check, the player) into the
    /// settings.
    fn sync_settings(&mut self) {
        self.settings.check_updates = self.updates.enabled;
        self.settings.last_update_check = self.updates.last_check;
        self.settings.volume = self.player.volume;
        self.settings.mute = self.player.mute;
        self.settings.repeat = self.player.queue.repeat;
        self.settings.shuffle = self.player.queue.shuffle();
        self.settings.playlist_current = self.player.queue.current();
        self.settings.playlist_position = self.player.position_to_keep();
        self.settings.playlist_mix = self.player.queue.mix().cloned();
    }

    /// `n` tracks more for a mix of `source` that follows `list`.
    fn picked(&self, source: &Source, list: Vec<PathBuf>, n: usize) -> Vec<PathBuf> {
        let start = Instant::now();
        let genres = Genres::of(&self.library, &self.settings.genre_families);
        let from = mix::From {
            library: &self.library,
            genres: &genres,
            stats: &self.stats,
            starred: self.favorites.keys().collect(),
            list,
            now: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs()),
        };
        let tracks = mix::pick(source, &from, n, &mut mix::Random::now());
        log::debug!("mix of {source:?}: {} in {:?}", tracks.len(), start.elapsed());
        self.paths_of(&tracks)
    }

    /// The playlist becomes a mix of `source` and plays, from the track
    /// `first` if one is given; that one heard already, it plays on and
    /// the mix comes after it.
    fn start_mix(&mut self, source: Source, first: Option<crate::library::TrackId>) {
        const FIRST: usize = 20;
        let first = first.and_then(|t| self.library.tracks.get(t as usize)).map(|t| t.path.clone());
        let current = self.player.queue.current();
        let plays_on = first.is_some()
            && self.player.live.is_none()
            && self.player.status != crate::player::Status::Stopped
            && self.player.queue.current_entry().map(|e| &e.path) == first.as_ref()
            && self.player.playing_path() == first.as_ref();
        if plays_on {
            let others: Vec<usize> = (0..self.player.queue.len()).filter(|&i| Some(i) != current).collect();
            self.player.queue.remove(&others);
        } else {
            let list: Vec<PathBuf> = first.into_iter().collect();
            let mut paths = list.clone();
            paths.extend(self.picked(&source, list, FIRST));
            if paths.is_empty() {
                return;
            }
            self.player.play_paths(paths, 0);
        }
        self.player.queue.set_mix(source);
        self.follow_mix();
        self.place_changed = Some(Instant::now());
    }

    /// A mix of the genre of `track`; `from_it`: it plays first.
    fn start_mix_like(&mut self, track: crate::library::TrackId, from_it: bool) {
        let genres = Genres::of(&self.library, &self.settings.genre_families);
        if let Some(source) = mix::like(&self.library, &genres, track) {
            self.start_mix(source, from_it.then_some(track));
        }
    }

    /// A mix with few tracks to come gets more.
    fn follow_mix(&mut self) {
        /// The tracks to come it is kept at, at least, and what is added.
        const AHEAD: usize = 10;
        const MORE: usize = 10;
        let queue = &self.player.queue;
        let Some(source) = queue.mix() else { return };
        let of = (self.library.generation, queue.revision);
        if !self.loaded || queue.left() >= AHEAD || self.mix_dry == Some(of) {
            return;
        }
        let source = source.clone();
        let list = queue.entries().iter().map(|e| e.path.clone()).collect();
        let more = self.picked(&source, list, MORE);
        if more.is_empty() {
            self.mix_dry = Some(of);
            return;
        }
        self.player.queue.grow_mix(more);
        self.player.refresh_preload();
    }

    /// Write the playlist when it or its current entry changed.
    /// The playlist as M3U8 text, each entry with its length and
    /// "Artist - Title" from the library.
    fn playlist_m3u8(&self) -> String {
        self.player.queue.m3u8(&|path| {
            let id = self.library.track_at(path)?;
            let t = &self.library.tracks[id as usize];
            let title = if t.artist.is_empty() {
                t.title.clone()
            } else {
                format!("{} - {}", t.artist, t.title)
            };
            Some((u64::from(t.duration_ms) / 1000, title))
        })
    }

    /// The playlist saved to a file chosen in Windows' dialog.
    fn export_playlist(&mut self, ctx: &egui::Context) {
        let make = || {
            rfd::FileDialog::new()
                .set_title(tr!("Save the playlist", "Сохранить плейлист"))
                .add_filter("M3U8", &["m3u8"])
                .set_file_name(tr!("Playlist.m3u8", "Плейлист.m3u8"))
        };
        self.ask(ctx, Ask::SavePlaylist, make, dialog::save_file);
    }

    fn remember_playlist(&mut self, now: bool) {
        static FILE: crate::kept::Kept = crate::kept::Kept::new();
        let state = (self.player.queue.revision, self.player.queue.current());
        let write_list = state.0 != self.saved_playlist.0 || (now && FILE.pending());
        if !write_list && state == self.saved_playlist {
            return;
        }
        self.saved_playlist = state;
        if write_list {
            let text = self.playlist_m3u8();
            if let Some(path) = playlist_file() {
                let number = FILE.ask();
                let write = move || {
                    if let Err(e) = FILE.write(number, &path, text.as_bytes()) {
                        log::warn!("cannot write the playlist: {e}");
                    }
                };
                if now {
                    write();
                } else {
                    std::thread::spawn(write);
                }
            }
        }
        // The current entry is a setting.
        self.place_changed.get_or_insert_with(Instant::now);
    }

    /// The update's installer, downloaded and checked: started, and the
    /// program ends for it as `close_now` ends it (also from the tray); the
    /// installer starts it again (`/relaunch=1`, tools/setup.iss).
    fn install_update(&mut self) {
        match self.updates.launch_installer() {
            Ok(()) => self.close_now(),
            Err(e) => {
                log::warn!("{e}");
                win::error_box(
                    crate::APP_NAME,
                    &tr!(format!("The update could not be installed.\n\n{e}"), format!("Не удалось установить обновление.\n\n{e}")),
                );
            }
        }
    }

    /// Closed while minimized or hidden: eframe acts on a close only in a
    /// frame it paints, so what `on_exit` does is done here and the
    /// process ends.
    fn close_now(&mut self) {
        log::info!("closed while minimized: saved, and the process ends");
        crate::win::instance::closing();
        crate::win::drop_target::revoke();
        self.finish_preparing();
        self.save_now();
        self.player.close();
        self.tray = None;
        std::process::exit(0);
    }

    /// The program ends during an album's preparation: it is let end,
    /// and the plays, ratings, loudness and playlist entries follow the
    /// files renamed, written at once (the playlist by `save_now`).
    fn finish_preparing(&mut self) {
        self.genre_order.finish();
        self.cover_search.finish();
        if let Some(outcome) = self.prepare.finish()
            && !outcome.moved.is_empty()
        {
            self.stats.moved(&outcome.moved, true);
            self.player.moved(&outcome.moved, true);
        }
    }

    fn save_now(&mut self) {
        self.remember_playlist(true);
        self.stats.finish_save();
        self.favorites.finish_save();
        self.player.finish_loudness_save();
        self.remember_place();
        self.sync_settings();
        self.settings.keep_for_the_end();
        self.settings.save();
    }

    /// What the window's messages asked for: media keys, the end of the
    /// session, sleep.
    fn take_hooked(&mut self, ctx: &egui::Context) {
        for hooked in win::take_hooked() {
            match hooked {
                win::Hooked::EndSession | win::Hooked::Suspend => self.save_now(),
                // The Restart Manager (an installer): minimized, the window
                // gets no frame that would act on a close.
                win::Hooked::Close if self.hwnd.is_some_and(win::is_minimized) => {
                    self.close_now();
                }
                win::Hooked::Close => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
                win::Hooked::TaskbarButton => {
                    if let Some(taskbar) = &mut self.taskbar {
                        taskbar.button_created();
                    }
                    // Taken away again if the window is in the tray.
                    self.off_taskbar = false;
                }
                win::Hooked::CloseNow => self.close_now(),
                win::Hooked::TrayCreated => {
                    if let Some(tray) = &mut self.tray {
                        tray.add();
                    }
                }
                win::Hooked::Tray(cmd) => {
                    use crate::win::tray::TrayCmd;
                    match cmd {
                        TrayCmd::Show => {
                            if let Some(hwnd) = self.hwnd {
                                win::bring_back(hwnd);
                            }
                        }
                        TrayCmd::PlayPause => self.player.toggle_pause(),
                        TrayCmd::Stop => self.player.stop(),
                        TrayCmd::Previous => self.player.previous(),
                        TrayCmd::Next => self.player.next(),
                        TrayCmd::Exit => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
                    }
                }
                win::Hooked::Thumb(id) => match id {
                    crate::win::taskbar::PREVIOUS => self.player.previous(),
                    crate::win::taskbar::PLAY_PAUSE => self.player.toggle_pause(),
                    crate::win::taskbar::NEXT => self.player.next(),
                    _ => {}
                },
                win::Hooked::Media(key, via) => {
                    let now = Instant::now();
                    if same_press(self.last_media, key, via, now) {
                        log::debug!("media key {key:?} by {via:?}: the same press");
                        continue;
                    }
                    log::debug!("media key {key:?} by {via:?}");
                    self.last_media = Some((key, via, now));
                    match key {
                        win::MediaKey::PlayPause => self.player.toggle_pause(),
                        win::MediaKey::Play => self.player.play(),
                        win::MediaKey::Pause => {
                            if self.player.status == crate::player::Status::Playing {
                                self.player.toggle_pause();
                            }
                        }
                        win::MediaKey::Stop => self.player.stop(),
                        win::MediaKey::Next => self.player.next(),
                        win::MediaKey::Previous => self.player.previous(),
                    }
                }
                win::Hooked::Volume(key, via) => {
                    let now = Instant::now();
                    if same_volume_press(self.last_volume, key, via, now) {
                        log::debug!("volume key {key:?} by {via:?}: the same press");
                        self.last_volume = None;
                        continue;
                    }
                    log::debug!("volume key {key:?} by {via:?}");
                    self.last_volume = Some((key, via, now));
                    match key {
                        win::VolumeKey::Up => {
                            self.change_volume(self.settings.volume_keys_percent());
                        }
                        win::VolumeKey::Down => {
                            self.change_volume(-self.settings.volume_keys_percent());
                        }
                        win::VolumeKey::Mute => {
                            self.player.toggle_mute();
                            self.place_changed = Some(Instant::now());
                        }
                    }
                }
            }
        }
    }

    /// A track started: its notice by the notification area, when the
    /// settings want one now (the window minimized, or not active) and
    /// Windows lets it show (no full-screen program).
    fn notify_track(&mut self) {
        if !self.notice_wanted() {
            return;
        }
        let Some(path) = self.player.playing_path().cloned() else {
            return;
        };
        let queue = &self.player.queue;
        let notice = crate::win::notice::Notice {
            track: self.shown_track().cloned(),
            told: None,
            place: queue.current().map(|i| (i + 1, queue.len())),
            length_ms: self.player.duration_ms(),
            priority: self.settings.cover_priority,
            seconds: self.settings.notice_seconds(),
            path,
        };
        self.notifier.show(notice);
    }

    /// Whether a track's notice shows now: the settings want one (the
    /// window minimized, or not active) and Windows lets it show (no
    /// full-screen program).
    fn notice_wanted(&self) -> bool {
        use crate::settings::TrackNotice;
        let Some(hwnd) = self.hwnd else { return false };
        let minimized = win::is_minimized(hwnd);
        let wanted = match self.settings.track_notice {
            TrackNotice::Off => false,
            TrackNotice::Minimized => minimized,
            // The mini player in sight shows the track itself.
            TrackNotice::Inactive => {
                minimized || !self.settings.mini && !win::is_foreground(hwnd)
            }
        };
        wanted && crate::win::notice::may_show()
    }

    /// The external input's program went on to another track: its notice,
    /// as a track of the playlist has one, once its cover is there or
    /// after `LIVE_COVER_WAIT` (a program tells the title first and its
    /// cover a moment later). The track playing when the external input
    /// starts has none: it was just chosen.
    fn notify_live_track(&mut self, ctx: &egui::Context) {
        let playing = self.player.live.as_ref().and(self.player.live_playing());
        let Some(p) = playing else {
            if self.player.live.is_none() {
                self.live_noticed = None;
            }
            self.live_pending = None;
            return;
        };
        let key = (p.title.clone(), p.artist.clone(), p.album.clone());
        let Some(noticed) = &self.live_noticed else {
            // The first one heard.
            self.live_noticed = Some(key);
            return;
        };
        if *noticed == key {
            self.live_pending = None;
            return;
        }
        let since = match &self.live_pending {
            Some((k, at)) if *k == key => *at,
            _ => {
                let now = Instant::now();
                self.live_pending = Some((key.clone(), now));
                now
            }
        };
        let waited = since.elapsed();
        if p.cover.is_none() && waited < LIVE_COVER_WAIT {
            ctx.request_repaint_after(LIVE_COVER_WAIT - waited);
            return;
        }
        self.live_noticed = Some(key);
        self.live_pending = None;
        if !self.notice_wanted() {
            return;
        }
        self.notifier.show(crate::win::notice::Notice {
            path: PathBuf::new(),
            track: None,
            told: Some(crate::win::notice::Told {
                title: p.title,
                artist: p.artist,
                album: p.album,
                cover: p.cover,
            }),
            place: None,
            length_ms: p.timeline.map_or(0, |t| t.length_ms),
            priority: self.settings.cover_priority,
            seconds: self.settings.notice_seconds(),
        });
    }

    /// Whether Previous does something: a track before the current one,
    /// or the current one past its first seconds (back to its start).
    fn has_previous(&self) -> bool {
        let p = &self.player;
        if p.live.is_some() {
            return p.live_controls().is_some_and(|c| c.previous);
        }
        p.queue.before(p.queue.current()).is_some()
            || (p.status != crate::player::Status::Stopped && p.position_ms() > 3000)
    }

    fn has_next(&self) -> bool {
        if self.player.live.is_some() {
            return self.player.live_controls().is_some_and(|c| c.next);
        }
        self.player
            .queue
            .after(self.player.queue.current())
            .is_some()
    }

    /// The external input played (`Cmd::LineIn`), or stopped when it
    /// plays; none chosen yet, the settings open where it is chosen.
    fn toggle_line_in(&mut self) {
        if self.player.live.is_some() {
            self.player.stop();
        } else if self.settings.line_in_device.is_empty() {
            self.settings_dialog
                .open_at(crate::ui::settings::Page::Sound);
        } else {
            let name = self.settings.line_in_device_name.clone();
            self.player.play_live(&self.settings.line_in_device, &name);
        }
    }

    /// The position as the taskbar button's progress (yellow when paused)
    /// and the thumbnail buttons' state.
    fn show_on_taskbar(&mut self) {
        use crate::player::Status;
        let status = self.player.status;
        let duration = self.player.duration_ms();
        let progress = (status != Status::Stopped && duration > 0)
            .then(|| (self.player.position_ms().min(duration) * 1000 / duration).min(1000));
        let shown = crate::win::taskbar::Shown {
            progress,
            paused: status != Status::Playing,
            has_previous: self.has_previous(),
            has_next: self.has_next(),
        };
        if let Some(taskbar) = &mut self.taskbar {
            taskbar.show(shown);
        }
    }

    /// Take the media keys as the setting says: Windows' media controls
    /// made or let go, the window's own keys on or off.
    /// The layout chosen applied to the window: the place of the one before
    /// kept, the new one's put back (else its size at first, centred where
    /// the window was) with its least size; until the window has its size
    /// only the ground is painted (`growing`). The mini player waits.
    ///
    /// The playlist folded away or back (`Shape::Player` to or from
    /// `Shape::Playlist`) keeps the window's left, top and width: only its
    /// height changes, to the bar's or to the playlist's of before.
    fn apply_layout(&mut self, ctx: &egui::Context) {
        let wanted = self.settings.shape();
        if self.applied_layout == wanted
            || self.settings.mini
            || self.applied_modes.is_some_and(|m| m.1)
        {
            return;
        }
        let Some(hwnd) = self.hwnd else { return };
        let before = win::placement(hwnd);
        if let Some((normal, maximized)) = before {
            *self.settings.place_of_mut(self.applied_layout) = Some(WindowPlace { normal, maximized });
        }
        let folding = matches!(
            (self.applied_layout, wanted),
            (Shape::Playlist, Shape::Player) | (Shape::Player, Shape::Playlist)
        );
        self.applied_layout = wanted;
        // Each window layout has its own visualization's colours.
        palette::set(self.settings.look());
        let least = self.settings.min_size();
        win::set_least(least);
        win::set_most_height(self.settings.most_height());
        ctx.send_viewport_cmd(egui::ViewportCommand::MinInnerSize(least.into()));
        ctx.send_viewport_cmd(egui::ViewportCommand::EnableButtons {
            close: true,
            minimized: true,
            maximize: wanted != Shape::Player,
        });
        self.growing = Some(Instant::now());
        self.place_changed = Some(Instant::now());
        if folding {
            if wanted == Shape::Player {
                // Folded: the bar where it was, restored if maximized.
                if let Some(([left, top, right, _], _)) = before
                    && let Some(h) = win::most_height_pixels(hwnd)
                {
                    win::show_placed(hwnd, [left, top, right, top + h], false);
                }
            } else if let Some(r) = win::window_rect(hwnd) {
                // Back: the playlist's height of before, on the screen.
                let h = self
                    .settings
                    .playlist_window
                    .map(|w| w.normal[3] - w.normal[1])
                    .unwrap_or((PLAYLIST_SIZE[1] * ctx.pixels_per_point()) as i32);
                let mut rect = [r[0], r[1], r[2], r[1] + h];
                if let Some(work) = win::work_area_at(rect) {
                    let dy = (work[3] - rect[3]).min(0).max(work[1] - rect[1]);
                    rect = [rect[0], rect[1] + dy, rect[2], rect[3] + dy];
                }
                win::set_rect(hwnd, rect);
            }
            return;
        }
        match self.settings.place() {
            Some(w) => win::show_placed(hwnd, w.normal, w.maximized),
            None => {
                let size = egui::Vec2::from(self.settings.default_size()) * ctx.pixels_per_point();
                if let Some(r) = win::window_rect(hwnd) {
                    let (w, h) = (size.x as i32, size.y as i32);
                    let (x, y) = ((r[0] + r[2] - w) / 2, (r[1] + r[3] - h) / 2);
                    let mut rect = [x, y, x + w, y + h];
                    // On the screen as far as it fits.
                    if let Some(work) = win::work_area_at(rect) {
                        let dx = (work[2] - rect[2]).min(0) + (work[0] - rect[0]).max(0);
                        let dy = (work[3] - rect[3]).min(0) + (work[1] - rect[1]).max(0);
                        rect = [rect[0] + dx, rect[1] + dy, rect[2] + dx, rect[3] + dy];
                    }
                    win::set_rect(hwnd, rect);
                }
            }
        }
    }

    /// In the player and playlist layout, the playlist folded away (the
    /// window the player bar alone) or back; `apply_layout` changes the
    /// window.
    fn fold_playlist(&mut self, fold: bool) {
        if self.settings.player_only != fold {
            self.settings.player_only = fold;
            self.place_changed = Some(Instant::now());
        }
    }

    /// "Over the others" and the mini player applied to the window when
    /// they changed. The mini player is a square at its place of the last
    /// time (else in the work area's bottom right corner), always over the
    /// others, its least size and shape kept by `win::set_mini`, not to be
    /// maximized; back, the whole window at its place, maximized if it
    /// was.
    fn apply_modes(&mut self, ctx: &egui::Context) {
        use crate::ui::mini;
        use egui::{ViewportCommand, WindowLevel};
        let Some(hwnd) = self.hwnd else { return };
        let wanted = (
            self.settings.on_top || self.settings.mini,
            self.settings.mini,
        );
        let applied = self.applied_modes;
        if applied == Some(wanted) {
            // Windows widens a narrow mini player when its frame changes
            // (`win::square_up`).
            if wanted.1 && !win::is_minimized(hwnd) {
                win::square_up(hwnd);
            }
            // The record: clicks round it go through.
            win::set_round(hwnd, wanted.1 && self.settings.mini_style.is_record());
            return;
        }
        if applied.map(|a| a.0) != Some(wanted.0) {
            ctx.send_viewport_cmd(ViewportCommand::WindowLevel(if wanted.0 {
                WindowLevel::AlwaysOnTop
            } else {
                WindowLevel::Normal
            }));
        }
        let was_mini = applied.is_some_and(|a| a.1);
        if wanted.1 && !was_mini {
            // The whole window's place as it is now, for the way back.
            if applied.is_some()
                && let Some((normal, maximized)) = win::placement(hwnd)
            {
                *self.settings.place_mut() = Some(WindowPlace { normal, maximized });
            }
            let ppp = ctx.pixels_per_point();
            let least = (mini::LEAST * ppp).round() as i32;
            win::set_mini(Some(least));
            ctx.send_viewport_cmd(ViewportCommand::EnableButtons {
                close: true,
                minimized: true,
                maximize: false,
            });
            let saved = self
                .settings
                .mini_rect
                .filter(|r| win::on_a_monitor(*r) && r[2] - r[0] >= least && r[3] - r[1] >= least);
            let rect = saved.or_else(|| {
                let side = (mini::SIDE * ppp).round() as i32;
                let margin = (mini::MARGIN * ppp).round() as i32;
                let work = win::work_area_at(win::window_rect(hwnd)?)?;
                let (right, bottom) = (work[2] - margin, work[3] - margin);
                Some([right - side, bottom - side, right, bottom])
            });
            if let Some(rect) = rect {
                win::set_rect(hwnd, rect);
            }
        } else if !wanted.1 && was_mini {
            if !win::is_minimized(hwnd) {
                self.settings.mini_rect = win::window_rect(hwnd);
            }
            win::set_mini(None);
            // Cloaked until it is whole and painted (`uncloak`): taking the
            // record's round region away, Windows painted the window's frame
            // once in its old basic style (a light blue caption with a red
            // cross round the record, a frame in a recording), and the
            // window then grew through frames of the ground alone.
            if !win::is_minimized(hwnd) {
                win::cloak(hwnd, true);
                let maximized = self.settings.place().is_some_and(|w| w.maximized);
                self.cloak = Some((
                    Instant::now() + UNCLOAK_TIMEOUT,
                    ctx.cumulative_frame_nr(),
                    maximized,
                ));
            }
            win::set_round(hwnd, false);
            self.mini_cover.clear();
            self.growing = Some(Instant::now());
            ctx.send_viewport_cmd(ViewportCommand::EnableButtons {
                close: true,
                minimized: true,
                maximize: self.settings.shape() != Shape::Player,
            });
            match self.settings.place() {
                Some(w) => win::show_placed(hwnd, w.normal, w.maximized),
                None => {
                    let ppp = ctx.pixels_per_point();
                    let size = egui::Vec2::from(self.settings.default_size()) * ppp;
                    if let Some(work) = win::window_rect(hwnd).and_then(win::work_area_at) {
                        let x = (work[0] + work[2] - size.x as i32) / 2;
                        let y = (work[1] + work[3] - size.y as i32) / 2;
                        win::set_rect(hwnd, [x, y, x + size.x as i32, y + size.y as i32]);
                    }
                }
            }
        }
        self.applied_modes = Some(wanted);
    }

    /// The tray icon made or dropped as the settings say, its tooltip what
    /// plays; minimized with it, or always only in the tray, the window
    /// leaves the taskbar.
    fn follow_tray(&mut self) {
        let Some(hwnd) = self.hwnd else { return };
        let only = self.settings.tray_only;
        if self.settings.tray || only {
            if self.tray.is_none() {
                self.tray = crate::win::tray::Tray::new(hwnd);
            }
        } else {
            self.tray = None;
        }
        // Only in the tray, the window is never on the taskbar (when the
        // icon could not be made either, it stays there: else nothing would
        // bring a minimized window back).
        let off = self.tray.is_some() && (only || win::is_minimized(hwnd));
        if off != self.off_taskbar {
            if let Some(taskbar) = &self.taskbar {
                taskbar.set_tab(!off);
            }
            self.off_taskbar = off;
        }
        if self.tray.is_some() {
            let tip = self.window_title();
            if let Some(tray) = &mut self.tray {
                tray.set_tip(&tip);
            }
        }
    }

    fn follow_media_keys(&mut self) {
        use crate::settings::MediaKeys;
        let wanted = self.settings.media_keys;
        win::set_media_keys(wanted != MediaKeys::Off);
        if wanted == MediaKeys::Always {
            if self.smtc.is_none() && !self.smtc_failed {
                self.smtc = self.hwnd.and_then(crate::win::smtc::Smtc::new);
                self.smtc_failed = self.smtc.is_none();
            }
        } else if self.smtc.take().is_some() {
            log::debug!("media controls let go");
        }
    }

    /// The volume keys' hot keys thread made or dropped as the settings
    /// want it.
    fn follow_volume_keys(&mut self) {
        use crate::settings::VolumeKeys;
        let wanted = self.settings.volume_keys;
        if wanted == VolumeKeys::Off {
            self.volume_hook = None;
            self.volume_hook_failed = false;
        } else {
            crate::win::volume_keys::set_only_own(wanted == VolumeKeys::Window);
            if self.volume_hook.is_none() && !self.volume_hook_failed {
                self.volume_hook = crate::win::volume_keys::Hook::new();
                self.volume_hook_failed = self.volume_hook.is_none();
            }
        }
        // The window's WM_APPCOMMAND too, while the hot keys take the keys.
        win::set_volume_keys(self.volume_hook.is_some());
    }

    /// What plays in Windows' media controls: the state, previous and
    /// next, the title and the artist.
    fn show_in_media_controls(&mut self) {
        if self.smtc.is_none() {
            return;
        }
        use crate::player::Status as Player;
        use crate::win::smtc::Status;
        let status = match self.player.status {
            // The program playing into it has its own session: not shown
            // twice in Windows' flyout, nor its media keys taken.
            _ if self.player.live.is_some() => Status::Closed,
            Player::Stopped if self.player.queue.is_empty() => Status::Closed,
            Player::Stopped => Status::Stopped,
            Player::Paused => Status::Paused,
            Player::Playing => Status::Playing,
        };
        let (title, _, _) = self.now_playing();
        let artist = self
            .shown_track()
            .map(|t| t.artist.clone())
            .filter(|a| !a.is_empty());
        let shown = crate::win::smtc::Shown {
            status,
            has_previous: self.has_previous(),
            has_next: self.has_next(),
            title: if status == Status::Closed {
                String::new()
            } else {
                title
            },
            artist,
            music: true,
        };
        if let Some(smtc) = &mut self.smtc {
            smtc.show(shown);
        }
    }

    fn title_row(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let icon = crate::ui::app_icon(&ctx, 18.0, &mut self.title_icon);
        let maximized = frameless::is_maximized(&ctx);
        let title = self.window_title();
        let can_maximize = self.settings.shape() != Shape::Player;
        let ticks = title::Ticks {
            library: self.settings.window_layout == WindowLayout::Library,
            playlist: match self.settings.window_layout {
                WindowLayout::Library => self.settings.playlist_visible,
                WindowLayout::Playlist => !self.settings.player_only,
            },
            on_top: self.settings.on_top,
            tray: self.settings.tray,
            tray_only: self.settings.tray_only,
            line_in: self.player.live.is_some(),
        };
        let shown = title::row(
            ui,
            &title,
            maximized,
            can_maximize,
            &icon,
            &mut self.updates,
            ticks,
        );
        match shown {
            Some(TitleCmd::Run(cmd)) => self.run_key(cmd, &ctx),
            Some(TitleCmd::Mini) => {
                self.settings.mini = !self.settings.mini;
                self.place_changed = Some(Instant::now());
            }
            Some(TitleCmd::Close) => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            Some(TitleCmd::Minimize) => {
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true))
            }
            Some(TitleCmd::ToggleMaximize) => {
                ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized))
            }
            Some(TitleCmd::Tray) => {
                self.settings.tray = !self.settings.tray;
                self.place_changed = Some(Instant::now());
            }
            Some(TitleCmd::TrayOnly) => {
                self.settings.tray_only = !self.settings.tray_only;
                self.place_changed = Some(Instant::now());
            }
            None => {}
        }
    }
}

impl eframe::App for App {
    /// The window is transparent (`main`) for the mini player's record,
    /// clear round it; everywhere else it is cleared opaque, the dark grey
    /// eframe's own clear colour showed in an opaque window.
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        if self.applied_modes.is_some_and(|m| m.1) && self.settings.mini_style.is_record() {
            [0.0; 4]
        } else {
            egui::Color32::from_rgb(8, 8, 8).to_normalized_gamma_f32()
        }
    }

    /// The right button's press is held back until it is let go and then
    /// given to egui with the release, where it was let go: egui counts a
    /// press and release as a click only within 6 points and 0.8 s, and a
    /// context menu opened by a click with the mouse on the move was lost
    /// (Windows opens menus on the release, wherever it is; qview's way).
    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw: &mut egui::RawInput) {
        let events = std::mem::take(&mut raw.events);
        for event in events {
            match event {
                egui::Event::PointerButton {
                    button: egui::PointerButton::Secondary,
                    pressed: true,
                    ..
                } => self.right_held = true,
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Secondary,
                    pressed: false,
                    modifiers,
                } => {
                    if std::mem::take(&mut self.right_held) {
                        raw.events.push(egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Secondary,
                            pressed: true,
                            modifiers,
                        });
                    }
                    raw.events.push(event);
                }
                other => raw.events.push(other),
            }
        }
    }

    /// Every frame, also while the window is minimised.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // The session may end between frames: the window's subclass
        // writes these (the position heard among them) itself.
        if self.kept_for_the_end.elapsed() >= Duration::from_secs(1) {
            self.kept_for_the_end = Instant::now();
            self.sync_settings();
            self.settings.keep_for_the_end();
        }
        self.updates.poll();
        // Not while tags are edited or written: the install quits at once,
        // and what was typed would be lost (it waits till they are done).
        if !self.file_info.busy()
            && !self.genre_order.busy()
            && !self.cover_search.busy()
            && self.updates.take_install_request()
        {
            self.install_update();
        }
        self.follow_id3v1_code_page(ctx);
        self.poll_scan();
        self.follow_folders(ctx);
        self.follow_dropped();
        self.library_view
            .covers
            .set_priority(self.settings.cover_priority);
        self.library_view.covers.poll(ctx);
        // Minimized, eframe runs a frame only when one is due, not when the
        // window's messages wake it (the tray, the media keys, a close):
        // one is kept due.
        if self.hwnd.is_some_and(win::is_minimized) {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
        self.take_hooked(ctx);
        self.take_handed_over();
        if let Some(answer) = self.dialogs.take() {
            self.answer(answer);
        }
        self.follow_mix();
        self.remember_playlist(false);
        let changes = self.player.poll();
        if changes.track {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(self.window_title()));
            self.listening.restart(self.player.playing);
        }
        if changes.started {
            self.notify_track();
        }
        self.notify_live_track(ctx);
        self.count_play();
        // The visualization moves: 50 frames a second while playing, and
        // after a stop while it falls; paused, it stands once the sound
        // played after the pause (what the device holds and the fade out)
        // has been heard: the frames heard have not moved for `HEARD_REST`
        // (else the next frame, whenever something asked for one, took
        // that sound at once and stepped on). Without one (off,
        // the compact bar, the window minimized) only the time, the seek
        // bar and the taskbar's progress move.
        let shown = self.bar_layout() != crate::settings::BarLayout::Classic
            && self.settings.visual() != crate::settings::Visual::Off
            && !self.settings.mini
            && ctx.input(|i| i.viewport().minimized) != Some(true);
        let moving = match self.player.status {
            crate::player::Status::Playing => true,
            crate::player::Status::Paused => self.heard_moved.1.elapsed() < HEARD_REST,
            crate::player::Status::Stopped => self.visual.active(),
        };
        // The seek bar's wandering piece (the external input without a
        // length) moves smoothly also without the visualization.
        let wandering = self.player.live.is_some()
            && self.player.duration_ms() == 0
            && ctx.input(|i| i.viewport().minimized) != Some(true);
        if shown && moving {
            ctx.request_repaint_after(Duration::from_millis(20));
        } else if self.player.status == crate::player::Status::Playing {
            let every = if wandering { 33 } else { 250 };
            ctx.request_repaint_after(Duration::from_millis(every));
        }
        self.follow_media_keys();
        self.follow_volume_keys();
        self.follow_tray();
        self.apply_layout(ctx);
        self.apply_modes(ctx);
        if self.layout_after_mini && self.applied_modes.is_some_and(|m| !m.1) {
            self.layout_after_mini = false;
            self.settings.window_layout = match self.settings.window_layout {
                WindowLayout::Library => WindowLayout::Playlist,
                WindowLayout::Playlist => WindowLayout::Library,
            };
            ctx.request_repaint();
        }
        self.follow_outside(ctx);
        self.show_on_taskbar();
        self.show_in_media_controls();
        self.remember_place();
    }

    // egui 0.36: `ui` with the root `Ui`, not `update(ctx)`; panels are
    // `egui::Panel::top/left/right/bottom(id).show(ui, …)` and
    // `CentralPanel::default()` / `CentralPanel::no_frame()`.
    fn ui(&mut self, root_ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = root_ui.ctx().clone();
        self.uncloak(&ctx);
        // `METALAMP_INFO=<file>`: the file info at start (GUI checks).
        if let Some(path) = std::env::var_os("METALAMP_INFO")
            && ctx.cumulative_frame_nr() == 1
        {
            self.info_request = Some(PathBuf::from(path));
        }
        // `METALAMP_TAG_EDITOR=<file>[;<file>…]`: the file info editing
        // them at start (GUI checks).
        if let Some(paths) = std::env::var_os("METALAMP_TAG_EDITOR")
            && ctx.cumulative_frame_nr() == 1
        {
            let paths = std::env::split_paths(&paths).collect();
            self.file_info.open(&ctx, paths, true);
        }
        // `METALAMP_ALBUM_INFO=<file>[;<file>…]`: the file info on all of
        // them at once, as an album's, at start (GUI checks).
        if let Some(paths) = std::env::var_os("METALAMP_ALBUM_INFO")
            && ctx.cumulative_frame_nr() == 1
        {
            let paths = std::env::split_paths(&paths).collect();
            self.file_info.open_all(&ctx, paths);
        }
        // `METALAMP_INFO_FILES=<file>[;<file>…]`: the file info on them one
        // at a time, the first shown, at start (GUI checks).
        if let Some(paths) = std::env::var_os("METALAMP_INFO_FILES")
            && ctx.cumulative_frame_nr() == 1
        {
            let paths = std::env::split_paths(&paths).collect();
            self.file_info.open(&ctx, paths, false);
        }
        // `METALAMP_PREPARE=<folder>`: the preparation of its album at
        // start (GUI checks).
        if let Some(folder) = std::env::var_os("METALAMP_PREPARE")
            && ctx.cumulative_frame_nr() == 1
        {
            self.prepare_folder(&PathBuf::from(folder), &ctx);
        }
        if self.env_view_editor && self.loaded {
            self.env_view_editor = false;
            self.view_editor
                .open_new(&self.library, &self.settings.library_folders);
        }
        // Esc closes an open menu, and does no more (asked before the menu
        // is drawn, which closes it).
        let menu = egui::Popup::is_any_open(&ctx);
        // A modal takes the keys while it is open.
        let modal = self.about.open
            || self.statistics.open
            || self.file_info.open
            || self.settings_dialog.open
            || self.view_editor.open
            || self.prepare.open
            || self.genre_order.open
            || self.cover_search.open
            || self.live_zoom;
        // Outside the modals only the search fields keep the focus: a
        // button that Tab focused took every key of the player until a
        // click elsewhere (the keys wait while anything has the focus).
        if !modal
            && !ctx.text_edit_focused()
            && let Some(id) = ctx.memory(|m| m.focused())
        {
            ctx.memory_mut(|m| m.surrender_focus(id));
        }
        let typing = ctx.memory(|m| m.focused().is_some());
        // Letters typed over the artists' pane go to an artist, not to
        // the keys below.
        let letters = !modal
            && !typing
            && !self.settings.library_folders.is_empty()
            && self.settings.window_layout == WindowLayout::Library
            && !self.settings.mini
            && self.library_view.pointer_over_artists(&ctx);
        self.library_view.letters = letters;
        // A space within a name typed there goes to it too.
        let naming = self.library_view.typing_a_name();
        let space = crate::keymap::Chord::key(Key::Space);
        // The keys as the settings' Keys page set them: none while a modal
        // is open; while a text field has the focus only those it does
        // not take (F-keys, Alt and most Ctrl chords); letters typed over
        // the artists go to an artist.
        if !modal {
            let cmds = crate::keymap::take(&ctx, &self.settings.keys, |chord| {
                !(typing && chord.edits_text())
                    && !(letters && chord.types())
                    && !(naming && *chord == space)
            });
            for cmd in cmds {
                self.run_key(cmd, &ctx);
            }
            // Esc leaves the mini player.
            if self.settings.mini
                && !typing
                && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
            {
                self.settings.mini = false;
                self.place_changed = Some(Instant::now());
            }
        }
        self.take_dropped(&ctx);
        if !modal {
            let over_player = ctx
                .pointer_hover_pos()
                .is_some_and(|p| self.player_area.contains(p));
            self.pointer_keys(&ctx, over_player);
        }
        if !frameless::is_maximized(&ctx) {
            frameless::resize_edges(root_ui, self.settings.shape() != Shape::Player);
        }
        // A window or a modal wants the whole window: the mini player
        // ends (it shows in the next frame).
        if self.settings.mini
            && (modal
                || self.info_request.is_some()
                || self.eq_window.open
                || self.about.open
                || self.settings_dialog.open)
        {
            self.settings.mini = false;
            self.place_changed = Some(Instant::now());
        }
        // The mini player: the cover and its controls alone, as long as
        // the window is it (`apply_modes`, in the frames' logic). Left by
        // a key or a window asked for, it is drawn until the window is
        // whole again: the layout drawn in its size squeezed the playlist
        // under its least width (a panic) or kept that width.
        let mini = self.applied_modes.is_some_and(|m| m.1);
        if let Some(at) = self.growing {
            let least = self.settings.min_size();
            let grown = ctx.content_rect().width() >= least[0] - 1.0
                && ctx.content_rect().height() >= least[1] - 1.0;
            if grown || self.settings.mini || at.elapsed() >= Duration::from_secs(1) {
                self.growing = None;
            } else {
                root_ui
                    .painter()
                    .rect_filled(ctx.content_rect(), 0.0, palette::bar_bg());
                ctx.request_repaint();
                return;
            }
        }
        self.player_area = if mini {
            ctx.content_rect()
        } else {
            let title_rect = egui::Panel::top("title")
                .exact_size(title::HEIGHT)
                .frame(egui::Frame::NONE)
                .show(root_ui, |ui| self.title_row(ui))
                .response
                .rect;
            let bar_rect = egui::Panel::top("player")
                .exact_size(crate::ui::player_bar::height(self.bar_layout()))
                .frame(egui::Frame::NONE)
                .show(root_ui, |ui| self.player_bar(ui))
                .response
                .rect;
            title_rect.union(bar_rect)
        };
        // The wheel anywhere over the title row and the player bar (the
        // mini player) steps the volume by the volume step; not over a
        // menu or a window lying over them (the visualizations' list,
        // scrolled, set the volume too).
        if !modal
            && ctx.rect_contains_pointer(root_ui.layer_id(), self.player_area)
        {
            let notches = crate::ui::wheel_notches(root_ui);
            if notches != 0 {
                self.step_volume(notches);
            }
        }
        let alone = self.settings.window_layout == WindowLayout::Playlist && !mini;
        self.playlist_view.no_library = alone;
        // The library's column has them, once there is one (at the start,
        // until the library is read, there is to be).
        let empty = self.loaded && !self.scanning() && self.library.tracks.is_empty();
        self.playlist_view.lists_elsewhere =
            !alone && !self.settings.library_folders.is_empty() && !empty;
        self.playlist_view
            .format
            .clone_from(&self.settings.playlist_format);
        self.playlist_view.numbers = self.settings.playlist_numbers;
        self.playlist_view.lengths = self.settings.playlist_lengths;
        self.follow_lyrics(&ctx);
        if self.lyrics.take_written() {
            // A tag written: read again, as after the file info's.
            self.rescan();
            self.outside.read_again(&ctx);
            self.playlist_view.loose.forget();
        }
        let lyrics_shown = (
            self.settings.playlist_under_shown,
            self.settings.playlist_under,
            self.settings.lyrics_window,
        );
        if alone && self.settings.player_only {
            // The player alone: nothing under the bar (the window's ground
            // while it shrinks).
            self.playlist_view.hidden();
            egui::CentralPanel::no_frame().show(root_ui, |ui| {
                ui.painter()
                    .rect_filled(ui.max_rect(), 0.0, palette::list_bg());
            });
        } else if alone {
            let cover = self.playing_cover(&ctx);
            let hidden = self.settings.hidden_playlists.clone();
            let panel = egui::CentralPanel::no_frame().show(root_ui, |ui| {
                crate::ui::playlist::show(
                    ui,
                    &mut self.playlist_view,
                    &mut self.player,
                    &self.library,
                    !modal,
                    Self::under_playlist(&mut self.settings, &self.lyrics, cover.as_ref()),
                    &mut self.shelf,
                    &hidden,
                )
            });
            self.playlist_view.focused = true;
            self.playlist_actions(panel.inner, &ctx);
        // Also beside the start screen: files opened from Explorer, Ctrl+O
        // or dropped play without a library.
        } else if self.settings.playlist_visible && !mini {
            let cover = self.playlist_cover(&ctx);
            let hidden = self.settings.hidden_playlists.clone();
            let panel = egui::Panel::right("playlist")
                .resizable(true)
                .default_size(self.settings.playlist_width)
                .size_range(220.0..=700.0)
                .frame(egui::Frame::NONE)
                .show(root_ui, |ui| {
                    crate::ui::playlist::show(
                        ui,
                        &mut self.playlist_view,
                        &mut self.player,
                        &self.library,
                        !modal,
                        Self::under_playlist(&mut self.settings, &self.lyrics, cover.as_ref()),
                        &mut self.shelf,
                        &hidden,
                    )
                });
            let width = panel.response.rect.width();
            if (width - self.settings.playlist_width).abs() > 0.5 {
                self.settings.playlist_width = width;
                self.place_changed = Some(Instant::now());
            }
            // A press inside the playlist gives it the keys, elsewhere
            // takes them back.
            if ctx.input(|i| i.pointer.any_pressed())
                && let Some(p) = ctx.input(|i| i.pointer.interact_pos())
            {
                self.playlist_view.focused = panel.response.rect.contains(p);
            }
            self.playlist_actions(panel.inner, &ctx);
        } else {
            self.playlist_view.hidden();
        }
        // The lyrics in a window of their own: the player and playlist
        // layout's (also with the playlist folded away), or moved there from
        // under the playlist.
        let mut window_open = !mini && self.settings.lyrics_window;
        let was_open = window_open;
        let (title, second, _) = self.now_playing();
        let shown = crate::ui::lyrics::Shown {
            title: &title,
            second: &second,
            state: self.lyrics.state(),
            at: self.player.lyrics_at(),
            online: self.settings.lyrics_online,
            dock: !alone,
        };
        let (acts, moved) = self.lyrics_window.show(
            &ctx,
            self.hwnd,
            &mut window_open,
            &mut self.settings.lyrics_window_place,
            &shown,
            (!modal).then_some(&self.settings.keys),
        );
        if was_open && !window_open {
            self.settings.lyrics_window = false;
        }
        for cmd in std::mem::take(&mut self.lyrics_window.cmds) {
            self.run_key(cmd, &ctx);
        }
        for act in acts {
            match act {
                crate::ui::lyrics::Act::Seek(ms) => self.player.seek(ms),
                crate::ui::lyrics::Act::Ask(how) => self.lyrics.ask_again(how),
                // Back under the playlist (the window closed itself): the
                // panel shown, showing the lyrics unless set to the cover.
                crate::ui::lyrics::Act::ToPanel => {
                    self.settings.playlist_under_shown = true;
                    if self.settings.playlist_under == crate::settings::UnderShows::Cover {
                        self.settings.playlist_under = crate::settings::UnderShows::Lyrics;
                    }
                    self.settings.playlist_visible = true;
                }
                crate::ui::lyrics::Act::SaveToTag => self.save_lyrics(&ctx),
                crate::ui::lyrics::Act::Shows(_)
                | crate::ui::lyrics::Act::Hide
                | crate::ui::lyrics::Act::ToWindow => {}
            }
        }
        if moved
            || lyrics_shown
                != (
                    self.settings.playlist_under_shown,
                    self.settings.playlist_under,
                    self.settings.lyrics_window,
                )
        {
            self.place_changed = Some(Instant::now());
        }
        if !mini && !alone {
            egui::Panel::bottom("status")
                .exact_size(crate::ui::status::HEIGHT)
                .frame(egui::Frame::NONE.fill(palette::title_bg()))
                .show(root_ui, |ui| crate::ui::status::show(ui, self));
        }
        if !alone {
            egui::CentralPanel::no_frame().show(root_ui, |ui| {
                if mini {
                    self.mini_player(ui);
                    return;
                }
                if !self.settings.library_folders.is_empty() {
                    let scanning = self.scanning();
                    let playing = self.playing_track();
                    self.library_view.can_save = !self.player.queue.is_empty();
                    let (actions, changed) = crate::ui::library::show(
                        ui,
                        &mut self.library_view,
                        &self.library,
                        &mut self.settings,
                        &self.stats,
                        &self.favorites,
                        &mut self.shelf,
                        scanning,
                        playing,
                        !self.playlist_view.focused && !modal,
                    );
                    if changed {
                        self.place_changed = Some(Instant::now());
                    }
                    for action in actions {
                        self.library_action(action, &ctx);
                    }
                    return;
                }
                let tip = crate::keymap::with_key(
                    tr!(
                        "The library is made of the music in it",
                        "Из музыки в ней составится библиотека"
                    ),
                    crate::keymap::Cmd::AddFolder,
                );
                let hint = crate::keymap::with_key(
                    tr!(
                        "To play without a library, drop files on the window or open them",
                        "Чтобы слушать без библиотеки, перетащите файлы в окно или откройте их"
                    ),
                    crate::keymap::Cmd::Open,
                );
                let first = (tr!("Add a music folder…", "Добавить папку с музыкой…"), &*tip);
                if crate::ui::start::show(ui, &mut self.start_icon, first, &hint) {
                    self.pick_folder(&ctx);
                }
            });
        }
        // The windows and modals that ended the mini player show once the
        // window is whole, laid out in its size.
        if mini {
            if !self.settings.mini {
                ctx.request_repaint();
            }
            // Its button is not there to end it.
            self.player.set_compare(false);
            return;
        }
        if let Some(path) = self.info_request.take() {
            self.file_info.open(&ctx, vec![path], false);
        }
        self.show_live_zoom(&ctx);
        crate::ui::paint_dragged_tracks(&ctx);
        // The equalizer's window, under the modals.
        let before = (
            self.settings.dsp.clone(),
            self.settings.eq_presets.clone(),
            self.settings.enhancer_presets.clone(),
        );
        self.eq_window.enhancer_open = self.settings.eq_enhancer_open;
        self.eq_window.bands_open = self.settings.eq_bands_open;
        self.eq_window.curve = self.settings.eq_curve;
        // Taken while the window is closed too: not an old peak as it opens.
        let limited = self.player.take_limited();
        self.eq_window.held.feed(limited, ctx.input(|i| i.time));
        let dsp = &self.settings.dsp;
        let eq = (dsp.eq && !self.player.compare()).then_some((dsp.preamp, dsp.bands));
        self.eq_window
            .gains
            .feed(&self.player.enhancer_gains(), eq, ctx.input(|i| i.time));
        if self.eq_window.open
            && (self.player.status == crate::player::Status::Playing
                && (dsp.limiter_enabled() || dsp.enhancer && self.settings.eq_curve)
                || self.settings.eq_curve && self.eq_window.gains.moving())
        {
            ctx.request_repaint_after(Duration::from_millis(33));
        }
        self.eq_window.compare = self.player.compare();
        self.eq_window.show(
            &ctx,
            &mut self.settings.dsp,
            (
                &mut self.settings.eq_presets,
                &mut self.settings.enhancer_presets,
            ),
            !modal,
            &self.settings.keys,
            self.hwnd,
        );
        self.player.set_compare(self.eq_window.compare);
        for cmd in std::mem::take(&mut self.eq_window.cmds) {
            self.run_key(cmd, &ctx);
        }
        if self.settings.dsp != before.0 {
            self.player.set_dsp(&self.settings.dsp);
        }
        let window = &self.eq_window;
        let settings = &self.settings;
        let folded = (window.enhancer_open, window.bands_open, window.curve)
            != (settings.eq_enhancer_open, settings.eq_bands_open, settings.eq_curve);
        self.settings.eq_enhancer_open = self.eq_window.enhancer_open;
        self.settings.eq_bands_open = self.eq_window.bands_open;
        self.settings.eq_curve = self.eq_window.curve;
        if folded
            || (
                &self.settings.dsp,
                &self.settings.eq_presets,
                &self.settings.enhancer_presets,
            ) != (&before.0, &before.1, &before.2)
        {
            self.place_changed = Some(Instant::now());
        }
        // The own scheme's panel: a change chooses the scheme and is seen
        // at once in the visualization.
        let scheme = self.settings.visual_scheme;
        let (look, visual) = (self.settings.look(), self.settings.visual());
        self.scheme_window.show(
            &ctx,
            &mut self.settings.visual_scheme,
            look,
            visual,
            !modal,
            &self.settings.keys,
            self.hwnd,
        );
        for cmd in std::mem::take(&mut self.scheme_window.cmds) {
            self.run_key(cmd, &ctx);
        }
        if self.settings.visual_scheme != scheme {
            *self.settings.visual_colours_mut() = palette::VisualColours::Scheme;
            palette::set(self.settings.look());
            self.place_changed = Some(Instant::now());
        }
        // Esc lets the selection go, when nothing drawn above took it (a
        // search field, a drag, the windows not modal).
        if !modal && !menu && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            self.deselect(&ctx);
        }
        self.file_info.cover_side = self.settings.tag_cover_side;
        self.file_info.lrclib = self.settings.lyrics_online;
        self.file_info.write_tags = crate::library::edit::WriteTags {
            id3v2: self.settings.id3v2_version,
            id3v1: self.settings.id3v1,
            ape: self.settings.ape,
        };
        self.file_info.set_library(&self.library);
        self.file_info.set_stats(&self.stats);
        self.file_info.set_heard(self.player.playing_path().map(|path| {
            (
                path.as_path(),
                self.player.position_ms(),
                self.player.status == crate::player::Status::Playing,
            )
        }));
        if self.file_info.show(&ctx, self.hwnd, &self.settings.keys) {
            // The files written: their tags read again.
            self.rescan();
            self.outside.read_again(&ctx);
            self.playlist_view.loose.forget();
            self.lyrics.again();
        }
        // The album's tracks played or added from the track list; a
        // track's own Play plays it where the playlist holds it.
        if let Some(play) = self.file_info.play.take() {
            let held = play.paths.get(play.start).filter(|_| play.in_playlist).and_then(|path| {
                self.player.queue.entries().iter().position(|e| e.path == *path)
            });
            match held {
                Some(i) => self.player.play_index(i),
                None => self.player.play_paths(play.paths, play.start),
            }
        }
        if let Some((path, n)) = self.file_info.rate.take() {
            self.stats.rate(std::slice::from_ref(&path), n);
        }
        if let Some(paths) = self.file_info.enqueue.take() {
            self.player.enqueue(paths);
        }
        // The size chosen in the cover's menu is kept.
        if self.file_info.cover_side != self.settings.tag_cover_side {
            self.settings.tag_cover_side = self.file_info.cover_side;
            self.place_changed = Some(Instant::now());
        }
        if std::mem::take(&mut self.file_info.pick_cover) {
            let make = || {
                rfd::FileDialog::new()
                    .set_title(tr!("A picture for the cover", "Картинка для обложки"))
                    .add_filter(tr!("Pictures", "Картинки"), &["jpg", "jpeg", "png"])
            };
            let owner = self.file_info.owner().or(self.hwnd);
            self.dialogs
                .start(&ctx, owner, Ask::Cover, make, dialog::pick_file);
        }
        if std::mem::take(&mut self.file_info.pick_lyrics) {
            let make = || {
                rfd::FileDialog::new()
                    .set_title(tr!("The lyrics from a file", "Текст песни из файла"))
                    .add_filter(tr!("Text", "Текст"), &["txt", "lrc"])
            };
            let owner = self.file_info.owner().or(self.hwnd);
            self.dialogs
                .start(&ctx, owner, Ask::Lyrics, make, dialog::pick_file);
        }
        if let Some((name, owner)) = self.file_info.spectrum_save_asked() {
            let make = move || {
                rfd::FileDialog::new()
                    .set_title(tr!("Save the spectrum", "Сохранить спектр"))
                    .add_filter(tr!("PNG picture", "Картинка PNG"), &["png"])
                    .set_file_name(name)
            };
            self.dialogs.start(
                &ctx,
                owner.or(self.hwnd),
                Ask::Spectrum,
                make,
                dialog::save_file,
            );
        }
        if let Some(folder) = self.file_info.folder_saved.take() {
            self.library_view
                .covers
                .look_again_in(&self.library, &folder);
            self.outside.read_again(&ctx);
        }
        self.about.show(&ctx);
        if let Some(action) = self.statistics.show(
            &ctx,
            &self.library,
            &self.stats,
            &self.settings.genre_families,
            &mut self.library_view.covers,
        ) {
            self.library_action(action, &ctx);
        }
        if self
            .view_editor
            .show(&ctx, &mut self.settings, &self.library, &self.stats)
        {
            self.place_changed = Some(Instant::now());
        }
        self.show_prepare(&ctx);
        self.show_genre_order(&ctx);
        self.show_cover_search(&ctx);
        if let Some(rule) = self.view_editor.browse.take() {
            let make = || {
                rfd::FileDialog::new().set_title(tr!("Folder of the view", "Папка представления"))
            };
            self.ask(&ctx, Ask::ViewFolder(rule), make, dialog::pick_folder);
        }
        let changed =
            self.settings_dialog
                .show(&ctx, self.hwnd, &mut self.settings, &mut self.updates);
        if changed.device {
            self.player.set_device(&self.settings.output_device);
        }
        if changed.dsp {
            self.player.set_dsp(&self.settings.dsp);
        }
        if changed.crossfade {
            self.player
                .set_crossfade(self.settings.crossfade, self.settings.crossfade_in_albums);
            self.player
                .set_manual_crossfade(self.settings.crossfade_manual);
            self.player.set_seek_crossfade(self.settings.crossfade_seek);
        }
        if changed.look {
            palette::set(self.settings.look());
            palette::apply(&ctx);
            if let Some(hwnd) = self.hwnd {
                crate::win::caption::set_dark(hwnd, self.settings.theme.is_dark());
            }
        }
        if changed.keys {
            crate::keymap::publish(&self.settings.keys);
        }
        // Another device for the external input playing: it goes on there
        // (its program not paused, as a stop would); none (the settings
        // reset): it stops.
        if changed.line_in && self.player.live.is_some() {
            if self.settings.line_in_device.is_empty() {
                self.player.stop();
            } else {
                let name = self.settings.line_in_device_name.clone();
                self.player.play_live(&self.settings.line_in_device, &name);
            }
        }
        self.player
            .set_line_in_control(self.settings.line_in_control, self.settings.line_in_seek);
        if let Some(action) = changed.library {
            self.library_action(action, &ctx);
        }
        if changed.any {
            self.place_changed = Some(Instant::now());
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        crate::win::instance::closing();
        crate::win::drop_target::revoke();
        self.finish_preparing();
        self.save_now();
        self.player.close();
    }
}

/// `playlist.m3u8` next to the settings.
fn playlist_file() -> Option<PathBuf> {
    crate::settings::data_dir().map(|d| d.join("playlist.m3u8"))
}

/// The playlist of the last run, its current entry as it was; the state
/// to compare later saves with.
fn load_playlist(
    player: &mut crate::player::Player,
    current: Option<usize>,
) -> (u64, Option<usize>) {
    if let Some(path) = playlist_file()
        && let Ok(text) = std::fs::read_to_string(&path)
    {
        let folder = path.parent().map(PathBuf::from).unwrap_or_default();
        player
            .queue
            .replace(crate::player::queue::m3u_paths(&text, &folder));
        player.queue.set_current(current);
    }
    (player.queue.revision, player.queue.current())
}

/// What plays of the paths dropped, in their order: a folder as its audio
/// files (`audio_in_folder`), a playlist as its entries.
fn files_of_dropped(dropped: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for path in dropped {
        if path.is_dir() {
            files.extend(tracks_in_folder(&path));
        } else {
            files.push(path);
        }
    }
    expand_playlists(files)
}

/// The audio files in `folder` and its subfolders in Explorer's order:
/// in each folder its subfolders first, then its files, each by name with
/// numbers by value (`CD1` before `CD2`, `2 - …` before `10 - …`). The
/// playlists in it are left out: their entries are files of the folder.
/// An album ripped whole is its CUE sheet's tracks (`cue::with_images`).
fn tracks_in_folder(folder: &std::path::Path) -> Vec<PathBuf> {
    let cues: Vec<PathBuf> = walkdir::WalkDir::new(folder)
        .into_iter()
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_file() && crate::library::cue::is_cue(e.path()))
        .map(walkdir::DirEntry::into_path)
        .collect();
    crate::library::cue::with_images(audio_in_folder(folder), &cues)
}

/// The audio files in `folder` and its subfolders, as `tracks_in_folder`
/// orders them, each file as it is (an album's preparation).
fn audio_in_folder(folder: &std::path::Path) -> Vec<PathBuf> {
    walkdir::WalkDir::new(folder)
        .sort_by(|a, b| {
            b.file_type()
                .is_dir()
                .cmp(&a.file_type().is_dir())
                .then_with(|| {
                    crate::format::natural_cmp(
                        &a.file_name().to_string_lossy(),
                        &b.file_name().to_string_lossy(),
                    )
                })
        })
        .into_iter()
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_file() && crate::filetypes::is_audio(e.path()))
        .map(walkdir::DirEntry::into_path)
        .collect()
}

/// Whether `folder` or its subfolders hold an album ripped as one file:
/// a file a CUE sheet beside it splits into tracks, or a FLAC or an APE
/// holding its own sheet.
fn holds_image(folder: &std::path::Path) -> bool {
    expand_playlists(tracks_in_folder(folder))
        .iter()
        .any(|p| crate::library::cue::is_track(p))
}

/// Playlists and CUE sheets among `files` replaced by their entries, a
/// FLAC or an APE holding a sheet by its tracks; only audio files and sheets' tracks
/// stay.
fn expand_playlists(files: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for f in files {
        if crate::filetypes::is_playlist(&f) {
            // A playlist's entries as files given (not playlists again).
            for entry in crate::player::playlists::tracks_in(&f).unwrap_or_default() {
                expand_file(entry, &mut out);
            }
        } else {
            expand_file(f, &mut out);
        }
    }
    out
}

/// A file given (not a playlist) as what plays of it, put to `out`.
fn expand_file(f: PathBuf, out: &mut Vec<PathBuf>) {
    if crate::library::cue::is_cue(&f) {
        out.extend(crate::library::cue::tracks_in(&f));
    } else if let Some(tracks) = crate::library::cue::own_tracks_in(&f) {
        out.extend(tracks);
    } else if crate::library::cue::playable(&f) {
        out.push(f);
    }
}

/// Media key `key` at `at`, come by `via`, is the press `last` was, come
/// again another way (metalmpv's): Play, Pause and Play/Pause are one
/// button. Two quick presses the same way are two.
fn same_press(
    last: Option<(win::MediaKey, win::Via, Instant)>,
    key: win::MediaKey,
    via: win::Via,
    at: Instant,
) -> bool {
    use win::MediaKey::{Pause, Play, PlayPause};
    let button = |k: win::MediaKey| match k {
        Play | Pause | PlayPause => PlayPause,
        other => other,
    };
    last.is_some_and(|(k, way, t)| {
        way != via
            && button(k) == button(key)
            && at.saturating_duration_since(t) < Duration::from_millis(300)
    })
}

/// Volume key `key` at `at`, come by `via`, is the press `last` was, come
/// again the other way: with the window in front, Windows sends the
/// window `WM_APPCOMMAND` besides the key the hot key takes. The caller
/// forgets `last` once it is matched, so a held key, which may repeat one
/// way only, goes on.
fn same_volume_press(
    last: Option<(win::VolumeKey, win::Via, Instant)>,
    key: win::VolumeKey,
    via: win::Via,
    at: Instant,
) -> bool {
    last.is_some_and(|(k, way, t)| {
        way != via && k == key && at.saturating_duration_since(t) < Duration::from_millis(300)
    })
}

#[cfg(test)]
mod media_tests {
    use super::*;
    use win::{MediaKey, Via};

    #[test]
    fn a_volume_press_two_ways_counts_once() {
        use win::VolumeKey;
        let t = Instant::now();
        let last = Some((VolumeKey::Up, Via::Command, t));
        let soon = t + Duration::from_millis(20);
        assert!(same_volume_press(last, VolumeKey::Up, Via::Key, soon));
        // Held, the key repeats the same way; another key is another press.
        assert!(!same_volume_press(last, VolumeKey::Up, Via::Command, soon));
        assert!(!same_volume_press(last, VolumeKey::Down, Via::Key, soon));
        assert!(!same_volume_press(None, VolumeKey::Up, Via::Key, soon));
        let late = t + Duration::from_millis(400);
        assert!(!same_volume_press(last, VolumeKey::Up, Via::Key, late));
    }

    #[test]
    fn one_press_two_ways_counts_once() {
        let t = Instant::now();
        let last = Some((MediaKey::PlayPause, Via::Command, t));
        let soon = t + Duration::from_millis(50);
        assert!(same_press(last, MediaKey::PlayPause, Via::Key, soon));
        assert!(same_press(last, MediaKey::Pause, Via::Controls, soon));
        // The same way twice is two presses; another key is another press.
        assert!(!same_press(last, MediaKey::PlayPause, Via::Command, soon));
        assert!(!same_press(last, MediaKey::Next, Via::Key, soon));
        // Late: a press of its own.
        let late = t + Duration::from_millis(400);
        assert!(!same_press(last, MediaKey::PlayPause, Via::Key, late));
    }
}

#[cfg(test)]
mod drop_tests {
    use super::*;

    #[test]
    fn a_folder_dropped_is_its_audio_files_in_explorers_order() {
        let root = std::env::temp_dir().join(format!("metalamp_drop_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let files = [
            "Album/10 - Ten.mp3",
            "Album/2 - Two.MP3",
            "Album/cover.jpg",
            "Album/list.m3u8",
            "Album/CD2/1 - b.flac",
            "Album/CD1/1 - a.flac",
        ];
        for f in files {
            let path = root.join(f);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, b"").unwrap();
        }
        let found: Vec<String> = audio_in_folder(&root.join("Album"))
            .iter()
            .map(|p| {
                p.strip_prefix(&root)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/")
            })
            .collect();
        assert_eq!(
            found,
            [
                "Album/CD1/1 - a.flac",
                "Album/CD2/1 - b.flac",
                "Album/2 - Two.MP3",
                "Album/10 - Ten.mp3"
            ]
        );
        assert!(!holds_image(&root.join("Album")));
        // An image and its sheet in a subfolder: not prepared.
        let sheet = "FILE \"a.flac\" WAVE\n  TRACK 01 AUDIO\n    INDEX 01 00:00:00\n  TRACK 02 AUDIO\n    INDEX 01 01:00:00\n";
        std::fs::write(root.join("Album/CD1/a.cue"), sheet).unwrap();
        std::fs::write(root.join("Album/CD1/a.flac"), b"").unwrap();
        assert!(holds_image(&root.join("Album")));
        std::fs::remove_dir_all(&root).unwrap();
    }
}

#[cfg(test)]
mod frames;
