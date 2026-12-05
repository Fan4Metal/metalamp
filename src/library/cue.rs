//! CUE sheets: an album ripped as one file (an image, `Album.flac`) with a
//! `Album.cue` beside it saying where each track starts. Each track of a
//! sheet is a path of its own, the sheet's with `#` and the track's number
//! (`D:\Music\Album.cue#03`, [`track_path`]): the library, the playlist,
//! the plays and the loudness know it by that path, as any file's track;
//! what opens a file (the decoder, the tags, the covers, Explorer) takes
//! the image it is in ([`piece`], [`real_file`]).
//!
//! The library takes a sheet whose file holds two tracks or more (an
//! image, [`images`]) in place of that file; a sheet of one track a file
//! (the tracks ripped apart, with their gaps) is left out, its files being
//! the library's already. A sheet opened, dropped or in a playlist plays
//! whatever it lists.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use super::Track;
use super::scan::Found;

/// CD frames a second: a sheet's times are `mm:ss:ff`.
pub const FRAMES: u64 = 75;

/// The largest sheet read, in bytes: anything larger is something else.
const MOST: u64 = 1 << 20;

/// What a sheet says.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sheet {
    pub performer: String,
    pub title: String,
    /// `REM GENRE`, `REM DATE`, `REM DISCNUMBER`.
    pub genre: String,
    pub date: String,
    pub disc: u16,
    /// Its audio tracks in its order.
    pub tracks: Vec<Entry>,
}

/// A track of a sheet.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Entry {
    pub number: u16,
    pub title: String,
    pub performer: String,
    /// The `FILE` it starts in, as the sheet names it.
    pub file: String,
    /// Its `INDEX 01`, in CD frames from the file's start.
    pub start: u64,
    /// The next track's start in the same file (its gap, `INDEX 00`, is
    /// this track's end, as players play an image); none: the file's end.
    pub end: Option<u64>,
}

impl Sheet {
    /// A file of it holds two tracks or more: an album ripped whole.
    pub fn is_image(&self) -> bool {
        let mut seen = HashSet::new();
        self.tracks.iter().any(|t| !seen.insert(t.file.as_str()))
    }

    /// Its `REM DATE`'s year (`1994`, `1994-05-02`), 0 if none.
    pub fn year(&self) -> u16 {
        let digits: String = self.date.trim().chars().take(4).collect();
        digits.parse().ok().filter(|y| (1000..=2999).contains(y)).unwrap_or(0)
    }
}

