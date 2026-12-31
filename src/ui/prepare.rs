//! The album's preparation window ("Prepare the album…" in an album's
//! menu, "Prepare an album from a folder…" in the folders' menu): the
//! preset in use, the album's cover and fields (a value typed goes into
//! every file; a cover chosen among its pictures or found on the
//! internet), and what will change as a table of the fields before and
//! after (`library::prepare::plan`, worked out again at every change of the
//! preset), in short or by file, Apply at the bottom, then what was done. The
//! presets are edited in a window of their own (`PresetEditor`): a list of
//! them and their settings in tabs (tags, cover, names, folder).
//!
//! The files are read and written on threads of their own; the app stops
//! the player first when a file of the album plays and is to be renamed,
//! and afterwards moves the plays, ratings, loudness and playlist entries
//! to the new paths and reads the folders again.

use crate::ui::font;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use egui::{Align, Key, Layout, RichText, Ui, pos2, vec2};

use crate::library::edit::{self, Item, TagPart};
use crate::library::prepare::{
    self, CoverFile, CoverFrom, DiscFormat, Extras, Fill, GenreChoice, Kind, Known, Made, MaskChoice,
    Need, Numbering, Outcome, Plan, Preset, Profile, Source, TagCover, ThisAlbum, TrackFormat, Unify,
};
use crate::library::shelve::{self, Shelf};
use crate::palette;
use crate::settings::{CoverSide, Settings};
use crate::ui::icons::{self, Icon};
use crate::ui::settings::{LevelCombo, card, divider, round_widgets, row, section, switch, tall_row};

/// The window's size, when the program's window has room for it.
const SIZE: egui::Vec2 = vec2(980.0, 700.0);
/// The heading's hint is left out in a window lower than this.
const HINT: f32 = 600.0;
/// The room the line of the buttons takes, with the gap over it.
const FOOT: f32 = 40.0;
/// The room the buttons under the table take (Cancel and Apply).
const BUTTONS: f32 = 250.0;
/// The table's first column: the field's name.
const NAME: f32 = 150.0;
/// The names of the album's fields, so that what follows them lines up.
const ROW_NAME: f32 = 140.0;
/// The table's last column: how many files a change is of.
const FILES: f32 = 64.0;
/// The album's cover beside its fields.
const COVER: f32 = 122.0;
/// A line's height: what is in it stands on one level, buttons or words.
const LINE: f32 = 26.0;
/// The preset editor's size.
const EDITOR: egui::Vec2 = vec2(940.0, 690.0);
/// The editor's list of presets.
const LIST: f32 = 190.0;

/// The preset in use: the one of its name, else the first, else the
/// default.
pub fn profile_in_use(settings: &Settings) -> Profile {
    settings
        .prepare_presets
        .iter()
        .find(|p| p.name == settings.prepare_preset)
        .or_else(|| settings.prepare_presets.first())
        .map(|p| p.profile.clone())
        .unwrap_or_default()
}

#[derive(Default)]
pub struct PrepareWindow {
    pub open: bool,
    /// The album's name, for the heading.
    title: String,
    reading: Option<Receiver<Source>>,
    source: Option<Arc<Source>>,
    /// What the library knows, given to the source read.
    known: Known,
    /// The album's genre and masks this time.
    this: ThisAlbum,
    /// The masks typed for this album.
    own_file_mask: String,
    own_folder_mask: String,
    /// The plan for the profile and the choices it was made of.
    plan: Option<(Profile, ThisAlbum, Arc<Plan>)>,
    /// The covers made ready for the tags, by candidate and side.
    made: HashMap<(usize, Option<u32>), Option<Made>>,
    applying: Option<Applying>,
    outcome: Option<Arc<Outcome>>,
    /// The artist's folder the album prepared may be put into (set by the
    /// app, which has the library), the move under way and what came of it.
    pub shelf: Option<Shelf>,
    shelving: Option<Shelving>,
    shelved: Option<Result<shelve::Moved, String>>,
    /// Apply was clicked: the app starts it (`start`).
    start_asked: bool,
    /// The table: each file's own changes, not the album's gathered.
    by_file: bool,
    /// The files that change alone.
    only_changes: bool,
    editor: PresetEditor,
    /// The covers' pictures, for the table and the chooser.
    thumbs: Thumbs,
    /// The cover chooser is open (`cover_picker`), and why the picture
    /// clicked in it was not taken.
    picking: bool,
    pick_error: Option<String>,
    /// A cover is to be looked for on the internet: the app opens the
    /// window for it and hands the picture taken to `cover_found`.
    pub find_cover: Option<super::cover_search::Target>,
    /// That window lies over this one and has the keys (set by the app
    /// each frame).
    pub covered: bool,
}

struct Shelving {
    progress: Arc<shelve::Progress>,
    answer: Receiver<Result<shelve::Moved, String>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

struct Applying {
    progress: Arc<prepare::Progress>,
    plan: Arc<Plan>,
    answer: Receiver<Outcome>,
    /// Waited for when the program ends (`finish`).
    thread: Option<std::thread::JoinHandle<()>>,
}

/// What the window did this frame, for the app.
#[derive(Default)]
pub struct Shown {
    /// The presets changed: the settings are saved.
    pub changed: bool,
    /// The preparation ended.
    pub done: Option<Outcome>,
    /// Another album is to be prepared: its folder asked for.
    pub another: bool,
    /// The album prepared is to be played: its files as they are now.
    pub play: Vec<PathBuf>,
    /// The album is to be put into the artist's folder: the app starts it
    /// (`shelve`).
    pub shelve: bool,
    /// It was: each file, where it was and where it is.
    pub shelved: Vec<(PathBuf, PathBuf)>,
}

impl PrepareWindow {
    /// Opens the window for the files at `paths` (an album's, or a
    /// folder's audio) and reads them; `known` what the library knows.
    /// `side` the largest side of the cover in the preset in use, made
    /// ready on the reading thread.
    pub fn open(
        &mut self,
        ctx: &egui::Context,
        paths: Vec<PathBuf>,
        title: String,
        known: Known,
        side: Option<u32>,
    ) {
        if paths.is_empty() || self.applying.is_some() || self.shelving.is_some() {
            return;
        }
        *self = PrepareWindow {
            open: true,
            title,
            known,
            by_file: self.by_file,
            only_changes: self.only_changes,
            ..PrepareWindow::default()
        };
        // `METALAMP_PREPARE_TAB=main|tags|read|genre|cover|names|folder`: the presets'
        // editor on that tab (GUI checks).
        if let Ok(tab) = std::env::var("METALAMP_PREPARE_TAB") {
            self.editor.open = true;
            self.editor.tab = match tab.as_str() {
                "genre" => Tab::Genre,
                "read" => Tab::Read,
                "cover" => Tab::Cover,
                "names" => Tab::Names,
                "folder" => Tab::Folder,
                "tags" => Tab::Tags,
                _ => Tab::Main,
            };
        }
        // `METALAMP_PREPARE_PICK`: the cover chooser open (GUI checks).
        if std::env::var_os("METALAMP_PREPARE_PICK").is_some_and(|v| !v.is_empty()) {
            self.picking = true;
        }
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        let spawned = std::thread::Builder::new()
            .name("prepare read".into())
            .spawn(move || {
                let _ = tx.send(prepare::read(paths, &[side]));
                ctx.request_repaint();
            });
        match spawned {
            Ok(_) => self.reading = Some(rx),
            Err(e) => log::error!("cannot start the preparation's thread: {e}"),
        }
    }

    fn take_source(&mut self, mut source: Source) {
        source.known = std::mem::take(&mut self.known);
        self.made = std::mem::take(&mut source.made);
        self.source = Some(Arc::new(source));
        self.reading = None;
    }

    /// The album's files waited for (the pictures of `app/frames.rs`).
    #[cfg(test)]
    pub fn wait(&mut self) {
        if let Some(source) = self.reading.take().and_then(|rx| rx.recv().ok()) {
            self.take_source(source);
        }
    }

    /// As the pictures of `app/frames.rs` want it: the table by file, the
    /// fields from the names unfolded.
    #[cfg(test)]
    pub fn unfold(&mut self, ctx: &egui::Context, by_file: bool) {
        self.by_file = by_file;
        let id = egui::Id::new("prepare_names");
        let mut names = egui::collapsing_header::CollapsingState::load_with_default_open(ctx, id, true);
        names.set_open(true);
        names.store(ctx);
    }

    /// Apply was clicked: the plan to be done, for the app to see whether
    /// the player must let go of the files first; asked once.
    /// The plan Apply was clicked on, with the profile it was made by:
    /// done by that one, not by the settings' of the moment.
    pub fn take_start(&mut self) -> Option<(Profile, Arc<Plan>)> {
        if !std::mem::take(&mut self.start_asked) {
            return None;
        }
        self.plan.as_ref().map(|(profile, _, plan)| (profile.clone(), plan.clone()))
    }

    /// Does the plan on a thread.
    pub fn start(
        &mut self,
        ctx: &egui::Context,
        profile: Profile,
        how: edit::WriteTags,
        releaser: crate::audio::Releaser,
    ) {
        let Some((_, _, plan)) = self.plan.clone() else {
            return;
        };
        let progress = Arc::new(prepare::Progress::default());
        let (tx, rx) = channel();
        let shared = progress.clone();
        let done = plan.clone();
        let ctx = ctx.clone();
        let spawned = std::thread::Builder::new()
            .name("prepare".into())
            .spawn(move || {
                let outcome = prepare::apply(&done, &profile, how, Some(&releaser), &shared);
                let _ = tx.send(outcome);
                ctx.request_repaint();
            });
        match spawned {
            Ok(thread) => {
                self.applying = Some(Applying {
                    progress,
                    plan,
                    answer: rx,
                    thread: Some(thread),
                })
            }
            Err(e) => log::error!("cannot start the preparation's thread: {e}"),
        }
    }

    /// The album prepared, for its artist's folder: the artist, the name
    /// of a folder for them, and the album's folder. None when that holds
    /// other music, or its files lie all over.
    pub fn album_now(&self) -> Option<(String, String, PathBuf)> {
        let (outcome, source) = (self.outcome.as_ref()?, self.source.as_ref()?);
        let (profile, _, plan) = self.plan.as_ref()?;
        if !source.one_place || !source.foreign.is_empty() {
            return None;
        }
        let artist = if plan.album_artist.trim().is_empty() {
            // The one artist of its tracks.
            let of = |f: &prepare::FileRead| f.tag.as_ref().ok().map(|t| t.main[edit::Key::Artist as usize].clone());
            let first = of(source.files.first()?)?;
            source.files.iter().all(|f| of(f).as_ref() == Some(&first)).then_some(first)?
        } else {
            plan.album_artist.clone()
        };
        let name = prepare::as_file_name(&artist, &profile.replacements);
        Some((artist, name, folder_now(outcome, plan).to_path_buf()))
    }

    /// The files of the album prepared, as they are now.
    pub fn files(&self) -> Vec<PathBuf> {
        let plan = self.plan.as_ref().map(|(_, _, p)| &**p);
        self.outcome.as_ref().map_or_else(Vec::new, |o| files_now(o, plan, self.moved()))
    }

    fn moved(&self) -> Option<&shelve::Moved> {
        self.shelved.as_ref().and_then(|s| s.as_ref().ok())
    }

    /// Puts the album into the artist's folder, on a thread.
    pub fn shelve(&mut self, ctx: &egui::Context, releaser: crate::audio::Releaser) {
        let (Some(shelf), Some((.., album))) = (self.shelf.clone(), self.album_now()) else {
            return;
        };
        if self.shelving.is_some() {
            return;
        }
        let files = self.files();
        let journal = self.outcome.as_ref().and_then(|o| o.journal.clone());
        let progress = Arc::new(shelve::Progress::default());
        let (tx, rx) = channel();
        let shared = progress.clone();
        let ctx = ctx.clone();
        let spawned = std::thread::Builder::new().name("shelve".into()).spawn(move || {
            let held = releaser.hold(files);
            let done = shelve::put(&album, &shelf.folder, &shared);
            drop(held);
            if let (Ok(moved), Some(journal)) = (&done, journal) {
                prepare::note_moved(&journal, &moved.from, &moved.to);
            }
            let _ = tx.send(done);
            ctx.request_repaint();
        });
        match spawned {
            Ok(thread) => {
                self.shelved = None;
                self.shelving = Some(Shelving { progress, answer: rx, thread: Some(thread) });
            }
            Err(e) => log::error!("cannot start the thread that moves the album: {e}"),
        }
    }

    /// What came of the move: each file, where it was and where it is.
    fn take_shelved(&mut self, done: Result<shelve::Moved, String>) -> Vec<(PathBuf, PathBuf)> {
        let before = self.files();
        self.shelved = Some(done);
        if self.moved().is_none() {
            return Vec::new();
        }
        before.into_iter().zip(self.files()).collect()
    }

    /// The program ends: a preparation under way is waited for (cut
    /// short between a file's two renames, it left a `.metalamp-tmp`
    /// name), and what it did given back. A move to another drive is
    /// cancelled, the album left where it was, unless it is past that.
    pub fn finish(&mut self) -> Option<Outcome> {
        if let Some(mut shelving) = self.shelving.take() {
            log::info!("the program ends: waiting for the album's move");
            shelving.progress.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
            if let Some(thread) = shelving.thread.take() {
                let _ = thread.join();
            }
            let moved = self.take_shelved(shelving.answer.try_recv().ok()?);
            return Some(Outcome { moved, ..Default::default() });
        }
        let mut applying = self.applying.take()?;
        log::info!("the program ends: waiting for the album's preparation");
        if let Some(thread) = applying.thread.take() {
            let _ = thread.join();
        }
        applying.answer.try_recv().ok()
    }

