//! The notes heard (`audio::analysis::notes`) written on a stave of light
//! (`Visual::Chroma`): each note picked out of the sound (`pick`) starts at
//! the right with a flash, its head on its own line or space, and flies
//! left along the stave, a trail behind it for as long as it sounds. A
//! treble and a bass stave, or the treble one alone in a low display (the
//! notes outside moved by octaves). The staves sway with the bass; a beat
//! runs along them as a wave, and with the tempo sure a bar line starts on
//! every fourth beat. The names of the notes sounding stand at the right.
//! Paused, it stands; stopped, the notes fly out and the staves go dark.

use std::collections::VecDeque;
use std::f32::consts::TAU;

use egui::{Align2, Color32, FontId, Mesh, Painter, Pos2, Rect, Vec2, pos2, vec2};

use super::draw::{ellipse, glow, ribbon, ring};
use super::scene::{Beat, Scene, Sound};
use crate::audio::analysis::{Needs, notes};
use crate::palette::{self, VisualPalette};
use crate::settings::Visual;

/// The notes written, MIDI: C2 to C7.
const LOWEST: u8 = 36;
const HIGHEST: u8 = 96;
/// A note is heard from this level, from this far under the loudest and
/// from this far over the mean of the keys up to `ABOUT` semitones either
/// side (a drum lights them all alike); at most this many at once, on the
/// treble stave alone fewer.
const FROM: f32 = 0.38;
const UNDER: f32 = 0.22;
const OVER: f32 = 0.13;
const ABOUT: u8 = 5;
const MOST: usize = 5;
const MOST_LOW: usize = 2;
/// The overtones of a note, in semitones over it: one no louder than
/// `OVERTONE` over its note is not a note of its own.
const OVERTONES: [u8; 7] = [12, 19, 24, 28, 31, 34, 36];
const OVERTONE: f32 = 0.04;
/// A note starts once heard this long and ends once not heard this long;
/// it is struck anew when this much louder than it had fallen to, this
/// long after its start.
const START_S: f32 = 0.055;
const END_S: f32 = 0.11;
const AGAIN: f32 = 0.09;
const AGAIN_S: f32 = 0.16;
/// The notes' flight: this share of the width a second, within these
/// points; faster once stopped.
const SPEED: f32 = 0.125;
const SPEED_LEAST: f32 = 55.0;
const SPEED_MOST: f32 = 120.0;
const STOPPED: f32 = 2.2;
/// A display lower than this holds the treble stave alone.
const GRAND_FROM: f32 = 60.0;
/// The staves' size at the left end beside the right one.
const FAR: f32 = 0.66;
/// A note's flash fades in this long; a beat's wave runs this fast
/// (shares of the width a second) and fades in this long.
const FLASH_S: f32 = 0.5;
const WAVE: f32 = 0.9;
const WAVE_S: f32 = 1.0;
/// A note shorter than this has a flag.
const FLAG_S: f32 = 0.24;
/// The staves go dark in this long.
const DARK_S: f32 = 0.6;

/// A stave's place of MIDI note `m`: the step counted in white keys (C4:
/// 35), and whether it is a sharp.
fn step_of(m: u8) -> (i32, bool) {
    const STEPS: [i32; 12] = [0, 0, 1, 1, 2, 3, 3, 4, 4, 5, 5, 6];
    let class = usize::from(m % 12);
    (i32::from(m / 12) * 7 + STEPS[class], notes::is_black(class))
}

/// The notes heard in the keys' levels (from `notes::LOWEST`): those
/// standing out of their neighbours, not far under the loudest, without the
/// overtones of a lower one, `most` at most. The loudest first.
fn pick(keys: &[f32], most: usize) -> Vec<(u8, f32)> {
    let level = |m: u8| {
        m.checked_sub(notes::LOWEST)
            .and_then(|k| keys.get(usize::from(k)))
            .copied()
            .unwrap_or(0.0)
    };
    let mut heard: Vec<(u8, f32)> = (LOWEST..=HIGHEST)
        .map(|m| (m, level(m)))
        .filter(|&(m, l)| l > FROM && l >= level(m - 1) && l > level(m + 1))
        .filter(|&(m, l)| {
            let about: f32 = (1..=ABOUT).map(|d| level(m - d) + level(m + d)).sum();
            l > about / f32::from(2 * ABOUT) + OVER
        })
        .collect();
    heard.sort_by(|a, b| b.1.total_cmp(&a.1));
    let Some(&(_, loudest)) = heard.first() else { return heard };
    let all = heard.clone();
    heard.retain(|&(m, l)| {
        l > loudest - UNDER
            && !all.iter().any(|&(low, under)| {
                m > low && OVERTONES.contains(&(m - low)) && l < under + OVERTONE
            })
    });
    heard.truncate(most);
    heard
}

