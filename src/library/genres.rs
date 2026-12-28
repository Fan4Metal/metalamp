//! The genres offered while editing tags: the library's own, then a
//! ready list of the usual ones (`COMMON`: the ID3v1 and Winamp genres and
//! those of taggers such as Tag&Rename, the exotic ones left out). And the
//! families the genres belong to (`Family`: metal, rock, electronic…),
//! worked out from their words and never written to the tags, for choosing
//! music by them (`Genres`).

use std::collections::{BTreeMap, HashMap};

use super::{Library, TrackId};
use crate::format::natural_cmp;

/// What a genre belongs to. The tags know nothing of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Family {
    Metal,
    Rock,
    Pop,
    Electronic,
    Ambient,
    Classical,
    Jazz,
    Folk,
    HipHop,
    Soundtrack,
    /// No genre in the tags, or one that says nothing ("Other").
    Unnamed,
    /// A genre of none of these.
    #[serde(other)]
    Other,
}

impl Family {
    /// Those a genre can be put in.
    pub const ALL: [Family; 11] = [
        Family::Metal,
        Family::Rock,
        Family::Pop,
        Family::Electronic,
        Family::Ambient,
        Family::Classical,
        Family::Jazz,
        Family::Folk,
        Family::HipHop,
        Family::Soundtrack,
        Family::Other,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Family::Metal => tr!("Metal", "Метал"),
            Family::Rock => tr!("Rock", "Рок"),
            Family::Pop => tr!("Pop & disco", "Поп и диско"),
            Family::Electronic => tr!("Electronic", "Электроника"),
            Family::Ambient => tr!("New age & ambient", "Нью-эйдж и эмбиент"),
            Family::Classical => tr!("Classical", "Классика"),
            Family::Jazz => tr!("Jazz & blues", "Джаз и блюз"),
            Family::Folk => tr!("Folk & world", "Фолк и этника"),
            Family::HipHop => tr!("Hip-hop & R&B", "Хип-хоп и R&B"),
            Family::Soundtrack => tr!("Soundtracks", "Саундтреки"),
            Family::Other => tr!("Other genres", "Другие жанры"),
            Family::Unnamed => tr!("No genre", "Без жанра"),
        }
    }

    /// The family of `genre` by its words: the first of the rules that
    /// fits, so "Folk Metal" is metal and "Blues Rock" rock.
    pub fn of(genre: &str) -> Family {
        let genre = genre.trim().to_lowercase();
        let words: Vec<&str> = genre
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .collect();
        // A word, the start of one, the end of one, any part of the name.
        let is = |list: &[&str]| words.iter().any(|w| list.contains(w));
        let starts = |list: &[&str]| words.iter().any(|w| list.iter().any(|l| w.starts_with(l)));
        let ends = |list: &[&str]| words.iter().any(|w| list.iter().any(|l| w.ends_with(l)));
        let has = |list: &[&str]| list.iter().any(|l| genre.contains(l));

        if says_nothing(&genre) {
            Family::Unnamed
        } else if has(&["metal", "метал"]) || is(&["heavy", "thrash", "doom", "grindcore", "djent", "nwobhm"]) {
            Family::Metal
        } else if ends(&["rock"]) || starts(&["rock"]) || is(&["рок", "punk", "панк", "grunge", "гранж"]) {
            Family::Rock
        } else if is(&["soundtrack", "soundtracks", "ost", "score", "musical", "саундтрек", "мюзикл"]) {
            Family::Soundtrack
        } else if has(&["hip-hop", "hip hop", "hiphop", "r&b", "хип-хоп"]) || is(&["rap", "rnb", "reggaeton", "рэп"]) {
            Family::HipHop
        } else if words.iter().any(|w| w.ends_with("wave") && *w != "wave")
            || ends(&["step", "trance"])
            || starts(&["electr", "synth", "techno", "breakbeat", "downtempo", "chiptun", "электрон"])
            || has(&["trip-hop", "trip hop", "drum & bass", "drum and bass", "drum'n'bass", "big beat"])
            || is(&["house", "idm", "ebm", "dnb", "industrial", "dub", "jungle", "noise", "техно", "транс"])
        {
            Family::Electronic
        } else if ends(&["disco", "dance", "pop"]) || starts(&["disco"]) || is(&["поп", "диско", "эстрада", "schlager"]) {
            Family::Pop
        } else if has(&["new age", "new-age", "easy listening", "нью-эйдж"])
            || is(&["newage", "ambient", "chillout", "chill", "lounge", "meditation", "relax", "relaxation", "healing", "эмбиент"])
        {
            Family::Ambient
        } else if has(&["classic", "классик", "классическ"])
            || is(&["opera", "baroque", "chamber", "choral", "orchestral", "symphony", "piano", "опера", "барокко"])
        {
            Family::Classical
        } else if has(&["big band", "bossa"])
            || is(&["jazz", "blues", "swing", "fusion", "soul", "funk", "gospel", "ragtime", "джаз", "блюз", "соул"])
        {
            Family::Jazz
        } else if is(&[
            "folk", "ethnic", "ethno", "celtic", "world", "country", "bluegrass", "latin", "reggae", "ska", "native",
            "chanson", "medieval", "flamenco", "songwriter", "фолк", "шансон", "кантри", "этно", "бард",
        ]) || has(&["народн", "авторск"])
        {
            Family::Folk
        } else if is(&["instrumental", "acoustic", "инструментальная"]) {
            Family::Ambient
        } else if has(&["new wave", "post-hardcore"])
            || is(&[
                "indie", "alternative", "progressive", "psychedelic", "gothic", "hard", "hardcore", "emo", "shoegaze",
                "инди", "альтернатива",
            ])
        {
            Family::Rock
        } else {
            Family::Other
        }
    }
}

