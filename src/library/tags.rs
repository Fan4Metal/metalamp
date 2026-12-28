//! Reading a track's tags and properties with lofty. What a tag lacks is
//! taken from the folders, laid out as most collections are:
//! `Artist\(Year) Album\NN - Title.mp3`.

use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;

use lofty::config::ParseOptions;
use lofty::error::FileParseError;
use lofty::file::{FileType, TaggedFile};
use lofty::prelude::*;
use lofty::probe::Probe;

use super::Track;

/// The track at `path`, of `size` bytes modified at `mtime`. A file lofty
/// cannot read is still listed, with what its name and folders give; one
/// that cannot be opened or read now (gone, locked by a tagger, a network
/// share away) is `None`, not kept with its names for good.
pub fn read(path: &Path, size: u64, mtime: u64) -> Option<Track> {
    // A sheet's track: its sheet and its image say what it is.
    if super::cue::is_track(path) {
        return super::cue::read_track(path);
    }
    let mut track = Track {
        path: path.to_path_buf(),
        size,
        mtime,
        ..Track::default()
    };
    match read_tagged(path) {
        Ok(file) => fill(&mut track, &file),
        Err(e) if cannot_read(&e) => {
            log::debug!("cannot read {}: {e}", path.display());
            return None;
        }
        Err(e) => log::debug!("no tags in {}: {e}", path.display()),
    }
    fill_from_names(&mut track);
    Some(track)
}

/// `e` comes of the file not being there or not readable now, not of what
/// it holds (an end too soon, data that makes no sense).
fn cannot_read(e: &FileParseError) -> bool {
    use std::io::ErrorKind;
    let mut source = std::error::Error::source(e);
    while let Some(s) = source {
        if let Some(io) = s.downcast_ref::<std::io::Error>() {
            return !matches!(
                io.kind(),
                ErrorKind::UnexpectedEof | ErrorKind::InvalidData | ErrorKind::InvalidInput
            );
        }
        source = s.source();
    }
    false
}

fn read_tagged(path: &Path) -> Result<TaggedFile, FileParseError> {
    // The whole ID3v2 tag is read anyway; its pictures only tell whether
    // the album's cover can come from the file (`covers.rs` reads it again
    // for the one track it needs).
    open(path, ParseOptions::new().read_properties(true))
}

/// `path` read by lofty with `options`, an MP3 with only the first of the
/// ID3v2 tags at its start: lofty puts the frames of the tags after it
/// over its own (lofty-rs#87), while players, Mp3tag and the other
/// taggers read the first tag only, the one they write. A tagger that
/// wrote a new tag in front of an old one leaves the old one's album
/// behind it (an album that split in two). An ID3v1 tag's text is read in
/// the code page chosen (`id3v1::read_in_code_page`), not as lofty's Latin-1.
///
/// A sheet's track (`cue`) is read as its image: its pictures and
/// properties are the image's (only read: `first_tag_view`, which the
/// writing starts from, does not take it).
pub fn open(path: &Path, options: ParseOptions) -> Result<TaggedFile, FileParseError> {
    if let Some(piece) = super::cue::piece(path) {
        return open(&piece.file, options);
    }
    if crate::audio::dsd::is_dsd(path) {
        return open_dsd(path);
    }
    if crate::audio::sym::is_mkv(path) {
        return super::mkv::open(path);
    }
    let (holed, file_type) = first_tag_view(path)?;
    let probe = Probe::new(BufReader::new(holed));
    let probe = match file_type {
        Some(t) => probe.set_file_type(t),
        None => probe.guess_file_type()?,
    };
    let mut file = match probe.options(options).read() {
        Ok(file) => file,
        // FLAC in Ogg, which lofty takes for a Vorbis it cannot read.
        Err(e) => match crate::audio::sym::is_ogg(path) {
            true => match super::ogg_flac::header(path)? {
                Some(flac) => return open_ogg_flac(path, flac),
                None => return Err(e),
            },
            false => return Err(e),
        },
    };
    if let Some(tag) = file.tag_mut(lofty::tag::TagType::Id3v1) {
        super::id3v1::read_in_code_page(tag);
    }
    // A Monkey's Audio file's pictures, which lofty keeps out of the tag.
    if file.file_type() == FileType::Ape
        && let Some(tag) = file.tag_mut(lofty::tag::TagType::Ape)
    {
        let options = ParseOptions::new().read_properties(false);
        let raw = File::open(path).ok().and_then(|f| {
            lofty::ape::ApeFile::read_from(&mut BufReader::new(f), options).ok()
        });
        for picture in raw.as_ref().and_then(|f| f.ape()).map(ape_pictures).unwrap_or_default() {
            tag.push_picture(picture);
        }
    }
    Ok(file)
}

