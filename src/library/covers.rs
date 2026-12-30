//! Album covers for the album grid and the player bar.
//!
//! A cover is a 256-pixel thumbnail kept as JPEG in `covers\` next to the
//! settings, named by a hash of the album and of its first file's time, so
//! a changed file gets a new one. Without a thumbnail, the picture comes
//! from the first track's tag with a picture, or else from the album's
//! folder (`folder.jpg`, `cover.jpg`, …), in the chosen priority order.
//! An album without either gets an
//! empty `.none` file, so it is not looked for again.
//!
//! One worker thread does it all, the album asked for last first: the
//! cells in sight are asked for each frame, so they come before those
//! scrolled past. The UI keeps at most [`MAX_TEXTURES`] textures, the ones
//! shown longest ago dropped first. A cover shown larger than its thumbnail
//! under the playlist is read in the size it has there ([`Sharp`]).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex};

use crate::library::{Album, Library};
use crate::settings::CoverPriority;

/// Thumbnails' longest side in pixels.
const SIDE: u32 = 256;
/// Version 2 separates the two source priorities; older caches used one policy.
const CACHE_VERSION: u8 = 2;
/// Textures kept: 256 KB each, 64 MB at most.
const MAX_TEXTURES: usize = 256;
/// A picture larger than this is not decoded (a bomb, or a scan of a
/// booklet).
const MAX_DECODED_SIDE: u32 = 8192;
const MAX_DECODED_BYTES: u64 = 256 << 20;
/// Pictures in an album's folder taken as its cover, by stem, in order.
const FOLDER_NAMES: &[&str] = &["folder", "cover", "front", "albumart", "albumartsmall"];

/// The cover of an album: its key in the cache.
pub type CoverKey = u64;

/// What the worker needs to find an album's cover.
struct Job {
    key: CoverKey,
    priority: CoverPriority,
    folder: PathBuf,
    /// The album's first track with a picture in its tag.
    tagged: Option<PathBuf>,
}

/// The album's first track with a picture in its tag.
fn tagged_of(library: &Library, album: &Album) -> Option<PathBuf> {
    album
        .tracks
        .iter()
        .map(|&t| &library.tracks[t as usize])
        .find(|t| t.has_cover)
        .map(|t| t.path.clone())
}

/// Where a cover is read from, as its thumbnail was.
pub struct Source {
    priority: CoverPriority,
    folder: PathBuf,
    tagged: Option<PathBuf>,
}

impl Source {
    /// The cover of a file the library does not hold.
    pub fn file(path: &Path, priority: CoverPriority) -> Option<Source> {
        Some(Source {
            priority,
            folder: path.parent()?.to_path_buf(),
            tagged: Some(path.to_path_buf()),
        })
    }

    /// The cover with its longer side `px` pixels, made larger too: the
    /// screen then has nothing to stretch.
    fn at(&self, px: u32) -> Option<egui::ColorImage> {
        let picture = from_sources(self.tagged.as_deref(), &self.folder, self.priority)?;
        if picture.width().max(picture.height()) == px {
            return Some(color_image(&picture));
        }
        let filter = image::imageops::FilterType::Lanczos3;
        Some(color_image(&picture.resize(px, px, filter)))
    }
}

/// A size is read for once it has stayed this long, in seconds (the
/// panel's edge dragged goes through hundreds).
const SIZE_STAYS: f64 = 0.15;

/// The cover shown large (under the playlist) in the very pixels it takes
/// on the screen: a 256-pixel thumbnail stretched to them was a blur. Read
/// on a thread of its own, the thumbnail shown meanwhile.
#[derive(Default)]
pub struct Sharp {
    /// The thumbnail and the size last read for. A thumbnail made again
    /// (another cover, a file changed) is another texture.
    asked: Option<(egui::TextureId, u32)>,
    /// The size wanted last and since when.
    wanted: (u32, f64),
    rx: Option<Receiver<Option<egui::ColorImage>>>,
    /// The cover read and the thumbnail it is of.
    texture: Option<(egui::TextureId, egui::TextureHandle)>,
}

impl Sharp {
    /// The cover whose thumbnail is `thumb`, its longer side `px` pixels,
    /// once read from `source`; the thumbnail until then. The size
    /// changed, the one of the size before meanwhile.
    pub fn of(
        &mut self,
        ctx: &egui::Context,
        thumb: egui::TextureHandle,
        px: u32,
        source: impl FnOnce() -> Option<Source>,
    ) -> egui::TextureHandle {
        let id = thumb.id();
        if let Some(rx) = &self.rx
            && let Ok(image) = rx.try_recv()
        {
            self.rx = None;
            if let (Some(image), Some((of, _))) = (image, self.asked) {
                let texture = ctx.load_texture("sharp_cover", image, egui::TextureOptions::LINEAR);
                self.texture = Some((of, texture));
            }
        }
        let now = ctx.input(|i| i.time);
        if self.wanted.0 != px {
            self.wanted = (px, now);
        }
        if px > 0 && self.asked != Some((id, px)) {
            let same_cover = self.asked.is_some_and(|(of, _)| of == id);
            let left = self.wanted.1 + SIZE_STAYS - now;
            if same_cover && left > 0.0 {
                ctx.request_repaint_after(std::time::Duration::from_secs_f64(left));
            } else {
                self.asked = Some((id, px));
                self.rx = source().and_then(|source| read_sharp(ctx, source, px));
            }
        }
        match &self.texture {
            Some((of, texture)) if *of == id => texture.clone(),
            _ => thumb,
        }
    }
}

