//! The album's preparation window ("Prepare the album…" in an album's
//! menu, "Prepare an album from a folder…" in the folders' menu): the
//! preset in use, and what it would do as a table of each file's fields
//! before and after (`library::prepare::plan`, worked out again at every
//! change of the preset), Apply at the bottom, then what was done. The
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
use crate::palette;
use crate::settings::{CoverSide, Settings};
use crate::ui::icons::{self, Icon};
use crate::ui::settings::{LevelCombo, card, divider, round_widgets, row, section, switch, tall_row};

/// The window's size, when the program's window has room for it.
const SIZE: egui::Vec2 = vec2(980.0, 700.0);
/// The room the buttons under the table take (Cancel and Apply, or
/// Open the folder and Close).
const BUTTONS: f32 = 250.0;
/// The table's first column: the field's name.
const NAME: f32 = 150.0;
/// The window's rows' names (preset, album, genre, masks), so that what
/// follows them lines up.
const ROW_NAME: f32 = 112.0;
/// The preset editor's size.
const EDITOR: egui::Vec2 = vec2(900.0, 640.0);
/// The editor's list of presets.
const LIST: f32 = 200.0;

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
    /// The genre typed for this album.
    own_genre: String,
    /// The masks typed for this album.
    own_file_mask: String,
    own_folder_mask: String,
    /// The plan for the profile and the choices it was made of.
    plan: Option<(Profile, ThisAlbum, Arc<Plan>)>,
    /// The covers made ready for the tags, by candidate and side.
    made: HashMap<(usize, Option<u32>), Option<Made>>,
    applying: Option<Applying>,
    outcome: Option<Outcome>,
    /// Apply was clicked: the app starts it (`start`).
    start_asked: bool,
    /// The files that change alone.
    only_changes: bool,
    editor: PresetEditor,
    /// The covers' pictures, for the table and the chooser.
    thumbs: Thumbs,
    /// The cover chooser is open (`cover_picker`), and why the picture
    /// clicked in it was not taken.
    picking: bool,
    pick_error: Option<String>,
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
        if paths.is_empty() || self.applying.is_some() {
            return;
        }
        *self = PrepareWindow {
            open: true,
            title,
            known,
            only_changes: self.only_changes,
            ..PrepareWindow::default()
        };
        // `METALAMP_PREPARE_TAB=tags|read|genre|cover|names|folder`: the presets'
        // editor on that tab (GUI checks).
        if let Ok(tab) = std::env::var("METALAMP_PREPARE_TAB") {
            self.editor.open = true;
            self.editor.tab = match tab.as_str() {
                "genre" => Tab::Genre,
                "read" => Tab::Read,
                "cover" => Tab::Cover,
                "names" => Tab::Names,
                "folder" => Tab::Folder,
                _ => Tab::Tags,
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

    /// The program ends: a preparation under way is waited for (cut
    /// short between a file's two renames, it left a `.metalamp-tmp`
    /// name), and what it did given back.
    pub fn finish(&mut self) -> Option<Outcome> {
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
            && let Ok(mut source) = rx.try_recv()
        {
            source.known = std::mem::take(&mut self.known);
            self.made = std::mem::take(&mut source.made);
            self.source = Some(Arc::new(source));
            self.reading = None;
        }
        self.thumbs.poll(ctx);
        if let Some(applying) = &self.applying {
            if let Ok(outcome) = applying.answer.try_recv() {
                shown.done = Some(outcome.clone());
                self.outcome = Some(outcome);
                self.applying = None;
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

        let busy = self.applying.is_some();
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
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(tr!("Prepare the album", "Подготовка альбома"))
                            .size(20.0)
                            .strong()
                            .color(palette::text_bright()),
                    );
                    ui.add(
                        egui::Label::new(RichText::new(&self.title).size(font::HEAD).color(palette::text_weak()))
                            .truncate(),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if !busy {
                            close |= super::close_cross(ui);
                        }
                    });
                });
                ui.add_space(4.0);
                // Under the heading: the preset's, the album's, the genre's
                // and the two masks' rows.
                let body = (size.y - 250.0).max(200.0);
                if let Some(outcome) = &self.outcome {
                    let plan = self.plan.as_ref().map(|(_, _, p)| p.clone());
                    report(ui, outcome, plan.as_deref(), body);
                } else {
                    ui.add_enabled_ui(!busy, |ui| {
                        ui.horizontal(|ui| {
                            row_name(ui, tr!("Preset", "Пресет"));
                            let names: Vec<String> =
                                settings.prepare_presets.iter().map(|p| p.name.clone()).collect();
                            egui::ComboBox::from_id_salt("prepare_preset")
                                .width(220.0)
                                .selected_text(settings.prepare_preset.clone())
                                .show_level(ui, |ui| {
                                    for name in names {
                                        if ui
                                            .selectable_label(settings.prepare_preset == name, &name)
                                            .clicked()
                                        {
                                            settings.prepare_preset = name;
                                            shown.changed = true;
                                        }
                                    }
                                });
                            if ui.button(tr!("Edit the presets…", "Настроить пресеты…")).clicked() {
                                self.editor.open = true;
                            }
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.checkbox(
                                    &mut self.only_changes,
                                    tr!("Only the files that change", "Только изменяемые файлы"),
                                );
                            });
                        });
                    });
                    ui.add_enabled_ui(!busy, |ui| {
                        self.album_row(ui);
                        self.genre_row(ui);
                        self.mask_row(ui, false);
                        self.mask_row(ui, true);
                    });
                    ui.add_space(4.0);
                    match (&self.plan, &self.source) {
                        (Some((profile, _, plan)), Some(source)) => {
                            let covers = Covers {
                                source,
                                thumbs: &mut self.thumbs,
                                touches: profile.tag_cover != TagCover::Keep || profile.cover_file != CoverFile::Keep,
                                pick: &mut self.picking,
                            };
                            preview(ui, plan, covers, body - 30.0, self.only_changes, &mut self.this)
                        }
                        _ => {
                            ui.allocate_ui(vec2(ui.available_width(), body), |ui| {
                                ui.set_min_height(body);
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
                        } else if self.outcome.is_none()
                            && let Some((_, _, plan)) = &self.plan
                        {
                            ui.add(egui::Label::new(RichText::new(summary(plan)).color(palette::text_weak())).truncate());
                        }
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if let Some(outcome) = &self.outcome {
                            close |= ui
                                .add(egui::Button::new(tr!("Close", "Закрыть")).min_size(vec2(90.0, 0.0)))
                                .clicked();
                            let folder = outcome
                                .folder
                                .as_ref()
                                .map(|(_, new)| new.clone())
                                .or_else(|| self.plan.as_ref().map(|(_, _, p)| p.folder.clone()));
                            if let Some(folder) = folder
                                && ui.button(tr!("Open the folder", "Открыть папку")).clicked()
                            {
                                crate::win::shell_open(&folder);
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
            self.source = None;
            self.plan = None;
            self.made.clear();
            self.picking = false;
            self.thumbs = Thumbs::default();
        }
        shown
    }

    /// The album's genre this time: as the preset says, as it is, or one's
    /// own (typed, or chosen among the library's); then what most files
    /// have now and will have.
    fn genre_row(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            row_name(ui, tr!("Genre", "Жанр"));
            let mode = match &self.this.genre {
                GenreChoice::Preset => 0,
                GenreChoice::Keep => 1,
                GenreChoice::Own(_) => 2,
            };
            if ui
                .selectable_label(mode == 0, tr!("By the preset", "По пресету"))
                .clicked()
            {
                self.this.genre = GenreChoice::Preset;
            }
            if ui.selectable_label(mode == 1, tr!("As it is", "Как есть")).clicked() {
                self.this.genre = GenreChoice::Keep;
            }
            if ui.selectable_label(mode == 2, tr!("Own", "Свой")).clicked() {
                if self.own_genre.is_empty()
                    && let Some((_, _, plan)) = &self.plan
                {
                    self.own_genre = plan.genre.1.clone();
                }
                self.this.genre = GenreChoice::Own(self.own_genre.clone());
            }
            if mode == 2 {
                let field = ui.add(
                    egui::TextEdit::singleline(&mut self.own_genre)
                        .desired_width(260.0)
                        .hint_text(tr!("the album's genre", "жанр альбома")),
                );
                let genres = self.source.as_ref().map(|s| s.known.genres.clone()).unwrap_or_default();
                // The genres like what the field holds (each of its parts:
                // "Acoustic / Melodic Modern Metal" is two), then all of
                // them: the whole text matched none, and the menu was empty.
                let parts: Vec<String> = self
                    .own_genre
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
                let mut chosen = None;
                ui.menu_button(tr!("Choose…", "Выбрать…"), |ui| {
                    ui.set_min_width(220.0);
                    egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                        let mut item = |ui: &mut Ui, g: &String| {
                            if ui.button(g).clicked() {
                                chosen = Some(g.clone());
                                ui.close();
                            }
                        };
                        if !like.is_empty() {
                            ui.label(
                                RichText::new(tr!("Like the field", "Похожие"))
                                    .size(font::NOTE)
                                    .color(palette::text_weak()),
                            );
                            for g in &like {
                                item(ui, g);
                            }
                            ui.separator();
                            ui.label(
                                RichText::new(tr!("All the genres", "Все жанры"))
                                    .size(font::NOTE)
                                    .color(palette::text_weak()),
                            );
                        }
                        for g in &genres {
                            item(ui, g);
                        }
                    });
                })
                .response
                .on_hover_text(tr!("The library's genres", "Жанры библиотеки"));
                // Only what is typed or chosen sets one's own genre: a click
                // on "By the preset" or "As it is" in this frame stands.
                let picked = chosen.is_some();
                if let Some(g) = chosen {
                    self.own_genre = g;
                }
                if field.changed() || picked {
                    self.this.genre = GenreChoice::Own(self.own_genre.clone());
                }
            }
            if let Some((_, _, plan)) = &self.plan {
                let (before, after) = &plan.genre;
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let colour = if before == after {
                        palette::text_weak()
                    } else {
                        palette::accent()
                    };
                    let dash = |t: &str| if t.is_empty() { "—".to_owned() } else { t.to_owned() };
                    ui.add(egui::Label::new(RichText::new(dash(after)).color(colour)).truncate());
                    ui.label(RichText::new("»").color(palette::text_weak()));
                    ui.add(
                        egui::Label::new(RichText::new(dash(before)).color(palette::text()))
                            .truncate(),
                    );
                });
            }
        });
    }
}

