//! The file info window, which edits the tags too: a click on the player
//! bar's cover opens it for the track heard, I, Alt+3 or the context menus
//! of the tracks and the playlist for the track selected; Ctrl+E and "Edit
//! tags…" open it editing the files selected. The cover, the title, the
//! artist, the album (a link to all its tracks) with the year, the genre
//! and the track's place, the rating and the plays, the audio properties
//! as chips and Play, Add to playlist, Spectrum, Show in folder on top;
//! under them the tag's main fields (all of them) and its others in panels
//! of cells, a name over each value, the lyrics in a tab, the file's
//! folder and name, encoder, ReplayGain and pictures; the text can be
//! selected and copied. Several files are shown one at a time (‹ ›) or all
//! at once: as an album (the album, its artist, length and chips on top,
//! Play, Add to playlist, Show in folder, the track list from the library's
//! index, the tags every file shares and the fields they differ in named),
//! and while editing, the main fields with the value the files share or
//! "(different)", and the files' names.
//!
//! Editing ("Edit" or Ctrl+E, `Form`): the main fields and the other fields
//! the tag has become text fields, read with `library::edit` on a thread;
//! a field the files differ in is left alone unless typed in; Save (Enter
//! with no field focused) writes only the fields typed in, on a thread; a
//! file that cannot be written (in use, a format lofty does not write) is
//! named under the fields and the others are written; Cancel or Esc gives
//! up. Going to another file saves first. The library reads the files
//! written again (`App`).
//!
//! The cover (a click or the right button opens its menu): a picture
//! chosen in a dialog, one found on the internet (`ui::cover_search`), the
//! folder's picture or one dropped on the window
//! becomes the files' front cover, or the cover is removed; written with
//! the fields (`edit::CoverChange`), made smaller first when the setting
//! says (`covers::for_tag`), and shown meanwhile. Not editing, these start
//! it. "Save as folder.jpg" writes the cover shown into the folder at once.
//!
//! The cross, Esc, Enter or a click outside closes it; while editing only
//! the cross (typing is not lost by a slip). When the program's window
//! cannot hold it (the player and playlist layout), it is a window of its
//! own, as the settings are. The file is read on a thread of its own
//! (`library::details`).

use crate::ui::font;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex};

use egui::{Key, RichText, TextureHandle, Ui, vec2};
use lofty::picture::PictureType;
use lofty::prelude::ItemKey;

use crate::audio::Releaser;
use crate::format;
use crate::keymap::{Action, Cmd, Keymap};
use crate::library::details::{self, Details};
use crate::library::edit::{self, Changes, CoverChange, Values};
use crate::palette;
use crate::settings::{CoverSide, Id3Version};

type Read = (PathBuf, Result<Details, String>);

const WIDTH: f32 = 720.0;
/// The cover's side in the window, in points.
const COVER: f32 = 150.0;

/// The main fields in the order taggers show them; the short ones two a
/// line.
enum Line {
    One(edit::Key),
    Two(edit::Key, edit::Key),
}
const MAIN: [Line; 8] = [
    Line::One(edit::Key::Title),
    Line::One(edit::Key::Artist),
    Line::One(edit::Key::Album),
    Line::One(edit::Key::AlbumArtist),
    Line::One(edit::Key::Composer),
    Line::Two(edit::Key::Year, edit::Key::Genre),
    Line::Two(edit::Key::Track, edit::Key::Disc),
    Line::One(edit::Key::Comment),
];
/// The width of the first value of a line of two, in points.
const SHORT: f32 = 150.0;
/// The names' column at most, in points; a longer name is cut.
const MAX_NAME: f32 = 190.0;
/// The row of Cancel and Save under the fields while editing, in points.
const FOOTER: f32 = 44.0;
/// The tabs' row, in points: as high as the lyrics' tools in it.
const TAB_ROW: f32 = 20.0;
/// The files that could not be read or written, at most, in points.
const ERRORS: f32 = 70.0;

/// The window of its own: its title (by which it is found) and height.
fn window_title() -> &'static str {
    tr!("File info", "Сведения о файле")
}
const WINDOW_HEIGHT: f32 = 640.0;

#[derive(Default)]
pub struct InfoView {
    pub open: bool,
    /// Opened this frame: the key that opened it must not close it.
    fresh: bool,
    /// The files opened (the selection), at least one while open.
    paths: Vec<PathBuf>,
    /// The one shown, or none: all of them at once (several only).
    at: Option<usize>,
    /// What LRCLIB gave each file while all of them were edited, kept while
    /// one of them is shown (in `paths`' order; empty: nothing asked or
    /// it is the form's): a file's lyrics found go into its field when it
    /// is edited, to be looked at before they are written.
    lrclib_found: Vec<Found>,
    /// The file whose details are asked for: the one shown (with all of
    /// them, the first, for its cover).
    wanted: Option<PathBuf>,
    /// What was read of it (or of the file before, until it is read).
    shown: Option<Read>,
    cover: Option<(PathBuf, TextureHandle)>,
    /// To the reading thread, started with the first file asked for.
    requests: Option<Sender<PathBuf>>,
    results: Option<Receiver<Read>>,
    /// The fields as `edit` reads and writes them: of all the files shown
    /// at once, or of the one edited.
    form: Option<Form>,
    /// Forms still writing when another file was opened (the main window
    /// stays interactive beside a window of its own): polled for what
    /// they wrote, then dropped.
    finishing: Vec<Form>,
    editing: bool,
    /// Where to go once the fields typed in are written (`go`).
    then: Option<Option<usize>>,
    /// In a window of its own (decided as it opens), and its handle once
    /// found.
    windowed: bool,
    window: super::OwnWindow,
    /// Has the player close the files written meanwhile (`new`).
    releaser: Option<Releaser>,
    /// The largest side of a cover put into the tags: the setting, set by
    /// the app each frame and chosen in the cover's menu, which the app
    /// keeps.
    pub cover_side: CoverSide,
    /// How an MP3's tags are written: the settings', set by the app each
    /// frame.
    pub write_tags: edit::WriteTags,
    /// LRCLIB may be asked for lyrics while editing (the setting, set by
    /// the app each frame).
    pub lrclib: bool,
    /// The library's genres, offered by the genre's field (`set_library`),
    /// and the library they are of.
    genres: Vec<String>,
    genres_of: Option<u64>,
    /// A picture is to be chosen for the cover: the app shows the dialog
    /// and hands its answer to `cover_from`.
    pub pick_cover: bool,
    /// The picture chosen in that dialog, or found on the internet, taken
    /// in `show`.
    cover_picked: Option<Picked>,
    /// A cover is to be looked for on the internet: the app opens the
    /// window for it and hands the picture taken to `cover_found`.
    pub find_cover: Option<super::cover_search::Target>,
    /// That window lies over this one and has the keys (set by the app
    /// each frame).
    pub covered: bool,
    /// A text file is to be chosen for the lyrics: the app shows the
    /// dialog and hands its answer to `lyrics_from`.
    pub pick_lyrics: bool,
    /// The text file chosen in that dialog, taken in `show`.
    lyrics_file: Option<PathBuf>,
    /// A `folder.jpg` was saved into this folder: the app makes its
    /// albums' covers again.
    pub folder_saved: Option<PathBuf>,
    /// A picture made ready for the tags, or a `folder.jpg` saved, on a
    /// thread.
    cover_job: Option<Receiver<CoverDone>>,
    /// What became of the last of them: a text and whether it is an error.
    cover_note: Option<(String, bool)>,
    /// The cover shown large over the window (a click on it).
    zoom: Option<Zoom>,
    /// The track's spectrum in a window of its own (the "Spectrum" button),
    /// which stays open when this one closes.
    spectrum: super::track_spectrum::SpectrumWindow,
    /// Several files: their lines of the track list and what they come to,
    /// from the library's index (`set_library`), made again for each
    /// library.
    album: Option<AlbumRows>,
    /// The track heard (`set_heard`), marked in the track list.
    heard: Option<PathBuf>,
    /// The files to play from the one given ("Play", a track's play
    /// button): the app takes it after `show`.
    pub play: Option<Play>,
    /// The files to add to the playlist's end: the app takes it.
    pub enqueue: Option<Vec<PathBuf>>,
    /// The file shown: its album in the library (`set_library`), for the
    /// top's link to it and its place in it.
    place: Option<Place>,
    /// The file shown: its plays and rating (`set_stats`).
    stat: Option<crate::library::stats::Stat>,
    /// All the files at once: each one's plays and rating, in `paths`'
    /// order (`set_stats`; empty while one file is shown).
    stats: Vec<crate::library::stats::Stat>,
    /// A rating given to the file shown, or to a track of the list: the
    /// app takes it after `show`.
    pub rate: Option<(PathBuf, u8)>,
    /// One file's body at its tallest since the window opened (or editing
    /// started or stopped): the others are as tall, so going through the
    /// files with fields of their own does not make the window jump.
    kept_height: f32,
}

/// "Play" asked for: the playlist becomes `paths`, played from `start`;
/// `in_playlist`: the track's own page asked, so a track the playlist
/// holds is played there instead.
pub struct Play {
    pub paths: Vec<PathBuf>,
    pub start: usize,
    pub in_playlist: bool,
}

/// The file shown in the library's index: its album's tracks, which it
/// is, and the discs.
#[derive(Debug, PartialEq)]
struct Place {
    path: PathBuf,
    generation: u64,
    /// The album's tracks in its order.
    paths: Vec<PathBuf>,
    /// The file's place among them.
    at: usize,
    /// Its disc, and the album's tracks on that disc.
    disc: u16,
    on_disc: usize,
    /// The album has more than one disc.
    discs: bool,
}

impl Place {
    fn of(library: &crate::library::Library, path: &Path) -> Option<Place> {
        let id = library.track_at(path)?;
        let album = library.albums.get(*library.album_of.get(id as usize)? as usize)?;
        let at = album.tracks.iter().position(|&t| t == id)?;
        let track = |t: crate::library::TrackId| &library.tracks[t as usize];
        let disc = track(id).disc;
        let mut discs: Vec<u16> = album.tracks.iter().map(|&t| track(t).disc).collect();
        let on_disc = discs.iter().filter(|&&d| d == disc).count();
        discs.sort_unstable();
        discs.dedup();
        Some(Place {
            path: path.to_path_buf(),
            generation: library.generation,
            paths: album.tracks.iter().map(|&t| track(t).path.clone()).collect(),
            at,
            disc,
            on_disc,
            discs: discs.len() > 1,
        })
    }
}

/// A file's line in the track list of several files: its tags from the
/// library's index (a file it does not hold: its name).
#[derive(Debug, PartialEq)]
struct Row {
    title: String,
    artist: String,
    track: u16,
    disc: u16,
    /// 0: not known.
    duration_ms: u32,
}

/// Several files as an album: each one's line, and what they come to.
#[derive(Debug)]
struct AlbumRows {
    /// The library they were read from (`Library::generation`).
    generation: u64,
    rows: Vec<Row>,
    /// The length of all of them, when the library holds each.
    duration_ms: Option<u64>,
    /// The album, its artist, year and genre, when every file is the
    /// library's and they share it (empty otherwise): the top of the
    /// window says them while the tags are read.
    common: [String; 4],
    /// The files' artists differ (a compilation): each line says its own.
    various: bool,
    /// The format, the bit rate, the sample rate, the channels and the
    /// size of all of them.
    chips: Vec<String>,
}

impl AlbumRows {
    /// The lines of `paths` from `library`, and what they come to.
    fn of(library: &crate::library::Library, paths: &[PathBuf]) -> AlbumRows {
        use crate::library::cue;
        let tracks: Vec<Option<&crate::library::Track>> = paths
            .iter()
            .map(|p| library.track_at(p).map(|id| &library.tracks[id as usize]))
            .collect();
        let rows = paths
            .iter()
            .zip(&tracks)
            .map(|(path, track)| match track {
                Some(t) => Row {
                    title: if t.title.trim().is_empty() {
                        stem(path)
                    } else {
                        t.title.clone()
                    },
                    artist: t.artist.clone(),
                    track: t.track,
                    disc: t.disc,
                    duration_ms: t.duration_ms,
                },
                None => Row {
                    title: stem(path),
                    artist: String::new(),
                    track: 0,
                    disc: 0,
                    duration_ms: 0,
                },
            })
            .collect();
        let known: Vec<&crate::library::Track> = tracks.iter().flatten().copied().collect();
        let all_known = !known.is_empty() && known.len() == paths.len();
        // One value shared by every file, else none.
        fn shared<T: PartialEq + Clone>(mut values: impl Iterator<Item = T>) -> Option<T> {
            let first = values.next()?;
            values.all(|v| v == first).then_some(first)
        }
        let common_of = |f: fn(&crate::library::Track) -> String| {
            if all_known {
                shared(known.iter().map(|t| f(t))).unwrap_or_default()
            } else {
                String::new()
            }
        };
        let common = [
            common_of(|t| t.album.clone()),
            common_of(|t| t.filed_artist().to_owned()),
            common_of(|t| if t.year > 0 { t.year.to_string() } else { String::new() }),
            common_of(|t| t.genre.clone()),
        ];
        let various = shared(known.iter().map(|t| t.artist.to_lowercase())).is_none();
        let mut chips = Vec::new();
        let mut formats: Vec<String> = Vec::new();
        for path in paths {
            let name = cue::format_name(path);
            if !name.is_empty() && !formats.contains(&name) {
                formats.push(name);
            }
        }
        if !formats.is_empty() {
            chips.push(formats.join(" / "));
        }
        let rates: Vec<u32> = known.iter().map(|t| t.bitrate).filter(|&b| b > 0).collect();
        if let (Some(&lo), Some(&hi)) = (rates.iter().min(), rates.iter().max()) {
            chips.push(if lo == hi {
                format::bitrate(lo)
            } else {
                tr!(format!("{lo}–{hi} kbps"), format!("{lo}–{hi} кбит/с"))
            });
        }
        let mut samples: Vec<u32> = Vec::new();
        for t in &known {
            if t.sample_rate > 0 && !samples.contains(&t.sample_rate) {
                samples.push(t.sample_rate);
            }
        }
        samples.sort_unstable();
        if !samples.is_empty() {
            chips.push(
                samples
                    .iter()
                    .map(|&hz| format::sample_rate(hz))
                    .collect::<Vec<_>>()
                    .join(" / "),
            );
        }
        if let Some(c) = shared(known.iter().map(|t| t.channels)).and_then(format::channels) {
            chips.push(c);
        }
        let duration_ms = all_known.then(|| known.iter().map(|t| u64::from(t.duration_ms)).sum());
        if all_known {
            // A CUE sheet's tracks share their image: counted once.
            let mut files: Vec<PathBuf> = Vec::new();
            let mut size = 0;
            for (path, t) in paths.iter().zip(&known) {
                let file = cue::real_file(path);
                if !files.contains(&file) {
                    size += t.size;
                    files.push(file);
                }
            }
            chips.push(format::size(size));
        }
        AlbumRows {
            generation: library.generation,
            rows,
            duration_ms,
            common,
            various,
            chips,
        }
    }
}

/// The cover shown large: the window's preview at first, then the picture
/// itself, read on a thread.
struct Zoom {
    small: Option<TextureHandle>,
    big: Option<(TextureHandle, String)>,
    job: Option<Receiver<Option<(egui::ColorImage, String)>>>,
}

/// The largest side of a cover shown large, in pixels.
const ZOOM_SIDE: u32 = 2560;

/// What a cover's thread did.
enum CoverDone {
    /// The picture (and what it was made from) as it is to be written, its
    /// preview and sizes.
    Made(Picked, Result<crate::library::covers::ForTag, String>),
    /// The `folder.jpg` written.
    Saved(Result<PathBuf, String>),
}

/// A picture chosen for the cover.
#[derive(Clone)]
enum Picked {
    File(PathBuf),
    /// One found on the internet, as it was received.
    Found(Arc<Vec<u8>>),
}

/// What the cover's menu (or a picture dropped) asks for.
enum CoverAct {
    /// A picture chosen in a dialog.
    Choose,
    /// One looked for on the internet.
    Find,
    /// This picture (the folder's, one dropped or one found).
    Take(Picked),
    Remove,
    /// The cover as it was (the change given up).
    Keep,
    /// The cover shown saved as the folder's `folder.jpg`.
    SaveToFolder,
    /// The largest side of a cover put into tags; a new one waiting is
    /// made again for it.
    Side(CoverSide),
}

/// A change of the cover waiting to be written with the fields, and the
/// new one's picture.
struct NewCover {
    change: CoverChange,
    preview: Option<TextureHandle>,
    /// What it was made from.
    source: Option<Picked>,
}

/// What the window was asked to do this frame.
enum Act {
    Close,
    Edit,
    Cancel,
    Save,
    /// To a file, or to all of them.
    Go(Option<usize>),
    /// Editing one file: its changes written, then to the file given.
    SaveAndGo(usize),
    Cover(CoverAct),
    /// The cover shown large.
    Zoom,
    /// The lyrics from a text file chosen in a dialog.
    PickLyrics,
    /// LRCLIB's lyrics: of the file edited into its field, or of every
    /// file at once; `again`: asked anew (`Form::fetch_lyrics`).
    Lrclib { again: bool },
    /// The file's spectrum in a window of its own.
    Spectrum,
    /// All the files played from the one given (the track list).
    Play(usize),
    /// The file shown played: where the playlist holds it, else as `Play`.
    PlayTrack(usize),
    /// The files added to the playlist's end: all of them, or the one
    /// shown.
    Enqueue,
    /// The file shown (all of them: the first) shown in its folder.
    ShowFolder,
    /// All the tracks of the file's album, at once (the top's link).
    Album,
    /// The file shown rated (0: no rating).
    Rate(u8),
    /// A file of the track list rated (0: no rating).
    RateTrack(usize, u8),
}

#[derive(Default, PartialEq)]
enum State {
    #[default]
    Reading,
    Ready,
    Saving,
}

enum Msg {
    Read(Vec<Result<Values, String>>),
    /// The files written, and the errors.
    Written(usize, Vec<String>),
}

#[derive(Default)]
struct Field {
    value: String,
    /// The files differ in it; left alone unless typed in.
    mixed: bool,
    /// The value shown at first (empty when mixed).
    shown: String,
    /// Typed in and not as it was shown: written.
    touched: bool,
}

impl Field {
    /// The field of files whose values are `values`.
    fn of<'a>(mut values: impl Iterator<Item = &'a String>) -> Field {
        let first = values.next().cloned().unwrap_or_default();
        let mixed = values.any(|v| *v != first);
        let value = if mixed { String::new() } else { first };
        Field {
            shown: value.clone(),
            value,
            mixed,
            touched: false,
        }
    }
}

/// The other fields of the files read: each key any of them has, in the
/// order they come, a file without it counting as empty (so a field some
/// of them lack shows "(different)").
fn other_fields(read: &[&Values]) -> Vec<(ItemKey, Field)> {
    let mut keys: Vec<ItemKey> = Vec::new();
    for v in read {
        for (k, _) in &v.other {
            if !keys.contains(k) {
                keys.push(*k);
            }
        }
    }
    let none = String::new();
    keys.into_iter()
        .map(|k| {
            let values = read.iter().map(|v| {
                v.other
                    .iter()
                    .find(|(o, _)| *o == k)
                    .map_or(&none, |(_, s)| s)
            });
            (k, Field::of(values))
        })
        .collect()
}

/// The text of a lyrics file: UTF-8 or UTF-16 by its BOM, else UTF-8,
/// else the ANSI code page of Windows (an old `.txt` or `.lrc`); its lines
/// ending with `\n`.
pub(crate) fn text_of_file(bytes: &[u8]) -> String {
    let utf16 = |bytes: &[u8], read: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = bytes.as_chunks::<2>().0.iter().map(|c| read(*c)).collect();
        String::from_utf16_lossy(&units)
    };
    let text = match bytes {
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        [0xFF, 0xFE, rest @ ..] => utf16(rest, u16::from_le_bytes),
        [0xFE, 0xFF, rest @ ..] => utf16(rest, u16::from_be_bytes),
        _ => match std::str::from_utf8(bytes) {
            Ok(text) => text.to_owned(),
            Err(_) => crate::win::from_ansi(bytes),
        },
    };
    text.replace("\r\n", "\n").replace('\r', "\n")
}

/// Why a file's lyrics were not asked for: its tags cannot be read
/// (LRCLIB's own failures are other words).
const UNREADABLE: &str = "the file cannot be read";

/// How many files' lyrics LRCLIB is asked for at once (all the files at
/// once): one after another, a dozen files took ten seconds and more.
const LRCLIB_AT_ONCE: usize = 4;

/// LRCLIB's lyrics of `path` by its tags (`typed`: the artist, title and
/// album typed in for it), its length from its file; `fresh`: LRCLIB asked
/// again, the cache passed by. With whether LRCLIB did not answer at all
/// (the files left are then not asked; a status or an answer of this one
/// track's is not that).
fn lrclib_of(path: &Path, typed: Option<&(String, String, String)>, fresh: bool) -> (Found, bool) {
    match lrclib_found(path, typed, fresh) {
        Ok(found) => (found, false),
        Err(e) => (Found::Failed(e.text), e.kind == crate::library::lyrics::Failed::Unreachable),
    }
}

fn lrclib_found(
    path: &Path,
    typed: Option<&(String, String, String)>,
    fresh: bool,
) -> Result<Found, crate::library::lyrics::Failure> {
    use crate::library::lyrics::Fetched;
    let track = std::fs::metadata(path).ok().and_then(|m| {
        let mtime = m
            .modified()
            .ok()?
            .duration_since(std::time::UNIX_EPOCH)
            .ok()?
            .as_secs();
        crate::guard::catch(path, || crate::library::tags::read(path, m.len(), mtime)).flatten()
    });
    let Some(track) = track else {
        return Ok(Found::Failed(UNREADABLE.into()));
    };
    let (artist, title, album) = match typed {
        Some(typed) => typed.clone(),
        None => {
            let artist = if track.artist.trim().is_empty() {
                track.album_artist.clone()
            } else {
                track.artist.clone()
            };
            (artist, track.title.clone(), track.album.clone())
        }
    };
    Ok(
        match crate::library::lyrics::fetch(&artist, &title, &album, track.duration_ms, fresh)? {
            Fetched::Lyrics(text) => Found::Lyrics(text),
            Fetched::Instrumental => Found::Instrumental,
            Fetched::None => Found::None,
            Fetched::Unnamed => Found::Unnamed,
        },
    )
}

/// The largest lyrics file read, in bytes.
const LYRICS_MOST: u64 = 1 << 20;

/// The tags of the files shown as `edit` has them: read on a thread,
/// changed in the text fields, written on a thread.
struct Form {
    paths: Vec<PathBuf>,
    state: State,
    rx: Receiver<Msg>,
    /// In `edit::Key::ALL`'s order.
    main: Vec<Field>,
    /// The other fields: of one file, or of all the files at once (each
    /// key any of them has, a file without it counting as empty).
    other: Vec<(ItemKey, Field)>,
    /// The usual fields every file's tag can hold, by group
    /// (`edit::Values::standard`); those not in `other` can be added.
    addable: Vec<(edit::Group, ItemKey)>,
    /// The lyrics of one file (all the files at once: none).
    lyrics: Option<Field>,
    /// A field just added takes the keys.
    focus_other: Option<ItemKey>,
    /// The files that could not be read or written, with why.
    errors: Vec<String>,
    /// The fields came while editing: the first one takes the keys.
    focus_first: bool,
    /// The cover put or removed, written with the fields.
    cover: Option<NewCover>,
    /// LRCLIB may be asked for lyrics (the setting, set by the window each
    /// frame).
    lrclib_on: bool,
    /// LRCLIB's lyrics looked for: of the one file, into its field; of
    /// every file at once, each written into its own file with the fields.
    lrclib: Option<Lrclib>,
    /// LRCLIB's lyrics found for this one file while all the files were
    /// shown: put into its field once it is read, as if typed in.
    prefill: Option<String>,
}

/// LRCLIB asked for the files' lyrics on a thread, `LRCLIB_AT_ONCE` files
/// at a time.
struct Lrclib {
    rx: Receiver<(usize, Found)>,
    /// Each file's, by its place in the form's files.
    found: Vec<Found>,
    /// Asked while editing one file: its lyrics go into the field.
    one: bool,
}

/// What came of a file's lyrics asked of LRCLIB.
#[derive(Clone, PartialEq, Debug)]
enum Found {
    Waiting,
    Lyrics(String),
    /// Its tag has lyrics already: left as they are (all the files at
    /// once).
    Has,
    Instrumental,
    None,
    /// No artist or no title to ask LRCLIB by: not asked.
    Unnamed,
    /// LRCLIB could not be asked, or the file read (technical, English).
    Failed(String),
    /// Its lyrics were written, looked at on their own (`InfoView::go`).
    Written,
    /// Its lyrics were given up while looked at on their own.
    Declined,
}

impl Lrclib {
    fn busy(&self) -> bool {
        self.found.contains(&Found::Waiting)
    }

    /// The lyrics to write into each file (all the files at once).
    fn per_file(&self) -> Vec<Option<String>> {
        if self.one {
            return Vec::new();
        }
        self.found
            .iter()
            .map(|f| match f {
                Found::Lyrics(text) => Some(text.clone()),
                _ => None,
            })
            .collect()
    }

    /// "Found 9 of 12; 2 have lyrics already; …" (all the files at once).
    fn summary(&self) -> String {
        let count = |f: fn(&Found) -> bool| self.found.iter().filter(|x| f(x)).count();
        let total = self.found.len();
        let found = count(|f| matches!(f, Found::Lyrics(_)));
        let has = count(|f| *f == Found::Has);
        let failed = count(|f| matches!(f, Found::Failed(_)));
        let done = total - count(|f| *f == Found::Waiting);
        let mut parts = vec![if self.busy() {
            tr!(
                format!("Looking: {done} of {total}"),
                format!("Поиск: {done} из {total}")
            )
        } else {
            tr!(
                format!("Found: {found} of {total}"),
                format!("Найдено: {found} из {total}")
            )
        }];
        let written = count(|f| *f == Found::Written);
        if written > 0 {
            parts.push(tr!(
                format!("{written} written"),
                format!("записано: {written}")
            ));
        }
        let declined = count(|f| *f == Found::Declined);
        if declined > 0 {
            parts.push(tr!(
                format!("{declined} given up"),
                format!("отменено: {declined}")
            ));
        }
        if has > 0 {
            parts.push(tr!(
                format!("{has} have lyrics already"),
                format!("уже с текстом: {has}")
            ));
        }
        if failed > 0 {
            parts.push(tr!(
                format!("{failed} not asked"),
                format!("не удалось: {failed}")
            ));
        }
        parts.join(" · ")
    }
}

impl Found {
    /// A word for the file's line in the list of files.
    fn word(&self) -> Option<&'static str> {
        Some(match self {
            Found::Waiting => return None,
            Found::Lyrics(_) => tr!("lyrics found", "текст найден"),
            Found::Has => tr!("has lyrics", "уже есть текст"),
            Found::Instrumental => tr!("an instrumental", "инструментальная"),
            Found::None => tr!("not in LRCLIB", "нет в LRCLIB"),
            Found::Unnamed => tr!("no artist or title", "нет исполнителя или названия"),
            Found::Failed(_) => tr!("not asked", "не удалось"),
            Found::Written => tr!("lyrics written", "текст записан"),
            Found::Declined => tr!("given up", "отменён"),
        })
    }
}

impl Lrclib {
    /// What came of each file before, kept while one of them was looked
    /// at on its own.
    fn kept(found: Vec<Found>) -> Lrclib {
        let (_, rx) = channel();
        Lrclib {
            rx,
            found,
            one: false,
        }
    }
}

/// What came to a form.
enum Polled {
    Nothing,
    /// The files were written (`any`: some of them), without an error
    /// (`ok`).
    Written {
        any: bool,
        ok: bool,
    },
}

impl Form {
    fn read(ctx: &egui::Context, paths: Vec<PathBuf>, version: Id3Version) -> Form {
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        let to_read = paths.clone();
        std::thread::spawn(move || {
            let read = to_read
                .iter()
                .map(|p| {
                    crate::guard::catch(p, || edit::read(p, version))
                        .unwrap_or_else(|| {
                            Err(tr!("cannot be read", "не удалось прочитать").to_owned())
                        })
                        .map_err(|e| format!("{}: {e}", p.display()))
                })
                .collect();
            let _ = tx.send(Msg::Read(read));
            ctx.request_repaint();
        });
        Form {
            paths,
            state: State::Reading,
            rx,
            main: Vec::new(),
            other: Vec::new(),
            addable: Vec::new(),
            lyrics: None,
            focus_other: None,
            errors: Vec::new(),
            focus_first: false,
            cover: None,
            lrclib_on: false,
            lrclib: None,
            prefill: None,
        }
    }

