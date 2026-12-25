//! A guitar played by the notes heard (`Visual::Strings`), its neck seen
//! from above, the nut on the left, the high E string on top as in a
//! tablature, the body with its sound hole on the right. Each note told
//! apart (`listener`) is plucked on a string as a hand would play it: a
//! free string whose fret is near the hand's place and within reach of the
//! other fingers, and the hand moves along the neck after its notes. A
//! string plucked swings from its fret to the bridge as a real one does:
//! the corner the pluck left runs along it and wears off, leaving its
//! lowest modes, the faster the higher the note; it rings while the note
//! sounds, then is damped. The finger glows with the note's name, its light
//! falling on the wood; the beats light the body from inside. The frets are
//! set as a real neck's, each narrower than the one before by the twelfth
//! root of two, as many as fit (`LEAST_FRET` points the narrowest). Paused,
//! the strings stand; stopped, they ring out.

use std::f32::consts::{PI, TAU};

use egui::{Align2, Color32, FontId, Mesh, Painter, Pos2, Rect, Vec2, pos2, vec2};

use super::draw::{blob, ellipse, glow, quad, ribbon, ring};
use super::listener::Listener;
use super::scene::{Beat, Scene, Sound};
use crate::audio::analysis::{Needs, notes};
use crate::palette::{self, VisualPalette};
use crate::settings::Visual;

/// The open strings, the low E first (standard tuning: E2 A2 D3 G3 B3 E4).
pub const OPEN: [u8; 6] = [40, 45, 50, 55, 59, 64];
/// The strings' widths in points in a display 118 points high, the low E
/// first; those wound with wire.
const WIDTHS: [f32; 6] = [2.4, 2.0, 1.7, 1.3, 1.05, 0.85];
const WOUND: usize = 3;
/// The frets: at least `FEWEST`, at most `MOST`, the narrowest at least
/// `LEAST_FRET` points wide.
const FEWEST: u8 = 5;
const MOST: u8 = 19;
const LEAST_FRET: f32 = 11.0;
/// At most this many notes at once.
const FINGERS: usize = 5;
/// A string rings for about `RING_S` while its note sounds and `DAMP_S`
/// once it ended; under `STILL` it stands.
const RING_S: f32 = 1.8;
const DAMP_S: f32 = 0.2;
const STILL: f32 = 0.02;
/// The fingers reach this many frets from one another; the hand goes this
/// share of the way to each new fret.
const REACH: f32 = 4.0;
const HAND: f32 = 0.45;
/// The swing at full level, as a share of the strings' spacing; the
/// swing's speed for the low E, faster by an octave each two, at most
/// `SWING_MOST_HZ`.
const SWING: f32 = 0.62;
const SWING_HZ: f32 = 4.0;
const SWING_MOST_HZ: f32 = 9.0;
/// The modes of a string and where it is plucked, as a share of its
/// length from the bridge.
const MODES: usize = 7;
const PLUCK: f32 = 0.2;
/// A pluck's flash.
const FLASH_S: f32 = 0.3;
/// The strings' spacing at the nut beside the bridge's.
const NUT: f32 = 0.84;
/// The dots of the neck's inlays, by fret (12 doubled).
const INLAYS: [u8; 8] = [3, 5, 7, 9, 12, 15, 17, 19];

/// A string: its note's fret, how widely it swings and for how long, and
/// whether the note still sounds.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Ringing {
    fret: u8,
    level: f32,
    since: f32,
    held: bool,
    phase: f32,
}

pub struct Strings {
    pub beat: Beat,
    heard: Listener,
    ringing: [Ringing; 6],
    /// The hand's place on the neck, in frets.
    hand: f32,
    frets: u8,
}

impl Default for Strings {
    fn default() -> Self {
        Self::new()
    }
}

impl Strings {
    pub fn new() -> Strings {
        Strings {
            beat: Beat::default(),
            heard: Listener::default(),
            ringing: [Ringing::default(); 6],
            hand: 0.0,
            frets: 12,
        }
    }

