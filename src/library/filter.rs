//! Views of the library (Winamp's "smart views"): a named [`Filter`] over
//! the tracks, chosen under the artists' pane. The tracks it leaves are
//! what the three panes, the search and the status line work on, so an
//! artist with soundtracks and other albums is in both a "Soundtracks"
//! view and a view of everything else, with the counts of each.
//!
//! A filter is a list of [`Rule`]s, all of which must hold (or any one,
//! `any`). A rule tests one field of a track: a text (the genre, the
//! artist, the album, the title) against a value without regard to case,
//! a number (the year, the bit rate, the sample rate, the length in minutes, the days since
//! the track came into the library, the plays, the days since the last one, the rating;
//! the last three from `stats`) against one or two, the folder the file is
//! in, its format (one of several), or whether its tag holds a cover. The
//! filters are kept in the settings (`views`) and compiled
//! ([`Filter::compile`]) once per view built.

use super::{Track, search_form};
use crate::library::stats::Stat;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Filter {
    pub name: String,
    /// Shown before the name, in the row under the artists and its menu.
    #[serde(deserialize_with = "icon_or_note")]
    pub icon: ViewIcon,
    /// The icon's colour; none: the accent in use.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub colour: Option<crate::palette::Accent>,
    /// One rule holding is enough; else every rule must hold.
    pub any: bool,
    pub rules: Vec<Rule>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rule {
    pub field: Field,
    pub op: Op,
    pub value: String,
    /// The end of the range of [`Op::Between`].
    pub to: String,
}

impl Default for Rule {
    fn default() -> Self {
        Rule {
            field: Field::Genre,
            op: Op::Contains,
            value: String::new(),
            to: String::new(),
        }
    }
}

/// A view's icon, one of a set drawn for the purpose (`ui::icons`); an
/// unknown name (a later version's) reads as the note (`icon_or_note`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ViewIcon {
    #[default]
    Note,
    Film,
    Bolt,
    Heart,
    Star,
    Clock,
    Disc,
    Mic,
    Headphones,
    Globe,
    Folder,
}

/// A view's icon as written; one this version does not know (a later
/// one's, a typo) is the note, so the view keeps its rules.
fn icon_or_note<'de, D: serde::Deserializer<'de>>(d: D) -> Result<ViewIcon, D::Error> {
    let name = String::deserialize(d).unwrap_or_default();
    Ok(serde_json::from_value(serde_json::Value::String(name)).unwrap_or_default())
}

impl ViewIcon {
    pub const ALL: [ViewIcon; 11] = [
        ViewIcon::Note,
        ViewIcon::Film,
        ViewIcon::Bolt,
        ViewIcon::Heart,
        ViewIcon::Star,
        ViewIcon::Clock,
        ViewIcon::Disc,
        ViewIcon::Mic,
        ViewIcon::Headphones,
        ViewIcon::Globe,
        ViewIcon::Folder,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ViewIcon::Note => tr!("Music", "Музыка"),
            ViewIcon::Film => tr!("Films", "Кино"),
            ViewIcon::Bolt => tr!("Lightning", "Молния"),
            ViewIcon::Heart => tr!("Favourites", "Любимое"),
            ViewIcon::Star => tr!("Star", "Звезда"),
            ViewIcon::Clock => tr!("Time", "Время"),
            ViewIcon::Disc => tr!("Disc", "Диск"),
            ViewIcon::Mic => tr!("Voice", "Голос"),
            ViewIcon::Headphones => tr!("Headphones", "Наушники"),
            ViewIcon::Globe => tr!("World", "Мир"),
            ViewIcon::Folder => tr!("Folder", "Папка"),
        }
    }
}

