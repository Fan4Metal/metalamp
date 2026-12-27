//! DSD, the one-bit stream of a SACD, in its two files: DSF (Sony's,
//! `.dsf`) and DSDIFF (Philips', `.dff`), plain or, a DSDIFF, of DST (the
//! SACD's lossless compression: frames of 1/75 s, each decoded alone by the
//! `dst-decoder` crate, a port of Philips' reference decoder, found by the file's `DSTI` index or else by walking its
//! `DSTF` chunks). Neither Media Foundation nor Symphonia reads them.
//!
//! The stream is made PCM here by one low-pass FIR filter that keeps a
//! bit in `decimation` (`Dsd::rate`: DSD's rate halved down to 88.2 kHz,
//! 96 kHz for a stream of the 48 kHz family): a Kaiser-windowed sinc of
//! 32 taps a bit kept (1024 of DSD64), cut off at 0.375 of the PCM rate
//! (33 kHz), flat to 25 kHz and 90 dB down from 41 kHz, where DSD's shaped
//! noise climbs. The filter is summed a byte at a time: for each of its
//! bytes a table of the 256 values the byte's eight bits give (the
//! dsd2pcm way), so a PCM sample of DSD64 costs 128 additions. The level is
//! DSD's own, a stream of ones full scale (a SACD's 0 dB is half of it).
//!
//! Each PCM frame is the filter centred on its place in the stream, the
//! stream silent before its start and after its end: a seek is exact (a
//! CUE sheet's tracks meet without a sample lost or doubled), and the
//! decoding is the same however it is cut into blocks.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// DSD's silence: as many ones as zeros, the byte encoders write for it.
const SILENCE: u8 = 0x69;

/// The PCM rate is DSD's halved until it would go under this.
const LEAST_RATE: u32 = 88_200;

/// Taps of the filter for each bit a PCM sample keeps.
const TAPS_PER_BIT: usize = 32;

/// Where the filter is cut off, of the PCM rate.
const CUTOFF: f64 = 0.375;

/// The Kaiser window's beta: about 90 dB down in the stop band.
const BETA: f64 = 9.0;

/// PCM frames a block given.
const BLOCK: u64 = 4096;

/// The largest ID3v2 tag read (its pictures with it).
const MOST_TAG: u64 = 64 << 20;

/// How the channels' bytes lie in the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Layout {
    /// DSDIFF: a byte of each channel in turn, the earliest bit the
    /// highest.
    Interleaved,
    /// DSF: `block` bytes of each channel in turn; the earliest bit the
    /// lowest, unless `msb_first` (8 bits a sample in its header).
    Blocks { block: u64, msb_first: bool },
    /// DSDIFF of DST: `DSTF` chunks from `data` to `end` (the `DST `
    /// chunk), each a frame of 1/75 s decoding to bytes as `Interleaved`;
    /// `index`: where the `DSTI` chunk is and its length.
    Dst { end: u64, index: Option<(u64, u64)> },
}

/// What a DSD file's header says.
#[derive(Clone, Debug, PartialEq)]
pub struct Info {
    /// Bits a second of a channel: 2 822 400 for DSD64.
    pub rate: u32,
    pub channels: u16,
    /// Bits of a channel.
    pub samples: u64,
    layout: Layout,
    /// Where the stream starts in the file.
    data: u64,
    /// The stream's bytes of a channel.
    bytes: u64,
    /// Where an ID3v2 tag is in the file and its length: a DSF's at its
    /// metadata pointer, a DSDIFF's in an `ID3 ` chunk (foobar2000's and
    /// JRiver's, not in the standard).
    pub tag: Option<(u64, u64)>,
    /// A DSDIFF's own title and artist (`DIIN`: `DITI`, `DIAR`).
    pub title: String,
    pub artist: String,
    /// Each channel's speaker, as its bit of WAVE's channel mask (0 the
    /// front left, 2 the centre, 3 the LFE, 4 and 5 the back or sides): a
    /// DSF's by its channel type, a DSDIFF's by its `CHNL` ids. Empty when
    /// the file does not say or says something else.
    speakers: Vec<u8>,
}

impl Info {
    /// The length in milliseconds.
    pub fn duration_ms(&self) -> u64 {
        (u128::from(self.samples) * 1000 / u128::from(self.rate.max(1))) as u64
    }

    /// Whether the stream is DST, compressed.
    pub fn is_dst(&self) -> bool {
        matches!(self.layout, Layout::Dst { .. })
    }

    /// Bits of the stream a PCM frame keeps one of, a power of two.
    pub fn decimation(&self) -> u32 {
        let mut d = 8;
        while self.rate / (d * 2) >= LEAST_RATE {
            d *= 2;
        }
        d
    }

    /// The channels given and where each of the file's goes among them.
    /// The output takes its speakers from the count alone (mono, stereo,
    /// 3.0, quad, 5.0, 5.1: `output::float_format`): the file's channels
    /// are put in that layout's order, and a layout of another kind (a
    /// DSF's 3.1, front left, right, centre and LFE, not quad) goes out as
    /// 5.1 with its missing speakers silent. Unknown speakers, or a
    /// speaker twice: the file's order, as it is.
    pub fn placing(&self) -> (u16, Vec<usize>) {
        let n = usize::from(self.channels);
        let same = (self.channels, (0..n).collect());
        if n < 3 || self.speakers.len() != n {
            return same;
        }
        let mask = self.speakers.iter().fold(0u32, |m, &b| m | 1 << b);
        if mask.count_ones() as usize != n || mask & !0x3f != 0 {
            return same;
        }
        let usual = [0, 0, 0, 0x7, 0x33, 0x37, 0x3f].get(n).copied().unwrap_or(0);
        if mask == usual {
            // Each to its rank among the speakers, WAVE's order.
            let rank = |b: u8| (mask & ((1 << b) - 1)).count_ones() as usize;
            (self.channels, self.speakers.iter().map(|&b| rank(b)).collect())
        } else {
            (6, self.speakers.iter().map(|&b| usize::from(b)).collect())
        }
    }
}

/// A DSF's speakers by its channel type (1 to 7).
fn dsf_speakers(kind: u32) -> Vec<u8> {
    match kind {
        1 => vec![2],
        2 => vec![0, 1],
        3 => vec![0, 1, 2],
        4 => vec![0, 1, 4, 5],
        5 => vec![0, 1, 2, 3],
        6 => vec![0, 1, 2, 4, 5],
        7 => vec![0, 1, 2, 3, 4, 5],
        _ => Vec::new(),
    }
}

