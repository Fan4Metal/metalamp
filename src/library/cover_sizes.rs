//! What cover each album of the library has: none, or one of so many
//! pixels, for the list of the albums to look for covers of
//! (`ui::cover_queue`). The index knows only whether a track's tag holds a
//! picture, so the pictures themselves are looked at, their headers alone,
//! on threads of their own, a few albums at a time.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, channel};

use super::Library;
use super::covers;
use crate::format::natural_cmp;
use crate::settings::CoverPriority;

/// Albums looked at once: the files lie on one disk, as a rule.
const AT_ONCE: usize = 4;

/// An album as the list has it; it stays as it was when the library is read
/// anew.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Covered {
    pub artist: String,
    pub title: String,
    pub year: u16,
    pub paths: Vec<PathBuf>,
    /// The cover's size in pixels, as the library finds it; none: no cover.
    pub size: Option<(u32, u32)>,
}

impl Covered {
    /// The cover's larger side is less than `side` pixels.
    pub fn is_small(&self, side: u32) -> bool {
        self.size.is_some_and(|(w, h)| w.max(h) < side)
    }
}

/// The albums being looked at; dropped, it stops.
pub struct Look {
    rx: Receiver<Vec<Covered>>,
    done: Arc<AtomicUsize>,
    pub total: usize,
    stop: Arc<AtomicBool>,
}

impl Drop for Look {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Look {
    pub fn start(ctx: &egui::Context, library: &Arc<Library>, priority: CoverPriority) -> Look {
        let (tx, rx) = channel();
        let (done, stop) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicBool::new(false)));
        let total = library.albums.len();
        let (library, ctx) = (Arc::clone(library), ctx.clone());
        let (count, stopped) = (Arc::clone(&done), Arc::clone(&stop));
        let spawned = std::thread::Builder::new().name("cover sizes".into()).spawn(move || {
            let start = std::time::Instant::now();
            let all = look(&library, priority, &count, &stopped);
            log::debug!("cover sizes: {} albums in {:?}", all.len(), start.elapsed());
            let _ = tx.send(all);
            ctx.request_repaint();
        });
        if let Err(e) = spawned {
            log::warn!("cannot start looking at the covers: {e}");
        }
        Look { rx, done, total, stop }
    }

    /// How many albums were looked at so far.
    pub fn done(&self) -> usize {
        self.done.load(Ordering::Relaxed)
    }

    /// All of them, once they were; an empty list when it could not be done.
    pub fn poll(&self) -> Option<Vec<Covered>> {
        use std::sync::mpsc::TryRecvError;
        match self.rx.try_recv() {
            Ok(all) => Some(all),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Vec::new()),
        }
    }
}

/// The library's albums with their covers' sizes, by artist, year and
/// title. An album whose folder cannot be reached (a disk not plugged in)
/// is left out: nothing is known of its cover, nor could one be saved.
fn look(library: &Library, priority: CoverPriority, done: &AtomicUsize, stop: &AtomicBool) -> Vec<Covered> {
    let next = AtomicUsize::new(0);
    let work = || {
        let mut found = Vec::new();
        while !stop.load(Ordering::Relaxed) {
            let Some(album) = library.albums.get(next.fetch_add(1, Ordering::Relaxed)) else {
                break;
            };
            if album.folder.is_dir() {
                found.push(Covered {
                    artist: album.artist.clone(),
                    title: album.title.clone(),
                    year: album.year,
                    paths: album
                        .tracks
                        .iter()
                        .map(|&t| library.tracks[t as usize].path.clone())
                        .collect(),
                    size: covers::size_of(library, album, priority),
                });
            }
            done.fetch_add(1, Ordering::Relaxed);
        }
        found
    };
    let mut all: Vec<Covered> = std::thread::scope(|scope| {
        let threads: Vec<_> = (0..AT_ONCE).map(|_| scope.spawn(work)).collect();
        threads.into_iter().flat_map(|t| t.join().unwrap_or_default()).collect()
    });
    all.sort_by(|a, b| {
        natural_cmp(&a.artist, &b.artist)
            .then(a.year.cmp(&b.year))
            .then_with(|| natural_cmp(&a.title, &b.title))
    });
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::Track;

    #[test]
    fn albums_and_the_sizes_of_their_covers() {
        let dir = std::env::temp_dir().join(format!("metalamp-cover-sizes-{}", std::process::id()));
        let mut tracks = Vec::new();
        for (album, side) in [("Large", Some(700)), ("None", None), ("Small", Some(200)), ("Broken", Some(0))] {
            let folder = dir.join(album);
            std::fs::create_dir_all(&folder).unwrap();
            match side {
                Some(0) => std::fs::write(folder.join("cover.jpg"), b"not a picture").unwrap(),
                Some(side) => image::RgbImage::new(side, side / 2).save(folder.join("cover.jpg")).unwrap(),
                None => {}
            }
            tracks.push(Track {
                path: folder.join("1.mp3"),
                artist: "Someone".into(),
                album: album.into(),
                ..Default::default()
            });
        }
        // On a disk that is not there.
        tracks.push(Track {
            path: dir.join("Gone").join("1.mp3"),
            artist: "Someone".into(),
            album: "Gone".into(),
            ..Default::default()
        });
        let library = Library::new(tracks);
        let done = AtomicUsize::new(0);
        let all = look(&library, CoverPriority::Tags, &done, &AtomicBool::new(false));
        std::fs::remove_dir_all(&dir).unwrap();
        let found: Vec<_> = all.iter().map(|a| (a.title.as_str(), a.size)).collect();
        assert_eq!(
            found,
            [
                ("Broken", None),
                ("Large", Some((700, 350))),
                ("None", None),
                ("Small", Some((200, 100))),
            ]
        );
        assert_eq!(done.into_inner(), 5);
        assert!(all[3].is_small(500) && !all[1].is_small(500) && !all[1].is_small(700));
        assert!(!all[2].is_small(500), "none is not a small one");
        assert_eq!(all[2].paths, [dir.join("None").join("1.mp3")]);
    }
}
