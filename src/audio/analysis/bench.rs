//! How well the beat follows music, measured (tests only): the beats the
//! analysis tells, fed as the display feeds it, against the times of the
//! kicks and of the beats of the bar.
//!
//! The music: made-up tracks with known times (`synthetic`: rock, metal
//! with a double bass drum and with blast beats, a quiet ballad, solo
//! piano, dance music with a pumping bass, a quiet verse and a loud chorus,
//! funk), and files with their times written beside them
//! (`METALAMP_BEATS=<folder>`: `<name>.kicks` and `<name>.beats`, a time in
//! seconds a line, `# file: <path>` naming the audio).
//!
//! A beat counts if the scenes are struck by it from `EARLY_S` before to
//! `LATE_S` after a true one, each true one taken once (mir_eval's onset
//! F-measure with its 70 ms, made one-sided: a visual too late is seen as
//! late). The times are those of the frames the pulse struck at, fed with
//! nothing ahead of the sound heard and with `AHEAD_S` of it, as the
//! device holds it.
//!
//! The detector before the flux (`onset::Beat`, an attack of the bass
//! levels every 20 ms), measured here before it went: mean F on the
//! made-up tracks with drums, kicks 0.672, beats 0.607, 17-46 ms late.
//!
//! `cargo test --release beat_bench -- --ignored --nocapture`.

use std::f32::consts::TAU;

use super::flux::{self, CONFIRM, Flux, GROUPS, Picker, Tuning};
use super::music::music_noise;
use super::spectrum::{Fft, N};
use super::{AHEAD_S, Analysis, FETCH, Needs};
use crate::audio::vis::Heard;

const EARLY_S: f32 = 0.01;
const LATE_S: f32 = 0.08;

/// A track and its true times, in seconds.
pub struct Track {
    pub name: String,
    pub rate: u32,
    pub sound: Vec<f32>,
    /// Every kick of the bass drum.
    pub kicks: Vec<f32>,
    /// The beats of the bar (the quarter notes).
    pub beats: Vec<f32>,
}

/// The beats the scenes saw, the frame's time and the strength: fed with
/// nothing written ahead (`plain`) and with `AHEAD_S` (`ahead`).
pub struct Told {
    pub plain: Vec<(f32, f32)>,
    pub ahead: Vec<(f32, f32)>,
}

/// `sound` fed as the display feeds it at 50 frames a second, both ways.
pub fn tell(sound: &[f32], rate: u32) -> Told {
    Told { plain: struck(sound, rate, 0.0), ahead: struck(sound, rate, AHEAD_S) }
}

/// The frames the pulse struck at, `ahead_s` written after those heard.
fn struck(sound: &[f32], rate: u32, ahead_s: f32) -> Vec<(f32, f32)> {
    let step = rate as usize / 50;
    let ahead = (ahead_s * rate as f32) as usize;
    let mut a = Analysis::new();
    let mut told = Vec::new();
    for end in (FETCH..=sound.len() - ahead).step_by(step) {
        let heard = Heard { rate, end: end as u64 };
        a.feed_ahead(Some((&sound[end - FETCH..end + ahead], heard)), ahead, 0.02, Needs::default());
        if let Some(s) = a.pulse().struck {
            told.push((end as f32 / rate as f32, s));
        }
    }
    told
}

/// What was told against the truth.
#[derive(Clone, Copy, Debug, Default)]
pub struct Score {
    pub found: usize,
    pub truth: usize,
    pub hits: usize,
    /// The mean time from a true one to its beat told, in seconds.
    pub latency: f32,
}

impl Score {
    pub fn precision(&self) -> f32 {
        if self.found == 0 { 1.0 } else { self.hits as f32 / self.found as f32 }
    }

    pub fn recall(&self) -> f32 {
        if self.truth == 0 { 1.0 } else { self.hits as f32 / self.truth as f32 }
    }

    pub fn f(&self) -> f32 {
        let (p, r) = (self.precision(), self.recall());
        if p + r == 0.0 { 0.0 } else { 2.0 * p * r / (p + r) }
    }
}

/// `told` (times, in order) against `truth` (in order), from `from`
/// seconds on (the analysis starts after a window).
pub fn score(told: &[f32], truth: &[f32], from: f32) -> Score {
    let told: Vec<f32> = told.iter().copied().filter(|&t| t >= from).collect();
    let truth: Vec<f32> = truth.iter().copied().filter(|&t| t >= from).collect();
    let mut taken = vec![false; told.len()];
    let (mut hits, mut late) = (0, 0.0);
    let mut first = 0;
    for &t in &truth {
        while first < told.len() && told[first] < t - EARLY_S {
            first += 1;
        }
        if let Some(i) = (first..told.len())
            .take_while(|&i| told[i] <= t + LATE_S)
            .find(|&i| !taken[i])
        {
            taken[i] = true;
            hits += 1;
            late += told[i] - t;
        }
    }
    Score {
        found: told.len(),
        truth: truth.len(),
        hits,
        latency: if hits > 0 { late / hits as f32 } else { 0.0 },
    }
}

/// Sounds rendered into a track, each where it starts.
struct Mix {
    rate: u32,
    buf: Vec<f32>,
    /// A running count for the noise, so no two sounds share it.
    seed: usize,
}

impl Mix {
    fn new(rate: u32, seconds: f32) -> Mix {
        Mix { rate, buf: vec![0.0; (rate as f32 * seconds) as usize], seed: 1 }
    }

    /// `f(t)` for `length` seconds from `at`, added in.
    fn add(&mut self, at: f32, length: f32, mut f: impl FnMut(f32, usize) -> f32) {
        let rate = self.rate as f32;
        let a = (at * rate) as usize;
        let b = ((at + length) * rate) as usize;
        let seed = self.seed;
        self.seed += b - a.min(b) + 7919;
        for i in a..b.min(self.buf.len()) {
            self.buf[i] += f((i - a) as f32 / rate, seed + i - a);
        }
    }

    /// A bass drum: a sweep from 150 to 50 Hz, with a click of noise when
    /// `click` (metal's).
    fn kick(&mut self, at: f32, gain: f32, click: f32) {
        self.add(at, 0.4, |t, n| {
            let f = 48.0 + 100.0 * (-t * 35.0).exp();
            let phase = TAU * (48.0 * t + 100.0 / 35.0 * (1.0 - (-t * 35.0).exp()));
            let _ = f;
            let body = phase.sin() * (-t * 9.0).exp();
            let noise = music_noise(n) - music_noise(n + 1);
            gain * (body + click * noise * (-t * 250.0).exp())
        });
    }