/// A DSDIFF's speaker by its `CHNL` id.
fn dff_speaker(id: &[u8]) -> Option<u8> {
    match id {
        b"SLFT" | b"MLFT" => Some(0),
        b"SRGT" | b"MRGT" => Some(1),
        b"C   " => Some(2),
        b"LFE " => Some(3),
        b"LS  " => Some(4),
        b"RS  " => Some(5),
        _ => None,
    }
}

/// Whether the file at `path` is a DSD file (`.dsf`, `.dff`).
pub fn is_dsd(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("dsf") || e.eq_ignore_ascii_case("dff"))
}

fn invalid(message: &str) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, message.to_owned())
}

/// The header of the DSD file at `path`. A file not of a stream this
/// decodes is `InvalidData`.
pub fn info(path: &Path) -> std::io::Result<Info> {
    let mut file = File::open(path)?;
    let len = file.metadata()?.len();
    let mut id = [0u8; 4];
    file.read_exact(&mut id)?;
    file.seek(SeekFrom::Start(0))?;
    let info = match &id {
        b"DSD " => dsf(&mut file, len)?,
        b"FRM8" => dff(&mut file, len)?,
        _ => return Err(invalid("not a DSD file")),
    };
    // DSD64 to DSD1024 of either family; channels of a SACD (5.1).
    if !(705_600..=50_000_000).contains(&info.rate) {
        return Err(invalid("a DSD rate out of range"));
    }
    if !(1..=8).contains(&info.channels) {
        return Err(invalid("DSD channels out of range"));
    }
    Ok(info)
}

fn u32_le(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap_or_default())
}

fn u64_le(b: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(b[at..at + 8].try_into().unwrap_or_default())
}

/// A DSF: its `DSD ` chunk (28 bytes), `fmt ` (52) and `data` chunks.
fn dsf(file: &mut File, len: u64) -> std::io::Result<Info> {
    let mut head = [0u8; 28 + 52 + 12];
    file.read_exact(&mut head)?;
    let tag_at = u64_le(&head, 20);
    let fmt = &head[28..];
    if &fmt[..4] != b"fmt " || u64_le(fmt, 4) != 52 {
        return Err(invalid("a DSF without its fmt chunk"));
    }
    if u32_le(fmt, 16) != 0 {
        return Err(invalid("a DSF of another format than raw DSD"));
    }
    let speakers = dsf_speakers(u32_le(fmt, 20));
    let channels = u32_le(fmt, 24);
    let rate = u32_le(fmt, 28);
    let bits = u32_le(fmt, 32);
    let samples = u64_le(fmt, 36);
    let block = u64::from(u32_le(fmt, 44));
    let data = &head[80..];
    if &data[..4] != b"data" || block == 0 || !(bits == 1 || bits == 8) {
        return Err(invalid("a DSF without its data chunk"));
    }
    let tag = (tag_at > 0 && tag_at < len).then(|| (tag_at, len - tag_at));
    Ok(Info {
        rate,
        channels: channels.min(u32::from(u16::MAX)) as u16,
        samples,
        layout: Layout::Blocks {
            block,
            msb_first: bits == 8,
        },
        data: 92,
        bytes: samples.div_ceil(8),
        tag,
        title: String::new(),
        artist: String::new(),
        speakers,
    })
}

/// A chunk of a DSDIFF: its id, where its content starts, its length.
fn chunks(file: &mut File, from: u64, to: u64) -> std::io::Result<Vec<([u8; 4], u64, u64)>> {
    let mut out = Vec::new();
    let mut at = from;
    while at.saturating_add(12) <= to {
        file.seek(SeekFrom::Start(at))?;
        let mut head = [0u8; 12];
        file.read_exact(&mut head)?;
        let id: [u8; 4] = head[..4].try_into().unwrap_or_default();
        let size = u64::from_be_bytes(head[4..].try_into().unwrap_or_default());
        // A chunk said to go past the end (a file cut short) ends there.
        let size = size.min(to - at - 12);
        out.push((id, at + 12, size));
        at = at + 12 + size + (size & 1);
    }
    Ok(out)
}

