//! Every theme on the same piece of the program, drawn into PNGs to be
//! compared: the title row, the real player bar, the lists (a stripe, the
//! pointer, the selection, the track playing), a settings card with real
//! controls and the status line.

use egui::{Align2, FontId, Pos2, Rect, Stroke, Vec2, pos2, vec2};

use super::player_bar::{self, NowPlaying};
use super::visual::{FETCH, Visualizer};
use crate::audio::analysis::music::music;
use crate::audio::vis::Heard;
use crate::palette::{self, Look, Theme};
use crate::player::Status;
use crate::player::queue::Repeat;
use crate::settings::{BarLayout, Visual};

const SIZE: Vec2 = vec2(900.0, 430.0);
const STATUS: f32 = 24.0;

/// `METALAMP_FRAMES_DIR=<folder> cargo test theme_frames -- --ignored`: a
/// PNG for each theme, `00_black.png`…, in the list's order
/// (`METALAMP_VISUAL=<name>`: that visualization in the display).
#[test]
#[ignore = "writes picture files"]
fn theme_frames() {
    let dir = std::path::PathBuf::from(
        std::env::var("METALAMP_FRAMES_DIR").expect("METALAMP_FRAMES_DIR=<folder>"),
    );
    std::fs::create_dir_all(&dir).unwrap();
    for (i, theme) in Theme::ALL.into_iter().enumerate() {
        let look = Look { theme, ..Look::default() };
        palette::set(look);
        let mut renderer = super::raster::Renderer::new(1.0);
        let mut visual = Visualizer::new();
        let shown = std::env::var("METALAMP_VISUAL").map_or(Visual::Off, |name| {
            serde_json::from_str(&format!("\"{name}\"")).expect("METALAMP_VISUAL=<the settings' name>")
        });
        play(&mut visual, shown);
        let rect = Rect::from_min_size(Pos2::ZERO, SIZE);
        let mut last = None;
        // The style and the fonts are there from the second frame.
        for _ in 0..3 {
            last = Some(renderer.frame_ui(rect, palette::panel_bg(), |ui| {
                palette::apply(ui.ctx());
                piece(ui, rect, look, shown, &mut visual);
            }));
        }
        let name = format!("{i:02}_{theme:?}.png").to_lowercase();
        let path = dir.join(name).to_string_lossy().into_owned();
        super::raster::save(&path, &[last.unwrap()], renderer.pixels(SIZE));
    }
}