/// A genre (lower-case) that says nothing of the music.
fn says_nothing(genre: &str) -> bool {
    matches!(
        genre,
        "" | "other" | "unknown" | "misc" | "genre" | "none" | "другое" | "прочее" | "неизвестный" | "без жанра"
    )
}

/// Whether a tag names a genre at all.
pub fn named(tag: &str) -> bool {
    parts(tag).iter().any(|g| !says_nothing(&g.to_lowercase()))
}

/// The genres of a tag, which may name several, however they are parted:
/// "New Age, Ambient" two; in "Heavy/Power Metal" the word both share goes
/// to each ("Heavy Metal", "Power Metal"). Each once, whatever its case.
pub fn parts(tag: &str) -> Vec<String> {
    /// The words that stand before "Metal" or "Rock", not genres alone.
    const KINDS: &[&str] = &[
        "alternative", "atmospheric", "black", "blackened", "death", "doom", "folk", "gothic", "groove", "hard",
        "heavy", "industrial", "melodic", "modern", "pagan", "power", "progressive", "psychedelic", "sludge", "speed",
        "stoner", "symphonic", "thrash", "viking",
    ];
    let split: Vec<&str> = tag
        .split([';', ',', '/', '|', '\\', '\0'])
        .map(str::trim)
        .filter(|g| !g.is_empty())
        .collect();
    let shared = split
        .last()
        .and_then(|last| last.rsplit_once(' '))
        .map(|(_, word)| word)
        .filter(|w| ["metal", "rock"].contains(&w.to_lowercase().as_str()));
    let mut out: Vec<String> = Vec::with_capacity(split.len());
    for part in split {
        let last = part.rsplit(' ').next().unwrap_or_default().to_lowercase();
        let whole = match shared {
            Some(word) if KINDS.contains(&last.as_str()) => format!("{part} {word}"),
            _ => part.to_owned(),
        };
        if !out.iter().any(|o| o.to_lowercase() == whole.to_lowercase()) {
            out.push(whole);
        }
    }
    out
}

/// The genres the user put in a family of their own choice, lower-case
/// (`Settings::genre_families`).
pub type Own = BTreeMap<String, Family>;

/// A genre of the library: its name as most of its tracks spell it.
pub struct Genre {
    pub name: String,
    /// The name in lower case; empty for the tracks without a genre.
    pub key: String,
    pub family: Family,
}

