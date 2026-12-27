//! The albums the user starred: a row of their own under "All" in the
//! library's artists, newest first, shown while any is starred. Kept in
//! `favorites.json` next to the settings by `Album::key` (artist and
//! title in lower case), not by path: a new scan or folders moved keep
//! them. An album whose key changes (its tags edited, its files renamed
//! by a preparation) is followed by its tracks when the new library comes
//! (`follow`); one gone from the library is kept, unshown, for when it
//! comes back.

use std::collections::HashMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::library::{AlbumId, Library};

const FILE: &str = "favorites.json";
const VERSION: u32 = 1;

/// The file's writes.
static WRITES: crate::kept::Kept = crate::kept::Kept::new();

/// A starred album.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Favorite {
    /// `Album::key`.
    pub key: String,
    /// Unix seconds of the star.
    pub added: u64,
}

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct File {
    version: u32,
    albums: Vec<Favorite>,
    /// `Favorites::moved`, kept until a library follows them: closed
    /// before the scan after a preparation, a starred album renamed lost
    /// its star at the next start.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    moved: Vec<(PathBuf, PathBuf)>,
}

#[derive(Default)]
pub struct Favorites {
    /// Newest first.
    albums: Vec<Favorite>,
    /// Raised by every change, so that a view built on them knows it is
    /// out of date.
    pub revision: u64,
    /// Files renamed since the library was last replaced (where they were,
    /// where they are), for `follow`.
    moved: Vec<(PathBuf, PathBuf)>,
    file: Option<PathBuf>,
}

impl Favorites {
    /// Reads `favorites.json` next to the settings; none, or one that
    /// cannot be read, is an empty start.
    pub fn load() -> Favorites {
        let file = crate::settings::data_dir().map(|d| d.join(FILE));
        let (mut albums, moved) = file
            .as_ref()
            .and_then(|f| std::fs::read(f).ok())
            .and_then(|bytes| serde_json::from_slice::<File>(&bytes).ok())
            .filter(|f| f.version == VERSION)
            .map(|f| (f.albums, f.moved))
            .unwrap_or_default();
        albums.sort_by_key(|f| std::cmp::Reverse(f.added));
        Favorites {
            albums,
            moved,
            file,
            ..Favorites::default()
        }
    }

