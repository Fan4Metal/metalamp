//! A piano played by the notes heard (`Visual::Piano`): each note told
//! apart (`listener`) presses its key, which lights up and lights the keys
//! about it, and a beam rises from the key for as long as the note sounds,
//! sparks flying as it is struck. The keyboard is seen from the player's
//! place, as many octaves about middle C as fit, the beams spreading a
//! little as they rise. Paused, all stands; stopped, the beams fly out.

use egui::{Align2, Color32, FontId, Mesh, Painter, Pos2, Rect, Vec2, pos2, vec2};

use super::draw::{Rng, ellipse, glow, quad, ribbon};
use super::listener::{Listener, Note};
use super::scene::{Beat, Scene, Sound};
use crate::audio::analysis::{Needs, notes};
use crate::palette::{self, VisualPalette};
use crate::settings::Visual;

/// The white keys are at least this wide; the keys take this share of the
/// height; a black key's width and length as shares of a white one's.
const WHITE: f32 = 9.0;
const KEYS: f32 = 0.5;
const BLACK_WIDTH: f32 = 0.6;
const BLACK_LENGTH: f32 = 0.62;
/// The white keys' front, as a share of their length.
const LIP: f32 = 0.13;
/// The keyboard's width at its far edge beside the near one, and how much
/// wider the beams spread at the top.
const FAR: f32 = 0.965;
const SPREAD: f32 = 0.09;
/// At most this many keys down at once.
const MOST: usize = 7;
/// A beam rises through the display in this long; faster once stopped.
const RISE_S: f32 = 2.2;
const STOPPED: f32 = 1.6;
/// The shortest beam, as a share of the way up.
const SHORTEST: f32 = 0.2;
/// A key goes down and comes up in about this long; a held one's light
/// falls to `HELD` of its first in about `HOLD_S`.
const DOWN_S: f32 = 0.025;
const UP_S: f32 = 0.09;
const HELD: f32 = 0.55;
const HOLD_S: f32 = 0.5;
/// The sparks of a note, their life and most at once.
const SPARKS: f32 = 9.0;
const SPARK_S: f32 = 0.8;
const MOST_SPARKS: usize = 260;

/// A spark over the keyboard: its place across in white keys from the
/// note's middle, its height as a share of the room over the keys.
struct Spark {
    midi: u8,
    across: f32,
    up: f32,
    speed: Vec2,
    age: f32,
    life: f32,
    size: f32,
}

#[derive(Default)]
pub struct Piano {
    pub beat: Beat,
    heard: Listener,
    /// How far each MIDI note's key is down and how brightly it is lit.
    down: Vec<f32>,
    lit: Vec<f32>,
    sparks: Vec<Spark>,
    rng: Rng,
}

/// A key: its MIDI note, its sides at the near edge of the keyboard.
struct Key {
    midi: u8,
    left: f32,
    right: f32,
    black: bool,
}

/// The keyboard in a display.
struct Board {
    rect: Rect,
    /// The far edge of the keys, where the beams rise from.
    top: f32,
    white: f32,
    lowest: u8,
    highest: u8,
}

/// The notes of the keyboard `width` points wide: whole octaves about
/// middle C and the C over them.
fn notes_for(width: f32) -> (u8, u8) {
    let octaves = ((width / (7.0 * WHITE)) as u8).clamp(2, 7);
    let lowest = 60 - 12 * (octaves / 2);
    (lowest, lowest + 12 * octaves)
}

impl Board {
    fn new(rect: Rect) -> Board {
        let (lowest, highest) = notes_for(rect.width());
        let whites = 7.0 * f32::from((highest - lowest) / 12) + 1.0;
        Board {
            rect,
            top: rect.bottom() - (rect.height() * KEYS).max(8.0),
            white: rect.width() / whites,
            lowest,
            highest,
        }
    }

    fn keys(&self) -> impl Iterator<Item = Key> {
        let (left, white) = (self.rect.left(), self.white);
        let mut before = 0.0;
        (self.lowest..=self.highest).map(move |midi| {
            let black = notes::is_black(usize::from(midi % 12));
            let x = left + white * before;
            let (from, to) = if black {
                (x - white * BLACK_WIDTH / 2.0, x + white * BLACK_WIDTH / 2.0)
            } else {
                before += 1.0;
                (x, x + white)
            };
            Key { midi, left: from, right: to, black }
        })
    }