/// The library's genres and each track's.
pub struct Genres {
    pub list: Vec<Genre>,
    /// The different tags, each the genres (places in `list`) it names.
    tags: Vec<Vec<u16>>,
    of_track: Vec<u16>,
}

impl Genres {
    /// Read from the tags of `library`; `own`: the user's corrections.
    pub fn of(library: &Library, own: &Own) -> Genres {
        // Few different tags for thousands of tracks: each is parted once.
        let mut tag_ids: HashMap<&str, u16> = HashMap::new();
        let mut counts: Vec<(&str, usize)> = Vec::new();
        let of_track = library
            .tracks
            .iter()
            .map(|t| {
                let id = *tag_ids.entry(t.genre.as_str()).or_insert_with(|| {
                    counts.push((t.genre.as_str(), 0));
                    (counts.len() - 1).min(usize::from(u16::MAX)) as u16
                });
                counts[usize::from(id)].1 += 1;
                id
            })
            .collect();
        let mut keys: HashMap<String, u16> = HashMap::new();
        let mut spellings: Vec<HashMap<String, usize>> = Vec::new();
        let tags = counts
            .iter()
            .map(|&(tag, tracks)| {
                let mut named = parts(tag);
                named.retain(|g| !says_nothing(&g.to_lowercase()));
                if named.is_empty() {
                    named.push(String::new());
                }
                named
                    .into_iter()
                    .map(|name| {
                        let id = *keys.entry(name.to_lowercase()).or_insert_with(|| {
                            spellings.push(HashMap::new());
                            (spellings.len() - 1).min(usize::from(u16::MAX)) as u16
                        });
                        *spellings[usize::from(id)].entry(name).or_default() += tracks;
                        id
                    })
                    .collect()
            })
            .collect();
        let list = spellings
            .into_iter()
            .map(|s| {
                let name = usual(s);
                let key = name.to_lowercase();
                let family = own.get(&key).copied().unwrap_or_else(|| Family::of(&key));
                Genre { name, key, family }
            })
            .collect();
        Genres { list, tags, of_track }
    }

    /// The genres of a track (places in `list`), at least one.
    pub fn of_track(&self, track: TrackId) -> &[u16] {
        &self.tags[usize::from(self.of_track[track as usize])]
    }
}

/// The spelling most of a genre's tracks have.
fn usual(spellings: HashMap<String, usize>) -> String {
    spellings
        .into_iter()
        .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(&a.0)))
        .map(|(name, _)| name)
        .unwrap_or_default()
}

