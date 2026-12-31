//! An album's folder put into its artist's in the library, once it has been
//! prepared: where that is (`shelf`), and the move (`put`). Within a drive
//! the folder is renamed; to another drive it is copied under a name the
//! scan leaves out (`COPYING`), each file's size compared, given its name,
//! and only then is the old one deleted: whatever fails or is cancelled
//! before that leaves the album where it was.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

use super::Library;
use super::prepare::{folded, in_use, rename};

/// The ending of a folder being copied.
pub const COPYING: &str = ".metalamp-copy";

/// An artist's folder in the library.
#[derive(Clone, Debug, PartialEq)]
pub struct Shelf {
    pub folder: PathBuf,
    /// It is there already, with this many of the library's albums.
    pub there: bool,
    pub albums: usize,
}

/// `a` is inside `b`, not `b` itself.
fn inside(a: &Path, b: &Path) -> bool {
    folded(a).starts_with(&format!("{}\\", folded(b).trim_end_matches('\\')))
}

/// A name for comparing: its letters and digits (`AC/DC` is the folder
/// `AC-DC`), all of it when it has none.
fn plain(name: &str) -> String {
    let lower = name.trim().to_lowercase();
    let letters: String = lower.chars().filter(|c| c.is_alphanumeric()).collect();
    if letters.is_empty() { lower } else { letters }
}

/// The folders over an album's `folder` inside the library's `roots`, the
/// topmost first, the album's own left out.
fn over<'a>(folder: &'a Path, roots: &[PathBuf]) -> Vec<&'a Path> {
    let mut all: Vec<&Path> = folder
        .ancestors()
        .skip(1)
        .take_while(|a| roots.iter().any(|r| inside(a, r)))
        .collect();
    all.reverse();
    all
}

/// The folder most of `folders` are.
fn most<'a>(folders: impl Iterator<Item = &'a Path>) -> Option<PathBuf> {
    let mut counts: HashMap<String, (usize, &Path)> = HashMap::new();
    for f in folders {
        counts.entry(folded(f)).or_insert((0, f)).0 += 1;
    }
    // Of as many, the first by name: the same each time.
    let best = counts.into_iter().max_by(|a, b| a.1.0.cmp(&b.1.0).then_with(|| b.0.cmp(&a.0)))?;
    Some(best.1.1.to_path_buf())
}

/// The folder of `artist` in the library of `roots` for the album in
/// `album`: the one named so over the artist's albums, else one that holds
/// theirs alone; else a new one, `name`, beside the other artists'. None
/// when the album is in it already or its folder is no one's to move.
pub fn shelf(library: &Library, roots: &[PathBuf], artist: &str, name: &str, album: &Path) -> Option<Shelf> {
    album.file_name()?;
    if artist.trim().is_empty() || name.is_empty() {
        return None;
    }
    // A folder the library is made of stays where it was given.
    if roots.iter().any(|r| folded(r) == folded(album) || inside(r, album)) {
        return None;
    }
    let who = plain(artist);
    let theirs: Vec<&Path> = library
        .albums
        .iter()
        .filter(|a| plain(&a.artist) == who)
        .map(|a| a.folder.as_path())
        .collect();
    let named = |folder: &Path, who: &str| folder.file_name().is_some_and(|n| plain(&n.to_string_lossy()) == who);
    let by_name = most(
        theirs
            .iter()
            .filter_map(|f| over(f, roots).into_iter().find(|o| named(o, &who))),
    );
    let alone = |folder: &Path| {
        let mut held = library.albums.iter().filter(|a| inside(&a.folder, folder));
        let mut folders: Vec<String> = theirs.iter().filter(|f| inside(f, folder)).map(|f| folded(f)).collect();
        folders.sort();
        folders.dedup();
        folders.len() > 1 && held.all(|a| plain(&a.artist) == who)
    };
    let found = by_name.or_else(|| most(theirs.iter().filter_map(|f| over(f, roots).into_iter().find(|o| alone(o)))));
    let folder = match found {
        Some(folder) => folder,
        None => {
            // Beside the others': `D:\Music\Metal` when they are there.
            let beside = most(library.albums.iter().filter_map(|a| {
                let who = plain(&a.artist);
                over(&a.folder, roots).into_iter().find(|o| named(o, &who))?.parent()
            }));
            let root = || {
                let holds = |r: &PathBuf| library.albums.iter().filter(|a| inside(&a.folder, r)).count();
                roots.iter().max_by_key(|r| holds(r)).cloned()
            };
            beside.or_else(root)?.join(name)
        }
    };
    if folded(&folder) == folded(album) || inside(album, &folder) || inside(&folder, album) {
        return None;
    }
    Some(Shelf {
        there: folder.is_dir(),
        albums: theirs.iter().filter(|f| inside(f, &folder)).count(),
        folder,
    })
}

