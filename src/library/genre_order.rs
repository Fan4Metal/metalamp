//! Putting the library's genres in order (`ui/genre_order.rs`): the tags'
//! genres with the albums that have them, what is offered for those with
//! something wrong (`Why`), the choices made of it (`Choices`), and their
//! writing into the files (`apply`), whose journal can be taken back
//! (`undo`). Only the genre is written, by `edit::write`; nothing is
//! offered that the library itself does not say: there is no asking the
//! internet.

use std::collections::{BTreeMap, HashMap};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::format::natural_cmp;
use crate::library::edit::{self, Changes, Key, WriteTags};
use crate::library::genres::{COMMON, Family, named, parts};
use crate::library::{AlbumId, Library};

/// Why another genre is offered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// The tag names several: one of them.
    Several,
    /// The tag names none: that of the artist's other albums.
    Others,
    /// The same genre spelt another way.
    Spelling,
    /// Only "Metal" or "Rock", while the artist's other albums say which.
    Exact,
}

/// A genre offered; `sure`: taken unless the user says no.
#[derive(Clone, Debug, PartialEq)]
pub struct Offer {
    pub genre: String,
    pub why: Why,
    pub sure: bool,
}

/// An album with the genre of its group (another part of it may be in
/// another group).
#[derive(Clone, Debug)]
pub struct AlbumPart {
    pub album: AlbumId,
    /// `Album::key`.
    pub key: String,
    pub title: String,
    pub year: u16,
    pub paths: Vec<PathBuf>,
    pub offer: Option<Offer>,
}

#[derive(Clone, Debug)]
pub struct ArtistPart {
    pub artist: String,
    pub albums: Vec<AlbumPart>,
}

/// The tracks whose tags say one genre; those that say none are one group,
/// whose tag is empty.
#[derive(Clone, Debug)]
pub struct Group {
    pub tag: String,
    pub albums: usize,
    pub tracks: usize,
    /// The genres the tag names, when several.
    pub named: Vec<String>,
    pub artists: Vec<ArtistPart>,
}

impl Group {
    fn parts(&self) -> impl Iterator<Item = &AlbumPart> {
        self.artists.iter().flat_map(|a| &a.albums)
    }

    /// Something to see to: an offer, no genre at all, or a general one.
    pub fn wants_care(&self) -> bool {
        self.tag.is_empty() || is_general(&self.tag) || self.parts().any(|p| p.offer.is_some())
    }
}

/// The words of a genre in lower case, those of other languages and with a
/// letter wrong as the usual genres have them; whether one was wrong.
fn words(genre: &str, vocabulary: &[String]) -> (Vec<String>, bool) {
    let mut wrong = false;
    let words = genre
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| {
            let english = match w {
                "рок" => "rock",
                "метал" | "металл" => "metal",
                "поп" => "pop",
                "панк" => "punk",
                "джаз" => "jazz",
                "блюз" => "blues",
                "фолк" => "folk",
                "классика" => "classical",
                "электроника" => "electronic",
                "эмбиент" => "ambient",
                "диско" => "disco",
                _ => w,
            };
            if english.chars().count() >= 7
                && !vocabulary.iter().any(|v| v == english)
                && let Some(right) = vocabulary.iter().find(|v| one_letter_apart(v, english))
            {
                wrong = true;
                return right.clone();
            }
            english.to_owned()
        })
        .collect();
    (words, wrong)
}

/// One letter wrong, missing or too many.
fn one_letter_apart(a: &str, b: &str) -> bool {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    if a.len().abs_diff(b.len()) > 1 || a == b {
        return false;
    }
    let same = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let (ra, rb) = (&a[same..], &b[same..]);
    match a.len().cmp(&b.len()) {
        std::cmp::Ordering::Equal => ra[1..] == rb[1..],
        std::cmp::Ordering::Less => *ra == rb[1..],
        std::cmp::Ordering::Greater => ra[1..] == *rb,
    }
}

/// Each genre of the library spelt as most of its tracks have it.
struct Spellings {
    vocabulary: Vec<String>,
    /// The words joined to the spelling and its number of tracks.
    usual: HashMap<String, (String, usize)>,
}