    /// A snare: a 190 Hz tone and a burst of noise.
    fn snare(&mut self, at: f32, gain: f32) {
        self.add(at, 0.3, |t, n| {
            gain * ((TAU * 190.0 * t).sin() * 0.4 * (-t * 20.0).exp() + music_noise(n) * 0.6 * (-t * 16.0).exp())
        });
    }

    /// A hi-hat (or a ride or crash, `decay` long): noise less its
    /// neighbour (treble).
    fn hat(&mut self, at: f32, gain: f32, decay: f32) {
        self.add(at, (decay * 5.0).min(2.0), |t, n| gain * (music_noise(n) - music_noise(n + 1)) * 0.5 * (-t / decay).exp());
    }

    /// A bass guitar's note: a saw through a gentle low pass.
    fn bass(&mut self, at: f32, length: f32, f: f32, gain: f32) {
        let mut low = 0.0;
        let k = 1.0 - (-TAU * 600.0 / self.rate as f32).exp();
        self.add(at, length, |t, _| {
            let saw = (t * f).fract() * 2.0 - 1.0;
            low += (saw - low) * k;
            let env = (t / 0.004).min(1.0) * (-t * 1.5).exp() * ((length - t) / 0.01).clamp(0.0, 1.0);
            gain * low * env
        });
    }

    /// A distorted guitar's power chord (root, fifth, octave), driven
    /// hard; `mute` > 0: palm muted, dying in `mute` seconds; `tremolo` > 0:
    /// picked so many times a second.
    fn guitar(&mut self, at: f32, length: f32, root: f32, gain: f32, mute: f32, tremolo: f32) {
        let mut low = 0.0;
        let k = 1.0 - (-TAU * 3000.0 / self.rate as f32).exp();
        self.add(at, length, |t, _| {
            let x: f32 = [1.0, 1.5, 2.0, 2.0 * 1.003].iter().map(|m| (t * root * m).fract() * 2.0 - 1.0).sum::<f32>() * 0.4;
            let y = (6.0 * x).tanh();
            low += (y - low) * k;
            let mut env = (t / 0.003).min(1.0) * ((length - t) / 0.01).clamp(0.0, 1.0);
            if mute > 0.0 {
                env *= (-t / mute).exp() * 0.8 + 0.2;
            }
            if tremolo > 0.0 {
                let p = (t * tremolo).fract() / tremolo;
                env *= 0.5 + 0.5 * (-p * 40.0).exp();
            }
            gain * low * env
        });
    }

    /// A piano's note: harmonics stretched a little, the higher dying
    /// sooner, and the hammer.
    fn piano(&mut self, at: f32, f: f32, gain: f32) {
        self.add(at, 2.5, |t, n| {
            let tone: f32 = (1..8)
                .map(|h| {
                    let h = h as f32;
                    let fh = f * h * (1.0 + 0.0004 * h * h);
                    (TAU * fh * t).sin() / h * (-t * (1.0 + h * 0.8)).exp()
                })
                .sum();
            gain * (tone * 0.5 + music_noise(n) * 0.1 * (-t * 300.0).exp())
        });
    }

    /// A pad: a chord fading in and out.
    fn pad(&mut self, at: f32, length: f32, root: f32, gain: f32) {
        self.add(at, length, |t, _| {
            let env = (t / 0.6).min(1.0) * ((length - t) / 0.6).clamp(0.0, 1.0);
            gain * env * [1.0, 1.26, 1.5, 2.0].iter().map(|m| (TAU * root * m * t).sin()).sum::<f32>() * 0.25
        });
    }

    /// A voice holding a note with vibrato (5.5 a second, a third of a
    /// semitone), its harmonics as a vowel's.
    fn voice(&mut self, at: f32, length: f32, f: f32, gain: f32) {
        let mut phase = 0.0;
        let rate = self.rate as f32;
        self.add(at, length, |t, _| {
            let fv = f * 2f32.powf((TAU * 5.5 * t).sin() * 0.33 / 12.0);
            phase += fv / rate;
            let env = (t / 0.08).min(1.0) * ((length - t) / 0.1).clamp(0.0, 1.0);
            let formant = [1.0, 0.6, 0.8, 0.5, 0.3, 0.15];
            gain * env * formant.iter().enumerate().map(|(h, a)| a * (TAU * phase * (h + 1) as f32).sin()).sum::<f32>() * 0.3
        });
    }

    /// A sub bass ducking at each of `kicks` and swelling back (dance
    /// music's side chain), `f` from `at` for `length`.
    fn pump(&mut self, at: f32, length: f32, f: f32, gain: f32, kicks: &[f32]) {
        let kicks = kicks.to_vec();
        self.add(at, length, |t, _| {
            let now = at + t;
            let since = kicks.iter().rev().find(|&&k| k <= now).map_or(1.0, |&k| now - k);
            let duck = 1.0 - (-since / 0.12).exp();
            gain * duck * (TAU * f * t).sin()
        });
    }

    /// Mastered: limited softly, at `gain`.
    fn master(mut self, gain: f32) -> Vec<f32> {
        let peak = self.buf.iter().fold(0.0f32, |m, s| m.max(s.abs())).max(1e-6);
        for s in &mut self.buf {
            *s = (*s / peak * 2.0).tanh() * 0.9 * gain;
        }
        self.buf
    }
}

