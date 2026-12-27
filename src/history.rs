//! The log of the plays: when each was, and of what. `stats.json` knows
//! how many times a track was played and when last; the calendar, the hours
//! and the months of the statistics window need every play.
//!
//! Kept in `history.jsonl` next to the settings, a line of JSON per play,
//! only ever added to: a play costs one short write whatever the log's
//! length, and a line cut short by a crash loses itself and no other. It is
//! not read at start, but when the statistics window first asks for it.
//!
//! A play keeps the names of its track besides its path, so that what was
//! heard stays known when the file has gone from the library. Files moved
//! are a line of their own (`moved`), which holds for the plays before it.

use std::cell::OnceCell;
use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use serde::{Deserialize, Serialize};

const FILE: &str = "history.jsonl";

/// A play counted.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Play {
    /// Unix seconds when it counted.
    pub at: u64,
    /// The local time's minutes ahead of UTC then: the hour of a play is
    /// the one the clock showed, wherever the log is looked at.
    pub zone: i16,
    /// The track's length.
    pub ms: u32,
    pub path: PathBuf,
    pub title: String,
    pub artist: String,
    /// The artist its album is filed under.
    pub album_artist: String,
    pub album: String,
}

impl Play {
    /// The local time in seconds since 1970-01-01 there.
    fn local(&self) -> i64 {
        self.at as i64 + i64::from(self.zone) * 60
    }

    /// The local day, counted from 1970-01-01.
    pub fn day(&self) -> i64 {
        self.local().div_euclid(86_400)
    }

    /// The local hour, 0 to 23.
    pub fn hour(&self) -> usize {
        (self.local().rem_euclid(86_400) / 3600) as usize
    }
}

/// A line of the file: a play, or files moved.
#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct Line {
    #[serde(skip_serializing_if = "is_default")]
    at: u64,
    #[serde(skip_serializing_if = "is_default")]
    zone: i16,
    #[serde(skip_serializing_if = "is_default")]
    ms: u32,
    #[serde(skip_serializing_if = "is_default")]
    path: String,
    #[serde(skip_serializing_if = "is_default")]
    title: String,
    #[serde(skip_serializing_if = "is_default")]
    artist: String,
    /// Left out where it is the track's artist.
    #[serde(skip_serializing_if = "is_default")]
    album_artist: String,
    #[serde(skip_serializing_if = "is_default")]
    album: String,
    /// Where files were and where they are, all at once.
    #[serde(skip_serializing_if = "is_default")]
    moved: Vec<(String, String)>,
}

fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

/// The lines on their way to the file.
#[derive(Default)]
struct Writes {
    /// Not written yet. Never held during a write: a play is added in the
    /// interface's thread, which must not wait for the disk.
    waiting: Mutex<Vec<u8>>,
    /// Held during a write.
    file: Mutex<()>,
}

fn held<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

impl Writes {
    /// Adds what waits to `path`; kept for the next time when it cannot.
    fn write(&self, path: &Path) {
        let _writing = held(&self.file);
        let bytes = std::mem::take(&mut *held(&self.waiting));
        if bytes.is_empty() {
            return;
        }
        if let Err(e) = append(path, &bytes) {
            log::warn!("cannot save {}: {e}", path.display());
            held(&self.waiting).splice(0..0, bytes);
        }
    }
}

/// `bytes` (whole lines) at the end of `path`, on a new line even after
/// one cut short.
fn append(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let mut file = std::fs::OpenOptions::new()
        .read(true)
        .append(true)
        .create(true)
        .open(path)?;
    let mut all = Vec::with_capacity(bytes.len() + 1);
    if file.seek(SeekFrom::End(0))? > 0 {
        file.seek(SeekFrom::End(-1))?;
        let mut last = [0];
        file.read_exact(&mut last)?;
        if last != *b"\n" {
            all.push(b'\n');
        }
    }
    all.extend_from_slice(bytes);
    file.write_all(&all)
}

#[derive(Default)]
pub struct History {
    /// None: kept nowhere (tests).
    file: Option<PathBuf>,
    /// Every play in the order of the file, once asked for.
    plays: OnceCell<Vec<Play>>,
    writes: Arc<Writes>,
}

impl History {
    /// The log next to the settings; nothing is read yet.
    pub fn new() -> History {
        History::at(crate::settings::data_dir().map(|d| d.join(FILE)))
    }