    /// `x` of the keyboard's near edge seen at the height `y`.
    fn at(&self, x: f32, y: f32) -> Pos2 {
        let middle = self.rect.center().x;
        let scale = if y >= self.top {
            let far = (self.rect.bottom() - y) / (self.rect.bottom() - self.top);
            1.0 - (1.0 - FAR) * far
        } else {
            FAR + SPREAD * (self.top - y) / self.room()
        };
        pos2(middle + (x - middle) * scale, y)
    }

    fn room(&self) -> f32 {
        (self.top - self.rect.top()).max(1.0)
    }

    fn place(&self, midi: u8) -> f32 {
        (f32::from(midi) - f32::from(self.lowest)) / f32::from(self.highest - self.lowest)
    }
}

impl Piano {
    /// Moves on by `dt` seconds heard with the notes' levels (`None`:
    /// nothing is heard), for a display `width` points wide.
    fn feed(&mut self, keys: Option<&[f32]>, dt: f32, width: f32) {
        self.down.resize(128, 0.0);
        self.lit.resize(128, 0.0);
        if dt <= 0.0 {
            return;
        }
        self.beat.follow(keys.is_some(), dt);
        if let Some(keys) = keys {
            let (lowest, highest) = notes_for(width);
            let started = self.heard.hear(keys, dt, lowest..=highest, MOST);
            let from = self.heard.notes.len() - started;
            for i in from..self.heard.notes.len() {
                let (midi, level) = (self.heard.notes[i].midi, self.heard.notes[i].level);
                self.lit[usize::from(midi)] = 1.0;
                self.strike(midi, level);
            }
        } else {
            self.heard.rest(dt * STOPPED);
        }
        self.heard.forget(RISE_S);
        for m in 0..128u8 {
            let held = self.heard.notes.iter().any(|n| n.midi == m && n.sounds());
            let (down, lit) = (&mut self.down[usize::from(m)], &mut self.lit[usize::from(m)]);
            let (goal, time) = if held { (1.0, DOWN_S) } else { (0.0, UP_S) };
            *down += (goal - *down) * (1.0 - (-dt / time).exp());
            let (goal, time) = if held { (HELD, HOLD_S) } else { (0.0, UP_S * 2.0) };
            *lit += (goal - *lit) * (1.0 - (-dt / time).exp());
            if *lit < 0.004 {
                (*down, *lit) = (0.0, 0.0);
            }
        }
        for s in &mut self.sparks {
            s.age += dt;
            s.speed.y -= 1.5 * dt;
            s.speed *= 1.0 - (1.2 * dt).min(1.0);
            s.across += s.speed.x * dt;
            s.up += s.speed.y * dt;
        }
        self.sparks.retain(|s| s.age < s.life && s.up > -0.05);
    }

    /// The sparks of a note struck at `level`.
    fn strike(&mut self, midi: u8, level: f32) {
        let force = 0.5 + 0.6 * level;
        for _ in 0..(SPARKS * force) as usize {
            if self.sparks.len() >= MOST_SPARKS {
                break;
            }
            let across = self.rng.between(-0.4, 0.4);
            self.sparks.push(Spark {
                midi,
                across,
                up: 0.0,
                speed: vec2(
                    across * 3.0 + self.rng.between(-1.2, 1.2),
                    force * self.rng.between(0.5, 1.7),
                ),
                age: 0.0,
                life: SPARK_S * self.rng.between(0.5, 1.2),
                size: self.rng.between(0.6, 1.3),
            });
        }
    }

