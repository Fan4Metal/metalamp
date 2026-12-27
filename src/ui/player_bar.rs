//! The player bar under the title row, in one of two layouts
//! (`BarLayout`, a setting). `Full`:
//! the player on the left (`PLAYER_WIDTH`), the spectrum analyzer in the
//! room on the right. The player: the time played (a click: the time
//! left) in large digits, the cover, the title, the artist and album, the
//! bit rate, sample rate and channels; the seek bar with the length at
//! its end; Previous, Play/Pause (round, in the accent), Stop, Next;
//! shuffle, repeat, the mute button and the volume. `Classic`, the bar
//! before it: one row of the buttons, the cover and the names, shuffle,
//! repeat and the volume, the seek bar across the bottom with the times
//! at its ends.

use egui::{Align2, Color32, FontId, Rect, Sense, Ui, pos2, vec2};

use crate::format;
use crate::keymap::{Cmd, with_key};
use crate::palette;
use crate::player::Status;
use crate::queue::Repeat;
use crate::settings::{BarLayout, Visual};
use crate::ui::icons::{self, Icon};
use crate::ui::visual::Visualizer;

/// The bar's height in each layout.
pub fn height(layout: BarLayout) -> f32 {
    match layout {
        BarLayout::Full => 118.0,
        BarLayout::Classic => 76.0,
        BarLayout::Winamp => WINAMP_HEIGHT,
    }
}

/// The player's part on the left of the full layout; the analyzer takes
/// the rest.
pub const PLAYER_WIDTH: f32 = 520.0;
const MARGIN: f32 = 14.0;
/// The room the time has (`-0:00` at the large font fits it).
const TIME_WIDTH: f32 = 92.0;
const COVER: f32 = 52.0;
/// The visualizations' menu leaves this much of the window's height to
/// the colours under its list and the room about it.
const VISUAL_MENU_REST: f32 = 120.0;

/// What a click in the bar asks for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BarCmd {
    Previous,
    PlayPause,
    Stop,
    Next,
    Shuffle,
    Repeat,
    Mute,
    Volume(u8),
    Seek(u64),
    /// The cover clicked: the file info window.
    Info,
    /// The external input's cover clicked: shown large.
    Cover,
    /// The time clicked: the time played or the time left.
    TimeMode,
    /// The display clicked, or one chosen in its menu.
    Visual(Visual),
    /// The visualization's colours chosen in the display's menu.
    VisualColours(crate::palette::VisualColours),
    /// The own scheme's swatch clicked in the display's menu: its panel
    /// opens under the display (its rect).
    EditScheme(Rect),
    /// The equalizer's button clicked (its rect: the window opens under
    /// it).
    Equalizer(Rect),
    /// The narrow bar's playlist button: the playlist folded away or back.
    Playlist,
    /// The mini player's way back to the whole window.
    Whole,
    /// The mini player's names shown or not, its cover as it is or a
    /// record.
    MiniNames(bool),
    MiniStyle(crate::settings::MiniStyle),
}

/// What the bar shows.
pub struct NowPlaying<'a> {
    pub layout: BarLayout,
    pub visual: Visual,
    pub status: Status,
    pub title: &'a str,
    pub artist: &'a str,
    /// The track's kilobits per second, sample rate and channels (0: not
    /// known).
    pub bitrate: u32,
    pub sample_rate: u32,
    pub channels: u8,
    pub position_ms: u64,
    pub duration_ms: u64,
    /// A click or a drag on the seek bar seeks (not in what the external
    /// input plays: its program is controlled in its own window).
    pub seekable: bool,
    /// What plays has no length (the external input whose program does not
    /// tell where it is): the seek bar shows a piece wandering to and fro
    /// (`wandering`), by `position_ms`.
    pub wandering: bool,
    /// The external input plays: no file to show the info of; a click on
    /// the cover shows it large.
    pub external: bool,
    /// The time shown counts down to the end.
    pub remaining: bool,
    pub volume: u8,
    pub mute: bool,
    pub shuffle: bool,
    pub repeat: Repeat,
    /// The visualization at all (the settings' switch): off, the display
    /// takes no click and has no menu.
    pub visual_enabled: bool,
    /// A click on the display goes on to the next visualization.
    pub visual_click: bool,
    /// The look in use, for the colours' swatches in the display's menu.
    pub look: crate::palette::Look,
    /// The equalizer and the enhancer are on (the sound tuning button is
    /// lit while either is).
    pub eq: bool,
    pub enhancer: bool,
    /// Playing stops after the track heard (Shift+V): Stop is lit.
    pub stop_after: bool,
    /// In the player and playlist layout, whether the playlist shows: the
    /// toggles get its button (none: no button).
    pub playlist: Option<bool>,
    pub cover: Option<egui::TextureHandle>,
    /// The narrow bar's line: "N. Artist – Title", the playlist's.
    pub heading: String,
}

impl NowPlaying<'_> {
    pub(super) fn has_track(&self) -> bool {
        self.status != Status::Stopped || !self.title.is_empty()
    }
}

pub fn show(ui: &mut Ui, now: &NowPlaying<'_>, visual: &mut Visualizer) -> Vec<BarCmd> {
    let mut cmds = Vec::new();
    let rect = ui.max_rect();
    let painter = ui.painter().clone();
    painter.rect_filled(rect, 0.0, palette::bar_bg());
    painter.line_segment(
        [rect.left_bottom(), rect.right_bottom()],
        egui::Stroke::new(1.0, palette::line()),
    );
    // The free space drags the window, as the title row does.
    crate::frameless::drag_area(ui, rect, ui.id().with("bar_drag"), Sense::hover());
    match now.layout {
        BarLayout::Full => full(ui, &painter, rect, now, visual, &mut cmds),
        BarLayout::Classic => classic(ui, &painter, rect, now, &mut cmds),
        BarLayout::Winamp => winamp(ui, &painter, rect, now, visual, &mut cmds),
    }
    cmds
}