    /// LRCLIB asked for the lyrics on a thread: of the one file edited, by
    /// its fields as typed (its length from its tags), into its field; of
    /// all the files at once, each by its own tags, those whose tag has
    /// lyrics left alone. `again`: LRCLIB asked anew, the cache passed by,
    /// and of all the files at once only for those it had none for or did
    /// not answer, the rest kept as they came.
    fn fetch_lyrics(&mut self, ctx: &egui::Context, again: bool) {
        if self.state != State::Ready || self.lrclib.as_ref().is_some_and(Lrclib::busy) {
            return;
        }
        let one = self.paths.len() == 1 && self.lyrics.is_some();
        let before: Vec<Found> = match &self.lrclib {
            Some(l) if again && !one && !l.one => l.found.clone(),
            _ => Vec::new(),
        };
        let kept = |i: usize| {
            before
                .get(i)
                .filter(|f| !matches!(f, Found::None | Found::Failed(_)))
                .cloned()
        };
        let found: Vec<Found> = (0..self.paths.len())
            .map(|i| kept(i).unwrap_or(Found::Waiting))
            .collect();
        let asked: Vec<bool> = found.iter().map(|f| *f == Found::Waiting).collect();
        let typed = one.then(|| {
            let value = |k: edit::Key| self.main.get(k as usize).map(|f| f.value.trim().to_owned());
            let artist = value(edit::Key::Artist)
                .filter(|a| !a.is_empty())
                .or_else(|| value(edit::Key::AlbumArtist))
                .unwrap_or_default();
            (
                artist,
                value(edit::Key::Title).unwrap_or_default(),
                value(edit::Key::Album).unwrap_or_default(),
            )
        });
        let paths = self.paths.clone();
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        let spawned = std::thread::Builder::new()
            .name("lyrics lrclib".into())
            .spawn(move || {
                let queue: Vec<usize> = (0..paths.len()).filter(|&i| asked[i]).collect();
                let next = AtomicUsize::new(0);
                // LRCLIB not answering (no network, a stalled connection):
                // the files left are not asked, each would wait out its
                // time, but fail with its error; the refresh sign asks again.
                let down: Mutex<Option<String>> = Mutex::new(None);
                let work = || {
                    while let Some(&i) = queue.get(next.fetch_add(1, Ordering::Relaxed)) {
                        let path = &paths[i];
                        let failed = down.lock().ok().and_then(|d| d.clone());
                        let found = if let Some(e) = failed {
                            Found::Failed(e)
                        } else if !one && crate::library::lyrics::tag_has_lyrics(path) {
                            Found::Has
                        } else {
                            let (found, unreachable) = lrclib_of(path, typed.as_ref(), again);
                            if let Found::Failed(e) = &found
                                && unreachable
                                && let Ok(mut d) = down.lock()
                            {
                                d.get_or_insert_with(|| e.clone());
                            }
                            found
                        };
                        if tx.send((i, found)).is_err() {
                            return;
                        }
                        ctx.request_repaint();
                    }
                };
                // Several at once, this thread one of them.
                std::thread::scope(|s| {
                    for _ in 1..queue.len().min(LRCLIB_AT_ONCE) {
                        let _ = std::thread::Builder::new()
                            .name("lyrics lrclib".into())
                            .spawn_scoped(s, work);
                    }
                    work();
                });
            });
        if let Err(e) = spawned {
            self.errors.push(e.to_string());
            return;
        }
        self.lrclib = Some(Lrclib { rx, found, one });
    }

    fn poll(&mut self) -> Polled {
        if let Some(lrclib) = &mut self.lrclib {
            for (i, found) in lrclib.rx.try_iter() {
                if lrclib.one
                    && let (Found::Lyrics(text), Some(field)) = (&found, self.lyrics.as_mut())
                {
                    field.value.clone_from(text);
                    field.touched = field.value != field.shown;
                }
                if let Some(f) = lrclib.found.get_mut(i) {
                    *f = found;
                }
            }
        }
        let mut out = Polled::Nothing;
        for msg in self.rx.try_iter().collect::<Vec<_>>() {
            match msg {
                Msg::Read(read) => {
                    let ok: Vec<&Values> = read.iter().filter_map(|r| r.as_ref().ok()).collect();
                    self.errors = read.iter().filter_map(|r| r.clone().err()).collect();
                    self.main = (0..edit::MAIN)
                        .map(|i| Field::of(ok.iter().map(|v| &v.main[i])))
                        .collect();
                    self.other = other_fields(&ok);
                    self.addable = match ok.first() {
                        Some(first) => first
                            .standard
                            .iter()
                            .filter(|(_, k)| {
                                ok.iter().all(|v| v.standard.iter().any(|(_, s)| s == k))
                            })
                            .copied()
                            .collect(),
                        None => Vec::new(),
                    };
                    self.lyrics = match ok.as_slice() {
                        [one] if self.paths.len() == 1 => {
                            Some(Field::of(std::iter::once(&one.lyrics)))
                        }
                        _ => None,
                    };
                    if let (Some(text), Some(field)) = (self.prefill.take(), self.lyrics.as_mut()) {
                        field.value = text.clone();
                        field.touched = field.value != field.shown;
                        let (_, rx) = channel();
                        self.lrclib = Some(Lrclib {
                            rx,
                            found: vec![Found::Lyrics(text)],
                            one: true,
                        });
                    }
                    self.state = State::Ready;
                }
                Msg::Written(written, errors) => {
                    self.state = State::Ready;
                    if errors.is_empty() {
                        self.lrclib = None;
                    }
                    out = Polled::Written {
                        any: written > 0,
                        ok: errors.is_empty(),
                    };
                    self.errors = errors;
                }
            }
        }
        out
    }

    fn fields(&self) -> impl Iterator<Item = &Field> {
        self.main
            .iter()
            .chain(self.other.iter().map(|(_, f)| f))
            .chain(self.lyrics.iter())
    }

    /// LRCLIB is being asked: nothing is saved nor another file gone to
    /// meanwhile, so no answer is lost.
    fn looking(&self) -> bool {
        self.lrclib.as_ref().is_some_and(Lrclib::busy)
    }

    /// Why another file cannot be gone to now (`all`: all the files are
    /// shown at once), while editing: LRCLIB is being asked, or changes
    /// wait (of all the files, those typed in: LRCLIB's lyrics of all the
    /// files go with the window, `InfoView::go`); going does not write
    /// them, "Save and next" does (`InfoView::save_and_go`).
    fn held(&self, all: bool) -> Option<&'static str> {
        if self.looking() {
            Some(tr!(
                "Looking on LRCLIB: wait for it to end",
                "Идёт поиск в LRCLIB: дождитесь его окончания"
            ))
        } else if all && self.typed() {
            Some(tr!(
                "Save or cancel the changes first",
                "Сначала сохраните или отмените изменения"
            ))
        } else if !all && self.touched() {
            Some(tr!(
                "Save or cancel the changes first, or use \"Save and next\" below",
                "Сначала сохраните или отмените изменения, или нажмите «Сохранить и далее» внизу"
            ))
        } else {
            None
        }
    }

    /// Fields typed in or a cover chosen.
    fn typed(&self) -> bool {
        self.fields().any(|f| f.touched) || self.cover.is_some()
    }

    fn touched(&self) -> bool {
        self.typed()
            || self
                .lrclib
                .as_ref()
                .is_some_and(|l| l.per_file().iter().any(Option::is_some))
    }

    /// Every number typed in is one.
    fn valid(&self) -> bool {
        edit::Key::ALL
            .iter()
            .zip(&self.main)
            .all(|(k, f)| !f.touched || k.takes(&f.value))
    }

    /// The fields as they were read.
    fn reset(&mut self) {
        let other = self.other.iter_mut().map(|(_, f)| f);
        for f in self.main.iter_mut().chain(other).chain(self.lyrics.iter_mut()) {
            f.value = f.shown.clone();
            f.touched = false;
        }
        self.cover = None;
        self.lrclib = None;
        self.errors.clear();
    }

    /// The fields typed in.
    fn changes(&self) -> Changes {
        let mut changes = Changes::default();
        for (c, f) in changes.main.iter_mut().zip(&self.main) {
            if f.touched {
                *c = Some(f.value.trim().to_owned());
            }
        }
        changes.other = self
            .other
            .iter()
            .filter(|(_, f)| f.touched)
            .map(|(k, f)| (*k, f.value.trim().to_owned()))
            .collect();
        changes.lyrics = self
            .lyrics
            .as_ref()
            .filter(|f| f.touched)
            .map(|f| f.value.clone());
        changes.cover = self.cover.as_ref().map(|c| c.change.clone());
        changes
    }

    /// The fields typed in written on a thread; the player lets go of each
    /// file while it is written (`releaser`: the track playing, the next).
    fn save(&mut self, ctx: &egui::Context, releaser: Option<Releaser>, how: edit::WriteTags) {
        let changes = self.changes();
        // LRCLIB's lyrics of each file (all the files at once).
        let per_file = self.lrclib.as_ref().map(Lrclib::per_file).unwrap_or_default();
        let paths = self.paths.clone();
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let mut written = 0;
            let mut errors = Vec::new();
            for (i, p) in paths.iter().enumerate() {
                let mut changes = changes.clone();
                if let Some(Some(lyrics)) = per_file.get(i) {
                    changes.lyrics = Some(lyrics.clone());
                }
                // One file at a time: the ring covers a second.
                let held = releaser.as_ref().and_then(|r| r.hold(vec![p.clone()]));
                let result = crate::guard::catch(p, || edit::write(p, &changes, how))
                    .unwrap_or_else(|| {
                        Err(tr!("cannot be written", "не удалось записать").to_owned())
                    });
                drop(held);
                match result {
                    Ok(()) => written += 1,
                    Err(e) => errors.push(format!("{}: {e}", p.display())),
                }
            }
            let _ = tx.send(Msg::Written(written, errors));
            ctx.request_repaint();
        });
        self.rx = rx;
        self.errors.clear();
        self.state = State::Saving;
    }

    /// The value every file has, else empty.
    fn common(&self, key: edit::Key) -> &str {
        self.main
            .get(key as usize)
            .filter(|f| !f.mixed)
            .map_or("", |f| f.shown.as_str())
    }
}

/// The files are one album: the library's index gives them one album and
/// artist (`AlbumRows::common`), or their tags read do.
fn one_album(album: Option<&AlbumRows>, form: Option<&Form>) -> bool {
    let indexed = album.is_some_and(|a| !a.common[0].is_empty() && !a.common[1].is_empty());
    let tagged = form.filter(|f| f.state != State::Reading).is_some_and(|f| {
        let artist = !f.common(edit::Key::Artist).is_empty()
            || !f.common(edit::Key::AlbumArtist).is_empty();
        !f.common(edit::Key::Album).is_empty() && artist
    });
    indexed || tagged
}

impl InfoView {
    /// The window, writing with the player's `releaser`.
    pub fn new(releaser: Releaser) -> InfoView {
        InfoView {
            releaser: Some(releaser),
            ..Default::default()
        }
    }

    /// Opens the window for `paths` (the first of them, or, editing
    /// several, all of them at once), editing when `edit`; the files are
    /// read again (the tags may have been changed since).
    pub fn open(&mut self, ctx: &egui::Context, paths: Vec<PathBuf>, edit: bool) {
        let all = edit && paths.len() > 1;
        self.open_on(ctx, paths, edit, all);
    }

    /// Opens the window for `paths` showing all of them at once (an
    /// album's tracks), not editing.
    pub fn open_all(&mut self, ctx: &egui::Context, paths: Vec<PathBuf>) {
        let all = paths.len() > 1;
        self.open_on(ctx, paths, false, all);
    }

    /// Tags are edited or written: the program does not quit for an
    /// update's install meanwhile (nothing asks about edits not saved).
    pub fn busy(&self) -> bool {
        self.open && self.editing
            || self.form.as_ref().is_some_and(|f| f.state == State::Saving)
            || !self.finishing.is_empty()
    }

    fn open_on(&mut self, ctx: &egui::Context, paths: Vec<PathBuf>, edit: bool, all: bool) {
        if paths.is_empty() {
            return;
        }
        self.open = true;
        self.fresh = true;
        self.editing = edit && sheet_track(&paths).is_none();
        self.then = None;
        self.cover_note = None;
        // The cover shown large was another file's.
        self.zoom = None;
        let to = if all { None } else { Some(0) };
        self.paths = paths;
        self.album = None;
        self.kept_height = 0.0;
        self.lrclib_found.clear();
        // Another file's details are not shown while these are read.
        self.shown = None;
        self.cover = None;
        if let Some(form) = self.form.take_if(|f| f.state == State::Saving) {
            self.finishing.push(form);
        }
        self.switch(ctx, to);
    }

    /// Shows the file `to` (none: all of them): its details asked for, the
    /// fields read for all of them or while editing.
    fn switch(&mut self, ctx: &egui::Context, to: Option<usize>) {
        self.at = to;
        let path = self.paths[to.unwrap_or(0)].clone();
        if to.is_some() && !edit::can_write(&path) {
            self.editing = false;
        }
        self.form = match to {
            None => {
                let mut form = Form::read(ctx, self.paths.clone(), self.write_tags.id3v2);
                // LRCLIB's lyrics of all the files come back with them.
                if self.editing && !self.lrclib_found.is_empty() {
                    form.lrclib = Some(Lrclib::kept(std::mem::take(&mut self.lrclib_found)));
                }
                Some(form)
            }
            Some(i) if self.editing => {
                let mut form = Form::read(ctx, vec![path.clone()], self.write_tags.id3v2);
                form.prefill = self.found_lyrics(i);
                Some(form)
            }
            Some(_) => None,
        };
        if let Some(form) = &mut self.form {
            form.focus_first = self.editing;
        }
        self.request(ctx, &path);
    }

    /// Asks the "info" thread (started with the first file) for `path`.
    fn request(&mut self, ctx: &egui::Context, path: &Path) {
        self.wanted = Some(path.to_path_buf());
        if self.requests.is_none() {
            let (req_tx, req_rx) = channel::<PathBuf>();
            let (res_tx, res_rx) = channel();
            let ctx = ctx.clone();
            let started = std::thread::Builder::new()
                .name("info".into())
                .spawn(move || {
                    while let Ok(mut path) = req_rx.recv() {
                        // Only the last of the files asked for meanwhile.
                        while let Ok(next) = req_rx.try_recv() {
                            path = next;
                        }
                        let read = crate::guard::catch(&path, || details::read(&path))
                            .unwrap_or_else(|| Err("the file could not be read".into()));
                        if res_tx.send((path, read)).is_err() {
                            return;
                        }
                        ctx.request_repaint();
                    }
                });
            if let Err(e) = started {
                log::warn!("no info thread: {e}");
                return;
            }
            self.requests = Some(req_tx);
            self.results = Some(res_rx);
        }
        if let Some(tx) = &self.requests {
            let _ = tx.send(path.to_path_buf());
        }
    }

    fn poll(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.results else { return };
        while let Ok(mut read) = rx.try_recv() {
            if self.wanted.as_deref() != Some(read.0.as_path()) {
                continue;
            }
            self.cover = match &mut read.1 {
                Ok(d) => d.cover.take().map(|image| {
                    let texture = ctx.load_texture("file_info_cover", image, Default::default());
                    (read.0.clone(), texture)
                }),
                Err(_) => None,
            };
            self.shown = Some(read);
        }
    }

    /// What came to the form; whether files were written. Written without
    /// an error, the window goes where it was going, or stops editing; the
    /// files are read again either way.
    fn poll_form(&mut self, ctx: &egui::Context) -> bool {
        let mut written = false;
        self.finishing.retain_mut(|f| match f.poll() {
            Polled::Written { any, .. } => {
                written |= any;
                false
            }
            Polled::Nothing => true,
        });
        let Some(form) = &mut self.form else {
            return written;
        };
        let Polled::Written { any, ok } = form.poll() else {
            return written;
        };
        // One file's lyrics written (or cleared) while LRCLIB's of all the
        // files are kept: its line in the list says so.
        let lyrics = form
            .lyrics
            .as_ref()
            .filter(|f| f.touched)
            .map(|f| f.value.trim().is_empty());
        if ok
            && let (Some(i), Some(cleared)) = (self.at, lyrics)
            && let Some(found) = self.lrclib_found.get_mut(i)
        {
            *found = if cleared {
                Found::Declined
            } else {
                Found::Written
            };
        }
        if ok {
            let to = match self.then.take() {
                Some(to) => to,
                None => {
                    self.editing = false;
                    self.at
                }
            };
            if self.open {
                self.switch(ctx, to);
            } else {
                self.form = None;
            }
        } else {
            self.then = None;
        }
        written || any
    }

    /// Goes to the file `to` (or all of them), writing nothing: not while
    /// changes typed in wait (`held`; "Save and next" writes and goes).
    /// From all the files at once, LRCLIB's lyrics found go with the
    /// window, not written: the file gone to has its own in its field (the
    /// lyrics' tab shown), to be looked at, and the others are kept.
    fn go(&mut self, ctx: &egui::Context, to: Option<usize>) {
        if self.stuck() || self.held().is_some() {
            return;
        }
        if self.editing
            && self.at.is_none()
            && let Some(form) = &mut self.form
            && let Some(lrclib) = form.lrclib.take_if(|l| !l.one)
        {
            self.lrclib_found = lrclib.found;
            if let Some(i) = to
                && self.found_lyrics(i).is_some()
            {
                set_tab(ctx, Tab::Lyrics);
            }
        }
        // Changes typed in hold going (`held`): it writes nothing.
        self.switch(ctx, to);
    }

    /// "Save and next" / "Save and back": the file edited written when it
    /// holds changes, then the file `to` edited (not when writing failed:
    /// the error stays shown).
    fn save_and_go(&mut self, ctx: &egui::Context, to: usize) {
        if self.stuck() || self.at.is_none() || to >= self.paths.len() {
            return;
        }
        let Some(form) = &self.form else { return };
        if form.looking() || form.state != State::Ready {
            return;
        }
        if form.touched() {
            self.save(ctx, Some(Some(to)));
        } else {
            self.switch(ctx, Some(to));
        }
    }

    /// LRCLIB's lyrics found for the file `i` while all the files were
    /// edited, not yet written nor given up.
    fn found_lyrics(&self, i: usize) -> Option<String> {
        match self.lrclib_found.get(i) {
            Some(Found::Lyrics(text)) => Some(text.clone()),
            _ => None,
        }
    }

