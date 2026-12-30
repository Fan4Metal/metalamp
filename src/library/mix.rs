//! A mix: a playlist the program picks from a part of the library (a
//! family of genres, a genre, an artist, a decade, a year, the favourite
//! albums, all of it) and goes on adding to while it plays (`Source`, `pick`; `player::Queue::mix` keeps
//! which one the list is, `App::follow_mix` tops it up).
//!
//! What is picked: tracks rated high, of favourite albums and played
//! before come oftener, those heard in the last days seldom, one star
//! never; every fourth track is one not heard yet; an artist waits for
//! `ARTIST_REST` tracks of others, an album for `ALBUM_REST`; an artist of
//! many albums does not take the mix over; the intros of albums, under a
//! minute, are left out. In an artist's mix it is their albums that take
//! turns (`Rests`). Where the part is too small for a rule, the rule
//! gives way, never the mix.

use std::collections::HashSet;
use std::path::PathBuf;

use crate::library::genres::{Family, Genres};
use crate::library::stats::{Stat, Stats};
use crate::library::{Library, TrackId};

/// The part of the library a mix is of.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    All,
    /// The starred albums.
    Favorites,
    Family(Family),
    /// A genre: its name as shown.
    Genre(String),
    /// An artist as the artists' column has them (the albums' artist): the
    /// name, empty where none is known.
    Artist(String),
    /// The albums of ten years, by the first, and of one; 0: of none known.
    Decade(u16),
    Year(u16),
}

impl Source {
    /// Its name for the reader.
    pub fn name(&self) -> String {
        match self {
            Source::All => tr!("the whole library", "вся библиотека").to_owned(),
            Source::Favorites => tr!("favourites", "избранное").to_owned(),
            Source::Family(f) => f.name().to_owned(),
            Source::Genre(g) => g.clone(),
            Source::Artist(a) if a.is_empty() => crate::library::unknown_artist().to_owned(),
            Source::Artist(a) => a.clone(),
            Source::Decade(d) => crate::ui::years::decade_name(*d),
            Source::Year(y) => crate::ui::years::year_name(*y),
        }
    }

    /// Whether the track is of it.
    fn holds(&self, library: &Library, genres: &Genres, starred: &HashSet<&str>, t: TrackId) -> bool {
        match self {
            Source::All => true,
            Source::Favorites => is_starred(library, starred, t),
            Source::Family(f) => genres
                .of_track(t)
                .iter()
                .any(|&g| genres.list[usize::from(g)].family == *f),
            Source::Genre(name) => {
                let key = name.to_lowercase();
                genres
                    .of_track(t)
                    .iter()
                    .any(|&g| genres.list[usize::from(g)].key == key)
            }
            Source::Artist(name) => library
                .album_of
                .get(t as usize)
                .is_some_and(|&a| library.albums[a as usize].artist.to_lowercase() == name.to_lowercase()),
            Source::Decade(d) => library.year_of(t) / 10 * 10 == *d,
            Source::Year(y) => library.year_of(t) == *y,
        }
    }
}

fn is_starred(library: &Library, starred: &HashSet<&str>, t: TrackId) -> bool {
    library
        .album_of
        .get(t as usize)
        .is_some_and(|&a| starred.contains(library.albums[a as usize].key.as_str()))
}

/// The tracks of others between two of one artist, and of one album.
const ARTIST_REST: usize = 4;
const ALBUM_REST: usize = 12;
/// The least length of a track of a mix.
const SHORTEST_MS: u32 = 60_000;
/// Every so many tracks, one never heard.
const UNHEARD_EVERY: usize = 4;

const DAY: u64 = 86_400;

/// How often a track comes, by what is known of it: 1 for one of which
/// nothing is, 0 never.
fn liking(stat: &Stat, starred: bool, now: u64) -> f64 {
    let rated = match stat.rating {
        0 => 1.0,
        1 => return 0.0,
        2 => 0.4,
        3 => 1.3,
        4 => 2.2,
        _ => 3.2,
    };
    let album = if starred { 1.6 } else { 1.0 };
    let played = 1.0 + f64::from(stat.plays.min(5)) * 0.1;
    let rest = if stat.plays == 0 {
        1.0
    } else {
        match now.saturating_sub(stat.last) / DAY {
            0 => 0.03,
            1..=6 => 0.2,
            7..=29 => 0.6,
            30..=179 => 1.0,
            _ => 1.5,
        }
    };
    rated * album * played * rest
}

