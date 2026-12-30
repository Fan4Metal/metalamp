//! An album's cover looked for on the internet, only when asked: iTunes'
//! and Deezer's album searches, which take no key. Neither makes a picture
//! larger than it has it: asked for a side past its own, each gives its
//! original (iTunes up to 3000 pixels, Deezer up to 1900), so the size
//! shown is the picture's.
//!
//! [`Search`]: a thread for each site, so that a slow one holds up nothing;
//! its answer sorted by how it fits what was asked ([`fit`]: a site's first
//! is often another album of the artist, or of anyone), then the previews
//! and the originals' sizes (only the head of each file is received, a few
//! dozen KB), a few at a time. Dropped, it stops at the next piece of data.
//! [`download`]: the picture chosen. [`save`]: into the tags and the folder.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};

use serde::Deserialize;

use super::edit::{self, CoverChange, WriteTags};
use super::lyrics::{agent, query_string, without_tail};

/// Resolving, connecting, sending and receiving each give up after this.
const TIMEOUT_MS: i32 = 10_000;
const MAX_ANSWER: usize = 4 << 20;
const MAX_PREVIEW: usize = 4 << 20;
const MAX_PICTURE: usize = 64 << 20;
/// Albums asked of a site.
const LIMIT: &str = "25";
/// Previews (and sizes) of a site received at once.
const AT_ONCE: usize = 4;
/// The largest side of a preview kept, in pixels.
const PREVIEW: u32 = 400;
/// A picture's size is looked for in this much of its file, and given up
/// past the second (a colour profile or a thumbnail may come before it).
const HEAD: usize = 16 << 10;
const HEAD_MOST: usize = 512 << 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Site {
    ITunes,
    Deezer,
}

impl Site {
    pub const ALL: [Site; 2] = [Site::ITunes, Site::Deezer];

    pub fn name(self) -> &'static str {
        match self {
            Site::ITunes => "iTunes",
            Site::Deezer => "Deezer",
        }
    }
}

/// What is looked for.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Query {
    pub artist: String,
    pub album: String,
}

impl Query {
    pub fn is_empty(&self) -> bool {
        words(&self.artist).is_empty() && words(&self.album).is_empty()
    }

    /// The artist to ask for: none of a compilation, whose sites' names
    /// for it are all different.
    fn known_artist(&self) -> &str {
        let artist = self.artist.trim();
        let various = ["various artists", "various", "va", "v.a.", "разные исполнители", "сборник"];
        if various.contains(&artist.to_lowercase().as_str()) { "" } else { artist }
    }

    /// The words sent: the album without its bracketed tail ("(Remastered)",
    /// "[Disc 1]"), which a site may not have.
    fn term(&self) -> String {
        let term = format!("{} {}", self.known_artist(), without_tail(self.album.trim()));
        term.trim().to_owned()
    }
}

/// An album found, with its cover's addresses.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub artist: String,
    pub album: String,
    /// 0: the site does not say.
    pub year: u16,
    /// The very album asked for, as far as the names tell.
    pub same: bool,
    /// How near the names are, to sort by.
    pub near: f32,
    preview: String,
    /// The original, and what to ask for when it is refused.
    full: Vec<String>,
}

#[cfg(test)]
impl Found {
    /// One of this name, for the tests.
    pub fn of(album: &str) -> Found {
        Found {
            artist: "Someone".into(),
            album: album.into(),
            year: 2001,
            same: false,
            near: 0.0,
            preview: String::new(),
            full: Vec::new(),
        }
    }
}

/// What a search tells as it goes; a found album is known by its site and
/// its place in the site's answer. The channel closes when all came.
pub enum Msg {
    Answer(Site, Result<Vec<Found>, String>),
    /// None: it could not be received.
    Preview(Site, usize, Option<egui::ColorImage>),
    Size(Site, usize, (u32, u32)),
}

pub struct Search {
    rx: Receiver<Msg>,
    stop: Arc<AtomicBool>,
}