/// The usual genres, alphabetically.
pub const COMMON: &[&str] = &[
    "Acid Jazz",
    "Acoustic",
    "Alternative",
    "Alternative Metal",
    "Alternative Rock",
    "Ambient",
    "Art Rock",
    "Audiobook",
    "Avant-garde",
    "Baroque",
    "Big Band",
    "Black Metal",
    "Bluegrass",
    "Blues",
    "Blues Rock",
    "Bossa Nova",
    "Breakbeat",
    "Britpop",
    "Celtic",
    "Chamber Music",
    "Chanson",
    "Children's",
    "Chillout",
    "Christian Rock",
    "Classic Rock",
    "Classical",
    "Comedy",
    "Country",
    "Country Rock",
    "Dance",
    "Dark Ambient",
    "Darkwave",
    "Death Metal",
    "Disco",
    "Doom Metal",
    "Downtempo",
    "Drum & Bass",
    "Dubstep",
    "Easy Listening",
    "EBM",
    "Electro",
    "Electronic",
    "Emo",
    "Ethnic",
    "Eurodance",
    "Experimental",
    "Folk",
    "Folk Metal",
    "Folk Rock",
    "Funk",
    "Fusion",
    "Garage Rock",
    "Glam Rock",
    "Gospel",
    "Gothic",
    "Gothic Metal",
    "Gothic Rock",
    "Grindcore",
    "Groove Metal",
    "Grunge",
    "Hard Rock",
    "Hardcore",
    "Heavy Metal",
    "Hip-Hop",
    "House",
    "IDM",
    "Indie",
    "Indie Pop",
    "Indie Rock",
    "Industrial",
    "Industrial Metal",
    "Instrumental",
    "Instrumental Rock",
    "J-Pop",
    "Jazz",
    "Jazz Fusion",
    "Latin",
    "Lounge",
    "Melodic Death Metal",
    "Metal",
    "Metalcore",
    "Modern Metal",
    "Musical",
    "Neoclassical",
    "New Age",
    "New Wave",
    "Noise",
    "Nu Metal",
    "Opera",
    "Pop",
    "Pop Punk",
    "Pop Rock",
    "Post-Hardcore",
    "Post-Metal",
    "Post-Punk",
    "Post-Rock",
    "Power Metal",
    "Progressive Metal",
    "Progressive Rock",
    "Psychedelic Rock",
    "Psytrance",
    "Punk",
    "Punk Rock",
    "R&B",
    "Rap",
    "Reggae",
    "Rock",
    "Rock & Roll",
    "Shoegaze",
    "Singer-Songwriter",
    "Ska",
    "Soft Rock",
    "Soul",
    "Soundtrack",
    "Southern Rock",
    "Speed Metal",
    "Spoken Word",
    "Stoner Rock",
    "Symphonic Metal",
    "Symphonic Rock",
    "Synth-pop",
    "Synthwave",
    "Techno",
    "Thrash Metal",
    "Trance",
    "Trip-Hop",
    "Viking Metal",
    "World",
];

/// The genres the library's tracks have (a tag's several, split at `;`),
/// each once whatever its case (the spelling most of its tracks have), in
/// natural order.
pub fn of_library(library: &Library) -> Vec<String> {
    let mut seen: std::collections::HashMap<String, std::collections::HashMap<&str, usize>> =
        std::collections::HashMap::new();
    for t in &library.tracks {
        for g in t.genre.split(';').map(str::trim).filter(|g| !g.is_empty()) {
            *seen
                .entry(g.to_lowercase())
                .or_default()
                .entry(g)
                .or_default() += 1;
        }
    }
    let mut genres: Vec<String> = seen
        .into_values()
        .filter_map(|spellings| {
            spellings
                .into_iter()
                .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(a.0)))
                .map(|(s, _)| s.to_owned())
        })
        .collect();
    genres.sort_by(|a, b| natural_cmp(a, b));
    genres
}

