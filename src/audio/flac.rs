//! FLAC decoded by Symphonia (pure Rust, linked in) instead of Media
//! Foundation. Windows' FLAC source seeks wrongly: the first blocks after
//! `SetCurrentPosition` are those it had read ahead before it, stamped
//! with the new time (measured on an image of 68 minutes: four blocks of
//! 4096 frames, of the place it left), and a seek before the first read is
//! ignored. A CUE sheet's track must start on its sample, and a seek must
//! not play a moment of the place left; Symphonia seeks by the SEEKTABLE
//! and the frames' own numbers, to the frame holding the place, whose
//! frames before it are dropped here.

use std::path::Path;

use symphonia::core::codecs::audio::{AudioDecoder, AudioDecoderOptions};
use symphonia::core::errors::Error;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo};
use symphonia::core::io::{MediaSourceStream, MediaSourceStreamOptions};
use symphonia::core::units::Timestamp;
use symphonia::default::codecs::FlacDecoder;
use symphonia::default::formats::FlacReader;

pub struct Flac {
    reader: FlacReader<'static>,
    decoder: FlacDecoder,
    pub rate: u32,
    pub channels: u16,
    /// The frames of the stream, when its STREAMINFO counts them.
    pub frames: Option<u64>,
    /// Frames of the next packet before the place sought, dropped.
    skip: u64,
    /// Sought to its end: nothing more is given.
    ended: bool,
}

/// Whether the file at `path` is decoded here (a `.flac`).
pub fn is_flac(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("flac"))
}

fn text(e: &Error) -> String {
    format!("flac: {e}")
}

impl Flac {
    pub fn open(path: &Path) -> Result<Flac, String> {
        let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
        let stream = MediaSourceStream::new(Box::new(file), MediaSourceStreamOptions::default());
        let reader = FlacReader::try_new(stream, FormatOptions::default()).map_err(|e| text(&e))?;
        let track = reader.tracks().first().ok_or("flac: no stream")?;
        let frames = track.num_frames.filter(|&n| n > 0);
        let params = track
            .codec_params
            .as_ref()
            .and_then(|p| p.audio())
            .ok_or("flac: no audio")?;
        let decoder =
            FlacDecoder::try_new(params, &AudioDecoderOptions::default()).map_err(|e| text(&e))?;
        let params = decoder.codec_params();
        let rate = params.sample_rate.unwrap_or(0);
        let channels = params.channels.as_ref().map_or(0, |c| c.count()) as u16;
        if rate == 0 || channels == 0 {
            return Err("flac: no rate or channels".into());
        }
        Ok(Flac {
            reader,
            decoder,
            rate,
            channels,
            frames,
            skip: 0,
            ended: false,
        })
    }

    /// The next frames given start at `frame` (from the stream's start);
    /// at or past its end, nothing more is given.
    pub fn seek(&mut self, frame: u64) -> Result<(), String> {
        self.decoder.reset();
        self.skip = 0;
        self.ended = self.frames.is_some_and(|n| frame >= n);
        if self.ended {
            return Ok(());
        }
        let to = SeekTo::Timestamp {
            ts: Timestamp::new(i64::try_from(frame).map_err(|e| e.to_string())?),
            track_id: 0,
        };
        let sought = self.reader.seek(SeekMode::Accurate, to).map_err(|e| text(&e))?;
        self.skip = (sought.required_ts.get() - sought.actual_ts.get()).max(0) as u64;
        Ok(())
    }

    /// The next frames, interleaved; `None` at the end.
    pub fn next(&mut self) -> Result<Option<Vec<f32>>, String> {
        let channels = usize::from(self.channels);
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
                Err(e) => return Err(text(&e)),
            };
            let decoded = self.decoder.decode(&packet).map_err(|e| text(&e))?;
            let mut out: Vec<f32> = Vec::with_capacity(decoded.frames() * channels);
            decoded.copy_to_vec_interleaved(&mut out);
            if self.skip > 0 {
                let frames = (out.len() / channels) as u64;
                let dropped = self.skip.min(frames);
                out.drain(..dropped as usize * channels);
                self.skip -= dropped;
            }
            if !out.is_empty() {
                return Ok(Some(out));
            }
        }
    }
}