/// What a rule tests.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Field {
    #[default]
    Genre,
    /// The track's artist, or the album artist it is filed under.
    Artist,
    AlbumArtist,
    Album,
    Title,
    Year,
    /// The folder the file is in, or one above it.
    Folder,
    /// The file's type (`filetypes`, by its extension; a CUE sheet's
    /// track its image's): the value lists the types' ids ([`formats`]).
    Format,
    /// Kilobits per second.
    Bitrate,
    /// Kilohertz.
    SampleRate,
    /// Minutes.
    Length,
    /// Days since the track came into the library (`Track::added`).
    Added,
    /// How many times it was played (`stats`).
    Plays,
    /// Days since it was last played; never played: no value.
    LastPlayed,
    /// 0 (none) to 5 stars.
    Rating,
    /// The tag holds a picture.
    Cover,
}

/// The kind of a field's values: which operations fit it and what the
/// editor shows for the value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Text,
    Number,
    Folder,
    /// One of several file types, picked from a list.
    Format,
    Flag,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Op {
    Is,
    IsNot,
    #[default]
    Contains,
    NotContains,
    StartsWith,
    /// Also "no" for a flag.
    Empty,
    /// Also "yes" for a flag.
    NotEmpty,
    Less,
    Greater,
    Between,
}

impl Field {
    pub const ALL: [Field; 16] = [
        Field::Genre,
        Field::Artist,
        Field::AlbumArtist,
        Field::Album,
        Field::Title,
        Field::Year,
        Field::Folder,
        Field::Format,
        Field::Bitrate,
        Field::SampleRate,
        Field::Length,
        Field::Added,
        Field::Plays,
        Field::LastPlayed,
        Field::Rating,
        Field::Cover,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Field::Genre => tr!("Genre", "Жанр"),
            Field::Artist => tr!("Artist", "Исполнитель"),
            Field::AlbumArtist => tr!("Album artist", "Исполнитель альбома"),
            Field::Album => tr!("Album", "Альбом"),
            Field::Title => tr!("Title", "Название"),
            Field::Year => tr!("Year", "Год"),
            Field::Folder => tr!("Folder", "Папка"),
            Field::Format => tr!("Format", "Формат"),
            Field::Bitrate => tr!("Bit rate, kbps", "Битрейт, кбит/с"),
            Field::SampleRate => tr!("Sample rate, kHz", "Частота дискретизации, кГц"),
            Field::Length => tr!("Length, minutes", "Длительность, минут"),
            Field::Added => tr!("Added, days ago", "Добавлен, дней назад"),
            Field::Plays => tr!("Plays", "Прослушиваний"),
            Field::LastPlayed => tr!("Last played, days ago", "Прослушан, дней назад"),
            Field::Rating => tr!("Rating, stars", "Рейтинг, звёзд"),
            Field::Cover => tr!("Cover in the tag", "Обложка в теге"),
        }
    }

    pub fn kind(self) -> Kind {
        match self {
            Field::Genre | Field::Artist | Field::AlbumArtist | Field::Album | Field::Title => {
                Kind::Text
            }
            Field::Year
            | Field::Bitrate
            | Field::SampleRate
            | Field::Length
            | Field::Added
            | Field::Plays
            | Field::LastPlayed
            | Field::Rating => Kind::Number,
            Field::Folder => Kind::Folder,
            Field::Format => Kind::Format,
            Field::Cover => Kind::Flag,
        }
    }

    /// The operations that fit the field, the first the usual one.
    pub fn ops(self) -> &'static [Op] {
        match self.kind() {
            Kind::Text => &[
                Op::Contains,
                Op::NotContains,
                Op::Is,
                Op::IsNot,
                Op::StartsWith,
                Op::Empty,
                Op::NotEmpty,
            ],
            Kind::Number => &[Op::Is, Op::IsNot, Op::Less, Op::Greater, Op::Between],
            Kind::Folder | Kind::Format => &[Op::Is, Op::IsNot],
            Kind::Flag => &[Op::NotEmpty, Op::Empty],
        }
    }

    /// The texts of a text field (the artist has two: the track's and the
    /// album's).
    fn texts(self, t: &Track) -> [&str; 2] {
        match self {
            Field::Genre => [&t.genre, ""],
            Field::Artist => [&t.artist, &t.album_artist],
            Field::AlbumArtist => [&t.album_artist, ""],
            Field::Album => [&t.album, ""],
            Field::Title => [&t.title, ""],
            _ => ["", ""],
        }
    }

    /// The value of a number field; `None` when the file (or the
    /// statistics) do not say.
    fn number(self, t: &Track, s: &Stat, now: u64) -> Option<f64> {
        let days = |at: u64| now.saturating_sub(at) as f64 / 86_400.0;
        match self {
            Field::Year => (t.year > 0).then_some(f64::from(t.year)),
            Field::Bitrate => (t.bitrate > 0).then_some(f64::from(t.bitrate)),
            Field::SampleRate => (t.sample_rate > 0).then_some(f64::from(t.sample_rate) / 1000.0),
            Field::Length => Some(f64::from(t.duration_ms) / 60_000.0),
            Field::Added => Some(days(t.added_or_mtime())),
            Field::Plays => Some(f64::from(s.plays)),
            Field::LastPlayed => (s.last > 0).then(|| days(s.last)),
            Field::Rating => Some(f64::from(s.rating)),
            _ => None,
        }
    }
}