    /// Moves on by `dt` seconds heard with the notes' levels (`None`:
    /// nothing is heard), for a display `width` points wide.
    fn feed(&mut self, keys: Option<&[f32]>, dt: f32, width: f32) {
        self.frets = frets_for(width);
        for r in &mut self.ringing {
            if r.fret > self.frets {
                *r = Ringing::default();
            }
        }
        if dt <= 0.0 {
            return;
        }
        self.beat.follow(keys.is_some(), dt);
        for (s, r) in self.ringing.iter_mut().enumerate() {
            let midi = OPEN[s] + r.fret;
            r.held = r.held && self.heard.notes.iter().any(|n| n.midi == midi && n.sounds());
            r.since += dt;
            r.level *= (-dt / if r.held { RING_S } else { DAMP_S }).exp();
            if r.level < STILL {
                r.level = 0.0;
            }
            let hz = (SWING_HZ * 2f32.powf(f32::from(midi - OPEN[0]) / 24.0)).min(SWING_MOST_HZ);
            r.phase = (r.phase + TAU * hz * dt).rem_euclid(TAU);
        }
        match keys {
            Some(keys) => {
                let highest = OPEN[5] + self.frets;
                let started = self.heard.hear(keys, dt, OPEN[0]..=highest, FINGERS);
                let from = self.heard.notes.len() - started;
                for i in from..self.heard.notes.len() {
                    let (midi, level) = (self.heard.notes[i].midi, self.heard.notes[i].level);
                    self.pluck(midi, (0.45 + 0.7 * level).min(1.0));
                }
            }
            None => self.heard.rest(dt),
        }
        self.heard.forget(0.0);
    }

    /// Plays note `midi` on the string a hand would.
    fn pluck(&mut self, midi: u8, level: f32) {
        let cost = |s: usize| {
            let r = &self.ringing[s];
            let fret = f32::from(midi - OPEN[s]);
            if r.held && OPEN[s] + r.fret == midi {
                return -10.0;
            }
            // An open string needs no finger, wherever the hand is.
            let mut cost = if fret == 0.0 { 1.0 } else { (fret - self.hand).abs() };
            if fret > 0.0 {
                for (o, other) in self.ringing.iter().enumerate() {
                    let apart = (f32::from(other.fret) - fret).abs();
                    if o != s && other.held && other.fret > 0 && apart > REACH {
                        cost += 3.0 + apart - REACH;
                    }
                }
            }
            cost + if r.held { 7.0 + 4.0 * r.level } else { 2.0 * r.level }
        };
        let best = (0..6)
            .filter(|&s| midi >= OPEN[s] && midi - OPEN[s] <= self.frets)
            .min_by(|&a, &b| cost(a).total_cmp(&cost(b)));
        let Some(s) = best else { return };
        let fret = midi - OPEN[s];
        if fret > 0 {
            let place = (f32::from(fret) - 1.5).max(0.0);
            self.hand += (place - self.hand) * HAND;
            // Out of the hand's new reach, a finger lets its string go.
            for (o, other) in self.ringing.iter_mut().enumerate() {
                let apart = (f32::from(other.fret) - f32::from(fret)).abs();
                if o != s && other.fret > 0 && apart > REACH + 1.0 {
                    other.held = false;
                }
            }
        }
        self.ringing[s] = Ringing { fret, level, since: 0.0, held: true, phase: 0.0 };
    }

    /// Some string still rings: keep repainting.
    pub fn active(&self) -> bool {
        self.ringing.iter().any(|r| r.level > 0.0)
    }