/// `source` read at `px` pixels on a thread.
fn read_sharp(
    ctx: &egui::Context,
    source: Source,
    px: u32,
) -> Option<Receiver<Option<egui::ColorImage>>> {
    let (tx, rx) = channel();
    let wake = ctx.clone();
    let spawned = std::thread::Builder::new()
        .name("sharp cover".into())
        .spawn(move || {
            let from = source.tagged.as_deref().unwrap_or(&source.folder);
            let image = crate::guard::catch(from, || source.at(px)).flatten();
            let _ = tx.send(image);
            wake.request_repaint();
        });
    spawned.is_ok().then_some(rx)
}

struct Queue {
    jobs: Mutex<Vec<Job>>,
    ready: Condvar,
}

enum Found {
    Image(CoverKey, egui::ColorImage, Option<[egui::Color32; 3]>),
    Missing(CoverKey),
}

pub struct Covers {
    priority: CoverPriority,
    queue: Arc<Queue>,
    rx: Receiver<Found>,
    textures: HashMap<CoverKey, (egui::TextureHandle, u64)>,
    /// The covers' colours (`palette::cover_colours`), kept when their
    /// textures are dropped: a few bytes each.
    colours: HashMap<CoverKey, [egui::Color32; 3]>,
    /// Asked for and not answered yet.
    asked: HashSet<CoverKey>,
    /// Albums without a cover.
    missing: HashSet<CoverKey>,
}

/// A cover's thumbnail to be read apart from the worker, on a thread of
/// the caller's (the statistics' walls of covers).
pub struct Thumb(Job);

impl Thumb {
    /// The thumbnail kept in `dir`, made there when there is none; none
    /// for an album without a cover.
    pub fn read(&self, dir: Option<&Path>) -> Option<egui::ColorImage> {
        let source = self.0.tagged.as_deref().unwrap_or(&self.0.folder);
        crate::guard::catch(source, || cover(&self.0, dir)).flatten()
    }
}

/// Where the thumbnails are kept.
pub fn thumbs_dir() -> Option<PathBuf> {
    crate::settings::data_dir().map(|d| d.join("covers"))
}

impl Covers {
    pub fn new(ctx: &egui::Context) -> Covers {
        let queue = Arc::new(Queue {
            jobs: Mutex::new(Vec::new()),
            ready: Condvar::new(),
        });
        let (tx, rx) = channel();
        let worker = Arc::clone(&queue);
        let ctx = ctx.clone();
        let dir = thumbs_dir();
        let spawned = std::thread::Builder::new()
            .name("covers".into())
            .spawn(move || work(&worker, &tx, dir.as_deref(), &ctx));
        if let Err(e) = spawned {
            log::warn!("cannot start the covers' thread: {e}");
        }
        Covers {
            priority: CoverPriority::default(),
            queue,
            rx,
            textures: HashMap::new(),
            colours: HashMap::new(),
            asked: HashSet::new(),
            missing: HashSet::new(),
        }
    }

    /// Takes the worker's results as textures; drops those shown longest
    /// ago past the limit, but none shown in the frame before: with more
    /// covers in sight than the limit (a large screen, small covers) they
    /// would be dropped and made again every frame.
    pub fn poll(&mut self, ctx: &egui::Context) {
        let frame = ctx.cumulative_frame_nr();
        for found in self.rx.try_iter() {
            match found {
                Found::Image(key, image, colours) => {
                    self.asked.remove(&key);
                    match colours {
                        Some(c) => self.colours.insert(key, c),
                        None => self.colours.remove(&key),
                    };
                    let texture = ctx.load_texture(
                        format!("cover {key:x}"),
                        image,
                        egui::TextureOptions::LINEAR,
                    );
                    self.textures.insert(key, (texture, frame));
                }
                Found::Missing(key) => {
                    self.asked.remove(&key);
                    self.missing.insert(key);
                }
            }
        }
        if self.textures.len() > MAX_TEXTURES {
            let mut by_age: Vec<(u64, CoverKey)> =
                self.textures.iter().map(|(k, (_, f))| (*f, *k)).collect();
            by_age.sort_unstable();
            let in_sight = frame.saturating_sub(1);
            for (_, key) in by_age
                .iter()
                .take(self.textures.len() - MAX_TEXTURES)
                .take_while(|(shown, _)| *shown < in_sight)
            {
                self.textures.remove(key);
            }
        }
    }

    /// The cover of `album` if it is ready; else it is asked for (first in
    /// line) and `None` comes back until it is.
    pub fn get(
        &mut self,
        ctx: &egui::Context,
        library: &Library,
        album: &Album,
    ) -> Option<egui::TextureHandle> {
        let key = key_of(library, album, self.priority);
        if let Some((texture, shown)) = self.textures.get_mut(&key) {
            *shown = ctx.cumulative_frame_nr();
            return Some(texture.clone());
        }
        if self.missing.contains(&key) {
            return None;
        }
        let job = self.job(library, album);
        let mut jobs = self.queue.jobs.lock().unwrap_or_else(|e| e.into_inner());
        if self.asked.insert(key) {
            jobs.push(job);
        } else if let Some(i) = jobs.iter().position(|j| j.key == key) {
            // Asked again: to the front of the line (the end of the stack).
            let job = jobs.remove(i);
            jobs.push(job);
        }
        self.queue.ready.notify_one();
        None
    }

