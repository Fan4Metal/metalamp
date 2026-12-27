//! The sound tuning window, opened by the player bar's button under it:
//! on top the curve of what the equalizer and the enhancer do to the sound
//! now (`gain_curve.rs`; a button beside the title hides it), then the same equalizer as the settings window's Sound page (the switch,
//! the presets, one's own presets, the sliders) and under it the
//! enhancer (its switch, presets and controls), each a section whose sliders fold away (kept in the settings), on a card of its own,
//! the limiter's state beside the cross (a click switches it) and what
//! it takes off now, and beside the title the comparison with the
//! unprocessed sound.
//! Not modal: the player and its keys go on. The cross, Esc or the bar's
//! button close it; it can be dragged by its free space. When the
//! program's window cannot hold it under the button (the player and
//! playlist layout, a low window), it is a window of its own, as the
//! settings are (`super::OwnWindow`).

use crate::ui::font;
use crate::ui::icons::Icon;
use egui::{Align, Layout, Pos2, Rect, RichText, pos2, vec2};

use crate::audio::dsp::DspSettings;
use crate::{format, palette};
use crate::settings::{EnhancerPreset, EqPreset};

/// The width of the content in points (the settings page's card is about
/// as wide).
const WIDTH: f32 = 560.0;
/// The window's inner margin.
const MARGIN: i8 = 16;
/// Kept from the window's edges and from the button.
const GAP: f32 = 6.0;
/// The window's height until it has been laid out once: with both sections
/// folded and no curve, and what the curve, the equalizer's sliders and the
/// enhancer's controls add.
const HEIGHT: f32 = 153.0;
const CURVE_HEIGHT: f32 = 122.0;
const BANDS_HEIGHT: f32 = 210.0;
const CONTROLS_HEIGHT: f32 = 200.0;

#[derive(Default)]
pub struct EqWindow {
    pub open: bool,
    /// Opened this frame: placed under the button.
    fresh: bool,
    /// The button's bottom right corner.
    anchor: Pos2,
    /// The name an equalizer preset and an enhancer preset is being
    /// saved under, while one is.
    naming: Option<String>,
    enhancer_naming: Option<String>,
    /// In a window of its own (decided as it opens, and when the program's
    /// window gets too small), that window, and its height as last laid
    /// out (the content's).
    windowed: bool,
    window: super::OwnWindow,
    height: f32,
    /// The player's keys pressed in its own window, for the app to run
    /// (the program's window does not hear them).
    pub cmds: Vec<crate::keymap::Cmd>,
    /// The enhancer's section unfolded: the setting `eq_enhancer_open`,
    /// set by the app before `show` and taken back after it.
    pub enhancer_open: bool,
    /// The equalizer's sliders unfolded: the setting `eq_bands_open`, as
    /// `enhancer_open`.
    pub bands_open: bool,
    /// The curve shown: the setting `eq_curve`, as `enhancer_open`.
    pub curve: bool,
    /// What the limiter takes off, fed by the app before `show`.
    pub held: Held,
    /// What the equalizer and the enhancer do, fed as `held`.
    pub gains: super::gain_curve::GainCurve,
    /// The unprocessed sound is heard for comparison, set by the app
    /// before `show` and taken back after it; ends with the window.
    pub compare: bool,
}

/// The indicator's full bar, in dB.
const HELD_FULL: f32 = 6.0;
/// How long its number stands, in seconds, and how fast its bar falls
/// back, in dB a second.
const HELD_S: f64 = 1.0;
const HELD_FALL: f32 = 12.0;

/// What the limiter takes off, for its indicator: a bar up at once and
/// falling back, and a number that can be read, the most of a second.
#[derive(Default)]
pub struct Held {
    /// The bar, in dB, and when it was fed last.
    bar: f32,
    fed: f64,
    /// The number, since when it stands, and the most seen since.
    number: f32,
    since: f64,
    most: f32,
}