impl Spellings {
    fn of(library: &Library) -> Spellings {
        let mut vocabulary: Vec<String> = COMMON
            .iter()
            .flat_map(|g| {
                g.to_lowercase()
                    .split(|c: char| !c.is_alphanumeric())
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            })
            .filter(|w| w.chars().count() >= 6)
            .collect();
        vocabulary.sort_unstable();
        vocabulary.dedup();
        let mut counts: HashMap<&str, usize> = HashMap::new();
        for t in &library.tracks {
            *counts.entry(t.genre.trim()).or_default() += 1;
        }
        let mut usual: HashMap<String, (String, usize)> = HashMap::new();
        let mut take = |genre: &str, n: usize| {
            let (w, wrong) = words(genre, &vocabulary);
            // One with a letter wrong is no one's usual spelling.
            if wrong {
                return;
            }
            let best = usual.entry(w.concat()).or_insert_with(|| (genre.to_owned(), n));
            if n > best.1 || (n == best.1 && genre < best.0.as_str()) {
                *best = (genre.to_owned(), n);
            }
        };
        for (tag, n) in &counts {
            if let [one] = parts(tag).as_slice() {
                take(one, *n);
            }
        }
        // The usual genres where the library has none so spelt.
        for g in COMMON {
            take(g, 0);
        }
        Spellings { vocabulary, usual }
    }

    fn right(&self, genre: &str) -> String {
        let (w, _) = words(genre, &self.vocabulary);
        self.usual
            .get(&w.concat())
            .map_or_else(|| genre.to_owned(), |(g, _)| g.clone())
    }
}

/// What some short or taggers' names stand for, and whether it is beyond
/// doubt.
fn stands_for(genre: &str) -> Option<(&'static str, bool)> {
    match genre.to_lowercase().as_str() {
        "heavy" => Some(("Heavy Metal", true)),
        "hard" => Some(("Hard Rock", true)),
        "pop general" | "general pop" => Some(("Pop", true)),
        "retrowave" | "outrun" => Some(("Synthwave", false)),
        _ => None,
    }
}

/// A genre that only names its family.
pub fn is_general(genre: &str) -> bool {
    matches!(genre.to_lowercase().as_str(), "metal" | "rock" | "метал" | "металл" | "рок")
}