/// The sheet in `text`. What it does not know is passed over; a track
/// without its `INDEX 01`, or of data, is left out, and so is a sheet
/// whose tracks in a file do not start one after another.
pub fn parse(text: &str) -> Sheet {
    let mut sheet = Sheet::default();
    let mut file = String::new();
    // The track being read: its fields; none before the first `TRACK`,
    // and none for a data track, whose fields go nowhere.
    let mut track: Option<Entry> = None;
    let mut in_track = false;
    let mut started = false;
    let finish = |track: Option<Entry>, started: bool, sheet: &mut Sheet| {
        if let Some(t) = track.filter(|_| started) {
            sheet.tracks.push(t);
        }
    };
    for line in text.trim_start_matches('\u{feff}').lines() {
        let line = line.trim();
        let (word, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        let rest = rest.trim();
        match word.to_ascii_uppercase().as_str() {
            "REM" if !in_track => {
                let (key, value) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
                let value = unquote(value);
                match key.to_ascii_uppercase().as_str() {
                    "GENRE" => sheet.genre = value,
                    "DATE" => sheet.date = value,
                    "DISCNUMBER" => sheet.disc = value.parse().unwrap_or(0),
                    _ => {}
                }
            }
            "PERFORMER" | "TITLE" => {
                let value = unquote(rest);
                let performer = word.eq_ignore_ascii_case("PERFORMER");
                match (&mut track, in_track) {
                    (Some(t), _) if performer => t.performer = value,
                    (Some(t), _) => t.title = value,
                    (None, true) => {}
                    (None, false) if performer => sheet.performer = value,
                    (None, false) => sheet.title = value,
                }
            }
            "FILE" => file = file_name(rest),
            "TRACK" => {
                finish(track.take(), started, &mut sheet);
                in_track = true;
                started = false;
                let mut parts = rest.split_whitespace();
                let number = parts.next().and_then(|n| n.parse().ok());
                let audio = parts.next().is_some_and(|k| k.eq_ignore_ascii_case("AUDIO"));
                track = match number {
                    Some(number) if audio => Some(Entry {
                        number,
                        ..Entry::default()
                    }),
                    _ => None,
                };
            }
            "INDEX" => {
                let mut parts = rest.split_whitespace();
                let index: Option<u32> = parts.next().and_then(|n| n.parse().ok());
                if let (Some(1), Some(at), Some(t)) =
                    (index, parts.next().and_then(time), track.as_mut())
                {
                    t.start = at;
                    t.file.clone_from(&file);
                    started = true;
                }
            }
            _ => {}
        }
    }
    finish(track, started, &mut sheet);
    let mut ordered = true;
    for i in 1..sheet.tracks.len() {
        let (before, after) = sheet.tracks.split_at_mut(i);
        let (last, next) = (&mut before[i - 1], &after[0]);
        if last.file == next.file {
            ordered &= next.start > last.start;
            last.end = Some(next.start);
        }
    }
    if !ordered {
        sheet.tracks.clear();
    }
    sheet
}

/// A value as written: within its quotes, or as it is.
fn unquote(value: &str) -> String {
    let value = value.trim();
    match value.strip_prefix('"') {
        Some(inner) => inner.split('"').next().unwrap_or("").to_owned(),
        None => value.to_owned(),
    }
}

/// `FILE`'s name: `"Album.flac" WAVE`, or without the quotes (the type
/// after the last space).
fn file_name(rest: &str) -> String {
    if rest.starts_with('"') {
        return unquote(rest);
    }
    match rest.rsplit_once(char::is_whitespace) {
        Some((name, _kind)) => name.trim().to_owned(),
        None => rest.to_owned(),
    }
}

/// `mm:ss:ff` in CD frames (the minutes may pass 99).
fn time(text: &str) -> Option<u64> {
    let mut parts = text.split(':').map(|p| p.parse::<u64>().ok());
    let (m, s, f) = (parts.next()??, parts.next()??, parts.next()??);
    (parts.next().is_none() && s < 60 && f < FRAMES).then_some((m * 60 + s) * FRAMES + f)
}

/// A sheet's text: UTF-8 (with or without its BOM), UTF-16 with its BOM,
/// else the ANSI code page of Windows (EAC's sheets of old, in Windows-1251
/// on a Russian system).
pub fn text_of(bytes: &[u8]) -> String {
    let utf16 = |rest: &[u8], from: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = rest.as_chunks::<2>().0.iter().map(|b| from(*b)).collect();
        String::from_utf16_lossy(&units)
    };
    if let Some(rest) = bytes.strip_prefix(b"\xEF\xBB\xBF") {
        String::from_utf8_lossy(rest).into_owned()
    } else if let Some(rest) = bytes.strip_prefix(b"\xFF\xFE") {
        utf16(rest, u16::from_le_bytes)
    } else if let Some(rest) = bytes.strip_prefix(b"\xFE\xFF") {
        utf16(rest, u16::from_be_bytes)
    } else {
        match std::str::from_utf8(bytes) {
            Ok(text) => text.to_owned(),
            Err(_) => crate::win::from_ansi(bytes),
        }
    }
}

/// The sheet at `cue`, if it can be read.
pub fn read(cue: &Path) -> Option<Sheet> {
    let meta = std::fs::metadata(cue).ok()?;
    if !meta.is_file() || meta.len() > MOST {
        return None;
    }
    Some(parse(&text_of(&std::fs::read(cue).ok()?)))
}