    pub fn show(&mut self, ctx: &egui::Context, settings: &mut Settings) -> Shown {
        let mut shown = Shown::default();
        if let Some(rx) = &self.reading
            && let Ok(source) = rx.try_recv()
        {
            self.take_source(source);
        }
        self.thumbs.poll(ctx);
        if let Some(applying) = &self.applying {
            if let Ok(outcome) = applying.answer.try_recv() {
                shown.done = Some(outcome.clone());
                self.outcome = Some(Arc::new(outcome));
                self.applying = None;
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
            }
        }
        if let Some(shelving) = &self.shelving {
            if let Ok(done) = shelving.answer.try_recv() {
                self.shelving = None;
                shown.shelved = self.take_shelved(done);
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
            }
        }
        if !self.open {
            return shown;
        }
        if settings.prepare_presets.is_empty() {
            settings.prepare_presets = prepare::first_presets();
            shown.changed = true;
        }
        // A preset keeping the words by default of before gets today's.
        for preset in &mut settings.prepare_presets {
            if preset.profile.editions == prepare::EDITIONS_BEFORE {
                preset.profile.editions = prepare::EDITIONS.to_owned();
                shown.changed = true;
            }
        }
        if !settings.prepare_presets.iter().any(|p| p.name == settings.prepare_preset) {
            settings.prepare_preset = settings.prepare_presets[0].name.clone();
            shown.changed = true;
        }
        let profile = profile_in_use(settings);
        if let Some(source) = &self.source
            && self.outcome.is_none()
            && self
                .plan
                .as_ref()
                .is_none_or(|(p, t, _)| *p != profile || *t != self.this)
        {
            let made = &mut self.made;
            let mut make = |i: usize, side: Option<u32>| {
                made.entry((i, side))
                    .or_insert_with(|| prepare::make_cover(&source.candidates[i].bytes, side))
                    .clone()
            };
            let plan = prepare::plan(source, &profile, &self.this, &mut make);
            self.plan = Some((profile, self.this.clone(), Arc::new(plan)));
        }

        let busy = self.applying.is_some() || self.shelving.is_some();
        let mut close = false;
        let modal = egui::Modal::new(egui::Id::new("prepare_album"))
            .frame(
                egui::Frame::window(&ctx.style_of(egui::Theme::Dark))
                    .fill(palette::panel_bg())
                    .inner_margin(egui::Margin::same(18))
                    .corner_radius(10.0),
            )
            .show(ctx, |ui| {
                round_widgets(ui);
                // 12 points around the frame, whose own margin is 18: with 12
                // in all, the frame ran past a small program window's sides.
                let size = super::modal_size(ctx, SIZE, 12.0 + 18.0);
                ui.set_width(size.x);
                ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
                let top = ui.cursor().top();
                // What is left for the table (or the report) over the buttons.
                let left = |ui: &Ui| (top + size.y - FOOT - ui.cursor().top()).max(120.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(tr!("Prepare the album", "Подготовка альбома"))
                            .size(20.0)
                            .strong()
                            .color(palette::text_bright()),
                    );
                    // Done, the album is named under it as it is now.
                    if self.outcome.is_none() {
                        ui.add(
                            egui::Label::new(RichText::new(&self.title).size(font::HEAD).color(palette::text_weak()))
                                .truncate(),
                        );
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if !busy {
                            close |= super::close_cross(ui);
                        }
                    });
                });
                if let Some(outcome) = self.outcome.clone() {
                    ui.add_space(4.0);
                    let height = left(ui);
                    match self.report(ui, &outcome, height) {
                        Some(Act::Play) => {
                            shown.play = self.files();
                            close = true;
                        }
                        Some(Act::Shelve) => shown.shelve = true,
                        None => {}
                    }
                } else {
                    if size.y >= HINT {
                        let hint = tr!(
                            "Check the album's fields and cover, look at what will change, and click Apply. Until then no file is touched.",
                            "Проверьте поля и обложку альбома, посмотрите, что изменится, и нажмите «Применить». До этого файлы не меняются."
                        );
                        ui.add(egui::Label::new(RichText::new(hint).size(font::NOTE).color(palette::text_weak())).truncate());
                    }
                    ui.add_space(2.0);
                    ui.spacing_mut().interact_size.y = LINE;
                    ui.add_enabled_ui(!busy, |ui| {
                        shown.changed |= self.preset_row(ui, settings);
                        self.album_card(ui);
                    });
                    ui.add_space(2.0);
                    self.table_head(ui);
                    ui.spacing_mut().interact_size.y = 18.0;
                    let height = left(ui);
                    match (&self.plan, &self.source) {
                        (Some((profile, _, plan)), Some(source)) => {
                            let covers = Covers {
                                source,
                                thumbs: &mut self.thumbs,
                                touches: touches_cover(profile),
                            };
                            ui.add_enabled_ui(!busy, |ui| {
                                if self.by_file {
                                    file_table(ui, plan, height, self.only_changes);
                                } else {
                                    album_table(ui, plan, covers, height, &mut self.this.extras_kept);
                                }
                            });
                        }
                        _ => {
                            ui.allocate_ui(vec2(ui.available_width(), height), |ui| {
                                ui.set_min_height(height);
                                ui.horizontal(|ui| {
                                    ui.spinner();
                                    ui.label(tr!("Reading the tags…", "Чтение тегов…"));
                                });
                            });
                        }
                    }
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    // The words on the left up to the buttons, cut with "…"
                    // (whole in the tooltip): a long summary ran under them.
                    let words = (ui.available_width() - BUTTONS).max(80.0);
                    ui.allocate_ui_with_layout(vec2(words, 20.0), Layout::left_to_right(Align::Center), |ui| {
                        ui.set_width(words);
                        if let Some(applying) = &self.applying {
                            ui.spinner();
                            let (step, done) = applying.progress.now();
                            let total = step.of(&applying.plan);
                            let done = done.min(total);
                            ui.label(tr!(
                                format!("{}… {done} of {total}", step.label()),
                                format!("{}… {done} из {total}", step.label())
                            ));
                        } else if let Some(shelving) = &self.shelving {
                            use std::sync::atomic::Ordering::Relaxed;
                            ui.spinner();
                            let mb = |n: u64| n.div_ceil(1 << 20);
                            let total = mb(shelving.progress.total.load(Relaxed));
                            let done = mb(shelving.progress.done.load(Relaxed));
                            ui.label(if total == 0 {
                                tr!("Moving the folder…", "Перенос папки…").to_owned()
                            } else {
                                tr!(
                                    format!("Copying… {done} of {total} MB"),
                                    format!("Копирование… {done} из {total} МБ")
                                )
                            });
                        } else if self.outcome.is_none()
                            && let Some((_, _, plan)) = &self.plan
                        {
                            ui.add(egui::Label::new(RichText::new(summary(plan)).color(palette::text_weak())).truncate());
                        }
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if self.outcome.is_some() {
                            // The report stays until the folder is chosen.
                            let another = tr!("Prepare another album…", "Подготовить ещё альбом…");
                            shown.another = super::main_button(ui, !busy, another, 110.0).clicked();
                            let word = if busy { tr!("Cancel", "Отмена") } else { tr!("Close", "Закрыть") };
                            if ui.add(egui::Button::new(word).min_size(vec2(90.0, 0.0))).clicked() {
                                match &self.shelving {
                                    Some(s) => s.progress.cancel.store(true, std::sync::atomic::Ordering::Relaxed),
                                    None => close = true,
                                }
                            }
                        } else {
                            let ready = !busy && self.plan.as_ref().is_some_and(|(_, _, p)| !p.is_empty());
                            if super::main_button(ui, ready, tr!("Apply", "Применить"), 110.0).clicked() {
                                self.start_asked = true;
                            }
                            close |= ui
                                .add_enabled(
                                    !busy,
                                    egui::Button::new(tr!("Cancel", "Отмена")).min_size(vec2(90.0, 0.0)),
                                )
                                .clicked();
                        }
                    });
                });
            });
        let sample = self.plan.as_ref().map(|(_, _, p)| p.clone());
        shown.changed |= self.editor.show(ctx, settings, sample.as_deref());
        if self.picking && !busy {
            self.cover_picker(ctx);
        }
        if !busy
            && !self.editor.open
            && !self.picking
            && !self.covered
            && modal.is_top_modal
            && !modal.any_popup_open
            && ctx.memory(|m| m.focused().is_none())
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape))
        {
            close = true;
        }
        if close && !busy {
            self.open = false;
            self.editor.open = false;
            self.editor.name = None;
            self.editor.was = None;
            self.source = None;
            self.plan = None;
            self.made.clear();
            self.picking = false;
            self.find_cover = None;
            self.shelf = None;
            self.shelved = None;
            self.thumbs = Thumbs::default();
        }
        shown
    }

    /// The preset in use, and the button to edit them; true when another
    /// was chosen.
    fn preset_row(&mut self, ui: &mut Ui, settings: &mut Settings) -> bool {
        let mut changed = false;
        ui.horizontal(|ui| {
            ui.add_space(CARD);
            row_name(ui, tr!("Preset", "Пресет"));
            egui::ComboBox::from_id_salt("prepare_preset")
                .width(220.0)
                .selected_text(settings.prepare_preset.clone())
                .show_level(ui, |ui| {
                    for preset in &settings.prepare_presets {
                        if ui
                            .selectable_label(settings.prepare_preset == preset.name, &preset.name)
                            .clicked()
                        {
                            settings.prepare_preset.clone_from(&preset.name);
                            changed = true;
                        }
                    }
                });
            if ui.button(tr!("Edit the presets…", "Настроить пресеты…")).clicked() {
                self.editor.open = true;
            }
            let what = tr!(
                "The rules for the tags, the cover and the names",
                "Правила для тегов, обложки и имён"
            );
            ui.add(egui::Label::new(RichText::new(what).size(font::NOTE).color(palette::text_weak())).truncate());
        });
        changed
    }

    /// The line over the table: the album's changes gathered, or each
    /// file's.
    fn table_head(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.add_space(CARD);
            ui.label(
                RichText::new(tr!("What will change", "Что изменится"))
                    .size(font::HEAD)
                    .strong()
                    .color(palette::text_bright()),
            );
            ui.add_space(8.0);
            let n = self.source.as_ref().map_or(0, |s| s.files.len());
            for (by_file, name) in [
                (false, tr!("In short", "Кратко").to_owned()),
                (true, tr!(format!("By file ({n})"), format!("По файлам ({n})"))),
            ] {
                if ui.selectable_label(self.by_file == by_file, name).clicked() {
                    self.by_file = by_file;
                }
            }
            if self.by_file {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.checkbox(
                        &mut self.only_changes,
                        tr!("Only the files that change", "Только изменяемые файлы"),
                    );
                });
            }
        });
    }

    /// The album: its cover, and beside it the fields that go into every
    /// file, all of one kind (`own_field`), and the cover's line; under
    /// them, folded, the fields read from the names.
    fn album_card(&mut self, ui: &mut Ui) {
        egui::Frame::new()
            .fill(palette::card_bg())
            .corner_radius(6.0)
            .inner_margin(egui::Margin::symmetric(CARD as i8, 8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_top(|ui| {
                    self.cover_picture(ui);
                    ui.add_space(8.0);
                    ui.vertical(|ui| {
                        self.album_fields(ui);
                        self.cover_line(ui);
                    });
                });
                self.names_part(ui);
            });
    }

    /// The cover the album will have, larger in its tooltip.
    fn cover_picture(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let made = self.plan.as_ref().and_then(|(.., p)| p.cover.as_ref()).map(|c| c.made.data.clone());
        // The preset leaves the covers alone: the tags' one.
        let bytes = made.or_else(|| {
            let mut all = self.source.as_ref()?.candidates.iter();
            all.find(|c| c.kind == Kind::Tag).map(|c| c.bytes.clone())
        });
        let pic = bytes.map_or(Pic::None, |b| self.thumbs.of_bytes(&ctx, &b));
        let (rect, resp) = ui.allocate_exact_size(vec2(COVER, COVER), egui::Sense::hover());
        if matches!(pic, Pic::None) {
            super::no_cover(ui.painter(), rect, 4.0);
        } else {
            paint_pic(ui.painter(), rect, &pic);
        }
        larger(resp, &pic);
    }

    /// What was done: the album as it is now (`report_head`), a card of
    /// what each step did, the errors in a card of their own, the files by
    /// their new names and the old, the journal. What was clicked.
    fn report(&mut self, ui: &mut Ui, outcome: &Outcome, height: f32) -> Option<Act> {
        let plan = self.plan.as_ref().map(|(_, _, p)| p.clone());
        egui::ScrollArea::vertical()
            .id_salt("prepare_report")
            .max_height(height)
            .min_scrolled_height(height)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let act = self.report_head(ui, outcome, plan.as_deref());
                let shelved = match (&self.shelved, &self.shelf) {
                    (Some(Ok(moved)), _) => Some((moved.to.display().to_string(), moved_words(moved))),
                    (Some(Err(e)), Some(shelf)) => Some((
                        shelf.folder.display().to_string(),
                        tr!(format!("the album is not moved: {e}"), format!("альбом не переложен: {e}")),
                    )),
                    (_, Some(shelf)) => Some((shelf.folder.display().to_string(), shelf_words(shelf))),
                    _ => None,
                };
                report_body(ui, outcome, plan.as_deref(), shelved);
                act
            })
            .inner
    }

    /// The report's head: the cover, the mark, the album and what to do
    /// with it. What was clicked.
    fn report_head(&mut self, ui: &mut Ui, outcome: &Outcome, plan: Option<&Plan>) -> Option<Act> {
        let mut act = None;
        let busy = self.shelving.is_some();
        egui::Frame::new()
            .fill(palette::card_bg())
            .corner_radius(6.0)
            .inner_margin(egui::Margin::symmetric(CARD as i8, 8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_top(|ui| {
                    self.cover_picture(ui);
                    ui.add_space(8.0);
                    ui.vertical(|ui| {
                        ui.set_min_height(COVER);
                        let errors = outcome.errors.len();
                        let (icon, colour, said) = if errors > 0 {
                            let said = tr!(
                                format!("Done, with errors: {errors}; the rest is done"),
                                format!("Готово, но с ошибками: {errors}; остальное сделано")
                            );
                            (Icon::Close, palette::error(), said)
                        } else {
                            let said = tr!("The album is prepared", "Альбом подготовлен");
                            (Icon::Check, palette::accent(), said.to_owned())
                        };
                        ui.horizontal(|ui| {
                            let (rect, _) = ui.allocate_exact_size(vec2(18.0, 18.0), egui::Sense::hover());
                            let stroke = egui::Stroke::new(1.5, colour);
                            ui.painter().circle_stroke(rect.center(), 8.5, stroke);
                            icons::paint(ui.painter(), icon, rect.center(), 10.0, colour, palette::card_bg());
                            ui.add(egui::Label::new(RichText::new(said).color(colour)).truncate());
                        });
                        let album = plan.map(|p| p.album.as_str()).filter(|a| !a.is_empty());
                        let album = RichText::new(album.unwrap_or(&self.title)).size(20.0).strong();
                        ui.add(egui::Label::new(album.color(palette::text_bright())).truncate());
                        if let Some(plan) = plan {
                            if !plan.album_artist.is_empty() {
                                ui.add(egui::Label::new(&plan.album_artist).truncate());
                            }
                            let n = plan.files.len();
                            let files = tr!(
                                format!("{n} {}", files_word(n)),
                                format!("{n} {}", crate::i18n::ru_plural(n as u64, "файл", "файла", "файлов"))
                            );
                            let facts: Vec<&str> = [&plan.year, &plan.genre.1, &files]
                                .into_iter()
                                .map(String::as_str)
                                .filter(|f| !f.is_empty())
                                .collect();
                            let facts = RichText::new(facts.join(" · ")).color(palette::text_weak());
                            ui.add(egui::Label::new(facts).truncate());
                        }
                        ui.add_space(2.0);
                        ui.horizontal_wrapped(|ui| {
                            if busy {
                                ui.disable();
                            }
                            if ui.button(tr!("Listen", "Слушать")).clicked() {
                                act = Some(Act::Play);
                            }
                            if let Some(shelf) = &self.shelf
                                && self.moved().is_none()
                                && ui
                                    .button(tr!("Move to the artist's folder", "Переложить в папку группы"))
                                    .on_hover_text(shelf.folder.display().to_string())
                                    .clicked()
                            {
                                act = Some(Act::Shelve);
                            }
                            let folder = match self.moved() {
                                Some(moved) => Some(moved.to.as_path()),
                                None => plan.map(|p| folder_now(outcome, p)),
                            };
                            if let Some(folder) = folder
                                && ui
                                    .button(tr!("Open the folder", "Открыть папку"))
                                    .on_hover_text(folder.display().to_string())
                                    .clicked()
                            {
                                crate::win::shell_open(folder);
                            }
                        });
                    });
                });
            });
        act
    }

    /// As if the album had been prepared, no file touched (the pictures of
    /// `app/frames.rs` and the tests): `wrong`, with an error.
    #[cfg(test)]
    pub fn pretend(&mut self, wrong: bool) {
        let settings = Settings { prepare_presets: prepare::first_presets(), ..Settings::default() };
        let source = self.source.as_ref().expect("the files read");
        let profile = settings.prepare_presets[0].profile.clone();
        let plan = prepare::plan(source, &profile, &self.this, &mut |i, side| {
            prepare::make_cover(&source.candidates[i].bytes, side)
        });
        let folder = plan.new_folder.clone().unwrap_or_else(|| plan.folder.clone());
        let named = |f: &prepare::FilePlan| match &f.rename {
            Some(name) => name.clone(),
            None => f.path.file_name().unwrap_or_default().into(),
        };
        let mut outcome = Outcome {
            written: plan.files.len(),
            moved: plan.files.iter().map(|f| (f.path.clone(), folder.join(named(f)))).collect(),
            folder: plan.new_folder.clone().map(|new| (plan.folder.clone(), new)),
            cover_file: plan.cover_file.is_some(),
            journal: Some(PathBuf::from("1798727505.json")),
            ..Default::default()
        };
        if wrong {
            outcome.written -= 1;
            let error = "Access is denied. (os error 5)".to_owned();
            outcome.errors.push((plan.files[0].path.clone(), error));
        }
        self.plan = Some((profile, self.this.clone(), Arc::new(plan)));
        self.outcome = Some(Arc::new(outcome));
    }

    /// The album, its artist, year and genre: what most files will have,
    /// and a value typed goes into every file (in the accent, with an
    /// arrow to go back to what the preset makes).
    fn album_fields(&mut self, ui: &mut Ui) {
        // Shown while the tags are read too, empty, so the window does not
        // jump when they come.
        let plan = self.plan.as_ref().map(|(_, _, p)| p.clone());
        let planned = |f: fn(&Plan) -> &String| plan.as_deref().map(f).cloned().unwrap_or_default();
        let own = |ui: &mut Ui, this: &mut ThisAlbum, key: edit::Key, planned: String, width: f32| {
            let Some(slot) = this.own_mut(key) else { return };
            let typed = slot.is_some();
            if let Some(new) = own_field(ui, slot.clone().unwrap_or(planned), typed, width) {
                *slot = Some(new);
            }
            if way_back(ui, typed) {
                *slot = None;
            }
        };
        // What a line has beside its name and the way back.
        let room = |ui: &Ui| (ui.available_width() - BACK).max(60.0);
        for (key, planned) in [
            (edit::Key::Album, planned(|p| &p.album)),
            (edit::Key::AlbumArtist, planned(|p| &p.album_artist)),
        ] {
            ui.horizontal(|ui| {
                row_name(ui, key.label());
                let width = room(ui);
                own(ui, &mut self.this, key, planned, width);
            });
        }
        ui.horizontal(|ui| {
            row_name(ui, edit::Key::Year.label());
            own(ui, &mut self.this, edit::Key::Year, planned(|p| &p.year), 56.0);
            ui.label(edit::Key::Genre.label());
            let choose = tr!("Choose…", "Выбрать…");
            let words = egui::WidgetText::from(choose);
            let words = words.into_galley(ui, None, f32::INFINITY, egui::TextStyle::Button).size().x;
            let button = words + 2.0 * ui.spacing().button_padding.x + ui.spacing().item_spacing.x;
            let width = (room(ui) - button).max(60.0);
            let (text, typed) = match &self.this.genre {
                GenreChoice::Own(g) => (g.clone(), true),
                GenreChoice::Keep => (planned(|p| &p.genre.1), true),
                GenreChoice::Preset => (planned(|p| &p.genre.1), false),
            };
            let new = own_field(ui, text.clone(), typed, width);
            let picked = self.genre_menu(ui, choose, &text);
            if way_back(ui, typed) {
                self.this.genre = GenreChoice::Preset;
            } else if let Some(genre) = picked.or(new.map(GenreChoice::Own)) {
                self.this.genre = genre;
            }
        });
    }

    /// The library's genres to choose from, those like the field's first,
    /// and the files' own left as they are.
    fn genre_menu(&self, ui: &mut Ui, label: &str, text: &str) -> Option<GenreChoice> {
        let empty = Vec::new();
        let genres = self.source.as_ref().map_or(&empty, |s| &s.known.genres);
        let mut chosen = None;
        ui.menu_button(label, |ui| {
            ui.set_min_width(240.0);
            let keep = self.this.genre == GenreChoice::Keep;
            if ui
                .selectable_label(keep, tr!("Leave the files' genres as they are", "Оставить жанры файлов как есть"))
                .clicked()
            {
                chosen = Some(GenreChoice::Keep);
                ui.close();
            }
            ui.separator();
            // The genres like what the field holds (each of its parts:
            // "Acoustic / Melodic Modern Metal" is two), then all of
            // them: the whole text matched none, and the menu was empty.
            let parts: Vec<String> = text
                .split([';', ',', '/', '|'])
                .map(|p| p.trim().to_lowercase())
                .filter(|p| !p.is_empty())
                .collect();
            let like: Vec<&String> = genres
                .iter()
                .filter(|g| {
                    let g = g.to_lowercase();
                    parts.iter().any(|p| g.contains(p.as_str()) || p.contains(g.as_str()))
                })
                .collect();
            egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                let mut item = |ui: &mut Ui, g: &String| {
                    if ui.button(g).clicked() {
                        chosen = Some(GenreChoice::Own(g.clone()));
                        ui.close();
                    }
                };
                let heading = |ui: &mut Ui, text: &str| {
                    ui.label(RichText::new(text).size(font::NOTE).color(palette::text_weak()));
                };
                if !like.is_empty() {
                    heading(ui, tr!("Like the field", "Похожие"));
                    for g in &like {
                        item(ui, g);
                    }
                    ui.separator();
                    heading(ui, tr!("All the genres", "Все жанры"));
                }
                for g in genres {
                    item(ui, g);
                }
            });
        })
        .response
        .on_hover_text(tr!("The library's genres", "Жанры библиотеки"));
        chosen
    }

    /// The cover's line: another chosen among the album's pictures or
    /// looked for on the internet, the way back to the preset's, and which
    /// it is.
    fn cover_line(&mut self, ui: &mut Ui) {
        let plan = self.plan.as_ref().map(|(profile, _, plan)| (touches_cover(profile), plan.clone()));
        let source = self.source.clone();
        ui.horizontal(|ui| {
            row_name(ui, tr!("Cover", "Обложка"));
            let touches = plan.as_ref().is_some_and(|(t, _)| *t);
            let offered = source
                .as_ref()
                .is_some_and(|s| !s.candidates.is_empty() || !s.nested.is_empty());
            // Said when the plan is there, not while the tags are read.
            let off = |resp: egui::Response, why: &str| match &plan {
                Some(_) => resp.on_disabled_hover_text(why),
                None => resp,
            };
            let left_alone = tr!(
                "The preset leaves both the tags' covers and the cover's file as they are",
                "Пресет не трогает ни обложки в тегах, ни файл обложки"
            );
            let choose = ui
                .add_enabled(touches && offered, egui::Button::new(tr!("Choose…", "Выбрать…")))
                .on_hover_text(tr!(
                    "Among the pictures of the folder, its subfolders and the tags",
                    "Среди картинок папки, её подпапок и тегов"
                ));
            let none = tr!("The folder and the tags hold no pictures", "В папке и тегах нет картинок");
            if off(choose, if touches { none } else { left_alone }).clicked() {
                self.picking = true;
            }
            let find = ui
                .add_enabled(touches, egui::Button::new(find_label()))
                .on_hover_text(tr!("On iTunes and Deezer", "В iTunes и Deezer"));
            if off(find, left_alone).clicked() {
                self.find_cover = self.cover_target();
            }
            let (Some((_, plan)), Some(source)) = (&plan, &source) else { return };
            if plan.cover_chosen
                && super::settings::tool(
                    ui,
                    tr!("Back to the cover the preset takes", "Вернуть обложку, которую выбирает пресет"),
                    true,
                    Icon::RotateLeft,
                )
                .clicked()
            {
                self.this.cover = None;
            }
            let text = match &plan.cover {
                _ if !touches => RichText::new(tr!("left as it is", "не меняется")).color(palette::text_weak()),
                None => RichText::new(tr!("not found", "не найдена")).color(palette::error()),
                Some(c) => {
                    let from = format!("{}, {}×{}", cover_from(source, c), c.size.0, c.size.1);
                    let colour = if plan.cover_chosen { palette::accent() } else { palette::text_weak() };
                    RichText::new(from).color(colour)
                }
            };
            ui.add(egui::Label::new(text).truncate());
        });
    }

    /// What a cover is looked for by: the album and its artist as the
    /// files will have them.
    fn cover_target(&self) -> Option<super::cover_search::Target> {
        let (.., plan) = self.plan.as_ref()?;
        let source = self.source.as_ref()?;
        let text = |typed: &Option<String>, planned: &String| {
            let typed = typed.as_deref().map(str::trim).filter(|t| !t.is_empty());
            typed.unwrap_or(planned).to_owned()
        };
        let mut artist = text(&self.this.album_artist, &plan.album_artist);
        if artist.is_empty() {
            let mut tags = source.files.iter().filter_map(|f| f.tag.as_ref().ok());
            artist = tags
                .find_map(|t| Some(t.main[edit::Key::Artist as usize].trim()).filter(|a| !a.is_empty()))
                .unwrap_or_default()
                .to_owned();
        }
        Some(super::cover_search::Target {
            paths: source.files.iter().map(|f| f.path.clone()).collect(),
            query: crate::library::cover_search::Query {
                artist,
                album: text(&self.this.album, &plan.album),
            },
            goes: super::cover_search::Goes::Prepare,
        })
    }

    /// The picture taken in the window `find_cover` asked for: the album's
    /// cover this time.
    pub fn cover_found(&mut self, bytes: Arc<Vec<u8>>) {
        let Some(source) = &mut self.source else { return };
        let found = prepare::found_candidate(bytes);
        if found.size.is_none() {
            return;
        }
        self.this.cover = Some(found.from.clone());
        if !source.candidates.iter().any(|c| c.from == found.from) {
            Arc::make_mut(source).candidates.push(found);
        }
        self.picking = false;
        self.pick_error = None;
    }

    /// The fields read from the names of the files and the folder, folded
    /// under a line that says what was read: they are needed seldom.
    fn names_part(&mut self, ui: &mut Ui) {
        let id = egui::Id::new("prepare_names");
        let state = |ui: &Ui| {
            egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, false)
        };
        let status = self.plan.as_ref().map(|(.., plan)| names_status(plan));
        let (_, clicked, _) = state(ui)
            .show_header(ui, |ui| {
                let resp = ui
                    .add(
                        egui::Label::new(tr!("Fields from the names", "Поля из имён файлов и папки"))
                            .sense(egui::Sense::click()),
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text(tr!(
                        "Empty fields can be read from the names of the files and the folder by masks",
                        "Пустые поля можно взять из имён файлов и папки по маскам"
                    ));
                if let Some((text, colour)) = status {
                    ui.add(egui::Label::new(RichText::new(text).size(font::NOTE).color(colour)).truncate());
                }
                resp.clicked()
            })
            .body(|ui| {
                self.mask_row(ui, false);
                self.mask_row(ui, true);
            });
        if clicked.inner {
            let mut state = state(ui);
            state.toggle(ui);
            state.store(ui.ctx());
        }
    }

    /// The masks the files' names (or the folder's) are read by this time:
    /// the preset's, none, or one's own; then what they read.
    fn mask_row(&mut self, ui: &mut Ui, folder: bool) {
        let (choice, own) = if folder {
            (&mut self.this.folder_mask, &mut self.own_folder_mask)
        } else {
            (&mut self.this.file_mask, &mut self.own_file_mask)
        };
        let plan = self.plan.as_ref().map(|(_, _, p)| p.clone());
        ui.horizontal(|ui| {
            let label = if folder {
                tr!("Folder's name", "Из имени папки")
            } else {
                tr!("Files' names", "Из имён файлов")
            };
            row_name(ui, label).on_hover_text(tr!(
                "Fields read from the names by masks (the preset's tab \"From the names\")",
                "Поля берутся из имён по маскам (вкладка «Поля из имён» пресета)"
            ));
            let mode = match choice {
                MaskChoice::Preset => 0,
                MaskChoice::Off => 1,
                MaskChoice::Own(_) => 2,
            };
            if ui.selectable_label(mode == 0, tr!("By the preset", "По пресету")).clicked() {
                *choice = MaskChoice::Preset;
            }
            if ui.selectable_label(mode == 1, tr!("Not read", "Не брать")).clicked() {
                *choice = MaskChoice::Off;
            }
            if ui.selectable_label(mode == 2, tr!("Own mask", "Своя маска")).clicked() {
                if own.is_empty() {
                    let used = plan.as_ref().and_then(|p| {
                        if folder {
                            p.folder_mask.clone()
                        } else {
                            p.file_masks.first().map(|(m, _)| m.clone())
                        }
                    });
                    *own = used.unwrap_or_else(|| {
                        if folder { prepare::FOLDER_MASKS[0] } else { prepare::FILE_MASKS[0] }.to_owned()
                    });
                }
                *choice = MaskChoice::Own(own.clone());
            }
            if mode == 2 {
                let field = ui.add(egui::TextEdit::singleline(own).desired_width(220.0));
                // Only what is typed or added sets the mask: a click on the
                // other two in this frame stands.
                let added = mask_fields_menu(ui, own);
                if field.changed() || added {
                    *choice = MaskChoice::Own(own.clone());
                }
            }
            if let Some(plan) = &plan {
                let (text, colour) = mask_status(plan, folder);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add(egui::Label::new(RichText::new(text).color(colour)).truncate());
                });
            }
        });
    }
}

