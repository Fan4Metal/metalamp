//! The playlist: the tracks to play in order, the one playing, repeat and
//! shuffle (after metalmpv's `playlist.rs`, without its IPTV and address
//! parts). Each entry has an id of its own, so the audio thread can say
//! which one it started even after the list changed, and a track can be
//! listed more than once.

use std::path::{Path, PathBuf};

use crate::library::mix::Source;

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Repeat {
    #[default]
    Off,
    /// The whole list, round again after its end.
    All,
    /// The track playing, again and again.
    One,
}

impl Repeat {
    /// The next in the button's cycle: off, all, one.
    pub fn next(self) -> Repeat {
        match self {
            Repeat::Off => Repeat::All,
            Repeat::All => Repeat::One,
            Repeat::One => Repeat::Off,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub id: u64,
    pub path: PathBuf,
}

/// What is heard of the list, kept with it for [`Queue::undo`]: the
/// entry's id, the position in it (ms), and whether it sounds.
pub type Place = (u64, u64, bool);

/// Whether the entries at `sorted` (each once), moved to before `slot`,
/// stay where they are (a click that slipped into a drag): no change to
/// take back.
fn in_place(sorted: &[usize], slot: usize) -> bool {
    match (sorted.first(), sorted.last()) {
        (Some(&a), Some(&b)) => b - a + 1 == sorted.len() && (a..=b + 1).contains(&slot),
        _ => true,
    }
}

/// What the list is a mix of (`library::mix`), which goes on being added
/// to; `id` tells it from another of the same.
#[derive(Clone, Debug, PartialEq)]
pub struct Mix {
    pub source: Source,
    id: u64,
}

/// The list as it was before a change.
struct Past {
    entries: Vec<Entry>,
    mix: Option<Mix>,
    current: Option<u64>,
    order: Vec<u64>,
    place: Option<Place>,
}

/// The most changes taken back.
const MOST_PAST: usize = 20;

#[derive(Default)]
pub struct Queue {
    entries: Vec<Entry>,
    current: Option<usize>,
    last_id: u64,
    pub repeat: Repeat,
    shuffle: bool,
    /// With shuffle on: the order of play, as indices into `entries`.
    order: Vec<usize>,
    seed: u64,
    /// Counts the changes, for views made of the list.
    pub revision: u64,
    /// The revision at which only more of the mix came at the end: the
    /// rows before it are as they were.
    pub grew_at: u64,
    mix: Option<Mix>,
    /// The lists before the last changes, the latest at the end.
    past: Vec<Past>,
    /// What is heard now, told by the player before anything changes the
    /// list.
    pub place: Option<Place>,
}

impl Queue {
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn current(&self) -> Option<usize> {
        self.current
    }

    pub fn current_entry(&self) -> Option<&Entry> {
        self.current.map(|i| &self.entries[i])
    }

    pub fn shuffle(&self) -> bool {
        self.shuffle
    }

    fn new_entry(&mut self, path: PathBuf) -> Entry {
        self.last_id += 1;
        Entry {
            id: self.last_id,
            path,
        }
    }

    /// The list as it is, kept to be taken back; an empty one is not (the
    /// playlist of the last run is put into one too).
    fn keep(&mut self) {
        if self.entries.is_empty() {
            return;
        }
        if self.past.len() == MOST_PAST {
            self.past.remove(0);
        }
        self.past.push(Past {
            entries: self.entries.clone(),
            mix: self.mix.clone(),
            current: self.current_entry().map(|e| e.id),
            order: self.order_ids(),
            place: self.place,
        });
    }

    pub fn can_undo(&self) -> bool {
        !self.past.is_empty()
    }

    /// The list as it was before the last change, its entries with their
    /// ids, so one still playing goes on as an entry of it; what was heard
    /// then (`None` within: nothing), or `None` with nothing to take back.
    pub fn undo(&mut self) -> Option<Option<Place>> {
        let past = self.past.pop()?;
        let now = self.current_entry().map(|e| e.id);
        self.entries = past.entries;
        self.mix = past.mix;
        self.current = now
            .and_then(|id| self.index_of(id))
            .or_else(|| past.current.and_then(|id| self.index_of(id)));
        if past.order.len() == self.entries.len() {
            self.reorder(&past.order);
        } else {
            // Shuffled since.
            self.reshuffle();
        }
        self.revision += 1;
        Some(past.place)
    }

    /// The list becomes `paths`, nothing current.
    pub fn replace(&mut self, paths: Vec<PathBuf>) {
        // The same list again (another track of the album played) is no
        // change worth a step back.
        if !self.entries.iter().map(|e| &e.path).eq(paths.iter()) {
            self.keep();
        }
        self.entries = paths.into_iter().map(|p| self.new_entry(p)).collect();
        self.mix = None;
        self.current = None;
        self.reshuffle();
        self.revision += 1;
    }

    /// `paths` at the list's end; the index of the first added.
    pub fn add(&mut self, paths: Vec<PathBuf>) -> usize {
        if !paths.is_empty() {
            self.keep();
        }
        let new = paths.into_iter().map(|p| self.new_entry(p)).collect();
        self.append(new)
    }

    /// What the list is a mix of, if it is one.
    pub fn mix(&self) -> Option<&Source> {
        self.mix.as_ref().map(|m| &m.source)
    }

    /// The list as it is becomes a mix of `source`.
    pub fn set_mix(&mut self, source: Source) {
        self.last_id += 1;
        self.mix = Some(Mix {
            source,
            id: self.last_id,
        });
    }

    /// The mix is added to no more, its list stays; also in the lists
    /// that can be brought back.
    pub fn end_mix(&mut self) {
        let Some(mix) = self.mix.take() else { return };
        for past in &mut self.past {
            if past.mix.as_ref() == Some(&mix) {
                past.mix = None;
            }
        }
    }

    /// More of the mix at its end. No step of its own to take back; the
    /// lists of this mix kept for that get it too, else taking back an old
    /// change would take away what came, and plays, since.
    pub fn grow_mix(&mut self, paths: Vec<PathBuf>) {
        let new: Vec<Entry> = paths.into_iter().map(|p| self.new_entry(p)).collect();
        for past in self.past.iter_mut().filter(|p| p.mix == self.mix) {
            if past.order.len() == past.entries.len() {
                past.order.extend(new.iter().map(|e| e.id));
            }
            past.entries.extend(new.iter().cloned());
        }
        self.append(new);
        self.grew_at = self.revision;
    }

    /// The entries still to come after the current one.
    pub fn left(&self) -> usize {
        let at = self.current.and_then(|c| self.order_pos(c));
        self.order_len() - at.map_or(0, |p| p + 1)
    }

    /// `new` at the list's end; the index of the first.
    fn append(&mut self, new: Vec<Entry>) -> usize {
        let first = self.entries.len();
        self.entries.extend(new);
        if self.shuffle {
            // The new ones are shuffled into what is still to come.
            let added: Vec<usize> = (first..self.entries.len()).collect();
            let at = self
                .current
                .and_then(|c| self.order.iter().position(|&i| i == c))
                .map_or(0, |p| p + 1);
            let mut rest: Vec<usize> = self.order.split_off(at);
            rest.extend(added);
            self.shuffle_slice(&mut rest);
            self.order.extend(rest);
        }
        self.revision += 1;
        first
    }

    /// `paths` put in at `at` in the list (its end at most); the index of
    /// the first. With shuffle on they come into the order of play too:
    /// `next`, right after the current entry, in their order (Play next);
    /// else shuffled into what is still to come, as [`Queue::add`].
    pub fn insert(&mut self, at: usize, paths: Vec<PathBuf>, next: bool) -> usize {
        if !paths.is_empty() {
            self.keep();
        }
        let at = at.min(self.entries.len());
        let mut ids = self.order_ids();
        let current_id = self.current_entry().map(|e| e.id);
        let new: Vec<Entry> = paths.into_iter().map(|p| self.new_entry(p)).collect();
        let new_ids: Vec<u64> = new.iter().map(|e| e.id).collect();
        self.entries.splice(at..at, new);
        self.current = current_id.and_then(|id| self.index_of(id));
        if self.shuffle {
            let after = current_id
                .and_then(|c| ids.iter().position(|&i| i == c))
                .map_or(0, |p| p + 1);
            if next {
                ids.splice(after..after, new_ids);
            } else {
                let mut rest = ids.split_off(after);
                rest.extend(new_ids);
                self.shuffle_slice(&mut rest);
                ids.extend(rest);
            }
        }
        self.reorder(&ids);
        self.revision += 1;
        at
    }

    /// Removes the entries at `indices`; the current one stays current if
    /// it is kept. When it is not, returns the kept entry that came after
    /// it in the order of play (round to the first with repeat all), to go
    /// on with. The order of play stays as it was for the rest.
    pub fn remove(&mut self, indices: &[usize]) -> Option<usize> {
        self.keep();
        let mut keep = vec![true; self.entries.len()];
        for &i in indices {
            if i < keep.len() {
                keep[i] = false;
            }
        }
        let current_id = self.current_entry().map(|e| e.id);
        let next_id = self.current.filter(|&c| !keep[c]).and_then(|c| {
            let order = self.play_order();
            let p = order.iter().position(|&o| o == c)?;
            let round = if self.repeat == Repeat::All {
                &order[..p]
            } else {
                &[]
            };
            order[p + 1..]
                .iter()
                .chain(round)
                .find(|&&i| keep[i])
                .map(|&i| self.entries[i].id)
        });
        let ids = self.order_ids();
        let mut k = keep.iter();
        self.entries.retain(|_| *k.next().unwrap_or(&true));
        self.current = current_id.and_then(|id| self.index_of(id));
        self.reorder(&ids);
        self.revision += 1;
        next_id.and_then(|id| self.index_of(id))
    }

    pub fn clear(&mut self) {
        self.replace(Vec::new());
    }

    /// Moves the entries at `indices` (in the list's order) to before
    /// `slot` (an index counted before the move; the length for the end).
    /// Returns where they now start.
    pub fn move_to(&mut self, indices: &[usize], slot: usize) -> usize {
        let mut sorted: Vec<usize> = indices
            .iter()
            .copied()
            .filter(|&i| i < self.entries.len())
            .collect();
        sorted.sort_unstable();
        sorted.dedup();
        if !in_place(&sorted, slot) {
            self.keep();
        }
        let current_id = self.current_entry().map(|e| e.id);
        let ids = self.order_ids();
        let before = sorted.iter().filter(|&&i| i < slot).count();
        let moved: Vec<Entry> = sorted.iter().map(|&i| self.entries[i].clone()).collect();
        for &i in sorted.iter().rev() {
            self.entries.remove(i);
        }
        let at = (slot - before).min(self.entries.len());
        for (k, e) in moved.into_iter().enumerate() {
            self.entries.insert(at + k, e);
        }
        self.current = current_id.and_then(|id| self.index_of(id));
        self.reorder(&ids);
        self.revision += 1;
        at
    }

    /// The entries at `indices` moved right after the current one (the
    /// list's start without one), also in the order of play when shuffled;
    /// the index of the first.
    pub fn move_next(&mut self, indices: &[usize]) -> usize {
        let moved: Vec<u64> = indices
            .iter()
            .filter_map(|&i| self.entries.get(i))
            .filter(|e| Some(e.id) != self.current_entry().map(|c| c.id))
            .map(|e| e.id)
            .collect();
        let rows: Vec<usize> = moved.iter().filter_map(|&id| self.index_of(id)).collect();
        let slot = self.current.map_or(0, |c| c + 1);
        // There already, but shuffled: their turn to play moves.
        let mut sorted = rows.clone();
        sorted.sort_unstable();
        if self.shuffle && !sorted.is_empty() && in_place(&sorted, slot) {
            self.keep();
        }
        let at = self.move_to(&rows, slot);
        if self.shuffle {
            let current_id = self.current_entry().map(|e| e.id);
            let mut ids: Vec<u64> = self
                .order_ids()
                .into_iter()
                .filter(|id| !moved.contains(id))
                .collect();
            let after = current_id
                .and_then(|c| ids.iter().position(|&i| i == c))
                .map_or(0, |p| p + 1);
            ids.splice(after..after, moved);
            self.reorder(&ids);
        }
        at
    }

    /// Files renamed or moved (where they were, where they are): the
    /// entries of them follow, whatever the case of their paths. True when
    /// any did.
    pub fn moved(&mut self, moved: &[(PathBuf, PathBuf)]) -> bool {
        let to: std::collections::HashMap<String, &PathBuf> = moved
            .iter()
            .map(|(from, to)| (from.to_string_lossy().to_lowercase(), to))
            .collect();
        let mut any = false;
        for entry in self.past.iter_mut().flat_map(|p| &mut p.entries) {
            if let Some(new) = to.get(&entry.path.to_string_lossy().to_lowercase()) {
                entry.path = (*new).clone();
            }
        }
        for entry in &mut self.entries {
            if let Some(new) = to.get(&entry.path.to_string_lossy().to_lowercase()) {
                entry.path = (*new).clone();
                any = true;
            }
        }
        if any {
            self.revision += 1;
        }
        any
    }

    pub fn index_of(&self, id: u64) -> Option<usize> {
        self.entries.iter().position(|e| e.id == id)
    }

    pub fn set_current(&mut self, index: Option<usize>) {
        self.current = index.filter(|&i| i < self.entries.len());
    }

    /// The entry to play after the one at `from` (or first, from nothing),
    /// as repeat and shuffle have it; `None` at the end.
    pub fn after(&self, from: Option<usize>) -> Option<usize> {
        let n = self.entries.len();
        if n == 0 {
            return None;
        }
        if self.repeat == Repeat::One
            && let Some(i) = from
        {
            return Some(i);
        }
        let len = self.order_len();
        if len == 0 {
            return None;
        }
        match from.and_then(|i| self.order_pos(i)) {
            None => Some(self.order_at(0)),
            Some(p) if p + 1 < len => Some(self.order_at(p + 1)),
            Some(_) if self.repeat == Repeat::All => Some(self.order_at(0)),
            Some(_) => None,
        }
    }

    /// The entry before the one at `from` (Previous), as `after` goes.
    pub fn before(&self, from: Option<usize>) -> Option<usize> {
        let n = self.entries.len();
        if n == 0 {
            return None;
        }
        let len = self.order_len();
        if len == 0 {
            return None;
        }
        match from.and_then(|i| self.order_pos(i)) {
            Some(p) if p > 0 => Some(self.order_at(p - 1)),
            Some(_) if self.repeat == Repeat::All => Some(self.order_at(len - 1)),
            Some(p) => Some(self.order_at(p)),
            None => Some(self.order_at(0)),
        }
    }

    /// Shuffle on or off. The entries stay where they are, so the
    /// revision does not change (the playlist's selection stays, and the
    /// list is not written again).
    pub fn set_shuffle(&mut self, on: bool) {
        self.shuffle = on;
        self.reshuffle();
    }

    /// The order of play's length, its entry at place `p`, and the place
    /// of entry `i` in it; no list made (the taskbar and the media
    /// controls ask for the next and the previous every frame).
    fn order_len(&self) -> usize {
        if self.shuffle {
            self.order.len()
        } else {
            self.entries.len()
        }
    }

    fn order_at(&self, p: usize) -> usize {
        if self.shuffle { self.order[p] } else { p }
    }

    fn order_pos(&self, i: usize) -> Option<usize> {
        if self.shuffle {
            self.order.iter().position(|&o| o == i)
        } else {
            (i < self.entries.len()).then_some(i)
        }
    }

    /// The indices in the order of play.
    fn play_order(&self) -> Vec<usize> {
        if self.shuffle {
            self.order.clone()
        } else {
            (0..self.entries.len()).collect()
        }
    }

    /// The shuffled order as the entries' ids, to keep it through a change
    /// of the list ([`Queue::reorder`]).
    fn order_ids(&self) -> Vec<u64> {
        self.order
            .iter()
            .filter_map(|&i| self.entries.get(i))
            .map(|e| e.id)
            .collect()
    }

    /// The shuffled order of `ids` (from [`Queue::order_ids`]) kept after
    /// entries were removed or moved: the tracks heard stay heard, those to
    /// come keep their turn.
    fn reorder(&mut self, ids: &[u64]) {
        if !self.shuffle {
            self.order.clear();
            return;
        }
        let index: std::collections::HashMap<u64, usize> = self
            .entries
            .iter()
            .enumerate()
            .map(|(i, e)| (e.id, i))
            .collect();
        self.order = ids.iter().filter_map(|id| index.get(id).copied()).collect();
    }

    /// A new order of play: the current entry first, the rest at random.
    fn reshuffle(&mut self) {
        if !self.shuffle {
            self.order.clear();
            return;
        }
        let mut rest: Vec<usize> = (0..self.entries.len())
            .filter(|&i| Some(i) != self.current)
            .collect();
        self.shuffle_slice(&mut rest);
        self.order = self.current.into_iter().chain(rest).collect();
    }

    fn shuffle_slice<T>(&mut self, items: &mut [T]) {
        if self.seed == 0 {
            self.seed = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0x9e37_79b9_7f4a_7c15, |d| d.as_nanos() as u64)
                | 1;
        }
        for i in (1..items.len()).rev() {
            // xorshift64*
            self.seed ^= self.seed >> 12;
            self.seed ^= self.seed << 25;
            self.seed ^= self.seed >> 27;
            let r = self.seed.wrapping_mul(0x2545_f491_4f6c_dd1d);
            items.swap(i, (r % (i as u64 + 1)) as usize);
        }
    }

    /// The list as an M3U8 playlist: `#EXTM3U`, then for each entry its
    /// `#EXTINF` line (seconds and "Artist - Title", from `describe`) and
    /// its path. UTF-8 without a BOM, CRLF, as players write it.
    pub fn m3u8(&self, describe: &dyn Fn(&Path) -> Option<(u64, String)>) -> String {
        let mut out = String::from("#EXTM3U\r\n");
        for e in &self.entries {
            if let Some((secs, title)) = describe(&e.path) {
                let title = if title.contains(['\r', '\n']) {
                    title.replace("\r\n", " ").replace(['\r', '\n'], " ")
                } else {
                    title
                };
                out += &format!("#EXTINF:{secs},{title}\r\n");
            }
            out += &format!("{}\r\n", e.path.display());
        }
        out
    }
}

/// The paths of an M3U or M3U8 playlist: comments skipped, relative paths
/// from the list's folder, `file:` addresses (VLC's, foobar2000's) as the
/// paths they name; other addresses (`http://`) are left out.
pub fn m3u_paths(text: &str, folder: &Path) -> Vec<PathBuf> {
    text.trim_start_matches('\u{feff}')
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .filter_map(|l| match l.get(..7) {
            Some(scheme) if scheme.eq_ignore_ascii_case("file://") => file_url_path(&l[7..]),
            _ if l.contains("://") => None,
            _ => {
                let p = PathBuf::from(l);
                Some(if p.is_absolute() { p } else { folder.join(p) })
            }
        })
        .map(resolved)
        .collect()
}

/// `path` without its `.` and `..` (`D:\Music\Playlists\..\Ария\x.mp3` is
/// `D:\Music\Ария\x.mp3`): Windows opens either, but the library knows a
/// track, and counts its plays, by the second.
fn resolved(path: PathBuf) -> PathBuf {
    use std::path::Component;
    if path
        .components()
        .any(|c| matches!(c, Component::CurDir | Component::ParentDir))
    {
        std::path::absolute(&path).unwrap_or(path)
    } else {
        path
    }
}

/// The path of a `file:` address after its `file://`: `/D:/Music/a%20b.mp3`
/// or a share's `server/folder/x.mp3`, percent-decoded as UTF-8.
fn file_url_path(rest: &str) -> Option<PathBuf> {
    let mut bytes = Vec::with_capacity(rest.len());
    let mut it = rest.bytes();
    while let Some(b) = it.next() {
        if b == b'%' {
            let hex = [it.next()?, it.next()?];
            bytes.push(u8::from_str_radix(std::str::from_utf8(&hex).ok()?, 16).ok()?);
        } else {
            bytes.push(b);
        }
    }
    let text = String::from_utf8_lossy(&bytes).replace('/', "\\");
    // A local drive can also have an explicit localhost authority.
    if let Some((host, local)) = text.split_once('\\')
        && host.eq_ignore_ascii_case("localhost")
        && matches!(local.as_bytes(), [drive, b':', b'\\', ..] if drive.is_ascii_alphabetic())
    {
        return Some(PathBuf::from(local));
    }
    let path = match text.strip_prefix('\\') {
        // file:///D:/x: a drive.
        Some(local) => PathBuf::from(local),
        // file://server/share/x: a share.
        None => PathBuf::from(format!("\\\\{text}")),
    };
    path.is_absolute().then_some(path)
}

/// The text of a playlist file: UTF-8 (with or without a BOM), else the
/// ANSI code page of Windows, which older players wrote `.m3u` in.
pub fn m3u_text(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_owned(),
        Err(_) => crate::win::from_ansi(bytes),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(names: &[&str]) -> Vec<PathBuf> {
        names.iter().map(PathBuf::from).collect()
    }

    #[test]
    fn a_mix_grows_and_can_be_undone_and_ended() {
        let names = |q: &Queue| -> String { q.entries().iter().map(|e| e.path.to_string_lossy()).collect() };
        for shuffle in [false, true] {
            let mut q = Queue::default();
            q.set_shuffle(shuffle);
            q.replace(paths(&["z"]));
            q.replace(paths(&["a", "b", "c"]));
            q.set_mix(Source::All);
            q.set_current(Some(0));
            q.set_shuffle(shuffle);
            assert_eq!(q.left(), 2);
            // An entry taken out, then more of the mix: taking the removal
            // back keeps what came since.
            q.remove(&[1]);
            q.grow_mix(paths(&["d", "e"]));
            assert_eq!((names(&q).as_str(), q.left()), ("acde", 3));
            assert_eq!(q.grew_at, q.revision);
            q.undo();
            assert_eq!((names(&q).as_str(), q.left()), ("abcde", 4));
            assert_eq!(q.mix(), Some(&Source::All));
            // The list before the mix is none, and is not grown.
            q.undo();
            assert_eq!((names(&q).as_str(), q.mix()), ("z", None));
        }
        // Another list is no mix, taking it back brings the mix again;
        // ended, it is one no more.
        let mut q = Queue::default();
        q.replace(paths(&["a", "b"]));
        q.set_mix(Source::Favorites);
        q.replace(paths(&["x"]));
        assert_eq!(q.mix(), None);
        q.undo();
        assert_eq!(q.mix(), Some(&Source::Favorites));
        q.remove(&[1]);
        q.end_mix();
        q.undo();
        assert_eq!((names(&q).as_str(), q.mix()), ("ab", None));
    }

    #[test]
    fn undo_brings_the_list_back() {
        let names = |q: &Queue| -> Vec<PathBuf> { q.entries().iter().map(|e| e.path.clone()).collect() };
        let mut q = Queue::default();
        // The last run's list: nothing before it.
        q.replace(paths(&["a", "b", "c"]));
        assert!(!q.can_undo());
        q.set_current(Some(1));
        let b = q.entries()[1].id;
        q.place = Some((b, 5000, true));
        // Another list played: the old one, its current entry, the place.
        q.replace(paths(&["x", "y"]));
        q.set_current(Some(0));
        q.place = Some((q.entries()[0].id, 100, true));
        // The same list played again takes no step.
        q.replace(paths(&["x", "y"]));
        assert_eq!(q.undo(), Some(Some((b, 5000, true))));
        assert_eq!(names(&q), paths(&["a", "b", "c"]));
        assert_eq!((q.current(), q.entries()[1].id), (Some(1), b));
        assert!(!q.can_undo());
        assert_eq!(q.undo(), None);
        // A change of the list, "c" playing since: it stays current.
        q.remove(&[0]);
        q.set_current(Some(1));
        q.undo();
        assert_eq!((names(&q), q.current()), (paths(&["a", "b", "c"]), Some(2)));
        // Shuffled, the order of play comes back too.
        q.set_shuffle(true);
        let order = q.play_order();
        q.move_to(&[0], 3);
        q.undo();
        assert_eq!(q.play_order(), order);
        // Shuffled since the change: every entry has a turn.
        q.set_shuffle(false);
        q.clear();
        q.set_shuffle(true);
        q.undo();
        assert_eq!(q.play_order().len(), 3);
        // Files renamed meanwhile.
        q.clear();
        q.moved(&[("a".into(), "z".into())]);
        q.undo();
        assert_eq!(names(&q), paths(&["z", "b", "c"]));
        // Nothing added, or dropped where they were: no step.
        q.clear();
        q.undo();
        let steps = q.past.len();
        q.add(Vec::new());
        q.insert(1, Vec::new(), false);
        for (moved, slot) in [(&[1][..], 1), (&[1], 2), (&[0, 1], 0), (&[1, 2], 3), (&[], 0)] {
            q.move_to(moved, slot);
        }
        assert_eq!((names(&q), q.past.len()), (paths(&["z", "b", "c"]), steps));
        q.move_to(&[0, 2], 1);
        assert_eq!(q.past.len(), steps + 1);
        q.undo();
        // Next in the order of play, though its row stays: a step.
        q.set_shuffle(true);
        q.set_current(Some(0));
        q.move_next(&[1]);
        assert_eq!(q.past.len(), steps + 1);
        q.undo();
        q.set_shuffle(false);
        // No more than so many.
        for _ in 0..MOST_PAST + 5 {
            q.move_to(&[0], 3);
        }
        assert_eq!(q.past.len(), MOST_PAST);
    }

    #[test]
    fn move_next_puts_entries_after_the_current_one() {
        let mut q = Queue::default();
        q.replace(paths(&["a", "b", "c", "d", "e"]));
        q.set_current(Some(1));
        let at = q.move_next(&[4, 3]);
        let names: Vec<_> = q.entries().iter().map(|e| e.path.clone()).collect();
        assert_eq!(names, paths(&["a", "b", "d", "e", "c"]));
        assert_eq!((at, q.current()), (2, Some(1)));
        // Shuffled: "a" comes next in the order of play too.
        q.set_shuffle(true);
        q.move_next(&[0]);
        let next = q.after(q.current()).unwrap();
        assert_eq!(q.entries()[next].path, PathBuf::from("a"));
    }

    #[test]
    fn insert_keeps_the_current_entry_and_the_order_of_play() {
        let mut q = Queue::default();
        q.replace(paths(&["a", "b", "c"]));
        q.set_current(Some(1));
        let at = q.insert(1, paths(&["x", "y"]), false);
        assert_eq!(at, 1);
        let names: Vec<_> = q.entries().iter().map(|e| e.path.clone()).collect();
        assert_eq!(names, paths(&["a", "x", "y", "b", "c"]));
        // "b" is still the current entry, now at 3.
        assert_eq!(q.current(), Some(3));
        assert_eq!(q.after(Some(3)), Some(4));
        // Past the end: at the end.
        assert_eq!(q.insert(99, paths(&["z"]), false), 5);
        // Shuffled, "next" comes right after the current entry.
        q.set_shuffle(true);
        let first = q.insert(0, paths(&["n1", "n2"]), true);
        let cur = q.current();
        let n1 = q.after(cur).unwrap();
        assert_eq!(n1, first);
        assert_eq!(q.after(Some(n1)), Some(first + 1));
    }

    fn queue(n: usize) -> Queue {
        let mut q = Queue::default();
        q.replace((0..n).map(|i| PathBuf::from(format!("{i}.mp3"))).collect());
        q
    }

    #[test]
    fn removing_the_current_entry_names_the_one_after_it() {
        let mut q = queue(10);
        q.set_current(Some(5));
        // The current one and one before it: the old 6 goes on, now 4.
        assert_eq!(q.remove(&[1, 5]), Some(4));
        assert_eq!(q.entries()[4].path, PathBuf::from("6.mp3"));
        assert_eq!(q.current(), None);
        // The current one kept: nothing to go on with.
        q.set_current(Some(2));
        assert_eq!(q.remove(&[0]), None);
        assert_eq!(q.current(), Some(1));
        // The last removed: none after it, or the first with repeat all.
        let mut q = queue(3);
        q.set_current(Some(2));
        assert_eq!(q.remove(&[2]), None);
        q.repeat = Repeat::All;
        q.set_current(Some(1));
        assert_eq!(q.remove(&[1]), Some(0));
    }

    #[test]
    fn the_shuffled_order_stays_through_removes_and_moves() {
        let mut q = queue(12);
        q.set_current(Some(0));
        q.set_shuffle(true);
        let names = |q: &Queue| -> Vec<PathBuf> {
            q.order
                .iter()
                .map(|&i| q.entries()[i].path.clone())
                .collect()
        };
        let before = names(&q);
        let gone = q.entries()[q.order[3]].path.clone();
        let third = q.order[3];
        q.remove(&[third]);
        let mut expected = before.clone();
        expected.retain(|p| *p != gone);
        assert_eq!(names(&q), expected);
        q.move_to(&[0, 1], 8);
        assert_eq!(names(&q), expected);
        assert_eq!(q.order.len(), q.len());
    }

    #[test]
    fn plays_in_order_and_repeats() {
        let mut q = queue(3);
        assert_eq!(q.after(None), Some(0));
        assert_eq!(q.after(Some(1)), Some(2));
        assert_eq!(q.after(Some(2)), None);
        assert_eq!(q.before(Some(0)), Some(0));
        q.repeat = Repeat::All;
        assert_eq!(q.after(Some(2)), Some(0));
        assert_eq!(q.before(Some(0)), Some(2));
        q.repeat = Repeat::One;
        assert_eq!(q.after(Some(1)), Some(1));
    }

    #[test]
    fn shuffle_plays_each_once() {
        let mut q = queue(20);
        q.set_current(Some(5));
        q.set_shuffle(true);
        let mut seen = vec![5];
        let mut at = Some(5);
        while let Some(next) = q.after(at) {
            seen.push(next);
            at = Some(next);
        }
        seen.sort_unstable();
        assert_eq!(seen, (0..20).collect::<Vec<_>>());
    }

    #[test]
    fn ids_follow_entries_through_changes() {
        let mut q = queue(4);
        q.set_current(Some(2));
        let id = q.current_entry().unwrap().id;
        q.remove(&[0]);
        assert_eq!(q.current(), Some(1));
        assert_eq!(q.current_entry().unwrap().id, id);
        let first = q.add(vec!["x.mp3".into(), "1.mp3".into()]);
        assert_eq!(first, 3);
        assert_eq!(q.len(), 5);
        // The same file twice: two entries with ids of their own.
        assert_ne!(q.entries()[0].id, q.entries()[4].id);
        // Moved to the front: "x.mp3" and the current one.
        let at = q.move_to(&[3, 1], 0);
        assert_eq!(at, 0);
        assert_eq!(q.entries()[0].path, PathBuf::from("2.mp3"));
        assert_eq!(q.entries()[1].path, PathBuf::from("x.mp3"));
        assert_eq!(q.current(), Some(0));
    }

    #[test]
    fn m3u8_round_trip() {
        let mut q = Queue::default();
        q.replace(vec![PathBuf::from(r"D:\Music\Ария\01 - Патриот.mp3")]);
        let text = q.m3u8(&|_| Some((301, "Ария - Патриот".into())));
        assert_eq!(
            text,
            "#EXTM3U\r\n#EXTINF:301,Ария - Патриот\r\nD:\\Music\\Ария\\01 - Патриот.mp3\r\n"
        );
        let paths = m3u_paths(&text, Path::new(r"C:\x"));
        assert_eq!(paths, [PathBuf::from(r"D:\Music\Ария\01 - Патриот.mp3")]);
        let relative = m3u_paths(
            "\u{feff}#EXTM3U\nsub\\a.mp3\nhttp://x/y.mp3\n",
            Path::new(r"C:\x"),
        );
        assert_eq!(relative, [PathBuf::from(r"C:\x\sub\a.mp3")]);
        let up = m3u_paths(
            "..\\Ария\\.\\x.mp3\nD:\\a\\..\\b.mp3\n",
            Path::new(r"D:\Music\Playlists"),
        );
        assert_eq!(
            up,
            [
                PathBuf::from(r"D:\Music\Ария\x.mp3"),
                PathBuf::from(r"D:\b.mp3")
            ]
        );
    }

    #[test]
    fn a_playlist_not_in_utf8_is_read_in_the_ansi_code_page() {
        assert_eq!(m3u_text("D:\\Ария.mp3".as_bytes()), "D:\\Ария.mp3");
        assert_eq!(m3u_text(b"a.mp3"), "a.mp3");
        // "Ария" in Windows-1251, where that is the code page.
        if unsafe { windows_sys::Win32::Globalization::GetACP() } == 1251 {
            assert_eq!(m3u_text(b"\xc0\xf0\xe8\xff.mp3"), "Ария.mp3");
        }
    }

    #[test]
    fn multiline_tags_do_not_add_playlist_entries() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/playlists");
        let entries = m3u_paths(include_str!("../../testdata/playlists/mix.m3u8"), &folder);
        assert_eq!(entries.len(), 2);
        assert!(entries.iter().all(|path| path.is_file()));
        let mut q = Queue::default();
        q.replace(entries.clone());
        let text = q.m3u8(&|_| Some((20, "Artist\r\nLive\nSecond take\rMix".into())));
        assert_eq!(text.lines().count(), 5);
        assert_eq!(text.lines().nth(1), Some("#EXTINF:20,Artist Live Second take Mix"));
        assert_eq!(m3u_paths(&text, &folder), entries);
    }

    #[test]
    fn localhost_file_addresses_are_local_drive_paths() {
        let entries = m3u_paths(
            include_str!("../../testdata/playlists/localhost.m3u"),
            Path::new(r"C:\Lists"),
        );
        assert_eq!(entries, paths(&[r"D:\Music\sample tone.wav", r"\\localhost\share\sample tone.wav"]));
    }

    #[test]
    fn file_addresses_are_paths() {
        let paths = m3u_paths(
            "file:///D:/Music/%D0%90%D1%80%D0%B8%D1%8F/01%20-%20x.mp3\nFILE://nas/music/b.flac\nfile:///bad%2",
            Path::new(r"C:\x"),
        );
        assert_eq!(
            paths,
            [
                PathBuf::from(r"D:\Music\Ария\01 - x.mp3"),
                PathBuf::from(r"\\nas\music\b.flac"),
            ]
        );
    }
}