/// A DSDIFF: `FRM8` holding `PROP` (the rate, the channels, the
/// compression), `DSD ` (the stream) or `DST ` (`FRTE`, the frames, first;
/// then a `DSTF` chunk a frame) with its index `DSTI`, and maybe `DIIN` and
/// `ID3 `.
fn dff(file: &mut File, len: u64) -> std::io::Result<Info> {
    let mut head = [0u8; 16];
    file.read_exact(&mut head)?;
    if &head[12..] != b"DSD " {
        return Err(invalid("a DSDIFF of another form"));
    }
    let size = u64::from_be_bytes(head[4..12].try_into().unwrap_or_default());
    let end = 12u64.saturating_add(size).min(len);
    let (mut rate, mut channels, mut dsd) = (0u32, 0u16, true);
    let mut speakers = Vec::new();
    let mut stream: Option<(u64, u64)> = None;
    // The `DST ` chunk and the `DSTI` one: where each starts, its length.
    let mut dst: Option<(u64, u64)> = None;
    let mut index: Option<(u64, u64)> = None;
    let (mut tag, mut title, mut artist) = (None, String::new(), String::new());
    let read = |file: &mut File, at: u64, n: u64| -> std::io::Result<Vec<u8>> {
        let mut bytes = Vec::new();
        file.seek(SeekFrom::Start(at))?;
        file.take(n.min(1 << 16)).read_to_end(&mut bytes)?;
        Ok(bytes)
    };
    for (id, at, size) in chunks(file, 16, end)? {
        match &id {
            b"PROP" => {
                if read(file, at, 4)? != b"SND " {
                    continue;
                }
                for (id, at, size) in chunks(file, at + 4, at + size)? {
                    let bytes = read(file, at, size)?;
                    match (&id, bytes.len()) {
                        (b"FS  ", 4..) => {
                            rate = u32::from_be_bytes(bytes[..4].try_into().unwrap_or_default());
                        }
                        (b"CHNL", 2..) => {
                            channels = u16::from_be_bytes([bytes[0], bytes[1]]);
                            speakers = bytes[2..]
                                .as_chunks::<4>()
                                .0
                                .iter()
                                .map(|id| dff_speaker(id))
                                .collect::<Option<Vec<u8>>>()
                                .unwrap_or_default();
                        }
                        (b"CMPR", 4..) => dsd = &bytes[..4] == b"DSD ",
                        _ => {}
                    }
                }
            }
            b"DSD " => stream = Some((at, size)),
            b"DST " => dst = Some((at, size)),
            b"DSTI" => index = Some((at, size)),
            b"DIIN" => {
                for (id, at, size) in chunks(file, at, at + size)? {
                    let bytes = read(file, at, size)?;
                    let text = || {
                        let n = u32::from_be_bytes(bytes.get(..4)?.try_into().ok()?) as usize;
                        let text = bytes.get(4..4 + n.min(bytes.len() - 4))?;
                        Some(crate::library::cue::text_of(text).trim().to_owned())
                    };
                    match &id {
                        b"DITI" => title = text().unwrap_or_default(),
                        b"DIAR" => artist = text().unwrap_or_default(),
                        _ => {}
                    }
                }
            }
            b"ID3 " | b"id3 " => tag = Some((at, size)),
            _ => {}
        }
    }
    if let (false, Some((at, size))) = (dsd, dst) {
        // `FRTE`: the frames (u32) and their rate a second (u16, 75).
        let head = read(file, at, 18)?;
        if head.len() < 18 || &head[..4] != b"FRTE" {
            return Err(invalid("a DST stream without its frame count"));
        }
        let frames = u64::from(u32::from_be_bytes(head[12..16].try_into().unwrap_or_default()));
        let per_second = u64::from(u16::from_be_bytes([head[16], head[17]]));
        if per_second != 75 {
            return Err(invalid("a DST stream not of 75 frames a second"));
        }
        let samples = frames * u64::from(rate) / 75;
        return Ok(Info {
            rate,
            channels,
            samples,
            layout: Layout::Dst {
                end: at + size,
                index,
            },
            data: at,
            bytes: samples / 8,
            tag,
            title,
            artist,
            speakers,
        });
    }
    if !dsd {
        return Err(invalid("a DSDIFF of DST without its frames"));
    }
    let (data, size) = stream.ok_or_else(|| invalid("a DSDIFF without its stream"))?;
    let per_channel = size / u64::from(channels.max(1));
    Ok(Info {
        rate,
        channels,
        samples: per_channel * 8,
        layout: Layout::Interleaved,
        data,
        bytes: per_channel,
        tag,
        title,
        artist,
        speakers,
    })
}

/// The ID3v2 tag of the DSD file at `path` as it is in the file (its
/// header, frames, footer), if it has one.
pub fn tag(path: &Path, info: &Info) -> std::io::Result<Option<Vec<u8>>> {
    let Some((at, room)) = info.tag else {
        return Ok(None);
    };
    // A chunk shorter than a tag's own header holds none (the header
    // would be read past it, and its length less 10 would wrap).
    if room < 10 {
        return Ok(None);
    }
    let mut file = File::open(path)?;
    file.seek(SeekFrom::Start(at))?;
    let mut head = [0u8; 10];
    if file.read_exact(&mut head).is_err() || &head[..3] != b"ID3" {
        return Ok(None);
    }
    let synchsafe = head[6..10]
        .iter()
        .fold(0u64, |n, &b| (n << 7) | u64::from(b & 0x7f));
    let footer = if head[5] & 0x10 != 0 { 10 } else { 0 };
    let length = (10 + synchsafe + footer).min(room).min(MOST_TAG);
    let mut bytes = head.to_vec();
    file.take(length - 10).read_to_end(&mut bytes)?;
    Ok(Some(bytes))
}

/// The filter's tables: for each of its bytes, the sum of its eight taps
/// for each value of the byte (a one adds a tap, a zero takes it away).
fn tables(decimation: u32) -> Vec<[f32; 256]> {
    let taps = TAPS_PER_BIT * decimation as usize;
    let cutoff = CUTOFF / f64::from(decimation);
    let middle = (taps - 1) as f64 / 2.0;
    let i0 = |x: f64| {
        // The modified Bessel function of the first kind, order 0.
        let (mut sum, mut term, mut k) = (1.0, 1.0, 1.0);
        while term > sum * 1e-12 {
            term *= (x / (2.0 * k)) * (x / (2.0 * k));
            sum += term;
            k += 1.0;
        }
        sum
    };
    let mut h: Vec<f64> = (0..taps)
        .map(|n| {
            let t = n as f64 - middle;
            let x = 2.0 * std::f64::consts::PI * cutoff * t;
            let sinc = if x == 0.0 { 1.0 } else { x.sin() / x };
            let r = t / middle;
            sinc * i0(BETA * (1.0 - r * r).max(0.0).sqrt())
        })
        .collect();
    let sum: f64 = h.iter().sum();
    for x in &mut h {
        *x /= sum;
    }
    h.as_chunks::<8>()
        .0
        .iter()
        .map(|taps| {
            std::array::from_fn(|byte| {
                let value: f64 = (0..8)
                    .map(|bit| {
                        let one = byte >> (7 - bit) & 1 == 1;
                        if one { taps[bit] } else { -taps[bit] }
                    })
                    .sum();
                value as f32
            })
        })
        .collect()
}

/// A DSD file decoded to PCM.
pub struct Dsd {
    file: File,
    info: Info,
    /// The PCM given: its rate, channels and frames.
    pub rate: u32,
    pub channels: u16,
    pub frames: u64,
    tables: Vec<[f32; 256]>,
    /// Where each of the file's channels goes among those given
    /// (`Info::placing`).
    slots: Vec<usize>,
    /// Bytes of a channel from one PCM frame to the next.
    step: u64,
    /// The next frame given.
    next: u64,
    /// Each channel's bytes held, from its byte `at` (before 0: silence
    /// before the start), the earliest bit the highest.
    held: Vec<Vec<u8>>,
    at: i64,
    /// A DST stream's frames and decoder.
    dst: Option<Box<Dst>>,
}

/// The largest `DSTI` index read: 12 bytes a frame, 75 frames a second.
const MOST_INDEX: u64 = 128 << 20;

/// A DST stream: where each frame is, the decoder, the frame decoded last
/// (a block of PCM begins in the frame the one before ended in).
struct Dst {
    /// The file, named in the log of a panic.
    path: std::path::PathBuf,
    decoder: dst_decoder::decoder::DstDecoder,
    rate: u32,
    channels: usize,
    /// Bytes of a channel a frame (4704 of DSD64).
    per_channel: usize,
    /// Each frame's place in the file and length (its `DSTF` chunk's).
    frames: Vec<(u64, u32)>,
    coded: Vec<u8>,
    /// The frame `last` decoded: a byte of each channel in turn.
    decoded: Vec<u8>,
    last: Option<usize>,
}

