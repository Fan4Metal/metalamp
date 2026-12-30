//! An AAC's gapless information in an MP4 (`.m4a`, `.m4b`). An AAC encoder
//! puts silence before the music (the priming: 2112 samples for Apple's,
//! 1024 for ffmpeg's) and after it (to fill the last frame), and Media
//! Foundation gives them all: it reads neither of the two places that tell
//! them, iTunes's `iTunSMPB` tag (the priming, the padding and the music's
//! length, exact) and the track's edit list (`elst`: what of the track is
//! presented; its length in the movie's units, often milliseconds).
//! Measured on ffmpeg's and QuickTime's files: Media Foundation's samples
//! are ffmpeg's of the same file, the first frame's the first, so the music
//! starts at the priming told and nothing is added for the decoder. Its
//! samples' times do heed the edit list: the first is before 0 by the
//! priming (`Decoder::origin`).
//!
//! But for HE-AAC: a file that counts the core's samples, half of those
//! given, tells the core's priming alone, and the SBR decoder is late by
//! `SBR_DELAY` more (measured on Apple's `sbr_edit_end.mp4`: 2112 told, the
//! sound from 5186 = 2 x 2112 + 962). A file that counts the samples given
//! (ffmpeg's) tells the whole of it.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::ops::Range;
use std::path::Path;

use super::mp3gap::{TO_END, Trim};

/// The SBR decoder's delay in the samples it gives: 481 of the core's.
const SBR_DELAY: u64 = 962;
/// The samples of an AAC frame of the core.
const FRAME: u64 = 1024;
/// The most boxes looked at in one box: a damaged file ends.
const MOST: usize = 100_000;

/// Where the music is among a track's samples, counted `rate` a second.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gap {
    rate: u64,
    /// The encoder's samples before the music.
    start: u64,
    /// The music's; none: to the end.
    length: Option<u64>,
    /// All of the track's, 0 if it does not say (a fragmented file).
    total: u64,
}

impl Gap {
    /// The music's place among the samples decoded at `rate`.
    pub fn trim(&self, rate: u32) -> Trim {
        let rate = u64::from(rate);
        let scaled = |n: u64| (u128::from(n) * u128::from(rate) / u128::from(self.rate)) as u64;
        let late = if rate == 2 * self.rate { SBR_DELAY } else { 0 };
        Trim {
            start: scaled(self.start) + late,
            length: self.length.map_or(TO_END, scaled),
        }
    }

    /// The samples before the music and after it, as the file counts them.
    pub fn delay_and_padding(&self) -> (u32, u32) {
        let after = self.length.map_or(0, |n| self.total.saturating_sub(self.start + n));
        let short = |n: u64| u32::try_from(n).unwrap_or(u32::MAX);
        (short(self.start), short(after))
    }
}

/// The gapless information of the MP4 at `path`: `iTunSMPB` if it agrees
/// with the track's length, else the edit list. None for another file, or
/// one that tells nothing.
pub fn read(path: &Path) -> Option<Gap> {
    let mut file = File::open(path).ok()?;
    let length = file.metadata().ok()?.len();
    let moov = find(&mut file, 0..length, b"moov")?;
    let track = sound_track(&mut file, &moov)?;
    let media = find_in(&mut file, &track, &[b"mdia", b"mdhd"])?;
    let (rate, total) = scale(&mut file, media)?;
    if let Some(gap) = itunes(&mut file, &moov).and_then(|tag| of_itunes(tag, rate, total)) {
        return Some(gap);
    }
    let movie = find(&mut file, moov, b"mvhd")?;
    let (movie_rate, _) = scale(&mut file, movie)?;
    let list = find_in(&mut file, &track, &[b"edts", b"elst"])?;
    of_edits(&bytes(&mut file, &list, 4096)?, movie_rate, rate, total)
}

/// The gap `iTunSMPB` tells (the priming, the padding, the music's length),
/// if they add up to the track's `total` at `rate`: a file cut or joined
/// since keeps its old tag. An HE-AAC's may be counted at twice the track's
/// rate, or half.
fn of_itunes([start, padding, length]: [u64; 3], rate: u64, total: u64) -> Option<Gap> {
    let sum = start.checked_add(padding)?.checked_add(length)?;
    if length == 0 || start > 16 * FRAME || padding > 16 * FRAME {
        return None;
    }
    let near = |a: u64, b: u64| a.abs_diff(b) <= 2 * FRAME;
    let rate = if total == 0 || near(sum, total) {
        rate
    } else if near(sum, total.saturating_mul(2)) {
        rate * 2
    } else if near(sum.saturating_mul(2), total) && rate.is_multiple_of(2) {
        rate / 2
    } else {
        return None;
    };
    Some(Gap { rate, start, length: Some(length), total: sum })
}

