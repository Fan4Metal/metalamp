//! The sound processing between the decoder and the device, on the audio
//! thread, a block at a time: the track's loudness gain (`normalize`),
//! the enhancer, the ten-band equalizer (after it: before it, the
//! enhancer's gain control took a raised band back), the balance and mono
//! (`channels.rs`, on whether the rest is or not), and a look-ahead
//! limiter after them whenever any of the first three is on, so nothing
//! clips (unless its switch in effect is off, `limiter_enabled`: then what
//! goes past full scale is clipped as the samples are written to the
//! device, `audio::clip_for_windows`, as in the players of old,
//! and a raised preamp is heard; while the enhancer is on the switch is
//! `enhancer_limiter`, on by default too); `compare.rs` plays the sound
//! without them as loud as with them. `DspSettings` is
//! what the settings window edits (`settings.dsp`); the engine gets a
//! copy with `Cmd::Dsp` and keeps the filters' state across changes.
//! Dry and processed sound share a fixed delay, including in bypass:
//! toggling processing never drops or repeats part of the waveform.

pub mod biquad;
pub mod channels;
pub mod compare;
pub mod enhancer;
mod enhancer_law;
pub mod eq;
pub(crate) mod fft;
pub mod limiter;
pub mod loudness;

use serde::{Deserialize, Serialize};

use biquad::db_to_gain;
pub use enhancer::Enhancement;

/// Where loudness normalisation brings a track: ReplayGain 2.0's
/// reference.
pub const TARGET_LUFS: f32 = -18.0;
/// The limiter's ceiling in dBFS, as heard: after the player's volume,
/// which the device applies (`Chain::set_volume`).
pub const CEILING_DB: f32 = -1.0;
/// The volume's gain under which it gives the limiter no more room (20 dB
/// of it are far more than the processing raises).
const LEAST_VOLUME: f32 = 0.1;
/// How far over the ceiling a raised track's peaks may go before the
/// limiter: a quiet track with a few high peaks is still brought up.
const PEAK_HEADROOM_DB: f32 = 3.0;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DspSettings {
    /// Every track at `TARGET_LUFS` (measured on its first play).
    pub normalize: bool,
    pub eq: bool,
    /// Decibels, within `eq::RANGE_DB`.
    pub preamp: f32,
    /// At `eq::BANDS`; `bands` in the file was of the old ones
    /// (`eq::from_old_bands`).
    #[serde(rename = "octaves")]
    pub bands: [f32; 10],
    pub enhancer: bool,
    /// The enhancer's controls (the Loud preset's by default).
    pub enhancement: Enhancement,
    /// The look-ahead limiter after the rest while the enhancer is off; on
    /// by default.
    pub limiter: bool,
    /// The limiter while the enhancer is on; on by default. The enhancer
    /// leaves `enhancer::OUTPUT_TRIM_DB` of room, so at a volume of 80 %
    /// and less the limiter is at work 0-5 % of the time; at 100 8-38 %,
    /// 0.1-0.7 dB on average (12 recordings). Without it the peaks past
    /// full scale are clipped as they are written to the device (Windows
    /// itself would hold the whole sound down): 0.03-0.37 % of the samples
    /// at 100, the most on old recordings with their dynamics left. Off by
    /// default until the ceiling followed the volume (`set_volume`).
    pub enhancer_limiter: bool,
    /// -100 (the left alone) to 100 (the right alone); 0: both.
    pub balance: i8,
    /// Both channels carry their mean.
    pub mono: bool,
}

impl Default for DspSettings {
    fn default() -> Self {
        DspSettings {
            normalize: false,
            eq: false,
            preamp: 0.0,
            bands: [0.0; 10],
            enhancer: false,
            enhancement: Enhancement::LOUD,
            limiter: true,
            enhancer_limiter: true,
            balance: 0,
            mono: false,
        }
    }
}

impl DspSettings {
    /// Anything to do but the balance and mono (`channels.rs`, which go
    /// on alone, and need no limiter).
    pub fn active(&self) -> bool {
        self.normalize || self.eq || self.enhancer
    }