/// The library's genres, those of the most albums first, each with its
/// albums by artist and what is offered for them. Tracks whose tags cannot
/// be written (WMA, a CUE sheet's) are left out.
pub fn groups(library: &Library) -> Vec<Group> {
    let spellings = Spellings::of(library);
    // Each artist's albums' single genres, rightly spelt.
    let mut of_artist: HashMap<String, Vec<(AlbumId, String)>> = HashMap::new();
    for (id, album) in library.albums.iter().enumerate() {
        let mut counts: HashMap<&str, usize> = HashMap::new();
        for &t in &album.tracks {
            *counts.entry(library.tracks[t as usize].genre.trim()).or_default() += 1;
        }
        let most = counts.into_iter().max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(a.0)));
        if let Some((tag, _)) = most
            && named(tag)
            && let [one] = parts(tag).as_slice()
        {
            of_artist
                .entry(album.artist.to_lowercase())
                .or_default()
                .push((id as AlbumId, spellings.right(one)));
        }
    }
    // What most of the artist's other albums say, of those `fits` lets.
    let others = |album: AlbumId, fits: &dyn Fn(&str) -> bool| -> Option<String> {
        let artist = library.albums[album as usize].artist.to_lowercase();
        let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
        for (id, genre) in of_artist.get(&artist)? {
            if *id != album && fits(genre) {
                *counts.entry(genre).or_default() += 1;
            }
        }
        counts.into_iter().max_by_key(|(_, n)| *n).map(|(g, _)| g.to_owned())
    };
    let offer = |album: AlbumId, tag: &str| -> Option<Offer> {
        let known = parts(tag);
        let sure = |genre: String, why| Some(Offer { genre, why, sure: true });
        if tag.is_empty() {
            return sure(others(album, &|_| true)?, Why::Others);
        }
        if known.len() > 1 {
            let known: Vec<String> = known.iter().map(|g| spellings.right(g)).collect();
            let one = others(album, &|g| known.iter().any(|k| k == g));
            return sure(one.unwrap_or_else(|| known[0].clone()), Why::Several);
        }
        if let Some((genre, sure)) = stands_for(tag) {
            return Some(Offer {
                genre: spellings.right(genre),
                why: Why::Spelling,
                sure,
            });
        }
        let right = spellings.right(tag);
        if right != tag {
            return sure(right, Why::Spelling);
        }
        if is_general(tag) {
            let family = Family::of(tag);
            let genre = others(album, &|g| !is_general(g) && Family::of(g) == family)?;
            return Some(Offer {
                genre,
                why: Why::Exact,
                sure: false,
            });
        }
        None
    };

    let mut found: BTreeMap<String, BTreeMap<AlbumId, Vec<PathBuf>>> = BTreeMap::new();
    // Whether an Ogg can be written is seen in the file: one of a folder is
    // opened for all of them (this runs on the interface's thread; were
    // another of them a FLAC, its writing would say so).
    let mut writable: HashMap<(&Path, &OsStr), bool> = HashMap::new();
    for (t, track) in library.tracks.iter().enumerate() {
        let path = track.path.as_path();
        let kind = (path.parent().unwrap_or(path), path.extension().unwrap_or_default());
        if !*writable.entry(kind).or_insert_with(|| edit::can_write(path)) {
            continue;
        }
        let tag = track.genre.trim();
        let tag = if named(tag) { tag } else { "" };
        found
            .entry(tag.to_owned())
            .or_default()
            .entry(library.album_of[t])
            .or_default()
            .push(track.path.clone());
    }
    let mut groups: Vec<Group> = found
        .into_iter()
        .map(|(tag, albums)| {
            let mut artists: BTreeMap<String, ArtistPart> = BTreeMap::new();
            let (n, tracks) = (albums.len(), albums.values().map(Vec::len).sum());
            for (id, paths) in albums {
                let album = &library.albums[id as usize];
                let part = AlbumPart {
                    album: id,
                    key: album.key.clone(),
                    title: album.title.clone(),
                    year: album.year,
                    paths,
                    offer: offer(id, &tag),
                };
                artists
                    .entry(album.artist.to_lowercase())
                    .or_insert_with(|| ArtistPart {
                        artist: album.artist.clone(),
                        albums: Vec::new(),
                    })
                    .albums
                    .push(part);
            }
            let mut artists: Vec<ArtistPart> = artists.into_values().collect();
            artists.sort_by(|a, b| natural_cmp(&a.artist, &b.artist));
            for a in &mut artists {
                a.albums
                    .sort_by(|x, y| x.year.cmp(&y.year).then_with(|| natural_cmp(&x.title, &y.title)));
            }
            let several = parts(&tag);
            Group {
                albums: n,
                tracks,
                named: if several.len() > 1 {
                    several.iter().map(|g| spellings.right(g)).collect()
                } else {
                    Vec::new()
                },
                tag,
                artists,
            }
        })
        .collect();
    groups.sort_by(|a, b| {
        (b.albums, b.tracks)
            .cmp(&(a.albums, a.tracks))
            .then_with(|| natural_cmp(&a.tag, &b.tag))
    });
    groups
}

/// What a choice is made for: a whole group, one artist's albums in it, or
/// one album. The narrower wins.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Place {
    Group(String),
    Artist(String, String),
    Album(String, String),
}

impl Place {
    pub fn artist(tag: &str, artist: &str) -> Place {
        Place::Artist(tag.to_owned(), artist.to_lowercase())
    }

    pub fn album(tag: &str, album: &AlbumPart) -> Place {
        Place::Album(tag.to_owned(), album.key.clone())
    }
}

/// The genre chosen for each place; `None` in it: left as it is, though a
/// wider choice says otherwise.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Choices(BTreeMap<Place, Option<String>>);

impl Choices {
    /// The sure offers taken, each for as much as it is the same for.
    pub fn offered(groups: &[Group]) -> Choices {
        let mut out = Choices::default();
        for g in groups {
            if let Some(genre) = offered(g.parts()).filter(|o| o.sure) {
                out.set(Place::Group(g.tag.clone()), Some(genre.genre.clone()));
                continue;
            }
            for a in &g.artists {
                if let Some(o) = offered(a.albums.iter()).filter(|o| o.sure) {
                    out.set(Place::artist(&g.tag, &a.artist), Some(o.genre.clone()));
                    continue;
                }
                for album in &a.albums {
                    if let Some(o) = album.offer.as_ref().filter(|o| o.sure) {
                        out.set(Place::album(&g.tag, album), Some(o.genre.clone()));
                    }
                }
            }
        }
        out
    }