impl Dst {
    fn open(file: &mut File, path: &Path, info: &Info) -> std::io::Result<Dst> {
        let Layout::Dst { end, index } = info.layout else {
            return Err(invalid("not a DST stream"));
        };
        let channels = usize::from(info.channels);
        let decoder = dst_decoder::decoder::DstDecoder::new(channels, info.rate as usize)
            .map_err(|e| invalid(&format!("DST: {e}")))?;
        let bytes = decoder.dsd_frame_bytes();
        let len = file.metadata()?.len();
        let mut frames = match index {
            Some((at, size)) => indexed(file, at, size, len)?,
            None => Vec::new(),
        };
        if frames.is_empty() {
            log::debug!("dst: no index (DSTI) to be used; the frames found by their chunks");
            frames = walked(file, info.data, end)?;
        }
        Ok(Dst {
            path: path.to_path_buf(),
            decoded: vec![SILENCE; bytes],
            decoder,
            rate: info.rate,
            channels,
            per_channel: bytes / channels,
            frames,
            coded: Vec::new(),
            last: None,
        })
    }

    /// The frame `n` decoded; silence for a frame that is not there or
    /// cannot be decoded (damaged: a gap, not the stream's end). The decoder
    /// parses the user's file: under `guard::catch`, made anew after a panic.
    fn frame(&mut self, file: &mut File, n: usize) -> std::io::Result<&[u8]> {
        if self.last == Some(n) {
            return Ok(&self.decoded);
        }
        self.last = None;
        let decoded = match self.frames.get(n) {
            Some(&(at, length)) => {
                file.seek(SeekFrom::Start(at))?;
                self.coded.clear();
                file.take(u64::from(length)).read_to_end(&mut self.coded)?;
                let (decoder, coded, decoded) = (&mut self.decoder, &self.coded, &mut self.decoded);
                match crate::guard::catch(&self.path, || decoder.decode_frame(coded, decoded)) {
                    Some(done) => done.map(|_| ()).map_err(|e| e.to_string()),
                    None => {
                        if let Ok(fresh) = dst_decoder::decoder::DstDecoder::new(self.channels, self.rate as usize) {
                            self.decoder = fresh;
                        }
                        Err("a panic".to_owned())
                    }
                }
            }
            None => Err("not in the file".to_owned()),
        };
        if let Err(e) = decoded {
            log::warn!("dst: frame {n}: {e}; silence");
            self.decoded.fill(SILENCE);
        }
        self.last = Some(n);
        Ok(&self.decoded)
    }
}

/// The frames a `DSTI` chunk at `at` of `size` bytes lists: none when
/// it is too long or names a place past the file's end.
fn indexed(file: &mut File, at: u64, size: u64, len: u64) -> std::io::Result<Vec<(u64, u32)>> {
    if size > MOST_INDEX {
        return Ok(Vec::new());
    }
    file.seek(SeekFrom::Start(at))?;
    let mut bytes = Vec::new();
    file.take(size).read_to_end(&mut bytes)?;
    let frames: Vec<(u64, u32)> = bytes
        .as_chunks::<12>()
        .0
        .iter()
        .map(|e| {
            let at = u64::from_be_bytes(e[..8].try_into().unwrap_or_default());
            (at, u32::from_be_bytes(e[8..].try_into().unwrap_or_default()))
        })
        .collect();
    let fits = frames
        .iter()
        .all(|&(at, length)| at.checked_add(u64::from(length)).is_some_and(|e| e <= len));
    Ok(if fits { frames } else { Vec::new() })
}

/// The frames of the `DST ` chunk from `from` to `end`, by walking its
/// chunks (a `DSTF` a frame, maybe a `DSTC` checksum after each).
fn walked(file: &mut File, from: u64, end: u64) -> std::io::Result<Vec<(u64, u32)>> {
    use std::io::BufReader;
    file.seek(SeekFrom::Start(from))?;
    let mut reader = BufReader::with_capacity(1 << 20, &mut *file);
    let mut frames = Vec::new();
    let mut at = from;
    while at.saturating_add(12) <= end {
        let mut head = [0u8; 12];
        if reader.read_exact(&mut head).is_err() {
            break;
        }
        let size = u64::from_be_bytes(head[4..].try_into().unwrap_or_default());
        let size = size.min(end - at - 12);
        if &head[..4] == b"DSTF" {
            frames.push((at + 12, size.min(u64::from(u32::MAX)) as u32));
        }
        let skip = size + (size & 1);
        reader.seek_relative(skip as i64)?;
        at = at + 12 + skip;
    }
    Ok(frames)
}

impl Dsd {
    pub fn open(path: &Path) -> Result<Dsd, String> {
        let info = info(path).map_err(|e| format!("dsd: {e}"))?;
        let mut file = File::open(path).map_err(|e| format!("dsd: {e}"))?;
        let dst = match info.layout {
            Layout::Dst { .. } => Some(Box::new(Dst::open(&mut file, path, &info).map_err(|e| format!("dsd: {e}"))?)),
            _ => None,
        };
        let decimation = info.decimation();
        let (channels, slots) = info.placing();
        Ok(Dsd {
            file,
            rate: info.rate / decimation,
            channels,
            frames: info.samples / u64::from(decimation),
            tables: tables(decimation),
            slots,
            step: u64::from(decimation / 8),
            next: 0,
            held: vec![Vec::new(); usize::from(info.channels)],
            at: 0,
            dst,
            info,
        })
    }

    /// The next frames given start at `frame`; at or past the end, nothing
    /// more is given.
    pub fn seek(&mut self, frame: u64) -> Result<(), String> {
        self.next = frame.min(self.frames);
        Ok(())
    }

