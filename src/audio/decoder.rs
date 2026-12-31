//! A file decoded to interleaved 32-bit float by Media Foundation's source
//! reader (qrec's `trim::Sound`, for audio files): Windows' own decoders
//! for MP3, AAC (MP4 and ADTS), WMA and WAV, the reader converting their
//! output to float. FLAC, Ogg, AIFF and Matroska are Symphonia's (`sym.rs`),
//! Monkey's Audio `ape.rs`'s, DSD is made PCM in `dsd.rs`.

use std::collections::VecDeque;
use std::path::Path;

use windows::Win32::Foundation::E_FAIL;
use windows::Win32::Media::MediaFoundation::{
    IMFSourceReader, MF_MT_AUDIO_BITS_PER_SAMPLE, MF_MT_AUDIO_NUM_CHANNELS,
    MF_MT_AUDIO_SAMPLES_PER_SECOND, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE, MF_PD_DURATION,
    MF_SOURCE_READER_ALL_STREAMS,
    MF_SOURCE_READER_FIRST_AUDIO_STREAM, MF_SOURCE_READER_MEDIASOURCE,
    MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED, MF_SOURCE_READERF_ENDOFSTREAM,
    MF_SOURCE_READERF_ERROR, MFAudioFormat_AAC, MFAudioFormat_Float, MFCreateMediaType, MFCreateSourceReaderFromURL,
    MFMediaType_Audio,
};
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::core::{GUID, PCWSTR, Result};

/// One second in the 100 ns units of Media Foundation.
pub const SECOND: i64 = 10_000_000;

pub struct Decoder {
    /// None while released (`release`): the file is closed.
    reader: Option<IMFSourceReader>,
    pub rate: u32,
    pub channels: u16,
    /// The file's length in 100 ns units, 0 if it does not say.
    pub duration: i64,
    /// Samples before this time (100 ns) are dropped: what a seek asked
    /// for, as the reader starts at the frame that holds it.
    skip_to: Option<i64>,
    /// An MP3's or an AAC's music among the samples decoded (`mp3gap`,
    /// `mp4gap`): what is before and after it is the encoder's silence,
    /// cut for gapless playback.
    trim: Option<super::mp3gap::Trim>,
    /// The index of the next sample the reader gives (per channel).
    at: u64,
    /// An AAC of the reader's: a seek starts `AAC_PREROLL` earlier.
    aac: bool,
    /// The reader's time of the first sample it gives: an AAC's with an
    /// edit list is before 0 or after it, by the Windows (`origin_of`); 0
    /// for the others.
    origin: i64,
    /// The reader says 0 for the times before it (Windows 11's of an AAC
    /// with an edit list): its first blocks' are not to be gone by.
    clamped: bool,
    /// The samples (per channel) read since a seek to the start of such a
    /// file, by which its blocks' times are worked out; else none.
    counted: Option<u64>,
    /// The next block, as `next` gives it, read ahead by `prime`.
    pending: Option<Vec<f32>>,
    /// The last samples given (`TAIL` frames), by which `reacquire` finds
    /// where it was.
    tail: VecDeque<f32>,
    /// Samples given next, through the trim, as the reader's would be:
    /// those read past that place by `reacquire`; the first block, read at
    /// the opening to learn the format the decoder settles on
    /// (`first_block`).
    carry: Option<Vec<f32>>,
    /// The external input instead of a file (`Decoder::live`).
    live: Option<super::capture::Capture>,
    /// A FLAC, an Ogg, an APE or a DSD file, decoded here instead of by
    /// the reader; none while released.
    own: Option<Own>,
}

/// A file decoded here, not by the reader: each seeks to its frame.
enum Own {
    /// FLAC and Ogg Vorbis (`sym.rs`).
    Sym(Box<super::sym::Sym>),
    /// DSF and DSDIFF (`dsd.rs`).
    Dsd(Box<super::dsd::Dsd>),
    /// Monkey's Audio (`ape.rs`).
    Ape(Box<super::ape::Ape>),
}

impl Own {
    fn seek(&mut self, frame: u64) -> Result<()> {
        match self {
            Own::Sym(s) => s.seek(frame),
            Own::Dsd(d) => d.seek(frame),
            Own::Ape(a) => a.seek(frame),
        }
        .map_err(failed)
    }

