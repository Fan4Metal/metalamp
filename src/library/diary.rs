//! The listening over a year, worked out of the log of the plays
//! (`crate::library::history`) for the statistics window: what each day, hour, day
//! of the week and month had, the album of each month, and what was heard
//! most. Like `summary`, nothing here depends on the language.

use std::collections::HashMap;

use super::summary::{civil, days_of};
use super::{AlbumId, Library, TrackId};
use crate::library::history::Play;

/// The time looked at.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Period {
    /// This month and the eleven before it.
    #[default]
    Last,
    Year(i32),
}

impl Period {
    /// Its first and last day (since 1970-01-01), `today` being that day.
    fn days(self, today: i64) -> (i64, i64) {
        match self {
            Period::Last => {
                let (y, m, _) = civil(today);
                let from = y * 12 + m as i32 - 1 - 11;
                (first_of(from), first_of(from + 12) - 1)
            }
            Period::Year(y) => (days_of(y, 1, 1), days_of(y, 12, 31)),
        }
    }
}

/// The first day of a month (`year * 12 + month - 1`).
fn first_of(month: i32) -> i64 {
    days_of(month.div_euclid(12), month.rem_euclid(12) as u32 + 1, 1)
}

/// The day of the week, 0 Monday.
pub fn weekday(day: i64) -> usize {
    // 1970-01-01 was a Thursday.
    (day + 3).rem_euclid(7) as usize
}

/// What was heard most of its kind.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Most {
    pub title: String,
    /// Empty for an artist.
    pub artist: String,
    pub plays: u32,
    /// Its album in the library, if it is there (an artist's heard most).
    pub album: Option<AlbumId>,
    /// A track's own place there.
    pub track: Option<TrackId>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Day {
    pub plays: u32,
    /// The lengths of what was played.
    pub ms: u64,
    /// The album heard most.
    pub album: Option<Most>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Month {
    /// `year * 12 + month - 1`.
    pub month: i32,
    pub plays: u32,
    pub ms: u64,
    pub album: Option<Most>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Diary {
    /// The years that have plays, the earliest first.
    pub years: Vec<i32>,
    /// The day of the first play in the log, whatever the period.
    pub since: Option<i64>,
    pub today: i64,
    /// The period's first day; `days` holds each from it to the last one,
    /// those to come too.
    pub first: i64,
    pub days: Vec<Day>,
    /// Plays by hour, and by day of the week from Monday.
    pub hours: [u32; 24],
    pub weekdays: [u32; 7],
    /// Each month of the period.
    pub months: Vec<Month>,
    pub plays: u32,
    pub ms: u64,
    /// Days with music, and the most of them in a row.
    pub active: u32,
    pub streak: u32,
    pub artist: Option<Most>,
    pub album: Option<Most>,
    pub track: Option<Most>,
}

/// What an album or an artist is counted by: the library's own, else the
/// names the log kept.
#[derive(Clone, PartialEq, Eq, Hash)]
enum Key {
    Album(AlbumId),
    Track(TrackId),
    Names(String),
}

/// A count under way: the plays, their time, the last one's time.
#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
struct Count {
    plays: u32,
    ms: u64,
    last: u64,
}

impl Count {
    fn add(&mut self, p: &Play) {
        self.plays += 1;
        self.ms += u64::from(p.ms);
        self.last = self.last.max(p.at);
    }
}

/// The key counted most (of a tie the longer heard, then the later), with
/// a play of its.
struct Tally<'a>(HashMap<Key, (Count, &'a Play)>);

impl<'a> Tally<'a> {
    fn new() -> Tally<'a> {
        Tally(HashMap::new())
    }

    fn add(&mut self, key: Key, p: &'a Play) {
        self.0.entry(key).or_insert((Count::default(), p)).0.add(p);
    }

    fn most(&self) -> Option<(&Key, u32, &'a Play)> {
        self.0
            .iter()
            .max_by_key(|(_, (count, p))| (*count, &p.path))
            .map(|(key, (count, p))| (key, count.plays, *p))
    }
}

