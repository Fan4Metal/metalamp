//! The whole program drawn into PNGs with no window: the main window, its
//! menus, the settings' pages, the windows over it, to look at them after
//! a change of the interface.

use eframe::App as _;
use egui::{Event, Modifiers, PointerButton, Pos2, Rect, Vec2, pos2, vec2};

use super::*;
use crate::settings::{AlbumView, BarLayout};
use crate::ui::cover_search::Goes;
use crate::ui::settings::Page;

const WINDOW: Vec2 = vec2(1280.0, 800.0);

type Open = Box<dyn Fn(&mut App, &egui::Context)>;

/// One picture: the program with `change`d settings, then `open`ed on
/// something, then clicked at.
struct Shot {
    name: String,
    size: Vec2,
    change: Box<dyn Fn(&mut Settings)>,
    open: Open,
    click: Option<(Pos2, PointerButton)>,
}

fn shot(name: &str) -> Shot {
    Shot {
        name: name.to_owned(),
        size: WINDOW,
        change: Box::new(|_| {}),
        open: Box::new(|_, _| {}),
        click: None,
    }
}

impl Shot {
    fn sized(mut self, w: f32, h: f32) -> Shot {
        self.size = vec2(w, h);
        self
    }

    fn with(mut self, change: impl Fn(&mut Settings) + 'static) -> Shot {
        self.change = Box::new(change);
        self
    }

    fn open(mut self, open: impl Fn(&mut App, &egui::Context) + 'static) -> Shot {
        self.open = Box::new(open);
        self
    }

    fn click(mut self, x: f32, y: f32, button: PointerButton) -> Shot {
        self.click = Some((pos2(x, y), button));
        self
    }

    /// The heights at which a press on the right edge is some widget's,
    /// not the window's.
    fn edge_taken(&self) -> Vec<(f32, Option<Rect>)> {
        let mut taken = Vec::new();
        self.run(|size, step, ctx| {
            for y in (20..size.y as usize - 20).step_by(28) {
                let pos = pos2(size.x - 2.0, y as f32);
                let press = |pressed| Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                };
                step(vec![Event::PointerMoved(pos)]);
                step(vec![press(true)]);
                step(vec![Event::PointerMoved(pos + vec2(12.0, 0.0))]);
                let dragged = ctx.dragged_id().and_then(|id| ctx.read_response(id));
                // The window's strip is as high as the window.
                let rect = dragged.map(|r| r.rect);
                if rect.is_none_or(|r| r.height() < size.y) {
                    taken.push((pos.y, rect));
                }
                step(vec![press(false)]);
            }
        });
        taken
    }

    fn draw(&self, dir: &str) {
        self.run(|size, step, _| {
            let mut last = Vec::new();
            for _ in 0..30 {
                last = step(Vec::new());
            }
            let [w, h] = [size.x as usize, size.y as usize];
            crate::ui::raster::save(&format!("{dir}/{}.png", self.name), &[last], [w, h]);
        });
    }

    /// The program as the shot has it, handed to `then` with its size and
    /// what moves it on by a frame of the events given and draws it.
    fn run(&self, then: impl FnOnce(Vec2, &mut dyn FnMut(Vec<Event>) -> crate::ui::raster::Picture, &egui::Context)) {
        let mut settings = Settings::load();
        // Nothing that reaches out of the pictures.
        settings.check_updates = false;
        settings.lyrics_online = false;
        settings.lyrics_window = false;
        settings.mini = false;
        settings.tray = false;
        settings.tray_only = false;
        settings.volume = 0;
        settings.window_layout = WindowLayout::Library;
        if std::env::var_os("METALAMP_EN").is_some() {
            settings.language = crate::i18n::LangChoice::En;
        }
        if let Ok(name) = std::env::var("METALAMP_THEME") {
            settings.theme = palette::Theme::ALL
                .into_iter()
                .find(|t| format!("{t:?}").to_lowercase() == name)
                .expect("a theme");
        }
        (self.change)(&mut settings);
        let mut renderer = crate::ui::raster::Renderer::new(1.0);
        renderer.smooth = true;
        let ctx = renderer.ctx.clone();
        let wake = Wake::default();
        let folders = settings.library_folders.clone();
        let scan = Scan::start(folders, None, true, false, Arc::clone(&wake));
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = App::new(&cc, settings, scan, wake, Vec::new());
        let mut frame = eframe::Frame::_new_kittest();
        let rect = Rect::from_min_size(Pos2::ZERO, self.size);
        let mut step = |app: &mut App, events: Vec<Event>| {
            renderer.events = events;
            app.logic(&ctx, &mut frame);
            let picture =
                renderer.frame_ui(rect, palette::panel_bg(), |ui| app.ui(ui, &mut frame));
            // The covers' thread has its turn.
            std::thread::sleep(Duration::from_millis(5));
            picture
        };
        let start = Instant::now();
        while !app.loaded || app.scan.is_some() {
            assert!(start.elapsed() < Duration::from_secs(60), "the library");
            step(&mut app, Vec::new());
        }
        for _ in 0..12 {
            step(&mut app, Vec::new());
        }
        (self.open)(&mut app, &cc.egui_ctx);
        for _ in 0..25 {
            step(&mut app, Vec::new());
        }
        if let Some((pos, button)) = self.click {
            let press = |pressed| Event::PointerButton {
                pos,
                button,
                pressed,
                modifiers: Modifiers::NONE,
            };
            for event in [Event::PointerMoved(pos), press(true), press(false)] {
                step(&mut app, vec![event]);
            }
        }
        then(self.size, &mut |events| step(&mut app, events), &cc.egui_ctx);
        println!("{} {:?}", self.name, start.elapsed());
    }
}

