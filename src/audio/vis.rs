//! The tap for the visualization: a copy of the samples written to the
//! device, mixed to mono, by their frame index, with the difference of the
//! first two channels (the side, for the stereo displays), and the device's
//! clock, so
//! the UI can take the samples heard at this moment (the device plays
//! what was written up to half a second ago).

/// Frames kept: at 48 kHz about 5 s, enough for the device's buffer and
/// the window asked for at any rate up to 192 kHz.
const CAP: usize = 1 << 18;

/// What `Tap::latest` gave: the sample rate, and the frame index (the
/// device's count) past the last frame, so a caller can tell how many
/// frames are new since it last asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Heard {
    pub rate: u32,
    pub end: u64,
}

pub struct Tap {
    buf: Vec<f32>,
    /// The left less the right over the channels' count (half of it for
    /// stereo), by the same index (0 for mono).
    side: Vec<f32>,
    /// The frame index (the device's count) past the last sample pushed.
    end: u64,
    /// How many of the last frames are valid (at most `CAP`).
    filled: u64,
    /// The device's frames heard so far.
    heard: u64,
    rate: u32,
    /// The frame index the last segment (a track, a place sought) starts
    /// at, heard or still ahead.
    segment: u64,
    /// The silent frames running, for the clicks of `avlog`.
    quiet: u32,
}

impl Default for Tap {
    fn default() -> Self {
        Tap {
            buf: vec![0.0; CAP],
            side: vec![0.0; CAP],
            end: 0,
            filled: 0,
            heard: 0,
            rate: 0,
            segment: 0,
            quiet: 0,
        }
    }
}

impl Tap {
    /// `samples` of `channels` interleaved, written at frame `start`. A
    /// `start` other than the end so far is a new count (the device was
    /// reset): what was kept is dropped.
    pub fn push(&mut self, samples: &[f32], channels: usize, start: u64) {
        let channels = channels.max(1);
        if start != self.end {
            self.end = start;
            self.filled = 0;
        }
        let mut frames = 0;
        let clicks = super::avlog::on();
        for frame in samples.chunks_exact(channels) {
            let mono = frame.iter().sum::<f32>() / channels as f32;
            if clicks {
                if mono.abs() >= super::avlog::CLICK && self.quiet >= super::avlog::QUIET {
                    super::avlog::line(format_args!("click {}", self.end));
                }
                self.quiet = if mono.abs() < super::avlog::SILENT { self.quiet.saturating_add(1) } else { 0 };
            }
            // Over the channels' count, as the mix is, so that the mix
            // and the side make the left and the right of a stereo file and
            // keep to one scale with more channels.
            let side = if channels >= 2 {
                (frame[0] - frame[1]) / channels as f32
            } else {
                0.0
            };
            let at = (self.end % CAP as u64) as usize;
            self.buf[at] = mono;
            self.side[at] = side;
            self.end += 1;
            frames += 1;
        }
        self.filled = (self.filled + frames).min(CAP as u64);
    }

    pub fn set_heard(&mut self, heard: u64, rate: u32) {
        self.heard = heard;
        self.rate = rate;
    }

    /// Nothing plays: the window is silence.
    pub fn clear(&mut self) {
        self.end = 0;
        self.filled = 0;
        self.heard = 0;
        self.segment = 0;
    }

    /// A segment (another track, a place sought) starts at frame `at`.
    pub fn set_segment(&mut self, at: u64) {
        self.segment = at;
    }

    /// The frame the last segment starts at (`set_segment`).
    pub fn segment(&self) -> u64 {
        self.segment
    }

    /// The `n` frames heard last into `out`, the sample rate and where
    /// they end; `None` when fewer than `n` were heard since the device
    /// started.
    #[cfg(test)]
    pub fn latest(&self, n: usize, out: &mut Vec<f32>) -> Option<Heard> {
        self.latest_ahead(n, 0.0, out, None).map(|(h, _)| h)
    }

    /// As `latest`, with the side of the same frames into `side`.
    #[cfg(test)]
    pub fn latest_stereo(
        &self,
        n: usize,
        out: &mut Vec<f32>,
        side: &mut Vec<f32>,
    ) -> Option<Heard> {
        self.latest_ahead(n, 0.0, out, Some(side)).map(|(h, _)| h)
    }

