//! The view editor: a modal where a view of the library
//! (`library::filter`) gets its name and its rules. Each rule is a row:
//! the field, the operation and the value; a text field's value has a
//! menu of the values the library holds (the genres as the tags spell
//! them, so "Soundtrack" is picked and not mistyped), a folder's a browse
//! button. Under the rules a live count says how many artists, albums and
//! tracks the draft leaves. OK saves (a new view is switched to), Delete
//! removes the view edited. Esc, Cancel or the cross give the draft up; a
//! click outside does not, so a draft is not lost by a slip.

use crate::ui::font;
use egui::{Align, Key, Layout, RichText, Sense, Stroke, Ui, pos2, vec2};
use std::path::PathBuf;

use crate::format::natural_cmp;
use crate::library::filter::{self, Field, Filter, Kind, Op, Rule, ViewIcon};
use crate::library::stats::Stats;
use crate::library::{Library, search_form};
use crate::palette;
use crate::settings::Settings;
use crate::ui::icons::Icon;
use crate::ui::settings::{LevelCombo, TOOL, round_widgets, tool};

/// The width of the window's content in points.
const WIDTH: f32 = 660.0;
/// The most rules a view may have.
const MAX_RULES: usize = 12;
/// The longest name, in letters.
const MAX_NAME: usize = 40;

#[derive(Default)]
pub struct ViewEditor {
    pub open: bool,
    /// Opened this frame: the key that opened it must not close it.
    fresh: bool,
    draft: Filter,
    /// The name of the view being edited; `None` for a new one.
    editing: Option<String>,
    suggestions: Suggestions,
    /// The counts, and the draft, statistics and library they were
    /// counted for.
    counted: Option<(Filter, u64, Shape, Counts)>,
    /// The rule whose folder button was clicked: the app shows the
    /// dialog (on a thread of its own, `win/dialog.rs`) and gives the folder
    /// back through [`ViewEditor::set_folder`].
    pub browse: Option<usize>,
    /// Delete was clicked once and asks whether to.
    sure: bool,
}

/// The values the library holds, offered for a rule's value.
#[derive(Default)]
struct Suggestions {
    genres: Vec<String>,
    artists: Vec<String>,
    album_artists: Vec<String>,
    albums: Vec<String>,
    folders: Vec<String>,
    /// In kilohertz as typed (`44.1` / `44,1`), from the lowest.
    sample_rates: Vec<String>,
}

/// Which library the counts are of: a scan swaps it while the editor is
/// open.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Shape {
    generation: u64,
    tracks: usize,
}

impl Shape {
    fn of(library: &Library) -> Shape {
        Shape {
            generation: library.generation,
            tracks: library.tracks.len(),
        }
    }
}

/// How many artists, albums and tracks a draft leaves.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Counts {
    artists: usize,
    albums: usize,
    tracks: usize,
}

impl Suggestions {
    fn of(library: &Library, folders: &[PathBuf]) -> Suggestions {
        fn distinct<'a>(values: impl Iterator<Item = &'a str>) -> Vec<String> {
            let mut v: Vec<String> = values
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect();
            v.sort_by(|a, b| natural_cmp(a, b));
            v.dedup();
            v
        }
        let tracks = &library.tracks;
        // The library's folders and the artists' folders under them.
        let folder_names = folders
            .iter()
            .map(|f| f.to_string_lossy().into_owned())
            .chain(
                library
                    .albums
                    .iter()
                    .filter_map(|a| a.folder.parent().map(|p| p.to_string_lossy().into_owned())),
            );
        let folders: Vec<String> = folder_names.collect();
        Suggestions {
            genres: distinct(tracks.iter().map(|t| t.genre.as_str())),
            artists: distinct(
                tracks
                    .iter()
                    .flat_map(|t| [t.artist.as_str(), t.album_artist.as_str()]),
            ),
            album_artists: distinct(tracks.iter().map(|t| t.album_artist.as_str())),
            albums: distinct(library.albums.iter().map(|a| a.title.as_str())),
            folders: distinct(folders.iter().map(String::as_str)),
            sample_rates: sample_rates(library),
        }
    }

    fn for_field(&self, field: Field) -> Option<&[String]> {
        let list = match field {
            Field::Genre => &self.genres,
            Field::Artist => &self.artists,
            Field::AlbumArtist => &self.album_artists,
            Field::Album => &self.albums,
            Field::Folder => &self.folders,
            Field::SampleRate => &self.sample_rates,
            _ => return None,
        };
        (!list.is_empty()).then_some(list.as_slice())
    }
}

