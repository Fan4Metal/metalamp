//! A Matroska of audio (`.mka`, `.webm`), which lofty does not know, read
//! for the library: its properties and tags from Symphonia's reader, its
//! title from the segment's `Info` (which ffmpeg writes its `title` to,
//! not to the tags, and which Symphonia does not give), its covers its
//! attached pictures. Its tags are not written.
//!
//! Matroska's tags name a level (Symphonia's key `LEVEL@NAME`: `TRACK`
//! 30, `ALBUM` 50, the default when a tag names none): a `TITLE` of the
//! album is the album's, of the track the track's; an `ARTIST` of the
//! album the album artist, and the track's too when it has none of its
//! own (ffmpeg writes its `artist`, `album`, `track` and `date` with no
//! level, so at the album's). They are made Vorbis comments, a tag the
//! library reads as an Ogg's.

use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use lofty::error::FileParseError;
use lofty::file::{FileType, TaggedFile};
use lofty::ogg::tag::VorbisComments;
use lofty::picture::{Picture, PictureType};
use lofty::properties::FileProperties;
use lofty::tag::Tag;
use symphonia::core::formats::{Attachment, FormatOptions, FormatReader};
use symphonia::core::io::{MediaSourceStream, MediaSourceStreamOptions};
use symphonia::core::meta::RawValue;
use symphonia::default::formats::MkvReader;

/// The file read as lofty would: its properties, a tag of its tags and
/// pictures.
pub fn open(path: &Path) -> Result<TaggedFile, FileParseError> {
    let file = std::fs::File::open(path)?;
    let size = file.metadata()?.len();
    let stream = MediaSourceStream::new(Box::new(file), MediaSourceStreamOptions::default());
    let mut reader = MkvReader::try_new(stream, FormatOptions::default()).map_err(invalid)?;
    let params = reader
        .tracks()
        .iter()
        .find_map(|t| t.codec_params.as_ref()?.audio().cloned())
        .ok_or_else(|| invalid("no audio stream"))?;
    let info = reader.media_info();
    let ms = match (info.duration, info.time_base) {
        (Some(d), Some(b)) => (u128::from(d.get()) * u128::from(b.numer.get()) * 1000
            / u128::from(b.denom.get()))
        .min(u128::from(u64::MAX)) as u64,
        _ => 0,
    };
    let kbps = (ms > 0).then(|| (u128::from(size) * 8 / u128::from(ms)).min(u128::from(u32::MAX)) as u32);
    let properties = FileProperties::new(
        std::time::Duration::from_millis(ms),
        kbps,
        kbps,
        params.sample_rate,
        params.bits_per_sample.and_then(|b| u8::try_from(b).ok()),
        params.channels.as_ref().and_then(|c| u8::try_from(c.count()).ok()),
        None,
    );
    let mut raw: Vec<(bool, String, String)> = Vec::new();
    if let Some(revision) = reader.metadata().skip_to_latest() {
        let media = revision.media.tags.iter().map(|t| (false, t));
        let tracks = revision.per_track.iter().flat_map(|p| p.metadata.tags.iter().map(|t| (true, t)));
        for (of_track, tag) in media.chain(tracks) {
            if let Some(value) = text(&tag.raw.value) {
                raw.push((of_track, tag.raw.key.clone(), value));
            }
        }
    }
    let title = segment_title(path).ok().flatten();
    let mut comments = VorbisComments::default();
    for (key, value) in comments_of(&raw, title) {
        comments.push(key, value);
    }
    let mut tag = Tag::from(comments);
    // Read whatever the options: the reader has them in memory.
    for (i, (name, data)) in pictures(reader.attachments()).into_iter().enumerate() {
        let Ok(mut picture) = Picture::from_reader(&mut &data[..]) else {
            continue;
        };
        let cover = i == 0 || name.starts_with("cover") || name.starts_with("front");
        picture.set_pic_type(if cover { PictureType::CoverFront } else { PictureType::Other });
        tag.push_picture(picture);
    }
    Ok(TaggedFile::new(FileType::Vorbis, properties, vec![tag]))
}