/// How far the copying is, in bytes (`total` 0: nothing is copied), and
/// the wish to stop it.
#[derive(Debug, Default)]
pub struct Progress {
    pub done: AtomicU64,
    pub total: AtomicU64,
    pub cancel: AtomicBool,
}

/// The album moved.
#[derive(Clone, Debug, PartialEq)]
pub struct Moved {
    pub from: PathBuf,
    pub to: PathBuf,
    /// Files of the old folder that could not be deleted after the copy.
    pub left: usize,
}

/// Moves the folder `album` into `shelf`, made when it is not there. Never
/// over a folder already there.
pub fn put(album: &Path, shelf: &Path, progress: &Progress) -> Result<Moved, String> {
    put_by(album, shelf, progress, false)
}

fn put_by(album: &Path, shelf: &Path, progress: &Progress, copy: bool) -> Result<Moved, String> {
    let name = album.file_name().ok_or("no folder")?;
    let to = shelf.join(name);
    if to.exists() {
        return Err(tr!(
            format!("there is {} already", to.display()),
            format!("уже есть {}", to.display())
        ));
    }
    let made = !shelf.exists();
    std::fs::create_dir_all(shelf).map_err(|e| format!("{}: {e}", shelf.display()))?;
    let renamed = if copy { None } else { Some(rename(album, &to)) };
    let done = match renamed {
        Some(Ok(())) => Ok(0),
        // 17: to another drive.
        Some(Err(e)) if e.raw_os_error() != Some(17) => Err(tr!(
            format!("{} (is it open in Explorer?)", in_use(e)),
            format!("{} (не открыта ли она в Проводнике?)", in_use(e))
        )),
        _ => copy_over(album, &to, progress),
    };
    match done {
        Ok(left) => {
            log::info!("{} is now {}", album.display(), to.display());
            Ok(Moved { from: album.to_path_buf(), to, left })
        }
        Err(e) => {
            log::warn!("{} not moved to {}: {e}", album.display(), to.display());
            if made {
                // Only when empty.
                let _ = std::fs::remove_dir(shelf);
            }
            Err(e)
        }
    }
}

/// A file copied: where it was and its size.
type Copied = (PathBuf, u64);

/// Copies `album` to `to` and deletes the old one: how many of its files
/// were left.
fn copy_over(album: &Path, to: &Path, progress: &Progress) -> Result<usize, String> {
    let mut tmp = to.as_os_str().to_owned();
    tmp.push(COPYING);
    let tmp = PathBuf::from(tmp);
    if tmp.exists() {
        return Err(tr!(
            format!("{} is in the way, left by a copying cut short", tmp.display()),
            format!("мешает {}, оставшаяся от прерванного копирования", tmp.display())
        ));
    }
    let copied = copy_all(album, &tmp, progress).and_then(|copied| {
        rename(&tmp, to).map_err(in_use)?;
        Ok(copied)
    });
    let (files, folders) = match copied {
        Ok(copied) => copied,
        Err(e) => {
            // Made here a moment ago, copies alone.
            if tmp.exists()
                && let Err(e) = std::fs::remove_dir_all(&tmp)
            {
                log::warn!("{}: {e}", tmp.display());
            }
            return Err(e);
        }
    };
    // The files copied, one by one, and the folders once empty: what came
    // into them meanwhile stays.
    let mut left = 0;
    for (path, size) in &files {
        let same = std::fs::metadata(path).is_ok_and(|m| m.len() == *size);
        let _ = super::edit::take_off_read_only(path);
        if !same || std::fs::remove_file(path).is_err() {
            log::warn!("{}: not deleted after the copy", path.display());
            left += 1;
        }
    }
    for folder in folders.iter().rev() {
        if let Err(e) = std::fs::remove_dir(folder) {
            log::warn!("{}: {e}", folder.display());
        }
    }
    Ok(left)
}