impl Op {
    /// The operation's name for a field of `kind`.
    pub fn label(self, kind: Kind) -> &'static str {
        match (self, kind) {
            (Op::Is, Kind::Folder) => tr!("inside", "внутри"),
            (Op::IsNot, Kind::Folder) => tr!("not inside", "не внутри"),
            (Op::Is, Kind::Format) => tr!("is one of", "один из"),
            (Op::IsNot, Kind::Format) => tr!("is none of", "ни один из"),
            (Op::NotEmpty, Kind::Flag) => tr!("yes", "есть"),
            (Op::Empty, Kind::Flag) => tr!("no", "нет"),
            (Op::Is, _) => tr!("is", "равно"),
            (Op::IsNot, _) => tr!("is not", "не равно"),
            (Op::Contains, _) => tr!("contains", "содержит"),
            (Op::NotContains, _) => tr!("does not contain", "не содержит"),
            (Op::StartsWith, _) => tr!("starts with", "начинается с"),
            (Op::Empty, _) => tr!("is empty", "пусто"),
            (Op::NotEmpty, _) => tr!("is not empty", "не пусто"),
            (Op::Less, _) => tr!("less than", "меньше"),
            (Op::Greater, _) => tr!("greater than", "больше"),
            (Op::Between, _) => tr!("between", "в диапазоне"),
        }
    }

    /// How many values the operation takes.
    pub fn values(self) -> usize {
        match self {
            Op::Empty | Op::NotEmpty => 0,
            Op::Between => 2,
            _ => 1,
        }
    }

    /// The operation as a positive one and whether the result is to be
    /// inverted: "is not" is the inverse of "is".
    fn positive(self) -> (Op, bool) {
        match self {
            Op::IsNot => (Op::Is, true),
            Op::NotContains => (Op::Contains, true),
            Op::Empty => (Op::NotEmpty, true),
            op => (op, false),
        }
    }
}

impl Filter {
    /// Whether the filter can be saved: a name, and every rule complete.
    pub fn is_complete(&self) -> bool {
        !self.name.trim().is_empty()
            && self.rules.iter().all(|r| match r.field.kind() {
                Kind::Number => {
                    parse_number(&r.value).is_some()
                        && (r.op != Op::Between || parse_number(&r.to).is_some())
                }
                Kind::Text | Kind::Folder => r.op.values() == 0 || !r.value.trim().is_empty(),
                Kind::Format => formats(&r.value).next().is_some(),
                Kind::Flag => true,
            })
    }

