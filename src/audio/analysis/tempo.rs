//! The tempo and the beats of the bar, followed in the beat's function
//! (plan stage 4), after Davies and Plumbley ("Context-dependent beat
//! tracking of musical audio", 2007), Ellis ("Beat tracking by dynamic
//! programming", 2007) and Stark, Davies and Plumbley ("Real-time
//! beat-synchronous analysis of musical audio", DAFx 2009); written from
//! the papers (BTrack, their code, is GPL).
//!
//! The function's steps are summed in pairs into frames of about 10 ms.
//! Every `TEMPO_EVERY_S` the last `HISTORY_S` of it, less its moving mean,
//! give an autocorrelation, the recent frames weighing more (`RECENT_S`);
//! a comb over each tempo's period and its
//! multiples, weighed by a prior about `PRIOR_BPM`, is what that tempo is
//! seen to be worth, and the tempo goes from one estimate to the next by a
//! transition favouring small changes. A change to twice or half the tempo
//! is taken only when it holds `OCTAVE_HOLD_S`.
//!
//! The phase: a cumulative score, each frame its function's value and,
//! weighed by `ALPHA`, the best score a beat period before (a window from
//! half to twice the period, weighed by a log-Gaussian about it). Half way
//! between two beats the score is carried on a period ahead with nothing
//! more heard, and the next beat is where it peaks near a period after the
//! last; the beat is told when its frame comes.
//!
//! The confidence: how clear the comb's peak is (`salience`) and how many
//! of the last beats told had an attack of the beat (`flux::Picker`, told
//! to it by `attack`) within `NEAR_S` (`agreement`); `locked` once it is
//! over `LOCK_ON`, until it falls under `LOCK_OFF`.

use std::collections::VecDeque;

/// Frames of two of the function's steps.
const STEPS_PER_FRAME: u32 = 2;
/// The function kept for the tempo, in seconds.
const HISTORY_S: f32 = 6.0;
/// How fast the past weighs less in the autocorrelation: a pair of frames
/// this much older weighs 1/e as much. Unweighed, a change of tempo was
/// followed in 5.5-7 s (the old one gone from the history); weighed, in
/// 2.5-4 s (`a_change_of_tempo_is_followed_within_4_s`); the bench's
/// labelled files about the same (2 s and 2.5 s: no change).
const RECENT_S: f32 = 1.5;
const TEMPO_EVERY_S: f32 = 0.5;
pub const BPM_LOW: f32 = 60.0;
pub const BPM_HIGH: f32 = 200.0;
const BPM_STEP: f32 = 1.0;
const PRIOR_BPM: f32 = 120.0;
/// The weight of the past in the cumulative score.
const ALPHA: f32 = 0.9;
/// How narrow the log-Gaussian about a period is.
const TIGHT: f32 = 5.0;
/// A tempo's step to the next estimate: a Gaussian of the log ratio of
/// their periods.
const TRANSITION: f32 = 0.04;
const OCTAVE_HOLD_S: f32 = 2.5;
/// No beats told before this much was heard.
const WARM_S: f32 = 3.0;
/// A beat is told this long before the frame it is predicted at: the
/// function peaks that much after the onset (the window, the flux's lag).
const LEAD_S: f32 = 0.04;
/// The weight of a tempo's half and double in what it is worth (a tempo
/// whose half and double are pulses too is the metre's).
const SUPPORT: f32 = 0.5;
/// An attack this near a beat told is on it.
pub const NEAR_S: f32 = 0.05;
/// A beat is judged this long after it, when the attacks about it are
/// known (they are told some 55 ms late).
const JUDGE_S: f32 = 0.15;
/// The weight of each beat judged in `agreement`.
const AGREEMENT_STEP: f32 = 0.2;
/// The salience counted from this (a comb of noise has about 0.4) to
/// 0.4 over it.
const SALIENCE_FROM: f32 = 0.4;
const LOCK_ON: f32 = 0.55;
const LOCK_OFF: f32 = 0.35;

/// The tempo and the beats followed so far.
pub struct Tempo {
    frame_s: f32,
    /// Steps summed into the frame being made.
    pending: (u32, f32),
    odf: VecDeque<f32>,
    score: VecDeque<f32>,
    /// Frames made so far.
    frames: i64,
    since_tempo: usize,
    /// Each tempo's worth now (`bpms`), summing to 1.
    states: Vec<f32>,
    bpms: Vec<f32>,
    /// The tempo followed, its period in frames, and an octave away
    /// waiting to be taken: its tempo and since when.
    bpm: f32,
    period: f32,
    octave: Option<(f32, usize)>,
    salience: f32,
    /// The share of the last beats with an attack on them, and the steps
    /// of the attacks heard lately and of the beats told not judged yet.
    agreement: f32,
    attacks: VecDeque<i64>,
    judged: VecDeque<i64>,
    locked: bool,
    /// Steps fed so far.
    steps: i64,
    last_beat: Option<i64>,
    next_beat: Option<i64>,
    predicted: bool,
}