#[derive(Clone, Debug)]
struct Note {
    midi: u8,
    /// When it started and ended (`None`: it sounds), and was last heard,
    /// by the scene's clock.
    born: f64,
    ended: Option<f64>,
    seen: f64,
    level: f32,
    /// The least loud it has been since it started.
    low: f32,
}

#[derive(Default)]
pub struct Staff {
    pub beat: Beat,
    /// Oldest first.
    notes: VecDeque<Note>,
    /// How long each MIDI note not started yet has been heard.
    coming: Vec<f32>,
    /// The seconds heard, and flown once stopped.
    clock: f64,
    sway: f32,
    bass: f32,
    /// The staves' light: 0 dark.
    lit: f32,
    /// When the bars started; the beats' waves, their time and strength.
    bars: VecDeque<f64>,
    waves: VecDeque<(f64, f32)>,
}

/// The staves in a display: where a step and a time lie.
struct Page {
    rect: Rect,
    /// The step in the middle, a step's height at the right end, the
    /// steps shown.
    middle: i32,
    step: f32,
    lowest: i32,
    highest: i32,
    /// Where the notes start, and their speed in points a second.
    now: f32,
    speed: f32,
}

impl Page {
    fn new(rect: Rect) -> Page {
        let grand = rect.height() >= GRAND_FROM;
        let (lowest, highest) = if grand { (20, 50) } else { (34, 48) };
        let names = if grand && rect.width() >= 240.0 { 30.0 } else { 7.0 };
        Page {
            rect,
            middle: (lowest + highest) / 2,
            step: rect.height() / (highest - lowest + 3) as f32,
            lowest,
            highest,
            now: rect.right() - names,
            speed: Self::speed(rect.width()),
        }
    }

    fn speed(width: f32) -> f32 {
        (width * SPEED).clamp(SPEED_LEAST, SPEED_MOST)
    }

    fn grand(&self) -> bool {
        self.lowest < 34
    }

    /// The staves' lines, by step.
    fn lines(&self) -> impl Iterator<Item = i32> {
        let grand = self.grand();
        (25..=33).step_by(2).filter(move |_| grand).chain((37..=45).step_by(2))
    }

    /// The size at `x` beside the right end's.
    fn size(&self, x: f32) -> f32 {
        let t = ((x - self.rect.left()) / self.rect.width()).clamp(0.0, 1.0);
        FAR + (1.0 - FAR) * t * (2.0 - t)
    }

    /// The step note `m` is drawn at, moved by octaves into the staves.
    fn place(&self, m: u8) -> (i32, bool) {
        let (mut step, sharp) = step_of(m);
        while step > self.highest {
            step -= 7;
        }
        while step < self.lowest {
            step += 7;
        }
        (step, sharp)
    }

    /// The light at `x`: the notes go dark towards the clefs.
    fn fade(&self, x: f32) -> f32 {
        let from = self.rect.left() + 5.0 * self.step;
        ((x - from) / (self.rect.width() * 0.16)).clamp(0.0, 1.0)
    }
}

impl Staff {
    /// Moves on by `dt` seconds heard with the notes' levels (`None`:
    /// nothing is heard), for a display of `size`.
    fn feed(&mut self, keys: Option<&[f32]>, dt: f32, size: Vec2) {
        let width = size.x;
        if dt <= 0.0 {
            return;
        }
        self.coming.resize(128, 0.0);
        self.beat.follow(keys.is_some(), dt);
        self.sway += dt;
        let bass = if keys.is_some() { self.beat.pulse.bass } else { 0.0 };
        self.bass += (bass - self.bass) * (1.0 - (-dt / 0.25).exp());
        if let Some(keys) = keys {
            self.clock += f64::from(dt);
            self.lit = (self.lit + dt / 0.3).min(1.0);
            self.listen(keys, dt, if size.y >= GRAND_FROM { MOST } else { MOST_LOW });
            if let Some(strength) = self.beat.struck() {
                self.waves.push_back((self.clock, strength));
            }
            if self.beat.downbeat() {
                self.bars.push_back(self.clock);
            }
        } else {
            for note in &mut self.notes {
                note.ended.get_or_insert(self.clock);
            }
            self.coming.fill(0.0);
            self.clock += f64::from(dt * STOPPED);
            if self.notes.is_empty() {
                self.lit = (self.lit - dt / DARK_S).max(0.0);
            }
        }
        // What has flown out.
        let shown = f64::from(width / Page::speed(width)) + 0.5;
        let gone = self.clock - shown;
        self.notes.retain(|n| n.ended.is_none_or(|t| t > gone));
        self.bars.retain(|&t| t > gone);
        self.waves.retain(|&(t, _)| self.clock - t < f64::from(WAVE_S));
    }