    /// The filter ready to test tracks: the texts in the search's form,
    /// the numbers parsed, `now` (Unix seconds) for the days since a file
    /// was added.
    pub fn compile(&self, now: u64) -> Compiled {
        let rules = self
            .rules
            .iter()
            .map(|r| {
                let (op, inverted) = r.op.positive();
                let test = match r.field.kind() {
                    Kind::Text => Test::Text {
                        op,
                        value: search_form(r.value.trim()),
                    },
                    Kind::Number => {
                        let a = parse_number(&r.value).unwrap_or(f64::NAN);
                        let b = if op == Op::Between {
                            parse_number(&r.to).unwrap_or(f64::NAN)
                        } else {
                            a
                        };
                        Test::Number {
                            op,
                            from: a.min(b),
                            to: a.max(b),
                        }
                    }
                    Kind::Folder => Test::Folder(folder_form(r.value.trim())),
                    Kind::Format => Test::Format(formats(&r.value).collect()),
                    Kind::Flag => Test::Flag,
                };
                CompiledRule {
                    field: r.field,
                    test,
                    inverted,
                }
            })
            .collect();
        Compiled {
            any: self.any,
            rules,
            now,
        }
    }
}

/// A [`Filter`] ready to test tracks.
#[derive(Clone, Debug)]
pub struct Compiled {
    any: bool,
    rules: Vec<CompiledRule>,
    now: u64,
}

#[derive(Clone, Debug)]
struct CompiledRule {
    field: Field,
    test: Test,
    inverted: bool,
}

#[derive(Clone, Debug)]
enum Test {
    /// `op` is Is, Contains, StartsWith or NotEmpty.
    Text { op: Op, value: String },
    /// `op` is Is, Less, Greater or Between; NaN never holds.
    Number { op: Op, from: f64, to: f64 },
    /// The folder in [`folder_form`].
    Folder(String),
    /// The track's type is one of these ids.
    Format(Vec<&'static str>),
    /// The flag is set.
    Flag,
}

impl Compiled {
    /// Whether `t`, with its statistics `s`, is in the view. A filter
    /// without rules takes every track.
    pub fn matches(&self, t: &Track, s: &Stat) -> bool {
        if self.rules.is_empty() {
            return true;
        }
        let holds = |r: &CompiledRule| r.holds(t, s, self.now) != r.inverted;
        if self.any {
            self.rules.iter().any(holds)
        } else {
            self.rules.iter().all(holds)
        }
    }
}

impl CompiledRule {
    /// The positive test, before the inversion.
    fn holds(&self, t: &Track, stat: &Stat, now: u64) -> bool {
        match &self.test {
            Test::Text { op, value } => {
                let texts = self.field.texts(t);
                texts.iter().filter(|s| !s.is_empty()).any(|s| {
                    let s = search_form(s.trim());
                    match op {
                        Op::Is => s == *value,
                        Op::Contains => s.contains(value.as_str()),
                        Op::StartsWith => s.starts_with(value.as_str()),
                        Op::NotEmpty => true,
                        _ => false,
                    }
                })
            }
            Test::Number { op, from, to } => {
                let Some(x) = self.field.number(t, stat, now) else {
                    return false;
                };
                match op {
                    Op::Is => (x - from).abs() < 0.5,
                    Op::Less => x < *from,
                    Op::Greater => x > *from,
                    Op::Between => *from <= x && x <= *to,
                    _ => false,
                }
            }
            Test::Folder(prefix) => {
                if prefix.is_empty() {
                    return false;
                }
                let folder = t.path.parent().map(folder_of).unwrap_or_default();
                // A drive's root keeps its `\` (`d:\`): all below it.
                folder == *prefix
                    || (folder.starts_with(prefix.as_str())
                        && (prefix.ends_with('\\') || folder[prefix.len()..].starts_with('\\')))
            }
            Test::Format(ids) => format_of(t).is_some_and(|id| ids.contains(&id)),
            Test::Flag => t.has_cover,
        }
    }
}

/// The ids of the file types (`filetypes::audio_types`) a format rule's
/// value lists, separated by commas; unknown ones (a later version's)
/// left out.
pub fn formats(value: &str) -> impl Iterator<Item = &'static str> + '_ {
    value.split(',').filter_map(|id| {
        let id = id.trim();
        crate::filetypes::audio_types()
            .find(|t| t.id.eq_ignore_ascii_case(id))
            .map(|t| t.id)
    })
}

/// A format rule's value listing `ids`.
pub fn formats_value<'a>(ids: impl IntoIterator<Item = &'a str>) -> String {
    ids.into_iter().collect::<Vec<_>>().join(", ")
}

