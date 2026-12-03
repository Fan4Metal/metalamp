//! The About dialog: icon, name, version, a short description, the author,
//! the homepage, the license, where the settings are kept. The language
//! and the update check are in the settings window (as metalmpv's).

use egui::{Key, TextureHandle};

use super::licenses::LicensesView;

const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");
const LICENSE: &str = env!("CARGO_PKG_LICENSE");
/// Cargo joins several authors with `:`.
const AUTHORS: &str = env!("CARGO_PKG_AUTHORS");
/// Displayed icon size in points.
const ICON: f32 = 64.0;
/// The dialog's width in points: the description fits on one line in
/// both languages.
const WIDTH: f32 = 380.0;
/// The space between the groups and the lines that part them.
const GAP: f32 = 8.0;
/// Between the links of a row.
const DOT: &str = "·";

#[derive(Default)]
pub struct AboutDialog {
    pub open: bool,
    /// Opened this frame: the key that opened it must not close it.
    pub fresh: bool,
    icon: Option<TextureHandle>,
    /// The Licenses window is shown in place of the dialog; closed, it
    /// gives way to the dialog again.
    licenses: Option<LicensesView>,
}

impl AboutDialog {
    pub fn toggle(&mut self) {
        self.open = !self.open;
        self.fresh = self.open;
    }

    /// Draws the dialog while it is open; closes it on the cross, Esc,
    /// Enter or a click outside.
    pub fn show(&mut self, ctx: &egui::Context) {
        if !self.open {
            return;
        }
        if let Some(view) = &mut self.licenses {
            if view.show(ctx) {
                self.licenses = None;
                self.fresh = true;
            }
            return;
        }
        let fresh = std::mem::take(&mut self.fresh);
        let mut show_licenses = None;
        let icon = super::app_icon(ctx, ICON, &mut self.icon);
        let modal = egui::Modal::new(egui::Id::new("about")).show(ctx, |ui| {
            ui.set_width(WIDTH);
            // The cross in the top right corner, over the centred content
            // (a child Ui takes no room in the layout).
            let corner = egui::Rect::from_min_size(
                egui::pos2(ui.max_rect().right() - 24.0, ui.cursor().top()),
                egui::vec2(24.0, 24.0),
            );
            let closed =
                super::close_cross(&mut ui.new_child(egui::UiBuilder::new().max_rect(corner)));
            // Three groups, a line between them: who the program is, who
            // made it with its links, where its settings are. One colour a
            // role: the text plain, the notes weak, the links as links.
            ui.vertical_centered(|ui| {
                ui.add_space(4.0);
                ui.image((icon.id(), egui::vec2(ICON, ICON)));
                ui.add_space(6.0);
                ui.heading(crate::APP_NAME);
                ui.weak(tr!(
                    format!("Version {}", crate::VERSION),
                    format!("Версия {}", crate::VERSION)
                ));
                ui.add_space(GAP);
                // One sentence, the same as Cargo.toml's description and
                // the README tagline; the Russian one is written by hand.
                ui.label(tr!(
                    "A fast audio player with a media library for Windows.",
                    "Быстрый аудиоплеер с медиабиблиотекой для Windows."
                ));
                ui.add_space(GAP);
                ui.separator();
                ui.add_space(GAP);
                if !AUTHORS.is_empty() {
                    let authors = AUTHORS.replace(':', ", ");
                    ui.label(tr!(
                        format!("Author: {authors}"),
                        format!("Автор: {authors}")
                    ));
                    ui.add_space(2.0);
                }
                match links(ui) {
                    Some(Link::Homepage) => {
                        if !crate::win::shell_open(REPOSITORY) {
                            log::warn!("could not open {REPOSITORY}");
                        }
                    }
                    Some(Link::License) => show_licenses = Some(LicensesView::default()),
                    Some(Link::ThirdParty) => show_licenses = Some(LicensesView::third_party()),
                    None => {}
                }
                ui.add_space(GAP);
                ui.separator();
                ui.add_space(GAP);
                settings_place(ui);
                ui.add_space(4.0);
            });
            closed
        });
        let closed = modal.inner
            || (!fresh
                && (ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Enter))
                    || modal.should_close()));
        if show_licenses.is_some() {
            self.licenses = show_licenses;
        } else if closed {
            self.open = false;
        }
    }
}

/// A link of the dialog's row of links.
enum Link {
    Homepage,
    License,
    ThirdParty,
}