impl PrepareWindow {
    /// The album, its artist and year: what most files will have, and a
    /// value typed goes into every file (in the accent, with a × to go
    /// back to what the preset makes).
    fn album_row(&mut self, ui: &mut Ui) {
        // Shown while the tags are read too, empty, so the window does not
        // jump when they come.
        let plan = self.plan.as_ref().map(|(_, _, p)| p.clone());
        let planned = |f: fn(&Plan) -> &String| plan.as_deref().map(f).cloned().unwrap_or_default();
        ui.horizontal(|ui| {
            let fields = [
                (edit::Key::Album, planned(|p| &p.album), 0.45),
                (edit::Key::AlbumArtist, planned(|p| &p.album_artist), 0.35),
                (edit::Key::Year, planned(|p| &p.year), 0.0),
            ];
            // The fields share what the labels and the year leave.
            let room = (ui.available_width() - 420.0).max(200.0);
            for (n, (key, planned, share)) in fields.into_iter().enumerate() {
                if n == 0 {
                    row_name(ui, key.label());
                } else {
                    ui.label(key.label());
                }
                let Some(slot) = self.this.own_mut(key) else {
                    continue;
                };
                let typed = slot.is_some();
                let mut text = slot.clone().unwrap_or(planned);
                let width = if share > 0.0 { room * share } else { 50.0 };
                let mut field = egui::TextEdit::singleline(&mut text).desired_width(width);
                if typed {
                    field = field.text_color(palette::accent());
                }
                let resp = ui.add(field).on_hover_text(tr!(
                    "What most files will have; a value typed goes into every file",
                    "Что будет у большинства файлов; введённое значение ставится во все файлы"
                ));
                if resp.changed() {
                    *slot = Some(text);
                }
                if typed
                    && super::settings::tool(
                        ui,
                        tr!("As the preset makes it", "Как получается по пресету"),
                        true,
                        Icon::RotateLeft,
                    )
                    .clicked()
                {
                    *slot = None;
                }
                ui.add_space(6.0);
            }
        });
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
                tr!("Folder's name", "Имя папки")
            } else {
                tr!("Files' names", "Имена файлов")
            };
            row_name(ui, label).on_hover_text(tr!(
                "Fields read from the names by masks (the preset's tab \"From the names\")",
                "Поля берутся из имён по маскам (вкладка «Из имён» пресета)"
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
    let total = plan.files.len();
    let mut parts = vec![tr!(
        format!("tags written: {} of {total} {}", plan.writes(), files_word(total)),
        format!(
            "теги записываются: {} из {total} {}",
            plan.writes(),
            crate::i18n::ru_plural(total as u64, "файла", "файлов", "файлов")
        )
    )];
    if plan.renames() > 0 {
        parts.push(tr!(
            format!("files renamed: {}", plan.renames()),
            format!("файлов переименовывается: {}", plan.renames())
        ));
    }
    if plan.new_folder.is_some() {
        parts.push(tr!("the folder renamed", "папка переименовывается").to_owned());
    }
    if plan.cover_file.is_some() {
        let name = cover_file_name(plan);
        parts.push(tr!(format!("{name} written"), format!("{name} записывается")));
    }
    if !plan.extras.is_empty() {
        parts.push(tr!(
            format!("other files {}: {}", extras_where(plan), plan.extras.len()),
            format!("прочие файлы {}: {}", extras_where(plan), plan.extras.len())
        ));
    }
    parts.join(" · ")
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

/// The table's columns: the field's name, before, after.
fn widths(ui: &Ui) -> [f32; 3] {
    let rest = ((ui.available_width() - NAME - 16.0) / 2.0).max(80.0);
    [NAME, rest, rest]
}

/// A row of the table: its three cells, and a tooltip for its name (the
/// tag's own code of a field removed).
struct Row {
    cells: [RichText; 3],
    hint: Option<String>,
}

impl From<[RichText; 3]> for Row {
    fn from(cells: [RichText; 3]) -> Row {
        Row { cells, hint: None }
    }
}

/// A row of the table: each cell cut with "…" to its column (whole in
/// the tooltip); `hint` the tooltip of the name and the new value.
fn table_row(ui: &mut Ui, widths: [f32; 3], cells: [RichText; 3], hint: Option<&str>) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        for (i, (w, text)) in widths.into_iter().zip(cells).enumerate() {
            ui.allocate_ui_with_layout(vec2(w, 18.0), Layout::left_to_right(Align::Center), |ui| {
                ui.set_width(w);
                let resp = ui.add(egui::Label::new(text).truncate());
                if i != 1
                    && let Some(hint) = hint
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
fn group(ui: &mut Ui, heading: &str, note: RichText, rows: Vec<Row>, more: impl FnOnce(&mut Ui, [f32; 3])) {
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
                let w = widths(ui);
                for row in rows {
                    table_row(ui, w, row.cells, row.hint.as_deref());
                }
            }
            let w = widths(ui);
            more(ui, w);
        });
    ui.add_space(4.0);
}

/// What the plan would do: the warnings, the album (folder, cover, other
/// files), then each file, as the fields before and after.
/// What the table's cover rows need beside the plan.
struct Covers<'a> {
    source: &'a Source,
    thumbs: &'a mut Thumbs,
    /// The preset changes the tags' covers or the cover's file.
    touches: bool,
    /// "Choose…" clicked.
    pick: &'a mut bool,
}

fn preview(ui: &mut Ui, plan: &Plan, covers: Covers, height: f32, only_changes: bool, this: &mut ThisAlbum) {
    let kept = &mut this.extras_kept;
    let cover = &mut this.cover;
    for w in &plan.warnings {
        ui.label(RichText::new(w).size(font::NOTE).color(palette::error()));
    }
    // The columns' names, over the table.
    ui.horizontal(|ui| {
        ui.add_space(10.0);
        let w = widths(ui);
        let head = |t: &str| RichText::new(t).size(font::NOTE).strong().color(palette::text_weak());
        table_row(
            ui,
            [w[0], w[1], w[2] - 10.0],
            [
                head(tr!("Field", "Поле")),
                head(tr!("Before", "Было")),
                head(tr!("After", "Станет")),
            ],
            None,
        );
    });
    let height = (height - 24.0 - 18.0 * plan.warnings.len() as f32).max(120.0);
    egui::ScrollArea::vertical()
        .id_salt("prepare_preview")
        .max_height(height)
        .min_scrolled_height(height)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            // The album.
            let mut rows = Vec::new();
            let folder = name_of(&plan.folder);
            match &plan.new_folder {
                Some(to) => {
                    // Made anew from the tags by the template: the old name
                    // is not cut, it is replaced.
                    let made = tr!(
                        format!("Made from the tags by the template \"{}\"", plan.folder_template),
                        format!("Собрано из тегов по шаблону «{}»", plan.folder_template)
                    );
                    let hint = match cut_hint(plan) {
                        Some(cut) => format!("{made}\n\n{cut}"),
                        None => made,
                    };
                    let mut row = change(tr!("Folder", "Папка"), &folder, &name_of(to));
                    row.hint = Some(hint);
                    rows.push(row);
                }
                None if !plan.folder_unnamed.is_empty() => rows.push(kept_name(
                    tr!("Folder", "Папка"),
                    &folder,
                    &plan.folder_unnamed,
                )),
                None => rows.push(same(tr!("Folder", "Папка"), &folder)),
            }
            group(
                ui,
                tr!("Album", "Альбом"),
                RichText::new(tr!(
                    format!("{} {}", plan.files.len(), files_word(plan.files.len())),
                    format!("файлов: {}", plan.files.len())
                ))
                .color(palette::text_weak()),
                rows,
                |ui, w| {
                    extras_row(ui, w, plan, kept);
                    cover_rows(
                        ui,
                        w,
                        plan,
                        covers.source,
                        covers.thumbs,
                        covers.touches,
                        cover,
                        covers.pick,
                    )
                },
            );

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
                    let read = read_hint(plan, f, *key);
                    let cut = (*key == edit::Key::Album).then(|| cut_hint(plan)).flatten();
                    row.hint = match (read, cut) {
                        (Some(r), Some(c)) => Some(format!("{r}\n\n{c}")),
                        (r, c) => r.or(c),
                    };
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
                    None if !f.changes() => {
                        RichText::new(tr!("as it is", "без изменений")).color(palette::text_weak())
                    }
                    None => {
                        let n = f.fields.len()
                            + usize::from(f.rename.is_some())
                            + f.removed.len()
                            + usize::from(f.cover)
                            + usize::from(f.other_tags)
                            + f.old_tags.len();
                        RichText::new(tr!(format!("changes: {n}"), format!("изменений: {n}")))
                            .color(palette::accent())
                    }
                };
                group(ui, &name_of(&f.path), note, rows, |_, _| {});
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
fn extras_row(ui: &mut Ui, w: [f32; 3], plan: &Plan, kept: &mut Vec<PathBuf>) {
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

/// What was done: a heading with a mark, a card of what each step did,
/// the errors in a card of their own, the journal under them.
fn report(ui: &mut Ui, outcome: &Outcome, plan: Option<&Plan>, height: f32) {
    egui::ScrollArea::vertical()
        .id_salt("prepare_report")
        .max_height(height)
        .min_scrolled_height(height)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let failed = !outcome.errors.is_empty();
            let files = plan.map_or(outcome.moved.len(), |p| p.files.len());
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(36.0, 36.0), egui::Sense::hover());
                let colour = if failed { palette::error() } else { palette::accent() };
                ui.painter().circle_stroke(rect.center(), 16.0, egui::Stroke::new(2.0, colour));
                let icon = if failed { Icon::Close } else { Icon::Check };
                icons::paint(ui.painter(), icon, rect.center(), 18.0, colour, palette::panel_bg());
                ui.add_space(6.0);
                ui.vertical(|ui| {
                    let title = if failed {
                        tr!("Done, with errors", "Готово, но с ошибками")
                    } else {
                        tr!("The album is prepared", "Альбом подготовлен")
                    };
                    ui.label(RichText::new(title).size(17.0).strong().color(palette::text_bright()));
                    let sub = if failed {
                        tr!(
                            format!("Errors: {}; the rest is done", outcome.errors.len()),
                            format!("Ошибок: {}; остальное сделано", outcome.errors.len())
                        )
                    } else {
                        tr!(format!("Files: {files}"), format!("Файлов: {files}"))
                    };
                    ui.label(RichText::new(sub).color(palette::text_weak()));
                });
            });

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
        });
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

