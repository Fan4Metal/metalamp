//! Saved playlists: M3U8 files in `playlists\` next to the settings, one
//! per name (the playlist's menu saves the list under a name, opens or
//! deletes one). Written as `playlist.m3u8` is (`Queue::m3u8`), read with
//! `queue::m3u_paths`, so they open in other players too.

use std::path::{Path, PathBuf};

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
/// listed as its tracks. A FLAC holding its own sheet stays one entry (its
/// tracks are read where it plays, `app::expand_playlists`: here that would
/// open every FLAC listed to count them).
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
pub fn modified(path: &std::path::Path) -> Option<std::time::SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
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