/// The made-up tracks, 20 s each, at 44.1 kHz (and one at 48 kHz).
pub fn synthetic() -> Vec<Track> {
    let mut tracks = Vec::new();
    let seconds = 20.0;

    // Rock, 120 a minute: kicks on 1 and 3 (and the and of 3 every other
    // bar), snare on 2 and 4, hats on the eighths, bass on the eighths, a
    // held chord a bar.
    {
        let rate = 44_100;
        let mut m = Mix::new(rate, seconds);
        let beat = 0.5;
        let (mut kicks, mut beats) = (Vec::new(), Vec::new());
        let roots = [82.4, 110.0, 98.0, 73.4];
        for bar in 0..(seconds / (4.0 * beat)) as usize {
            let t0 = bar as f32 * 4.0 * beat;
            let root = roots[bar % 4];
            m.guitar(t0, 4.0 * beat, root, 0.25, 0.0, 0.0);
            for b in 0..4 {
                beats.push(t0 + b as f32 * beat);
            }
            let mut ks = vec![t0, t0 + 2.0 * beat];
            if bar % 2 == 1 {
                ks.push(t0 + 2.5 * beat);
            }
            for &k in &ks {
                m.kick(k, 0.9, 0.1);
            }
            kicks.extend(ks);
            m.snare(t0 + beat, 0.6);
            m.snare(t0 + 3.0 * beat, 0.6);
            for e in 0..8 {
                let t = t0 + e as f32 * beat / 2.0;
                m.hat(t, 0.15, 0.04);
                m.bass(t, beat / 2.0 * 0.9, root / 2.0, 0.35);
            }
        }
        tracks.push(Track { name: "rock 120".into(), rate, sound: m.master(1.0), kicks, beats });
    }

    // Metal, 180 a minute: the double bass drum on every sixteenth for
    // four bars, then the eighths; palm-muted guitar with it, snare on 2
    // and 4, a crash each bar.
    {
        let rate = 44_100;
        let mut m = Mix::new(rate, seconds);
        let beat = 60.0 / 180.0;
        let (mut kicks, mut beats) = (Vec::new(), Vec::new());
        let roots = [82.4, 87.3, 98.0, 73.4];
        for bar in 0..(seconds / (4.0 * beat)) as usize {
            let t0 = bar as f32 * 4.0 * beat;
            let root = roots[(bar / 2) % 4];
            m.hat(t0, 0.25, 0.6);
            let per_beat = if (bar / 4) % 2 == 0 { 4 } else { 2 };
            for b in 0..4 {
                beats.push(t0 + b as f32 * beat);
                for s in 0..per_beat {
                    let t = t0 + (b as f32 + s as f32 / per_beat as f32) * beat;
                    m.kick(t, 0.8, 0.5);
                    kicks.push(t);
                    m.guitar(t, beat / per_beat as f32, root, 0.3, 0.05, 0.0);
                }
                if b % 2 == 1 {
                    m.snare(t0 + b as f32 * beat, 0.7);
                }
            }
        }
        tracks.push(Track { name: "metal double bass 180".into(), rate, sound: m.master(1.0), kicks, beats });
    }

    // Blast beats, 210 a minute: kick and snare in turn on the sixteenths,
    // a ride throughout, tremolo-picked guitar.
    {
        let rate = 48_000;
        let mut m = Mix::new(rate, seconds);
        let beat = 60.0 / 210.0;
        let (mut kicks, mut beats) = (Vec::new(), Vec::new());
        let roots = [77.8, 82.4, 92.5, 69.3];
        for bar in 0..(seconds / (4.0 * beat)) as usize {
            let t0 = bar as f32 * 4.0 * beat;
            m.guitar(t0, 4.0 * beat, roots[bar % 4], 0.3, 0.0, 4.0 / beat);
            for b in 0..4 {
                beats.push(t0 + b as f32 * beat);
                for s in 0..4 {
                    let t = t0 + (b as f32 + s as f32 / 4.0) * beat;
                    if s % 2 == 0 {
                        m.kick(t, 0.8, 0.5);
                        kicks.push(t);
                    } else {
                        m.snare(t, 0.5);
                    }
                    m.hat(t, 0.12, 0.3);
                }
            }
        }
        tracks.push(Track { name: "metal blast 210".into(), rate, sound: m.master(1.0), kicks, beats });
    }

    // A ballad, 66 a minute and quiet: a soft kick on 1 and 3, a rim on 2
    // and 4, piano on the eighths, a pad, a voice.
    {
        let rate = 44_100;
        let mut m = Mix::new(rate, seconds);
        let beat = 60.0 / 66.0;
        let (mut kicks, mut beats) = (Vec::new(), Vec::new());
        let chords = [[220.0, 261.6, 329.6], [174.6, 220.0, 261.6], [196.0, 246.9, 293.7], [164.8, 207.7, 246.9]];
        for bar in 0..(seconds / (4.0 * beat)).ceil() as usize {
            let t0 = bar as f32 * 4.0 * beat;
            let chord = chords[bar % 4];
            m.pad(t0, 4.0 * beat, chord[0] / 2.0, 0.15);
            m.voice(t0 + beat, 2.5 * beat, chord[2] * 2.0, 0.12);
            for b in 0..4 {
                beats.push(t0 + b as f32 * beat);
                if b % 2 == 0 {
                    m.kick(t0 + b as f32 * beat, 0.5, 0.0);
                    kicks.push(t0 + b as f32 * beat);
                } else {
                    m.snare(t0 + b as f32 * beat, 0.15);
                }
            }
            for e in 0..8 {
                m.piano(t0 + e as f32 * beat / 2.0, chord[e % 3], 0.25);
            }
        }
        kicks.retain(|&t| t < seconds - 0.5);
        beats.retain(|&t| t < seconds - 0.5);
        tracks.push(Track { name: "ballad 66, -20 dB".into(), rate, sound: m.master(0.1), kicks, beats });
    }

    // Solo piano, no drums: a melody over broken chords, loose in time.
    {
        let rate = 44_100;
        let mut m = Mix::new(rate, seconds);
        let mut t = 0.3;
        let notes = [261.6, 329.6, 392.0, 523.3, 493.9, 392.0, 349.2, 293.7];
        let mut i = 0;
        while t < seconds - 2.0 {
            m.piano(t, notes[i % notes.len()], 0.35);
            m.piano(t, notes[(i * 3) % notes.len()] / 4.0, 0.3);
            t += 0.28 + 0.1 * ((i * 37 % 11) as f32 / 11.0);
            i += 1;
        }
        tracks.push(Track { name: "solo piano".into(), rate, sound: m.master(0.5), kicks: Vec::new(), beats: Vec::new() });
    }

    // Dance music, 128 a minute: a kick on every beat, a sub bass ducking
    // under it, claps on 2 and 4, open hats on the off beats, a chord.
    {
        let rate = 44_100;
        let mut m = Mix::new(rate, seconds);
        let beat = 60.0 / 128.0;
        let (mut kicks, mut beats) = (Vec::new(), Vec::new());
        let n = (seconds / beat) as usize;
        for b in 0..n {
            let t = b as f32 * beat;
            kicks.push(t);
            beats.push(t);
            m.kick(t, 1.0, 0.15);
            m.hat(t + beat / 2.0, 0.2, 0.08);
            if b % 2 == 1 {
                m.snare(t, 0.5);
            }
        }
        m.pump(0.0, seconds, 43.7, 0.6, &kicks);
        for bar in 0..n / 4 {
            m.pad(bar as f32 * 4.0 * beat, 4.0 * beat, 220.0, 0.2);
        }
        tracks.push(Track { name: "dance 128, side chain".into(), rate, sound: m.master(1.0), kicks, beats });
    }

    // A quiet verse (-26 dB: a soft kit, clean guitar) for 7 s, a loud
    // chorus for 7 s, the verse again: 100 a minute.
    {
        let rate = 44_100;
        let mut m = Mix::new(rate, seconds);
        let beat = 0.6;
        let (mut kicks, mut beats) = (Vec::new(), Vec::new());
        for b in 0..(seconds / beat) as usize {
            let t = b as f32 * beat;
            let loud = (7.0..14.0).contains(&t);
            let g = if loud { 1.0 } else { 0.05 };
            beats.push(t);
            if b % 2 == 0 {
                m.kick(t, 0.9 * g, 0.2);
                kicks.push(t);
            } else {
                m.snare(t, 0.6 * g);
            }
            m.hat(t, 0.15 * g, 0.05);
            m.hat(t + beat / 2.0, 0.12 * g, 0.05);
            if loud {
                m.guitar(t, beat, 98.0, 0.3, 0.0, 0.0);
            } else {
                m.piano(t, 196.0, 0.04);
            }
        }
        tracks.push(Track { name: "quiet verse, loud chorus".into(), rate, sound: m.master(1.0), kicks, beats });
    }

    // Funk, 95 a minute: kicks on 1, the last sixteenth of 2 and the and
    // of 3; slap bass on syncopated sixteenths; snare on 2 and 4 with ghost
    // notes; hats on the sixteenths.
    {
        let rate = 44_100;
        let mut m = Mix::new(rate, seconds);
        let beat = 60.0 / 95.0;
        let (mut kicks, mut beats) = (Vec::new(), Vec::new());
        let bass_steps = [0, 3, 6, 7, 10, 12, 14];
        for bar in 0..(seconds / (4.0 * beat)) as usize {
            let t0 = bar as f32 * 4.0 * beat;
            let s = beat / 4.0;
            for b in 0..4 {
                beats.push(t0 + b as f32 * beat);
            }
            for k in [0.0, 1.75, 2.5] {
                m.kick(t0 + k * beat, 0.8, 0.1);
                kicks.push(t0 + k * beat);
            }
            m.snare(t0 + beat, 0.6);
            m.snare(t0 + 3.0 * beat, 0.6);
            m.snare(t0 + 2.25 * beat, 0.1);
            for i in 0..16 {
                m.hat(t0 + i as f32 * s, if i % 2 == 0 { 0.12 } else { 0.06 }, 0.03);
            }
            for &i in &bass_steps {
                m.bass(t0 + i as f32 * s, s * 0.8, 55.0 * if i % 4 == 2 { 2.0 } else { 1.0 }, 0.5);
            }
        }
        tracks.push(Track { name: "funk 95".into(), rate, sound: m.master(1.0), kicks, beats });
    }
    tracks
}

