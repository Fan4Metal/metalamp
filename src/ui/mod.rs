//! User interface pieces: the app icon as a texture, the toolbar button
//! with a painted icon (`icons`), the About and update buttons, the close
//! cross of a dialog; the start screen (`start`), the title row of the
//! frameless window (`title`). The themes and the colours are `palette`'s.

pub mod about;
pub mod cover_queue;
pub mod cover_search;
pub mod eq_window;
pub mod frameless;
pub mod gain_curve;
pub mod genre_order;
pub mod genres;
pub mod icons;
pub mod info;
pub mod library;
pub mod licenses;
pub mod lyrics;
pub mod mini;
pub mod player_bar;
pub mod playlist;
pub mod playlists;
pub mod prepare;
pub mod raster;
pub mod scheme_window;
pub mod settings;
pub mod start;
pub mod statistics;
pub mod status;
pub mod table;
#[cfg(test)]
mod theme_frames;
pub mod title;
pub mod track_spectrum;
pub mod view_editor;
pub mod visual;
pub mod years;

use egui::{Response, TextureHandle, TextureOptions, Ui};
use icons::Icon;

/// The app icon as a texture for `points` wide, from the smallest embedded
/// size (64, 128, 256 px) that covers it at the display's pixel density;
/// kept in `cache` and replaced when that density changes.
pub fn app_icon(
    ctx: &egui::Context,
    points: f32,
    cache: &mut Option<TextureHandle>,
) -> TextureHandle {
    let px = (points * ctx.pixels_per_point()).round() as u32;
    let size = [64u32, 128, 256]
        .into_iter()
        .find(|&s| s >= px)
        .unwrap_or(256);
    let n = size as usize;
    if cache.as_ref().is_none_or(|t| t.size() != [n, n]) {
        let image = egui::ColorImage::from_rgba_unmultiplied([n, n], crate::embedded_icon(size));
        let options = TextureOptions::LINEAR.with_mipmap_mode(Some(egui::TextureFilter::Linear));
        *cache = Some(ctx.load_texture(format!("app_icon_{size}"), image, options));
    }
    cache.clone().expect("set above")
}

/// A window of the program's own (an immediate viewport: the settings,
/// the file info) shown without a white flash: Windows shows a new window
/// white until its first frame is presented. It is made hidden
/// (`with_visible(false)`), found by its title, cloaked (`win::cloak`),
/// owned by the program's window (`win::adopt`), shown, and uncloaked
/// once it has painted a few frames.
#[derive(Default)]
pub struct OwnWindow {
    /// Found (none: not yet; `Some(None)`: given up looking, shown as it
    /// is), and the frames painted since it was shown.
    hwnd: Option<Option<isize>>,
    painted: u32,
    looked: u32,
}

impl OwnWindow {
    /// Frames painted before the window is uncloaked.
    const PAINTED: u32 = 3;

    /// Opened anew: found and shown again.
    pub fn reset(&mut self) {
        *self = OwnWindow::default();
    }

    /// The window, once found.
    pub fn hwnd(&self) -> Option<isize> {
        self.hwnd.flatten()
    }

    /// The builder of a window made hidden; opaque, though the main window
    /// is transparent (for the mini player's record), which eframe's
    /// viewports otherwise inherit.
    pub fn builder(builder: egui::ViewportBuilder) -> egui::ViewportBuilder {
        builder.with_visible(false).with_transparent(false)
    }

    /// Each frame inside the viewport's closure (`ctx` is the viewport's):
    /// finds, adopts and shows the window, then uncloaks it.
    pub fn follow(&mut self, ctx: &egui::Context, title: &str, owner: Option<isize>, dark: bool) {
        let more = || {
            ctx.request_repaint();
            ctx.request_repaint_of(egui::ViewportId::ROOT);
        };
        // A viewport left out of a frame (the main window growing paints
        // only its ground) is destroyed by egui and made again hidden:
        // the new window is found and shown anew.
        if let Some(Some(hwnd)) = self.hwnd
            && !crate::win::is_window(hwnd)
        {
            self.reset();
        }
        match self.hwnd {
            None => {
                self.looked += 1;
                let found = owner.and_then(|main| Some((main, crate::win::thread_window(title)?)));
                if let Some((main, hwnd)) = found {
                    crate::win::cloak(hwnd, true);
                    crate::win::adopt(hwnd, main);
                    crate::win::caption::set_dark(hwnd, dark);
                    self.hwnd = Some(Some(hwnd));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                } else if self.looked > 10 {
                    // Not found (no owner): shown as it is.
                    self.hwnd = Some(None);
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                }
                more();
            }
            Some(hwnd) if self.painted < Self::PAINTED => {
                self.painted += 1;
                if self.painted == Self::PAINTED
                    && let Some(hwnd) = hwnd
                {
                    crate::win::cloak(hwnd, false);
                }
                more();
            }
            Some(_) => {}
        }
    }
}

