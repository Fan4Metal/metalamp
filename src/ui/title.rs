//! The title row of the frameless window (metalmpv's `ui/title.rs`): the
//! icon (a click: the window's menu) and the title on the left, a newer
//! release's button, then minimise, maximise and close on the right. Its
//! free area drags the window; a double click maximises it or brings it
//! back; the right button there or either on the icon opens the window's menu
//! (`menu`: the library, the playlist, the external input, the mini player, over
//! the others, the tray, the settings, About, Exit), as the early Winamp's main menu.
//! The family's "i" button is left out: the row is bare.

use crate::ui::font;
use egui::{Align2, FontId, Rect, Sense, TextureHandle, Ui, pos2, vec2};

use super::icons::{self, Icon};
use crate::keymap::{Cmd, with_key};
use crate::palette;

/// The width of the window's own buttons, as Windows draws them.
const BUTTON: f32 = 46.0;
/// The row's height.
pub const HEIGHT: f32 = 30.0;

/// What a click in the title row asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TitleCmd {
    Minimize,
    ToggleMaximize,
    Close,
    /// The mini player: the cover and the least of the controls, over
    /// the other windows (Ctrl+M).
    Mini,
    /// A line of the window's menu: what its key does.
    Run(Cmd),
    /// The settings `tray` and `tray_only` switched.
    Tray,
    TrayOnly,
}

/// What the window's menu ticks.
#[derive(Clone, Copy, Debug, Default)]
pub struct Ticks {
    /// The layout with the library.
    pub library: bool,
    /// The playlist shown (in the player and playlist layout: not folded
    /// away).
    pub playlist: bool,
    pub on_top: bool,
    /// Minimized to the tray; only in the tray.
    pub tray: bool,
    pub tray_only: bool,
    /// The external input plays.
    pub line_in: bool,
}