    fn next(&mut self) -> Result<Option<Vec<f32>>> {
        match self {
            Own::Sym(s) => s.next(),
            Own::Dsd(d) => d.next(),
            Own::Ape(a) => a.next(),
        }
        .map_err(failed)
    }
}

/// An error of Symphonia's, `ape.rs`'s or `dsd.rs`'s as Media Foundation's are.
fn failed(message: String) -> windows::core::Error {
    windows::core::Error::new(E_FAIL, message)
}

/// The frames `Decoder::tail` keeps.
const TAIL: usize = 1024;
/// How far before where it was `reacquire` starts looking, and how much
/// it decodes looking, in seconds: Media Foundation's seek in a VBR MP3
/// lands a second or so off (measured: 1.04 s), its times after it too.
const LOOK_BACK: i64 = 4;
const LOOK_FOR: usize = 12;

/// How far before the place sought an AAC is decoded from, its samples
/// until it dropped: its overlap with the frame before and an
/// HE-AAC's bands want them. Measured (`decoder_seeks_where_asked`, the
/// error at the place, of its energy): with none 5e-3 to 2e-1; from 100 ms
/// on the same samples as decoded through, but for the noise an encoder has
/// the decoder make (PNS), which is new each time (ffmpeg's: 1e-6).
const AAC_PREROLL: i64 = SECOND / 4;
/// The most blocks read at the opening of an AAC for a time that is not 0:
/// the priming is three frames at most, but for odd files.
const MOST_AT_ZERO: usize = 18;

const STREAM: u32 = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;

impl Decoder {
    /// Media Foundation must be started on this thread (`mf::Mf`). A CUE
    /// sheet's track (`library::cue`) is its piece of its image: from its
    /// start to the next track's, its time and length its own.
    pub fn open(path: &Path) -> Result<Decoder> {
        if !crate::library::cue::is_track(path) {
            return Decoder::open_file(path);
        }
        let Some(piece) = crate::library::cue::piece(path) else {
            return Err(windows::Win32::Foundation::ERROR_FILE_NOT_FOUND.to_hresult().into());
        };
        let mut decoder = Decoder::open_file(&piece.file)?;
        decoder.cut(piece.start, piece.end, piece.per_second)?;
        Ok(decoder)
    }

    /// Only the samples from `start` to `end` (`per_second` units a second:
    /// CD frames or samples; none: to the end) are given, from the first.
    fn cut(&mut self, start: u64, end: Option<u64>, per_second: u64) -> Result<()> {
        let rate = u64::from(self.rate);
        let frames =
            |at: u64| (u128::from(at) * u128::from(rate) / u128::from(per_second.max(1))) as u64;
        let from = frames(start);
        let time = |frames: u64| {
            (i128::from(frames) * i128::from(SECOND) / i128::from(rate.max(1))) as i64
        };
        // The file's music: an MP3's without the encoder's delay and
        // padding, which the piece's place is counted in.
        let music = self.trim.unwrap_or(super::mp3gap::Trim {
            start: 0,
            length: super::mp3gap::TO_END,
        });
        let length = match end {
            Some(end) => frames(end).saturating_sub(from),
            None => music.length.saturating_sub(from),
        };
        self.duration = match end {
            Some(_) => time(length),
            None => (self.duration - time(from)).max(0),
        };
        self.trim = Some(super::mp3gap::Trim {
            start: music.start + from,
            length,
        });
        self.seek(0)
    }