/// The margin of the cards at the sides; what is outside them lines up
/// with what is in them.
const CARD: f32 = 10.0;

/// The room a field's way back takes, with the field's own margins.
const BACK: f32 = super::settings::TOOL + 8.0 + 8.0;

/// The preset changes the tags' covers or the cover's file.
fn touches_cover(profile: &Profile) -> bool {
    profile.tag_cover != TagCover::Keep || profile.cover_file != CoverFile::Keep
}

/// The button that looks for a cover on the internet.
fn find_label() -> &'static str {
    tr!("Find on the internet…", "Найти в интернете…")
}

/// Where the album's cover is from.
fn cover_from(source: &Source, cover: &prepare::CoverPlan) -> String {
    match cover.kind {
        Kind::Tag => tr!("from the tags", "из тегов").to_owned(),
        Kind::Found => tr!("from the internet", "из интернета").to_owned(),
        Kind::Picture => shown_path(&source.folder, &cover.from),
    }
}

/// A field of the album: `text` as it will be, in the accent when it is
/// `typed` here over what the preset makes (`way_back` goes back to that).
/// What was typed in this frame.
fn own_field(ui: &mut Ui, mut text: String, typed: bool, width: f32) -> Option<String> {
    let mut field = egui::TextEdit::singleline(&mut text).desired_width(width);
    if typed {
        field = field.text_color(palette::accent());
    }
    let resp = ui.add(field).on_hover_text(tr!(
        "What most files will have; a value typed goes into every file",
        "Что будет у большинства файлов; введённое значение ставится во все файлы"
    ));
    resp.changed().then_some(text)
}

/// The arrow back to what the preset makes, at the end of a field's line
/// while something is `typed` there; its place is kept, so that the line
/// does not move as it comes. True when it was clicked.
fn way_back(ui: &mut Ui, typed: bool) -> bool {
    if typed {
        let back = tr!("As the preset makes it", "Как получается по пресету");
        super::settings::tool(ui, back, true, Icon::RotateLeft).clicked()
    } else {
        ui.allocate_exact_size(vec2(super::settings::TOOL, 24.0), egui::Sense::hover());
        false
    }
}

/// What was read from the names, in the line their part is folded under.
fn names_status(plan: &Plan) -> (String, egui::Color32) {
    let mut files: Vec<&str> = Vec::new();
    for key in edit::Key::ALL {
        if plan.files.iter().any(|f| f.from_name.contains(&key)) {
            files.push(key.label());
        }
    }
    let folder: Vec<&str> = plan.from_folder.iter().map(|k| k.label()).collect();
    let mut said = Vec::new();
    if !files.is_empty() {
        let names = files.join(", ");
        said.push(tr!(format!("from the files: {names}"), format!("из имён файлов: {names}")));
    }
    if !folder.is_empty() {
        let names = folder.join(", ");
        said.push(tr!(format!("from the folder: {names}"), format!("из имени папки: {names}")));
    }
    if !said.is_empty() {
        return (said.join("; "), palette::accent());
    }
    let text = if !plan.file_masks_tried && !plan.folder_masks_tried {
        tr!("not read", "не берутся")
    } else if plan.file_masks.is_empty() && plan.folder_mask.is_none() {
        tr!("nothing read: no mask fits the names", "ничего не взято: имена не подходят под маски")
    } else {
        tr!("not needed: the fields are filled", "не понадобились: поля уже заполнены")
    };
    (text.to_owned(), palette::text_weak())
}

/// A row's name, `ROW_NAME` wide.
fn row_name(ui: &mut Ui, text: &str) -> egui::Response {
    ui.allocate_ui_with_layout(vec2(ROW_NAME, 20.0), Layout::left_to_right(Align::Center), |ui| {
        ui.set_min_width(ROW_NAME);
        ui.label(text)
    })
    .inner
}

/// The "+" menu of a mask's fields; true when one was added.
fn mask_fields_menu(ui: &mut Ui, text: &mut String) -> bool {
    let mut added = false;
    ui.menu_button("+", |ui| {
        for field in prepare::MASK_FIELDS {
            let name = crate::player::title_format::field_label(field).unwrap_or(tr!("Skip a part", "Пропустить часть"));
            if ui.button(format!("{name}  %{field}%")).clicked() {
                text.push_str(&format!("%{field}%"));
                added = true;
                ui.close();
            }
        }
    })
    .response
    .on_hover_text(tr!("Add a field", "Добавить поле"));
    added
}

/// What the masks read, as the row of the files' or the folder's names
/// says it.
fn mask_status(plan: &Plan, folder: bool) -> (String, egui::Color32) {
    let weak = palette::text_weak();
    let quoted = |m: &str| prepare::quoted(&[m]);
    if folder {
        if !plan.folder_masks_tried {
            return (tr!("not read", "не читается").to_owned(), weak);
        }
        let Some(mask) = &plan.folder_mask else {
            return (tr!("no mask fits", "ни одна маска не подходит").to_owned(), palette::error());
        };
        if plan.from_folder.is_empty() {
            return (
                tr!(
                    format!("{}: the fields are filled", quoted(mask)),
                    format!("{}: поля уже заполнены", quoted(mask))
                ),
                weak,
            );
        }
        let names: Vec<&str> = plan.from_folder.iter().map(|k| k.label()).collect();
        return (format!("{}: {}", quoted(mask), names.join(", ")), palette::accent());
    }
    if !plan.file_masks_tried {
        return (tr!("not read", "не читаются").to_owned(), weak);
    }
    let read: usize = plan.file_masks.iter().map(|(_, n)| n).sum();
    if read == 0 {
        return (tr!("no mask fits", "ни одна маска не подходит").to_owned(), palette::error());
    }
    let used: Vec<String> = plan
        .file_masks
        .iter()
        .map(|(m, n)| {
            tr!(
                format!("{} ({n} {})", quoted(m), files_word(*n)),
                format!("{} — файлов: {n}", quoted(m))
            )
        })
        .collect();
    let filled = plan.files.iter().filter(|f| !f.from_name.is_empty()).count();
    let mut text = used.join(", ");
    if read < plan.files.len() {
        text.push_str(&tr!(
            format!(", {} fit none", plan.files.len() - read),
            format!(", не подходят: {}", plan.files.len() - read)
        ));
    }
    let colour = if filled > 0 { palette::accent() } else { weak };
    if filled == 0 {
        text.push_str(tr!(" (the fields are filled)", " (поля уже заполнены)"));
    }
    (text, colour)
}

/// Where a field's new value was read from, for its row's tooltip.
fn read_hint(plan: &Plan, f: &prepare::FilePlan, key: edit::Key) -> Option<String> {
    if plan.own.contains(&key) {
        return Some(tr!("Typed for this album", "Задано для этого альбома").to_owned());
    }
    if key == edit::Key::Track && f.numbered {
        return Some(
            tr!(
                "Its place in the order: by the disc, then the file's name",
                "Место по порядку: по диску, затем по имени файла"
            )
            .to_owned(),
        );
    }
    if f.from_name.contains(&key) {
        let mask = f.mask.as_deref().unwrap_or("");
        return Some(tr!(
            format!("Read from the file's name by the mask \"{mask}\""),
            format!("Взято из имени файла по маске «{mask}»")
        ));
    }
    if plan.from_folder.contains(&key) {
        let mask = plan.folder_mask.as_deref().unwrap_or("");
        return Some(tr!(
            format!("Read from the folder's name by the mask \"{mask}\" (where the field was empty)"),
            format!("Взято из имени папки по маске «{mask}» (там, где поле было пустым)")
        ));
    }
    None
}

/// The cover's file's name, as the table says it.
fn cover_file_name(plan: &Plan) -> String {
    plan.cover_file_path
        .as_deref()
        .map_or_else(|| tr!("The cover's file", "Файл обложки").to_owned(), name_of)
}

/// Where the other files go, as the table says it.
fn extras_where(plan: &Plan) -> String {
    match &plan.extras_to {
        Some(sub) => tr!(format!("into the subfolder \"{sub}\""), format!("в подпапку «{sub}»")),
        None => tr!("into the recycle bin", "в корзину").to_owned(),
    }
}

/// The line under the table: what the preset would do.
fn summary(plan: &Plan) -> String {
    if plan.is_empty() {
        return tr!(
            "Nothing to do: the album is as the preset wants it.",
            "Делать нечего: альбом уже такой, как требует пресет."
        )
        .to_owned();
    }
    let mut parts = Vec::new();
    let tags = plan.writes();
    if tags > 0 {
        parts.push(tr!(
            format!("tags ({tags} {})", files_word(tags)),
            format!("теги ({tags} {})", crate::i18n::ru_plural(tags as u64, "файл", "файла", "файлов"))
        ));
    }
    if plan.renames() > 0 {
        parts.push(tr!(format!("files' names ({})", plan.renames()), format!("имена файлов ({})", plan.renames())));
    }
    if plan.new_folder.is_some() {
        parts.push(tr!("the folder's name", "имя папки").to_owned());
    }
    if plan.cover_file.is_some() {
        parts.push(cover_file_name(plan));
    }
    if !plan.extras.is_empty() {
        let n = plan.extras.len();
        parts.push(tr!(
            format!("other files {} ({n})", extras_where(plan)),
            format!("прочие файлы {} ({n})", extras_where(plan))
        ));
    }
    let parts = parts.join(", ");
    tr!(format!("Will change: {parts}"), format!("Изменятся: {parts}"))
}

/// "file" or "files" after a number, in English.
fn files_word(n: usize) -> &'static str {
    if n == 1 { "file" } else { "files" }
}

fn name_of(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string_lossy().into_owned())
}

/// A picture's size and bytes as the table shows them.
fn picture(size: (u32, u32), bytes: usize) -> String {
    format!("{}×{}, {}", size.0, size.1, crate::format::size(bytes as u64))
}

/// The table's columns: the field's name, before, after and, with
/// `files`, how many files the change is of.
fn widths(ui: &Ui, files: bool) -> [f32; 4] {
    let last = if files { FILES } else { 0.0 };
    let rest = ((ui.available_width() - NAME - last - 24.0) / 2.0).max(80.0);
    [NAME, rest, rest, last]
}

/// A row of the table: its three cells, how many files it is of (in the
/// album's table), and a tooltip for its name (the tag's own code of a
/// field removed).
struct Row {
    cells: [RichText; 3],
    files: String,
    hint: Option<String>,
}

impl From<[RichText; 3]> for Row {
    fn from(cells: [RichText; 3]) -> Row {
        Row {
            cells,
            files: String::new(),
            hint: None,
        }
    }
}

/// A row of the table: each cell cut with "…" to its column (whole in
/// the tooltip); its hint the tooltip of the name and the new value.
fn table_row(ui: &mut Ui, widths: [f32; 4], row: Row) {
    let Row { cells: [name, before, after], files, hint } = row;
    let cells = [name, before, after, RichText::new(files).color(palette::text_weak())];
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        for (i, (w, text)) in widths.into_iter().zip(cells).enumerate() {
            if w == 0.0 {
                continue;
            }
            ui.allocate_ui_with_layout(vec2(w, 18.0), Layout::left_to_right(Align::Center), |ui| {
                ui.set_width(w);
                let resp = ui.add(egui::Label::new(text).truncate());
                if i != 1
                    && let Some(hint) = &hint
                {
                    resp.on_hover_text(hint);
                }
            });
        }
    });
}

/// A field of the tag removed: its name in words (the file info's), its
/// value before, "removed" after; the tag's own code as the tooltip.
fn removed_row(item: &Item) -> Row {
    let name = item_name(item);
    let before = if item.value.is_empty() {
        RichText::new(tr!("(empty)", "(пусто)")).color(palette::text_weak())
    } else {
        RichText::new(item.value.replace(['\r', '\n'], " ")).color(palette::text())
    };
    let hint = (name != item.code).then(|| item.code.clone());
    Row {
        cells: [
            RichText::new(name).color(palette::text_weak()),
            before,
            RichText::new(tr!("removed", "удаляется")).color(palette::text_weak()),
        ],
        files: String::new(),
        hint,
    }
}

/// An ID3v2 tag after the first, removed: what it says, each field with its
/// name in the tooltip.
fn old_tag_row(old: &[String; edit::MAIN]) -> Row {
    let said: Vec<(edit::Key, &str)> = edit::Key::ALL
        .iter()
        .map(|k| (*k, old[*k as usize].as_str()))
        .filter(|(_, v)| !v.is_empty())
        .collect();
    let before = if said.is_empty() {
        RichText::new(tr!("(empty)", "(пусто)")).color(palette::text_weak())
    } else {
        let values: Vec<&str> = said.iter().map(|(_, v)| *v).collect();
        RichText::new(values.join(" · ").replace(['\r', '\n'], " ")).color(palette::text())
    };
    let mut hint = tr!(
        "A second ID3v2 tag, left after the file's own by another program",
        "Второй тег ID3v2, оставшийся после основного от другой программы"
    )
    .to_owned();
    for (k, v) in said {
        hint += &format!("\n{}: {v}", k.label());
    }
    Row {
        cells: [
            RichText::new(tr!("Old ID3v2 tag", "Старый тег ID3v2")).color(palette::text_weak()),
            before,
            RichText::new(tr!("removed", "удаляется")).color(palette::text_weak()),
        ],
        files: String::new(),
        hint: Some(hint),
    }
}

/// A tag's item named in words: as the file info names its field, a user
/// text frame by its description.
fn item_name(item: &Item) -> String {
    match (item.key, item.code.split_once(':')) {
        // A comment by its description too (iTunes's `iTunSMPB`…): several
        // were all "Comment", with figures for values.
        (Some(key), Some(("COMM", description))) => {
            format!("{} · {description}", super::info::field_name(key))
        }
        (Some(key), _) => super::info::field_name(key),
        (None, Some(("TXXX" | "WXXX", description))) => description.to_owned(),
        (None, _) if item.part == TagPart::Pictures => tr!(
            format!("Picture: {}", item.code),
            format!("Картинка: {}", item.code)
        ),
        (None, _) => tr!(
            format!("Private data ({})", item.code),
            format!("Служебные данные ({})", item.code)
        ),
    }
}

/// Why the album's title lost its tail: each part cut and the word that
/// named it; none when nothing was cut.
fn cut_hint(plan: &Plan) -> Option<String> {
    if plan.album_cuts.is_empty() {
        return None;
    }
    let parts: Vec<String> = plan
        .album_cuts
        .iter()
        .rev()
        .map(|c| match &c.word {
            Some(w) => tr!(
                format!("{} by the word \"{w}\"", c.part),
                format!("{} — по слову «{w}»", c.part)
            ),
            None => tr!(
                format!("{}: any part in brackets at the end", c.part),
                format!("{} — любая часть в скобках в конце", c.part)
            ),
        })
        .collect();
    Some(tr!(
        format!("Cut from the album's title (the album title without the edition):\n{}", parts.join("\n")),
        format!("Убрано из названия альбома (пункт «Альбом без пометки издания»):\n{}", parts.join("\n"))
    ))
}

/// A changed value: the old one plain, the new one in the accent; a dash
/// for an empty one.
fn change(name: &str, before: &str, after: &str) -> Row {
    let value = |text: &str, colour| {
        if text.is_empty() {
            RichText::new("—").color(palette::text_weak())
        } else {
            RichText::new(text).color(colour)
        }
    };
    Row::from([
        RichText::new(name).color(palette::text_weak()),
        value(before, palette::text()),
        value(after, palette::accent()),
    ])
}

/// A name kept because its template's fields are empty.
fn kept_name(name: &str, now: &str, lacking: &[&str]) -> Row {
    let why = prepare::quoted(lacking);
    Row::from([
        RichText::new(name).color(palette::error()),
        RichText::new(now).color(palette::text()),
        RichText::new(tr!(format!("kept: no {why}"), format!("не меняется: пусто {why}"))).color(palette::error()),
    ])
}

/// A row of what stays as it is.
fn same(name: &str, now: &str) -> Row {
    Row::from([
        RichText::new(name).color(palette::text_weak()),
        RichText::new(now).color(palette::text()),
        RichText::new(tr!("as it is", "без изменений")).color(palette::text_weak()),
    ])
}

/// A group of the table: its heading (a name and a note on the right),
/// then its rows.
fn group(
    ui: &mut Ui,
    heading: &str,
    note: RichText,
    files: bool,
    rows: Vec<Row>,
    more: impl FnOnce(&mut Ui, [f32; 4]),
) {
    egui::Frame::new()
        .fill(palette::card_bg())
        .corner_radius(6.0)
        .inner_margin(egui::Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let note_width = 240.0;
                ui.allocate_ui_with_layout(
                    vec2((ui.available_width() - note_width).max(80.0), 20.0),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        ui.add(
                            egui::Label::new(RichText::new(heading).strong().color(palette::text_bright()))
                                .truncate(),
                        );
                    },
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add(egui::Label::new(note.size(font::NOTE)).truncate());
                });
            });
            if !rows.is_empty() {
                ui.add_space(2.0);
                let w = widths(ui, files);
                for row in rows {
                    table_row(ui, w, row);
                }
            }
            let w = widths(ui, files);
            more(ui, w);
        });
    ui.add_space(4.0);
}

/// What the table's cover rows need beside the plan.
struct Covers<'a> {
    source: &'a Source,
    thumbs: &'a mut Thumbs,
    /// The preset changes the tags' covers or the cover's file.
    touches: bool,
}