    pub fn paint(&self, painter: &Painter, rect: Rect) {
        let painter = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
        if rect.width() < 40.0 || rect.height() < 16.0 {
            return;
        }
        let colours = palette::visual_for(Visual::Strings);
        let g = Guitar::new(rect, self.frets);
        let mut mesh = Mesh::default();
        g.body(&mut mesh, colours, self.beat.kick());
        g.neck(&mut mesh, colours);
        let dark = colours.is_dark();
        // The fingers' light on the wood.
        for (s, r) in self.ringing.iter().enumerate().filter(|(_, r)| r.level > 0.0) {
            let colour = colours.at(1.0, s as f32 / 5.0);
            let radii = vec2(g.spacing * 2.6, g.spacing * 1.7);
            ellipse(&mut mesh, g.finger(s, r.fret), radii, glow(colour, 0.4 * r.level, dark));
        }
        for (s, r) in self.ringing.iter().enumerate() {
            g.string(&mut mesh, colours, s, r);
        }
        g.bridge(&mut mesh, colours);
        let radius = (g.spacing * 0.36).clamp(2.2, 9.0);
        for (s, r) in self.ringing.iter().enumerate().filter(|(_, r)| r.level > 0.0) {
            let place = s as f32 / 5.0;
            let (colour, peak) = (colours.at(1.0, place), colours.peak(place));
            let flash = (1.0 - r.since / FLASH_S).max(0.0);
            let at = g.finger(s, r.fret);
            let light = r.level.sqrt();
            ellipse(&mut mesh, at, Vec2::splat(radius * (2.0 + flash)), glow(colour, 0.55 * light, dark));
            let lit = if dark { 0.3 + 0.6 * flash } else { 0.25 * (1.0 - flash) };
            let ink = colour.lerp_to_gamma(peak, lit).gamma_multiply(0.25 + 0.75 * light);
            blob(&mut mesh, at, Vec2::splat(radius), 0.0, ink);
            if flash > 0.0 {
                // Where it is plucked.
                let x = g.bridge - (g.bridge - g.frets[usize::from(r.fret)]) * PLUCK;
                let at = pos2(x, g.y(s, x));
                let wide = g.spacing * (0.5 + 1.2 * (1.0 - flash));
                ellipse(&mut mesh, at, Vec2::splat(g.spacing * 0.9), glow(peak, 0.8 * flash * flash, dark));
                ring(&mut mesh, at, wide, 1.3, glow(colour, 0.7 * flash, dark));
            }
        }
        painter.add(mesh);
        if radius >= 5.5 {
            let ink = if dark { Color32::from_black_alpha(230) } else { Color32::WHITE };
            for (s, r) in self.ringing.iter().enumerate().filter(|(_, r)| r.level > 0.0) {
                painter.text(
                    g.finger(s, r.fret),
                    Align2::CENTER_CENTER,
                    notes::NAMES[usize::from((OPEN[s] + r.fret) % 12)],
                    FontId::proportional(radius * 1.35),
                    ink.gamma_multiply(r.level.sqrt()),
                );
            }
        }
    }
}

/// The guitar laid out in a display.
struct Guitar {
    rect: Rect,
    nut: f32,
    bridge: f32,
    /// The nut and the frets, across.
    frets: Vec<f32>,
    /// The strings' spacing at the bridge.
    spacing: f32,
    /// Everything's size beside a display 118 points high.
    scale: f32,
}

fn mixed(a: Color32, b: Color32, t: f32) -> Color32 {
    a.lerp_to_gamma(b, t)
}

impl Guitar {
    fn new(rect: Rect, frets: u8) -> Guitar {
        let nut = rect.left() + (rect.height() * 0.06).max(3.0);
        let bridge = rect.right() - (rect.height() * 0.16).max(6.0);
        Guitar {
            rect,
            nut,
            bridge,
            frets: fret_places(nut, bridge, frets),
            spacing: rect.height() * 0.152,
            scale: (rect.height() / 118.0).clamp(0.5, 1.6),
        }
    }

    /// The spacing at `x` beside the bridge's.
    fn wide(&self, x: f32) -> f32 {
        NUT + (1.0 - NUT) * ((x - self.nut) / (self.bridge - self.nut)).clamp(0.0, 1.1)
    }

    /// Where string `s` lies at `x`.
    fn y(&self, s: usize, x: f32) -> f32 {
        self.rect.center().y + (2.5 - s as f32) * self.spacing * self.wide(x)
    }

