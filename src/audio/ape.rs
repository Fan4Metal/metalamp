//! Monkey's Audio (`.ape`), decoded by the `ape-decoder` crate (pure Rust,
//! versions 3.95 and later: older files are refused). Neither Media
//! Foundation nor Symphonia reads it.
//!
//! An APE file is frames that are decoded each whole and alone: 73 728
//! samples of a channel up to Normal (1.7 s at 44.1 kHz), four times that
//! at Extra High and sixteen at Insane (27 s), whose decoding takes up to
//! half a second (measured: Insane 24-bit 96 kHz, 22 times as fast as it
//! plays). The audio thread keeps the device 60 ms ahead, so the frames are
//! decoded on a thread of their own ("ape"), about `AHEAD_S` ahead of what
//! is taken, and given in blocks of `BLOCK` frames. Opening decodes nothing
//! (a seek often follows: the frame of the start would be decoded for
//! nothing), the thread starts at the first `next` or at a seek, and a seek
//! does not wait for it: the first `next` after it does, which the "open"
//! thread does (`Decoder::prime`), not the audio thread, for a file played
//! or preloaded and a seek it is asked.
//!
//! A seek decodes the frame that holds the place and drops what is before
//! it: exact, so a CUE sheet's tracks in an APE image meet without a sample
//! lost or doubled. A frame that does not decode (its CRC wrong) is given
//! as silence of its length, so the times after it stay right; a file cut
//! short plays to where it is cut.

use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};

use ape_decoder::{ApeDecoder, ApeError};

type Reader = ApeDecoder<BufReader<File>>;

/// Frames a block given.
const BLOCK: usize = 4096;

/// How far ahead the frames are decoded, in seconds: more than a frame's
/// decoding takes, which is what is left to play while the next is
/// decoded.
const AHEAD_S: u64 = 2;

/// Frames that fail one after another before the file is given up on.
const BAD_IN_A_ROW: u32 = 3;

const PANIC: &str = "ape: a panic on a damaged file";

/// Whether the file at `path` is a Monkey's Audio file (`.ape`).
pub fn is_ape(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("ape"))
}

/// What the header says of the samples and the frames.
#[derive(Clone, Copy, Debug)]
struct Format {
    channels: u16,
    bits: u16,
    /// 32-bit samples that are floats (a float WAV's).
    float: bool,
    /// Frames (samples of a channel) of each APE frame but the last.
    per_frame: u64,
    last_frame: u64,
    total_frames: u32,
}

impl Format {
    /// Frames of the APE frame `index`.
    fn frames_of(&self, index: u32) -> u64 {
        if index + 1 == self.total_frames { self.last_frame } else { self.per_frame }
    }
}

pub struct Ape {
    pub rate: u32,
    pub channels: u16,
    pub frames: u64,
    path: PathBuf,
    format: Format,
    /// The file as opened, until the thread starts: from its start at the
    /// first `next`, or from the place of a seek.
    unstarted: Option<Reader>,
    /// The thread decoding from the place sought; none at the end.
    worker: Option<Worker>,
}

/// The decoding thread's blocks. Dropped, the thread stops: at once if it
/// waits to give a block, after the frame it is decoding if not, reading
/// nothing more.
struct Worker {
    blocks: Receiver<Result<Vec<f32>, String>>,
    stop: Arc<AtomicBool>,
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
    }
}

fn open_reader(path: &Path) -> Result<Reader, String> {
    let file = File::open(path).map_err(|e| format!("ape: {e}"))?;
    crate::guard::catch(path, || ApeDecoder::new(BufReader::new(file)))
        .ok_or_else(|| PANIC.to_owned())?
        .map_err(|e| format!("ape: {e}"))
}

impl Ape {
    pub fn open(path: &Path) -> Result<Ape, String> {
        let reader = open_reader(path)?;
        let info = reader.info();
        if info.sample_rate == 0
            || info.channels == 0
            || !matches!(info.bits_per_sample, 8 | 16 | 24 | 32)
            || info.blocks_per_frame == 0
        {
            return Err(format!(
                "ape: {} Hz, {} channels, {} bits, {} a frame not decoded",
                info.sample_rate, info.channels, info.bits_per_sample, info.blocks_per_frame
            ));
        }
        let format = Format {
            channels: info.channels,
            bits: info.bits_per_sample,
            float: info.is_floating_point,
            per_frame: u64::from(info.blocks_per_frame),
            last_frame: u64::from(info.final_frame_blocks),
            total_frames: info.total_frames,
        };
        Ok(Ape {
            rate: info.sample_rate,
            channels: info.channels,
            frames: info.total_samples,
            path: path.to_owned(),
            format,
            unstarted: Some(reader),
            worker: None,
        })
    }

    /// The next frames given start at `frame`; at or past the end, nothing
    /// more is given. The thread decoding them is started, not waited for.
    pub fn seek(&mut self, frame: u64) -> Result<(), String> {
        let reader = self.unstarted.take();
        self.start(reader, frame)
    }