/// The usual genres the library does not have already (any case).
pub fn common_besides(library: &[String]) -> Vec<&'static str> {
    COMMON
        .iter()
        .copied()
        .filter(|g| !library.iter().any(|l| l.eq_ignore_ascii_case(g)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_common_genre_has_its_family() {
        for (genre, family) in [
            ("Symphonic Power Metal", Family::Metal),
            ("Folk Metal", Family::Metal),
            ("Metal Opera", Family::Metal),
            ("Metalcore", Family::Metal),
            ("Heavy", Family::Metal),
            ("Blues Rock", Family::Rock),
            ("Pop-Rock", Family::Rock),
            ("Рок", Family::Rock),
            ("Русский рок", Family::Rock),
            ("Indie", Family::Rock),
            ("Gothic", Family::Rock),
            ("New Wave", Family::Rock),
            ("EuroDisco", Family::Pop),
            ("Eurodance", Family::Pop),
            ("Indie Pop", Family::Pop),
            ("Pop general", Family::Pop),
            ("Synthpop", Family::Electronic),
            ("Synth-pop", Family::Electronic),
            ("Retrowave", Family::Electronic),
            ("Chipstep", Family::Electronic),
            ("Trip-Hop", Family::Electronic),
            ("Psytrance", Family::Electronic),
            ("Progressive House", Family::Electronic),
            ("New Age", Family::Ambient),
            ("Dark Ambient", Family::Ambient),
            ("Instrumental", Family::Ambient),
            ("Neoclassical", Family::Classical),
            ("Барокко", Family::Classical),
            ("Jazz Fusion", Family::Jazz),
            ("Native American", Family::Folk),
            ("Hip-Hop", Family::HipHop),
            ("R&B", Family::HipHop),
            ("Soundtrack", Family::Soundtrack),
            ("Audiobook", Family::Other),
            ("Other", Family::Unnamed),
            (" ", Family::Unnamed),
        ] {
            assert_eq!(Family::of(genre), family, "{genre}");
        }
        // Of the usual ones only those that are no kind of music are left.
        let other: Vec<&str> = COMMON
            .iter()
            .copied()
            .filter(|g| matches!(Family::of(g), Family::Other | Family::Unnamed))
            .collect();
        assert_eq!(
            other,
            ["Audiobook", "Avant-garde", "Children's", "Comedy", "Experimental", "Spoken Word"]
        );
    }

    #[test]
    fn a_tag_of_several_genres_is_parted() {
        assert_eq!(parts("New Age, Ambient"), ["New Age", "Ambient"]);
        assert_eq!(parts("Heavy/Power Metal"), ["Heavy Metal", "Power Metal"]);
        assert_eq!(parts("Progressive / Power Metal"), ["Progressive Metal", "Power Metal"]);
        assert_eq!(
            parts("Melodic Heavy/Symphonic Metal"),
            ["Melodic Heavy Metal", "Symphonic Metal"]
        );
        assert_eq!(parts("Melodic Metal/Ethno"), ["Melodic Metal", "Ethno"]);
        assert_eq!(parts("Pop/Rock"), ["Pop", "Rock"]);
        assert_eq!(parts("Folk/Rock"), ["Folk", "Rock"]);
        assert_eq!(parts("Rock; rock;"), ["Rock"]);
        assert!(parts("").is_empty());
    }

    #[test]
    fn the_genres_of_the_tracks() {
        let mut library = Library::default();
        for g in ["Рок", "рок", "Рок", "Heavy/Power Metal", "Other", "", "Rock; Other"] {
            library.tracks.push(crate::library::Track {
                genre: g.to_owned(),
                ..Default::default()
            });
        }
        let own = Own::from([("power metal".to_owned(), Family::Folk)]);
        let genres = Genres::of(&library, &own);
        let of = |t: TrackId| -> Vec<(&str, Family)> {
            genres
                .of_track(t)
                .iter()
                .map(|&g| &genres.list[usize::from(g)])
                .map(|g| (g.name.as_str(), g.family))
                .collect()
        };
        assert_eq!(of(1), [("Рок", Family::Rock)]);
        assert_eq!(of(3), [("Heavy Metal", Family::Metal), ("Power Metal", Family::Folk)]);
        assert_eq!(of(4), [("", Family::Unnamed)]);
        assert_eq!(of(4), of(5));
        assert_eq!(of(6), [("Rock", Family::Rock)]);
        // An unknown family, of a later version: the others.
        let read: Own = serde_json::from_str(r#"{"a": "hip_hop", "b": "what"}"#).unwrap();
        assert_eq!((read["a"], read["b"]), (Family::HipHop, Family::Other));
    }

    #[test]
    fn the_common_genres_are_sorted_and_each_once() {
        for pair in COMMON.windows(2) {
            assert!(
                pair[0].to_lowercase() < pair[1].to_lowercase(),
                "{} {}",
                pair[0],
                pair[1]
            );
        }
        assert!(COMMON.iter().all(|g| g.trim() == *g && !g.contains(';')));
    }

    #[test]
    fn the_librarys_genres_once_in_their_usual_spelling() {
        let mut library = Library::default();
        for g in ["Rock", "rock", "Rock", "Metal; Rock", "", "Heavy Metal"] {
            library.tracks.push(crate::library::Track {
                genre: g.to_owned(),
                ..Default::default()
            });
        }
        assert_eq!(of_library(&library), ["Heavy Metal", "Metal", "Rock"]);
        let common = common_besides(&of_library(&library));
        assert!(!common.contains(&"Rock") && !common.contains(&"Metal"));
        assert!(common.contains(&"Jazz"));
    }
}
