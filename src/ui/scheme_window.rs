//! The own scheme's panel, opened by its swatch in the visualization's
//! menu: the scheme's colours, how the visualization shown lays them out
//! and the tools (`settings::scheme_editor`, shared with the settings'
//! Visualization page). It hangs under the display as a menu does, so the
//! visualization itself shows each change: it has no title and cannot be
//! moved, it follows the display, and a click outside it or Esc close it.
//! A click on the display closes it too, and does not go on to the next
//! visualization then (`hangs`); the display's right button and the rest
//! of the player bar leave it open, so the visualizations, the tracks and
//! the pause go on beside it. When the program's window cannot hold it
//! under the display (the player alone, a low window), it is a window of
//! its own under the program's, with a title and a cross
//! (`super::OwnWindow`).

use crate::ui::font;
use egui::{Align, Layout, Pos2, Rect, RichText, Vec2, pos2, vec2};

use crate::palette::{self, Look, VisualScheme};
use crate::settings::Visual;
use crate::ui::settings::SCHEME_WIDTH;

/// The panel's inner margin.
const MARGIN: i8 = 14;
/// Kept from the window's edges and from the display.
const GAP: f32 = 6.0;
/// The panel's height until it has been laid out once.
const HEIGHT: f32 = 150.0;

#[derive(Default)]
pub struct SchemeWindow {
    pub open: bool,
    /// Opened this frame: the click that opened it does not close it.
    fresh: bool,
    /// The display it hangs under (none until it opens).
    anchor: Option<Rect>,
    /// A picker or a menu was open as the last frame ended: the click that
    /// closes it does not close the panel.
    popup: bool,
    /// In a window of its own (decided as it opens, and when the program's
    /// window gets too small), that window, and its height as last laid
    /// out.
    windowed: bool,
    window: super::OwnWindow,
    height: f32,
    /// The player's keys pressed in its own window, for the app to run.
    pub cmds: Vec<crate::keymap::Cmd>,
}

/// Where the player bar leaves the display's rect for the panel, in egui's
/// temporary data.
pub fn display_id() -> egui::Id {
    egui::Id::new("visual_display_rect")
}

fn hangs_id() -> egui::Id {
    egui::Id::new("scheme_window_hangs")
}

/// Whether the panel hangs under the display (as the last frame left it):
/// a click on the display closes it (or the picker over it) and does
/// nothing else.
pub fn hangs(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp(hangs_id())).unwrap_or(false)
}

/// The title, by which the window of its own is found too.
fn window_title() -> &'static str {
    tr!("Your own scheme", "Своя схема")
}

impl SchemeWindow {
    /// Closed, unless `METALAMP_SCHEME_PANEL` is set: then open at start,
    /// under where the full bar's display is, for looking at it without a
    /// hand on the window (GUI checks).
    pub fn from_env() -> SchemeWindow {
        let mut window = SchemeWindow::default();
        if std::env::var_os("METALAMP_SCHEME_PANEL").is_some() {
            window.open_under(Rect::from_min_max(pos2(560.0, 40.0), pos2(1270.0, 150.0)));
        }
        window
    }

    /// Opens under `display` (again there when open already).
    pub fn open_under(&mut self, display: Rect) {
        self.open = true;
        self.fresh = true;
        self.anchor = Some(display);
    }