impl Held {
    /// The limiter's least `gain` since the last call, at `now` (seconds).
    pub fn feed(&mut self, gain: f32, now: f64) {
        let db = (-crate::audio::dsp::biquad::gain_to_db(gain.max(1e-4))).max(0.0);
        let fallen = (now - self.fed).max(0.0) as f32 * HELD_FALL;
        self.bar = (self.bar - fallen).max(db);
        self.fed = now;
        self.most = self.most.max(db);
        if self.most > self.number || now - self.since >= HELD_S {
            self.number = self.most;
            self.since = now;
            self.most = 0.0;
        }
    }
}

/// The indicator, from the right to the left: the bar and the number at
/// its left, which is not there while nothing is held.
fn held_bar(ui: &mut egui::Ui, held: &Held) {
    let (rect, response) = ui.allocate_exact_size(vec2(96.0, 18.0), egui::Sense::hover());
    let bar = Rect::from_min_max(
        pos2(rect.right() - 44.0, rect.center().y - 2.0),
        pos2(rect.right(), rect.center().y + 2.0),
    );
    let painter = ui.painter();
    painter.rect_filled(bar, 2.0, palette::line());
    let full = (held.bar / HELD_FULL).min(1.0);
    if full > 0.0 {
        let to = pos2(bar.left() + full * bar.width(), bar.bottom());
        painter.rect_filled(Rect::from_min_max(bar.min, to), 2.0, palette::accent());
    }
    if held.number >= 0.05 {
        let number = format::decimal(&format!("\u{2212}{:.1}", held.number));
        painter.text(
            pos2(bar.left() - 6.0, rect.center().y),
            egui::Align2::RIGHT_CENTER,
            tr!(format!("{number} dB"), format!("{number} дБ")),
            egui::FontId::proportional(font::MARK),
            palette::text_weak(),
        );
    }
    response.on_hover_text(tr!(
        "What the limiter takes off the peaks; the number is the most of the last second",
        "Сколько лимитер снимает с пиков; число — наибольшее за последнюю секунду"
    ));
}

/// The limiter's state, "Limiter: on" (the state in the accent) or "off",
/// small beside the cross: a raised band is heard with it or without it.
/// A click turns it on or off, as the Sound page's switch.
fn limiter_state(ui: &mut egui::Ui, dsp: &mut DspSettings) {
    let font = egui::FontId::proportional(font::TEXT);
    let mut job = egui::text::LayoutJob::default();
    let format = |color| egui::TextFormat::simple(font.clone(), color);
    job.append(
        tr!("Limiter: ", "Лимитер: "),
        0.0,
        format(palette::text_weak()),
    );
    let (state, color) = if dsp.limiter_enabled() {
        (tr!("on", "вкл."), palette::accent())
    } else {
        (tr!("off", "выкл."), palette::text_weak())
    };
    job.append(state, 0.0, format(color));
    let response = ui
        .add(egui::Label::new(job).sense(egui::Sense::click()))
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(format!(
            "{}\n\n{}",
            crate::ui::settings::limiter_hint(),
            tr!(
                "A click turns it on or off.",
                "Щелчок включает или выключает его."
            )
        ));
    if response.clicked() {
        let on = dsp.limiter_mut();
        *on = !*on;
    }
}