impl Tempo {
    /// For the function's steps of `step_s` seconds.
    pub fn new(step_s: f32) -> Tempo {
        let frame_s = step_s * STEPS_PER_FRAME as f32;
        let n = ((BPM_HIGH - BPM_LOW) / BPM_STEP).round() as usize + 1;
        let bpms: Vec<f32> = (0..n).map(|i| BPM_LOW + i as f32 * BPM_STEP).collect();
        Tempo {
            frame_s,
            pending: (0, 0.0),
            odf: VecDeque::new(),
            score: VecDeque::new(),
            frames: 0,
            since_tempo: 0,
            states: vec![1.0 / n as f32; n],
            bpms,
            bpm: PRIOR_BPM,
            period: 60.0 / (PRIOR_BPM * frame_s),
            octave: None,
            salience: 0.0,
            agreement: 0.0,
            attacks: VecDeque::new(),
            judged: VecDeque::new(),
            locked: false,
            steps: 0,
            last_beat: None,
            next_beat: None,
            predicted: false,
        }
    }

    pub fn bpm(&self) -> f32 {
        self.bpm
    }

    /// How clear the comb's peak is (0-1): over the comb's mean.
    #[cfg(test)]
    pub fn salience(&self) -> f32 {
        self.salience
    }

    /// The share of the last beats told with an attack on them.
    #[cfg(test)]
    pub fn agreement(&self) -> f32 {
        self.agreement
    }

    /// How sure the tempo and the beats are (0-1): the salience and the
    /// agreement together.
    pub fn confidence(&self) -> f32 {
        let salience = ((self.salience - SALIENCE_FROM) / 0.4).clamp(0.0, 1.0);
        (salience * self.agreement).sqrt()
    }

    /// Sure enough to go by (`LOCK_ON`, then down to `LOCK_OFF`).
    pub fn locked(&self) -> bool {
        self.locked
    }

    /// The step (counted from the first fed) the next beat is heard at,
    /// once one is predicted.
    pub fn next_step(&self) -> Option<i64> {
        let lead = (LEAD_S / self.frame_s).round() as i64;
        let per = STEPS_PER_FRAME as i64;
        self.next_beat.map(|n| (n - lead) * per + per - 1)
    }

    /// An attack of the beat heard `ago` steps before the step last fed.
    pub fn attack(&mut self, ago: i64) {
        self.attacks.push_back(self.steps - 1 - ago);
    }

    /// The function's next step: whether a beat of the bar is told at it.
    pub fn feed(&mut self, value: f32) -> bool {
        self.steps += 1;
        let step_s = self.frame_s / STEPS_PER_FRAME as f32;
        self.judge(step_s);
        self.pending.0 += 1;
        self.pending.1 += value;
        if self.pending.0 < STEPS_PER_FRAME {
            return false;
        }
        let odf = std::mem::take(&mut self.pending).1;
        let told = self.frame(odf);
        if told {
            self.judged.push_back(self.steps - 1);
        }
        told
    }

    /// The beats told `JUDGE_S` ago judged by the attacks about them; the
    /// lock taken or let go.
    fn judge(&mut self, step_s: f32) {
        let after = (JUDGE_S / step_s).round() as i64;
        let near = (NEAR_S / step_s).round() as i64;
        while let Some(&beat) = self.judged.front()
            && beat + after <= self.steps
        {
            self.judged.pop_front();
            let hit = self.attacks.iter().any(|&a| (a - beat).abs() <= near);
            self.agreement += (f32::from(u8::from(hit)) - self.agreement) * AGREEMENT_STEP;
        }
        let keep = (2.0 / step_s) as i64;
        while self.attacks.front().is_some_and(|&a| a + keep < self.steps) {
            self.attacks.pop_front();
        }
        let c = self.confidence();
        self.locked = if self.locked { c >= LOCK_OFF } else { c >= LOCK_ON };
    }