/// Copies what is in `album` into `tmp`: its files and folders, the outer
/// ones first.
fn copy_all(album: &Path, tmp: &Path, progress: &Progress) -> Result<(Vec<Copied>, Vec<PathBuf>), String> {
    let said = |path: &Path, e: std::io::Error| format!("{}: {}", path.display(), in_use(e));
    let (mut files, mut folders) = (Vec::new(), Vec::new());
    for entry in walkdir::WalkDir::new(album).follow_links(false) {
        let entry = entry.map_err(|e| e.to_string())?;
        if entry.file_type().is_dir() {
            folders.push(entry.into_path());
        } else if entry.file_type().is_file() {
            let size = entry.metadata().map_err(|e| e.to_string())?.len();
            files.push((entry.into_path(), size));
        } else {
            // A link: what it leads to is not the album's to take along.
            return Err(tr!(
                format!("{} is a link", entry.path().display()),
                format!("{} — ссылка", entry.path().display())
            ));
        }
    }
    progress.total.store(files.iter().map(|f| f.1).sum(), Relaxed);
    let place = |path: &Path| tmp.join(path.strip_prefix(album).unwrap_or(path));
    for folder in &folders {
        let new = place(folder);
        // The album's own: `join` of nothing leaves a slash at the end.
        std::fs::create_dir(new.components().as_path()).map_err(|e| said(folder, e))?;
    }
    for (path, size) in &files {
        if progress.cancel.load(Relaxed) {
            return Err(tr!("cancelled", "отменено").to_owned());
        }
        let new = place(path);
        let copied = std::fs::copy(path, &new).map_err(|e| said(path, e))?;
        // Onto the disk before the old one goes (a read-only copy cannot
        // be opened for that).
        if let Ok(file) = std::fs::OpenOptions::new().write(true).open(&new) {
            file.sync_all().map_err(|e| said(&new, e))?;
        }
        let there = std::fs::metadata(&new).map_err(|e| said(&new, e))?.len();
        if copied != *size || there != *size {
            return Err(tr!(
                format!("{}: copied in part", path.display()),
                format!("{}: скопирован не полностью", path.display())
            ));
        }
        progress.done.fetch_add(*size, Relaxed);
    }
    if progress.cancel.load(Relaxed) {
        return Err(tr!("cancelled", "отменено").to_owned());
    }
    Ok((files, folders))
}

#[cfg(test)]
mod tests {
    use super::super::Track;
    use super::*;

    fn library(paths: &[(&str, &str, &str)]) -> Library {
        let track = |&(artist, album, path): &(&str, &str, &str)| Track {
            path: PathBuf::from(path),
            artist: artist.into(),
            album: album.into(),
            title: "a".into(),
            ..Default::default()
        };
        Library::new(paths.iter().map(track).collect())
    }