    /// Starts, holds and ends the notes by those heard now.
    fn listen(&mut self, keys: &[f32], dt: f32, most: usize) {
        let now = self.clock;
        let heard = pick(keys, most);
        for (m, time) in self.coming.iter_mut().enumerate() {
            if !heard.iter().any(|h| usize::from(h.0) == m) {
                *time = 0.0;
            }
        }
        for &(midi, level) in &heard {
            let sounding = self.notes.iter_mut().find(|n| n.midi == midi && n.ended.is_none());
            if let Some(note) = sounding {
                let age = (now - note.born) as f32;
                // Its attack still grows in the analysis's window.
                note.low = if age < AGAIN_S { level } else { note.low.min(level) };
                note.seen = now;
                note.level = level;
                if level <= note.low + AGAIN {
                    continue;
                }
                note.ended = Some(now - 0.03);
            } else {
                let time = &mut self.coming[usize::from(midi)];
                *time += dt;
                if *time < START_S {
                    continue;
                }
            }
            self.coming[usize::from(midi)] = 0.0;
            self.notes.push_back(Note { midi, born: now, ended: None, seen: now, level, low: level });
        }
        for note in &mut self.notes {
            if note.ended.is_none() && now - note.seen > f64::from(END_S) {
                note.ended = Some(note.seen);
            }
        }
    }

    /// The staves' sway at `x`, in points down.
    fn bend(&self, page: &Page, x: f32) -> f32 {
        let u = (x - page.rect.left()) / page.rect.height();
        let slow = (u * 1.25 + self.sway * 1.1).sin() + 0.5 * (u * 2.3 - self.sway * 0.8).sin();
        let mut y = slow * (0.35 + 0.9 * self.bass) * page.step;
        for &(born, strength) in &self.waves {
            let age = (self.clock - born) as f32;
            let at = page.now - age * WAVE * page.rect.width();
            let off = (x - at) / (page.rect.height() * 0.3);
            y -= 3.2 * page.step * strength * (1.0 - age / WAVE_S).max(0.0)
                * (-off * off).exp() * (off * 3.0).cos();
        }
        y
    }

    /// Where `step` is at `x`.
    fn at(&self, page: &Page, step: f32, x: f32) -> Pos2 {
        let up = (step - page.middle as f32) * page.step * page.size(x);
        pos2(x, page.rect.center().y - up + self.bend(page, x))
    }

    pub fn paint(&self, painter: &Painter, rect: Rect) {
        if self.lit <= 0.0 || rect.width() < 40.0 || rect.height() < 16.0 {
            return;
        }
        let painter = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
        let colours = palette::visual_for(Visual::Chroma);
        let page = Page::new(rect);
        let mut mesh = Mesh::default();
        self.staves(&mut mesh, &page, colours);
        // The trails first, under every head.
        for note in &self.notes {
            self.trail(&mut mesh, &page, note, colours);
        }
        for note in &self.notes {
            self.head(&mut mesh, &page, note, colours);
        }
        painter.add(mesh);
        if rect.right() - page.now > 20.0 {
            self.names(&painter, &page, colours);
        }
    }