    /// Why another file cannot be gone to while editing (`Form::held`).
    fn held(&self) -> Option<&'static str> {
        let form = self.form.as_ref().filter(|_| self.editing)?;
        form.held(self.at.is_none())
    }

    /// A field typed in holds what cannot be written (a number that is
    /// not one, red): nothing is saved and no other file is gone to.
    fn stuck(&self) -> bool {
        self.editing
            && self
                .form
                .as_ref()
                .is_some_and(|f| f.touched() && !f.valid())
    }

    fn save(&mut self, ctx: &egui::Context, then: Option<Option<usize>>) {
        let Some(form) = &mut self.form else { return };
        if self.editing
            && form.state == State::Ready
            && form.touched()
            && form.valid()
            && !form.looking()
        {
            form.save(ctx, self.releaser.clone(), self.write_tags);
            self.then = then;
        }
    }

    fn start_editing(&mut self, ctx: &egui::Context) {
        if self.editing {
            return;
        }
        match self.at {
            Some(i) => {
                let path = self.paths[i].clone();
                if !edit::can_write(&path) {
                    return;
                }
                let mut form = Form::read(ctx, vec![path], self.write_tags.id3v2);
                form.focus_first = true;
                form.prefill = self.found_lyrics(i);
                self.form = Some(form);
            }
            None => {
                let Some(form) = &mut self.form else { return };
                if form.state != State::Ready || sheet_track(&self.paths).is_some() {
                    return;
                }
                form.reset();
                form.focus_first = true;
                if !self.lrclib_found.is_empty() {
                    form.lrclib = Some(Lrclib::kept(std::mem::take(&mut self.lrclib_found)));
                }
            }
        }
        self.editing = true;
        self.kept_height = 0.0;
    }

    fn stop_editing(&mut self) {
        if self.form.as_ref().is_some_and(|f| f.state == State::Saving) {
            return;
        }
        self.editing = false;
        self.then = None;
        self.kept_height = 0.0;
        match self.at {
            Some(i) => {
                // LRCLIB's lyrics put in the field are given up with it.
                let prefilled = self
                    .form
                    .as_ref()
                    .is_some_and(|f| f.lrclib.as_ref().is_some_and(|l| l.one));
                if prefilled
                    && let Some(found @ Found::Lyrics(_)) = self.lrclib_found.get_mut(i)
                {
                    *found = Found::Declined;
                }
                self.form = None;
            }
            None => {
                if let Some(form) = &mut self.form {
                    form.reset();
                }
            }
        }
    }

    fn act(&mut self, ctx: &egui::Context, act: Act) {
        match act {
            Act::Close => {
                self.open = false;
                self.zoom = None;
                self.editing = false;
                self.then = None;
                // A write under way goes on and is reported.
                if self
                    .form
                    .as_ref()
                    .is_some_and(|f| f.state != State::Saving)
                {
                    self.form = None;
                }
            }
            Act::Edit => self.start_editing(ctx),
            Act::Cancel => self.stop_editing(),
            Act::Save => self.save(ctx, None),
            Act::Go(to) => self.go(ctx, to),
            Act::SaveAndGo(to) => self.save_and_go(ctx, to),
            Act::Cover(act) => self.cover_act(ctx, act),
            Act::Zoom => self.zoom_in(ctx),
            Act::PickLyrics => self.pick_lyrics = true,
            Act::Lrclib { again } => {
                if let Some(form) = self.form.as_mut() {
                    form.fetch_lyrics(ctx, again);
                }
            }
            Act::Spectrum => {
                if let Some((path, Ok(d))) = &self.shown {
                    let top = Top::of(d, None, None);
                    let heading = match top.artist.as_str() {
                        "" => top.title,
                        artist => format!("{artist} – {}", top.title),
                    };
                    let facts = top.chips.join("  ·  ");
                    self.spectrum.open(ctx, path, heading, facts);
                }
            }
            Act::Play(i) => {
                self.play = Some(Play {
                    paths: self.paths.clone(),
                    start: i,
                    in_playlist: false,
                });
            }
            Act::PlayTrack(i) => {
                self.play = Some(Play {
                    paths: self.paths.clone(),
                    start: i,
                    in_playlist: true,
                });
            }
            Act::Enqueue => {
                self.enqueue = Some(match self.at {
                    Some(i) => self.paths[i..=i].to_vec(),
                    None => self.paths.clone(),
                });
            }
            Act::ShowFolder => {
                if let Some(path) = self.paths.get(self.at.unwrap_or(0)) {
                    crate::win::show_in_folder(path);
                }
            }
            Act::Album => {
                let Some(place) = self.place.as_ref().filter(|_| !self.editing) else {
                    return;
                };
                if place.paths == self.paths {
                    self.go(ctx, None);
                } else {
                    let paths = place.paths.clone();
                    self.open_all(ctx, paths);
                }
            }
            Act::Rate(n) => {
                if let Some(path) = self.at.and_then(|i| self.paths.get(i)) {
                    self.rate = Some((path.clone(), n));
                    // Shown at once, not when the app's numbers come back.
                    if let Some(stat) = &mut self.stat {
                        stat.rating = n;
                    }
                }
            }
            Act::RateTrack(i, n) => {
                if let Some(path) = self.paths.get(i) {
                    self.rate = Some((path.clone(), n));
                    if let Some(stat) = self.stats.get_mut(i) {
                        stat.rating = n;
                    }
                }
            }
        }
    }

    /// `path`'s spectrum in its window (the key of "Spectrum" outside
    /// this window), with `heading` and `facts` over it.
    pub fn open_spectrum(
        &mut self,
        ctx: &egui::Context,
        path: &Path,
        heading: String,
        facts: String,
    ) {
        self.spectrum.open(ctx, path, heading, facts);
    }

    /// The spectrum's window asked for its picture to be saved: the file's
    /// name to offer and the window to own the dialog.
    pub fn spectrum_save_asked(&mut self) -> Option<(String, Option<isize>)> {
        std::mem::take(&mut self.spectrum.ask_save)
            .then(|| (self.spectrum.file_name(), self.spectrum.hwnd()))
    }

    /// The file chosen for the spectrum's picture.
    pub fn spectrum_to(&mut self, path: PathBuf) {
        self.spectrum.save_to(path);
    }

    /// The track heard, where it is and whether it plays, for the
    /// spectrum's line of the position (each frame, before `show`).
    pub fn set_heard(&mut self, heard: Option<(&Path, u64, bool)>) {
        let path = heard.map(|(p, _, _)| p);
        if self.heard.as_deref() != path {
            self.heard = path.map(Path::to_path_buf);
        }
        self.spectrum.set_heard(heard);
    }

    /// The text file chosen in the dialog `pick_lyrics` asked for.
    pub fn lyrics_from(&mut self, path: PathBuf) {
        self.lyrics_file = Some(path);
    }

    /// The lyrics read from `path` into the field (a file too large or
    /// that cannot be read: an error under the fields).
    fn take_lyrics_file(&mut self, path: &Path) {
        let Some(form) = self.form.as_mut().filter(|f| f.state == State::Ready) else {
            return;
        };
        let Some(field) = form.lyrics.as_mut() else {
            return;
        };
        let read = std::fs::metadata(path)
            .and_then(|m| {
                if m.len() > LYRICS_MOST {
                    Err(std::io::Error::other(tr!(
                        "the file is larger than 1 MB",
                        "файл больше 1 МБ"
                    )))
                } else {
                    std::fs::read(path)
                }
            })
            .map(|bytes| text_of_file(&bytes));
        match read {
            Ok(text) => {
                field.value = text.trim_end().to_owned();
                field.touched = field.value != field.shown;
            }
            Err(e) => form.errors.push(format!("{}: {e}", path.display())),
        }
    }

    /// The picture of the cover shown, as it is: a new one waiting, else
    /// the tag's, else the folder's (as `details` finds the cover).
    fn cover_bytes(&self) -> Option<CoverSource> {
        let new = self
            .form
            .as_ref()
            .filter(|_| self.editing)
            .and_then(|f| f.cover.as_ref());
        match new.map(|c| &c.change) {
            Some(CoverChange::Set(data)) => return Some(CoverSource::Bytes(Arc::clone(data))),
            Some(CoverChange::Remove) => return None,
            None => {}
        }
        let (path, details) = self.shown.as_ref()?;
        let details = details.as_ref().ok()?;
        match &details.tag_cover {
            Some(bytes) => Some(CoverSource::Bytes(Arc::new(bytes.clone()))),
            None => Some(CoverSource::Folder(path.parent()?.to_path_buf())),
        }
    }

    /// The cover shown large; its picture read on a thread, the preview
    /// shown meanwhile.
    fn zoom_in(&mut self, ctx: &egui::Context) {
        let small = match self
            .form
            .as_ref()
            .filter(|_| self.editing)
            .and_then(|f| f.cover.as_ref())
        {
            Some(new) => new.preview.clone(),
            None => self.cover.as_ref().map(|(_, t)| t.clone()),
        };
        let Some(source) = self.cover_bytes() else {
            return;
        };
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        let spawned = std::thread::Builder::new()
            .name("cover zoom".into())
            .spawn(move || {
                let _ = tx.send(source.picture());
                ctx.request_repaint();
            });
        if let Err(e) = spawned {
            log::warn!("no cover thread: {e}");
        }
        self.zoom = Some(Zoom {
            small,
            big: None,
            job: Some(rx),
        });
    }

    /// The cover large over the window while it is open: the picture fit
    /// to the window (a small one at most twice its size), its size and
    /// format under it. A click, Esc or Enter closes it.
    fn show_zoom(&mut self, ctx: &egui::Context) {
        let Some(zoom) = &mut self.zoom else { return };
        if let Some(rx) = &zoom.job {
            match rx.try_recv() {
                Ok(read) => {
                    zoom.job = None;
                    let options = egui::TextureOptions::LINEAR
                        .with_mipmap_mode(Some(egui::TextureFilter::Linear));
                    zoom.big = read.map(|(image, note)| {
                        (ctx.load_texture("file_info_zoom", image, options), note)
                    });
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => zoom.job = None,
            }
        }
        let texture = zoom
            .big
            .as_ref()
            .map(|(t, _)| t)
            .or(zoom.small.as_ref())
            .cloned();
        let Some(texture) = texture else {
            // Nothing could be read: nothing to show.
            if zoom.job.is_none() {
                self.zoom = None;
            }
            return;
        };
        let note = zoom.big.as_ref().map(|(_, n)| n.clone());
        let reading = zoom.job.is_some();
        // The preview is small: its picture's own size is not known yet.
        let own_size = zoom.big.is_some();
        if super::cover_zoom(ctx, "file_info_zoom", &texture, note.as_deref(), reading, own_size) {
            self.zoom = None;
        }
    }

    /// The picture chosen in the dialog `pick_cover` asked for.
    pub fn cover_from(&mut self, path: PathBuf) {
        self.cover_picked = Some(Picked::File(path));
    }

    /// The picture taken in the window `find_cover` asked for.
    pub fn cover_found(&mut self, bytes: Arc<Vec<u8>>) {
        self.cover_picked = Some(Picked::Found(bytes));
    }

    /// What a cover is looked for by: the files shown, the album and its
    /// artist as typed in, else as the tag has them.
    fn cover_target(&self) -> super::cover_search::Target {
        let form = self.form.as_ref().filter(|f| f.state == State::Ready);
        let details = self.shown.as_ref().and_then(|(_, d)| d.as_ref().ok());
        let value = |key: edit::Key, tag: ItemKey| {
            let typed = form.and_then(|f| f.main.get(key as usize)).map(|f| f.value.trim().to_owned());
            typed.or_else(|| {
                let fields = &details?.fields;
                fields.iter().find(|(k, _)| *k == tag).map(|(_, v)| v.trim().to_owned())
            })
        };
        let of = |key, tag| value(key, tag).filter(|v| !v.is_empty());
        super::cover_search::Target {
            paths: match self.at.and_then(|i| self.paths.get(i)) {
                Some(path) => vec![path.clone()],
                None => self.paths.clone(),
            },
            query: crate::library::cover_search::Query {
                artist: of(edit::Key::AlbumArtist, ItemKey::AlbumArtist)
                    .or_else(|| of(edit::Key::Artist, ItemKey::TrackArtist))
                    .unwrap_or_default(),
                album: of(edit::Key::Album, ItemKey::AlbumTitle).unwrap_or_default(),
            },
            goes: super::cover_search::Goes::Info,
        }
    }

    /// The window of its own, for a dialog to be owned by; none: the
    /// program's.
    pub fn owner(&self) -> Option<isize> {
        self.windowed.then(|| self.window.hwnd()).flatten()
    }

    /// A change of the cover, editing first (a change waits for Save);
    /// saving it into the folder is done at once.
    fn cover_act(&mut self, ctx: &egui::Context, act: CoverAct) {
        self.cover_note = None;
        match act {
            CoverAct::SaveToFolder => {
                self.save_to_folder(ctx);
                return;
            }
            // Editing starts with the picture taken.
            CoverAct::Find => {
                self.find_cover = Some(self.cover_target());
                return;
            }
            CoverAct::Side(side) => {
                self.cover_side = side;
                let source = self
                    .form
                    .as_ref()
                    .filter(|_| self.editing)
                    .and_then(|f| f.cover.as_ref())
                    .and_then(|c| c.source.clone());
                if let Some(source) = source {
                    self.make_cover(ctx, source);
                }
                return;
            }
            _ => {}
        }
        if !self.editing {
            self.start_editing(ctx);
            if !self.editing {
                return;
            }
        }
        match act {
            CoverAct::Choose => self.pick_cover = true,
            CoverAct::Take(picked) => self.make_cover(ctx, picked),
            CoverAct::Remove | CoverAct::Keep => {
                if let Some(form) = &mut self.form {
                    form.cover = matches!(act, CoverAct::Remove).then_some(NewCover {
                        change: CoverChange::Remove,
                        preview: None,
                        source: None,
                    });
                }
            }
            CoverAct::SaveToFolder | CoverAct::Side(_) | CoverAct::Find => {}
        }
    }

    /// The picture made ready for the tags on a thread.
    fn make_cover(&mut self, ctx: &egui::Context, picked: Picked) {
        let side = self.cover_side.pixels();
        self.cover_job = Some(spawn_cover(ctx, move || {
            let path = match &picked {
                Picked::File(path) => path.as_path(),
                Picked::Found(_) => Path::new("cover"),
            };
            let made = crate::guard::catch(path, || {
                let bytes = match &picked {
                    Picked::Found(bytes) => bytes.to_vec(),
                    Picked::File(path) => {
                        let size = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
                        if size > MAX_PICTURE {
                            return Err(tr!("the picture is too large", "картинка слишком большая").into());
                        }
                        std::fs::read(path).map_err(|e| e.to_string())?
                    }
                };
                crate::library::covers::for_tag(bytes, side, details::COVER_SIDE)
            })
            .unwrap_or_else(|| Err(tr!("cannot be read", "не удалось прочитать").into()));
            let made = made.map_err(|e| match path.file_name() {
                Some(name) if matches!(picked, Picked::File(_)) => format!("{}: {e}", name.to_string_lossy()),
                _ => e,
            });
            CoverDone::Made(picked, made)
        }));
    }

    /// The cover shown (a new one, else the tag's) saved as its folder's
    /// `folder.jpg`, on a thread.
    fn save_to_folder(&mut self, ctx: &egui::Context) {
        let Some((folder, bytes)) = self.folder_cover() else {
            return;
        };
        self.cover_job = Some(spawn_cover(ctx, move || {
            CoverDone::Saved(crate::library::covers::save_folder_jpg(&folder, &bytes))
        }));
    }

    /// The folder of the files shown (all of them in one), and the cover
    /// that would be saved into it: the new one, else the tag's.
    fn folder_cover(&self) -> Option<(PathBuf, Arc<Vec<u8>>)> {
        let folder = self.folder()?;
        let new = self
            .form
            .as_ref()
            .filter(|_| self.editing)
            .and_then(|f| f.cover.as_ref());
        let bytes = match new.map(|c| &c.change) {
            Some(CoverChange::Set(data)) => Arc::clone(data),
            Some(CoverChange::Remove) => return None,
            None => match &self.shown {
                Some((path, Ok(d))) if path.parent() == Some(&folder) => {
                    Arc::new(d.tag_cover.clone()?)
                }
                _ => return None,
            },
        };
        Some((folder, bytes))
    }

    /// The folder of the file shown, or of all the files when they are of
    /// one.
    fn folder(&self) -> Option<PathBuf> {
        let mut paths = match self.at {
            Some(i) => self.paths.get(i..=i)?.iter(),
            None => self.paths.iter(),
        };
        let folder = paths.next()?.parent()?;
        paths
            .all(|p| p.parent() == Some(folder))
            .then(|| folder.to_path_buf())
    }

    /// What came from the cover's thread.
    fn poll_cover(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.cover_job else { return };
        let done = match rx.try_recv() {
            Ok(done) => done,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {
                self.cover_job = None;
                return;
            }
        };
        self.cover_job = None;
        match done {
            CoverDone::Made(source, Ok(made)) => {
                if let Some(form) = self.form.as_mut().filter(|_| self.editing) {
                    self.cover_note = Some((made_note(&made), false));
                    let preview =
                        ctx.load_texture("file_info_new_cover", made.preview, Default::default());
                    form.cover = Some(NewCover {
                        change: CoverChange::Set(Arc::new(made.data)),
                        preview: Some(preview),
                        source: Some(source),
                    });
                }
            }
            CoverDone::Saved(Ok(path)) => {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                self.cover_note = Some((
                    tr!(format!("Saved {name}"), format!("Сохранено: {name}")),
                    false,
                ));
                self.folder_saved = path.parent().map(Path::to_path_buf);
                // A file without a cover in its tag shows the folder's.
                if let Some(wanted) = self.wanted.clone() {
                    self.request(ctx, &wanted);
                }
            }
            CoverDone::Made(_, Err(e)) | CoverDone::Saved(Err(e)) => {
                self.cover_note = Some((e, true));
            }
        }
    }

    /// What the cover's menu offers now.
    fn cover_menu(&self, dropping: bool) -> CoverMenu {
        let new = self
            .form
            .as_ref()
            .filter(|_| self.editing)
            .and_then(|f| f.cover.as_ref());
        let in_tag = match self.at {
            Some(_) => self.shown.as_ref().is_some_and(|(p, d)| {
                Some(p) == self.wanted.as_ref() && d.as_ref().is_ok_and(|d| d.tag_cover.is_some())
            }),
            // All the files: some of them may have one.
            None => true,
        };
        CoverMenu {
            writable: self.paths.iter().any(|p| edit::writable(p)),
            folder: self.folder(),
            changed: new.is_some(),
            removable: match new.map(|c| &c.change) {
                Some(CoverChange::Set(_)) => true,
                Some(CoverChange::Remove) => false,
                None => in_tag,
            },
            savable: self.folder_cover().is_some(),
            side: self.cover_side,
            dropping,
            busy: self.cover_job.is_some(),
            note: self.cover_note.clone(),
        }
    }

    /// The window's keys: Esc or Enter closes it, the keys of "Edit
    /// tags" edit; editing, Esc gives up and Enter (no field holding it)
    /// saves.
    fn keys(&self, ctx: &egui::Context, keys: &Keymap, acts: &mut Vec<Act>) {
        // The cover shown large takes the keys, and the search for one.
        if self.zoom.is_some() || self.covered {
            return;
        }
        if self.editing {
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape)) {
                acts.push(Act::Cancel);
            }
            if ctx.memory(|m| m.focused().is_none())
                && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Enter))
            {
                acts.push(Act::Save);
            }
        } else {
            if ctx.input(|i| i.key_pressed(Key::Escape) || i.key_pressed(Key::Enter)) {
                acts.push(Act::Close);
            }
            let mut chords = keys.chords(Action::EditTags).to_vec();
            chords.extend_from_slice(keys.chords(Action::Spectrum));
            let cmds = crate::keymap::take(ctx, keys, |c| chords.contains(c));
            if cmds.contains(&Cmd::EditTags) {
                acts.push(Act::Edit);
            }
            if cmds.contains(&Cmd::Spectrum) {
                acts.push(Act::Spectrum);
            }
        }
    }

    /// The library whose genres the genre's field offers: they are
    /// gathered again when it is another (each frame while editing).
    pub fn set_library(&mut self, library: &crate::library::Library) {
        if self.editing && self.genres_of != Some(library.generation) {
            self.genres = crate::library::genres::of_library(library);
            self.genres_of = Some(library.generation);
        }
        // Several files: their track list (made again once written files
        // were read into a new library).
        if self.open
            && self.paths.len() > 1
            && self
                .album
                .as_ref()
                .is_none_or(|a| a.generation != library.generation)
        {
            self.album = Some(AlbumRows::of(library, &self.paths));
        }
        // One file: its album, made again for another file or library.
        let one = self.at.and_then(|i| self.paths.get(i)).filter(|_| self.open);
        match one {
            Some(path) => {
                let fresh = self
                    .place
                    .as_ref()
                    .is_some_and(|p| p.path == *path && p.generation == library.generation);
                if !fresh {
                    self.place = Place::of(library, path);
                }
            }
            None => self.place = None,
        }
    }

    /// The plays and the rating of the file shown, or of each file when
    /// all of them are (each frame, before `show`).
    pub fn set_stats(&mut self, stats: &crate::library::stats::Stats) {
        self.stat = self
            .at
            .and_then(|i| self.paths.get(i))
            .filter(|_| self.open)
            .map(|path| stats.get(path));
        self.stats.clear();
        if self.open && self.at.is_none() {
            self.stats.extend(self.paths.iter().map(|path| stats.get(path)));
        }
    }

    /// Draws the window while it is open; whether files were written (the
    /// library reads them again).
    pub fn show(&mut self, ctx: &egui::Context, owner: Option<isize>, keys: &Keymap) -> bool {
        self.spectrum.show(ctx, owner);
        let lrclib = self.lrclib;
        if let Some(form) = self.form.as_mut() {
            form.lrclib_on = lrclib;
        }
        self.poll(ctx);
        self.poll_cover(ctx);
        let written = self.poll_form(ctx);
        if !self.open {
            return written;
        }
        if let Some(picked) = self.cover_picked.take() {
            self.cover_act(ctx, CoverAct::Take(picked));
        }
        if let Some(path) = self.lyrics_file.take() {
            // The lyrics taken in are shown.
            set_tab(ctx, Tab::Lyrics);
            self.take_lyrics_file(&path);
        }
        // `METALAMP_INFO_ZOOM=1`: the cover large once it is read (GUI
        // checks, with `METALAMP_INFO`).
        if self.zoom.is_none()
            && self.cover.is_some()
            && ctx.cumulative_frame_nr() < 300
            && std::env::var_os("METALAMP_INFO_ZOOM").is_some()
            && !ctx.data(|d| d.get_temp::<bool>(egui::Id::new("info_zoomed")).unwrap_or(false))
        {
            ctx.data_mut(|d| d.insert_temp(egui::Id::new("info_zoomed"), true));
            self.zoom_in(ctx);
        }
        let fresh = std::mem::take(&mut self.fresh);
        if fresh {
            let room = ctx.content_rect().size();
            self.windowed = room.x < WIDTH + 64.0 || room.y < 420.0;
            self.window.reset();
        }
        let mut acts = Vec::new();
        if self.windowed {
            self.window(ctx, owner, fresh, keys, &mut acts);
        } else {
            let modal = egui::Modal::new(egui::Id::new("file_info"))
                .frame(
                    egui::Frame::window(&ctx.style_of(egui::Theme::Dark))
                        .fill(palette::panel_bg())
                        .inner_margin(egui::Margin::same(20))
                        .corner_radius(10.0),
                )
                .show(ctx, |ui| {
                    let height = ctx.content_rect().height();
                    self.content(ui, Some(height), &mut acts);
                    self.show_zoom(ctx);
                });
            if !fresh {
                self.keys(ctx, keys, &mut acts);
                if !self.editing && modal.should_close() {
                    acts.push(Act::Close);
                }
            }
        }
        for act in acts {
            self.act(ctx, act);
        }
        written
    }

    /// The info in a window of its own (the settings' way): frameless,
    /// owned by the program's window, centred over it; moved by its top,
    /// closed by the cross, Esc or Enter.
    fn window(
        &mut self,
        ctx: &egui::Context,
        owner: Option<isize>,
        fresh: bool,
        keys: &Keymap,
        acts: &mut Vec<Act>,
    ) {
        let size = vec2(WIDTH + 40.0, WINDOW_HEIGHT);
        let centre = ctx
            .input(|i| i.viewport().outer_rect)
            .unwrap_or(ctx.content_rect())
            .center();
        let builder = super::OwnWindow::builder(egui::ViewportBuilder::default())
            .with_title(window_title())
            .with_decorations(false)
            .with_resizable(true)
            .with_inner_size(size)
            .with_min_inner_size(vec2(WIDTH + 40.0, 360.0))
            .with_position(centre - size / 2.0)
            .with_minimize_button(false)
            .with_maximize_button(false)
            .with_taskbar(false)
            .with_icon(crate::window_icon());
        let id = egui::ViewportId::from_hash_of("file_info_window");
        let dark = palette::current().dark;
        ctx.show_viewport_immediate(id, builder, |ui, _class| {
            let ctx = ui.ctx().clone();
            self.window.follow(&ctx, window_title(), owner, dark);
            if ctx.input(|i| i.viewport().close_requested()) {
                acts.push(Act::Close);
            }
            crate::ui::frameless::resize_edges(ui, true);
            egui::CentralPanel::default()
                .frame(
                    egui::Frame::NONE
                        .fill(palette::panel_bg())
                        .inner_margin(egui::Margin::same(20)),
                )
                .show(ui, |ui| {
                    // Its top moves it; the widgets on it come later and
                    // take their clicks first.
                    let top = egui::Rect::from_min_size(
                        ctx.content_rect().min,
                        vec2(ctx.content_rect().width(), 20.0 + COVER),
                    );
                    crate::ui::frameless::drag_area(
                        ui,
                        top,
                        ui.id().with("info_drag"),
                        egui::Sense::hover(),
                    );
                    self.content(ui, None, acts);
                });
            self.show_zoom(&ctx);
            if !fresh {
                self.keys(&ctx, keys, acts);
            }
        });
    }

    /// The window's content: the hero and the body in a scroll area for
    /// `height` (the program's window), or the rest of a window of its own
    /// (none); editing, Cancel and Save under it.
    fn content(&mut self, ui: &mut Ui, height: Option<f32>, acts: &mut Vec<Act>) {
        ui.set_width(WIDTH);
        ui.spacing_mut().item_spacing = vec2(8.0, 4.0);
        crate::ui::settings::round_widgets(ui);
        let wanted = self.wanted.clone().unwrap_or_default();
        // Going to another file, the one before stays until it is read: a
        // window shrunk to "Reading..." for a moment and grown back blinked.
        let shown = self.shown.as_ref().map(|(_, d)| d);
        let cover = self.cover.as_ref().map(|(_, t)| t.clone());
        let saving = self
            .form
            .as_ref()
            .is_some_and(|f| f.state == State::Saving);
        let no_edit = match (self.at, shown) {
            (None, _) => sheet_track(&self.paths).or_else(|| {
                let ready = self.form.as_ref().is_some_and(|f| f.state == State::Ready);
                (!ready).then_some(tr!("Reading…", "Чтение…"))
            }),
            (Some(_), Some(Ok(d))) => sheet_track(std::slice::from_ref(&d.path)).or_else(|| {
                (!d.writable).then_some(tr!(
                    "Tags of this format cannot be written",
                    "Теги этого формата записать нельзя"
                ))
            }),
            (Some(_), _) => None,
        };
        let nav = Nav {
            no_edit,
            at: self.at,
            count: self.paths.len(),
            enabled: !saving && !self.stuck(),
            held: self.held(),
            album: self.album.as_ref().is_some_and(|a| !a.common[0].is_empty()),
        };
        let top = match (self.at, shown) {
            (None, _) => {
                let mut top = Top::all(
                    self.paths.len(),
                    self.form.as_ref(),
                    self.album.as_ref(),
                    !self.editing,
                );
                top.line = joined(&[&top.line, &album_stats(&self.stats)]);
                top
            }
            (Some(_), Some(Ok(d))) => {
                // The album's place of the file read (not of the next one
                // asked for meanwhile).
                let place = self.place.as_ref().filter(|p| p.path == d.path);
                let mut top = Top::of(d, place, self.stat);
                top.linked &= !self.editing;
                if self.editing {
                    top.actions = Actions::None;
                }
                top
            }
            (Some(_), _) => Top::named(&wanted),
        };
        // All the files: their cover when they are of one folder or one
        // album (an album of two discs in "CD1" and "CD2" showed none),
        // not the first file's for a mixed selection.
        let one_folder = self.paths.windows(2).all(|w| w[0].parent() == w[1].parent());
        let one_album = one_album(self.album.as_ref(), self.form.as_ref());
        let cover = cover.filter(|_| self.at.is_some() || one_folder || one_album);
        // A new cover waiting for Save is shown in its place (a removed
        // one as none).
        let new = self
            .form
            .as_ref()
            .filter(|_| self.editing)
            .and_then(|f| f.cover.as_ref());
        let cover = match new {
            Some(c) => c.preview.clone(),
            None => cover,
        };
        // A picture dropped on the window becomes the cover.
        let (dropped, dropping) = ui.ctx().input(|i| {
            let dropped = i
                .raw
                .dropped_files
                .iter()
                .map(|f| f.path())
                .find(|p| crate::library::covers::is_picture(p))
                .map(Path::to_path_buf);
            let dropping = i
                .raw
                .hovered_files
                .iter()
                .any(|f| f.path.as_deref().is_none_or(crate::library::covers::is_picture));
            (dropped, dropping)
        });
        if let Some(path) = dropped {
            acts.push(Act::Cover(CoverAct::Take(Picked::File(path))));
        }
        let menu = self.cover_menu(dropping);
        let hero_height = hero(ui, &top, cover.as_ref(), &menu, &nav, acts);

        let errors = self.form.as_ref().is_some_and(|f| !f.errors.is_empty());
        let footer = match (self.editing, errors) {
            (false, _) => 0.0,
            (true, false) => FOOTER,
            (true, true) => FOOTER + ERRORS + 6.0,
        };
        // A long tag (lyrics, many fields) scrolls within the screen
        // instead of pushing the window off it. The height is forced
        // (`min_scrolled_height`), not left to the room below: a centred
        // modal is placed by its size of the frame before, so an area that
        // only took the room left froze at the height the window had while
        // the file was read. In a window of its own (`height` none) the
        // area takes the rest of it.
        let room = height.map_or(ui.available_height() - footer, |h| {
            (h - 2.0 * 20.0 - hero_height - 60.0 - footer).max(120.0)
        });
        let editing = self.editing;
        let genres = &self.genres;
        let reading = |ui: &mut Ui| {
            ui.add_space(16.0);
            ui.horizontal(|ui| {
                ui.spinner();
                ui.weak(tr!("Reading…", "Чтение…"));
            });
        };
        match (self.at, shown) {
            (None, _) => match &mut self.form {
                Some(form) if editing => {
                    let paths = &self.paths;
                    scrolled(ui, room, |ui| {
                        ui.add_enabled_ui(!saving, |ui| {
                            body_all(ui, form, paths, editing, genres, acts)
                        });
                    });
                }
                Some(form) => {
                    let list = TrackList {
                        paths: &self.paths,
                        album: self.album.as_ref(),
                        heard: self.heard.as_deref(),
                        stats: &self.stats,
                    };
                    scrolled(ui, room, |ui| {
                        ui.add_enabled_ui(!saving, |ui| body_album(ui, form, &list, acts));
                    });
                }
                None => reading(ui),
            },
            (Some(_), None) => reading(ui),
            (Some(_), Some(Err(e))) => {
                ui.add_space(16.0);
                ui.colored_label(
                    palette::error(),
                    tr!(
                        format!("Cannot read the file: {e}"),
                        format!("Не удалось прочитать файл: {e}")
                    ),
                );
            }
            (Some(_), Some(Ok(d))) => {
                // Gone to another file, the one before stays shown until
                // it is read: its fields are shown as they are, not in
                // the other file's form.
                let form = self
                    .form
                    .as_mut()
                    .filter(|f| editing && f.paths.first() == Some(&d.path));
                let own = height.is_none();
                // Not editing, the body keeps its tallest height.
                let kept = (!editing).then_some(&mut self.kept_height);
                let room = BodyRoom { room, own, saving, kept };
                tabbed(ui, d, form, editing, genres, room, acts);
            }
        }
        if editing {
            // Its right edge where the fields end, left of the scroll bar.
            egui::Frame::new()
                .inner_margin(egui::Margin {
                    right: 14,
                    ..egui::Margin::ZERO
                })
                .show(ui, |ui| {
                    // One of several files: the files before and after it.
                    let steps = self.at.filter(|_| self.paths.len() > 1).map(|i| {
                        let next = Some(i + 1).filter(|&n| n < self.paths.len());
                        (i.checked_sub(1), next)
                    });
                    footer_row(ui, self.form.as_ref(), steps, acts)
                });
        }
    }
}

/// The body in a scroll area of `room` points, with room for the scroll
/// bar at the right edge (`set_max_width` here also shrank the area's
/// height to its minimum); the area's height: its content's, at most
/// `room` (not `inner_rect`'s, which is the area before it shrinks to
/// the content: `room`).
fn scrolled(ui: &mut Ui, room: f32, add: impl FnOnce(&mut Ui)) -> f32 {
    let shown = egui::ScrollArea::vertical()
        .id_salt("file_info_body")
        .min_scrolled_height(room)
        .max_height(room)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            right_margin().show(ui, add);
        });
    shown.content_size.y.min(room)
}

/// Where one file's body goes: `room` points (`own`: the rest of a window
/// of its own); `saving`: the fields are written; `kept`: the body's
/// tallest height so far, which it keeps (none: as tall as it is).
struct BodyRoom<'a> {
    room: f32,
    own: bool,
    saving: bool,
    kept: Option<&'a mut f32>,
}

/// One file's body: the tabs' row and the tab shown, in `room`;
/// `editing`: also while its form is not there yet (`form` none).
fn tabbed(
    ui: &mut Ui,
    d: &Details,
    mut form: Option<&mut Form>,
    editing: bool,
    genres: &[String],
    room: BodyRoom,
    acts: &mut Vec<Act>,
) {
    let BodyRoom {
        room,
        own,
        saving,
        mut kept,
    } = room;
    match tab_row(ui, d, form.as_deref_mut(), saving, acts) {
        Tab::Main => {
            scrolled(ui, room, |ui| {
                ui.add_enabled_ui(!saving, |ui| {
                    body_kept(ui, &mut kept, |ui| body_one(ui, d, form, editing, genres))
                });
            });
        }
        Tab::Lyrics => {
            // As tall as the main tab would be, so the window keeps its
            // size between the tabs: that tab laid out unseen, in a child
            // that takes no room. In a window of its own, the rest of it.
            let tall = if own {
                room
            } else {
                let mut probe = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(ui.available_rect_before_wrap())
                        .invisible(),
                );
                scrolled(&mut probe, room, |ui| {
                    body_kept(ui, &mut kept, |ui| {
                        body_one(ui, d, form.as_deref_mut(), editing, genres)
                    })
                })
            };
            ui.add_enabled_ui(!saving, |ui| lyrics_tab(ui, d, form, tall));
        }
    }
}

/// The body `add` lays out, made as tall as `kept` when shorter, else
/// kept as the tallest.
fn body_kept(ui: &mut Ui, kept: &mut Option<&mut f32>, add: impl FnOnce(&mut Ui)) {
    let top = ui.cursor().top();
    add(ui);
    if let Some(kept) = kept {
        let tall = ui.cursor().top() - top;
        if tall < **kept {
            ui.add_space(**kept - tall);
        } else {
            **kept = tall;
        }
    }
}

/// The body's margin on the right, where the scroll bar goes.
fn right_margin() -> egui::Frame {
    egui::Frame::new().inner_margin(egui::Margin {
        right: 14,
        ..egui::Margin::ZERO
    })
}

/// The tabs of one file's body: the tags (with the file's lines) and the
/// lyrics, apart since a song's lyrics shown whole made the window twice
/// as tall. Kept for the session in egui's memory.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Main,
    Lyrics,
}

fn tab(ctx: &egui::Context) -> Tab {
    ctx.data(|d| d.get_temp(tab_id()).unwrap_or(Tab::Main))
}

fn set_tab(ctx: &egui::Context, tab: Tab) {
    ctx.data_mut(|d| d.insert_temp(tab_id(), tab));
}

fn tab_id() -> egui::Id {
    egui::Id::new("info_tab")
}

/// The tabs' row under the hero, a line under it and the tab shown
/// underlined in the accent; the lyrics' lines counted beside their name,
/// a dot in the accent by a tab not shown that holds changes not saved.
/// On the right, on the lyrics' tab while editing, Clear and From a file.
/// The tab shown.
fn tab_row(
    ui: &mut Ui,
    d: &Details,
    form: Option<&mut Form>,
    saving: bool,
    acts: &mut Vec<Act>,
) -> Tab {
    let mut shown = tab(ui.ctx());
    let (count, touched) = {
        let form = form.as_deref();
        let lyrics = match form.and_then(|f| f.lyrics.as_ref()) {
            Some(f) => f.value.as_str(),
            None => value(d, &[ItemKey::UnsyncLyrics, ItemKey::Lyrics]),
        };
        let touched = |t: Tab| {
            form.is_some_and(|f| match t {
                Tab::Lyrics => f.lyrics.as_ref().is_some_and(|l| l.touched),
                Tab::Main => {
                    f.cover.is_some()
                        || f.main
                            .iter()
                            .chain(f.other.iter().map(|(_, o)| o))
                            .any(|o| o.touched)
                }
            })
        };
        (lyrics_lines(lyrics), [touched(Tab::Main), touched(Tab::Lyrics)])
    };
    ui.add_space(14.0);
    right_margin().show(ui, |ui| {
        let mut underlined = egui::Rect::NOTHING;
        // The height given, not left to what the row holds: the lyrics'
        // tools are taller than the tabs, and there while editing only.
        let size = vec2(ui.available_width(), TAB_ROW);
        let layout = egui::Layout::left_to_right(egui::Align::Center);
        let row = ui.allocate_ui_with_layout(size, layout, |ui| {
            ui.set_min_height(TAB_ROW);
            let gap = ui.spacing().item_spacing.x;
            ui.spacing_mut().item_spacing.x = 22.0;
            for (t, name) in [
                (Tab::Main, tr!("General", "Основные")),
                (Tab::Lyrics, tr!("Lyrics", "Текст")),
            ] {
                let on = t == shown;
                let note = (t == Tab::Lyrics && count > 0).then(|| count.to_string());
                let dot = !on && touched[t as usize];
                let mut resp = tab_button(ui, name, note, on, dot);
                if t == Tab::Lyrics {
                    resp = resp.on_hover_text(lyrics_note(count));
                }
                if resp.clicked() && !on {
                    set_tab(ui.ctx(), t);
                    shown = t;
                }
                if t == shown {
                    underlined = resp.rect;
                }
            }
            ui.spacing_mut().item_spacing.x = gap;
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_enabled_ui(!saving, |ui| {
                    // Editing, until the fields are read: nothing to clear.
                    let form = form.filter(|f| f.state != State::Reading && f.lyrics.is_some());
                    if let (Tab::Lyrics, Some(form)) = (shown, form) {
                        lyrics_tools(ui, form, acts);
                    }
                });
            });
        });
        let r = ui.available_rect_before_wrap();
        let y = row.response.rect.bottom() + 4.0;
        let painter = ui.painter();
        painter.hline(r.left()..=r.right(), y, egui::Stroke::new(1.0, palette::line()));
        painter.hline(
            underlined.left()..=underlined.right(),
            y,
            egui::Stroke::new(2.0, palette::accent()),
        );
        ui.add_space(6.0);
    });
    shown
}