impl Drop for Search {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Search {
    pub fn start(ctx: &egui::Context, query: &Query) -> Search {
        let (tx, rx) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        for site in Site::ALL {
            let tell = Tell {
                tx: tx.clone(),
                ctx: ctx.clone(),
                stop: Arc::clone(&stop),
            };
            let query = query.clone();
            let spawned = std::thread::Builder::new()
                .name("cover search".into())
                .spawn(move || ask(site, &query, &tell));
            if let Err(e) = spawned {
                let _ = tx.send(Msg::Answer(site, Err(e.to_string())));
            }
        }
        Search { rx, stop }
    }

    pub fn poll(&self) -> impl Iterator<Item = Msg> + '_ {
        self.rx.try_iter()
    }

    /// The next of its messages waited for; none: all came.
    #[cfg(test)]
    pub fn wait(&self) -> Option<Msg> {
        use std::sync::mpsc::RecvTimeoutError;
        match self.rx.recv_timeout(std::time::Duration::from_secs(50)) {
            Ok(msg) => Some(msg),
            Err(RecvTimeoutError::Disconnected) => None,
            Err(RecvTimeoutError::Timeout) => panic!("no answer"),
        }
    }
}

/// A search's way to the window, for its threads.
#[derive(Clone)]
struct Tell {
    tx: Sender<Msg>,
    ctx: egui::Context,
    stop: Arc<AtomicBool>,
}

impl Tell {
    fn send(&self, msg: Msg) {
        if self.tx.send(msg).is_ok() {
            self.ctx.request_repaint();
        }
    }

    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }
}

fn ask(site: Site, query: &Query, tell: &Tell) {
    let answer = albums(site, query, &tell.stop);
    if tell.stopped() {
        return;
    }
    if let Err(e) = &answer {
        log::warn!("cover search: {}: {e}", site.name());
    }
    let found = answer.as_ref().cloned().unwrap_or_default();
    tell.send(Msg::Answer(site, answer));
    // The previews first: they are what is looked at.
    each(&found, tell, |i, f| {
        let image = get(&f.preview, MAX_PREVIEW, &tell.stop)
            .and_then(|bytes| {
                crate::guard::catch(Path::new("cover"), || super::covers::thumbnail(&bytes, PREVIEW))
                    .flatten()
                    .ok_or_else(|| "not a picture".into())
            })
            .map_err(|e| log::debug!("cover search: {}: {e}", f.preview))
            .ok();
        if !tell.stopped() {
            tell.send(Msg::Preview(site, i, image));
        }
    });
    each(&found, tell, |i, f| {
        let size = f.full.iter().find_map(|url| size_of(url, &tell.stop));
        if let Some(size) = size.filter(|_| !tell.stopped()) {
            tell.send(Msg::Size(site, i, size));
        }
    });
}

/// `work` on each of `found`, in their order, [`AT_ONCE`] at a time.
fn each(found: &[Found], tell: &Tell, work: impl Fn(usize, &Found) + Sync) {
    let next = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..AT_ONCE.min(found.len()) {
            scope.spawn(|| {
                while !tell.stopped() {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(f) = found.get(i) else { break };
                    work(i, f);
                }
            });
        }
    });
}

/// The site's albums for `query`, the nearest first.
fn albums(site: Site, query: &Query, stop: &AtomicBool) -> Result<Vec<Found>, String> {
    let term = query.term();
    let url = match site {
        Site::ITunes => format!(
            "https://itunes.apple.com/search?{}",
            query_string(&[
                ("term", &term),
                ("entity", "album"),
                ("limit", LIMIT),
                ("country", store(&term)),
            ])
        ),
        Site::Deezer => format!(
            "https://api.deezer.com/search/album?{}",
            query_string(&[("q", &term), ("limit", LIMIT)])
        ),
    };
    let bytes = get(&url, MAX_ANSWER, stop)?;
    let found = match site {
        Site::ITunes => itunes(&bytes)?,
        Site::Deezer => deezer(&bytes)?,
    };
    Ok(sorted(found, query))
}