/// The tracks labelled in `METALAMP_BEATS`, decoded.
fn labelled() -> Vec<Track> {
    let Some(folder) = std::env::var_os("METALAMP_BEATS") else {
        return Vec::new();
    };
    let mut names: Vec<_> = std::fs::read_dir(&folder)
        .expect("METALAMP_BEATS")
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "kicks" || e == "beats"))
        .map(|p| p.with_extension(""))
        .collect();
    names.sort();
    names.dedup();
    let _com = crate::audio::mf::com_init_mta();
    let _mf = crate::audio::mf::Mf::start().unwrap();
    let read = |path: &std::path::Path| -> (Vec<f32>, Option<String>) {
        let Ok(text) = std::fs::read_to_string(path) else {
            return (Vec::new(), None);
        };
        let file = text.lines().find_map(|l| l.strip_prefix("# file:")).map(|f| f.trim().to_string());
        let times = text
            .lines()
            .filter(|l| !l.starts_with('#'))
            .filter_map(|l| l.split_whitespace().next()?.parse().ok())
            .collect();
        (times, file)
    };
    names
        .into_iter()
        .filter_map(|name| {
            let (kicks, f1) = read(&name.with_extension("kicks"));
            let (beats, f2) = read(&name.with_extension("beats"));
            let file = f1.or(f2)?;
            let mut decoder = crate::audio::decoder::Decoder::open(std::path::Path::new(&file)).ok()?;
            let (rate, channels) = (decoder.rate, usize::from(decoder.channels.max(1)));
            let mut sound = Vec::new();
            while let Ok(Some(block)) = decoder.next() {
                sound.extend(block.chunks_exact(channels).map(|f| f.iter().sum::<f32>() / channels as f32));
            }
            Some(Track {
                name: name.file_name()?.to_string_lossy().into_owned(),
                rate,
                sound,
                kicks,
                beats,
            })
        })
        .collect()
}

/// The table: each detector's F-measure, precision, recall and latency
/// against the kicks and against the beats of the bar, and the beats told
/// a minute.
#[test]
#[ignore]
fn beat_bench() {
    let mut tracks = synthetic();
    tracks.extend(labelled());
    println!(
        "{:<28} {:>4} | {:^31} | {:^31} | {:>9}",
        "track", "", "kicks: F  P  R  ms", "beats: F  P  R  ms", "per min"
    );
    let mut sums = [[0.0f32; 2]; 2];
    let mut counted = 0;
    for track in &tracks {
        let told = tell(&track.sound, track.rate);
        let from = FETCH as f32 / track.rate as f32 + 0.2;
        let minutes = (track.sound.len() as f32 / track.rate as f32 - from) / 60.0;
        for (i, (label, list)) in [("now", &told.plain), ("next", &told.ahead)].into_iter().enumerate() {
            let times: Vec<f32> = list.iter().map(|&(t, _)| t).collect();
            let k = score(&times, &track.kicks, from);
            let b = score(&times, &track.beats, from);
            let cell = |s: &Score| {
                if s.truth == 0 {
                    format!("{:^31}", "-")
                } else {
                    format!("{:>9.2} {:>4.2} {:>4.2} {:>5.0}", s.f(), s.precision(), s.recall(), s.latency * 1000.0)
                }
            };
            println!(
                "{:<28} {:>4} | {} | {} | {:>9.0}",
                if i == 0 { track.name.as_str() } else { "" },
                label,
                cell(&k),
                cell(&b),
                times.iter().filter(|&&t| t >= from).count() as f32 / minutes
            );
            if k.truth > 0 {
                sums[i][0] += k.f();
                sums[i][1] += b.f();
            }
        }
        if !track.kicks.is_empty() {
            counted += 1;
        }
    }
    for (i, label) in ["now", "next"].iter().enumerate() {
        println!(
            "mean F of {counted} tracks with drums, {label}: kicks {:.3}, beats {:.3}",
            sums[i][0] / counted as f32,
            sums[i][1] / counted as f32
        );
    }
}