    /// The lines, the clefs and the bar lines.
    fn staves(&self, mesh: &mut Mesh, page: &Page, colours: VisualPalette) {
        let rect = page.rect;
        let dark = colours.is_dark();
        let line = palette::text_weak();
        let n = (rect.width() / (rect.height() * 0.06).clamp(2.5, 6.0)) as usize + 2;
        let xs: Vec<f32> = (0..n)
            .map(|i| rect.left() + rect.width() * i as f32 / (n - 1) as f32)
            .collect();
        // The beats' light runs along with their waves.
        let light: Vec<f32> = xs
            .iter()
            .map(|&x| {
                let run: f32 = self
                    .waves
                    .iter()
                    .map(|&(born, strength)| {
                        let age = (self.clock - born) as f32;
                        let at = page.now - age * WAVE * rect.width();
                        let off = (x - at) / (rect.height() * 0.35);
                        strength * (1.0 - age / WAVE_S).max(0.0) * (-off * off).exp()
                    })
                    .sum();
                run.min(1.0)
            })
            .collect();
        for step in page.lines() {
            let points: Vec<Pos2> = xs.iter().map(|&x| self.at(page, step as f32, x)).collect();
            ribbon(
                mesh,
                &points,
                |i| 0.8 + 0.6 * light[i],
                |i, p| {
                    let near = (p.x - rect.left()) / rect.width();
                    let c = line.lerp_to_gamma(colours.peak(0.5), light[i]);
                    glow(c, (0.3 + 0.35 * near + 0.5 * light[i]) * self.lit, dark)
                },
                true,
            );
        }
        for &born in &self.bars {
            let x = page.now - (self.clock - born) as f32 * page.speed;
            let ink = glow(line, 0.8 * page.fade(x) * self.lit, dark);
            let ends: &[(f32, f32)] =
                if page.grand() { &[(25.0, 45.0)] } else { &[(37.0, 45.0)] };
            for &(low, high) in ends {
                let points = [self.at(page, low, x), self.at(page, high, x)];
                ribbon(mesh, &points, |_| 1.0, |_, _| ink, true);
            }
        }
        // The clefs, on the G and the F their curls mark.
        let s = page.step * FAR;
        let ink = glow(line.lerp_to_gamma(palette::text(), 0.4), 0.85 * self.lit, dark);
        let x = rect.left() + 3.4 * s + 1.0;
        let sign = |mesh: &mut Mesh, step: f32, points: &[(f32, f32)], x: f32| {
            let centre = self.at(page, step, x);
            let line: Vec<Pos2> = smooth(points)
                .iter()
                .map(|p| centre + vec2(p.x, -p.y) * s)
                .collect();
            let last = line.len() as f32;
            ribbon(
                mesh,
                &line,
                |i| (0.16 + 0.3 * (i as f32 / last * TAU * 1.5).sin().powi(2)) * s,
                |_, _| ink,
                false,
            );
        };
        sign(mesh, 39.0, &TREBLE, x);
        if page.grand() {
            sign(mesh, 31.0, &BASS, x);
            let centre = self.at(page, 31.0, x);
            for (dx, dy, r) in [(-1.3, 0.1, 0.75), (3.1, 1.0, 0.42), (3.1, -1.0, 0.42)] {
                blob(mesh, centre + vec2(dx, -dy) * s, Vec2::splat(r * s), 0.0, ink);
            }
        }
    }

    /// Where a note's head is and its end, or the present while it sounds.
    fn ends(&self, page: &Page, note: &Note) -> (f32, f32) {
        let x = |t: f64| page.now - (self.clock - t) as f32 * page.speed;
        (x(note.born), note.ended.map_or(page.now, x))
    }

    fn colour(note: &Note, colours: VisualPalette) -> Color32 {
        colours.at(1.0, f32::from(note.midi % 12) / 11.0)
    }

    fn trail(&self, mesh: &mut Mesh, page: &Page, note: &Note, colours: VisualPalette) {
        let (from, to) = self.ends(page, note);
        let from = from.max(page.rect.left());
        if to - from < 1.0 {
            return;
        }
        let dark = colours.is_dark();
        let (step, _) = page.place(note.midi);
        let colour = Self::colour(note, colours);
        let n = ((to - from) / (page.rect.height() * 0.06).clamp(2.5, 6.0)) as usize + 2;
        let points: Vec<Pos2> = (0..n)
            .map(|i| self.at(page, step as f32, from + (to - from) * i as f32 / (n - 1) as f32))
            .collect();
        let bright = if note.ended.is_none() { 1.0 } else { 0.62 };
        // Narrowing towards its end once over.
        let thin = |i: usize| {
            let left = 1.0 - i as f32 / (n - 1) as f32;
            if note.ended.is_some() { 0.25 + 0.75 * left } else { 1.0 }
        };
        for (half, alpha) in [(2.1, 0.22), (0.62, 0.75)] {
            ribbon(
                mesh,
                &points,
                |i| half * page.step * page.size(points[i].x) * thin(i),
                |_, p| glow(colour, alpha * bright * page.fade(p.x) * self.lit, dark),
                true,
            );
        }
    }

