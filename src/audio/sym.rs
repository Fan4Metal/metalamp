//! FLAC, Ogg (Vorbis, Opus, FLAC), AIFF and Matroska (`.mka`, `.webm`:
//! Opus, Vorbis, FLAC, PCM) decoded by Symphonia (pure Rust, linked in;
//! Opus by `symphonia-opus`) instead of Media Foundation, which has no Ogg
//! or AIFF source on Windows 10, and whose Matroska source fails on
//! Vorbis, hangs on FLAC and plays Opus 360 frames late (a Matroska of
//! another codec, AAC, is left to it: `decoder.rs`). Windows' FLAC source
//! seeks wrongly: the first blocks after `SetCurrentPosition` are those it
//! had read ahead before it, stamped with the new time (measured on an
//! image of 68 minutes: four blocks of 4096 frames, of the place it left),
//! and a seek before the first read is ignored. A CUE sheet's track must start on its sample,
//! and a seek must not play a moment of the place left; Symphonia seeks by
//! the SEEKTABLE and the frames' own numbers, to the frame holding the
//! place. Symphonia's Ogg reader finds the page by bisection and the
//! packet by the granule positions, and marks the encoder's delay (an
//! Opus's pre-skip) and padding, which the decoder cuts (gapless). An Opus
//! decoder reset by a seek must settle before the place sought: decoded
//! from a second before it (`OPUS_PREROLL`) and dropped. Every packet
//! carries the number of its first frame: the frames decoded
//! before the place sought are dropped here. Symphonia parses the user's
//! files: it runs under `guard::catch`, a panic on a damaged file is that
//! file failing, and a damaged frame is skipped, as Media Foundation does.

use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use symphonia::core::codecs::audio::well_known::CODEC_ID_OPUS;
use symphonia::core::codecs::audio::{AudioDecoder, AudioDecoderOptions};
use symphonia::core::codecs::registry::CodecRegistry;
use symphonia::core::errors::Error;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo};
use symphonia::core::io::{MediaSourceStream, MediaSourceStreamOptions};
use symphonia::core::units::{TimeBase, Timestamp};
use symphonia::default::formats::{AiffReader, FlacReader, MkvReader, OggReader};

pub struct Sym {
    /// The file, named in the log of a panic.
    path: PathBuf,
    pub rate: u32,
    pub channels: u16,
    /// The frames of the stream, when the file tells them (a FLAC's
    /// STREAMINFO, an Ogg's last granule position).
    pub frames: Option<u64>,
    stream: Stream,
}

/// What Symphonia reads with, apart from `Sym::path` (borrowed beside it
/// by `guard::catch`).
struct Stream {
    /// The file, opened again to go back to its start (a Matroska's).
    path: PathBuf,
    reader: Box<dyn FormatReader>,
    decoder: Box<dyn AudioDecoder>,
    /// The audio stream's id among the file's (an Ogg stream's serial).
    track: u32,
    channels: u16,
    frames: Option<u64>,
    /// The first frame given: those decoded before it (the rest of the
    /// packet holding the place sought, an encoder's frames before the
    /// stream's start, an Opus's pre-roll) are dropped; in the reader's
    /// time, `offset` past the frame counted from the music's start.
    from: i64,
    /// The reader's time of the music's first frame: its start plus the
    /// encoder's delay. A Vorbis's delay is marked as packets' trim, its
    /// time starting at minus the delay (0); an Opus's pre-skip only told
    /// (`Track::delay`), its time starting at 0 (the pre-skip, 312 frames
    /// from libopus), dropped here as the frames before the place sought.
    offset: u64,
    /// Frames decoded before the place sought, for the decoder to settle
    /// after its reset: an Opus's `OPUS_PREROLL`, none for the others.
    preroll: u64,
    /// For each channel given, the decoder's channel it is: an Opus of
    /// three channels or more (`opus_order`); `None` as decoded.
    order: Option<&'static [usize]>,
    /// A Matroska's: the reader's time in its ticks (a millisecond), not
    /// frames, and rounded to them; its packets give no length and no
    /// trim. Its frames are counted from the stream's first decoded (the
    /// reader's time 0 the music's start, `offset` frames in), and from
    /// the first packet after a seek, at its time (`next`).
    clock: Option<Clock>,
    /// The frame the next packet decoded starts at (a Matroska's), counted
    /// on from the packets before it; `None` after a seek, until one is
    /// decoded.
    next: Option<i64>,
    /// Sought to its end, or broken by a panic: nothing more is given.
    ended: bool,
}