fn track(app: &App) -> PathBuf {
    app.library.tracks[app.library.tracks.len() / 50].path.clone()
}

/// The tracks of `track`'s folder.
fn album(app: &App) -> Vec<PathBuf> {
    let track = track(app);
    let folder = track.parent().expect("a folder");
    let tracks = app.library.tracks.iter();
    tracks
        .filter(|t| t.path.parent() == Some(folder))
        .map(|t| t.path.clone())
        .collect()
}

fn shots() -> Vec<Shot> {
    use PointerButton::{Primary, Secondary};
    let mut all = vec![
        shot("main"),
        shot("main_table").with(|s| s.album_view = AlbumView::Table),
        shot("genres").with(|s| s.browse = crate::settings::Browse::Genres),
        shot("years").with(|s| s.browse = crate::settings::Browse::Years),
        shot("years_narrow").with(|s| {
            s.browse = crate::settings::Browse::Years;
            s.artists_width = 215.0;
        }),
        shot("years_open")
            .with(|s| s.browse = crate::settings::Browse::Years)
            .click(12.0, 290.0, Primary),
        shot("lists").with(|s| s.browse = crate::settings::Browse::Playlists),
        shot("lists_wide").with(|s| {
            s.browse = crate::settings::Browse::Playlists;
            s.artists_width = 390.0;
        }),
        shot("lists_chosen")
            .with(|s| s.browse = crate::settings::Browse::Playlists)
            .click(80.0, 257.0, Primary),
        shot("lists_menu")
            .with(|s| s.browse = crate::settings::Browse::Playlists)
            .click(80.0, 237.0, Secondary),
        shot("lists_save")
            .with(|s| s.browse = crate::settings::Browse::Playlists)
            .click(80.0, 731.0, Primary),
        shot("genres_metal").open(|a, _| {
            a.library_view.go_to_genre(&mut a.settings, "Power Metal");
        }),
        shot("genres_menu")
            .open(|a, _| {
                a.library_view.go_to_genre(&mut a.settings, "Power Metal");
            })
            .click(80.0, 304.0, Secondary),
        shot("artists_menu")
            .with(|s| s.browse = crate::settings::Browse::Artists)
            .click(80.0, 304.0, Secondary),
        shot("mix_artist").with(|s| s.browse = crate::settings::Browse::Artists).click(80.0, 304.0, Primary).open(|a, _| {
            let name = a.library.artists[a.library.artists.len() / 3].name.clone();
            a.start_mix(crate::library::mix::Source::Artist(name), None);
            a.player.stop();
        }),
        shot("mix").open(|a, _| {
            a.library_view.go_to_genre(&mut a.settings, "Power Metal");
            a.start_mix(crate::library::mix::Source::Genre("Power Metal".into()), None);
            a.player.stop();
        }),
        shot("order").open(|a, _| a.genre_order.open(None)),
        shot("order_all").sized(900.0, 560.0).open(|a, _| a.genre_order.open(Some("Amorphis"))),
        shot("order_pick")
            .open(|a, _| a.genre_order.open(None))
            .click(760.0, 236.0, Primary),
        shot("main_small").sized(900.0, 560.0),
        shot("main_classic").with(|s| s.bar_layout = BarLayout::Classic),
        shot("main_wide").with(|s| s.playlist_visible = false),
        shot("main_start").with(|s| s.library_folders.clear()),
        shot("main_playlist")
            .sized(420.0, 700.0)
            .with(|s| s.window_layout = WindowLayout::Playlist),
        shot("menu_icon").click(18.0, 14.0, Primary),
        shot("menu_title").click(600.0, 14.0, Secondary),
        shot("menu_display").click(1000.0, 80.0, Secondary),
        shot("menu_track").click(500.0, 700.0, Secondary),
        shot("menu_album").click(330.0, 280.0, Secondary),
        shot("menu_artist").click(80.0, 330.0, Secondary),
        shot("menu_playlist").click(1150.0, 300.0, Secondary),
        shot("playlist_cleared").open(|a, _| a.player.clear_playlist()),
        shot("playlist_undone").open(|a, _| {
            a.player.clear_playlist();
            a.player.undo_playlist();
        }),
        shot("eq_controls")
            .with(|s| {
                s.dsp.enhancer = false;
                s.eq_bands_open = false;
                s.eq_enhancer_open = true;
                s.dsp.eq = true;
                s.dsp.bands = crate::audio::dsp::eq::PRESETS[3].bands;
            })
            .open(|a, _| {
                a.eq_window
                    .toggle(Rect::from_min_max(pos2(470.0, 120.0), pos2(500.0, 148.0)));
            }),
        shot("eq").open(|a, _| {
            // As on a passage of music, moved a little a moment ago.
            const GAINS: [f32; 11] = [2.0, 2.5, 3.0, 5.0, 2.0, 1.0, 2.0, 1.0, 0.0, 7.0, 11.0];
            let gains = |by: f32| {
                std::array::from_fn(|i| {
                    let at = i as f32 / 3.0;
                    let (k, t) = (at as usize, at.fract());
                    let next = GAINS[(k + 1).min(10)];
                    GAINS[k] + t * (next - GAINS[k]) + by * (1.0 + (i as f32 * 0.9).sin())
                })
            };
            a.eq_window.gains.feed(&gains(3.0), None, 1000.0);
            a.eq_window.gains.feed(&gains(-1.5), None, 1000.3);
            a.eq_window.gains.feed(&gains(0.0), None, 1000.6);
            a.eq_window.gains.still = true;
            a.eq_window
                .toggle(Rect::from_min_max(pos2(470.0, 120.0), pos2(500.0, 148.0)));
        }),
        shot("eq_open")
            .with(|s| {
                s.eq_bands_open = true;
                s.dsp.eq = true;
                s.dsp.bands = crate::audio::dsp::eq::PRESETS[3].bands;
                *s.dsp.limiter_mut() = true;
            })
            .open(|a, c| {
                let now = c.input(|i| i.time);
                a.eq_window.held.feed(0.7, now);
                a.player.set_compare(true);
                a.eq_window
                    .toggle(Rect::from_min_max(pos2(470.0, 120.0), pos2(500.0, 148.0)));
            }),
        shot("start").with(|s| s.library_folders.clear()),
        shot("menu_sort").click(400.0, 195.0, Primary),
        shot("small").sized(900.0, 560.0),
        shot("eq_no_curve")
            .with(|s| {
                s.eq_curve = false;
                *s.dsp.limiter_mut() = true;
            })
            .open(|a, c| {
                let now = c.input(|i| i.time);
                a.eq_window.held.feed(0.7, now);
                a.eq_window
                    .toggle(Rect::from_min_max(pos2(470.0, 120.0), pos2(500.0, 148.0)));
            }),
        shot("eq_off")
            .with(|s| {
                s.dsp.enhancer = false;
                s.dsp.eq = false;
            })
            .open(|a, _| {
                a.eq_window
                    .toggle(Rect::from_min_max(pos2(470.0, 120.0), pos2(500.0, 148.0)));
            }),
        shot("view_editor").open(|a, _| {
            a.view_editor
                .open_new(&a.library, &a.settings.library_folders);
        }),
        shot("about").open(|a, _| a.about.toggle()),
        shot("info").open(|a, c| a.file_info.open(c, vec![track(a)], false)),
        shot("info_edit").open(|a, c| a.file_info.open(c, vec![track(a)], true)),
        shot("info_album").open(|a, c| a.file_info.open_all(c, album(a))),
        shot("info_album_edit").open(|a, c| a.file_info.open(c, album(a), true)),
        shot("prepare").open(|a, c| {
            let folder = track(a).parent().expect("a folder").to_path_buf();
            a.prepare_folder(&folder, c);
        }),
        shot("prepare_files").open(|a, c| {
            let folder = track(a).parent().expect("a folder").to_path_buf();
            a.prepare_folder(&folder, c);
            a.prepare.unfold(c, true);
        }),
        shot("prepare_small").sized(900.0, 560.0).open(|a, c| {
            let folder = track(a).parent().expect("a folder").to_path_buf();
            a.prepare_folder(&folder, c);
        }),
    ];
    // An album of one's own, with more to be changed.
    if let Some(folder) = std::env::var_os("METALAMP_ALBUM") {
        let folder = PathBuf::from(folder);
        let found = folder.clone();
        all.push(shot("prepare_album").open(move |a, c| a.prepare_folder(&folder, c)));
        for (name, wrong) in [("prepare_done", false), ("prepare_done_errors", true)] {
            let done = found.clone();
            all.push(shot(name).open(move |a, c| {
                a.prepare_folder(&done, c);
                a.prepare.wait();
                a.prepare.pretend(wrong);
                a.offer_shelf();
            }));
        }
        let small = found.clone();
        all.push(shot("prepare_done_small").sized(900.0, 560.0).open(move |a, c| {
            a.prepare_folder(&small, c);
            a.prepare.wait();
            a.prepare.pretend(false);
            a.offer_shelf();
        }));
        // With a cover as found on the internet: a square of one colour.
        all.push(shot("prepare_found").open(move |a, c| {
            a.prepare_folder(&found, c);
            a.prepare.wait();
            let mut jpeg = std::io::Cursor::new(Vec::new());
            image::RgbImage::from_pixel(900, 900, image::Rgb([90, 40, 160]))
                .write_to(&mut jpeg, image::ImageFormat::Jpeg)
                .expect("a picture");
            a.prepare.cover_found(Arc::new(jpeg.into_inner()));
        }));
    }
    // The search for a cover asks its sites (METALAMP_ONLINE=1): of a
    // well-known album, whatever the library holds.
    if std::env::var_os("METALAMP_ONLINE").is_some() {
        let look = |artist: &'static str, album: &'static str, info: bool, choose: bool| {
            move |a: &mut App, c: &egui::Context| {
                let target = crate::ui::cover_search::Target {
                    paths: self::album(a),
                    query: crate::library::cover_search::Query {
                        artist: artist.into(),
                        album: album.into(),
                    },
                    goes: if info { Goes::Info } else { Goes::Files },
                };
                a.cover_search.open(c, target, a.settings.cover_priority);
                a.cover_search.wait(c, choose);
            }
        };
        let queue = |a: &mut App, c: &egui::Context| {
            let (priority, side) = (a.settings.cover_priority, a.settings.cover_small_side);
            a.cover_search.open_queue(c, &a.library, priority);
            let query = crate::library::cover_search::Query {
                artist: "Metallica".into(),
                album: "Master of Puppets".into(),
            };
            a.cover_search.wait_queue(c, side, query);
        };
        all.extend([
            shot("cover").open(look("Metallica", "Master of Puppets", false, true)),
            shot("cover_small")
                .sized(900.0, 560.0)
                .with(|s| s.cover_search_folder = true)
                .open(look("Кино", "Группа крови", false, true)),
            shot("cover_compare_new").open(move |a, c| {
                look("Metallica", "Master of Puppets", false, true)(a, c);
                a.cover_search.compare(false);
            }),
            shot("cover_compare_now").sized(900.0, 560.0).open(move |a, c| {
                look("Metallica", "Master of Puppets", false, true)(a, c);
                a.cover_search.compare(true);
            }),
            shot("cover_info").open(look("Metallica", "Master of Puppets", true, false)),
            shot("cover_none").open(look("Zzqqxxyyzz", "Qqzzyyxx", false, false)),
            shot("covers_queue").open(queue),
            shot("covers_queue_small").sized(900.0, 560.0).open(queue),
            shot("cover_narrow")
                .sized(420.0, 700.0)
                .with(|s| s.window_layout = WindowLayout::Playlist)
                .open(look("Opeth", "Damnation", false, true)),
        ]);
    }
    for page in Page::ALL {
        for n in 0..6 {
            let name = format!("settings_{page:?}_{n}").to_lowercase();
            all.push(shot(&name).sized(1000.0, 760.0).open(move |a, _| {
                a.settings_dialog.open_at(page);
                a.settings_dialog.scroll_page(450.0 * n as f32);
            }));
        }
    }
    all
}