    fn head(&self, mesh: &mut Mesh, page: &Page, note: &Note, colours: VisualPalette) {
        let (x, to) = self.ends(page, note);
        let fade = page.fade(x) * self.lit;
        if fade <= 0.0 {
            return;
        }
        let dark = colours.is_dark();
        let (step, sharp) = page.place(note.midi);
        let s = page.step * page.size(x);
        let age = (self.clock - note.born) as f32;
        let flash = (1.0 - age / FLASH_S).max(0.0);
        let sounding = note.ended.is_none();
        let place = f32::from(note.midi % 12) / 11.0;
        let colour = Self::colour(note, colours);
        let bright = colour.lerp_to_gamma(colours.peak(place), 0.15 + 0.5 * flash * flash);
        let ink = bright.gamma_multiply(fade * if sounding { 1.0 } else { 0.88 });
        let at = self.at(page, step as f32, x);
        // The lines over, under and between the staves it needs.
        let ledger = palette::text_weak().gamma_multiply(0.7 * fade);
        let mut lines = |from: i32, to: i32| {
            for l in (from..=to).filter(|l| l % 2 != 0) {
                let y = self.at(page, l as f32, x);
                let half = vec2(2.3 * s, 0.0);
                ribbon(mesh, &[y - half, y + half], |_| 0.9, |_, _| glow(ledger, 1.0, dark), true);
            }
        };
        match step {
            46.. => lines(47, step),
            35 if page.grand() => lines(35, 35),
            ..=35 if !page.grand() => lines(step, 35),
            ..=24 => lines(step, 23),
            _ => {}
        }
        // The stem away from the stave's middle line, and a short note's
        // flag.
        let (up, side) = if step < 29 || (35..41).contains(&step) { (1.0, 1.0) } else { (-1.0, -1.0) };
        let foot = at + vec2(side * 1.12 * s, -up * 0.3 * s);
        let tip = foot + vec2(0.0, -up * 6.6 * s);
        let stem = (0.2 * s).max(0.55);
        ribbon(mesh, &[foot, tip], |_| stem, |_, _| ink, false);
        let short = !sounding && (note.ended.unwrap_or(note.born) - note.born) < f64::from(FLAG_S);
        if short {
            let curve = [(0.0, 0.0), (0.5, -1.2), (1.7, -2.3), (1.9, -3.6), (1.4, -4.6)];
            let line: Vec<Pos2> =
                smooth(&curve).iter().map(|p| tip + vec2(p.x, -p.y * up) * s).collect();
            let n = line.len() as f32;
            ribbon(mesh, &line, |i| 0.42 * s * (1.0 - i as f32 / n), |_, _| ink, false);
        }
        if sharp && s >= 1.9 {
            let c = at - vec2(2.6 * s, 0.0);
            let thin = (0.13 * s).max(0.4);
            for dx in [-0.42, 0.42] {
                let ends = [c + vec2(dx, 1.6 - dx * 0.4) * s, c + vec2(dx, -1.5 - dx * 0.4) * s];
                ribbon(mesh, &ends, |_| thin, |_, _| ink, false);
            }
            for dy in [-0.62, 0.62] {
                let ends = [c + vec2(-1.0, dy + 0.3) * s, c + vec2(1.0, dy - 0.3) * s];
                ribbon(mesh, &ends, |_| thin * 1.7, |_, _| ink, false);
            }
        }
        let shine = if sounding { 0.3 } else { 0.16 } + 0.25 * flash;
        ellipse(mesh, at, Vec2::splat((3.2 + 1.6 * flash) * s), glow(colour, shine * fade, dark));
        blob(mesh, at, vec2(1.32, 0.98) * s, -0.38, ink);
        if flash > 0.0 {
            let open = 1.0 - flash;
            ring(mesh, at, (1.5 + 7.0 * open) * s, 1.2, glow(bright, 0.6 * flash * fade, dark));
        }
        // Where it sounds now, a light runs at its trail's end.
        if sounding && to - x > 2.0 * s {
            let end = self.at(page, step as f32, to);
            let r = page.step * (1.6 + 1.2 * note.level);
            ellipse(mesh, end, Vec2::splat(r), glow(bright, 0.8 * self.lit, dark));
        }
    }