/// iTunes' store to ask: Russia's for a name in Cyrillic (it has albums the
/// others lack, and the names as they are written), else the default one.
fn store(term: &str) -> &'static str {
    if term.chars().any(is_cyrillic) { "RU" } else { "US" }
}

fn is_cyrillic(c: char) -> bool {
    ('\u{0400}'..='\u{04FF}').contains(&c)
}

fn itunes(bytes: &[u8]) -> Result<Vec<Found>, String> {
    #[derive(Deserialize)]
    struct Answer {
        #[serde(default)]
        results: Vec<Item>,
    }
    #[derive(Deserialize, Default)]
    #[serde(default, rename_all = "camelCase")]
    struct Item {
        artist_name: String,
        collection_name: String,
        artwork_url100: String,
        release_date: String,
    }
    let answer: Answer = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
    let found = answer.results.into_iter().filter_map(|item| {
        // ".../100x100bb.jpg": the size asked for is the file's name.
        let base = item.artwork_url100.strip_suffix("100x100bb.jpg")?;
        Some(Found {
            year: item.release_date.get(..4).and_then(|y| y.parse().ok()).unwrap_or(0),
            artist: item.artist_name,
            album: item.collection_name,
            same: false,
            near: 0.0,
            preview: format!("{base}400x400bb.jpg"),
            full: vec![format!("{base}5000x5000bb.jpg")],
        })
    });
    Ok(found.collect())
}

fn deezer(bytes: &[u8]) -> Result<Vec<Found>, String> {
    #[derive(Deserialize)]
    struct Answer {
        #[serde(default)]
        data: Vec<Item>,
        error: Option<Failure>,
    }
    #[derive(Deserialize, Default)]
    #[serde(default)]
    struct Failure {
        message: String,
    }
    #[derive(Deserialize, Default)]
    #[serde(default)]
    struct Item {
        title: String,
        artist: Artist,
        // Null for an album without a cover.
        cover_big: Option<String>,
        cover_xl: Option<String>,
    }
    #[derive(Deserialize, Default)]
    #[serde(default)]
    struct Artist {
        name: String,
    }
    let answer: Answer = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
    if let Some(e) = answer.error {
        return Err(e.message);
    }
    let found = answer.data.into_iter().filter_map(|item| {
        let xl = item.cover_xl.filter(|u| !u.is_empty())?;
        // Past 1900 it refuses.
        let largest = xl.replacen("/1000x1000-", "/1900x1900-", 1);
        let mut full = vec![largest];
        if full[0] != xl {
            full.push(xl.clone());
        }
        Some(Found {
            artist: item.artist.name,
            album: item.title,
            year: 0,
            same: false,
            near: 0.0,
            preview: item.cover_big.filter(|u| !u.is_empty()).unwrap_or(xl),
            full,
        })
    });
    Ok(found.collect())
}

/// Those that fit what was asked for, the nearest first, a picture once.
fn sorted(found: Vec<Found>, query: &Query) -> Vec<Found> {
    let mut out: Vec<Found> = Vec::new();
    for mut f in found {
        let Some((same, near)) = fit(query, &f) else { continue };
        if out.iter().any(|o| o.full == f.full) {
            continue;
        }
        (f.same, f.near) = (same, near);
        out.push(f);
    }
    // Stable: equals stay as the site has them.
    out.sort_by(|a, b| b.same.cmp(&a.same).then(b.near.total_cmp(&a.near)));
    out
}

/// Whether `found` is the album asked for, and how near it is; none when it
/// has nothing to do with it.
fn fit(query: &Query, found: &Found) -> Option<(bool, f32)> {
    let (artist, album) = (query.known_artist(), query.album.trim());
    let of_artist = if artist.is_empty() || other_script(artist, &found.artist) {
        None
    } else {
        Some(likeness(&words(artist), &words(&found.artist)))
    };
    if words(album).is_empty() {
        // All of an artist's albums.
        let near = of_artist?;
        return (near >= 0.5).then_some((near >= 0.8, near));
    }
    let of_album = likeness(&words(without_tail(album)), &words(without_tail(&found.album)));
    let near = of_album * 2.0 + of_artist.unwrap_or(0.5);
    let same = of_album >= 0.8 && of_artist.is_none_or(|a| a >= 0.5);
    let any = of_album >= 0.7 || of_artist.is_some_and(|a| a >= 0.5);
    any.then_some((same, near))
}