/// A row of the table with pictures: the name, with what `name` adds
/// under it; before and after, each a picture (none: its lines alone)
/// beside its lines, the picture larger in its tooltip.
fn picture_row(ui: &mut Ui, w: [f32; 3], name: impl FnOnce(&mut Ui), cells: [(Pic, Vec<RichText>); 2]) {
    ui.add_space(3.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        ui.allocate_ui_with_layout(vec2(w[0], PIC), Layout::top_down(Align::Min), |ui| {
            ui.set_width(w[0]);
            ui.set_min_height(PIC);
            ui.spacing_mut().item_spacing.y = 2.0;
            name(ui);
        });
        for ((pic, lines), w) in cells.into_iter().zip([w[1], w[2]]) {
            ui.allocate_ui_with_layout(vec2(w, PIC), Layout::left_to_right(Align::Center), |ui| {
                ui.set_width(w);
                ui.set_min_height(PIC);
                if !matches!(pic, Pic::None) {
                    let (rect, resp) = ui.allocate_exact_size(vec2(PIC, PIC), egui::Sense::hover());
                    paint_pic(ui.painter(), rect, &pic);
                    if let Pic::Ready(texture) = &pic {
                        let big = texture.size_vec2().max_elem().min(THUMB as f32);
                        resp.on_hover_ui(|ui| {
                            let (rect, _) = ui.allocate_exact_size(vec2(big, big), egui::Sense::hover());
                            paint_pic(ui.painter(), rect, &pic);
                        });
                    }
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
/// cover's file now and written; under the name, "Choose…" and, when one
/// was chosen, back to the preset's.
#[allow(clippy::too_many_arguments)]
fn cover_rows(
    ui: &mut Ui,
    w: [f32; 3],
    plan: &Plan,
    source: &Source,
    thumbs: &mut Thumbs,
    touches: bool,
    cover: &mut Option<PathBuf>,
    pick: &mut bool,
) {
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
                vec![
                    weak(tr!("in the tags", "в тегах").to_owned()),
                    plain(picture(c.size.unwrap_or_default(), c.bytes.len())),
                ],
            ),
            None => (Pic::None, vec![weak(tr!("none in the tags", "в тегах нет").to_owned())]),
        };
        let after = match &plan.cover {
            Some(c) => {
                let from = match c.kind {
                    Kind::Tag => tr!("from the tags", "из тегов").to_owned(),
                    _ => shown_path(&source.folder, &c.from),
                };
                let from = format!("{from}, {}×{}", c.size.0, c.size.1);
                let from = if plan.cover_chosen {
                    tr!(format!("chosen: {from}"), format!("выбрана: {from}"))
                } else {
                    from
                };
                let n = plan.files.iter().filter(|f| f.cover).count();
                let made = picture(c.made.size, c.made.data.len());
                let tags = if n == 0 {
                    weak(tr!("the tags as they are", "теги без изменений").to_owned())
                } else if n == plan.files.len() {
                    accent(tr!(format!("into the tags: {made}"), format!("в теги: {made}")))
                } else {
                    let total = plan.files.len();
                    accent(tr!(
                        format!("into the tags ({n} of {total}): {made}"),
                        format!("в теги ({n} из {total}): {made}")
                    ))
                };
                let mut lines = vec![plain(from), tags];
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
                (thumbs.of_bytes(&ctx, &c.made.data), lines)
            }
            None => (Pic::None, vec![weak("—".to_owned())]),
        };
        picture_row(
            ui,
            w,
            |ui| {
                ui.label(RichText::new(tr!("Album cover", "Обложка альбома")).color(palette::text_weak()));
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let choose = ui
                        .add_enabled(
                            touches && offered,
                            egui::Link::new(RichText::new(tr!("Choose…", "Выбрать…")).size(font::NOTE)),
                        )
                        .on_hover_text(tr!(
                            "Choose the album's cover among the pictures of the folder, its subfolders and the tags",
                            "Выбрать обложку альбома среди картинок папки, её подпапок и тегов"
                        ))
                        .on_disabled_hover_text(tr!(
                            "The preset leaves both the tags' covers and the cover's file as they are",
                            "Пресет не трогает ни обложки в тегах, ни файл обложки"
                        ));
                    if choose.clicked() {
                        *pick = true;
                    }
                    if plan.cover_chosen
                        && ui
                            .link(RichText::new(tr!("the preset's", "по пресету")).size(font::NOTE))
                            .on_hover_text(tr!(
                                "Back to the cover the preset takes",
                                "Вернуть обложку, которую выбирает пресет"
                            ))
                            .clicked()
                    {
                        *cover = None;
                    }
                });
            },
            [before, after],
        );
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
        let name = cover_file_name(plan);
        picture_row(
            ui,
            w,
            |ui| {
                ui.add(egui::Label::new(RichText::new(name).color(palette::text_weak())).truncate());
            },
            [before, after],
        );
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
                            _ => shown_path(&source.folder, &c.from),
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
                        let tags = source.candidates.iter().filter(|c| c.kind == Kind::Tag);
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
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        close |= ui
                            .add(egui::Button::new(tr!("Close", "Закрыть")).min_size(vec2(90.0, 0.0)))
                            .clicked();
                    });
                });
            });
        if modal.is_top_modal
            && !modal.any_popup_open
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape))
        {
            close = true;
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
    #[default]
    Tags,
    Read,
    Genre,
    Cover,
    Names,
    Folder,
}

