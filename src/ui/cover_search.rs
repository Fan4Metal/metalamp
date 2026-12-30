//! The window that looks for an album's cover on the internet
//! (`library::cover_search`): the artist and the album in fields that can
//! be corrected, the covers found as a grid of pictures, the nearest names
//! first, each with its site and its real size; on the right the cover the
//! files have now over the one chosen, to compare. Opened by an album's
//! menu, it saves the one chosen into the tags and the folder's
//! `folder.jpg`; opened by the cover's menu of the file info, it hands the
//! picture over to be a new cover there, written by its Save with the
//! other fields. Opened by the folders' menu, it has the albums without a
//! cover in a column on the left (`ui::cover_queue`) and goes through them:
//! the first cover of the very album is chosen by itself, to be looked at
//! and saved or passed over; nothing is saved unasked.
//!
//! In a small program window (the player and playlist layout) it is a
//! window of its own, as the file info is.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use egui::{Align, Align2, FontId, Key, Layout, Rect, RichText, Sense, TextureHandle, Ui, pos2, vec2};

use crate::audio::Releaser;
use crate::library::cover_search::{self, Found, Job, Msg, Query, Saved, Search, Shown, Site};
use crate::library::edit::{self, WriteTags};
use crate::library::{covers, cue};
use crate::settings::{CoverPriority, CoverSide, Settings};
use crate::library::Library;
use crate::ui::cover_queue::{Mark, Queue};
use crate::ui::font;
use crate::ui::icons::{self, Icon};
use crate::ui::settings::{LevelCombo, round_widgets};
use crate::{format, i18n, palette};

const SIZE: egui::Vec2 = vec2(940.0, 690.0);
/// The albums' column, and the room beside it.
const QUEUE_WIDTH: f32 = 226.0;
const GAP: f32 = 14.0;
const LEAST: egui::Vec2 = vec2(480.0, 300.0);
const PADDING: f32 = 18.0;
/// A cover of the grid, the room round it and the lines under it.
const COVER: f32 = 156.0;
const PAD: f32 = 6.0;
const LINES: f32 = 58.0;
/// The column of the two covers compared.
const SIDE_WIDTH: f32 = 220.0;
/// The largest side of the covers compared and shown large, in pixels.
const LARGE: u32 = 1600;
const SMOOTH: egui::TextureOptions =
    egui::TextureOptions::LINEAR.with_mipmap_mode(Some(egui::TextureFilter::Linear));

/// A cover found: its site and its place in the site's answer.
type At = (Site, usize);

enum Preview {
    Waiting,
    Ready(TextureHandle),
    Failed,
}

struct Item {
    found: Found,
    preview: Preview,
    size: Option<(u32, u32)>,
}

/// What became of a site's search.
#[derive(Default)]
struct Answer {
    items: Vec<Item>,
    /// Its albums came, or did not (why).
    came: Option<Result<(), String>>,
}

/// A cover of the column on the right.
struct Large {
    bytes: Arc<Vec<u8>>,
    size: (u32, u32),
    texture: TextureHandle,
}

enum Picture {
    Coming(Receiver<Result<Shown, String>>),
    Here(Large),
    /// Why is in the log.
    Failed,
}

struct Saving {
    done: Arc<AtomicUsize>,
    total: usize,
    answer: Receiver<Saved>,
    thread: Option<std::thread::JoinHandle<()>>,
}

/// What the window is opened for.
#[derive(Default)]
pub struct Target {
    pub paths: Vec<PathBuf>,
    pub query: Query,
    pub goes: Goes,
}

/// Where the picture chosen goes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Goes {
    /// Into the files and the folder, saved here.
    #[default]
    Files,
    /// To the file info, or the album's preparation, which asked: it is
    /// handed over and written there.
    Info,
    Prepare,
}

#[derive(Default)]
pub struct CoverSearch {
    pub open: bool,
    /// The picture chosen for the window that asked, for the app to hand
    /// over.
    pub taken: Option<(Goes, Arc<Vec<u8>>)>,
    /// The albums gone through, in a column of their own.
    queue: Option<Queue>,
    /// The first cover of the album was chosen by itself, or need not be.
    offered: bool,
    priority: CoverPriority,
    target: Target,
    /// Those of the files whose tags can be written.
    writable: Vec<PathBuf>,
    /// The folder the picture can go into, and whether it has a
    /// `folder.jpg`.
    folder: Option<(PathBuf, bool)>,
    /// The search under way, and what was asked.
    search: Option<Search>,
    asked: Query,
    answers: HashMap<Site, Answer>,
    current: Option<Receiver<Option<Shown>>>,
    now: Option<Large>,
    chosen: Option<(At, Picture)>,
    zoomed: Option<Zoomed>,
    saving: Option<Saving>,
    errors: Vec<String>,
    /// In a window of its own; just opened.
    windowed: bool,
    fresh: bool,
    window: super::OwnWindow,
}

#[derive(Clone, Copy, PartialEq)]
enum Zoomed {
    Now,
    Chosen,
}

/// What a frame of the window leaves for the app.
#[derive(Default)]
pub struct Done {
    /// The settings changed.
    pub changed: bool,
    /// Tags were written: they are read again.
    pub written: bool,
    /// The folder whose picture was.
    pub folder: Option<PathBuf>,
}

#[derive(Default)]
struct Acts {
    close: bool,
    search: bool,
    choose: Option<At>,
    zoom: Option<Zoomed>,
    save: bool,
    changed: bool,
    /// To this album of the queue (none: to no album).
    go: Option<Option<usize>>,
    pass_over: bool,
}

fn title() -> &'static str {
    tr!("Cover search", "Поиск обложки")
}

impl CoverSearch {
    /// Opens the window on `target`'s files and looks at once.
    pub fn open(&mut self, ctx: &egui::Context, target: Target, priority: CoverPriority) {
        if target.paths.is_empty() || self.busy() {
            return;
        }
        *self = CoverSearch {
            open: true,
            fresh: true,
            priority,
            ..Default::default()
        };
        self.turn_to(ctx, target);
    }

    /// Opens the window on the library's albums without a cover.
    pub fn open_queue(&mut self, ctx: &egui::Context, library: &Arc<Library>, priority: CoverPriority) {
        if self.busy() {
            return;
        }
        *self = CoverSearch {
            open: true,
            fresh: true,
            priority,
            queue: Some(Queue::start(ctx, library, priority)),
            ..Default::default()
        };
    }

    /// To the queue's album at `i`; none: to no album.
    fn go(&mut self, ctx: &egui::Context, i: Option<usize>) {
        let Some(queue) = &mut self.queue else { return };
        let target = queue.go(i).map(|album| Target {
            paths: album.paths.clone(),
            query: Query {
                artist: album.artist.clone(),
                album: album.title.clone(),
            },
            goes: Goes::Files,
        });
        self.turn_to(ctx, target.unwrap_or_default());
    }