    /// `other`'s choices over these.
    pub fn merge(&mut self, other: Choices) {
        self.0.extend(other.0);
    }

    /// Only what was refused is left: the rest is written.
    pub fn keep_refused(&mut self) {
        self.0.retain(|_, genre| genre.is_none());
    }

    /// Everything chosen is refused.
    pub fn refuse_all(&mut self) {
        self.0.values_mut().for_each(|genre| *genre = None);
    }

    /// What is offered for the place's albums taken, sure or not.
    pub fn take_offers(&mut self, group: &Group, place: &Place) {
        self.clear(group, place);
        let all = match place {
            Place::Group(_) => offered(group.parts()),
            _ => None,
        };
        if let Some(offer) = all {
            self.set(place.clone(), Some(offer.genre.clone()));
            return;
        }
        for a in &group.artists {
            let artist = Place::artist(&group.tag, &a.artist);
            for album in &a.albums {
                let own = Place::album(&group.tag, album);
                let of_it = matches!(place, Place::Group(_)) || *place == artist || *place == own;
                if of_it && let Some(offer) = &album.offer {
                    self.set(own, Some(offer.genre.clone()));
                }
            }
        }
    }

    pub fn set(&mut self, place: Place, genre: Option<String>) {
        self.0.insert(place, genre);
    }

    /// `genre` for the place, whatever was chosen for its parts.
    pub fn set_all(&mut self, group: &Group, place: Place, genre: Option<String>) {
        self.clear(group, &place);
        self.0.insert(place, genre);
    }

    /// The choices of the place and its parts dropped.
    pub fn clear(&mut self, group: &Group, place: &Place) {
        match place {
            Place::Group(tag) => self.0.retain(|p, _| match p {
                Place::Group(t) | Place::Artist(t, _) | Place::Album(t, _) => t != tag,
            }),
            Place::Artist(tag, artist) => {
                let albums = group.artists.iter().filter(|a| a.artist.to_lowercase() == *artist);
                for album in albums.flat_map(|a| &a.albums) {
                    self.0.remove(&Place::album(tag, album));
                }
                self.0.remove(place);
            }
            Place::Album(..) => {
                self.0.remove(place);
            }
        }
    }

    /// What an album's tracks of the group get, if another genre.
    pub fn of<'a>(&'a self, tag: &str, artist: &str, album: &AlbumPart) -> Option<&'a str> {
        [
            Place::album(tag, album),
            Place::artist(tag, artist),
            Place::Group(tag.to_owned()),
        ]
        .iter()
        .find_map(|p| self.0.get(p))
        .and_then(|g| g.as_deref())
        .filter(|g| *g != tag)
    }

    /// The files to write, and the number of albums they are of.
    pub fn changes(&self, groups: &[Group]) -> (Vec<(PathBuf, String)>, usize) {
        let mut files = Vec::new();
        let mut albums = std::collections::HashSet::new();
        for g in groups {
            for a in &g.artists {
                for album in &a.albums {
                    if let Some(genre) = self.of(&g.tag, &a.artist, album) {
                        albums.insert(album.album);
                        files.extend(album.paths.iter().map(|p| (p.clone(), genre.to_owned())));
                    }
                }
            }
        }
        (files, albums.len())
    }

    /// The whole groups renamed, for the albums to come: neither those
    /// without a genre nor the general ones, whose choice was for these
    /// albums (but for the spelling: "Рок" to "Rock").
    pub fn renamed(&self) -> impl Iterator<Item = (String, String)> {
        self.0.iter().filter_map(|(p, genre)| match (p, genre) {
            (Place::Group(tag), Some(genre)) if !tag.is_empty() && (!is_general(tag) || is_general(genre)) && genre != tag => {
                Some((tag.to_lowercase(), genre.clone()))
            }
            _ => None,
        })
    }
}