/// Clear, From LRCLIB (while the setting allows it) and From a file, right
/// to left, for the lyrics being edited; what came of LRCLIB left of them.
fn lyrics_tools(ui: &mut Ui, form: &mut Form, acts: &mut Vec<Act>) {
    if ui
        .small_button(tr!("From a file…", "Из файла…"))
        .on_hover_text(tr!(
            "The lyrics from a text file (.txt, .lrc)",
            "Текст из текстового файла (.txt, .lrc)"
        ))
        .clicked()
    {
        acts.push(Act::PickLyrics);
    }
    let lrclib = form.lrclib.as_ref().filter(|l| l.one);
    if form.lrclib_on {
        let busy = lrclib.is_some_and(Lrclib::busy);
        let button = egui::Button::new(tr!("From LRCLIB", "Из LRCLIB")).small();
        if ui
            .add_enabled(!busy, button)
            .on_hover_text(tr!(
                "The lyrics from LRCLIB (lrclib.net) by the artist, title and album typed in and the track's length, synced ones with their times; written with the fields",
                "Текст из LRCLIB (lrclib.net) по введённым исполнителю, названию и альбому и длительности трека, синхронизированный — с метками времени; записывается вместе с полями"
            ))
            .clicked()
        {
            acts.push(Act::Lrclib { again: false });
        }
    }
    if let Some(field) = form.lyrics.as_mut() {
        let clear = egui::Button::new(tr!("Clear", "Очистить")).small();
        if ui.add_enabled(!field.value.is_empty(), clear).clicked() {
            field.value.clear();
            field.touched = field.value != field.shown;
        }
    }
    let answered = lrclib.and_then(|l| l.found.first());
    if form.lrclib_on
        && answered.is_some_and(|f| !matches!(f, Found::Waiting | Found::Unnamed))
        && ask_again_button(
            ui,
            tr!(
                "Ask LRCLIB again, not taking its answer kept",
                "Запросить в LRCLIB заново, не беря сохранённый ответ"
            ),
        )
    {
        acts.push(Act::Lrclib { again: true });
    }
    match answered {
        Some(Found::Waiting) => {
            ui.spinner();
        }
        Some(Found::Failed(e)) => {
            ui.label(RichText::new(tr!("LRCLIB did not answer", "LRCLIB не ответил")).color(palette::error()))
                .on_hover_text(e.as_str());
        }
        Some(other) => {
            let word = match other {
                Found::Lyrics(_) => tr!("from LRCLIB", "из LRCLIB"),
                Found::Instrumental => tr!("LRCLIB: an instrumental", "LRCLIB: инструментальная"),
                Found::Unnamed => tr!(
                    "No artist or title to look by",
                    "Нет исполнителя или названия для поиска"
                ),
                _ => tr!("not in LRCLIB", "нет в LRCLIB"),
            };
            ui.label(RichText::new(word).color(palette::text_weak()));
        }
        None => {}
    }
}

/// The refresh sign as a button of a small button's height, LRCLIB asked
/// again.
fn ask_again_button(ui: &mut Ui, tip: &str) -> bool {
    use crate::ui::icons::{self, Icon};
    let height = ui.spacing().interact_size.y;
    let (rect, resp) = ui.allocate_exact_size(vec2(height + 4.0, height), egui::Sense::click());
    let fill = if resp.hovered() {
        ui.painter().rect_filled(rect, 4.0, palette::hover());
        palette::hover()
    } else {
        palette::panel_bg()
    };
    let colour = if resp.hovered() {
        palette::text_bright()
    } else {
        palette::text()
    };
    icons::paint(ui.painter(), Icon::Refresh, rect.center(), 13.0, colour, fill);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tip)
        .clicked()
}

/// All the files at once, while editing: LRCLIB asked for every file's
/// lyrics (those with lyrics left alone), what came of it, written with
/// the fields.
fn lyrics_all(ui: &mut Ui, form: &Form, acts: &mut Vec<Act>) {
    ui.add_space(14.0);
    let lrclib = form.lrclib.as_ref().filter(|l| !l.one);
    let busy = lrclib.is_some_and(Lrclib::busy);
    section(ui, tr!("Lyrics", "Тексты песен"), |ui| {
        let button = egui::Button::new(tr!("Look on LRCLIB", "Найти в LRCLIB")).small();
        if ui
            .add_enabled(!busy, button)
            .on_hover_text(tr!(
                "Each file's lyrics from LRCLIB (lrclib.net) by its artist, title, album and length, synced ones with their times; files whose tag has lyrics are left as they are. Written with the fields.",
                "Текст каждого файла из LRCLIB (lrclib.net) по его исполнителю, названию, альбому и длительности, синхронизированный — с метками времени; файлы, в теге которых текст уже есть, не меняются. Записывается вместе с полями."
            ))
            .clicked()
        {
            acts.push(Act::Lrclib { again: false });
        }
    });
    if let Some(lrclib) = lrclib {
        panel(ui, |ui| {
            ui.horizontal(|ui| {
                if busy {
                    ui.spinner();
                }
                ui.label(RichText::new(lrclib.summary()).color(palette::text_weak()));
                let missing = lrclib
                    .found
                    .iter()
                    .any(|f| matches!(f, Found::None | Found::Failed(_)));
                if !busy
                    && missing
                    && ask_again_button(
                        ui,
                        tr!(
                            "Ask LRCLIB again for the files it had no lyrics for or did not answer",
                            "Запросить заново в LRCLIB тексты файлов, для которых их не нашлось или LRCLIB не ответил"
                        ),
                    )
                {
                    acts.push(Act::Lrclib { again: true });
                }
            });
        });
    }
}

/// A tab's name (bright when `on`; its underline is the row's), a weak
/// `note` after it and a `dot` in the accent.
fn tab_button(ui: &mut Ui, name: &str, note: Option<String>, on: bool, dot: bool) -> egui::Response {
    let font = egui::FontId::proportional(font::LIST);
    let small = egui::FontId::proportional(font::MARK);
    let galley = ui.painter().layout_no_wrap(name.to_owned(), font, palette::text());
    let note = note.map(|n| ui.painter().layout_no_wrap(n, small, palette::text_weak()));
    let gap = 5.0;
    let mut size = galley.size();
    if let Some(n) = &note {
        size.x += gap + n.size().x;
    }
    if dot {
        size.x += gap + 6.0;
    }
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let colour = if on {
        palette::text_bright()
    } else if resp.hovered() {
        palette::text()
    } else {
        palette::text_weak()
    };
    let painter = ui.painter();
    let mut x = rect.left();
    let text_w = galley.size().x;
    painter.galley_with_override_text_color(rect.left_top(), galley, colour);
    x += text_w;
    if let Some(n) = note {
        x += gap;
        let y = rect.bottom() - n.size().y - 1.0;
        painter.galley(egui::pos2(x, y), n.clone(), palette::text_weak());
        x += n.size().x;
    }
    if dot {
        x += gap;
        painter.circle_filled(egui::pos2(x + 3.0, rect.center().y), 3.0, palette::accent());
    }
    resp
}

/// The lyrics' tab, `tall` points high: the lyrics in a box filling it,
/// scrolled within it (its tools are in the tabs' row).
fn lyrics_tab(ui: &mut Ui, d: &Details, form: Option<&mut Form>, tall: f32) {
    // Editing, until the fields are read: as shown.
    let field = form
        .filter(|f| f.state != State::Reading)
        .and_then(|f| f.lyrics.as_mut());
    let width = ui.available_width();
    ui.allocate_ui(vec2(width, tall), |ui| {
        ui.set_min_height(tall);
        right_margin().show(ui, |ui| {
            let top = ui.cursor().top();
            // As the general tab's first field under the row.
            ui.add_space(8.0);
            let rest = (tall - (ui.cursor().top() - top)).max(60.0);
            match field {
                Some(field) => lyrics_field(ui, field, &d.path, rest),
                None => {
                    let lyrics = value(d, &[ItemKey::UnsyncLyrics, ItemKey::Lyrics]);
                    lyrics_box(ui, &d.path, rest, |ui, h| {
                        let mut text = lyrics;
                        ui.add(
                            egui::TextEdit::multiline(&mut text)
                                .frame(egui::Frame::NONE)
                                .hint_text(tr!("No lyrics", "Текста нет"))
                                .desired_width(ui.available_width())
                                .min_size(vec2(0.0, h)),
                        )
                    });
                }
            }
        });
    });
}

/// What the top of the window says: the title, the artist, the album with
/// its year and genre, the chips.
struct Top {
    title: String,
    artist: String,
    /// The album; a link to all its tracks when `linked`.
    album: String,
    linked: bool,
    /// After the album: "2026 · Power Metal · track 1 of 11" (one file),
    /// "year · genre · 11 tracks · 48:12" (all of them).
    line: String,
    chips: Vec<String>,
    /// One file's plays and rating.
    stat: Option<crate::library::stats::Stat>,
    /// The buttons under the chips (none while editing).
    actions: Actions,
}

/// The buttons under the hero's chips.
#[derive(Clone, Copy, PartialEq)]
enum Actions {
    None,
    /// Play, Add to playlist, Edit, Spectrum, Folder.
    Track,
    /// Play, Add to playlist, Edit, Folder.
    Album,
}

impl Top {
    /// One file read: its album a link when the library holds more of its
    /// tracks (`place`), its place in it after the year and the genre.
    fn of(d: &Details, place: Option<&Place>, stat: Option<crate::library::stats::Stat>) -> Top {
        let title = match value(d, &[ItemKey::TrackTitle]) {
            "" => stem(&d.path),
            t => t.to_owned(),
        };
        let album = value(d, edit::Key::Album.items());
        let at = position(
            value(d, edit::Key::Track.items()),
            value(d, edit::Key::Disc.items()),
            place,
        );
        let line = [
            value(d, edit::Key::Year.items()),
            value(d, edit::Key::Genre.items()),
            &at,
        ];
        Top {
            title,
            artist: hero_artist(d).to_owned(),
            album: album.to_owned(),
            linked: !album.is_empty() && place.is_some_and(|p| p.paths.len() > 1),
            line: joined(&line),
            chips: chips(d),
            stat,
            actions: Actions::Track,
        }
    }

    /// While the file is read, or when it cannot be: its name alone.
    fn named(path: &Path) -> Top {
        Top {
            title: stem(path),
            artist: String::new(),
            album: String::new(),
            linked: false,
            line: String::new(),
            chips: Vec::new(),
            stat: None,
            actions: Actions::None,
        }
    }

    /// All the files as an album: the album they share as the title (else
    /// their number), its artist, "year · genre · 11 tracks · 48:12", and
    /// the chips of all of them; `actions`: Play, Add to playlist and Show
    /// in folder under them (not while editing). Their tags as read once
    /// they are, the library's meanwhile.
    fn all(count: usize, form: Option<&Form>, album: Option<&AlbumRows>, actions: bool) -> Top {
        let [name, artist, year, genre] = match form.filter(|f| f.state != State::Reading) {
            Some(form) => {
                let artist = match form.common(edit::Key::Artist) {
                    "" => form.common(edit::Key::AlbumArtist),
                    a => a,
                };
                [
                    form.common(edit::Key::Album),
                    artist,
                    form.common(edit::Key::Year),
                    form.common(edit::Key::Genre),
                ]
                .map(str::to_owned)
            }
            None => album.map(|a| a.common.clone()).unwrap_or_default(),
        };
        let files =
            crate::i18n::count(count as u64, ["file", "files"], ["файл", "файла", "файлов"]);
        let tracks =
            crate::i18n::count(count as u64, ["track", "tracks"], ["трек", "трека", "треков"]);
        let duration = album
            .and_then(|a| a.duration_ms)
            .map(format::time)
            .unwrap_or_default();
        let (title, count) = if name.is_empty() {
            (files, String::new())
        } else {
            (name, tracks)
        };
        Top {
            title,
            artist,
            album: String::new(),
            linked: false,
            line: joined(&[&year, &genre, &count, &duration]),
            chips: album.map(|a| a.chips.clone()).unwrap_or_default(),
            stat: None,
            actions: if actions { Actions::Album } else { Actions::None },
        }
    }
}

/// The artist under the title: the track's, else the album's.
fn hero_artist(d: &Details) -> &str {
    value(d, &[ItemKey::TrackArtist, ItemKey::AlbumArtist])
}

/// A track or disc number as tags write it ("3", "03", "3/10"): the
/// number (0: none) and the total.
fn number_and_total(text: &str) -> (u32, Option<u32>) {
    let mut parts = text.split('/');
    let number = parts
        .next()
        .and_then(|n| n.trim().parse().ok())
        .unwrap_or(0);
    let total = parts
        .next()
        .and_then(|n| n.trim().parse().ok())
        .filter(|&t| t > 0);
    (number, total)
}

/// The track's place for the hero: "track 3 of 10", the disc before it
/// when the album has several ("disc 2, track 3 of 10"). The tag's
/// numbers first, the total from the library when the tag lacks it; the
/// place in the album's order when the tag has no number.
fn position(track: &str, disc: &str, place: Option<&Place>) -> String {
    let (number, total) = number_and_total(track);
    let (disc, discs) = number_and_total(disc);
    let (number, of, disc) = if number > 0 {
        let of = total.or(place.map(|p| p.on_disc as u32));
        let several = discs.is_some_and(|d| d > 1) || place.is_some_and(|p| p.discs);
        let disc = if disc > 0 {
            disc
        } else {
            place.map_or(0, |p| p.disc.into())
        };
        (number, of, (several && disc > 0).then_some(disc))
    } else if let Some(p) = place {
        (p.at as u32 + 1, Some(p.paths.len() as u32), None)
    } else {
        return String::new();
    };
    let track = match of.filter(|&of| of >= number && of > 1) {
        Some(of) => tr!(format!("track {number} of {of}"), format!("трек {number} из {of}")),
        None => tr!(format!("track {number}"), format!("трек {number}")),
    };
    match disc {
        Some(d) => tr!(format!("disc {d}, {track}"), format!("диск {d}, {track}")),
        None => track,
    }
}

fn stem(path: &Path) -> String {
    path.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// The parts that are not empty, with dots between them.
fn joined(parts: &[&str]) -> String {
    let parts: Vec<&str> = parts.iter().copied().filter(|s| !s.is_empty()).collect();
    parts.join("  ·  ")
}

/// Going through several files: the one shown (none: all of them), how
/// many, and whether it can be done now (not while writing).
struct Nav {
    /// Why the tags cannot be edited, the disabled Edit's tip.
    no_edit: Option<&'static str>,
    at: Option<usize>,
    count: usize,
    enabled: bool,
    /// Why another file cannot be gone to now (`InfoView::held`), the
    /// disabled buttons' tip.
    held: Option<&'static str>,
    /// The files are one album (the library's index says): the way back
    /// to all of them is named so.
    album: bool,
}

/// The top of the window: the cover, the title, the artist, the album
/// line (the album a link to its tracks), the rating and the plays, the
/// chips and the buttons; in the corner the cross and, for several files,
/// "« Album" and the arrows. Its height.
fn hero(
    ui: &mut Ui,
    top: &Top,
    cover: Option<&TextureHandle>,
    menu: &CoverMenu,
    nav: &Nav,
    acts: &mut Vec<Act>,
) -> f32 {
    let shown = ui.horizontal_top(|ui| {
        cover_button(ui, cover, menu, acts);
        ui.add_space(8.0);
        ui.vertical(|ui| {
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                    if super::close_cross(ui) {
                        acts.push(Act::Close);
                    }
                    if nav.count > 1 {
                        ui.add_space(6.0);
                        ui.add_enabled_ui(nav.enabled && nav.held.is_none(), |ui| {
                            nav_buttons(ui, nav, acts)
                        });
                    }
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Min), |ui| {
                        ui.add(
                            egui::Label::new(
                                RichText::new(&top.title)
                                    .size(22.0)
                                    .strong()
                                    .color(palette::text_bright()),
                            )
                            .truncate(),
                        );
                    });
                });
            });
            if !top.artist.is_empty() {
                ui.add(
                    egui::Label::new(RichText::new(&top.artist).size(16.0).color(palette::text()))
                        .truncate(),
                );
            }
            album_line(ui, top, acts);
            if let Some(stat) = top.stat {
                ui.add_space(2.0);
                ui.horizontal(|ui| {
                    if let Some(n) = rating_stars(ui, stat.rating) {
                        acts.push(Act::Rate(n));
                    }
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new(plays_line(stat))
                            .size(font::NOTE)
                            .color(palette::text_weak()),
                    );
                });
            }
            if !top.chips.is_empty() {
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                    for text in &top.chips {
                        chip(ui, text);
                    }
                });
            }
            match top.actions {
                Actions::None => {}
                Actions::Album => {
                    ui.add_space(10.0);
                    album_actions(ui, nav, acts);
                }
                Actions::Track => {
                    ui.add_space(10.0);
                    track_actions(ui, nav, acts);
                }
            }
            if let Some((text, error)) = &menu.note {
                ui.add_space(8.0);
                let colour = if *error {
                    palette::error()
                } else {
                    palette::text_weak()
                };
                ui.add(egui::Label::new(RichText::new(text).size(font::NOTE).color(colour)).wrap());
            }
        });
    });
    shown.response.rect.height()
}

/// The album (a link to all its tracks when `top.linked`), then the rest
/// of the line in the weak colour.
fn album_line(ui: &mut Ui, top: &Top, acts: &mut Vec<Act>) {
    if top.album.is_empty() && top.line.is_empty() {
        return;
    }
    const SIZE: f32 = font::TEXT;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        if !top.album.is_empty() {
            let colour = if top.linked {
                palette::text()
            } else {
                palette::text_weak()
            };
            let label = egui::Label::new(RichText::new(&top.album).size(SIZE).color(colour)).truncate();
            if top.linked {
                let resp = ui.add(label.sense(egui::Sense::click()));
                if resp.hovered() {
                    let r = resp.rect;
                    ui.painter().hline(
                        r.left()..=r.right(),
                        r.bottom() - 1.0,
                        egui::Stroke::new(1.0, palette::text()),
                    );
                }
                if resp
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text(tr!(
                        "All the album's tracks at once",
                        "Все треки альбома сразу"
                    ))
                    .clicked()
                {
                    acts.push(Act::Album);
                }
            } else {
                ui.add(label);
            }
        }
        if !top.line.is_empty() {
            let line = if top.album.is_empty() {
                top.line.clone()
            } else {
                format!("  ·  {}", top.line)
            };
            ui.add(
                egui::Label::new(RichText::new(line).size(SIZE).color(palette::text_weak()))
                    .truncate(),
            );
        }
    });
}

/// The width of a star of the rating, in points.
const STAR: f32 = 18.0;

/// Five stars, as many filled as `rating` (under the pointer, as many as
/// a click gives); the rating clicked: the star clicked, or none (0) when
/// it is the rating already.
fn rating_stars(ui: &mut Ui, rating: u8) -> Option<u8> {
    use crate::ui::icons::{self, Icon};
    let (rect, resp) = ui.allocate_exact_size(vec2(5.0 * STAR, STAR), egui::Sense::click());
    let under = resp.hover_pos().map(|p| star_at(p.x, rect.left(), STAR));
    let shown = under.unwrap_or(rating);
    let painter = ui.painter();
    for i in 1..=5u8 {
        let centre = egui::pos2(rect.left() + (f32::from(i) - 0.5) * STAR, rect.center().y);
        let (icon, colour) = if i <= shown {
            let colour = if under.is_some() {
                palette::accent()
            } else {
                palette::text()
            };
            (Icon::StarFilled, colour)
        } else {
            (Icon::Star, palette::text_weak())
        };
        icons::paint(painter, icon, centre, 14.0, colour, palette::panel_bg());
    }
    let resp = resp
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(rating_tip(rating));
    let clicked = under.filter(|_| resp.clicked())?;
    Some(if clicked == rating { 0 } else { clicked })
}

/// The tip of a rating's stars.
fn rating_tip(rating: u8) -> &'static str {
    match rating {
        0 => tr!("No rating: a click on a star gives one", "Без оценки: щелчок по звезде ставит её"),
        _ => tr!(
            "A click on a star rates the track, on the same star again takes the rating away",
            "Щелчок по звезде ставит оценку, повторный по той же — снимает"
        ),
    }
}

/// "12 plays · last played yesterday", or "never played".
fn plays_line(stat: crate::library::stats::Stat) -> String {
    if stat.plays == 0 {
        return tr!("Never played", "Ещё не прослушан").to_owned();
    }
    let plays = crate::i18n::count(
        u64::from(stat.plays),
        ["play", "plays"],
        ["прослушивание", "прослушивания", "прослушиваний"],
    );
    if stat.last == 0 {
        return plays;
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let when = when(stat.last, now);
    tr!(
        format!("{plays}  ·  last played {when}"),
        format!("{plays}  ·  последний раз {when}")
    )
}

/// A day gone by, said as near ones are: today, yesterday, 5 days ago,
/// a date past a month.
fn when(then: u64, now: u64) -> String {
    let day = crate::win::local_date;
    if day(then) == day(now) || then > now {
        return tr!("today", "сегодня").to_owned();
    }
    if day(then) == day(now.saturating_sub(86_400)) {
        return tr!("yesterday", "вчера").to_owned();
    }
    let days = (now - then).div_ceil(86_400).max(2);
    if days <= 30 {
        crate::i18n::count(days, ["day ago", "days ago"], ["день назад", "дня назад", "дней назад"])
    } else {
        format::date(then)
    }
}

/// The buttons under one file's chips: Play, Add to playlist, Edit,
/// Spectrum, Folder. In Russian they take nearly all the room there is.
fn track_actions(ui: &mut Ui, nav: &Nav, acts: &mut Vec<Act>) {
    use crate::ui::icons::Icon;
    let at = nav.at.unwrap_or(0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let tip = if nav.count > 1 {
            tr!(
                "Play the track: where the playlist holds it, else the playlist becomes these files, played from this one",
                "Воспроизвести трек: из плейлиста, если он там есть, иначе плейлист заменят эти файлы, начиная с этого"
            )
        } else {
            tr!(
                "Play the track: where the playlist holds it, else the playlist becomes this track",
                "Воспроизвести трек: из плейлиста, если он там есть, иначе плейлист заменит этот трек"
            )
        };
        if icon_text_button(ui, Icon::Play, tr!("Play", "Воспроизвести"), tip).clicked() {
            acts.push(Act::PlayTrack(at));
        }
        if icon_text_button(
            ui,
            Icon::Plus,
            tr!("Add to playlist", "В плейлист"),
            tr!(
                "Add the track to the playlist's end",
                "Добавить трек в конец плейлиста"
            ),
        )
        .clicked()
        {
            acts.push(Act::Enqueue);
        }
        edit_button(ui, nav.no_edit, acts);
        let tip = crate::keymap::with_key(
            tr!(
                "The spectrum of the whole track in a window of its own",
                "Спектр всего трека в отдельном окне"
            ),
            Cmd::Spectrum,
        );
        if icon_text_button(ui, Icon::Chart, tr!("Spectrum", "Спектр"), &tip).clicked() {
            acts.push(Act::Spectrum);
        }
        if icon_text_button(
            ui,
            Icon::Folder,
            tr!("Folder", "Папка"),
            tr!(
                "Open the file's folder in Explorer, the file selected",
                "Открыть папку файла в Проводнике, выделив файл"
            ),
        )
        .clicked()
        {
            acts.push(Act::ShowFolder);
        }
    });
}

/// "« Album" (or "« All N" when the files are not one album; not while
/// all of them are shown), the previous file, "3 / 12", the next one
/// (laid out from the right).
fn nav_buttons(ui: &mut Ui, nav: &Nav, acts: &mut Vec<Act>) {
    use crate::ui::icons::Icon;
    let n = nav.count;
    let next = match nav.at {
        None => Some(0),
        Some(i) if i + 1 < n => Some(i + 1),
        Some(_) => None,
    };
    let previous = nav.at.and_then(|i| i.checked_sub(1));
    let held = |r: egui::Response| match nav.held {
        Some(why) => r.on_disabled_hover_text(why),
        None => r,
    };
    let tip = tr!("Next file", "Следующий файл");
    if held(
        ui.add_enabled_ui(next.is_some(), |ui| super::icon_button(ui, Icon::Next, false, tip))
            .inner,
    )
    .clicked()
    {
        acts.push(Act::Go(next));
    }
    if let Some(i) = nav.at {
        ui.label(RichText::new(format!("{} / {n}", i + 1)).color(palette::text_weak()));
    }
    let tip = tr!("Previous file", "Предыдущий файл");
    if held(
        ui.add_enabled_ui(previous.is_some(), |ui| {
            super::icon_button(ui, Icon::Prev, false, tip)
        })
        .inner,
    )
    .clicked()
    {
        acts.push(Act::Go(previous));
    }
    // Back to all of them, from one; shown as all of them, the arrow to
    // the first file is enough.
    if nav.at.is_some() {
        ui.add_space(4.0);
        let (text, tip) = if nav.album {
            (
                tr!("« Album".to_owned(), "« Альбом".to_owned()),
                tr!("All the album's tracks at once", "Все треки альбома сразу"),
            )
        } else {
            (
                tr!(format!("« All {n}"), format!("« Все {n}")),
                tr!("All the files at once", "Все файлы сразу"),
            )
        };
        if held(ui.button(text).on_hover_text(tip)).clicked() {
            acts.push(Act::Go(None));
        }
    }
}