    /// The neck's edge at `x`, `side` -1 the upper and 1 the lower.
    fn edge(&self, x: f32, side: f32) -> f32 {
        self.rect.center().y + side * 3.05 * self.spacing * self.wide(x)
    }

    fn neck_end(&self) -> f32 {
        self.frets[self.frets.len() - 1] + 2.0 * self.scale
    }

    /// Where the finger playing `fret` of string `s` is: before the fret,
    /// an open string's on the nut.
    fn finger(&self, s: usize, fret: u8) -> Pos2 {
        let f = usize::from(fret).min(self.frets.len() - 1);
        let x = if f == 0 { self.nut } else { 0.42 * self.frets[f - 1] + 0.58 * self.frets[f] };
        pos2(x, self.y(s, x))
    }

    /// The body: lacquered wood, its grain, the sound hole and its
    /// rosette, lit from inside by a beat of `kick`.
    fn body(&self, mesh: &mut Mesh, colours: VisualPalette, kick: f32) {
        let dark = colours.is_dark();
        let rect = self.rect;
        let ground = palette::list_bg();
        let left = self.neck_end() - 14.0 * self.scale;
        let wood = colours.at(0.3, 0.3);
        let (near, far) = (mixed(ground, wood, 0.62), mixed(ground, wood, 0.3));
        let cy = rect.center().y;
        // Its shoulders round off towards the neck.
        let shoulder = rect.height() * 0.3;
        let columns: Vec<(f32, f32)> = (0..=16)
            .map(|k| {
                let t = (k as f32 / 16.0).powi(2);
                let from = self.edge(left, 1.0) - cy - 1.0;
                (left + shoulder * t, from + (rect.height() / 2.0 + 2.0 - from) * (1.0 - (1.0 - t) * (1.0 - t)).sqrt())
            })
            .chain([(rect.right(), rect.height() / 2.0 + 2.0)])
            .collect();
        let away = |x: f32| (x - left) / (rect.right() - left);
        for side in [-1.0, 1.0] {
            for pair in columns.windows(2) {
                let ((a, up_a), (b, up_b)) = (pair[0], pair[1]);
                let edge = |x: f32| mixed(far, ground, 0.5 * away(x));
                let middle = |x: f32| mixed(near, far, 0.5 * away(x));
                quad(
                    mesh,
                    [pos2(a, cy + side * up_a), pos2(b, cy + side * up_b), pos2(b, cy), pos2(a, cy)],
                    [edge(a), edge(b), middle(b), middle(a)],
                );
            }
            let rim: Vec<Pos2> = columns.iter().map(|(x, up)| pos2(*x, cy + side * up)).collect();
            ribbon(mesh, &rim, |_| 0.8, |_, _| mixed(wood, colours.peak(0.5), 0.45), true);
        }
        let grain = mixed(wood, Color32::BLACK, 0.5).gamma_multiply(0.22);
        let lines = 17;
        for i in 0..lines {
            let y = rect.top() + rect.height() * (i as f32 + 0.5) / lines as f32;
            let wave = |x: f32| ((x * 0.02 + i as f32 * 1.7).sin() + (x * 0.007 + i as f32).cos()) * 0.8;
            let points: Vec<Pos2> = (0..=12)
                .map(|k| {
                    let from = left + shoulder * 0.4;
                    let x = from + (rect.right() - from) * k as f32 / 12.0;
                    pos2(x, y + wave(x) * self.scale)
                })
                .collect();
            ribbon(mesh, &points, |_| 0.7, |_, _| grain, true);
        }
        let room = self.bridge - self.neck_end();
        let radius = (rect.height() * 0.36).min(room * 0.3);
        let at = pos2(self.neck_end() + room * 0.36, cy);
        let bright = colours.at(1.0, 0.3);
        let trim = mixed(wood, colours.peak(0.5), 0.45);
        blob(mesh, at, Vec2::splat(radius * 1.24), 0.0, mixed(near, Color32::BLACK, 0.25));
        for (r, half, alpha) in [(1.22, 1.0, 0.8), (1.15, 0.8, 0.5), (1.03, 1.3, 0.9)] {
            ring(mesh, at, radius * r, half * self.scale.max(0.7), trim.gamma_multiply(alpha));
        }
        // The rosette's mosaic, lit round by the beat.
        let tiles = 40;
        for i in 0..tiles {
            let way = Vec2::angled(TAU * i as f32 / tiles as f32);
            let c = if i % 2 == 0 { mixed(trim, bright, 0.35 + 0.65 * kick) } else { mixed(wood, Color32::BLACK, 0.35) };
            blob(mesh, at + way * radius * 1.09, Vec2::splat(1.15 * self.scale), 0.0, c);
        }
        blob(mesh, at, Vec2::splat(radius), 0.0, mixed(ground, Color32::BLACK, if dark { 0.55 } else { 0.75 }));
        if kick > 0.0 {
            ellipse(mesh, at, Vec2::splat(radius * 1.02), glow(bright, 0.55 * kick, dark));
            ellipse(mesh, at, Vec2::splat(radius * 2.0), glow(bright, 0.16 * kick, dark));
        }
    }