/// A change of the tags in all the files it is of.
struct Gathered {
    name: String,
    /// The tag's code of a field removed (two may be named alike).
    code: String,
    /// The values, each once, in the files' order.
    before: Vec<String>,
    /// None: removed.
    after: Option<Vec<String>>,
    files: usize,
    /// The last file counted.
    last: usize,
    hint: Option<String>,
}

/// The changes of the files' tags, each once whatever the number of files
/// it is made in: the fields in their order, then what is removed. Ten
/// files with the same two fields removed were twenty rows to read.
fn gathered(plan: &Plan) -> Vec<Gathered> {
    let mut all: Vec<Gathered> = Vec::new();
    let mut put = |file: usize, name: &str, code: &str, before: &str, after: Option<&str>, hint: Option<String>| {
        let at = all
            .iter()
            .position(|g| g.name == name && g.code == code && g.after.is_some() == after.is_some())
            .unwrap_or_else(|| {
                all.push(Gathered {
                    name: name.to_owned(),
                    code: code.to_owned(),
                    before: Vec::new(),
                    after: after.map(|_| Vec::new()),
                    files: 0,
                    last: usize::MAX,
                    hint,
                });
                all.len() - 1
            });
        let g = &mut all[at];
        let add = |list: &mut Vec<String>, value: &str| {
            if !list.iter().any(|v| v == value) {
                list.push(value.to_owned());
            }
        };
        add(&mut g.before, before);
        if let (Some(list), Some(after)) = (&mut g.after, after) {
            add(list, after);
        }
        if g.last != file {
            g.files += 1;
            g.last = file;
        }
    };
    let files = || plan.files.iter().enumerate().filter(|(_, f)| f.writes());
    for key in edit::Key::ALL {
        for (i, f) in files() {
            for (_, before, after) in f.fields.iter().filter(|(k, ..)| *k == key) {
                put(i, key.label(), "", before, Some(after), field_hint(plan, f, key));
            }
        }
    }
    for (i, f) in files() {
        for item in &f.removed {
            let name = item_name(item);
            let hint = (name != item.code).then(|| item.code.clone());
            put(i, &name, &item.code, &item.value.replace(['\r', '\n'], " "), None, hint);
        }
        if f.other_tags {
            put(i, "ID3v1 / APE", "", tr!("present", "есть"), None, None);
        }
        if !f.old_tags.is_empty() {
            let hint = old_tag_row(&f.old_tags[0]).hint;
            put(i, tr!("Old ID3v2 tag", "Старый тег ID3v2"), "", tr!("present", "есть"), None, hint);
        }
    }
    all
}

/// Values of several files in a cell: the first few, a dash for an empty
/// one.
fn several(values: &[String]) -> String {
    const SOME: usize = 3;
    let mut text = values
        .iter()
        .take(SOME)
        .map(|v| if v.is_empty() { "—" } else { v.as_str() })
        .collect::<Vec<_>>()
        .join(", ");
    if values.len() > SOME {
        text.push_str(", …");
    }
    text
}

/// How many of the album's files a row is of.
fn of_files(n: usize, total: usize) -> String {
    if n == total {
        tr!("all", "все").to_owned()
    } else {
        tr!(format!("{n} of {total}"), format!("{n} из {total}"))
    }
}

impl Gathered {
    fn row(self, total: usize) -> Row {
        let differ = self.before.len() > 1 || self.after.as_ref().is_some_and(|a| a.len() > 1);
        let mut row = match &self.after {
            Some(after) => change(&self.name, &several(&self.before), &several(after)),
            None => {
                let empty = self.before.iter().all(String::is_empty);
                Row::from([
                    RichText::new(&self.name).color(palette::text_weak()),
                    if empty {
                        RichText::new(tr!("(empty)", "(пусто)")).color(palette::text_weak())
                    } else {
                        RichText::new(several(&self.before)).color(palette::text())
                    },
                    RichText::new(tr!("removed", "удаляется")).color(palette::text_weak()),
                ])
            }
        };
        row.files = of_files(self.files, total);
        let differ = differ.then(|| {
            tr!(
                "The files' values differ: each is shown by file",
                "У файлов разные значения: каждое показано на вкладке «По файлам»"
            )
            .to_owned()
        });
        row.hint = match (self.hint, differ) {
            (Some(a), Some(b)) => Some(format!("{a}\n\n{b}")),
            (a, b) => a.or(b),
        };
        row
    }
}

/// What needs a look before Apply, over either table: the plan's warnings.
fn attention_group(ui: &mut Ui, plan: &Plan) {
    if plan.warnings.is_empty() {
        return;
    }
    egui::Frame::new()
        .fill(palette::card_bg())
        .corner_radius(6.0)
        .inner_margin(egui::Margin::symmetric(CARD as i8, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let title = tr!("Worth a look", "Обратите внимание");
            ui.label(RichText::new(title).strong().color(palette::error()));
            for text in &plan.warnings {
                ui.add(egui::Label::new(RichText::new(text).color(palette::text())).wrap());
            }
        });
    ui.add_space(4.0);
}

/// The table's columns' names, then the table, scrolled, `height` in all.
fn scrolled(ui: &mut Ui, id: &str, height: f32, files: bool, add: impl FnOnce(&mut Ui)) {
    let top = ui.cursor().top();
    ui.horizontal(|ui| {
        ui.add_space(CARD);
        // The table's cards have the margin on the right too, and the
        // scroll bar beside them.
        let mut w = widths(ui, files);
        for w in &mut w[1..3] {
            *w = (*w - (CARD + 6.0) / 2.0).max(1.0);
        }
        let head = |t: &str| RichText::new(t).size(font::NOTE).strong().color(palette::text_weak());
        let mut row = Row::from([
            head(tr!("Field", "Поле")),
            head(tr!("Before", "Было")),
            head(tr!("After", "Станет")),
        ]);
        row.files = tr!("Files", "Файлы").to_owned();
        table_row(ui, w, row);
    });
    let height = (height - (ui.cursor().top() - top)).max(90.0);
    egui::ScrollArea::vertical()
        .id_salt(id)
        .max_height(height)
        .min_scrolled_height(height)
        .auto_shrink([false, false])
        .show(ui, add);
}

fn unchanged() -> RichText {
    RichText::new(tr!("as it is", "без изменений")).color(palette::text_weak())
}

/// What becomes of the album, in short: the tags' changes gathered, the
/// names of the folder and the files, the other files, the covers (the
/// one it will have is over the table already).
fn album_table(ui: &mut Ui, plan: &Plan, covers: Covers, height: f32, kept: &mut Vec<PathBuf>) {
    let total = plan.files.len();
    scrolled(ui, "prepare_album_table", height, true, |ui| {
        attention_group(ui, plan);

        let rows: Vec<Row> = gathered(plan).into_iter().map(|g| g.row(total)).collect();
        let note = if rows.is_empty() {
            unchanged()
        } else {
            changes_note(rows.len())
        };
        group(ui, tr!("Tags", "Теги"), note, true, rows, |_, _| {});

        let mut rows = vec![folder_row(plan)];
        let renamed: Vec<&prepare::FilePlan> = plan.files.iter().filter(|f| f.rename.is_some()).collect();
        let files = tr!("Files' names", "Имена файлов");
        // A few as an example: all of them are by file.
        const SOME: usize = 3;
        for (i, f) in renamed.iter().take(SOME).enumerate() {
            let name = if i == 0 { files } else { "" };
            let to = f.rename.as_deref().map(name_of).unwrap_or_default();
            let mut row = change(name, &name_of(&f.path), &to);
            if i == 0 {
                row.files = of_files(renamed.len(), total);
            }
            rows.push(row);
        }
        if renamed.is_empty() {
            rows.push(Row::from([
                RichText::new(files).color(palette::text_weak()),
                RichText::new(plan.files.first().map(|f| name_of(&f.path)).unwrap_or_default()).color(palette::text()),
                unchanged(),
            ]));
        } else if renamed.len() > SOME {
            let n = renamed.len() - SOME;
            rows.push(Row::from([
                RichText::new(""),
                RichText::new(tr!(
                    format!("and {n} more: see By file"),
                    format!("и ещё {n}: на вкладке «По файлам»")
                ))
                .color(palette::text_weak()),
                RichText::new(""),
            ]));
        }
        let same = plan.new_folder.is_none() && renamed.is_empty() && plan.extras.is_empty();
        let note = if same { unchanged() } else { RichText::new("") };
        group(ui, tr!("Folder and files", "Папка и файлы"), note, true, rows, |ui, w| {
            extras_row(ui, w, plan, kept);
        });

        let written = plan.files.iter().any(|f| f.cover) || plan.cover_file.is_some();
        let note = if written { RichText::new("") } else { unchanged() };
        group(ui, tr!("Cover", "Обложка"), note, true, Vec::new(), |ui, w| {
            cover_rows(ui, w, plan, covers.source, covers.thumbs, covers.touches);
        });
    });
}

fn changes_note(n: usize) -> RichText {
    RichText::new(tr!(format!("changes: {n}"), format!("изменений: {n}"))).color(palette::accent())
}

/// The folder's row: its new name, made anew from the tags by the
/// template (the old one is not cut, it is replaced).
fn folder_row(plan: &Plan) -> Row {
    let name = tr!("Folder", "Папка");
    let folder = name_of(&plan.folder);
    match &plan.new_folder {
        Some(to) => {
            let made = tr!(
                format!("Made from the tags by the template \"{}\"", plan.folder_template),
                format!("Собрано из тегов по шаблону «{}»", plan.folder_template)
            );
            let mut row = change(name, &folder, &name_of(to));
            row.hint = Some(match cut_hint(plan) {
                Some(cut) => format!("{made}\n\n{cut}"),
                None => made,
            });
            row
        }
        None if !plan.folder_unnamed.is_empty() => kept_name(name, &folder, &plan.folder_unnamed),
        None => same(name, &folder),
    }
}

/// A field's tooltip: where its value was read, and what was cut from the
/// album's title.
fn field_hint(plan: &Plan, f: &prepare::FilePlan, key: edit::Key) -> Option<String> {
    let read = read_hint(plan, f, key);
    let cut = (key == edit::Key::Album).then(|| cut_hint(plan)).flatten();
    match (read, cut) {
        (Some(r), Some(c)) => Some(format!("{r}\n\n{c}")),
        (r, c) => r.or(c),
    }
}

/// Each file's own changes, the fields before and after.
fn file_table(ui: &mut Ui, plan: &Plan, height: f32, only_changes: bool) {
    scrolled(ui, "prepare_file_table", height, false, |ui| {
            attention_group(ui, plan);
            // The files.
            let mut hidden = 0;
            for f in &plan.files {
                if only_changes
                    && !f.changes()
                    && f.skip.is_none()
                    && f.missing.is_empty()
                    && f.unnamed.is_empty()
                {
                    hidden += 1;
                    continue;
                }
                let mut rows = Vec::new();
                if let Some(to) = &f.rename {
                    rows.push(change(tr!("File name", "Имя файла"), &name_of(&f.path), &name_of(to)));
                } else if !f.unnamed.is_empty() {
                    rows.push(kept_name(tr!("File name", "Имя файла"), &name_of(&f.path), &f.unnamed));
                }
                for (key, before, after) in &f.fields {
                    let mut row = change(key.label(), before, after);
                    row.hint = field_hint(plan, f, *key);
                    rows.push(row);
                }
                rows.extend(f.removed.iter().map(removed_row));
                if f.cover
                    && let Some(cover) = &plan.cover
                {
                    let now = f.cover_now.map(|(s, b)| picture(s, b)).unwrap_or_default();
                    rows.push(change(
                        tr!("Cover", "Обложка"),
                        &now,
                        &picture(cover.made.size, cover.made.data.len()),
                    ));
                }
                if f.other_tags {
                    rows.push(Row::from([
                        RichText::new("ID3v1 / APE").color(palette::text_weak()),
                        RichText::new(tr!("present", "есть")).color(palette::text()),
                        RichText::new(tr!("removed", "удаляются")).color(palette::text_weak()),
                    ]));
                }
                rows.extend(f.old_tags.iter().map(old_tag_row));
                if !f.missing.is_empty() {
                    let names: Vec<&str> = f.missing.iter().map(|n| n.label()).collect();
                    rows.push(Row::from([
                        RichText::new(tr!("Missing", "Не хватает")).color(palette::error()),
                        RichText::new(names.join(", ")).color(palette::error()),
                        RichText::new(""),
                    ]));
                }
                let note = match &f.skip {
                    Some(why) => RichText::new(why).color(palette::error()),
                    None if !f.changes() => unchanged(),
                    None => {
                        let n = f.fields.len()
                            + usize::from(f.rename.is_some())
                            + f.removed.len()
                            + usize::from(f.cover)
                            + usize::from(f.other_tags)
                            + f.old_tags.len();
                        changes_note(n)
                    }
                };
                group(ui, &name_of(&f.path), note, false, rows, |_, _| {});
            }
            if hidden > 0 {
                ui.label(
                    RichText::new(tr!(
                        if hidden == 1 {
                            "1 more file stays as it is.".to_owned()
                        } else {
                            format!("{hidden} more files stay as they are.")
                        },
                        format!("Ещё файлов без изменений: {hidden}.")
                    ))
                    .color(palette::text_weak()),
                );
            }
        });
}

/// The other files' row of the album's group: their names, which unfold
/// into a tick each (unticked, it is left where it is this time), and
/// where they go. They were a row of the table and, under the group, a
/// list of the same files to tick: twice.
fn extras_row(ui: &mut Ui, w: [f32; 4], plan: &Plan, kept: &mut Vec<PathBuf>) {
    if plan.extras_offered.is_empty() {
        return;
    }
    let shown = |path: &PathBuf| {
        if path.is_dir() {
            format!("{}\\", name_of(path))
        } else {
            name_of(path)
        }
    };
    let names: Vec<String> = plan.extras_offered.iter().map(shown).collect();
    let (going, total) = (plan.extras.len(), plan.extras_offered.len());
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        ui.allocate_ui_with_layout(vec2(w[0], 18.0), Layout::left_to_right(Align::Center), |ui| {
            ui.set_width(w[0]);
            ui.add(
                egui::Label::new(RichText::new(tr!("Other files", "Прочие файлы")).color(palette::text_weak()))
                    .truncate(),
            );
        });
        ui.allocate_ui_with_layout(vec2(w[1], 18.0), Layout::top_down(Align::Min), |ui| {
            ui.set_width(w[1]);
            egui::collapsing_header::CollapsingState::load_with_default_open(
                ui.ctx(),
                egui::Id::new("prepare_extras"),
                false,
            )
            .show_header(ui, |ui| {
                ui.add(egui::Label::new(RichText::new(names.join(", ")).color(palette::text())).truncate())
                    .on_hover_text(tr!(
                        "Unfolded, each can be left where it is this time",
                        "Разверните, чтобы оставить какие-то на месте в этот раз"
                    ));
            })
            .body(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                for (path, name) in plan.extras_offered.iter().zip(&names) {
                    let mut on = !kept.contains(path);
                    if ui
                        .checkbox(&mut on, RichText::new(name).color(palette::text()))
                        .on_hover_text(tr!(
                            "Unticked: left where it is this time",
                            "Без отметки — остаётся на месте в этот раз"
                        ))
                        .changed()
                    {
                        if on {
                            kept.retain(|k| k != path);
                        } else {
                            kept.push(path.clone());
                        }
                    }
                }
            });
        });
        ui.allocate_ui_with_layout(vec2(w[2], 18.0), Layout::left_to_right(Align::Center), |ui| {
            ui.set_width(w[2]);
            let to = extras_where(plan);
            let text = if going == 0 {
                RichText::new(tr!("all stay where they are", "все остаются на месте")).color(palette::text_weak())
            } else if going == total {
                RichText::new(to).color(palette::accent())
            } else {
                RichText::new(tr!(format!("{to}: {going} of {total}"), format!("{to}: {going} из {total}")))
                    .color(palette::accent())
            };
            ui.add(egui::Label::new(text).truncate());
        });
    });
}

/// What was clicked in the report.
enum Act {
    Play,
    Shelve,
}

/// The album's folder after the preparation.
fn folder_now<'a>(outcome: &'a Outcome, plan: &'a Plan) -> &'a Path {
    outcome.folder.as_ref().map_or(&plan.folder, |(_, new)| new)
}

/// What the artist's folder is, before the album is put there.
fn shelf_words(shelf: &Shelf) -> String {
    if !shelf.there {
        tr!("will be made", "будет создана").to_owned()
    } else if shelf.albums == 0 {
        tr!("is there already", "уже есть").to_owned()
    } else {
        tr!(format!("albums there: {}", shelf.albums), format!("альбомов в ней: {}", shelf.albums))
    }
}

/// The album put there.
fn moved_words(moved: &shelve::Moved) -> String {
    if moved.left == 0 {
        return tr!("the album is moved there", "альбом переложен туда").to_owned();
    }
    let (n, from) = (moved.left, moved.from.display());
    tr!(
        format!("the album is copied there; files not deleted in {from}: {n} (in use by another program?)"),
        format!("альбом скопирован туда; в {from} не удалено файлов: {n} (не заняты ли они другой программой?)")
    )
}

/// Where the album's files are now, in its order: after the preparation
/// and the move to the artist's folder.
fn files_now(outcome: &Outcome, plan: Option<&Plan>, shelved: Option<&shelve::Moved>) -> Vec<PathBuf> {
    let there = |path: PathBuf| match shelved.and_then(|s| Some(s.to.join(path.strip_prefix(&s.from).ok()?))) {
        Some(new) => new,
        None => path,
    };
    let Some(plan) = plan else {
        return outcome.moved.iter().map(|(_, new)| there(new.clone())).collect();
    };
    let moved: HashMap<&Path, &Path> = outcome.moved.iter().map(|(old, new)| (&**old, &**new)).collect();
    plan.files
        .iter()
        .map(|f| there(moved.get(&*f.path).map_or_else(|| f.path.clone(), |new| new.to_path_buf())))
        .collect()
}

/// The files by their names now, the old ones beside them.
fn report_files(ui: &mut Ui, outcome: &Outcome, plan: &Plan) {
    section(ui, tr!("Files", "Файлы"), |ui| {
        ui.add_space(4.0);
        for (f, now) in plan.files.iter().zip(files_now(outcome, Some(plan), None)) {
            let (was, now) = (name_of(&f.path), name_of(&now));
            ui.horizontal(|ui| {
                let half = (ui.available_width() - ui.spacing().item_spacing.x) / 2.0;
                let mut cell = |text: RichText| {
                    ui.allocate_ui_with_layout(vec2(half, 18.0), Layout::left_to_right(Align::Center), |ui| {
                        ui.set_width(half);
                        ui.add(egui::Label::new(text).truncate());
                    });
                };
                cell(RichText::new(&now).color(palette::text_bright()));
                if was != now {
                    let was = tr!(format!("was {was}"), format!("был {was}"));
                    cell(RichText::new(was).size(font::NOTE).color(palette::text_weak()));
                }
            });
        }
        ui.add_space(4.0);
    });
}