    fn job(&self, library: &Library, album: &Album) -> Job {
        Job {
            key: key_of(library, album, self.priority),
            priority: self.priority,
            folder: album.folder.clone(),
            tagged: tagged_of(library, album),
        }
    }

    /// The cover of `album`, to be read by the caller.
    pub fn thumb(&self, library: &Library, album: &Album) -> Thumb {
        Thumb(self.job(library, album))
    }

    /// Where the cover of `album` is read from.
    pub fn source(&self, library: &Library, album: &Album) -> Source {
        Source {
            priority: self.priority,
            folder: album.folder.clone(),
            tagged: tagged_of(library, album),
        }
    }

    /// The colours of the cover of `album`: `Some(None)` when it has none
    /// (or no colours: a transparent picture), `None` while not known yet
    /// (asked for by `get`).
    pub fn colours(&self, library: &Library, album: &Album) -> Option<Option<[egui::Color32; 3]>> {
        let key = key_of(library, album, self.priority);
        if let Some(c) = self.colours.get(&key) {
            Some(Some(*c))
        } else if self.missing.contains(&key) || self.textures.contains_key(&key) {
            Some(None)
        } else {
            None
        }
    }

    /// The albums without a cover asked for again (after a scan: a
    /// picture may have been put into a folder).
    pub fn look_again(&mut self) {
        self.missing.clear();
    }

    /// Different priorities have different keys, including queued work,
    /// so a late result cannot replace the newly selected source.
    pub fn set_priority(&mut self, priority: CoverPriority) {
        self.priority = priority;
    }

    /// The covers of the albums in `folder` (or in its discs' folders) made
    /// again (a `folder.jpg` was saved there): its time is newer than their
    /// thumbnails.
    pub fn look_again_in(&mut self, library: &Library, folder: &Path) {
        let there = |a: &&Album| a.folder == folder || disc_parent(&a.folder) == Some(folder);
        for album in library.albums.iter().filter(there) {
            for priority in CoverPriority::ALL {
                let key = key_of(library, album, priority);
                self.textures.remove(&key);
                self.colours.remove(&key);
                self.missing.remove(&key);
            }
        }
    }

    /// Whether `album` is known to have no cover.
    pub fn is_missing(&self, library: &Library, album: &Album) -> bool {
        self.missing
            .contains(&key_of(library, album, self.priority))
    }
}

/// Thumbnails in the cache of albums `library` no longer has (an album
/// retagged gets a new key, so its old thumbnail stays behind), deleted on
/// a thread of their own. An empty library deletes nothing: it may be one
/// not read yet.
pub fn prune(library: Arc<Library>) {
    if library.albums.is_empty() {
        return;
    }
    let Some(dir) = thumbs_dir() else {
        return;
    };
    let spawned = std::thread::Builder::new()
        .name("covers prune".into())
        .spawn(move || {
            let kept: HashSet<String> = library
                .albums
                .iter()
                .flat_map(|a| {
                    CoverPriority::ALL
                        .map(|priority| format!("{:016x}", key_of(&library, a, priority)))
                })
                .collect();
            let Ok(entries) = std::fs::read_dir(&dir) else {
                return;
            };
            let mut removed = 0;
            for entry in entries.filter_map(Result::ok) {
                let path = entry.path();
                let ours = path.extension().is_some_and(|e| e == "jpg" || e == "none");
                let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned());
                if ours
                    && let Some(stem) = stem
                    && stem.len() == 16
                    && !kept.contains(&stem)
                    && std::fs::remove_file(&path).is_ok()
                {
                    removed += 1;
                }
            }
            if removed > 0 {
                log::debug!("covers: {removed} thumbnails of albums gone deleted");
            }
        });
    if let Err(e) = spawned {
        log::warn!("cannot start pruning the covers: {e}");
    }
}

/// The album's key in the cache: the cache version and priority, its artist and title,
/// and its first file's path and time (a retagged or replaced file gets a
/// new cover).
fn key_of(library: &Library, album: &Album, priority: CoverPriority) -> CoverKey {
    let first = album.tracks.first().map(|&t| &library.tracks[t as usize]);
    let mut h = Fnv::default();
    h.write(&[CACHE_VERSION, priority as u8]);
    h.write(album.key.as_bytes());
    if let Some(t) = first {
        h.write(t.path.as_os_str().as_encoded_bytes());
        h.write(&t.mtime.to_le_bytes());
    }
    h.0
}

/// FNV-1a, 64 bits: stable between runs, unlike `DefaultHasher`'s seed.
struct Fnv(u64);

impl Default for Fnv {
    fn default() -> Self {
        Fnv(0xcbf2_9ce4_8422_2325)
    }
}

impl Fnv {
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 ^= u64::from(b);
            self.0 = self.0.wrapping_mul(0x0100_0000_01b3);
        }
    }
}

fn work(queue: &Queue, tx: &Sender<Found>, dir: Option<&Path>, ctx: &egui::Context) {
    if let Some(dir) = dir {
        let _ = std::fs::create_dir_all(dir);
    }
    loop {
        let job = {
            let mut jobs = queue.jobs.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                if let Some(job) = jobs.pop() {
                    break job;
                }
                jobs = queue.ready.wait(jobs).unwrap_or_else(|e| e.into_inner());
            }
        };
        let source = job.tagged.as_deref().unwrap_or(&job.folder);
        let found = match crate::guard::catch(source, || cover(&job, dir)).flatten() {
            Some(image) => {
                let colours = crate::palette::cover_colours(&image.pixels);
                Found::Image(job.key, image, colours)
            }
            None => Found::Missing(job.key),
        };
        if tx.send(found).is_err() {
            return;
        }
        ctx.request_repaint();
    }
}