    /// The window, open, on `target`'s files, and looks at once.
    fn turn_to(&mut self, ctx: &egui::Context, target: Target) {
        *self = CoverSearch {
            open: true,
            fresh: self.fresh,
            windowed: self.windowed,
            window: std::mem::take(&mut self.window),
            queue: self.queue.take(),
            priority: self.priority,
            writable: target
                .paths
                .iter()
                .filter(|p| !cue::is_track(p) && edit::writable(p))
                .cloned()
                .collect(),
            folder: covers::common_folder(&target.paths).map(|f| {
                let (_, exists) = covers::folder_jpg(&f);
                (f, exists)
            }),
            current: (!target.paths.is_empty())
                .then(|| cover_search::current(ctx, target.paths.clone(), self.priority, LARGE)),
            target,
            ..Default::default()
        };
        self.start(ctx);
    }

    /// A cover is being written.
    pub fn busy(&self) -> bool {
        self.saving.is_some()
    }

    /// The program ends: a writing under way is waited for.
    pub fn finish(&mut self) {
        if let Some(thread) = self.saving.take().and_then(|s| s.thread) {
            log::info!("the program ends: waiting for the cover's writing");
            let _ = thread.join();
        }
    }

    fn start(&mut self, ctx: &egui::Context) {
        let query = &self.target.query;
        if query.is_empty() {
            return;
        }
        self.asked = query.clone();
        self.answers.clear();
        self.chosen = None;
        self.offered = false;
        self.search = Some(Search::start(ctx, query));
    }

    /// Going through the albums, the first cover of the very album is
    /// chosen once both sites answered, unless one was by hand.
    fn offer(&mut self, ctx: &egui::Context) {
        let came = self.answers.values().filter(|a| a.came.is_some()).count();
        if self.queue.is_none() || self.offered || came < Site::ALL.len() {
            return;
        }
        self.offered = true;
        let (all, same) = self.order();
        if same > 0 && self.chosen.is_none() {
            self.choose(ctx, all[0]);
        }
    }

    /// No album to look for: the queue is being made, is empty or done.
    fn idle(&self) -> bool {
        self.queue.is_some() && self.target.paths.is_empty()
    }

    /// What the search told.
    fn take(&mut self, ctx: &egui::Context, msg: Msg) {
        match msg {
            Msg::Answer(site, found) => {
                let answer = self.answers.entry(site).or_default();
                answer.came = Some(found.as_ref().map(|_| ()).map_err(Clone::clone));
                answer.items = found
                    .unwrap_or_default()
                    .into_iter()
                    .map(|found| Item {
                        found,
                        preview: Preview::Waiting,
                        size: None,
                    })
                    .collect();
            }
            Msg::Preview(site, i, image) => {
                if let Some(item) = self.answers.get_mut(&site).and_then(|a| a.items.get_mut(i)) {
                    item.preview = match image {
                        Some(image) => Preview::Ready(ctx.load_texture("cover_found", image, SMOOTH)),
                        None => Preview::Failed,
                    };
                }
            }
            Msg::Size(site, i, size) => {
                if let Some(item) = self.answers.get_mut(&site).and_then(|a| a.items.get_mut(i)) {
                    item.size = Some(size);
                }
            }
        }
    }

    /// `side`: what a small cover is less than (the queue's).
    fn poll(&mut self, ctx: &egui::Context, side: u32) -> Done {
        let mut done = Done::default();
        if let Some(queue) = &mut self.queue {
            if queue.poll(side) {
                let first = queue.next(side);
                self.go(ctx, first);
            } else if queue.looking().is_some() {
                // The count goes on.
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
            }
        }
        let msgs: Vec<Msg> = self.search.iter().flat_map(Search::poll).collect();
        for msg in msgs {
            self.take(ctx, msg);
        }
        self.offer(ctx);
        let large = |shown: Shown| Large {
            bytes: shown.bytes,
            size: shown.size,
            texture: ctx.load_texture("cover_large", shown.image, SMOOTH),
        };
        if let Some(rx) = &self.current {
            match rx.try_recv() {
                Ok(shown) => {
                    self.now = shown.map(large);
                    self.current = None;
                }
                Err(TryRecvError::Disconnected) => self.current = None,
                Err(TryRecvError::Empty) => {}
            }
        }
        if let Some((_, picture)) = &mut self.chosen
            && let Picture::Coming(rx) = picture
        {
            match rx.try_recv() {
                Ok(Ok(shown)) => *picture = Picture::Here(large(shown)),
                Ok(Err(_)) | Err(TryRecvError::Disconnected) => *picture = Picture::Failed,
                Err(TryRecvError::Empty) => {}
            }
        }
        if let Some(saving) = &self.saving {
            match saving.answer.try_recv() {
                Ok(saved) => {
                    self.saving = None;
                    done.written = saved.written > 0;
                    done.folder = saved.folder;
                    self.errors = saved.errors;
                    if self.errors.is_empty() {
                        self.done_with(ctx, Mark::Saved, side);
                    }
                }
                Err(TryRecvError::Disconnected) => {
                    self.saving = None;
                    self.errors = vec![tr!("cannot be written", "не удалось записать").into()];
                }
                Err(TryRecvError::Empty) => {
                    ctx.request_repaint_after(std::time::Duration::from_millis(100));
                }
            }
        }
        done
    }

    /// The album is saved or passed over: the next one, or, without a
    /// queue, the end.
    fn done_with(&mut self, ctx: &egui::Context, mark: Mark, side: u32) {
        match &mut self.queue {
            Some(queue) => {
                queue.mark(mark);
                let next = queue.next(side);
                self.go(ctx, next);
            }
            None => self.close(),
        }
    }

    /// Everything of the search is given up, but the picture taken.
    fn close(&mut self) {
        *self = CoverSearch {
            taken: self.taken.take(),
            ..Default::default()
        };
    }