/// How the main fields are shown: as the file's details have them, as
/// all the files share them, or in text fields.
enum Mode<'a> {
    Read(&'a Details),
    All(&'a Form),
    Edit(&'a mut Form),
}

/// One file's sections (the tab `Tab::Main`): the main fields, the tag's
/// other fields (only those it has), then the file. The names of every section
/// in one column. Editing (`form`), the fields of `edit` in text fields;
/// `editing` without a form ready (the next file read, or written), laid
/// out as with one, so the window keeps its height.
fn body_one(
    ui: &mut Ui,
    d: &Details,
    form: Option<&mut Form>,
    editing: bool,
    genres: &[String],
) {
    if !editing {
        body_read(ui, d);
        return;
    }
    // Under the tabs' row.
    ui.add_space(8.0);
    ui.spacing_mut().item_spacing.y = 6.0;
    // Editing: the fields `edit` read (in the order shown), the others as
    // they are.
    let form = form.filter(|f| f.state != State::Reading);
    let mut more: Vec<Other> = d
        .fields
        .iter()
        .filter(|(k, _)| edit::is_other(*k))
        .map(|(k, v)| {
            let edited = form
                .as_ref()
                .and_then(|f| f.other.iter().position(|(o, _)| o == k));
            match edited {
                Some(i) => Other::Edited(*k, i),
                None => Other::Shown(*k, v.as_str()),
            }
        })
        .collect();
    if let Some(f) = &form {
        for (i, (k, _)) in f.other.iter().enumerate() {
            if !more.iter().any(|o| o.key() == *k) {
                more.push(Other::Edited(*k, i));
            }
        }
    }
    // The usual fields the tag can hold and does not show yet.
    let addable: Vec<(edit::Group, ItemKey)> = form
        .as_ref()
        .filter(|f| f.state == State::Ready)
        .map(|f| {
            f.addable
                .iter()
                .filter(|(_, k)| !more.iter().any(|o| o.key() == *k))
                .copied()
                .collect()
        })
        .unwrap_or_default();
    let file = file_lines(d);
    let names = main_names()
        .chain(more.iter().map(|o| field_name(o.key())))
        .chain(file.iter().map(|l| l.name.clone()));
    let width = names_width(ui, names);
    let pad = EDIT_PAD;

    // No "Main" heading: the tab is named so.
    let mut form = form;
    panel(ui, |ui| match form.as_mut() {
        Some(f) => main_lines(ui, width, pad, &mut Mode::Edit(f), genres),
        // Editing, until the fields are read: as shown.
        None => main_lines(ui, width, pad, &mut Mode::Read(d), genres),
    });

    // Editing, "Add a field" stays (disabled while there is nothing to
    // add): gone for the frames the next file was read, the window
    // shrank by its line and grew back, a blink.
    if !more.is_empty() || !addable.is_empty() || editing {
        ui.add_space(14.0);
        let mut added = None;
        section(ui, tr!("Additional", "Дополнительно"), |ui| {
            if editing {
                ui.add_enabled_ui(!addable.is_empty(), |ui| {
                    added = add_field_button(ui, &addable);
                });
            }
        });
        if let (Some(key), Some(f)) = (added, form.as_mut()) {
            f.other.push((key, Field::default()));
            f.focus_other = Some(key);
            ui.ctx().request_repaint();
        }
        if !more.is_empty() {
            panel(ui, |ui| {
                for o in &more {
                    let n = field_name(o.key());
                    match (o, &mut form) {
                        (Other::Edited(key, i), Some(f)) => line(ui, width, &n, pad, |ui| {
                            let focus = f.focus_other == Some(*key);
                            if focus {
                                f.focus_other = None;
                            }
                            if let Some((_, field)) = f.other.get_mut(*i) {
                                text_field(ui, field, false, true, None, focus, None);
                            }
                        }),
                        (Other::Shown(_, text), _) => line(ui, width, &n, pad, |ui| {
                            boxed(ui, text, "", Some(1), None);
                        }),
                        (Other::Edited(..), None) => {}
                    }
                }
            });
        }
    }

    // The lyrics are a tab of their own (`Tab::Lyrics`). Show in folder
    // here: the hero's buttons are gone while editing.
    ui.add_space(14.0);
    section(ui, tr!("File", "Файл"), |ui| {
        if ui
            .small_button(tr!("Show in folder", "Показать в папке"))
            .clicked()
        {
            crate::win::show_in_folder(&d.path);
        }
    });
    panel(ui, |ui| file_section(ui, width, &file));
}

/// One file's tags, not editing, in panels of fields, each a name with its
/// value right of it, as the file's lines and the fields while editing: the
/// main fields, all of them (an empty one a dash), two a line
/// (`main_cells`); the tag's other fields it has (`other_cells`); then the
/// file's lines. The values of all the panels start at one line, the same
/// for every file (a name longer than the usual ones moves its own panel
/// only).
fn body_read(ui: &mut Ui, d: &Details) {
    ui.add_space(10.0);
    let main = main_cells(d);
    let rows = paired(&main);
    let usual = [picture_name(PictureType::CoverFront), "ReplayGain".to_owned()];
    let [left, right] = columns(ui, &rows);
    let left = left.max(names_width(ui, usual.into_iter()));
    if d.tags.is_empty() {
        ui.label(RichText::new(tr!("The file has no tags", "Тегов в файле нет")).color(palette::text_weak()));
    } else {
        panel(ui, |ui| cells_grid(ui, &rows, [left, right]));
        let others = other_cells(ui, d, left.max(right));
        if !others.is_empty() {
            let rows = paired(&others);
            let own = columns(ui, &rows);
            ui.add_space(14.0);
            heading(ui, tr!("Additional", "Дополнительно"));
            let names = [left.max(own[0]), right.max(own[1])];
            panel(ui, |ui| cells_grid(ui, &rows, names));
        }
    }
    let file = file_lines(d);
    let width = names_width(ui, file.iter().map(|l| l.name.clone())).max(left);
    ui.add_space(14.0);
    heading(ui, tr!("File", "Файл"));
    panel(ui, |ui| {
        ui.spacing_mut().item_spacing.y = ROW_GAP;
        file_section(ui, width, &file);
    });
}

/// A field of `cells_grid`: its name and its value; `wide`: a line of its
/// own, else half of one.
struct Cell {
    name: String,
    value: String,
    wide: bool,
}

/// The main fields, two a line in pairs that go together: the title and
/// the track with its disc, the artist and the album artist, the album and
/// the year, the genre and the composer; the comment a line of its own.
fn main_cells(d: &Details) -> Vec<Cell> {
    use edit::Key;
    let text = |key: Key| value(d, key.items());
    let cell = |key: Key, value: String| Cell {
        name: main_name(key),
        value,
        wide: key == Key::Comment,
    };
    [
        Key::Title,
        Key::Track,
        Key::Artist,
        Key::AlbumArtist,
        Key::Album,
        Key::Year,
        Key::Genre,
        Key::Composer,
        Key::Comment,
    ]
    .into_iter()
    .map(|key| match key {
        Key::Track => cell(key, track_and_disc(text(key), text(Key::Disc))),
        _ => cell(key, text(key).to_owned()),
    })
    .collect()
}

/// The track's number and, when the tag has one, its disc's: `2 / 11  ·
/// disc 1 / 2`; what is not a number as written.
fn track_and_disc(track: &str, disc: &str) -> String {
    let number = |text: &str| match number_and_total(text) {
        (0, _) => text.trim().to_owned(),
        (n, Some(total)) => format!("{n} / {total}"),
        (n, None) => n.to_string(),
    };
    let (track, disc) = (number(track), number(disc));
    // A disc "0" or "0/0": some programs' way to write none.
    let disc = if disc.chars().all(|c| matches!(c, '0' | '/')) {
        String::new()
    } else {
        tr!(format!("disc {disc}"), format!("диск {disc}"))
    };
    joined(&[&track, &disc])
}

/// The tag's other fields it has (not the lyrics, a tab, nor ReplayGain,
/// the file's lines): half a line when the value fits beside a names'
/// column as wide as `names` and the widest of theirs, else a line.
fn other_cells(ui: &Ui, d: &Details, names: f32) -> Vec<Cell> {
    let names = names.max(names_width(ui, other_tags(d).map(|(k, _)| field_name(k))));
    let room = half_width(ui.available_width() - 2.0 * PANEL_PAD) - names - NAME_GAP;
    other_tags(d)
        .map(|(k, v)| Cell {
            name: field_name(k),
            value: v.to_owned(),
            wide: too_long(ui, v, room),
        })
        .collect()
}

/// A value of more than one line in `room` points.
fn too_long(ui: &Ui, value: &str, room: f32) -> bool {
    let font = egui::TextStyle::Body.resolve(ui.style());
    let galley = ui
        .painter()
        .layout_no_wrap(value.to_owned(), font, palette::text());
    value.contains('\n') || galley.size().x > room
}

/// The tag's other fields it has, but not the lyrics (a tab) nor
/// ReplayGain (the file's lines).
fn other_tags(d: &Details) -> impl Iterator<Item = (ItemKey, &str)> {
    d.fields
        .iter()
        .filter(|(k, v)| edit::is_other(*k) && !is_gain(*k) && !v.trim().is_empty())
        .map(|(k, v)| (*k, v.as_str()))
}

/// ReplayGain's fields, which the file's lines say.
fn is_gain(key: ItemKey) -> bool {
    matches!(
        key,
        ItemKey::ReplayGainTrackGain
            | ItemKey::ReplayGainTrackPeak
            | ItemKey::ReplayGainAlbumGain
            | ItemKey::ReplayGainAlbumPeak
    )
}

/// The room between the two fields of a line, in points.
const COLUMN_GAP: f32 = 24.0;
/// The room between a name and its value, in points.
const NAME_GAP: f32 = 12.0;
/// The room between the lines of a panel, in points.
const ROW_GAP: f32 = 7.0;
/// A panel's margin inside, in points.
const PANEL_PAD: f32 = 14.0;
/// The margin of the track list's panel: with a line's own it is
/// `PANEL_PAD`.
const LIST_PAD: f32 = PANEL_PAD - 8.0;

/// Half a line of `width`, less the gap.
fn half_width(width: f32) -> f32 {
    ((width - COLUMN_GAP) / 2.0).floor()
}

/// The fields in lines, in their order: two that are not `wide` share one,
/// a field left alone has the whole of it.
fn paired(cells: &[Cell]) -> Vec<(&Cell, Option<&Cell>)> {
    let mut out = Vec::new();
    let mut rest = cells.iter().peekable();
    while let Some(first) = rest.next() {
        let second = if first.wide {
            None
        } else {
            rest.next_if(|c| !c.wide)
        };
        out.push((first, second));
    }
    out
}

/// The names' columns `rows` need: the left fields', the right ones'.
fn columns(ui: &Ui, rows: &[(&Cell, Option<&Cell>)]) -> [f32; 2] {
    [
        names_width(ui, rows.iter().map(|(l, _)| l.name.clone())),
        names_width(ui, rows.iter().filter_map(|(_, r)| Some(r.as_ref()?.name.clone()))),
    ]
}

/// The lines of `paired`; `names`: the names' columns of the left fields
/// and of the right ones.
fn cells_grid(ui: &mut Ui, rows: &[(&Cell, Option<&Cell>)], names: [f32; 2]) {
    let whole = ui.available_width();
    let half = half_width(whole);
    ui.spacing_mut().item_spacing.y = ROW_GAP;
    for (first, second) in rows {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = COLUMN_GAP;
            let width = if second.is_some() { half } else { whole };
            field_cell(ui, width, names[0], first);
            if let Some(second) = second {
                field_cell(ui, half, names[1], second);
            }
        });
    }
}

/// A field in `width` points: its name in a column of `names`, its value,
/// which a click copies; an empty one a dash, all of it dimmed, so the
/// fields that say something stand out.
fn field_cell(ui: &mut Ui, width: f32, names: f32, c: &Cell) {
    let layout = egui::Layout::top_down(egui::Align::Min);
    ui.allocate_ui_with_layout(vec2(width, 0.0), layout, |ui| {
        ui.set_width(width);
        let empty = c.value.trim().is_empty();
        if empty {
            ui.multiply_opacity(0.55);
        }
        line(ui, names, &c.name, 0.0, |ui| {
            if empty {
                ui.label(RichText::new("—").color(palette::text_weak()));
            } else {
                copied_value(ui, &c.value);
            }
        });
    });
}

/// A rounded panel a shade lighter than the window, the whole width.
fn panel(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    padded_panel(ui, PANEL_PAD, add);
}

fn padded_panel(ui: &mut Ui, pad: f32, add: impl FnOnce(&mut Ui)) {
    egui::Frame::new()
        .fill(palette::card_bg())
        .corner_radius(8.0)
        .inner_margin(egui::Margin::same(pad as i8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui);
        });
}

/// A panel's heading, over it, as the settings' sections have theirs.
fn heading(ui: &mut Ui, title: &str) {
    section(ui, title, |_| {});
}

/// A field of the section "Additional": in a text field (its place in
/// `Form::other`) or as it is.
enum Other<'a> {
    Edited(ItemKey, usize),
    Shown(ItemKey, &'a str),
}

impl Other<'_> {
    fn key(&self) -> ItemKey {
        match self {
            Other::Edited(k, _) | Other::Shown(k, _) => *k,
        }
    }
}

/// All the files at once: the main fields (the value they share, or
/// "(different)"), the files that could not be read, the files' names
/// (a click shows that file).
fn body_all(
    ui: &mut Ui,
    form: &mut Form,
    paths: &[PathBuf],
    editing: bool,
    genres: &[String],
    acts: &mut Vec<Act>,
) {
    ui.add_space(18.0);
    ui.spacing_mut().item_spacing.y = 6.0;
    let others = form.other.iter().map(|(k, _)| field_name(*k));
    let width = names_width(ui, main_names().chain(others));
    heading(ui, tr!("Main", "Основное"));
    // Until the files are read, empty boxes of the same size.
    panel(ui, |ui| {
        if editing && form.state != State::Reading {
            main_lines(ui, width, EDIT_PAD, &mut Mode::Edit(form), genres);
        } else {
            main_lines(ui, width, EDIT_PAD, &mut Mode::All(form), genres);
            errors(ui, &form.errors);
        }
    });
    if form.state != State::Reading {
        other_lines_all(ui, form, width, editing);
    }
    if editing && form.state == State::Ready && form.lrclib_on {
        lyrics_all(ui, form, acts);
    }
    ui.add_space(14.0);
    heading(ui, tr!("Files", "Файлы"));
    let found = form.lrclib.as_ref().filter(|l| !l.one).map(|l| &l.found);
    let held = if editing { form.held(true) } else { None };
    panel(ui, |ui| {
        for (i, path) in paths.iter().enumerate() {
            let text = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            // What LRCLIB gave the file, after its name.
            let mut job = egui::text::LayoutJob::default();
            let font = egui::FontId::proportional(font::LIST);
            job.append(&text, 0.0, egui::TextFormat::simple(font.clone(), palette::text()));
            let state = found.and_then(|f| f.get(i));
            if let Some(word) = state.and_then(Found::word) {
                let colour = match state {
                    Some(Found::Lyrics(_)) => palette::accent(),
                    Some(Found::Failed(_)) => palette::error(),
                    _ => palette::text_weak(),
                };
                job.append(
                    &format!("  ·  {word}"),
                    0.0,
                    egui::TextFormat::simple(egui::FontId::proportional(font::NOTE), colour),
                );
            }
            let mut tip = path.display().to_string();
            if let Some(Found::Failed(e)) = state {
                tip = format!("{tip}\n{e}");
            }
            // Going to the file is not offered while it cannot be done.
            if let Some(why) = held {
                ui.add(egui::Label::new(job).truncate())
                    .on_hover_text(format!("{tip}\n\n{why}"));
                continue;
            }
            let resp = ui
                .add(
                    egui::Label::new(job)
                        .truncate()
                        .sense(egui::Sense::click()),
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(tip);
            if resp.clicked() {
                acts.push(Act::Go(Some(i)));
            }
        }
    });
}

/// What the track list of all the files shows: the files, their lines
/// (none until the library was asked, for a frame) and the track heard.
struct TrackList<'a> {
    paths: &'a [PathBuf],
    album: Option<&'a AlbumRows>,
    heard: Option<&'a Path>,
    /// Each file's plays and rating, in `paths`' order.
    stats: &'a [crate::library::stats::Stat],
}

/// All the files at once, not editing, as an album: the track list, then
/// the tags every file shares (only those not empty; the main fields the
/// files differ in are named under them, not shown as "(different)").
fn body_album(ui: &mut Ui, form: &Form, list: &TrackList, acts: &mut Vec<Act>) {
    ui.add_space(18.0);
    heading(ui, tr!("Tracks", "Треки"));
    // The lines' own ground under the pointer reaches past their texts.
    padded_panel(ui, LIST_PAD, |ui| track_list(ui, list, acts));
    ui.add_space(14.0);
    heading(ui, tr!("Shared tags", "Общие теги"));
    panel(ui, |ui| shared_tags(ui, form));
}

/// The height of a line of the track list, in points.
const TRACK_ROW: f32 = 28.0;

/// The files as an album's tracks: the number (a play button under the
/// pointer, a loudspeaker for the track heard), the title (and the artist
/// on a compilation), the length; a disc's heading before its tracks when
/// there are several. A click shows the file, the play button plays all
/// of them from it.
fn track_list(ui: &mut Ui, list: &TrackList, acts: &mut Vec<Act>) {
    let Some(album) = list.album else { return };
    let rows = &album.rows;
    let mut discs: Vec<u16> = rows.iter().map(|r| r.disc).filter(|&d| d > 0).collect();
    discs.sort_unstable();
    discs.dedup();
    let several_discs = discs.len() > 1;
    let numbers: Vec<String> = rows
        .iter()
        .enumerate()
        .map(|(i, r)| match r.track {
            0 => (i + 1).to_string(),
            n => n.to_string(),
        })
        .collect();
    let font = egui::FontId::proportional(font::TEXT);
    let number_width = numbers
        .iter()
        .map(|n| {
            ui.painter()
                .layout_no_wrap(n.clone(), font.clone(), palette::text_weak())
                .size()
                .x
        })
        .fold(14.0, f32::max);
    let length_width = rows
        .iter()
        .filter(|r| r.duration_ms > 0)
        .map(|r| {
            ui.painter()
                .layout_no_wrap(format::time(u64::from(r.duration_ms)), font.clone(), palette::text_weak())
                .size()
                .x
        })
        .fold(0.0, f32::max);
    let most_plays = list.stats.iter().map(|s| s.plays).max().unwrap_or(0);
    ui.spacing_mut().item_spacing.y = 0.0;
    let mut disc = None;
    for (i, row) in rows.iter().enumerate() {
        if several_discs && row.disc > 0 && disc != Some(row.disc) {
            disc = Some(row.disc);
            if i > 0 {
                ui.add_space(10.0);
            }
            ui.label(
                RichText::new(tr!(
                    format!("Disc {}", row.disc),
                    format!("Диск {}", row.disc)
                ))
                .size(font::NOTE)
                .strong()
                .color(palette::text_weak()),
            );
            ui.add_space(4.0);
        }
        let Some(path) = list.paths.get(i) else { break };
        let line = TrackLine {
            at: i,
            row,
            number: &numbers[i],
            number_width,
            heard: list.heard == Some(path.as_path()),
            artist: album.various,
            path,
            stat: list.stats.get(i).copied(),
            most_plays,
            length_width,
        };
        track_row(ui, &line, acts);
    }
}

/// A line of the track list.
struct TrackLine<'a> {
    at: usize,
    row: &'a Row,
    number: &'a str,
    number_width: f32,
    heard: bool,
    /// The artist after the title (a compilation).
    artist: bool,
    path: &'a Path,
    /// Its plays and rating (none: not known yet).
    stat: Option<crate::library::stats::Stat>,
    /// The plays of the track played most of the list: the popularity bar
    /// is the share of it (none for 0).
    most_plays: u32,
    /// The widest length of the list: the columns before it line up.
    length_width: f32,
}

/// The width of the popularity bar, and of a star of a track's rating.
const POPULARITY: f32 = 40.0;
const SMALL_STAR: f32 = 14.0;

/// How much of the popularity bar a track's plays fill: their share of
/// the most played track's, a sliver at least for one play.
fn popularity(plays: u32, most: u32) -> f32 {
    if plays == 0 || most == 0 {
        return 0.0;
    }
    (plays as f32 / most as f32).clamp(0.1, 1.0)
}

/// The star under the pointer at `x` of five stars from `left`, each
/// `width` wide (1 to 5).
fn star_at(x: f32, left: f32, width: f32) -> u8 {
    (((x - left) / width).floor() as i32 + 1).clamp(1, 5) as u8
}

/// What the album's tracks were heard and rated, for the top's line:
/// "86 plays  ·  ★ 4.2" (the mean of the tracks rated), "" for none.
fn album_stats(stats: &[crate::library::stats::Stat]) -> String {
    let plays: u64 = stats.iter().map(|s| u64::from(s.plays)).sum();
    let rated: Vec<u8> = stats.iter().map(|s| s.rating).filter(|&r| r > 0).collect();
    let plays = if plays == 0 {
        String::new()
    } else {
        crate::i18n::count(plays, ["play", "plays"], ["прослушивание", "прослушивания", "прослушиваний"])
    };
    let rating = if rated.is_empty() {
        String::new()
    } else {
        let mean = rated.iter().map(|&r| f32::from(r)).sum::<f32>() / rated.len() as f32;
        let text = format!("{mean:.1}");
        let text = text.strip_suffix(".0").unwrap_or(&text);
        tr!(format!("★ {text}"), format!("★ {}", text.replace('.', ",")))
    };
    joined(&[&plays, &rating])
}

fn track_row(ui: &mut Ui, line: &TrackLine, acts: &mut Vec<Act>) {
    use crate::ui::icons::{self, Icon};
    let (rect, resp) =
        ui.allocate_exact_size(vec2(ui.available_width(), TRACK_ROW), egui::Sense::click());
    // The number's place plays (made after the line: it takes its clicks).
    let lead = egui::Rect::from_min_size(rect.min, vec2(line.number_width + 18.0, TRACK_ROW));
    let play = ui.interact(
        lead,
        ui.id().with(("album_track_play", line.at)),
        egui::Sense::click(),
    );
    // From the right: the length, the rating (a place kept even with
    // none, so that it can be given), the popularity bar when any of the
    // list was played.
    let length_left = rect.right() - 8.0 - line.length_width;
    let stars_rect = egui::Rect::from_min_max(
        egui::pos2(length_left - 16.0 - 5.0 * SMALL_STAR, rect.top()),
        egui::pos2(length_left - 16.0, rect.bottom()),
    );
    let stars = ui.interact(
        stars_rect,
        ui.id().with(("album_track_stars", line.at)),
        egui::Sense::click(),
    );
    let bar_right = stars_rect.left() - 14.0;
    let columns_left = if line.most_plays > 0 {
        bar_right - POPULARITY
    } else {
        stars_rect.left()
    };
    let hovered = resp.hovered() || play.hovered() || stars.hovered();
    let painter = ui.painter();
    if hovered {
        painter.rect_filled(rect, 6.0, palette::hover());
    }
    let mid = rect.center().y;
    let left = rect.left() + 8.0;
    let number_centre = egui::pos2(left + line.number_width / 2.0, mid);
    let fill = if hovered {
        palette::hover()
    } else {
        palette::card_bg()
    };
    if hovered {
        let colour = if play.hovered() {
            palette::accent()
        } else {
            palette::text_bright()
        };
        icons::paint(painter, Icon::Play, number_centre, 12.0, colour, fill);
    } else if line.heard {
        icons::paint(painter, Icon::Volume(2), number_centre, 14.0, palette::playing(), fill);
    } else {
        painter.text(
            egui::pos2(left + line.number_width, mid),
            egui::Align2::RIGHT_CENTER,
            line.number,
            egui::FontId::proportional(font::TEXT),
            palette::text_weak(),
        );
    }
    let length = match line.row.duration_ms {
        0 => String::new(),
        ms => format::time(u64::from(ms)),
    };
    let length = painter.layout_no_wrap(
        length,
        egui::FontId::proportional(font::TEXT),
        palette::text_weak(),
    );
    painter.galley(
        egui::pos2(rect.right() - 8.0 - length.size().x, mid - length.size().y / 2.0),
        length,
        palette::text_weak(),
    );
    let stat = line.stat.unwrap_or_default();
    if line.most_plays > 0 {
        let bar = egui::Rect::from_min_max(
            egui::pos2(bar_right - POPULARITY, mid - 2.0),
            egui::pos2(bar_right, mid + 2.0),
        );
        painter.rect_filled(bar, 2.0, palette::text_weak().gamma_multiply(0.25));
        let share = popularity(stat.plays, line.most_plays);
        if share > 0.0 {
            let mut filled = bar;
            filled.set_width(POPULARITY * share);
            let colour = if line.heard {
                palette::playing()
            } else {
                palette::text_weak()
            };
            painter.rect_filled(filled, 2.0, colour);
        }
    }
    // The rating's stars; under the pointer, the empty ones too, and as
    // many filled as a click gives.
    let under = stars
        .hover_pos()
        .map(|p| star_at(p.x, stars_rect.left(), SMALL_STAR));
    let shown = under.unwrap_or(stat.rating);
    for i in 1..=5u8 {
        let centre = egui::pos2(stars_rect.left() + (f32::from(i) - 0.5) * SMALL_STAR, mid);
        if i <= shown {
            let colour = if under.is_some() {
                palette::accent()
            } else {
                palette::text_weak()
            };
            icons::paint(painter, Icon::StarFilled, centre, 11.0, colour, fill);
        } else if hovered {
            let colour = palette::text_weak().gamma_multiply(0.6);
            icons::paint(painter, Icon::Star, centre, 11.0, colour, fill);
        }
    }
    let colour = if line.heard {
        palette::playing()
    } else if hovered {
        palette::text_bright()
    } else {
        palette::text()
    };
    let title_left = left + line.number_width + 14.0;
    let mut job = egui::text::LayoutJob::default();
    job.append(
        &line.row.title,
        0.0,
        egui::TextFormat::simple(egui::FontId::proportional(font::LIST), colour),
    );
    if line.artist && !line.row.artist.is_empty() {
        job.append(
            &format!("  ·  {}", line.row.artist),
            0.0,
            egui::TextFormat::simple(egui::FontId::proportional(font::NOTE), palette::text_weak()),
        );
    }
    job.wrap = egui::text::TextWrapping {
        max_width: (columns_left - 16.0 - title_left).max(20.0),
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    let painter = ui.painter();
    painter.galley(
        egui::pos2(title_left, mid - galley.size().y / 2.0),
        galley,
        colour,
    );
    let plays = line.stat.map(plays_line).map(|p| format!("{p}\n")).unwrap_or_default();
    let tip = format!(
        "{}\n{plays}{}\n\n{}",
        line.row.title,
        line.path.display(),
        tr!("A click shows the file's details", "Щелчок — сведения о файле")
    );
    let resp = resp
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tip);
    let play = play
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tr!(
            "Play the tracks from this one",
            "Воспроизвести треки начиная с этого"
        ));
    let stars = stars
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(rating_tip(stat.rating));
    if play.clicked() {
        acts.push(Act::Play(line.at));
    } else if let Some(n) = under.filter(|_| stars.clicked()) {
        acts.push(Act::RateTrack(line.at, if n == stat.rating { 0 } else { n }));
    } else if resp.clicked() {
        acts.push(Act::Go(Some(line.at)));
    }
}

/// The main fields after the title and the track's number (each file has
/// its own), in `MAIN`'s order.
fn album_keys() -> impl Iterator<Item = edit::Key> {
    MAIN.iter()
        .flat_map(|l| match l {
            Line::One(k) => [Some(*k), None],
            Line::Two(a, b) => [Some(*a), Some(*b)],
        })
        .flatten()
        .filter(|k| !matches!(k, edit::Key::Title | edit::Key::Track))
}

/// The tags every file shares and has, as text; then the main fields the
/// files differ in, named (title and track left out: each file has its
/// own); the files that could not be read.
fn shared_tags(ui: &mut Ui, form: &Form) {
    if form.state == State::Reading {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.weak(tr!("Reading the tags…", "Чтение тегов…"));
        });
        return;
    }
    let shared = |f: &Field| !f.mixed && !f.shown.trim().is_empty();
    let main = album_keys().filter_map(|k| {
        let f = form.main.get(k as usize).filter(|f| shared(f))?;
        Some((main_name(k), f.shown.as_str()))
    });
    let other = form.other.iter().filter(|(_, f)| shared(f));
    let lines: Vec<(String, &str)> = main
        .chain(other.map(|(k, f)| (field_name(*k), f.shown.as_str())))
        .collect();
    let differ: Vec<String> = album_keys()
        .filter(|&k| form.main.get(k as usize).is_some_and(|f| f.mixed))
        .map(|k| main_name(k).to_lowercase())
        .collect();
    // Two a line, as one file's.
    let names = names_width(ui, lines.iter().map(|(n, _)| n.clone()));
    let room = half_width(ui.available_width()) - names - NAME_GAP;
    let cells: Vec<Cell> = lines
        .into_iter()
        .map(|(name, value)| Cell {
            wide: too_long(ui, value, room),
            value: value.to_owned(),
            name,
        })
        .collect();
    let rows = paired(&cells);
    let columns = columns(ui, &rows);
    cells_grid(ui, &rows, columns);
    if cells.is_empty() {
        ui.weak(tr!("The files share no tags", "Общих тегов у файлов нет"));
    }
    if !differ.is_empty() {
        ui.add_space(6.0);
        let list = differ.join(", ");
        ui.label(
            RichText::new(tr!(
                format!("Different in the files: {list}"),
                format!("У файлов различаются: {list}")
            ))
            .size(font::NOTE)
            .color(palette::text_weak()),
        )
        .on_hover_text(tr!(
            "Each file's own values are on its page (a click on its track) and while editing",
            "Значения каждого файла — на его странице (щелчок по треку) и при редактировании"
        ));
    }
    errors(ui, &form.errors);
}

/// The buttons under the album's chips: Play, Add to playlist, Edit,
/// Folder.
fn album_actions(ui: &mut Ui, nav: &Nav, acts: &mut Vec<Act>) {
    use crate::ui::icons::Icon;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        if icon_text_button(
            ui,
            Icon::Play,
            tr!("Play", "Воспроизвести"),
            tr!(
                "Replace the playlist with these tracks and play them",
                "Заменить плейлист этими треками и воспроизвести"
            ),
        )
        .clicked()
        {
            acts.push(Act::Play(0));
        }
        if icon_text_button(
            ui,
            Icon::Plus,
            tr!("Add to playlist", "В плейлист"),
            tr!(
                "Add these tracks to the playlist's end",
                "Добавить эти треки в конец плейлиста"
            ),
        )
        .clicked()
        {
            acts.push(Act::Enqueue);
        }
        edit_button(ui, nav.no_edit, acts);
        if icon_text_button(
            ui,
            Icon::Folder,
            tr!("Folder", "Папка"),
            tr!("Open the folder in Explorer", "Открыть папку в Проводнике"),
        )
        .clicked()
        {
            acts.push(Act::ShowFolder);
        }
    });
}

/// A button with a painted icon before its text.
fn icon_text_button(
    ui: &mut Ui,
    icon: crate::ui::icons::Icon,
    text: &str,
    tip: &str,
) -> egui::Response {
    use crate::ui::icons;
    let id = ui.id().with(("info_action", icon));
    let size = egui::Vec2::splat(icons::SIZE);
    let shown = egui::Button::new((egui::Atom::custom(id, size), text)).atom_ui(ui);
    let response = shown.response.clone().on_hover_text(tip);
    if let Some(rect) = shown.rect(id) {
        let visuals = ui.style().interact(&response);
        icons::paint(
            ui.painter(),
            icon,
            rect.center(),
            icons::SIZE,
            visuals.text_color(),
            visuals.weak_bg_fill,
        );
    }
    response
}

/// All the files' other fields ("(different)" where they differ or some
/// lack it); editing, in text fields, a value typed in written to every
/// file, and the usual fields all of them can hold to be added.
fn other_lines_all(ui: &mut Ui, form: &mut Form, width: f32, editing: bool) {
    let addable: Vec<(edit::Group, ItemKey)> = if editing {
        form.addable
            .iter()
            .filter(|(_, k)| !form.other.iter().any(|(o, _)| o == k))
            .copied()
            .collect()
    } else {
        Vec::new()
    };
    if form.other.is_empty() && addable.is_empty() {
        return;
    }
    ui.add_space(14.0);
    let mut added = None;
    section(ui, tr!("Additional", "Дополнительно"), |ui| {
        if !addable.is_empty() {
            added = add_field_button(ui, &addable);
        }
    });
    if let Some(key) = added {
        form.other.push((key, Field::default()));
        form.focus_other = Some(key);
        ui.ctx().request_repaint();
    }
    let Form {
        other, focus_other, ..
    } = form;
    if other.is_empty() {
        return;
    }
    panel(ui, |ui| {
        for (key, field) in other.iter_mut() {
            line(ui, width, &field_name(*key), EDIT_PAD, |ui| {
                if editing {
                    let focus = *focus_other == Some(*key);
                    if focus {
                        *focus_other = None;
                    }
                    text_field(ui, field, false, true, None, focus, None);
                } else if field.mixed {
                    boxed(ui, "", tr!("(different)", "(разные)"), Some(1), None);
                } else {
                    boxed(ui, &field.shown, "", Some(1), None);
                }
            });
        }
    });
}

/// The names of the main fields, in `MAIN`'s order.
fn main_names() -> impl Iterator<Item = String> {
    MAIN.iter().map(|l| match l {
        Line::One(k) | Line::Two(k, _) => main_name(*k),
    })
}

fn main_name(key: edit::Key) -> String {
    field_name(key.items()[0])
}

/// A name beside a text field is lowered to the text in it, in points.
const EDIT_PAD: f32 = 3.0;