/// The thumbnail of the job's album: from the cache, else made (and kept).
fn cover(job: &Job, dir: Option<&Path>) -> Option<egui::ColorImage> {
    let cached = dir.map(|d| d.join(format!("{:016x}.jpg", job.key)));
    let none = dir.map(|d| d.join(format!("{:016x}.none", job.key)));
    // A picture put into the folder (or one replaced) since the thumbnail
    // or the "none" was made: the folder is newer, and looked at again.
    // A disc's folder ("CD1"): its album's folder above it too, where
    // the picture may be.
    let modified = |p: &Path| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    let above = disc_parent(&job.folder);
    let folder_time = modified(&job.folder).max(above.and_then(modified));
    let current = |p: &Path| {
        std::fs::metadata(p)
            .and_then(|m| m.modified())
            .is_ok_and(|made| folder_time.is_none_or(|f| made >= f))
    };
    if let Some(path) = &cached
        && current(path)
        && let Ok(bytes) = std::fs::read(path)
        && let Some(picture) = decode(&bytes)
    {
        return Some(color_image(&picture));
    }
    // A disc's "none" made before the album's folder was looked at (or
    // since a picture came there) is not believed.
    let picture_above = || above.and_then(in_folder).is_some();
    if none.as_ref().is_some_and(|p| current(p)) && !picture_above() {
        return None;
    }
    let picture = from_sources(job.tagged.as_deref(), &job.folder, job.priority);
    let Some(picture) = picture else {
        // Known to have none only when both places could be looked at: a
        // disk not plugged in yet is looked at again next time.
        let looked = job.folder.is_dir()
            && job
                .tagged
                .as_deref()
                .is_none_or(|t| crate::library::cue::real_file(t).is_file());
        if looked && let Some(none) = none {
            let _ = std::fs::write(none, b"");
        }
        return None;
    };
    let thumb = if picture.width().max(picture.height()) > SIDE {
        picture.resize(SIDE, SIDE, image::imageops::FilterType::Triangle)
    } else {
        picture
    };
    if let Some(path) = cached {
        save_jpeg(&thumb, &path);
    }
    if let Some(none) = none {
        let _ = std::fs::remove_file(none);
    }
    Some(color_image(&thumb))
}

/// The cover of the track at `path` no larger than `side` pixels, as the
/// thumbnails find it, in the chosen source priority (the mini
/// player, which shows it larger than a thumbnail).
pub fn large(path: &Path, side: u32, priority: CoverPriority) -> Option<egui::ColorImage> {
    let picture = from_sources(Some(path), path.parent()?, priority)?;
    let picture = if picture.width().max(picture.height()) > side {
        picture.resize(side, side, image::imageops::FilterType::Triangle)
    } else {
        picture
    };
    Some(color_image(&picture))
}

/// The picture of the album of `paths`, as it is in its file: the first
/// of the tags' covers or the folder's picture, by `priority`.
pub(super) fn picture_of(paths: &[PathBuf], priority: CoverPriority) -> Option<Vec<u8>> {
    let tags = || {
        paths
            .iter()
            .find_map(|p| crate::guard::catch(p, || embedded(p)).flatten())
    };
    let folder = || std::fs::read(folder_picture(paths.first()?.parent()?)?).ok();
    match priority {
        CoverPriority::Tags => tags().or_else(folder),
        CoverPriority::Folder => folder().or_else(tags),
    }
}

/// The size in pixels of `album`'s cover, found as its thumbnail's source
/// is; none: it has none that can be read.
pub(super) fn size_of(library: &Library, album: &Album, priority: CoverPriority) -> Option<(u32, u32)> {
    let of = |bytes: Option<Vec<u8>>| super::cover_search::dimensions(&bytes?);
    let tag = || {
        let path = tagged_of(library, album)?;
        of(crate::guard::catch(&path, || embedded(&path)).flatten())
    };
    let folder = || of(std::fs::read(folder_picture(&album.folder)?).ok());
    match priority {
        CoverPriority::Tags => tag().or_else(folder),
        CoverPriority::Folder => folder().or_else(tag),
    }
}

/// The folder whose picture is the cover of all of `paths`: theirs, or the
/// album's above its discs' (`CD1`, `CD2`); none: they lie apart.
pub fn common_folder(paths: &[PathBuf]) -> Option<PathBuf> {
    let same = |of: fn(&Path) -> Option<&Path>| {
        let mut folders = paths.iter().map(|p| of(p.parent()?));
        let first = folders.next()??;
        folders.all(|f| f == Some(first)).then(|| first.to_path_buf())
    };
    same(|p| Some(p)).or_else(|| same(disc_parent))
}

/// Prefer the selected source, with the other as a fallback when it has
/// no usable picture. By default, singles sharing a folder keep their
/// own embedded covers, as shown in the file info.
fn from_sources(
    tagged: Option<&Path>,
    folder: &Path,
    priority: CoverPriority,
) -> Option<image::DynamicImage> {
    let tag_picture = || decode(&tagged.and_then(embedded)?);
    let folder_picture = || decode(&std::fs::read(folder_picture(folder)?).ok()?);
    match priority {
        CoverPriority::Tags => tag_picture().or_else(folder_picture),
        CoverPriority::Folder => folder_picture().or_else(tag_picture),
    }
}