/// The report under its head: a card of what each step did, the errors,
/// the files, the journal; `shelf` the artist's folder and a word on it.
fn report_body(ui: &mut Ui, outcome: &Outcome, plan: Option<&Plan>, shelf: Option<(String, String)>) {
    let failed = !outcome.errors.is_empty();
    let files = plan.map_or(outcome.moved.len(), |p| p.files.len());
    ui.add_space(12.0);
    card(ui, |ui| {
        let mut first = true;
        let mut fact = |ui: &mut Ui, name: &str, value: String, note: Option<String>| {
            if !std::mem::take(&mut first) {
                divider(ui);
            }
            report_row(ui, name, &value, note.as_deref());
        };
        let of = |n: usize| {
            if n == files || files == 0 {
                String::new()
            } else {
                tr!(format!(" of {files}"), format!(" из {files}"))
            }
        };
        fact(
            ui,
            tr!("Tags", "Теги"),
            if outcome.written == 0 {
                tr!("not changed", "не менялись").to_owned()
            } else {
                // "в 3 файлах", but "в 3 из 16 файлов": the word goes
                // with the last number.
                let n = outcome.written;
                let of = of(n);
                let last = if of.is_empty() { n } else { files };
                let word = if of.is_empty() {
                    crate::i18n::ru_plural(n as u64, "файле", "файлах", "файлах")
                } else {
                    crate::i18n::ru_plural(files as u64, "файла", "файлов", "файлов")
                };
                tr!(
                    format!("written to {n}{of} {}", files_word(last)),
                    format!("записаны в {n}{of} {word}")
                )
            },
            None,
        );
        let renamed = outcome
            .moved
            .iter()
            .filter(|(a, b)| a.file_name() != b.file_name())
            .count();
        fact(
            ui,
            tr!("Files' names", "Имена файлов"),
            if renamed == 0 {
                tr!("not changed", "не менялись").to_owned()
            } else {
                tr!(format!("renamed: {renamed}{}", of(renamed)), format!("переименовано: {renamed}{}", of(renamed)))
            },
            None,
        );
        if let Some((old, new)) = &outcome.folder {
            fact(
                ui,
                tr!("Folder", "Папка"),
                name_of(new),
                Some(tr!(format!("was {}", name_of(old)), format!("была {}", name_of(old)))),
            );
        }
        if outcome.cover_file {
            let value = match plan {
                Some(plan) => {
                    let name = cover_file_name(plan);
                    tr!(format!("{name} written"), format!("{name} записан"))
                }
                None => tr!("written", "записан").to_owned(),
            };
            fact(ui, tr!("The cover's file", "Файл обложки"), value, None);
        }
        if outcome.extras > 0 {
            fact(
                ui,
                tr!("Other files", "Прочие файлы"),
                match plan {
                    Some(plan) => tr!(
                        format!("moved {}: {}", extras_where(plan), outcome.extras),
                        format!("{}: {}", extras_where(plan), outcome.extras)
                    ),
                    None => tr!(format!("moved: {}", outcome.extras), format!("перемещено: {}", outcome.extras)),
                },
                None,
            );
        }
        if let Some((folder, word)) = shelf {
            fact(ui, tr!("Artist's folder", "Папка группы"), folder, Some(word));
        }
    });

    if failed {
        section(ui, tr!("Errors", "Ошибки"), |ui| {
            for (i, (path, e)) in outcome.errors.iter().enumerate() {
                if i > 0 {
                    divider(ui);
                }
                ui.add_space(6.0);
                ui.label(RichText::new(name_of(path)).color(palette::text_bright()));
                ui.label(RichText::new(e).size(font::NOTE).color(palette::error()));
                ui.add_space(6.0);
            }
        });
    }

    if let Some(plan) = plan {
        report_files(ui, outcome, plan);
    }

    if let Some(journal) = &outcome.journal {
        ui.add_space(12.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.label(
                RichText::new(tr!("What was done is kept in the journal", "Что сделано, записано в журнал"))
                    .size(font::NOTE)
                    .color(palette::text_weak()),
            );
            if ui
                .link(RichText::new(name_of(journal)).size(font::NOTE))
                .on_hover_text(journal.display().to_string())
                .clicked()
            {
                crate::win::show_in_folder(journal);
            }
        });
    }
}

/// A row of the report's card: the step's name in a column of its own,
/// what it did, and a note under that.
fn report_row(ui: &mut Ui, name: &str, value: &str, note: Option<&str>) {
    const NAME: f32 = 150.0;
    ui.add_space(8.0);
    ui.horizontal_top(|ui| {
        ui.allocate_ui_with_layout(vec2(NAME, 0.0), Layout::top_down(Align::Min), |ui| {
            ui.set_width(NAME);
            ui.label(RichText::new(name).color(palette::text_weak()));
        });
        ui.vertical(|ui| {
            ui.add(egui::Label::new(RichText::new(value).color(palette::text_bright())).wrap());
            if let Some(note) = note {
                ui.add(egui::Label::new(RichText::new(note).size(font::NOTE).color(palette::text_weak())).wrap());
            }
        });
    });
    ui.add_space(8.0);
}

/// A picture's side in the table; the pictures are made this large for it
/// (its tooltip) and the chooser.
const PIC: f32 = 56.0;
const THUMB: u32 = 256;
/// The cover chooser.
const PICKER: egui::Vec2 = vec2(900.0, 640.0);
/// A tile of the chooser, its picture's side.
const TILE: f32 = 150.0;

/// What a picture is made of: bytes read, or a file read for it (a
/// subfolder's picture, `Source::nested`).
enum ThumbFrom {
    Bytes(Arc<Vec<u8>>),
    File(PathBuf),
}

/// A picture to be shown, as it stands.
#[derive(Clone)]
enum Pic {
    /// No picture there.
    None,
    Loading,
    Ready(egui::TextureHandle),
    /// Not a picture that decodes.
    Failed,
}

/// A picture made small: its texture, and the picture's size and bytes.
type ThumbMade = (egui::TextureHandle, (u32, u32), usize);
/// A picture made small on the thread, for the texture.
type ThumbDone = (u64, Option<(egui::ColorImage, (u32, u32), usize)>);

/// The pictures made small on a thread of their own, one at a time (a
/// folder of scans of thousands of pixels each would take the frame's
/// time, and all at once the memory), kept as textures by `bytes_key` or
/// `path_key`.
#[derive(Default)]
struct Thumbs {
    jobs: Option<Sender<(u64, ThumbFrom)>>,
    done: Option<Receiver<ThumbDone>>,
    shown: HashMap<u64, Option<ThumbMade>>,
    asked: HashSet<u64>,
}

impl Thumbs {
    /// The pictures made since the last frame, as textures.
    fn poll(&mut self, ctx: &egui::Context) {
        let Some(done) = &self.done else {
            return;
        };
        while let Ok((key, made)) = done.try_recv() {
            let made = made.map(|(image, size, bytes)| {
                let texture = ctx.load_texture(format!("prepare_thumb_{key}"), image, egui::TextureOptions::LINEAR);
                (texture, size, bytes)
            });
            self.shown.insert(key, made);
        }
    }

    /// The picture of `key`, asked for of `from` the first time.
    fn get(&mut self, ctx: &egui::Context, key: u64, from: impl FnOnce() -> ThumbFrom) -> Pic {
        match self.shown.get(&key) {
            Some(Some((texture, ..))) => return Pic::Ready(texture.clone()),
            Some(None) => return Pic::Failed,
            None => {}
        }
        if !self.asked.insert(key) {
            return Pic::Loading;
        }
        if self.jobs.is_none() {
            let (jobs, asked) = channel::<(u64, ThumbFrom)>();
            let (tx, done) = channel();
            let ctx = ctx.clone();
            let spawned = std::thread::Builder::new()
                .name("prepare thumbs".into())
                .spawn(move || {
                    for (key, from) in asked {
                        let made = match from {
                            ThumbFrom::Bytes(bytes) => Ok(bytes),
                            ThumbFrom::File(path) => prepare::nested_candidate(&path).map(|c| c.bytes),
                        }
                        .ok()
                        .and_then(|bytes| {
                            let image =
                                crate::guard::catch(Path::new("cover"), || crate::library::covers::thumbnail(&bytes, THUMB))
                                    .flatten()?;
                            Some((image, prepare::picture_size(&bytes).unwrap_or_default(), bytes.len()))
                        });
                        if tx.send((key, made)).is_err() {
                            break;
                        }
                        ctx.request_repaint();
                    }
                });
            if let Err(e) = spawned {
                log::warn!("cannot start the thumbnails' thread: {e}");
                self.shown.insert(key, None);
                return Pic::Failed;
            }
            self.jobs = Some(jobs);
            self.done = Some(done);
        }
        if let Some(jobs) = &self.jobs {
            let _ = jobs.send((key, from()));
        }
        Pic::Loading
    }

    /// The size and bytes of a picture made (a subfolder's, read for it).
    fn size_of(&self, key: u64) -> Option<((u32, u32), usize)> {
        self.shown.get(&key)?.as_ref().map(|(_, size, bytes)| (*size, *bytes))
    }

    /// A picture of bytes read.
    fn of_bytes(&mut self, ctx: &egui::Context, bytes: &Arc<Vec<u8>>) -> Pic {
        self.get(ctx, bytes_key(bytes), || ThumbFrom::Bytes(bytes.clone()))
    }
}

/// The key of a picture by its bytes: their length and their two ends
/// (hashing all of a scan each frame would cost).
fn bytes_key(bytes: &[u8]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    bytes.len().hash(&mut h);
    bytes[..bytes.len().min(4096)].hash(&mut h);
    bytes[bytes.len().saturating_sub(4096)..].hash(&mut h);
    h.finish()
}

/// The key of a picture by its file, not read yet.
fn path_key(path: &Path) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    "file".hash(&mut h);
    path.to_string_lossy().to_lowercase().hash(&mut h);
    h.finish()
}

fn same_path(a: &Path, b: &Path) -> bool {
    a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
}

/// `pic` fitted into `rect`: a plain square while it is made, a "?" when
/// it is no picture, a frame when there is none.
fn paint_pic(painter: &egui::Painter, rect: egui::Rect, pic: &Pic) {
    match pic {
        Pic::Ready(texture) => {
            let size = texture.size_vec2();
            let k = (rect.width() / size.x).min(rect.height() / size.y);
            let fitted = egui::Rect::from_center_size(rect.center(), size * k);
            let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
            painter.image(texture.id(), fitted, uv, egui::Color32::WHITE);
        }
        Pic::Loading => {
            painter.rect_filled(rect, 4.0, palette::list_bg());
        }
        Pic::Failed => {
            painter.rect_filled(rect, 4.0, palette::list_bg());
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                "?",
                egui::FontId::proportional(rect.height() / 3.0),
                palette::text_weak(),
            );
        }
        Pic::None => {
            painter.rect_stroke(
                rect,
                4.0,
                egui::Stroke::new(1.0, palette::line()),
                egui::StrokeKind::Inside,
            );
        }
    }
}

/// A picture larger in its tooltip.
fn larger(resp: egui::Response, pic: &Pic) {
    if let Pic::Ready(texture) = pic {
        let big = texture.size_vec2().max_elem().min(THUMB as f32);
        resp.on_hover_ui(|ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(big, big), egui::Sense::hover());
            paint_pic(ui.painter(), rect, pic);
        });
    }
}

/// A row of the table with pictures: the name; before and after, each a
/// picture (none: its lines alone) beside its lines, the picture larger
/// in its tooltip.
fn picture_row(ui: &mut Ui, w: [f32; 4], name: &str, cells: [(Pic, Vec<RichText>); 2]) {
    ui.add_space(3.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        ui.allocate_ui_with_layout(vec2(w[0], PIC), Layout::top_down(Align::Min), |ui| {
            ui.set_width(w[0]);
            ui.set_min_height(PIC);
            ui.add(egui::Label::new(RichText::new(name).color(palette::text_weak())).truncate());
        });
        for ((pic, lines), w) in cells.into_iter().zip([w[1], w[2]]) {
            ui.allocate_ui_with_layout(vec2(w, PIC), Layout::left_to_right(Align::Center), |ui| {
                ui.set_width(w);
                ui.set_min_height(PIC);
                if !matches!(pic, Pic::None) {
                    let (rect, resp) = ui.allocate_exact_size(vec2(PIC, PIC), egui::Sense::hover());
                    paint_pic(ui.painter(), rect, &pic);
                    larger(resp, &pic);
                }
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    for line in lines {
                        ui.add(egui::Label::new(line).truncate());
                    }
                });
            });
        }
    });
    ui.add_space(3.0);
}

/// `count` tiles in rows as many as the width holds (`horizontal_wrapped`
/// put each tile lower than the one before).
fn tile_rows(ui: &mut Ui, count: usize, mut add: impl FnMut(&mut Ui, usize)) {
    const GAP: f32 = 10.0;
    let width = TILE + 16.0 + GAP;
    let per = ((ui.available_width() + GAP) / width).floor().max(1.0) as usize;
    for start in (0..count).step_by(per) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            for i in start..(start + per).min(count) {
                add(ui, i);
            }
        });
        ui.add_space((GAP - ui.spacing().item_spacing.y).max(0.0));
    }
}

/// A tile of the cover chooser: the picture, its name and size; `chosen`
/// outlined in the accent, the preset's own marked on the picture.
/// Clicked, it is chosen.
fn tile(ui: &mut Ui, pic: &Pic, title: &str, sub: &str, chosen: bool, preset: bool) -> bool {
    const PAD: f32 = 8.0;
    let size = vec2(TILE + 2.0 * PAD, TILE + 2.0 * PAD + 38.0);
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
    let fill = if resp.hovered() { palette::list_bg() } else { palette::card_bg() };
    ui.painter().rect_filled(rect, 6.0, fill);
    if chosen {
        ui.painter().rect_stroke(
            rect,
            6.0,
            egui::Stroke::new(2.0, palette::accent()),
            egui::StrokeKind::Inside,
        );
    }
    let pic_rect = egui::Rect::from_min_size(rect.min + vec2(PAD, PAD), vec2(TILE, TILE));
    paint_pic(ui.painter(), pic_rect, pic);
    if preset {
        let text = ui.painter().layout_no_wrap(
            tr!("the preset's", "пресет").to_owned(),
            egui::FontId::proportional(font::NOTE),
            palette::panel_bg(),
        );
        let badge = egui::Rect::from_min_size(pic_rect.min + vec2(4.0, 4.0), text.size() + vec2(10.0, 4.0));
        ui.painter().rect_filled(badge, 4.0, palette::accent());
        ui.painter().galley(badge.min + vec2(5.0, 2.0), text, palette::panel_bg());
    }
    let line = |top: f32| egui::Rect::from_min_size(pos2(rect.left() + PAD, top), vec2(TILE, 17.0));
    let colour = if chosen { palette::accent() } else { palette::text_bright() };
    ui.put(
        line(pic_rect.bottom() + 4.0),
        egui::Label::new(RichText::new(title).size(font::TEXT).color(colour)).truncate(),
    );
    ui.put(
        line(pic_rect.bottom() + 21.0),
        egui::Label::new(RichText::new(sub).size(font::NOTE).color(palette::text_weak())).truncate(),
    );
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// The album cover's rows of the table: what the tags hold and get, the
/// cover's file now and written.
fn cover_rows(ui: &mut Ui, w: [f32; 4], plan: &Plan, source: &Source, thumbs: &mut Thumbs, touches: bool) {
    let ctx = ui.ctx().clone();
    let weak = |t: String| RichText::new(t).color(palette::text_weak());
    let plain = |t: String| RichText::new(t).color(palette::text());
    let accent = |t: String| RichText::new(t).color(palette::accent());
    let tags_now = source.candidates.iter().find(|c| c.kind == Kind::Tag);
    let offered = !source.candidates.is_empty() || !source.nested.is_empty();
    if plan.cover.is_some() || tags_now.is_some() || (touches && offered) {
        let before = match tags_now {
            Some(c) => (
                thumbs.of_bytes(&ctx, &c.bytes),
                vec![plain(picture(c.size.unwrap_or_default(), c.bytes.len()))],
            ),
            None => (Pic::None, vec![weak(tr!("none", "нет").to_owned())]),
        };
        let after = match &plan.cover {
            Some(c) => {
                let from = format!("{}, {}×{}", cover_from(source, c), c.size.0, c.size.1);
                let from = if plan.cover_chosen {
                    tr!(format!("chosen: {from}"), format!("выбрана: {from}"))
                } else {
                    from
                };
                let n = plan.files.iter().filter(|f| f.cover).count();
                let made = picture(c.made.size, c.made.data.len());
                let tags = if n == plan.files.len() {
                    accent(tr!(format!("into the tags: {made}"), format!("в теги: {made}")))
                } else {
                    let total = plan.files.len();
                    accent(tr!(
                        format!("into the tags ({n} of {total}): {made}"),
                        format!("в теги ({n} из {total}): {made}")
                    ))
                };
                let mut lines = if n == 0 { vec![unchanged()] } else { vec![plain(from), tags] };
                // Smaller (or larger) than the preset wants, with nothing
                // better about: the tags were left with it unsaid.
                if let Some(why) = &plan.cover_unfit {
                    let text = if plan.cover_chosen {
                        tr!(format!("not as the preset wants: {why}"), format!("не по пресету: {why}"))
                    } else {
                        tr!(format!("{why}: none better found"), format!("{why}: лучше не найдено"))
                    };
                    lines.push(RichText::new(text).color(palette::error()));
                }
                let pic = if n == 0 { Pic::None } else { thumbs.of_bytes(&ctx, &c.made.data) };
                (pic, lines)
            }
            None => (Pic::None, vec![weak("—".to_owned())]),
        };
        picture_row(ui, w, tr!("In the tags", "В тегах"), [before, after]);
    }

    let file_now = plan.cover_file_path.as_ref().and_then(|p| {
        source
            .candidates
            .iter()
            .find(|c| c.kind == Kind::Picture && same_path(&c.from, p))
    });
    if plan.cover_file.is_some() || file_now.is_some() {
        let before = match file_now {
            Some(c) => (
                thumbs.of_bytes(&ctx, &c.bytes),
                vec![plain(picture(c.size.unwrap_or_default(), c.bytes.len()))],
            ),
            None => (Pic::None, vec![weak(tr!("none", "нет").to_owned())]),
        };
        let after = match &plan.cover_file {
            Some(bytes) => (
                thumbs.of_bytes(&ctx, bytes),
                vec![accent(picture(prepare::picture_size(bytes).unwrap_or_default(), bytes.len()))],
            ),
            None => (Pic::None, vec![weak(tr!("as it is", "без изменений").to_owned())]),
        };
        picture_row(ui, w, &cover_file_name(plan), [before, after]);
    }
}

/// A path under the album's folder as from it (`Scans\front.jpg`).
fn shown_path(folder: &Path, path: &Path) -> String {
    path.strip_prefix(folder)
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|_| name_of(path))
}