/// One name in Cyrillic, the other not ("Ария", "Aria"): they cannot be
/// compared.
fn other_script(a: &str, b: &str) -> bool {
    a.chars().any(is_cyrillic) != b.chars().any(is_cyrillic)
}

/// How alike two names are by their words, 0 to 1: the words both have;
/// one that has all of the other's and more ("Powerslave - 2015 Remaster")
/// at least 0.8.
fn likeness(a: &[String], b: &[String]) -> f32 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let mut left = b.to_vec();
    let mut both = 0;
    for w in a {
        if let Some(i) = left.iter().position(|x| x == w) {
            left.swap_remove(i);
            both += 1;
        }
    }
    let share = 2.0 * both as f32 / (a.len() + b.len()) as f32;
    if both == a.len() { share.max(0.8) } else { share }
}

/// A name's words in lower case, without accents and the words that are
/// written or left out at will.
fn words(name: &str) -> Vec<String> {
    let folded: String = name
        .to_lowercase()
        .chars()
        .filter(|c| !matches!(c, '\'' | '’' | '`' | '\u{0300}'..='\u{036F}'))
        .map(fold)
        .collect();
    folded
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty() && !matches!(*w, "the" | "and"))
        .map(str::to_owned)
        .collect()
}

/// The letter without its accent (Motörhead, Motorhead).
fn fold(c: char) -> char {
    match c {
        'à'..='å' | 'ā' | 'ă' | 'ą' => 'a',
        'ç' | 'ć' | 'č' => 'c',
        'ď' | 'đ' | 'ð' => 'd',
        'è'..='ë' | 'ē' | 'ė' | 'ę' | 'ě' => 'e',
        'ğ' => 'g',
        'ì'..='ï' | 'ī' | 'į' | 'ı' => 'i',
        'ł' => 'l',
        'ñ' | 'ń' | 'ň' => 'n',
        'ò'..='ö' | 'ø' | 'ō' | 'ő' => 'o',
        'ř' => 'r',
        'ś' | 'š' | 'ş' => 's',
        'ť' | 'ţ' => 't',
        'ù'..='ü' | 'ū' | 'ů' | 'ű' => 'u',
        'ý' | 'ÿ' => 'y',
        'ź' | 'ż' | 'ž' => 'z',
        'ё' => 'е',
        c => c,
    }
}

/// `https://host/path` as its host and path.
fn split(url: &str) -> Result<(&str, &str), String> {
    let rest = url.strip_prefix("https://").ok_or("not an https address")?;
    let slash = rest.find('/').ok_or("an address without a path")?;
    Ok(rest.split_at(slash))
}

/// The answer at `url`, whole.
fn get(url: &str, limit: usize, stop: &AtomicBool) -> Result<Vec<u8>, String> {
    let (host, path) = split(url)?;
    let mut body = Vec::new();
    let status = crate::win::https_stream(host, path, &agent(), "", TIMEOUT_MS, |chunk| {
        if stop.load(Ordering::Relaxed) {
            return Err("stopped".into());
        }
        body.extend_from_slice(chunk);
        if body.len() > limit {
            return Err(format!("the answer is larger than {limit} bytes"));
        }
        Ok(())
    })?;
    match status {
        200 => Ok(body),
        _ => Err(format!("HTTP {status}")),
    }
}