#[test]
fn the_score_takes_each_true_one_once() {
    let s = score(&[1.02, 1.03, 2.5, 3.07], &[1.0, 2.0, 3.0], 0.0);
    assert_eq!((s.found, s.truth, s.hits), (4, 3, 2));
    assert!((s.latency - 0.045).abs() < 1e-4, "{}", s.latency);
    assert!((s.precision() - 0.5).abs() < 1e-6 && (s.recall() - 2.0 / 3.0).abs() < 1e-6);
    // Early by more than `EARLY_S` is a miss.
    assert_eq!(score(&[0.95], &[1.0], 0.0).hits, 0);
}

/// The flux of each group at each step of a track, laid as the analysis
/// lays them: the step's end and the flux.
fn flux_series(sound: &[f32], rate: u32, gamma: f32, lag_s: f32) -> Vec<(u64, [f32; GROUPS])> {
    let fine = (rate as f32 * flux::FINE_S).round() as usize;
    let (mut fft, mut mags, mut f) = (Fft::new(), Vec::new(), Flux::new(gamma, lag_s));
    (N.div_ceil(fine) * fine..=sound.len())
        .step_by(fine)
        .map(|end| {
            fft.magnitudes(&sound[end - N..end], &mut mags);
            (end as u64, f.feed(&mags, rate, fine))
        })
        .collect()
}

/// The times told by a picker of `tuning` in the groups' flux weighed by
/// `weights`.
fn pick(series: &[(u64, [f32; GROUPS])], rate: u32, weights: [f32; GROUPS], tuning: Tuning) -> Vec<f32> {
    let fine_s = (rate as f32 * flux::FINE_S).round() / rate as f32;
    let mut p = Picker::new(tuning);
    series
        .iter()
        .filter_map(|&(end, f)| {
            let v: f32 = f.iter().zip(&weights).map(|(f, w)| f * w).sum();
            p.feed(v, fine_s).map(|_| end as f32 / rate as f32)
        })
        .collect()
}

/// The pickers' tunings and the groups' weights tried on the made-up
/// tracks, the best by the mean F-measure against the kicks:
/// `cargo test --release beat_tuning -- --ignored --nocapture`.
#[test]
#[ignore]
fn beat_tuning() {
    let _ = CONFIRM;
    let mut tracks = synthetic();
    tracks.extend(labelled());
    let mut results = Vec::new();
    let weights = [[1.0, 0.5, 0.0, 0.0]];
    for (gamma, lag_s) in [(10.0, 0.01), (10.0, 0.02), (10.0, 0.03)] {
    let series: Vec<_> = tracks.iter().map(|t| flux_series(&t.sound, t.rate, gamma, lag_s)).collect();
    for w in weights {
        for least_share in [0.4, 0.5, 0.65] {
            for smooth_s in [0.0, 0.01, 0.02] {
                for gap_s in [0.07, 0.1] {
                    for env_release_s in [3.0] {
                        let tuning = Tuning { least_share, smooth_s, gap_s, env_release_s, ..Tuning::default() };
                        let (mut kicks, mut beats, mut n, mut piano) = (0.0, 0.0, 0, 0.0);
                        let mut per_track = Vec::new();
                        for (track, series) in tracks.iter().zip(&series) {
                            let from = FETCH as f32 / track.rate as f32 + 0.2;
                            let told = pick(series, track.rate, w, tuning);
                            if track.kicks.is_empty() {
                                let minutes = (track.sound.len() as f32 / track.rate as f32 - from) / 60.0;
                                piano += told.iter().filter(|&&t| t >= from).count() as f32 / minutes;
                                continue;
                            }
                            let k = score(&told, &track.kicks, from).f();
                            kicks += k;
                            beats += score(&told, &track.beats, from).f();
                            per_track.push(k);
                            n += 1;
                        }
                        results.push((kicks / n as f32, beats / n as f32, piano, w, tuning, per_track, lag_s));
                    }
                }
            }
        }
    }
    }
    results.sort_by(|a, b| b.0.total_cmp(&a.0));
    for (k, b, piano, w, t, per, gamma) in results.iter().take(25) {
        let per: Vec<String> = per.iter().map(|f| format!("{f:.2}")).collect();
        println!(
            "kicks {k:.3} beats {b:.3} piano {piano:4.0}/min | lag {gamma} w {w:?} share {} smooth {} gap {} release {} | {}",
            t.least_share, t.smooth_s, t.gap_s, t.env_release_s, per.join(" ")
        );
    }
}

/// `told` against `truth` (both in order) from `from` seconds on, a hit
/// within `tolerance` either way, each true one taken once: the F-measure
/// and the mean time from a true one to its hit.
fn score_around(told: &[f32], truth: &[f32], from: f32, tolerance: f32) -> (f32, f32) {
    let told: Vec<f32> = told.iter().copied().filter(|&t| t >= from).collect();
    let truth: Vec<f32> = truth.iter().copied().filter(|&t| t >= from).collect();
    let mut taken = vec![false; told.len()];
    let (mut hits, mut off) = (0, 0.0);
    for &t in &truth {
        let near = (0..told.len())
            .filter(|&i| !taken[i] && (told[i] - t).abs() <= tolerance)
            .min_by(|&a, &b| (told[a] - t).abs().total_cmp(&(told[b] - t).abs()));
        if let Some(i) = near {
            taken[i] = true;
            hits += 1;
            off += told[i] - t;
        }
    }
    let (p, r) = (hits as f32 / told.len().max(1) as f32, hits as f32 / truth.len().max(1) as f32);
    let f = if p + r == 0.0 { 0.0 } else { 2.0 * p * r / (p + r) };
    (f, if hits > 0 { off / hits as f32 } else { 0.0 })
}