/// `METALAMP_DATA=<a copy of the settings' folder> METALAMP_FRAMES_DIR=<folder>
/// cargo test program_frames -- --ignored`: `METALAMP_ONLY=<name>,…` those
/// whose names begin so, `METALAMP_THEME=<a theme>`, `METALAMP_EN=1`.
/// With no playlist the library reaches the window's right edge, which
/// still resizes it, all the way down, over the covers and the table.
#[test]
#[ignore = "needs a copy of the settings' folder"]
fn the_librarys_right_edge_resizes() {
    std::env::var("METALAMP_DATA").expect("METALAMP_DATA=<a copy of the settings' folder>");
    for view in [AlbumView::Grid, AlbumView::Table] {
        let taken = shot("edge")
            .with(move |s| {
                s.playlist_visible = false;
                s.album_view = view;
            })
            .edge_taken();
        assert!(taken.is_empty(), "{view:?}: {taken:?}");
    }
}

#[test]
#[ignore = "writes picture files"]
fn program_frames() {
    let var = |name: &str| std::env::var(name);
    let dir = var("METALAMP_FRAMES_DIR").expect("METALAMP_FRAMES_DIR=<folder>");
    // Never the user's own: the program saves into it.
    var("METALAMP_DATA").expect("METALAMP_DATA=<a copy of the settings' folder>");
    std::fs::create_dir_all(&dir).unwrap();
    let only = var("METALAMP_ONLY").unwrap_or_default();
    for shot in shots() {
        if only.split(',').any(|o| shot.name.starts_with(o)) {
            shot.draw(&dir);
        }
    }
}