    fn open_file(path: &Path) -> Result<Decoder> {
        let own = if super::sym::decodes(path) {
            match super::sym::Sym::open(path) {
                Ok(sym) => {
                    let sym = Box::new(sym);
                    Some((sym.rate, sym.channels, sym.frames, Own::Sym(sym)))
                }
                // A Matroska of a codec Symphonia lacks (AAC, AC-3, MP3):
                // Media Foundation's, its seeks those of its own source.
                // Known by its codec id, not by the error: a damaged one
                // of FLAC fails too, and Media Foundation's Matroska source
                // hangs on FLAC, the "open" thread with it.
                Err(e) if super::sym::is_mkv(path) && crate::library::mkv::left_to_media_foundation(path) => {
                    log::debug!("{e}: {} left to Media Foundation", path.display());
                    None
                }
                Err(e) => return Err(failed(e)),
            }
        } else if super::dsd::is_dsd(path) {
            let dsd = Box::new(super::dsd::Dsd::open(path).map_err(failed)?);
            Some((dsd.rate, dsd.channels, Some(dsd.frames), Own::Dsd(dsd)))
        } else if super::ape::is_ape(path) {
            let ape = Box::new(super::ape::Ape::open(path).map_err(failed)?);
            Some((ape.rate, ape.channels, Some(ape.frames), Own::Ape(ape)))
        } else {
            None
        };
        if let Some((rate, channels, frames, own)) = own {
            let duration = frames.map_or(0, |n| {
                (i128::from(n) * i128::from(SECOND) / i128::from(rate)) as i64
            });
            return Ok(Decoder {
                reader: None,
                rate,
                channels,
                duration,
                skip_to: None,
                trim: None,
                at: 0,
                aac: false,
                origin: 0,
                clamped: false,
                counted: None,
                pending: None,
                tail: VecDeque::new(),
                carry: None,
                live: None,
                own: Some(own),
            });
        }
        let url = crate::win::wide(path);
        let reader = unsafe { MFCreateSourceReaderFromURL(PCWSTR(url.as_ptr()), None)? };
        unsafe {
            reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
            reader.SetStreamSelection(STREAM, true)?;
            let float = MFCreateMediaType()?;
            float.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
            float.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_Float)?;
            reader.SetCurrentMediaType(STREAM, None, &float)?;
        }
        let (mut rate, mut channels) = format_of(&reader)?;
        let duration = unsafe {
            reader.GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &MF_PD_DURATION)
        }
        .ok()
        .and_then(|d| u64::try_from(&d).ok())
        .unwrap_or(0) as i64;
        let is_mp3 = path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("mp3"));
        // An AAC with SBR not signalled in its header (HE-AAC) is decoded
        // at twice the rate the file says, which the reader tells with the
        // first sample: read, so the output is opened for what comes. Not
        // an MP3, whose samples are counted from the start for the trim.
        let (mut first, mut origin, mut clamped) = (None, 0, false);
        let aac = is_aac(&reader);
        if !is_mp3 {
            let (block, changed) = first_block(&reader)?;
            if changed {
                (rate, channels) = format_of(&reader)?;
                log::debug!("{}: decoded as {rate} Hz, {channels} ch", path.display());
            }
            if let Some((mut floats, time)) = block {
                if aac {
                    // On to the first time that is sure to be told as it is.
                    let wide = usize::from(channels.max(1));
                    let mut told = vec![(time, 0)];
                    while told.last().is_some_and(|t| t.0 == 0) && told.len() < MOST_AT_ZERO {
                        let Some((more, time)) = read(&reader)? else { break };
                        told.push((time, (floats.len() / wide) as u64));
                        floats.extend(more);
                    }
                    origin = origin_of(&told, rate);
                    clamped = origin < 0 && time == 0;
                }
                first = Some(floats);
            }
        }
        let trim = if is_mp3 {
            let head = super::mp3gap::read_head(path);
            super::mp3gap::parse(&head).and_then(|i| super::mp3gap::trim_of(&i))
        } else if aac {
            super::mp4gap::read(path).map(|g| g.trim(rate))
        } else {
            None
        };
        // The music's length, not the encoder's padding with it (to the
        // file's end if only its start is told).
        let duration = match trim {
            Some(t) if rate > 0 => {
                let time = |n: u64| (i128::from(n) * i128::from(SECOND) / i128::from(rate)) as i64;
                if t.length == super::mp3gap::TO_END { (duration - time(t.start)).max(0) } else { time(t.length) }
            }
            _ => duration,
        };
        Ok(Decoder {
            reader: Some(reader),
            rate,
            channels,
            duration,
            skip_to: None,
            trim,
            at: 0,
            aac,
            origin,
            clamped,
            counted: None,
            pending: None,
            tail: VecDeque::new(),
            carry: first,
            live: None,
            own: None,
        })
    }

    /// The external input as a source that never ends: no length, no
    /// seek; `next` gives what has come since (often nothing).
    pub fn live(capture: super::capture::Capture) -> Decoder {
        Decoder {
            reader: None,
            rate: capture.rate,
            channels: capture.channels,
            duration: 0,
            skip_to: None,
            trim: None,
            at: 0,
            aac: false,
            origin: 0,
            clamped: false,
            counted: None,
            pending: None,
            tail: VecDeque::new(),
            carry: None,
            live: Some(capture),
            own: None,
        }
    }

    /// The external input's, if it is that.
    pub fn capture(&mut self) -> Option<&mut super::capture::Capture> {
        self.live.as_mut()
    }

    pub fn is_live(&self) -> bool {
        self.live.is_some()
    }

    /// The reader's time of the music's time `time` (both 100 ns). The
    /// music's start rounded up, so that it is that sample again
    /// (`next_block`), not the one before: a CUE sheet's track starts on
    /// its first sample.
    fn reader_time(&self, time: i64) -> i64 {
        self.origin + match self.trim {
            Some(t) if self.rate > 0 => {
                let rate = i128::from(self.rate);
                time + ((i128::from(t.start) * i128::from(SECOND) + rate - 1) / rate) as i64
            }
            _ => time,
        }
    }

    /// The file closed (its tag is being written), the format, the length
    /// and the last samples given kept; nothing is read until `reacquire`.
    pub fn release(&mut self) {
        self.reader = None;
        self.own = None;
        // Not given yet: read again with the rest.
        self.pending = None;
        self.skip_to = None;
        self.carry = None;
    }

    pub fn released(&self) -> bool {
        self.reader.is_none() && self.own.is_none() && self.live.is_none()
    }

    /// The music's time `time` (100 ns) in frames, to the nearest.
    fn frames_at(&self, time: i64) -> u64 {
        ((i128::from(time.max(0)) * i128::from(self.rate) + i128::from(SECOND / 2))
            / i128::from(SECOND)) as u64
    }

    /// The next block read from the file, with the reader's time of its
    /// first sample (none from a file decoded here, whose seek is exact).
    fn read_raw(&mut self) -> Result<Option<(Vec<f32>, Option<i64>)>> {
        if let Some(own) = &mut self.own {
            return Ok(own.next()?.map(|floats| (floats, None)));
        }
        let Some(reader) = &self.reader else {
            return Err(E_FAIL.into());
        };
        let Some((floats, mut time)) = read(reader)? else { return Ok(None) };
        if let Some(n) = &mut self.counted {
            time = self.origin + time_of(*n, self.rate);
            *n += (floats.len() / usize::from(self.channels.max(1))) as u64;
        }
        Ok(Some((floats, Some(time))))
    }

    /// The file read on from about the music's time `time` (100 ns): a
    /// file decoded here from its frame (`at` set), the reader near it.
    fn place(&mut self, time: i64) -> Result<()> {
        if self.own.is_some() {
            let frame = self.trim.map_or(0, |t| t.start) + self.frames_at(time);
            if let Some(own) = &mut self.own {
                own.seek(frame)?;
            }
            self.at = frame;
            return Ok(());
        }
        let Some(reader) = &self.reader else {
            return Err(E_FAIL.into());
        };
        let preroll = if self.aac { AAC_PREROLL } else { 0 };
        let mut position = (self.reader_time(time.max(0)) - preroll).max(self.origin.min(0));
        self.counted = None;
        if self.clamped && position < AAC_PREROLL {
            (position, self.counted) = (0, Some(0));
        }
        let position = PROPVARIANT::from(position);
        unsafe { reader.SetCurrentPosition(&GUID::zeroed(), &position)? };
        Ok(())
    }

    /// The file at `path` opened again, going on where the decoder was
    /// released, about `frames` into the music (as `seek` counts): found
    /// by the last samples it gave, decoded again from a little before
    /// (the file's tag may have grown, the audio moved; a seek by time is
    /// a second off in a VBR MP3), else by the time. Fails if it now
    /// decodes to another format.
    pub fn reacquire(&mut self, path: &Path, frames: u64) -> Result<()> {
        let fresh = Decoder::open(path)?;
        if (fresh.rate, fresh.channels) != (self.rate, self.channels) {
            return Err(E_FAIL.into());
        }
        let (at, mut tail) = (self.at, std::mem::take(&mut self.tail));
        *self = fresh;
        if frames == 0 && tail.is_empty() {
            return Ok(());
        }
        let time = i128::from(frames) * i128::from(SECOND) / i128::from(self.rate.max(1));
        if matches!(self.own, Some(Own::Ape(_))) {
            // Its seek is exact and a tag does not move its frames; looking
            // back would decode one or two frames of up to half a second
            // each on the audio thread, against its 500 ms written ahead.
            return self.seek(time as i64);
        }
        if self.find(frames, tail.make_contiguous())? {
            self.at = at;
            self.tail = tail;
            return Ok(());
        }
        log::debug!("audio: the place released not found again; by the time");
        self.seek(time as i64)
    }

    /// Decodes from `LOOK_BACK` seconds before `frames` until the samples
    /// `tail` ends with come; what follows them is carried. Whether they
    /// came within `LOOK_FOR` seconds.
    fn find(&mut self, frames: u64, tail: &[f32]) -> Result<bool> {
        let channels = usize::from(self.channels.max(1));
        if self.reader.is_none() && self.own.is_none() {
            return Ok(false);
        }
        // Too few to be sure of the place (just after a seek), or silence,
        // which any silence would match.
        if tail.len() < 256 * channels || tail.iter().all(|x| x.abs() <= 1e-6) {
            return Ok(false);
        }
        let back = i128::from(frames) * i128::from(SECOND) / i128::from(self.rate.max(1));
        let back = back as i64 - LOOK_BACK * SECOND;
        let mut buf: Vec<f32> = self.carry.take().unwrap_or_default();
        if back > 0 {
            self.place(back)?;
            buf.clear();
        }
        let limit = LOOK_FOR * self.rate as usize * channels;
        let mut searched = 0;
        loop {
            // Every place the tail may end at, among the samples so far.
            let mut end = (searched + tail.len()).max(tail.len());
            while end <= buf.len() {
                if same(&buf[end - tail.len()..end], tail) {
                    self.carry = Some(buf[end..].to_vec());
                    return Ok(true);
                }
                end += channels;
            }
            searched = (end - tail.len()).min(buf.len().saturating_sub(tail.len()));
            if buf.len() >= limit {
                // Not the same samples (an AAC's with noise substitution are
                // new each time): the closest place, if far closer than
                // any other.
                return Ok(match closest(&buf, tail, channels) {
                    Some(end) => {
                        self.carry = Some(buf[end..].to_vec());
                        true
                    }
                    None => false,
                });
            }
            match self.read_raw()? {
                Some((floats, _)) => buf.extend(floats),
                None => return Ok(false),
            }
        }
    }

    /// The next samples come from `time` (100 ns) on.
    pub fn seek(&mut self, time: i64) -> Result<()> {
        self.place(time)?;
        // The reader starts at the block that holds the time: what is
        // before it is dropped. A seek of a file decoded here is exact.
        self.skip_to = self.own.is_none().then(|| self.reader_time(time.max(0)));
        self.pending = None;
        self.carry = None;
        self.tail.clear();
        Ok(())
    }

    /// The next block read ahead, to be given by `next`: the first read
    /// after a seek takes Media Foundation 10-90 ms (measured, the file in
    /// Windows' cache), done this way on another thread than the one
    /// playing.
    pub fn prime(&mut self) -> Result<()> {
        if self.pending.is_none() {
            self.pending = self.next_block()?;
        }
        Ok(())
    }

    /// The next block of samples; `None` at the end. The external input's
    /// may be empty (nothing came since).
    pub fn next(&mut self) -> Result<Option<Vec<f32>>> {
        if let Some(capture) = &mut self.live {
            let mut block = Vec::new();
            capture.read(&mut block)?;
            return Ok(Some(block));
        }
        let block = self.next_block()?;
        if let Some(block) = &block {
            let keep = TAIL * usize::from(self.channels.max(1));
            self.tail.extend(block.iter().rev().take(keep).rev());
            let over = self.tail.len().saturating_sub(keep);
            self.tail.drain(..over);
        }
        Ok(block)
    }

    fn next_block(&mut self) -> Result<Option<Vec<f32>>> {
        if let Some(block) = self.pending.take() {
            return Ok(Some(block));
        }
        loop {
            let (mut floats, time) = match self.carry.take() {
                Some(carried) => (carried, None),
                None => match self.read_raw()? {
                    Some(read) => read,
                    None => return Ok(None),
                },
            };
            if let Some(to) = self.skip_to
                && let Some(time) = time
            {
                // What comes before the time sought, in the block that
                // holds it.
                // Times to samples to the nearest: the times are whole
                // 100 ns, a sample's a fraction off (a CUE sheet's tracks
                // meet without a sample lost or doubled).
                let channels = usize::from(self.channels.max(1));
                let samples = |time: i64| {
                    ((i128::from(time) * i128::from(self.rate) + i128::from(SECOND / 2))
                        / i128::from(SECOND)) as u64
                };
                let skip = samples((to - time).max(0)) as usize * channels;
                if skip >= floats.len() {
                    continue;
                }
                floats.drain(..skip);
                self.skip_to = None;
                // The first sample kept: the one sought, or the block's first
                // when the reader came out past it.
                self.at = samples(to.max(time) - self.origin);
            }
            let Some(trim) = self.trim else {
                return Ok(Some(floats));
            };
            // Only the music: the encoder's delay before it and its
            // padding after it are cut.
            let channels = usize::from(self.channels.max(1));
            let frames = (floats.len() / channels) as u64;
            let (from, to) = (self.at, self.at + frames);
            self.at = to;
            let end = trim.start + trim.length;
            if from >= end {
                return Ok(None);
            }
            let keep_from = trim.start.saturating_sub(from).min(frames) as usize;
            let keep_to = (end.min(to) - from) as usize;
            if keep_from >= keep_to {
                continue;
            }
            floats.truncate(keep_to * channels);
            floats.drain(..keep_from * channels);
            return Ok(Some(floats));
        }
    }
}