/// The size of the picture at `url`, from the head of its file; the rest is
/// not received.
fn size_of(url: &str, stop: &AtomicBool) -> Option<(u32, u32)> {
    let (host, path) = split(url).ok()?;
    let (mut head, mut looked, mut size) = (Vec::new(), 0, None);
    let _ = crate::win::https_stream(host, path, &agent(), "", TIMEOUT_MS, |chunk| {
        head.extend_from_slice(chunk);
        if head.len() >= (2 * looked).max(HEAD) {
            looked = head.len();
            size = dimensions(&head);
        }
        if size.is_some() || head.len() > HEAD_MOST || stop.load(Ordering::Relaxed) {
            return Err("enough".into());
        }
        Ok(())
    });
    // A file smaller than a head.
    size.or_else(|| dimensions(&head))
}

/// A picture's size by its header; `bytes` may be the file's beginning.
pub(super) fn dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    crate::guard::catch(Path::new("cover"), || {
        image::ImageReader::new(std::io::Cursor::new(bytes))
            .with_guessed_format()
            .ok()?
            .into_dimensions()
            .ok()
    })
    .flatten()
}

/// A picture received or read: as it is, and as the window shows it large.
pub struct Shown {
    pub bytes: Arc<Vec<u8>>,
    pub image: egui::ColorImage,
    pub size: (u32, u32),
}

/// `bytes`, a JPEG's or PNG's, at most `side` pixels a side.
fn shown(bytes: Vec<u8>, side: u32) -> Option<Shown> {
    crate::guard::catch(Path::new("cover"), || {
        let picture = super::covers::decode(&bytes)?;
        let size = (picture.width(), picture.height());
        let picture = if size.0.max(size.1) > side {
            picture.resize(side, side, image::imageops::FilterType::Triangle)
        } else {
            picture
        };
        Some(Shown {
            image: super::covers::color_image(&picture),
            bytes: Arc::new(bytes),
            size,
        })
    })
    .flatten()
}

/// `work` on a thread of its own, its answer woken for.
fn spawn<T: Send + 'static>(ctx: &egui::Context, work: impl FnOnce() -> T + Send + 'static) -> Receiver<T> {
    let (tx, rx) = channel();
    let ctx = ctx.clone();
    let spawned = std::thread::Builder::new().name("cover".into()).spawn(move || {
        let _ = tx.send(work());
        ctx.request_repaint();
    });
    if let Err(e) = spawned {
        log::warn!("no cover thread: {e}");
    }
    rx
}

/// The original of `found` received, shown at most `side` pixels a side.
pub fn download(ctx: &egui::Context, found: &Found, side: u32) -> Receiver<Result<Shown, String>> {
    let urls = found.full.clone();
    spawn(ctx, move || {
        let never = AtomicBool::new(false);
        let mut failed = String::new();
        for url in &urls {
            match get(url, MAX_PICTURE, &never) {
                Ok(bytes) => match shown(bytes, side) {
                    Some(shown) => return Ok(shown),
                    None => failed = "not a JPEG or PNG picture".into(),
                },
                Err(e) => failed = e,
            }
            log::warn!("cover search: {url}: {failed}");
        }
        Err(failed)
    })
}

/// The cover the files have now, as the library finds it (none: they have
/// none).
pub fn current(
    ctx: &egui::Context,
    paths: Vec<PathBuf>,
    priority: crate::settings::CoverPriority,
    side: u32,
) -> Receiver<Option<Shown>> {
    spawn(ctx, move || {
        let bytes = super::covers::picture_of(&paths, priority)?;
        shown(bytes, side)
    })
}

/// A cover to be saved: where to.
pub struct Job {
    /// The files whose tags it goes into; none: not into tags.
    pub paths: Vec<PathBuf>,
    /// The folder whose `folder.jpg` it becomes.
    pub folder: Option<PathBuf>,
    pub bytes: Arc<Vec<u8>>,
    /// The largest side in the tags; none: as it is.
    pub side: Option<u32>,
    pub how: WriteTags,
}

#[derive(Default)]
pub struct Saved {
    /// Files whose tags were written.
    pub written: usize,
    /// The folder whose picture was.
    pub folder: Option<PathBuf>,
    pub errors: Vec<String>,
}

