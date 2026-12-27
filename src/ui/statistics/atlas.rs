//! Many small covers in one texture, for the statistics' walls of them:
//! `Covers` holds 256 textures of 256 pixels, a wall of every album would
//! take thousands. A few threads read the thumbnails kept on disk (made
//! where there are none yet), cut them square and scale them down to the
//! very size they are drawn at; each fades in as it comes. All of it goes
//! with the window.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};

use egui::{Color32, ColorImage, Mesh, Pos2, Rect, TextureOptions, pos2};

use crate::library::covers::{Covers, Thumb};
use crate::library::{AlbumId, Library};

/// The threads that read the thumbnails.
const THREADS: usize = 4;
/// The covers taken into the texture a frame at most.
const A_FRAME: usize = 96;
/// How long a cover fades in, in seconds.
const FADE: f64 = 0.35;
/// The texture's side at most, in pixels.
const MOST_SIDE: usize = 4096;
/// The sides covers are kept at, in pixels.
const SIDES: [usize; 8] = [16, 24, 32, 48, 64, 96, 128, 192];

/// The side a cover drawn `px` pixels wide is kept at.
pub fn side_for(px: f32) -> usize {
    SIDES
        .into_iter()
        .find(|&s| s as f32 >= px)
        .unwrap_or(SIDES[SIDES.len() - 1])
}

/// What is known of an album's cover.
#[derive(Clone, Copy, PartialEq)]
enum Tile {
    Asked,
    None,
    /// Shown since then (egui's time).
    Since(f64),
}

pub struct Atlas {
    /// The albums, each by its tile's number.
    pub albums: Vec<AlbumId>,
    pub side: usize,
    place: HashMap<AlbumId, usize>,
    tiles: Vec<Tile>,
    columns: usize,
    size: [usize; 2],
    texture: egui::TextureHandle,
    rx: Receiver<(usize, Option<ColorImage>)>,
    /// Set when it is dropped: the threads stop.
    stop: Arc<AtomicBool>,
}

impl Drop for Atlas {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Atlas {
    /// The covers of `albums` in tiles of `side` pixels, read from `dir`;
    /// those past what a texture holds stay without one.
    pub fn new(
        ctx: &egui::Context,
        library: &Library,
        covers: &Covers,
        dir: Option<PathBuf>,
        albums: Vec<AlbumId>,
        side: usize,
    ) -> Atlas {
        let most = ctx.input(|i| i.max_texture_side).min(MOST_SIDE);
        let columns = (most / side).max(1).min(albums.len().max(1));
        let rows = albums.len().div_ceil(columns).clamp(1, (most / side).max(1));
        let held = albums.len().min(columns * rows);
        let size = [columns * side, rows * side];
        let texture = ctx.load_texture(
            "statistics covers",
            ColorImage::filled(size, Color32::TRANSPARENT),
            TextureOptions::LINEAR,
        );
        let jobs: Arc<Vec<Thumb>> = Arc::new(
            albums[..held]
                .iter()
                .map(|&a| covers.thumb(library, &library.albums[a as usize]))
                .collect(),
        );
        let (tx, rx) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let next = Arc::new(AtomicUsize::new(0));
        for _ in 0..THREADS.min(held) {
            let (jobs, stop, next) = (Arc::clone(&jobs), Arc::clone(&stop), Arc::clone(&next));
            let (tx, dir, ctx) = (tx.clone(), dir.clone(), ctx.clone());
            let spawned = std::thread::Builder::new()
                .name("statistics covers".into())
                .spawn(move || read(&jobs, &next, &stop, &tx, dir.as_deref(), side, &ctx));
            if let Err(e) = spawned {
                log::warn!("cannot start a covers' thread: {e}");
            }
        }
        let place = albums[..held]
            .iter()
            .enumerate()
            .map(|(i, &a)| (a, i))
            .collect();
        let mut tiles = vec![Tile::None; albums.len()];
        tiles[..held].fill(Tile::Asked);
        Atlas {
            albums,
            side,
            place,
            tiles,
            columns,
            size,
            texture,
            rx,
            stop,
        }
    }