    /// The names of the notes sounding, the loudest first where two would
    /// run together.
    fn names(&self, painter: &Painter, page: &Page, colours: VisualPalette) {
        let mut sounding: Vec<&Note> = self.notes.iter().filter(|n| n.ended.is_none()).collect();
        sounding.sort_by(|a, b| b.level.total_cmp(&a.level));
        let font = FontId::proportional((page.step * 3.0).clamp(9.0, 13.0));
        let mut taken: Vec<f32> = Vec::new();
        for note in sounding {
            let (step, _) = page.place(note.midi);
            let y = self.at(page, step as f32, page.now).y;
            if taken.iter().any(|t| (t - y).abs() < font.size * 0.95) {
                continue;
            }
            taken.push(y);
            let name = format!(
                "{}{}",
                notes::NAMES[usize::from(note.midi % 12)],
                i32::from(note.midi / 12) - 1
            );
            painter.text(
                pos2(page.now + 7.0, y),
                Align2::LEFT_CENTER,
                name,
                font.clone(),
                Self::colour(note, colours).gamma_multiply(self.lit),
            );
        }
    }
}

/// The clefs' strokes, in steps, y up: the treble one about G4, the bass
/// one about F3 (its dots apart).
const TREBLE: [(f32, f32); 21] = [
    (0.2, -1.0), (-0.8, -0.2), (-0.4, 1.2), (0.8, 1.6), (1.9, 0.6), (1.8, -1.0), (0.5, -2.0),
    (-1.3, -1.7), (-2.3, 0.1), (-1.8, 2.3), (-0.2, 4.3), (1.1, 6.4), (1.2, 8.4), (0.5, 9.4),
    (-0.4, 7.8), (-0.2, 5.0), (0.4, 1.0), (0.9, -3.0), (0.4, -4.6), (-0.8, -4.7), (-1.1, -3.8),
];
const BASS: [(f32, f32); 8] = [
    (-1.4, 0.2), (-1.0, 1.5), (0.3, 2.0), (1.6, 1.2), (1.8, -0.5), (1.1, -2.5), (-0.4, -4.2),
    (-2.0, -5.3),
];

/// A smooth curve through `points` (Catmull-Rom).
fn smooth(points: &[(f32, f32)]) -> Vec<Pos2> {
    const PARTS: usize = 5;
    let at = |i: isize| {
        let (x, y) = points[i.clamp(0, points.len() as isize - 1) as usize];
        vec2(x, y)
    };
    let mut line = Vec::with_capacity(points.len() * PARTS);
    for i in 0..points.len() as isize - 1 {
        let (a, b, c, d) = (at(i - 1), at(i), at(i + 1), at(i + 2));
        for k in 0..PARTS {
            let t = k as f32 / PARTS as f32;
            let p = 2.0 * b
                + (c - a) * t
                + (2.0 * a - 5.0 * b + 4.0 * c - d) * t * t
                + (3.0 * b - a - 3.0 * c + d) * t * t * t;
            line.push((p * 0.5).to_pos2());
        }
    }
    line.push(at(points.len() as isize - 1).to_pos2());
    line
}

/// A solid ellipse turned by `angle`, its edge a little soft.
fn blob(mesh: &mut Mesh, centre: Pos2, radii: Vec2, angle: f32, colour: Color32) {
    const SIDES: u32 = 18;
    let (along, across) = (Vec2::angled(angle), Vec2::angled(angle).rot90());
    let base = mesh.vertices.len() as u32;
    mesh.colored_vertex(centre, colour);
    for i in 0..SIDES {
        let (sin, cos) = (TAU * i as f32 / SIDES as f32).sin_cos();
        let edge = |r: Vec2| centre + along * (cos * r.x) + across * (sin * r.y);
        mesh.colored_vertex(edge(radii), colour);
        mesh.colored_vertex(edge(radii + Vec2::splat(0.7)), Color32::TRANSPARENT);
        let (a, b) = (base + 1 + 2 * i, base + 1 + 2 * ((i + 1) % SIDES));
        mesh.add_triangle(base, a, b);
        mesh.add_triangle(a, a + 1, b + 1);
        mesh.add_triangle(a, b + 1, b);
    }
}