/// The tempo bench (plan stage 4, item 12): the tempo tracker (`tempo`)
/// on the made-up tracks and the labelled files, against the beats of the
/// bar: the share of the estimates (from 8 s, every 0.5 s) within 4% of the
/// tempo of the true beats about them (6 s), and with twice or half of it
/// taken too; the beats told against the true ones (F, within 70 ms either
/// way, from 5 s) and how late; the tempo's confidence. The function tried
/// with two weighings of the flux's groups. `METALAMP_TRACK=<part of a
/// name>` prints that track's estimates over time.
/// `METALAMP_BEATS=<folder> cargo test --release tempo_bench -- --ignored --nocapture`.
#[test]
#[ignore]
fn tempo_bench() {
    use super::tempo::Tempo;
    let mut tracks = synthetic();
    tracks.extend(labelled());
    let show = std::env::var("METALAMP_TRACK").ok();
    let weighings = [("bass", [1.0, 0.5, 0.0, 0.0])];
    for (label, weights) in weighings {
        println!("\nfunction: {label} {weights:?}");
        println!("{:<34} {:>6} {:>6} | {:>5} {:>5} | {:>5} {:>5} | {:>5} {:>5} {:>5} {:>5}", "track", "true", "found", "acc1", "acc2", "F", "ms", "conf", "sal", "agree", "lock");
        let mut sums = [0.0f32; 4];
        let mut n = 0;
        for track in &tracks {
            let series = flux_series(&track.sound, track.rate, flux::GAMMA, flux::LAG_S);
            let fine_s = (track.rate as f32 * flux::FINE_S).round() / track.rate as f32;
            let mut tempo = Tempo::new(fine_s);
            let mut picker = Picker::default();
            let tell = (super::TELL_S / fine_s).round() as i64;
            let (mut told, mut estimates) = (Vec::new(), Vec::new());
            let (mut next, mut parts, mut locked) = (0.0, [0.0f32; 2], 0);
            for &(end, f) in &series {
                let t = end as f32 / track.rate as f32;
                let v: f32 = f.iter().zip(&weights).map(|(f, w)| f * w).sum();
                if tempo.feed(v) {
                    told.push(t);
                }
                if picker.feed(flux::beat_function(&f), fine_s).is_some() {
                    tempo.attack(tell);
                }
                if t >= next {
                    estimates.push((t, tempo.bpm(), tempo.confidence()));
                    if t >= 8.0 {
                        parts[0] += tempo.salience();
                        parts[1] += tempo.agreement();
                        locked += usize::from(tempo.locked());
                    }
                    next = t + 0.5;
                }
            }
            // The true tempo about `t`: the median of the times between the
            // true beats within 3 s.
            let true_at = |t: f32| -> Option<f32> {
                let near: Vec<f32> = track.beats.iter().copied().filter(|&b| (b - t).abs() <= 3.0).collect();
                let mut gaps: Vec<f32> = near.windows(2).map(|w| w[1] - w[0]).collect();
                if gaps.len() < 3 {
                    return None;
                }
                gaps.sort_by(f32::total_cmp);
                Some(60.0 / gaps[gaps.len() / 2])
            };
            let (mut ok1, mut ok2, mut counted, mut conf) = (0, 0, 0, 0.0);
            for &(t, bpm, c) in estimates.iter().filter(|e| e.0 >= 8.0) {
                let Some(truth) = true_at(t) else { continue };
                let near = |b: f32| (b - truth).abs() / truth <= 0.04;
                counted += 1;
                ok1 += usize::from(near(bpm));
                ok2 += usize::from(near(bpm) || near(bpm * 2.0) || near(bpm / 2.0));
                conf += c;
                if show.as_ref().is_some_and(|s| track.name.contains(s.as_str())) && (t * 2.0).round() as i32 % 4 == 0 {
                    println!("    {t:6.1} s  true {truth:6.1}  found {bpm:6.1}  conf {c:.2}");
                }
            }
            let (f, off) = score_around(&told, &track.beats, 5.0, 0.07);
            let counted_f = counted.max(1) as f32;
            let mut all: Vec<f32> = estimates.iter().filter(|e| e.0 >= 8.0).map(|e| e.1).collect();
            all.sort_by(f32::total_cmp);
            let overall = true_at(track.sound.len() as f32 / track.rate as f32 / 2.0).unwrap_or(0.0);
            let late = estimates.iter().filter(|e| e.0 >= 8.0).count().max(1) as f32;
            println!(
                "{:<34} {:>6.1} {:>6.1} | {:>5.2} {:>5.2} | {:>5.2} {:>5.0} | {:>5.2} {:>5.2} {:>5.2} {:>5.2}",
                track.name.chars().take(34).collect::<String>(),
                overall,
                all.get(all.len() / 2).copied().unwrap_or(0.0),
                ok1 as f32 / counted_f,
                ok2 as f32 / counted_f,
                f,
                off * 1000.0,
                conf / counted_f,
                parts[0] / late,
                parts[1] / late,
                locked as f32 / late
            );
            sums[0] += ok1 as f32 / counted_f;
            sums[1] += ok2 as f32 / counted_f;
            sums[2] += f;
            sums[3] += conf / counted_f;
            n += 1;
        }
        let n = n.max(1) as f32;
        println!("mean of {n} tracks: acc1 {:.3}, acc2 {:.3}, F {:.3}, conf {:.2}", sums[0] / n, sums[1] / n, sums[2] / n, sums[3] / n);
    }
}