/// "Unprocessed", lit while the sound is heard without the equalizer and
/// the enhancer, as loud as with them; greyed with nothing to compare.
fn compare_button(
    ui: &mut egui::Ui,
    dsp: &DspSettings,
    compare: &mut bool,
) -> egui::Response {
    // The selection's colour alone is hardly seen on the window's ground.
    let text = RichText::new(tr!("Unprocessed", "Без обработки")).size(font::TEXT);
    let (button, line) = if *compare {
        (
            egui::Button::new(text.color(palette::accent())),
            palette::accent(),
        )
    } else {
        (egui::Button::new(text), palette::line())
    };
    // The outline through the style, not `Button::stroke`: egui takes the
    // style's outline off the padding, none at rest and a point under the
    // pointer, so with one given to the button it shrank as the pointer
    // came over it.
    let response = ui
        .scope(|ui| {
            let w = &mut ui.visuals_mut().widgets;
            for v in [
                &mut w.noninteractive,
                &mut w.inactive,
                &mut w.hovered,
                &mut w.active,
            ] {
                v.bg_stroke = egui::Stroke::new(1.0, line);
            }
            ui.add_enabled(dsp.eq || dsp.enhancer, button)
        })
        .inner
        .on_hover_text(tr!(
            "The sound without the equalizer and the enhancer, as loud as with them: what they change is heard, not how loud it is. Another click, a change of the settings or closing the window brings them back.",
            "Звук без эквалайзера и улучшения на той же громкости, что с ними: слышно, что они меняют, а не насколько громче. Повторный щелчок, изменение настроек или закрытие окна возвращает обработку."
        ))
        .on_disabled_hover_text(tr!(
            "Nothing to compare: the equalizer and the enhancer are off",
            "Сравнивать не с чем: эквалайзер и улучшение выключены"
        ));
    if response.clicked() {
        *compare = !*compare;
    }
    response
}

/// The window of its own's title, by which it is found.
fn window_title() -> &'static str {
    tr!("Sound tuning", "Настройка звука")
}

impl EqWindow {
    /// Closed, unless `METALAMP_EQ` is set: then open at start, under where
    /// the full bar's button is, for looking at it without a hand on the
    /// window (GUI checks).
    pub fn from_env() -> EqWindow {
        let mut window = EqWindow::default();
        if std::env::var_os("METALAMP_EQ").is_some() {
            window.toggle(Rect::from_min_max(pos2(470.0, 120.0), pos2(500.0, 148.0)));
        }
        window
    }

    /// The bar's button clicked: opens the window under `button`, or
    /// closes it.
    pub fn toggle(&mut self, button: Rect) {
        self.open = !self.open;
        self.fresh = self.open;
        self.anchor = button.right_bottom();
        self.naming = None;
        self.enhancer_naming = None;
    }