/// The sample rates the library's tracks have, in kilohertz as a number
/// is typed in the language in use, from the lowest.
fn sample_rates(library: &Library) -> Vec<String> {
    let mut rates: Vec<u32> = library
        .tracks
        .iter()
        .map(|t| t.sample_rate)
        .filter(|&hz| hz > 0)
        .collect();
    rates.sort_unstable();
    rates.dedup();
    rates
        .into_iter()
        .map(|hz| {
            let khz = crate::format::khz(hz);
            tr!(khz.clone(), khz.replace('.', ","))
        })
        .collect()
}

impl ViewEditor {
    /// Opens the editor for a new view.
    pub fn open_new(&mut self, library: &Library, folders: &[PathBuf]) {
        let draft = Filter {
            rules: vec![Rule::default()],
            ..Filter::default()
        };
        self.start(library, folders, draft, None);
    }

    /// Opens the editor on `filter`, an existing view.
    pub fn open_edit(&mut self, library: &Library, folders: &[PathBuf], filter: Filter) {
        let name = filter.name.clone();
        self.start(library, folders, filter, Some(name));
    }

    fn start(
        &mut self,
        library: &Library,
        folders: &[PathBuf],
        draft: Filter,
        editing: Option<String>,
    ) {
        self.open = true;
        self.fresh = true;
        self.draft = draft;
        self.editing = editing;
        self.suggestions = Suggestions::of(library, folders);
        self.counted = None;
        self.browse = None;
        self.sure = false;
    }

    /// The folder chosen for rule `rule`'s value.
    pub fn set_folder(&mut self, rule: usize, folder: &std::path::Path) {
        if self.open
            && let Some(rule) = self.draft.rules.get_mut(rule)
        {
            rule.value = folder.to_string_lossy().into_owned();
        }
    }

    /// The counts for the draft as it is, counted anew only when it
    /// changed.
    fn count(&mut self, library: &Library, stats: &Stats) -> Counts {
        let shape = Shape::of(library);
        if let Some((draft, revision, counted_for, counts)) = &self.counted
            && *draft == self.draft
            && *revision == stats.revision
            && *counted_for == shape
        {
            return *counts;
        }
        let compiled = self.draft.compile(now());
        let mut albums = vec![false; library.albums.len()];
        let mut tracks = 0;
        for (t, track) in library.tracks.iter().enumerate() {
            if compiled.matches(track, &stats.get(&track.path)) {
                tracks += 1;
                albums[library.album_of[t] as usize] = true;
            }
        }
        // By the library counted, not the one the editor opened with: a
        // scan under way swaps it with more albums.
        let artists = library
            .artists
            .iter()
            .filter(|a| a.albums.iter().any(|&album| albums[album as usize]))
            .count();
        let counts = Counts {
            artists,
            albums: albums.iter().filter(|&&b| b).count(),
            tracks,
        };
        self.counted = Some((self.draft.clone(), stats.revision, shape, counts));
        counts
    }