    /// The limiter's switch in effect: the enhancer's own while it is on.
    pub fn limiter_enabled(&self) -> bool {
        if self.enhancer {
            self.enhancer_limiter
        } else {
            self.limiter
        }
    }

    /// The switch the settings' and the sound tuning window's limiter
    /// change: the one in effect.
    pub fn limiter_mut(&mut self) -> &mut bool {
        if self.enhancer {
            &mut self.enhancer_limiter
        } else {
            &mut self.limiter
        }
    }
}

/// The limiter's ceiling before a volume whose gain is `volume`.
fn ceiling(volume: f32) -> f32 {
    db_to_gain(CEILING_DB) / volume.clamp(LEAST_VOLUME, 1.0)
}

/// The gain that brings a track measured at `lufs` with a sample peak of
/// `peak` (1 = full scale) to `TARGET_LUFS`, capped so that its peaks
/// stay within `PEAK_HEADROOM_DB` of the limiter's ceiling; without the
/// limiter (`limiter` false), within full scale, so that normalisation
/// alone never clips.
pub fn track_gain(lufs: f32, peak: f32, limiter: bool) -> f32 {
    let wanted = TARGET_LUFS - lufs;
    let top = if limiter {
        CEILING_DB + PEAK_HEADROOM_DB
    } else {
        0.0
    };
    let cap = top - biquad::gain_to_db(peak.max(1e-4));
    db_to_gain(wanted.min(cap))
}

pub struct Chain {
    settings: DspSettings,
    rate: u32,
    channels: usize,
    eq: eq::Equalizer,
    enhancer: enhancer::Enhancer,
    limiter: limiter::Limiter,
    /// The gain of the player's volume (`set_volume`).
    volume: f32,
    channels_stage: channels::Channels,
    /// The track gain applied now; it slides to the one asked for.
    gain: f64,
    slide: f64,
    eq_mix: f64,
    eq_slide: f64,
    eq_dry: Vec<f32>,
    compare: compare::Compare,
}

impl Chain {
    pub fn new(rate: u32, channels: u16, settings: &DspSettings) -> Chain {
        let rate = rate.max(1);
        let channels = usize::from(channels.max(1));
        let enhancer =
            enhancer::Enhancer::new(rate, channels, settings.enhancer, &settings.enhancement);
        Chain {
            compare: compare::Compare::new(rate, channels, enhancer.latency_frames()),
            settings: settings.clone(),
            rate,
            channels,
            eq: eq::Equalizer::new(rate, channels, settings.preamp, &settings.bands),
            enhancer,
            limiter: limiter::Limiter::new(rate, channels, ceiling(1.0)),
            volume: 1.0,
            channels_stage: {
                let mut c = channels::Channels::new(rate, channels);
                c.settle(settings.balance, settings.mono);
                c
            },
            gain: 1.0,
            // A gain change takes about 300 ms.
            slide: 1.0 - (-1.0 / (f64::from(rate) * 0.3)).exp(),
            eq_mix: if settings.eq { 1.0 } else { 0.0 },
            eq_slide: 1.0 - (-1.0 / (f64::from(rate) * 0.05)).exp(),
            eq_dry: vec![0.0; channels],
        }
    }

    /// The filters' and the limiter's state dropped, the gain kept: what
    /// they hold is the sound before (another track, a seek). The
    /// enhancer starts as after silence, as the recorded one did.
    pub fn reset(&mut self) {
        let (gain, volume) = (self.gain, self.volume);
        self.compare.reset();
        let mut fresh = Chain::new(self.rate, self.channels as u16, &self.settings);
        std::mem::swap(&mut fresh.compare, &mut self.compare);
        *self = fresh;
        self.gain = gain;
        self.volume = volume;
        self.limiter.set_ceiling(ceiling(volume), true);
    }

    /// The gain the device plays this at (the player's volume): the
    /// limiter's ceiling is as far over -1 dBFS as the volume is under
    /// full. Held at -1 dBFS whatever the volume, it squeezed loud tracks
    /// 1-2 dB for 80-90 % of the time with the Bass preset, for nothing at
    /// a volume of 80 % and less.
    pub fn set_volume(&mut self, gain: f32) {
        if gain != self.volume {
            self.volume = gain;
            self.limiter.set_ceiling(ceiling(gain), false);
        }
    }