/// A picture made ready for a tag (`for_tag`).
pub struct ForTag {
    /// As it is to be written.
    pub data: Vec<u8>,
    /// At most the preview's side, for the file info window.
    pub preview: egui::ColorImage,
    /// The picture's size in pixels, and the size written.
    pub from: (u32, u32),
    pub to: (u32, u32),
}

/// A picture chosen for a tag's cover (`bytes`, a file's), as it is to be
/// written: a JPEG or a PNG as it is, or, when a side is over `max_side`
/// (the setting; none: as it is), made that large as a JPEG; with it the
/// picture at most `preview` pixels a side, for the file info window.
pub fn for_tag(bytes: Vec<u8>, max_side: Option<u32>, preview: u32) -> Result<ForTag, String> {
    let picture = decode(&bytes).ok_or_else(|| {
        tr!(
            "not a JPEG or PNG picture, or too large",
            "это не картинка JPEG или PNG, или она слишком большая"
        )
        .to_owned()
    })?;
    let from = (picture.width(), picture.height());
    match max_side {
        Some(side) if from.0.max(from.1) > side => {
            let smaller = picture.resize(side, side, image::imageops::FilterType::Lanczos3);
            Ok(ForTag {
                data: jpeg(&smaller, TAG_QUALITY)?,
                preview: preview_of(&smaller, preview),
                from,
                to: (smaller.width(), smaller.height()),
            })
        }
        _ => Ok(ForTag {
            preview: preview_of(&picture, preview),
            data: bytes,
            from,
            to: from,
        }),
    }
}

/// The quality of a cover made smaller for a tag or saved as `folder.jpg`.
const TAG_QUALITY: u8 = 90;

/// A picture (`bytes`, a JPEG or PNG) at most `side` pixels a side, to be
/// shown; none when it cannot be decoded.
pub(crate) fn thumbnail(bytes: &[u8], side: u32) -> Option<egui::ColorImage> {
    decode(bytes).map(|picture| preview_of(&picture, side))
}

fn preview_of(picture: &image::DynamicImage, side: u32) -> egui::ColorImage {
    if picture.width().max(picture.height()) > side {
        color_image(&picture.resize(side, side, image::imageops::FilterType::Triangle))
    } else {
        color_image(picture)
    }
}

fn jpeg(picture: &image::DynamicImage, quality: u8) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality)
        .encode_image(&picture.to_rgb8())
        .map_err(|e| e.to_string())?;
    Ok(out)
}

/// A file that may be a cover by its extension (JPEG, PNG).
pub fn is_picture(path: &Path) -> bool {
    path.extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .is_some_and(|e| matches!(e.as_str(), "jpg" | "jpeg" | "png"))
}

/// Where a cover saved into `folder` goes: its `folder.jpg` (in whatever
/// case it has), and whether there is one already.
pub fn folder_jpg(folder: &Path) -> (PathBuf, bool) {
    let existing = std::fs::read_dir(folder).ok().and_then(|entries| {
        entries.filter_map(Result::ok).map(|e| e.path()).find(|p| {
            let name = p.file_name().map(|n| n.to_string_lossy().to_lowercase());
            matches!(name.as_deref(), Some("folder.jpg"))
        })
    });
    match existing {
        Some(path) => (path, true),
        None => (folder.join("folder.jpg"), false),
    }
}

/// `bytes` as `save_folder_jpg` writes them: a JPEG as it is, another
/// picture made a JPEG (the same bytes for the same picture, so that what
/// is there can be compared with what would be written).
pub fn as_folder_jpg(bytes: &[u8]) -> Result<Vec<u8>, String> {
    if let Ok(image::ImageFormat::Jpeg) = image::guess_format(bytes) {
        return Ok(bytes.to_vec());
    }
    let picture = decode(bytes).ok_or_else(|| {
        tr!(
            "the picture cannot be read",
            "картинку не удалось прочитать"
        )
        .to_owned()
    })?;
    jpeg(&picture, TAG_QUALITY)
}

/// Saves `bytes` (a tag's cover) as `folder`'s `folder.jpg`: a JPEG as
/// it is, a PNG made a JPEG. Written aside and renamed, so the folder's
/// time changes and its album's thumbnail is made again.
pub fn save_folder_jpg(folder: &Path, bytes: &[u8]) -> Result<PathBuf, String> {
    let (path, _) = folder_jpg(folder);
    save_cover_file(&path, bytes)?;
    Ok(path)
}

/// Saves `bytes` as the cover's file at `path` (`folder.jpg`, `cover.jpg`
/// …), as `save_folder_jpg` does.
pub fn save_cover_file(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let data = as_folder_jpg(bytes)?;
    let tmp = path.with_extension("jpg.tmp");
    std::fs::write(&tmp, &data)
        .and_then(|()| std::fs::rename(&tmp, path))
        .map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            e.to_string()
        })
}

pub(crate) fn color_image(picture: &image::DynamicImage) -> egui::ColorImage {
    let rgba = picture.to_rgba8();
    egui::ColorImage::from_rgba_unmultiplied(
        [rgba.width() as usize, rgba.height() as usize],
        rgba.as_raw(),
    )
}