/// A toolbar button with `icon` (`icons::SIZE` points) in the button's
/// text colour; `selected`: a toggle that is on, its icon in the accent as
/// the player bar's (the ground alone, the selected rows', may be fainter
/// than a button's).
pub fn icon_button(ui: &mut Ui, icon: Icon, selected: bool, tip: &str) -> Response {
    let id = ui.id().with(("icon", icon));
    let resp = egui::Button::new(egui::Atom::custom(id, egui::Vec2::splat(icons::SIZE)))
        .selected(selected)
        .atom_ui(ui);
    let response = resp.response.clone().on_hover_text(tip);
    if let Some(rect) = resp.rect(id) {
        let visuals = ui.style().interact_selectable(&response, selected);
        icons::paint(
            ui.painter(),
            icon,
            rect.center(),
            icons::SIZE,
            if selected {
                crate::palette::accent()
            } else {
                visuals.text_color()
            },
            visuals.weak_bg_fill,
        );
    }
    response
}

/// The sizes of the texts, in points; the larger ones, of headlines, are
/// where they are drawn. There were eleven from 10 to 15 by half a point,
/// alike to the eye and none of them the rule.
pub mod font {
    /// The least: marks on a scale, a badge.
    pub const MARK: f32 = 11.0;
    /// What is said under or beside something: hints, the status line (at 12
    /// the settings' hints were visibly harder to read).
    pub const NOTE: f32 = 12.5;
    /// Tables, buttons (egui's own body is as large).
    pub const TEXT: f32 = 13.0;
    /// A row that is read by itself: a setting's name, a line of lyrics.
    pub const LIST: f32 = 14.0;
    /// A small window's title, a tab.
    pub const HEAD: f32 = 15.0;
}

/// A menu's line with the key of `cmd` at its right end, weak, as Windows'
/// menus have it (a tooltip has it in brackets, `keymap::with_key`).
pub fn menu_item(text: &str, cmd: crate::keymap::Cmd) -> egui::Button<'static> {
    menu_item_key(text, &crate::keymap::shortcut(cmd))
}

/// `menu_item` with a key that is not the user's to choose.
pub fn menu_item_key(text: &str, key: &str) -> egui::Button<'static> {
    let button = egui::Button::new(text.to_owned());
    if key.is_empty() {
        button
    } else {
        button.shortcut_text(format!("{KEY_GAP}{key}"))
    }
}

/// `menu_item` with a tick before it.
pub fn menu_tick<'a>(on: &'a mut bool, text: &str, cmd: crate::keymap::Cmd) -> egui::Checkbox<'a> {
    use egui::AtomExt as _;
    let key = crate::keymap::shortcut(cmd);
    if key.is_empty() {
        return egui::Checkbox::new(on, text.to_owned());
    }
    let key = egui::RichText::new(format!("{KEY_GAP}{key}")).weak();
    egui::Checkbox::new(on, (text.to_owned(), egui::Atom::grow(), key.atom_shrink(false)))
}

/// Between a menu's longest line and its key.
const KEY_GAP: &str = "    ";

/// The button a window is for (Save, Apply, OK), at least `width` points
/// wide: on the accent while it can be pressed, so that it stands out from
/// Cancel beside it.
pub fn main_button(ui: &mut Ui, enabled: bool, text: &str, width: f32) -> Response {
    ui.scope(|ui| {
        if enabled {
            let ink = crate::palette::on_accent();
            let widgets = &mut ui.visuals_mut().widgets;
            for (w, ground) in [
                (&mut widgets.inactive, crate::palette::accent()),
                (&mut widgets.hovered, crate::palette::accent_hover()),
                (&mut widgets.active, crate::palette::accent()),
            ] {
                w.weak_bg_fill = ground;
                w.fg_stroke.color = ink;
            }
        }
        ui.add_enabled(
            enabled,
            egui::Button::new(text).min_size(egui::vec2(width, 0.0)),
        )
    })
    .inner
}