/// The gap an `elst` box tells: its one edit that shows the track (empty
/// ones, a wait before it, passed over). None for several, for another
/// speed, and for an edit of the whole track, as writers that know of no
/// priming put.
fn of_edits(list: &[u8], movie_rate: u64, rate: u64, total: u64) -> Option<Gap> {
    let long = *list.first()? == 1;
    let count = u32_at(list, 4)?;
    let mut shown = None;
    let mut at = 8;
    for _ in 0..count {
        let (length, start, speed) = if long {
            (u64_at(list, at)?, u64_at(list, at + 8)? as i64, u32_at(list, at + 16)?)
        } else {
            let start = u32_at(list, at + 4)? as i32;
            (u64::from(u32_at(list, at)?), i64::from(start), u32_at(list, at + 8)?)
        };
        at += if long { 20 } else { 12 };
        let Ok(start) = u64::try_from(start) else {
            continue;
        };
        if shown.is_some() || speed != 0x1_0000 {
            return None;
        }
        shown = Some((start, length));
    }
    let (start, length) = shown?;
    let scaled = u64::try_from(u128::from(length) * u128::from(rate) / u128::from(movie_rate)).ok()?;
    if total == 0 {
        let length = (length > 0).then_some(scaled);
        return (start > 0).then_some(Gap { rate, start, length, total });
    }
    let rest = total.checked_sub(start).filter(|&n| n > 0)?;
    // The length is rounded to the movie's tick: within one of the track's
    // end it is the end, which the track tells to the sample.
    let tick = rate.div_ceil(movie_rate);
    let whole = length == 0 || scaled.saturating_add(tick) >= rest;
    if start == 0 && whole {
        return None;
    }
    let length = Some(if whole { rest } else { scaled });
    Some(Gap { rate, start, length, total })
}

/// The first track of sound in the `moov` box.
fn sound_track(file: &mut File, moov: &Range<u64>) -> Option<Range<u64>> {
    let mut found = None;
    each(file, moov.clone(), |file, kind, body| {
        if kind == b"trak"
            && let Some(handler) = find_in(file, &body, &[b"mdia", b"hdlr"])
            && bytes(file, &handler, 12).is_some_and(|b| b.get(8..12) == Some(b"soun"))
        {
            found = Some(body);
        }
        found.is_none()
    });
    found
}

/// The units a second and the length in them of an `mvhd` or `mdhd` box.
fn scale(file: &mut File, body: Range<u64>) -> Option<(u64, u64)> {
    let head = bytes(file, &body, 32)?;
    let (rate, length) = if *head.first()? == 1 {
        (u32_at(&head, 20)?, u64_at(&head, 24)?)
    } else {
        (u32_at(&head, 12)?, u64::from(u32_at(&head, 16)?))
    };
    // A length of all ones is one not known.
    let known = length != u64::MAX && length != u64::from(u32::MAX);
    (rate > 0).then_some((u64::from(rate), if known { length } else { 0 }))
}

/// The priming, the padding and the music's length of the `iTunSMPB` tag:
/// hexadecimal numbers after a first, which is 0.
fn itunes(file: &mut File, moov: &Range<u64>) -> Option<[u64; 3]> {
    let mut meta = find_in(file, moov, &[b"udta", b"meta"])?;
    // Its version and flags, which QuickTime's own form lacks.
    if bytes(file, &meta, 8)?.get(4..8) != Some(b"hdlr") {
        meta.start += 4;
    }
    let list = find(file, meta, b"ilst")?;
    let mut found = None;
    each(file, list, |file, kind, body| {
        if kind == b"----"
            && let Some(name) = find(file, body.clone(), b"name")
            && bytes(file, &name, 64).is_some_and(|b| b.get(4..) == Some(b"iTunSMPB"))
            && let Some(data) = find(file, body, b"data")
        {
            found = bytes(file, &data, 512);
        }
        found.is_none()
    });
    let text = String::from_utf8_lossy(found?.get(8..)?).into_owned();
    let mut numbers = text.split_whitespace().map(|n| u64::from_str_radix(n, 16));
    numbers.next()?.ok()?;
    let mut next = || numbers.next()?.ok();
    Some([next()?, next()?, next()?])
}