/// Whether `path` is a sheet, by its extension.
pub fn is_cue(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("cue"))
}

/// The path of the track `number` of the sheet at `cue`.
pub fn track_path(cue: &Path, number: u16) -> PathBuf {
    let mut path = cue.as_os_str().to_owned();
    path.push(format!("#{number:02}"));
    PathBuf::from(path)
}

/// The sheet and the track's number of a track's path ([`track_path`]).
pub fn split(path: &Path) -> Option<(PathBuf, u16)> {
    let text = path.to_str()?;
    let (cue, number) = text.rsplit_once('#')?;
    if number.is_empty() || number.len() > 3 || !number.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let extension = cue.get(cue.len().checked_sub(4)?..)?;
    if !extension.eq_ignore_ascii_case(".cue") {
        return None;
    }
    Some((PathBuf::from(cue), number.parse().ok()?))
}

/// Whether `path` is a sheet's track ([`track_path`]).
pub fn is_track(path: &Path) -> bool {
    split(path).is_some()
}

/// Whether `path` is played: an audio file or a sheet's track.
pub fn playable(path: &Path) -> bool {
    crate::filetypes::is_audio(path) || is_track(path)
}

/// The audio file a sheet at `cue` names `name`: as named, else of its
/// name with another audio extension (an image converted from WAV or APE
/// to FLAC, the sheet left as it was), else of the sheet's own name.
pub fn audio_file(cue: &Path, name: &str) -> Option<PathBuf> {
    let dir = cue.parent()?;
    let named = dir.join(name.replace('/', "\\"));
    if crate::filetypes::is_audio(&named) && named.is_file() {
        return Some(named);
    }
    let stems = [named.file_stem(), cue.file_stem()];
    let parent = named.parent().unwrap_or(dir);
    for (stem, dir) in stems.into_iter().zip([parent, dir]) {
        let Some(stem) = stem else { continue };
        for extension in crate::filetypes::AUDIO_EXTENSIONS {
            let mut file = stem.to_owned();
            file.push(".");
            file.push(extension);
            let path = dir.join(file);
            if path.is_file() {
                return Some(path);
            }
        }
    }
    None
}

/// Where a sheet's track is: its file and its place in it, in CD frames.
#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    pub file: PathBuf,
    pub start: u64,
    pub end: Option<u64>,
}

/// The place of the track at `path` ([`track_path`]); none for another
/// path, or a sheet that cannot be read or no longer lists it.
pub fn piece(path: &Path) -> Option<Piece> {
    let (cue, number) = split(path)?;
    let sheet = read(&cue)?;
    let entry = sheet.tracks.iter().find(|t| t.number == number)?;
    Some(Piece {
        file: audio_file(&cue, &entry.file)?,
        start: entry.start,
        end: entry.end,
    })
}

/// The file to open for `path`: a sheet's track's image (the sheet itself
/// when its file is not found), else `path` itself.
pub fn real_file(path: &Path) -> PathBuf {
    match split(path) {
        Some((cue, _)) => piece(path).map_or(cue, |p| p.file),
        None => path.to_path_buf(),
    }
}

/// A sheet taken by the library in place of the files it names.
pub struct Image {
    pub cue: PathBuf,
    pub sheet: Sheet,
    /// Its files as found, by the names the sheet gives them; tracks of a
    /// file not found are left out of `sheet`.
    pub files: Vec<(String, Found)>,
    /// When it changed: the latest time of the sheet and its files (its
    /// tracks' `mtime`, by which a scan knows them unchanged).
    pub stamp: u64,
}

impl Image {
    /// Its files' bytes (its tracks' sizes add up to it).
    fn bytes(&self) -> u64 {
        self.files.iter().map(|(_, f)| f.size).sum()
    }
}