/// A Matroska track's time base and the stream's rate: its ticks to
/// frames and back.
#[derive(Clone, Copy)]
struct Clock {
    base: TimeBase,
    rate: u32,
}

impl Clock {
    /// The frame at `ticks`, rounded.
    fn frames(self, ticks: i64) -> i64 {
        let n = i128::from(ticks) * i128::from(self.rate) * i128::from(self.base.numer.get());
        let d = i128::from(self.base.denom.get());
        (n + n.signum() * d / 2) as i64 / d as i64
    }

    /// The last tick at or before `frames`.
    fn ticks(self, frames: i64) -> i64 {
        let d = i128::from(self.rate) * i128::from(self.base.numer.get());
        (i128::from(frames) * i128::from(self.base.denom.get())).div_euclid(d) as i64
    }
}

/// Damaged packets in a row skipped before the file is taken as broken.
const BAD_IN_A_ROW: u32 = 64;

/// An Opus decoder's pre-roll after a seek: a second at its 48 kHz. RFC
/// 7845 (4.6) asks for 80 ms; measured (`decoder_seeks_where_asked`, the
/// error at the place against the file decoded through, of its energy):
/// none 1e-2, 80 ms 1e-4, 200 ms 4e-8, 400 ms 5e-14, a second exact, at a
/// cost of a few milliseconds (reopened, `reacquire`, in 8 ms; 21 ms 5.1).
const OPUS_PREROLL: u64 = 48000;

/// Symphonia's codecs and Opus.
static CODECS: LazyLock<CodecRegistry> = LazyLock::new(|| {
    let mut codecs = CodecRegistry::new();
    symphonia::default::register_enabled_codecs(&mut codecs);
    codecs.register_audio_decoder::<symphonia_opus::OpusDecoder>();
    codecs
});

const PANIC: &str = "symphonia: a panic on a damaged file";

/// The start of `Sym::open`'s error for a file whose container is read
/// but whose audio Symphonia has no decoder for (a Matroska of AAC, AC-3,
/// MP3): what may be left to Media Foundation. Any other error (a damaged
/// file, a panic) is the file's.
pub const NO_DECODER: &str = "symphonia: no decoder";

/// Whether the file at `path` is a FLAC (`.flac`).
pub fn is_flac(path: &Path) -> bool {
    has_extension(path, &["flac"])
}

/// Whether the file at `path` is an Ogg (`.ogg`, `.oga`, `.opus`): Vorbis,
/// Opus or FLAC in Ogg.
pub fn is_ogg(path: &Path) -> bool {
    has_extension(path, &["ogg", "oga", "opus"])
}

/// Whether the file at `path` is an AIFF (`.aiff`, `.aif`, `.aifc`): PCM,
/// big-endian, or little-endian or float in an AIFF-C.
pub fn is_aiff(path: &Path) -> bool {
    has_extension(path, &["aiff", "aif", "aifc"])
}

/// Whether the file at `path` is a Matroska of audio (`.mka`, `.webm`).
pub fn is_mkv(path: &Path) -> bool {
    has_extension(path, &["mka", "webm"])
}

/// Whether the file at `path` is decoded here, not by Media Foundation (a
/// Matroska only if its codec is one of Symphonia's: `decoder.rs`).
pub fn decodes(path: &Path) -> bool {
    is_flac(path) || is_ogg(path) || is_aiff(path) || is_mkv(path)
}

fn has_extension(path: &Path, extensions: &[&str]) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| extensions.iter().any(|x| x.eq_ignore_ascii_case(e)))
}