fn full(
    ui: &mut Ui,
    painter: &egui::Painter,
    rect: Rect,
    now: &NowPlaying<'_>,
    visual: &mut Visualizer,
    cmds: &mut Vec<BarCmd>,
) {
    let player = Rect::from_min_size(
        rect.min,
        vec2(PLAYER_WIDTH.min(rect.width()), rect.height()),
    );

    // The upper row: the time, the cover and the names.
    let info = Rect::from_min_max(
        pos2(player.left() + MARGIN, player.top() + 8.0),
        pos2(player.right() - MARGIN, player.top() + 8.0 + COVER),
    );
    let time_rect = Rect::from_min_size(info.min, vec2(TIME_WIDTH, info.height()));
    time(ui, painter, time_rect, now, palette::text_bright(), cmds);

    let cover = Rect::from_min_size(
        pos2(time_rect.right() + 6.0, info.top()),
        vec2(COVER, COVER),
    );
    cover_button(ui, painter, cover, now, cmds);
    let text_left = cover.right() + 12.0;
    let room = (info.right() - text_left).max(0.0);
    if now.has_track() {
        let g1 = line(ui, now.title, 15.0, palette::text_bright(), room);
        let g2 = line(ui, now.artist, 12.5, palette::text_weak(), room);
        let g3 = line(ui, &facts(now), 11.5, palette::text_weak(), room);
        let at = pos2(text_left, info.top() - 1.0);
        let (names, cut) = names_area(
            at,
            &[(&g1, 0.0, now.title), (&g2, 20.0, now.artist), (&g3, 37.0, "")],
        );
        painter.galley(at, g1, palette::text_bright());
        painter.galley(at + vec2(0.0, 20.0), g2, palette::text_weak());
        painter.galley(at + vec2(0.0, 37.0), g3, palette::text_weak());
        info_on_double_click(ui, names, "names", cut.as_deref(), now.external, cmds);
    }

    // The seek bar, the length at its end.
    let seek_y = info.bottom() + 10.0;
    let length = (now.status != Status::Stopped && now.duration_ms > 0).then(|| {
        ui.fonts_mut(|f| {
            f.layout_no_wrap(
                format::time(now.duration_ms),
                FontId::proportional(12.0),
                palette::text_weak(),
            )
        })
    });
    // Room for "4:05" at least, more for a length of hours.
    let length_w = length.as_ref().map_or(0.0, |g| g.size().x + 8.0).max(44.0);
    let bar = Rect::from_min_max(
        pos2(player.left() + MARGIN, seek_y - 6.0),
        pos2(player.right() - MARGIN - length_w, seek_y + 6.0),
    );
    seek_bar(ui, painter, bar, now, cmds);
    if let Some(g) = length {
        let at = pos2(
            player.right() - MARGIN - g.size().x,
            seek_y - g.size().y / 2.0,
        );
        painter.galley(at, g, palette::text_weak());
    }

    // The lower row: the transport buttons on the left; shuffle, repeat
    // and the volume on the right.
    let cy = (seek_y + 8.0 + player.bottom()) / 2.0;
    transport(ui, painter, player.left() + MARGIN, cy, now, cmds);
    volume_and_toggles(ui, painter, player.right() - MARGIN, cy, now, cmds);

    // The visualization: a dark display in the room on the right; a click
    // goes on to the next one, the right button lists them.
    if let Some(display) = analyzer_rect(rect) {
        screen(painter, display);
        visual_display(
            ui,
            painter,
            display,
            display.shrink(4.0),
            now,
            visual,
            true,
            cmds,
        );
    }
}

/// The display's ground: a screen, dark in a light theme too.
fn screen(painter: &egui::Painter, display: Rect) {
    let (ground, line) = palette::on_screen(|| (palette::list_bg(), palette::line()));
    let edge = egui::Stroke::new(1.0, line);
    painter.rect(display, 4.0, ground, edge, egui::StrokeKind::Inside);
}