/// The sheets among `cues` the library takes ([`Sheet::is_image`]), their
/// files looked up among `found` (else on the disk). A file named by more
/// than one sheet (`Album.cue` and `Album (UTF-8).cue`) is taken with the
/// one of its name, else the first by path.
pub fn images(cues: &[Found], found: &[Found]) -> Vec<Image> {
    let by_path: HashMap<String, &Found> = found
        .iter()
        .map(|f| (f.path.to_string_lossy().to_lowercase(), f))
        .collect();
    let mut read: Vec<Candidate> = Vec::new();
    for cue in cues {
        let Some(sheet) = read_sheet(&cue.path).filter(Sheet::is_image) else {
            continue;
        };
        let mut files: Vec<(String, Found)> = Vec::new();
        for t in &sheet.tracks {
            if files.iter().any(|(name, _)| *name == t.file) {
                continue;
            }
            let Some(path) = audio_file(&cue.path, &t.file) else {
                continue;
            };
            let found = match by_path.get(&path.to_string_lossy().to_lowercase()) {
                Some(f) => Found {
                    path: f.path.clone(),
                    size: f.size,
                    mtime: f.mtime,
                },
                None => match found_at(path) {
                    Some(f) => f,
                    None => continue,
                },
            };
            files.push((t.file.clone(), found));
        }
        let mut sheet = sheet;
        sheet
            .tracks
            .retain(|t| files.iter().any(|(name, _)| *name == t.file));
        if !sheet.tracks.is_empty() {
            read.push((cue, sheet, files));
        }
    }
    // The sheet of the file's own name first, then by path.
    let own = |cue: &Path, files: &[(String, Found)]| {
        files
            .iter()
            .any(|(_, f)| f.path.file_stem() == cue.file_stem())
    };
    read.sort_by(|a, b| {
        own(&b.0.path, &b.2)
            .cmp(&own(&a.0.path, &a.2))
            .then_with(|| a.0.path.cmp(&b.0.path))
    });
    let mut taken: HashSet<String> = HashSet::new();
    let mut images = Vec::new();
    for (cue, sheet, files) in read {
        let keys: Vec<String> = files
            .iter()
            .map(|(_, f)| f.path.to_string_lossy().to_lowercase())
            .collect();
        if keys.iter().any(|k| taken.contains(k)) {
            continue;
        }
        taken.extend(keys);
        let stamp = files.iter().map(|(_, f)| f.mtime).fold(cue.mtime, u64::max);
        images.push(Image {
            cue: cue.path.clone(),
            sheet,
            files,
            stamp,
        });
    }
    images.sort_by(|a, b| a.cue.cmp(&b.cue));
    images
}

/// A sheet found, what it says and its files (`images`).
type Candidate<'a> = (&'a Found, Sheet, Vec<(String, Found)>);

/// The sheet at `cue` under `guard::catch`: a file of the user's.
fn read_sheet(cue: &Path) -> Option<Sheet> {
    crate::guard::catch(cue, || read(cue)).flatten()
}

/// The file at `path` with its size and time, if it is one.
fn found_at(path: PathBuf) -> Option<Found> {
    let meta = std::fs::metadata(&path).ok().filter(std::fs::Metadata::is_file)?;
    Some(Found {
        mtime: mtime_of(&meta),
        size: meta.len(),
        path,
    })
}

fn mtime_of(meta: &std::fs::Metadata) -> u64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs())
}