/// Saves the cover: into the tags no larger than `side`, into the folder as
/// it is. The player lets go of each file while it is written; `done`
/// counts them.
pub fn save(job: &Job, releaser: Option<&crate::audio::Releaser>, done: &AtomicUsize) -> Saved {
    let mut saved = Saved::default();
    if !job.paths.is_empty() {
        let made = crate::guard::catch(Path::new("cover"), || {
            super::covers::for_tag(job.bytes.to_vec(), job.side, 1)
        })
        .unwrap_or_else(|| Err(tr!("the picture cannot be read", "картинку не удалось прочитать").into()));
        match made {
            Ok(made) => {
                let changes = edit::Changes {
                    cover: Some(CoverChange::Set(Arc::new(made.data))),
                    ..Default::default()
                };
                for path in &job.paths {
                    // One file at a time: the ring covers a second.
                    let held = releaser.and_then(|r| r.hold(vec![path.clone()]));
                    let result = crate::guard::catch(path, || edit::write(path, &changes, job.how))
                        .unwrap_or_else(|| Err(tr!("cannot be written", "не удалось записать").into()));
                    drop(held);
                    match result {
                        Ok(()) => saved.written += 1,
                        Err(e) => {
                            let name = path.file_name().unwrap_or_default().to_string_lossy();
                            saved.errors.push(format!("{name}: {e}"));
                        }
                    }
                    done.fetch_add(1, Ordering::Relaxed);
                }
            }
            Err(e) => saved.errors.push(e),
        }
    }
    if let Some(folder) = &job.folder {
        match super::covers::save_folder_jpg(folder, &job.bytes) {
            Ok(_) => saved.folder = Some(folder.clone()),
            Err(e) => saved.errors.push(format!("folder.jpg: {e}")),
        }
    }
    saved
}

#[cfg(test)]
mod tests {
    use super::*;

    fn query(artist: &str, album: &str) -> Query {
        Query {
            artist: artist.into(),
            album: album.into(),
        }
    }

    fn found(artist: &str, album: &str) -> Found {
        Found {
            artist: artist.into(),
            album: album.into(),
            year: 0,
            same: false,
            near: 0.0,
            preview: String::new(),
            full: vec![format!("{artist}/{album}")],
        }
    }