    /// Draws the editor while it is open; true when the views changed
    /// (saved or deleted).
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        settings: &mut Settings,
        library: &Library,
        stats: &Stats,
    ) -> bool {
        if !self.open {
            return false;
        }
        let fresh = std::mem::take(&mut self.fresh);
        let counts = self.count(library, stats);
        let name = self.draft.name.trim();
        let taken = settings
            .views
            .iter()
            .any(|v| v.name == name && self.editing.as_deref() != Some(v.name.as_str()));
        let valid = self.draft.is_complete() && !taken;
        let (mut close, mut save, mut delete) = (false, false, false);
        let modal = egui::Modal::new(egui::Id::new("view_editor"))
            .frame(
                egui::Frame::window(&ctx.style_of(egui::Theme::Dark))
                    .fill(palette::panel_bg())
                    .inner_margin(egui::Margin::same(20))
                    .corner_radius(10.0),
            )
            .show(ctx, |ui| {
                round_widgets(ui);
                let width = super::modal_size(ctx, vec2(WIDTH, 400.0), 12.0).x;
                ui.set_width(width);
                ui.spacing_mut().item_spacing = vec2(8.0, 6.0);

                ui.horizontal(|ui| {
                    let title = match &self.editing {
                        Some(_) => tr!("View", "Представление"),
                        None => tr!("New view", "Новое представление"),
                    };
                    ui.label(
                        RichText::new(title)
                            .size(20.0)
                            .strong()
                            .color(palette::text_bright()),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        close |= super::close_cross(ui);
                    });
                });
                ui.add_space(6.0);

                // The name.
                ui.horizontal(|ui| {
                    field_name(ui, tr!("Name", "Название"), ui.spacing().interact_size.y);
                    let field = ui.add(
                        egui::TextEdit::singleline(&mut self.draft.name)
                            .char_limit(MAX_NAME)
                            .hint_text(tr!("Soundtracks", "Саундтреки"))
                            .desired_width(ui.available_width()),
                    );
                    if fresh && self.editing.is_none() {
                        field.request_focus();
                    }
                    super::take_leaving_key(ui, &field);
                });
                if taken {
                    ui.label(
                        RichText::new(tr!(
                            "A view of this name exists.",
                            "Представление с таким названием уже есть."
                        ))
                        .size(font::NOTE)
                        .color(palette::error()),
                    );
                }
                ui.add_space(4.0);
                // The icon, one of the set.
                ui.horizontal(|ui| {
                    field_name(ui, tr!("Icon", "Иконка"), ICON.y);
                    let colour = crate::palette::icon_colour(self.draft.colour);
                    for icon in ViewIcon::ALL {
                        if icon_choice(ui, icon, self.draft.icon == icon, colour) {
                            self.draft.icon = icon;
                        }
                    }
                });
                // Its colour.
                ui.horizontal(|ui| {
                    field_name(ui, tr!("Colour", "Цвет"), ui.spacing().interact_size.y);
                    super::settings::view_colours(ui, &mut self.draft.colour);
                });
                ui.add_space(8.0);

                // The rules.
                ui.horizontal(|ui| {
                    ui.label(tr!(
                        "Tracks for which hold",
                        "Треки, для которых выполняются"
                    ));
                    ui.radio_value(
                        &mut self.draft.any,
                        false,
                        tr!("all the rules", "все условия"),
                    );
                    ui.radio_value(&mut self.draft.any, true, tr!("any rule", "любое условие"));
                });
                ui.add_space(2.0);
                let room = (ctx.content_rect().height() - 360.0).clamp(80.0, 400.0);
                egui::ScrollArea::vertical()
                    .id_salt("view_rules")
                    .max_height(room)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        let mut remove = None;
                        let several = self.draft.rules.len() > 1;
                        for (i, rule) in self.draft.rules.iter_mut().enumerate() {
                            match rule_row(ui, i, rule, &self.suggestions, several) {
                                RowClick::Remove => remove = Some(i),
                                RowClick::Browse => self.browse = Some(i),
                                RowClick::None => {}
                            }
                        }
                        if let Some(i) = remove {
                            self.draft.rules.remove(i);
                        }
                    });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(
                            self.draft.rules.len() < MAX_RULES,
                            egui::Button::new(tr!("+ Add a rule", "+ Добавить условие")),
                        )
                        .clicked()
                    {
                        let field = self.draft.rules.last().map_or(Field::Genre, |r| r.field);
                        self.draft.rules.push(Rule {
                            field,
                            op: field.ops()[0],
                            ..Rule::default()
                        });
                    }
                });
                ui.add_space(10.0);
                ui.label(
                    RichText::new(tr!(
                        format!(
                            "Leaves {} · {} · {}",
                            crate::i18n::count(
                                counts.artists as u64,
                                ["artist", "artists"],
                                ["", "", ""]
                            ),
                            crate::i18n::count(
                                counts.albums as u64,
                                ["album", "albums"],
                                ["", "", ""]
                            ),
                            crate::i18n::count(
                                counts.tracks as u64,
                                ["track", "tracks"],
                                ["", "", ""]
                            ),
                        ),
                        format!(
                            "Остаётся {} · {} · {}",
                            crate::i18n::count(
                                counts.artists as u64,
                                ["", ""],
                                ["исполнитель", "исполнителя", "исполнителей"]
                            ),
                            crate::i18n::count(
                                counts.albums as u64,
                                ["", ""],
                                ["альбом", "альбома", "альбомов"]
                            ),
                            crate::i18n::count(
                                counts.tracks as u64,
                                ["", ""],
                                ["трек", "трека", "треков"]
                            ),
                        )
                    ))
                    .color(palette::text_weak()),
                );
                ui.add_space(12.0);

                // The buttons.
                ui.horizontal(|ui| {
                    if self.editing.is_some() {
                        // The first click asks, the second deletes.
                        let clicked = ui
                            .button(if self.sure {
                                RichText::new(tr!("Delete the view?", "Удалить представление?"))
                                    .color(palette::error())
                            } else {
                                RichText::new(tr!("Delete", "Удалить"))
                            })
                            .on_hover_text(tr!(
                                "Remove this view (the music stays)",
                                "Убрать это представление (музыка остаётся)"
                            ));
                        delete = self.sure && clicked.clicked();
                        self.sure = clicked.clicked() || self.sure && !clicked.clicked_elsewhere();
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        save |= super::main_button(ui, valid, "OK", 80.0).clicked();
                        close |= ui
                            .add(
                                egui::Button::new(tr!("Cancel", "Отмена"))
                                    .min_size(vec2(80.0, 0.0)),
                            )
                            .clicked();
                    });
                });
            });
        if !fresh && modal.is_top_modal && !modal.any_popup_open {
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape)) {
                close = true;
            }
            if valid
                && ctx.memory(|m| m.focused().is_none())
                && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Enter))
            {
                save = true;
            }
        }

        let mut changed = false;
        if save && valid {
            let mut saved = self.draft.clone();
            saved.name = saved.name.trim().to_owned();
            for r in &mut saved.rules {
                r.value = r.value.trim().to_owned();
                r.to = r.to.trim().to_owned();
            }
            match &self.editing {
                Some(old) => {
                    match settings.views.iter_mut().find(|v| v.name == *old) {
                        Some(v) => *v = saved.clone(),
                        None => settings.views.push(saved.clone()),
                    }
                    if settings.view == *old {
                        settings.view = saved.name;
                    }
                }
                None => {
                    settings.view = saved.name.clone();
                    settings.views.push(saved);
                }
            }
            changed = true;
            close = true;
        }
        if delete && let Some(old) = &self.editing {
            settings.views.retain(|v| v.name != *old);
            if settings.view == *old {
                settings.view.clear();
            }
            changed = true;
            close = true;
        }
        if close {
            self.open = false;
        }
        changed
    }
}