    pub fn paint(&self, painter: &Painter, rect: Rect) {
        if rect.width() < 20.0 || rect.height() < 10.0 {
            return;
        }
        let painter = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
        let colours = palette::visual_for(Visual::Piano);
        let board = Board::new(rect);
        let keys: Vec<Key> = board.keys().collect();
        let lit = |k: &Key| self.lit.get(usize::from(k.midi)).copied().unwrap_or(0.0);
        let down = |k: &Key| self.down.get(usize::from(k.midi)).copied().unwrap_or(0.0);
        let mut mesh = Mesh::default();
        for note in &self.heard.notes {
            if let Some(key) = keys.iter().find(|k| k.midi == note.midi) {
                self.beam(&mut mesh, &board, key, note, colours);
            }
        }
        for key in keys.iter().filter(|k| !k.black) {
            white_key(&mut mesh, &board, key, down(key), lit(key), colours);
        }
        // The light of the keys lit falls on those about them.
        let dark = colours.is_dark();
        let long = rect.bottom() - board.top;
        for key in keys.iter().filter(|k| lit(k) > 0.0) {
            let at = board.at((key.left + key.right) / 2.0, board.top + long * 0.45);
            let colour = colours.at(1.0, board.place(key.midi));
            let radii = vec2((board.white * 2.6).max(long * 0.5), long * 0.75);
            ellipse(&mut mesh, at, radii, glow(colour, 0.3 * lit(key), dark));
        }
        for key in keys.iter().filter(|k| k.black) {
            black_key(&mut mesh, &board, key, down(key), lit(key), colours);
        }
        self.edge(&mut mesh, &board, colours);
        for key in keys.iter().filter(|k| lit(k) > 0.0) {
            // The burst where a key is struck.
            let l = lit(key);
            let at = board.at((key.left + key.right) / 2.0, board.top);
            let colour = colours.at(1.0, board.place(key.midi));
            let bright = colour.lerp_to_gamma(colours.peak(board.place(key.midi)), 0.5);
            let flash = ((l - HELD) / (1.0 - HELD)).max(0.0);
            let wide = board.white * (1.2 + 1.0 * flash);
            ellipse(&mut mesh, at, vec2(wide, wide * 0.8), glow(colour, 0.3 * l + 0.35 * flash, dark));
            let core = board.white * 0.75;
            ellipse(&mut mesh, at, vec2(core, core * 0.6), glow(bright, 0.5 * l + 0.4 * flash, dark));
        }
        for s in &self.sparks {
            let Some(key) = keys.iter().find(|k| k.midi == s.midi) else { continue };
            let x = (key.left + key.right) / 2.0 + s.across * board.white.max(12.0);
            let at = board.at(x, board.top - s.up * board.room());
            let left = 1.0 - s.age / s.life;
            let place = board.place(s.midi);
            let ink = colours.at(1.0, place).lerp_to_gamma(colours.peak(place), left);
            let r = s.size * (rect.height() / 90.0).clamp(0.6, 1.5);
            ellipse(&mut mesh, at, Vec2::splat(3.0 * r), glow(ink, 0.35 * left, dark));
            ellipse(&mut mesh, at, Vec2::splat(1.3 * r), glow(ink, left, dark));
        }
        painter.add(mesh);
        // The names of the white keys down.
        if board.white >= 12.0 && long >= 40.0 {
            for key in keys.iter().filter(|k| !k.black && lit(k) > 0.15) {
                let y = rect.bottom() - long * (LIP + 0.13) + long * LIP * 0.6 * down(key);
                painter.text(
                    board.at((key.left + key.right) / 2.0, y),
                    Align2::CENTER_CENTER,
                    notes::NAMES[usize::from(key.midi % 12)],
                    FontId::proportional((board.white * 0.75).min(12.0)),
                    Color32::from_black_alpha((lit(key).min(0.75) * 255.0) as u8),
                );
            }
        }
    }

    /// A note's beam, from the key while it sounds, fading as it rises.
    fn beam(&self, mesh: &mut Mesh, board: &Board, key: &Key, note: &Note, colours: VisualPalette) {
        const PARTS: usize = 10;
        let height = |t: f64| (self.heard.clock - t) as f32 / RISE_S;
        let low = note.ended.map_or(0.0, height);
        // The shortest is still a beam, not a dot.
        let high = height(note.born).max(low + SHORTEST.min(height(note.born))).min(1.0);
        if high - low < 0.005 {
            return;
        }
        let dark = colours.is_dark();
        let place = board.place(note.midi);
        let colour = colours.at(1.0, place);
        let x = (key.left + key.right) / 2.0;
        let up = |i: usize| low + (high - low) * i as f32 / PARTS as f32;
        let points: Vec<Pos2> =
            (0..=PARTS).map(|i| board.at(x, board.top - up(i) * board.room())).collect();
        // Soft at both ends, and gone at the top of the display.
        let fade = |i: usize| {
            let u = up(i);
            let end = |from: f32| (from * board.room() / 4.0).clamp(0.0, 1.0);
            let foot = if note.sounds() { 1.0 } else { end(u - low) };
            (1.0 - u * u).max(0.0) * end(high - u).max(0.3) * foot
        };
        let half = board.white * if key.black { 0.27 } else { 0.36 };
        let strong = (0.6 + 0.6 * note.level).min(1.0);
        for (wide, alpha, white) in [(2.3, 0.28, 0.0), (1.0, 0.85, 0.0), (0.4, 0.8, 0.6)] {
            let ink = colour.lerp_to_gamma(colours.peak(place), white);
            ribbon(
                mesh,
                &points,
                |_| (half * wide).max(0.8),
                |i, _| glow(ink, alpha * strong * fade(i), dark),
                true,
            );
        }
    }