fn save_jpeg(picture: &image::DynamicImage, path: &Path) {
    let rgb = picture.to_rgb8();
    let tmp = path.with_extension("tmp");
    let result = std::fs::File::create(&tmp)
        .map_err(image::ImageError::IoError)
        .and_then(|file| {
            let mut writer = std::io::BufWriter::new(file);
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut writer, 85).encode_image(&rgb)
        })
        .and_then(|()| std::fs::rename(&tmp, path).map_err(image::ImageError::IoError));
    if let Err(e) = result {
        log::warn!("cannot keep the cover {}: {e}", path.display());
    }
}

/// A picture in `folder` named as a cover ([`FOLDER_NAMES`]), in any case.
pub(crate) fn in_folder(folder: &Path) -> Option<PathBuf> {
    let pictures: Vec<(String, PathBuf)> = std::fs::read_dir(folder)
        .ok()?
        .filter_map(Result::ok)
        .filter_map(|e| {
            let path = e.path();
            let ext = path.extension()?.to_string_lossy().to_lowercase();
            if !matches!(ext.as_str(), "jpg" | "jpeg" | "png") {
                return None;
            }
            let stem = path.file_stem()?.to_string_lossy().to_lowercase();
            Some((stem, path))
        })
        .collect();
    FOLDER_NAMES.iter().find_map(|name| {
        pictures
            .iter()
            .find(|(stem, _)| stem == name)
            .map(|(_, p)| p.clone())
    })
}

/// The picture taken as the cover of `folder`'s tracks: one named so in
/// it, else, for a disc's folder (`CD1`, `Disc 2`), in its album's folder
/// above it, where rippers and shops put the one picture of all the
/// discs.
pub(crate) fn folder_picture(folder: &Path) -> Option<PathBuf> {
    in_folder(folder).or_else(|| in_folder(disc_parent(folder)?))
}

/// The album's folder above `folder` when `folder` is one of its discs'.
fn disc_parent(folder: &Path) -> Option<&Path> {
    let name = folder.file_name()?.to_string_lossy();
    if is_disc_folder(&name) { folder.parent() } else { None }
}

/// A disc's folder by its name: `CD1`, `CD 2`, `cd-03`, `Disc 1`, `Disk2`,
/// `Диск 1`, a title after the number (`CD1 - Live`, `Disc 2 (Bonus)`);
/// not `CDs`, `Discography` or `CD1985`-like numbers past 99.
fn is_disc_folder(name: &str) -> bool {
    let name = name.trim().to_lowercase();
    let Some(rest) = ["cd", "disc", "disk", "диск"]
        .iter()
        .find_map(|p| name.strip_prefix(p))
    else {
        return false;
    };
    let rest = rest.trim_start_matches([' ', '-', '_', '.', '#']);
    let digits = rest.chars().take_while(char::is_ascii_digit).count();
    let after = rest[digits..].chars().next();
    (1..=2).contains(&digits) && after.is_none_or(|c| !c.is_alphanumeric())
}

/// The front cover in the tag of `path` (else its first picture).
fn embedded(path: &Path) -> Option<Vec<u8>> {
    use lofty::file::TaggedFileExt;
    use lofty::picture::PictureType;
    let tagged = crate::library::tags::open(
        path,
        lofty::config::ParseOptions::new().read_properties(false),
    )
    .ok()?;
    let pictures = tagged
        .primary_tag()
        .or_else(|| tagged.first_tag())?
        .pictures();
    pictures
        .iter()
        .find(|p| p.pic_type() == PictureType::CoverFront)
        .or_else(|| pictures.first())
        .map(|p| p.data().to_vec())
}