/// The offer all of the albums have alike.
pub fn offered<'a>(mut albums: impl Iterator<Item = &'a AlbumPart>) -> Option<&'a Offer> {
    let first = albums.next()?.offer.as_ref()?;
    albums.all(|a| a.offer.as_ref() == Some(first)).then_some(first)
}

/// The genres replaced for albums to come, lower-case tag to genre
/// (`Settings::genre_replacements`).
pub type Replacements = BTreeMap<String, String>;

/// Adds replacements to those kept. The later one is the word: what became
/// a genre now replaced becomes the new one, and a genre now wanted is no
/// longer replaced itself.
pub fn remember(kept: &mut Replacements, new: impl IntoIterator<Item = (String, String)>) {
    for (from, to) in new {
        for old in kept.values_mut().filter(|old| old.to_lowercase() == from) {
            old.clone_from(&to);
        }
        kept.remove(&to.to_lowercase());
        kept.insert(from, to);
    }
    // One that came round to itself, but for its spelling.
    kept.retain(|from, to| from != to);
}

/// Takes from those kept what a writing taken back had replaced.
pub fn forget(kept: &mut Replacements, journal: &Journal) {
    for f in &journal.files {
        let from = f.before.to_lowercase();
        if kept.get(&from) == Some(&f.after) {
            kept.remove(&from);
        }
    }
}

/// A file's genre before and after.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Written {
    pub path: PathBuf,
    pub before: String,
    pub after: String,
}

/// What a writing did, kept as `genres\<seconds>.json` next to the
/// settings.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Journal {
    pub version: u32,
    /// Unix seconds.
    pub time: u64,
    pub undone: bool,
    pub files: Vec<Written>,
    #[serde(skip)]
    path: Option<PathBuf>,
}

/// The journals kept; older ones are deleted.
const JOURNALS: usize = 20;

/// The journals' folder.
pub fn journals_dir() -> Option<PathBuf> {
    crate::settings::data_dir().map(|d| d.join("genres"))
}

/// The journals in `dir`, the oldest first.
fn journals(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.extension().is_some_and(|e| e == "json")
                && p.file_stem()
                    .is_some_and(|s| s.to_string_lossy().chars().all(|c| c.is_ascii_digit()))
        })
        .collect();
    files.sort();
    files
}

impl Journal {
    /// The last writing, if it was not taken back.
    pub fn last() -> Option<Journal> {
        let path = journals(&journals_dir()?).pop()?;
        let mut journal: Journal = serde_json::from_slice(&std::fs::read(&path).ok()?).ok()?;
        journal.path = Some(path);
        (!journal.undone && !journal.files.is_empty()).then_some(journal)
    }

    fn begin(dir: Option<PathBuf>) -> Journal {
        let time = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let path = dir
            .filter(|d| std::fs::create_dir_all(d).is_ok())
            .map(|d| d.join(format!("{time}.json")));
        Journal {
            version: 1,
            time,
            path,
            ..Journal::default()
        }
    }

    fn save(&self) -> bool {
        let Some(path) = &self.path else { return false };
        serde_json::to_vec_pretty(self).is_ok_and(|bytes| std::fs::write(path, bytes).is_ok())
    }
}

/// What was done.
#[derive(Clone, Debug, Default)]
pub struct Outcome {
    pub written: usize,
    /// Files left alone: changed since (an undo), or so already.
    pub skipped: usize,
    pub errors: Vec<(PathBuf, String)>,
    /// To be taken back by; none after an undo.
    pub journal: Option<Journal>,
}

/// Writes `genre` into the file, only that; the one it had. The player
/// lets go of the file meanwhile.
fn write(path: &Path, genre: &str, how: WriteTags, releaser: Option<&crate::audio::Releaser>) -> Result<(), String> {
    let mut changes = Changes::default();
    changes.main[Key::Genre as usize] = Some(genre.to_owned());
    let _held = releaser.and_then(|r| r.hold(vec![path.to_owned()]));
    crate::guard::catch(path, || edit::write(path, &changes, how))
        .unwrap_or_else(|| Err(tr!("cannot be written", "не удалось записать").to_owned()))
}

fn genre_in(path: &Path, how: WriteTags) -> Result<String, String> {
    crate::guard::catch(path, || edit::read(path, how.id3v2))
        .unwrap_or_else(|| Err(tr!("cannot be read", "не удалось прочитать").to_owned()))
        .map(|v| v.main[Key::Genre as usize].clone())
}