    fn frame(&mut self, odf: f32) -> bool {
        let kept = (HISTORY_S / self.frame_s) as usize;
        self.odf.push_back(odf);
        if self.odf.len() > kept {
            self.odf.pop_front();
        }
        let past = self.best_before(&self.score, self.score.len() as isize);
        self.score.push_back((1.0 - ALPHA) * odf + ALPHA * past);
        if self.score.len() > kept {
            self.score.pop_front();
        }
        let t = self.frames;
        self.frames += 1;
        self.since_tempo += 1;
        if self.since_tempo as f32 * self.frame_s >= TEMPO_EVERY_S {
            self.since_tempo = 0;
            self.estimate();
        }
        if (t as f32) * self.frame_s < WARM_S {
            return false;
        }
        let period = self.period.round() as i64;
        let Some(last) = self.last_beat else {
            // The first: the score's peak in the last period.
            let n = self.score.len();
            let back = (0..(period as usize).min(n))
                .max_by(|&a, &b| self.score[n - 1 - a].total_cmp(&self.score[n - 1 - b]))
                .unwrap_or(0);
            self.last_beat = Some(t - back as i64);
            self.next_beat = Some(t - back as i64 + period);
            self.predicted = false;
            return false;
        };
        let lead = (LEAD_S / self.frame_s).round() as i64;
        if let Some(next) = self.next_beat.filter(|&next| t >= next - lead) {
            self.last_beat = Some(next);
            self.next_beat = Some(next + period);
            self.predicted = false;
            return true;
        }
        if !self.predicted && t - last >= period / 2 {
            self.predicted = true;
            self.next_beat = Some(t + self.predict(last + period - t));
        }
        false
    }

    /// The best of `score` a period before index `at` (the index past its
    /// end: the next frame), weighed by the log-Gaussian about the period.
    fn best_before(&self, score: &VecDeque<f32>, at: isize) -> f32 {
        let tau = self.period;
        let (from, to) = ((2.0 * tau).round() as isize, (tau / 2.0).round().max(1.0) as isize);
        (to..=from)
            .filter_map(|v| {
                let i = at - v;
                (i >= 0 && (i as usize) < score.len()).then(|| weight(v as f32, tau) * score[i as usize])
            })
            .fold(0.0, f32::max)
    }

    /// The frames from now to the next beat: the score carried on a period
    /// and a half with nothing heard, weighed by a Gaussian about
    /// `expected` frames ahead.
    fn predict(&self, expected: i64) -> i64 {
        let tau = self.period;
        let ahead = (1.5 * tau).round() as usize;
        let mut score = self.score.clone();
        let start = score.len();
        for _ in 0..ahead {
            let best = self.best_before(&score, score.len() as isize);
            score.push_back(ALPHA * best);
        }
        let sigma = tau / 4.0;
        (1..=ahead)
            .max_by(|&a, &b| {
                let w = |k: usize| {
                    let d = k as f32 - expected as f32;
                    score[start + k - 1] * (-d * d / (2.0 * sigma * sigma)).exp()
                };
                w(a).total_cmp(&w(b))
            })
            .unwrap_or(expected.max(1) as usize) as i64
    }