    /// The fretboard, its inlays, the frets and the nut.
    fn neck(&self, mesh: &mut Mesh, colours: VisualPalette) {
        let end = self.neck_end();
        let left = self.rect.left();
        let ground = palette::list_bg();
        // Rosewood on a dark ground, maple with dark dots on a light one.
        let dark = colours.is_dark();
        let wood = if dark { mixed(colours.at(0.0, 0.0), Color32::BLACK, 0.25) } else { colours.at(0.5, 0.25) };
        let (edge, middle) = if dark {
            (mixed(ground, wood, 0.45), mixed(ground, wood, 0.8))
        } else {
            (mixed(ground, wood, 0.62), mixed(ground, wood, 0.42))
        };
        let cy = self.rect.center().y;
        for side in [-1.0, 1.0] {
            let (a, b) = (pos2(left, self.edge(self.nut, side)), pos2(end, self.edge(end, side)));
            quad(mesh, [a, b, pos2(end, cy), pos2(left, cy)], [edge, edge, middle, middle]);
        }
        let grain = mixed(wood, Color32::BLACK, 0.7).gamma_multiply(if dark { 0.35 } else { 0.12 });
        for i in 0..11 {
            let t = (i as f32 + 0.5) / 11.0 * 2.0 - 1.0;
            let points: Vec<Pos2> = (0..=20)
                .map(|k| {
                    let x = left + (end - left) * k as f32 / 20.0;
                    let wave = (x * 0.031 + i as f32 * 2.3).sin() * 0.9 * self.scale;
                    pos2(x, self.edge(x, t) + wave)
                })
                .collect();
            ribbon(mesh, &points, |k| 0.5 + 0.4 * ((k * 7 + i) % 3) as f32, |_, _| grain, true);
        }
        // The binding along its sides.
        let trim = mixed(wood, colours.peak(0.5), 0.4);
        for side in [-1.0, 1.0] {
            let line = [pos2(left, self.edge(self.nut, side)), pos2(end, self.edge(end, side))];
            ribbon(mesh, &line, |_| 0.5 * self.scale, |_, _| trim, false);
        }
        let pearl = if dark { mixed(palette::text_weak(), colours.peak(1.0), 0.6) } else { Color32::from_gray(70) };
        let dot = (self.spacing * 0.24).max(1.2);
        for f in INLAYS.iter().map(|&f| usize::from(f)).filter(|&f| f < self.frets.len()) {
            let x = (self.frets[f - 1] + self.frets[f]) / 2.0;
            let dots: &[f32] = if f == 12 { &[-1.0, 1.0] } else { &[0.0] };
            for d in dots {
                let at = pos2(x, cy + d * self.spacing * self.wide(x));
                blob(mesh, at, Vec2::splat(dot), 0.0, pearl.gamma_multiply(0.55));
                blob(mesh, at - Vec2::splat(dot * 0.25), Vec2::splat(dot * 0.45), 0.0, pearl.gamma_multiply(0.5));
            }
        }
        let steel = mixed(palette::text_weak(), Color32::WHITE, 0.25);
        let bar = |mesh: &mut Mesh, x: f32, half: f32, metal: Color32| {
            let (top, low) = (self.edge(x, -1.0), self.edge(x, 1.0));
            let side = mixed(metal, Color32::BLACK, 0.55);
            for (from, to, a, b) in [(-half, 0.0, side, metal), (0.0, half, metal, side)] {
                quad(
                    mesh,
                    [pos2(x + from, top), pos2(x + to, top), pos2(x + to, low), pos2(x + from, low)],
                    [a, b, b, a],
                );
            }
        };
        for &x in &self.frets[1..] {
            let shade = Color32::from_black_alpha(70);
            let (top, low) = (self.edge(x, -1.0), self.edge(x, 1.0));
            let wide = 4.0 * self.scale;
            quad(
                mesh,
                [pos2(x, top), pos2(x + wide, top), pos2(x + wide, low), pos2(x, low)],
                [shade, Color32::TRANSPARENT, Color32::TRANSPARENT, shade],
            );
            bar(mesh, x, 1.1 * self.scale.max(0.7), steel);
        }
        bar(mesh, self.nut, 2.0 * self.scale.max(0.7), mixed(steel, colours.peak(0.3), 0.6));
    }