/// An icon's cell among the view's.
const ICON: egui::Vec2 = vec2(32.0, 28.0);

/// A field's name in a row `height` high, all on one left edge and the
/// fields after them too.
fn field_name(ui: &mut Ui, text: &str, height: f32) {
    ui.allocate_ui_with_layout(
        vec2(70.0, height),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.set_min_width(70.0);
            ui.label(text);
        },
    );
}

/// What was clicked in a rule's row.
enum RowClick {
    None,
    /// The minus.
    Remove,
    /// The folder's browse button.
    Browse,
}

/// One rule's row: the field, the operation, the value as the field
/// takes it (a folder with a browse button), and a minus that removes
/// the row.
fn rule_row(
    ui: &mut Ui,
    i: usize,
    rule: &mut Rule,
    suggestions: &Suggestions,
    removable: bool,
) -> RowClick {
    let mut remove = false;
    let mut browse = false;
    ui.horizontal(|ui| {
        let mut field = rule.field;
        egui::ComboBox::from_id_salt(("view_field", i))
            .width(165.0)
            .selected_text(field.label())
            .show_level(ui, |ui| {
                for f in Field::ALL {
                    ui.selectable_value(&mut field, f, f.label());
                }
            });
        if field != rule.field {
            if field.kind() != rule.field.kind() {
                rule.value.clear();
                rule.to.clear();
            }
            rule.field = field;
            if !field.ops().contains(&rule.op) {
                rule.op = field.ops()[0];
            }
        }
        let kind = rule.field.kind();
        egui::ComboBox::from_id_salt(("view_op", i))
            .width(135.0)
            .selected_text(rule.op.label(kind))
            .show_level(ui, |ui| {
                for &op in rule.field.ops() {
                    ui.selectable_value(&mut rule.op, op, op.label(kind));
                }
            });

        let spacing = ui.spacing().item_spacing.x;
        // The value takes the room left of the minus.
        let room = ui.available_width() - TOOL - spacing;
        match kind {
            Kind::Text | Kind::Folder if rule.op.values() > 0 => {
                let list = suggestions.for_field(rule.field);
                let browse_button = kind == Kind::Folder;
                let tools = usize::from(list.is_some()) + usize::from(browse_button);
                let width = room - tools as f32 * (TOOL + spacing);
                let hint = match kind {
                    Kind::Folder => tr!(r"D:\Music\Soundtracks", r"D:\Музыка\Саундтреки"),
                    _ => "",
                };
                ui.add(
                    egui::TextEdit::singleline(&mut rule.value)
                        .hint_text(hint)
                        .desired_width(width.max(60.0)),
                );
                if let Some(list) = list {
                    suggestion_menu(ui, i, &mut rule.value, list);
                }
                if browse_button {
                    browse = tool(
                        ui,
                        tr!("Choose a folder…", "Выбрать папку…"),
                        true,
                        Icon::Folder,
                    )
                    .clicked();
                }
            }
            Kind::Number => {
                number_field(ui, &mut rule.value);
                if let Some(list) = suggestions.for_field(rule.field) {
                    suggestion_menu(ui, i, &mut rule.value, list);
                }
                if rule.op == Op::Between {
                    ui.label("–");
                    number_field(ui, &mut rule.to);
                }
            }
            Kind::Format => format_choice(ui, i, &mut rule.value, room),
            _ => {}
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            remove = tool(
                ui,
                tr!("Remove the rule", "Убрать условие"),
                removable,
                Icon::Minus,
            )
            .clicked();
        });
    });
    if remove {
        RowClick::Remove
    } else if browse {
        RowClick::Browse
    } else {
        RowClick::None
    }
}