/// An APE tag's pictures: its binary items of the picture keys (`Cover
/// Art (Front)`), which lofty does not give as the tag's pictures when it
/// makes a `Tag` of it (`SplitTag`), so neither the library nor the
/// editor saw them.
pub(super) fn ape_pictures(tag: &lofty::ape::ApeTag) -> Vec<lofty::picture::Picture> {
    tag.into_iter()
        .filter_map(|item| match item.value() {
            lofty::tag::ItemValue::Binary(bytes)
                if lofty::picture::APE_PICTURE_TYPES
                    .iter()
                    .any(|k| k.eq_ignore_ascii_case(item.key())) =>
            {
                lofty::picture::Picture::from_ape_bytes(item.key(), bytes).ok()
            }
            _ => None,
        })
        .collect()
}

/// A FLAC in Ogg (`ogg_flac`): its tags and pictures lofty's of the
/// native FLAC its headers make; its length the STREAMINFO's, or, where
/// that is 0 (as ffmpeg writes it), the last page's (Symphonia's); its bit
/// rate of the file's bytes.
fn open_ogg_flac(path: &Path, flac: Vec<u8>) -> Result<TaggedFile, FileParseError> {
    use lofty::properties::FileProperties;
    let file = Probe::new(std::io::Cursor::new(flac))
        .set_file_type(FileType::Flac)
        .options(ParseOptions::new().read_properties(true))
        .read()?;
    let p = file.properties();
    let mut ms = p.duration().as_millis() as u64;
    if ms == 0
        && let Ok(sym) = crate::audio::sym::Sym::open(path)
        && let Some(frames) = sym.frames
    {
        ms = frames * 1000 / u64::from(sym.rate.max(1));
    }
    let size = std::fs::metadata(path)?.len();
    let kbps = (ms > 0).then(|| (u128::from(size) * 8 / u128::from(ms)).min(u128::from(u32::MAX)) as u32);
    let properties = FileProperties::new(
        std::time::Duration::from_millis(ms),
        kbps,
        kbps,
        p.sample_rate(),
        p.bit_depth(),
        p.channels(),
        p.channel_mask(),
    );
    Ok(TaggedFile::new(FileType::Flac, properties, file.tags().to_vec()))
}

/// A DSD file (`audio::dsd`), which lofty does not know: its properties
/// from its header (its rate DSD's, one bit a sample), its tag the ID3v2
/// tag it holds, read by lofty as an AIFF's `ID3 ` chunk; a DSDIFF without
/// one, its own title and artist (`DIIN`). Its tags are not written.
fn open_dsd(path: &Path) -> Result<TaggedFile, FileParseError> {
    use lofty::properties::FileProperties;
    use lofty::tag::{Tag, TagType};
    let info = crate::audio::dsd::info(path)?;
    let size = std::fs::metadata(path)?.len();
    let ms = info.duration_ms();
    let kbps = |bits: u128| (ms > 0).then(|| (bits / u128::from(ms)).min(u128::from(u32::MAX)) as u32);
    let properties = FileProperties::new(
        std::time::Duration::from_millis(ms),
        kbps(u128::from(size) * 8),
        // DST's, as a FLAC's, by the file's bytes; plain DSD's by its rate.
        (!info.is_dst()).then_some((u64::from(info.rate) * u64::from(info.channels) / 1000) as u32),
        Some(info.rate),
        Some(1),
        u8::try_from(info.channels).ok(),
        None,
    );
    let mut tags: Vec<Tag> = match crate::audio::dsd::tag(path, &info)? {
        Some(id3) => id3_tags(&id3),
        None => Vec::new(),
    };
    if tags.is_empty() && !(info.title.is_empty() && info.artist.is_empty()) {
        let mut tag = Tag::new(TagType::Id3v2);
        if !info.title.is_empty() {
            tag.insert_text(ItemKey::TrackTitle, info.title.clone());
        }
        if !info.artist.is_empty() {
            tag.insert_text(ItemKey::TrackArtist, info.artist.clone());
        }
        tags.push(tag);
    }
    Ok(TaggedFile::new(FileType::Aiff, properties, tags))
}