impl PrepareWindow {
    /// The cover chooser, over the window: the preset's choice, the tags'
    /// cover, the folder's pictures, each subfolder's (read as they are
    /// shown); a click chooses one for this album (`ThisAlbum::cover`).
    fn cover_picker(&mut self, ctx: &egui::Context) {
        // Shown once the album is read (the switch opens it before).
        let (Some(source), Some(plan)) = (self.source.clone(), self.plan.as_ref().map(|(_, _, p)| p.clone())) else {
            return;
        };
        // Some(None): the preset's.
        let mut chosen: Option<Option<PathBuf>> = None;
        let mut close = false;
        let mut find = false;
        let thumbs = &mut self.thumbs;
        let error = &self.pick_error;
        let modal = egui::Modal::new(egui::Id::new("prepare_cover_picker"))
            .frame(
                egui::Frame::window(&ctx.style_of(egui::Theme::Dark))
                    .fill(palette::panel_bg())
                    .inner_margin(egui::Margin::same(18))
                    .corner_radius(10.0),
            )
            .show(ctx, |ui| {
                round_widgets(ui);
                let size = super::modal_size(ctx, PICKER, 24.0);
                ui.set_width(size.x);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(tr!("The album's cover", "Обложка альбома"))
                            .size(20.0)
                            .strong()
                            .color(palette::text_bright()),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        close |= super::close_cross(ui);
                    });
                });
                ui.label(
                    RichText::new(tr!(
                        "The picture chosen is the album's cover this time: the tags get it (unless the preset leaves them alone), and the cover's file as the preset says.",
                        "Выбранная картинка станет обложкой альбома в этот раз: её получат теги (если пресет их не оставляет как есть) и файл обложки, как задано в пресете."
                    ))
                    .size(font::NOTE)
                    .color(palette::text_weak()),
                );
                if let Some(e) = error {
                    ui.label(RichText::new(e).size(font::NOTE).color(palette::error()));
                }
                ui.add_space(4.0);
                let body = (size.y - 130.0).max(200.0);
                egui::ScrollArea::vertical()
                    .id_salt("prepare_cover_tiles")
                    .max_height(body)
                    .min_scrolled_height(body)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let current = plan.cover.as_ref().map(|c| c.from.clone());
                        let is_current = |p: &Path| plan.cover_chosen && current.as_deref().is_some_and(|c| same_path(c, p));
                        let heading = |ui: &mut Ui, text: &str| {
                            ui.add_space(8.0);
                            ui.label(RichText::new(text).strong().color(palette::text_bright()));
                            ui.add_space(2.0);
                        };
                        let label_of = |c: &prepare::Candidate| match c.kind {
                            Kind::Tag => tr!("From the tags", "Из тегов").to_owned(),
                            Kind::Found => tr!("Found", "Найденная").to_owned(),
                            Kind::Picture => shown_path(&source.folder, &c.from),
                        };
                        let size_of = |c: &prepare::Candidate| match c.size {
                            Some(size) => picture(size, c.bytes.len()),
                            None => tr!("not a picture", "не картинка").to_owned(),
                        };

                        // The preset's own chosen again is the preset's.
                        let pick = |c: &Path| {
                            if plan.cover_auto.as_deref().is_some_and(|a| same_path(a, c)) {
                                None
                            } else {
                                Some(c.to_path_buf())
                            }
                        };
                        let is_auto = |c: &Path| plan.cover_auto.as_deref().is_some_and(|a| same_path(a, c));
                        let tags = source.candidates.iter().filter(|c| c.kind != Kind::Picture);
                        let top = source.candidates.iter().filter(|c| {
                            c.kind == Kind::Picture && c.from.parent().is_some_and(|d| same_path(d, &source.folder))
                        });
                        let first: Vec<&prepare::Candidate> = tags.chain(top).collect();
                        if !first.is_empty() {
                            heading(ui, tr!("The tags and the folder", "Теги и папка"));
                            tile_rows(ui, first.len(), |ui, i| {
                                let c = first[i];
                                {
                                    let pic = thumbs.of_bytes(ctx, &c.bytes);
                                    let on = is_current(&c.from) || (!plan.cover_chosen && is_auto(&c.from));
                                    if tile(ui, &pic, &label_of(c), &size_of(c), on, is_auto(&c.from))
                                        && c.size.is_some()
                                    {
                                        chosen = Some(pick(&c.from));
                                    }
                                }
                            });
                        }

                        // Each subfolder's, in their names' order.
                        let mut dirs: Vec<(PathBuf, Vec<&PathBuf>)> = Vec::new();
                        for p in &source.nested {
                            let dir = p.parent().map(Path::to_path_buf).unwrap_or_default();
                            match dirs.iter_mut().find(|(d, _)| *d == dir) {
                                Some((_, list)) => list.push(p),
                                None => dirs.push((dir, vec![p])),
                            }
                        }
                        for (dir, list) in dirs {
                            heading(ui, &format!("{}\\", shown_path(&source.folder, &dir)));
                            tile_rows(ui, list.len(), |ui, i| {
                                let p = list[i];
                                {
                                    let key = path_key(p);
                                    let pic = thumbs.get(ctx, key, || ThumbFrom::File(p.clone()));
                                    let sub = match (&pic, thumbs.size_of(key)) {
                                        (_, Some((size, bytes))) => picture(size, bytes),
                                        (Pic::Failed, None) => tr!("not a picture", "не картинка").to_owned(),
                                        _ => "…".to_owned(),
                                    };
                                    let on = is_current(p) || (!plan.cover_chosen && is_auto(p));
                                    if tile(ui, &pic, &name_of(p), &sub, on, is_auto(p)) && !matches!(pic, Pic::Failed) {
                                        chosen = Some(pick(p));
                                    }
                                }
                            });
                        }
                    });
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if plan.cover_chosen
                        && ui
                            .button(tr!("The preset's cover", "Обложка по пресету"))
                            .on_hover_text(tr!(
                                "Back to the cover the preset takes",
                                "Вернуть обложку, которую выбирает пресет"
                            ))
                            .clicked()
                    {
                        chosen = Some(None);
                    }
                    if ui
                        .button(find_label())
                        .on_hover_text(tr!("On iTunes and Deezer", "В iTunes и Deezer"))
                        .clicked()
                    {
                        find = true;
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        close |= ui
                            .add(egui::Button::new(tr!("Close", "Закрыть")).min_size(vec2(90.0, 0.0)))
                            .clicked();
                    });
                });
            });
        if modal.is_top_modal
            && !modal.any_popup_open
            && !self.covered
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape))
        {
            close = true;
        }
        if find {
            self.find_cover = self.cover_target();
        }
        match chosen {
            Some(None) => {
                self.this.cover = None;
                close = true;
            }
            Some(Some(path)) => {
                let known = source.candidates.iter().any(|c| same_path(&c.from, &path));
                let read = if known {
                    Ok(())
                } else {
                    // A subfolder's picture: read now, a candidate then.
                    match prepare::nested_candidate(&path) {
                        Ok(c) if c.size.is_some() => {
                            if let Some(source) = &mut self.source {
                                Arc::make_mut(source).candidates.push(c);
                            }
                            Ok(())
                        }
                        Ok(_) => Err(tr!("Not a JPEG or PNG picture.", "Это не картинка JPEG или PNG.").to_owned()),
                        Err(e) => Err(format!("{}: {e}", name_of(&path))),
                    }
                };
                match read {
                    Ok(()) => {
                        self.this.cover = Some(path);
                        close = true;
                    }
                    Err(e) => self.pick_error = Some(e),
                }
            }
            None => {}
        }
        if close {
            self.picking = false;
            self.pick_error = None;
        }
    }
}

/// The editor's tabs.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Tab {
    /// What the preset does, in short.
    #[default]
    Main,
    Tags,
    Read,
    Genre,
    Cover,
    Names,
    Folder,
}

impl Tab {
    const ALL: [Tab; 7] = [Tab::Main, Tab::Tags, Tab::Read, Tab::Genre, Tab::Cover, Tab::Names, Tab::Folder];

    fn label(self) -> &'static str {
        match self {
            Tab::Main => tr!("Overview", "Главное"),
            Tab::Tags => tr!("Tags", "Теги"),
            Tab::Read => tr!("From the names", "Поля из имён"),
            Tab::Genre => tr!("Genre", "Жанр"),
            Tab::Cover => tr!("Cover", "Обложка"),
            Tab::Names => tr!("New names", "Новые имена"),
            Tab::Folder => tr!("Other files", "Прочие файлы"),
        }
    }
}

/// The presets' editor: the list on the left, the one chosen in tabs on
/// the right; a change is the preset's at once, so the table behind shows
/// it.
#[derive(Default)]
pub struct PresetEditor {
    pub open: bool,
    tab: Tab,
    /// The name field: the preset's name it was made of, and the text.
    name: Option<(String, String)>,
    /// The presets as the window opened on them, and the one in use: what
    /// "Undo the changes" goes back to.
    was: Option<(Vec<Preset>, String)>,
}

impl PresetEditor {
    /// Draws it while open; true when the presets changed. `sample`: the
    /// album's plan, for the names' examples.
    fn show(&mut self, ctx: &egui::Context, settings: &mut Settings, sample: Option<&Plan>) -> bool {
        if !self.open || settings.prepare_presets.is_empty() {
            return false;
        }
        let before = (settings.prepare_presets.clone(), settings.prepare_preset.clone());
        let was = self.was.get_or_insert_with(|| before.clone()).clone();
        let mut close = false;
        let mut undo = false;
        let modal = egui::Modal::new(egui::Id::new("prepare_presets"))
            .frame(
                egui::Frame::window(&ctx.style_of(egui::Theme::Dark))
                    .fill(palette::panel_bg())
                    .inner_margin(egui::Margin::same(18))
                    .corner_radius(10.0),
            )
            .show(ctx, |ui| {
                round_widgets(ui);
                let size = super::modal_size(ctx, EDITOR, 12.0 + 18.0);
                ui.set_width(size.x);
                let top = ui.cursor().top();
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(tr!("Preparation presets", "Пресеты подготовки"))
                            .size(20.0)
                            .strong()
                            .color(palette::text_bright()),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        close |= super::close_cross(ui);
                    });
                });
                if size.y >= HINT {
                    let hint = tr!(
                        "A preset is the rules an album is prepared by. Choose one on the left, set it on the right; changes are kept at once.",
                        "Пресет — это правила, по которым готовится альбом. Выберите его слева и настройте справа; изменения сохраняются сразу."
                    );
                    ui.add(egui::Label::new(RichText::new(hint).size(font::NOTE).color(palette::text_weak())).truncate());
                }
                ui.add_space(6.0);
                let body = (top + size.y - FOOT - ui.cursor().top()).max(200.0);
                ui.horizontal_top(|ui| {
                    ui.allocate_ui_with_layout(vec2(LIST, body), Layout::top_down(Align::Min), |ui| {
                        ui.set_min_size(vec2(LIST, body));
                        self.list(ui, settings);
                    });
                    ui.add_space(12.0);
                    ui.vertical(|ui| {
                        ui.set_min_height(body);
                        let Some(i) = settings
                            .prepare_presets
                            .iter()
                            .position(|p| p.name == settings.prepare_preset)
                        else {
                            return;
                        };
                        // The name: the text typed is kept while no preset can
                        // take it (empty, or another's), so a name can be
                        // erased and typed anew; made of the field each frame,
                        // it came back at once.
                        ui.horizontal(|ui| {
                            ui.label(tr!("Name", "Название"));
                            let current = settings.prepare_presets[i].name.clone();
                            if self.name.as_ref().is_none_or(|(of, _)| *of != current) {
                                self.name = Some((current.clone(), current.clone()));
                            }
                            let Some((of, text)) = &mut self.name else {
                                return;
                            };
                            let field = ui.add(egui::TextEdit::singleline(text).desired_width(260.0));
                            let wanted = text.trim().to_owned();
                            let taken = wanted != current && settings.prepare_presets.iter().any(|p| p.name == wanted);
                            if field.changed() && !wanted.is_empty() && !taken && wanted != current {
                                settings.prepare_presets[i].name = wanted.clone();
                                settings.prepare_preset = wanted.clone();
                                *of = wanted.clone();
                            }
                            let why = if wanted.is_empty() {
                                Some(tr!("the name is empty", "название пустое"))
                            } else if taken {
                                Some(tr!("another preset has this name", "такое название уже есть"))
                            } else {
                                None
                            };
                            if let Some(why) = why {
                                ui.label(RichText::new(why).size(font::NOTE).color(palette::error()));
                            }
                        });
                        ui.add_space(6.0);
                        self.tabs(ui);
                        let profile = &mut settings.prepare_presets[i].profile;
                        let mut go = None;
                        egui::ScrollArea::vertical()
                            .id_salt(("prepare_tab", self.tab as u8))
                            .max_height((body - 70.0).max(100.0))
                            .auto_shrink([false, false])
                            .show(ui, |ui| match self.tab {
                                Tab::Main => go = main_tab(ui, profile, sample),
                                Tab::Tags => tags_tab(ui, profile, sample),
                                Tab::Read => read_tab(ui, profile, sample),
                                Tab::Genre => genre_tab(ui, profile),
                                Tab::Cover => cover_tab(ui, profile),
                                Tab::Names => names_tab(ui, profile, sample),
                                Tab::Folder => folder_tab(ui, profile),
                            });
                        if let Some(tab) = go {
                            self.tab = tab;
                        }
                    });
                });
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    undo = ui
                        .add_enabled(
                            settings.prepare_presets != was.0,
                            egui::Button::new(tr!("Undo the changes", "Отменить изменения")),
                        )
                        .on_hover_text(tr!(
                            "Every preset as it was when this window was opened",
                            "Все пресеты станут такими, какими были при открытии этого окна"
                        ))
                        .clicked();
                    // What the preset does to the album: the table is behind
                    // this window.
                    if let Some(plan) = sample {
                        let words = (ui.available_width() - 100.0).max(40.0);
                        ui.allocate_ui_with_layout(vec2(words, 20.0), Layout::left_to_right(Align::Center), |ui| {
                            ui.set_width(words);
                            let text = tr!(
                                format!("This album. {}", summary(plan)),
                                format!("Этот альбом. {}", summary(plan))
                            );
                            let text = RichText::new(text).size(font::NOTE).color(palette::text_weak());
                            ui.add(egui::Label::new(text).truncate());
                        });
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        close |= ui
                            .add(egui::Button::new(tr!("Close", "Закрыть")).min_size(vec2(90.0, 0.0)))
                            .clicked();
                    });
                });
            });
        if modal.is_top_modal
            && !modal.any_popup_open
            && ctx.memory(|m| m.focused().is_none())
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape))
        {
            close = true;
        }
        if undo {
            (settings.prepare_presets, settings.prepare_preset) = was;
            self.name = None;
        }
        if close {
            self.open = false;
            self.name = None;
            self.was = None;
        }
        (settings.prepare_presets.clone(), settings.prepare_preset.clone()) != before
    }

    /// The presets, one chosen; a new one (a copy of the one chosen), the
    /// one chosen deleted, or set back to the standard one's settings.
    fn list(&mut self, ui: &mut Ui, settings: &mut Settings) {
        egui::Frame::new()
            .fill(palette::list_bg())
            .corner_radius(6.0)
            .inner_margin(egui::Margin::same(4))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.set_min_height(200.0);
                let mut chosen = None;
                // Justified, the names start at the left as a list's do
                // (`add_sized` centred them).
                ui.with_layout(Layout::top_down_justified(Align::Min), |ui| {
                    for preset in &settings.prepare_presets {
                        let on = preset.name == settings.prepare_preset;
                        let item = egui::Button::selectable(on, &preset.name)
                            .truncate()
                            .min_size(vec2(0.0, 24.0));
                        if ui.add(item).on_hover_text(&preset.name).clicked() {
                            chosen = Some(preset.name.clone());
                        }
                    }
                });
                if let Some(name) = chosen {
                    settings.prepare_preset = name;
                }
            });
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            if ui
                .button(tr!("New copy", "Создать копию"))
                .on_hover_text(tr!(
                    "A new preset with the settings of the one chosen",
                    "Новый пресет с настройками выбранного"
                ))
                .clicked()
            {
                let profile = profile_in_use(settings);
                let base = tr!("New preset", "Новый пресет");
                let name = (1..)
                    .map(|n| if n == 1 { base.to_owned() } else { format!("{base} {n}") })
                    .find(|n| !settings.prepare_presets.iter().any(|p| p.name == *n))
                    .unwrap_or_default();
                settings.prepare_presets.push(Preset {
                    name: name.clone(),
                    profile,
                });
                settings.prepare_preset = name;
            }
            let several = settings.prepare_presets.len() > 1;
            if ui
                .add_enabled(several, egui::Button::new(tr!("Delete", "Удалить")))
                .clicked()
            {
                let gone = settings.prepare_preset.clone();
                settings.prepare_presets.retain(|p| p.name != gone);
                settings.prepare_preset = settings.prepare_presets[0].name.clone();
            }
            if ui
                .button(tr!("Reset", "Сбросить"))
                .on_hover_text(tr!(
                    "The chosen preset gets the settings the standard one has at first",
                    "Выбранный пресет получит исходные настройки стандартного"
                ))
                .clicked()
            {
                let name = settings.prepare_preset.clone();
                if let Some(p) = settings.prepare_presets.iter_mut().find(|p| p.name == name) {
                    p.profile = Profile::default();
                }
            }
        });
    }

    fn tabs(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 16.0;
            for tab in Tab::ALL {
                let on = self.tab == tab;
                let colour = if on { palette::text_bright() } else { palette::text_weak() };
                let resp = ui.add(
                    egui::Label::new(RichText::new(tab.label()).size(font::HEAD).color(colour))
                        .sense(egui::Sense::click()),
                );
                if on {
                    let r = resp.rect;
                    ui.painter().hline(
                        r.x_range(),
                        r.bottom() + 3.0,
                        egui::Stroke::new(2.0, palette::accent()),
                    );
                }
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    self.tab = tab;
                }
            }
        });
        ui.add_space(4.0);
    }
}

/// A list chosen from, `width` wide.
fn choice<T: Copy + PartialEq>(
    ui: &mut Ui,
    id: &str,
    value: &mut T,
    all: &[T],
    label: impl Fn(T) -> String,
    width: f32,
) {
    egui::ComboBox::from_id_salt(id)
        .width(width)
        .selected_text(label(*value))
        .show_level(ui, |ui| {
            for &v in all {
                ui.selectable_value(value, v, label(v));
            }
        });
}

/// Ticks in rows: each of `all` in `chosen` or not (as labels lit or not,
/// it was hard to tell which were on).
fn toggles<T: Copy + PartialEq>(
    ui: &mut Ui,
    chosen: &mut Vec<T>,
    all: &[T],
    label: impl Fn(T) -> &'static str,
    hint: impl Fn(T) -> Option<String>,
) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(14.0, 6.0);
        for &item in all {
            let mut on = chosen.contains(&item);
            let mut resp = ui.checkbox(&mut on, label(item));
            if let Some(h) = hint(item) {
                resp = resp.on_hover_text(h);
            }
            if resp.changed() {
                if on {
                    chosen.push(item);
                } else {
                    chosen.retain(|c| *c != item);
                }
            }
        }
    });
}

/// Parts of a sentence as one, its first letter a capital; `none` when
/// there are none.
fn sentence(parts: &[String], none: &str) -> String {
    if parts.is_empty() {
        return none.to_owned();
    }
    let text = parts.join("; ");
    let mut letters = text.chars();
    letters.next().map_or_else(String::new, |c| c.to_uppercase().chain(letters).collect())
}

/// A field's name within a sentence: `ReplayGain` stays as it is.
fn within(label: &str) -> String {
    if label.chars().skip(1).any(char::is_uppercase) {
        label.to_owned()
    } else {
        label.to_lowercase()
    }
}

/// What the preset does to the main fields, in words.
fn tags_words(p: &Profile) -> String {
    let mut parts = Vec::new();
    if p.track != TrackFormat::Keep {
        let label = p.track.label();
        parts.push(tr!(format!("numbers as {label}"), format!("номера вида {label}")));
    }
    if p.album_title {
        parts.push(tr!("the album without the edition", "альбом без пометки издания").to_owned());
    }
    if p.year_only {
        parts.push(tr!("the year as four digits", "год из четырёх цифр").to_owned());
    }
    if !p.unify.is_empty() {
        let names: Vec<String> = p.unify.iter().map(|u| within(u.key().label())).collect();
        let names = names.join(", ");
        parts.push(tr!(format!("alike in every file: {names}"), format!("одинаковые во всех файлах: {names}")));
    }
    sentence(&parts, tr!("The fields are left as they are", "Поля остаются как есть"))
}

/// What of the tag is removed, in words.
fn clean_words(p: &Profile) -> String {
    if !p.clean {
        return tr!("Nothing is removed", "Ничего не удаляется").to_owned();
    }
    if p.keep.is_empty() {
        return tr!("Only the main fields and the cover stay", "Остаются только основные поля и обложка").to_owned();
    }
    let kept: Vec<String> = p.keep.iter().map(|t| within(t.label())).collect();
    let kept = kept.join(", ");
    tr!(
        format!("The main fields and the cover stay, and also: {kept}"),
        format!("Остаются основные поля, обложка, а также: {kept}")
    )
}

fn read_words(p: &Profile) -> &'static str {
    match (p.from_names, p.names_over_tags) {
        (false, _) => tr!("The names are not read", "Имена не читаются"),
        (true, false) => tr!(
            "Empty fields are filled from the names of the files and the folder",
            "Пустые поля заполняются из имён файлов и папки"
        ),
        (true, true) => tr!(
            "The names of the files and the folder win over the tags",
            "Имена файлов и папки важнее того, что в тегах"
        ),
    }
}

fn genre_words(p: &Profile) -> String {
    let mut parts = Vec::new();
    if p.genre_from_artist {
        parts.push(tr!("as the artist's other albums have", "как у других альбомов исполнителя").to_owned());
    }
    if p.genre_count > 0 && !p.genre_split.is_empty() {
        let n = p.genre_count;
        parts.push(if n == 1 {
            tr!("one genre stays", "остаётся один жанр").to_owned()
        } else {
            tr!(format!("no more than {n} stay"), format!("остаётся не больше {n}"))
        });
    }
    if p.genre_spelling {
        parts.push(tr!("spelt as in the library", "написание как в библиотеке").to_owned());
    }
    sentence(&parts, tr!("Left as it is", "Остаётся как есть"))
}

fn cover_words(p: &Profile) -> String {
    let side = match p.cover_side.pixels() {
        Some(px) => tr!(format!("put in up to {px} px"), format!("в теги — до {px} пикс.")),
        None => tr!("put in as large as it is", "в теги — в исходном размере").to_owned(),
    };
    let parts = match p.tag_cover {
        TagCover::Keep => Vec::new(),
        TagCover::Fitting => {
            let (min, max, kb) = (p.cover_min, p.cover_max, p.cover_kb);
            let fits = tr!(
                format!("fits: {min} to {max} px, up to {kb} KB"),
                format!("подходит: от {min} до {max} пикс., до {kb} КБ")
            );
            vec![fits, side]
        }
        TagCover::Missing | TagCover::Replace => vec![side],
    };
    sentence(&parts, tr!("The tags keep the covers they have", "В тегах остаются прежние обложки"))
}

/// A new name in words: the album's own as the example, else the template.
fn name_words(on: bool, template: &str, example: Option<String>) -> String {
    if on {
        let name = example.unwrap_or_else(|| template.to_owned());
        tr!(format!("For example: {name}"), format!("Например: {name}"))
    } else {
        tr!("Not renamed", "Не переименовывается").to_owned()
    }
}

/// The names the album's first file and the folder get.
fn name_examples(sample: Option<&Plan>) -> (Option<String>, Option<String>) {
    let first = sample.and_then(|s| s.files.first());
    (
        first.map(|f| name_of(f.rename.as_ref().unwrap_or(&f.path))),
        sample.map(|s| name_of(s.new_folder.as_ref().unwrap_or(&s.folder))),
    )
}