/// The time (100 ns) `n` samples take at `rate`, to the nearest.
fn time_of(n: u64, rate: u32) -> i64 {
    let rate = i128::from(rate.max(1));
    ((i128::from(n) * i128::from(SECOND) + rate / 2) / rate) as i64
}

/// The time of the first sample of an AAC, by the times `told` of its first
/// blocks, each with the samples before it (`Decoder::origin`). With an edit
/// list Windows 10 says the first is a frame after 0 or the priming before
/// it; Windows 11 (measured on Server 2025, 10.0.26100) counts from the
/// music and says 0 for each block before it: the first time that is not 0
/// is gone by, all being 0 taken as told.
fn origin_of(told: &[(i64, u64)], rate: u32) -> i64 {
    let Some((time, before)) = told.iter().find(|t| t.0 != 0) else { return 0 };
    let origin = time - time_of(*before, rate);
    // Times are cut to whole 100 ns.
    if origin.abs() <= 2 { 0 } else { origin }
}

/// Two runs of samples the same (a decoder gives the same floats for the
/// same frames).
fn same(a: &[f32], b: &[f32]) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() <= 1e-6)
}

/// Where in `buf` the run most like `tail` ends: its squared error under
/// 5 % of the tail's energy, and that of any place more than a block from
/// it over 30 % (measured on an AAC: 1.1 % and 94 %); else none.
fn closest(buf: &[f32], tail: &[f32], channels: usize) -> Option<usize> {
    let energy: f32 = tail.iter().map(|x| x * x).sum();
    let apart = 2048 * channels;
    let (mut best, mut at, mut second) = (f32::MAX, 0, f32::MAX);
    let mut end = tail.len();
    while end <= buf.len() {
        let mut sse = 0.0f32;
        // Given up once it is no better than the two so far.
        let bound = second.min(energy);
        for (x, y) in buf[end - tail.len()..end].iter().zip(tail) {
            sse += (x - y) * (x - y);
            if sse > bound {
                break;
            }
        }
        if sse < best {
            if end.abs_diff(at) > apart {
                second = best;
            }
            (best, at) = (sse, end);
        } else if sse < second && end.abs_diff(at) > apart {
            second = sse;
        }
        end += channels;
    }
    (best < 0.05 * energy && second > 0.3 * energy).then_some(at)
}