    #[test]
    fn answers_are_read() {
        let of_itunes = br#"{"resultCount":2,"results":[
            {"artistName":"Opeth","collectionName":"Blackwater Park","releaseDate":"2001-02-27T00:00:00Z",
             "artworkUrl100":"https://is1-ssl.mzstatic.com/image/thumb/a.jpg/100x100bb.jpg"},
            {"artistName":"No picture","collectionName":"At all"}]}"#;
        let all = itunes(of_itunes).unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!((all[0].album.as_str(), all[0].year), ("Blackwater Park", 2001));
        assert_eq!(all[0].full, ["https://is1-ssl.mzstatic.com/image/thumb/a.jpg/5000x5000bb.jpg"]);
        assert_eq!(all[0].preview, "https://is1-ssl.mzstatic.com/image/thumb/a.jpg/400x400bb.jpg");

        let of_deezer = br#"{"data":[
            {"title":"Felt","artist":{"name":"Nils Frahm"},"cover_big":"https://c.net/x/500x500-000000-80-0-0.jpg",
             "cover_xl":"https://c.net/x/1000x1000-000000-80-0-0.jpg"},
            {"title":"No picture","artist":{"name":"X"},"cover_big":null,"cover_xl":null}],"total":2}"#;
        let all = deezer(of_deezer).unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(
            all[0].full,
            [
                "https://c.net/x/1900x1900-000000-80-0-0.jpg",
                "https://c.net/x/1000x1000-000000-80-0-0.jpg"
            ]
        );
        assert!(deezer(br#"{"data":[],"total":0}"#).unwrap().is_empty());
        let error = br#"{"error":{"type":"QuotaException","message":"Quota limit exceeded","code":4}}"#;
        assert_eq!(deezer(error).unwrap_err(), "Quota limit exceeded");
        assert!(itunes(b"<html>").is_err());
    }

    #[test]
    fn the_album_asked_for_comes_first() {
        // As iTunes answered.
        let all = vec![
            found("Metallica", "Ride the Lightning (Remastered)"),
            found("Metallica", "Master of Puppets (Remastered)"),
            found("Dream Theater", "Master of Puppets"),
            found("TOOL", "Lateralus"),
            found("Metallica", "Master of Puppets (Remastered)"),
        ];
        let all = sorted(all, &query("Metallica", "Master Of Puppets"));
        let names: Vec<_> = all.iter().map(|f| (f.artist.as_str(), f.album.as_str(), f.same)).collect();
        assert_eq!(
            names,
            [
                ("Metallica", "Master of Puppets (Remastered)", true),
                ("Dream Theater", "Master of Puppets", false),
                ("Metallica", "Ride the Lightning (Remastered)", false),
            ]
        );
    }

    #[test]
    fn names_written_otherwise_are_the_same() {
        let same = |artist: &str, album: &str, by: &str, title: &str| {
            fit(&query(artist, album), &found(by, title)).is_some_and(|(same, _)| same)
        };
        assert!(same("Ария", "Герой асфальта", "Aria", "Герой асфальта"));
        assert!(same("Motörhead", "Ace of Spades", "Motorhead", "Ace Of Spades (Expanded)"));
        assert!(same("Iron Maiden", "Powerslave [Disc 1]", "Iron Maiden", "Powerslave - 2015 Remaster"));
        assert!(same("Various Artists", "Nativity in Black", "Разные", "Nativity In Black"));
        assert!(same("Simon & Garfunkel", "Bookends", "Simon and Garfunkel", "Bookends"));
        assert!(!same("Summoning", "Stronghold", "Minecraft", "Dungeons II"));
        assert!(!same("Summoning", "Stronghold", "Someone", "Stronghold"));
        // Without an album: the artist's albums.
        assert!(same("Opeth", "", "Opeth", "Damnation"));
        assert_eq!(fit(&query("Opeth", ""), &found("Agalloch", "The Mantle")), None);
    }

    #[test]
    fn what_is_asked() {
        assert_eq!(query("Opeth", "Damnation (Remastered) [Live]").term(), "Opeth Damnation");
        assert_eq!(query("Various Artists", "Nativity in Black").term(), "Nativity in Black");
        assert!(query(" ", "?!").is_empty());
        assert_eq!(store("Кино Группа крови"), "RU");
        assert_eq!(store("Opeth Damnation"), "US");
        assert_eq!(split("https://a.b/c/d?e=/f"), Ok(("a.b", "/c/d?e=/f")));
        assert!(split("http://a.b/c").is_err());
        assert!(split("https://a.b").is_err());
    }

    fn jpeg(side: u32) -> Vec<u8> {
        // Noise, so that the file is larger than its head.
        let mut n = 1u32;
        let picture = image::RgbImage::from_fn(side, side, |_, _| {
            n = n.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            image::Rgb([(n >> 24) as u8, (n >> 16) as u8, (n >> 8) as u8])
        });
        let mut bytes = std::io::Cursor::new(Vec::new());
        image::DynamicImage::from(picture)
            .write_to(&mut bytes, image::ImageFormat::Jpeg)
            .unwrap();
        bytes.into_inner()
    }

    #[test]
    fn the_size_is_told_by_the_head() {
        let whole = jpeg(400);
        assert!(whole.len() > 2 * HEAD);
        assert_eq!(dimensions(&whole[..HEAD]), Some((400, 400)));
        assert_eq!(dimensions(&whole[..100]), None);
        assert_eq!(dimensions(b"not a picture"), None);
    }

    #[test]
    fn saved_into_the_folder_as_it_is() {
        let dir = std::env::temp_dir().join(format!("metalamp-cover-search-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let bytes = Arc::new(jpeg(700));
        let job = Job {
            paths: vec![dir.join("missing.mp3")],
            folder: Some(dir.clone()),
            bytes: Arc::clone(&bytes),
            side: Some(600),
            how: WriteTags::default(),
        };
        let done = AtomicUsize::new(0);
        let saved = save(&job, None, &done);
        let kept = std::fs::read(dir.join("folder.jpg"));
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(saved.written, 0);
        assert_eq!(saved.errors.len(), 1, "{:?}", saved.errors);
        assert_eq!(saved.folder, Some(dir));
        assert_eq!(kept.unwrap(), *bytes);
        assert_eq!(done.into_inner(), 1);
    }

    /// The sites asked for well-known albums: the first of each is the
    /// album, with a preview and a size.
    /// `cargo test covers_are_found -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn covers_are_found() {
        let ctx = egui::Context::default();
        std::thread::scope(|scope| {
            for (artist, album) in [
                ("Metallica", "Master of Puppets"),
                ("Кино", "Группа крови"),
                ("Nils Frahm", "Felt"),
            ] {
                let ctx = &ctx;
                scope.spawn(move || {
                    let start = std::time::Instant::now();
                    let search = Search::start(ctx, &query(artist, album));
                    let mut sizes = 0;
                    while let Some(msg) = search.wait() {
                        let at = start.elapsed().as_millis();
                        match msg {
                            Msg::Answer(site, all) => {
                                let all = all.expect("found");
                                println!("{at} ms {site:?} {album}: {} found, {:?}", all.len(), all.first());
                                assert!(all[0].same);
                            }
                            Msg::Preview(site, 0, image) => println!("{at} ms {site:?} {album}: {:?}", image.unwrap().size),
                            Msg::Size(site, 0, size) => {
                                println!("{at} ms {site:?} {album}: {size:?}");
                                sizes += 1;
                            }
                            _ => {}
                        }
                    }
                    assert_eq!(sizes, Site::ALL.len());
                });
            }
        });
    }

    /// A cover found, received and saved into a copy of an album (in %TEMP%).
    /// `METALAMP_ALBUM=<folder> cargo test saves_into_a_copy -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn saves_into_a_copy() {
        let from = std::env::var_os("METALAMP_ALBUM").expect("METALAMP_ALBUM=<folder>");
        let dir = std::env::temp_dir().join(format!("metalamp-cover-copy-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut paths = Vec::new();
        for entry in std::fs::read_dir(from).unwrap().flatten() {
            let to = dir.join(entry.file_name());
            if edit::writable(&to) {
                std::fs::copy(entry.path(), &to).unwrap();
                paths.push(to);
            }
        }
        assert!(!paths.is_empty());
        let before: Vec<_> = paths.iter().map(|p| edit::read(p, Default::default()).unwrap()).collect();

        let never = AtomicBool::new(false);
        let found = albums(Site::ITunes, &query("Metallica", "Master of Puppets"), &never).unwrap();
        let ctx = egui::Context::default();
        let picture = download(&ctx, &found[0], 1600).recv().unwrap().unwrap();
        let job = Job {
            folder: super::super::covers::common_folder(&paths),
            paths: paths.clone(),
            bytes: Arc::clone(&picture.bytes),
            side: Some(600),
            how: WriteTags::default(),
        };
        let saved = save(&job, None, &AtomicUsize::new(0));

        use crate::settings::CoverPriority::{Folder, Tags};
        let sizes: Vec<_> = paths
            .iter()
            .map(|p| dimensions(&super::super::covers::picture_of(std::slice::from_ref(p), Tags).unwrap()))
            .collect();
        let after: Vec<_> = paths.iter().map(|p| edit::read(p, Default::default()).unwrap()).collect();
        let folder = super::super::covers::picture_of(&paths, Folder);
        std::fs::remove_dir_all(&dir).unwrap();
        println!("{} files, {:?}, in the tags {sizes:?}", saved.written, picture.size);
        assert!(saved.errors.is_empty(), "{:?}", saved.errors);
        assert_eq!(saved.written, paths.len());
        assert!(sizes.iter().all(|s| *s == Some((600, 600))));
        assert_eq!(folder.as_ref(), Some(&*picture.bytes));
        // The other fields are as they were.
        assert!(before == after);
    }
}