    fn at(file: Option<PathBuf>) -> History {
        History {
            file,
            ..History::default()
        }
    }

    /// Every play kept, read from the file the first time.
    pub fn plays(&self) -> &[Play] {
        self.plays.get_or_init(|| {
            let Some(file) = &self.file else {
                return Vec::new();
            };
            let start = std::time::Instant::now();
            self.writes.write(file);
            let plays = match std::fs::read(file) {
                Ok(bytes) => parse(&bytes),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
                Err(e) => {
                    log::warn!("cannot read {}: {e}", file.display());
                    Vec::new()
                }
            };
            log::debug!("{} plays read in {:?}", plays.len(), start.elapsed());
            plays
        })
    }

    pub fn add(&mut self, play: Play) {
        let text = |s: &str| s.trim().to_owned();
        self.append(&Line {
            at: play.at,
            zone: play.zone,
            ms: play.ms,
            path: play.path.to_string_lossy().into_owned(),
            title: text(&play.title),
            artist: text(&play.artist),
            album_artist: if play.album_artist.trim() == play.artist.trim() {
                String::new()
            } else {
                text(&play.album_artist)
            },
            album: text(&play.album),
            moved: Vec::new(),
        });
        // Not read yet: it will be read with the others.
        match self.plays.get_mut() {
            Some(plays) => plays.push(play),
            None if self.file.is_none() => {
                let _ = self.plays.set(vec![play]);
            }
            None => {}
        }
    }

    /// Files renamed or moved (where they were, where they are).
    pub fn moved(&mut self, moved: &[(PathBuf, PathBuf)]) {
        if moved.is_empty() {
            return;
        }
        let text = |p: &PathBuf| p.to_string_lossy().into_owned();
        self.append(&Line {
            moved: moved.iter().map(|(a, b)| (text(a), text(b))).collect(),
            ..Line::default()
        });
        if let Some(plays) = self.plays.get_mut() {
            follow(plays, moved);
        }
    }

    /// `line` to the file, on a thread of its own.
    fn append(&self, line: &Line) {
        let Some(file) = self.file.clone() else {
            return;
        };
        let mut bytes = match serde_json::to_vec(line) {
            Ok(bytes) => bytes,
            Err(e) => {
                log::warn!("cannot write a play: {e}");
                return;
            }
        };
        bytes.push(b'\n');
        held(&self.writes.waiting).extend(bytes);
        let writes = self.writes.clone();
        std::thread::spawn(move || writes.write(&file));
    }

    /// Writes what is not in the file yet and waits for a write under way
    /// (the program ends).
    pub fn finish_save(&self) {
        if let Some(file) = &self.file {
            self.writes.write(file);
        }
    }
}

/// The paths of `plays` after `moved`, all at once: names swapped swap.
fn follow(plays: &mut [Play], moved: &[(PathBuf, PathBuf)]) {
    let to: HashMap<&Path, &PathBuf> = moved.iter().map(|(a, b)| (a.as_path(), b)).collect();
    for play in plays {
        if let Some(&to) = to.get(play.path.as_path()) {
            play.path.clone_from(to);
        }
    }
}

/// The plays of a file; a line that cannot be read is left out.
fn parse(bytes: &[u8]) -> Vec<Play> {
    let mut plays: Vec<Play> = Vec::new();
    let mut bad = 0;
    for line in bytes.split(|b| *b == b'\n') {
        if line.trim_ascii().is_empty() {
            continue;
        }
        match serde_json::from_slice::<Line>(line) {
            Ok(line) if !line.moved.is_empty() => {
                let moved: Vec<(PathBuf, PathBuf)> = line
                    .moved
                    .into_iter()
                    .map(|(a, b)| (a.into(), b.into()))
                    .collect();
                follow(&mut plays, &moved);
            }
            Ok(line) if line.at > 0 && !line.path.is_empty() => plays.push(Play {
                at: line.at,
                zone: line.zone,
                ms: line.ms,
                path: line.path.into(),
                title: line.title,
                album_artist: if line.album_artist.is_empty() {
                    line.artist.clone()
                } else {
                    line.album_artist
                },
                artist: line.artist,
                album: line.album,
            }),
            _ => bad += 1,
        }
    }
    if bad > 0 {
        log::warn!("the log of the plays: {bad} lines cannot be read");
    }
    plays
}

#[cfg(test)]
mod tests {
    use super::*;