    /// The felt along the keys' far edge and the beats' light on it.
    fn edge(&self, mesh: &mut Mesh, board: &Board, colours: VisualPalette) {
        let dark = colours.is_dark();
        let n = 24;
        let points: Vec<Pos2> = (0..=n)
            .map(|i| {
                let x = board.rect.left() + board.rect.width() * i as f32 / n as f32;
                pos2(x, board.top)
            })
            .collect();
        let felt = palette::list_bg().lerp_to_gamma(Color32::from_rgb(0x9a, 0x16, 0x2c), 0.75);
        let half = (board.rect.height() * 0.011).max(0.6);
        ribbon(mesh, &points, |_| half, |_, _| felt, false);
        let kick = self.beat.kick();
        if kick > 0.0 {
            let light = |i: usize, _| {
                let place = i as f32 / n as f32;
                let near = 1.0 - (2.0 * place - 1.0).abs() * 0.6;
                glow(colours.at(1.0, place), 0.55 * kick * near, dark)
            };
            ribbon(mesh, &points, |_| half * (3.0 + 5.0 * kick), light, true);
        }
    }
}

/// The keys' own colours: ivory in a dim room, darker at the far edge, or
/// by day in a light theme.
fn ivory(dark: bool) -> [Color32; 3] {
    let grey = |c: u32| Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8);
    if dark {
        [grey(0x2a2d36), grey(0x8b90a0), grey(0x4e525e)]
    } else {
        [grey(0xc9ccd4), grey(0xfafafc), grey(0xb4b7c0)]
    }
}

fn white_key(mesh: &mut Mesh, board: &Board, key: &Key, down: f32, lit: f32, colours: VisualPalette) {
    let (top, bottom) = (board.top, board.rect.bottom());
    let long = bottom - top;
    let gap = (board.white * 0.035).clamp(0.3, 0.8);
    let (left, right) = (key.left + gap, key.right - gap);
    // Down, its front goes out of sight and it stands in its neighbours'
    // shade.
    let edge = bottom - long * LIP * (1.0 - 0.75 * down);
    let place = board.place(key.midi);
    let colour = colours.at(1.0, place);
    let light = lit.sqrt();
    let [far, near, front] = ivory(colours.is_dark());
    let shade = |c: Color32, by: f32| c.lerp_to_gamma(Color32::BLACK, by);
    let far = far.lerp_to_gamma(colour, 0.95 * light);
    let middle = far.lerp_to_gamma(shade(near, 0.12 * down).lerp_to_gamma(colour, 0.8 * light), 0.7);
    let near = shade(near, 0.08 * down)
        .lerp_to_gamma(colour.lerp_to_gamma(colours.peak(place), 0.35), 0.75 * light);
    let front = front.lerp_to_gamma(shade(colour, 0.35), 0.8 * light);
    let half = top + long * 0.55;
    let at = |x: f32, y: f32| board.at(x, y);
    quad(mesh, [at(left, top), at(right, top), at(right, half), at(left, half)], [far, far, middle, middle]);
    quad(mesh, [at(left, half), at(right, half), at(right, edge), at(left, edge)], [middle, middle, near, near]);
    quad(
        mesh,
        [at(left, edge), at(right, edge), at(right, bottom), at(left, bottom)],
        [front, front, shade(front, 0.45), shade(front, 0.45)],
    );
    if down > 0.02 {
        let dim = Color32::from_black_alpha((110.0 * down) as u8);
        let wide = board.white * 0.22;
        for (x, inner) in [(left, left + wide), (right, right - wide)] {
            quad(
                mesh,
                [at(x, top), at(inner, top), at(inner, edge), at(x, edge)],
                [dim, Color32::TRANSPARENT, Color32::TRANSPARENT, dim],
            );
        }
    }
}