/// The main fields, `pad` the names lowered; `genres` the library's, for
/// the genre's menu.
fn main_lines(ui: &mut Ui, width: f32, pad: f32, mode: &mut Mode, genres: &[String]) {
    let second = names_width(
        ui,
        MAIN.iter().filter_map(|l| match l {
            Line::Two(_, k) => Some(main_name(*k)),
            Line::One(_) => None,
        }),
    );
    for l in &MAIN {
        match l {
            Line::One(k) => line(ui, width, &main_name(*k), pad, |ui| {
                main_cell(ui, mode, *k, None, genres);
            }),
            Line::Two(first, then) => line(ui, width, &main_name(*first), pad, |ui| {
                cell(ui, SHORT, |ui| {
                    main_cell(ui, mode, *first, Some(SHORT - 12.0), genres)
                });
                cell(ui, second, |ui| {
                    ui.vertical(|ui| {
                        ui.add_space(pad);
                        name(ui, &main_name(*then));
                    });
                });
                main_cell(ui, mode, *then, None, genres);
            }),
        }
    }
}

/// A main field's value, `width` points wide in a text field (else the
/// room left). The genre's, while editing, has a menu of genres beside it.
fn main_cell(
    ui: &mut Ui,
    mode: &mut Mode,
    key: edit::Key,
    width: Option<f32>,
    genres: &[String],
) {
    let comment = key == edit::Key::Comment;
    let rows = comment.then_some(2);
    match mode {
        Mode::Read(d) => boxed(ui, value(d, key.items()), "", rows, width),
        Mode::All(form) => match form.main.get(key as usize) {
            Some(f) if f.mixed => boxed(ui, "", tr!("(different)", "(разные)"), rows, width),
            Some(f) => boxed(ui, &f.shown, "", rows, width),
            None => boxed(ui, "", "", rows, width),
        },
        Mode::Edit(form) => {
            // The first field takes the keys once the fields came.
            let focus = key == edit::Key::Title && std::mem::take(&mut form.focus_first);
            if let Some(f) = form.main.get_mut(key as usize) {
                let valid = !f.touched || key.takes(&f.value);
                if key == edit::Key::Genre {
                    genre_field(ui, f, valid, genres);
                } else {
                    text_field(ui, f, comment, valid, width, focus, None);
                }
            }
        }
    }
}

/// A field in a text field: "(different)" as a hint while the files differ
/// in it and nothing was typed; red while not what the field takes. `id`:
/// its own, else egui's.
fn text_field(
    ui: &mut Ui,
    f: &mut Field,
    multiline: bool,
    valid: bool,
    width: Option<f32>,
    focus: bool,
    id: Option<egui::Id>,
) -> egui::Response {
    let hint = if f.mixed && !f.touched {
        tr!("(different)", "(разные)")
    } else {
        ""
    };
    let edit = if multiline {
        egui::TextEdit::multiline(&mut f.value).desired_rows(2)
    } else {
        egui::TextEdit::singleline(&mut f.value)
    };
    let mut edit = edit
        .hint_text(hint)
        .desired_width(width.unwrap_or(ui.available_width()));
    if !valid {
        edit = edit.text_color(palette::error());
    }
    if let Some(id) = id {
        edit = edit.id(id);
    }
    let resp = ui.add(edit);
    // Typed back to what it was (a mixed field emptied again): left
    // alone, not written empty to every file.
    if resp.changed() {
        f.touched = f.value != f.shown;
    }
    if focus {
        resp.request_focus();
        resp.scroll_to_me(Some(egui::Align::Center));
    }
    super::take_leaving_key(ui, &resp);
    resp
}

/// The most genres suggested under the genre's field as it is typed in.
const SUGGESTIONS: usize = 8;

/// What the genre's field remembers between frames: the suggestion chosen
/// with the arrows, the text the suggestions were hidden for (Esc, or one
/// taken), where they were shown (a click on them takes the field's
/// focus away before it is a click).
#[derive(Clone, Default)]
struct Suggest {
    chosen: Option<usize>,
    hidden: Option<String>,
    rect: Option<egui::Rect>,
}

/// The genre's field while editing: under it, as it is typed in, the
/// genres that start with the text, then those with a word starting with
/// it, then those containing it (`suggestions`); Up and Down choose one,
/// Enter or a click takes it, Esc hides them. Beside it, the menu of all
/// of them (`genre_menu`).
fn genre_field(ui: &mut Ui, f: &mut Field, valid: bool, genres: &[String]) {
    let room = ui.available_width() - MENU_BUTTON - ui.spacing().item_spacing.x;
    let id = ui.make_persistent_id("genre_field");
    let memory = id.with("suggest");
    let mut state: Suggest = ui.data(|d| d.get_temp(memory)).unwrap_or_default();
    let focused = ui.memory(|m| m.has_focus(id));
    let pointer = ui.input(|i| i.pointer.hover_pos());
    let over = state
        .rect
        .zip(pointer)
        .is_some_and(|(r, p)| r.contains(p));
    let offered = |f: &Field, state: &Suggest| -> Vec<&str> {
        let hidden = state.hidden.as_deref() == Some(f.value.as_str());
        if f.touched && !hidden {
            suggestions(&f.value, genres)
        } else {
            Vec::new()
        }
    };
    let list = if focused || over {
        offered(f, &state)
    } else {
        Vec::new()
    };
    if state.chosen.is_some_and(|c| c >= list.len()) {
        state.chosen = None;
    }
    let mut take = None;
    // Taken before the field sees them: the arrows would move its cursor,
    // Enter and Esc take its focus away (and Esc would end the editing).
    if focused && !list.is_empty() {
        let n = list.len();
        ui.input_mut(|i| {
            let none = egui::Modifiers::NONE;
            if i.consume_key(none, Key::ArrowDown) {
                state.chosen = Some(state.chosen.map_or(0, |c| (c + 1) % n));
            }
            if i.consume_key(none, Key::ArrowUp) {
                state.chosen = Some(state.chosen.map_or(n - 1, |c| (c + n - 1) % n));
            }
            if let Some(c) = state.chosen
                && i.consume_key(none, Key::Enter)
            {
                take = Some(list[c].to_owned());
            }
            if i.consume_key(none, Key::Escape) {
                state.hidden = Some(f.value.clone());
            }
        });
    }
    let resp = text_field(ui, f, false, valid, Some(room), false, Some(id));
    if resp.changed() {
        state.chosen = None;
    }
    genre_menu(ui, f, genres);

    let list = if take.is_none() && (focused || over || resp.has_focus()) {
        offered(f, &state)
    } else {
        Vec::new()
    };
    state.rect = None;
    if !list.is_empty() {
        let width = resp.rect.width();
        let shown = egui::Area::new(memory.with("list"))
            // Over the modal (a foreground area) without being its
            // sublayer.
            .order(egui::Order::Tooltip)
            .fixed_pos(resp.rect.left_bottom() + vec2(0.0, 2.0))
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_width(width - 12.0);
                    for (i, g) in list.iter().enumerate() {
                        let item = egui::Button::selectable(state.chosen == Some(i), *g)
                            .min_size(vec2(ui.available_width(), 0.0));
                        if ui.add(item).clicked() {
                            take = Some((*g).to_owned());
                        }
                    }
                });
            });
        state.rect = Some(shown.response.rect);
    }
    if let Some(g) = take {
        f.value = g;
        f.touched = f.value != f.shown;
        state.chosen = None;
        state.hidden = Some(f.value.clone());
        state.rect = None;
        // Back to the field, its cursor at the end.
        ui.memory_mut(|m| m.request_focus(id));
        if let Some(mut edit) = egui::text_edit::TextEditState::load(ui.ctx(), id) {
            let end = egui::text::CCursor::new(f.value.chars().count());
            edit.cursor
                .set_char_range(Some(egui::text::CCursorRange::one(end)));
            edit.store(ui.ctx(), id);
        }
    }
    ui.data_mut(|d| d.insert_temp(memory, state));
}

/// The genres suggested for `typed`: those starting with it, then those
/// with a word starting with it, then those containing it, the library's
/// before the usual ones, at most `SUGGESTIONS`; not the one typed itself.
fn suggestions<'a>(typed: &str, library: &'a [String]) -> Vec<&'a str> {
    let typed = typed.trim().to_lowercase();
    if typed.is_empty() {
        return Vec::new();
    }
    let common = crate::library::genres::common_besides(library);
    let mut found: Vec<(u8, usize, &str)> = library
        .iter()
        .map(String::as_str)
        .chain(common)
        .enumerate()
        .filter_map(|(order, g)| {
            let lower = g.to_lowercase();
            let rank = if lower == typed {
                return None;
            } else if lower.starts_with(&typed) {
                0
            } else if lower
                .split(|c: char| !c.is_alphanumeric())
                .any(|w| w.starts_with(&typed))
            {
                1
            } else if lower.contains(&typed) {
                2
            } else {
                return None;
            };
            Some((rank, order, g))
        })
        .collect();
    found.sort();
    found.truncate(SUGGESTIONS);
    found.into_iter().map(|(_, _, g)| g).collect()
}

/// The width of the button beside the genre's field.
const MENU_BUTTON: f32 = 24.0;

/// The button beside the genre's field: a menu of the library's genres,
/// then the usual ones it lacks (`genres::COMMON`), narrowed to those
/// containing what was typed (unless it is one of them); the one chosen
/// goes into the field.
fn genre_menu(ui: &mut Ui, f: &mut Field, library: &[String]) {
    let height = ui.spacing().interact_size.y;
    let (rect, resp) = ui.allocate_exact_size(vec2(MENU_BUTTON, height), egui::Sense::click());
    let colour = if resp.hovered() {
        palette::text_bright()
    } else {
        palette::text()
    };
    if resp.hovered() {
        ui.painter().rect_filled(rect, 4.0, palette::hover());
    }
    let c = rect.center();
    ui.painter().add(egui::Shape::convex_polygon(
        vec![
            egui::pos2(c.x - 4.0, c.y - 2.0),
            egui::pos2(c.x + 4.0, c.y - 2.0),
            egui::pos2(c.x, c.y + 2.5),
        ],
        colour,
        egui::Stroke::NONE,
    ));
    let resp = resp.on_hover_text(tr!("Genres", "Жанры"));

    let value = f.value.trim();
    let (ours, usual) = genre_lists(value, f.touched, library);
    let mut chosen = None;
    // An id of its own (see Conventions: the tooltip's area takes the
    // default one).
    let shown = egui::Popup::menu(&resp)
        .id(resp.id.with("genre_menu"))
        .show(|ui| {
            ui.set_min_width(220.0);
            let most = (ui.ctx().content_rect().height() - 120.0).clamp(160.0, 420.0);
            egui::ScrollArea::vertical()
                .max_height(most)
                .show(ui, |ui| {
                    let lists = [
                        (tr!("In the library", "В библиотеке"), ours),
                        (tr!("Common", "Распространённые"), usual),
                    ];
                    let mut first = true;
                    for (heading, list) in lists {
                        if list.is_empty() {
                            continue;
                        }
                        if !first {
                            ui.separator();
                        }
                        first = false;
                        ui.label(
                            RichText::new(heading)
                                .size(font::NOTE)
                                .strong()
                                .color(palette::text_weak()),
                        );
                        for g in list {
                            let current = g.to_lowercase() == value.to_lowercase();
                            if ui.selectable_label(current, g).clicked() {
                                chosen = Some(g.to_owned());
                            }
                        }
                    }
                });
        });
    // Kept over the modal, as the cover's menu (see Conventions).
    if let Some(shown) = shown {
        ui.ctx()
            .set_sublayer(ui.layer_id(), shown.response.layer_id);
    }
    if let Some(g) = chosen {
        f.value = g;
        f.touched = f.value != f.shown;
    }
}

/// The genre menu's lists: the library's genres and the usual ones it
/// lacks, those containing `value` when it was typed (`touched`) and is
/// none of them; all when none contains it.
fn genre_lists<'a>(
    value: &str,
    touched: bool,
    library: &'a [String],
) -> (Vec<&'a str>, Vec<&'static str>) {
    let common = crate::library::genres::common_besides(library);
    let ours: Vec<&str> = library.iter().map(String::as_str).collect();
    // Any case, Cyrillic too (the library's genres are grouped so).
    let typed = value.to_lowercase();
    let known = ours
        .iter()
        .chain(&common)
        .any(|g| g.to_lowercase() == typed);
    if !touched || known || value.is_empty() {
        return (ours, common);
    }
    let has = |g: &&str| g.to_lowercase().contains(&typed);
    let narrowed = (
        ours.iter().copied().filter(has).collect::<Vec<_>>(),
        common.iter().copied().filter(has).collect::<Vec<_>>(),
    );
    if narrowed.0.is_empty() && narrowed.1.is_empty() {
        (ours, common)
    } else {
        narrowed
    }
}

/// The lyrics in a text field of several lines (Enter starts a line), in
/// [`lyrics_box`] `tall` points high.
fn lyrics_field(ui: &mut Ui, f: &mut Field, salt: &Path, tall: f32) {
    let resp = lyrics_box(ui, salt, tall, |ui, h| {
        ui.add(
            egui::TextEdit::multiline(&mut f.value)
                .frame(egui::Frame::NONE)
                .hint_text(tr!("No lyrics", "Текста нет"))
                .desired_width(ui.available_width())
                .min_size(vec2(0.0, h)),
        )
    });
    if resp.changed() {
        f.touched = f.value != f.shown;
    }
    super::take_leaving_key(ui, &resp);
}

/// The lyrics' box, `tall` points high: `text` (a frameless text field,
/// editable or not, given the height inside to fill, so a click anywhere
/// in the box reaches it) in a scroll area, with the ground and border of
/// a text field painted around it, so the box stays put while its text
/// scrolls. `salt` (the file) keeps each file's place apart. The text's
/// response.
fn lyrics_box(
    ui: &mut Ui,
    salt: &Path,
    tall: f32,
    text: impl FnOnce(&mut Ui, f32) -> egui::Response,
) -> egui::Response {
    let ground = ui.painter().add(egui::Shape::Noop);
    let margin = egui::Margin::symmetric(6, 4);
    let inside = (tall - margin.sum().y).max(20.0);
    let shown = egui::Frame::new()
        .inner_margin(margin)
        .show(ui, |ui| {
            egui::ScrollArea::vertical()
                .id_salt(("file_info_lyrics", salt))
                .min_scrolled_height(inside)
                .max_height(inside)
                .auto_shrink([false, false])
                .show(ui, |ui| text(ui, inside))
                .inner
        });
    let resp = shown.inner;
    let visuals = ui.visuals();
    let stroke = if resp.has_focus() {
        visuals.selection.stroke
    } else {
        ui.style().interact(&resp).bg_stroke
    };
    let radius = visuals.widgets.inactive.corner_radius;
    ui.painter().set(
        ground,
        egui::epaint::RectShape::new(
            shown.response.rect,
            radius,
            visuals.text_edit_bg_color(),
            stroke,
            egui::StrokeKind::Inside,
        ),
    );
    resp
}

/// "Add a field" in the heading of "Additional" while editing: a menu of
/// the usual fields the tag can hold and lacks (`addable`), by group;
/// the one chosen.
fn add_field_button(ui: &mut Ui, addable: &[(edit::Group, ItemKey)]) -> Option<ItemKey> {
    let resp = ui
        .small_button(tr!("+ Add a field", "+ Добавить поле"))
        .on_hover_text(tr!(
            "Fields the tag does not have yet, of those its format holds",
            "Поля, которых в теге ещё нет, из тех, что поддерживает его формат"
        ));
    let mut chosen = None;
    // An id of its own (see Conventions: the tooltip's area takes the
    // default one).
    let shown = egui::Popup::menu(&resp)
        .id(resp.id.with("add_field_menu"))
        .show(|ui| {
            ui.set_min_width(220.0);
            let most = (ui.ctx().content_rect().height() - 120.0).clamp(160.0, 520.0);
            egui::ScrollArea::vertical()
                .max_height(most)
                .show(ui, |ui| {
                    for group in edit::Group::ALL {
                        let keys: Vec<ItemKey> = addable
                            .iter()
                            .filter(|(g, _)| *g == group)
                            .map(|(_, k)| *k)
                            .collect();
                        if keys.is_empty() {
                            continue;
                        }
                        if group != edit::Group::ALL[0] {
                            ui.separator();
                        }
                        ui.label(
                            RichText::new(group.label())
                                .size(font::NOTE)
                                .strong()
                                .color(palette::text_weak()),
                        );
                        for key in keys {
                            if ui.button(field_name(key)).clicked() {
                                chosen = Some(key);
                            }
                        }
                    }
                });
        });
    // Kept over the modal, as the cover's menu (see Conventions).
    if let Some(shown) = shown {
        ui.ctx()
            .set_sublayer(ui.layer_id(), shown.response.layer_id);
    }
    chosen
}

/// A value shown in a box as the text fields' while editing, but not
/// editable (its text can be selected and copied); `rows`: on as many
/// lines at least, a longer value wrapped, else on one line.
fn boxed(ui: &mut Ui, text: &str, hint: &str, rows: Option<usize>, width: Option<f32>) {
    let mut text = text;
    let edit = match rows {
        Some(rows) => egui::TextEdit::multiline(&mut text).desired_rows(rows),
        None => egui::TextEdit::singleline(&mut text),
    };
    // egui draws a field that cannot be edited without its ground: the
    // editable one's, painted under it.
    let ground = ui.painter().add(egui::Shape::Noop);
    let resp = ui.add(
        edit.hint_text(hint)
            .desired_width(width.unwrap_or(ui.available_width())),
    );
    let radius = ui.visuals().widgets.inactive.corner_radius;
    let fill = ui.visuals().extreme_bg_color;
    ui.painter()
        .set(ground, egui::epaint::RectShape::filled(resp.rect, radius, fill));
}

/// Why the tags of `paths` are not edited, when one is a CUE sheet's
/// track: it has no tag of its own, and its image's is the whole album's.
fn sheet_track(paths: &[PathBuf]) -> Option<&'static str> {
    paths
        .iter()
        .any(|p| crate::library::cue::is_track(p))
        .then_some(tr!(
            "The tracks of a CUE sheet are not tagged here",
            "Теги треков из CUE здесь не редактируются"
        ))
}

/// "Edit" with a pencil, among the hero's buttons, disabled with `why_not`.
fn edit_button(ui: &mut Ui, why_not: Option<&str>, acts: &mut Vec<Act>) {
    let tip = crate::keymap::with_key(tr!("Edit the tags", "Изменить теги"), Cmd::EditTags);
    let resp = ui
        .add_enabled_ui(why_not.is_none(), |ui| {
            let icon = crate::ui::icons::Icon::Edit;
            icon_text_button(ui, icon, tr!("Edit", "Изменить"), &tip)
        })
        .inner
        .on_disabled_hover_text(why_not.unwrap_or_default());
    if resp.clicked() {
        acts.push(Act::Edit);
    }
}

/// The files that could not be read or written, in red.
fn errors(ui: &mut Ui, errors: &[String]) {
    if errors.is_empty() {
        return;
    }
    ui.add_space(6.0);
    egui::ScrollArea::vertical()
        .id_salt("file_info_errors")
        .max_height(ERRORS)
        .show(ui, |ui| {
            for e in errors {
                ui.label(RichText::new(e).size(font::NOTE).color(palette::error()));
            }
        });
}

/// Under the fields while editing: what could not be read or written,
/// "Writing…", Cancel and Save; editing one of several files (`steps`:
/// the files before and after it), "Save and back" and "Save and next"
/// either side of Save, as Tag&Rename has them (the arrows in the corner
/// wait while changes do).
fn footer_row(
    ui: &mut Ui,
    form: Option<&Form>,
    steps: Option<(Option<usize>, Option<usize>)>,
    acts: &mut Vec<Act>,
) {
    ui.add_space(6.0);
    if let Some(f) = form {
        errors(ui, &f.errors);
    }
    ui.add_space(6.0);
    let state = form.map(|f| &f.state);
    let can_save = form.is_some_and(|f| {
        f.state == State::Ready && f.touched() && f.valid() && !f.looking()
    });
    let can_step = form.is_some_and(|f| f.state == State::Ready && f.valid() && !f.looking());
    let looking = form.is_some_and(Form::looking);
    let looking_tip = |r: egui::Response| {
        if looking {
            r.on_disabled_hover_text(tr!(
                "Looking on LRCLIB: wait for it to end",
                "Идёт поиск в LRCLIB: дождитесь его окончания"
            ))
        } else {
            r
        }
    };
    let step = |ui: &mut Ui, to: Option<usize>, label: &str, tip: &str| {
        looking_tip(
            ui.add_enabled(
                can_step && to.is_some(),
                egui::Button::new(label).min_size(vec2(100.0, 0.0)),
            )
            .on_hover_text(tip),
        )
        .clicked()
        .then_some(to)
        .flatten()
    };
    ui.horizontal(|ui| {
        if state == Some(&State::Saving) {
            ui.spinner();
            ui.weak(tr!("Writing…", "Запись…"));
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if let Some((_, next)) = steps
                && let Some(to) = step(
                    ui,
                    next,
                    tr!("Save and next", "Сохранить и далее"),
                    tr!(
                        "Writes this file's changes (if any) and edits the next file",
                        "Записывает изменения этого файла (если они есть) и переходит к правке следующего"
                    ),
                )
            {
                acts.push(Act::SaveAndGo(to));
            }
            let save = looking_tip(super::main_button(
                ui,
                can_save,
                tr!("Save", "Сохранить"),
                100.0,
            ));
            if save.clicked() {
                acts.push(Act::Save);
            }
            if let Some((previous, _)) = steps
                && let Some(to) = step(
                    ui,
                    previous,
                    tr!("Save and back", "Сохранить и назад"),
                    tr!(
                        "Writes this file's changes (if any) and edits the file before it",
                        "Записывает изменения этого файла (если они есть) и переходит к правке предыдущего"
                    ),
                )
            {
                acts.push(Act::SaveAndGo(to));
            }
            if ui
                .add_enabled(
                    state != Some(&State::Saving),
                    egui::Button::new(tr!("Cancel", "Отмена")).min_size(vec2(90.0, 0.0)),
                )
                .clicked()
            {
                acts.push(Act::Cancel);
            }
        });
    });
}

/// The lines of the section "File": the folder and the name (a click
/// copies them), the tags it holds, an MP3's encoder from its LAME tag (LAME's or FFmpeg's,
/// with its settings; its name alone without a tag), its delay and
/// padding, ReplayGain's gains and peaks, the pictures.
fn file_lines(d: &Details) -> Vec<FileLine> {
    let shown = |name: &str, value: String| FileLine {
        name: name.to_owned(),
        value,
        copy: false,
    };
    let copied = |name: &str, value: String| FileLine {
        name: name.to_owned(),
        value,
        copy: true,
    };
    let real = crate::library::cue::real_file(&d.path);
    let mut out = Vec::new();
    if let Some(folder) = real.parent() {
        out.push(copied(tr!("Folder", "Папка"), folder.display().to_string()));
    }
    let name = d
        .path
        .file_name()
        .map_or_else(|| d.path.display().to_string(), |n| n.to_string_lossy().into_owned());
    out.push(copied(tr!("Name", "Имя"), name));
    if !d.tags.is_empty() {
        out.push(shown(tr!("Tags", "Теги"), d.tags.join("  ·  ")));
    }
    if let Some(e) = &d.encoder {
        // Not "Кодировщик": the tag's "Encoded by" (TENC) is named so.
        out.push(shown(tr!("Encoder", "Кодек"), encoder_name(e)));
    }
    if let Some(gap) = d.gapless {
        out.push(shown(tr!("Gapless", "Без пауз"), gap_line(gap)));
    }
    if let Some(gain) = gain_line(d) {
        out.push(shown("ReplayGain", gain));
    }
    for p in &d.pictures {
        let mut parts = vec![p.format.clone()];
        if let Some((w, h)) = p.pixels {
            parts.push(format!("{w}×{h}"));
        }
        parts.push(format::size(p.bytes as u64));
        out.push(FileLine {
            name: picture_name(p.kind),
            value: parts.join("  ·  "),
            copy: false,
        });
    }
    out
}

/// A line of the section "File": `copy`, a click copies the value.
struct FileLine {
    name: String,
    value: String,
    copy: bool,
}

/// The encoder the tag names, with its settings: `LAME 3.99r  ·  -m j -V
/// 4 -q 3 -lowpass 20.5`; FFmpeg's as `FFmpeg (Lavc60.3)`.
fn encoder_name(e: &crate::audio::mp3gap::Encoder) -> String {
    let name = if e.name.starts_with("Lav") {
        format!("FFmpeg ({})", e.name)
    } else if let Some(version) = e.name.strip_prefix("LAME")
        && version.starts_with(|c: char| c.is_ascii_digit())
    {
        format!("LAME {version}")
    } else {
        e.name.clone()
    };
    if e.settings.is_empty() {
        name
    } else {
        format!("{name}  ·  {}", e.settings)
    }
}

/// An MP3's or an AAC's encoder delay and padding: `delay 576  ·  padding 924
/// samples`.
fn gap_line((delay, padding): (u32, u32)) -> String {
    tr!(
        format!("delay {delay}  ·  padding {padding} samples"),
        format!("задержка {delay}  ·  добивка {padding} сэмплов")
    )
}

/// ReplayGain's gains and peaks the tag holds: `track -8.40 dB, peak
/// 0.988  ·  album -8.10 dB`; none without a gain.
fn gain_line(d: &Details) -> Option<String> {
    let part = |gain: ItemKey, peak: ItemKey, en: &str, ru: &str| {
        let gain = value(d, &[gain]).trim();
        if gain.is_empty() {
            return None;
        }
        let number = gain
            .trim_end_matches(|c: char| c.is_alphabetic() || c.is_whitespace())
            .trim()
            .parse::<f32>()
            .ok();
        let gain = match number {
            Some(db) => {
                let text = format!("{db:+.2}");
                tr!(format!("{text} dB"), format!("{} дБ", text.replace('.', ",")))
            }
            None => gain.to_owned(),
        };
        let peak = value(d, &[peak]).trim();
        let peak = match peak.parse::<f32>() {
            Ok(p) => {
                let text = format!("{p:.3}");
                tr!(format!(", peak {text}"), format!(", пик {}", text.replace('.', ",")))
            }
            Err(_) if peak.is_empty() => String::new(),
            Err(_) => tr!(format!(", peak {peak}"), format!(", пик {peak}")),
        };
        Some(format!("{} {gain}{peak}", tr!(en, ru)))
    };
    let parts: Vec<String> = [
        part(
            ItemKey::ReplayGainTrackGain,
            ItemKey::ReplayGainTrackPeak,
            "track",
            "трек",
        ),
        part(
            ItemKey::ReplayGainAlbumGain,
            ItemKey::ReplayGainAlbumPeak,
            "album",
            "альбом",
        ),
    ]
    .into_iter()
    .flatten()
    .collect();
    (!parts.is_empty()).then(|| parts.join("  ·  "))
}

/// The section "File": `width` the names' column.
fn file_section(ui: &mut Ui, width: f32, lines: &[FileLine]) {
    for l in lines {
        line(ui, width, &l.name, 0.0, |ui| {
            if l.copy {
                copied_value(ui, &l.value);
            } else {
                shown_value(ui, &l.value, true);
            }
        });
    }
}

/// A value a click copies; its tip says so, and that it was copied.
fn copied_value(ui: &mut Ui, text: &str) {
    let id = egui::Id::new("info_copied");
    let now = ui.input(|i| i.time);
    let hovered_before = ui.ctx().data(|d| d.get_temp::<(String, f64)>(id));
    let copied = hovered_before.is_some_and(|(t, at)| t == text && now - at < 2.0);
    let resp = ui.add(
        egui::Label::new(RichText::new(text).color(palette::text()))
            .wrap()
            .sense(egui::Sense::click()),
    );
    let tip = if copied {
        tr!("Copied", "Скопировано")
    } else {
        tr!("A click copies it", "Щелчок копирует")
    };
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tip);
    if resp.clicked() {
        ui.ctx().copy_text(text.to_owned());
        ui.ctx().data_mut(|d| d.insert_temp(id, (text.to_owned(), now)));
    }
}

/// A panel's heading with `right` (a note or a button) at the right end.
fn section(ui: &mut Ui, title: &str, right: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(title).size(font::TEXT).color(palette::text_bright()));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), right);
    });
    ui.add_space(2.0);
}

/// The lyrics' lines that are not empty.
fn lyrics_lines(text: &str) -> usize {
    text.lines().filter(|l| !l.trim().is_empty()).count()
}

/// The lyrics tab's tip: their lines counted, or none.
fn lyrics_note(lines: usize) -> String {
    if lines == 0 {
        tr!("No lyrics", "Текста нет").to_owned()
    } else {
        crate::i18n::count(lines as u64, ["line", "lines"], ["строка", "строки", "строк"])
    }
}

/// The names' column: as wide as the widest of `names`, at most
/// `MAX_NAME` (measured, not left to a grid, which sizes its columns by
/// the frame before).
fn names_width(ui: &Ui, names: impl Iterator<Item = String>) -> f32 {
    let font = egui::TextStyle::Body.resolve(ui.style());
    names
        .map(|n| {
            ui.painter()
                .layout_no_wrap(n, font.clone(), palette::text())
                .size()
                .x
        })
        .fold(0.0, f32::max)
        .min(MAX_NAME)
        .ceil()
}