/// The ID3v2 tags left after an MP3's first: old ones, which the library
/// and most players do not read.
pub(super) fn old_tags(path: &Path) -> Vec<lofty::tag::Tag> {
    use lofty::tag::{Tag, TagType};
    let read = |range: std::ops::Range<u64>| {
        let mut file = File::open(path).ok()?;
        file.seek(SeekFrom::Start(range.start)).ok()?;
        let mut bytes = Vec::new();
        file.take(range.end - range.start).read_to_end(&mut bytes).ok()?;
        // One without a field is an old tag too.
        Some(id3_tags(&bytes).pop().unwrap_or_else(|| Tag::new(TagType::Id3v2)))
    };
    let Ok(mut file) = File::open(path) else {
        return Vec::new();
    };
    let tags = crate::audio::mp3gap::leading_tags(&mut file);
    tags.into_iter().skip(1).filter_map(read).collect()
}

/// The tags lofty reads of an ID3v2 tag's bytes, given to it as the `ID3 `
/// chunk of an AIFF; none if it cannot read them.
fn id3_tags(id3: &[u8]) -> Vec<lofty::tag::Tag> {
    let pad = id3.len() % 2;
    let mut aiff = b"FORM".to_vec();
    aiff.extend_from_slice(&((4 + 8 + id3.len() + pad) as u32).to_be_bytes());
    aiff.extend_from_slice(b"AIFFID3 ");
    aiff.extend_from_slice(&(id3.len() as u32).to_be_bytes());
    aiff.extend_from_slice(id3);
    aiff.resize(aiff.len() + pad, 0);
    Probe::new(std::io::Cursor::new(aiff))
        .set_file_type(FileType::Aiff)
        .options(ParseOptions::new().read_properties(false))
        .read()
        .map(|file| file.tags().to_vec())
        .unwrap_or_else(|e| {
            log::debug!("a DSD file's ID3v2 tag not read: {e}");
            Vec::new()
        })
}

/// The type lofty reads `path` as, by its extension: lofty's, and an
/// `.oga` an Ogg Vorbis as an `.ogg` is (lofty does not know the extension).
pub(super) fn file_type(path: &Path) -> Option<FileType> {
    let oga = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("oga"));
    if oga { Some(FileType::Vorbis) } else { FileType::from_path(path) }
}

/// Whether the Ogg `file` starts with an Opus stream: its first page's
/// first packet is `OpusHead`. Read from the start; where it is left does
/// not matter (`Holed` seeks before it reads).
fn holds_opus(file: &mut File) -> bool {
    first_packet_starts(file, b"OpusHead")
}

/// Whether the Ogg `file` starts with a FLAC stream: its first packet is
/// `0x7F FLAC` (`ogg_flac`). Its tags are read, not written: lofty takes
/// it for a Vorbis.
fn holds_flac(file: &mut File) -> bool {
    first_packet_starts(file, b"\x7fFLAC")
}

/// Whether `path` is an Ogg (by its extension) of FLAC: read, not written.
pub(super) fn is_ogg_flac(path: &Path) -> bool {
    file_type(path) == Some(FileType::Vorbis) && File::open(path).is_ok_and(|mut f| holds_flac(&mut f))
}

/// Whether the Ogg `file`'s first page's first packet starts with `magic`
/// (at most 8 bytes). Read from the start.
fn first_packet_starts(file: &mut File, magic: &[u8]) -> bool {
    if file.seek(SeekFrom::Start(0)).is_err() {
        return false;
    }
    let mut head = [0u8; 27 + 255 + 8];
    let mut n = 0;
    while n < head.len() {
        match file.read(&mut head[n..]) {
            Ok(0) | Err(_) => break,
            Ok(k) => n += k,
        }
    }
    let head = &head[..n];
    let at = 27 + usize::from(head.get(26).copied().unwrap_or(0));
    head.starts_with(b"OggS") && head.get(at..at + magic.len()) == Some(magic)
}