/// A newer release: its version with a download arrow in the link colour,
/// and the share received while its installer downloads. A click opens its
/// menu: install it (the installed copy only; `Updates::can_install`), stop
/// the download, open the release page. Shown only while `Updates::newer`
/// is `Some`.
pub fn update_button(ui: &mut Ui, updates: &mut crate::update::Updates) {
    let Some(tag) = updates.newer().map(str::to_owned) else { return };
    let version = crate::update::version_of(&tag).to_owned();
    let progress = updates.progress();
    let text = match progress {
        Some(p) => format!("{version} · {:.0}%", p * 100.0),
        None => version.clone(),
    };
    let id = ui.id().with("update_icon");
    let resp = egui::Button::new((egui::Atom::custom(id, egui::Vec2::splat(icons::SIZE)), text)).atom_ui(ui);
    let tip = if progress.is_some() {
        tr!(format!("Downloading version {version}"), format!("Загружается версия {version}"))
    } else if updates.can_install() {
        tr!(format!("Version {version} is available: install it or open its release page"), format!("Доступна версия {version}: установить или открыть страницу выпуска"))
    } else {
        tr!(format!("Version {version} is available: open its release page"), format!("Доступна версия {version}: открыть страницу выпуска"))
    };
    let response = resp.response.clone().on_hover_text(tip);
    if let Some(rect) = resp.rect(id) {
        let (link, fill) = (ui.visuals().hyperlink_color, ui.style().interact(&response).weak_bg_fill);
        icons::paint(ui.painter(), Icon::Download, rect.center(), icons::SIZE, link, fill);
    }
    egui::Popup::menu(&response).show(|ui| {
        update_actions(ui, updates, &version);
        if ui.button(tr!("Open the release page", "Открыть страницу выпуска")).clicked() {
            let url = crate::update::release_url(&tag);
            if !crate::win::shell_open(&url) {
                log::warn!("could not open {url}");
            }
        }
    });
}

/// Installing the newer release `version`, for the update button's menu
/// and About: install, the download's progress and its cancel, a failed
/// download and its retry. Nothing unless `Updates::can_install`.
pub fn update_actions(ui: &mut Ui, updates: &mut crate::update::Updates, version: &str) {
    if !updates.can_install() {
        return;
    }
    let ctx = ui.ctx().clone();
    if let Some(p) = updates.progress() {
        ui.add(egui::ProgressBar::new(p).desired_width(220.0).show_percentage());
        if ui.button(tr!("Cancel the download", "Отменить загрузку")).clicked() {
            updates.cancel_download();
        }
        return;
    }
    let label = if updates.ready() {
        tr!(format!("Install version {version} now"), format!("Установить версию {version} сейчас"))
    } else if updates.download_error().is_some() {
        tr!(format!("Try installing version {version} again"), format!("Повторить установку версии {version}"))
    } else {
        tr!(format!("Install version {version}"), format!("Установить версию {version}"))
    };
    let install = ui.button(label).on_hover_text(tr!(
        "Downloads the installer, closes MetalAMP, installs the update and starts MetalAMP again",
        "Скачивает установщик, закрывает MetalAMP, устанавливает обновление и снова запускает MetalAMP"
    ));
    if install.clicked() {
        updates.start_download(&ctx);
    }
    if let Some(e) = updates.download_error() {
        ui.colored_label(ui.visuals().error_fg_color, tr!("The download failed", "Не удалось загрузить")).on_hover_text(e);
    }
}

/// The size of a modal of `wanted` points, cut to the window less
/// `margin` on each side.
pub fn modal_size(ctx: &egui::Context, wanted: egui::Vec2, margin: f32) -> egui::Vec2 {
    let room = ctx.content_rect().size() - egui::vec2(2.0 * margin, 2.0 * margin);
    wanted.min(room).max(egui::vec2(200.0, 160.0))
}

/// The place of a cover the track has none of: the cover's ground with a
/// faint pair of beamed notes, `radius` its corners.
pub fn no_cover(painter: &egui::Painter, rect: egui::Rect, radius: f32) {
    let ground = crate::palette::card_bg();
    painter.rect_filled(rect, radius, ground);
    // Opaque, mixed with the ground: the notes' parts overlap.
    let mark = ground.lerp_to_gamma(crate::palette::text_weak(), 0.3);
    let size = rect.width().min(rect.height()) * 0.5;
    icons::paint(painter, Icon::Notes, rect.center(), size, mark, ground);
}