/// A line of a section: `label` in the names' column (`width`, lowered by
/// `pad` beside a text field), then `value` in the room right of it.
fn line(ui: &mut Ui, width: f32, label: &str, pad: f32, value: impl FnOnce(&mut Ui)) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = NAME_GAP;
        cell(ui, width, |ui| {
            ui.vertical(|ui| {
                ui.add_space(pad);
                name(ui, label);
            });
        });
        value(ui);
    });
}

/// A cell `width` points wide whatever it holds.
fn cell(ui: &mut Ui, width: f32, add: impl FnOnce(&mut Ui)) {
    let size = vec2(width, ui.spacing().interact_size.y);
    let layout = egui::Layout::left_to_right(egui::Align::Min);
    ui.allocate_ui_with_layout(size, layout, |ui| {
        ui.set_width(width);
        add(ui);
    });
}

/// A field's name, in the weak colour; cut (whole in a tooltip) when
/// longer than its cell.
fn name(ui: &mut Ui, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).color(palette::text_weak())).truncate());
}

/// A field's value, a dash when empty; `wrap`: a long value takes more
/// lines, else it is cut.
fn shown_value(ui: &mut Ui, text: &str, wrap: bool) {
    if text.is_empty() {
        ui.label(RichText::new("—").color(palette::line()));
    } else {
        let label = egui::Label::new(RichText::new(text).color(palette::text()));
        ui.add(if wrap { label.wrap() } else { label.truncate() });
    }
}

/// What the cover's menu offers.
struct CoverMenu {
    /// Some of the files' tags can be written.
    writable: bool,
    /// The folder of the files shown, when they are of one.
    folder: Option<PathBuf>,
    /// A change waits for Save.
    changed: bool,
    /// There is a cover to remove (all the files at once: maybe).
    removable: bool,
    /// There is a cover to save as `folder.jpg`.
    savable: bool,
    /// Pictures are dragged over the window.
    dropping: bool,
    /// A picture is being read or saved.
    busy: bool,
    note: Option<(String, bool)>,
    /// The largest side of a cover put into tags.
    side: CoverSide,
}

/// What became of a picture made ready: its size, and the size written.
fn made_note(made: &crate::library::covers::ForTag) -> String {
    let ((w, h), (tw, th)) = (made.from, made.to);
    let size = format::size(made.data.len() as u64);
    if made.from == made.to {
        tr!(
            format!("{w}×{h}, written as it is ({size})"),
            format!("{w}×{h}, запишется как есть ({size})")
        )
    } else {
        tr!(
            format!("{w}×{h}, made {tw}×{th} (JPEG, {size})"),
            format!("{w}×{h}, уменьшена до {tw}×{th} (JPEG, {size})")
        )
    }
}

/// A picture file this large is not taken for a cover.
const MAX_PICTURE: u64 = 64 << 20;

/// Where the cover shown large comes from.
enum CoverSource {
    /// The picture as it is (the tag's, or a new one's as written).
    Bytes(Arc<Vec<u8>>),
    /// The picture of this folder (`covers::folder_picture`).
    Folder(PathBuf),
}

impl CoverSource {
    /// The picture at most `ZOOM_SIDE` a side, and a line of its size,
    /// format and bytes: `1500×1500 · JPEG · 512 KB`.
    fn picture(self) -> Option<(egui::ColorImage, String)> {
        let bytes = match self {
            CoverSource::Bytes(b) => b,
            CoverSource::Folder(folder) => {
                let path = crate::library::covers::folder_picture(&folder)?;
                if std::fs::metadata(&path).ok()?.len() > MAX_PICTURE {
                    return None;
                }
                Arc::new(std::fs::read(path).ok()?)
            }
        };
        let picture = crate::guard::catch(Path::new("cover"), || crate::library::covers::decode(&bytes))??;
        let (w, h) = (picture.width(), picture.height());
        let format = match image::guess_format(&bytes) {
            Ok(image::ImageFormat::Png) => "PNG",
            _ => "JPEG",
        };
        let note = format!("{w}×{h} · {format} · {}", format::size(bytes.len() as u64));
        let picture = if w.max(h) > ZOOM_SIDE {
            picture.resize(ZOOM_SIDE, ZOOM_SIDE, image::imageops::FilterType::Triangle)
        } else {
            picture
        };
        Some((crate::library::covers::color_image(&picture), note))
    }
}

/// `work` on a thread of its own, its answer woken for.
fn spawn_cover(
    ctx: &egui::Context,
    work: impl FnOnce() -> CoverDone + Send + 'static,
) -> Receiver<CoverDone> {
    let (tx, rx) = channel();
    let ctx = ctx.clone();
    let spawned = std::thread::Builder::new()
        .name("cover".into())
        .spawn(move || {
            let _ = tx.send(work());
            ctx.request_repaint();
        });
    if let Err(e) = spawned {
        log::warn!("no cover thread: {e}");
    }
    rx
}

/// The hero's cover: a click shows it large (without one, opens the
/// menu), the right button opens its menu; darkened under the pointer,
/// outlined in the accent while pictures are dragged over the window,
/// with a spinner while one is read.
fn cover_button(ui: &mut Ui, cover: Option<&TextureHandle>, menu: &CoverMenu, acts: &mut Vec<Act>) {
    use crate::ui::icons::{self, Icon};
    let resp = cover_box(ui, cover, COVER, egui::Sense::click());
    let rect = resp.rect;
    let shade = egui::Color32::from_black_alpha(110);
    let painter = ui.painter();
    if menu.busy {
        painter.rect_filled(rect, 8.0, shade);
        egui::Spinner::new().size(24.0).paint_at(
            ui,
            egui::Rect::from_center_size(rect.center(), vec2(24.0, 24.0)),
        );
    } else if menu.dropping && menu.writable {
        painter.rect_filled(rect, 8.0, shade);
        let mark = egui::Color32::from_white_alpha(230);
        icons::paint(painter, Icon::Image, rect.center(), 32.0, mark, shade);
        painter.rect_stroke(
            rect.shrink(1.0),
            8.0,
            egui::Stroke::new(2.0, palette::accent()),
            egui::StrokeKind::Inside,
        );
    } else if resp.hovered() {
        // A cover: a lighter shade with a magnifier, as a picture to look
        // at; none: the picture's mark, as a place to put one.
        let mark = egui::Color32::from_white_alpha(230);
        if cover.is_some() {
            let shade = egui::Color32::from_black_alpha(60);
            painter.rect_filled(rect, 8.0, shade);
            icons::paint(painter, Icon::ZoomIn, rect.center(), 32.0, mark, shade);
        } else {
            painter.rect_filled(rect, 8.0, shade);
            icons::paint(painter, Icon::Image, rect.center(), 32.0, mark, shade);
        }
    }
    let resp = resp.on_hover_text(if cover.is_some() {
        tr!(
            "A click shows the cover large; the right button opens its menu; a picture can be dropped here",
            "Щелчок показывает обложку крупно; правая кнопка открывает её меню; сюда можно перетащить картинку"
        )
    } else {
        tr!(
            "A click opens the cover's menu; a picture can be dropped here",
            "Щелчок открывает меню обложки; сюда можно перетащить картинку"
        )
    });
    if resp.clicked() && cover.is_some() && !menu.busy {
        acts.push(Act::Zoom);
    }
    // The right button (a click without a cover) opens the menu at the
    // pointer, as a context menu; a click while it is open closes it (a
    // click outside). Its id is its own: `Popup::menu`'s is the one the
    // tooltip's area takes (`Popup::default_response_id`), and with the
    // tooltip shown the menu counted as open the frame before, so the
    // click that opened it closed it at once.
    let open = resp.secondary_clicked() || (resp.clicked() && cover.is_none());
    let menu_id = resp.id.with("cover_menu");
    let shown = egui::Popup::menu(&resp)
        .id(menu_id)
        .open_memory(open.then_some(egui::containers::SetOpenCommand::Bool(true)))
        .at_pointer_fixed()
        // The size is chosen with the menu kept open; the other items
        // close it.
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| cover_items(ui, menu, acts));
    // Kept right over the window, as its sublayer (set each frame: egui
    // forgets sublayers at the end of a pass). Both are foreground areas;
    // a press on the window raises it, and egui keeps the order of those
    // raised together, so the right button's press, which reaches egui in
    // the frame the menu opens (`App::raw_input_hook`), left a menu opened
    // before under the window after any click on it: open, not seen.
    if let Some(shown) = shown {
        ui.ctx()
            .set_sublayer(ui.layer_id(), shown.response.layer_id);
    }
}

/// The cover's menu: another picture (a file, one found, the folder's), none, the one
/// before; the cover saved as the folder's `folder.jpg`.
fn cover_items(ui: &mut Ui, menu: &CoverMenu, acts: &mut Vec<Act>) {
    ui.set_min_width(240.0);
    let mut act = None;
    ui.add_enabled_ui(menu.writable && !menu.busy, |ui| {
        if ui
            .button(tr!("Choose a picture…", "Выбрать картинку…"))
            .clicked()
        {
            act = Some(CoverAct::Choose);
        }
        if ui.button(super::library::find_cover_label()).clicked() {
            act = Some(CoverAct::Find);
        }
        if let Some(found) = menu.folder.as_deref().and_then(crate::library::covers::folder_picture) {
            let name = found
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            let label = tr!(
                format!("The folder's picture ({name})"),
                format!("Картинка папки ({name})")
            );
            if ui.button(label).clicked() {
                act = Some(CoverAct::Take(Picked::File(found)));
            }
        }
        let remove = egui::Button::new(tr!("Remove the cover", "Удалить обложку"));
        if ui.add_enabled(menu.removable, remove).clicked() {
            act = Some(CoverAct::Remove);
        }
        if menu.changed
            && ui
                .button(tr!("The cover as it was", "Прежняя обложка"))
                .clicked()
        {
            act = Some(CoverAct::Keep);
        }
    })
    .response
    .on_disabled_hover_text(tr!(
        "Tags of this format cannot be written",
        "Теги этого формата записать нельзя"
    ));
    ui.separator();
    ui.label(
        RichText::new(tr!(
            "The largest side in the tag, pixels",
            "Наибольшая сторона в теге, пикс."
        ))
        .size(font::NOTE)
        .color(palette::text_weak()),
    )
    .on_hover_text(tr!(
        "A larger picture is made this large and written as a JPEG, so each track of an album does not carry megabytes of it; a JPEG or PNG within it is written as it is.",
        "Картинка крупнее уменьшается до этого размера и пишется в JPEG, чтобы каждый трек альбома не нёс по нескольку мегабайт; JPEG или PNG в этих пределах пишется как есть."
    ));
    ui.add_enabled_ui(!menu.busy, |ui| {
        ui.horizontal(|ui| {
            for side in CoverSide::ALL {
                if ui
                    .selectable_label(menu.side == side, side.label())
                    .clicked()
                    && menu.side != side
                {
                    acts.push(Act::Cover(CoverAct::Side(side)));
                }
            }
            if let Some(side) = own_side_field(ui, menu.side) {
                acts.push(Act::Cover(CoverAct::Side(side)));
            }
        });
    });
    if menu.savable
        && let Some(folder) = &menu.folder
    {
        ui.separator();
        let (_, exists) = crate::library::covers::folder_jpg(folder);
        let label = if exists {
            tr!("Replace folder.jpg", "Заменить folder.jpg")
        } else {
            tr!("Save as folder.jpg", "Сохранить как folder.jpg")
        };
        let saved = ui
            .add_enabled(!menu.busy, egui::Button::new(label))
            .on_hover_text(tr!(
                "The cover shown into the files' folder, at once: the library's album grid shows a folder's picture first.",
                "Показанная обложка сразу записывается в папку файлов: сетка альбомов библиотеки в первую очередь показывает картинку папки."
            ));
        if saved.clicked() {
            act = Some(CoverAct::SaveToFolder);
        }
    }
    if let Some(act) = act {
        acts.push(Act::Cover(act));
        ui.close();
    }
}

/// One's own largest side in the cover's menu, after the ready ones: the
/// size in use when it is one's own (on the selection's ground, as a ready
/// one chosen), else empty with an ellipsis (a word there, "own" /
/// "своя", the user disliked); red while not a size it takes. What was typed
/// is taken when the field lets go of the keys (Enter, a click elsewhere),
/// not at each digit, which would make the picture again each time; Esc
/// gives it up. The field takes Enter and Esc itself, so that the window
/// neither saves nor closes on them.
fn own_side_field(ui: &mut Ui, side: CoverSide) -> Option<CoverSide> {
    let id = ui.id().with("cover_side_own");
    let shown = match side {
        CoverSide::Custom(px) => px.to_string(),
        _ => String::new(),
    };
    let focused = ui.memory(|m| m.has_focus(id));
    let (entered, given_up) = if focused {
        let none = egui::Modifiers::NONE;
        ui.input_mut(|i| {
            (
                i.consume_key(none, egui::Key::Enter),
                i.consume_key(none, egui::Key::Escape),
            )
        })
    } else {
        (false, false)
    };
    let mut text = if focused {
        ui.data(|d| d.get_temp::<String>(id)).unwrap_or_else(|| shown.clone())
    } else {
        shown
    };
    let typed = |text: &str| CoverSide::typed(text).filter(|s| s.pixels().is_some());
    let bad = !text.trim().is_empty() && typed(&text).is_none();
    let mut edit = egui::TextEdit::singleline(&mut text)
        .id(id)
        .char_limit(4)
        .desired_width(40.0)
        .horizontal_align(egui::Align::Center)
        .hint_text("…");
    if bad {
        edit = edit.text_color(palette::error());
    } else if side.is_custom() && !focused {
        edit = edit
            .background_color(ui.visuals().selection.bg_fill)
            .text_color(ui.visuals().selection.stroke.color);
    }
    let resp = ui.add(edit).on_hover_text(tr!(
        format!(
            "One's own size, {} to {} pixels; Enter takes it",
            CoverSide::OWN.start(),
            CoverSide::OWN.end()
        ),
        format!(
            "Свой размер, от {} до {} пикселей; Enter применяет",
            CoverSide::OWN.start(),
            CoverSide::OWN.end()
        )
    ));
    text.retain(|c| c.is_ascii_digit());
    let typed = typed(&text);
    ui.data_mut(|d| d.insert_temp(id, text));
    if entered || given_up {
        resp.surrender_focus();
    }
    let taken = entered || (resp.lost_focus() && !given_up);
    taken.then_some(typed).flatten().filter(|&typed| typed != side)
}

/// The cover at `side` points with rounded corners, or a placeholder.
fn cover_box(
    ui: &mut Ui,
    cover: Option<&TextureHandle>,
    side: f32,
    sense: egui::Sense,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(side, side), sense);
    let painter = ui.painter();
    match cover {
        Some(t) => {
            let [w, h] = t.size();
            let scale = side / w.max(h) as f32;
            let r = egui::Rect::from_center_size(
                rect.center(),
                vec2(w as f32 * scale, h as f32 * scale),
            );
            painter.rect_filled(rect, 8.0, palette::list_bg());
            egui::Image::new(egui::load::SizedTexture::new(t.id(), r.size()))
                .corner_radius(8.0)
                .paint_at(ui, r);
        }
        None => crate::ui::no_cover(painter, rect, 8.0),
    }
    resp
}

/// A small rounded label with a fact (`320 kbps`).
fn chip(ui: &mut Ui, text: &str) {
    let galley = ui.painter().layout_no_wrap(
        text.to_owned(),
        egui::FontId::proportional(font::NOTE),
        palette::text(),
    );
    let size = galley.size() + vec2(18.0, 8.0);
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    ui.painter()
        .rect_filled(rect, size.y / 2.0, palette::card_bg());
    ui.painter()
        .galley(rect.min + vec2(9.0, 4.0), galley, palette::text());
}

/// The chips of the hero: the format, the length, the bit rate, the
/// sample rate and depth, the channels, the size.
fn chips(d: &Details) -> Vec<String> {
    let mut out = Vec::new();
    if !d.format.is_empty() {
        out.push(d.format.clone());
    }
    out.push(format::time(d.duration_ms));
    if d.bitrate > 0 {
        out.push(format::bitrate(d.bitrate));
    }
    if d.sample_rate > 0 {
        out.push(format::sample_rate(d.sample_rate));
    }
    if let Some(bits) = d.bit_depth {
        out.push(tr!(format!("{bits} bit"), format!("{bits} бит")));
    }
    if let Some(c) = format::channels(d.channels) {
        out.push(c);
    }
    out.push(format::size(d.size));
    out
}

/// The value of the first of `keys` the tag has, else empty.
fn value<'a>(d: &'a Details, keys: &[ItemKey]) -> &'a str {
    keys.iter()
        .find_map(|k| d.fields.iter().find(|(f, _)| f == k))
        .map(|(_, v)| v.as_str())
        .unwrap_or("")
}

/// A field's name as players and taggers show it; the others by
/// lofty's name for them, in words.
pub(crate) fn field_name(key: ItemKey) -> String {
    let name = match key {
        ItemKey::TrackNumber => tr!("Track #", "Трек №"),
        ItemKey::DiscNumber => tr!("Disc #", "Диск №"),
        ItemKey::TrackTitle => tr!("Title", "Название"),
        ItemKey::TrackArtist => tr!("Artist", "Исполнитель"),
        ItemKey::AlbumTitle => tr!("Album", "Альбом"),
        // ID3v2.3's TYER is read as ID3v2.4's TDRC.
        ItemKey::Year | ItemKey::RecordingDate => tr!("Year", "Год"),
        ItemKey::Genre => tr!("Genre", "Жанр"),
        ItemKey::Comment => tr!("Comment", "Комментарий"),
        ItemKey::AlbumArtist => tr!("Album artist", "Исп. альбома"),
        ItemKey::Composer => tr!("Composer", "Композитор"),
        ItemKey::TrackArtists => tr!("Artists", "Исполнители"),
        ItemKey::Publisher => tr!("Publisher", "Издатель"),
        ItemKey::Label => tr!("Label", "Лейбл"),
        ItemKey::InternetRadioStationName => tr!("Radio station", "Радиостанция"),
        ItemKey::OriginalArtist => tr!("Orig. artist", "Ориг. исп."),
        ItemKey::CopyrightMessage => tr!("Copyright", "Копирайт"),
        ItemKey::AudioFileUrl => "URL",
        ItemKey::EncodedBy => tr!("Encoded by", "Кодировщик"),
        ItemKey::EncoderSoftware => tr!("Encoder", "Программа"),
        ItemKey::Bpm | ItemKey::IntegerBpm => "BPM",
        ItemKey::ReplayGainTrackGain => tr!("Track gain", "Усил. трека"),
        ItemKey::ReplayGainAlbumGain => tr!("Album gain", "Усил. альбома"),
        ItemKey::ReplayGainTrackPeak => tr!("Track peak", "Пик трека"),
        ItemKey::ReplayGainAlbumPeak => tr!("Album peak", "Пик альбома"),
        ItemKey::Lyricist => tr!("Lyricist", "Автор текста"),
        ItemKey::Conductor => tr!("Conductor", "Дирижёр"),
        ItemKey::Lyrics | ItemKey::UnsyncLyrics => tr!("Lyrics", "Текст"),
        ItemKey::CommercialInformationUrl => tr!("Shop URL", "URL магазина"),
        ItemKey::CopyrightUrl => tr!("Copyright URL", "URL копирайта"),
        ItemKey::TrackArtistUrl => tr!("Artist URL", "URL исполнителя"),
        ItemKey::PublisherUrl => tr!("Publisher URL", "URL издателя"),
        ItemKey::AudioSourceUrl => tr!("Source URL", "URL источника"),
        ItemKey::RadioStationUrl => tr!("Station URL", "URL станции"),
        ItemKey::PaymentUrl => tr!("Payment URL", "URL оплаты"),
        ItemKey::EncoderSettings => tr!("Encoder settings", "Настройки кодировщика"),
        ItemKey::EncodingTime => tr!("Encoded on", "Дата кодирования"),
        ItemKey::TaggingTime => tr!("Tagged on", "Дата тега"),
        ItemKey::OriginalReleaseDate => tr!("Original release", "Первый выпуск"),
        ItemKey::ReleaseDate => tr!("Released", "Выпущен"),
        ItemKey::Isrc => "ISRC",
        ItemKey::CatalogNumber => tr!("Catalogue number", "Номер в каталоге"),
        ItemKey::InitialKey => tr!("Key", "Тональность"),
        ItemKey::Mood => tr!("Mood", "Настроение"),
        ItemKey::FlagCompilation => tr!("Compilation", "Сборник"),
        ItemKey::TrackSubtitle => tr!("Subtitle", "Подзаголовок"),
        ItemKey::SetSubtitle => tr!("Disc subtitle", "Название диска"),
        ItemKey::ContentGroup => tr!("Grouping", "Группа"),
        ItemKey::OriginalAlbumTitle => tr!("Original album", "Ориг. альбом"),
        ItemKey::OriginalLyricist => tr!("Original lyricist", "Ориг. автор текста"),
        ItemKey::Arranger => tr!("Arranger", "Аранжировщик"),
        ItemKey::Writer => tr!("Writer", "Автор"),
        ItemKey::Director => tr!("Director", "Режиссёр"),
        ItemKey::Engineer => tr!("Engineer", "Звукоинженер"),
        ItemKey::MixDj => tr!("Mix DJ", "Диджей сведения"),
        ItemKey::MixEngineer => tr!("Mix engineer", "Звукорежиссёр сведения"),
        ItemKey::Performer => tr!("Performer", "Исполнители"),
        ItemKey::Producer => tr!("Producer", "Продюсер"),
        ItemKey::Remixer => tr!("Remixer", "Ремикс"),
        ItemKey::Language => tr!("Language", "Язык"),
        ItemKey::Script => tr!("Script", "Письменность"),
        ItemKey::Barcode => tr!("Barcode", "Штрихкод"),
        ItemKey::Description => tr!("Description", "Описание"),
        ItemKey::AlbumTitleSortOrder => tr!("Album sort", "Сорт. альбома"),
        ItemKey::AlbumArtistSortOrder => tr!("Album artist sort", "Сорт. исп. альбома"),
        ItemKey::TrackTitleSortOrder => tr!("Title sort", "Сорт. названия"),
        ItemKey::TrackArtistSortOrder => tr!("Artist sort", "Сорт. исполнителя"),
        ItemKey::ComposerSortOrder => tr!("Composer sort", "Сорт. композитора"),
        ItemKey::Popularimeter => tr!("Rating", "Рейтинг"),
        // MusicBrainz, AcoustID and the like: names of services, the same
        // in either language.
        other => return words(&format!("{other:?}")),
    };
    name.to_owned()
}

/// `MusicBrainzTrackId` as `MusicBrainz Track Id`: a word before each
/// capital, except within the names of services.
fn words(name: &str) -> String {
    let mut out = String::new();
    for (i, c) in name.chars().enumerate() {
        if i > 0 && c.is_uppercase() {
            out.push(' ');
        }
        out.push(c);
    }
    out.replace("Music Brainz", "MusicBrainz")
        .replace("Acoust Id", "AcoustID")
        .replace(" Id", " ID")
        .replace(" Url", " URL")
}