    #[test]
    fn the_artists_folder_is_found() {
        let l = library(&[
            ("Epica", "Omega", r"D:\Music\Epica\(2021) Omega\1.mp3"),
            ("Epica", "Aspiral", r"D:\Music\Epica\(2025) Aspiral\CD1\1.mp3"),
            ("AC/DC", "Powerage", r"D:\Music\AC-DC\(1978) Powerage\1.mp3"),
            // By a folder of another name, theirs alone.
            ("Therion", "Vovin", r"D:\Music\Therion (SWE)\Vovin\1.mp3"),
            ("Therion", "Theli", r"D:\Music\Therion (SWE)\Theli\1.mp3"),
            // One album right in the library.
            ("Solo", "One", r"D:\Music\Solo - One\1.mp3"),
        ]);
        let roots = [PathBuf::from(r"D:\Music")];
        let of = |artist: &str, name: &str, album: &str| {
            shelf(&l, &roots, artist, name, Path::new(album)).map(|s| (s.folder.display().to_string(), s.albums))
        };
        let new = r"G:\New\(2026) Album";
        assert_eq!(of("epica", "epica", new), Some((r"D:\Music\Epica".into(), 2)));
        assert_eq!(of("AC/DC", "AC-DC", new), Some((r"D:\Music\AC-DC".into(), 1)));
        assert_eq!(of("Therion", "Therion", new), Some((r"D:\Music\Therion (SWE)".into(), 2)));
        assert_eq!(of("Solo", "Solo", new), Some((r"D:\Music\Solo".into(), 0)));
        assert_eq!(of("Nobody", "Nobody", new), Some((r"D:\Music\Nobody".into(), 0)));
        // In it already; the library's own folder; nobody's.
        assert_eq!(of("Epica", "Epica", r"d:\music\epica\(2021) Omega"), None);
        assert_eq!(of("Epica", "Epica", r"D:\Music"), None);
        assert_eq!(of("Epica", "Epica", r"D:\"), None);
        assert_eq!(of(" ", "", new), None);
        assert_eq!(shelf(&l, &[], "Nobody", "Nobody", Path::new(new)), None);
    }

    #[test]
    fn a_new_artist_goes_beside_the_others() {
        let l = library(&[
            ("Epica", "Omega", r"D:\Music\Metal\Epica\Omega\1.mp3"),
            ("Edguy", "Mandrake", r"D:\Music\Metal\Edguy\Mandrake\1.mp3"),
            ("Enya", "Watermark", r"D:\Music\Quiet\Enya\Watermark\1.mp3"),
        ]);
        let roots = [PathBuf::from(r"D:\Music")];
        let s = shelf(&l, &roots, "Visions", "Visions", Path::new(r"G:\New\A")).unwrap();
        assert_eq!((s.folder, s.there), (PathBuf::from(r"D:\Music\Metal\Visions"), false));
    }

    fn album(name: &str) -> (PathBuf, PathBuf) {
        let root = std::env::temp_dir().join(format!("metalamp_shelve_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let album = root.join("new").join("(2026) Album");
        std::fs::create_dir_all(album.join("Scans")).unwrap();
        std::fs::write(album.join("1.mp3"), b"one").unwrap();
        std::fs::write(album.join("Scans").join("a.jpg"), b"scan").unwrap();
        (root, album)
    }

    #[test]
    fn a_folder_is_moved_by_its_name_or_by_a_copy() {
        for copy in [false, true] {
            let (root, album) = album(if copy { "copy" } else { "name" });
            // A read-only file goes too.
            let one = album.join("1.mp3");
            let mut rights = std::fs::metadata(&one).unwrap().permissions();
            rights.set_readonly(true);
            std::fs::set_permissions(&one, rights).unwrap();
            let shelf = root.join("library").join("Artist");
            let moved = put_by(&album, &shelf, &Progress::default(), copy).unwrap();
            assert_eq!((moved.left, &moved.to), (0, &shelf.join("(2026) Album")));
            assert!(!album.exists() && root.join("new").is_dir());
            assert_eq!(std::fs::read(moved.to.join("1.mp3")).unwrap(), b"one");
            assert_eq!(std::fs::read(moved.to.join("Scans").join("a.jpg")).unwrap(), b"scan");
            assert_eq!(std::fs::read_dir(&shelf).unwrap().count(), 1);
            let _ = super::super::edit::take_off_read_only(&moved.to.join("1.mp3"));
            std::fs::remove_dir_all(&root).unwrap();
        }
    }

    /// `METALAMP_SHELF=<a folder on another drive, not there yet> cargo test
    /// to_another_drive -- --ignored`: the drives' own refusal to rename
    /// between them leads to the copy.
    #[test]
    #[ignore = "writes to another drive"]
    fn to_another_drive() {
        let shelf = PathBuf::from(std::env::var("METALAMP_SHELF").expect("METALAMP_SHELF=<a folder>"));
        assert!(!shelf.exists());
        let (root, album) = album("drive");
        let progress = Progress::default();
        let moved = put(&album, &shelf, &progress).unwrap();
        assert_eq!((moved.left, progress.done.load(Relaxed)), (0, 7));
        assert!(!album.exists());
        assert_eq!(std::fs::read(moved.to.join("1.mp3")).unwrap(), b"one");
        std::fs::remove_dir_all(&moved.to).unwrap();
        std::fs::remove_dir(&shelf).unwrap();
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn what_fails_leaves_the_album_where_it_was() {
        let (root, album) = album("fails");
        let shelf = root.join("Artist");
        // Cancelled: no copy, no artist's folder made.
        let progress = Progress::default();
        progress.cancel.store(true, Relaxed);
        assert!(put_by(&album, &shelf, &progress, true).is_err());
        assert!(album.join("1.mp3").exists() && album.join("Scans").join("a.jpg").exists());
        assert!(!shelf.exists());
        // One of the name is there: neither is touched.
        let there = shelf.join("(2026) Album");
        std::fs::create_dir_all(&there).unwrap();
        std::fs::write(there.join("1.mp3"), b"other").unwrap();
        for copy in [false, true] {
            assert!(put_by(&album, &shelf, &Progress::default(), copy).is_err());
        }
        assert_eq!(std::fs::read(there.join("1.mp3")).unwrap(), b"other");
        assert_eq!(std::fs::read(album.join("1.mp3")).unwrap(), b"one");
        std::fs::remove_dir_all(&root).unwrap();
    }
}