/// The whole preset on one page: each thing it does in words, with its
/// switch or its list, and "Details" to its tab, which is given back.
fn main_tab(ui: &mut Ui, p: &mut Profile, sample: Option<&Plan>) -> Option<Tab> {
    /// The control's room: a switch or a list, and the link.
    const SWITCH: f32 = 140.0;
    const CHOICE: f32 = 320.0;
    const WIDTH: f32 = 215.0;
    let mut go = None;
    let mut line = |ui: &mut Ui, name: &str, what: &str, width: f32, tab: Tab, control: &mut dyn FnMut(&mut Ui)| {
        row(ui, name, Some(what), width, |ui| {
            let link = egui::Link::new(RichText::new(tr!("Details", "Подробнее")).size(font::NOTE));
            if ui.add(link).clicked() {
                go = Some(tab);
            }
            ui.add_space(4.0);
            control(ui);
        });
    };
    let (file, folder) = name_examples(sample);
    section(ui, tr!("Tags", "Теги"), |ui| {
        let what = tags_words(p);
        line(ui, tr!("Main fields", "Основные поля"), &what, SWITCH, Tab::Tags, &mut |_| {});
        divider(ui);
        let what = clean_words(p);
        line(ui, tr!("Remove the rest", "Удалять лишнее"), &what, SWITCH, Tab::Tags, &mut |ui| {
            switch(ui, &mut p.clean);
        });
        divider(ui);
        let what = read_words(p);
        line(ui, tr!("Read the names", "Брать поля из имён"), what, SWITCH, Tab::Read, &mut |ui| {
            switch(ui, &mut p.from_names);
        });
        divider(ui);
        let what = genre_words(p);
        line(ui, tr!("Genre", "Жанр"), &what, SWITCH, Tab::Genre, &mut |_| {});
    });
    section(ui, tr!("Cover", "Обложка"), |ui| {
        let what = cover_words(p);
        line(ui, tr!("In the tags", "В тегах"), &what, CHOICE, Tab::Cover, &mut |ui| {
            let label = |t: TagCover| t.label().to_owned();
            choice(ui, "prepare_main_tag_cover", &mut p.tag_cover, &TagCover::ALL, label, WIDTH);
        });
        divider(ui);
        let what = tr!(format!("Its name: {}", p.cover_file_name), format!("Имя: {}", p.cover_file_name));
        line(ui, tr!("The file in the folder", "Файл в папке"), &what, CHOICE, Tab::Cover, &mut |ui| {
            let label = |f: CoverFile| f.label().to_owned();
            choice(ui, "prepare_main_cover_file", &mut p.cover_file, &CoverFile::ALL, label, WIDTH);
        });
    });
    section(ui, tr!("Folder and files", "Папка и файлы"), |ui| {
        let what = name_words(p.rename_files, &p.file_name, file);
        line(ui, tr!("Rename the files", "Переименовывать файлы"), &what, SWITCH, Tab::Names, &mut |ui| {
            switch(ui, &mut p.rename_files);
        });
        divider(ui);
        let what = name_words(p.rename_folder, &p.folder_name, folder);
        line(ui, tr!("Rename the folder", "Переименовывать папку"), &what, SWITCH, Tab::Names, &mut |ui| {
            switch(ui, &mut p.rename_folder);
        });
        divider(ui);
        let what = tr!("Scans, .cue, .log, .nfo and the like", "Сканы, .cue, .log, .nfo и подобные");
        line(ui, tr!("Other files", "Прочие файлы"), what, CHOICE, Tab::Folder, &mut |ui| {
            choice(ui, "prepare_main_extras", &mut p.extras, &Extras::ALL, |e| e.label().to_owned(), WIDTH);
        });
    });
    ui.add_space(8.0);
    go
}

fn tags_tab(ui: &mut Ui, p: &mut Profile, sample: Option<&Plan>) {
    section(ui, tr!("Numbers", "Номера"), |ui| {
        row(
            ui,
            tr!("Track numbers", "Номера треков"),
            Some(tr!(
                "In order: by the disc, then the file's name; each disc from 1",
                "По порядку: по диску, затем по имени файла; каждый диск с 1"
            )),
            240.0,
            |ui| {
                choice(
                    ui,
                    "prepare_numbering",
                    &mut p.numbering,
                    &Numbering::ALL,
                    |n| n.label().to_owned(),
                    220.0,
                )
            },
        );
        divider(ui);
        row(
            ui,
            tr!("Written as", "Формат номера"),
            None,
            240.0,
            |ui| choice(ui, "prepare_track", &mut p.track, &TrackFormat::ALL, |t| t.label().to_owned(), 220.0),
        );
        divider(ui);
        row(ui, tr!("Disc number", "Номер диска"), None, 240.0, |ui| {
            choice(ui, "prepare_disc", &mut p.disc, &DiscFormat::ALL, |d| d.label().to_owned(), 220.0)
        });
    });
    section(ui, tr!("Main fields", "Основные поля"), |ui| {
        row(
            ui,
            tr!("Album title without the edition", "Альбом без пометки издания"),
            Some(tr!(
                "A part in brackets at the title's end holding one of these words is cut",
                "Убирается часть в скобках в конце названия, где есть одно из этих слов"
            )),
            60.0,
            |ui| switch(ui, &mut p.album_title),
        );
        if p.album_title {
            ui.add_enabled_ui(!p.album_brackets, |ui| {
                ui.add(
                    egui::TextEdit::multiline(&mut p.editions)
                        .desired_rows(2)
                        .desired_width(ui.available_width())
                        .hint_text(tr!("words, separated by commas", "слова через запятую")),
                );
            });
            ui.label(
                RichText::new(tr!(
                    "Whole words, with their endings: \"remaster\" finds \"Remastered\", \"ep\" does not find \"Deep\".",
                    "Целые слова с окончаниями: «remaster» находит «Remastered», «ep» не находит «Deep»."
                ))
                .size(font::NOTE)
                .color(palette::text_weak()),
            );
            row(
                ui,
                tr!("Every part in brackets at the end", "Любые части в скобках в конце"),
                Some(tr!(
                    "Whatever they say: \"Live (In Moscow)\" becomes \"Live\"",
                    "Что бы в них ни было: «Live (In Moscow)» становится «Live»"
                )),
                60.0,
                |ui| switch(ui, &mut p.album_brackets),
            );
        }
        divider(ui);
        row(
            ui,
            tr!("The year as four digits", "Год — четыре цифры"),
            Some("2011-05-01 » 2011"),
            60.0,
            |ui| switch(ui, &mut p.year_only),
        );
        divider(ui);
        tall_row(
            ui,
            tr!("Alike in every file", "Одинаковые во всех файлах"),
            tr!(
                "The value most files have goes into all",
                "Значение, которое есть у большинства файлов, ставится во все"
            ),
            300.0,
            |ui| toggles(ui, &mut p.unify, &Unify::ALL, |u| u.key().label(), |_| None),
        );
        divider(ui);
        tall_row(
            ui,
            tr!("Empty fields filled", "Заполнять пустые"),
            tr!(
                "A compilation's album artist is Various Artists",
                "У сборника исполнитель альбома — Various Artists"
            ),
            300.0,
            |ui| {
                for f in Fill::ALL {
                    let mut on = p.fill.contains(&f);
                    let mut resp = ui.checkbox(&mut on, f.label());
                    if f == Fill::Title {
                        resp = resp.on_hover_text(tr!(
                            "When the masks of \"From the names\" gave none: \"01 - Title\" becomes \"Title\"",
                            "Если маски вкладки «Поля из имён» его не дали: «01 - Title» даёт «Title»"
                        ));
                    }
                    if resp.changed() {
                        if on {
                            p.fill.push(f);
                        } else {
                            p.fill.retain(|x| *x != f);
                        }
                    }
                }
            },
        );
    });
    section(ui, tr!("The rest of the tag", "Остальное в тегах"), |ui| {
        row(
            ui,
            tr!("Remove the rest of the tag", "Удалять из тегов лишнее"),
            Some(tr!(
                "Everything but the main fields, the cover and the parts chosen to stay",
                "Всё, кроме основных полей, обложки и отмеченных частей"
            )),
            60.0,
            |ui| switch(ui, &mut p.clean),
        );
        if p.clean {
            ui.label(RichText::new(tr!("Keep:", "Оставлять:")).color(palette::text_weak()));
            toggles(ui, &mut p.keep, &TagPart::ALL, TagPart::label, |t| Some(part_hint(t)));
            ui.add_space(6.0);
            if let Some(plan) = sample {
                album_parts(ui, plan, &p.keep);
            }
        }
    });
    section(ui, tr!("Check", "Проверка"), |ui| {
        tall_row(
            ui,
            tr!("Every file must have", "Обязательные поля"),
            tr!("A file without one is pointed out", "Файл без такого поля отмечается"),
            300.0,
            |ui| toggles(ui, &mut p.required, &Need::ALL, Need::label, |_| None),
        );
    });
    section(ui, tr!("Writing the files", "Запись в файлы"), |ui| {
        row(
            ui,
            tr!("Take off \"read-only\"", "Снимать «только чтение»"),
            Some(tr!(
                "A file with the read-only attribute is not written otherwise",
                "Иначе файл с атрибутом «только чтение» не записывается"
            )),
            60.0,
            |ui| switch(ui, &mut p.clear_read_only),
        );
        divider(ui);
        row(
            ui,
            tr!("Remove ID3v1 and APE", "Удалять ID3v1 и APE"),
            Some(tr!(
                "An MP3 keeps its ID3v2 tag alone; off, they are written as the settings say",
                "У MP3 остаётся только ID3v2; если выключено — как в общих настройках"
            )),
            60.0,
            |ui| switch(ui, &mut p.only_id3v2),
        );
        divider(ui);
        row(
            ui,
            tr!("Remove old ID3v2 tags", "Удалять старые теги ID3v2"),
            Some(tr!(
                "Some MP3s hold a second ID3v2 tag after their own, left by another program; some players read it",
                "В некоторых MP3 после основного тега остался второй, от другой программы; часть плееров читает его"
            )),
            60.0,
            |ui| switch(ui, &mut p.old_id3v2),
        );
    });
}

/// Masks, one a line: edited as text, kept as a list. The lines are kept
/// as typed, an empty one too (the plan leaves those out): split by
/// `lines`, an Enter at the end was lost and no mask could be added.
fn masks_field(ui: &mut Ui, id: &str, masks: &mut Vec<String>) {
    let mut text = masks.join("\n");
    ui.horizontal_top(|ui| {
        let field = ui.add(
            egui::TextEdit::multiline(&mut text)
                .id_salt(id)
                .desired_rows(masks.len().clamp(3, 8))
                .desired_width(ui.available_width() - 40.0)
                .font(egui::TextStyle::Monospace),
        );
        let added = mask_fields_menu(ui, &mut text);
        if field.changed() || added {
            *masks = text.split('\n').map(|l| l.trim_end_matches('\r').to_owned()).collect();
        }
    });
}

/// What the masks read of `name`, as the plan does: the first that fits
/// it, and each field with its value. A mask that takes the folder above
/// too is left out: the name alone does not show it.
fn mask_example(masks: &[String], name: &str, underscores: bool) -> Option<String> {
    let name = if underscores { name.replace('_', " ") } else { name.to_owned() };
    let read = masks
        .iter()
        .filter(|m| !m.trim().is_empty() && !m.contains(['\\', '/']))
        .find_map(|m| prepare::read_name(m, &name))?;
    let fields: Vec<String> = read
        .iter()
        .filter(|(field, _)| field != "skip")
        .map(|(field, value)| {
            let label = crate::player::title_format::field_label(field).unwrap_or(field);
            format!("{} — {value}", label.to_lowercase())
        })
        .collect();
    Some(tr!(
        format!("For example, of \"{name}\": {}", fields.join(", ")),
        format!("Например, из «{name}»: {}", fields.join(", "))
    ))
}

/// The masks' example under their field.
fn show_example(ui: &mut Ui, example: Option<String>) {
    if let Some(text) = example {
        ui.add(egui::Label::new(RichText::new(text).size(font::NOTE).color(palette::text_weak())).truncate());
    }
}

fn read_tab(ui: &mut Ui, p: &mut Profile, sample: Option<&Plan>) {
    let stem = |f: &prepare::FilePlan| f.path.file_stem().map(|n| n.to_string_lossy().into_owned());
    let file = sample.and_then(|s| s.files.first()).and_then(stem);
    let folder = sample.map(|s| name_of(&s.folder));
    let of = |masks: &[String], name: &Option<String>, underscores: bool| {
        mask_example(masks, name.as_deref()?, underscores)
    };
    section(ui, tr!("Tags from the names", "Теги из имён"), |ui| {
        row(
            ui,
            tr!("Read the names", "Брать поля из имён"),
            Some(tr!(
                "By masks: a mask says what stands where in a name. As Tag&Rename's \"Get Tags from File Name\"",
                "По маскам: маска показывает, что где стоит в имени. Как «Get Tags from File Name» в Tag&Rename"
            )),
            60.0,
            |ui| switch(ui, &mut p.from_names),
        );
        if p.from_names {
            divider(ui);
            row(
                ui,
                tr!("Over the tags' values too", "Заменять и заполненные поля"),
                Some(tr!(
                    "Off: only empty fields are filled. On: a name read wins over the tag (\"Hunger: Part 1\" in the tag becomes \"Hunger - Part 1\" of the name)",
                    "Выключено — заполняются только пустые поля. Включено — прочитанное из имени заменяет значение тега («Hunger: Part 1» в теге станет «Hunger - Part 1» из имени)"
                )),
                60.0,
                |ui| switch(ui, &mut p.names_over_tags),
            );
            divider(ui);
            row(ui, tr!("_ read as a space", "_ считать пробелом"), None, 60.0, |ui| {
                switch(ui, &mut p.names_underscores)
            });
        }
    });
    if p.from_names {
        section(ui, tr!("Files' masks", "Маски имён файлов"), |ui| {
            ui.label(
                RichText::new(tr!(
                    "One a line; each file is read by the first that fits it.",
                    "По одной в строке; каждый файл читается первой подходящей."
                ))
                .size(font::NOTE)
                .color(palette::text_weak()),
            );
            masks_field(ui, "prepare_file_masks", &mut p.file_masks);
            show_example(ui, of(&p.file_masks, &file, p.names_underscores));
            ui.add_space(6.0);
        });
        section(ui, tr!("Folder's masks", "Маски имени папки"), |ui| {
            ui.label(
                RichText::new(tr!(
                    "One a line; the first that fits. The folder's %artist% is the album artist.",
                    "По одной в строке; берётся первая подходящая. %artist% папки — исполнитель альбома."
                ))
                .size(font::NOTE)
                .color(palette::text_weak()),
            );
            masks_field(ui, "prepare_folder_masks", &mut p.folder_masks);
            show_example(ui, of(&p.folder_masks, &folder, p.names_underscores));
            ui.add_space(6.0);
        });
    }
    ui.add_space(8.0);
    ui.label(
        RichText::new(tr!(
            "%year% is four digits, %track% and %disc% are digits; %skip% is a part not read. A \\ takes the folder above too: %artist%\\%year% - %album%. The masks for one album are also chosen in the preparation's window.",
            "%year% — четыре цифры, %track% и %disc% — цифры; %skip% — часть, которая не читается. \\ захватывает и папку выше: %artist%\\%year% - %album%. Маску для конкретного альбома можно задать и в окне подготовки."
        ))
        .size(font::NOTE)
        .color(palette::text_weak()),
    );
}

/// What a part of the tag is made of, each field named as the table
/// names it: "publisher, label, copyright…" left the user guessing what
/// the "…" held.
fn part_hint(part: TagPart) -> String {
    let mut names: Vec<String> = Vec::new();
    for key in part.keys() {
        let name = super::info::field_name(key);
        if !names.contains(&name) {
            names.push(name);
        }
    }
    if let Some(more) = part.more() {
        names.push(more.to_owned());
    }
    names.join(", ")
}

/// What the album's tags hold of each part, and whether it stays: the
/// parts' names alone did not say that "Release" keeps the publisher, the
/// ISRC and the barcode (the user's report).
fn album_parts(ui: &mut Ui, plan: &Plan, keep: &[TagPart]) {
    ui.label(RichText::new(tr!("In this album's tags:", "В тегах этого альбома:")).color(palette::text_weak()));
    if plan.parts.is_empty() {
        ui.label(
            RichText::new(tr!("nothing but the main fields", "ничего, кроме основных полей"))
                .size(font::NOTE)
                .color(palette::text_weak()),
        );
    }
    for (part, items) in &plan.parts {
        let stays = keep.contains(part);
        let mut names: Vec<String> = Vec::new();
        for name in items.iter().map(item_name) {
            if !names.contains(&name) {
                names.push(name);
            }
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.label(RichText::new(part.label()).size(font::NOTE).strong().color(palette::text()));
            ui.label(RichText::new("—").size(font::NOTE).color(palette::text_weak()));
            ui.label(RichText::new(names.join(", ")).size(font::NOTE).color(palette::text()));
            let (status, colour) = if stays {
                (tr!("· stays", "· остаётся"), palette::text_weak())
            } else {
                (tr!("· removed", "· удаляется"), palette::accent())
            };
            ui.label(RichText::new(status).size(font::NOTE).color(colour));
        });
    }
    ui.add_space(6.0);
}

fn genre_tab(ui: &mut Ui, p: &mut Profile) {
    section(ui, tr!("Genres in the tags", "Жанры в тегах"), |ui| {
        row(
            ui,
            tr!("The artist's genre", "Как у других альбомов исполнителя"),
            Some(tr!(
                "When the library holds other albums of the artist, their genre",
                "Если в библиотеке есть другие альбомы исполнителя, берётся их жанр"
            )),
            60.0,
            |ui| switch(ui, &mut p.genre_from_artist),
        );
        divider(ui);
        row(
            ui,
            tr!("Separated by", "Разделители в поле"),
            Some(tr!(
                "Any of these letters parts the genres of one field; empty: the field is one genre",
                "Любой из этих знаков разделяет жанры в одном поле; пусто — поле считается одним жанром"
            )),
            120.0,
            |ui| {
                ui.add(egui::TextEdit::singleline(&mut p.genre_split).desired_width(100.0));
            },
        );
        divider(ui);
        row(
            ui,
            tr!("Genres kept", "Оставлять жанров"),
            Some(tr!("The first ones of the list", "Первые из списка")),
            160.0,
            |ui| {
                let label = |n: u8| {
                    if n == 0 {
                        tr!("All", "Все").to_owned()
                    } else {
                        n.to_string()
                    }
                };
                choice(ui, "prepare_genre_count", &mut p.genre_count, &[0, 1, 2, 3], label, 140.0)
            },
        );
        divider(ui);
        row(
            ui,
            tr!("Written between them", "Записывать через"),
            Some(tr!("When more than one stays", "Если остаётся больше одного")),
            120.0,
            |ui| {
                let field = egui::TextEdit::singleline(&mut p.genre_join).desired_width(100.0);
                ui.add_enabled(p.genre_count != 1, field);
            },
        );
        divider(ui);
        row(
            ui,
            tr!("Spelt as the library", "Написание как в библиотеке"),
            Some(tr!(
                "\"modern metal\" becomes \"Modern Metal\" when the library or the usual genres spell it so",
                "«modern metal» становится «Modern Metal», если так он записан в библиотеке или в списке жанров"
            )),
            60.0,
            |ui| switch(ui, &mut p.genre_spelling),
        );
    });
    ui.add_space(8.0);
    ui.label(
        RichText::new(tr!(
            "The genre of one album can be typed or chosen in the preparation's window, whatever the preset.",
            "Жанр конкретного альбома можно ввести или выбрать в окне подготовки, каким бы ни был пресет."
        ))
        .size(font::NOTE)
        .color(palette::text_weak()),
    );
}