/// The tracks of `images`: as `known` when an image's tracks are all
/// there, of its stamp, adding up to its bytes (unless `read_all`), else
/// read anew (its files' tags and properties), each keeping the day it
/// came into the library (`now` for a new one; its stamp on a library's
/// first scan, `first_scan`). An image whose files cannot be read now
/// keeps what was known of it. Also how many tracks were read.
pub fn read_images(
    images: &[Image],
    known: &HashMap<&Path, &Track>,
    read_all: bool,
    first_scan: bool,
    now: u64,
) -> (Vec<Track>, usize) {
    let mut tracks = Vec::new();
    let mut read = 0;
    for image in images {
        let paths: Vec<PathBuf> = image
            .sheet
            .tracks
            .iter()
            .map(|t| track_path(&image.cue, t.number))
            .collect();
        let was: Vec<&Track> = paths
            .iter()
            .filter_map(|p| known.get(p.as_path()).copied())
            .collect();
        let unchanged = was.len() == paths.len()
            && was.iter().all(|t| t.mtime == image.stamp)
            && was.iter().map(|t| t.size).sum::<u64>() == image.bytes();
        if unchanged && !read_all {
            tracks.extend(was.into_iter().cloned());
            continue;
        }
        match tracks_of(image) {
            Some(new) => {
                read += new.len();
                tracks.extend(new.into_iter().map(|mut t| {
                    t.added = match known.get(t.path.as_path()) {
                        Some(old) => old.added_or_mtime(),
                        None if first_scan => image.stamp,
                        None => now,
                    };
                    t
                }));
            }
            None => tracks.extend(was.into_iter().cloned()),
        }
    }
    (tracks, read)
}

/// The tracks of `image`, its files' tags and properties read; none when
/// a file cannot be read now.
pub fn tracks_of(image: &Image) -> Option<Vec<Track>> {
    let mut files: HashMap<&str, Track> = HashMap::new();
    for (name, f) in &image.files {
        let read = crate::guard::catch(&f.path, || super::tags::read(&f.path, f.size, f.mtime));
        files.insert(name.as_str(), read.flatten()?);
    }
    Some(build(image, &files))
}

/// The tracks of `image`, each file's own `Track` (its tags and
/// properties) in `files` by the sheet's name of it.
fn build(image: &Image, files: &HashMap<&str, Track>) -> Vec<Track> {
    let sheet = &image.sheet;
    let or = |a: &str, b: &str| if a.trim().is_empty() { b } else { a }.trim().to_owned();
    let mut tracks: Vec<Track> = Vec::new();
    // Each file's bytes given to its tracks so far.
    let mut given: HashMap<&str, u64> = HashMap::new();
    for (i, e) in sheet.tracks.iter().enumerate() {
        let Some(file) = files.get(e.file.as_str()) else {
            continue;
        };
        let file_ms = u64::from(file.duration_ms);
        let start_ms = e.start * 1000 / FRAMES;
        let end_ms = e
            .end
            .map_or(file_ms, |end| end * 1000 / FRAMES)
            .max(start_ms);
        let duration_ms = end_ms - start_ms;
        // The file's bytes shared out by the length; the last track of the
        // file takes what is left, so the tracks add up to the file.
        let last_of_file = sheet.tracks.get(i + 1).is_none_or(|n| n.file != e.file);
        let before = given.entry(e.file.as_str()).or_default();
        let size = if last_of_file {
            file.size.saturating_sub(*before)
        } else if file_ms > 0 {
            ((u128::from(file.size) * u128::from(duration_ms) / u128::from(file_ms)) as u64)
                .min(file.size.saturating_sub(*before))
        } else {
            0
        };
        *before += size;
        let mut track = Track {
            path: track_path(&image.cue, e.number),
            size,
            mtime: image.stamp,
            title: or(&e.title, ""),
            artist: or(&e.performer, &or(&sheet.performer, &file.artist)),
            album_artist: or(&sheet.performer, &file.album_artist),
            album: or(&sheet.title, &file.album),
            year: match sheet.year() {
                0 => file.year,
                year => year,
            },
            track: e.number,
            disc: match sheet.disc {
                0 => file.disc,
                disc => disc,
            },
            genre: or(&sheet.genre, &file.genre),
            duration_ms: duration_ms.min(u64::from(u32::MAX)) as u32,
            bitrate: file.bitrate,
            sample_rate: file.sample_rate,
            channels: file.channels,
            has_cover: file.has_cover,
            added: 0,
            filed: None,
        };
        if track.title.is_empty() {
            track.title = format!("{:02}", e.number);
        }
        super::tags::fill_from_names(&mut track);
        tracks.push(track);
    }
    tracks
}