/// What `pick` goes by.
pub struct From<'a> {
    pub library: &'a Library,
    pub genres: &'a Genres,
    pub stats: &'a Stats,
    /// The favourite albums' keys.
    pub starred: HashSet<&'a str>,
    /// The playlist as it is, whose tracks do not come again.
    pub list: Vec<PathBuf>,
    /// Unix seconds.
    pub now: u64,
}

/// A track that may be picked.
struct Candidate {
    track: TrackId,
    artist: String,
    album: u32,
    weight: f64,
    unheard: bool,
}

/// How many tracks of others come between two of an artist, and of an album.
struct Rests {
    artist: usize,
    album: usize,
}

impl Rests {
    /// An artist's mix has no others to wait for: the artist's rest goes
    /// (guests make a few of the tracks another artist's, "X feat. Y"; were
    /// the rest kept, those would come first), and the albums take turns,
    /// each after half of the others. A compilation's artists ("Various
    /// Artists"), none with half of the tracks, wait as in any mix.
    fn of(source: &Source, candidates: &[Candidate], of_artist: &std::collections::HashMap<String, f64>) -> Rests {
        if !matches!(source, Source::Artist(_)) {
            return Rests { artist: ARTIST_REST, album: ALBUM_REST };
        }
        let most = of_artist.values().copied().fold(0.0, f64::max);
        let one = most * 2.0 >= candidates.len() as f64;
        let albums: HashSet<u32> = candidates.iter().map(|c| c.album).collect();
        Rests {
            artist: if one { 0 } else { ARTIST_REST },
            album: ALBUM_REST.min(albums.len() / 2),
        }
    }
}

/// `n` tracks for a mix of `source`, in their order; fewer (or none) when
/// it has no more.
pub fn pick(source: &Source, from: &From, n: usize, random: &mut Random) -> Vec<TrackId> {
    let library = from.library;
    let artist_of = |t: TrackId| {
        let track = &library.tracks[t as usize];
        track.artist.trim().to_lowercase()
    };
    let all: Vec<TrackId> = (0..library.tracks.len() as TrackId)
        .filter(|&t| source.holds(library, from.genres, &from.starred, t))
        .collect();
    let long: Vec<TrackId> = all
        .iter()
        .copied()
        .filter(|&t| library.tracks[t as usize].duration_ms >= SHORTEST_MS)
        .collect();
    let all = if long.is_empty() { all } else { long };

    // The list's tracks do not come again, while there are others; then
    // the later half of the part's size at most is kept away.
    let listed: Vec<TrackId> = from
        .list
        .iter()
        .filter_map(|p| library.by_path.get(p).copied())
        .collect();
    let used: HashSet<TrackId> = listed.iter().copied().collect();
    let fresh = all.iter().filter(|t| !used.contains(t)).count();
    let used = if fresh >= n {
        used
    } else {
        // A single track is not repeated for ever.
        listed.iter().rev().take((all.len() / 2).max(1)).copied().collect()
    };

    let mut candidates: Vec<Candidate> = all
        .into_iter()
        .filter(|t| !used.contains(t))
        .map(|t| {
            let stat = from.stats.get(&library.tracks[t as usize].path);
            Candidate {
                track: t,
                artist: artist_of(t),
                album: library.album_of.get(t as usize).copied().unwrap_or(u32::MAX),
                weight: liking(&stat, is_starred(library, &from.starred, t), from.now),
                unheard: stat.plays == 0,
            }
        })
        .filter(|c| c.weight > 0.0)
        .collect();
    // An artist of nine albums comes three times as often as one of one,
    // not nine.
    let mut of_artist: std::collections::HashMap<String, f64> = std::collections::HashMap::new();
    for c in &candidates {
        *of_artist.entry(c.artist.clone()).or_default() += 1.0;
    }
    let rests = Rests::of(source, &candidates, &of_artist);
    if rests.artist > 0 {
        for c in &mut candidates {
            c.weight /= of_artist[&c.artist].sqrt();
        }
    }

    // The artists and albums of the list's end, then of those picked.
    let tail = &listed[listed.len().saturating_sub(ALBUM_REST)..];
    let mut artists: Vec<String> = tail.iter().map(|&t| artist_of(t)).collect();
    let mut albums: Vec<u32> = tail
        .iter()
        .map(|&t| library.album_of.get(t as usize).copied().unwrap_or(u32::MAX))
        .collect();
    let mut out = Vec::with_capacity(n);
    while out.len() < n && !candidates.is_empty() {
        let recent = |list: usize, rest: usize| list.saturating_sub(rest);
        let near_artists = &artists[recent(artists.len(), rests.artist)..];
        let near_albums = &albums[recent(albums.len(), rests.album)..];
        let new = (listed.len() + out.len()) % UNHEARD_EVERY == UNHEARD_EVERY - 1;
        let artist_ok = |c: &Candidate| !near_artists.contains(&c.artist);
        let album_ok = |c: &Candidate| !near_albums.contains(&c.album);
        // The rules one by one given up until something fits.
        let rules: [&dyn Fn(&Candidate) -> bool; 5] = [
            &|c| artist_ok(c) && album_ok(c) && (!new || c.unheard),
            &|c| artist_ok(c) && album_ok(c),
            &|c| artist_ok(c),
            &|c| near_artists.last() != Some(&c.artist),
            &|_| true,
        ];
        let Some(i) = rules.iter().find_map(|rule| draw(&candidates, rule, random)) else {
            break;
        };
        let c = candidates.swap_remove(i);
        artists.push(c.artist);
        albums.push(c.album);
        out.push(c.track);
    }
    out
}