/// `path` as `open` reads it (an MP3 without the ID3v2 tags after its
/// first), and its type by its extension; also for writing its tags
/// (`edit`), which must start from the tag that is read.
pub(super) fn first_tag_view(path: &Path) -> std::io::Result<(Holed, Option<FileType>)> {
    let mut file_type = file_type(path);
    let mut file = File::open(path)?;
    // An `.ogg` or `.oga` holding Opus: lofty reads it as such.
    if file_type == Some(FileType::Vorbis) && holds_opus(&mut file) {
        file_type = Some(FileType::Opus);
    }
    let tags = if file_type == Some(FileType::Mpeg) {
        crate::audio::mp3gap::leading_tags(&mut file)
    } else {
        Vec::new()
    };
    let (start, skipped) = match (tags.first(), tags.last()) {
        (Some(first), Some(last)) if tags.len() > 1 => {
            log::debug!(
                "{}: {} ID3v2 tags, the first read",
                path.display(),
                tags.len()
            );
            (first.end, last.end - first.end)
        }
        _ => (0, 0),
    };
    let len = file.seek(SeekFrom::End(0))? - skipped;
    let holed = Holed {
        file,
        start,
        skipped,
        len,
        pos: 0,
        real: None,
    };
    Ok((holed, file_type))
}

/// A file seen without `skipped` bytes from `start` (the ID3v2 tags
/// after the first; none skipped for most files).
pub(super) struct Holed {
    file: File,
    start: u64,
    skipped: u64,
    /// The length seen.
    len: u64,
    /// The position seen, and the file's own when known.
    pos: u64,
    real: Option<u64>,
}

impl Read for Holed {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let (real, room) = if self.pos < self.start {
            (self.pos, ((self.start - self.pos) as usize).min(buf.len()))
        } else {
            (self.pos + self.skipped, buf.len())
        };
        if self.real != Some(real) {
            self.file.seek(SeekFrom::Start(real))?;
        }
        let n = self.file.read(&mut buf[..room])?;
        self.pos += n as u64;
        self.real = Some(real + n as u64);
        Ok(n)
    }
}

impl Seek for Holed {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        let pos = match to {
            SeekFrom::Start(p) => Some(p),
            SeekFrom::End(d) => self.len.checked_add_signed(d),
            SeekFrom::Current(d) => self.pos.checked_add_signed(d),
        };
        self.pos = pos.ok_or_else(|| {
            std::io::Error::new(std::io::ErrorKind::InvalidInput, "a seek before the start")
        })?;
        Ok(self.pos)
    }
}

fn fill(track: &mut Track, file: &lofty::file::TaggedFile) {
    let props = file.properties();
    track.duration_ms = props.duration().as_millis().min(u32::MAX as u128) as u32;
    track.bitrate = props
        .audio_bitrate()
        .or(props.overall_bitrate())
        .unwrap_or(0);
    track.sample_rate = props.sample_rate().unwrap_or(0);
    track.channels = props.channels().unwrap_or(0);
    let Some(tag) = file.primary_tag().or_else(|| file.first_tag()) else {
        return;
    };
    let text = |s: Option<std::borrow::Cow<'_, str>>| s.map(|s| clean(&s)).unwrap_or_default();
    track.title = text(tag.title());
    track.artist = text(tag.artist());
    track.album = text(tag.album());
    track.genre = text(tag.genre());
    track.album_artist = tag
        .get_string(ItemKey::AlbumArtist)
        .map(clean)
        .unwrap_or_default();
    track.year = tag.date().map(|d| d.year).unwrap_or(0);
    track.track = tag.track().unwrap_or(0).min(u16::MAX as u32) as u16;
    track.disc = tag.disk().unwrap_or(0).min(u16::MAX as u32) as u16;
    track.has_cover = !tag.pictures().is_empty();
}