    /// As `latest` (and the side into `side` when given), followed by the
    /// frames written after them, `most_s` seconds at most: what the device
    /// holds and plays next, final. The frames heard end where `Heard`
    /// says; the count of frames after them in `out` comes with it.
    pub fn latest_ahead(
        &self,
        n: usize,
        most_s: f32,
        out: &mut Vec<f32>,
        side: Option<&mut Vec<f32>>,
    ) -> Option<(Heard, usize)> {
        let end = self.heard.min(self.end);
        let oldest = self.end - self.filled;
        if end < oldest + n as u64 {
            return None;
        }
        let ahead = ((self.end - end) as usize).min((most_s * self.rate as f32) as usize);
        let frames = end - n as u64..end + ahead as u64;
        out.clear();
        out.extend(frames.clone().map(|i| self.buf[(i % CAP as u64) as usize]));
        if let Some(side) = side {
            side.clear();
            side.extend(frames.map(|i| self.side[(i % CAP as u64) as usize]));
        }
        Some((Heard { rate: self.rate, end }, ahead))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gives_the_frames_heard_last() {
        let mut tap = Tap::default();
        // Stereo frames 0..100, each frame's value its index.
        let samples: Vec<f32> = (0..100).flat_map(|i| [i as f32, i as f32]).collect();
        tap.push(&samples, 2, 0);
        let mut out = Vec::new();
        // Nothing heard yet.
        assert_eq!(tap.latest(4, &mut out), None);
        tap.set_heard(50, 44100);
        assert_eq!(
            tap.latest(4, &mut out),
            Some(Heard {
                rate: 44100,
                end: 50
            })
        );
        assert_eq!(out, [46.0, 47.0, 48.0, 49.0]);
        // The clock cannot be past what was written.
        tap.set_heard(1000, 44100);
        tap.latest(2, &mut out);
        assert_eq!(out, [98.0, 99.0]);
        // A new count drops the old frames.
        tap.push(&[7.0, 7.0], 2, 0);
        tap.set_heard(1, 44100);
        assert_eq!(tap.latest(1, &mut out).map(|h| h.rate), Some(44100));
        assert_eq!(out, [7.0]);
        assert_eq!(tap.latest(2, &mut out), None);
        // Where the last segment starts, till the tap is cleared.
        tap.set_segment(70);
        assert_eq!(tap.segment(), 70);
        tap.clear();
        assert_eq!(tap.latest(1, &mut out), None);
        assert_eq!(tap.segment(), 0);
    }

    #[test]
    fn gives_what_is_written_ahead_of_the_heard() {
        let mut tap = Tap::default();
        let samples: Vec<f32> = (0..100).flat_map(|i| [i as f32, 0.0]).collect();
        tap.push(&samples, 2, 0);
        tap.set_heard(50, 100);
        let (mut out, mut side) = (Vec::new(), Vec::new());
        // 0.2 s at 100 Hz: 20 frames past the 50th.
        assert_eq!(tap.latest_ahead(4, 0.2, &mut out, Some(&mut side)), Some((Heard { rate: 100, end: 50 }, 20)));
        assert_eq!(out.len(), 24);
        assert_eq!((out[3], out[4], out[23]), (24.5, 25.0, 34.5));
        // Left i, right 0: the side is i / 2.
        assert_eq!((side.len(), side[3], side[23]), (24, 24.5, 34.5));
        // No more than was written.
        assert_eq!(tap.latest_ahead(4, 10.0, &mut out, None).map(|(_, a)| a), Some(50));
        tap.set_heard(100, 100);
        assert_eq!(tap.latest_ahead(4, 0.2, &mut out, None).map(|(_, a)| a), Some(0));
    }

    #[test]
    fn keeps_the_side() {
        let mut tap = Tap::default();
        // Left 1, right 0.5: the mid 0.75, the side 0.25; mono has none.
        tap.push(&[1.0, 0.5, 1.0, 0.5], 2, 0);
        tap.set_heard(2, 44100);
        let (mut mid, mut side) = (Vec::new(), Vec::new());
        assert!(tap.latest_stereo(2, &mut mid, &mut side).is_some());
        assert_eq!(mid, [0.75, 0.75]);
        assert_eq!(side, [0.25, 0.25]);
        tap.push(&[0.3], 1, 2);
        tap.set_heard(3, 44100);
        tap.latest_stereo(1, &mut mid, &mut side);
        assert_eq!((mid[0], side[0]), (0.3, 0.0));
        // Six channels, the front left and right alike: no side, and a
        // hard-left sound comes out of the mix and the side as the left.
        tap.push(&[0.6, 0.6, 0.6, 0.0, 0.0, 0.0], 6, 3);
        tap.push(&[0.6, 0.0, 0.0, 0.0, 0.0, 0.0], 6, 4);
        tap.set_heard(5, 44100);
        tap.latest_stereo(2, &mut mid, &mut side);
        assert_eq!(side[0], 0.0);
        assert!((mid[1] - side[1]).abs() < 1e-6 && side[1] > 0.0);
    }

    #[test]
    fn wraps_around() {
        let mut tap = Tap::default();
        let block: Vec<f32> = (0..CAP as u32).map(|i| i as f32).collect();
        tap.push(&block, 1, 0);
        tap.push(&[-1.0, -2.0], 1, CAP as u64);
        tap.set_heard(CAP as u64 + 2, 48000);
        let mut out = Vec::new();
        assert_eq!(tap.latest(3, &mut out).map(|h| h.rate), Some(48000));
        assert_eq!(out, [(CAP - 1) as f32, -1.0, -2.0]);
        // Only CAP frames are kept.
        assert_eq!(tap.latest(CAP + 1, &mut out), None);
        assert_eq!(tap.latest(CAP, &mut out).map(|h| h.rate), Some(48000));
    }
}
