//! The window that puts the genres of the tags in order (the pencil under
//! the genres in the library's left column, a genre's menu): a table of
//! the genres with something to see to, or of all of them, each with its
//! albums and tracks and what it becomes; a genre unfolds to its artists
//! and their albums, which can become another. What the program offers
//! (`library::genre_order`) is ticked from the start where it is beyond
//! doubt. Nothing is written before Apply, on a thread of its own; the
//! last writing can be taken back.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, channel};

use egui::{Align, Align2, FontId, Key, Layout, Rect, RichText, Sense, Ui, pos2, vec2};

use crate::audio::Releaser;
use crate::library::edit::WriteTags;
use crate::library::genre_order::{self, AlbumPart, Choices, Group, Journal, Offer, Outcome, Place, Why};
use crate::library::genres::Family;
use crate::library::{Library, unknown_artist};
use crate::settings::Settings;
use crate::ui::font;
use crate::ui::settings::round_widgets;
use crate::{format, i18n, palette};

const SIZE: egui::Vec2 = vec2(900.0, 660.0);
const ROW: f32 = 28.0;
/// The columns from the right: what a genre becomes, why, and the numbers.
const BECOMES: f32 = 210.0;
const WHY: f32 = 210.0;
const NUMBER: f32 = 58.0;
/// The step inwards of an artist and an album.
const STEP: f32 = 18.0;

struct Applying {
    done: Arc<AtomicUsize>,
    total: usize,
    undoing: bool,
    answer: Receiver<Outcome>,
    thread: Option<std::thread::JoinHandle<()>>,
}

#[derive(Default)]
pub struct GenreOrder {
    pub open: bool,
    /// The library the groups are of (`Library::generation`).
    of: Option<u64>,
    groups: Vec<Group>,
    /// The genres to choose from: the library's, then the usual ones.
    genres: Vec<String>,
    choices: Choices,
    /// All the genres, not only those with something to see to.
    all: bool,
    query: String,
    unfolded: BTreeSet<Place>,
    /// The text in the open list of genres.
    typed: String,
    /// The whole genres replaced are kept for albums to come.
    remember: bool,
    applying: Option<Applying>,
    outcome: Option<(bool, Outcome)>,
    /// The last writing, to be taken back.
    last: Option<Journal>,
}

/// What a frame of the window leaves for the app.
#[derive(Default)]
pub struct Shown {
    /// The settings changed.
    pub changed: bool,
    /// Files were written: their tags are read again.
    pub written: bool,
}

/// A row of the table: a genre, an artist in it, an album of the artist.
#[derive(Clone, Copy)]
enum Line {
    Group(usize),
    Artist(usize, usize),
    Album(usize, usize, usize),
}

impl GenreOrder {
    /// Opens the window; `genre`: on that genre, among all of them.
    pub fn open(&mut self, genre: Option<&str>) {
        self.open = true;
        self.outcome = None;
        self.remember = true;
        self.query = genre.unwrap_or_default().to_owned();
        self.all = genre.is_some();
        self.last = Journal::last();
        // An empty genre has nothing to look for: its rows come first.
        if self.query.is_empty() {
            self.all = false;
        }
    }

    pub fn busy(&self) -> bool {
        self.applying.is_some()
    }

    /// The program ends: a writing under way is waited for.
    pub fn finish(&mut self) {
        if let Some(thread) = self.applying.take().and_then(|a| a.thread) {
            log::info!("the program ends: waiting for the genres' writing");
            let _ = thread.join();
        }
    }

    /// The groups read again when the library is another; what was chosen
    /// stays, over what is offered now.
    fn follow(&mut self, library: &Library) {
        if self.of == Some(library.generation) || self.busy() {
            return;
        }
        let first = self.of.is_none();
        self.of = Some(library.generation);
        self.groups = genre_order::groups(library);
        let mut choices = Choices::offered(&self.groups);
        choices.merge(std::mem::take(&mut self.choices));
        self.choices = choices;
        self.genres = crate::library::genres::of_library(library);
        self.genres.retain(|g| crate::library::genres::parts(g).len() == 1);
        let usual = crate::library::genres::common_besides(&self.genres);
        self.genres.extend(usual.into_iter().map(str::to_owned));
        if first {
            // Those without a genre are chosen for artist by artist.
            self.unfolded.insert(Place::Group(String::new()));
        }
    }