fn invalid(e: impl std::fmt::Display) -> FileParseError {
    std::io::Error::new(std::io::ErrorKind::InvalidData, format!("mkv: {e}")).into()
}

fn text(value: &RawValue) -> Option<String> {
    let text = match value {
        RawValue::String(s) => s.to_string(),
        RawValue::UnsignedInt(n) => n.to_string(),
        RawValue::SignedInt(n) => n.to_string(),
        RawValue::Float(n) => n.to_string(),
        _ => return None,
    };
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_string())
}

/// The attached pictures, a cover first (by name: `cover.*`, `front.*`,
/// as mkvmerge's users name them), each its lower-case name and bytes.
fn pictures(attachments: &[Attachment]) -> Vec<(String, &[u8])> {
    let mut found: Vec<(String, &[u8])> = attachments
        .iter()
        .filter_map(|a| match a {
            Attachment::File(f) if f.media_type.as_deref().is_some_and(|m| m.starts_with("image/")) => {
                Some((f.name.to_lowercase(), &f.data[..]))
            }
            _ => None,
        })
        .collect();
    found.sort_by_key(|(name, _)| !(name.starts_with("cover") || name.starts_with("front")));
    found
}

/// Whether a tag's level is the track's or below (`TRACK`, `SONG`,
/// `SUBTRACK`, video's `CHAPTER`, `SCENE`, `SHOT`), not the album's or
/// above.
fn of_track(level: &str) -> bool {
    matches!(level, "TRACK" | "SONG" | "SUBTRACK" | "CHAPTER" | "SCENE" | "SHOT")
}

/// The Vorbis comments of Matroska's tags (`raw`: whether it is a track's
/// own (per track), its `LEVEL@NAME`, its value), and of the segment's
/// title. A track's override the album's of the same comment.
fn comments_of(raw: &[(bool, String, String)], title: Option<String>) -> Vec<(String, String)> {
    let mut album: Vec<(String, String)> = Vec::new();
    let mut track: Vec<(String, String)> = Vec::new();
    for (own, key, value) in raw {
        let (level, name) = key.split_once('@').unwrap_or(("ALBUM", key));
        let mine = *own || of_track(level);
        let comment = match (name, mine) {
            ("TITLE", true) => "TITLE",
            ("TITLE", false) | ("ALBUM", _) => "ALBUM",
            ("ARTIST", true) => "ARTIST",
            ("ARTIST", false) | ("ALBUM_ARTIST" | "ALBUMARTIST", _) => "ALBUMARTIST",
            ("PART_NUMBER", true) => "TRACKNUMBER",
            // ffmpeg's `track`, at the album's level; a part's or an
            // edition's number its disc.
            ("PART_NUMBER", false) if level == "ALBUM" => "TRACKNUMBER",
            ("PART_NUMBER", false) => "DISCNUMBER",
            ("TOTAL_PARTS", false) if level == "ALBUM" => "TRACKTOTAL",
            ("TOTAL_PARTS", _) => "DISCTOTAL",
            ("DATE_RELEASED" | "DATE_RECORDED" | "DATE" | "YEAR", _) => "DATE",
            ("REPLAYGAIN_GAIN", true) => "REPLAYGAIN_TRACK_GAIN",
            ("REPLAYGAIN_GAIN", false) => "REPLAYGAIN_ALBUM_GAIN",
            ("REPLAYGAIN_PEAK", true) => "REPLAYGAIN_TRACK_PEAK",
            ("REPLAYGAIN_PEAK", false) => "REPLAYGAIN_ALBUM_PEAK",
            ("ENCODER" | "DURATION" | "ENCODER_SETTINGS" | "_STATISTICS_TAGS", _) => continue,
            (name, _) if name.starts_with("_STATISTICS") || name.starts_with("NUMBER_OF_") || name == "BPS" => continue,
            (name, _) => name,
        };
        let into = if mine { &mut track } else { &mut album };
        // One date: the first given (released before recorded, as their
        // order in the file).
        if comment == "DATE" && into.iter().any(|(k, _)| k == "DATE") {
            continue;
        }
        into.push((comment.to_string(), value.clone()));
    }
    let mut all: Vec<(String, String)> = album.into_iter().filter(|(k, _)| !track.iter().any(|(t, _)| t == k)).collect();
    all.extend(track);
    let has = |all: &[(String, String)], key: &str| all.iter().any(|(k, _)| k == key);
    if !has(&all, "ARTIST") {
        let artists: Vec<(String, String)> =
            all.iter().filter(|(k, _)| k == "ALBUMARTIST").map(|(_, v)| ("ARTIST".to_string(), v.clone())).collect();
        all.extend(artists);
    }
    if !has(&all, "TITLE")
        && let Some(title) = title.filter(|t| !t.trim().is_empty())
    {
        all.push(("TITLE".to_string(), title.trim().to_string()));
    }
    all
}