    /// Draws the window while it is open; `owner`: the window it lies over.
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        owner: Option<isize>,
        settings: &mut Settings,
        how: WriteTags,
        releaser: impl FnOnce() -> Releaser,
    ) -> Done {
        let mut done = self.poll(ctx, settings.cover_small_side);
        if !self.open {
            return done;
        }
        let fresh = std::mem::take(&mut self.fresh);
        if fresh {
            let room = ctx.content_rect().size();
            self.windowed = room.x < 720.0 || room.y < 480.0;
        }
        let mut acts = Acts::default();
        if self.windowed {
            self.own_window(ctx, owner, fresh, settings, &mut acts);
        } else {
            let modal = egui::Modal::new(egui::Id::new("cover_search"))
                .frame(
                    egui::Frame::window(&ctx.style_of(egui::Theme::Dark))
                        .fill(palette::panel_bg())
                        .inner_margin(egui::Margin::same(PADDING as i8))
                        .corner_radius(10.0),
                )
                .show(ctx, |ui| {
                    let size = super::modal_size(ctx, self.size(), 12.0 + PADDING);
                    self.content(ui, size, settings, &mut acts);
                    self.show_zoomed(ctx);
                });
            if !fresh && !modal.any_popup_open {
                self.keys(ctx, settings, &mut acts);
            }
        }
        done.changed = acts.changed;
        if acts.search {
            self.start(ctx);
        }
        if let Some(at) = acts.choose {
            self.choose(ctx, at);
        }
        if acts.zoom.is_some() {
            self.zoomed = acts.zoom;
        }
        if acts.save && self.can_save(settings) {
            self.save(ctx, settings, how, releaser);
        }
        if !self.busy() {
            if acts.pass_over {
                self.done_with(ctx, Mark::PassedOver, settings.cover_small_side);
            } else if let Some(i) = acts.go {
                self.go(ctx, i);
            }
            if acts.close {
                self.close();
            }
        }
        done
    }

    /// The content's size, when there is room for it.
    fn size(&self) -> egui::Vec2 {
        let column = if self.queue.is_some() { QUEUE_WIDTH + GAP } else { 0.0 };
        SIZE + vec2(column, 0.0)
    }

    /// The search in a window of its own (the file info's way): frameless,
    /// owned by `owner`, moved by its top.
    fn own_window(
        &mut self,
        ctx: &egui::Context,
        owner: Option<isize>,
        fresh: bool,
        settings: &mut Settings,
        acts: &mut Acts,
    ) {
        let size = self.size() + vec2(2.0 * PADDING, 2.0 * PADDING);
        let over = ctx
            .input(|i| i.viewport().outer_rect)
            .unwrap_or(ctx.content_rect());
        // Not above the program's window: its top, by which it is moved,
        // would be off the screen.
        let place = over.center() - size / 2.0;
        let place = pos2(place.x, place.y.max(over.top()));
        let builder = super::OwnWindow::builder(egui::ViewportBuilder::default())
            .with_title(title())
            .with_decorations(false)
            .with_resizable(true)
            .with_inner_size(size)
            .with_min_inner_size(vec2(720.0, 480.0))
            .with_position(place)
            .with_minimize_button(false)
            .with_maximize_button(false)
            .with_taskbar(false)
            .with_icon(crate::window_icon());
        let id = egui::ViewportId::from_hash_of("cover_search_window");
        let dark = palette::current().dark;
        ctx.show_viewport_immediate(id, builder, |ui, _class| {
            let ctx = ui.ctx().clone();
            self.window.follow(&ctx, title(), owner, dark);
            if ctx.input(|i| i.viewport().close_requested()) {
                acts.close = true;
            }
            crate::ui::frameless::resize_edges(ui, true);
            egui::CentralPanel::default()
                .frame(
                    egui::Frame::NONE
                        .fill(palette::panel_bg())
                        .inner_margin(egui::Margin::same(PADDING as i8)),
                )
                .show(ui, |ui| {
                    let whole = ctx.content_rect();
                    let top = Rect::from_min_size(whole.min, vec2(whole.width(), PADDING + 30.0));
                    let id = ui.id().with("cover_search_drag");
                    crate::ui::frameless::drag_area(ui, top, id, Sense::hover());
                    let size = ui.available_size();
                    self.content(ui, size, settings, acts);
                });
            self.show_zoomed(&ctx);
            if !fresh {
                self.keys(&ctx, settings, acts);
            }
        });
    }

    /// Esc closes; Enter, no field holding it, saves; left and right show
    /// the cover now and the one chosen large, to compare; up and down go
    /// to the queue's other albums.
    fn keys(&self, ctx: &egui::Context, settings: &Settings, acts: &mut Acts) {
        if self.zoomed.is_some() || self.busy() || ctx.memory(|m| m.focused().is_some()) {
            return;
        }
        acts.close |= ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape));
        acts.save |= ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Enter));
        if self.both().is_some() {
            for (key, zoomed) in [(Key::ArrowLeft, Zoomed::Now), (Key::ArrowRight, Zoomed::Chosen)] {
                if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, key)) {
                    acts.zoom = Some(zoomed);
                }
            }
        }
        let Some(queue) = &self.queue else { return };
        for (key, down) in [(Key::ArrowUp, false), (Key::ArrowDown, true)] {
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, key))
                && let Some(i) = queue.beside(down, settings.cover_small_side)
            {
                acts.go = Some(Some(i));
            }
        }
    }

    fn content(&mut self, ui: &mut Ui, size: egui::Vec2, settings: &mut Settings, acts: &mut Acts) {
        round_widgets(ui);
        // A window made small while it is open: cut off, not laid out in
        // less than nothing.
        let size = size.max(LEAST + self.size() - SIZE);
        ui.set_width(size.x);
        ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
        let top = ui.cursor().top();
        let busy = self.busy();
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(match &self.queue {
                    Some(q) if q.shows_small() => tr!("Albums with small covers", "Альбомы с мелкими обложками"),
                    Some(_) => tr!("Albums without a cover", "Альбомы без обложек"),
                    None => title(),
                })
                    .size(20.0)
                    .strong()
                    .color(palette::text_bright()),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if !busy {
                    acts.close |= super::close_cross(ui);
                }
            });
        });
        const FOOT: f32 = 44.0;
        let height = (size.y - (ui.cursor().top() - top) - FOOT).max(120.0);
        let (mut body, _) = ui.allocate_exact_size(vec2(size.x, height), Sense::hover());
        ui.scope(|ui| {
            if busy {
                ui.disable();
            }
            if let Some(queue) = &mut self.queue {
                let column = body.with_max_x(body.left() + QUEUE_WIDTH);
                acts.go = queue.column(ui, column, settings, &mut acts.changed);
                body.min.x = column.right() + GAP;
            }
            if self.idle() {
                ui.painter().rect_filled(body, 8.0, palette::list_bg());
                self.nothing(ui, body, settings.cover_small_side);
                return;
            }
            let mut top = ui.new_child(egui::UiBuilder::new().max_rect(body));
            self.fields(&mut top, acts);
            body.min.y = top.min_rect().bottom() + 10.0;
            let side = body.with_min_x(body.right() - SIDE_WIDTH);
            let grid = body.with_max_x(side.left() - GAP);
            self.grid(ui, grid, settings.cover_small_side, acts);
            self.compared(ui, side, acts);
        });
        ui.add_space(6.0);
        self.foot(ui, settings, acts);
    }

    /// The artist and the album, the button, and how the sites answered.
    fn fields(&mut self, ui: &mut Ui, acts: &mut Acts) {
        let row = vec2(ui.available_width(), 28.0);
        ui.allocate_ui_with_layout(row, Layout::left_to_right(Align::Center), |ui| {
            ui.set_min_height(row.y);
            let query = &mut self.target.query;
            // The button and the sites' answers beside them.
            let fields = (row.x - 330.0).clamp(160.0, 540.0);
            for (text, hint, share) in [
                (&mut query.artist, tr!("Artist", "Исполнитель"), 0.44),
                (&mut query.album, tr!("Album", "Альбом"), 0.56),
            ] {
                let field = ui.add(
                    egui::TextEdit::singleline(text)
                        .desired_width(fields * share)
                        .margin(egui::Margin::symmetric(8, 5))
                        .hint_text(hint),
                );
                acts.search |= super::take_leaving_key(ui, &field);
            }
            let ready = !self.target.query.is_empty();
            acts.search |= ui
                .add_enabled(ready, egui::Button::new(tr!("Search", "Найти")))
                .clicked();
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if self.search.is_none() {
                    return;
                }
                for site in Site::ALL.into_iter().rev() {
                    let name = site.name();
                    match self.answers.get(&site).and_then(|a| a.came.as_ref().map(|c| (a, c))) {
                        None => {
                            ui.label(RichText::new(name).size(font::NOTE).color(palette::text_weak()));
                            ui.add(egui::Spinner::new().size(12.0));
                        }
                        Some((a, Ok(()))) => {
                            let text = format!("{name}: {}", a.items.len());
                            ui.label(RichText::new(text).size(font::NOTE).color(palette::text_weak()));
                        }
                        Some((_, Err(e))) => {
                            let text = tr!(format!("{name}: no answer"), format!("{name}: нет ответа"));
                            ui.label(RichText::new(text).size(font::NOTE).color(palette::error()))
                                .on_hover_text(e);
                        }
                    }
                }
            });
        });
    }

    /// The covers found in the order shown: those of the album asked for,
    /// then the others; how many are of the album.
    fn order(&self) -> (Vec<At>, usize) {
        let mut all: Vec<(At, &Found)> = Site::ALL
            .into_iter()
            .filter_map(|s| Some((s, self.answers.get(&s)?)))
            .flat_map(|(s, a)| a.items.iter().enumerate().map(move |(i, item)| ((s, i), &item.found)))
            .collect();
        all.sort_by(|(x, a), (y, b)| {
            b.same
                .cmp(&a.same)
                .then(b.near.total_cmp(&a.near))
                // Equally near: the sites by turns.
                .then(x.1.cmp(&y.1))
        });
        let same = all.iter().filter(|(_, f)| f.same).count();
        (all.into_iter().map(|(at, _)| at).collect(), same)
    }

    fn item(&self, (site, i): At) -> Option<&Item> {
        self.answers.get(&site)?.items.get(i)
    }

    fn grid(&self, ui: &mut Ui, rect: Rect, small_side: u32, acts: &mut Acts) {
        ui.painter().rect_filled(rect, 8.0, palette::list_bg());
        let (all, same) = self.order();
        if all.is_empty() {
            self.nothing(ui, rect, small_side);
            return;
        }
        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink(6.0)));
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        egui::ScrollArea::vertical()
            // Another search starts from its top.
            .id_salt(("covers_found", &self.asked.artist, &self.asked.album))
            .auto_shrink([false, false])
            .show(&mut ui, |ui| {
                let (exact, others) = all.split_at(same);
                self.cards(ui, exact, acts);
                if !others.is_empty() {
                    let text = if exact.is_empty() {
                        tr!(
                            "The album was not found; those of like names:",
                            "Сам альбом не найден; похожие по названию:"
                        )
                    } else {
                        tr!("Other albums", "Другие альбомы")
                    };
                    let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::hover());
                    ui.painter().text(
                        pos2(line.left() + PAD, line.center().y),
                        Align2::LEFT_CENTER,
                        text,
                        FontId::proportional(font::LIST),
                        palette::text_weak(),
                    );
                    self.cards(ui, others, acts);
                }
            });
    }

    /// The words where no cover is shown: looking, none found, nothing to
    /// look for, no site answered; of the queue, being made, empty or done.
    fn nothing(&self, ui: &Ui, rect: Rect, small_side: u32) {
        let came = |ok: bool| {
            let answers = self.answers.values().filter_map(|a| a.came.as_ref());
            answers.filter(|c| c.is_ok() == ok).count()
        };
        let queue = self.queue.as_ref().filter(|_| self.idle());
        let reading = queue.and_then(Queue::looking);
        let looking =
            reading.is_some() || self.search.is_some() && came(true) + came(false) < Site::ALL.len();
        let counted;
        let text = if let Some((done, total)) = reading {
            counted = tr!(
                format!("Looking at the albums' covers… {done} of {total}"),
                format!("Просмотр обложек альбомов… {done} из {total}")
            );
            &counted
        } else if let Some(queue) = queue {
            match (queue.is_empty(small_side), queue.shows_small()) {
                (true, false) => tr!("Every album has a cover", "Обложки есть у всех альбомов"),
                (true, true) => tr!("No cover is that small", "Таких мелких обложек нет"),
                (false, _) => tr!("All the albums of the list were gone through", "Все альбомы списка пройдены"),
            }
        } else if self.search.is_none() {
            tr!(
                "The tags name neither the artist nor the album: type them above",
                "В тегах нет ни исполнителя, ни альбома: впишите их выше"
            )
        } else if looking {
            tr!("Looking for covers…", "Поиск обложек…")
        } else if came(true) == 0 {
            tr!(
                "The sites did not answer: check the internet connection",
                "Сайты не ответили: проверьте подключение к интернету"
            )
        } else {
            tr!(
                "Nothing was found: try a shorter or another name",
                "Ничего не найдено: попробуйте название короче или другое"
            )
        };
        if looking {
            let at = Rect::from_center_size(rect.center() - vec2(0.0, 30.0), vec2(26.0, 26.0));
            egui::Spinner::new().paint_at(ui, at);
        }
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            text,
            FontId::proportional(font::LIST),
            palette::text_weak(),
        );
    }

    fn cards(&self, ui: &mut Ui, all: &[At], acts: &mut Acts) {
        let (w, h) = (COVER + 2.0 * PAD, COVER + PAD + LINES);
        // Room for the scroll bar.
        let room = ui.available_width() - 10.0;
        let columns = ((room / w) as usize).max(1);
        let step = room / columns as f32;
        for row in all.chunks(columns) {
            let (line, _) = ui.allocate_exact_size(vec2(room, h), Sense::hover());
            if !ui.is_rect_visible(line) {
                continue;
            }
            for (i, &at) in row.iter().enumerate() {
                let left = line.left() + step * i as f32 + (step - w) / 2.0;
                let cell = Rect::from_min_size(pos2(left, line.top()), vec2(w, h - 4.0));
                self.card(ui, cell, at, acts);
            }
        }
    }

    fn card(&self, ui: &Ui, cell: Rect, at: At, acts: &mut Acts) {
        let Some(item) = self.item(at) else { return };
        let resp = ui.interact(cell, egui::Id::new(("cover_found", at)), Sense::click());
        let picture = self.chosen.as_ref().filter(|(c, _)| *c == at).map(|(_, p)| p);
        let chosen = picture.is_some();
        let painter = ui.painter();
        if chosen {
            painter.rect_filled(cell, 6.0, palette::selected_bg());
        } else if resp.hovered() {
            painter.rect_filled(cell, 6.0, palette::hover());
        }
        let cover = Rect::from_min_size(cell.min + vec2(PAD, PAD), vec2(COVER, COVER));
        match &item.preview {
            Preview::Ready(texture) => paint_cover(ui, cover, texture),
            Preview::Failed => super::no_cover(painter, cover, 4.0),
            Preview::Waiting => {
                painter.rect_filled(cover, 4.0, palette::card_bg());
                let spinner = Rect::from_center_size(cover.center(), vec2(18.0, 18.0));
                egui::Spinner::new().paint_at(ui, spinner);
            }
        }
        if chosen {
            painter.rect_stroke(
                cover,
                4.0,
                egui::Stroke::new(2.0, palette::accent()),
                egui::StrokeKind::Outside,
            );
        }
        let f = &item.found;
        let by = if f.year > 0 {
            format!("{} · {}", f.artist, f.year)
        } else {
            f.artist.clone()
        };
        let mut y = cover.bottom() + 4.0;
        let mut line = |text: &str, size: f32, color| {
            let galley = super::elided(painter, text.to_owned(), FontId::proportional(size), color, COVER);
            let cut = galley.elided;
            let height = galley.size().y;
            painter.galley(pos2(cover.left(), y), galley, color);
            y += height + 1.0;
            cut
        };
        let mut cut = line(&f.album, font::TEXT, palette::text());
        cut |= line(&by, font::NOTE, palette::text_weak());
        line(at.0.name(), font::NOTE, palette::text_weak());
        if let Some((w, h)) = item.size {
            painter.text(
                pos2(cover.right(), y - 1.0),
                Align2::RIGHT_BOTTOM,
                format!("{w}×{h}"),
                FontId::proportional(font::NOTE),
                palette::text(),
            );
        }
        if super::double_clicked(&resp) {
            acts.zoom = Some(Zoomed::Chosen);
        } else if resp.clicked() && !matches!(picture, Some(Picture::Here(_) | Picture::Coming(_))) {
            acts.choose = Some(at);
        }
        if cut {
            resp.on_hover_text(format!("{}\n{by}", f.album));
        }
    }

    /// The cover the files have, over the one chosen.
    fn compared(&self, ui: &mut Ui, rect: Rect, acts: &mut Acts) {
        // A heading and a line of notes with each.
        const WORDS: f32 = 46.0;
        let cover = (rect.height() / 2.0 - WORDS).min(rect.width()).max(40.0);
        let half = rect.height() / 2.0;
        let place = |n: f32| Rect::from_min_size(rect.min + vec2(0.0, n * half), vec2(rect.width(), half));

        let now = match (&self.now, &self.current) {
            (Some(l), _) => Compared::Here(&l.texture, note(l)),
            (None, Some(_)) => Compared::Coming(None),
            (None, None) => Compared::None(tr!("No cover", "Обложки нет").into()),
        };
        if compared_cover(ui, place(0.0), cover, tr!("Now", "Сейчас"), &now) {
            acts.zoom = Some(Zoomed::Now);
        }
        let new = match &self.chosen {
            Some((_, Picture::Here(l))) => Compared::Here(&l.texture, note(l)),
            Some((at, Picture::Coming(_))) => Compared::Coming(match self.item(*at).map(|i| &i.preview) {
                Some(Preview::Ready(t)) => Some(t),
                _ => None,
            }),
            Some((_, Picture::Failed)) => {
                Compared::None(tr!("Could not be received", "Не удалось загрузить").into())
            }
            None => Compared::None(tr!("Not chosen yet", "Ещё не выбрана").into()),
        };
        if compared_cover(ui, place(1.0), cover, tr!("New", "Новая"), &new) {
            acts.zoom = Some(Zoomed::Chosen);
        }
    }

    /// Where the cover goes, and the buttons.
    fn foot(&mut self, ui: &mut Ui, settings: &mut Settings, acts: &mut Acts) {
        let busy = self.busy();
        ui.horizontal(|ui| {
            ui.set_min_height(28.0);
            if let Some(saving) = &self.saving {
                let (done, total) = (saving.done.load(Ordering::Relaxed), saving.total);
                ui.spinner();
                ui.label(tr!(
                    format!("Writing… {done} of {total}"),
                    format!("Запись… {done} из {total}")
                ));
            } else if self.target.goes != Goes::Files {
                let text = if self.target.goes == Goes::Info {
                    tr!(
                        "The cover goes into the file info's window and is written by its Save",
                        "Обложка попадёт в окно сведений и запишется там кнопкой «Сохранить»"
                    )
                } else {
                    tr!(
                        "The cover goes into the album's preparation and is written by its Apply",
                        "Обложка попадёт в подготовку альбома и запишется там кнопкой «Применить»"
                    )
                };
                ui.label(RichText::new(text).size(font::NOTE).color(palette::text_weak()));
            } else if !self.idle() {
                self.places(ui, settings, acts);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let text = if self.target.goes != Goes::Files {
                    tr!("Take it", "Взять")
                } else {
                    tr!("Save", "Сохранить")
                };
                acts.save |= super::main_button(ui, self.can_save(settings), text, 110.0).clicked();
                if self.queue.is_some() {
                    let pass = egui::Button::new(tr!("Pass over", "Пропустить")).min_size(vec2(100.0, 0.0));
                    acts.pass_over = ui.add_enabled(!busy && !self.idle(), pass).clicked();
                }
                let cancel = if self.queue.is_some() {
                    tr!("Close", "Закрыть")
                } else {
                    tr!("Cancel", "Отмена")
                };
                let cancel = egui::Button::new(cancel).min_size(vec2(90.0, 0.0));
                acts.close |= ui.add_enabled(!busy, cancel).clicked();
                if !self.errors.is_empty() {
                    let n = self.errors.len();
                    let text = tr!(format!("Not written: {n}"), format!("Не записано: {n}"));
                    let all: Vec<&str> = self.errors.iter().take(20).map(String::as_str).collect();
                    ui.label(RichText::new(text).color(palette::error()))
                        .on_hover_text(all.join("\n"));
                }
            });
        });
    }

    /// The places the cover is saved to, with the size in the tags.
    fn places(&self, ui: &mut Ui, settings: &mut Settings, acts: &mut Acts) {
        let n = self.writable.len() as u64;
        let files = i18n::count(n, ["file", "files"], ["файл", "файла", "файлов"]);
        let mut off = false;
        let resp = ui
            .add_enabled_ui(n > 0, |ui| {
                let on = if n > 0 { &mut settings.cover_search_tags } else { &mut off };
                let text = if n > 0 {
                    tr!(format!("Into the tags ({files})"), format!("В теги ({files})"))
                } else {
                    tr!("Into the tags", "В теги").to_owned()
                };
                ui.checkbox(on, text)
            })
            .inner
            .on_disabled_hover_text(tr!(
                "Tags of these files cannot be written",
                "Теги этих файлов записать нельзя"
            ));
        acts.changed |= resp.changed();
        ui.add_enabled_ui(n > 0 && settings.cover_search_tags, |ui| {
            let label = |side: CoverSide| match side.pixels() {
                None => side.label(),
                Some(px) => tr!(format!("up to {px} px"), format!("до {px} пикс.")),
            };
            let was = settings.tag_cover_side;
            egui::ComboBox::from_id_salt("cover_search_side")
                .width(120.0)
                .selected_text(label(was))
                .show_level(ui, |ui| {
                    for side in CoverSide::ALL {
                        ui.selectable_value(&mut settings.tag_cover_side, side, label(side));
                    }
                })
                .response
                .on_hover_text(tr!(
                    "The largest side of the cover in the tags: a larger picture is made this large",
                    "Наибольшая сторона обложки в тегах: картинка крупнее уменьшается до неё"
                ));
            acts.changed |= settings.tag_cover_side != was;
        });
        ui.add_space(8.0);
        let exists = self.folder.as_ref().is_some_and(|(_, exists)| *exists);
        let resp = ui
            .add_enabled_ui(self.folder.is_some(), |ui| {
                let on = if self.folder.is_some() { &mut settings.cover_search_folder } else { &mut off };
                ui.checkbox(
                    on,
                    if exists {
                        tr!("Replace folder.jpg", "Заменить folder.jpg")
                    } else {
                        tr!("Into folder.jpg", "В folder.jpg")
                    },
                )
            })
            .inner
            .on_hover_text(tr!(
                "The picture into the album's folder, in its full size",
                "Картинка в папку альбома, в полном размере"
            ))
            .on_disabled_hover_text(tr!(
                "The files lie in different folders",
                "Файлы лежат в разных папках"
            ));
        acts.changed |= resp.changed();
    }

    fn choose(&mut self, ctx: &egui::Context, at: At) {
        let Some(item) = self.item(at) else { return };
        let rx = cover_search::download(ctx, &item.found, LARGE);
        self.chosen = Some((at, Picture::Coming(rx)));
        self.zoomed = None;
        self.errors.clear();
    }

    /// The new cover large, to compare with the one now (as above).
    #[cfg(test)]
    pub fn compare(&mut self, now: bool) {
        while self.current.is_some() {
            std::thread::sleep(std::time::Duration::from_millis(20));
            self.poll(&egui::Context::default(), 0);
        }
        self.zoomed = Some(if now { Zoomed::Now } else { Zoomed::Chosen });
    }

    /// The search waited for, and with `choose` its first cover (the
    /// pictures of `app/frames.rs`).
    #[cfg(test)]
    pub fn wait(&mut self, ctx: &egui::Context, choose: bool) {
        while let Some(msg) = self.search.as_ref().and_then(Search::wait) {
            self.take(ctx, msg);
        }
        if choose {
            let first = self.order().0[0];
            self.choose(ctx, first);
            while matches!(self.chosen, Some((_, Picture::Coming(_)))) {
                std::thread::sleep(std::time::Duration::from_millis(20));
                self.poll(ctx, 0);
            }
        }
    }

    /// The queue waited for and its second album gone to, `query` looked
    /// for in place of its name: no name of the library is sent.
    #[cfg(test)]
    pub fn wait_queue(&mut self, ctx: &egui::Context, side: u32, query: Query) {
        let Some(queue) = &mut self.queue else { return };
        queue.wait(side);
        let first = queue.next(side);
        queue.go(first);
        queue.mark(Mark::Saved);
        let second = queue.next(side);
        let Some(album) = queue.go(second) else { return };
        let paths = album.paths.clone();
        self.turn_to(ctx, Target { paths, query, goes: Goes::Files });
        self.wait(ctx, true);
    }

    /// The files and the folder the cover goes to by the ticks.
    fn goes_to(&self, settings: &Settings) -> (&[PathBuf], Option<&PathBuf>) {
        let paths: &[PathBuf] = if settings.cover_search_tags { &self.writable } else { &[] };
        let folder = self.folder.as_ref().map(|(f, _)| f);
        (paths, folder.filter(|_| settings.cover_search_folder))
    }

    fn can_save(&self, settings: &Settings) -> bool {
        let (paths, folder) = self.goes_to(settings);
        !self.busy()
            && matches!(self.chosen, Some((_, Picture::Here(_))))
            && (self.target.goes != Goes::Files || !paths.is_empty() || folder.is_some())
    }

    fn save(
        &mut self,
        ctx: &egui::Context,
        settings: &Settings,
        how: WriteTags,
        releaser: impl FnOnce() -> Releaser,
    ) {
        let Some((_, Picture::Here(large))) = &self.chosen else {
            return;
        };
        let bytes = Arc::clone(&large.bytes);
        if self.target.goes != Goes::Files {
            self.taken = Some((self.target.goes, bytes));
            self.close();
            return;
        }
        let (paths, folder) = self.goes_to(settings);
        let job = Job {
            paths: paths.to_vec(),
            folder: folder.cloned(),
            bytes,
            side: settings.tag_cover_side.pixels(),
            how,
        };
        let (total, releaser) = (job.paths.len(), releaser());
        let done = Arc::new(AtomicUsize::new(0));
        let (tx, answer) = channel();
        let (count, ctx) = (Arc::clone(&done), ctx.clone());
        let spawned = std::thread::Builder::new().name("cover".into()).spawn(move || {
            let _ = tx.send(cover_search::save(&job, Some(&releaser), &count));
            ctx.request_repaint();
        });
        self.errors.clear();
        match spawned {
            Ok(thread) => {
                self.saving = Some(Saving {
                    done,
                    total,
                    answer,
                    thread: Some(thread),
                });
            }
            Err(e) => self.errors = vec![e.to_string()],
        }
    }

    /// The cover now and the one chosen, when there are both to compare.
    fn both(&self) -> Option<[&Large; 2]> {
        match (&self.now, &self.chosen) {
            (Some(now), Some((_, Picture::Here(new)))) => Some([now, new]),
            _ => None,
        }
    }

    /// One of the compared covers large over the window; with both there,
    /// one in the other's place, changed by the arrows.
    fn show_zoomed(&mut self, ctx: &egui::Context) {
        if let (Some(zoomed), Some(both)) = (self.zoomed, self.both()) {
            self.zoomed = compare_large(ctx, both, zoomed);
            return;
        }
        let large = match self.zoomed {
            None => return,
            Some(Zoomed::Now) => self.now.as_ref(),
            Some(Zoomed::Chosen) => match &self.chosen {
                Some((_, Picture::Here(large))) => Some(large),
                // A double click: shown once it is received.
                Some((_, Picture::Coming(_))) => return,
                _ => None,
            },
        };
        let Some(large) = large else {
            self.zoomed = None;
            return;
        };
        let whole = large.texture.size() == [large.size.0 as usize, large.size.1 as usize];
        let note = note(large);
        if super::cover_zoom(ctx, "cover_search_zoom", &large.texture, Some(&note), false, whole) {
            self.zoomed = None;
        }
    }
}