    /// The tempo from the function kept.
    fn estimate(&mut self) {
        let n = self.odf.len();
        let longest = 60.0 / (BPM_LOW * self.frame_s);
        if (n as f32) < 2.5 * longest {
            return;
        }
        // Less its moving mean over 16 frames, the rises only.
        let odf: Vec<f32> = self.odf.iter().copied().collect();
        let half = 8usize;
        let flat: Vec<f32> = (0..n)
            .map(|i| {
                let (a, b) = (i.saturating_sub(half), (i + half + 1).min(n));
                let mean = odf[a..b].iter().sum::<f32>() / (b - a) as f32;
                (odf[i] - mean).max(0.0)
            })
            .collect();
        let lags = ((4.0 * longest).ceil() as usize + 4).min(n - 1);
        // Each pair of frames weighed by how recent both are, falling to
        // 1/e in `RECENT_S`, over the weights of the lag's pairs.
        let w: Vec<f32> = (0..n).map(|i| (-((n - 1 - i) as f32) * self.frame_s / RECENT_S).exp()).collect();
        let acf: Vec<f32> = (0..=lags)
            .map(|l| {
                let (mut sum, mut weights) = (0.0, 0.0);
                for i in 0..n - l {
                    let ww = w[i] * w[i + l];
                    sum += ww * flat[i] * flat[i + l];
                    weights += ww;
                }
                sum / weights
            })
            .collect();
        let at = |x: f32| -> f32 {
            let i = x.floor() as usize;
            if i + 1 >= acf.len() {
                return 0.0;
            }
            let f = x - i as f32;
            acf[i] * (1.0 - f) + acf[i + 1] * f
        };
        let beta = 60.0 / (PRIOR_BPM * self.frame_s);
        let raw = |bpm: f32| -> f32 {
            let tau = 60.0 / (bpm * self.frame_s);
            (1..=4)
                .map(|p| {
                    let width = 2 * p - 1;
                    (1 - p..p).map(|v| at(p as f32 * tau + v as f32)).sum::<f32>() / width as f32
                })
                .sum()
        };
        let comb: Vec<f32> = self
            .bpms
            .iter()
            .map(|&bpm| {
                let tau = 60.0 / (bpm * self.frame_s);
                let prior = tau / (beta * beta) * (-tau * tau / (2.0 * beta * beta)).exp();
                (raw(bpm) + SUPPORT * (raw(bpm / 2.0) + raw(bpm * 2.0))) * prior
            })
            .collect();
        let top = comb.iter().copied().fold(0.0, f32::max);
        if top <= 0.0 {
            return;
        }
        let mean = comb.iter().sum::<f32>() / comb.len() as f32;
        self.salience = ((top - mean) / top).clamp(0.0, 1.0);
        // Less its moving mean over the tempos, the rises only.
        let m = comb.len();
        let seen: Vec<f32> = (0..m)
            .map(|i| {
                let (a, b) = (i.saturating_sub(8), (i + 9).min(m));
                let mean = comb[a..b].iter().sum::<f32>() / (b - a) as f32;
                (comb[i] - mean).max(0.0) + 1e-6
            })
            .collect();
        let states: Vec<f32> = (0..m)
            .map(|j| {
                let from = (0..m)
                    .map(|i| {
                        let d = (self.bpms[i] / self.bpms[j]).ln() / TRANSITION;
                        self.states[i] * (-d * d / 2.0).exp()
                    })
                    .fold(0.0, f32::max);
                from * seen[j]
            })
            .collect();
        let total: f32 = states.iter().sum();
        if total <= 0.0 {
            return;
        }
        self.states = states.iter().map(|s| s / total).collect();
        let best = (0..m).max_by(|&a, &b| self.states[a].total_cmp(&self.states[b])).unwrap_or(0);
        let bpm = self.bpms[best];
        let ratio = bpm / self.bpm;
        let octave = (ratio - 2.0).abs() < 0.12 || (ratio - 0.5).abs() < 0.03;
        if octave {
            let hold = (OCTAVE_HOLD_S / TEMPO_EVERY_S).round() as usize;
            let held = match self.octave {
                Some((b, n)) if (b / bpm - 1.0).abs() < 0.04 => n + 1,
                _ => 1,
            };
            self.octave = Some((bpm, held));
            if held < hold {
                return;
            }
        }
        self.octave = None;
        self.bpm = bpm;
        self.period = 60.0 / (bpm * self.frame_s);
    }
}