/// Tag text without the NULs and surrounding spaces some taggers leave.
fn clean(s: &str) -> String {
    s.trim_matches(|c: char| c == '\0' || c.is_whitespace())
        .to_owned()
}

/// What the tag lacked, from the file's name and its folders.
pub(super) fn fill_from_names(track: &mut Track) {
    let album_dir = track.path.parent();
    let artist_dir = album_dir.and_then(Path::parent);
    let name = |p: Option<&Path>| {
        p.and_then(Path::file_name)
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    };
    if track.title.is_empty() {
        let stem = track
            .path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let (number, title) = split_number(&stem);
        track.title = title.to_owned();
        if track.track == 0 {
            track.track = number.unwrap_or(0);
        }
    }
    let folder = name(album_dir);
    let (folder_year, folder_album) = split_year(&folder);
    if track.album.is_empty() {
        track.album = folder_album.to_owned();
    }
    if track.year == 0 {
        track.year = folder_year.unwrap_or(0);
    }
    if track.artist.is_empty() && track.album_artist.is_empty() {
        track.artist = name(artist_dir);
    }
}

/// `"01 - Title"` → `(Some(1), "Title")`; also `"01. Title"`, `"01 Title"`.
fn split_number(stem: &str) -> (Option<u16>, &str) {
    let digits = stem.len() - stem.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    if digits == 0 || digits > 3 {
        return (None, stem);
    }
    let rest = stem[digits..].trim_start_matches([' ', '-', '.', '_']);
    if rest.is_empty() {
        return (None, stem);
    }
    (stem[..digits].parse().ok(), rest)
}