    /// The covers read since taken into the texture.
    pub fn poll(&mut self, now: f64) {
        for (i, image) in self.rx.try_iter().take(A_FRAME) {
            self.tiles[i] = match image {
                Some(image) => {
                    let at = [i % self.columns * self.side, i / self.columns * self.side];
                    self.texture.set_partial(at, image, TextureOptions::LINEAR);
                    Tile::Since(now)
                }
                None => Tile::None,
            };
        }
    }

    /// Whether every cover has been read (tests).
    #[cfg(test)]
    pub fn ready(&self) -> bool {
        !self.tiles.contains(&Tile::Asked)
    }

    pub fn mesh(&self) -> Mesh {
        Mesh::with_texture(self.texture.id())
    }

    pub fn id(&self) -> egui::TextureId {
        self.texture.id()
    }

    /// Where the cover of `album` is in the texture, half a pixel in from
    /// its tile's edges (its neighbours do not show), and how far it has
    /// faded in; none without a cover (yet). Asks for another frame while
    /// it fades.
    pub fn cover(&self, ctx: &egui::Context, album: AlbumId) -> Option<(Rect, f32)> {
        let &i = self.place.get(&album)?;
        let Tile::Since(since) = self.tiles[i] else {
            return None;
        };
        let t = ((ctx.input(|i| i.time) - since) / FADE).clamp(0.0, 1.0) as f32;
        if t < 1.0 {
            ctx.request_repaint();
        }
        let [w, h] = self.size.map(|s| s as f32);
        let side = self.side as f32;
        let at = pos2((i % self.columns) as f32 * side, (i / self.columns) as f32 * side);
        let uv = |p: Pos2| pos2(p.x / w, p.y / h);
        let half = egui::Vec2::splat(0.5);
        let uv = Rect::from_min_max(
            uv(at + half),
            uv(at + egui::Vec2::splat(side) - half),
        );
        Some((uv, t * (2.0 - t)))
    }
}

/// A thread's work: the next thumbnail not taken by another, until none is
/// left or the window is closed.
fn read(
    jobs: &[Thumb],
    next: &AtomicUsize,
    stop: &AtomicBool,
    tx: &Sender<(usize, Option<ColorImage>)>,
    dir: Option<&std::path::Path>,
    side: usize,
    ctx: &egui::Context,
) {
    while !stop.load(Ordering::Relaxed) {
        let i = next.fetch_add(1, Ordering::Relaxed);
        let Some(job) = jobs.get(i) else {
            return;
        };
        let image = job.read(dir).and_then(|image| square(&image, side));
        if tx.send((i, image)).is_err() {
            return;
        }
        ctx.request_repaint();
    }
}

/// The middle square of `image` scaled to `side` pixels.
fn square(image: &ColorImage, side: usize) -> Option<ColorImage> {
    let [w, h] = image.size;
    let cut = w.min(h);
    if cut == 0 {
        return None;
    }
    let (x0, y0) = ((w - cut) / 2, (h - cut) / 2);
    let mut bytes = Vec::with_capacity(cut * cut * 4);
    for y in y0..y0 + cut {
        for c in &image.pixels[y * w + x0..y * w + x0 + cut] {
            bytes.extend_from_slice(&c.to_array());
        }
    }
    let picture = image::RgbaImage::from_raw(cut as u32, cut as u32, bytes)?;
    let small = image::imageops::resize(
        &picture,
        side as u32,
        side as u32,
        image::imageops::FilterType::CatmullRom,
    );
    Some(ColorImage::from_rgba_premultiplied([side, side], small.as_raw()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn covers_are_cut_square_and_scaled() {
        // Red at the sides, blue in the middle: only the middle stays.
        let mut image = ColorImage::filled([90, 30], Color32::RED);
        for y in 0..30 {
            image.pixels[y * 90 + 30..y * 90 + 60].fill(Color32::BLUE);
        }
        let small = square(&image, 16).unwrap();
        assert_eq!(small.size, [16, 16]);
        assert!(small.pixels.iter().all(|c| *c == Color32::BLUE));
        assert!(square(&ColorImage::filled([0, 5], Color32::RED), 16).is_none());
    }

    #[test]
    fn the_side_is_the_next_one_up() {
        assert_eq!(side_for(10.0), 16);
        assert_eq!(side_for(17.3), 24);
        assert_eq!(side_for(64.0), 64);
        assert_eq!(side_for(900.0), 192);
    }
}