    /// The next frames, interleaved; `None` at the end.
    pub fn next(&mut self) -> Result<Option<Vec<f32>>, String> {
        if self.next >= self.frames {
            return Ok(None);
        }
        let n = BLOCK.min(self.frames - self.next);
        let width = self.tables.len() as i64;
        let step = self.step as i64;
        let first = self.next as i64 * step - width / 2;
        let end = (self.next + n - 1) as i64 * step - width / 2 + width;
        self.hold(first, end).map_err(|e| format!("dsd: {e}"))?;
        let channels = usize::from(self.channels);
        let mut out = vec![0f32; n as usize * channels];
        for (&c, held) in self.slots.iter().zip(&self.held) {
            let bytes = &held[..];
            for k in 0..n as usize {
                let window = &bytes[k * step as usize..][..width as usize];
                // Four sums, so that the additions need not wait on one
                // another.
                let mut sums = [0f32; 4];
                let (quads, rest) = window.as_chunks::<4>();
                let (table_quads, table_rest) = self.tables.as_chunks::<4>();
                for (q, t) in quads.iter().zip(table_quads) {
                    for i in 0..4 {
                        sums[i] += t[i][usize::from(q[i])];
                    }
                }
                for (b, t) in rest.iter().zip(table_rest) {
                    sums[0] += t[usize::from(*b)];
                }
                out[k * channels + c] = (sums[0] + sums[1]) + (sums[2] + sums[3]);
            }
        }
        self.next += n;
        Ok(Some(out))
    }

    /// Each channel's bytes from `first` to `end` held: those already
    /// held kept, the rest read.
    fn hold(&mut self, first: i64, end: i64) -> std::io::Result<()> {
        let have = self.held[0].len() as i64;
        if first < self.at || first > self.at + have {
            for held in &mut self.held {
                held.clear();
            }
            self.at = first;
        } else {
            let gone = (first - self.at) as usize;
            for held in &mut self.held {
                held.drain(..gone);
            }
            self.at = first;
        }
        let from = self.at + self.held[0].len() as i64;
        if end > from {
            let more = self.read(from, end)?;
            for (held, more) in self.held.iter_mut().zip(more) {
                held.extend(more);
            }
        }
        Ok(())
    }

    /// Each channel's bytes from `from` to `end`: silence outside the
    /// stream, and where the file is cut short.
    fn read(&mut self, from: i64, end: i64) -> std::io::Result<Vec<Vec<u8>>> {
        // The file's channels, not those given.
        let channels = usize::from(self.info.channels);
        let n = (end - from) as usize;
        let mut out = vec![vec![SILENCE; n]; channels];
        let lo = from.max(0) as u64;
        let hi = (end.max(0) as u64).min(self.info.bytes);
        if lo >= hi {
            return Ok(out);
        }
        let offset = (lo as i64 - from) as usize;
        let count = (hi - lo) as usize;
        match self.info.layout {
            Layout::Interleaved => {
                let start = self.info.data + lo * channels as u64;
                let bytes = self.read_at(start, count * channels)?;
                for (i, frame) in bytes.chunks_exact(channels).enumerate() {
                    for (c, &b) in frame.iter().enumerate() {
                        out[c][offset + i] = b;
                    }
                }
            }
            Layout::Dst { .. } => {
                let Some(dst) = self.dst.as_mut() else {
                    return Ok(out);
                };
                let per = dst.per_channel as u64;
                let mut at = lo;
                while at < hi {
                    let (n, within) = (at / per, at % per);
                    let run = (per - within).min(hi - at) as usize;
                    let frame = dst.frame(&mut self.file, n as usize)?;
                    let target = offset + (at - lo) as usize;
                    for (i, bytes) in frame.chunks_exact(channels).skip(within as usize).take(run).enumerate() {
                        for (c, &b) in bytes.iter().enumerate() {
                            out[c][target + i] = b;
                        }
                    }
                    at += run as u64;
                }
            }
            Layout::Blocks { block, msb_first } => {
                let (g0, g1) = (lo / block, (hi - 1) / block);
                let group = block * channels as u64;
                let bytes = self.read_at(self.info.data + g0 * group, ((g1 - g0 + 1) * group) as usize)?;
                for (c, out) in out.iter_mut().enumerate() {
                    let mut at = lo;
                    while at < hi {
                        let within = at % block;
                        let run = (block - within).min(hi - at);
                        let source = ((at / block - g0) * group + c as u64 * block + within) as usize;
                        let target = offset + (at - lo) as usize;
                        out[target..target + run as usize]
                            .copy_from_slice(&bytes[source..source + run as usize]);
                        at += run;
                    }
                    if !msb_first {
                        for b in &mut out[offset..offset + count] {
                            *b = b.reverse_bits();
                        }
                    }
                }
            }
        }
        Ok(out)
    }

    /// `count` bytes of the file from `at`; silence for what is past its
    /// end.
    fn read_at(&mut self, at: u64, count: usize) -> std::io::Result<Vec<u8>> {
        self.file.seek(SeekFrom::Start(at))?;
        let mut bytes = Vec::with_capacity(count);
        (&mut self.file).take(count as u64).read_to_end(&mut bytes)?;
        bytes.resize(count, SILENCE);
        Ok(bytes)
    }
}

/// DSD files written for tests, of streams made here.
#[cfg(test)]
pub mod testing {
    /// A DSD64 stream of `seconds` of a sine in each channel (`hz`, of
    /// amplitude `level`) by a second-order sigma-delta modulator: each
    /// channel's bits, the earliest first.
    pub fn stream(hz: &[f64], level: f64, seconds: f64) -> Vec<Vec<bool>> {
        let rate = 2_822_400.0;
        let n = (seconds * rate) as usize;
        hz.iter()
            .map(|&f| {
                let (mut a, mut b, mut y) = (0.0f64, 0.0f64, 0.0f64);
                (0..n)
                    .map(|i| {
                        let x = level * (2.0 * std::f64::consts::PI * f * i as f64 / rate).sin();
                        a += x - y;
                        b += a - y;
                        let one = b >= 0.0;
                        y = if one { 1.0 } else { -1.0 };
                        one
                    })
                    .collect()
            })
            .collect()
    }

    /// The bits as bytes, the earliest bit the highest (`msb`) or lowest.
    fn bytes(bits: &[bool], msb: bool) -> Vec<u8> {
        bits.chunks(8)
            .map(|c| {
                c.iter().enumerate().fold(0u8, |byte, (i, &one)| {
                    let shift = if msb { 7 - i } else { i };
                    byte | (u8::from(one) << shift)
                })
            })
            .collect()
    }

    /// A DSDIFF of the stream, with `DIIN`'s title and artist.
    pub fn dff(stream: &[Vec<bool>], title: &str, artist: &str) -> Vec<u8> {
        dff_of(stream, title, artist, None)
    }