    /// The sound without the equalizer and the enhancer, as loud as with
    /// them (`compare.rs`), under the limiter whatever its switch says:
    /// a quiet track is raised by it.
    pub fn set_compare(&mut self, on: bool) {
        self.compare.set(on);
    }

    /// The least gain of the limiter since the last call, for its
    /// indicator (1: it held nothing).
    pub fn take_limited(&mut self) -> f32 {
        self.limiter.take_least()
    }

    /// What the enhancer does to the sound now (`Enhancer::gains_db`).
    pub fn enhancer_gains(&self) -> [f32; enhancer::GAIN_POINTS] {
        self.enhancer.gains_db()
    }

    /// The next sound begins within a track, not at its start: the
    /// enhancer settles on it (`Enhancer::start_within`).
    pub fn start_within(&mut self) {
        self.enhancer.start_within();
    }

    /// New settings; every stage's history and delay are kept. Only a
    /// seek or an explicitly started stream resets the sample timeline.
    pub fn configure(&mut self, settings: &DspSettings) {
        if settings.preamp != self.settings.preamp || settings.bands != self.settings.bands {
            self.eq.configure(settings.preamp, &settings.bands);
        }
        if settings.enhancer != self.settings.enhancer
            || settings.enhancement != self.settings.enhancement
        {
            self.enhancer
                .configure(settings.enhancer, &settings.enhancement);
        }
        self.settings = settings.clone();
    }

    /// Fixed processing delay in the output format, including bypass.
    pub fn latency_frames(&self) -> usize {
        self.enhancer.latency_frames() + self.limiter.latency_frames()
    }

    /// A track (or a crossfade into one) begins: its gain applies at once,
    /// not slid from the track's before; a gain arriving later slides.
    pub fn begin_track(&mut self, track_gain: f32) {
        self.gain = if self.settings.active() && self.settings.normalize {
            f64::from(track_gain)
        } else {
            1.0
        };
    }