    /// Draws the window while it is open, editing `dsp` and the presets in
    /// place; `keys`: no modal over it takes Esc.
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        dsp: &mut DspSettings,
        (presets, own): (&mut Vec<EqPreset>, &mut Vec<EnhancerPreset>),
        keys: bool,
        keymap: &crate::keymap::Keymap,
        owner: Option<isize>,
    ) {
        if !self.open {
            self.compare = false;
            return;
        }
        let fresh = std::mem::take(&mut self.fresh);
        let outer = WIDTH + 2.0 * f32::from(MARGIN);
        let screen = ctx.content_rect();
        // Out of the program's window when it cannot hold it under the
        // button: as it opens, and when it gets smaller (another layout
        // chosen); once out, it stays out until closed.
        if self.height <= 0.0 {
            self.height = HEIGHT
                + if self.curve { CURVE_HEIGHT } else { 0.0 }
                + if self.bands_open { BANDS_HEIGHT } else { 0.0 }
                + if self.enhancer_open { CONTROLS_HEIGHT } else { 0.0 };
        }
        let small = screen.width() < outer + 2.0 * GAP
            || screen.bottom() < self.anchor.y + self.height + 2.0 * GAP;
        if fresh || (small && !self.windowed) {
            self.windowed = small;
            self.window.reset();
        }
        if self.windowed {
            if self.window(
                ctx,
                dsp,
                (presets, own),
                keys.then_some(keymap),
                owner,
                fresh,
            ) {
                self.open = false;
            }
            return;
        }
        let mut window = egui::Window::new(window_title())
            .id(egui::Id::new("eq_window"))
            .title_bar(false)
            .resizable(false)
            .collapsible(false)
            .frame(
                egui::Frame::window(&ctx.style_of(ctx.theme()))
                    .fill(palette::card_bg())
                    .stroke(egui::Stroke::new(1.0, palette::line()))
                    .inner_margin(egui::Margin::same(MARGIN))
                    .corner_radius(10.0),
            );
        if fresh {
            // Right-aligned with the button, under it, within the window.
            let x = (self.anchor.x - outer)
                .min(screen.right() - outer - GAP)
                .max(screen.left() + GAP);
            window = window.current_pos(pos2(x, self.anchor.y + GAP));
        }
        let mut close = false;
        let shown = window.show(ctx, |ui| {
            close |= self.content(ui, dsp, presets, own);
        });
        if let Some(shown) = shown {
            self.height = shown.response.rect.height();
        }
        // Esc: a list open over it or the name being typed take it first.
        if !fresh
            && keys
            && self.naming.is_none()
            && self.enhancer_naming.is_none()
            && !egui::Popup::is_any_open(ctx)
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            close = true;
        }
        if close {
            self.open = false;
        }
    }

    /// The title with the cross, and the equalizer; whether the cross was
    /// clicked.
    fn content(
        &mut self,
        ui: &mut egui::Ui,
        dsp: &mut DspSettings,
        presets: &mut Vec<EqPreset>,
        own: &mut Vec<EnhancerPreset>,
    ) -> bool {
        let mut close = false;
        crate::ui::settings::round_widgets(ui);
        ui.set_width(WIDTH);
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(window_title())
                    .size(17.0)
                    .strong()
                    .color(palette::text_bright()),
            );
            ui.add_space(8.0);
            compare_button(ui, dsp, &mut self.compare);
            let tip = if self.curve {
                tr!("Hide the graph", "Скрыть график")
            } else {
                tr!(
                    "Show the graph of what the equalizer and the enhancer do to the sound",
                    "Показать график: что эквалайзер и улучшение делают со звуком"
                )
            };
            if super::icon_button(ui, Icon::Curve, self.curve, tip).clicked() {
                self.curve = !self.curve;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                close |= super::close_cross(ui);
                ui.add_space(10.0);
                limiter_state(ui, dsp);
                if dsp.limiter_enabled() {
                    held_bar(ui, &self.held);
                }
            });
        });
        ui.add_space(8.0);
        if self.curve {
            let heard = (dsp.eq || dsp.enhancer) && !self.compare;
            super::gain_curve::show(ui, &self.gains, heard);
            ui.add_space(10.0);
        }
        crate::ui::settings::equalizer(
            ui,
            dsp,
            presets,
            &mut self.naming,
            Some(&mut self.bands_open),
        );
        ui.add_space(6.0);
        crate::ui::settings::divider(ui);
        ui.add_space(10.0);
        crate::ui::settings::enhancer(
            ui,
            dsp,
            own,
            &mut self.enhancer_naming,
            Some(&mut self.enhancer_open),
        );
        close
    }

    /// The equalizer in a window of its own (the settings' way): frameless,
    /// owned by the program's window, centred over it, as tall as its
    /// content; moved by its free space; the cross, Esc (not while a list
    /// or the name takes it) or closing it close it. Whether to close.
    fn window(
        &mut self,
        ctx: &egui::Context,
        dsp: &mut DspSettings,
        (presets, own): (&mut Vec<EqPreset>, &mut Vec<EnhancerPreset>),
        keymap: Option<&crate::keymap::Keymap>,
        owner: Option<isize>,
        fresh: bool,
    ) -> bool {
        let margin = f32::from(MARGIN);
        let width = WIDTH + 2.0 * margin;
        let size = vec2(width, self.height);
        let centre = ctx
            .input(|i| i.viewport().outer_rect)
            .unwrap_or(ctx.content_rect())
            .center();
        let builder = super::OwnWindow::builder(egui::ViewportBuilder::default())
            .with_title(window_title())
            .with_decorations(false)
            .with_resizable(false)
            .with_inner_size(size)
            .with_position(centre - size / 2.0)
            .with_minimize_button(false)
            .with_maximize_button(false)
            .with_taskbar(false)
            .with_icon(crate::window_icon());
        let id = egui::ViewportId::from_hash_of("eq_window");
        let dark = palette::current().dark;
        let mut close = false;
        ctx.show_viewport_immediate(id, builder, |ui, _class| {
            let ctx = ui.ctx().clone();
            self.window.follow(&ctx, window_title(), owner, dark);
            close |= ctx.input(|i| i.viewport().close_requested());
            if !fresh
                && self.naming.is_none()
                && self.enhancer_naming.is_none()
                && !egui::Popup::is_any_open(&ctx)
                && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
            {
                close = true;
            }
            // The player's keys (not those a field being typed in keeps):
            // not modal, the player goes on from here too.
            if let Some(keymap) = keymap {
                let typing = ctx.memory(|m| m.focused().is_some());
                let cmds = crate::keymap::take(&ctx, keymap, |c| !(typing && c.edits_text()));
                self.cmds.extend(cmds);
            }
            egui::CentralPanel::default()
                .frame(
                    egui::Frame::NONE
                        .fill(palette::card_bg())
                        .inner_margin(egui::Margin::same(MARGIN)),
                )
                .show(ui, |ui| {
                    // Its free space moves it; the widgets come later and
                    // take their clicks first.
                    crate::ui::frameless::drag_area(
                        ui,
                        ctx.content_rect(),
                        ui.id().with("eq_drag"),
                        egui::Sense::hover(),
                    );
                    let content = ui.scope(|ui| self.content(ui, dsp, presets, own));
                    close |= content.inner;
                    // As tall as the content (the name row comes and goes).
                    let height = content.response.rect.height() + 2.0 * margin;
                    if (height - self.height).abs() > 0.5 {
                        self.height = height;
                        ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(vec2(
                            width, height,
                        )));
                    }
                });
        });
        close
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The button and its text stay where they are, whatever the pointer
    /// does and whether it is lit or greyed.
    #[test]
    fn the_compare_button_keeps_still() {
        fn text_at(shape: &egui::Shape) -> Option<Pos2> {
            match shape {
                egui::Shape::Vec(shapes) => shapes.iter().find_map(text_at),
                egui::Shape::Text(text) => Some(text.pos),
                _ => None,
            }
        }
        let look = |pointer: Option<(Pos2, bool)>, on: bool, mut compare: bool| {
            let ctx = egui::Context::default();
            let dsp = DspSettings {
                eq: on,
                enhancer: false,
                ..Default::default()
            };
            let (mut rect, mut text, mut hovered) = (Rect::NOTHING, None, false);
            for frame in 0..3 {
                let mut input = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400.0, 200.0))),
                    ..Default::default()
                };
                if let Some((pos, down)) = pointer {
                    input.events.push(egui::Event::PointerMoved(pos));
                    if down && frame == 1 {
                        input.events.push(egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed: true,
                            modifiers: egui::Modifiers::NONE,
                        });
                    }
                }
                let mut out = ctx.run_ui(input, |ui| {
                    crate::ui::settings::round_widgets(ui);
                    let response = compare_button(ui, &dsp, &mut compare);
                    (rect, hovered) = (response.rect, response.hovered());
                });
                out.textures_delta.clear();
                text = out.shapes.iter().find_map(|s| text_at(&s.shape));
            }
            (rect, text.expect("the button's text"), hovered)
        };
        let (rect, text, hovered) = look(None, true, false);
        assert!(!hovered);
        let over = rect.center();
        for (pointer, on, compare) in [
            (Some((over, false)), true, false),
            (Some((over, true)), true, false),
            (None, true, true),
            (Some((over, false)), true, true),
            (None, false, false),
        ] {
            let now = look(pointer, on, compare);
            assert_eq!(now.2, pointer.is_some(), "under the pointer");
            assert_eq!((now.0, now.1), (rect, text), "{pointer:?} {on} {compare}");
        }
    }
}