/// A second of made-up music for the visualization `shown`, by the clock.
fn play(visual: &mut Visualizer, shown: Visual) {
    if shown == Visual::Off {
        return;
    }
    for frame in 1..=50 {
        let end = FETCH + 48_000 + 960 * frame;
        let sound: Vec<f32> = (end - FETCH..end).map(music).collect();
        let heard = Heard { rate: 48_000, end: end as u64 };
        visual.feed(shown, Some((&sound, heard)), None, Some(vec2(350.0, 88.0)));
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

fn piece(ui: &mut egui::Ui, rect: Rect, look: Look, shown: Visual, visual: &mut Visualizer) {
    let p = palette::current();
    let painter = ui.painter().clone();
    let text = |at: Pos2, text: &str, size: f32, colour| {
        painter.text(at, Align2::LEFT_CENTER, text, FontId::proportional(size), colour);
    };
    let line = Stroke::new(1.0, p.line);

    let title = Rect::from_min_size(rect.min, vec2(rect.width(), super::title::HEIGHT));
    super::title::ground(&painter, title);
    text(title.left_center() + vec2(34.0, 0.0), &format!("MetalAMP — {}", p.theme.label()), 13.0, p.text);

    let bar = Rect::from_min_size(
        title.left_bottom(),
        vec2(rect.width(), player_bar::height(BarLayout::Full)),
    );
    let now = NowPlaying {
        layout: BarLayout::Full,
        visual: shown,
        status: Status::Playing,
        title: "Into My Life",
        artist: "Fallen Sanctuary — Terranova",
        bitrate: 320,
        sample_rate: 44_100,
        channels: 2,
        position_ms: 83_000,
        duration_ms: 240_000,
        seekable: true,
        wandering: false,
        external: false,
        remaining: false,
        volume: 60,
        mute: false,
        shuffle: true,
        repeat: Repeat::Off,
        visual_click: true,
        look,
        eq: true,
        enhancer: false,
        stop_after: false,
        playlist: Some(true),
        cover: None,
        heading: "Into My Life".into(),
    };
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(bar));
    player_bar::show(&mut child, &now, visual);

    let status = Rect::from_min_max(pos2(rect.left(), rect.bottom() - STATUS), rect.max);
    let body = Rect::from_min_max(bar.left_bottom(), status.right_top());
    // The library's bar, the artists and the tracks.
    let tools = Rect::from_min_size(body.min, vec2(560.0, 34.0));
    painter.rect_filled(tools, 0.0, p.panel_bg);
    text(tools.left_center() + vec2(12.0, 0.0), "Album artists", 13.0, p.text);
    text(tools.left_center() + vec2(130.0, 0.0), "121 artists, 423 albums", 12.0, p.text_weak);
    let artists = Rect::from_min_max(tools.left_bottom(), pos2(body.left() + 170.0, body.bottom()));
    let tracks = Rect::from_min_max(
        pos2(artists.right() + 1.0, tools.bottom()),
        pos2(tools.right(), body.bottom()),
    );
    for (list, heads) in [(artists, "Artist"), (tracks, "Title")] {
        painter.rect_filled(list, 0.0, p.list_bg);
        let head = Rect::from_min_size(list.min, vec2(list.width(), 24.0));
        painter.rect_filled(head, 0.0, p.header_bg);
        text(head.left_center() + vec2(8.0, 0.0), heads, 12.5, p.header_text);
        for i in 0..8 {
            let row = Rect::from_min_size(
                head.left_bottom() + vec2(0.0, i as f32 * 24.0),
                vec2(list.width(), 24.0),
            )
            .intersect(list);
            if row.height() < 12.0 {
                break;
            }
            let (fill, colour, name) = match i {
                1 => (Some(p.list_stripe), p.playing, "The track playing"),
                3 => (Some(p.selected_bg), p.selected_text, "The row selected"),
                5 => (Some(p.hover), p.list_text, "Under the pointer"),
                _ => ((i % 2 == 1).then_some(p.list_stripe), p.list_text, "A row of the list"),
            };
            if let Some(fill) = fill {
                painter.rect_filled(row, 0.0, fill);
            }
            text(row.left_center() + vec2(8.0, 0.0), name, 13.0, colour);
        }
        let handle = Rect::from_min_size(
            pos2(list.right() - 8.0, head.bottom() + 6.0),
            vec2(6.0, 50.0),
        );
        painter.rect_filled(handle, 3.0, p.scroll_handle);
    }
    painter.vline(artists.right() + 0.5, body.y_range(), line);

    // The settings: the column of pages, a card.
    let pages = Rect::from_min_max(pos2(tools.right(), body.top()), pos2(tools.right() + 70.0, body.bottom()));
    painter.rect_filled(pages, 0.0, p.sidebar_bg);
    let page = Rect::from_center_size(pages.center_top() + vec2(0.0, 28.0), vec2(58.0, 26.0));
    painter.rect_filled(page, 5.0, p.selected_bg);
    text(page.left_center() + vec2(7.0, 0.0), "Sound", 12.5, p.selected_text);
    text(page.left_center() + vec2(7.0, 30.0), "Keys", 12.5, p.text);
    let settings = Rect::from_min_max(pages.right_top(), body.max).shrink2(vec2(14.0, 0.0));
    painter.rect_filled(settings.expand2(vec2(14.0, 0.0)), 0.0, p.panel_bg);
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(settings));
    super::settings::round_widgets(&mut child);
    super::settings::section(&mut child, "Settings", |ui| {
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let _ = ui.button("Button");
            let mut on = true;
            super::settings::switch(ui, &mut on);
            on = false;
            super::settings::switch(ui, &mut on);
        });
        super::settings::divider(ui);
        ui.label("Text of the card");
        ui.label(egui::RichText::new("A weak hint under it").color(p.text_weak));
        let mut on = true;
        ui.checkbox(&mut on, "A tick");
        ui.label(egui::RichText::new("An error").color(p.error));
        ui.add_space(6.0);
    });

    painter.rect_filled(status, 0.0, p.title_bg);
    painter.hline(status.x_range(), status.top(), line);
    text(status.left_center() + vec2(12.0, 0.0), "5 182 tracks, 16 days 10 hours, 52.52 GB", 12.0, p.text_weak);
}