    /// Processes interleaved `samples` of a track whose loudness gain is
    /// `track_gain` (1 when not known).
    pub fn process(&mut self, samples: &mut [f32], track_gain: f32) {
        let s = &self.settings;
        // Gains can still be fading out after their switches were cleared.
        // Keep protecting those boosted frames for this entire block, even
        // if they settle before its end, and the enhancer's tail while it
        // drains.
        let limiting = (s.limiter_enabled() || self.compare.active())
            && (s.active() || self.gain > 1.0 || self.eq_mix > 0.0 || self.enhancer.active());
        let target = if s.normalize {
            f64::from(track_gain)
        } else {
            1.0
        };
        let eq_target = if s.eq { 1.0 } else { 0.0 };
        for frame in samples.chunks_exact_mut(self.channels) {
            if (self.gain - target).abs() > 1e-7 {
                self.gain += (target - self.gain) * self.slide;
            } else {
                self.gain = target;
            }
            for x in frame.iter_mut() {
                *x *= self.gain as f32;
            }
        }
        self.compare.before(samples);
        self.enhancer.process(samples);
        for frame in samples.chunks_exact_mut(self.channels) {
            if (self.eq_mix - eq_target).abs() > 1e-7 {
                self.eq_mix += (eq_target - self.eq_mix) * self.eq_slide;
            } else {
                self.eq_mix = eq_target;
            }
            self.eq_dry.copy_from_slice(frame);
            self.eq.process(frame);
            for (x, &dry) in frame.iter_mut().zip(&self.eq_dry) {
                *x = if self.eq_mix == 0.0 {
                    dry
                } else {
                    dry + self.eq_mix as f32 * (*x - dry)
                };
            }
        }
        let processing = self.eq_mix > 0.0 || self.enhancer.active();
        self.compare.after(samples, processing);
        self.channels_stage.process(samples, s.balance, s.mono);
        self.limiter.set_fast(self.enhancer.active());
        self.limiter.process_enabled(samples, limiting);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn track_gain_brings_to_the_target_within_the_peak_cap() {
        // A track at -10 LUFS is turned down 8 dB.
        assert!((biquad::gain_to_db(track_gain(-10.0, 1.0, true)) + 8.0).abs() < 0.01);
        // A quiet track at -30 LUFS with peaks at -6 dBFS: it wants +12 dB,
        // which would put its peaks at +6; the cap allows +2 dBFS, so +8.
        assert!((biquad::gain_to_db(track_gain(-30.0, 0.5, true)) - 8.02).abs() < 0.05);
        // Without the limiter, up to full scale: +6.
        assert!((biquad::gain_to_db(track_gain(-30.0, 0.5, false)) - 6.02).abs() < 0.05);
    }

    #[test]
    fn the_unprocessed_sound_is_as_loud() {
        // Music-like: noise and a bass, in beats, quiet enough for the
        // enhancer to raise it and the limiter to have no work.
        let mut seed = 1u32;
        let sound: Vec<f32> = (0..48000 * 12)
            .flat_map(|i| {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let noise = (seed >> 8) as f32 / (1 << 23) as f32 - 1.0;
                let beat = (-((i % 24000) as f32) / 6000.0).exp();
                let bass = (i as f32 * 0.01).sin();
                [0.05 * beat * (noise + bass); 2]
            })
            .collect();
        let run = |s: &DspSettings, compare: bool| {
            let mut chain = Chain::new(48000, 2, s);
            // Room under the limiter, which works after the comparison.
            chain.set_volume(0.1);
            chain.reset();
            chain.set_compare(compare);
            let mut out = sound.clone();
            for block in out.chunks_mut(960) {
                chain.process(block, 1.0);
            }
            out
        };
        let loud = |x: &[f32]| {
            let mut m = loudness::Meter::new(48000, 2);
            m.add(&x[48000 * 2 * 5..]);
            m.integrated().unwrap()
        };
        let s = DspSettings {
            enhancer: true,
            enhancer_limiter: true,
            eq: true,
            bands: eq::PRESETS[3].bands,
            ..Default::default()
        };
        let plain = run(&DspSettings::default(), false);
        let (with, without) = (run(&s, false), run(&s, true));
        assert!((loud(&with) - loud(&plain)).abs() > 1.0);
        let raised = loud(&with) - loud(&plain);
        let off = loud(&with) - loud(&without);
        assert!(off.abs() < 0.3, "{off} of {raised}");
        // The same samples as with nothing on, but for their level.
        let at = 48000 * 2 * 8..48000 * 2 * 8 + 4800;
        let dot = |a: &[f32], b: &[f32]| -> f64 {
            a.iter().zip(b).map(|(x, y)| f64::from(x * y)).sum()
        };
        let (a, b) = (&without[at.clone()], &plain[at]);
        let same = dot(a, b) / (dot(a, a) * dot(b, b)).sqrt();
        assert!(same > 0.9999, "{same}");
        // With nothing on there is nothing to compare: not a sample moves.
        let same = run(&DspSettings::default(), true);
        assert!(same.iter().zip(&plain).all(|(a, b)| (a - b).abs() < 1e-6));
    }

    #[test]
    fn the_limiter_tells_what_it_held() {
        let s = DspSettings {
            eq: true,
            preamp: 6.0,
            ..Default::default()
        };
        let mut chain = Chain::new(48000, 2, &s);
        let mut tone = |amp: f32| {
            let mut block: Vec<f32> = (0..48000)
                .flat_map(|i| [amp * (i as f32 * 0.05).sin(); 2])
                .collect();
            chain.process(&mut block, 1.0);
            biquad::gain_to_db(chain.take_limited())
        };
        assert_eq!(tone(0.1), 0.0);
        // Full scale raised by 6 dB, held under -1 dBFS.
        let held = tone(1.0);
        assert!((-7.6..-6.9).contains(&held), "{held}");
        // Told once: a quiet second later only its recovery is left.
        tone(0.1);
        assert!(tone(0.1) > -0.01);
    }

    #[test]
    fn the_enhancer_has_a_limiter_switch_of_its_own() {
        let mut s = DspSettings {
            enhancer: true,
            ..Default::default()
        };
        // On by default; its own, whatever the other switch says.
        assert!(s.limiter && s.limiter_enabled());
        *s.limiter_mut() = false;
        assert!(s.limiter && !s.enhancer_limiter && !s.limiter_enabled());
        *s.limiter_mut() = true;
        s.limiter = false;
        assert!(s.limiter_enabled());
        // Switched on, it keeps the enhancer's peaks under the ceiling.
        let peak_of = |s: &DspSettings| {
            let mut chain = Chain::new(44100, 2, s);
            let mut samples: Vec<_> = (0..44100)
                .flat_map(|i| {
                    let x = 0.9 * (i as f32 * 0.17).sin();
                    [x, -x]
                })
                .collect();
            chain.process(&mut samples, 1.);
            samples.iter().map(|s| s.abs()).fold(0., f32::max)
        };
        let limited = peak_of(&s);
        assert!(limited <= db_to_gain(CEILING_DB) + 1e-4 && limited > 0.1);
        s.enhancer_limiter = false;
        assert!(peak_of(&s) > limited);
        // The enhancer off, the other switch applies again.
        s.enhancer = false;
        assert!(!s.limiter_enabled() && !*s.limiter_mut());
    }

    #[test]
    fn an_idle_chain_is_a_delayed_wire_and_a_gain_slides() {
        let mut c = Chain::new(48000, 2, &DspSettings::default());
        let latency = c.latency_frames();
        let mut s = vec![0.5; 2 * (latency + 100)];
        c.process(&mut s, 0.5);
        assert!(s[..2 * latency].iter().all(|&x| x == 0.0));
        assert!(s[2 * latency..].iter().all(|&x| x == 0.5));
        let mut c = Chain::new(
            48000,
            2,
            &DspSettings {
                normalize: true,
                ..Default::default()
            },
        );
        let mut s = vec![0.5; 2 * 48000];
        c.process(&mut s, 0.5);
        // Early on (past the limiter's 5 ms delay) the gain is still near
        // 1, after a second it is 0.5.
        let early = 2 * (c.latency_frames() + 20);
        assert!(s[early] > 0.49, "{}", s[early]);
        assert!((s[2 * 48000 - 1] - 0.25).abs() < 0.01);
    }

    /// The balance and mono work with the rest off, and do not bring the
    /// limiter in: a level over its ceiling passes.
    #[test]
    fn balance_and_mono_go_on_alone() {
        let settings = DspSettings {
            balance: -50,
            mono: true,
            ..Default::default()
        };
        assert!(!settings.active());
        let mut c = Chain::new(48000, 2, &settings);
        let latency = c.latency_frames();
        let mut s: Vec<f32> = (0..latency + 100).flat_map(|_| [1.0, 0.9]).collect();
        c.process(&mut s, 1.0);
        // The mean 0.95 on both, the right halved.
        assert!(
            (s[2 * latency] - 0.95).abs() < 1e-6 && (s[2 * latency + 1] - 0.475).abs() < 1e-6,
            "{:?}",
            &s[2 * latency..2 * latency + 2]
        );
    }

    #[test]
    fn limiter_switches_keep_the_sample_timeline() {
        let mut settings = DspSettings::default();
        let mut c = Chain::new(48000, 2, &settings);
        let latency = c.latency_frames();
        let original: Vec<f32> = (0..12000).map(|i| 0.2 * (i as f32 * 0.31).sin()).collect();
        let mut s = original.clone();
        s.extend(std::iter::repeat_n(0.0, latency * 2));
        for (i, part) in s.chunks_mut(200).enumerate() {
            settings.limiter = i % 3 != 0;
            c.configure(&settings);
            c.process(part, 1.0);
        }
        assert!(s[..latency * 2].iter().all(|&x| x == 0.0));
        assert_eq!(&s[latency * 2..], &original);
    }

    #[test]
    fn the_enhancer_switched_off_drains_to_the_wire() {
        let mut settings = DspSettings {
            enhancer: true,
            ..Default::default()
        };
        let mut c = Chain::new(48000, 2, &settings);
        let latency = c.latency_frames();
        let tone: Vec<f32> = (0..48000 * 2)
            .map(|i| 0.05 * (i as f32 * 0.13).sin())
            .collect();
        let mut s = tone.clone();
        c.process(&mut s[..48000], 1.0);
        settings.enhancer = false;
        c.configure(&settings);
        c.process(&mut s[48000..], 1.0);
        // A second later the enhancer's tail and the limiter's release
        // are long over: the input delayed, exactly.
        let end = s.len();
        assert_eq!(
            &s[end - 2000..],
            &tone[end - 2000 - 2 * latency..end - 2 * latency]
        );
    }

    #[test]
    fn turning_processing_off_releases_gains_without_a_step() {
        let mut settings = DspSettings {
            eq: true,
            preamp: -12.0,
            normalize: true,
            ..Default::default()
        };
        let mut c = Chain::new(48000, 2, &settings);
        let mut s = vec![0.1; 48000 * 4];
        c.process(&mut s[..48000], 0.5);
        settings.eq = false;
        settings.normalize = false;
        c.configure(&settings);
        c.process(&mut s[48000..], 0.5);
        let jump = s[47000..]
            .windows(3)
            .step_by(2)
            .map(|w| (w[2] - w[0]).abs())
            .fold(0.0f32, f32::max);
        assert!(jump < 0.0001, "{jump}");
        assert!((s[s.len() - 1] - 0.1).abs() < 0.001);
    }

    #[test]
    fn bypass_settles_to_exact_unity_at_high_sample_rates() {
        for rate in [48000, 192000] {
            let mut settings = DspSettings {
                normalize: true,
                eq: true,
                preamp: -6.0,
                ..Default::default()
            };
            let mut c = Chain::new(rate, 2, &settings);
            c.begin_track(0.5);
            c.process(&mut vec![0.1; rate as usize], 0.5);
            settings.normalize = false;
            settings.eq = false;
            c.configure(&settings);
            let mut s = vec![0.1; 2 * rate as usize * 6];
            c.process(&mut s, 0.5);
            assert_eq!(c.gain, 1.0, "{rate}");
            assert_eq!(c.eq_mix, 0.0, "{rate}");
            assert!(s[s.len() - 1000..].iter().all(|&x| x == 0.1), "{rate}");
        }
    }

    #[test]
    fn normalization_fading_out_keeps_limiter_protection() {
        let mut settings = DspSettings {
            normalize: true,
            ..Default::default()
        };
        let mut c = Chain::new(48000, 2, &settings);
        c.begin_track(4.0);
        c.process(&mut vec![0.5; 48000], 4.0);
        settings.normalize = false;
        c.configure(&settings);
        // A single long block also must retain protection at its start.
        let mut s = vec![0.5; 48000 * 12];
        c.process(&mut s, 4.0);
        let peak = s.iter().fold(0.0f32, |m, &x| m.max(x.abs()));
        assert!(peak <= db_to_gain(CEILING_DB) + 1e-6, "{peak}");
        assert_eq!(s[s.len() - 1], 0.5);
    }

    /// Every stage on, at the low rates of MPEG-2.5 and audiobooks and
    /// the high ones, mono to 5.1: nothing panics, the sound stays finite.
    #[test]
    fn every_stage_runs_at_any_rate_and_channel_count() {
        let settings = DspSettings {
            normalize: true,
            eq: true,
            preamp: 3.0,
            bands: [6.0, -6.0, 3.0, 0.0, 12.0, -12.0, 6.0, 6.0, 12.0, 12.0],
            enhancer: true,
            enhancer_limiter: true,
            balance: 30,
            mono: true,
            ..Default::default()
        };
        for rate in [8000, 11025, 12000, 16000, 22050, 32000, 44100, 88200, 176400, 384000] {
            for channels in [1u16, 2, 6] {
                let mut c = Chain::new(rate, channels, &settings);
                c.begin_track(2.0);
                let n = rate as usize / 2;
                let mut s: Vec<f32> = (0..n)
                    .flat_map(|i| {
                        let x = 0.8 * (i as f32 * 0.37).sin() + 0.1 * (i as f32 * 0.011).sin();
                        std::iter::repeat_n(x, usize::from(channels))
                    })
                    .collect();
                for part in s.chunks_mut(usize::from(channels) * 441) {
                    c.process(part, 2.0);
                }
                assert!(
                    s.iter().all(|x| x.is_finite() && x.abs() < 4.0),
                    "{rate} Hz, {channels} channels"
                );
            }
        }
    }

    /// The enhancer on, a slider still does what it shows: its gain
    /// control does not take a raised band back.
    #[test]
    fn the_equalizer_is_whole_with_the_enhancer() {
        let level = |band: f32| {
            let mut settings = DspSettings {
                enhancer: true,
                eq: true,
                ..Default::default()
            };
            settings.bands[4] = band;
            let mut c = Chain::new(48000, 1, &settings);
            let hz = f64::from(eq::BANDS[4]);
            let mut s: Vec<f32> = (0..96000)
                .map(|i| {
                    0.05 * (std::f64::consts::TAU * hz * f64::from(i) / 48000.0).sin() as f32
                })
                .collect();
            c.process(&mut s, 1.0);
            biquad::gain_to_db(s[48000..].iter().fold(0f32, |m, x| m.max(x.abs())))
        };
        let raised = level(6.0) - level(0.0);
        assert!((raised - 6.0).abs() < 0.1, "{raised}");
    }

    /// A quieter volume leaves the limiter that much more room, and none
    /// less than full does it leave over the ceiling as heard.
    #[test]
    fn the_volume_gives_the_limiter_room() {
        let settings = DspSettings {
            eq: true,
            preamp: 6.0,
            ..Default::default()
        };
        for (volume, wanted) in [(1.0, CEILING_DB), (0.7, CEILING_DB), (0.25, 5.0 - 12.04)] {
            let mut c = Chain::new(48000, 2, &settings);
            c.set_volume(volume);
            let a = db_to_gain(-1.0);
            let mut s: Vec<f32> = (0..96000).map(|i| a * ((i / 2) as f32 * 0.13).sin()).collect();
            c.process(&mut s, 1.0);
            let peak = s[72000..].iter().fold(0f32, |m, x| m.max(x.abs())) * volume;
            let heard = biquad::gain_to_db(peak);
            assert!((heard - wanted).abs() < 0.25, "{volume}: {heard}");
        }
    }

    /// The peak in dBFS of a stereo 1 kHz sine at `level` dBFS through a
    /// chain with the equalizer on, its preamp at `preamp` dB and the bands
    /// flat, past the limiter's start.
    fn through_preamp(level: f32, preamp: f32) -> f32 {
        through(level, preamp, true)
    }

    fn through(level: f32, preamp: f32, limiter: bool) -> f32 {
        let settings = DspSettings {
            eq: true,
            preamp,
            limiter,
            ..Default::default()
        };
        let mut c = Chain::new(48000, 2, &settings);
        let a = db_to_gain(level);
        let mut s: Vec<f32> = (0..48000)
            .flat_map(|i| {
                let x = a * (2.0 * std::f32::consts::PI * 1000.0 * i as f32 / 48000.0).sin();
                [x, x]
            })
            .collect();
        c.process(&mut s, 1.0);
        let peak = s[48000..].iter().fold(0f32, |m, x| m.max(x.abs()));
        biquad::gain_to_db(peak)
    }

    #[test]
    fn the_preamp_is_heard_within_the_ceiling() {
        // Down: always heard.
        assert!((through_preamp(-20.0, -6.0) + 26.0).abs() < 0.1);
        assert!((through_preamp(-3.0, -12.0) + 15.0).abs() < 0.1);
        // Up: heard as long as it stays under the limiter's ceiling...
        assert!((through_preamp(-20.0, 6.0) + 14.0).abs() < 0.1);
        // ...a loud track is held at it.
        assert!((through_preamp(-3.0, 12.0) - CEILING_DB).abs() < 0.2);
        // Without the limiter, raised past full scale (clipped as written).
        assert!((through(-3.0, 12.0, false) - 9.0).abs() < 0.1);
    }
}