/// The rate and channels the reader gives now.
fn format_of(reader: &IMFSourceReader) -> Result<(u32, u16)> {
    let current = unsafe { reader.GetCurrentMediaType(STREAM)? };
    let rate = unsafe { current.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND)? };
    let channels = unsafe { current.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS)? } as u16;
    Ok((rate, channels))
}

/// Whether the reader's stream is AAC, as the file holds it.
fn is_aac(reader: &IMFSourceReader) -> bool {
    unsafe { reader.GetNativeMediaType(STREAM, 0).and_then(|t| t.GetGUID(&MF_MT_SUBTYPE)) }
        .is_ok_and(|subtype| subtype == MFAudioFormat_AAC)
}

/// Whether the reader gives 64-bit floats: a WAV of them comes as it is,
/// Media Foundation having no conversion to 32 bits (asked for 32, the
/// file is refused).
fn doubles(reader: &IMFSourceReader) -> bool {
    unsafe { reader.GetCurrentMediaType(STREAM).and_then(|t| t.GetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE)) }
        .is_ok_and(|bits| bits == 64)
}

/// A block of the reader's: its samples and the time of the first (100 ns).
type Timed = (Vec<f32>, i64);

/// The first block with its time, and whether the reader changed its format before it.
fn first_block(reader: &IMFSourceReader) -> Result<(Option<Timed>, bool)> {
    let mut changed = false;
    let block = read_with(reader, &mut |flags| {
        changed |= flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32 != 0;
    })?;
    Ok((block, changed))
}