/// The segment's title (`Segment/Info/Title`), read from the file's first
/// megabyte (where the `Info` is: before the clusters).
fn segment_title(path: &Path) -> std::io::Result<Option<String>> {
    Ok(title_in(&head_of(path)?))
}

/// A Matroska's first megabyte, where its header elements are.
fn head_of(path: &Path) -> std::io::Result<Vec<u8>> {
    let mut file = std::fs::File::open(path)?;
    let mut head = Vec::new();
    file.seek(SeekFrom::Start(0))?;
    file.take(1 << 20).read_to_end(&mut head)?;
    Ok(head)
}

/// Whether the Matroska at `path` is to be played by Media Foundation:
/// its first audio track's codec is one Symphonia has no decoder for and
/// Media Foundation's Matroska source plays (AAC, AC-3, MP3). Known by
/// its `CodecID`, not by Symphonia failing: a damaged file of FLAC fails
/// there too, and Media Foundation's source hangs on FLAC.
pub fn left_to_media_foundation(path: &Path) -> bool {
    head_of(path).ok().and_then(|head| audio_codec_in(&head)).is_some_and(|codec| {
        ["A_AAC", "A_AC3", "A_EAC3", "A_MPEG/L3", "A_MPEG/L2"]
            .iter()
            .any(|c| codec.starts_with(c))
    })
}

const SEGMENT: u64 = 0x1853_8067;
const INFO: u64 = 0x1549_a966;
const TITLE: u64 = 0x7ba9;
const TRACKS: u64 = 0x1654_ae6b;
const TRACK_ENTRY: u64 = 0xae;
const TRACK_TYPE: u64 = 0x83;
const CODEC_ID: u64 = 0x86;
const CLUSTER: u64 = 0x1f43_b675;

/// The elements from `from` to `end` (clipped to `data`): each one's id,
/// where its body starts and ends. Stops at one of unknown size, and at
/// a cluster (the segment's children after it are not read).
fn children(data: &[u8], from: usize, end: usize) -> Vec<(u64, usize, usize)> {
    let mut out = Vec::new();
    let mut at = from;
    while at < end.min(data.len()) {
        let Some((id, Some(size), body)) = element(data, at) else { break };
        let Some(stop) = usize::try_from(size).ok().and_then(|s| body.checked_add(s)) else { break };
        if id == CLUSTER {
            break;
        }
        out.push((id, body, stop));
        at = stop;
    }
    out
}

/// The body of the segment's child `wanted` (before its first cluster),
/// from where it starts to where it ends.
fn segment_child(data: &[u8], wanted: u64) -> Option<(usize, usize)> {
    // The EBML header, then the segment's header.
    let (_, size, body) = element(data, 0)?;
    let at = body.checked_add(usize::try_from(size?).ok()?)?;
    let (id, _, body) = element(data, at)?;
    if id != SEGMENT {
        return None;
    }
    children(data, body, usize::MAX)
        .into_iter()
        .find(|c| c.0 == wanted)
        .map(|(_, body, end)| (body, end))
}