/// A JPEG or PNG, decoded within limits.
pub(crate) fn decode(bytes: &[u8]) -> Option<image::DynamicImage> {
    let format = image::guess_format(bytes).ok()?;
    if !matches!(format, image::ImageFormat::Jpeg | image::ImageFormat::Png) {
        return None;
    }
    let mut reader = image::ImageReader::with_format(std::io::Cursor::new(bytes), format);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_DECODED_SIDE);
    limits.max_image_height = Some(MAX_DECODED_SIDE);
    limits.max_alloc = Some(MAX_DECODED_BYTES);
    reader.limits(limits);
    reader
        .decode()
        .map_err(|e| log::debug!("cannot decode a cover: {e}"))
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Read again and again until `done` (at most 5 s), as frames do.
    fn sharp_when(
        ctx: &egui::Context,
        sharp: &mut Sharp,
        thumb: &egui::TextureHandle,
        folder: &Path,
        px: u32,
        done: impl Fn(&egui::TextureHandle) -> bool,
    ) -> egui::TextureHandle {
        let start = std::time::Instant::now();
        loop {
            let shown = sharp.of(ctx, thumb.clone(), px, || {
                Some(Source {
                    priority: CoverPriority::Folder,
                    folder: folder.to_path_buf(),
                    tagged: None,
                })
            });
            if done(&shown) || start.elapsed().as_secs() >= 5 {
                return shown;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
            // The time of the frames goes on.
            let time = Some(start.elapsed().as_secs_f64());
            let mut out = ctx.run_ui(egui::RawInput { time, ..Default::default() }, |_| {});
            out.textures_delta.clear();
        }
    }

    #[test]
    fn a_large_cover_is_as_big_as_shown() {
        let dir = std::env::temp_dir().join(format!("metalamp_sharp_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let picture = image::RgbImage::from_pixel(1000, 600, image::Rgb([200, 40, 40]));
        picture.save(dir.join("folder.png")).unwrap();
        let ctx = egui::Context::default();
        let thumb = |name: &str| {
            let image = egui::ColorImage::filled([256, 154], egui::Color32::RED);
            ctx.load_texture(name, image, egui::TextureOptions::LINEAR)
        };
        let mut sharp = Sharp::default();
        let first = thumb("first");
        // Not shown: nothing read, the thumbnail as it is.
        let shown = sharp_when(&ctx, &mut sharp, &first, &dir, 0, |_| true);
        assert_eq!(shown.id(), first.id());
        assert!(sharp.asked.is_none());
        // The thumbnail at first, then the picture in the size asked for.
        let shown = sharp_when(&ctx, &mut sharp, &first, &dir, 390, |_| true);
        assert_eq!(shown.id(), first.id());
        let shown = sharp_when(&ctx, &mut sharp, &first, &dir, 390, |t| t.id() != first.id());
        assert_eq!(shown.size(), [390, 234]);
        // Another size: the one before until it is read; larger than the
        // picture too.
        let before = shown.id();
        let shown = sharp_when(&ctx, &mut sharp, &first, &dir, 1100, |t| t.id() != before);
        assert_eq!(shown.size(), [1100, 660]);
        // Another cover: its thumbnail, not the cover before.
        let second = thumb("second");
        let shown = sharp_when(&ctx, &mut sharp, &second, &dir, 1100, |_| true);
        assert_eq!(shown.id(), second.id());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn fnv_is_stable() {
        let mut h = Fnv::default();
        h.write(b"a");
        assert_eq!(h.0, 0xaf63_dc4c_8601_ec8c);
    }

    /// Singles sharing a folder keep their embedded covers, even when a
    /// folder picture and thumbnails made by the old policy are present.
    #[test]
    fn source_priority_separates_covers_and_old_thumbnails() {
        use lofty::config::WriteOptions;
        use lofty::picture::{MimeType, Picture, PictureType};
        use lofty::prelude::TagExt;
        use lofty::tag::{Tag, TagType};

        let dir =
            std::env::temp_dir().join(format!("metalamp_embedded_covers_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let cache = dir.join("cache");
        std::fs::create_dir_all(&cache).unwrap();
        let png = |rgb| {
            let picture =
                image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(8, 8, image::Rgb(rgb)));
            let mut bytes = std::io::Cursor::new(Vec::new());
            picture
                .write_to(&mut bytes, image::ImageFormat::Png)
                .unwrap();
            bytes.into_inner()
        };
        let folder = png([0, 255, 0]);
        std::fs::write(dir.join("folder.png"), &folder).unwrap();
        let mut tracks = Vec::new();
        for (name, artwork) in [
            ("red", Some(png([255, 0, 0]))),
            ("blue", Some(png([0, 0, 255]))),
            ("plain", None),
            ("broken", Some(b"not a picture".to_vec())),
        ] {
            let path = dir.join(format!("{name}.mp3"));
            let mut audio = Vec::new();
            for _ in 0..4 {
                audio.extend_from_slice(&[0xff, 0xfb, 0x90, 0x64]);
                audio.extend_from_slice(&[0; 413]);
            }
            std::fs::write(&path, audio).unwrap();
            if let Some(bytes) = &artwork {
                let mut tag = Tag::new(TagType::Id3v2);
                tag.push_picture(
                    Picture::unchecked(bytes.clone())
                        .pic_type(PictureType::CoverFront)
                        .mime_type(MimeType::Png)
                        .build(),
                );
                tag.save_to_path(&path, WriteOptions::default()).unwrap();
            }
            tracks.push(crate::library::Track {
                path,
                album: name.into(),
                has_cover: artwork.is_some(),
                ..Default::default()
            });
        }
        let library = Library::new(tracks);
        for album in &library.albums {
            let track = &library.tracks[album.tracks[0] as usize];
            let mut old_key = Fnv::default();
            old_key.write(album.key.as_bytes());
            old_key.write(track.path.as_os_str().as_encoded_bytes());
            old_key.write(&track.mtime.to_le_bytes());
            save_jpeg(
                &decode(&folder).unwrap(),
                &cache.join(format!("{:016x}.jpg", old_key.0)),
            );
            assert_ne!(
                key_of(&library, album, CoverPriority::Tags),
                key_of(&library, album, CoverPriority::Folder),
            );
            for priority in CoverPriority::ALL {
                let key = key_of(&library, album, priority);
                assert_ne!(key, old_key.0);
                let job = Job {
                    key,
                    priority,
                    folder: dir.clone(),
                    tagged: track.has_cover.then(|| track.path.clone()),
                };
                let expected = match (priority, album.title.as_str()) {
                    (CoverPriority::Tags, "red") => egui::Color32::RED,
                    (CoverPriority::Tags, "blue") => egui::Color32::BLUE,
                    _ => egui::Color32::GREEN,
                };
                let thumbnail = cover(&job, Some(&cache)).unwrap();
                assert_eq!(
                    thumbnail.pixels[0], expected,
                    "{} {priority:?}",
                    album.title
                );
                let large = large(&track.path, 400, priority).unwrap();
                assert_eq!(large.pixels, thumbnail.pixels);
                if priority == CoverPriority::Tags {
                    let details = crate::library::details::read(&track.path).unwrap();
                    assert_eq!(details.cover.unwrap().pixels, thumbnail.pixels);
                }
                assert!(cache.join(format!("{key:016x}.jpg")).is_file());
            }
            // A missing or unreadable folder picture falls back to the tag.
            if matches!(album.title.as_str(), "red" | "blue") {
                let no_folder = dir.join("no_folder");
                let embedded = from_sources(Some(&track.path), &no_folder, CoverPriority::Folder);
                assert!(embedded.is_some());
                std::fs::create_dir_all(&no_folder).unwrap();
                std::fs::write(no_folder.join("folder.jpg"), b"not a picture").unwrap();
                assert_eq!(
                    color_image(&embedded.unwrap()).pixels,
                    color_image(
                        &from_sources(Some(&track.path), &no_folder, CoverPriority::Folder)
                            .unwrap()
                    )
                    .pixels,
                );
                std::fs::remove_file(no_folder.join("folder.jpg")).unwrap();
                std::fs::remove_dir(&no_folder).unwrap();
            }
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A picture for a tag: as it is within the side, else made that large
    /// as a JPEG; not a picture, refused.
    #[test]
    fn pictures_for_tags() {
        let png = |w, h| {
            let mut out = Vec::new();
            image::DynamicImage::new_rgb8(w, h)
                .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
                .unwrap();
            out
        };
        let small = png(600, 300);
        let made = for_tag(small.clone(), Some(1000), 400).unwrap();
        assert_eq!(made.data, small);
        assert_eq!((made.from, made.to), ((600, 300), (600, 300)));
        assert_eq!(made.preview.size, [400, 200]);
        let made = for_tag(png(2000, 1000), None, 400).unwrap();
        assert_eq!(
            image::guess_format(&made.data).unwrap(),
            image::ImageFormat::Png
        );
        let made = for_tag(png(2000, 1000), Some(500), 400).unwrap();
        assert_eq!(
            image::guess_format(&made.data).unwrap(),
            image::ImageFormat::Jpeg
        );
        let decoded = decode(&made.data).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (500, 250));
        assert_eq!((made.from, made.to), ((2000, 1000), (500, 250)));
        assert_eq!(made.preview.size, [400, 200]);
        assert!(for_tag(b"GIF89a".to_vec(), None, 400).is_err());
    }

    #[test]
    fn folder_jpg_saved_in_its_case() {
        let dir = std::env::temp_dir().join(format!("metalamp_folder_jpg_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(folder_jpg(&dir), (dir.join("folder.jpg"), false));
        std::fs::write(dir.join("Folder.JPG"), b"old").unwrap();
        assert_eq!(folder_jpg(&dir), (dir.join("Folder.JPG"), true));
        let mut png = Vec::new();
        image::DynamicImage::new_rgb8(8, 8)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let saved = save_folder_jpg(&dir, &png).unwrap();
        assert_eq!(saved, dir.join("Folder.JPG"));
        let written = std::fs::read(&saved).unwrap();
        assert_eq!(
            image::guess_format(&written).unwrap(),
            image::ImageFormat::Jpeg
        );
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn folder_picture_by_name_in_any_case() {
        let dir = std::env::temp_dir().join(format!("metalamp_cover_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("Back.jpg"), b"x").unwrap();
        assert_eq!(in_folder(&dir), None);
        std::fs::write(dir.join("Folder.JPG"), b"x").unwrap();
        assert_eq!(in_folder(&dir), Some(dir.join("Folder.JPG")));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_folder_of_an_albums_files() {
        let of = |paths: &[&str]| {
            let paths: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();
            common_folder(&paths)
        };
        assert_eq!(of(&["m/a/1.mp3", "m/a/2.mp3"]), Some("m/a".into()));
        assert_eq!(of(&["m/a/CD1/1.mp3"]), Some("m/a/CD1".into()));
        assert_eq!(of(&["m/a/CD1/1.mp3", "m/a/CD2/1.mp3"]), Some("m/a".into()));
        assert_eq!(of(&["m/a/1.mp3", "m/b/1.mp3"]), None);
        assert_eq!(of(&["m/a/CD1/1.mp3", "m/b/CD1/1.mp3"]), None);
        assert_eq!(of(&[]), None);
    }

    #[test]
    fn disc_folders_by_name() {
        for name in [
            "CD1", "CD 2", "cd-03", "Disc 1", "Disk2", "DISC_1", "Диск 1", "CD1 - Live",
            "Disc 2 (Bonus)", "CD.1",
        ] {
            assert!(is_disc_folder(name), "{name}");
        }
        for name in ["CDs", "Discography", "CD", "Disc", "CD1985", "CD1a", "Album", "1 CD"] {
            assert!(!is_disc_folder(name), "{name}");
        }
    }

    #[test]
    fn a_discs_picture_from_the_albums_folder_above() {
        let dir = std::env::temp_dir().join(format!("metalamp_discs_{}", std::process::id()));
        let cd1 = dir.join("CD1");
        let other = dir.join("Extras");
        std::fs::create_dir_all(&cd1).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        assert_eq!(folder_picture(&cd1), None);
        std::fs::write(dir.join("folder.jpg"), b"x").unwrap();
        assert_eq!(folder_picture(&cd1), Some(dir.join("folder.jpg")));
        // Not for a folder that is not a disc's.
        assert_eq!(folder_picture(&other), None);
        // The disc's own picture first.
        std::fs::write(cd1.join("cover.png"), b"x").unwrap();
        assert_eq!(folder_picture(&cd1), Some(cd1.join("cover.png")));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