/// One of the candidates `rule` lets, by their weights.
fn draw(candidates: &[Candidate], rule: &dyn Fn(&Candidate) -> bool, random: &mut Random) -> Option<usize> {
    let fits: Vec<usize> = (0..candidates.len()).filter(|&i| rule(&candidates[i])).collect();
    let sum: f64 = fits.iter().map(|&i| candidates[i].weight).sum();
    let mut at = random.next() * sum;
    for &i in &fits {
        at -= candidates[i].weight;
        if at < 0.0 {
            return Some(i);
        }
    }
    fits.last().copied()
}

/// What a mix like `track` is of: its genre, when that has enough to
/// choose from, else its family; none for a track without a genre.
pub fn like(library: &Library, genres: &Genres, track: TrackId) -> Option<Source> {
    /// The artists a genre's mix needs, not to be one album over and over.
    const ENOUGH: usize = 6;
    let genre = &genres.list[usize::from(*genres.of_track(track).first()?)];
    if genre.family == Family::Unnamed {
        return None;
    }
    let source = Source::Genre(genre.name.clone());
    let starred = HashSet::new();
    let artists: HashSet<String> = (0..library.tracks.len() as TrackId)
        .filter(|&t| source.holds(library, genres, &starred, t))
        .map(|t| library.tracks[t as usize].artist.to_lowercase())
        .collect();
    Some(if artists.len() >= ENOUGH || genre.family == Family::Other {
        source
    } else {
        Source::Family(genre.family)
    })
}

/// Random numbers (xorshift64*).
pub struct Random(u64);

impl Random {
    pub fn new(seed: u64) -> Random {
        Random(seed | 1)
    }