    /// The bridge over the strings' ends.
    fn bridge(&self, mesh: &mut Mesh, colours: VisualPalette) {
        let wood = mixed(palette::list_bg(), mixed(colours.at(0.0, 0.0), Color32::BLACK, 0.3), 0.9);
        let (left, right) = (self.bridge, self.rect.right());
        let (top, low) = (self.edge(left, -1.0), self.edge(left, 1.0));
        let light = mixed(wood, Color32::WHITE, 0.16);
        quad(
            mesh,
            [pos2(left, top), pos2(right, top), pos2(right, low), pos2(left, low)],
            [light, wood, wood, light],
        );
        let bone = mixed(palette::text_weak(), colours.peak(0.5), 0.6);
        let half = 1.1 * self.scale.max(0.7);
        ribbon(mesh, &[pos2(left + half, top + 2.0), pos2(left + half, low - 2.0)], |_| half, |_, _| bone, false);
        for s in 0..6 {
            let at = pos2(left + (right - left) * 0.6, self.y(s, left));
            blob(mesh, at, Vec2::splat(1.7 * self.scale), 0.0, bone.gamma_multiply(0.8));
        }
    }

    /// String `s`, standing up to its fret and swinging from there.
    fn string(&self, mesh: &mut Mesh, colours: VisualPalette, s: usize, r: &Ringing) {
        let dark = colours.is_dark();
        let place = s as f32 / 5.0;
        let width = WIDTHS[s] * self.scale.max(0.6) / 2.0;
        let metal = mixed(palette::text_weak(), colours.at(0.9, place), 0.45);
        let left = self.rect.left();
        let from = if r.level > 0.0 { self.frets[usize::from(r.fret).min(self.frets.len() - 1)] } else { left };
        // The wire wound about the low strings shows as fine stripes.
        let stripe = |c: Color32, i: usize| {
            if s < WOUND && i % 2 == 1 { mixed(c, Color32::BLACK, 0.45) } else { c }
        };
        let pitch = if s < WOUND { 2.0 } else { 5.0 };
        let place_at = |a: f32, b: f32, off: &dyn Fn(f32) -> f32| -> Vec<Pos2> {
            let n = ((b - a) / pitch).max(2.0) as usize;
            (0..=n)
                .map(|i| {
                    let x = a + (b - a) * i as f32 / n as f32;
                    pos2(x, self.y(s, x) + off(x))
                })
                .collect()
        };
        let shadow = |mesh: &mut Mesh, line: &[Pos2]| {
            let drop = vec2(0.0, 2.2 * self.scale + width);
            let ends = line.len() - 1;
            let line: Vec<Pos2> =
                line.iter().enumerate().filter(|(i, _)| i % 3 == 0 || *i == ends).map(|(_, p)| *p + drop).collect();
            ribbon(mesh, &line, |_| width + 1.0, |_, _| Color32::from_black_alpha(85), true);
        };
        let still = place_at(left, if r.level > 0.0 { from } else { self.bridge }, &|_| 0.0);
        shadow(mesh, &still);
        ribbon(mesh, &still, |_| width, |i, _| stripe(metal, i), false);
        if r.level <= 0.0 {
            return;
        }
        let swing = SWING * self.spacing * r.level;
        let shape = |x: f32| {
            let u = (x - from) / (self.bridge - from);
            swing * swung(u, r.phase, r.since)
        };
        let line = place_at(from, self.bridge, &shape);
        let colour = colours.at(1.0, place);
        let peak = colours.peak(place);
        // Where the eye still sees it: a spindle of light about its rest.
        let middle: Vec<Pos2> = (0..=24)
            .map(|i| {
                let x = from + (self.bridge - from) * i as f32 / 24.0;
                pos2(x, self.y(s, x))
            })
            .collect();
        ribbon(
            mesh,
            &middle,
            |i| width + swing * 1.5 * (PI * i as f32 / 24.0).sin(),
            |_, _| glow(colour, 0.44 * r.level.sqrt(), dark),
            true,
        );
        shadow(mesh, &line);
        let light = r.level.sqrt();
        ribbon(mesh, &line, |_| width * 2.0 + 2.6 * self.scale, |_, _| glow(colour, 0.5 * light, dark), true);
        let core = mixed(metal, mixed(colour, peak, 0.35), light);
        ribbon(mesh, &line, |_| width.max(0.5), |i, _| stripe(core, i), false);
    }
}