    /// The next frames, interleaved; `None` at the end. Waits for the
    /// thread: the frame of the place is decoded first.
    pub fn next(&mut self) -> Result<Option<Vec<f32>>, String> {
        if let Some(reader) = self.unstarted.take() {
            self.start(Some(reader), 0)?;
        }
        let Some(worker) = &mut self.worker else {
            return Ok(None);
        };
        match worker.blocks.recv() {
            Ok(Ok(block)) => Ok(Some(block)),
            Ok(Err(e)) => {
                self.worker = None;
                Err(e)
            }
            Err(_) => {
                self.worker = None;
                Ok(None)
            }
        }
    }

    /// A thread decoding from `frame` (`reader` its file, or the file
    /// opened again); its blocks are waited for by `next`.
    fn start(&mut self, reader: Option<Reader>, frame: u64) -> Result<(), String> {
        self.worker = None;
        if frame >= self.frames {
            return Ok(());
        }
        let reader = match reader {
            Some(reader) => reader,
            None => open_reader(&self.path)?,
        };
        let index = (frame / self.format.per_frame) as u32;
        let skip = (frame % self.format.per_frame) as usize;
        let ahead = (AHEAD_S as usize * self.rate as usize).div_ceil(BLOCK).max(2);
        let (tx, blocks) = sync_channel(ahead);
        let stop = Arc::new(AtomicBool::new(false));
        let (format, path, stopped) = (self.format, self.path.clone(), stop.clone());
        std::thread::Builder::new()
            .name("ape".into())
            .spawn(move || decode(reader, format, &path, index, skip, &tx, &stopped))
            .map_err(|e| format!("ape: {e}"))?;
        // Nothing decoded (a file cut short before the place): `next`
        // finds the thread gone, the end.
        self.worker = Some(Worker { blocks, stop });
        Ok(())
    }
}

/// The "ape" thread: the frames from `index` decoded and given in blocks,
/// the first `skip` frames of the first dropped, until the end, `stop`, or
/// no one taking them.
fn decode(
    mut reader: Reader,
    format: Format,
    path: &Path,
    mut index: u32,
    mut skip: usize,
    tx: &SyncSender<Result<Vec<f32>, String>>,
    stop: &AtomicBool,
) {
    let channels = usize::from(format.channels);
    let mut bad = 0;
    while index < format.total_frames && !stop.load(Relaxed) {
        let floats = match crate::guard::catch(path, || reader.decode_frame(index)) {
            Some(Ok(pcm)) => {
                bad = 0;
                floats(&pcm, format.bits, format.float)
            }
            Some(Err(ApeError::Io(e))) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
                log::warn!("{}: cut short in frame {index}", path.display());
                return;
            }
            Some(Err(e @ (ApeError::InvalidChecksum | ApeError::DecodingError(_))))
                if bad + 1 < BAD_IN_A_ROW =>
            {
                bad += 1;
                log::warn!("{}: frame {index}: {e}; silent", path.display());
                vec![0.0; format.frames_of(index) as usize * channels]
            }
            Some(Err(e)) => {
                let _ = tx.send(Err(format!("ape: frame {index}: {e}")));
                return;
            }
            None => {
                let _ = tx.send(Err(PANIC.into()));
                return;
            }
        };
        let from = (skip * channels).min(floats.len());
        skip = 0;
        for block in floats[from..].chunks(BLOCK * channels) {
            if tx.send(Ok(block.to_vec())).is_err() {
                return;
            }
        }
        index += 1;
    }
}

/// A frame's samples, as the decoder gives them (a WAV's: little-endian,
/// 8-bit unsigned), as floats of full scale 1.
fn floats(pcm: &[u8], bits: u16, float: bool) -> Vec<f32> {
    match bits {
        8 => pcm.iter().map(|&b| (f32::from(b) - 128.0) / 128.0).collect(),
        16 => pcm
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| f32::from(i16::from_le_bytes(*b)) / 32_768.0)
            .collect(),
        24 => pcm
            .as_chunks::<3>()
            .0
            .iter()
            .map(|b| (i32::from_le_bytes([0, b[0], b[1], b[2]]) >> 8) as f32 / 8_388_608.0)
            .collect(),
        _ => pcm
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| {
                let v = u32::from_le_bytes(*b);
                if float {
                    f32::from_bits(float_bits(v))
                } else {
                    v as i32 as f32 / 2_147_483_648.0
                }
            })
            .collect(),
    }
}