fn cover_tab(ui: &mut Ui, p: &mut Profile) {
    section(ui, tr!("The album's cover", "Обложка альбома"), |ui| {
        row(
            ui,
            tr!("Taken from", "Откуда берётся"),
            Some(tr!(
                "Another can be chosen or found on the internet in the preparation's window",
                "Другую можно выбрать или найти в интернете в окне подготовки"
            )),
            260.0,
            |ui| choice(ui, "prepare_cover_from", &mut p.cover_from, &CoverFrom::ALL, |c| c.label().to_owned(), 240.0),
        );
    });
    section(ui, tr!("Covers in the tags", "Обложка в тегах"), |ui| {
        row(ui, tr!("The tags' covers", "Обложки в тегах"), None, 260.0, |ui| {
            choice(ui, "prepare_tag_cover", &mut p.tag_cover, &TagCover::ALL, |t| t.label().to_owned(), 240.0)
        });
        if p.tag_cover == TagCover::Fitting {
            divider(ui);
            row(
                ui,
                tr!("Sides of one that fits", "Стороны подходящей обложки"),
                Some(tr!(
                    "A tag's cover that fits stays, and becomes the album's",
                    "Подходящая обложка в тегах остаётся и становится обложкой альбома"
                )),
                300.0,
                |ui| {
                    // Right to left.
                    ui.label(tr!("px", "пикс."));
                    // Each side's range ends at the other's value: crossed,
                    // no cover would fit and every one would be replaced.
                    let max_from = p.cover_min.max(100);
                    ui.add(egui::DragValue::new(&mut p.cover_max).range(max_from..=8192).speed(10));
                    ui.label(tr!("to", "до"));
                    let min_to = p.cover_max.max(50);
                    ui.add(egui::DragValue::new(&mut p.cover_min).range(50..=min_to).speed(10));
                    ui.label(tr!("from", "от"));
                },
            );
            divider(ui);
            row(ui, tr!("Size of one that fits", "Объём подходящей обложки"), None, 300.0, |ui| {
                ui.label(tr!("KB", "КБ"));
                ui.add(egui::DragValue::new(&mut p.cover_kb).range(10..=20_000).speed(10));
                ui.label(tr!("no more than", "не больше"));
            });
        }
        divider(ui);
        row(
            ui,
            tr!("Largest side put in", "Наибольшая сторона в тегах"),
            Some(tr!(
                "A larger picture is made smaller, as a JPEG",
                "Картинка больше уменьшается и сохраняется как JPEG"
            )),
            300.0,
            |ui| {
                // Right to left: one's own size's field, then the list.
                if let CoverSide::Custom(px) = p.cover_side {
                    ui.label(tr!("px", "пикс."));
                    let mut own = px;
                    let field = egui::DragValue::new(&mut own).range(CoverSide::OWN).speed(10);
                    if ui
                        .add(field)
                        .on_hover_text(tr!(
                            "100 to 8192 pixels: drag, or click and type",
                            "От 100 до 8192 пикселей: потяните или щёлкните и введите"
                        ))
                        .changed()
                    {
                        p.cover_side = CoverSide::Custom(own);
                    }
                }
                let own = tr!("Own…", "Свой…");
                let shown = if p.cover_side.is_custom() {
                    own.to_owned()
                } else {
                    p.cover_side.label()
                };
                egui::ComboBox::from_id_salt("prepare_side")
                    .width(150.0)
                    .selected_text(shown)
                    .show_level(ui, |ui| {
                        for side in CoverSide::ALL {
                            let on = !p.cover_side.is_custom() && p.cover_side == side;
                            if ui.selectable_label(on, side.label()).clicked() {
                                p.cover_side = side;
                            }
                        }
                        if ui.selectable_label(p.cover_side.is_custom(), own).clicked()
                            && !p.cover_side.is_custom()
                        {
                            p.cover_side = CoverSide::Custom(p.cover_side.pixels().unwrap_or(800));
                        }
                    });
            },
        );
    });
    section(ui, tr!("The cover's file in the folder", "Файл обложки в папке"), |ui| {
        row(
            ui,
            tr!("What it holds", "Что в нём"),
            Some(tr!(
                "Always a JPEG; the file of this name is no other file, whatever is chosen",
                "Всегда JPEG; файл с этим именем не считается прочим файлом, что бы ни было выбрано"
            )),
            260.0,
            |ui| choice(ui, "prepare_cover_file", &mut p.cover_file, &CoverFile::ALL, |f| f.label().to_owned(), 240.0),
        );
        divider(ui);
        row(
            ui,
            tr!("Its name", "Имя"),
            Some(tr!(
                "folder.jpg for Windows' Explorer and most players, cover.jpg for others; the album's fields can make it (.jpg is added)",
                "folder.jpg — для Проводника Windows и большинства плееров, cover.jpg — для других; имя можно собрать из полей альбома (.jpg добавляется)"
            )),
            300.0,
            |ui| {
                let fields = ["album", "albumartist", "artist", "year", "genre"];
                template_menu(ui, &mut p.cover_file_name, &prepare::COVER_FILE_NAMES, &fields);
                ui.add(egui::TextEdit::singleline(&mut p.cover_file_name).desired_width(240.0));
            },
        );
    });
}

/// The "+" menu of a template: ready ones, each put in place of the text,
/// then the fields to add to it.
fn template_menu(ui: &mut Ui, text: &mut String, ready: &[&str], fields: &[&str]) {
    let heading = |ui: &mut Ui, text: &str| {
        ui.label(RichText::new(text).size(font::NOTE).color(palette::text_weak()));
    };
    ui.menu_button("+", |ui| {
        heading(ui, tr!("Ready ones", "Готовые"));
        for name in ready {
            if ui.button(*name).clicked() {
                *text = (*name).to_owned();
                ui.close();
            }
        }
        ui.separator();
        heading(ui, tr!("Add a field", "Добавить поле"));
        for field in fields {
            let name = crate::player::title_format::field_label(field).unwrap_or(field);
            if ui.button(format!("{name}  %{field}%")).clicked() {
                text.push_str(&format!("%{field}%"));
                ui.close();
            }
        }
    })
    .response
    .on_hover_text(tr!("Ready names and the fields to add", "Готовые имена и поля для вставки"));
}

/// The names' ready templates.
const FILE_NAMES: [&str; 5] = [
    "%track% - %title%",
    "%track%. %title%",
    "%track% %title%",
    "%track% - %artist% - %title%",
    "%artist% - %title%",
];
const FOLDER_NAMES: [&str; 5] = [
    "(%year%) %album%",
    "%year% - %album%",
    "%albumartist% - %year% - %album%",
    "%albumartist% - %album%",
    "%album%",
];

/// A template's field: the text, the menu of the ready ones and the
/// fields, and its result for the album's first file.
fn template(ui: &mut Ui, label: &str, text: &mut String, ready: &[&str], example: Option<String>) {
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        // At the left of its column, as the rows' names above (`add_sized`
        // centred it).
        ui.allocate_ui_with_layout(vec2(150.0, 20.0), Layout::left_to_right(Align::Center), |ui| {
            ui.set_width(150.0);
            ui.add(egui::Label::new(RichText::new(label).color(palette::text_weak())).truncate());
        });
        ui.add(egui::TextEdit::singleline(text).desired_width(ui.available_width() - 40.0));
        let fields = ["track", "title", "artist", "album", "albumartist", "year", "disc", "genre"];
        template_menu(ui, text, ready, &fields);
    });
    if let Some(example) = example {
        ui.horizontal(|ui| {
            ui.add_space(158.0);
            ui.label(
                RichText::new(tr!(format!("e.g. {example}"), format!("Например: {example}")))
                    .size(font::NOTE)
                    .color(palette::text_weak()),
            );
        });
    }
}

fn names_tab(ui: &mut Ui, p: &mut Profile, sample: Option<&Plan>) {
    let (file_example, folder_example) = name_examples(sample);
    section(ui, tr!("Files", "Файлы"), |ui| {
        row(ui, tr!("Rename the files", "Переименовывать файлы"), None, 60.0, |ui| {
            switch(ui, &mut p.rename_files)
        });
        if p.rename_files {
            template(ui, tr!("Template", "Шаблон"), &mut p.file_name, &FILE_NAMES, file_example);
            template(ui, tr!("Several artists", "Разные исполнители"), &mut p.file_name_various, &FILE_NAMES, None);
            ui.add_space(6.0);
        }
    });
    section(ui, tr!("Folder", "Папка"), |ui| {
        row(ui, tr!("Rename the folder", "Переименовывать папку"), None, 60.0, |ui| {
            switch(ui, &mut p.rename_folder)
        });
        if p.rename_folder {
            template(ui, tr!("Template", "Шаблон"), &mut p.folder_name, &FOLDER_NAMES, folder_example);
            ui.add_space(6.0);
        }
    });
    section(ui, tr!("Both", "Общее"), |ui| {
        row(ui, tr!("Spaces as underscores", "Пробелы — подчёркивания"), None, 60.0, |ui| {
            switch(ui, &mut p.underscores)
        });
    });
    replacements(ui, &mut p.replacements);
    ui.add_space(8.0);
    ui.label(
        RichText::new(tr!(
            "[ ] shows its part only when a field in it has something; several discs in one folder get %disc%- before the name.",
            "[ ] показывает свою часть, только если поле в ней не пустое; при нескольких дисках в одной папке к имени добавляется %disc%-."
        ))
        .size(font::NOTE)
        .color(palette::text_weak()),
    );
}

/// The names' table of replacements, as Tag&Rename's: each row what and
/// by what (empty: dropped), in order; a row added, removed, the table
/// set back to the default.
fn replacements(ui: &mut Ui, table: &mut Vec<prepare::Replacement>) {
    section(ui, tr!("Replacements in the names", "Замена символов в именах"), |ui| {
        // Folded by default (the user's wish: nine rows took the tab);
        // its heading says how many and of what.
        let what: Vec<&str> = table.iter().map(|r| r.from.as_str()).filter(|f| !f.is_empty()).collect();
        let what = if what.is_empty() { String::new() } else { format!(" ({})", what.join(" ")) };
        let title = tr!(
            format!("Replacements: {}{what}", table.len()),
            format!("Замен: {}{what}", table.len())
        );
        ui.add_space(4.0);
        egui::CollapsingHeader::new(RichText::new(title).color(palette::text()))
            .id_salt("prepare_replacements")
            .default_open(false)
            .show(ui, |ui| {
                ui.add_space(6.0);
                ui.label(
                    RichText::new(tr!(
                        "In order, in the files', the folder's and the cover's file's names; an empty replacement drops it. A letter Windows refuses (\\ / : * ? \" < > |) left after them is dropped.",
                        "По порядку, в именах файлов, папки и файла обложки; пустая замена удаляет символ. Недопустимый в Windows символ (\\ / : * ? \" < > |), оставшийся после замен, удаляется."
                    ))
                    .size(font::NOTE)
                    .color(palette::text_weak()),
                );
                ui.add_space(4.0);
                let mut remove = None;
                for (i, r) in table.iter_mut().enumerate() {
                    divider(ui);
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut r.from)
                                .desired_width(70.0)
                                .hint_text(tr!("what", "что")),
                        );
                        ui.label(RichText::new("»").color(palette::text_weak()));
                        ui.add(
                            egui::TextEdit::singleline(&mut r.to)
                                .desired_width(160.0)
                                .hint_text(tr!("(dropped)", "(удаляется)")),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if super::settings::tool(
                                ui,
                                tr!("Remove the row", "Удалить строку"),
                                true,
                                Icon::Close,
                            )
                            .clicked()
                            {
                                remove = Some(i);
                            }
                        });
                    });
                    ui.add_space(4.0);
                }
                if let Some(i) = remove {
                    table.remove(i);
                }
                divider(ui);
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.button(tr!("Add", "Добавить")).clicked() {
                        table.push(prepare::Replacement::default());
                    }
                    if ui
                        .button(tr!("Default", "По умолчанию"))
                        .on_hover_text(tr!(
                            "A colon dropped; / \\ | a hyphen; \" an apostrophe; ? * < > dropped",
                            "Двоеточие удаляется; / \\ | — дефис; \" — апостроф; ? * < > удаляются"
                        ))
                        .clicked()
                    {
                        *table = prepare::default_replacements();
                    }
            });
            ui.add_space(6.0);
            });
        ui.add_space(4.0);
    });
}

fn folder_tab(ui: &mut Ui, p: &mut Profile) {
    section(ui, tr!("The folder's other files", "Прочие файлы папки"), |ui| {
        row(
            ui,
            tr!("Other files", "Прочие файлы"),
            Some(tr!(
                "Every file of the folder but the album's audio and the cover's file: scans, .cue, .log, .m3u, .nfo, Thumbs.db…",
                "Все файлы папки, кроме аудио альбома и файла обложки: сканы, .cue, .log, .m3u, .nfo, Thumbs.db…"
            )),
            220.0,
            |ui| choice(ui, "prepare_extras", &mut p.extras, &Extras::ALL, |e| e.label().to_owned(), 200.0),
        );
        if p.extras == Extras::Folder {
            divider(ui);
            row(ui, tr!("Subfolder", "Подпапка"), None, 220.0, |ui| {
                ui.add(egui::TextEdit::singleline(&mut p.extras_folder).desired_width(200.0));
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(code: &str, value: &str) -> Item {
        Item {
            part: TagPart::Links,
            code: code.to_owned(),
            key: None,
            value: value.to_owned(),
        }
    }

    fn plan() -> Plan {
        let file = |n: usize| prepare::FilePlan {
            path: PathBuf::from(format!("{n}.mp3")),
            fields: vec![
                (edit::Key::Track, n.to_string(), format!("0{n}")),
                (edit::Key::Year, "2005-01-01".into(), "2005".into()),
            ],
            removed: vec![item("TXXX:shop", "a shop"), item("TXXX:shop", "a shop")],
            ..Default::default()
        };
        let mut files: Vec<prepare::FilePlan> = (1..=5).map(file).collect();
        // One without the year's change, one not written.
        files[1].fields.pop();
        files[4].skip = Some("why".into());
        Plan {
            files,
            ..Default::default()
        }
    }

    /// Each change once, with its files counted: a field of one file held
    /// twice is one file's.
    #[test]
    fn the_files_changes_are_gathered() {
        let all = gathered(&plan());
        let said: Vec<(&str, usize)> = all.iter().map(|g| (g.name.as_str(), g.files)).collect();
        assert_eq!(said, [(edit::Key::Year.label(), 3), (edit::Key::Track.label(), 4), ("shop", 4)]);
        assert_eq!(several(all[1].after.as_ref().unwrap()), "01, 02, 03, …");
        assert_eq!((several(&all[0].before), all[0].before.len()), ("2005-01-01".into(), 1));
        assert!(all[2].after.is_none() && all[2].before == ["a shop"]);
        assert_eq!(several(&[String::new()]), "—");
    }

    fn window(ctx: &egui::Context) -> PrepareWindow {
        let sound = Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/audio/chirp.m4a");
        let mut window = PrepareWindow::default();
        window.open(ctx, vec![sound, PathBuf::from("none.mp3")], "An album".into(), Known::default(), None);
        window.wait();
        window
    }

    fn frame(ctx: &egui::Context, window: &mut PrepareWindow, settings: &mut Settings, size: egui::Vec2) {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(pos2(0.0, 0.0), size)),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            let ctx = ui.ctx().clone();
            window.show(&ctx, settings);
        });
        out.textures_delta.clear();
    }

    /// Either table, the names' part unfolded, at any size of the
    /// program's window.
    #[test]
    fn any_size_is_laid_out() {
        let mut settings = Settings::default();
        for (w, h) in [(1.0, 1.0), (420.0, 300.0), (900.0, 560.0), (4000.0, 90.0), (1280.0, 800.0)] {
            for by_file in [false, true] {
                let ctx = egui::Context::default();
                let mut window = window(&ctx);
                window.unfold(&ctx, by_file);
                for _ in 0..3 {
                    frame(&ctx, &mut window, &mut settings, vec2(w, h));
                }
                assert!(window.open);
                // The file that is not there, said once.
                let (.., plan) = window.plan.as_ref().unwrap();
                let said = plan.files.iter().find_map(|f| f.skip.as_deref()).unwrap();
                assert_eq!(plan.warnings.iter().filter(|w| w.contains(said)).count(), 1);
            }
        }
    }

    /// The report at any size, with errors and without; the files played
    /// are where they are now.
    #[test]
    fn the_report_is_laid_out() {
        let mut settings = Settings::default();
        for (w, h) in [(1.0, 1.0), (420.0, 300.0), (900.0, 560.0), (4000.0, 90.0), (1280.0, 800.0)] {
            for wrong in [false, true] {
                let ctx = egui::Context::default();
                let mut window = window(&ctx);
                window.pretend(wrong);
                window.shelf = Some(Shelf { folder: r"D:\Music\Somebody".into(), there: true, albums: 3 });
                if wrong {
                    window.shelved = Some(Err("why".into()));
                }
                for _ in 0..3 {
                    frame(&ctx, &mut window, &mut settings, vec2(w, h));
                }
                assert!(window.open && window.outcome.is_some());
            }
        }
        let plan = plan();
        let outcome = Outcome {
            moved: vec![("2.mp3".into(), "new/02.mp3".into())],
            ..Default::default()
        };
        let now = files_now(&outcome, Some(&plan), None);
        assert_eq!(now.len(), 5);
        assert_eq!((&now[0], &now[1]), (&PathBuf::from("1.mp3"), &PathBuf::from("new/02.mp3")));
        let moved = shelve::Moved { from: "new".into(), to: "there/new".into(), left: 0 };
        let now = files_now(&outcome, Some(&plan), Some(&moved));
        assert_eq!((&now[0], &now[1]), (&PathBuf::from("1.mp3"), &PathBuf::from("there/new/02.mp3")));
    }

    /// The editor's every tab at any size; its undo puts the presets back.
    #[test]
    fn the_presets_editor_is_laid_out_and_undone() {
        let mut settings = Settings::default();
        for (w, h) in [(1.0, 1.0), (420.0, 300.0), (900.0, 560.0), (1280.0, 800.0)] {
            let ctx = egui::Context::default();
            let mut window = window(&ctx);
            window.editor.open = true;
            for tab in Tab::ALL {
                window.editor.tab = tab;
                for _ in 0..2 {
                    frame(&ctx, &mut window, &mut settings, vec2(w, h));
                }
            }
            assert!(window.editor.open && window.editor.was.as_ref().unwrap().0 == settings.prepare_presets);
        }
    }

    /// The words of the overview follow the preset.
    #[test]
    fn a_preset_is_told_in_words() {
        let mut p = Profile::default();
        assert!(cover_words(&p).contains("1500") && !genre_words(&p).contains('1'));
        assert!(clean_words(&p).contains("MusicBrainz"));
        assert!(clean_words(&p).contains(&TagPart::Composer.label().to_lowercase()));
        let (tags, read) = (tags_words(&p), read_words(&p));
        p = Profile {
            track: TrackFormat::Keep,
            album_title: false,
            year_only: false,
            unify: Vec::new(),
            clean: false,
            from_names: false,
            tag_cover: TagCover::Keep,
            ..p
        };
        assert_ne!(tags_words(&p), tags);
        assert_ne!(read_words(&p), read);
        assert!(!cover_words(&p).contains("1500"));
        assert_eq!(sentence(&["года".into(), "б".into()], "-"), "Года; б");
        assert_eq!(sentence(&[], "-"), "-");
        assert_eq!(name_words(true, "%album%", None).matches("%album%").count(), 1);
    }

    #[test]
    fn the_masks_show_what_they_read() {
        let masks = ["".to_owned(), r"%artist%\%title%".to_owned(), "%track% - %title%".to_owned()];
        let said = mask_example(&masks, "01_-_A_Song", true).unwrap();
        assert!(said.contains("01") && said.ends_with("A Song"), "{said}");
        assert_eq!(mask_example(&masks, "A Song", true), None);
    }

    /// A cover found on the internet is the album's this time, taken twice
    /// one candidate; what is no picture is not taken.
    #[test]
    fn a_cover_found_is_the_albums() {
        let ctx = egui::Context::default();
        let mut settings = Settings::default();
        let mut window = window(&ctx);
        let size = vec2(1280.0, 800.0);
        frame(&ctx, &mut window, &mut settings, size);
        window.cover_found(Arc::new(b"no picture".to_vec()));
        assert!(window.this.cover.is_none());
        let mut jpeg = std::io::Cursor::new(Vec::new());
        image::RgbImage::from_pixel(600, 600, image::Rgb([90, 40, 160]))
            .write_to(&mut jpeg, image::ImageFormat::Jpeg)
            .unwrap();
        let jpeg = Arc::new(jpeg.into_inner());
        let before = window.source.as_ref().unwrap().candidates.len();
        window.cover_found(jpeg.clone());
        window.cover_found(jpeg);
        assert_eq!(window.source.as_ref().unwrap().candidates.len(), before + 1);
        frame(&ctx, &mut window, &mut settings, size);
        let (.., plan) = window.plan.as_ref().unwrap();
        let cover = plan.cover.as_ref().unwrap();
        assert!(plan.cover_chosen && cover.kind == Kind::Found && cover.size == (600, 600));
        assert!(plan.files[0].cover, "into the tags");
    }
}