/// The image of the sheet at `cue` as a scan would take it, whatever its
/// tracks are (a sheet of one track a file too): for a track played from
/// outside the library.
fn image_at(cue: &Path) -> Option<Image> {
    let cue_found = found_at(cue.to_path_buf())?;
    let mut sheet = read_sheet(cue)?;
    let mut files: Vec<(String, Found)> = Vec::new();
    for t in &sheet.tracks {
        if files.iter().any(|(name, _)| *name == t.file) {
            continue;
        }
        if let Some(found) = audio_file(cue, &t.file).and_then(found_at) {
            files.push((t.file.clone(), found));
        }
    }
    sheet
        .tracks
        .retain(|t| files.iter().any(|(name, _)| *name == t.file));
    let stamp = files.iter().map(|(_, f)| f.mtime).fold(cue_found.mtime, u64::max);
    Some(Image {
        cue: cue.to_path_buf(),
        sheet,
        files,
        stamp,
    })
}

/// The track at `path` ([`track_path`]) as its sheet and its file give it.
pub fn read_track(path: &Path) -> Option<Track> {
    let (cue, _) = split(path)?;
    tracks_of(&image_at(&cue)?)?
        .into_iter()
        .find(|t| t.path == path)
}

/// The tracks a sheet lists whose files are there, as paths
/// ([`track_path`]): a sheet opened or dropped.
pub fn tracks_in(cue: &Path) -> Vec<PathBuf> {
    image_at(cue).map_or_else(Vec::new, |image| {
        image
            .sheet
            .tracks
            .iter()
            .map(|t| track_path(cue, t.number))
            .collect()
    })
}