impl Scene for Staff {
    fn needs(&self, _size: Vec2) -> Needs {
        Needs { notes: true, ..Needs::default() }
    }

    fn hear(&mut self, sound: &Sound, size: Vec2) {
        self.beat.hear(sound);
        let keys = sound.heard.map(|_| sound.notes().keys.as_slice());
        self.feed(keys, sound.clock.elapsed(), size);
    }

    fn paint(&mut self, painter: &Painter, rect: Rect) {
        Staff::paint(self, painter, rect)
    }

    fn active(&self) -> bool {
        self.lit > 0.0
    }
}

#[cfg(test)]
impl Staff {
    /// The notes written: each one's MIDI number, its length so far and
    /// whether it still sounds.
    pub fn written(&self) -> Vec<(u8, f32, bool)> {
        self.notes
            .iter()
            .map(|n| (n.midi, (n.ended.unwrap_or(self.clock) - n.born) as f32, n.ended.is_none()))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(notes_heard: &[(u8, f32)]) -> Vec<f32> {
        let mut keys = vec![0.0; usize::from(notes::HIGHEST - notes::LOWEST) + 1];
        for &(m, l) in notes_heard {
            keys[usize::from(m - notes::LOWEST)] = l;
        }
        keys
    }

    #[test]
    fn notes_lie_on_their_lines() {
        // Middle C between the staves; E4 and F5 the treble one's ends, G2
        // and A3 the bass one's.
        assert_eq!(step_of(60), (35, false));
        assert_eq!([64, 77, 43, 57].map(|m| step_of(m).0), [37, 45, 25, 33]);
        assert_eq!(step_of(61), (35, true));
        for size in [vec2(760.0, 118.0), vec2(164.0, 36.0)] {
            let page = Page::new(Rect::from_min_size(Pos2::ZERO, size));
            for m in LOWEST..=HIGHEST {
                let (step, _) = page.place(m);
                assert!((page.lowest..=page.highest).contains(&step), "{m}");
                assert_eq!((step - step_of(m).0) % 7, 0);
            }
        }
    }

    #[test]
    fn a_chord_is_picked_without_its_overtones() {
        let heard = pick(&keys(&[
            (48, 0.9), (49, 0.7), (55, 0.85), (60, 0.8), (64, 0.88), (67, 0.75), (70, 0.4),
        ]), MOST);
        let mut heard: Vec<u8> = heard.iter().map(|h| h.0).collect();
        heard.sort_unstable();
        // C3's neighbour, its octave, G3's octave and the far weaker go.
        assert_eq!(heard, [48, 55, 64]);
        assert!(pick(&keys(&[(60, 0.2)]), MOST).is_empty());
        // A drum's noise, every key about as loud, is no note.
        let noise: Vec<(u8, f32)> =
            (notes::LOWEST..=notes::HIGHEST).map(|m| (m, 0.6 + 0.05 * f32::from(m % 3))).collect();
        assert!(pick(&keys(&noise), MOST).is_empty());
    }

    #[test]
    fn a_note_starts_lasts_is_struck_anew_and_ends() {
        let mut staff = Staff::default();
        let mut play = |level: f32, frames: usize| {
            for _ in 0..frames {
                staff.feed(Some(&keys(&[(69, level)])), 0.02, vec2(760.0, 118.0));
            }
            staff.written()
        };
        // A blink is no note.
        assert!(play(0.8, 1).is_empty());
        assert!(play(0.0, 5).is_empty());
        assert_eq!(play(0.8, 20).len(), 1);
        assert_eq!(play(0.6, 10).len(), 1);
        // Louder again: the same note struck anew.
        let notes = play(0.8, 5);
        assert_eq!(notes.iter().map(|n| (n.0, n.2)).collect::<Vec<_>>(), [(69, false), (69, true)]);
        let notes = play(0.0, 10);
        assert!(notes.iter().all(|n| !n.2) && (notes[0].1 - 0.6).abs() < 0.1, "{notes:?}");
        // Stopped, they fly out and it goes dark.
        for _ in 0..300 {
            staff.feed(None, 0.02, vec2(760.0, 118.0));
        }
        assert!(!Scene::active(&staff));
    }
}