/// How far a plucked string is from its rest (about -1 to 1) at `u` (0: the
/// fret, 1: the bridge), `phase` into its lowest mode's swing, `since`
/// seconds after the pluck: the modes of the corner the finger pulled it
/// to, the higher worn off sooner.
fn swung(u: f32, phase: f32, since: f32) -> f32 {
    let corner = 1.0 - PLUCK;
    let sum: f32 = (1..=MODES)
        .map(|n| {
            let n = n as f32;
            let pulled = (n * PI * corner).sin() / (n * n);
            let worn = (-(n - 1.0) * since * 1.6).exp();
            pulled * worn * (n * PI * u).sin() * (n * phase).cos()
        })
        .sum();
    // The corner's own height comes to 1 in the end's lowest mode.
    sum / (PI * corner).sin() * 0.85
}

/// How many frets fit a display `width` points wide.
fn frets_for(width: f32) -> u8 {
    let scale = (width - 12.0).max(1.0);
    (FEWEST..=MOST)
        .rev()
        .find(|&n| {
            let x = fret_places(0.0, scale, n);
            x[usize::from(n)] - x[usize::from(n) - 1] >= LEAST_FRET
        })
        .unwrap_or(FEWEST)
}

/// The nut (0) and frets measured against the bridge: the twelfth fret
/// is halfway along the vibrating length at every display width.
fn fret_places(nut: f32, bridge: f32, frets: u8) -> Vec<f32> {
    let reach = |n: u8| 1.0 - 2f32.powf(-f32::from(n) / 12.0);
    let scale = bridge - nut;
    (0..=frets).map(|n| nut + scale * reach(n)).collect()
}

impl Scene for Strings {
    fn needs(&self, _size: Vec2) -> Needs {
        Needs { notes: true, ..Needs::default() }
    }

    fn hear(&mut self, sound: &Sound, size: Vec2) {
        self.beat.hear(sound);
        let keys = sound.heard.map(|_| sound.notes().keys.as_slice());
        self.feed(keys, sound.clock.elapsed(), size.x);
    }

    fn paint(&mut self, painter: &Painter, rect: Rect) {
        Strings::paint(self, painter, rect)
    }