fn lower(parts: [&str; 2]) -> Key {
    Key::Names(format!(
        "{}\u{1}{}",
        parts[0].trim().to_lowercase(),
        parts[1].trim().to_lowercase()
    ))
}

/// The album counted most of `tally`.
fn top_album(library: &Library, tally: &Tally<'_>) -> Option<Most> {
    let (key, plays, p) = tally.most()?;
    Some(match key {
        Key::Album(id) => {
            let a = &library.albums[*id as usize];
            Most {
                title: a.title.clone(),
                artist: a.artist.clone(),
                plays,
                album: Some(*id),
                track: None,
            }
        }
        _ => Most {
            title: p.album.clone(),
            artist: p.album_artist.clone(),
            plays,
            album: None,
            track: None,
        },
    })
}

impl Diary {
    /// The listening of `period` in `plays`, on the day `today`.
    pub fn of(library: &Library, plays: &[Play], period: Period, today: i64) -> Diary {
        let (first, last) = period.days(today);
        let mut d = Diary {
            today,
            first,
            since: plays.iter().map(Play::day).min(),
            days: vec![Day::default(); (last - first + 1).max(0) as usize],
            ..Diary::default()
        };
        d.years = plays.iter().map(|p| civil(p.day()).0).collect();
        d.years.sort_unstable();
        d.years.dedup();

        // A file moved outside the program is known by its names.
        let mut by_names: Option<HashMap<(Key, String), TrackId>> = None;
        let mut track_of = |p: &Play| -> Option<TrackId> {
            if let Some(id) = library.track_at(&p.path) {
                return Some(id);
            }
            if p.title.trim().is_empty() {
                return None;
            }
            by_names
                .get_or_insert_with(|| {
                    let mut names = HashMap::with_capacity(library.tracks.len());
                    for (i, t) in library.tracks.iter().enumerate() {
                        names
                            .entry((lower([&t.artist, &t.album]), t.title.trim().to_lowercase()))
                            .or_insert(i as TrackId);
                    }
                    names
                })
                .get(&(lower([&p.artist, &p.album]), p.title.trim().to_lowercase()))
                .copied()
        };

        let from_month = {
            let (y, m, _) = civil(first);
            y * 12 + m as i32 - 1
        };
        let mut day_albums: HashMap<i64, Tally<'_>> = HashMap::new();
        let mut months: Vec<(Count, Tally<'_>)> = (0..12).map(|_| (Count::default(), Tally::new())).collect();
        let (mut albums, mut artists, mut tracks) = (Tally::new(), Tally::new(), Tally::new());
        for p in plays {
            let day = p.day();
            if !(first..=last).contains(&day) {
                continue;
            }
            let track = track_of(p);
            let album = track.and_then(|t| library.album_of.get(t as usize)).copied();
            // The file's name stands for a title not known.
            let named = if p.title.trim().is_empty() {
                p.path.to_string_lossy()
            } else {
                p.title.as_str().into()
            };
            let album_key = album.map_or_else(|| lower([&p.album_artist, &p.album]), Key::Album);
            let artist = album.map_or(p.album_artist.as_str(), |a| {
                library.albums[a as usize].artist.as_str()
            });

            d.plays += 1;
            d.ms += u64::from(p.ms);
            d.hours[p.hour()] += 1;
            d.weekdays[weekday(day)] += 1;
            let of_day = &mut d.days[(day - first) as usize];
            of_day.plays += 1;
            of_day.ms += u64::from(p.ms);
            let (y, m, _) = civil(day);
            let month = &mut months[(y * 12 + m as i32 - 1 - from_month) as usize];
            month.0.add(p);
            // A play of no known album is of none.
            if album.is_some() || !p.album.trim().is_empty() {
                month.1.add(album_key.clone(), p);
                day_albums.entry(day).or_insert_with(Tally::new).add(album_key.clone(), p);
                albums.add(album_key, p);
            }
            if !artist.trim().is_empty() {
                artists.add(lower([artist, ""]), p);
            }
            tracks.add(
                track.map_or_else(|| lower([&p.artist, &named]), Key::Track),
                p,
            );
        }

        for (day, tally) in &day_albums {
            d.days[(day - first) as usize].album = top_album(library, tally);
        }
        d.months = months
            .iter()
            .enumerate()
            .map(|(i, (count, tally))| Month {
                month: from_month + i as i32,
                plays: count.plays,
                ms: count.ms,
                album: top_album(library, tally),
            })
            .collect();

        let mut run = 0;
        for day in &d.days {
            run = if day.plays > 0 { run + 1 } else { 0 };
            d.active += u32::from(day.plays > 0);
            d.streak = d.streak.max(run);
        }

        d.album = top_album(library, &albums);
        d.artist = artists.most().map(|(key, plays, p)| {
            // The album of theirs heard most stands for them.
            let of_theirs = |id: AlbumId| lower([&library.albums[id as usize].artist, ""]) == *key;
            let album = albums
                .0
                .iter()
                .filter_map(|(k, (count, _))| match k {
                    Key::Album(id) if of_theirs(*id) => Some((*count, *id)),
                    _ => None,
                })
                .max()
                .map(|(_, id)| id);
            Most {
                title: album.map_or_else(
                    || p.album_artist.clone(),
                    |a| library.albums[a as usize].artist.clone(),
                ),
                artist: String::new(),
                plays,
                album,
                track: None,
            }
        });
        d.track = tracks.most().map(|(key, plays, p)| {
            let known = match key {
                Key::Track(id) => Some(*id),
                _ => None,
            };
            let (title, artist) = match known {
                Some(id) => {
                    let t = &library.tracks[id as usize];
                    (&t.title, &t.artist)
                }
                None => (&p.title, &p.artist),
            };
            Most {
                title: if title.trim().is_empty() {
                    p.path
                        .file_stem()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default()
                } else {
                    title.clone()
                },
                artist: artist.clone(),
                plays,
                album: known.and_then(|t| library.album_of.get(t as usize)).copied(),
                track: known,
            }
        });
        d
    }

    /// The periods to choose from, the earliest first: each year with
    /// plays, and the last twelve months, which alone stand for all of them
    /// while the log is of one year.
    pub fn periods(&self) -> Vec<Period> {
        let years: &[i32] = if self.years.len() > 1 { &self.years } else { &[] };
        years
            .iter()
            .map(|&y| Period::Year(y))
            .chain([Period::Last])
            .collect()
    }

    /// The day heard most.
    pub fn busiest(&self) -> Option<(i64, &Day)> {
        self.days
            .iter()
            .enumerate()
            .filter(|(_, d)| d.plays > 0)
            .max_by_key(|(i, d)| (d.plays, d.ms, std::cmp::Reverse(*i)))
            .map(|(i, d)| (self.first + i as i64, d))
    }

    /// The days of the period there could be plays on: from the log's
    /// first to today.
    pub fn counted_days(&self) -> u32 {
        let last = self.today.min(self.first + self.days.len() as i64 - 1);
        let first = self.first.max(self.since.unwrap_or(self.today));
        (last - first + 1).max(0) as u32
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::Track;
    use std::path::PathBuf;

    fn library() -> Library {
        let track = |file: &str, artist: &str, album: &str, title: &str| Track {
            path: PathBuf::from(format!(r"Z:\{file}.mp3")),
            artist: artist.into(),
            album: album.into(),
            title: title.into(),
            duration_ms: 60_000,
            ..Track::default()
        };
        Library::new(vec![
            track("a1", "A", "One", "First"),
            track("a2", "A", "One", "Second"),
            track("b1", "B", "Two", "Third"),
        ])
    }

    /// A play of `file` on a day at an hour, two hours ahead of UTC.
    fn play(file: &str, (y, m, d): (i32, u32, u32), hour: u64) -> Play {
        Play {
            at: (days_of(y, m, d) as u64) * 86_400 + hour * 3600 - 2 * 3600,
            zone: 120,
            ms: 60_000,
            path: PathBuf::from(format!(r"Z:\{file}.mp3")),
            ..Play::default()
        }
    }

    #[test]
    fn a_period_is_twelve_whole_months() {
        let today = days_of(2027, 2, 14);
        assert_eq!(Period::Last.days(today), (days_of(2026, 3, 1), days_of(2027, 2, 28)));
        assert_eq!(Period::Year(2024).days(today), (days_of(2024, 1, 1), days_of(2024, 12, 31)));
        // 2026-12-28 is a Monday.
        assert_eq!(weekday(days_of(2026, 12, 28)), 0);
        assert_eq!(weekday(days_of(1969, 12, 31)), 2);
    }

    #[test]
    fn a_year_is_told_from_its_plays() {
        let library = library();
        let gone = Play {
            title: "Gone".into(),
            artist: "C".into(),
            album_artist: "C".into(),
            album: "Three".into(),
            ..play("gone", (2026, 11, 30), 23)
        };
        // Moved outside the program: known by its names.
        let moved = Play {
            title: "second".into(),
            artist: "a".into(),
            album: "ONE".into(),
            ..play("elsewhere", (2026, 12, 2), 9)
        };
        let plays = [
            play("a1", (2025, 6, 1), 12),
            gone,
            play("a1", (2026, 12, 1), 9),
            moved,
            play("b1", (2026, 12, 3), 0),
            play("b1", (2026, 12, 5), 21),
            play("a2", (2026, 12, 5), 21),
        ];
        let today = days_of(2026, 12, 28);
        let d = Diary::of(&library, &plays, Period::Last, today);
        assert_eq!(d.years, [2025, 2026]);
        assert_eq!(d.periods(), [Period::Year(2025), Period::Year(2026), Period::Last]);
        assert_eq!((d.plays, d.ms, d.active, d.streak), (6, 360_000, 5, 4));
        assert_eq!((d.hours[9], d.hours[21], d.hours[0], d.hours[23]), (2, 2, 1, 1));
        assert_eq!(d.weekdays.iter().sum::<u32>(), 6);
        assert_eq!(d.busiest().unwrap().0, days_of(2026, 12, 5));
        assert_eq!(d.counted_days(), (today - days_of(2026, 1, 1) + 1) as u32);

        assert_eq!(d.months.len(), 12);
        let november = d.months[10].album.as_ref().unwrap();
        assert_eq!((november.title.as_str(), november.album), ("Three", None));
        let december = d.months[11].album.as_ref().unwrap();
        assert_eq!((december.title.as_str(), december.plays), ("One", 3));
        assert!(december.album.is_some());
        assert!(d.months[0].album.is_none());

        assert_eq!(d.album.as_ref().unwrap().title, "One");
        let artist = d.artist.as_ref().unwrap();
        assert_eq!((artist.title.as_str(), artist.plays, artist.album), ("A", 3, december.album));
        // Two each: the later of the two.
        let track = d.track.as_ref().unwrap();
        assert_eq!((track.title.as_str(), track.artist.as_str(), track.plays), ("Second", "A", 2));

        let before = Diary::of(&library, &plays, Period::Year(2025), today);
        assert_eq!((before.plays, before.months.len()), (1, 12));
        assert_eq!((before.months[5].month, before.months[5].plays), (2025 * 12 + 5, 1));
    }

    #[test]
    fn a_log_not_begun_is_no_trouble() {
        let d = Diary::of(&library(), &[], Period::Last, 20_000);
        assert!(d.months.iter().all(|m| m.album.is_none()) && d.busiest().is_none() && d.since.is_none());
        assert_eq!(d.periods(), [Period::Last]);
        assert_eq!((d.plays, d.streak), (0, 0));
    }

    /// `cargo test --release a_long_log -- --ignored --nocapture`: a year
    /// of ten years of thirty plays a day.
    #[test]
    #[ignore]
    fn a_long_log_is_counted_quickly() {
        let library = library();
        let plays: Vec<Play> = (0..110_000u64)
            .map(|i| Play {
                at: 1_500_000_000 + i * 2900,
                ..play(["a1", "a2", "b1", "gone"][i as usize % 4], (2026, 1, 1), 9)
            })
            .collect();
        let start = std::time::Instant::now();
        let d = Diary::of(&library, &plays, Period::Last, plays.last().unwrap().day());
        println!("{} of {} plays: {:?}", d.plays, plays.len(), start.elapsed());
    }
}