impl Tab {
    const ALL: [Tab; 6] = [Tab::Tags, Tab::Read, Tab::Genre, Tab::Cover, Tab::Names, Tab::Folder];

    fn label(self) -> &'static str {
        match self {
            Tab::Tags => tr!("Tags", "Теги"),
            Tab::Read => tr!("From the names", "Из имён"),
            Tab::Genre => tr!("Genre", "Жанр"),
            Tab::Cover => tr!("Cover", "Обложка"),
            Tab::Names => tr!("Names", "Имена"),
            Tab::Folder => tr!("Folder", "Папка"),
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
}

impl PresetEditor {
    /// Draws it while open; true when the presets changed. `sample`: the
    /// album's plan, for the names' examples.
    fn show(&mut self, ctx: &egui::Context, settings: &mut Settings, sample: Option<&Plan>) -> bool {
        if !self.open || settings.prepare_presets.is_empty() {
            return false;
        }
        let before = (settings.prepare_presets.clone(), settings.prepare_preset.clone());
        let mut close = false;
        let modal = egui::Modal::new(egui::Id::new("prepare_presets"))
            .frame(
                egui::Frame::window(&ctx.style_of(egui::Theme::Dark))
                    .fill(palette::panel_bg())
                    .inner_margin(egui::Margin::same(18))
                    .corner_radius(10.0),
            )
            .show(ctx, |ui| {
                round_widgets(ui);
                let size = super::modal_size(ctx, EDITOR, 24.0);
                ui.set_width(size.x);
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
                ui.add_space(8.0);
                let body = (size.y - 110.0).max(240.0);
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
                        egui::ScrollArea::vertical()
                            .id_salt(("prepare_tab", self.tab as u8))
                            .max_height(body - 70.0)
                            .auto_shrink([false, false])
                            .show(ui, |ui| match self.tab {
                                Tab::Tags => tags_tab(ui, profile, sample),
                                Tab::Read => read_tab(ui, profile),
                                Tab::Genre => genre_tab(ui, profile),
                                Tab::Cover => cover_tab(ui, profile),
                                Tab::Names => names_tab(ui, profile, sample),
                                Tab::Folder => folder_tab(ui, profile),
                            });
                    });
                });
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(tr!(
                            "Changes are kept at once; the table behind shows what they do.",
                            "Изменения сохраняются сразу; таблица за окном показывает, что они делают."
                        ))
                        .size(font::NOTE)
                        .color(palette::text_weak()),
                    );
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
        if close {
            self.open = false;
            self.name = None;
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
                .button(tr!("New", "Новый"))
                .on_hover_text(tr!("A copy of the preset chosen", "Копия выбранного пресета"))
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
                .button(tr!("Standard", "Стандартный"))
                .on_hover_text(tr!(
                    "The chosen preset's settings as the standard one's at first",
                    "Настройки выбранного пресета — как у стандартного по умолчанию"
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
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 18.0;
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

/// Toggled labels: each of `all` in `chosen` or not.
fn toggles<T: Copy + PartialEq>(
    ui: &mut Ui,
    chosen: &mut Vec<T>,
    all: &[T],
    label: impl Fn(T) -> &'static str,
    hint: impl Fn(T) -> Option<String>,
) {
    ui.horizontal_wrapped(|ui| {
        for &item in all {
            let on = chosen.contains(&item);
            let mut resp = ui.selectable_label(on, label(item));
            if let Some(h) = hint(item) {
                resp = resp.on_hover_text(h);
            }
            if resp.clicked() {
                if on {
                    chosen.retain(|c| *c != item);
                } else {
                    chosen.push(item);
                }
            }
        }
    });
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
            Some(tr!("x is a digit: 0x is 01, 0x/xx is 01/16", "x — цифра: 0x — это 01, 0x/xx — 01/16")),
            240.0,
            |ui| choice(ui, "prepare_track", &mut p.track, &TrackFormat::ALL, |t| t.label().to_owned(), 220.0),
        );
        divider(ui);
        row(ui, tr!("Disc number", "Номер диска"), None, 240.0, |ui| {
            choice(ui, "prepare_disc", &mut p.disc, &DiscFormat::ALL, |d| d.label().to_owned(), 220.0)
        });
    });
    section(ui, tr!("Values", "Значения"), |ui| {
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
                            "Если маски вкладки «Из имён» его не дали: «01 - Title» даёт «Title»"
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
    section(ui, tr!("Cleaning", "Чистка"), |ui| {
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
    section(ui, tr!("Check", "Проверка"), |ui| {
        tall_row(
            ui,
            tr!("Every file must have", "Обязательные поля"),
            tr!("A file without one is pointed out", "Файл без такого поля отмечается"),
            300.0,
            |ui| toggles(ui, &mut p.required, &Need::ALL, Need::label, |_| None),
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

fn read_tab(ui: &mut Ui, p: &mut Profile) {
    section(ui, tr!("Tags from the names", "Теги из имён"), |ui| {
        row(
            ui,
            tr!("Read the names", "Брать поля из имён"),
            Some(tr!(
                "The files' and the folder's names read by masks, as Tag&Rename's \"Get Tags from File Name\"",
                "Имена файлов и папки разбираются по маскам, как «Get Tags from File Name» в Tag&Rename"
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
                ui.add(egui::TextEdit::singleline(&mut p.genre_join).desired_width(100.0));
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
            "The genre for one album is also chosen in the preparation's window: by the preset, as it is, or one's own.",
            "Жанр конкретного альбома можно выбрать и в окне подготовки: по пресету, как есть или свой."
        ))
        .size(font::NOTE)
        .color(palette::text_weak()),
    );
}

fn cover_tab(ui: &mut Ui, p: &mut Profile) {
    section(ui, tr!("Covers in the tags", "Обложка в тегах"), |ui| {
        row(ui, tr!("The tags' covers", "Обложки в тегах"), None, 260.0, |ui| {
            choice(ui, "prepare_tag_cover", &mut p.tag_cover, &TagCover::ALL, |t| t.label().to_owned(), 240.0)
        });
        if p.tag_cover == TagCover::Fitting {
            divider(ui);
            row(
                ui,
                tr!("A cover that fits", "Подходящая обложка"),
                Some(tr!(
                    "Its sides within these pixels, its size no more than this; a tag's cover that fits becomes the album's",
                    "Стороны в этих пределах (пиксели), размер не больше указанного; подходящая обложка из тегов становится обложкой альбома"
                )),
                300.0,
                |ui| {
                    ui.label(tr!("KB", "КБ"));
                    ui.add(egui::DragValue::new(&mut p.cover_kb).range(10..=20_000).speed(10));
                    ui.label("≤");
                    ui.label(tr!("px,", "пикс.,"));
                    // Each side's range ends at the other's value: crossed,
                    // no cover would fit and every one would be replaced.
                    let max_from = p.cover_min.max(100);
                    ui.add(egui::DragValue::new(&mut p.cover_max).range(max_from..=8192).speed(10));
                    ui.label("–");
                    let min_to = p.cover_max.max(50);
                    ui.add(egui::DragValue::new(&mut p.cover_min).range(50..=min_to).speed(10));
                },
            );
        }
        divider(ui);
        row(ui, tr!("The album's cover from", "Обложка альбома берётся"), None, 260.0, |ui| {
            choice(ui, "prepare_cover_from", &mut p.cover_from, &CoverFrom::ALL, |c| c.label().to_owned(), 240.0)
        });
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
                ui.menu_button("…", |ui| {
                    for name in prepare::COVER_FILE_NAMES {
                        if ui.button(name).clicked() {
                            p.cover_file_name = name.to_owned();
                            ui.close();
                        }
                    }
                    ui.separator();
                    for field in ["album", "albumartist", "artist", "year", "genre"] {
                        let label = crate::player::title_format::field_label(field).unwrap_or(field);
                        if ui.button(format!("{label}  %{field}%")).clicked() {
                            p.cover_file_name.push_str(&format!("%{field}%"));
                            ui.close();
                        }
                    }
                })
                .response
                .on_hover_text(tr!("Usual names and the album's fields", "Обычные имена и поля альбома"));
                ui.add(egui::TextEdit::singleline(&mut p.cover_file_name).desired_width(240.0));
            },
        );
    });
}

/// A template's field: the text, a menu of the fields to add, and its
/// result for the album's first file.
fn template(ui: &mut Ui, label: &str, text: &mut String, example: Option<String>) {
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        // At the left of its column, as the rows' names above (`add_sized`
        // centred it).
        ui.allocate_ui_with_layout(vec2(150.0, 20.0), Layout::left_to_right(Align::Center), |ui| {
            ui.set_width(150.0);
            ui.add(egui::Label::new(RichText::new(label).color(palette::text_weak())).truncate());
        });
        ui.add(egui::TextEdit::singleline(text).desired_width(ui.available_width() - 40.0));
        ui.menu_button("+", |ui| {
            for field in ["track", "title", "artist", "album", "albumartist", "year", "disc", "genre"] {
                let name = crate::player::title_format::field_label(field).unwrap_or(field);
                if ui.button(format!("{name}  %{field}%")).clicked() {
                    text.push_str(&format!("%{field}%"));
                    ui.close();
                }
            }
        })
        .response
        .on_hover_text(tr!("Add a field", "Добавить поле"));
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
    let first = sample.and_then(|s| s.files.first());
    let file_example = first.map(|f| name_of(f.rename.as_ref().unwrap_or(&f.path)));
    let folder_example = sample.map(|s| name_of(s.new_folder.as_ref().unwrap_or(&s.folder)));
    section(ui, tr!("Files", "Файлы"), |ui| {
        row(ui, tr!("Rename the files", "Переименовывать файлы"), None, 60.0, |ui| {
            switch(ui, &mut p.rename_files)
        });
        if p.rename_files {
            template(ui, tr!("Template", "Шаблон"), &mut p.file_name, file_example);
            template(ui, tr!("Several artists", "Разные исполнители"), &mut p.file_name_various, None);
            ui.add_space(6.0);
        }
    });
    section(ui, tr!("Folder", "Папка"), |ui| {
        row(ui, tr!("Rename the folder", "Переименовывать папку"), None, 60.0, |ui| {
            switch(ui, &mut p.rename_folder)
        });
        if p.rename_folder {
            template(ui, tr!("Template", "Шаблон"), &mut p.folder_name, folder_example);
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
    section(ui, tr!("Files", "Файлы"), |ui| {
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
    });
}