/// A format rule's value: the audio file types, ticked in a list that
/// stays open for several, shown by their labels (`FLAC, APE`).
fn format_choice(ui: &mut Ui, i: usize, value: &mut String, width: f32) {
    let chosen: Vec<&'static str> = filter::formats(value).collect();
    let shown = crate::filetypes::audio_types()
        .filter(|t| chosen.contains(&t.id))
        .map(|t| t.label)
        .collect::<Vec<_>>()
        .join(", ");
    let mut ticked = chosen.clone();
    egui::ComboBox::from_id_salt(("view_format", i))
        .width(width.max(60.0))
        .selected_text(shown)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show_level(ui, |ui| {
            for t in crate::filetypes::audio_types() {
                let mut on = ticked.contains(&t.id);
                if ui.checkbox(&mut on, t.label).changed() {
                    ticked.retain(|&id| id != t.id);
                    if on {
                        ticked.push(t.id);
                    }
                }
            }
        });
    if ticked != chosen {
        // In the list's order, whatever the order of the ticks.
        let ids = crate::filetypes::audio_types().map(|t| t.id).filter(|id| ticked.contains(id));
        *value = filter::formats_value(ids);
    }
}

/// One of the views' icons to choose: the chosen one in its `colour` on
/// the selection's ground, as the player bar's toggles. True when clicked.
fn icon_choice(ui: &mut Ui, icon: ViewIcon, chosen: bool, colour: egui::Color32) -> bool {
    let (rect, resp) = ui.allocate_exact_size(ICON, Sense::click());
    let ground = if chosen {
        palette::selected_bg()
    } else if resp.hovered() {
        palette::hover()
    } else {
        palette::panel_bg()
    };
    ui.painter().rect_filled(rect, 5.0, ground);
    let colour = if chosen {
        colour
    } else if resp.hovered() {
        palette::text_bright()
    } else {
        palette::text()
    };
    crate::ui::icons::paint(
        ui.painter(),
        super::library::view_icon(icon),
        rect.center(),
        crate::ui::icons::SIZE,
        colour,
        ground,
    );
    resp.on_hover_text(icon.label()).clicked()
}