/// A cover large over the window (the modal `id`): the picture fit to the
/// window, a small one at most twice its size when `own_size` (else it
/// is a preview and fills the room), `note` under it, a spinner while
/// `reading`. True when a click, Esc, Enter or Space closes it. The file
/// info's (a click on its cover) and the external input's (a click on
/// the player bar's).
pub fn cover_zoom(
    ctx: &egui::Context,
    id: &str,
    texture: &egui::TextureHandle,
    note: Option<&str>,
    reading: bool,
    own_size: bool,
) -> bool {
    use egui::{Key, vec2};
    let room = ctx.content_rect().size() * 0.9 - vec2(0.0, 24.0);
    let natural = texture.size_vec2() / ctx.pixels_per_point();
    let most = if own_size { natural * 2.0 } else { room };
    let scale = (room.x / natural.x)
        .min(room.y / natural.y)
        .min(most.x / natural.x)
        .max(0.01);
    let size = natural * scale;
    let modal = egui::Modal::new(egui::Id::new(id))
        .frame(egui::Frame::NONE)
        .backdrop_color(egui::Color32::from_black_alpha(225))
        .show(ctx, |ui| {
            // The caption's centred layout otherwise keeps the area's
            // previous width, leaving a resized image off-centre.
            ui.set_width(size.x);
            let image = ui.add(
                egui::Image::new((texture.id(), size))
                    .corner_radius(8.0)
                    .sense(egui::Sense::click()),
            );
            if reading {
                egui::Spinner::new().size(28.0).paint_at(
                    ui,
                    egui::Rect::from_center_size(image.rect.center(), vec2(28.0, 28.0)),
                );
            }
            ui.vertical_centered(|ui| {
                ui.add_space(8.0);
                if let Some(note) = note {
                    egui::Frame::NONE
                        .fill(egui::Color32::from_black_alpha(180))
                        .corner_radius(6.0)
                        .inner_margin(egui::Margin::symmetric(10, 4))
                        .show(ui, |ui| {
                            ui.label(
                                egui::RichText::new(note)
                                    .color(egui::Color32::from_white_alpha(220)),
                            );
                        });
                }
            });
            image.clicked()
        });
    let keys = ctx.input_mut(|i| {
        i.consume_key(egui::Modifiers::NONE, Key::Escape)
            | i.consume_key(egui::Modifiers::NONE, Key::Enter)
            | i.consume_key(egui::Modifiers::NONE, Key::Space)
    });
    modal.inner || modal.backdrop_response.clicked() || keys
}

/// Tracks dragged from the library (egui's drag and drop payload), for
/// the playlist to take where they are let go.
pub struct DraggedTracks(pub Vec<std::path::PathBuf>);

/// Tracks of the library being dragged: grabbing, and their count by the
/// pointer.
pub fn paint_dragged_tracks(ctx: &egui::Context) {
    let Some(dragged) = egui::DragAndDrop::payload::<DraggedTracks>(ctx) else {
        return;
    };
    let Some(pos) = ctx.pointer_latest_pos() else {
        return;
    };
    ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
    let text = crate::i18n::count(
        dragged.0.len() as u64,
        ["track", "tracks"],
        ["трек", "трека", "треков"],
    );
    egui::Area::new(egui::Id::new("dragged_tracks"))
        .order(egui::Order::Tooltip)
        .fixed_pos(pos + egui::vec2(14.0, 10.0))
        .interactable(false)
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.label(text);
            });
        });
}

/// A cross that closes a dialog; true when clicked.
pub fn close_cross(ui: &mut Ui) -> bool {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(24.0, 24.0), egui::Sense::click());
    let visuals = ui.style().interact(&response);
    if response.hovered() {
        ui.painter().rect_filled(rect, 3.0, visuals.bg_fill);
    }
    icons::paint(
        ui.painter(),
        Icon::Close,
        rect.center(),
        icons::SIZE,
        visuals.fg_stroke.color,
        visuals.bg_fill,
    );
    response.on_hover_text(tr!("Close", "Закрыть")).clicked()
}

/// `text` on one line at most `width` wide: a longer one cut with "…"
/// (`Galley::elided`), as Windows' lists cut it; the caller shows the
/// whole text as a tooltip then.
pub fn elided(
    painter: &egui::Painter,
    text: String,
    font: egui::FontId,
    color: egui::Color32,
    width: f32,
) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text, font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(0.0));
    painter.layout_job(job)
}

/// A double click, also when it is the start of a triple one (egui reports
/// the third click as a triple click instead of a second double click).
pub fn double_clicked(response: &Response) -> bool {
    response.double_clicked() || response.triple_clicked()
}