/// Where the detector errs on the made-up tracks: the beats told that
/// match no kick and the kicks missed, as places in the bar (beats).
/// `cargo test --release beat_misses -- --ignored --nocapture`.
#[test]
#[ignore]
fn beat_misses() {
    let names = std::env::var("METALAMP_TRACK").unwrap_or_else(|_| "rock,verse,funk,ballad".into());
    for track in synthetic() {
        if !names.split(',').any(|n| track.name.contains(n)) {
            continue;
        }
        let series = flux_series(&track.sound, track.rate, flux::GAMMA, flux::LAG_S);
        let told = pick(&series, track.rate, [1.0, 0.5, 0.0, 0.0], Tuning::default());
        let beat = track.beats.get(1).zip(track.beats.first()).map_or(0.5, |(b, a)| b - a);
        let place = |t: f32| format!("{:.0}:{:.2}", (t / beat / 4.0).floor(), (t / beat) % 4.0);
        let near = |t: f32, list: &[f32]| list.iter().any(|&k| t >= k - EARLY_S && t <= k + LATE_S);
        let false_told: Vec<String> = told.iter().filter(|&&t| t > 0.4 && !near(t, &track.kicks)).map(|&t| place(t)).collect();
        let missed: Vec<String> = track.kicks.iter().filter(|&&k| k > 0.4 && !told.iter().any(|&t| t >= k - EARLY_S && t <= k + LATE_S)).map(|&k| place(k)).collect();
        println!("{}\n  false ({}): {}\n  missed ({}): {}", track.name, false_told.len(), false_told.join(" "), missed.len(), missed.join(" "));
    }
}

/// `seconds` of a file from `from`, mixed to mono, and its rate.
fn decode(path: &std::path::Path, from: f32, seconds: f32) -> Option<(Vec<f32>, u32)> {
    use crate::audio::decoder::{Decoder, SECOND};
    let mut decoder = Decoder::open(path).ok()?;
    // From the start as `labelled` reads it, not sought.
    if from > 0.0 {
        decoder.seek((from * SECOND as f32) as i64).ok()?;
    }
    let (rate, channels) = (decoder.rate, usize::from(decoder.channels.max(1)));
    let mut sound = Vec::new();
    while sound.len() < (rate as f32 * seconds) as usize {
        let Ok(Some(block)) = decoder.next() else { break };
        sound.extend(block.chunks_exact(channels).map(|f| f.iter().sum::<f32>() / channels as f32));
    }
    Some((sound, rate))
}

/// The most common time between beats (10 ms bins, 0.2-1.5 s) and the
/// share of the times between beats that are near a multiple of it.
fn regularity(times: &[f32]) -> (f32, f32) {
    let gaps: Vec<f32> = times.windows(2).map(|w| w[1] - w[0]).collect();
    let mut bins = [0usize; 150];
    for &g in &gaps {
        let b = (g * 100.0).round() as usize;
        if (20..150).contains(&b) {
            bins[b] += 1;
            bins[b - 1] += 1;
            if b + 1 < 150 {
                bins[b + 1] += 1;
            }
        }
    }
    let Some((best, _)) = bins.iter().enumerate().max_by_key(|&(_, n)| *n) else {
        return (0.0, 0.0);
    };
    let period = best as f32 / 100.0;
    let near = gaps
        .iter()
        .filter(|&&g| {
            let k = (g / period).round().max(1.0);
            (g - k * period).abs() <= 0.02 * k.sqrt()
        })
        .count();
    (period, near as f32 / gaps.len().max(1) as f32)
}

/// The beat on real music, no times known: the beats a minute, how
/// regular (the share of the times between beats near multiples of the
/// most common), how far looking ahead agrees with not (the same beats
/// some 45 ms sooner) and the beat with itself at a tenth of the gain.
/// `METALAMP_TRACKS=<file of paths, a line each> cargo test --release
/// beat_real -- --ignored --nocapture` (60 s of each from 30 s).
#[test]
#[ignore]
fn beat_real() {
    let list = std::env::var("METALAMP_TRACKS").expect("METALAMP_TRACKS");
    let text = std::fs::read_to_string(list).expect("METALAMP_TRACKS");
    let _com = crate::audio::mf::com_init_mta();
    let _mf = crate::audio::mf::Mf::start().unwrap();
    println!("{:<44} | {:>7} | {:>17} | {:>6} {:>6}", "track", "per min", "period, share", "ahead", "gain");
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
        let path = std::path::Path::new(line);
        let Some((sound, rate)) = decode(path, 30.0, 60.0) else {
            println!("{line}: not decoded");
            continue;
        };
        let told = tell(&sound, rate);
        let quiet: Vec<f32> = sound.iter().map(|s| s * 0.1).collect();
        let told_quiet = tell(&quiet, rate);
        let times = |l: &[(f32, f32)]| l.iter().map(|&(t, _)| t).collect::<Vec<f32>>();
        let (plain, ahead) = (times(&told.plain), times(&told.ahead));
        let minutes = sound.len() as f32 / rate as f32 / 60.0;
        let (period, share) = regularity(&ahead);
        // Agreement: the same beat told within 50 ms either way.
        let agree = |a: &[f32], b: &[f32]| {
            let hits = a.iter().filter(|&&t| b.iter().any(|&u| (u - t).abs() <= 0.05)).count();
            2.0 * hits as f32 / (a.len() + b.len()).max(1) as f32
        };
        let sooner: Vec<f32> = plain.iter().map(|t| t - 0.045).collect();
        let name: String = path.file_stem().map(|s| s.to_string_lossy().chars().take(44).collect()).unwrap_or_default();
        println!(
            "{name:<44} | {:>7.0} | {period:>6.2} s {share:>8.2} | {:>6.2} {:>6.2}",
            ahead.len() as f32 / minutes,
            agree(&ahead, &sooner),
            agree(&ahead, &times(&told_quiet.ahead)),
        );
    }
}

/// The files of `METALAMP_TRACKS` decoded as the bench decodes them, mixed
/// to mono, into 16-bit WAV files in `METALAMP_DUMP=<folder>`, for labelling
/// them elsewhere on the very samples the bench hears (a decoder of its
/// own may skip an MP3's encoder delay or not: 25 ms either way).
/// `cargo test --release beat_dump -- --ignored --nocapture`.
#[test]
#[ignore]
fn beat_dump() {
    let list = std::env::var("METALAMP_TRACKS").expect("METALAMP_TRACKS");
    let out = std::path::PathBuf::from(std::env::var_os("METALAMP_DUMP").expect("METALAMP_DUMP"));
    let text = std::fs::read_to_string(list).expect("METALAMP_TRACKS");
    let _com = crate::audio::mf::com_init_mta();
    let _mf = crate::audio::mf::Mf::start().unwrap();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
        let path = std::path::Path::new(line);
        let Some((sound, rate)) = decode(path, 0.0, f32::MAX) else {
            println!("{line}: not decoded");
            continue;
        };
        let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let bytes = (sound.len() * 2) as u32;
        let mut wav = Vec::with_capacity(44 + bytes as usize);
        wav.extend(b"RIFF");
        wav.extend((36 + bytes).to_le_bytes());
        wav.extend(b"WAVEfmt ");
        wav.extend(16u32.to_le_bytes());
        wav.extend(1u16.to_le_bytes());
        wav.extend(1u16.to_le_bytes());
        wav.extend(rate.to_le_bytes());
        wav.extend((rate * 2).to_le_bytes());
        wav.extend(2u16.to_le_bytes());
        wav.extend(16u16.to_le_bytes());
        wav.extend(b"data");
        wav.extend(bytes.to_le_bytes());
        for s in &sound {
            wav.extend(((s.clamp(-1.0, 1.0) * 32767.0).round() as i16).to_le_bytes());
        }
        let file = out.join(format!("{stem}.wav"));
        std::fs::write(&file, wav).expect("written");
        println!("{} ({rate} Hz, {:.0} s)", file.display(), sound.len() as f32 / rate as f32);
    }
}