/// Calls `see` with each box in `within`, its kind and its body, until it
/// says to stop.
fn each(file: &mut File, within: Range<u64>, mut see: impl FnMut(&mut File, &[u8; 4], Range<u64>) -> bool) {
    let mut at = within.start;
    for _ in 0..MOST {
        let Some(head) = bytes(file, &(at..within.end), 16) else { return };
        let (Some(size), Some(kind)) = (u32_at(&head, 0), head.get(4..8)) else { return };
        let kind: [u8; 4] = kind.try_into().unwrap_or_default();
        let (header, size) = match size {
            // To the end, and a length of 64 bits after the kind.
            0 => (8, within.end - at),
            1 => match u64_at(&head, 8) {
                Some(size) => (16, size),
                None => return,
            },
            n => (8, u64::from(n)),
        };
        let Some(end) = at.checked_add(size).filter(|&e| size >= header && e <= within.end) else {
            return;
        };
        if !see(file, &kind, at + header..end) {
            return;
        }
        at = end;
    }
}

/// The body of the first box of `kind` in `within`.
fn find(file: &mut File, within: Range<u64>, kind: &[u8; 4]) -> Option<Range<u64>> {
    let mut found = None;
    each(file, within, |_, k, body| {
        if k == kind {
            found = Some(body);
        }
        found.is_none()
    });
    found
}

/// The body of the box at `path`, each kind within the one before.
fn find_in(file: &mut File, within: &Range<u64>, path: &[&[u8; 4]]) -> Option<Range<u64>> {
    path.iter().try_fold(within.clone(), |within, kind| find(file, within, kind))
}

/// The first bytes of `range`, at most `most`; none if there are none.
fn bytes(file: &mut File, range: &Range<u64>, most: u64) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    file.seek(SeekFrom::Start(range.start)).ok()?;
    let length = range.end.saturating_sub(range.start).min(most);
    file.take(length).read_to_end(&mut out).ok()?;
    (!out.is_empty()).then_some(out)
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