/// The next sample's floats and time; `None` at the end. An error the
/// reader reports in its flags is an error: it gives nothing more.
fn read(reader: &IMFSourceReader) -> Result<Option<Timed>> {
    read_with(reader, &mut |_| {})
}

fn read_with(
    reader: &IMFSourceReader,
    seen: &mut dyn FnMut(u32),
) -> Result<Option<Timed>> {
    loop {
        let (mut flags, mut time, mut sample) = (0u32, 0i64, None);
        unsafe {
            reader.ReadSample(
                STREAM,
                0,
                None,
                Some(&mut flags),
                Some(&mut time),
                Some(&mut sample),
            )?
        };
        seen(flags);
        if flags & MF_SOURCE_READERF_ERROR.0 as u32 != 0 {
            return Err(E_FAIL.into());
        }
        if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
            return Ok(None);
        }
        let Some(sample) = sample else { continue };
        let buffer = unsafe { sample.ConvertToContiguousBuffer()? };
        let (mut data, mut length) = (std::ptr::null_mut(), 0u32);
        unsafe { buffer.Lock(&mut data, None, Some(&mut length))? };
        let bytes = unsafe { std::slice::from_raw_parts(data, length as usize) };
        let floats: Vec<f32> = if doubles(reader) {
            let samples = bytes.as_chunks::<8>().0.iter();
            samples.map(|b| f64::from_le_bytes(*b) as f32).collect()
        } else {
            let samples = bytes.as_chunks::<4>().0.iter();
            samples.map(|b| f32::from_le_bytes(*b)).collect()
        };
        unsafe { buffer.Unlock()? };
        return Ok(Some((floats, time)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The times two Windows gave of `chirp.m4a` (1024 of priming), and of
    /// an AAC that tells none.
    #[test]
    fn the_first_samples_time_of_an_aac() {
        // Windows 10: a frame late.
        assert_eq!(origin_of(&[(232_199, 0)], 44_100), 232_199);
        // Windows 11: 0 until the music.
        assert_eq!(origin_of(&[(0, 0), (0, 1024), (232_199, 2048)], 44_100), -232_200);
        assert_eq!(origin_of(&[(0, 0), (232_199, 1024)], 44_100), 0);
        assert_eq!(origin_of(&[(-478_911, 0)], 44_100), -478_911);
        assert_eq!(origin_of(&[(0, 0), (0, 1024)], 44_100), 0);
    }
}