/// The homepage, the program's license and the others' on one line,
/// centred, a dot between them; the one clicked.
fn links(ui: &mut egui::Ui) -> Option<Link> {
    let mut items = Vec::new();
    if !REPOSITORY.is_empty() {
        items.push((Link::Homepage, tr!("Homepage", "Сайт проекта").to_owned()));
    }
    if !LICENSE.is_empty() {
        items.push((
            Link::License,
            tr!(format!("{LICENSE} License"), format!("Лицензия {LICENSE}")),
        ));
    }
    items.push((
        Link::ThirdParty,
        tr!("Third-party licenses…", "Сторонние лицензии…").to_owned(),
    ));
    // A row is laid out from the left: it is given its own width, which
    // the centred column then centres.
    let font = egui::TextStyle::Body.resolve(ui.style());
    let width = |text: &str| {
        ui.painter()
            .layout_no_wrap(text.to_owned(), font.clone(), egui::Color32::WHITE)
            .size()
            .x
    };
    let space = ui.spacing().item_spacing.x;
    let texts: f32 = items.iter().map(|(_, text)| width(text)).sum();
    let dots = (items.len() - 1) as f32 * (width(DOT) + 2.0 * space);
    let size = egui::vec2(texts + dots, ui.spacing().interact_size.y);
    let layout = egui::Layout::left_to_right(egui::Align::Center);
    let mut clicked = None;
    ui.allocate_ui_with_layout(size, layout, |ui| {
        for (i, (link, text)) in items.into_iter().enumerate() {
            if i > 0 {
                ui.weak(DOT);
            }
            let response = ui.link(text);
            let response = match link {
                Link::Homepage => response.on_hover_text(REPOSITORY),
                _ => response,
            };
            if response.clicked() {
                clicked = Some(link);
            }
        }
    });
    clicked
}

/// Where the settings are kept and the key that opens them, weak, the
/// file's path in the tooltip.
fn settings_place(ui: &mut egui::Ui) {
    let stored = crate::settings::location();
    // The key the settings' Keys page gives them, if any.
    let key = crate::keymap::shortcut(crate::keymap::Cmd::Settings);
    let (en, ru) = if key.is_empty() {
        ("Settings".to_owned(), "Настройки".to_owned())
    } else {
        (format!("Settings ({key})"), format!("Настройки ({key})"))
    };
    let place = ui.weak(if stored.portable {
        tr!(
            format!("{en} are kept next to the program (portable)"),
            format!("{ru} хранятся рядом с программой (портативно)")
        )
    } else {
        tr!(
            format!("{en} are kept in the user profile"),
            format!("{ru} хранятся в профиле пользователя")
        )
    });
    match &stored.file {
        Some(path) => place.on_hover_text(path.display().to_string()),
        None => place.on_hover_text(tr!("Settings are not saved", "Настройки не сохраняются")),
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::palette;
    use egui::{Rect, pos2, vec2};

    /// The dialog drawn by hand into a PNG to look at, the English one
    /// over the Russian: `METALAMP_FRAMES=<file.png> cargo test
    /// about_frames -- --ignored` (`METALAMP_THEME=light`).
    #[test]
    #[ignore]
    fn about_frames() {
        let out = std::env::var("METALAMP_FRAMES").expect("METALAMP_FRAMES=<file.png>");
        let mut look = palette::Look::default();
        if std::env::var("METALAMP_THEME").is_ok_and(|t| t == "light") {
            look.theme = palette::Theme::Light;
        }
        palette::set(look);
        let size = vec2(520.0, 480.0);
        let rect = Rect::from_min_size(pos2(0.0, 0.0), size);
        let mut renderer = crate::ui::raster::Renderer::new(1.5);
        palette::apply(&renderer.ctx);
        let mut frames = Vec::new();
        for lang in [crate::i18n::Lang::En, crate::i18n::Lang::Ru] {
            crate::i18n::set_lang(lang);
            let mut dialog = AboutDialog::default();
            dialog.toggle();
            // A few: the first lays the fonts out, the modal fades in.
            let mut last = None;
            for _ in 0..20 {
                last = Some(renderer.frame_ui(rect, palette::bar_bg(), |ui| {
                    dialog.show(ui.ctx());
                }));
            }
            frames.extend(last);
        }
        crate::ui::raster::save(&out, &frames, renderer.pixels(size));
    }
}