/// The order an Opus's channels are given in, from its `OpusHead`: for
/// each channel of the layout as Symphonia's other decoders give it
/// (WAVE's, the order of the speakers' bits: FL FR FC LFE BL BR SL SR),
/// the decoder's channel that is the speaker. symphonia-opus 0.1.3 marks
/// its channels with WAVE's positions but gives them in Opus's own order
/// (RFC 7845 5.1.1.2, Vorbis's: FL FC FR, the surrounds, LFE last), so a
/// 5.1 would play its centre on the right and its LFE behind. `None` for
/// mono and stereo, for quadraphonic (the same in both) and for the
/// families with no speakers (255: discrete; 2, 3: ambisonics).
fn opus_order(head: Option<&[u8]>) -> Option<&'static [usize]> {
    let head = head?;
    if head.len() < 19 || head[18] != 1 {
        return None;
    }
    match head[9] {
        // L C R.
        3 => Some(&[0, 2, 1]),
        // FL C FR RL RR.
        5 => Some(&[0, 2, 1, 3, 4]),
        // FL C FR RL RR LFE.
        6 => Some(&[0, 2, 1, 5, 3, 4]),
        // FL C FR SL SR RC LFE.
        7 => Some(&[0, 2, 1, 6, 5, 3, 4]),
        // FL C FR SL SR RL RR LFE.
        8 => Some(&[0, 2, 1, 7, 5, 6, 3, 4]),
        _ => None,
    }
}

/// Puts the interleaved frames of `out` in `order` (`opus_order`).
fn reorder(out: &mut [f32], order: &[usize]) {
    let mut frame = [0f32; 8];
    for chunk in out.chunks_exact_mut(order.len()) {
        frame[..chunk.len()].copy_from_slice(chunk);
        for (to, &from) in chunk.iter_mut().zip(order) {
            *to = frame[from];
        }
    }
}

fn text(e: &Error) -> String {
    format!("symphonia: {e}")
}

impl Sym {
    pub fn open(path: &Path) -> Result<Sym, String> {
        crate::guard::catch(path, || Sym::open_unguarded(path)).unwrap_or_else(|| Err(PANIC.into()))
    }

    fn open_unguarded(path: &Path) -> Result<Sym, String> {
        let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
        let stream = MediaSourceStream::new(Box::new(file), MediaSourceStreamOptions::default());
        let reader: Box<dyn FormatReader> = if is_ogg(path) {
            Box::new(OggReader::try_new(stream, FormatOptions::default()).map_err(|e| text(&e))?)
        } else if is_aiff(path) {
            Box::new(AiffReader::try_new(stream, FormatOptions::default()).map_err(|e| text(&e))?)
        } else if is_mkv(path) {
            Box::new(MkvReader::try_new(stream, FormatOptions::default()).map_err(|e| text(&e))?)
        } else {
            Box::new(FlacReader::try_new(stream, FormatOptions::default()).map_err(|e| text(&e))?)
        };
        // The first audio stream (an Ogg may carry others).
        let (track, params, mut frames, mut offset, base) = reader
            .tracks()
            .iter()
            .find_map(|t| {
                let params = t.codec_params.as_ref()?.audio()?;
                let offset = (t.start_ts.get() + i64::from(t.delay.unwrap_or(0))).max(0) as u64;
                // The track's frames counted in the reader's time, to its end.
                let frames = t.num_frames.map(|n| n.saturating_sub(offset)).filter(|&n| n > 0);
                Some((t.id, params.clone(), frames, offset, t.time_base))
            })
            .ok_or_else(|| format!("{NO_DECODER}: no audio stream of a known codec"))?;
        let opus = params.codec == CODEC_ID_OPUS;
        let clock = match (is_mkv(path), base, params.sample_rate) {
            (true, Some(base), Some(rate)) if rate > 0 => Some(Clock { base, rate }),
            _ => None,
        };
        if let Some(clock) = clock {
            // An Opus's pre-skip, its OpusHead's (the CodecDelay the reader
            // takes off its times, rounded to a tick); the length the
            // segment's (to a tick: a millisecond's padding may be left).
            offset = match (opus, params.extra_data.as_deref()) {
                (true, Some(head)) if head.len() >= 12 => u64::from(u16::from_le_bytes([head[10], head[11]])),
                _ => 0,
            };
            let info = reader.media_info();
            frames = match (info.duration, info.time_base) {
                (Some(d), Some(b)) => {
                    let ticks = i64::try_from(d.get()).unwrap_or(i64::MAX);
                    u64::try_from(Clock { base: b, rate: clock.rate }.frames(ticks)).ok().filter(|&n| n > 0)
                }
                _ => None,
            };
        }
        let preroll = if opus { OPUS_PREROLL } else { 0 };
        let order = if opus { opus_order(params.extra_data.as_deref()) } else { None };
        let decoder = CODECS
            .make_audio_decoder(&params, &AudioDecoderOptions::default())
            .map_err(|e| format!("{NO_DECODER}: {e}"))?;
        let params = decoder.codec_params();
        let rate = params.sample_rate.unwrap_or(0);
        let channels = params.channels.as_ref().map_or(0, |c| c.count()) as u16;
        if rate == 0 || channels == 0 {
            return Err("symphonia: no rate or channels".into());
        }
        Ok(Sym {
            path: path.to_path_buf(),
            rate,
            channels,
            frames,
            stream: Stream {
                path: path.to_path_buf(),
                reader,
                decoder,
                track,
                channels,
                frames,
                from: offset as i64,
                offset,
                preroll,
                order,
                clock,
                next: clock.map(|_| 0),
                ended: false,
            },
        })
    }