/// A picture of a file's bass and the beats told, to judge by eye where no
/// times are known: rows of 5 s, the envelope under 120 Hz (two one-pole
/// low passes) in grey, over 2 kHz in blue, the flux's function in yellow,
/// the frames the pulse struck at (looking ahead) red from the top, the
/// steps a picker tuned by `METALAMP_SHARE` and `METALAMP_SMOOTH` tells at
/// green from the bottom, a tick a second.
/// `METALAMP_SAMPLE=<file> METALAMP_FROM=<s> METALAMP_FRAMES=<png> cargo
/// test --release beat_plot -- --ignored`.
#[test]
#[ignore]
fn beat_plot() {
    use egui::{Color32, Pos2, Rect, Stroke, pos2, vec2};
    let path = std::env::var_os("METALAMP_SAMPLE").expect("METALAMP_SAMPLE");
    let out = std::env::var("METALAMP_FRAMES").expect("METALAMP_FRAMES");
    let from: f32 = std::env::var("METALAMP_FROM").ok().and_then(|s| s.parse().ok()).unwrap_or(60.0);
    let _com = crate::audio::mf::com_init_mta();
    let _mf = crate::audio::mf::Mf::start().unwrap();
    let (sound, rate) = decode(std::path::Path::new(&path), from, 16.0).expect("decoded");
    let told = tell(&sound, rate);
    let envelope = |cut: f32, high: bool| -> Vec<f32> {
        let k = 1.0 - (-TAU * cut / rate as f32).exp();
        let (mut a, mut b, mut e) = (0.0, 0.0, 0.0);
        let ke = 1.0 - (-TAU * 30.0 / rate as f32).exp();
        sound
            .iter()
            .map(|&s| {
                a += (s - a) * k;
                b += (a - b) * k;
                let x = if high { s - b } else { b };
                e += (x.abs() - e) * ke;
                e
            })
            .collect()
    };
    let (bass, treble) = (envelope(120.0, false), envelope(2000.0, true));
    // The new detector's function, a step a value, held to the next.
    let lag_s = std::env::var("METALAMP_LAG").ok().and_then(|s| s.parse().ok()).unwrap_or(flux::LAG_S);
    let mut odf = vec![0.0; sound.len()];
    let series = flux_series(&sound, rate, flux::GAMMA, lag_s);
    let var = |name: &str, default: f32| std::env::var(name).ok().and_then(|s| s.parse().ok()).unwrap_or(default);
    let tuning = Tuning {
        least_share: var("METALAMP_SHARE", Tuning::default().least_share),
        smooth_s: var("METALAMP_SMOOTH", Tuning::default().smooth_s),
        ..Tuning::default()
    };
    let picked = pick(&series, rate, [1.0, 0.5, 0.0, 0.0], tuning);
    let fine = (rate as f32 * flux::FINE_S).round() as usize;
    for &(end, f) in &series {
        let v = flux::beat_function(&f);
        let a = end as usize;
        let n = odf.len();
        odf[a.min(n)..(a + fine).min(n)].fill(v);
    }
    let peak = |v: &[f32]| v.iter().fold(1e-6f32, |m, &x| m.max(x));
    let (pb, pt, po) = (peak(&bass), peak(&treble), peak(&odf));
    let row_s = 5.0;
    let size = vec2(1500.0, 110.0);
    let rect = Rect::from_min_size(pos2(0.0, 0.0), size);
    let mut renderer = crate::ui::raster::Renderer::new(1.0);
    let mut frames = Vec::new();
    let start = FETCH as f32 / rate as f32 + 0.3;
    let mut t0 = start;
    while t0 + row_s <= sound.len() as f32 / rate as f32 {
        frames.push(renderer.frame(rect, Color32::from_gray(16), |p| {
            let x = |t: f32| (t - t0) / row_s * size.x;
            for (env, top, colour) in [(&bass, pb, Color32::from_gray(170)), (&treble, pt, Color32::from_rgb(70, 110, 200)), (&odf, po, Color32::from_rgb(230, 180, 40))] {
                let points: Vec<Pos2> = (0..size.x as usize)
                    .map(|px| {
                        let i = ((t0 + px as f32 / size.x * row_s) * rate as f32) as usize;
                        let a = (i.saturating_sub(rate as usize / 1500)..(i + rate as usize / 1500).min(env.len())).map(|j| env[j]).fold(0.0, f32::max);
                        pos2(px as f32, size.y - 4.0 - a / top * (size.y - 30.0))
                    })
                    .collect();
                p.add(egui::Shape::line(points, Stroke::new(1.0, colour)));
            }
            for s in (t0.ceil() as i32)..=((t0 + row_s) as i32) {
                p.vline(x(s as f32), 0.0..=6.0, Stroke::new(1.0, Color32::WHITE));
            }
            for &(t, s) in told.ahead.iter().filter(|&&(t, _)| t >= t0 && t < t0 + row_s) {
                p.vline(x(t), 0.0..=10.0 + 14.0 * s, Stroke::new(2.0, Color32::from_rgb(230, 60, 50)));
            }
            for &t in picked.iter().filter(|&&t| t >= t0 && t < t0 + row_s) {
                p.vline(x(t), size.y - 22.0..=size.y, Stroke::new(2.0, Color32::from_rgb(60, 220, 90)));
            }
        }));
        t0 += row_s;
    }
    crate::ui::raster::save(&out, &frames, renderer.pixels(size));
}