/// The row's ground, from `title_top` down to `title_bg`.
pub fn ground(painter: &egui::Painter, rect: Rect) {
    let mut mesh = egui::Mesh::default();
    for (y, colour) in [
        (rect.top(), palette::title_top()),
        (rect.bottom(), palette::title_bg()),
    ] {
        mesh.colored_vertex(pos2(rect.left(), y), colour);
        mesh.colored_vertex(pos2(rect.right(), y), colour);
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(1, 3, 2);
    painter.add(mesh);
}

/// The ground at the row's middle, where its icons are.
fn middle() -> egui::Color32 {
    palette::title_top().lerp_to_gamma(palette::title_bg(), 0.5)
}

/// A newer release in `updates` is shown as a button left of the
/// window's own, with its menu; without `can_maximize` (the player alone)
/// maximise is greyed and a double click does nothing.
pub fn row(
    ui: &mut Ui,
    title: &str,
    maximized: bool,
    can_maximize: bool,
    icon: &TextureHandle,
    updates: &mut crate::update::Updates,
    ticks: Ticks,
) -> Option<TitleCmd> {
    let rect = ui.max_rect();
    ground(ui.painter(), rect);
    // First, under the buttons: what they leave drags the window.
    let drag = crate::ui::frameless::drag_area(ui, rect, ui.id().with("title_drag"), Sense::CLICK);
    let mut cmd = None;
    if can_maximize && super::double_clicked(&drag) {
        cmd = Some(TitleCmd::ToggleMaximize);
    }
    // The menu's ids are their own: the icon's is also its tooltip's (see
    // the conventions in CLAUDE.md).
    egui::Popup::context_menu(&drag)
        .id(drag.id.with("title_menu"))
        .show(|ui| menu(ui, ticks, &mut cmd));
    let icon_rect =
        Rect::from_center_size(pos2(rect.left() + 18.0, rect.center().y), vec2(18.0, 18.0));
    let icon_resp = ui.interact(
        icon_rect.expand(5.0),
        ui.id().with("app_icon"),
        Sense::click(),
    );
    if icon_resp.hovered() {
        ui.painter()
            .rect_filled(icon_rect.expand(5.0), 4.0, palette::hover());
    }
    ui.painter().image(
        icon.id(),
        icon_rect,
        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
        egui::Color32::WHITE,
    );
    // Either button on the icon, as Winamp's: the settings are here for the
    // mouse in the layout without the library too.
    let asked = icon_resp.clicked() || icon_resp.secondary_clicked();
    egui::Popup::menu(&icon_resp)
        .id(icon_resp.id.with("title_menu"))
        .open_memory(asked.then_some(egui::SetOpenCommand::Toggle))
        .show(|ui| menu(ui, ticks, &mut cmd));
    icon_resp.on_hover_text(tr!("The window's menu", "Меню окна"));

    let buttons = [
        (TitleCmd::Close, Icon::Close, tr!("Close", "Закрыть")),
        (
            TitleCmd::ToggleMaximize,
            if maximized {
                Icon::Restore
            } else {
                Icon::Maximize
            },
            if maximized {
                tr!("Restore down", "Свернуть в окно")
            } else {
                tr!("Maximize", "Развернуть")
            },
        ),
        (
            TitleCmd::Minimize,
            Icon::Minimize,
            tr!("Minimize", "Свернуть"),
        ),
    ];
    let mut right = rect.right();
    for (kind, icon, tip) in buttons {
        let r = Rect::from_min_max(pos2(right - BUTTON, rect.top()), pos2(right, rect.bottom()));
        right = r.left();
        let enabled = can_maximize || kind != TitleCmd::ToggleMaximize;
        let sense = if enabled { Sense::CLICK } else { Sense::hover() };
        let response = ui.interact(r, ui.id().with(("title_button", tip)), sense);
        if !enabled {
            icons::paint(
                ui.painter(),
                icon,
                r.center(),
                12.0,
                palette::text_weak().gamma_multiply(0.5),
                middle(),
            );
            continue;
        }
        let hovered = response.hovered();
        if hovered {
            let fill = if kind == TitleCmd::Close {
                palette::close_hover()
            } else {
                palette::hover()
            };
            ui.painter().rect_filled(r, 0.0, fill);
        }
        let color = if hovered {
            palette::text_bright()
        } else {
            palette::text()
        };
        icons::paint(
            ui.painter(),
            icon,
            r.center(),
            12.0,
            color,
            middle(),
        );
        if response.on_hover_text(tip).clicked() {
            cmd = Some(kind);
        }
    }

    // The mini player, left of the window's own: narrower. ("Over the
    // others" is Ctrl+T's, the layout without the library its key's.)
    {
        let r = Rect::from_min_max(pos2(right - 36.0, rect.top()), pos2(right, rect.bottom()));
        right = r.left();
        let response = ui.interact(r, ui.id().with("title_mini"), Sense::CLICK);
        if response.hovered() {
            ui.painter().rect_filled(r, 0.0, palette::hover());
        }
        let color = if response.hovered() {
            palette::text_bright()
        } else {
            palette::text_weak()
        };
        icons::paint(
            ui.painter(),
            Icon::Mini,
            r.center(),
            13.0,
            color,
            middle(),
        );
        if response
            .on_hover_text(with_key(tr!("Mini player", "Мини-плеер"), Cmd::Mini))
            .clicked()
        {
            cmd = Some(TitleCmd::Mini);
        }
    }

    // The update button, if any, before the window's own.
    if updates.newer().is_some() {
        let r = Rect::from_min_max(
            pos2(right - 200.0, rect.top()),
            pos2(right - 6.0, rect.bottom()),
        );
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(r)
                .layout(egui::Layout::right_to_left(egui::Align::Center)),
        );
        super::update_button(&mut child, updates);
        right = child.min_rect().left() - 8.0;
    }

    // The title, left after the icon and cut to the room before the
    // buttons.
    let left = rect.left() + 34.0;
    let room = right - left;
    if room > 40.0 {
        let galley = ui.fonts_mut(|f| {
            let mut job = egui::text::LayoutJob::simple_singleline(
                title.to_owned(),
                FontId::proportional(font::NOTE),
                palette::text(),
            );
            job.wrap = egui::text::TextWrapping::truncate_at_width(room);
            f.layout_job(job)
        });
        let pos = Align2::LEFT_CENTER
            .anchor_size(pos2(left, rect.center().y), galley.size())
            .min;
        ui.painter().galley(pos, galley, palette::text());
    }
    cmd
}