/// The type of the track's file: by its extension, a sheet's track by its
/// image's (a file's own sheet that file's); none for an image gone.
fn format_of(t: &Track) -> Option<&'static str> {
    let of = |p: &Path| {
        p.extension()
            .and_then(|e| e.to_str())
            .and_then(crate::filetypes::audio_type)
            .map(|t| t.id)
    };
    match super::cue::split(&t.path) {
        Some((sheet, _)) if super::cue::is_cue(&sheet) => image_format(t),
        Some((sheet, _)) => of(&sheet),
        None => of(&t.path),
    }
}

/// A `.cue` sheet's track's image type, the sheet read once for each
/// stamp of the track (`Track::mtime`: the sheet's and its files' latest
/// time), so building views again reads no sheet in the interface's
/// thread.
fn image_format(t: &Track) -> Option<&'static str> {
    type Images = HashMap<PathBuf, (u64, Option<&'static str>)>;
    static IMAGES: LazyLock<Mutex<Images>> = LazyLock::new(Mutex::default);
    let mut images = IMAGES.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(&(stamp, id)) = images.get(&t.path)
        && stamp == t.mtime
    {
        return id;
    }
    let id = super::cue::piece(&t.path).and_then(|p| {
        p.file
            .extension()
            .and_then(|e| e.to_str())
            .and_then(crate::filetypes::audio_type)
            .map(|t| t.id)
    });
    images.insert(t.path.clone(), (t.mtime, id));
    id
}

/// A number as typed: a decimal comma is a point too; nothing else.
pub fn parse_number(text: &str) -> Option<f64> {
    let text = text.trim().replace(',', ".");
    text.parse::<f64>().ok().filter(|x| x.is_finite())
}

/// A folder as typed, for comparing: lower case, `\` for `/`, no
/// separator at the end.
fn folder_form(text: &str) -> String {
    let mut s = text.replace('/', "\\").to_lowercase();
    while s.ends_with('\\') && s.len() > 3 {
        s.pop();
    }
    s
}