/// A float sample's bits from the integer Monkey's Audio keeps it as (its
/// `CFloatTransform`, its own inverse; the decoder leaves it undone).
fn float_bits(v: u32) -> u32 {
    let mut out = v & 0xC3FF_FFFF;
    out |= !(v & 0x3C00_0000) ^ 0xC3FF_FFFF;
    if out & 0x8000_0000 != 0 {
        out = !out | 0x8000_0000;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn testfile(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/audio").join(name)
    }

    /// Every frame of the file, decoded through.
    fn all(ape: &mut Ape) -> Vec<f32> {
        let mut out = Vec::new();
        while let Some(block) = ape.next().unwrap() {
            assert!(block.len() <= BLOCK * usize::from(ape.channels));
            out.extend(block);
        }
        out
    }

    /// FNV-1a of the samples as 16-bit integers, little-endian.
    fn fnv(samples: &[f32]) -> u64 {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for &s in samples {
            let v = (s * 32_768.0) as i16;
            for b in v.to_le_bytes() {
                h ^= u64::from(b);
                h = h.wrapping_mul(0x0100_0000_01b3);
            }
        }
        h
    }

    #[test]
    fn by_extension() {
        assert!(is_ape(Path::new("a/Album.ape")));
        assert!(is_ape(Path::new("a/Album.APE")));
        assert!(!is_ape(Path::new("a/Album.flac")));
        assert!(!is_ape(Path::new("ape")));
    }

    /// chirp.ape (a sweep of 100 Hz to 3 kHz at 100 of 32 768, 8 kHz, mono,
    /// 16-bit, Normal: three frames; made by oxideav-ape's encoder) decodes
    /// to the WAV it was made from.
    #[test]
    fn decodes_as_its_source() {
        let mut ape = Ape::open(&testfile("chirp.ape")).unwrap();
        assert_eq!((ape.rate, ape.channels, ape.frames), (CHIRP.0, CHIRP.1, CHIRP.2));
        assert_eq!(ape.format.total_frames, 3);
        let samples = all(&mut ape);
        assert_eq!(samples.len() as u64, ape.frames);
        assert_eq!(fnv(&samples), CHIRP.3);
    }

    /// The rate, channels, frames and FNV-1a of chirp.ape's source.
    const CHIRP: (u32, u16, u64, u64) = (8000, 1, 160_000, 0xce64_c45e_c27d_339b);

    /// A seek gives the frames decoded through from there: inside the
    /// first frame, on a frame's start, inside the last, at the end.
    #[test]
    fn seeks_exactly() {
        let path = testfile("chirp.ape");
        let whole = all(&mut Ape::open(&path).unwrap());
        let mut ape = Ape::open(&path).unwrap();
        for at in [0u64, 1, 1000, 73_727, 73_728, 100_000, 147_456, 159_999] {
            ape.seek(at).unwrap();
            let block = ape.next().unwrap().unwrap();
            let at = at as usize;
            assert_eq!(block[..], whole[at..at + block.len()], "at {at}");
        }
        ape.seek(160_000).unwrap();
        assert!(ape.next().unwrap().is_none());
        // On from a seek to the end, nothing lost between the frames.
        ape.seek(70_000).unwrap();
        assert_eq!(all(&mut ape)[..], whole[70_000..]);
    }

    /// Released and opened again (tags written while it plays), it goes on
    /// at the frame it had given: by a seek, not by looking back for its
    /// last samples (`Decoder::reacquire`).
    #[test]
    fn reacquired_where_it_was() {
        use crate::audio::decoder::Decoder;
        let path = testfile("chirp.ape");
        let whole = all(&mut Ape::open(&path).unwrap());
        let mut decoder = Decoder::open(&path).unwrap();
        let mut given = 0;
        while given < 80_000 {
            given += decoder.next().unwrap().unwrap().len();
        }
        decoder.release();
        decoder.reacquire(&path, given as u64).unwrap();
        let block = decoder.next().unwrap().unwrap();
        assert_eq!(block[..], whole[given..given + block.len()]);
    }

    /// Dropped mid-file, the decoding thread stops and lets the file go.
    #[test]
    fn dropped_while_decoding() {
        let path = testfile("chirp.ape");
        for _ in 0..20 {
            let mut ape = Ape::open(&path).unwrap();
            ape.next().unwrap();
            drop(ape);
        }
    }

    #[test]
    fn samples_to_floats() {
        assert_eq!(floats(&[0, 128, 255], 8, false), [-1.0, 0.0, 127.0 / 128.0]);
        assert_eq!(floats(&[0x00, 0x80, 0xff, 0x7f], 16, false), [-1.0, 32_767.0 / 32_768.0]);
        assert_eq!(floats(&[0, 0, 0x80, 1, 0, 0], 24, false), [-1.0, 1.0 / 8_388_608.0]);
        assert_eq!(floats(&[0, 0, 0, 0x80], 32, false), [-1.0]);
        // The transform is its own inverse.
        for v in [0u32, 1, 0x3f80_0000, 0xbf80_0000, 0x1234_5678, 0xffff_ffff] {
            assert_eq!(float_bits(float_bits(v)), v);
        }
    }
}