fn picture_name(kind: PictureType) -> String {
    let name = match kind {
        PictureType::CoverFront => tr!("Front cover", "Обложка"),
        PictureType::CoverBack => tr!("Back cover", "Задняя обложка"),
        PictureType::Leaflet => tr!("Leaflet", "Буклет"),
        PictureType::Media => tr!("Disc", "Диск"),
        PictureType::Artist | PictureType::LeadArtist => tr!("Artist", "Исполнитель"),
        PictureType::Band => tr!("Band", "Группа"),
        PictureType::Icon => tr!("Icon", "Значок"),
        PictureType::OtherIcon => tr!("Other icon", "Другой значок"),
        PictureType::Conductor => tr!("Conductor", "Дирижёр"),
        PictureType::Composer => tr!("Composer", "Композитор"),
        PictureType::Lyricist => tr!("Lyricist", "Автор текста"),
        PictureType::RecordingLocation => tr!("Recording location", "Место записи"),
        PictureType::DuringRecording => tr!("During recording", "Во время записи"),
        PictureType::DuringPerformance => tr!("During performance", "Во время выступления"),
        PictureType::ScreenCapture => tr!("Screen capture", "Кадр из видео"),
        PictureType::BrightFish => tr!("Bright fish", "Яркая рыбка"),
        PictureType::Illustration => tr!("Illustration", "Иллюстрация"),
        PictureType::BandLogo => tr!("Band logo", "Логотип группы"),
        PictureType::PublisherLogo => tr!("Publisher logo", "Логотип издателя"),
        _ => tr!("Picture", "Картинка"),
    };
    name.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_albums_track_list_from_the_library() {
        use crate::library::{Library, Track};
        let track = |path: &str, title: &str, artist: &str, n: u16, ms: u32, kbps: u32| Track {
            path: PathBuf::from(path),
            size: 1000,
            title: title.into(),
            artist: artist.into(),
            album_artist: "Band".into(),
            album: "Dreams".into(),
            year: 2026,
            track: n,
            disc: 1,
            genre: "Power Metal".into(),
            duration_ms: ms,
            bitrate: kbps,
            sample_rate: 44_100,
            channels: 2,
            ..Default::default()
        };
        let library = Library::new(vec![
            track("D:/M/Band/01.mp3", "One", "Band", 1, 60_000, 320),
            track("D:/M/Band/02.flac", "", "Band", 2, 90_500, 192),
        ]);
        let paths = vec![
            PathBuf::from("D:/M/Band/01.mp3"),
            PathBuf::from("D:/M/Band/02.flac"),
            // Not the library's: its name only.
            PathBuf::from("D:/M/Band/03 - Three.mp3"),
        ];
        let album = AlbumRows::of(&library, &paths);
        let titles: Vec<&str> = album.rows.iter().map(|r| r.title.as_str()).collect();
        // A track without a title: its file's name.
        assert_eq!(titles, ["One", "02", "03 - Three"]);
        assert_eq!(album.rows[1].track, 2);
        assert_eq!(album.rows[2].duration_ms, 0);
        // A file outside the library: no length, nothing shared.
        assert_eq!(album.duration_ms, None);
        assert_eq!(album.common, [String::new(), String::new(), String::new(), String::new()]);
        assert!(!album.various);
        assert_eq!(album.chips[0], "MP3 / FLAC");
        assert!(album.chips[1].starts_with("192–320 "), "{:?}", album.chips);

        assert!(!one_album(Some(&album), None));

        let album = AlbumRows::of(&library, &paths[..2]);
        assert_eq!(album.duration_ms, Some(150_500));
        assert_eq!(album.common, ["Dreams", "Band", "2026", "Power Metal"].map(String::from));
        // One album: its cover shown whatever folders its discs are in.
        assert!(one_album(Some(&album), None));
        // The format, the bit rate, the sample rate, the channels, the size.
        assert_eq!(album.chips.len(), 5, "{:?}", album.chips);
        assert_eq!(album.generation, library.generation);
    }

    #[test]
    fn a_compilations_lines_name_their_artists() {
        use crate::library::{Library, Track};
        let track = |path: &str, artist: &str| Track {
            path: PathBuf::from(path),
            title: "Song".into(),
            artist: artist.into(),
            album: "Hits".into(),
            ..Default::default()
        };
        let library = Library::new(vec![track("D:/M/H/01.mp3", "A"), track("D:/M/H/02.mp3", "B")]);
        let paths = [PathBuf::from("D:/M/H/01.mp3"), PathBuf::from("D:/M/H/02.mp3")];
        assert!(AlbumRows::of(&library, &paths).various);
    }

    #[test]
    fn the_album_keys_leave_out_the_title_and_the_track() {
        let keys: Vec<edit::Key> = album_keys().collect();
        assert!(!keys.contains(&edit::Key::Title));
        assert!(!keys.contains(&edit::Key::Track));
        assert!(keys.contains(&edit::Key::Disc));
        assert_eq!(keys.first(), Some(&edit::Key::Artist));
    }

    #[test]
    fn the_encoders_line() {
        use crate::audio::mp3gap::Encoder;
        let lame = Encoder {
            name: "LAME3.99r".into(),
            settings: "-m j -V 4 -q 3 -lowpass 20.5".into(),
        };
        assert_eq!(encoder_name(&lame), "LAME 3.99r  ·  -m j -V 4 -q 3 -lowpass 20.5");
        let ffmpeg = Encoder {
            name: "Lavc60.3".into(),
            settings: String::new(),
        };
        assert_eq!(encoder_name(&ffmpeg), "FFmpeg (Lavc60.3)");
        let old = Encoder {
            name: "LAME3.85".into(),
            settings: String::new(),
        };
        assert_eq!(encoder_name(&old), "LAME 3.85");
        let other = Encoder {
            name: "LAMEX".into(),
            settings: String::new(),
        };
        assert_eq!(encoder_name(&other), "LAMEX");
        assert_eq!(gap_line((576, 0)), "delay 576  ·  padding 0 samples");
    }

    #[test]
    fn the_tracks_place_in_the_hero() {
        let place = |at: usize, of: usize, disc: u16, on_disc: usize, discs: bool| Place {
            path: PathBuf::new(),
            generation: 0,
            paths: vec![PathBuf::new(); of],
            at,
            disc,
            on_disc,
            discs,
        };
        assert_eq!(position("3/10", "", None), "track 3 of 10");
        assert_eq!(position("03", "", None), "track 3");
        assert_eq!(position("", "", None), "");
        // The total from the library when the tag lacks it.
        assert_eq!(position("3", "", Some(&place(2, 11, 1, 11, false))), "track 3 of 11");
        // No number: the place in the album's order.
        assert_eq!(position("", "", Some(&place(4, 11, 0, 11, false))), "track 5 of 11");
        // Several discs: the disc before it, the total of its disc.
        assert_eq!(
            position("3", "2/2", Some(&place(14, 24, 2, 12, true))),
            "disc 2, track 3 of 12"
        );
        assert_eq!(position("3", "", Some(&place(14, 24, 2, 12, true))), "disc 2, track 3 of 12");
        // One disc: not said; a total smaller than the number left out.
        assert_eq!(position("3/10", "1/1", None), "track 3 of 10");
        assert_eq!(position("12/10", "", None), "track 12");
    }

    #[test]
    fn the_tags_in_cells() {
        let mut d = details_with("");
        d.fields = vec![
            (ItemKey::TrackNumber, "01/11".into()),
            (ItemKey::DiscNumber, "A".into()),
            (ItemKey::TrackTitle, "Song".into()),
            (ItemKey::Genre, "Power Metal".into()),
            (ItemKey::ReplayGainTrackGain, "-8.4 dB".into()),
            (ItemKey::ReplayGainTrackPeak, "0.98765".into()),
            (ItemKey::Publisher, "Label".into()),
            (ItemKey::UnsyncLyrics, "La la".into()),
        ];
        // Every main field, an empty one too; the disc with the track, the
        // numbers as "1 / 11", one that is not a number as written.
        let cells = main_cells(&d);
        assert_eq!(cells.len(), 9);
        let shown = |key: edit::Key| {
            let name = main_name(key);
            cells.iter().find(|c| c.name == name).map(|c| c.value.clone())
        };
        assert_eq!(shown(edit::Key::Track).as_deref(), Some("1 / 11  ·  disc A"));
        assert_eq!(shown(edit::Key::Disc), None);
        assert_eq!(shown(edit::Key::Composer).as_deref(), Some(""));
        // Two a line, the comment alone.
        let rows = paired(&cells);
        assert_eq!(rows.len(), 5);
        assert!(rows[..4].iter().all(|(_, second)| second.is_some()));
        assert!(rows[4].0.wide && rows[4].1.is_none());
        // The other fields: not the lyrics nor ReplayGain.
        let others: Vec<ItemKey> = other_tags(&d).map(|(k, _)| k).collect();
        assert_eq!(others, [ItemKey::Publisher]);
        assert_eq!(gain_line(&d).as_deref(), Some("track -8.40 dB, peak 0.988"));
    }

    #[test]
    fn the_track_with_its_disc() {
        assert_eq!(track_and_disc("2", ""), "2");
        assert_eq!(track_and_disc("02/11", "1/2"), "2 / 11  ·  disc 1 / 2");
        assert_eq!(track_and_disc("", "1"), "disc 1");
        assert_eq!(track_and_disc("", ""), "");
        assert_eq!(track_and_disc("12", "0"), "12");
    }

    #[test]
    fn fields_two_a_line() {
        let cell = |name: &str, wide: bool| Cell {
            name: name.to_owned(),
            value: String::new(),
            wide,
        };
        let cells = [
            cell("a", false),
            cell("b", true),
            cell("c", false),
            cell("d", false),
            cell("e", false),
        ];
        let names: Vec<(&str, Option<&str>)> = paired(&cells)
            .iter()
            .map(|(l, r)| (l.name.as_str(), r.map(|r| r.name.as_str())))
            .collect();
        // A field before a wide one is alone: the order is kept.
        assert_eq!(names, [("a", None), ("b", None), ("c", Some("d")), ("e", None)]);
    }

    #[test]
    fn days_gone_by() {
        let now = 1_800_000_000;
        assert_eq!(when(now - 60, now), "today");
        assert_eq!(when(now + 60, now), "today");
        assert_eq!(when(now - 5 * 86_400, now), "5 days ago");
        assert_eq!(when(now - 40 * 86_400, now), format::date(now - 40 * 86_400));
    }

    #[test]
    fn the_track_lists_plays_and_ratings() {
        use crate::library::stats::Stat;
        // The bar: the share of the most played, a sliver at least.
        assert_eq!(popularity(0, 10), 0.0);
        assert_eq!(popularity(3, 0), 0.0);
        assert_eq!(popularity(10, 10), 1.0);
        assert_eq!(popularity(5, 10), 0.5);
        assert_eq!(popularity(1, 100), 0.1);
        // The star under the pointer, the edges included.
        assert_eq!(star_at(100.0, 100.0, 14.0), 1);
        assert_eq!(star_at(129.0, 100.0, 14.0), 3);
        assert_eq!(star_at(99.0, 100.0, 14.0), 1);
        assert_eq!(star_at(200.0, 100.0, 14.0), 5);
        // The top's line: the plays of all, the mean of those rated.
        let stat = |plays, rating| Stat { plays, last: 0, rating };
        assert_eq!(album_stats(&[]), "");
        assert_eq!(album_stats(&[stat(0, 0), stat(0, 0)]), "");
        assert_eq!(album_stats(&[stat(1, 0)]), "1 play");
        assert_eq!(album_stats(&[stat(80, 5), stat(6, 4), stat(0, 0)]), "86 plays  ·  ★ 4.5");
        assert_eq!(album_stats(&[stat(0, 4), stat(0, 4)]), "★ 4");
        assert_eq!(album_stats(&[stat(0, 5), stat(0, 4), stat(0, 4)]), "★ 4.3");
    }

    /// What LRCLIB answers for a folder's files (`METALAMP_MUSIC`), with
    /// the errors.
    #[test]
    #[ignore]
    fn lrclib_of_a_folder() {
        let Ok(dir) = std::env::var("METALAMP_MUSIC") else {
            return;
        };
        let mut paths: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| crate::filetypes::is_audio(p))
            .collect();
        paths.sort();
        for path in paths {
            let t = std::time::Instant::now();
            let (found, _) = lrclib_of(&path, None, false);
            let what = match &found {
                Found::Lyrics(_) => "lyrics".to_owned(),
                Found::Failed(e) => format!("FAILED {e}"),
                f => f.word().unwrap_or("").to_owned(),
            };
            println!("{:?} {} ms: {what}", path.file_name().unwrap(), t.elapsed().as_millis());
        }
    }

    /// No other file is gone to while LRCLIB is asked, nor from all the
    /// files at once while they hold changes (going would write them into
    /// every file unasked), nor from one file holding changes.
    #[test]
    fn going_waits_for_lrclib_and_for_all_the_files_changes() {
        let ctx = egui::Context::default();
        let paths = vec![PathBuf::from("a.mp3"), PathBuf::from("b.mp3")];
        let mut form = Form::read(&ctx, paths, Id3Version::default());
        assert_eq!(form.held(true), None);
        let (tx, rx) = channel();
        form.lrclib = Some(Lrclib {
            rx,
            found: vec![Found::Lyrics("one".into()), Found::Waiting],
            one: false,
        });
        assert!(form.looking());
        assert!(form.held(false).is_some());
        assert!(form.held(true).is_some());
        if let Some(l) = form.lrclib.as_mut() {
            l.found[1] = Found::None;
        }
        drop(tx);
        assert!(!form.looking());
        // LRCLIB's lyrics go with the window, not written: going is free.
        assert!(form.touched());
        assert_eq!(form.held(true), None);
        // A cover chosen for all the files holds it.
        form.cover = Some(NewCover {
            change: CoverChange::Remove,
            preview: None,
            source: None,
        });
        assert!(form.held(true).is_some());
        // One file holding a change: the arrows wait too ("Save and next"
        // writes and goes).
        let mut one = Form::read(&ctx, vec![PathBuf::from("a.mp3")], Id3Version::default());
        assert_eq!(one.held(false), None);
        one.cover = form.cover.take();
        assert!(one.held(false).is_some());
    }

    /// From all the files at once, LRCLIB's lyrics go with the window: the
    /// file gone to gets its own into its field, nothing written, and
    /// going back to all of them brings them back.
    #[test]
    fn lrclibs_lyrics_go_with_the_file_looked_at() {
        let ctx = egui::Context::default();
        let mut view = InfoView {
            paths: vec![PathBuf::from("a.mp3"), PathBuf::from("b.mp3")],
            editing: true,
            ..Default::default()
        };
        let mut form = Form::read(&ctx, view.paths.clone(), Id3Version::default());
        form.lrclib = Some(Lrclib::kept(vec![Found::Lyrics("one".into()), Found::None]));
        view.form = Some(form);
        view.go(&ctx, Some(0));
        assert_eq!(view.at, Some(0));
        assert!(view.editing);
        let form = view.form.as_ref().unwrap();
        assert_eq!(form.paths, [PathBuf::from("a.mp3")]);
        assert_eq!(form.prefill.as_deref(), Some("one"));
        assert!(form.state == State::Reading);
        assert_eq!(view.lrclib_found.len(), 2);
        // The second file has none: its field is left as it is.
        view.go(&ctx, Some(1));
        assert_eq!(view.form.as_ref().unwrap().prefill, None);
        view.go(&ctx, None);
        let back = view.form.as_ref().unwrap().lrclib.as_ref().unwrap();
        assert_eq!(back.found, [Found::Lyrics("one".into()), Found::None]);
        assert!(view.lrclib_found.is_empty());
    }

    /// LRCLIB's lyrics of all the files at once: only those found are
    /// written, each into its own file, and the summary counts them.
    #[test]
    fn lrclibs_lyrics_go_to_their_files() {
        crate::i18n::set_lang(crate::i18n::Lang::En);
        let (_, rx) = channel();
        let mut lrclib = Lrclib {
            rx,
            found: vec![
                Found::Lyrics("[00:01.00]one".into()),
                Found::Has,
                Found::None,
                Found::Waiting,
            ],
            one: false,
        };
        assert!(lrclib.busy());
        assert_eq!(lrclib.summary(), "Looking: 3 of 4 · 1 have lyrics already");
        lrclib.found[3] = Found::Lyrics("four".into());
        assert!(!lrclib.busy());
        assert_eq!(
            lrclib.per_file(),
            [Some("[00:01.00]one".into()), None, None, Some("four".into())]
        );
        assert_eq!(lrclib.summary(), "Found: 2 of 4 · 1 have lyrics already");
        // One file's go into its field, not per file.
        lrclib.one = true;
        assert!(lrclib.per_file().is_empty());
    }

    /// A lyrics file in UTF-8 (with or without a BOM) or UTF-16 (either
    /// order), its lines ending with `\n`.
    #[test]
    fn lyrics_files_read() {
        let lines = "Первая\nВторая";
        assert_eq!(text_of_file("Первая\r\nВторая".as_bytes()), lines);
        let mut bom = vec![0xEF, 0xBB, 0xBF];
        bom.extend_from_slice("Первая\rВторая".as_bytes());
        assert_eq!(text_of_file(&bom), lines);
        let mut le = vec![0xFF, 0xFE];
        let mut be = vec![0xFE, 0xFF];
        for unit in "Первая\r\nВторая".encode_utf16() {
            le.extend_from_slice(&unit.to_le_bytes());
            be.extend_from_slice(&unit.to_be_bytes());
        }
        assert_eq!(text_of_file(&le), lines);
        assert_eq!(text_of_file(&be), lines);
    }

    /// All the files' other fields: each key once; one all share shown,
    /// one they differ in or some lack "(different)".
    #[test]
    fn other_fields_of_several_files() {
        let values = |other: &[(ItemKey, &str)]| Values {
            other: other.iter().map(|(k, v)| (*k, v.to_string())).collect(),
            ..Default::default()
        };
        let a = values(&[(ItemKey::Publisher, "Hansa"), (ItemKey::Mood, "Calm")]);
        let b = values(&[(ItemKey::Publisher, "Hansa"), (ItemKey::Isrc, "X")]);
        let fields = other_fields(&[&a, &b]);
        let keys: Vec<ItemKey> = fields.iter().map(|(k, _)| *k).collect();
        assert_eq!(keys, [ItemKey::Publisher, ItemKey::Mood, ItemKey::Isrc]);
        assert!(!fields[0].1.mixed && fields[0].1.value == "Hansa");
        assert!(fields[1].1.mixed && fields[1].1.value.is_empty());
        assert!(fields[2].1.mixed);
    }

    #[test]
    fn names_in_words() {
        assert_eq!(words("MusicBrainzTrackId"), "MusicBrainz Track ID");
        assert_eq!(words("AcoustIdFingerprint"), "AcoustID Fingerprint");
        assert_eq!(words("Barcode"), "Barcode");
    }

    /// The zoomed artwork and its caption share the window's centre,
    /// including after a resize and for portrait and landscape covers.
    #[test]
    fn zoomed_cover_and_caption_are_centred() {
        for pixels in [[600, 600], [300, 900], [900, 300], [80, 80]] {
            let ctx = egui::Context::default();
            let texture = ctx.load_texture(
                "zoom_test",
                egui::ColorImage::filled(pixels, egui::Color32::RED),
                Default::default(),
            );
            let note = "600×600 · JPEG · 140.31 KB";
            let mut info = InfoView {
                zoom: Some(Zoom {
                    small: Some(texture.clone()),
                    big: None,
                    job: None,
                }),
                ..Default::default()
            };
            for (loaded, window) in [
                (false, vec2(2227.0, 1622.0)),
                (true, vec2(2227.0, 1622.0)),
                (true, vec2(900.0, 700.0)),
                (true, vec2(760.0, 400.0)),
            ] {
                if loaded {
                    info.zoom.as_mut().unwrap().big = Some((texture.clone(), note.into()));
                }
                let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, window);
                let mut out = egui::FullOutput::default();
                for _ in 0..4 {
                    out = ctx.run_ui(
                        egui::RawInput {
                            screen_rect: Some(screen),
                            ..Default::default()
                        },
                        |ui| {
                            egui::Modal::new(egui::Id::new("file_info")).show(ui.ctx(), |ui| {
                                ui.set_width(WIDTH);
                                ui.add_space(400.0);
                                info.show_zoom(ui.ctx());
                            });
                        },
                    );
                    out.textures_delta.clear();
                }
                if !loaded {
                    continue;
                }
                let image = out
                    .shapes
                    .iter()
                    .find(|s| s.shape.texture_id() == texture.id())
                    .expect("the cover was painted")
                    .shape
                    .visual_bounding_rect();
                let caption = out
                    .shapes
                    .iter()
                    .find_map(|s| match &s.shape {
                        egui::Shape::Text(t) if t.galley.text() == note => {
                            Some(t.galley.rect.translate(t.pos.to_vec2()))
                        }
                        _ => None,
                    })
                    .expect("the caption was painted");
                for rect in [image, caption] {
                    assert!(
                        (rect.center().x - screen.center().x).abs() <= 1.0,
                        "{pixels:?} in {window:?}: {rect:?}"
                    );
                    assert!(screen.contains_rect(rect), "{rect:?} outside {screen:?}");
                }
                assert!(caption.top() >= image.bottom());
            }
        }
    }

    /// The hero's cover in the file info's modal, driven headless frame by
    /// frame; the right button's press comes with its release in one
    /// frame, as `App::raw_input_hook` gives it to egui.
    struct Cover {
        ctx: egui::Context,
        time: f64,
        rect: egui::Rect,
        texture: Option<TextureHandle>,
    }

    impl Cover {
        fn new() -> Cover {
            let mut c = Cover {
                ctx: egui::Context::default(),
                time: 0.0,
                rect: egui::Rect::NOTHING,
                texture: None,
            };
            c.rest(3);
            c
        }

        fn frame(&mut self, events: Vec<egui::Event>) {
            self.time += 0.05;
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    vec2(1000.0, 800.0),
                )),
                time: Some(self.time),
                events,
                ..Default::default()
            };
            let (mut rect, mut texture) = (self.rect, self.texture.clone());
            let mut out = self.ctx.run_ui(input, |ui| {
                let ctx = ui.ctx().clone();
                let t = texture
                    .get_or_insert_with(|| {
                        let image = egui::ColorImage::filled([8, 8], egui::Color32::RED);
                        ctx.load_texture("cover", image, Default::default())
                    })
                    .clone();
                egui::Modal::new(egui::Id::new("file_info")).show(&ctx, |ui| {
                    ui.set_width(WIDTH);
                    let menu = CoverMenu {
                        writable: true,
                        folder: None,
                        changed: false,
                        removable: true,
                        savable: false,
                        dropping: false,
                        busy: false,
                        note: None,
                        side: CoverSide::Original,
                    };
                    let row = ui.horizontal_top(|ui| {
                        cover_button(ui, Some(&t), &menu, &mut Vec::new());
                    });
                    rect = egui::Rect::from_min_size(row.response.rect.min, vec2(COVER, COVER));
                    ui.add_space(300.0);
                });
            });
            out.textures_delta.clear();
            (self.rect, self.texture) = (rect, texture);
        }

        fn rest(&mut self, frames: usize) {
            for _ in 0..frames {
                self.frame(vec![]);
            }
        }

        fn click(&mut self, at: egui::Pos2, button: egui::PointerButton) {
            let event = |pressed| egui::Event::PointerButton {
                pos: at,
                button,
                pressed,
                modifiers: Default::default(),
            };
            if button == egui::PointerButton::Secondary {
                self.frame(vec![
                    egui::Event::PointerMoved(at),
                    event(true),
                    event(false),
                ]);
            } else {
                self.frame(vec![egui::Event::PointerMoved(at), event(true)]);
                self.frame(vec![event(false)]);
            }
            self.rest(4);
        }

        /// The menu is open and on top where it opens (right of and under
        /// the pointer at `at`), not under the window.
        fn menu_seen(&self, at: egui::Pos2) -> bool {
            egui::Popup::is_any_open(&self.ctx)
                && self
                    .ctx
                    .layer_id_at(at + vec2(30.0, 15.0))
                    .is_some_and(|l| l.id != egui::Id::new("file_info"))
        }
    }

    #[test]
    fn the_covers_menu_opens_over_the_window_every_time() {
        let mut c = Cover::new();
        let at = c.rect.center();
        // The pointer resting on the cover: its tooltip shows.
        c.frame(vec![egui::Event::PointerMoved(at)]);
        c.rest(20);
        for _ in 0..3 {
            c.click(at, egui::PointerButton::Secondary);
            assert!(c.menu_seen(at), "opened by the right button");
            c.rest(20);
        }
        // A left click on the window closes the menu and raises the window
        // over the menu's layer; opened again, the menu is over it.
        for _ in 0..3 {
            c.click(at + vec2(300.0, 200.0), egui::PointerButton::Primary);
            assert!(
                !egui::Popup::is_any_open(&c.ctx),
                "closed by a click outside"
            );
            c.frame(vec![egui::Event::PointerMoved(at)]);
            c.rest(20);
            c.click(at, egui::PointerButton::Secondary);
            assert!(c.menu_seen(at), "opened again over the window");
        }
    }

    /// A file's details with the usual fields and `lyrics`.
    fn details_with(lyrics: &str) -> Details {
        let fields = [
            (ItemKey::TrackTitle, "Stargazers"),
            (ItemKey::TrackArtist, "Nightwish"),
            (ItemKey::AlbumTitle, "Oceanborn"),
            (ItemKey::AlbumArtist, "Nightwish"),
            (ItemKey::RecordingDate, "1998"),
            (ItemKey::Genre, "Symphonic Power Metal"),
            (ItemKey::TrackNumber, "01"),
            (ItemKey::UnsyncLyrics, lyrics),
        ];
        Details {
            path: PathBuf::from(r"D:\Music\Nightwish\01 - Stargazers.mp3"),
            format: "MP3".to_owned(),
            size: 10_000_000,
            tags: vec!["ID3v2.3".to_owned()],
            fields: fields.iter().map(|(k, v)| (*k, (*v).to_owned())).collect(),
            pictures: Vec::new(),
            duration_ms: 268_000,
            bitrate: 320,
            sample_rate: 44_100,
            bit_depth: None,
            channels: 2,
            gapless: None,
            encoder: None,
            cover: None,
            tag_cover: None,
            writable: true,
        }
    }

    /// The file info's modal around one file's tabs, laid out headless for
    /// a few frames: its height on `tab`.
    fn modal_height(d: &Details, tab: Tab) -> f32 {
        modal_height_with(d, tab, false, None)
    }

    /// `modal_height` while `editing`, with `form` or before it is read.
    fn modal_height_with(
        d: &Details,
        tab: Tab,
        editing: bool,
        mut form: Option<&mut Form>,
    ) -> f32 {
        let ctx = egui::Context::default();
        let mut height = 0.0;
        for frame in 0..4 {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    vec2(1000.0, 1400.0),
                )),
                time: Some(frame as f64 * 0.05),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                let ctx = ui.ctx().clone();
                set_tab(&ctx, tab);
                let shown = egui::Modal::new(egui::Id::new("file_info")).show(&ctx, |ui| {
                    ui.set_width(WIDTH);
                    let room = 1000.0;
                    let form = form.as_deref_mut();
                    let room = BodyRoom {
                        room,
                        own: false,
                        saving: false,
                        kept: None,
                    };
                    tabbed(ui, d, form, editing, &[], room, &mut Vec::new());
                });
                height = shown.response.rect.height();
            });
            out.textures_delta.clear();
        }
        height
    }

    /// A form of `d` as read, the tag able to hold one more field.
    fn ready_form(d: &Details) -> Form {
        let main = edit::Key::ALL
            .iter()
            .map(|k| Field::of(std::iter::once(&value(d, k.items()).to_owned())))
            .collect();
        let lyrics = value(d, &[ItemKey::UnsyncLyrics]).to_owned();
        Form {
            paths: vec![d.path.clone()],
            state: State::Ready,
            rx: channel().1,
            main,
            other: Vec::new(),
            addable: vec![(edit::Group::ALL[0], ItemKey::Publisher)],
            lyrics: Some(Field::of(std::iter::once(&lyrics))),
            focus_other: None,
            errors: Vec::new(),
            focus_first: false,
            cover: None,
            lrclib_on: false,
            lrclib: None,
            prefill: None,
        }
    }

    #[test]
    fn the_window_keeps_its_height_while_the_next_file_is_read() {
        // "Save and next": for a frame or two the file before is shown
        // without a form (the next one's is read): laid out as edited.
        let d = details_with("One line");
        let mut form = ready_form(&d);
        let edited = modal_height_with(&d, Tab::Main, true, Some(&mut form));
        let waiting = modal_height_with(&d, Tab::Main, true, None);
        let shown = modal_height_with(&d, Tab::Main, false, None);
        assert!((edited - waiting).abs() < 1.0, "{edited} against {waiting}");
        assert!(shown < edited, "{shown} against {edited}");
        // The lyrics' tab, as tall as the general one, the same.
        let mut form = ready_form(&d);
        let edited = modal_height_with(&d, Tab::Lyrics, true, Some(&mut form));
        let waiting = modal_height_with(&d, Tab::Lyrics, true, None);
        assert!((edited - waiting).abs() < 1.0, "{edited} against {waiting}");
    }

    #[test]
    fn the_lyrics_tab_is_as_tall_as_the_general_one() {
        let long = "A grand oasis in the vastness of gloom\n".repeat(80);
        for lyrics in [long.as_str(), "One line", ""] {
            let d = details_with(lyrics);
            let main = modal_height(&d, Tab::Main);
            let text = modal_height(&d, Tab::Lyrics);
            // The tags as text, only those the hero does not say: short.
            assert!(main > 120.0 && main < 900.0, "{main}");
            assert!((main - text).abs() < 1.0, "{main} against {text}");
        }
    }

    #[test]
    fn the_genre_lists_narrow_to_what_was_typed() {
        let library = vec!["Heavy Metal".to_owned(), "Rock".to_owned()];
        // Shown as read, or one of the genres chosen: all of them.
        for (value, touched) in [("Rock", false), ("rock", true), ("Jazz", true), ("", true)] {
            let (ours, usual) = genre_lists(value, touched, &library);
            assert_eq!(ours, ["Heavy Metal", "Rock"], "{value}");
            assert!(usual.contains(&"Jazz") && !usual.contains(&"Rock"));
        }
        let (ours, usual) = genre_lists("meta", true, &library);
        assert_eq!(ours, ["Heavy Metal"]);
        assert!(usual.contains(&"Death Metal") && !usual.contains(&"Jazz"));
        // Nothing contains it: all.
        let (ours, usual) = genre_lists("zzz", true, &library);
        assert_eq!(ours.len(), 2);
        assert!(usual.len() > 100);
        // A Cyrillic genre in another case is one of them.
        let library = vec!["Русский рок".to_owned(), "Шансон".to_owned()];
        let (ours, _) = genre_lists("русский РОК", true, &library);
        assert_eq!(ours, ["Русский рок", "Шансон"]);
    }

    /// The genre's field and its button in a modal, as `main_cell` lays
    /// them out: the line's rect.
    fn genre_frame(
        ctx: &egui::Context,
        time: f64,
        events: Vec<egui::Event>,
        field: &mut Field,
    ) -> egui::Rect {
        let library = vec!["Rock".to_owned()];
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                vec2(1000.0, 800.0),
            )),
            time: Some(time),
            events,
            ..Default::default()
        };
        let mut rect = egui::Rect::NOTHING;
        let mut out = ctx.run_ui(input, |ui| {
            let ctx = ui.ctx().clone();
            egui::Modal::new(egui::Id::new("file_info")).show(&ctx, |ui| {
                ui.set_width(WIDTH);
                rect = ui
                    .horizontal_top(|ui| genre_field(ui, field, true, &library))
                    .response
                    .rect;
                ui.add_space(300.0);
            });
        });
        out.textures_delta.clear();
        rect
    }

    #[test]
    fn the_genre_menu_opens_over_the_window() {
        let ctx = egui::Context::default();
        let mut field = Field::of([String::from("Rock")].iter());
        let mut time = 0.0;
        let mut frame = |events: Vec<egui::Event>| {
            time += 0.05;
            genre_frame(&ctx, time, events, &mut field)
        };
        for _ in 0..3 {
            frame(vec![]);
        }
        let line = frame(vec![]);
        // The button beside the field, on its line.
        assert!(line.height() < 30.0, "{line:?}");
        let at = egui::pos2(line.right() - MENU_BUTTON / 2.0, line.center().y);
        let press = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        frame(vec![egui::Event::PointerMoved(at), press(true)]);
        frame(vec![press(false)]);
        for _ in 0..4 {
            frame(vec![]);
        }
        assert!(egui::Popup::is_any_open(&ctx));
        let under = egui::pos2(at.x - 40.0, line.bottom() + 40.0);
        assert!(
            ctx.layer_id_at(under)
                .is_some_and(|l| l.id != egui::Id::new("file_info")),
            "over the window"
        );
    }

    #[test]
    fn genres_are_suggested_as_they_are_typed() {
        let library = vec!["Death Metal | Doom Metal".to_owned(), "Rock".to_owned()];
        // Starting with it, then a word starting with it, then containing
        // it; the library's first.
        let s = suggestions("death", &library);
        assert_eq!(s[0], "Death Metal | Doom Metal");
        assert_eq!(s[1], "Death Metal");
        assert!(s.contains(&"Melodic Death Metal"));
        assert_eq!(suggestions("roc", &library)[0], "Rock");
        assert!(suggestions("rock", &library).iter().all(|g| *g != "Rock"));
        assert!(suggestions("  ", &library).is_empty());
        assert!(suggestions("metal", &library).len() <= SUGGESTIONS);

        // Typed in the field: Down chooses the first, Enter takes it.
        let ctx = egui::Context::default();
        let mut field = Field::of([String::new()].iter());
        let mut time = 0.0;
        let mut frame = |events: Vec<egui::Event>| {
            time += 0.05;
            genre_frame(&ctx, time, events, &mut field)
        };
        for _ in 0..3 {
            frame(vec![]);
        }
        let line = frame(vec![]);
        let at = egui::pos2(line.left() + 40.0, line.center().y);
        let press = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        frame(vec![egui::Event::PointerMoved(at), press(true)]);
        frame(vec![press(false)]);
        frame(vec![egui::Event::Text("roc".to_owned())]);
        let key = |key, pressed| egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Default::default(),
        };
        frame(vec![key(Key::ArrowDown, true), key(Key::ArrowDown, false)]);
        frame(vec![key(Key::Enter, true), key(Key::Enter, false)]);
        frame(vec![]);
        assert_eq!(field.value, "Rock");
        assert!(field.touched);

        // A click on a suggestion takes it, though the press takes the
        // field's focus away first.
        let mut field = Field::of([String::new()].iter());
        let mut frame = |events: Vec<egui::Event>| {
            time += 0.05;
            genre_frame(&ctx, time, events, &mut field)
        };
        frame(vec![egui::Event::PointerMoved(at), press(true)]);
        frame(vec![press(false)]);
        frame(vec![egui::Event::Text("roc".to_owned())]);
        frame(vec![]);
        let item = egui::pos2(line.left() + 40.0, line.bottom() + 16.0);
        let click = |pressed| egui::Event::PointerButton {
            pos: item,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        frame(vec![egui::Event::PointerMoved(item)]);
        frame(vec![click(true)]);
        frame(vec![click(false)]);
        frame(vec![]);
        assert_eq!(field.value, "Rock");
    }
}