    /// Draws the panel while it is open, editing `scheme` in place, laid
    /// out as `visual` shows it; `keys`: no modal over it takes Esc.
    #[allow(clippy::too_many_arguments)]
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        scheme: &mut VisualScheme,
        look: Look,
        visual: Visual,
        keys: bool,
        keymap: &crate::keymap::Keymap,
        owner: Option<isize>,
    ) {
        self.draw(ctx, scheme, (look, visual), keys, keymap, owner);
        let hangs = self.open && !self.windowed;
        ctx.data_mut(|d| d.insert_temp(hangs_id(), hangs));
    }

    fn draw(
        &mut self,
        ctx: &egui::Context,
        scheme: &mut VisualScheme,
        (look, visual): (Look, Visual),
        keys: bool,
        keymap: &crate::keymap::Keymap,
        owner: Option<isize>,
    ) {
        if !self.open {
            return;
        }
        let fresh = std::mem::take(&mut self.fresh);
        let outer = SCHEME_WIDTH + 2.0 * f32::from(MARGIN);
        let screen = ctx.content_rect();
        if let Some(display) = ctx.data(|d| d.get_temp(display_id())) {
            self.anchor = Some(display);
        }
        let anchor = self.anchor.unwrap_or(screen);
        if self.height <= 0.0 {
            self.height = HEIGHT;
        }
        let small = screen.width() < outer + 2.0 * GAP
            || screen.bottom() < anchor.bottom() + self.height + 2.0 * GAP;
        if fresh || (small && !self.windowed) {
            self.windowed = small;
            self.window.reset();
        }
        if self.windowed {
            if self.window(
                ctx,
                scheme,
                (look, visual),
                keys.then_some(keymap),
                owner,
                fresh,
            ) {
                self.open = false;
            }
            return;
        }
        let popup = std::mem::take(&mut self.popup) || egui::Popup::is_any_open(ctx);
        // Left-aligned with the display, under it, within the window.
        let x = anchor
            .left()
            .min(screen.right() - outer - GAP)
            .max(screen.left() + GAP);
        let shown = egui::Window::new(window_title())
            .id(egui::Id::new("scheme_window"))
            .title_bar(false)
            .resizable(false)
            .collapsible(false)
            .movable(false)
            .current_pos(pos2(x, anchor.bottom() + GAP))
            .frame(
                egui::Frame::popup(&ctx.style_of(ctx.theme()))
                    .inner_margin(egui::Margin::same(MARGIN)),
            )
            .show(ctx, |ui| editor(ui, scheme, look, visual));
        let mut close = false;
        if let Some(shown) = shown {
            let panel = shown.response.rect;
            self.height = panel.height();
            let (clicked, primary) = ctx.input(|i| {
                let clicked = i.pointer.any_click();
                (
                    i.pointer.interact_pos().filter(|_| clicked),
                    i.pointer.primary_clicked(),
                )
            });
            close = !fresh
                && !popup
                && clicked.is_some_and(|at| closes(at, primary, panel, anchor));
        }
        self.popup = egui::Popup::is_any_open(ctx);
        // Esc: a picker or a menu open over it takes it first.
        if !fresh
            && keys
            && !popup
            && ctx.memory(|m| m.focused().is_none())
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            close = true;
        }
        if close {
            self.open = false;
        }
    }

    /// The panel in a window of its own (the sound tuning window's way):
    /// frameless, owned by the program's window, under it (`beside`), as
    /// tall as its content; moved by its free space; the cross, Esc or closing
    /// it close it. Whether to close.
    fn window(
        &mut self,
        ctx: &egui::Context,
        scheme: &mut VisualScheme,
        (look, visual): (Look, Visual),
        keymap: Option<&crate::keymap::Keymap>,
        owner: Option<isize>,
        fresh: bool,
    ) -> bool {
        let margin = f32::from(MARGIN);
        let width = SCHEME_WIDTH + 2.0 * margin;
        let size = vec2(width, self.height);
        let main = ctx
            .input(|i| i.viewport().outer_rect)
            .unwrap_or(ctx.content_rect());
        let work = owner
            .and_then(crate::win::window_rect)
            .and_then(crate::win::work_area_at)
            .map_or(Rect::EVERYTHING, |[left, top, right, bottom]| {
                Rect::from_min_max(
                    pos2(left as f32, top as f32),
                    pos2(right as f32, bottom as f32),
                ) / ctx.pixels_per_point()
            });
        let left = self.anchor.map_or(0.0, |display| display.left());
        let builder = super::OwnWindow::builder(egui::ViewportBuilder::default())
            .with_title(window_title())
            .with_decorations(false)
            .with_resizable(false)
            .with_inner_size(size)
            .with_position(beside(main, left, size, work))
            .with_minimize_button(false)
            .with_maximize_button(false)
            .with_taskbar(false)
            .with_icon(crate::window_icon());
        let id = egui::ViewportId::from_hash_of("scheme_window");
        let dark = palette::current().dark;
        let mut close = false;
        ctx.show_viewport_immediate(id, builder, |ui, _class| {
            let ctx = ui.ctx().clone();
            self.window.follow(&ctx, window_title(), owner, dark);
            close |= ctx.input(|i| i.viewport().close_requested());
            if !fresh
                && !egui::Popup::is_any_open(&ctx)
                && ctx.memory(|m| m.focused().is_none())
                && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
            {
                close = true;
            }
            // The player's keys (not those a field being typed in keeps).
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
                    crate::ui::frameless::drag_area(
                        ui,
                        ctx.content_rect(),
                        ui.id().with("scheme_drag"),
                        egui::Sense::hover(),
                    );
                    let shown = ui.scope(|ui| content(ui, scheme, look, visual));
                    close |= shown.inner;
                    let height = shown.response.rect.height() + 2.0 * margin;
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

/// Whether a click at `at` closes the panel: one on the `display` (the
/// left button's: the right one opens its menu) or outside the panel, not
/// in the rest of the player bar (level with the display or over it).
fn closes(at: Pos2, primary: bool, panel: Rect, display: Rect) -> bool {
    if display.contains(at) {
        return primary;
    }
    !panel.contains(at) && at.y > display.bottom()
}

/// Where a window of `size` goes beside the program's (`main`; all in
/// points of the screen): under it, `left` from its left edge, else over it
/// where the screen (`work`) ends, never off the screen.
fn beside(main: Rect, left: f32, size: Vec2, work: Rect) -> Pos2 {
    let x = (main.left() + left)
        .min(work.right() - size.x)
        .max(work.left());
    let under = main.bottom() + GAP;
    let over = main.top() - GAP - size.y;
    let y = if under + size.y <= work.bottom() {
        under
    } else if over >= work.top() {
        over
    } else {
        (work.bottom() - size.y).max(work.top())
    };
    pos2(x, y)
}

/// The editor alone, as it hangs under the display.
fn editor(ui: &mut egui::Ui, scheme: &mut VisualScheme, look: Look, visual: Visual) {
    crate::ui::settings::round_widgets(ui);
    ui.set_width(SCHEME_WIDTH);
    crate::ui::settings::scheme_editor(ui, scheme, look, visual);
}

/// The window of its own: the title with the cross, and the editor;
/// whether the cross was clicked.
fn content(ui: &mut egui::Ui, scheme: &mut VisualScheme, look: Look, visual: Visual) -> bool {
    let mut close = false;
    ui.set_width(SCHEME_WIDTH);
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(window_title())
                .size(font::HEAD)
                .strong()
                .color(palette::text_bright()),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            close |= super::close_cross(ui);
        });
    });
    ui.add_space(6.0);
    editor(ui, scheme, look, visual);
    close
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_click_outside_closes_it_but_not_in_the_bar() {
        let display = Rect::from_min_max(pos2(560.0, 40.0), pos2(1270.0, 150.0));
        let panel = Rect::from_min_size(pos2(560.0, 156.0), vec2(324.0, 150.0));
        assert!(closes(pos2(100.0, 400.0), true, panel, display));
        assert!(closes(pos2(1000.0, 200.0), true, panel, display));
        assert!(!closes(panel.center(), true, panel, display));
        // The display, but not for its menu; not the player's buttons.
        assert!(closes(display.center(), true, panel, display));
        assert!(!closes(display.center(), false, panel, display));
        assert!(!closes(pos2(100.0, 100.0), true, panel, display));
    }

    /// The whole of it, a frame at a time: it hangs under the display and
    /// goes with it, a click that opens or closes a picker leaves it open,
    /// one outside closes it.
    #[test]
    fn it_hangs_under_the_display_as_a_menu() {
        let ctx = egui::Context::default();
        let mut window = SchemeWindow::default();
        let mut scheme = VisualScheme::default();
        let keymap = crate::keymap::Keymap::default();
        let mut display = Rect::from_min_max(pos2(560.0, 40.0), pos2(1270.0, 150.0));
        let mut frame = |window: &mut SchemeWindow, display: Rect, events: Vec<egui::Event>| {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0))),
                events,
                ..Default::default()
            };
            let mut popup = false;
            let mut out = ctx.run_ui(input, |ui| {
                let ctx = ui.ctx().clone();
                ctx.data_mut(|d| d.insert_temp(display_id(), display));
                let look = Look::default();
                window.show(&ctx, &mut scheme, look, Visual::Spectrum, true, &keymap, None);
                popup = egui::Popup::is_any_open(&ctx);
            });
            out.textures_delta.clear();
            let rect = ctx.memory(|m| m.area_rect(egui::Id::new("scheme_window")));
            (popup, rect)
        };
        let button = |at: Pos2, pressed: bool| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        window.open_under(display);
        for _ in 0..3 {
            frame(&mut window, display, Vec::new());
        }
        display = display.translate(vec2(-60.0, 20.0));
        frame(&mut window, display, Vec::new());
        let (_, rect) = frame(&mut window, display, Vec::new());
        let rect = rect.expect("shown");
        assert!((rect.left() - 500.0).abs() < 1.0, "{rect:?}");
        assert!((rect.top() - 176.0).abs() < 1.0, "{rect:?}");

        let mut click = |window: &mut SchemeWindow, at: Pos2| {
            frame(window, display, vec![egui::Event::PointerMoved(at)]);
            frame(window, display, vec![button(at, true)]);
            frame(window, display, vec![button(at, false)]);
            frame(window, display, Vec::new()).0
        };
        let low = rect.min + egui::Vec2::splat(f32::from(MARGIN) + 13.0);
        let outside = pos2(100.0, 700.0);
        assert!(click(&mut window, low), "the picker opens");
        assert!(window.open);
        assert!(!click(&mut window, outside), "the picker closes alone");
        assert!(window.open);
        click(&mut window, pos2(100.0, display.center().y));
        assert!(window.open, "the player's buttons leave it");
        click(&mut window, outside);
        assert!(!window.open);
        assert!(!hangs(&ctx));

        // On the display: it closes, and the display, drawn before it, sees
        // it hanging in the frame of the click.
        window.open_under(display);
        frame(&mut window, display, Vec::new());
        frame(&mut window, display, Vec::new());
        let at = display.center();
        frame(&mut window, display, vec![egui::Event::PointerMoved(at)]);
        frame(&mut window, display, vec![button(at, true)]);
        assert!(window.open && hangs(&ctx));
        frame(&mut window, display, vec![button(at, false)]);
        assert!(!window.open && !hangs(&ctx));
    }

    #[test]
    fn its_own_window_is_beside_the_program_s() {
        let work = Rect::from_min_max(pos2(0.0, 0.0), pos2(1920.0, 1040.0));
        let size = vec2(324.0, 180.0);
        let at = |x: f32, y: f32| {
            let main = Rect::from_min_size(pos2(x, y), vec2(500.0, 150.0));
            Rect::from_min_size(beside(main, 10.0, size, work), size)
        };
        assert_eq!(at(100.0, 100.0).min, pos2(110.0, 256.0));
        // At the screen's bottom: over it; at its right edge: within it.
        assert_eq!(at(100.0, 880.0).bottom(), 874.0);
        assert_eq!(at(1800.0, 100.0).right(), 1920.0);
        // No room under it nor over it: still on the screen.
        let tall = Rect::from_min_max(pos2(0.0, 50.0), pos2(500.0, 1000.0));
        let there = Rect::from_min_size(beside(tall, 10.0, size, work), size);
        assert!(work.contains_rect(there));
    }

    /// The panel's content drawn by hand into a PNG to look at, for the
    /// visualizations of each layout, the last as in its own window: `METALAMP_FRAMES=<file.png> cargo
    /// test scheme_panel_frames -- --ignored` (`METALAMP_THEME=light`).
    #[test]
    #[ignore]
    fn scheme_panel_frames() {
        let out = std::env::var("METALAMP_FRAMES").expect("METALAMP_FRAMES=<file.png>");
        let mut look = Look {
            visual: palette::VisualColours::Scheme,
            ..Look::default()
        };
        if std::env::var("METALAMP_THEME").is_ok_and(|t| t == "light") {
            look.theme = palette::Theme::Light;
        }
        palette::set(look);
        let margin = f32::from(MARGIN);
        let size = vec2(SCHEME_WIDTH + 2.0 * margin, 190.0);
        let rect = Rect::from_min_size(pos2(0.0, 0.0), size);
        let mut renderer = crate::ui::raster::Renderer::new(2.0);
        let mut frames = Vec::new();
        let dark = VisualScheme {
            low: 0x101020,
            ..VisualScheme::default()
        };
        let cases = [
            (VisualScheme::default(), Visual::Spectrum),
            (VisualScheme::default(), Visual::Synthwave),
            (VisualScheme::default(), Visual::Chroma),
            (VisualScheme::default(), Visual::Off),
            (dark, Visual::Waveform),
        ];
        let last = cases.len() - 1;
        for (i, (scheme, visual)) in cases.into_iter().enumerate() {
            let mut scheme = scheme;
            // Twice: the first frame lays the fonts out and sets the style.
            for _ in 0..2 {
                let ground = if i == last {
                    palette::card_bg()
                } else {
                    palette::current().panel_bg
                };
                let picture = renderer.frame_ui(rect, ground, |ui| {
                    palette::apply(ui.ctx());
                    let inner = rect.shrink(margin);
                    let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(inner));
                    if i == last {
                        content(&mut ui, &mut scheme, look, visual);
                    } else {
                        editor(&mut ui, &mut scheme, look, visual);
                    }
                });
                frames.push(picture);
            }
            frames.remove(frames.len() - 2);
        }
        crate::ui::raster::save(&out, &frames, renderer.pixels(size));
    }
}