/// How many whole wheel notches turned this frame, up or down (metalmpv's).
/// A touchpad or a free-spinning wheel sends many small deltas: they add
/// up, and the rest waits for the next frames (forgotten after a second of
/// rest or when the direction changes), so one swipe is not dozens of
/// notches.
pub fn wheel_notches(ui: &Ui) -> i32 {
    /// Points of a pixel-precise delta per notch.
    const POINTS_PER_NOTCH: f32 = 50.0;
    let (delta, time) = ui.input(|i| {
        let delta: f32 = i
            .events
            .iter()
            .filter_map(|e| match e {
                egui::Event::MouseWheel { unit, delta, .. } => Some(match unit {
                    egui::MouseWheelUnit::Point => delta.y / POINTS_PER_NOTCH,
                    egui::MouseWheelUnit::Line | egui::MouseWheelUnit::Page => delta.y,
                }),
                _ => None,
            })
            .sum();
        (delta, i.time)
    });
    if delta == 0.0 || !delta.is_finite() {
        return 0;
    }
    let id = egui::Id::new("wheel_notches");
    ui.ctx()
        .data_mut(|d| notches(d.get_temp_mut_or_default::<(f32, f64)>(id), delta, time))
}

/// `delta` notches (a fraction from a touchpad) at `time` added to `kept`
/// (the rest and when it came); the whole notches taken out.
fn notches(kept: &mut (f32, f64), delta: f32, time: f64) -> i32 {
    let (rest, last) = kept;
    if time - *last > 1.0 || (*rest != 0.0 && rest.signum() != delta.signum()) {
        *rest = 0.0;
    }
    *last = time;
    *rest += delta;
    let whole = rest.trunc();
    *rest -= whole;
    whole as i32
}

/// The key that let a text field go (Enter, Esc) taken: egui leaves it in
/// the frame's input, where the window's own use of it would act too (a
/// modal closing, the pane last clicked playing its selection). True when
/// `field` was let go by Enter.
pub fn take_leaving_key(ui: &Ui, field: &egui::Response) -> bool {
    if !field.lost_focus() {
        return false;
    }
    ui.input_mut(|i| {
        i.consume_key(egui::Modifiers::NONE, egui::Key::Escape);
        i.consume_key(egui::Modifiers::NONE, egui::Key::Enter)
    })
}

#[cfg(test)]
mod tests {
    use super::notches;

    /// A text's size is one of `font`'s, not a number of its own (the
    /// scenes of `visual`, drawn to their own scale, and the tests' sheets
    /// apart).
    #[test]
    fn the_texts_sizes_are_the_named_ones() {
        fn files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            for entry in std::fs::read_dir(dir).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() && !path.ends_with("visual") {
                    files(&path, out);
                } else if path.extension().is_some_and(|e| e == "rs") {
                    out.push(path);
                }
            }
        }
        let mut found = Vec::new();
        files(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/ui"), &mut found);
        assert!(found.len() > 15);
        for path in found.iter().filter(|p| !p.ends_with("theme_frames.rs")) {
            let text = std::fs::read_to_string(path).unwrap();
            for (n, line) in text.lines().enumerate() {
                let own = [".size(1", "proportional(1", "monospace(1"]
                    .iter()
                    .filter(|_| !line.contains("Spinner"))
                    .filter_map(|start| line.split_once(start))
                    .filter_map(|(_, rest)| rest.split_once(')'))
                    .filter_map(|(size, _)| format!("1{size}").parse::<f32>().ok())
                    .any(|size| size < 16.0);
                assert!(!own, "{}:{}: {line}", path.display(), n + 1);
            }
        }
    }

    #[test]
    fn small_wheel_deltas_add_up() {
        let mut kept = (0.0, 0.0);
        // A touchpad's swipe: a tenth of a notch at a time.
        let turned: i32 = (0..25)
            .map(|i| notches(&mut kept, 0.1, 1.0 + i as f64 * 0.01))
            .sum();
        assert_eq!(turned, 2);
        // A whole notch of a wheel is one.
        assert_eq!(notches(&mut (0.0, 0.0), 1.0, 0.0), 1);
        assert_eq!(notches(&mut (0.0, 0.0), -3.0, 0.0), -3);
    }

    #[test]
    fn the_rest_is_forgotten_after_a_pause_or_a_turn_back() {
        let mut kept = (0.0, 0.0);
        assert_eq!(notches(&mut kept, 0.8, 1.0), 0);
        assert_eq!(notches(&mut kept, 0.8, 2.5), 0);
        assert_eq!(notches(&mut kept, -0.5, 2.6), 0);
        assert_eq!(notches(&mut kept, -0.6, 2.7), -1);
    }
}