/// The log-Gaussian about `tau` frames back of a frame `v` back.
fn weight(v: f32, tau: f32) -> f32 {
    let x = TIGHT * (v / tau).ln();
    (-x * x / 2.0).exp()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A click every `beat` seconds at steps of 5 ms: the tempo found and
    /// the beats told on the clicks. Clicks at 174 may as well be 87 a
    /// minute (the half nearer the prior, as heard in drum and bass).
    #[test]
    fn a_steady_click_gives_its_tempo_and_beats_on_it() {
        for bpm in [90.0f32, 128.0, 174.0] {
            let mut t = Tempo::new(0.005);
            let beat = 60.0 / bpm;
            let mut told = Vec::new();
            for i in 0..(20.0 / 0.005) as usize {
                let time = i as f32 * 0.005;
                let phase = time % beat;
                let v = if phase < 0.005 { 1.0 } else { 0.0 };
                if t.feed(v) {
                    told.push(time);
                }
            }
            let found = t.bpm();
            assert!((found - bpm).abs() <= 2.0 || (bpm > 160.0 && (found - bpm / 2.0).abs() <= 1.5), "{bpm}: {found}");
            // The clicks' function peaks on them: the beats come `LEAD_S`
            // before them, give or take a frame.
            let off: Vec<f32> = told
                .iter()
                .filter(|&&x| x > 10.0)
                .map(|&x| (x + beat / 2.0) % beat - beat / 2.0)
                .collect();
            assert!(!off.is_empty() && off.iter().all(|&d| (d + LEAD_S).abs() < 0.015), "{bpm}: {off:?}");
        }
    }

    const STEP: f32 = 0.005;

    /// The tempo fed `secs` of `f` (the function's value at a time): the
    /// tempo after each step and the times beats were told at.
    fn follow(secs: f32, f: impl Fn(f32) -> f32) -> (Vec<f32>, Vec<f32>) {
        let mut t = Tempo::new(STEP);
        let (mut bpms, mut told) = (Vec::new(), Vec::new());
        for i in 0..(secs / STEP) as usize {
            let time = i as f32 * STEP;
            if t.feed(f(time)) {
                told.push(time);
            }
            bpms.push(t.bpm());
        }
        (bpms, told)
    }

    /// 1 on the step of a beat `beat` seconds apart from `from`.
    fn click(time: f32, from: f32, beat: f32) -> f32 {
        let phase = (time - from).rem_euclid(beat);
        if time >= from && phase < STEP { 1.0 } else { 0.0 }
    }

    /// How far each beat told after `from` is from the nearest of beats
    /// `beat` seconds apart from `start`, less `LEAD_S` (they are told
    /// that much early): about 0 when they are on them.
    fn off(told: &[f32], from: f32, start: f32, beat: f32) -> Vec<f32> {
        told.iter()
            .filter(|&&x| x > from)
            .map(|&x| (x + LEAD_S - start + beat / 2.0).rem_euclid(beat) - beat / 2.0)
            .collect()
    }

    /// A click every half second with 2 s of silence in the middle: the
    /// beats go on through it on the same grid, and so does the tempo.
    #[test]
    fn a_pause_keeps_the_phase() {
        let beat = 0.5;
        let (bpms, told) = follow(20.0, |x| if (10.0..12.0).contains(&x) { 0.0 } else { click(x, 0.0, beat) });
        assert!(bpms[(10.0 / STEP) as usize..].iter().all(|&b| b == 120.0), "{:?}", bpms.last());
        let off = off(&told, 5.0, 0.0, beat);
        assert!(off.iter().all(|d| d.abs() < 0.015), "{off:?}");
        let gaps: Vec<f32> = told.windows(2).filter(|w| w[0] > 5.0).map(|w| w[1] - w[0]).collect();
        assert!(gaps.iter().all(|&g| (g - beat).abs() < 0.015), "{gaps:?}");
    }

    /// The tempo changing at 12 s, the beats starting anew there: the new
    /// one followed within 4 s (5.5-7 s with the history unweighed), and
    /// the beats on its clicks by 10 s after it: they are by 16 s, but
    /// from 128 to 100 they hold the off-beat (half a period away) from 16
    /// to 20 s, the score built on the old beats (the beats then miss the
    /// attacks, so the lock lets go and the scenes do not move on them).
    #[test]
    fn a_change_of_tempo_is_followed_within_4_s() {
        for (a, b) in [(120.0f32, 140.0f32), (128.0, 100.0), (90.0, 110.0), (140.0, 120.0), (100.0, 128.0)] {
            let (bpms, told) = follow(26.0, |x| if x < 12.0 { click(x, 0.0, 60.0 / a) } else { click(x, 12.0, 60.0 / b) });
            let wrong = bpms.iter().rposition(|&v| (v - b).abs() > 2.0).map_or(0.0, |i| (i + 1) as f32 * STEP);
            assert!(wrong - 12.0 <= 4.0 + STEP, "{a} to {b}: {:.2} s", wrong - 12.0);
            let off = off(&told, 22.0, 12.0, 60.0 / b);
            assert!(!off.is_empty() && off.iter().all(|d| d.abs() < 0.015), "{a} to {b}: {off:?}");
        }
    }

    /// A kick in sixteenths, the quarters accented (the snare): the pulse
    /// followed is the quarters' (or half it), not the sixteenths' nor the
    /// eighths', and the beats are on the quarters. Weak: with the
    /// sixteenths at half the quarters' strength 150 is followed at 100,
    /// and 170 and 180 at two thirds with any (on the bench's made-up
    /// double bass drum at 180, as sound through the flux, 90 is found).
    #[test]
    fn sixteenths_over_quarters_follow_the_quarters() {
        for bpm in [100.0f32, 110.0, 120.0, 130.0, 140.0, 150.0, 160.0] {
            let q = 60.0 / bpm;
            let (bpms, told) = follow(20.0, |x| click(x, 0.0, q).max(0.3 * click(x, 0.0, q / 4.0)));
            let found = *bpms.last().unwrap();
            assert!((found - bpm).abs() <= 2.0 || (found - bpm / 2.0).abs() <= 1.5, "{bpm}: {found}");
            let off = off(&told, 10.0, 0.0, q);
            assert!(!off.is_empty() && off.iter().all(|d| d.abs() < 0.015), "{bpm}: {off:?}");
        }
    }
}