/// Writes the genres into the files, `done` counting them. What they had is
/// read and kept in the journal before the first is written, so that a
/// program killed meanwhile leaves one to take back what was done (`undo`
/// passes over the files not reached).
pub fn apply(
    files: &[(PathBuf, String)],
    how: WriteTags,
    releaser: Option<&crate::audio::Releaser>,
    dir: Option<PathBuf>,
    done: &AtomicUsize,
) -> Outcome {
    let mut out = Outcome::default();
    let mut journal = Journal::begin(dir.clone());
    for (path, genre) in files {
        match genre_in(path, how) {
            Ok(before) if before == *genre => out.skipped += 1,
            Ok(before) => journal.files.push(Written {
                path: path.clone(),
                before,
                after: genre.clone(),
            }),
            Err(e) => out.errors.push((path.clone(), e)),
        }
    }
    done.fetch_add(out.skipped + out.errors.len(), Ordering::Relaxed);
    if journal.files.is_empty() {
        return out;
    }
    if dir.is_some() && !journal.save() {
        // Nothing is written that could not be taken back.
        let e = tr!("the journal cannot be written", "не удалось записать журнал");
        out.errors.push((journal.path.clone().unwrap_or_default(), e.to_owned()));
        return out;
    }
    journal.files.retain(|f| {
        let result = write(&f.path, &f.after, how, releaser);
        done.fetch_add(1, Ordering::Relaxed);
        match result {
            Ok(()) => out.written += 1,
            Err(e) => {
                out.errors.push((f.path.clone(), e));
                return false;
            }
        }
        true
    });
    if journal.save()
        && let Some(dir) = dir
    {
        for old in journals(&dir).iter().rev().skip(JOURNALS) {
            let _ = std::fs::remove_file(old);
        }
    }
    if !journal.files.is_empty() {
        out.journal = Some(journal);
    }
    out
}