/// `"(2003) Крещение Огнём"` → `(Some(2003), "Крещение Огнём")`; also
/// `"2003 - Album"`.
fn split_year(folder: &str) -> (Option<u16>, &str) {
    let s = folder.trim();
    let (inner, rest) = if let Some(after) = s.strip_prefix('(') {
        match after.split_once(')') {
            Some((year, rest)) => (year, rest),
            None => return (None, s),
        }
    } else if s.len() > 4 && s.is_char_boundary(4) {
        (&s[..4], &s[4..])
    } else {
        return (None, s);
    };
    match inner.trim().parse::<u16>() {
        Ok(year) if (1900..=2100).contains(&year) => {
            let rest = rest.trim_start_matches([' ', '-', '.', '_']);
            (Some(year), if rest.is_empty() { s } else { rest })
        }
        _ => (None, s),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hole_is_not_seen() {
        let path = std::env::temp_dir().join(format!("metalamp-holed-{}", std::process::id()));
        std::fs::write(&path, b"first|old tag|rest").unwrap();
        let mut holed = Holed {
            file: File::open(&path).unwrap(),
            start: 6,
            skipped: 8,
            len: 18 - 8,
            pos: 0,
            real: None,
        };
        let mut all = String::new();
        holed.read_to_string(&mut all).unwrap();
        assert_eq!(all, "first|rest");
        assert_eq!(holed.seek(SeekFrom::End(-4)).unwrap(), 6);
        let mut tail = [0u8; 4];
        holed.read_exact(&mut tail).unwrap();
        assert_eq!(&tail, b"rest");
        holed.seek(SeekFrom::Start(3)).unwrap();
        let mut across = [0u8; 5];
        holed.read_exact(&mut across).unwrap();
        assert_eq!(&across, b"st|re");
        assert!(holed.seek(SeekFrom::Current(-20)).is_err());
        drop(holed);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn numbers_and_years_from_names() {
        assert_eq!(split_number("01 - Патриот"), (Some(1), "Патриот"));
        assert_eq!(split_number("7. Song"), (Some(7), "Song"));
        assert_eq!(split_number("1999"), (None, "1999"));
        assert_eq!(split_number("Song"), (None, "Song"));
        assert_eq!(
            split_year("(2003) Крещение Огнём"),
            (Some(2003), "Крещение Огнём")
        );
        assert_eq!(
            split_year("1988 - 11 Of The Best"),
            (Some(1988), "11 Of The Best")
        );
        assert_eq!(split_year("Gold"), (None, "Gold"));
        assert_eq!(split_year("(Live) Gold"), (None, "(Live) Gold"));
    }

    #[test]
    fn untagged_file_takes_its_folders() {
        let mut t = Track {
            path: "D:\\Music\\Ария\\(2003) Крещение Огнём\\01 - Патриот.mp3".into(),
            ..Track::default()
        };
        fill_from_names(&mut t);
        assert_eq!(t.title, "Патриот");
        assert_eq!(t.track, 1);
        assert_eq!(t.album, "Крещение Огнём");
        assert_eq!(t.year, 2003);
        assert_eq!(t.artist, "Ария");
    }

    #[test]
    fn a_file_gone_is_none_and_one_without_tags_is_named() {
        let dir = std::env::temp_dir().join(format!("metalamp_tags_{}", std::process::id()));
        let album = dir.join("Artist").join("(1999) Album");
        std::fs::create_dir_all(&album).unwrap();
        let junk = album.join("03 - Song.mp3");
        std::fs::write(&junk, b"not an mp3 at all").unwrap();
        let t = read(&junk, 17, 1).expect("a file that opens is listed");
        assert_eq!(t.title, "Song");
        assert_eq!(t.album, "Album");
        assert!(read(&album.join("gone.mp3"), 1, 1).is_none());
        let walked = super::super::scan::walk(
            &[dir.clone(), dir.join("not there")],
            &std::sync::atomic::AtomicBool::new(false),
        );
        assert_eq!(walked.found.len(), 1);
        assert_eq!(walked.unreadable, vec![dir.join("not there")]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A DSF's ID3v2 tag and properties are read, and a DSDIFF's own title
    /// and artist.
    #[test]
    fn dsd_files_are_read() {
        use lofty::config::WriteOptions;
        use lofty::tag::{Tag, TagType};
        let dir = std::env::temp_dir().join(format!("metalamp_tags_dsd_{}", std::process::id()));
        let album = dir.join("Band").join("(2001) Folder");
        std::fs::create_dir_all(&album).unwrap();
        let mut tag = Tag::new(TagType::Id3v2);
        tag.set_title("Песня".into());
        tag.set_artist("Band".into());
        tag.set_album("Album".into());
        tag.set_track(3);
        let mut id3 = Vec::new();
        tag.dump_to(&mut id3, WriteOptions::default()).unwrap();
        let stream = crate::audio::dsd::testing::stream(&[1000.0, 2000.0], 0.3, 0.25);
        let dsf = album.join("03 - x.dsf");
        let bytes = crate::audio::dsd::testing::dsf(&stream, Some(&id3));
        std::fs::write(&dsf, &bytes).unwrap();
        let t = read(&dsf, bytes.len() as u64, 1).unwrap();
        assert_eq!((t.title.as_str(), t.artist.as_str(), t.album.as_str()), ("Песня", "Band", "Album"));
        assert_eq!((t.track, t.year), (3, 2001));
        assert_eq!((t.duration_ms, t.sample_rate, t.channels), (250, 2_822_400, 2));
        assert_eq!(t.bitrate, 5644);
        let dff = album.join("04 - y.dff");
        let bytes = crate::audio::dsd::testing::dff(&stream, "Own Title", "Own Artist");
        std::fs::write(&dff, &bytes).unwrap();
        let t = read(&dff, bytes.len() as u64, 1).unwrap();
        assert_eq!((t.title.as_str(), t.artist.as_str(), t.album.as_str()), ("Own Title", "Own Artist", "Folder"));
        assert_eq!((t.track, t.duration_ms, t.sample_rate), (0, 250, 2_822_400));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A real file of the user's library (`METALAMP_SAMPLE`): its tags read.
    #[test]
    #[ignore = "needs METALAMP_SAMPLE, an MP3 with tags"]
    fn reads_a_real_file() {
        let path = std::env::var("METALAMP_SAMPLE").expect("METALAMP_SAMPLE");
        let size = std::fs::metadata(&path).unwrap().len();
        let t = read(Path::new(&path), size, 0).expect("the file reads");
        println!("{t:#?}");
        assert!(!t.title.is_empty());
        assert!(t.duration_ms > 0);
    }
}