    fn play(path: &str, at: u64) -> Play {
        Play {
            at,
            zone: 180,
            ms: 240_000,
            path: path.into(),
            title: "Песня \"раз\"".into(),
            artist: "A".into(),
            album_artist: "A".into(),
            album: "B".into(),
        }
    }

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Folder {
            let dir = std::env::temp_dir().join(format!("metalamp_{name}_{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            Folder(dir)
        }

        fn file(&self) -> PathBuf {
            self.0.join(FILE)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn the_hour_and_the_day_are_the_clocks() {
        // 1970-01-02 22:30 UTC, three hours ahead.
        let p = play("a", 86_400 + 22 * 3600 + 1800);
        assert_eq!((p.day(), p.hour()), (2, 1));
        let west = Play { zone: -300, ..play("a", 3600) };
        assert_eq!((west.day(), west.hour()), (-1, 20));
    }

    #[test]
    fn plays_are_kept_and_follow_their_files() {
        let folder = Folder::new("history");
        let mut h = History::at(Some(folder.file()));
        h.add(play(r"Z:\a.mp3", 100));
        h.add(Play { album_artist: "Various".into(), ..play(r"Z:\b.mp3", 200) });
        // The names swapped, before the log was read.
        let (a, b) = (PathBuf::from(r"Z:\a.mp3"), PathBuf::from(r"Z:\b.mp3"));
        h.moved(&[(a.clone(), b.clone()), (b, a)]);
        // A play of the new `a` after it.
        h.add(play(r"Z:\a.mp3", 300));
        h.finish_save();
        let seen = |h: &History| -> Vec<(u64, String)> {
            h.plays().iter().map(|p| (p.at, p.path.display().to_string())).collect()
        };
        let expected = [(100, r"Z:\b.mp3"), (200, r"Z:\a.mp3"), (300, r"Z:\a.mp3")]
            .map(|(at, p)| (at, p.to_owned()));
        assert_eq!(seen(&h), expected);
        // Once read, a play and a move show at once and are written too.
        h.add(play(r"Z:\c.mp3", 400));
        h.moved(&[(r"Z:\c.mp3".into(), r"Z:\d.mp3".into())]);
        assert_eq!(seen(&h)[3], (400, r"Z:\d.mp3".to_owned()));
        h.finish_save();
        let again = History::at(Some(folder.file()));
        assert_eq!(again.plays(), h.plays());
        assert_eq!(again.plays()[0], play(r"Z:\b.mp3", 100));
        assert_eq!(again.plays()[1].album_artist, "Various");
    }

    #[test]
    fn a_line_cut_short_loses_only_itself() {
        let folder = Folder::new("history_cut");
        let mut h = History::at(Some(folder.file()));
        h.add(play("a", 100));
        h.finish_save();
        append(&folder.file(), b"{\"at\":200,\"path\":\"b").unwrap();
        h.add(play("c", 300));
        h.finish_save();
        let times: Vec<u64> = h.plays().iter().map(|p| p.at).collect();
        assert_eq!(times, [100, 300]);
    }

    #[test]
    fn a_play_waits_for_a_file_that_cannot_be_written() {
        let folder = Folder::new("history_wait");
        // A folder where the file is to be.
        std::fs::create_dir_all(folder.file()).unwrap();
        let mut h = History::at(Some(folder.file()));
        h.add(play("a", 100));
        h.finish_save();
        std::fs::remove_dir(folder.file()).unwrap();
        h.add(play("b", 200));
        h.finish_save();
        assert_eq!(h.plays().len(), 2);
    }

    /// `cargo test --release a_long_log -- --ignored --nocapture`: the
    /// reading of ten years of thirty plays a day.
    #[test]
    #[ignore]
    fn a_long_log_is_read_quickly() {
        let mut text = Vec::new();
        for i in 0..110_000u64 {
            let line = Line {
                at: 1_500_000_000 + i * 2900,
                zone: 180,
                ms: 240_000,
                path: format!(r"D:\Music\Some Artist {}\(2011) Some Album\{i:06} - A Title.mp3", i % 300),
                title: "A Title of a Usual Length".into(),
                artist: format!("Some Artist {}", i % 300),
                album: "Some Album".into(),
                ..Line::default()
            };
            text.extend(serde_json::to_vec(&line).unwrap());
            text.push(b'\n');
        }
        let start = std::time::Instant::now();
        let plays = parse(&text);
        println!("{} plays, {} bytes: {:?}", plays.len(), text.len(), start.elapsed());
    }
}