    fn start(&mut self, ctx: &egui::Context, how: WriteTags, releaser: Releaser, undo: Option<Journal>) {
        let (files, _) = self.choices.changes(&self.groups);
        let done = Arc::new(AtomicUsize::new(0));
        let (tx, answer) = channel();
        let (total, undoing) = match &undo {
            Some(j) => (j.files.len(), true),
            None => (files.len(), false),
        };
        let (count, ctx) = (done.clone(), ctx.clone());
        let spawned = std::thread::Builder::new().name("genres".into()).spawn(move || {
            let outcome = match undo {
                Some(journal) => genre_order::undo(journal, how, Some(&releaser), &count),
                None => genre_order::apply(&files, how, Some(&releaser), genre_order::journals_dir(), &count),
            };
            let _ = tx.send(outcome);
            ctx.request_repaint();
        });
        match spawned {
            Ok(thread) => {
                self.outcome = None;
                self.applying = Some(Applying {
                    done,
                    total,
                    undoing,
                    answer,
                    thread: Some(thread),
                });
            }
            Err(e) => log::error!("cannot start the genres' thread: {e}"),
        }
    }

    pub fn show(
        &mut self,
        ctx: &egui::Context,
        library: &Library,
        settings: &mut Settings,
        how: WriteTags,
        releaser: impl FnOnce() -> Releaser,
    ) -> Shown {
        let mut shown = Shown::default();
        if let Some(applying) = &self.applying {
            if let Ok(outcome) = applying.answer.try_recv() {
                let undoing = applying.undoing;
                self.applying = None;
                if undoing {
                    // What was put back is not to be ticked again at once.
                    self.choices.refuse_all();
                } else {
                    self.choices.keep_refused();
                }
                self.last = outcome.journal.clone();
                shown.written = outcome.written > 0;
                self.outcome = Some((undoing, outcome));
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
            }
        }
        if !self.open {
            return shown;
        }
        self.follow(library);
        let busy = self.busy();
        let (mut close, mut apply, mut undo) = (false, false, false);
        let modal = egui::Modal::new(egui::Id::new("genre_order"))
            .frame(
                egui::Frame::window(&ctx.style_of(egui::Theme::Dark))
                    .fill(palette::panel_bg())
                    .inner_margin(egui::Margin::same(18))
                    .corner_radius(10.0),
            )
            .show(ctx, |ui| {
                round_widgets(ui);
                let size = super::modal_size(ctx, SIZE, 12.0 + 18.0);
                ui.set_width(size.x);
                ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(tr!("Genres in order", "Порядок в жанрах"))
                            .size(20.0)
                            .strong()
                            .color(palette::text_bright()),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if !busy {
                            close |= super::close_cross(ui);
                        }
                    });
                });
                ui.label(
                    RichText::new(tr!(
                        "What the genre in the files' tags becomes. Nothing is written before Apply, and the last \
                         writing can be taken back.",
                        "Чем станет жанр в тегах файлов. До кнопки «Применить» ничего не записывается, последнюю \
                         запись можно вернуть."
                    ))
                    .color(palette::text_weak()),
                );
                ui.add_space(4.0);
                ui.add_enabled_ui(!busy, |ui| {
                    shown.changed |= self.bar(ui, settings);
                    ui.add_space(2.0);
                    self.table(ui, (size.y - 178.0).max(120.0));
                });
                ui.add_space(8.0);
                (apply, undo) = self.foot(ui, &mut close);
            });
        if !busy
            && modal.is_top_modal
            && !modal.any_popup_open
            && ctx.memory(|m| m.focused().is_none())
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape))
        {
            close = true;
        }
        if apply {
            if self.remember {
                let kept = self.choices.renamed().collect::<Vec<_>>();
                shown.changed |= !kept.is_empty();
                genre_order::remember(&mut settings.genre_replacements, kept);
            }
            self.start(ctx, how, releaser(), None);
        } else if undo && let Some(journal) = self.last.take() {
            let before = settings.genre_replacements.len();
            genre_order::forget(&mut settings.genre_replacements, &journal);
            shown.changed |= settings.genre_replacements.len() != before;
            self.start(ctx, how, releaser(), Some(journal));
        } else if close && !busy {
            // The choices not written are given up.
            *self = GenreOrder::default();
        }
        shown
    }

    /// The two views, the search, and the replacements kept.
    fn bar(&mut self, ui: &mut Ui, settings: &mut Settings) -> bool {
        let mut changed = false;
        ui.horizontal(|ui| {
            let care = self.groups.iter().filter(|g| g.wants_care()).count();
            let label = tr!(
                format!("To see to: {care}"),
                format!("Требуют внимания: {care}")
            );
            if ui.selectable_label(!self.all, label).clicked() {
                self.all = false;
            }
            let label = tr!(
                format!("All genres: {}", self.groups.len()),
                format!("Все жанры: {}", self.groups.len())
            );
            if ui.selectable_label(self.all, label).clicked() {
                self.all = true;
            }
            ui.add_space(8.0);
            let field = ui.add(
                egui::TextEdit::singleline(&mut self.query)
                    .desired_width(220.0)
                    .hint_text(tr!("Genre or artist", "Жанр или исполнитель")),
            );
            super::take_leaving_key(ui, &field);
            let n = settings.genre_replacements.len();
            if n > 0 {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let label = tr!(
                        format!("Replacements kept: {n}"),
                        format!("Запомнено замен: {n}")
                    );
                    let resp = ui.button(label).on_hover_text(tr!(
                        "\"Prepare the album\" writes these genres so in new albums",
                        "«Подготовить альбом» так пишет эти жанры в новых альбомах"
                    ));
                    egui::Popup::menu(&resp)
                        .id(resp.id.with("kept_menu"))
                        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                        .show(|ui| {
                            ui.set_min_width(300.0);
                            egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                                let mut drop = None;
                                for (from, to) in &settings.genre_replacements {
                                    ui.horizontal(|ui| {
                                        let tip = tr!("Forget it", "Забыть");
                                        if super::icon_button(ui, super::icons::Icon::Close, false, tip).clicked() {
                                            drop = Some(from.clone());
                                        }
                                        ui.label(format!("{from} » {to}"));
                                    });
                                }
                                if let Some(from) = drop {
                                    settings.genre_replacements.remove(&from);
                                    changed = true;
                                }
                            });
                        });
                });
            }
        });
        changed
    }

    /// The rows shown: of the view and the search, what is unfolded.
    fn lines(&self) -> Vec<Line> {
        let query = self.query.trim().to_lowercase();
        let has = |text: &str| text.to_lowercase().contains(&query);
        let mut out = Vec::new();
        for (i, g) in self.groups.iter().enumerate() {
            if !self.all && !g.wants_care() {
                continue;
            }
            let of_genre = has(&group_name(g));
            if !of_genre && !g.artists.iter().any(|a| has(&a.artist)) {
                continue;
            }
            out.push(Line::Group(i));
            // An artist looked for is shown at once.
            let searched = !query.is_empty() && !of_genre;
            if !searched && !self.unfolded.contains(&Place::Group(g.tag.clone())) {
                continue;
            }
            for (a, artist) in g.artists.iter().enumerate() {
                if searched && !has(&artist.artist) {
                    continue;
                }
                if artist.albums.len() == 1 {
                    out.push(Line::Album(i, a, 0));
                    continue;
                }
                out.push(Line::Artist(i, a));
                if self.unfolded.contains(&Place::artist(&g.tag, &artist.artist)) {
                    out.extend((0..artist.albums.len()).map(|n| Line::Album(i, a, n)));
                }
            }
        }
        out
    }

    fn table(&mut self, ui: &mut Ui, height: f32) {
        let lines = self.lines();
        // The names of the columns, over the scrolling rows.
        let (head, _) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::hover());
        let cols = Columns::of(head.with_max_x(head.right() - ui.spacing().scroll.allocated_width()));
        for (x, align, text) in [
            (head.left() + 30.0, Align2::LEFT_CENTER, tr!("Genre", "Жанр")),
            (cols.albums, Align2::RIGHT_CENTER, tr!("Albums", "Альбомы")),
            (cols.tracks, Align2::RIGHT_CENTER, tr!("Tracks", "Треки")),
            (cols.becomes.left() + 8.0, Align2::LEFT_CENTER, tr!("Becomes", "Станет")),
        ] {
            let font = FontId::proportional(font::NOTE);
            ui.painter().text(pos2(x, head.center().y), align, text, font, palette::text_weak());
        }
        ui.painter()
            .hline(head.x_range(), head.bottom(), egui::Stroke::new(1.0, palette::line()));
        ui.spacing_mut().item_spacing.y = 0.0;
        let height = (height - 26.0).max(80.0);
        ui.allocate_ui(vec2(ui.available_width(), height), |ui| {
            ui.set_min_height(height);
            if lines.is_empty() {
                let text = if self.query.trim().is_empty() {
                    tr!("Every genre is in order", "Все жанры в порядке")
                } else {
                    tr!("Nothing found", "Ничего не найдено")
                };
                ui.centered_and_justified(|ui| ui.label(RichText::new(text).color(palette::text_weak())));
                return;
            }
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show_rows(ui, ROW, lines.len(), |ui, range| {
                    for i in range {
                        self.row(ui, lines[i], i);
                    }
                });
        });
    }

    fn row(&mut self, ui: &mut Ui, line: Line, i: usize) {
        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
        if !ui.is_rect_visible(rect) {
            return;
        }
        let painter = ui.painter().clone();
        if resp.hovered() {
            painter.rect_filled(rect, 4.0, palette::hover());
        } else if i % 2 == 1 {
            painter.rect_filled(rect, 4.0, palette::list_stripe());
        }
        let cols = Columns::of(rect);
        let (Line::Group(g) | Line::Artist(g, _) | Line::Album(g, ..)) = line;
        let group = &self.groups[g];
        // What the row is of: its place, its albums, its words.
        let albums: Vec<&AlbumPart> = match line {
            Line::Group(_) => group.artists.iter().flat_map(|a| &a.albums).collect(),
            Line::Artist(_, a) => group.artists[a].albums.iter().collect(),
            Line::Album(_, a, n) => vec![&group.artists[a].albums[n]],
        };
        let tracks: usize = albums.iter().map(|a| a.paths.len()).sum();
        let artist_name = |a: usize| match group.artists[a].artist.as_str() {
            "" => unknown_artist().to_owned(),
            name => name.to_owned(),
        };
        let (place, name, depth, unfolds) = match line {
            Line::Group(_) => (Place::Group(group.tag.clone()), group_name(group), 0, true),
            Line::Artist(_, a) => (Place::artist(&group.tag, &group.artists[a].artist), artist_name(a), 1, true),
            Line::Album(_, a, n) => {
                let album = &group.artists[a].albums[n];
                let year = if album.year > 0 { format!(" ({})", album.year) } else { String::new() };
                let alone = group.artists[a].albums.len() == 1;
                let name = if alone {
                    format!("{} – {}{year}", artist_name(a), album.title)
                } else {
                    format!("{}{year}", album.title)
                };
                (Place::album(&group.tag, album), name, if alone { 1 } else { 2 }, false)
            }
        };
        // What its albums become: one genre, none, or several.
        let mut becomes: Vec<Option<&str>> = match line {
            Line::Group(_) => group
                .artists
                .iter()
                .flat_map(|a| a.albums.iter().map(move |al| (a, al)))
                .map(|(a, al)| self.choices.of(&group.tag, &a.artist, al))
                .collect(),
            Line::Artist(_, a) | Line::Album(_, a, _) => albums
                .iter()
                .map(|al| self.choices.of(&group.tag, &group.artists[a].artist, al))
                .collect(),
        };
        becomes.sort_unstable();
        becomes.dedup();
        let (one, mixed) = match becomes.as_slice() {
            [one] => (one.map(str::to_owned), false),
            _ => (None, true),
        };
        let some = mixed || one.is_some();
        let offers = albums.iter().any(|a| a.offer.is_some());
        let offer: Option<Offer> = genre_order::offered(albums.iter().copied()).cloned();

        // The tick: takes what is offered, or leaves all as it is.
        let mut toggled = false;
        if some || offers {
            let r = Rect::from_center_size(pos2(rect.left() + 13.0, rect.center().y), vec2(18.0, 18.0));
            let mut on = some;
            // In a `Ui` of its own: `put` would move the rows after it.
            let at = egui::UiBuilder::new().id_salt(("tick", &place)).max_rect(r);
            let tick = ui.new_child(at).add(egui::Checkbox::without_text(&mut on).indeterminate(mixed));
            toggled = tick.changed();
        }

        // The triangle and the name.
        let mut left = rect.left() + 30.0 + STEP * depth as f32;
        if unfolds {
            let open = self.unfolded.contains(&place);
            let c = pos2(left + 4.0, rect.center().y);
            let points = if open {
                [vec2(-4.0, -2.0), vec2(4.0, -2.0), vec2(0.0, 2.5)]
            } else {
                [vec2(-2.0, -4.0), vec2(2.5, 0.0), vec2(-2.0, 4.0)]
            };
            painter.add(egui::Shape::convex_polygon(
                points.map(|p| c + p).to_vec(),
                palette::text_weak(),
                egui::Stroke::NONE,
            ));
        }
        left += 14.0;
        let mid = rect.center().y;
        let room = cols.albums - NUMBER + 4.0 - left;
        let colour = if depth == 0 { palette::text_bright() } else { palette::text() };
        let galley = super::elided(&painter, name.clone(), FontId::proportional(font::TEXT), colour, room);
        let cut = galley.elided;
        painter.galley(pos2(left, mid - galley.size().y / 2.0), galley, colour);
        let number = |x: f32, n: usize| {
            let font = FontId::proportional(font::TEXT);
            let text = format::number(n as u64);
            painter.text(pos2(x, mid), Align2::RIGHT_CENTER, text, font, palette::text_weak());
        };
        if !matches!(line, Line::Album(..)) {
            number(cols.albums, albums.len());
        }
        number(cols.tracks, tracks);

        // Why, or what is offered and not taken.
        let named_one = matches!(line, Line::Group(_)) && Family::of(&group.tag) != Family::Unnamed;
        let why = match (&offer, &one) {
            (Some(o), Some(genre)) if o.genre == *genre => why(o.why).to_owned(),
            (_, Some(_)) => tr!("your choice", "ваш выбор").to_owned(),
            _ if mixed => tr!("differs by album: unfold", "у альбомов по-разному").to_owned(),
            (Some(o), None) => tr!(
                format!("offered: {}", o.genre),
                format!("предлагается: {}", o.genre)
            ),
            _ if group.tag.is_empty() => tr!("to be chosen", "нужно выбрать").to_owned(),
            _ if offers => tr!("offers by album: unfold", "есть предложения: раскройте").to_owned(),
            _ if named_one && genre_order::is_general(&group.tag) => {
                tr!("could be exact, by artist", "можно уточнить по исполнителям").to_owned()
            }
            _ => String::new(),
        };
        let note = super::elided(
            &painter,
            why,
            FontId::proportional(font::NOTE),
            palette::text_weak(),
            cols.why.width() - 8.0,
        );
        painter.galley(
            pos2(cols.why.left() + 8.0, mid - note.size().y / 2.0),
            note,
            palette::text_weak(),
        );

        // What it becomes: a button that lists the genres.
        let label = match &one {
            Some(genre) => RichText::new(format!("» {genre}")).color(palette::accent()),
            None if mixed => RichText::new(tr!("» several", "» разные")).color(palette::accent()),
            None => RichText::new(tr!("as it is", "как есть")).color(palette::text_weak()),
        };
        let button = egui::Button::new((label, egui::Atom::grow())).truncate().frame_when_inactive(some);
        let at = cols.becomes.shrink2(vec2(2.0, 3.0));
        let mut inner = ui.new_child(
            egui::UiBuilder::new()
                .id_salt(("becomes", &place))
                .max_rect(at)
                .layout(Layout::left_to_right(Align::Center)),
        );
        let button = inner.add(button.min_size(vec2(at.width(), at.height())));
        let mut offered: Vec<String> = offer.iter().map(|o| o.genre.clone()).collect();
        for g in group.named.iter().filter(|g| !offered.contains(g)).cloned().collect::<Vec<_>>() {
            offered.push(g);
        }
        let asked = self.picker(&button, &offered, one.as_deref());

        // The changes, once nothing is borrowed.
        let toggle_fold = unfolds && resp.clicked();
        if cut {
            resp.on_hover_text(name);
        }
        let group = &self.groups[g];
        if let Some(genre) = asked {
            self.choices.set_all(group, place, genre);
        } else if toggled {
            if some {
                self.choices.set_all(group, place, None);
            } else {
                self.choices.take_offers(group, &place);
            }
        } else if toggle_fold && !self.unfolded.remove(&place) {
            self.unfolded.insert(place);
        }
    }

    /// The list a row's button opens: a field of one's own, what is
    /// offered, all the genres like what is typed. The genre chosen, or
    /// none for as it is.
    fn picker(&mut self, button: &egui::Response, offered: &[String], now: Option<&str>) -> Option<Option<String>> {
        let mut chosen = None;
        if button.clicked() {
            self.typed.clear();
        }
        let shown = egui::Popup::menu(button)
            .id(button.id.with("genre_menu"))
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                ui.set_width(240.0);
                let field = ui.add(
                    egui::TextEdit::singleline(&mut self.typed)
                        .desired_width(f32::INFINITY)
                        .hint_text(tr!("find or type one's own", "найти или вписать свой")),
                );
                if button.clicked() {
                    field.request_focus();
                }
                let typed = self.typed.trim().to_owned();
                let enter = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                if enter && !typed.is_empty() {
                    // As the library spells it.
                    let known = self.genres.iter().find(|g| g.to_lowercase() == typed.to_lowercase());
                    chosen = Some(Some(known.cloned().unwrap_or(typed.clone())));
                }
                let item = |ui: &mut Ui, text: &str, on: bool| {
                    let wide = egui::Button::selectable(on, text).min_size(vec2(ui.available_width(), 0.0));
                    ui.add(wide.truncate()).clicked()
                };
                if typed.is_empty() {
                    if item(ui, tr!("As it is", "Как есть"), now.is_none()) {
                        chosen = Some(None);
                    }
                    for g in offered {
                        if item(ui, g, now == Some(g)) {
                            chosen = Some(Some(g.clone()));
                        }
                    }
                }
                ui.separator();
                let like = typed.to_lowercase();
                egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                    for g in self.genres.iter().filter(|g| g.to_lowercase().contains(&like)) {
                        if item(ui, g, now == Some(g)) {
                            chosen = Some(Some(g.clone()));
                        }
                    }
                });
                if chosen.is_some() {
                    ui.close();
                }
            });
        // Over the modal, whose press raises it (`conventions.md`).
        if let Some(shown) = &shown {
            button.ctx.set_sublayer(button.layer_id, shown.response.layer_id);
        }
        chosen
    }

    /// What will be written, how far it is or what was; Apply and the
    /// others: whether to apply, whether to take the last writing back.
    fn foot(&mut self, ui: &mut Ui, close: &mut bool) -> (bool, bool) {
        let (mut apply, mut undo) = (false, false);
        let (files, albums) = self.choices.changes(&self.groups);
        let busy = self.busy();
        let tracks = |n: usize| i18n::count(n as u64, ["track", "tracks"], ["трек", "трека", "треков"]);
        ui.horizontal(|ui| {
            let words = (ui.available_width() - 420.0).max(120.0);
            ui.allocate_ui_with_layout(vec2(words, 24.0), Layout::left_to_right(Align::Center), |ui| {
                ui.set_width(words);
                if let Some(a) = &self.applying {
                    let done = a.done.load(Ordering::Relaxed);
                    ui.spinner();
                    let total = a.total;
                    ui.label(if a.undoing {
                        tr!(format!("Putting back… {done} of {total}"), format!("Возврат… {done} из {total}"))
                    } else {
                        tr!(format!("Writing… {done} of {total}"), format!("Запись… {done} из {total}"))
                    });
                } else if let Some((undone, o)) = &self.outcome
                    && files.is_empty()
                {
                    let mut text = if *undone {
                        tr!(format!("Put back: {}", tracks(o.written)), format!("Возвращено: {}", tracks(o.written)))
                    } else {
                        tr!(format!("Written: {}", tracks(o.written)), format!("Записано: {}", tracks(o.written)))
                    };
                    if o.skipped > 0 {
                        text += &tr!(
                            format!(", left alone: {}", o.skipped),
                            format!(", оставлено: {}", o.skipped)
                        );
                    }
                    ui.label(text);
                } else if files.is_empty() {
                    let text = tr!("Nothing is chosen to change", "Ничего не выбрано");
                    ui.label(RichText::new(text).color(palette::text_weak()));
                } else {
                    let albums = i18n::count(
                        albums as u64,
                        ["album", "albums"],
                        ["альбом", "альбома", "альбомов"],
                    );
                    let tracks = tracks(files.len());
                    ui.label(tr!(
                        format!("Will change: {albums}, {tracks}"),
                        format!("Изменится: {albums}, {tracks}")
                    ));
                }
                if let Some((_, o)) = &self.outcome
                    && !o.errors.is_empty()
                {
                    let text = tr!(
                        format!("Not written: {}", o.errors.len()),
                        format!("Не записано: {}", o.errors.len())
                    );
                    let all: Vec<String> = o
                        .errors
                        .iter()
                        .take(20)
                        .map(|(p, e): &(PathBuf, String)| format!("{}: {e}", p.display()))
                        .collect();
                    ui.label(RichText::new(text).color(palette::error()))
                        .on_hover_text(all.join("\n"));
                }
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let ready = !busy && !files.is_empty();
                apply = super::main_button(ui, ready, tr!("Apply", "Применить"), 110.0).clicked();
                let shut = egui::Button::new(tr!("Close", "Закрыть")).min_size(vec2(90.0, 0.0));
                *close |= ui.add_enabled(!busy, shut).clicked();
                if let Some(last) = &self.last {
                    let day = format::date(last.time);
                    let n = tracks(last.files.len());
                    undo = ui
                        .add_enabled(!busy, egui::Button::new(tr!("Take back", "Вернуть как было")))
                        .on_hover_text(tr!(
                            format!("The genres before the writing of {day} ({n}) are put back"),
                            format!("Возвращаются жанры, какими они были до записи {day} ({n})")
                        ))
                        .clicked();
                }
            });
        });
        // Kept for the albums to come: whole genres replaced only.
        let renamed: Vec<String> = self.choices.renamed().map(|(a, b)| format!("{a} » {b}")).collect();
        ui.horizontal(|ui| {
            ui.set_min_height(20.0);
            if !renamed.is_empty() {
                ui.add_enabled_ui(!busy, |ui| {
                    ui.checkbox(
                        &mut self.remember,
                        tr!("Keep the replacements for new albums", "Запомнить замены для новых альбомов"),
                    )
                    .on_hover_text(tr!(
                        format!("\"Prepare the album\" will write so:\n{}", renamed.join("\n")),
                        format!("«Подготовить альбом» будет писать так:\n{}", renamed.join("\n"))
                    ));
                });
            }
        });
        (apply, undo)
    }
}

/// The columns' places in a row.
struct Columns {
    /// The right edges of the numbers.
    albums: f32,
    tracks: f32,
    becomes: Rect,
    why: Rect,
}

impl Columns {
    fn of(rect: Rect) -> Columns {
        // A narrow window: the reasons give way first.
        let why = WHY.min((rect.width() - 480.0).max(0.0));
        let why = rect.with_min_x(rect.right() - why);
        let becomes = Rect::from_min_max(pos2(why.left() - BECOMES, rect.top()), why.left_bottom());
        Columns {
            albums: becomes.left() - 10.0 - NUMBER,
            tracks: becomes.left() - 10.0,
            becomes,
            why,
        }
    }
}

fn group_name(g: &Group) -> String {
    if g.tag.is_empty() {
        tr!("No genre", "Без жанра").to_owned()
    } else {
        g.tag.clone()
    }
}

fn why(why: Why) -> &'static str {
    match why {
        Why::Several => tr!("several genres in the tag", "в теге несколько жанров"),
        Why::Others => tr!("as the artist's other albums", "как у других альбомов"),
        Why::Spelling => tr!("one spelling of it", "единое написание"),
        Why::Exact => tr!("the artist's other albums say", "точнее, как у других альбомов"),
    }
}