/// An element's text (a string, its trailing NULs cut).
fn text_at(data: &[u8], body: usize, end: usize) -> Option<String> {
    let text = String::from_utf8_lossy(data.get(body..end)?);
    let text = text.trim_end_matches('\0').trim();
    (!text.is_empty()).then(|| text.to_string())
}

/// The title in a Matroska's first bytes (`segment_title`).
fn title_in(data: &[u8]) -> Option<String> {
    let (body, end) = segment_child(data, INFO)?;
    let (_, start, stop) = children(data, body, end).into_iter().find(|c| c.0 == TITLE)?;
    text_at(data, start, stop)
}

/// The `CodecID` of the first audio track (`TrackType` 2) in a
/// Matroska's first bytes.
fn audio_codec_in(data: &[u8]) -> Option<String> {
    let (body, end) = segment_child(data, TRACKS)?;
    children(data, body, end)
        .into_iter()
        .filter(|c| c.0 == TRACK_ENTRY)
        .find_map(|(_, body, end)| {
            let fields = children(data, body, end);
            let kind = fields.iter().find(|c| c.0 == TRACK_TYPE)?;
            let kind = data.get(kind.1..kind.2)?.iter().fold(0u64, |n, &b| (n << 8) | u64::from(b));
            let codec = fields.iter().find(|c| c.0 == CODEC_ID)?;
            (kind == 2).then(|| text_at(data, codec.1, codec.2)).flatten()
        })
}

/// The element at `at`: its id (marker kept), its size (`None`: unknown),
/// where its body starts.
fn element(data: &[u8], at: usize) -> Option<(u64, Option<u64>, usize)> {
    let (id, n) = vint(data, at, true)?;
    let (size, m) = vint(data, at + n, false)?;
    let unknown = size == (1u64 << (7 * m)) - 1;
    Some((id, (!unknown).then_some(size), at + n + m))
}