/// The window's menu: what the window shows, ticked, with their keys; any
/// line chosen closes it.
fn menu(ui: &mut Ui, ticks: Ticks, cmd: &mut Option<TitleCmd>) {
    ui.set_min_width(200.0);
    let mut run = None;
    for (on, label, what) in [
        (ticks.library, tr!("Library", "Библиотека"), Cmd::WindowLayout),
        (ticks.playlist, tr!("Playlist", "Плейлист"), Cmd::Playlist),
    ] {
        let mut on = on;
        if ui.add(super::menu_tick(&mut on, label, what)).changed() {
            run = Some(what);
        }
    }
    ui.separator();
    let mut line_in = ticks.line_in;
    if ui
        .add(super::menu_tick(
            &mut line_in,
            tr!("External input", "Внешний вход"),
            Cmd::LineIn,
        ))
        .on_hover_text(tr!(
            "What another program plays into a virtual cable, through the sound processing (the device is on the Sound page of the settings)",
            "То, что другая программа играет в виртуальный кабель, через обработку звука (устройство — на странице «Звук» настроек)"
        ))
        .changed()
    {
        run = Some(Cmd::LineIn);
    }
    ui.separator();
    if ui
        .add(super::menu_item(tr!("Mini player", "Мини-плеер"), Cmd::Mini))
        .clicked()
    {
        run = Some(Cmd::Mini);
    }
    let mut on_top = ticks.on_top;
    if ui
        .add(super::menu_tick(
            &mut on_top,
            tr!("Over the other windows", "Поверх всех окон"),
            Cmd::OnTop,
        ))
        .changed()
    {
        run = Some(Cmd::OnTop);
    }
    ui.separator();
    let mut tray = ticks.tray;
    if ui
        .checkbox(&mut tray, tr!("Minimize to the tray", "Сворачивать в трей"))
        .changed()
    {
        *cmd = Some(TitleCmd::Tray);
        ui.close();
    }
    let mut tray_only = ticks.tray_only;
    if ui
        .checkbox(&mut tray_only, tr!("Only in the tray", "Только в трее"))
        .on_hover_text(tr!(
            "No button on the taskbar: the icon in the notification area brings the window back",
            "Без кнопки на панели задач: окно возвращает значок в области уведомлений"
        ))
        .changed()
    {
        *cmd = Some(TitleCmd::TrayOnly);
        ui.close();
    }
    ui.separator();
    // The statistics are the library's: not in the player and playlist
    // layout, which has none.
    let statistics = ticks.library.then(|| {
        (
            tr!("Library statistics", "Статистика библиотеки").to_owned(),
            Cmd::Statistics,
        )
    });
    for (label, what) in statistics.into_iter().chain([
        (tr!("Settings", "Настройки").to_owned(), Cmd::Settings),
        (
            tr!(
                format!("About {}", crate::APP_NAME),
                format!("О программе {}", crate::APP_NAME)
            ),
            Cmd::About,
        ),
    ]) {
        if ui.add(super::menu_item(&label, what)).clicked() {
            run = Some(what);
        }
    }
    ui.separator();
    if ui
        .add(super::menu_item(tr!("Exit", "Выход"), Cmd::Close))
        .clicked()
    {
        run = Some(Cmd::Close);
    }
    if let Some(what) = run {
        *cmd = Some(TitleCmd::Run(what));
        ui.close();
    }
}