    /// A DSDIFF of the stream as DST, each frame stored plainly (a frame
    /// may be: a zero byte, then its bytes), with its `DSTI` index or not.
    pub fn dff_dst(stream: &[Vec<bool>], indexed: bool) -> Vec<u8> {
        dff_of(stream, "", "", Some(indexed))
    }

    fn dff_of(stream: &[Vec<bool>], title: &str, artist: &str, dst: Option<bool>) -> Vec<u8> {
        let chunk = |id: &[u8], content: &[u8]| {
            let mut out = id.to_vec();
            out.extend_from_slice(&(content.len() as u64).to_be_bytes());
            out.extend_from_slice(content);
            if content.len() % 2 == 1 {
                out.push(0);
            }
            out
        };
        let channels = stream.len();
        let mut prop = b"SND ".to_vec();
        prop.extend(chunk(b"FS  ", &2_822_400u32.to_be_bytes()));
        let mut chnl = (channels as u16).to_be_bytes().to_vec();
        for c in 0..channels {
            chnl.extend_from_slice(if c == 0 { b"SLFT" } else { b"SRGT" });
        }
        prop.extend(chunk(b"CHNL", &chnl));
        prop.extend(chunk(b"CMPR", match dst {
            None => b"DSD \x0enot compressed\x00",
            Some(_) => b"DST \x0bDST Encoded",
        }));
        let per: Vec<Vec<u8>> = stream.iter().map(|s| bytes(s, true)).collect();
        let mut data = Vec::new();
        for i in 0..per[0].len() {
            for p in &per {
                data.push(p[i]);
            }
        }
        let text = |s: &str| {
            let mut out = (s.len() as u32).to_be_bytes().to_vec();
            out.extend_from_slice(s.as_bytes());
            out
        };
        let mut diin = chunk(b"DIAR", &text(artist));
        diin.extend(chunk(b"DITI", &text(title)));
        let mut form = b"DSD ".to_vec();
        form.extend(chunk(b"FVER", &[1, 5, 0, 0]));
        form.extend(chunk(b"PROP", &prop));
        match dst {
            None => form.extend(chunk(b"DSD ", &data)),
            Some(indexed) => {
                let per_frame = 2_822_400 / 75 / 8 * channels;
                let frames = data.len().div_ceil(per_frame);
                // The DST chunk's content in the file: after FRM8's 12
                // bytes, the form so far and its own 12.
                let start = 12 + form.len() + 12;
                let mut frte = (frames as u32).to_be_bytes().to_vec();
                frte.extend_from_slice(&75u16.to_be_bytes());
                let mut body = chunk(b"FRTE", &frte);
                let mut index = Vec::new();
                for f in data.chunks(per_frame) {
                    let mut frame = vec![0u8];
                    frame.extend_from_slice(f);
                    index.extend_from_slice(&((start + body.len() + 12) as u64).to_be_bytes());
                    index.extend_from_slice(&(frame.len() as u32).to_be_bytes());
                    body.extend(chunk(b"DSTF", &frame));
                }
                form.extend(chunk(b"DST ", &body));
                if indexed {
                    form.extend(chunk(b"DSTI", &index));
                }
            }
        }
        form.extend(chunk(b"DIIN", &diin));
        chunk(b"FRM8", &form)
    }