fn folder_of(path: &Path) -> String {
    folder_form(&path.to_string_lossy())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn track(genre: &str, artist: &str, year: u16) -> Track {
        Track {
            path: PathBuf::from(r"D:\Music\Soundtracks\Dune\01 - Paul.mp3"),
            genre: genre.into(),
            artist: artist.into(),
            album_artist: "Hans Zimmer".into(),
            album: "Dune".into(),
            title: "Paul".into(),
            year,
            bitrate: 320,
            sample_rate: 44_100,
            duration_ms: 4 * 60_000 + 30_000,
            mtime: 1_000_000,
            has_cover: true,
            ..Track::default()
        }
    }

    fn rule(field: Field, op: Op, value: &str) -> Rule {
        Rule {
            field,
            op,
            value: value.into(),
            to: String::new(),
        }
    }

    fn filter(rules: Vec<Rule>) -> Compiled {
        Filter {
            name: "test".into(),
            rules,
            ..Filter::default()
        }
        .compile(1_000_000 + 10 * 86_400)
    }

    #[test]
    fn text_rules_ignore_case_and_negate() {
        let t = track("Soundtrack; Score", "Hans Zimmer", 2021);
        assert!(
            filter(vec![rule(Field::Genre, Op::Contains, "soundtrack")])
                .matches(&t, &Stat::default())
        );
        assert!(
            !filter(vec![rule(Field::Genre, Op::NotContains, "SOUNDTRACK")])
                .matches(&t, &Stat::default())
        );
        assert!(
            filter(vec![rule(Field::Genre, Op::Is, "soundtrack; score")])
                .matches(&t, &Stat::default())
        );
        assert!(
            !filter(vec![rule(Field::Genre, Op::Is, "soundtrack")]).matches(&t, &Stat::default())
        );
        assert!(
            filter(vec![rule(Field::Album, Op::StartsWith, "du")]).matches(&t, &Stat::default())
        );
        assert!(filter(vec![rule(Field::Title, Op::NotEmpty, "")]).matches(&t, &Stat::default()));
        let no_genre = track("", "x", 0);
        assert!(
            filter(vec![rule(Field::Genre, Op::Empty, "")]).matches(&no_genre, &Stat::default())
        );
        assert!(
            !filter(vec![rule(Field::Genre, Op::NotEmpty, "")])
                .matches(&no_genre, &Stat::default())
        );
        // The search's "ё" as "е".
        let ru = track("Саундтрёк", "x", 0);
        assert!(
            filter(vec![rule(Field::Genre, Op::Is, "саундтрек")]).matches(&ru, &Stat::default())
        );
    }

    #[test]
    fn artist_is_the_tracks_or_the_albums() {
        let t = track("", "Zimmer feat. Someone", 2021);
        assert!(
            filter(vec![rule(Field::Artist, Op::Is, "hans zimmer")]).matches(&t, &Stat::default())
        );
        assert!(
            filter(vec![rule(Field::Artist, Op::Contains, "someone")])
                .matches(&t, &Stat::default())
        );
        assert!(
            !filter(vec![rule(Field::Artist, Op::IsNot, "hans zimmer")])
                .matches(&t, &Stat::default())
        );
        assert!(
            !filter(vec![rule(Field::AlbumArtist, Op::Contains, "someone")])
                .matches(&t, &Stat::default())
        );
    }

    #[test]
    fn number_rules() {
        let t = track("", "x", 1995);
        assert!(filter(vec![rule(Field::Year, Op::Is, "1995")]).matches(&t, &Stat::default()));
        assert!(filter(vec![rule(Field::Year, Op::Less, "2000")]).matches(&t, &Stat::default()));
        assert!(
            !filter(vec![rule(Field::Year, Op::Greater, "2000")]).matches(&t, &Stat::default())
        );
        let mut between = rule(Field::Year, Op::Between, "1999");
        between.to = "1990".into(); // the ends in either order
        assert!(filter(vec![between]).matches(&t, &Stat::default()));
        assert!(
            filter(vec![rule(Field::Length, Op::Greater, "4,25")]).matches(&t, &Stat::default())
        );
        assert!(filter(vec![rule(Field::Bitrate, Op::Is, "320")]).matches(&t, &Stat::default()));
        // The sample rate in kilohertz, as the menu of the library's offers it.
        assert!(
            filter(vec![rule(Field::SampleRate, Op::Is, "44,1")]).matches(&t, &Stat::default())
        );
        assert!(
            !filter(vec![rule(Field::SampleRate, Op::Is, "48")]).matches(&t, &Stat::default())
        );
        assert!(
            filter(vec![rule(Field::SampleRate, Op::IsNot, "48")]).matches(&t, &Stat::default())
        );
        let mut no_rate = t.clone();
        no_rate.sample_rate = 0;
        assert!(
            !filter(vec![rule(Field::SampleRate, Op::Less, "96")])
                .matches(&no_rate, &Stat::default())
        );
        assert!(filter(vec![rule(Field::Added, Op::Less, "30")]).matches(&t, &Stat::default()));
        assert!(!filter(vec![rule(Field::Added, Op::Less, "5")]).matches(&t, &Stat::default()));
        // A number the file does not have holds for nothing but "is not".
        let no_year = track("", "x", 0);
        assert!(
            !filter(vec![rule(Field::Year, Op::Less, "2000")]).matches(&no_year, &Stat::default())
        );
        assert!(
            filter(vec![rule(Field::Year, Op::IsNot, "1995")]).matches(&no_year, &Stat::default())
        );
        // Not a number: never.
        assert!(!filter(vec![rule(Field::Year, Op::Less, "abc")]).matches(&t, &Stat::default()));
    }

    #[test]
    fn statistics_rules() {
        let t = track("", "x", 0);
        let now = 1_000_000 + 10 * 86_400;
        let played = Stat {
            plays: 7,
            last: now - 2 * 86_400,
            rating: 4,
        };
        let f = |r: Rule| filter(vec![r]);
        assert!(f(rule(Field::Plays, Op::Greater, "5")).matches(&t, &played));
        assert!(f(rule(Field::Plays, Op::Is, "0")).matches(&t, &Stat::default()));
        assert!(f(rule(Field::LastPlayed, Op::Less, "7")).matches(&t, &played));
        // Never played: no last play, only "is not" holds.
        assert!(!f(rule(Field::LastPlayed, Op::Greater, "7")).matches(&t, &Stat::default()));
        assert!(f(rule(Field::LastPlayed, Op::IsNot, "3")).matches(&t, &Stat::default()));
        assert!(f(rule(Field::Rating, Op::Greater, "3")).matches(&t, &played));
        assert!(!f(rule(Field::Rating, Op::Greater, "3")).matches(&t, &Stat::default()));
    }

    #[test]
    fn folder_rules_take_the_folder_or_one_above() {
        let t = track("", "x", 0);
        for folder in [
            r"D:\Music\Soundtracks\Dune",
            r"d:\music\soundtracks\",
            r"D:/Music",
            r"D:\",
            "D:",
        ] {
            assert!(
                filter(vec![rule(Field::Folder, Op::Is, folder)]).matches(&t, &Stat::default()),
                "{folder}"
            );
        }
        assert!(
            !filter(vec![rule(Field::Folder, Op::Is, r"D:\Music\Sound")])
                .matches(&t, &Stat::default())
        );
        assert!(
            filter(vec![rule(Field::Folder, Op::IsNot, r"D:\Music\Rock")])
                .matches(&t, &Stat::default())
        );
        assert!(!filter(vec![rule(Field::Folder, Op::Is, "")]).matches(&t, &Stat::default()));
    }

    #[test]
    fn flags_all_and_any() {
        let t = track("Rock", "x", 1980);
        assert!(filter(vec![rule(Field::Cover, Op::NotEmpty, "")]).matches(&t, &Stat::default()));
        assert!(!filter(vec![rule(Field::Cover, Op::Empty, "")]).matches(&t, &Stat::default()));
        let rules = vec![
            rule(Field::Genre, Op::Is, "rock"),
            rule(Field::Year, Op::Greater, "2000"),
        ];
        assert!(!filter(rules.clone()).matches(&t, &Stat::default()));
        let any = Filter {
            name: "any".into(),
            any: true,
            rules,
            ..Filter::default()
        }
        .compile(0);
        assert!(any.matches(&t, &Stat::default()));
        assert!(filter(vec![]).matches(&t, &Stat::default()));
    }

    #[test]
    fn completeness() {
        let mut f = Filter {
            name: "x".into(),
            rules: vec![rule(Field::Genre, Op::Contains, "")],
            ..Filter::default()
        };
        assert!(!f.is_complete());
        f.rules[0].value = "rock".into();
        assert!(f.is_complete());
        f.rules.push(rule(Field::Year, Op::Between, "1990"));
        assert!(!f.is_complete());
        f.rules[1].to = "1999".into();
        assert!(f.is_complete());
        f.rules.push(rule(Field::Cover, Op::Empty, ""));
        assert!(f.is_complete());
        f.name = " ".into();
        assert!(!f.is_complete());
    }

    #[test]
    fn json_names() {
        let f = Filter {
            name: "Soundtracks".into(),
            icon: ViewIcon::Film,
            rules: vec![rule(Field::AlbumArtist, Op::NotContains, "x")],
            ..Filter::default()
        };
        let json = serde_json::to_string(&f).unwrap();
        assert!(json.contains(r#""field":"album_artist""#), "{json}");
        assert!(json.contains(r#""op":"not_contains""#), "{json}");
        assert!(json.contains(r#""icon":"film""#), "{json}");
        let back: Filter = serde_json::from_str(&json).unwrap();
        assert_eq!(back, f);
        // A view without an icon (written before there were any) or with
        // one of a later version keeps its rules and gets the note.
        let old: Filter = serde_json::from_str(r#"{"name":"a","rules":[]}"#).unwrap();
        assert_eq!(old.icon, ViewIcon::Note);
        let later: Filter =
            serde_json::from_str(r#"{"name":"a","icon":"rocket","any":true}"#).unwrap();
        assert_eq!((later.icon, later.any), (ViewIcon::Note, true));
        // The icon's colour: none (the accent's) is not written, one's own
        // is kept by name; a view without it reads as the accent's.
        assert!(!json.contains("colour"), "{json}");
        assert_eq!(old.colour, None);
        for colour in [crate::palette::Accent::Teal, crate::palette::Accent::Custom(0x12ab9f)] {
            let f = Filter {
                colour: Some(colour),
                ..f.clone()
            };
            let json = serde_json::to_string(&f).unwrap();
            assert_eq!(serde_json::from_str::<Filter>(&json).unwrap(), f, "{json}");
        }
    }

    #[test]
    fn format_rules() {
        let at = |path: &str| Track {
            path: PathBuf::from(path),
            ..Track::default()
        };
        let mp3 = track("Soundtrack", "Hans Zimmer", 2021);
        let is = |value: &str| filter(vec![rule(Field::Format, Op::Is, value)]);
        let is_not = |value: &str| filter(vec![rule(Field::Format, Op::IsNot, value)]);
        let none = Stat::default();
        assert!(is("mp3").matches(&mp3, &none));
        assert!(is("flac, mp3").matches(&mp3, &none));
        assert!(!is("flac, ape").matches(&mp3, &none));
        assert!(is_not("flac, ape").matches(&mp3, &none));
        assert!(!is_not("mp3").matches(&mp3, &none));
        // A type is its extensions, in any case.
        assert!(is("m4a").matches(&at(r"D:\Music\a\01.M4B"), &none));
        assert!(is("dsd").matches(&at(r"D:\Music\a\01.dff"), &none));
        assert!(is("ogg").matches(&at(r"D:\Music\a\01.oga"), &none));
        // A FLAC's own sheet's track: the FLAC's.
        assert!(is("flac").matches(&at(r"D:\Music\a\image.flac#03"), &none));
        // An id this version does not know is left out; none known: incomplete.
        assert!(is("rocket, mp3").matches(&mp3, &none));
        let only = |value: &str| Filter {
            name: "v".into(),
            rules: vec![rule(Field::Format, Op::Is, value)],
            ..Filter::default()
        };
        assert!(only("ape").is_complete());
        assert!(!only("").is_complete() && !only("rocket").is_complete());
        assert_eq!(formats(" FLAC ,ape,").collect::<Vec<_>>(), ["flac", "ape"]);
        assert_eq!(formats_value(["flac", "ape"]), "flac, ape");

        // A sheet's track: its image's, the sheet read once for a stamp.
        let dir = std::env::temp_dir().join(format!("metalamp_format_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("image.ape"), b"").unwrap();
        let sheet = dir.join("image.cue");
        std::fs::write(&sheet, "FILE \"image.ape\" WAVE\n  TRACK 01 AUDIO\n    INDEX 01 00:00:00\n")
            .unwrap();
        let mut cue = at(&format!("{}#01", sheet.display()));
        cue.mtime = 1;
        assert!(is("ape").matches(&cue, &none));
        assert!(!is("cue, flac").matches(&cue, &none));
        // The image gone: kept for the same stamp, found gone for a new one.
        std::fs::remove_file(dir.join("image.ape")).unwrap();
        assert!(is("ape").matches(&cue, &none));
        cue.mtime = 2;
        assert!(!is("ape").matches(&cue, &none) && is_not("ape").matches(&cue, &none));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