/// An EBML variable-length integer at `at`, with its marker bit or not,
/// and its length.
fn vint(data: &[u8], at: usize, marker: bool) -> Option<(u64, usize)> {
    let first = *data.get(at)?;
    let len = first.leading_zeros() as usize + 1;
    if len > 8 {
        return None;
    }
    let mut value = if marker { u64::from(first) } else { u64::from(first) & ((1u64 << (8 - len)) - 1) };
    for i in 1..len {
        value = (value << 8) | u64::from(*data.get(at + i)?);
    }
    Some((value, len))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(list: &[(bool, &str, &str)]) -> Vec<(bool, String, String)> {
        list.iter().map(|(t, k, v)| (*t, k.to_string(), v.to_string())).collect()
    }

    fn get<'a>(all: &'a [(String, String)], key: &str) -> Vec<&'a str> {
        all.iter().filter(|(k, _)| k == key).map(|(_, v)| v.as_str()).collect()
    }

    /// ffmpeg's: every tag at the album's level, the title in the segment.
    #[test]
    fn ffmpeg_tags_as_a_single_track() {
        let all = comments_of(
            &raw(&[
                (false, "ALBUM@ARTIST", "Amaranthe"),
                (false, "ALBUM@ALBUM", "Maximalism"),
                (false, "ALBUM@PART_NUMBER", "09"),
                (false, "ALBUM@DATE", "2016"),
                (false, "ALBUM@GENRE", "Modern Metal"),
                (false, "ALBUM@ENCODER", "Lavf62.3.100"),
                (true, "ALBUM@DURATION", "00:02:00.008000000"),
            ]),
            Some("Break Down And Cry".into()),
        );
        assert_eq!(get(&all, "TITLE"), ["Break Down And Cry"]);
        assert_eq!(get(&all, "ARTIST"), ["Amaranthe"]);
        assert_eq!(get(&all, "ALBUMARTIST"), ["Amaranthe"]);
        assert_eq!(get(&all, "ALBUM"), ["Maximalism"]);
        assert_eq!(get(&all, "TRACKNUMBER"), ["09"]);
        assert_eq!(get(&all, "DATE"), ["2016"]);
        assert_eq!(get(&all, "GENRE"), ["Modern Metal"]);
        assert!(get(&all, "ENCODER").is_empty() && get(&all, "DURATION").is_empty());
    }

    /// A tagger's: the album's and the track's levels.
    #[test]
    fn levels_kept_apart() {
        let all = comments_of(
            &raw(&[
                (false, "ALBUM@TITLE", "Album"),
                (false, "ALBUM@ARTIST", "Band"),
                (false, "ALBUM@TOTAL_PARTS", "12"),
                (false, "ALBUM@DATE_RELEASED", "2020"),
                (false, "ALBUM@DATE_RECORDED", "2019"),
                (false, "TRACK@TITLE", "Song"),
                (false, "TRACK@ARTIST", "Band feat. Guest"),
                (false, "TRACK@PART_NUMBER", "3"),
            ]),
            Some("Segment title".into()),
        );
        assert_eq!(get(&all, "TITLE"), ["Song"]);
        assert_eq!(get(&all, "ALBUM"), ["Album"]);
        assert_eq!(get(&all, "ARTIST"), ["Band feat. Guest"]);
        assert_eq!(get(&all, "ALBUMARTIST"), ["Band"]);
        assert_eq!(get(&all, "TRACKNUMBER"), ["3"]);
        assert_eq!(get(&all, "TRACKTOTAL"), ["12"]);
        assert_eq!(get(&all, "DATE"), ["2020"]);
    }

    #[test]
    fn title_read_from_the_segment_info() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/audio/chirp.mka");
        assert_eq!(segment_title(&path).unwrap().as_deref(), Some("Chirp"));
        assert_eq!(title_in(&[]), None);
        assert_eq!(title_in(&[0x1a, 0x45, 0xdf, 0xa3, 0x80]), None);
    }

    /// The first audio track's codec says whether Media Foundation plays
    /// the file: AAC, AC-3 and MP3, which Symphonia lacks, not Opus, FLAC
    /// or an unknown codec, nor a damaged file.
    #[test]
    fn codec_read_from_the_tracks() {
        let bytes = std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/audio/chirp.mka")).unwrap();
        assert_eq!(audio_codec_in(&bytes).as_deref(), Some("A_OPUS"));
        let at = bytes.windows(6).position(|w| w == b"A_OPUS").unwrap();
        let with = |codec: &[u8; 6]| {
            let mut b = bytes.clone();
            b[at..at + 6].copy_from_slice(codec);
            audio_codec_in(&b)
        };
        assert_eq!(with(b"A_AC3\0").as_deref(), Some("A_AC3"));
        assert_eq!(with(b"A_FLAC").as_deref(), Some("A_FLAC"));
        assert_eq!(audio_codec_in(&bytes[..40]), None);
        let dir = std::env::temp_dir().join(format!("metalamp_mkv_codec_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.mka");
        for (codec, left) in [(b"A_AAC\0", true), (b"A_AC3\0", true), (b"A_FLAC", false), (b"A_OPUS", false), (b"A_XYZW", false)] {
            let mut b = bytes.clone();
            b[at..at + 6].copy_from_slice(codec);
            std::fs::write(&path, b).unwrap();
            assert_eq!(left_to_media_foundation(&path), left, "{}", String::from_utf8_lossy(codec));
        }
        std::fs::write(&path, &bytes[..40]).unwrap();
        assert!(!left_to_media_foundation(&path));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn file_read_as_lofty_would() {
        use lofty::file::{AudioFile, TaggedFileExt};
        use lofty::tag::Accessor;
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/audio/chirp.mka");
        let file = open(&path).unwrap();
        let p = file.properties();
        assert_eq!((p.sample_rate(), p.channels(), p.duration().as_millis()), (Some(48000), Some(2), 1508));
        let tag = file.primary_tag().unwrap();
        assert_eq!(tag.title().as_deref(), Some("Chirp"));
        assert_eq!(tag.artist().as_deref(), Some("MetalAMP"));
        assert_eq!(tag.album().as_deref(), Some("Tests"));
        assert_eq!(tag.track(), Some(3));
    }
}