    /// A DSF of the stream (blocks of 4096 bytes, the earliest bit the
    /// lowest), `tag` (an ID3v2 tag) at its end.
    pub fn dsf(stream: &[Vec<bool>], tag: Option<&[u8]>) -> Vec<u8> {
        let block = 4096usize;
        let channels = stream.len();
        let samples = stream[0].len();
        let per: Vec<Vec<u8>> = stream.iter().map(|s| bytes(s, false)).collect();
        let groups = per[0].len().div_ceil(block);
        let mut data = Vec::new();
        for g in 0..groups {
            for p in &per {
                let mut part = p[(g * block).min(p.len())..((g + 1) * block).min(p.len())].to_vec();
                part.resize(block, 0);
                data.extend(part);
            }
        }
        let tag = tag.unwrap_or_default();
        let total = 28 + 52 + 12 + data.len() + tag.len();
        let mut out = b"DSD ".to_vec();
        out.extend_from_slice(&28u64.to_le_bytes());
        out.extend_from_slice(&(total as u64).to_le_bytes());
        let pointer = if tag.is_empty() { 0 } else { total - tag.len() };
        out.extend_from_slice(&(pointer as u64).to_le_bytes());
        out.extend_from_slice(b"fmt ");
        out.extend_from_slice(&52u64.to_le_bytes());
        for v in [1u32, 0, channels as u32, channels as u32, 2_822_400, 1] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out.extend_from_slice(&(samples as u64).to_le_bytes());
        out.extend_from_slice(&(block as u32).to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&((12 + data.len()) as u64).to_le_bytes());
        out.extend(data);
        out.extend_from_slice(tag);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(dsd: &mut Dsd) -> Vec<f32> {
        let mut out = Vec::new();
        while let Some(block) = dsd.next().unwrap() {
            out.extend(block);
        }
        out
    }

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("metalamp_dsd_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn dsd_by_extension() {
        assert!(is_dsd(Path::new(r"D:\Music\a.dsf")));
        assert!(is_dsd(Path::new(r"D:\Music\a.DFF")));
        assert!(!is_dsd(Path::new(r"D:\Music\a.flac")));
    }

    #[test]
    fn rates_halved_to_88_or_96_khz() {
        let at = |rate| Info {
            rate,
            channels: 2,
            samples: 0,
            layout: Layout::Interleaved,
            data: 0,
            bytes: 0,
            tag: None,
            title: String::new(),
            artist: String::new(),
            speakers: Vec::new(),
        };
        assert_eq!(at(2_822_400).decimation(), 32);
        assert_eq!(at(5_644_800).decimation(), 64);
        assert_eq!(at(11_289_600).decimation(), 128);
        assert_eq!(at(3_072_000).decimation(), 32);
        assert_eq!(3_072_000 / 32, 96_000);
    }

    /// The filter passes the music's band whole and stops what DSD's noise
    /// is above it: its response at a frequency, of the PCM rate.
    #[test]
    fn the_filter_keeps_the_band_and_stops_the_noise() {
        let decimation = 32;
        let tables = tables(decimation);
        assert_eq!(tables.len(), 128);
        // The taps again: half the difference of a byte with the tap's bit
        // and without.
        let taps: Vec<f64> = tables
            .iter()
            .flat_map(|t| (0..8).map(move |bit| f64::from(t[0x80 >> bit] - t[0]) / 2.0))
            .collect();
        let response = |hz: f64| {
            let w = 2.0 * std::f64::consts::PI * hz / 2_822_400.0;
            let (re, im) = taps.iter().enumerate().fold((0.0, 0.0), |(re, im), (n, h)| {
                (re + h * (w * n as f64).cos(), im - h * (w * n as f64).sin())
            });
            20.0 * (re * re + im * im).sqrt().log10()
        };
        for hz in [0.0, 1000.0, 10_000.0, 20_000.0] {
            assert!(response(hz).abs() < 0.01, "{hz} Hz: {} dB", response(hz));
        }
        assert!(response(25_000.0).abs() < 0.1);
        for hz in [44_100.0, 50_000.0, 68_200.0, 100_000.0, 500_000.0] {
            assert!(response(hz) < -85.0, "{hz} Hz: {} dB", response(hz));
        }
    }

    /// A DSDIFF and a DSF of the same stream (a sine of 1 kHz on the left,
    /// 3 kHz on the right) decode to the same frames, the sines as they
    /// were, and a seek gives the frames of the place sought.
    #[test]
    fn both_files_decode_to_the_sines_and_seek_exactly() {
        let dir = temp_dir("decode");
        let level = 0.4;
        let stream = testing::stream(&[1000.0, 3000.0], level, 0.5);
        let (dff, dsf) = (dir.join("a.dff"), dir.join("a.dsf"));
        std::fs::write(&dff, testing::dff(&stream, "Title", "Artist")).unwrap();
        std::fs::write(&dsf, testing::dsf(&stream, None)).unwrap();
        let mut a = Dsd::open(&dff).unwrap();
        let mut b = Dsd::open(&dsf).unwrap();
        assert_eq!((a.rate, a.channels, a.frames), (88_200, 2, 44_100));
        assert_eq!((b.rate, b.channels, b.frames), (88_200, 2, 44_100));
        let whole = all(&mut a);
        assert_eq!(whole.len(), 44_100 * 2);
        assert_eq!(whole, all(&mut b));
        // Away from the ends (the stream's start and end are silence
        // around it), each channel is its sine.
        for (c, hz) in [(0, 1000.0), (1, 3000.0)] {
            let mut worst = 0f64;
            for k in 1000..43_000 {
                let t = k as f64 / 88_200.0;
                let sine = level * (2.0 * std::f64::consts::PI * hz * t).sin();
                worst = worst.max((f64::from(whole[k * 2 + c]) - sine).abs());
            }
            assert!(worst < 0.002, "channel {c}: off by {worst}");
        }
        for frame in [0u64, 1, 17, 4095, 4096, 30_000, 44_090] {
            a.seek(frame).unwrap();
            let given = all(&mut a);
            assert_eq!(given[..], whole[frame as usize * 2..], "from {frame}");
        }
        a.seek(44_100).unwrap();
        assert_eq!(a.next().unwrap(), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn headers_and_tags() {
        let dir = temp_dir("tags");
        let stream = testing::stream(&[1000.0], 0.3, 0.1);
        let dff = dir.join("a.dff");
        std::fs::write(&dff, testing::dff(&stream, "Тема", "Artist")).unwrap();
        let info = info(&dff).unwrap();
        assert_eq!((info.rate, info.channels, info.samples), (2_822_400, 1, 282_240));
        assert_eq!((info.title.as_str(), info.artist.as_str()), ("Тема", "Artist"));
        assert_eq!(info.duration_ms(), 100);
        assert_eq!(tag(&dff, &info).unwrap(), None);
        let id3 = b"ID3\x04\x00\x00\x00\x00\x00\x05abcde".to_vec();
        let dsf = dir.join("a.dsf");
        std::fs::write(&dsf, testing::dsf(&stream, Some(&id3))).unwrap();
        let info = super::info(&dsf).unwrap();
        assert_eq!((info.rate, info.channels, info.samples), (2_822_400, 1, 282_240));
        assert_eq!(tag(&dsf, &info).unwrap(), Some(id3));
        // Not DSD, and DST without its frames: refused.
        let junk = dir.join("junk.dsf");
        std::fs::write(&junk, b"RIFF not a DSD file at all").unwrap();
        assert_eq!(super::info(&junk).unwrap_err().kind(), std::io::ErrorKind::InvalidData);
        let dst = dir.join("dst.dff");
        let bytes = testing::dff(&stream, "", "");
        let at = bytes.windows(4).position(|w| w == b"CMPR").unwrap() + 12;
        let mut bytes = bytes;
        bytes[at..at + 4].copy_from_slice(b"DST ");
        std::fs::write(&dst, bytes).unwrap();
        assert!(Dsd::open(&dst).err().unwrap().contains("DST"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Each channel goes to its speaker: the usual layout of a count in
    /// WAVE's order, another one as 5.1, unknown speakers as they are.
    #[test]
    fn channels_go_to_their_speakers() {
        let with = |speakers: Vec<u8>| Info {
            rate: 2_822_400,
            channels: speakers.len() as u16,
            samples: 0,
            layout: Layout::Interleaved,
            data: 0,
            bytes: 0,
            tag: None,
            title: String::new(),
            artist: String::new(),
            speakers,
        };
        assert_eq!(with(dsf_speakers(2)).placing(), (2, vec![0, 1]));
        assert_eq!(with(dsf_speakers(4)).placing(), (4, vec![0, 1, 2, 3]));
        assert_eq!(with(dsf_speakers(7)).placing(), (6, vec![0, 1, 2, 3, 4, 5]));
        // 3.1 is not quad: out as 5.1, the back silent.
        assert_eq!(with(dsf_speakers(5)).placing(), (6, vec![0, 1, 2, 3]));
        // A DSDIFF's 5.1 in another order: WAVE's.
        let ids = [b"MLFT", b"MRGT", b"LS  ", b"RS  ", b"C   ", b"LFE "];
        let speakers: Vec<u8> = ids.iter().map(|id| dff_speaker(&id[..]).unwrap()).collect();
        assert_eq!(with(speakers).placing(), (6, vec![0, 1, 4, 5, 2, 3]));
        // Unknown, or a speaker twice: as they are.
        assert_eq!(with(Vec::new()).placing(), (0, vec![]));
        let mut twice = with(vec![0, 1, 0, 1]);
        assert_eq!(twice.placing(), (4, vec![0, 1, 2, 3]));
        twice.speakers.clear();
        twice.channels = 4;
        assert_eq!(twice.placing(), (4, vec![0, 1, 2, 3]));
    }

    /// A DSDIFF's `ID3 ` chunk shorter than a tag's header holds no tag,
    /// and the rest of the file is not read as one.
    #[test]
    fn a_tag_chunk_shorter_than_its_header_is_none() {
        let dir = temp_dir("short_tag");
        let path = dir.join("a.dff");
        let mut bytes = b"ID3\x04\x00\x00\x00\x00\x00\x7f".to_vec();
        bytes.resize(4096, 0);
        std::fs::write(&path, bytes).unwrap();
        let mut info = Info {
            rate: 2_822_400,
            channels: 2,
            samples: 0,
            layout: Layout::Interleaved,
            data: 0,
            bytes: 0,
            tag: Some((0, 4)),
            title: String::new(),
            artist: String::new(),
            speakers: Vec::new(),
        };
        assert_eq!(tag(&path, &info).unwrap(), None);
        info.tag = Some((0, 20));
        assert_eq!(tag(&path, &info).unwrap().unwrap().len(), 20);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A DSDIFF of DST, by its index and without one (its frames found by
    /// their chunks), decodes as the plain DSDIFF of the same stream, and
    /// seeks so too.
    #[test]
    fn dst_frames_decode_as_the_plain_stream() {
        let dir = temp_dir("dst");
        // 30 frames of 1/75 s.
        let stream = testing::stream(&[1000.0, 3000.0], 0.4, 0.4);
        let plain = dir.join("plain.dff");
        std::fs::write(&plain, testing::dff(&stream, "", "")).unwrap();
        let mut whole = Dsd::open(&plain).unwrap();
        let expected = all(&mut whole);
        for indexed in [true, false] {
            let path = dir.join(format!("dst_{indexed}.dff"));
            std::fs::write(&path, testing::dff_dst(&stream, indexed)).unwrap();
            let info = super::info(&path).unwrap();
            assert!(info.is_dst());
            assert_eq!(crate::library::details::read(&path).unwrap().format, "DFF · DST");
            assert_eq!((info.samples, info.duration_ms()), (stream[0].len() as u64, 400));
            let mut dst = Dsd::open(&path).unwrap();
            assert_eq!(dst.dst.as_ref().unwrap().frames.len(), 30);
            assert_eq!((dst.rate, dst.frames), (whole.rate, whole.frames));
            assert!(all(&mut dst) == expected, "indexed: {indexed}");
            for frame in [0u64, 1175, 1176, 20_000] {
                dst.seek(frame).unwrap();
                assert!(all(&mut dst)[..] == expected[frame as usize * 2..], "from {frame}");
            }
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A DSDIFF image with its CUE sheet: each track is its piece of the
    /// image, frame for frame, its length and the image's properties its
    /// own, and a seek within a track lands on its frame.
    #[test]
    fn a_sheets_tracks_of_a_dsdiff_image() {
        use crate::audio::decoder::{Decoder, SECOND};
        use crate::library::cue;
        let dir = temp_dir("cue");
        let stream = testing::stream(&[440.0, 660.0], 0.4, 2.0);
        std::fs::write(dir.join("Album.dff"), testing::dff(&stream, "", "")).unwrap();
        let sheet = dir.join("Album.cue");
        std::fs::write(
            &sheet,
            "PERFORMER \"Band\"\nTITLE \"Album\"\nFILE \"Album.dff\" WAVE\n\
             TRACK 01 AUDIO\nTITLE \"One\"\nINDEX 01 00:00:00\n\
             TRACK 02 AUDIO\nTITLE \"Two\"\nINDEX 00 00:00:30\nINDEX 01 00:00:40\n\
             TRACK 03 AUDIO\nTITLE \"Three\"\nINDEX 01 00:01:20\n",
        )
        .unwrap();
        let mut image = Decoder::open(&dir.join("Album.dff")).unwrap();
        let mut whole = Vec::new();
        while let Some(block) = image.next().unwrap() {
            whole.extend(block);
        }
        assert_eq!(whole.len(), 176_400 * 2);
        // CD frames to PCM frames: 88 200 / 75 = 1176.
        let pieces = [(1, 0, 40 * 1176), (2, 40 * 1176, 95 * 1176), (3, 95 * 1176, 176_400)];
        for (n, from, to) in pieces {
            let path = cue::track_path(&sheet, n);
            let mut track = Decoder::open(&path).unwrap();
            // To the 100 ns, of the image's length less the start's.
            let duration = (to - from) as i64 * SECOND / 88_200;
            assert!(track.duration.abs_diff(duration) <= 1, "track {n}");
            let mut got = Vec::new();
            while let Some(block) = track.next().unwrap() {
                got.extend(block);
            }
            assert!(got[..] == whole[from * 2..to * 2], "track {n}'s frames");
            let t = cue::read_track(&path).unwrap();
            assert!((t.duration_ms as usize).abs_diff((to - from) * 1000 / 88_200) <= 1);
            assert_eq!((t.sample_rate, t.channels, t.album.as_str()), (2_822_400, 2, "Album"));
        }
        assert_eq!(cue::tracks_in(&sheet).len(), 3);
        // The file info's format: the image's, then the sheet.
        let details = crate::library::details::read(&cue::track_path(&sheet, 2)).unwrap();
        assert_eq!(details.format, "DFF · CUE");
        assert_eq!(cue::format_name(&cue::track_path(&sheet, 2)), "DFF · CUE");
        assert_eq!(cue::format_name(&dir.join("Album.dff")), "DFF");
        // The statistics count the tracks as of the image's format.
        let tracks: Vec<_> = (1..=3).map(|n| cue::read_track(&cue::track_path(&sheet, n)).unwrap()).collect();
        let library = crate::library::Library::new(tracks);
        let s = crate::library::summary::Summary::of(&library, &crate::library::stats::Stats::default(), 0);
        let formats: Vec<(&str, u64)> = s.formats.iter().map(|f| (f.name.as_str(), f.tracks)).collect();
        assert_eq!(formats, [("DFF", 3)]);
        assert_eq!(s.no_bitrate, 0);
        let mut track = Decoder::open(&cue::track_path(&sheet, 3)).unwrap();
        track.seek(SECOND / 2).unwrap();
        let block = track.next().unwrap().unwrap();
        let at = (95 * 1176 + 44_100) * 2;
        assert!(block[..] == whole[at..at + block.len()], "the place sought");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}