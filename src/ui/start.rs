//! The start screen, shown while nothing is open: the app icon, the name,
//! the version, a button for the first step and one line on the other ways
//! to begin, after qview, MetalMD and Metal Player. It says which program this is and which version without opening
//! About, and what to do first without opening the shortcuts.

use egui::{Align, Layout, RichText, TextureHandle, Ui, UiBuilder, vec2};

/// The icon's side in points: 112 in qview and MetalMD (the embedded
/// 128-pixel layer at 100 %, 256 above).
const ICON: f32 = 112.0;

/// Fill the rest of `ui` with the start screen: under the version the button
/// of the first step, `first`, and `hint`, one weak line with the other ways
/// to begin. Whether the button was clicked.
pub fn show(
    ui: &mut Ui,
    icon_cache: &mut Option<TextureHandle>,
    first: (&str, &str),
    hint: &str,
) -> bool {
    let icon = super::app_icon(ui.ctx(), ICON, icon_cache);
    let rect = ui.available_rect_before_wrap();
    let layout = Layout::top_down(Align::Center);
    let mut clicked = false;
    ui.scope_builder(UiBuilder::new().max_rect(rect).layout(layout), |ui| {
        // The icon just above the middle, the text just below it, so the
        // screen stays put whatever the hint's length.
        ui.add_space((rect.height() * 0.5 - ICON).max(0.0));
        ui.image((icon.id(), vec2(ICON, ICON)));
        ui.add_space(14.0);
        ui.label(RichText::new(crate::APP_NAME).size(30.0).strong());
        ui.weak(tr!(
            format!("Version {}", crate::VERSION),
            format!("Версия {}", crate::VERSION)
        ));
        ui.add_space(18.0);
        let (label, tip) = first;
        super::settings::round_widgets(ui);
        ui.spacing_mut().button_padding = vec2(16.0, 7.0);
        clicked = super::main_button(ui, true, label, 180.0)
            .on_hover_text(tip)
            .clicked();
        ui.add_space(8.0);
        ui.weak(hint);
    });
    clicked
}