fn u64_at(bytes: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_be_bytes(bytes.get(at..at + 8)?.try_into().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn boxed(kind: &[u8; 4], parts: &[&[u8]]) -> Vec<u8> {
        let body = parts.concat();
        [&(body.len() as u32 + 8).to_be_bytes()[..], kind, &body].concat()
    }

    fn words(values: &[u32]) -> Vec<u8> {
        values.iter().flat_map(|v| v.to_be_bytes()).collect()
    }

    /// An MP4 of a track of `total` samples at `rate`, its movie counted in
    /// milliseconds, with an edit list of `edits` and an `iTunSMPB`.
    fn mp4(rate: u32, total: u32, edits: &[(u32, i32)], smpb: Option<&str>) -> Vec<u8> {
        let mut list = words(&[0, edits.len() as u32]);
        for &(length, start) in edits {
            list.extend(words(&[length, start as u32, 0x1_0000]));
        }
        let hdlr = |kind: &[u8; 4]| boxed(b"hdlr", &[&[0; 8], kind, &[0; 12]]);
        let edts = boxed(b"edts", &[&boxed(b"elst", &[&list])]);
        let mdia = boxed(b"mdia", &[&boxed(b"mdhd", &[&words(&[0, 0, 0, rate, total, 0])]), &hdlr(b"soun")]);
        let video = boxed(b"trak", &[&boxed(b"mdia", &[&hdlr(b"vide")])]);
        let track = if edits.is_empty() { boxed(b"trak", &[&mdia]) } else { boxed(b"trak", &[&edts, &mdia]) };
        let tag = |name: &[u8], text: &str| {
            boxed(b"----", &[
                &boxed(b"mean", &[&[0; 4], b"com.apple.iTunes"]),
                &boxed(b"name", &[&[0; 4], name]),
                &boxed(b"data", &[&[0, 0, 0, 1, 0, 0, 0, 0], text.as_bytes()]),
            ])
        };
        let mut items = tag(b"iTunNORM", " 00000001 00000002");
        items.extend(smpb.map(|text| tag(b"iTunSMPB", text)).unwrap_or_default());
        let meta = boxed(b"meta", &[&[0; 4], &hdlr(b"mdir"), &boxed(b"ilst", &[&items])]);
        let mvhd = boxed(b"mvhd", &[&words(&[0, 0, 0, 1000, 0, 0])]);
        let moov = boxed(b"moov", &[&mvhd, &video, &track, &boxed(b"udta", &[&meta])]);
        [boxed(b"ftyp", &[b"M4A "]), boxed(b"mdat", &[&[0; 300]]), moov].concat()
    }

    fn read_bytes(name: &str, bytes: &[u8]) -> Option<Gap> {
        let path = std::env::temp_dir().join(format!("metalamp_mp4gap_{}_{name}", std::process::id()));
        std::fs::write(&path, bytes).unwrap();
        let gap = read(&path);
        std::fs::remove_file(&path).unwrap();
        gap
    }

    const QT: &str = " 00000000 00000840 000003C0 0000000000019000 00000000 00000000";

    #[test]
    fn itunes_tag_first() {
        // QuickTime's own file of 102400 samples; an edit list is not asked.
        let gap = read_bytes("smpb", &mp4(44100, 105_472, &[(9, 9)], Some(QT))).unwrap();
        assert_eq!(gap.trim(44100), Trim { start: 2112, length: 102_400 });
        assert_eq!(gap.delay_and_padding(), (2112, 960));
        // A file cut since: the tag no longer adds up, the edit list is asked.
        assert_eq!(read_bytes("cut", &mp4(44100, 50_000, &[], Some(QT))), None);
        let gap = read_bytes("cut2", &mp4(44100, 50_000, &[(0, 1024)], Some(QT))).unwrap();
        assert_eq!(gap.trim(44100), Trim { start: 1024, length: 48_976 });
        // Damaged text.
        assert_eq!(read_bytes("bad", &mp4(44100, 105_472, &[], Some(" 0 zz 1"))), None);
    }

    #[test]
    fn edit_list_to_the_sample() {
        // ffmpeg's: 5 s, the last frame's length told, the edit in ms.
        let gap = read_bytes("elst", &mp4(44100, 221_524, &[(5000, 1024)], None)).unwrap();
        assert_eq!(gap.trim(44100), Trim { start: 1024, length: 220_500 });
        // A length that is no whole millisecond (3.3333 s, rounded either way).
        for ms in [3333, 3334] {
            let gap = read_bytes("ms", &mp4(44100, 1024 + 147_000, &[(ms, 1024)], None)).unwrap();
            assert_eq!(gap.trim(44100).length, 147_000);
        }
        // Shorter than the track: its own length. A wait before it.
        let gap = read_bytes("short", &mp4(44100, 221_184, &[(700, -1), (4000, 1024)], None)).unwrap();
        assert_eq!(gap.trim(44100), Trim { start: 1024, length: 176_400 });
        // The whole track, two edits, past its end: nothing told.
        assert_eq!(read_bytes("whole", &mp4(44100, 220_160, &[(4993, 0)], None)), None);
        assert_eq!(read_bytes("two", &mp4(44100, 221_184, &[(10, 0), (10, 9000)], None)), None);
        assert_eq!(read_bytes("past", &mp4(44100, 1000, &[(10, 9000)], None)), None);
    }

    #[test]
    fn he_aac_in_the_samples_given() {
        // The core's samples counted: doubled, and the SBR decoder's delay.
        let gap = read_bytes("core", &mp4(24000, 51_200, &[(1000, 2112)], None)).unwrap();
        assert_eq!(gap.trim(48000), Trim { start: 2 * 2112 + 962, length: 48_000 });
        // The samples given counted: as told.
        let gap = read_bytes("full", &mp4(48000, 102_400, &[(1000, 5058)], None)).unwrap();
        assert_eq!(gap.trim(48000), Trim { start: 5058, length: 48_000 });
        // The tag in the samples given, the track in the core's.
        let tag = format!(" 0 {:X} {:X} {:X}", 5186, 1000, 102_400 - 6186);
        let gap = read_bytes("tag", &mp4(24000, 51_200, &[], Some(&tag))).unwrap();
        assert_eq!(gap.trim(48000), Trim { start: 5186, length: 96_214 });
    }

    #[test]
    fn other_files_tell_nothing() {
        assert_eq!(read_bytes("adts", &[0xff, 0xf1, 0x50, 0x80, 0x1c, 0x3f, 0xfc, 0x21, 0]), None);
        assert_eq!(read_bytes("empty", &[]), None);
        // Cut short anywhere, it does not panic.
        let whole = mp4(44100, 105_472, &[(5000, 1024)], Some(QT));
        for end in (0..whole.len()).step_by(7) {
            read_bytes("cutshort", &whole[..end]);
        }
    }
}
