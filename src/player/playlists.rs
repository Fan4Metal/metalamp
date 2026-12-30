//! Saved playlists: M3U8 files in `playlists\` next to the settings, one
//! per name (the playlist's menu saves the list under a name, opens or
//! deletes one). Written as `playlist.m3u8` is (`Queue::m3u8`), read with
//! `queue::m3u_paths`, so they open in other players too.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use crate::library::Library;

const FOLDER: &str = "playlists";
const EXTENSION: &str = "m3u8";
/// The longest name, in letters.
pub const MAX_NAME: usize = 60;

fn folder() -> Option<PathBuf> {
    crate::settings::data_dir().map(|d| d.join(FOLDER))
}

/// A name as a file name: the letters Windows refuses in one become "_",
/// dots and spaces at the ends dropped; a name left empty, or one of
/// Windows' devices (CON, NUL, COM1…), followed by "_".
fn file_name(name: &str) -> String {
    let cleaned: String = name
        .trim()
        .chars()
        .take(MAX_NAME)
        .map(|c| {
            if c.is_control() || r#"<>:"/\|?*"#.contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    let cleaned = cleaned.trim_matches(|c| c == '.' || c == ' ');
    // "CON.x" is the device too.
    let upper = cleaned
        .split('.')
        .next()
        .unwrap_or("")
        .trim()
        .to_uppercase();
    let device = ["CON", "PRN", "AUX", "NUL"].contains(&upper.as_str())
        || (upper.len() == 4
            && (upper.starts_with("COM") || upper.starts_with("LPT"))
            && upper.as_bytes()[3].is_ascii_digit());
    if device {
        // The "_" before the first dot: Windows reads the name up to it.
        let (base, rest) = cleaned.split_at(cleaned.find('.').unwrap_or(cleaned.len()));
        format!("{base}_{rest}.{EXTENSION}")
    } else if cleaned.is_empty() {
        format!("_.{EXTENSION}")
    } else {
        format!("{cleaned}.{EXTENSION}")
    }
}

/// Display names and their actual files, in natural order.
pub fn list() -> Vec<(String, PathBuf)> {
    folder().map_or_else(Vec::new, |dir| list_in(&dir))
}

fn list_in(dir: &Path) -> Vec<(String, PathBuf)> {
    let Ok(read) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut entries: Vec<_> = read
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| {
            p.extension()
                .is_some_and(|e| e.eq_ignore_ascii_case(EXTENSION))
                && p.is_file()
        })
        .filter_map(|p| {
            let name = p.file_stem()?.to_string_lossy().into_owned();
            Some((name, p))
        })
        .collect();
    entries.sort_by(|a, b| crate::format::natural_cmp(&a.0, &b.0));
    entries
}

/// Saves `text` (an M3U8 list) under `name`, over one of that name.
pub fn save(name: &str, text: &str) -> std::io::Result<()> {
    let dir = folder().ok_or_else(|| std::io::Error::other("no folder for the settings"))?;
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(file_name(name));
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    std::fs::write(&tmp, text.as_bytes())?;
    std::fs::rename(&tmp, &path)
}

/// The playable tracks of the M3U or M3U8 file at `path` (a saved playlist or one
/// in the library's folders), relative paths from its folder; a CUE sheet
/// listed as its tracks. A file holding its own sheet stays one entry (its
/// tracks are read where it plays, `app::expand_playlists`: here that would
/// open every FLAC and APE listed to count them).
pub fn tracks_in(path: &Path) -> Option<Vec<PathBuf>> {
    let bytes = std::fs::read(path).ok()?;
    let text = crate::player::queue::m3u_text(&bytes);
    let dir = path.parent()?;
    let mut out = Vec::new();
    for p in crate::player::queue::m3u_paths(&text, dir) {
        if crate::library::cue::is_cue(&p) {
            out.extend(crate::library::cue::tracks_in(&p));
        } else if crate::library::cue::playable(&p) {
            out.push(p);
        }
    }
    Some(out)
}

/// When the file at `path` was last written.
fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

/// A playlist of the shelf: its name, its file, and whether it is saved
/// here (else one of the library's folders, which is not deleted here).
#[derive(Clone, Debug, PartialEq)]
pub struct Listed {
    pub name: String,
    pub path: PathBuf,
    pub own: bool,
}

/// The playlists there are: the saved ones, then those in the library's
/// folders (but the `hidden`), with their entries. Shared by the library's
/// column and the playlist's menu.
#[derive(Default)]
pub struct Shelf {
    pub listed: Vec<Listed>,
    /// Each file's entries, with the time of the file they were read in
    /// (read again only when the file changed).
    entries: HashMap<PathBuf, (Option<SystemTime>, Vec<PathBuf>)>,
    at: Option<Instant>,
    /// Another one whenever a playlist or its entries are others.
    pub revision: u64,
}

impl Shelf {
    /// How long the list is kept before the folder is read again (it
    /// changes when one is saved or deleted here, or by hand).
    const KEPT: Duration = Duration::from_secs(1);

    /// Lists the playlists, unless it was done a moment ago.
    pub fn refresh(&mut self, library: &Library, hidden: &[PathBuf]) {
        if self.at.is_some_and(|at| at.elapsed() < Self::KEPT) {
            return;
        }
        self.at = Some(Instant::now());
        self.set(list(), &library.playlists, hidden);
    }

    /// Listed again in the next frame.
    pub fn again(&mut self) {
        self.at = None;
    }

    fn set(&mut self, own: Vec<(String, PathBuf)>, found: &[PathBuf], hidden: &[PathBuf]) {
        let own = own.into_iter().map(|(name, path)| Listed { name, path, own: true });
        let found = found.iter().filter(|p| !hidden.contains(p)).map(|path| Listed {
            name: path
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default(),
            path: path.clone(),
            own: false,
        });
        let listed: Vec<Listed> = own.chain(found).collect();
        let mut changed = listed != self.listed;
        self.listed = listed;
        let mut old = std::mem::take(&mut self.entries);
        for l in &self.listed {
            let time = modified(&l.path);
            let kept = old.remove(&l.path).filter(|(at, _)| *at == time);
            let entries = kept.unwrap_or_else(|| {
                changed = true;
                (time, tracks_in(&l.path).unwrap_or_default())
            });
            self.entries.insert(l.path.clone(), entries);
        }
        self.revision += u64::from(changed);
    }

    /// The entries of the playlist at `path`.
    pub fn entries(&self, path: &Path) -> &[PathBuf] {
        self.entries.get(path).map_or(&[], |(_, e)| e.as_slice())
    }

    /// The shelf with these alone (tests).
    #[cfg(test)]
    pub fn of(lists: &[(&str, &[&str])]) -> Shelf {
        let mut shelf = Shelf::default();
        for (name, entries) in lists {
            let path = PathBuf::from(format!("{name}.m3u8"));
            shelf.listed.push(Listed { name: (*name).into(), path: path.clone(), own: true });
            let entries = entries.iter().map(PathBuf::from).collect();
            shelf.entries.insert(path, (None, entries));
        }
        shelf
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn listed_files_keep_their_paths_and_count_only_audio() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/playlists");
        let files = list_in(&dir);
        let sample = dir.join("sample tone.wav");
        for (name, count) in [(".mix", 1), ("mix", 2)] {
            let (_, path) = files.iter().find(|(stem, _)| stem == name).unwrap();
            assert_eq!(path, &dir.join(format!("{name}.m3u8")));
            assert_eq!(tracks_in(path).unwrap(), vec![sample.clone(); count]);
        }
    }

    /// Listed anew only what changed, and told by the revision; those taken
    /// out are not listed.
    #[test]
    fn the_shelf_follows_its_files() {
        let dir = std::env::temp_dir().join(format!("metalamp_shelf_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for f in ["a.mp3", "b.mp3"] {
            std::fs::write(dir.join(f), b"").unwrap();
        }
        let (own, found) = (dir.join("own.m3u8"), dir.join("found.m3u"));
        std::fs::write(&own, "a.mp3\nb.mp3\n").unwrap();
        std::fs::write(&found, "a.mp3\n").unwrap();
        let mut shelf = Shelf::default();
        let set = |shelf: &mut Shelf, hidden: &[PathBuf]| {
            shelf.set(list_in(&dir), std::slice::from_ref(&found), hidden);
            shelf.revision
        };
        let first = set(&mut shelf, &[]);
        let names: Vec<(&str, bool)> =
            shelf.listed.iter().map(|l| (l.name.as_str(), l.own)).collect();
        assert_eq!(names, [("own", true), ("found", false)]);
        assert_eq!(shelf.entries(&own), [dir.join("a.mp3"), dir.join("b.mp3")]);
        assert_eq!(set(&mut shelf, &[]), first);
        // Written again, a minute later.
        std::fs::write(&own, "b.mp3\n").unwrap();
        let file = std::fs::File::options().write(true).open(&own).unwrap();
        file.set_modified(SystemTime::now() + Duration::from_secs(60)).unwrap();
        drop(file);
        let second = set(&mut shelf, &[]);
        assert_ne!(second, first);
        assert_eq!(shelf.entries(&own), [dir.join("b.mp3")]);
        assert_ne!(set(&mut shelf, std::slice::from_ref(&found)), second);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(shelf.listed.len(), 1);
        assert!(shelf.entries(&found).is_empty());
    }

    /// A sheet listed is its tracks; an entry neither audio nor a sheet is
    /// left out.
    #[test]
    fn a_sheet_listed_is_its_tracks() {
        let dir = std::env::temp_dir().join(format!("metalamp_m3u_cue_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let sheet = "FILE \"a.flac\" WAVE\n  TRACK 01 AUDIO\n    INDEX 01 00:00:00\n  TRACK 02 AUDIO\n    INDEX 01 01:00:00\n";
        std::fs::write(dir.join("a.cue"), sheet).unwrap();
        std::fs::write(dir.join("a.flac"), b"").unwrap();
        std::fs::write(dir.join("b.mp3"), b"").unwrap();
        std::fs::write(dir.join("list.m3u8"), "b.mp3\na.cue\nnotes.txt\n").unwrap();
        let cue = dir.join("a.cue");
        let tracks = tracks_in(&dir.join("list.m3u8")).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(
            tracks,
            [
                dir.join("b.mp3"),
                crate::library::cue::track_path(&cue, 1),
                crate::library::cue::track_path(&cue, 2)
            ]
        );
    }

    #[test]
    fn names_become_file_names() {
        assert_eq!(file_name("Rock"), "Rock.m3u8");
        assert_eq!(file_name(" AC/DC: best? "), "AC_DC_ best_.m3u8");
        // Not a file without the extension, which the list leaves out.
        assert_eq!(file_name("..."), "_.m3u8");
        assert_eq!(file_name("con"), "con_.m3u8");
        assert_eq!(file_name("COM1"), "COM1_.m3u8");
        assert_eq!(file_name("Com"), "Com.m3u8");
        assert_eq!(file_name("nul.best"), "nul_.best.m3u8");
        assert_eq!(file_name("Ночь."), "Ночь.m3u8");
    }
}