/// The size each of two pictures (in pixels) is compared at: their longest
/// sides alike, whatever their own (or the larger one would be known by its
/// size and not by its looks), at most twice the larger's, both within
/// `room`.
fn compared_sizes(room: egui::Vec2, ppp: f32, sizes: [(u32, u32); 2]) -> [egui::Vec2; 2] {
    let natural = sizes.map(|(w, h)| vec2(w.max(1) as f32, h.max(1) as f32) / ppp);
    let side = natural
        .iter()
        .map(|n| (room / *n).min_elem() * n.max_elem())
        .fold(natural[0].max_elem().max(natural[1].max_elem()) * 2.0, f32::min)
        .max(1.0);
    natural.map(|n| n * (side / n.max_elem()))
}

/// The cover now and the new one large in one place, `zoomed` the one
/// seen: the left and right arrows, or the switch under it, put the other
/// there, nothing else moving, so that the difference is seen. The one seen
/// next; none once a click, Esc, Enter or Space closed it.
fn compare_large(ctx: &egui::Context, both: [&Large; 2], zoomed: Zoomed) -> Option<Zoomed> {
    const SWITCH: egui::Vec2 = vec2(260.0, 30.0);
    const UNDER: f32 = 66.0;
    let room = (ctx.content_rect().size() * 0.94 - vec2(0.0, UNDER)).max(vec2(40.0, 40.0));
    let sizes = compared_sizes(room, ctx.pixels_per_point(), both.map(|l| l.size));
    let place = sizes[0].max(sizes[1]);
    let at = usize::from(zoomed == Zoomed::Chosen);
    let mut turn = false;
    let modal = egui::Modal::new(egui::Id::new("cover_search_compare"))
        .frame(egui::Frame::NONE)
        .backdrop_color(egui::Color32::from_black_alpha(225))
        .show(ctx, |ui| {
            let all = vec2(place.x.max(SWITCH.x), place.y + UNDER);
            let (all, _) = ui.allocate_exact_size(all, Sense::hover());
            let area = Rect::from_center_size(pos2(all.center().x, all.top() + place.y / 2.0), place);
            egui::Image::new((both[at].texture.id(), sizes[at]))
                .corner_radius(8.0)
                .paint_at(ui, Rect::from_center_size(area.center(), sizes[at]));
            let switch = Rect::from_center_size(pos2(area.center().x, area.bottom() + 25.0), SWITCH);
            turn = compare_switch(ui, switch, at);
            ui.painter().text(
                pos2(area.center().x, switch.bottom() + 5.0),
                Align2::CENTER_TOP,
                note(both[at]),
                FontId::proportional(font::TEXT),
                egui::Color32::from_white_alpha(220),
            );
            ui.interact(area, ui.id().with("compare_picture"), Sense::click()).clicked()
        });
    let none = egui::Modifiers::NONE;
    let close = ctx.input_mut(|i| {
        turn |= i.consume_key(none, Key::ArrowLeft) | i.consume_key(none, Key::ArrowRight);
        i.consume_key(none, Key::Escape) | i.consume_key(none, Key::Enter) | i.consume_key(none, Key::Space)
    });
    if close || modal.inner || modal.backdrop_response.clicked() {
        return None;
    }
    if turn {
        // Drawn in this frame already.
        ctx.request_repaint();
    }
    Some(if (at == 1) != turn { Zoomed::Chosen } else { Zoomed::Now })
}