/// Puts back what `journal` says was there, in the files whose genre is
/// still the one written; the others are left as they are.
pub fn undo(
    mut journal: Journal,
    how: WriteTags,
    releaser: Option<&crate::audio::Releaser>,
    done: &AtomicUsize,
) -> Outcome {
    let mut out = Outcome::default();
    for f in &journal.files {
        match genre_in(&f.path, how) {
            Ok(now) if now == f.after => match write(&f.path, &f.before, how, releaser) {
                Ok(()) => out.written += 1,
                Err(e) => out.errors.push((f.path.clone(), e)),
            },
            Ok(_) => out.skipped += 1,
            Err(e) => out.errors.push((f.path.clone(), e)),
        }
        done.fetch_add(1, Ordering::Relaxed);
    }
    // Those not put back can be tried again.
    journal.undone = out.errors.is_empty();
    journal.save();
    if !journal.undone {
        out.journal = Some(journal);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::Track;

    fn lib(albums: &[(&str, &str, &str)]) -> Library {
        let tracks = albums
            .iter()
            .flat_map(|(artist, album, genre)| {
                (1..=2u16).map(move |n| Track {
                    path: format!("{artist}/{album}/{n}.mp3").into(),
                    artist: (*artist).into(),
                    album: (*album).into(),
                    track: n,
                    genre: (*genre).into(),
                    ..Track::default()
                })
            })
            .collect();
        Library::new(tracks)
    }

    /// The offer for an album: the genre, why, whether sure.
    fn offer_of(groups: &[Group], album: &str) -> Option<(String, Why, bool)> {
        let part = groups.iter().flat_map(|g| g.parts()).find(|p| p.title == album);
        part.unwrap().offer.clone().map(|o| (o.genre, o.why, o.sure))
    }

    #[test]
    fn what_is_offered() {
        let g = groups(&lib(&[
            ("Кино", "Ночь", "Рок"),
            ("Queen", "Jazz", "Rock"),
            ("Queen", "Opera", "Rock"),
            ("Evergrey", "Torn", "Progressive / Power Metal"),
            ("Destinia", "Souls", "Heavy/Power Metal"),
            ("Destinia", "Earth", "Power Metal"),
            ("Aqua", "Aquarium", "Other"),
            ("Tribe", "One", ""),
            ("Tribe", "Two", "Melodic Metal"),
            ("Tribe", "Three", "Metal"),
            ("Amorphis", "Eclipse", "Metal"),
            ("Eloy", "Ocean", "Psychodelic Rock"),
            ("Meteor", "Inner", "Retrowave"),
            ("Meteor", "Outer", "Synthwave"),
            ("Edguy", "Hellfire", "Power Metal"),
        ]));
        let sure = |genre: &str, why| Some((genre.to_owned(), why, true));
        // The same in another language, as most tracks have it.
        assert_eq!(offer_of(&g, "Ночь"), sure("Rock", Why::Spelling));
        assert_eq!(offer_of(&g, "Jazz"), None);
        // Of several, the one the artist has elsewhere, else the first.
        assert_eq!(offer_of(&g, "Torn"), sure("Progressive Metal", Why::Several));
        assert_eq!(offer_of(&g, "Souls"), sure("Power Metal", Why::Several));
        assert_eq!(offer_of(&g, "Aquarium"), None);
        assert!(offer_of(&g, "One").is_some_and(|o| o.1 == Why::Others));
        let exact = Some(("Melodic Metal".to_owned(), Why::Exact, false));
        assert_eq!(offer_of(&g, "Three"), exact);
        assert_eq!(offer_of(&g, "Eclipse"), None);
        assert_eq!(offer_of(&g, "Ocean"), sure("Psychedelic Rock", Why::Spelling));
        let doubtful = Some(("Synthwave".to_owned(), Why::Spelling, false));
        assert_eq!(offer_of(&g, "Inner"), doubtful);
        assert_eq!(offer_of(&g, "Hellfire"), None);
        // No genre and "Other" are one group.
        let none = g.iter().find(|g| g.tag.is_empty()).unwrap();
        assert_eq!((none.albums, none.tracks, none.wants_care()), (2, 4, true));
        assert!(!g.iter().find(|g| g.tag == "Power Metal").unwrap().wants_care());
    }

    #[test]
    fn the_narrower_choice_wins() {
        let g = groups(&lib(&[
            ("Amorphis", "Eclipse", "Metal"),
            ("Amorphis", "Circle", "Metal"),
            ("Accept", "Blood", "Metal"),
            ("Кино", "Ночь", "Рок"),
            ("Queen", "Jazz", "Rock"),
            ("Queen", "Opera", "Rock"),
        ]));
        let mut c = Choices::offered(&g);
        // Only the spelling is offered.
        assert_eq!(c.changes(&g).0.len(), 2);
        assert_eq!(c.renamed().collect::<Vec<_>>(), [("рок".to_owned(), "Rock".to_owned())]);
        let metal = g.iter().find(|g| g.tag == "Metal").unwrap();
        c.set_all(metal, Place::Group("Metal".into()), Some("Heavy Metal".into()));
        c.set_all(metal, Place::artist("Metal", "Amorphis"), Some("Melodic Death Metal".into()));
        let amorphis = metal.artists.iter().find(|a| a.artist == "Amorphis").unwrap();
        let circle = amorphis.albums.iter().find(|a| a.title == "Circle").unwrap();
        c.set_all(metal, Place::album("Metal", circle), None);
        let (files, albums) = c.changes(&g);
        let genre = |album: &str| {
            let path = files.iter().find(|(p, _)| p.to_string_lossy().contains(album));
            path.map(|(_, g)| g.as_str())
        };
        assert_eq!(genre("Blood"), Some("Heavy Metal"));
        assert_eq!(genre("Eclipse"), Some("Melodic Death Metal"));
        assert_eq!((genre("Circle"), albums), (None, 3));
        // "Metal" is not renamed for good: the choice was for these albums.
        assert_eq!(c.renamed().count(), 1);
        // One for the artist again takes the album's with it.
        c.set_all(metal, Place::artist("Metal", "Amorphis"), Some("Doom Metal".into()));
        assert_eq!(c.changes(&g).1, 4);
        c.clear(metal, &Place::Group("Metal".into()));
        assert_eq!(c.changes(&g).1, 1);
    }

    #[test]
    fn letters_apart() {
        assert!(one_letter_apart("psychedelic", "psychodelic"));
        assert!(one_letter_apart("symphonic", "symphnic"));
        assert!(one_letter_apart("symphonic", "symphhonic"));
        assert!(!one_letter_apart("symphonic", "symphonic"));
        assert!(!one_letter_apart("electronic", "electro"));
    }

    /// `METALAMP_DATA=<a copy of the settings' folder> cargo test
    /// a_real_librarys_genres -- --ignored --nocapture`
    #[test]
    #[ignore = "needs a copy of the settings' folder"]
    fn a_real_librarys_genres() {
        std::env::var("METALAMP_DATA").expect("METALAMP_DATA=<a copy of the settings' folder>");
        let library = Library::new(crate::library::index::load().tracks);
        let start = std::time::Instant::now();
        let g = groups(&library);
        println!("{} groups in {:?}", g.len(), start.elapsed());
        for g in g.iter().filter(|g| g.wants_care()) {
            println!("== {:?}: {} albums, {} tracks", g.tag, g.albums, g.tracks);
            for a in &g.artists {
                for album in &a.albums {
                    println!("   {} – {}: {:?}", a.artist, album.title, album.offer);
                }
            }
        }
        let (files, albums) = Choices::offered(&g).changes(&g);
        println!("{} files, {albums} albums", files.len());
    }

    #[test]
    fn replacements_kept() {
        let pair = |a: &str, b: &str| (a.to_owned(), b.to_owned());
        let mut kept = Replacements::new();
        remember(&mut kept, [pair("retrowave", "Synthwave"), pair("рок", "Rock")]);
        remember(&mut kept, [pair("synthwave", "Darksynth")]);
        assert_eq!(kept["retrowave"], "Darksynth");
        // The other way round: no longer replaced.
        remember(&mut kept, [pair("darksynth", "Synthwave")]);
        assert_eq!(kept.get("synthwave"), None);
        assert_eq!(kept["retrowave"], "Synthwave");
        let journal = Journal {
            files: vec![Written {
                path: "a.mp3".into(),
                before: "Рок".into(),
                after: "Rock".into(),
            }],
            ..Default::default()
        };
        forget(&mut kept, &journal);
        assert_eq!(kept.get("рок"), None);
        assert_eq!(kept.len(), 2);
    }

    /// `METALAMP_SAMPLE=<a file> cargo test genres_written_and_put_back --
    /// --ignored`: on copies of it, its genre replaced and put back.
    #[test]
    #[ignore = "needs a real file"]
    fn genres_written_and_put_back() {
        let sample = PathBuf::from(std::env::var("METALAMP_SAMPLE").expect("METALAMP_SAMPLE=<a file>"));
        let dir = std::env::temp_dir().join(format!("metalamp-genres-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let ext = sample.extension().unwrap().to_owned();
        let files: Vec<PathBuf> = (0..3).map(|i| dir.join(i.to_string()).with_extension(&ext)).collect();
        for f in &files {
            std::fs::copy(&sample, f).unwrap();
        }
        let how = WriteTags::default();
        let before = genre_in(&files[0], how).unwrap();
        let values = edit::read(&files[0], how.id3v2).unwrap();
        let mut asked: Vec<(PathBuf, String)> = files.iter().map(|f| (f.clone(), "Test Metal".into())).collect();
        asked.push((dir.join("gone.mp3"), "Test Metal".into()));
        let done = AtomicUsize::new(0);
        let out = apply(&asked, how, None, Some(dir.join("journal")), &done);
        assert_eq!((out.written, out.errors.len(), done.into_inner()), (3, 1, 4));
        assert_eq!(genre_in(&files[1], how).unwrap(), "Test Metal");
        // One edited since stays as it is.
        write(&files[2], "Mine", how, None).unwrap();
        let journal = out.journal.unwrap();
        assert!(journal.path.as_ref().unwrap().is_file());
        let out = undo(journal, how, None, &AtomicUsize::new(0));
        assert_eq!((out.written, out.skipped, out.errors.len()), (2, 1, 0));
        assert_eq!(genre_in(&files[0], how).unwrap(), before);
        assert_eq!(edit::read(&files[0], how.id3v2).unwrap(), values);
        assert_eq!(genre_in(&files[2], how).unwrap(), "Mine");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