/// A field for a number, red while it is not one.
fn number_field(ui: &mut Ui, value: &mut String) {
    let bad = !value.trim().is_empty() && crate::library::filter::parse_number(value).is_none();
    let mut edit = egui::TextEdit::singleline(value).desired_width(70.0);
    if bad {
        edit = edit.text_color(palette::error());
    }
    ui.add(edit);
}

/// A small button with a triangle that lists the library's `values` for
/// the field: those containing what is typed, else all; a click takes one.
fn suggestion_menu(ui: &mut Ui, i: usize, value: &mut String, values: &[String]) {
    let (rect, response) = ui.allocate_exact_size(vec2(TOOL, 24.0), Sense::click());
    let colour = if response.hovered() {
        palette::text_bright()
    } else {
        palette::text()
    };
    if response.hovered() {
        ui.painter().rect_filled(rect, 4.0, palette::hover());
    }
    let c = rect.center();
    ui.painter().add(egui::Shape::convex_polygon(
        vec![
            pos2(c.x - 4.0, c.y - 2.0),
            pos2(c.x + 4.0, c.y - 2.0),
            pos2(c.x, c.y + 2.5),
        ],
        colour,
        Stroke::NONE,
    ));
    let typed = search_form(value.trim());
    egui::Popup::menu(&response)
        .id(egui::Id::new(("view_values", i)))
        .show(|ui| {
            ui.set_min_width(280.0);
            let matching: Vec<&String> = values
                .iter()
                .filter(|v| typed.is_empty() || search_form(v).contains(typed.as_str()))
                .collect();
            let shown = if matching.is_empty() {
                values.iter().collect()
            } else {
                matching
            };
            egui::ScrollArea::vertical()
                .max_height(300.0)
                .show(ui, |ui| {
                    for v in shown {
                        if ui.button(v).clicked() {
                            *value = v.clone();
                            ui.close();
                        }
                    }
                });
        });
    response.on_hover_text(tr!("Values in the library", "Значения в библиотеке"));
}

/// Unix seconds now.
fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}
