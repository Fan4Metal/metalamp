//! FLAC, Ogg Vorbis and AIFF decoded by Symphonia (pure Rust, linked in)
//! instead of Media Foundation, which has no AIFF source on Windows 10. Windows' FLAC source seeks wrongly: the first
//! blocks after `SetCurrentPosition` are those it had read ahead before
//! it, stamped with the new time (measured on an image of 68 minutes: four
//! blocks of 4096 frames, of the place it left), and a seek before the
//! first read is ignored. A CUE sheet's track must start on its sample,
//! and a seek must not play a moment of the place left; Symphonia seeks by
//! the SEEKTABLE and the frames' own numbers, to the frame holding the
//! place. Windows 10 has no Ogg source at all; Symphonia's finds the page
//! by bisection and the packet by the granule positions, and marks the
//! encoder's delay and padding, which its Vorbis decoder cuts (gapless).
//! Every packet carries the number of its first frame: the frames decoded
//! before the place sought are dropped here. Symphonia parses the user's
//! files: it runs under `guard::catch`, a panic on a damaged file is that
//! file failing, and a damaged frame is skipped, as Media Foundation does.

use std::path::{Path, PathBuf};

use symphonia::core::codecs::audio::{AudioDecoder, AudioDecoderOptions};
use symphonia::core::errors::Error;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo};
use symphonia::core::io::{MediaSourceStream, MediaSourceStreamOptions};
use symphonia::core::units::Timestamp;
use symphonia::default::formats::{AiffReader, FlacReader, OggReader};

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
    reader: Box<dyn FormatReader>,
    decoder: Box<dyn AudioDecoder>,
    /// The audio stream's id among the file's (an Ogg stream's serial).
    track: u32,
    channels: u16,
    frames: Option<u64>,
    /// The first frame given: those decoded before it (the rest of the
    /// packet holding the place sought, an encoder's frames before the
    /// stream's start) are dropped.
    from: i64,
    /// Sought to its end, or broken by a panic: nothing more is given.
    ended: bool,
}

/// Damaged packets in a row skipped before the file is taken as broken.
const BAD_IN_A_ROW: u32 = 64;

const PANIC: &str = "symphonia: a panic on a damaged file";

/// Whether the file at `path` is a FLAC (`.flac`).
pub fn is_flac(path: &Path) -> bool {
    has_extension(path, &["flac"])
}

/// Whether the file at `path` is an Ogg (`.ogg`, `.oga`): Vorbis, or FLAC
/// in Ogg; Opus is not decoded.
pub fn is_ogg(path: &Path) -> bool {
    has_extension(path, &["ogg", "oga"])
}

/// Whether the file at `path` is an AIFF (`.aiff`, `.aif`, `.aifc`): PCM,
/// big-endian, or little-endian or float in an AIFF-C.
pub fn is_aiff(path: &Path) -> bool {
    has_extension(path, &["aiff", "aif", "aifc"])
}

/// Whether the file at `path` is decoded here, not by Media Foundation.
pub fn decodes(path: &Path) -> bool {
    is_flac(path) || is_ogg(path) || is_aiff(path)
}

fn has_extension(path: &Path, extensions: &[&str]) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| extensions.iter().any(|x| x.eq_ignore_ascii_case(e)))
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
        } else {
            Box::new(FlacReader::try_new(stream, FormatOptions::default()).map_err(|e| text(&e))?)
        };
        // The first audio stream (an Ogg may carry others).
        let (track, params, frames) = reader
            .tracks()
            .iter()
            .find_map(|t| {
                let params = t.codec_params.as_ref()?.audio()?;
                Some((t.id, params.clone(), t.num_frames.filter(|&n| n > 0)))
            })
            .ok_or("symphonia: no audio stream")?;
        let decoder = symphonia::default::get_codecs()
            .make_audio_decoder(&params, &AudioDecoderOptions::default())
            .map_err(|e| text(&e))?;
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
                reader,
                decoder,
                track,
                channels,
                frames,
                from: 0,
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
        self.from = i64::try_from(frame).map_err(|e| e.to_string())?;
        self.ended = self.frames.is_some_and(|n| frame >= n);
        if self.ended {
            return Ok(());
        }
        let to = SeekTo::Timestamp {
            ts: Timestamp::new(self.from),
            track_id: self.track,
        };
        self.reader.seek(SeekMode::Accurate, to).map_err(|e| text(&e))?;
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
            // The packet's first frame given: its delay cut by the decoder.
            let first = packet.pts.get() + packet.trim_start.get() as i64;
            let early = (self.from - first).max(0) as u64;
            if early > 0 {
                let frames = (out.len() / channels) as u64;
                out.drain(..early.min(frames) as usize * channels);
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
        assert!(decodes(Path::new(r"D:\Music\a.aif")));
        assert!(decodes(Path::new(r"D:\Music\a.AIFF")));
        assert!(!decodes(Path::new(r"D:\Music\a.mp3")));
        assert!(!decodes(Path::new(r"D:\Music\a.opus")));
        assert!(is_flac(Path::new("a.FLAC")));
        assert!(!is_flac(Path::new("a.ogg")));
        assert!(!is_aiff(Path::new("a.wav")));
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