/// The time played (or left) in large digits in `time_rect`, the largest
/// of three sizes that fits; a click switches between the two.
fn time(
    ui: &mut Ui,
    painter: &egui::Painter,
    time_rect: Rect,
    now: &NowPlaying<'_>,
    colour: Color32,
    cmds: &mut Vec<BarCmd>,
) {
    if now.status != Status::Stopped {
        let (text, tip) = if now.remaining && now.duration_ms > 0 {
            (
                format!(
                    "-{}",
                    format::time(now.duration_ms.saturating_sub(now.position_ms))
                ),
                tr!(
                    "Time left; a click shows the time played",
                    "Осталось; щелчок покажет прошедшее время"
                ),
            )
        } else {
            (
                format::time(now.position_ms),
                tr!(
                    "Time played; a click shows the time left",
                    "Прошло; щелчок покажет оставшееся время"
                ),
            )
        };
        // The largest of the fonts the text fits in; past ten hours left
        // ("-10:00:00") not even the smallest does, and that one is used.
        let layout = |size| {
            ui.fonts_mut(|f| {
                f.layout_no_wrap(
                    text.clone(),
                    FontId::monospace(size),
                    palette::text_bright(),
                )
            })
        };
        let galley = [30.0, 24.0, 18.0]
            .into_iter()
            .map(layout)
            .find(|g| g.size().x <= time_rect.width())
            .unwrap_or_else(|| layout(15.0));
        let resp = ui
            .interact(time_rect, ui.id().with("time"), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let color = if resp.hovered() {
            palette::accent_hover()
        } else {
            colour
        };
        let pos = pos2(
            time_rect.left(),
            time_rect.center().y - galley.size().y / 2.0,
        );
        painter.galley(pos, galley, color);
        if resp.on_hover_text(tip).clicked() {
            cmds.push(BarCmd::TimeMode);
        }
    }
}

/// The visualization painted in `inner` of `display`; a click on the
/// display goes on to the next one, the right button lists them. `logo`:
/// "No visualization", or the visualization switched off, shows the
/// program's name (the full bar), else the room stays dark (the narrow
/// bar's, under the time).
#[allow(clippy::too_many_arguments)]
fn visual_display(
    ui: &mut Ui,
    painter: &egui::Painter,
    display: Rect,
    inner: Rect,
    now: &NowPlaying<'_>,
    visual: &mut Visualizer,
    logo: bool,
    cmds: &mut Vec<BarCmd>,
) {
    // The own scheme's panel hangs under it, wherever it goes.
    ui.ctx()
        .data_mut(|d| d.insert_temp(crate::ui::scheme_window::display_id(), display));
    // Switched off in the settings (or by its key): the logo (or the dark
    // room), and no click and no menu.
    if !now.visual_enabled {
        if logo {
            visual.paint(painter, inner);
        }
        return;
    }
    if logo || now.visual != Visual::Off {
        visual.paint(painter, inner);
    }
    let how = if now.visual_click {
        tr!(
            "A click: the next one; the right button: the list",
            "Щелчок: следующая; правая кнопка: список"
        )
    } else {
        tr!("The right button: the list", "Правая кнопка: список")
    };
    let response = ui
        .interact(display, ui.id().with("visual"), Sense::click())
        .on_hover_text(format!("{}. {how}", now.visual.label()));
    // With the own scheme's panel under it, a click only closes that.
    if response.clicked() && now.visual_click && !crate::ui::scheme_window::hangs(ui.ctx()) {
        cmds.push(BarCmd::Visual(now.visual.next()));
    }
    // An id of its own: the default one is the tooltip's, and with the
    // tooltip shown the right button's click closed the menu it opened.
    let opening = response.secondary_clicked();
    let menu = egui::Popup::context_menu(&response).id(response.id.with("visual_menu"));
    menu.show(|ui| {
        ui.set_min_width(180.0);
        // The list scrolls: there are too many to fit a small window, and
        // the colours under it stay in sight. It opens at the one shown.
        let room = (ui.ctx().content_rect().height() - VISUAL_MENU_REST).clamp(100.0, 420.0);
        egui::ScrollArea::vertical()
            .id_salt("visual_list")
            .max_height(room)
            .show(ui, |ui| {
                for v in Visual::ALL {
                    if v.starts_group() {
                        ui.separator();
                    }
                    let item = ui.selectable_label(v == now.visual, v.label());
                    if opening && v == now.visual {
                        item.scroll_to_me(Some(egui::Align::Center));
                    }
                    if item.clicked() {
                        cmds.push(BarCmd::Visual(v));
                        ui.close();
                    }
                }
            });
        // The colours, as the settings' swatches; the menu stays open, so
        // they are tried one after another. The own scheme's last opens
        // its panel under the display, which shows it as it is edited.
        ui.separator();
        let mut colours = now.look.visual;
        let edit = ui
            .horizontal(|ui| {
                crate::ui::settings::visual_colours_row(ui, &mut colours, now.look, now.visual)
            })
            .inner;
        if colours != now.look.visual {
            cmds.push(BarCmd::VisualColours(colours));
        }
        if edit {
            cmds.push(BarCmd::EditScheme(display));
            ui.close();
        }
    });
}

/// The narrow bar of the player and playlist layout (the early Winamp's):
/// a display with the time over the visualization on the left; the title
/// in a field, the bit rate and the rest, the volume on the right; the
/// seek bar across; the buttons and the toggles under it.
fn winamp(
    ui: &mut Ui,
    painter: &egui::Painter,
    rect: Rect,
    now: &NowPlaying<'_>,
    visual: &mut Visualizer,
    cmds: &mut Vec<BarCmd>,
) {
    let display = winamp_display(rect);
    screen(painter, display);
    // The state at the left of the time, the time in the accent.
    let state = match now.status {
        Status::Playing => Icon::Play,
        Status::Paused => Icon::Pause,
        Status::Stopped => Icon::Stop,
    };
    let time_rect = Rect::from_min_max(
        pos2(display.left() + 26.0, display.top() + 4.0),
        pos2(display.right() - 8.0, display.top() + 40.0),
    );
    palette::on_screen(|| {
        icons::paint(
            painter,
            state,
            pos2(display.left() + 14.0, time_rect.center().y),
            10.0,
            palette::accent(),
            palette::list_bg(),
        );
    });
    visual_display(
        ui,
        painter,
        display,
        winamp_visual_rect(rect),
        now,
        visual,
        false,
        cmds,
    );
    // After the display, whose click covers it: a widget registered later
    // takes the click, and the time's went on to the next visualization.
    palette::on_screen(|| time(ui, painter, time_rect, now, palette::accent(), cmds));

    // The title in a field, the facts under it, the volume.
    let right = Rect::from_min_max(
        pos2(display.right() + 10.0, display.top()),
        pos2(rect.right() - MARGIN, display.bottom()),
    );
    let field = Rect::from_min_size(right.min, vec2(right.width(), 26.0));
    painter.rect(
        field,
        4.0,
        palette::list_bg(),
        egui::Stroke::new(1.0, palette::line()),
        egui::StrokeKind::Inside,
    );
    if now.has_track() {
        let text = &now.heading;
        let text = if now.duration_ms > 0 {
            format!("{text} ({})", format::time(now.duration_ms))
        } else {
            text.clone()
        };
        let clip = field.shrink2(vec2(8.0, 0.0));
        let colour = palette::text_bright();
        let galley = line(ui, &text, 13.0, colour, f32::INFINITY);
        let y = field.center().y - galley.size().y / 2.0;
        let cut = galley.size().x > clip.width();
        if cut {
            // Too long: it runs to the left in a loop, the text and a
            // separator a lap.
            let lap = line(
                ui,
                &format!("{text}{TITLE_SEPARATOR}"),
                13.0,
                colour,
                f32::INFINITY,
            );
            let period = lap.size().x;
            let offset = running(ui.ctx(), &text, period, ui.input(|i| i.time));
            let painter = painter.with_clip_rect(clip.intersect(painter.clip_rect()));
            let x = clip.left() - offset;
            painter.galley(pos2(x, y), lap.clone(), colour);
            painter.galley(pos2(x + period, y), lap, colour);
        } else {
            painter.galley(pos2(clip.left(), y), galley, colour);
        }
        info_on_double_click(ui, field, "winamp_title", cut.then_some(text.as_str()), now.external, cmds);
        let facts = line(ui, &facts(now), 11.5, palette::text_weak(), right.width());
        painter.galley(
            pos2(right.left() + 2.0, field.bottom() + 8.0),
            facts,
            palette::text_weak(),
        );
    }
    let cy = right.bottom() - 12.0;
    let speaker = Rect::from_center_size(pos2(right.left() + 14.0, cy), vec2(28.0, 28.0));
    mute_button(ui, painter, speaker, now, cmds);
    let slider = Rect::from_min_max(
        pos2(speaker.right() + 6.0, cy - 8.0),
        pos2(right.right() - 4.0, cy + 8.0),
    );
    volume_slider(ui, painter, slider, now, cmds);

    // The seek bar across.
    let seek_y = display.bottom() + 14.0;
    let bar = Rect::from_min_max(
        pos2(rect.left() + MARGIN, seek_y - 6.0),
        pos2(rect.right() - MARGIN, seek_y + 6.0),
    );
    seek_bar(ui, painter, bar, now, cmds);

    // The buttons, the toggles at the right.
    let cy = (seek_y + 8.0 + rect.bottom()) / 2.0;
    transport(ui, painter, rect.left() + MARGIN, cy, now, cmds);
    toggles(ui, painter, rect.right() - MARGIN, cy, now, cmds);
}

/// The narrow bar's height.
const WINAMP_HEIGHT: f32 = 156.0;

/// The narrow bar's display: the time and the visualization.
fn winamp_display(rect: Rect) -> Rect {
    Rect::from_min_size(
        pos2(rect.left() + MARGIN, rect.top() + 8.0),
        vec2(176.0, 86.0),
    )
}

/// Where the narrow bar's visualization is painted, under the time.
fn winamp_visual_rect(rect: Rect) -> Rect {
    let display = winamp_display(rect);
    Rect::from_min_max(
        pos2(display.left() + 6.0, display.top() + 44.0),
        display.max - vec2(6.0, 6.0),
    )
}

/// The bar before the full layout: one row, the seek bar under it.
fn classic(
    ui: &mut Ui,
    painter: &egui::Painter,
    rect: Rect,
    now: &NowPlaying<'_>,
    cmds: &mut Vec<BarCmd>,
) {
    let top = Rect::from_min_size(rect.min, vec2(rect.width(), 50.0));
    let cy = top.center().y + 2.0;
    let x = transport(ui, painter, rect.left() + MARGIN, cy, now, cmds);
    let right = volume_and_toggles(ui, painter, rect.right() - MARGIN, cy, now, cmds);

    // The cover and the names between.
    let cover = Rect::from_min_size(pos2(x + 14.0, cy - 21.0), vec2(42.0, 42.0));
    cover_button(ui, painter, cover, now, cmds);
    let text_left = cover.right() + 12.0;
    let room = (right - 16.0 - text_left).max(0.0);
    if now.has_track() {
        let g1 = line(ui, now.title, 15.0, palette::text_bright(), room);
        let g2 = line(ui, now.artist, 12.5, palette::text_weak(), room);
        let at = pos2(text_left, cy - 19.0);
        let (names, cut) = names_area(at, &[(&g1, 0.0, now.title), (&g2, 21.0, now.artist)]);
        painter.galley(at, g1, palette::text_bright());
        painter.galley(at + vec2(0.0, 21.0), g2, palette::text_weak());
        info_on_double_click(ui, names, "names", cut.as_deref(), now.external, cmds);
    }

    // The seek bar across the bottom, the times at its ends.
    let bottom = Rect::from_min_max(pos2(rect.left(), top.bottom()), rect.max);
    let times_w = 52.0;
    let bar = Rect::from_min_max(
        pos2(bottom.left() + MARGIN + times_w, bottom.center().y - 6.0),
        pos2(bottom.right() - MARGIN - times_w, bottom.center().y + 6.0),
    );
    let shown_ms = seek_bar(ui, painter, bar, now, cmds);
    let font = FontId::proportional(12.0);
    if now.status != Status::Stopped {
        painter.text(
            pos2(bar.left() - 8.0, bar.center().y),
            Align2::RIGHT_CENTER,
            format::time(shown_ms),
            font.clone(),
            palette::text_weak(),
        );
        if now.duration_ms > 0 {
            painter.text(
                pos2(bar.right() + 8.0, bar.center().y),
                Align2::LEFT_CENTER,
                format::time(now.duration_ms),
                font,
                palette::text_weak(),
            );
        }
    }
}

/// Where the analyzer's display sits in a bar of `rect` in the full
/// layout; `None` when the window is too narrow for it.
pub fn analyzer_rect(rect: Rect) -> Option<Rect> {
    let display = Rect::from_min_max(
        pos2(rect.left() + PLAYER_WIDTH + 6.0, rect.top() + 10.0),
        pos2(rect.right() - MARGIN, rect.bottom() - 11.0),
    );
    (display.width() >= 60.0).then_some(display)
}

/// The size of the visualization in a bar of `rect` (none in the classic
/// layout).
pub fn visual_size(layout: BarLayout, rect: Rect) -> Option<egui::Vec2> {
    match layout {
        BarLayout::Full => analyzer_rect(rect).map(|r| r.shrink(4.0).size()),
        BarLayout::Classic => None,
        BarLayout::Winamp => Some(winamp_visual_rect(rect).size()),
    }
}

/// The third line: `320 kbps · 44.1 kHz · Stereo`.
fn facts(now: &NowPlaying<'_>) -> String {
    let mut parts = Vec::new();
    if now.bitrate > 0 {
        parts.push(format::bitrate(now.bitrate));
    }
    if now.sample_rate > 0 {
        parts.push(format::sample_rate(now.sample_rate));
    }
    if let Some(c) = format::channels(now.channels) {
        parts.push(c);
    }
    parts.join(" · ")
}

/// One line of text cut to `room` points.
/// What follows a running title before it comes round again, as Winamp's.
const TITLE_SEPARATOR: &str = "  ***  ";
/// A running title's pause where its text came, in seconds, and its speed,
/// in points a second.
const TITLE_PAUSE: f64 = 1.6;
const TITLE_SPEED: f64 = 30.0;

/// How far a title too long for its field has run at `now` (seconds), in
/// points: from the time its text came (kept in egui's memory), a pause,
/// then to the left in a loop of `period` points (the text and the
/// separator), as Winamp's. The next frame is asked for: soon while it
/// moves, at the pause's end else.
fn running(ctx: &egui::Context, text: &str, period: f32, now: f64) -> f32 {
    let id = egui::Id::new("winamp_title_run");
    let start = ctx.data_mut(|d| {
        let kept = d.get_temp_mut_or_insert_with(id, || (text.to_owned(), now));
        if kept.0 != text {
            *kept = (text.to_owned(), now);
        }
        kept.1
    });
    let (offset, still) = running_at(now - start, period);
    let wait = if still > 0.0 { still } else { 1.0 / 30.0 };
    ctx.request_repaint_after(std::time::Duration::from_secs_f64(wait));
    offset
}

/// Where a title runs `t` seconds after its text came, in points of its
/// `period`, and how long it stays there (0 while it moves).
fn running_at(t: f64, period: f32) -> (f32, f64) {
    if t < TITLE_PAUSE {
        return (0.0, TITLE_PAUSE - t);
    }
    let run = (t - TITLE_PAUSE) * TITLE_SPEED;
    (run.rem_euclid(f64::from(period.max(1.0))) as f32, 0.0)
}

/// The names of the track in `rect`: a double click opens the file info,
/// the tip tells so, after the whole text (`cut`) when it is cut; the
/// external input's (`external`) have no file, only the whole text.
/// Senses clicks only, so the bar's drag goes on under it.
fn info_on_double_click(
    ui: &mut Ui,
    rect: Rect,
    id: &str,
    cut: Option<&str>,
    external: bool,
    cmds: &mut Vec<BarCmd>,
) {
    let resp = ui.interact(rect, ui.id().with(id), Sense::click());
    if external {
        if let Some(text) = cut {
            resp.on_hover_text(text);
        }
        return;
    }
    let hint = tr!(
        "A double click: file info",
        "Двойной щелчок: сведения о файле"
    );
    let tip = match cut {
        Some(text) => format!("{text}\n{hint}"),
        None => hint.to_owned(),
    };
    if crate::ui::double_clicked(&resp.on_hover_text(tip)) {
        cmds.push(BarCmd::Info);
    }
}

/// The names' lines, each a galley drawn at `at` lowered by its offset,
/// with its whole text (empty: left out of the tip): the rectangle they
/// cover, and their whole text when one is cut.
fn names_area(
    at: egui::Pos2,
    galleys: &[(&std::sync::Arc<egui::Galley>, f32, &str)],
) -> (Rect, Option<String>) {
    let mut rect = Rect::NOTHING;
    for (g, dy, _) in galleys {
        rect = rect.union(Rect::from_min_size(at + vec2(0.0, *dy), g.size()));
    }
    let cut = galleys
        .iter()
        .any(|(g, _, _)| g.elided)
        .then(|| {
            galleys
                .iter()
                .map(|(_, _, t)| *t)
                .filter(|t| !t.is_empty())
                .collect::<Vec<_>>()
                .join("\n")
        });
    (rect, cut)
}

fn line(
    ui: &mut Ui,
    text: &str,
    size: f32,
    color: Color32,
    room: f32,
) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(
        text.to_owned(),
        FontId::proportional(size),
        color,
    );
    job.wrap = egui::text::TextWrapping::truncate_at_width(room);
    ui.fonts_mut(|f| f.layout_job(job))
}