    /// The next frames given start at `frame` (from the stream's start);
    /// at or past its end, nothing more is given.
    pub fn seek(&mut self, frame: u64) -> Result<(), String> {
        let stream = &mut self.stream;
        crate::guard::catch(&self.path, || stream.seek(frame)).unwrap_or_else(|| {
            self.stream.ended = true;
            Err(PANIC.into())
        })
    }

    /// The next frames, interleaved; `None` at the end.
    pub fn next(&mut self) -> Result<Option<Vec<f32>>, String> {
        let stream = &mut self.stream;
        crate::guard::catch(&self.path, || stream.next()).unwrap_or_else(|| {
            self.stream.ended = true;
            Err(PANIC.into())
        })
    }
}

impl Stream {
    fn seek(&mut self, frame: u64) -> Result<(), String> {
        self.decoder.reset();
        let at = frame.saturating_add(self.offset);
        self.from = i64::try_from(at).map_err(|e| e.to_string())?;
        self.ended = self.frames.is_some_and(|n| frame >= n);
        if self.ended {
            return Ok(());
        }
        let target = at.saturating_sub(self.preroll) as i64;
        if let Some(clock) = self.clock {
            // The reader's time is the music's: 0 at `offset`.
            return self.seek_mkv(clock.ticks(target - self.offset as i64), clock);
        }
        let to = SeekTo::Timestamp { ts: Timestamp::new(target), track_id: self.track };
        self.reader.seek(SeekMode::Accurate, to).map_err(|e| text(&e))?;
        Ok(())
    }

    /// A Matroska's reader at a packet at or before the tick `want`. Its
    /// seek lands on a cluster's start right, but past one inside it
    /// (Symphonia 0.6.1: measured on ffmpeg's files, 3-5 s late, at the
    /// next cluster's start), and at 0 it skips the first packet (an
    /// Opus's, at minus its pre-skip); so it is asked for earlier places,
    /// the distance it went past doubled each time, until it lands at or
    /// before the place, and the frames to it are decoded and dropped. A
    /// place at the start, or one it cannot land before, reads the file
    /// from its start again (opened anew, a few milliseconds).
    fn seek_mkv(&mut self, want: i64, clock: Clock) -> Result<(), String> {
        self.next = None;
        let second = clock.ticks(i64::from(clock.rate)).max(1);
        let mut at = want;
        let mut back = second;
        while at > 0 {
            let to = SeekTo::Timestamp { ts: Timestamp::new(at), track_id: self.track };
            match self.reader.seek(SeekMode::Accurate, to) {
                Ok(landed) if landed.actual_ts.get() <= want => return Ok(()),
                Ok(landed) => back = back.max(landed.actual_ts.get() - want) * 2,
                Err(_) => back *= 2,
            }
            at = want - back;
        }
        let file = std::fs::File::open(&self.path).map_err(|e| e.to_string())?;
        let stream = MediaSourceStream::new(Box::new(file), MediaSourceStreamOptions::default());
        self.reader = Box::new(MkvReader::try_new(stream, FormatOptions::default()).map_err(|e| text(&e))?);
        self.next = Some(0);
        Ok(())
    }