    fn active(&self) -> bool {
        Strings::active(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::visual::listener::keys;

    fn play(s: &mut Strings, notes: &[(u8, f32)], frames: usize) {
        for _ in 0..frames {
            s.feed(Some(&keys(notes)), 0.02, 700.0);
        }
    }

    /// The notes of the strings ringing, the low E's first.
    fn ringing(s: &Strings) -> Vec<(usize, u8)> {
        (0..6).filter(|&i| s.ringing[i].level > 0.0).map(|i| (i, s.ringing[i].fret)).collect()
    }

    #[test]
    fn the_frets_narrow_as_a_necks() {
        let x = fret_places(0.0, 100.0, 12);
        assert!((x[12] - 50.0).abs() < 1e-3);
        // The twelfth fret is halfway to the bridge: the first six frets
        // take more room than the next six.
        assert!(x[6] > 25.0);
        assert!(x[1] - x[0] > x[12] - x[11]);
        assert_eq!(frets_for(100.0), FEWEST);
        assert_eq!(frets_for(5000.0), MOST);
        let f = frets_for(700.0);
        assert!((FEWEST..=MOST).contains(&f), "{f}");
    }

    #[test]
    fn a_chord_is_played_as_a_hand_does() {
        let mut s = Strings::new();
        // An open E major chord: E2 B2 E3 G#3 B3 E4.
        for midi in [40, 47, 52, 56, 59, 64] {
            s.pluck(midi, 1.0);
        }
        assert_eq!(ringing(&s), [(0, 0), (1, 2), (2, 2), (3, 1), (4, 0), (5, 0)]);
    }

    #[test]
    fn a_note_heard_is_plucked_rings_and_is_damped() {
        let mut s = Strings::new();
        play(&mut s, &[(45, 0.9)], 10);
        assert_eq!(ringing(&s), [(1, 0)]);
        // Paused, it stands.
        let before = s.ringing;
        s.feed(Some(&keys(&[(45, 0.9)])), 0.0, 700.0);
        assert_eq!(s.ringing, before);
        // While the note sounds it rings on, less and less.
        play(&mut s, &[(45, 0.9)], 50);
        assert!(s.ringing[1].held && s.ringing[1].level < before[1].level);
        play(&mut s, &[], 60);
        assert!(!s.active());
        // A note quieter than the notes' floor plays nothing.
        play(&mut s, &[(45, 0.3)], 10);
        assert!(!s.active());
    }

    #[test]
    fn the_hand_moves_up_the_neck_and_its_fingers_stay_together() {
        let mut s = Strings::new();
        s.feed(None, 0.02, 700.0);
        for midi in [69, 72, 76, 81] {
            s.pluck(midi, 1.0);
        }
        assert!(s.hand > 7.0, "{}", s.hand);
        let held: Vec<u8> = s.ringing.iter().filter(|r| r.held && r.fret > 0).map(|r| r.fret).collect();
        let (low, high) = (held.iter().min().unwrap(), held.iter().max().unwrap());
        assert!(f32::from(high - low) <= REACH + 1.0, "{held:?}");
    }

    #[test]
    fn narrowing_the_neck_releases_notes_beyond_its_end() {
        let mut s = Strings::new();
        s.feed(None, 0.02, 700.0);
        s.pluck(81, 1.0);
        assert!(s.active());
        s.feed(Some(&keys(&[])), 0.0, 180.0);
        assert!(!s.active());
    }

    #[test]
    fn a_plucked_string_starts_at_the_corner_and_is_held_at_its_ends() {
        let widest = (0..=20)
            .max_by(|&a, &b| swung(a as f32 / 20.0, 0.0, 0.0).total_cmp(&swung(b as f32 / 20.0, 0.0, 0.0)))
            .unwrap();
        assert!((14..=17).contains(&widest), "{widest}");
        for phase in [0.0, 1.0, 2.5] {
            assert!(swung(0.0, phase, 0.1).abs() < 1e-3 && swung(1.0, phase, 0.1).abs() < 1e-3);
            assert!((0..=20).all(|i| swung(i as f32 / 20.0, phase, 0.0).abs() < 2.0));
        }
    }
}