/// The cover in `cover`: a click opens the file info while there is a
/// track; the external input's cover, when its program gives one, is
/// shown large.
fn cover_button(
    ui: &mut Ui,
    painter: &egui::Painter,
    cover: Rect,
    now: &NowPlaying<'_>,
    cmds: &mut Vec<BarCmd>,
) {
    if now.external {
        if now.cover.is_some() {
            let resp = ui
                .interact(cover, ui.id().with("cover"), Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            if resp
                .on_hover_text(tr!("The cover, large", "Обложка крупно"))
                .clicked()
            {
                cmds.push(BarCmd::Cover);
            }
        }
    } else if now.has_track() {
        let resp = ui
            .interact(cover, ui.id().with("cover"), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        if resp
            .on_hover_text(with_key(tr!("File info", "Сведения о файле"), Cmd::Info))
            .clicked()
        {
            cmds.push(BarCmd::Info);
        }
    }
    match &now.cover {
        Some(t) => {
            painter.image(
                t.id(),
                cover,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        }
        None => super::no_cover(painter, cover, 3.0),
    }
}

/// Previous, Play/Pause, Stop and Next from `x` at height `cy`; where
/// they end.
fn transport(
    ui: &mut Ui,
    painter: &egui::Painter,
    mut x: f32,
    cy: f32,
    now: &NowPlaying<'_>,
    cmds: &mut Vec<BarCmd>,
) -> f32 {
    let mut button = |ui: &mut Ui, icon: Icon, size: f32, cmd: BarCmd, tip: &str, round: bool| {
        let d = if round { 36.0 } else { 30.0 };
        let r = Rect::from_center_size(pos2(x + d / 2.0, cy), vec2(d, d));
        x += d + 4.0;
        let resp = ui.interact(r, ui.id().with(("bar", icon)), Sense::click());
        let lit = icon == Icon::Stop && now.stop_after;
        let (fill, color) = if lit {
            (Some(palette::selected_bg()), palette::accent())
        } else if round {
            let fill = if resp.hovered() {
                palette::accent_hover()
            } else {
                palette::accent()
            };
            (Some(fill), palette::on_accent())
        } else if resp.hovered() {
            (Some(palette::hover()), palette::text_bright())
        } else {
            (None, palette::text())
        };
        if let Some(fill) = fill {
            painter.circle_filled(r.center(), d / 2.0, fill);
        }
        icons::paint(
            painter,
            icon,
            r.center(),
            size,
            color,
            fill.unwrap_or(palette::bar_bg()),
        );
        if resp.on_hover_text(tip).clicked() {
            cmds.push(cmd);
        }
    };
    button(
        ui,
        Icon::SkipBack,
        15.0,
        BarCmd::Previous,
        &with_key(tr!("Previous", "Предыдущий"), Cmd::Previous),
        false,
    );
    let (icon, tip) = play_pause(now.status == Status::Playing);
    button(ui, icon, 17.0, BarCmd::PlayPause, &tip, true);
    let stop = with_key(tr!("Stop", "Стоп"), Cmd::Stop);
    let stop_tip = if now.stop_after {
        let after = with_key(
            tr!("stops after this track", "остановка после этого трека"),
            Cmd::StopAfter,
        );
        format!("{stop}; {after}")
    } else {
        stop
    };
    button(ui, Icon::Stop, 14.0, BarCmd::Stop, &stop_tip, false);
    button(
        ui,
        Icon::SkipForward,
        15.0,
        BarCmd::Next,
        &with_key(tr!("Next", "Следующий"), Cmd::Next),
        false,
    );
    x
}

/// Play/Pause's icon and tooltip, by whether it plays.
pub(super) fn play_pause(playing: bool) -> (Icon, String) {
    if playing {
        (Icon::Pause, with_key(tr!("Pause", "Пауза"), Cmd::PlayPause))
    } else {
        (
            Icon::Play,
            with_key(tr!("Play", "Воспроизвести"), Cmd::PlayPause),
        )
    }
}

/// The volume slider, the mute button, repeat and shuffle, laid right to
/// left from `right` at height `cy`; where they end.
fn volume_and_toggles(
    ui: &mut Ui,
    painter: &egui::Painter,
    mut right: f32,
    cy: f32,
    now: &NowPlaying<'_>,
    cmds: &mut Vec<BarCmd>,
) -> f32 {
    let slider = Rect::from_min_max(pos2(right - 100.0, cy - 8.0), pos2(right, cy + 8.0));
    right = slider.left() - 6.0;
    let speaker = Rect::from_center_size(pos2(right - 14.0, cy), vec2(28.0, 28.0));
    right = speaker.left() - 12.0;
    mute_button(ui, painter, speaker, now, cmds);
    volume_slider(ui, painter, slider, now, cmds);
    toggles(ui, painter, right, cy, now, cmds)
}

/// The speaker in `speaker`: its waves by the volume, crossed out when
/// muted; a click mutes.
pub(super) fn mute_button(
    ui: &mut Ui,
    painter: &egui::Painter,
    speaker: Rect,
    now: &NowPlaying<'_>,
    cmds: &mut Vec<BarCmd>,
) {
    let vol_icon = if now.mute || now.volume == 0 {
        Icon::Mute
    } else {
        Icon::Volume(match now.volume {
            0..=33 => 0,
            34..=66 => 1,
            _ => 2,
        })
    };
    let resp = ui.interact(speaker, ui.id().with("mute"), Sense::click());
    if resp.hovered() {
        painter.rect_filled(speaker, 4.0, palette::hover());
    }
    icons::paint(
        painter,
        vol_icon,
        speaker.center(),
        15.0,
        palette::text(),
        palette::bar_bg(),
    );
    if resp
        .on_hover_text(with_key(tr!("Mute", "Без звука"), Cmd::Mute))
        .clicked()
    {
        cmds.push(BarCmd::Mute);
    }
}

/// The volume slider in `slider`: a click or a drag sets it (the wheel
/// steps it anywhere over the title row and the bar: `App::ui`).
pub(super) fn volume_slider(
    ui: &mut Ui,
    painter: &egui::Painter,
    slider: Rect,
    now: &NowPlaying<'_>,
    cmds: &mut Vec<BarCmd>,
) {
    let resp = ui.interact(
        slider.expand2(vec2(4.0, 6.0)),
        ui.id().with("volume"),
        Sense::click_and_drag(),
    );
    let shown = if now.mute { 0 } else { now.volume };
    let track = Rect::from_center_size(slider.center(), vec2(slider.width(), 4.0));
    painter.rect_filled(track, 2.0, palette::track());
    let fill_x = track.left() + track.width() * f32::from(shown) / 100.0;
    painter.rect_filled(
        Rect::from_min_max(track.min, pos2(fill_x, track.bottom())),
        2.0,
        palette::accent(),
    );
    if resp.hovered() || resp.dragged() {
        painter.circle_filled(pos2(fill_x, track.center().y), 6.0, palette::text_bright());
    }
    if (resp.dragged() || resp.clicked())
        && let Some(p) = resp.interact_pointer_pos()
    {
        let v = ((p.x - track.left()) / track.width() * 100.0)
            .round()
            .clamp(0.0, 100.0) as u8;
        cmds.push(BarCmd::Volume(v));
    }
    resp.on_hover_text(format!("{} %", now.volume));
}

/// The playlist (in the player and playlist layout), the equalizer, repeat
/// and shuffle toggles, laid right to left from `right` at height `cy`;
/// where they end.
fn toggles(
    ui: &mut Ui,
    painter: &egui::Painter,
    mut right: f32,
    cy: f32,
    now: &NowPlaying<'_>,
    cmds: &mut Vec<BarCmd>,
) -> f32 {
    // A toggle button from the right; its rect when clicked.
    let mut toggle = |ui: &mut Ui, icon: Icon, on: bool, tip: &str| {
        let r = Rect::from_center_size(pos2(right - 16.0, cy), vec2(30.0, 28.0));
        right = r.left() - 2.0;
        let resp = ui.interact(r, ui.id().with(("toggle", icon)), Sense::click());
        if on {
            painter.rect_filled(r, 4.0, palette::selected_bg());
        } else if resp.hovered() {
            painter.rect_filled(r, 4.0, palette::hover());
        }
        let color = if on {
            palette::accent()
        } else {
            palette::text_weak()
        };
        icons::paint(painter, icon, r.center(), 15.0, color, palette::bar_bg());
        resp.on_hover_text(tip).clicked().then_some(r)
    };
    if let Some(shown) = now.playlist {
        let tip = if shown {
            tr!("Hide the playlist", "Скрыть плейлист")
        } else {
            tr!("Show the playlist", "Показать плейлист")
        };
        if toggle(ui, Icon::Contents, shown, &with_key(tip, Cmd::Playlist)).is_some() {
            cmds.push(BarCmd::Playlist);
        }
    }
    // The window's name, then what of it is on.
    let state = |on| {
        if on {
            tr!("on", "вкл.")
        } else {
            tr!("off", "выкл.")
        }
    };
    let tip = format!(
        "{}\n{} {} · {} {}",
        with_key(tr!("Sound tuning", "Настройка звука"), Cmd::Equalizer),
        tr!("Equalizer:", "Эквалайзер:"),
        state(now.eq),
        tr!("enhancer:", "улучшение:"),
        state(now.enhancer),
    );
    if let Some(r) = toggle(ui, Icon::Equalizer, now.eq || now.enhancer, &tip) {
        cmds.push(BarCmd::Equalizer(r));
    }
    let (icon, tip) = match now.repeat {
        Repeat::Off => (Icon::Repeat, tr!("Repeat: off", "Повтор: выкл.")),
        Repeat::All => (
            Icon::Repeat,
            tr!("Repeat: the playlist", "Повтор: плейлист"),
        ),
        Repeat::One => (Icon::RepeatOne, tr!("Repeat: the track", "Повтор: трек")),
    };
    let tip = with_key(tip, Cmd::Repeat);
    if toggle(ui, icon, now.repeat != Repeat::Off, &tip).is_some() {
        cmds.push(BarCmd::Repeat);
    }
    let tip = if now.shuffle {
        tr!("Shuffle: on", "Перемешать: вкл.")
    } else {
        tr!("Shuffle: off", "Перемешать: выкл.")
    };
    let tip = with_key(tip, Cmd::Shuffle);
    if toggle(ui, Icon::Shuffle, now.shuffle, &tip).is_some() {
        cmds.push(BarCmd::Shuffle);
    }
    right
}

/// One way of the wandering piece (`NowPlaying::wandering`), in ms: slow,
/// beside the visualizations' motion (the user's choice).
const WANDER_MS: u64 = 2500;

/// The wandering piece's share of the bar.
const WANDER_WIDTH: f32 = 0.15;

/// How much of the accent's strength it has: muted.
pub(super) const WANDER_DIM: f32 = 0.55;

/// Where the wandering piece is (its start and end, 0 to 1 of the bar) at
/// `ms` of what plays: to the end over `WANDER_MS`, back over the next,
/// slowing at each end (a cosine), so it stands while that time does
/// (paused).
pub(super) fn wandering(ms: u64) -> (f32, f32) {
    let passes = (ms % (2 * WANDER_MS)) as f32 / WANDER_MS as f32;
    let along = 0.5 - 0.5 * (passes * std::f32::consts::PI).cos();
    let from = along * (1.0 - WANDER_WIDTH);
    (from, from + WANDER_WIDTH)
}

/// The seek bar in `bar`: seeks when let go, the time under the pointer
/// as a tip; the position it shows (the one dragged to while dragging).
pub(super) fn seek_bar(
    ui: &mut Ui,
    painter: &egui::Painter,
    bar: Rect,
    now: &NowPlaying<'_>,
    cmds: &mut Vec<BarCmd>,
) -> u64 {
    let duration = now.duration_ms;
    let resp = ui.interact(
        bar.expand2(vec2(0.0, 4.0)),
        ui.id().with("seek"),
        Sense::click_and_drag(),
    );
    let target = resp
        .interact_pointer_pos()
        .filter(|_| duration > 0 && now.seekable)
        .map(|p| {
            let share = ((p.x - bar.left()) / bar.width()).clamp(0.0, 1.0);
            (share as f64 * duration as f64) as u64
        });
    let shown_ms = if resp.dragged() {
        target.unwrap_or(now.position_ms)
    } else {
        now.position_ms
    };
    let share = if duration > 0 {
        (shown_ms as f32 / duration as f32).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let line_r = Rect::from_center_size(bar.center(), vec2(bar.width(), 4.0));
    painter.rect_filled(line_r, 2.0, palette::track());
    if now.wandering && now.status != Status::Stopped {
        let (from, to) = wandering(now.position_ms);
        let x = |at: f32| line_r.left() + line_r.width() * at;
        painter.rect_filled(
            Rect::from_min_max(pos2(x(from), line_r.top()), pos2(x(to), line_r.bottom())),
            2.0,
            palette::accent().gamma_multiply(WANDER_DIM),
        );
    }
    let x_at = line_r.left() + line_r.width() * share;
    painter.rect_filled(
        Rect::from_min_max(line_r.min, pos2(x_at, line_r.bottom())),
        2.0,
        palette::accent(),
    );
    if duration > 0 && now.seekable && (resp.hovered() || resp.dragged()) {
        painter.circle_filled(pos2(x_at, line_r.center().y), 6.0, palette::text_bright());
    }
    if (resp.drag_stopped() || (resp.clicked() && !resp.dragged()))
        && let Some(ms) = target
    {
        cmds.push(BarCmd::Seek(ms));
    }
    if let Some(p) = resp.hover_pos().filter(|_| duration > 0 && now.seekable) {
        let share = ((p.x - bar.left()) / bar.width()).clamp(0.0, 1.0);
        resp.on_hover_text_at_pointer(format::time((share as f64 * duration as f64) as u64));
    }
    shown_ms
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The wandering piece goes from the start to the end and back, never
    /// out of the bar, and slows at the ends.
    #[test]
    fn the_piece_wanders_to_and_fro() {
        let near = |a: (f32, f32), b: (f32, f32)| (a.0 - b.0).abs() < 1e-4 && (a.1 - b.1).abs() < 1e-4;
        assert!(near(wandering(0), (0.0, WANDER_WIDTH)));
        assert!(near(wandering(WANDER_MS), (1.0 - WANDER_WIDTH, 1.0)));
        assert!(near(wandering(2 * WANDER_MS), (0.0, WANDER_WIDTH)));
        let mut last = wandering(0).0;
        let mut steps = Vec::new();
        for ms in (0..=4 * WANDER_MS).step_by(20) {
            let (from, to) = wandering(ms);
            assert!((0.0..=1.0).contains(&from) && (0.0..=1.0).contains(&to));
            assert!((to - from - WANDER_WIDTH).abs() < 1e-4);
            steps.push((from - last).abs());
            last = from;
        }
        // Slower at the end than in the middle.
        let per_pass = (WANDER_MS / 20) as usize;
        assert!(steps[per_pass] < steps[per_pass / 2] / 10.0);
    }

    /// `METALAMP_FRAMES_DIR=<folder> cargo test --release wandering_frames
    /// -- --ignored`: the full bar and the narrow one as the external input
    /// without a length shows them, 30 frames a second over a way there
    /// and back (`full_000.png`…, `narrow_000.png`…), to be made a GIF
    /// (ffmpeg) and looked at.
    #[test]
    #[ignore = "writes picture files"]
    fn wandering_frames() {
        let dir = std::path::PathBuf::from(
            std::env::var("METALAMP_FRAMES_DIR").expect("METALAMP_FRAMES_DIR=<folder>"),
        );
        std::fs::create_dir_all(&dir).unwrap();
        let theme = match std::env::var("METALAMP_THEME").as_deref() {
            Ok("light") => crate::palette::Theme::Light,
            Ok("sepia") => crate::palette::Theme::Sepia,
            _ => crate::palette::Theme::Dark,
        };
        let look = crate::palette::Look { theme, ..Default::default() };
        crate::palette::set(look);
        for (name, layout, width) in [("full", BarLayout::Full, 900.0), ("narrow", BarLayout::Winamp, 440.0)] {
            let size = vec2(width, height(layout));
            let rect = Rect::from_min_size(pos2(0.0, 0.0), size);
            let mut renderer = crate::ui::raster::Renderer::new(1.5);
            let mut visual = Visualizer::new();
            for frame in 0..(2 * WANDER_MS * 30 / 1000) {
                let now = NowPlaying {
                    layout,
                    visual: Visual::default(),
                    status: Status::Playing,
                    title: "Внешний вход",
                    artist: "CABLE Output (VB-Audio Virtual Cable)",
                    bitrate: 0,
                    sample_rate: 0,
                    channels: 0,
                    position_ms: 83_000 + frame * 1000 / 30,
                    duration_ms: 0,
                    seekable: false,
                    wandering: true,
                    external: true,
                    remaining: false,
                    volume: 60,
                    mute: false,
                    shuffle: false,
                    repeat: Repeat::Off,
                    visual_enabled: false,
                    visual_click: false,
                    look,
                    eq: false,
                    enhancer: true,
                    stop_after: false,
                    playlist: None,
                    cover: None,
                    heading: "Внешний вход".into(),
                };
                let picture = renderer.frame_ui(rect, palette::bar_bg(), |ui| {
                    show(ui, &now, &mut visual);
                });
                let [w, h] = renderer.pixels(size);
                image::save_buffer(
                    dir.join(format!("{name}_{frame:03}.png")),
                    &crate::ui::raster::rgb8(&picture),
                    w as u32,
                    h as u32,
                    image::ColorType::Rgb8,
                )
                .unwrap();
            }
        }
    }

    /// A click on the cover, in a headless frame: the file info for a
    /// track, the cover large for the external input's, nothing for the
    /// external input without one.
    #[test]
    fn the_covers_click_asks_for_what_there_is() {
        let ctx = egui::Context::default();
        let texture = ctx.load_texture(
            "cover",
            egui::ColorImage::filled([4, 4], Color32::RED),
            egui::TextureOptions::LINEAR,
        );
        // egui's time only goes on, across the clicks too.
        let clock = std::cell::Cell::new(0.0f64);
        let click = |external: bool, cover: Option<egui::TextureHandle>| {
            let now = NowPlaying {
                layout: BarLayout::Full,
                visual: Visual::default(),
                status: Status::Playing,
                title: "Title",
                artist: "Artist",
                bitrate: 0,
                sample_rate: 0,
                channels: 0,
                position_ms: 0,
                duration_ms: 0,
                seekable: false,
                wandering: false,
                external,
                remaining: false,
                volume: 60,
                mute: false,
                shuffle: false,
                repeat: Repeat::Off,
                visual_enabled: false,
                visual_click: false,
                look: crate::palette::Look::default(),
                eq: false,
                enhancer: false,
                stop_after: false,
                playlist: None,
                cover,
                heading: String::new(),
            };
            let rect = Rect::from_min_size(pos2(10.0, 10.0), vec2(COVER, COVER));
            let mut cmds = Vec::new();
            for events in [
                vec![egui::Event::PointerMoved(rect.center())],
                vec![
                    egui::Event::PointerButton {
                        pos: rect.center(),
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                    egui::Event::PointerButton {
                        pos: rect.center(),
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            ] {
                clock.set(clock.get() + 0.05);
                let input = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 200.0))),
                    time: Some(clock.get()),
                    events,
                    ..Default::default()
                };
                let mut out = ctx.run_ui(input, |ui| {
                    let painter = ui.painter().clone();
                    cover_button(ui, &painter, rect, &now, &mut cmds);
                });
                out.textures_delta.clear();
            }
            cmds
        };
        assert_eq!(click(false, None), vec![BarCmd::Info]);
        assert_eq!(click(true, Some(texture)), vec![BarCmd::Cover]);
        assert_eq!(click(true, None), vec![]);
    }

    #[test]
    fn a_title_waits_then_runs_round() {
        assert_eq!(running_at(0.0, 300.0), (0.0, TITLE_PAUSE));
        assert_eq!(running_at(TITLE_PAUSE + 1.0, 300.0).0, TITLE_SPEED as f32);
        let lap = 300.0 / TITLE_SPEED;
        let (offset, still) = running_at(TITLE_PAUSE + lap + 1.0, 300.0);
        assert!((offset - TITLE_SPEED as f32).abs() < 1e-3);
        assert_eq!(still, 0.0);
    }
}