/// The switch under the covers compared: both names, the one seen (`at`)
/// lit, between two arrows; whether the other was asked for.
fn compare_switch(ui: &Ui, rect: Rect, at: usize) -> bool {
    let painter = ui.painter();
    let ground = palette::panel_bg();
    painter.rect_filled(rect, rect.height() / 2.0, ground);
    let mut turn = false;
    let arrow = rect.height() + 4.0;
    let ends = [
        (Icon::Prev, rect.with_max_x(rect.left() + arrow)),
        (Icon::Next, rect.with_min_x(rect.right() - arrow)),
    ];
    for (i, (icon, r)) in ends.into_iter().enumerate() {
        let resp = ui
            .interact(r, ui.id().with(("compare_arrow", i)), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let colour = if resp.hovered() { palette::text_bright() } else { palette::text_weak() };
        icons::paint(painter, icon, r.center(), icons::SIZE, colour, ground);
        turn |= resp.clicked();
    }
    let middle = rect.shrink2(vec2(arrow, 3.0));
    let names = [tr!("Now", "Сейчас"), tr!("New", "Новая")];
    let halves = [middle.with_max_x(middle.center().x), middle.with_min_x(middle.center().x)];
    for (i, (name, r)) in names.into_iter().zip(halves).enumerate() {
        let seen = i == at;
        let resp = ui.interact(r, ui.id().with(("compare_name", i)), Sense::click());
        if seen {
            painter.rect_filled(r, r.height() / 2.0, palette::hover());
        }
        let colour = if seen || resp.hovered() { palette::text_bright() } else { palette::text_weak() };
        painter.text(r.center(), Align2::CENTER_CENTER, name, FontId::proportional(font::LIST), colour);
        if !seen {
            turn |= resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked();
        }
    }
    turn
}

/// A picture's line: `1500×1500 · JPEG · 512 KB`.
fn note(large: &Large) -> String {
    let format = match image::guess_format(&large.bytes) {
        Ok(image::ImageFormat::Png) => "PNG",
        _ => "JPEG",
    };
    let (w, h) = large.size;
    format!("{w}×{h} · {format} · {}", format::size(large.bytes.len() as u64))
}

/// What a place of the column on the right holds.
enum Compared<'a> {
    Here(&'a TextureHandle, String),
    /// On its way; its preview, when there is one.
    Coming(Option<&'a TextureHandle>),
    None(String),
}

/// A cover of `side` points under its heading, its note below; whether it
/// was clicked.
fn compared_cover(ui: &Ui, rect: Rect, side: f32, heading: &str, what: &Compared) -> bool {
    let painter = ui.painter();
    painter.text(
        rect.left_top(),
        Align2::LEFT_TOP,
        heading,
        FontId::proportional(font::LIST),
        palette::text_bright(),
    );
    let cover = Rect::from_min_size(rect.min + vec2(0.0, 22.0), vec2(side, side));
    let coming = tr!("Receiving…", "Загрузка…");
    let (texture, note) = match what {
        Compared::Here(t, note) => (Some(*t), note.as_str()),
        Compared::Coming(t) => (*t, coming),
        Compared::None(note) => (None, note.as_str()),
    };
    match texture {
        Some(t) => paint_cover(ui, cover, t),
        None => super::no_cover(painter, cover, 4.0),
    }
    if matches!(what, Compared::Coming(_)) {
        let at = Rect::from_center_size(cover.center(), vec2(24.0, 24.0));
        egui::Spinner::new().paint_at(ui, at);
    }
    painter.text(
        cover.left_bottom() + vec2(0.0, 4.0),
        Align2::LEFT_TOP,
        note,
        FontId::proportional(font::NOTE),
        palette::text_weak(),
    );
    if !matches!(what, Compared::Here(..)) {
        return false;
    }
    let resp = ui.interact(cover, ui.id().with(("compared", heading)), Sense::click());
    resp.on_hover_cursor(egui::CursorIcon::ZoomIn).clicked()
}

/// A picture fit into `rect`, in its middle, its corners rounded.
fn paint_cover(ui: &Ui, rect: Rect, texture: &TextureHandle) {
    let size = texture.size_vec2();
    let scale = rect.width() / size.x.max(size.y).max(1.0);
    let at = Rect::from_center_size(rect.center(), size * scale);
    egui::Image::new((texture.id(), at.size()))
        .corner_radius(4.0)
        .paint_at(ui, at);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(album: &str, same: bool, near: f32) -> Item {
        let mut found = Found::of(album);
        (found.same, found.near) = (same, near);
        Item {
            found,
            preview: Preview::Failed,
            size: Some((3000, 3000)),
        }
    }

    fn found() -> CoverSearch {
        let mut search = CoverSearch::default();
        let mut put = |site, items| {
            let came = Some(Ok(()));
            search.answers.insert(site, Answer { items, came });
        };
        put(Site::ITunes, vec![item("a", true, 3.0), item("b", true, 2.6), item("c", false, 1.0)]);
        put(Site::Deezer, vec![item("d", true, 3.0), item("e", false, 1.5)]);
        search
    }

    #[test]
    fn the_nearest_of_both_sites_come_first_by_turns() {
        let (all, same) = found().order();
        assert_eq!(
            all,
            [
                (Site::ITunes, 0),
                (Site::Deezer, 0),
                (Site::ITunes, 1),
                (Site::Deezer, 1),
                (Site::ITunes, 2),
            ]
        );
        assert_eq!(same, 3);
    }

    /// Laid out at any size of the program's window, with the search not
    /// begun, answered and not answered; nothing panics on a side gone
    /// below nothing.
    #[test]
    fn any_size_is_laid_out() {
        let mut settings = Settings::default();
        let states: [fn() -> CoverSearch; 5] = [found, CoverSearch::default, || CoverSearch {
            queue: Some(Queue::default()),
            ..Default::default()
        }, || CoverSearch {
            queue: Some(Queue::default()),
            target: Target {
                paths: vec![PathBuf::from("a.mp3")],
                ..Default::default()
            },
            ..found()
        }, || {
            let mut s = CoverSearch::default();
            let came = Some(Err("HTTP 403".to_owned()));
            s.answers.insert(Site::Deezer, Answer { items: Vec::new(), came });
            s
        }];
        for state in states {
            let mut search = state();
            for (w, h) in [(1.0, 1.0), (60.0, 900.0), (420.0, 300.0), (940.0, 690.0), (4000.0, 40.0)] {
                let ctx = egui::Context::default();
                let input = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(w, h))),
                    ..Default::default()
                };
                for _ in 0..2 {
                    let mut acts = Acts::default();
                    let mut out = ctx.run_ui(input.clone(), |ui| {
                        search.content(ui, vec2(w, h), &mut settings, &mut acts);
                    });
                    out.textures_delta.clear();
                    assert!(!acts.save && !acts.close && acts.choose.is_none());
                }
            }
        }
    }

    #[test]
    fn covers_are_compared_at_one_size() {
        let room = vec2(1200.0, 800.0);
        let near = |a: egui::Vec2, w: f32, h: f32| (a - vec2(w, h)).length() < 0.01;
        let [a, b] = compared_sizes(room, 1.0, [(460, 460), (1500, 1500)]);
        assert!(near(a, 800.0, 800.0) && near(b, 800.0, 800.0), "{a} {b}");
        // Not blown up past twice the larger.
        let [a, b] = compared_sizes(room, 1.0, [(100, 100), (200, 200)]);
        assert!(near(a, 400.0, 400.0) && near(b, 400.0, 400.0), "{a} {b}");
        // Another shape: the longest sides alike, both within the room.
        let [a, b] = compared_sizes(room, 1.5, [(1000, 500), (900, 900)]);
        assert!(near(a, 800.0, 400.0) && near(b, 800.0, 800.0), "{a} {b}");
        compared_sizes(room, 1.0, [(0, 0), (0, 0)]);
    }

    /// The arrows put one cover in the other's place and back; Esc closes
    /// the comparison alone. With one cover there is nothing to compare.
    #[test]
    fn the_arrows_change_the_covers_compared() {
        let ctx = egui::Context::default();
        let large = |side: usize| Large {
            bytes: Arc::new(Vec::new()),
            size: (side as u32, side as u32),
            texture: ctx.load_texture(
                "t",
                egui::ColorImage::filled([side, side], egui::Color32::RED),
                SMOOTH,
            ),
        };
        let mut search = found();
        search.now = Some(large(4));
        let settings = Settings::default();
        let press = |search: &mut CoverSearch, key| {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(900.0, 600.0))),
                events: vec![egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                ..Default::default()
            };
            let mut acts = Acts::default();
            let mut out = ctx.run_ui(input, |ui| {
                let ctx = ui.ctx().clone();
                search.show_zoomed(&ctx);
                search.keys(&ctx, &settings, &mut acts);
            });
            out.textures_delta.clear();
            if acts.zoom.is_some() {
                search.zoomed = acts.zoom;
            }
            acts.close
        };
        press(&mut search, Key::ArrowRight);
        assert!(search.zoomed.is_none(), "one cover");
        search.chosen = Some(((Site::ITunes, 0), Picture::Here(large(8))));
        press(&mut search, Key::ArrowRight);
        assert!(search.zoomed == Some(Zoomed::Chosen));
        press(&mut search, Key::ArrowRight);
        assert!(search.zoomed == Some(Zoomed::Now));
        press(&mut search, Key::ArrowLeft);
        assert!(search.zoomed == Some(Zoomed::Chosen));
        press(&mut search, Key::Escape);
        assert!(search.zoomed.is_none());
    }

    /// Saved only with a picture received and a place for it.
    #[test]
    fn saving_needs_a_picture_and_a_place() {
        let ctx = egui::Context::default();
        let mut settings = Settings::default();
        let mut search = found();
        search.writable = vec![PathBuf::from("a.mp3")];
        search.folder = Some((PathBuf::from("a"), false));
        assert!(!search.can_save(&settings));
        let image = egui::ColorImage::filled([2, 2], egui::Color32::RED);
        let large = Large {
            bytes: Arc::new(Vec::new()),
            size: (2, 2),
            texture: ctx.load_texture("t", image, SMOOTH),
        };
        search.chosen = Some(((Site::ITunes, 0), Picture::Here(large)));
        // The settings a first run has: the tags alone.
        assert!(search.can_save(&settings));
        assert_eq!(search.goes_to(&settings), (&[PathBuf::from("a.mp3")][..], None));
        settings.cover_search_tags = false;
        assert!(!search.can_save(&settings));
        settings.cover_search_folder = true;
        assert!(search.can_save(&settings));
        // The files lie apart: no folder to put it in.
        search.folder = None;
        assert!(!search.can_save(&settings));
        search.target.goes = Goes::Info;
        assert!(search.can_save(&settings));
    }
}