    /// The keys of the albums starred, newest first.
    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.albums.iter().map(|f| f.key.as_str())
    }

    pub fn contains(&self, key: &str) -> bool {
        self.albums.iter().any(|f| f.key == key)
    }

    /// The album of `key` starred at `now` (Unix seconds), or not.
    pub fn set(&mut self, key: &str, starred: bool, now: u64) {
        if starred == self.contains(key) {
            return;
        }
        if starred {
            self.albums.insert(
                0,
                Favorite {
                    key: key.to_owned(),
                    added: now,
                },
            );
        } else {
            self.albums.retain(|f| f.key != key);
        }
        self.changed(false);
    }

    /// Files renamed or moved: kept until the next library, whose albums
    /// `follow` finds through them, in the file too.
    pub fn moved(&mut self, moved: &[(PathBuf, PathBuf)]) {
        if !self.albums.is_empty() && !moved.is_empty() {
            self.moved.extend_from_slice(moved);
            self.save(false);
        }
    }

    /// The library `old` replaced by `new`: a starred album no longer in
    /// it under its key goes to the album most of its tracks are in now
    /// (its tags edited: another artist or title, or another edition's
    /// year), keeping when it was starred; true when any did. An album
    /// whose tracks are gone is kept as it was.
    pub fn follow(&mut self, old: &Library, new: &Library) -> bool {
        let moved = std::mem::take(&mut self.moved);
        let any = self.follow_through(old, new, &moved);
        if any {
            self.changed(false);
        } else if !moved.is_empty() {
            // The renames followed: out of the file.
            self.save(false);
        }
        any
    }

    fn follow_through(&mut self, old: &Library, new: &Library, moved: &[(PathBuf, PathBuf)]) -> bool {
        if self.albums.is_empty() || old.albums.is_empty() {
            return false;
        }
        let new_keys: HashMap<&str, AlbumId> = new
            .albums
            .iter()
            .enumerate()
            .map(|(i, a)| (a.key.as_str(), i as AlbumId))
            .collect();
        let missing: Vec<usize> = (0..self.albums.len())
            .filter(|&i| !new_keys.contains_key(self.albums[i].key.as_str()))
            .collect();
        if missing.is_empty() {
            return false;
        }
        let renamed: HashMap<&PathBuf, &PathBuf> = moved.iter().map(|(a, b)| (a, b)).collect();
        let mut any = false;
        for i in missing {
            let Some(was) = old.albums.iter().find(|a| a.key == self.albums[i].key) else {
                continue;
            };
            // The album most of its tracks are in now.
            let mut votes: HashMap<AlbumId, usize> = HashMap::new();
            for &t in &was.tracks {
                let path = &old.tracks[t as usize].path;
                let path = renamed.get(path).copied().unwrap_or(path);
                if let Some(now) = new.track_at(path) {
                    *votes.entry(new.album_of[now as usize]).or_default() += 1;
                }
            }
            let Some((album, _)) = votes.into_iter().max_by_key(|&(a, n)| (n, std::cmp::Reverse(a))) else {
                continue;
            };
            let key = new.albums[album as usize].key.clone();
            log::debug!("favorites: {:?} is now {key:?}", self.albums[i].key);
            self.albums[i].key = key;
            any = true;
        }
        if any {
            // Two starred albums made one: the earlier star goes.
            let mut seen = std::collections::HashSet::new();
            self.albums.retain(|f| seen.insert(f.key.clone()));
        }
        any
    }

    fn changed(&mut self, now: bool) {
        self.revision += 1;
        self.save(now);
    }

    pub fn finish_save(&self) {
        if WRITES.pending() {
            self.save(true);
        }
    }

    /// Writes the file on a thread of its own (a later write wins), or
    /// `now`.
    fn save(&self, now: bool) {
        let Some(file) = self.file.clone() else {
            return;
        };
        let content = File {
            version: VERSION,
            albums: self.albums.clone(),
            moved: self.moved.clone(),
        };
        let number = WRITES.ask();
        let write = move || match serde_json::to_vec(&content) {
            Ok(bytes) => {
                if let Err(e) = WRITES.write(number, &file, &bytes) {
                    log::warn!("cannot save {}: {e}", file.display());
                }
            }
            Err(e) => log::warn!("cannot write the favourites: {e}"),
        };
        if now {
            write();
        } else {
            std::thread::spawn(write);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::Track;

    fn lib(tracks: &[(&str, &str, &str)]) -> Library {
        Library::new(
            tracks
                .iter()
                .map(|&(path, artist, album)| Track {
                    path: path.into(),
                    artist: artist.into(),
                    album: album.into(),
                    ..Track::default()
                })
                .collect(),
        )
    }

    #[test]
    fn newest_first_and_once() {
        let mut f = Favorites::default();
        f.set("a", true, 1);
        f.set("b", true, 2);
        f.set("a", true, 3);
        assert_eq!(f.keys().collect::<Vec<_>>(), ["b", "a"]);
        f.set("b", false, 4);
        assert_eq!(f.keys().collect::<Vec<_>>(), ["a"]);
        assert!(!f.contains("b"));
        assert_eq!(f.revision, 3);
    }

    #[test]
    fn an_album_retagged_or_renamed_keeps_its_star() {
        let old = lib(&[
            (r"D:\M\a\1.mp3", "Aria", "Hero"),
            (r"D:\M\a\2.mp3", "Aria", "Hero"),
            (r"D:\M\b\1.mp3", "ABBA", "Gold"),
        ]);
        let key = |l: &Library, title: &str| {
            l.albums.iter().find(|a| a.title == title).unwrap().key.clone()
        };
        let mut f = Favorites::default();
        f.set(&key(&old, "Hero"), true, 5);
        f.set(&key(&old, "Gold"), true, 6);
        // "Hero" retitled and its files renamed; "Gold" gone.
        let new = lib(&[
            (r"D:\M\a\01 - x.mp3", "Aria", "Hero of Asphalt"),
            (r"D:\M\a\02 - y.mp3", "Aria", "Hero of Asphalt"),
        ]);
        f.moved(&[
            (r"D:\M\a\1.mp3".into(), r"D:\M\a\01 - x.mp3".into()),
            (r"D:\M\a\2.mp3".into(), r"D:\M\a\02 - y.mp3".into()),
        ]);
        assert!(f.follow(&old, &new));
        assert!(f.contains(&key(&new, "Hero of Asphalt")));
        assert!(f.contains(&key(&old, "Gold")));
        assert_eq!(f.albums[1].added, 5);
        // Nothing renamed the next time: nothing to follow.
        assert!(!f.follow(&new, &new));
    }

    #[test]
    fn renames_not_followed_yet_are_kept_in_the_file() {
        let file = File {
            version: VERSION,
            albums: vec![Favorite { key: "a".into(), added: 1 }],
            moved: vec![(r"D:\M\1.mp3".into(), r"D:\M\01 - x.mp3".into())],
        };
        let bytes = serde_json::to_vec(&file).unwrap();
        let read: File = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(read.moved, file.moved);
        // A file of before, or with nothing pending, has none.
        let before: File = serde_json::from_slice(br#"{"version":1,"albums":[]}"#).unwrap();
        assert!(before.moved.is_empty());
        let none = File { moved: Vec::new(), ..file };
        assert!(!String::from_utf8(serde_json::to_vec(&none).unwrap()).unwrap().contains("moved"));
    }

    #[test]
    fn two_starred_albums_made_one_keep_one_star() {
        let old = lib(&[(r"D:\M\1.mp3", "A", "X"), (r"D:\M\2.mp3", "A", "Y")]);
        let new = lib(&[(r"D:\M\1.mp3", "A", "Y"), (r"D:\M\2.mp3", "A", "Y")]);
        let mut f = Favorites::default();
        for (i, a) in old.albums.iter().enumerate() {
            f.set(&a.key, true, i as u64);
        }
        assert!(f.follow(&old, &new));
        assert_eq!(f.albums.len(), 1);
    }
}