    /// Seeded by the clock.
    pub fn now() -> Random {
        Random::new(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0x9e37_79b9_7f4a_7c15, |d| d.as_nanos() as u64),
        )
    }

    /// From 0 up to 1.
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        (self.0.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 11) as f64 / (1u64 << 53) as f64
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::Track;
    use crate::library::genres::Own;
    use std::path::Path;

    /// `artists` of metal with two albums of eight tracks each (and an
    /// intro), and one of rock.
    fn lib(artists: usize) -> Library {
        let mut tracks = Vec::new();
        for a in 0..artists {
            for album in 0..2 {
                for n in 0..9u16 {
                    tracks.push(Track {
                        path: format!("{a}/{album}/{n}.mp3").into(),
                        artist: format!("Artist {a}"),
                        album: format!("Album {a} {album}"),
                        track: n + 1,
                        genre: if a == 0 { "Rock" } else { "Power Metal" }.into(),
                        duration_ms: if n == 0 { 40_000 } else { 240_000 },
                        ..Track::default()
                    });
                }
            }
        }
        Library::new(tracks)
    }

    fn from<'a>(library: &'a Library, genres: &'a Genres, stats: &'a Stats) -> From<'a> {
        From {
            library,
            genres,
            stats,
            starred: HashSet::new(),
            list: Vec::new(),
            now: 1_000 * DAY,
        }
    }

    #[test]
    fn of_its_part_and_no_artist_again_too_soon() {
        let library = lib(12);
        let genres = Genres::of(&library, &Own::new());
        let stats = Stats::default();
        let metal = Source::Family(Family::Metal);
        for seed in 1..40 {
            let mut f = from(&library, &genres, &stats);
            let mut random = Random::new(seed);
            // Topped up twice, as a list that plays on.
            for _ in 0..3 {
                for t in pick(&metal, &f, 15, &mut random) {
                    f.list.push(library.tracks[t as usize].path.clone());
                }
            }
            assert_eq!(f.list.len(), 45);
            assert_eq!(f.list.iter().collect::<HashSet<_>>().len(), 45);
            let of = |p: &PathBuf| &library.tracks[library.by_path[p] as usize];
            assert!(f.list.iter().all(|p| of(p).genre == "Power Metal" && of(p).duration_ms > SHORTEST_MS));
            for near in f.list.windows(ARTIST_REST + 1) {
                let artists: HashSet<&str> = near.iter().map(|p| of(p).artist.as_str()).collect();
                assert_eq!(artists.len(), near.len());
            }
        }
    }

    #[test]
    fn a_small_part_goes_on_all_the_same() {
        let library = lib(2);
        let genres = Genres::of(&library, &Own::new());
        let stats = Stats::default();
        let rock = Source::Genre("rock".into());
        let mut f = from(&library, &genres, &stats);
        let mut random = Random::new(7);
        for _ in 0..20 {
            let more = pick(&rock, &f, 5, &mut random);
            assert_eq!(more.len(), 5);
            let paths = more.iter().map(|&t| library.tracks[t as usize].path.clone());
            f.list.extend(paths);
        }
        // Sixteen tracks: none again before a few others.
        for near in f.list.windows(5) {
            assert_eq!(near.iter().collect::<HashSet<_>>().len(), 5);
        }
        assert!(pick(&Source::Family(Family::Jazz), &f, 5, &mut random).is_empty());
    }

    #[test]
    fn an_artists_albums_take_turns_and_guests_do_not_come_first() {
        let mut tracks = Vec::new();
        for album in 0..6 {
            for n in 0..10u16 {
                tracks.push(Track {
                    path: format!("a/{album}/{n}.mp3").into(),
                    artist: if n == 9 { format!("Kamelot feat. {album}") } else { "Kamelot".into() },
                    album_artist: "Kamelot".into(),
                    album: format!("Album {album}"),
                    track: n + 1,
                    duration_ms: 240_000,
                    ..Track::default()
                });
            }
        }
        for name in ["Epica", ""] {
            tracks.push(Track {
                path: format!("b/{name}/1.mp3").into(),
                artist: name.into(),
                album: "One".into(),
                duration_ms: 240_000,
                ..Track::default()
            });
        }
        let library = Library::new(tracks);
        let genres = Genres::of(&library, &Own::new());
        let mut stats = Stats::default();
        // Two albums not heard yet.
        for album in 0..4 {
            for n in 0..10 {
                stats.played(&PathBuf::from(format!("a/{album}/{n}.mp3")), 900 * DAY);
            }
        }
        let track = |p: &PathBuf| &library.tracks[library.by_path[p] as usize];
        let mut guests = 0;
        for seed in 1..40 {
            let mut f = from(&library, &genres, &stats);
            let mut random = Random::new(seed);
            for _ in 0..2 {
                // Whatever the name's case.
                for t in pick(&Source::Artist("kamelot".into()), &f, 10, &mut random) {
                    f.list.push(library.tracks[t as usize].path.clone());
                }
            }
            assert_eq!(f.list.iter().collect::<HashSet<_>>().len(), 20);
            assert!(f.list.iter().all(|p| track(p).album_artist == "Kamelot"));
            for near in f.list.windows(3) {
                let albums: HashSet<&str> = near.iter().map(|p| track(p).album.as_str()).collect();
                assert_eq!(albums.len(), 3);
            }
            guests += f.list.iter().filter(|p| track(p).artist != "Kamelot").count();
        }
        // A tenth of the tracks, about a tenth of the mixes.
        assert!((30..150).contains(&guests), "{guests}");

        // A single track comes once.
        let mut f = from(&library, &genres, &stats);
        let epica = Source::Artist("Epica".into());
        let only = pick(&epica, &f, 20, &mut Random::new(5));
        assert_eq!(only.len(), 1);
        f.list.push(library.tracks[only[0] as usize].path.clone());
        assert!(pick(&epica, &f, 10, &mut Random::new(5)).is_empty());
        assert_eq!(Source::Artist(String::new()).name(), crate::library::unknown_artist());
    }

    #[test]
    fn liked_oftener_one_star_never_the_last_days_seldom() {
        let library = lib(12);
        let genres = Genres::of(&library, &Own::new());
        let mut stats = Stats::default();
        let path = |a: usize, n: usize| PathBuf::from(format!("{a}/0/{n}.mp3"));
        stats.rate(&[path(1, 1)], 5);
        stats.rate(&[path(1, 2)], 1);
        stats.played(&path(1, 3), 1_000 * DAY - 60);
        let f = from(&library, &genres, &stats);
        let mut came = std::collections::HashMap::new();
        let mut random = Random::new(3);
        for _ in 0..3_000 {
            for t in pick(&Source::Genre("Power Metal".into()), &f, 10, &mut random) {
                *came.entry(library.tracks[t as usize].path.clone()).or_insert(0) += 1;
            }
        }
        let of = |p: &Path| came.get(p).copied().unwrap_or(0);
        let plain = of(&path(1, 4));
        assert!(of(&path(1, 1)) > plain * 2, "{} {plain}", of(&path(1, 1)));
        assert_eq!(of(&path(1, 2)), 0);
        assert!(of(&path(1, 3)) * 5 < plain);
    }

    #[test]
    fn like_a_track_is_its_genre_or_its_family() {
        let library = lib(12);
        let genres = Genres::of(&library, &Own::new());
        let of = |p: &str| like(&library, &genres, library.by_path[Path::new(p)]);
        assert_eq!(of("3/0/1.mp3"), Some(Source::Genre("Power Metal".into())));
        // One artist of rock: the family.
        assert_eq!(of("0/0/1.mp3"), Some(Source::Family(Family::Rock)));
        assert_eq!(Source::Family(Family::Rock).name(), Family::Rock.name());
    }

    /// `METALAMP_DATA=<a copy of the settings' folder> METALAMP_MIX=metal
    /// cargo test a_real_librarys_mix -- --ignored --nocapture`
    #[test]
    #[ignore = "needs a copy of the settings' folder"]
    fn a_real_librarys_mix() {
        std::env::var("METALAMP_DATA").expect("METALAMP_DATA=<a copy of the settings' folder>");
        let library = Library::new(crate::library::index::load().tracks);
        let start = std::time::Instant::now();
        let genres = Genres::of(&library, &Own::new());
        println!("genres in {:?}", start.elapsed());
        let (stats, favorites) = (Stats::load(), crate::library::favorites::Favorites::load());
        let mut f = from(&library, &genres, &stats);
        f.starred = favorites.keys().collect();
        f.now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
        let mut random = Random::now();
        for source in [Source::Family(Family::Metal), Source::Family(Family::Electronic), Source::Favorites] {
            f.list.clear();
            println!("== {source:?}");
            for n in [20, 10, 10] {
                let start = std::time::Instant::now();
                let more = pick(&source, &f, n, &mut random);
                println!("-- {} in {:?}", more.len(), start.elapsed());
                for t in more {
                    let track = &library.tracks[t as usize];
                    let stat = stats.get(&track.path);
                    println!("{} – {} [{}] plays {} rated {}", track.artist, track.title, track.genre, stat.plays, stat.rating);
                    f.list.push(track.path.clone());
                }
            }
        }
    }

    #[test]
    fn a_source_is_kept_in_the_settings() {
        for s in [Source::All, Source::Favorites, Source::Family(Family::Metal), Source::Genre("Рок".into()), Source::Artist("Ария".into())] {
            let text = serde_json::to_string(&s).unwrap();
            assert_eq!(serde_json::from_str::<Source>(&text).unwrap(), s, "{text}");
        }
    }
}