    fn next(&mut self) -> Result<Option<Vec<f32>>, String> {
        let channels = usize::from(self.channels);
        let mut bad = 0;
        // A damaged frame or page skipped (a gap, not the track's end), so
        // long as the file is not damaged throughout.
        let mut skip = |e: &Error| {
            bad += 1;
            log::warn!("{}; skipped", text(e));
            if bad >= BAD_IN_A_ROW { Err(text(e)) } else { Ok(()) }
        };
        loop {
            if self.ended {
                return Ok(None);
            }
            let packet = match self.reader.next_packet() {
                Ok(Some(packet)) => packet,
                Ok(None) => return Ok(None),
                Err(Error::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
                    return Ok(None);
                }
                // A chained Ogg's next stream: not played, the track ends.
                Err(Error::ResetRequired) => return Ok(None),
                Err(e @ Error::DecodeError(_)) => {
                    skip(&e)?;
                    continue;
                }
                Err(e) => return Err(text(&e)),
            };
            if packet.track_id != self.track {
                continue;
            }
            let decoded = match self.decoder.decode(&packet) {
                Ok(decoded) => decoded,
                Err(e @ Error::DecodeError(_)) => {
                    skip(&e)?;
                    continue;
                }
                Err(e) => return Err(text(&e)),
            };
            if decoded.frames() == 0 {
                // A Vorbis decoder's first packet after a reset: it only
                // primes the overlap.
                continue;
            }
            let mut out: Vec<f32> = Vec::with_capacity(decoded.frames() * channels);
            decoded.copy_to_vec_interleaved(&mut out);
            if let Some(order) = self.order {
                reorder(&mut out, order);
            }
            // The packet's first frame given: its delay cut by the decoder;
            // a Matroska's counted on (`Stream::clock`).
            let first = match self.clock {
                Some(clock) => {
                    let first = self.next.unwrap_or_else(|| clock.frames(packet.pts.get()) + self.offset as i64);
                    self.next = Some(first + (out.len() / channels) as i64);
                    first
                }
                None => packet.pts.get() + packet.trim_start.get() as i64,
            };
            let early = (self.from - first).max(0) as u64;
            if early > 0 {
                let frames = (out.len() / channels) as u64;
                out.drain(..early.min(frames) as usize * channels);
            }
            // Nothing past the track's end: an Opus's padding (the last
            // page's granule position) is not trimmed by the reader.
            if let Some(n) = self.frames {
                let kept = first.max(self.from);
                let end = (self.offset + n) as i64;
                let room = (end - kept).max(0) as usize * channels;
                if room == 0 {
                    self.ended = true;
                    return Ok(None);
                }
                out.truncate(room);
            }
            if !out.is_empty() {
                return Ok(Some(out));
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn decoded_here_by_extension() {
        assert!(decodes(Path::new(r"D:\Music\a.flac")));
        assert!(decodes(Path::new(r"D:\Music\a.OGG")));
        assert!(decodes(Path::new(r"D:\Music\a.oga")));
        assert!(decodes(Path::new(r"D:\Music\a.opus")));
        assert!(decodes(Path::new(r"D:\Music\a.aif")));
        assert!(decodes(Path::new(r"D:\Music\a.AIFF")));
        assert!(decodes(Path::new(r"D:\Music\a.mka")));
        assert!(decodes(Path::new(r"D:\Music\a.webm")));
        assert!(!decodes(Path::new(r"D:\Music\a.mkv")));
        assert!(!decodes(Path::new(r"D:\Music\a.mp3")));
        assert!(is_flac(Path::new("a.FLAC")));
        assert!(!is_flac(Path::new("a.ogg")));
        assert!(!is_aiff(Path::new("a.wav")));
    }

    /// An Ogg Opus of 1.5 s (72000 frames at 48 kHz, a chirp in each
    /// channel, made by ffmpeg's libopus) is decoded to its length, its
    /// pre-skip and padding cut, its first frame the chirp's, and a seek
    /// (past the pre-roll too) gives the frames decoded through.
    #[test]
    fn ogg_opus_decodes_to_its_length_and_seeks_exactly() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/audio/chirp.opus");
        let mut sym = Sym::open(&path).unwrap();
        assert_eq!((sym.rate, sym.channels, sym.frames), (48000, 2, Some(72000)));
        let whole = all(&mut sym);
        assert_eq!(whole.len(), 72000 * 2);
        let chirp = |i: i64| {
            let t = i as f64 / 48000.0;
            (2.0 * std::f64::consts::PI * (200.0 + 400.0 * t) * t).sin()
        };
        let likeness = |shift: i64| -> f64 {
            (0..4096i64).map(|i| f64::from(whole[i as usize * 2]) * chirp(i + shift)).sum()
        };
        let best = (-64..=64).max_by(|&a, &b| likeness(a).total_cmp(&likeness(b)));
        assert_eq!(best, Some(0));
        for frame in [0usize, 1, 30_000, 50_000, 71_000] {
            sym.seek(frame as u64).unwrap();
            let given = all(&mut sym);
            assert!(given[..] == whole[frame * 2..], "from {frame}");
        }
        sym.seek(72000).unwrap();
        assert_eq!(sym.next().unwrap(), None);
    }

    /// `chirp.opus`'s packets in a Matroska (ffmpeg's `-c copy`): the same
    /// frames as from the Ogg, its pre-skip cut where the Ogg's is, though
    /// the reader's times are milliseconds; every seek exact; its length
    /// the segment's, 1508 ms (the end's padding, which the Ogg's last
    /// granule cuts, kept to it).
    #[test]
    fn matroska_opus_as_its_ogg() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/audio");
        let ogg = all(&mut Sym::open(&dir.join("chirp.opus")).unwrap());
        let mut sym = Sym::open(&dir.join("chirp.mka")).unwrap();
        assert_eq!((sym.rate, sym.channels, sym.frames), (48000, 2, Some(72384)));
        let whole = all(&mut sym);
        assert_eq!(whole.len(), 72384 * 2);
        assert!(whole[..ogg.len()] == ogg[..]);
        for frame in [0usize, 1, 700, 30_000, 50_000, 71_000] {
            sym.seek(frame as u64).unwrap();
            let given = all(&mut sym);
            assert!(given[..] == whole[frame * 2..], "from {frame}");
        }
        sym.seek(72384).unwrap();
        assert_eq!(sym.next().unwrap(), None);
    }

    /// A Matroska of a codec Symphonia does not know is `NO_DECODER` (left
    /// to Media Foundation); a damaged one is not.
    #[test]
    fn matroska_without_a_decoder_apart_from_a_damaged_one() {
        let bytes = std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/audio/chirp.mka")).unwrap();
        let dir = std::env::temp_dir().join(format!("metalamp_mkv_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let unknown = dir.join("unknown.mka");
        let at = bytes.windows(6).position(|w| w == b"A_OPUS").unwrap();
        let mut renamed = bytes.clone();
        renamed[at..at + 6].copy_from_slice(b"A_XYZW");
        std::fs::write(&unknown, renamed).unwrap();
        let e = Sym::open(&unknown).err().unwrap();
        assert!(e.starts_with(NO_DECODER), "{e}");
        let damaged = dir.join("damaged.mka");
        std::fs::write(&damaged, &bytes[..40]).unwrap();
        let e = Sym::open(&damaged).err().unwrap();
        assert!(!e.starts_with(NO_DECODER), "{e}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn matroska_clock_ticks_to_frames() {
        let clock = Clock { base: TimeBase::new(1.try_into().unwrap(), 1000.try_into().unwrap()), rate: 44100 };
        assert_eq!(clock.frames(1000), 44100);
        assert_eq!(clock.frames(1), 44);
        assert_eq!(clock.frames(-6), -265);
        assert_eq!(clock.ticks(44100), 1000);
        assert_eq!(clock.ticks(44), 0);
        assert_eq!(clock.ticks(45), 1);
        assert_eq!(clock.ticks(-1), -1);
    }

    /// A 5.1 Opus (family 1) of a tone in each speaker, as WAVE orders
    /// them: FL 200 Hz, FR 300, FC 400, LFE 50, BL 600, BR 700; given in
    /// that order, as Symphonia's other decoders give a 5.1.
    #[test]
    fn opus_surround_given_in_wave_order() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/audio/tones51.opus");
        let mut sym = Sym::open(&path).unwrap();
        assert_eq!((sym.rate, sym.channels), (48000, 6));
        let whole = all(&mut sym);
        let tones = [50.0, 200.0, 300.0, 400.0, 600.0, 700.0];
        let found: Vec<f64> = (0..6)
            .map(|c| {
                let x: Vec<f64> =
                    whole.iter().skip(c).step_by(6).skip(2400).take(19200).map(|&v| f64::from(v)).collect();
                let power = |f: f64| {
                    let w = 2.0 * std::f64::consts::PI * f / 48000.0;
                    let (re, im) = x.iter().enumerate().fold((0.0, 0.0), |(re, im), (i, v)| {
                        (re + v * (w * i as f64).cos(), im + v * (w * i as f64).sin())
                    });
                    re * re + im * im
                };
                tones.into_iter().max_by(|&a, &b| power(a).total_cmp(&power(b))).unwrap()
            })
            .collect();
        assert_eq!(found, [200.0, 300.0, 400.0, 50.0, 600.0, 700.0]);
    }

    #[test]
    fn opus_orders_by_channels_and_family() {
        let head = |channels: u8, family: u8| {
            let mut h = b"OpusHead".to_vec();
            h.extend_from_slice(&[1, channels, 0x38, 1, 0x80, 0xbb, 0, 0, 0, 0, family]);
            h
        };
        assert_eq!(opus_order(Some(&head(2, 0))), None);
        assert_eq!(opus_order(Some(&head(4, 1))), None);
        assert_eq!(opus_order(Some(&head(6, 1))), Some(&[0, 2, 1, 5, 3, 4][..]));
        assert_eq!(opus_order(Some(&head(8, 1))), Some(&[0, 2, 1, 7, 5, 6, 3, 4][..]));
        assert_eq!(opus_order(Some(&head(6, 255))), None);
        assert_eq!(opus_order(None), None);
        let mut out = vec![1.0, 3.0, 2.0, 5.0, 6.0, 4.0, 1.0, 3.0, 2.0, 5.0, 6.0, 4.0];
        reorder(&mut out, &[0, 2, 1, 5, 3, 4]);
        assert_eq!(out, [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0]);
    }

    /// An AIFF of 16-bit PCM, big-endian: the frames of 44100 Hz stereo,
    /// left `i`, right `-i` (as 16-bit samples).
    pub(crate) fn aiff(frames: u32) -> Vec<u8> {
        let mut comm = 2u16.to_be_bytes().to_vec();
        comm.extend_from_slice(&frames.to_be_bytes());
        comm.extend_from_slice(&16u16.to_be_bytes());
        // 44100 as an 80-bit extended float.
        comm.extend_from_slice(&[0x40, 0x0e, 0xac, 0x44, 0, 0, 0, 0, 0, 0]);
        let mut ssnd = vec![0u8; 8];
        for i in 0..frames {
            let v = (i % 30_000) as i16;
            ssnd.extend_from_slice(&v.to_be_bytes());
            ssnd.extend_from_slice(&(-v).to_be_bytes());
        }
        let mut body = b"AIFF".to_vec();
        for (id, chunk) in [(b"COMM", &comm), (b"SSND", &ssnd)] {
            body.extend_from_slice(id);
            body.extend_from_slice(&(chunk.len() as u32).to_be_bytes());
            body.extend_from_slice(chunk);
        }
        let mut out = b"FORM".to_vec();
        out.extend_from_slice(&(body.len() as u32).to_be_bytes());
        out.extend(body);
        out
    }

    /// An AIFF is decoded to its length and its samples, and a seek gives
    /// those of the place sought.
    #[test]
    fn aiff_decodes_and_seeks_exactly() {
        let dir = std::env::temp_dir().join(format!("metalamp_aiff_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("pcm.aif");
        std::fs::write(&path, aiff(50_000)).unwrap();
        let mut sym = Sym::open(&path).unwrap();
        assert_eq!((sym.rate, sym.channels, sym.frames), (44100, 2, Some(50_000)));
        let whole = all(&mut sym);
        assert_eq!(whole.len(), 50_000 * 2);
        let sample = |i: usize| f32::from((i % 30_000) as i16) / 32768.0;
        assert!((0..50_000).all(|i| whole[2 * i] == sample(i) && whole[2 * i + 1] == -sample(i)));
        for frame in [1usize, 4095, 31_234] {
            sym.seek(frame as u64).unwrap();
            let given = all(&mut sym);
            assert!(given[..] == whole[frame * 2..], "from {frame}");
        }
        sym.seek(50_000).unwrap();
        assert_eq!(sym.next().unwrap(), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn all(sym: &mut Sym) -> Vec<f32> {
        let mut out = Vec::new();
        while let Some(block) = sym.next().unwrap() {
            out.extend(block);
        }
        out
    }

    /// An Ogg Vorbis of 1.5 s (66150 frames, a chirp in each channel, made
    /// by ffmpeg's libvorbis) is decoded to its length, the encoder's delay
    /// and padding cut, and a seek gives the frames of the place sought,
    /// the same as decoded through.
    #[test]
    fn ogg_vorbis_decodes_to_its_length_and_seeks_exactly() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/audio/chirp.ogg");
        let mut sym = Sym::open(&path).unwrap();
        assert_eq!((sym.rate, sym.channels, sym.frames), (44100, 2, Some(66150)));
        let whole = all(&mut sym);
        assert_eq!(whole.len(), 66150 * 2);
        // The first frame given is the chirp's first: the left channel is
        // most like it unshifted.
        let chirp = |i: i64| {
            let t = i as f64 / 44100.0;
            (2.0 * std::f64::consts::PI * (200.0 + 400.0 * t) * t).sin()
        };
        let likeness = |shift: i64| -> f64 {
            (0..4096i64).map(|i| f64::from(whole[i as usize * 2]) * chirp(i + shift)).sum()
        };
        let best = (-64..=64).max_by(|&a, &b| likeness(a).total_cmp(&likeness(b)));
        assert_eq!(best, Some(0));
        for frame in [0usize, 1, 1000, 30_000, 44_100, 66_000] {
            sym.seek(frame as u64).unwrap();
            let given = all(&mut sym);
            assert_eq!(given.len(), whole.len() - frame * 2, "from {frame}");
            let first_wrong = (0..given.len()).find(|&i| given[i] != whole[frame * 2 + i]);
            assert_eq!(first_wrong, None, "from {frame}");
        }
        sym.seek(66150).unwrap();
        assert_eq!(sym.next().unwrap(), None);
    }

    /// The chirp with its last page (from byte 6940, frames 44608 on)
    /// spoilt plays what it can: the damage is not an error, and nothing
    /// panics.
    #[test]
    fn a_damaged_page_is_skipped() {
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/audio/chirp.ogg");
        let mut bytes = std::fs::read(source).unwrap();
        assert_eq!(&bytes[6940..6944], b"OggS");
        for (i, b) in bytes[7500..7700].iter_mut().enumerate() {
            *b ^= 0x5a ^ i as u8;
        }
        let dir = std::env::temp_dir().join(format!("metalamp_sym_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("damaged.ogg");
        std::fs::write(&path, &bytes).unwrap();
        let mut sym = Sym::open(&path).unwrap();
        let given = all(&mut sym);
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(given.len() >= 40_000 * 2, "{} of {}", given.len(), 66150 * 2);
    }
}