/// `files` (of a folder walked, in their order) with the files of the
/// images among `cues` replaced by their tracks, where the image's first
/// file was: a folder dropped plays an image's tracks, not the image.
pub fn with_images(files: Vec<PathBuf>, cues: &[PathBuf]) -> Vec<PathBuf> {
    let found = |paths: &[PathBuf]| -> Vec<Found> {
        paths
            .iter()
            .map(|p| Found {
                path: p.clone(),
                size: 0,
                mtime: 0,
            })
            .collect()
    };
    let images = images(&found(cues), &found(&files));
    if images.is_empty() {
        return files;
    }
    let mut of_file: HashMap<String, usize> = HashMap::new();
    for (i, image) in images.iter().enumerate() {
        for (_, f) in &image.files {
            of_file.insert(f.path.to_string_lossy().to_lowercase(), i);
        }
    }
    let mut placed = vec![false; images.len()];
    let mut out = Vec::with_capacity(files.len());
    for file in files {
        match of_file.get(&file.to_string_lossy().to_lowercase()) {
            Some(&i) => {
                if !std::mem::replace(&mut placed[i], true) {
                    let image = &images[i];
                    out.extend(
                        image
                            .sheet
                            .tracks
                            .iter()
                            .map(|t| track_path(&image.cue, t.number)),
                    );
                }
            }
            None => out.push(file),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHEET: &str = r#"REM GENRE Rock
REM DATE 1994
REM DISCID C00FF10E
REM COMMENT "ExactAudioCopy v0.99pb5"
PERFORMER "Whitesnake"
TITLE "Greatest Hits"
FILE "Whitesnake - Greatest Hits.flac" WAVE
  TRACK 01 AUDIO
    TITLE "Still Of The Night"
    PERFORMER "Whitesnake"
    INDEX 00 00:00:00
    INDEX 01 00:00:32
  TRACK 02 AUDIO
    TITLE "Here I Go Again"
    PERFORMER "Whitesnake"
    INDEX 00 06:39:05
    INDEX 01 06:39:07
  TRACK 03 AUDIO
    TITLE "Is This Love"
    INDEX 01 63:26:55
"#;

    #[test]
    fn a_sheet_is_read() {
        let sheet = parse(SHEET);
        assert_eq!(sheet.performer, "Whitesnake");
        assert_eq!(sheet.title, "Greatest Hits");
        assert_eq!(sheet.genre, "Rock");
        assert_eq!(sheet.year(), 1994);
        assert_eq!(sheet.tracks.len(), 3);
        let first = &sheet.tracks[0];
        assert_eq!(first.number, 1);
        assert_eq!(first.title, "Still Of The Night");
        assert_eq!(first.file, "Whitesnake - Greatest Hits.flac");
        assert_eq!(first.start, 32);
        // To the next track's INDEX 01: its gap is this track's end.
        assert_eq!(first.end, Some((6 * 60 + 39) * 75 + 7));
        assert_eq!(sheet.tracks[2].start, (63 * 60 + 26) * 75 + 55);
        assert_eq!(sheet.tracks[2].end, None);
        assert_eq!(sheet.tracks[2].performer, "");
        assert!(sheet.is_image());
    }

    #[test]
    fn odd_sheets() {
        // Unquoted values, lower case, a data track, a track without its
        // INDEX 01, files of one track each.
        let sheet = parse(
            "performer Band\nfile a.wav wave\ntrack 1 audio\ntitle One\nindex 1 0:0:0\n\
             TRACK 2 MODE1/2352\nTITLE Data\nINDEX 01 01:00:00\n\
             FILE \"b c.wav\" WAVE\nTRACK 3 AUDIO\nINDEX 00 00:00:00\n\
             TRACK 4 AUDIO\nTITLE Four\nINDEX 01 00:02:00\n",
        );
        let found: Vec<(u16, &str, &str, u64)> = sheet
            .tracks
            .iter()
            .map(|t| (t.number, t.title.as_str(), t.file.as_str(), t.start))
            .collect();
        assert_eq!(found, [(1, "One", "a.wav", 0), (4, "Four", "b c.wav", 150)]);
        assert_eq!(sheet.performer, "Band");
        assert!(!sheet.is_image());
        // Tracks of a file that do not follow one another: no sheet.
        let back = parse("FILE a.wav WAVE\nTRACK 01 AUDIO\nINDEX 01 01:00:00\nTRACK 02 AUDIO\nINDEX 01 00:30:00\n");
        assert!(back.tracks.is_empty());
        assert_eq!(time("74:59:74"), Some((74 * 60 + 59) * 75 + 74));
        assert_eq!(time("00:60:00"), None);
        assert_eq!(time("1:2"), None);
    }

    #[test]
    fn texts_in_any_encoding() {
        assert_eq!(text_of(b"\xEF\xBB\xBFTITLE"), "TITLE");
        assert_eq!(text_of("TITLE \"Ария\"".as_bytes()), "TITLE \"Ария\"");
        assert_eq!(text_of(b"\xFF\xFEA\x00\x10\x04"), "AА");
        assert_eq!(text_of(b"\xFE\xFF\x00A"), "A");
        if unsafe { windows_sys::Win32::Globalization::GetACP() } == 1251 {
            assert_eq!(text_of(b"\xc0\xf0\xe8\xff"), "Ария");
        }
    }

    #[test]
    fn track_paths() {
        let cue = Path::new(r"D:\Music\#1 Hits\Album.CUE");
        let path = track_path(cue, 3);
        assert_eq!(path, PathBuf::from(r"D:\Music\#1 Hits\Album.CUE#03"));
        assert_eq!(split(&path), Some((cue.to_path_buf(), 3)));
        assert_eq!(path.parent(), Some(Path::new(r"D:\Music\#1 Hits")));
        assert!(playable(&path));
        assert!(!is_track(Path::new(r"D:\a.mp3#03")));
        assert!(!is_track(Path::new(r"D:\a.cue#")));
        assert!(!is_track(Path::new(r"D:\a.cue#x1")));
        assert!(!is_track(Path::new(r"D:\a.cue")));
        assert!(!crate::filetypes::is_audio(&path));
    }

    /// A folder with an image, its sheet twice (in two encodings) and a
    /// file of its own: the image's tracks in its place, once.
    #[test]
    fn images_take_the_place_of_their_files() {
        let dir = std::env::temp_dir().join(format!("metalamp_cue_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // The sheet names a WAV, the image is a FLAC now.
        let sheet = SHEET.replace(".flac", ".wav");
        std::fs::write(dir.join("Whitesnake - Greatest Hits.cue"), &sheet).unwrap();
        std::fs::write(dir.join("Whitesnake - Greatest Hits (UTF-8).cue"), &sheet).unwrap();
        std::fs::write(dir.join("Whitesnake - Greatest Hits.flac"), b"").unwrap();
        std::fs::write(dir.join("bonus.mp3"), b"").unwrap();
        let cue = dir.join("Whitesnake - Greatest Hits.cue");
        let files = vec![
            dir.join("bonus.mp3"),
            dir.join("Whitesnake - Greatest Hits.flac"),
        ];
        let cues = vec![dir.join("Whitesnake - Greatest Hits (UTF-8).cue"), cue.clone()];
        let played = with_images(files, &cues);
        assert_eq!(
            played,
            [
                dir.join("bonus.mp3"),
                track_path(&cue, 1),
                track_path(&cue, 2),
                track_path(&cue, 3)
            ]
        );
        assert_eq!(
            piece(&track_path(&cue, 2)),
            Some(Piece {
                file: dir.join("Whitesnake - Greatest Hits.flac"),
                start: (6 * 60 + 39) * 75 + 7,
                end: Some((63 * 60 + 26) * 75 + 55),
            })
        );
        assert_eq!(
            real_file(&track_path(&cue, 1)),
            dir.join("Whitesnake - Greatest Hits.flac")
        );
        assert_eq!(piece(&track_path(&cue, 9)), None);
        assert_eq!(tracks_in(&cue).len(), 3);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn tracks_take_the_sheet_then_the_file() {
        let image = Image {
            cue: PathBuf::from(r"D:\Music\Whitesnake\(1994) Greatest Hits\Album.cue"),
            sheet: parse(SHEET),
            files: vec![(
                "Whitesnake - Greatest Hits.flac".into(),
                Found {
                    path: PathBuf::from(r"D:\Music\Whitesnake\(1994) Greatest Hits\Album.flac"),
                    size: 1_000_000,
                    mtime: 5,
                },
            )],
            stamp: 7,
        };
        let file = Track {
            size: 1_000_000,
            duration_ms: 4_000_000,
            genre: "Hard Rock".into(),
            bitrate: 900,
            sample_rate: 44100,
            channels: 2,
            has_cover: true,
            ..Track::default()
        };
        let files = HashMap::from([("Whitesnake - Greatest Hits.flac", file)]);
        let tracks = build(&image, &files);
        assert_eq!(tracks.len(), 3);
        let t = &tracks[1];
        assert_eq!(t.path, track_path(&image.cue, 2));
        assert_eq!(
            (t.title.as_str(), t.artist.as_str(), t.album.as_str()),
            ("Here I Go Again", "Whitesnake", "Greatest Hits")
        );
        assert_eq!((t.album_artist.as_str(), t.genre.as_str()), ("Whitesnake", "Rock"));
        assert_eq!((t.year, t.track, t.mtime), (1994, 2, 7));
        assert_eq!(t.duration_ms, 3_806_733 - 399_093);
        assert!(t.has_cover && t.sample_rate == 44100);
        // The third has no performer of its own: the sheet's.
        assert_eq!(tracks[2].artist, "Whitesnake");
        assert_eq!(tracks[2].duration_ms, 4_000_000 - 3_806_733);
        assert_eq!(tracks.iter().map(|t| t.size).sum::<u64>(), 1_000_000);
        // Known as they are: taken without reading; another stamp: read.
        let known: HashMap<&Path, &Track> = tracks.iter().map(|t| (t.path.as_path(), t)).collect();
        let (kept, read) = read_images(std::slice::from_ref(&image), &known, false, false, 9);
        assert_eq!((kept.len(), read), (3, 0));
    }
}