fn black_key(mesh: &mut Mesh, board: &Board, key: &Key, down: f32, lit: f32, colours: VisualPalette) {
    let long = (board.rect.bottom() - board.top) * BLACK_LENGTH;
    let (top, bottom) = (board.top, board.top + long);
    let (left, right) = (key.left, key.right);
    let wide = right - left;
    let place = board.place(key.midi);
    let colour = colours.at(1.0, place);
    let light = lit.sqrt();
    let at = |x: f32, y: f32| board.at(x, y);
    // Its shadow on the white keys, shorter when it is down.
    let shadow = Color32::from_black_alpha((90.0 * (1.0 - 0.6 * down)) as u8);
    let drop = long * 0.09 * (1.0 - 0.7 * down);
    quad(
        mesh,
        [at(left, top), at(right + wide * 0.22, top), at(right + wide * 0.22, bottom + drop), at(left, bottom + drop)],
        [shadow; 4],
    );
    let body = Color32::from_rgb(0x0c, 0x0d, 0x11).lerp_to_gamma(colour, 0.35 * light);
    quad(mesh, [at(left, top), at(right, top), at(right, bottom), at(left, bottom)], [body; 4]);
    // The top, set in from the sides, a gloss running along it.
    let front = bottom - long * (0.17 - 0.1 * down);
    let inset = wide * 0.16;
    let gloss = |c: u8, by: f32| Color32::from_gray(c).lerp_to_gamma(colour, by * light);
    let (back, face) = (gloss(0x1c, 0.95), gloss(0x3a, 0.85));
    quad(
        mesh,
        [at(left + inset, top), at(right - inset, top), at(right - inset, front), at(left + inset, front)],
        [back, back, face, face],
    );
    let shine = Color32::from_white_alpha((46.0 * (1.0 - 0.5 * down)) as u8);
    quad(
        mesh,
        [
            at(left + inset, top),
            at(left + inset * 1.9, top),
            at(left + inset * 1.9, front),
            at(left + inset, front),
        ],
        [Color32::TRANSPARENT, Color32::TRANSPARENT, shine, shine],
    );
}

impl Scene for Piano {
    fn needs(&self, _size: Vec2) -> Needs {
        Needs { notes: true, ..Needs::default() }
    }

    fn hear(&mut self, sound: &Sound, size: Vec2) {
        self.beat.hear(sound);
        let keys = sound.heard.map(|_| sound.notes().keys.as_slice());
        self.feed(keys, sound.clock.elapsed(), size.x);
    }

    fn paint(&mut self, painter: &Painter, rect: Rect) {
        Piano::paint(self, painter, rect)
    }

    fn active(&self) -> bool {
        !self.heard.notes.is_empty() || !self.sparks.is_empty() || self.lit.iter().any(|&l| l > 0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::visual::listener::keys;

    #[test]
    fn a_note_presses_its_key_and_lets_it_go() {
        let mut p = Piano::default();
        let mut play = |heard: Option<&[(u8, f32)]>, frames: usize| {
            for _ in 0..frames {
                p.feed(heard.map(keys).as_deref(), 0.02, 760.0);
            }
            (p.down[60], p.lit[60], p.sparks.len(), Scene::active(&p))
        };
        let (down, lit, sparks, _) = play(Some(&[(60, 0.8)]), 4);
        assert!(down > 0.4 && lit > 0.8 && sparks > 3, "{down} {lit} {sparks}");
        let (down, lit, ..) = play(Some(&[(60, 0.8)]), 100);
        assert!(down > 0.99 && (lit - HELD).abs() < 0.05, "{down} {lit}");
        // Let go, it comes up while its beam rises on.
        let (down, _, _, active) = play(Some(&[]), 30);
        assert!(down < 0.05 && active);
        assert!(!play(None, 100).3);
    }

    #[test]
    fn the_keyboard_fits_the_display() {
        for width in [40.0, 164.0, 760.0, 1600.0] {
            let board = Board::new(Rect::from_min_size(Pos2::ZERO, vec2(width, 100.0)));
            let keys: Vec<Key> = board.keys().collect();
            assert_eq!(keys.len(), usize::from(board.highest - board.lowest) + 1);
            let whites: Vec<&Key> = keys.iter().filter(|k| !k.black).collect();
            assert!((whites[0].left).abs() < 0.01);
            assert!((whites[whites.len() - 1].right - width).abs() < 0.05);
            assert!(keys.iter().any(|k| k.midi == 60));
        }
    }
}
