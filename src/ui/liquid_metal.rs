//! Liquid metal (`Visual::LiquidMetal`, stereo). Two banks of chrome,
//! drawn towards one another by the spectrum. Bass attacks join them, the
//! neck pinches off and the beads fall back into either bank. The banks
//! and beads share a smooth field: its contour is the silhouette and its
//! slope bends the reflections.
//!
//! While the tempo is sure (`scene::Beat::locked`) the bridges close on the
//! beats of the bar (`BeatInfo::hit`), the banks lean towards each other
//! as a beat comes (`GATHER` by the square of the phase), so the gap
//! narrows and snaps shut on it, and on the first of a bar of four a wide
//! display closes two bridges.

use egui::{
    Color32, ColorImage, Mesh, Painter, Rect, TextureHandle, TextureOptions, Vec2, pos2, vec2,
};

use super::draw::{ellipse, glow};
use super::scene::{Beat, Scene, Sound};
use super::spectrum::{Analyzer, N};
use crate::audio::analysis::{Needs, OnsetLayout};
use crate::{palette, settings::Visual};

pub const BANDS: usize = 24;
/// Time until a bridge parts, and until its last swell settles.
const PINCH: f32 = 0.09;
const SETTLE: f32 = 0.34;
/// The tempo sure: how far (in heights) each bank leans out as a beat
/// comes, by the square of the phase; a wide display (`WIDE` points)
/// closes two bridges on a bar's first beat.
const GATHER: f32 = 0.07;
const WIDE: f32 = 320.0;

#[derive(Clone, Copy, Default)]
struct Band {
    height: f32,
    speed: f32,
    pan: f32,
    attack: f32,
}

/// Give each band its own place on the surface. Adjacent harmonics are
/// spread out, so the same riff pulls up the same group of peaks.
fn place(i: usize, pan: f32) -> f32 {
    let x = 0.06 + 0.88 * (0.17 + i as f32 * 0.381966).fract();
    let edge = if pan < 0.0 { 0.0 } else { 1.0 };
    x + 0.66 * pan.abs() * (edge - x)
}

struct Bridge {
    x: f32,
    strength: f32,
    age: f32,
}

/// Positions as shares of the display, radii and velocities in heights.
struct Drop {
    pos: Vec2,
    velocity: Vec2,
    gravity: f32,
    radius: f32,
}

impl Drop {
    fn advance(&mut self, dt: f32, aspect: f32) -> bool {
        self.pos.x += self.velocity.x * dt / aspect;
        self.pos.y += dt * (self.velocity.y + 0.5 * self.gravity * dt);
        self.velocity.y += self.gravity * dt;
        (0.0..1.0).contains(&self.pos.y)
    }
}

#[derive(Default)]
pub struct LiquidMetal {
    /// The beat heard and the tempo, and the notes started in each band
    /// (`Analysis::starts`), set before each feed.
    pub beat: Beat,
    pub starts: Vec<f32>,
    /// The left and right spectra of the window heard.
    analyzer: Analyzer,
    /// The tempo sure: how far each bank leans out towards the next beat.
    gather: f32,
    bands: [Band; BANDS],
    bridges: Vec<Bridge>,
    drops: Vec<Drop>,
    phase: f32,
    light: f32,
    texture: Option<TextureHandle>,
    drawn: Option<(palette::VisualPalette, Color32, [usize; 2])>,
}

impl LiquidMetal {
    pub fn active(&self) -> bool {
        self.light > 0.0
    }

    /// Moves on with `stereo`, the left then the right levels of `BANDS`
    /// bands, by `dt`: seconds of sound heard (0: paused, all stands), or
    /// the frame's time after stopping (`None`), when it fades out.
    pub fn feed(&mut self, stereo: Option<&[f32]>, dt: f32, size: Vec2) {
        if dt <= 0.0 {
            return;
        }
        let Some(stereo) = stereo.filter(|s| s.len() == 2 * BANDS) else {
            self.light = (self.light - dt / 0.45).max(0.0);
            if !self.active() {
                *self = Self::default();
            }
            return;
        };
        let (left, right) = stereo.split_at(BANDS);
        let levels: [f32; BANDS] = std::array::from_fn(|i| left[i].max(right[i]));
        self.beat.follow(true, dt);
        let kick = self.beat.struck();
        let mut starts = std::mem::take(&mut self.starts);
        starts.resize(BANDS, 0.0);
        let phase = self.beat.rhythm.phase;
        self.gather = if self.beat.locked() { GATHER * phase * phase } else { 0.0 };
        let peak = levels.iter().copied().fold(0.0, f32::max);
        self.light = (peak * 2.5).min(1.0).max(self.light - dt / 0.6);
        self.phase += dt * (0.55 + 2.4 * self.beat.pulse.level);
        self.drawn = None;
        let aspect = (size.x / size.y.max(1.0)).max(1.0);
        self.advance(dt, aspect);

        // A damped spring per band. Solve the free motion about this
        // frame's target exactly, even after a long gap between frames.
        let (sin, cos) = (18.0 * dt).sin_cos();
        let decay = (-14.0 * dt).exp();
        let follow = 1.0 - (-dt / 0.09).exp();
        let release = (-dt / 0.085).exp();
        let mut pan = 0.0;
        let mut weight = 0.0;
        let mut strongest = 4;
        let mut spray = None;
        for (i, band) in self.bands.iter_mut().enumerate() {
            let level = levels[i];
            let balance = ((right[i] - left[i]) * 4.0).clamp(-1.0, 1.0);
            band.pan += (balance - band.pan) * follow;
            let target = level.powi(2);
            pan += balance * target;
            weight += target;
            let a = band.height - target;
            let b = (band.speed + 14.0 * a) / 18.0;
            let offset = decay * (a * cos + b * sin);
            band.height = target + offset;
            band.speed = 18.0 * decay * (b * cos - a * sin) - 14.0 * offset;
            // A broad attack spanning several bands gets one sharp tip
            // per local maximum, leaving room between the spikes.
            let hit = starts[i];
            band.attack *= release;
            if hit > 0.0
                && (i == 0 || hit > starts[i - 1])
                && (i + 1 == BANDS || hit >= starts[i + 1])
            {
                band.attack = hit;
                if i >= 6 && hit > 0.55 && spray.is_none_or(|j: usize| hit > starts[j]) {
                    spray = Some(i);
                }
            }
            if (4..16).contains(&i) && level > levels[strongest] {
                strongest = i;
            }
        }
        if let Some(strength) = kick {
            let x = 0.22 + 0.56 * place(strongest, 0.0) + 0.21 * pan / weight.max(0.001);
            self.bridges.push(Bridge {
                x,
                strength,
                age: 0.0,
            });
            // A strong, broad hit can close a second neck on a wide bar;
            // the tempo sure, a bar's first beat does.
            let broad = strength > 0.85 && starts[6..].iter().filter(|&&s| s > 0.5).count() >= 5;
            if size.x >= WIDE && (broad || self.beat.downbeat()) {
                let other = if x < 0.5 { x + 0.37 } else { x - 0.37 };
                self.bridges.push(Bridge {
                    x: other,
                    strength: strength * 0.6,
                    age: 0.0,
                });
            }
        }
        if let Some(i) = spray {
            let x = place(i, self.bands[i].pan);
            let sign = if i % 2 == 0 { 1.0 } else { -1.0 };
            self.drops.push(Drop {
                pos: vec2(x, 0.5 - sign * 0.34),
                velocity: vec2(0.48 * (i as f32).sin(), sign * starts[i] * 2.6),
                gravity: -sign * 14.0,
                radius: 0.032 - 0.015 * i as f32 / BANDS as f32,
            });
        }
    }

    fn advance(&mut self, dt: f32, aspect: f32) {
        self.drops.retain_mut(|drop| drop.advance(dt, aspect));
        self.bridges.retain_mut(|bridge| {
            let age = bridge.age;
            bridge.age += dt;
            if age < PINCH && bridge.age >= PINCH {
                // The thickest bead hangs in the gap while the smaller
                // ones leave the neck faster in opposite directions.
                for (vx, vy, r) in [
                    (0.12, -0.07, 0.057),
                    (-1.36, 0.48, 0.03),
                    (1.22, -0.78, 0.024),
                    (0.51, 1.07, 0.019),
                ] {
                    let mut drop = Drop {
                        pos: vec2(bridge.x, 0.5),
                        velocity: vec2(vx, vy),
                        gravity: vy.signum() * 10.0,
                        radius: r * (0.6 + 0.4 * bridge.strength),
                    };
                    // The neck may have broken partway through this frame.
                    if drop.advance(bridge.age - PINCH, aspect) {
                        self.drops.push(drop);
                    }
                }
            }
            bridge.age < SETTLE
        });
    }

    pub fn paint(&mut self, painter: &Painter, rect: Rect) {
        if !self.active() || rect.width() < 8.0 || rect.height() < 8.0 {
            return;
        }
        let colours = palette::visual_for(Visual::LiquidMetal);
        let ground = palette::list_bg();
        // Bound the CPU picture on large and high-DPI displays.
        let scale = painter
            .ctx()
            .pixels_per_point()
            .min(1600.0 / rect.width())
            .min(200.0 / rect.height());
        let size = [rect.width(), rect.height()].map(|v| (v * scale).round().max(2.0) as usize);
        if self.drawn != Some((colours, ground, size)) {
            let image = self.picture(size, colours, ground);
            match &mut self.texture {
                Some(t) => t.set(image, TextureOptions::LINEAR),
                None => {
                    self.texture = Some(painter.ctx().load_texture(
                        "liquid metal",
                        image,
                        TextureOptions::LINEAR,
                    ))
                }
            }
            self.drawn = Some((colours, ground, size));
        }
        if let Some(t) = &self.texture {
            let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            painter.image(t.id(), rect, uv, Color32::WHITE.gamma_multiply(self.light));
        }
        // The glint stays local to the point of contact.
        let mut mesh = Mesh::default();
        for bridge in &self.bridges {
            let light = (1.0 - bridge.age / PINCH).max(0.0).sqrt() * bridge.strength * self.light;
            if light <= 0.0 {
                continue;
            }
            let at = rect.min + rect.size() * vec2(bridge.x, 0.5);
            let warm = colours.at(1.0, 1.0);
            for (r, c, a) in [
                (vec2(0.44, 0.4), warm, 0.42),
                (vec2(0.24, 0.036), warm, 0.7),
                (vec2(0.06, 0.19), warm, 0.85),
                (vec2(0.075, 0.085), colours.peak(1.0), 1.8),
            ] {
                ellipse(
                    &mut mesh,
                    at,
                    r * rect.height(),
                    glow(c, light * a, colours.is_dark()),
                );
            }
        }
        if !mesh.is_empty() {
            painter
                .with_clip_rect(painter.clip_rect().intersect(rect))
                .add(mesh);
        }
    }

    /// Two profiles measured in display heights, one from each edge.
    fn profiles(&self, w: usize, h: usize) -> Vec<Column> {
        let aspect = w as f32 / h as f32;
        let t = self.phase;
        let mut columns = Vec::with_capacity(w);
        for i in 0..w {
            let x = (i as f32 + 0.5) / w as f32;
            let u = x * aspect;
            let mut column = Column::default();
            for side in 0..2 {
                let phase = if side == 0 { t } else { -t + 3.7 };
                let roll = (3.4 * u + phase).sin();
                let ripple = (7.5 * u - 1.6 * phase).sin();
                column.depth[side] = 0.061 + self.gather + 0.033 * roll + 0.021 * ripple;
                column.reflection[side] = 0.5 * (5.5 * u + 1.3 * phase).cos()
                    + 0.32 * ripple
                    + 0.18 * (11.0 * u + phase).sin();
            }
            columns.push(column);
        }
        let loudest = self.bands.iter().map(|b| b.height).fold(0.22, f32::max);
        for (i, band) in self.bands.iter().enumerate() {
            let treble = i as f32 / BANDS as f32;
            let height = band.height.max(0.0);
            let side = i % 2;
            // Low, broad swells carry the sharp spires. Keep the highest
            // frequencies fine enough to catch a glint on the rim.
            let swell = height * (0.38 - 0.32 * treble);
            let prominence = (height / loudest).powi(3);
            let spike = (prominence * 0.23 + band.attack * 0.53) * (1.0 - 0.32 * treble);
            let radius = 0.54 - 0.37 * treble;
            let drift = (t * (0.7 + treble) + i as f32 * 2.4).sin();
            let x = place(i, band.pan) * aspect + (0.055 + 0.11 * height) * drift;
            for (j, c) in columns.iter_mut().enumerate() {
                let dx = ((j as f32 + 0.5) / h as f32 - x) / radius;
                let bulge = swell * bell(dx).powi(2);
                let tip = spike / (0.82 + (0.0324 + dx * dx * 6.0).sqrt()).powi(2);
                c.depth[side] += bulge + tip;
                c.depth[1 - side] += 0.17 * bulge;
            }
        }
        for c in &mut columns {
            for d in &mut c.depth {
                *d /= 1.0 + 1.28 * *d;
            }
        }
        for bridge in &self.bridges {
            let hold = (1.0 - (bridge.age / PINCH).powi(3)).max(0.0);
            let release = ((SETTLE - bridge.age) / (SETTLE - PINCH)).min(1.0);
            let contact = release.powi(3);
            let width = 0.11 + 0.11 * bridge.strength + 0.16 * hold;
            for (j, c) in columns.iter_mut().enumerate() {
                let dx = (j as f32 + 0.5) / h as f32 - bridge.x * aspect;
                let pull = contact / (0.7 + (0.09 + (dx / width).powi(2)).sqrt()).powi(2);
                for (side, d) in c.depth.iter_mut().enumerate() {
                    // The impact pushes a pair of flanking peaks away
                    // from the neck, staggered across the gap.
                    let offset = if side == 0 { 0.88 } else { -0.88 };
                    let wave = (dx - offset * (1.0 + bridge.age * 3.0)) / 0.15;
                    let point = 1.0 / (0.9 + (0.01 + wave * wave).sqrt()).powi(2);
                    *d += (0.46 - *d).max(0.0) * point * bridge.strength * release;
                    *d += (0.475 + 0.066 * hold - *d) * pull;
                }
                c.heat += bell(dx / 0.32) * bridge.strength * release.powi(2);
                // A vertical pair of highlights wraps around the neck.
                for (i, wave) in c.reflection.iter_mut().enumerate() {
                    let fold = (dx * 14.0 + i as f32 * 0.7).sin();
                    *wave += (fold - *wave) * bell(dx / 0.43) * release;
                }
            }
        }
        columns
    }

    /// The field is positive inside the metal. Round the joins over a
    /// tenth of a height, less for a small bead. Only visit a bead's
    /// neighbourhood when adding it to the field.
    fn field(&self, columns: &[Column], h: usize) -> Vec<f32> {
        let w = columns.len();
        let step = 1.0 / h as f32;
        let mut field = Vec::with_capacity(w * h);
        for y in 0..h {
            let v = (y as f32 + 0.5) * step;
            for c in columns {
                field.push(join(c.depth[0] - v, c.depth[1] + v - 1.0, 0.1));
            }
        }
        for drop in &self.drops {
            let centre = drop.pos * vec2(w as f32, h as f32) - Vec2::splat(0.5);
            let r = drop.radius.max(0.95 * step);
            let pad = 2.0 * r * h as f32 + 6.0;
            let x0 = (centre.x - pad) as usize;
            let x1 = ((centre.x + pad) as usize).min(w);
            let y0 = (centre.y - pad) as usize;
            let y1 = ((centre.y + pad) as usize).min(h);
            for y in y0..y1 {
                for x in x0..x1 {
                    let d = (vec2(x as f32, y as f32) - centre).length() * step;
                    let f = &mut field[y * w + x];
                    *f = join(*f, r - d, 0.8 * r);
                }
            }
        }
        // A vertical distance overstates the thickness inside a slender
        // spike. Sweep in from each flank to limit it by the distance to
        // the sides, too, without displacing the contour.
        for row in field.chunks_exact_mut(w) {
            for x in 1..w {
                row[x] = row[x].min(row[x - 1].max(0.0) + step);
            }
            for x in (0..w - 1).rev() {
                row[x] = row[x].min(row[x + 1].max(0.0) + step);
            }
        }
        field
    }

    fn picture(
        &self,
        size: [usize; 2],
        colours: palette::VisualPalette,
        ground: Color32,
    ) -> ColorImage {
        let [w, h] = size;
        let columns = self.profiles(w, h);
        let field = self.field(&columns, h);
        let lights = Lights::new(colours, ground);
        let mut image = ColorImage::filled(size, ground);
        let step = 1.0 / h as f32;
        for (y, row) in image.pixels.chunks_exact_mut(w).enumerate() {
            let side = usize::from(y >= h / 2);
            for (x, pixel) in row.iter_mut().enumerate() {
                let i = y * w + x;
                let d = field[i];
                if d < -step * 4.0 {
                    continue;
                }
                // Look farther to either side as the metal thickens. A
                // needle then casts a broad reflection at its base.
                let r = 1 + (0.82 * d * h as f32) as usize;
                let dx = (field[y * w + (x + r).min(w - 1)] - field[y * w + x.saturating_sub(r)])
                    / r as f32;
                let dy = field[(y + 1).min(h - 1) * w + x] - field[y.saturating_sub(1) * w + x];
                let slope = vec2(dx, dy) * (0.5 * h as f32);
                let edge = d / slope.length().max(1.0);
                if edge > -step {
                    let c = &columns[x];
                    let bend = slope.x / (1.0 + slope.x * slope.x).sqrt();
                    *pixel = lights.shade(edge, bend, c.reflection[side], c.heat, step);
                }
            }
        }
        image
    }
}

#[derive(Default)]
struct Column {
    depth: [f32; 2],
    reflection: [f32; 2],
    heat: f32,
}

fn bell(x: f32) -> f32 {
    1.0 / (1.0 + x * x)
}

/// Smooth maximum. Two surfaces a little closer than half the rounding
/// distance draw together at the middle of the gap.
fn join(a: f32, b: f32, rounding: f32) -> f32 {
    a.max(b) + 0.25 / rounding * (rounding - (a - b).abs()).max(0.0).powi(2)
}

struct Lights {
    steel: [f32; 3],
    ice: [f32; 3],
    gold: [f32; 3],
    glint: [f32; 3],
    ground: [f32; 3],
}

impl Lights {
    fn new(colours: palette::VisualPalette, ground: Color32) -> Self {
        let rgb = |c: Color32| [c.r() as f32, c.g() as f32, c.b() as f32];
        Self {
            steel: rgb(colours.at(0.65, 0.0)),
            ice: rgb(colours.at(0.88, 0.5)),
            gold: rgb(colours.at(1.0, 1.0)),
            glint: rgb(colours.peak(0.5)),
            ground: rgb(ground),
        }
    }

    /// Reflections of two long, narrow lights on a rounded edge. The
    /// slope bends the highlights around each peak and compresses them
    /// on the flanks. A hot bridge turns the cold reflection to gold.
    fn shade(&self, edge: f32, bend: f32, wave: f32, heat: f32, step: f32) -> Color32 {
        let coverage = (0.5 + edge / step).clamp(0.0, 1.0);
        let d = edge.max(0.0);
        let curve = d / (d + 0.052);
        let turn = bend * 0.75 + wave * 0.86;
        let rim = bell((d - 0.005) / (0.004 + 0.16 * step));
        let line = curve - 0.32 - 0.32 * turn;
        let shine = bell(line * 19.0);
        let back = bell((curve - 0.56 + 0.29 * turn) * 29.0);
        let hot = (heat + 0.85 * (turn - 0.6).max(0.0)).min(1.0);
        let metal = 0.075 + 0.50 * bell(line * 5.0) + 0.08 * back;
        let strip = (0.55 + 0.49 * wave) * rim + 0.75 * shine;
        let cold = strip * (1.0 - hot);
        let warm = strip * hot * 1.8 + heat * 0.16 + back * (0.21 - 0.85 * wave).max(0.0);
        let silver = bell((curve - 0.68 + 0.16 * turn) * 9.0);
        let white = 0.24 * rim * rim
            + shine.powi(2) * (turn.abs() + heat)
            + silver * (0.13 + 0.16 * turn).max(0.0);
        let channel = |k: usize| {
            let c = self.steel[k] * metal
                + self.ice[k] * cold
                + self.gold[k] * warm
                + self.glint[k] * white;
            (self.ground[k] * (1.0 - coverage) + c.min(255.0) * coverage) as u8
        };
        Color32::from_rgb(channel(0), channel(1), channel(2))
    }
}

impl Scene for LiquidMetal {
    fn needs(&self, _size: Vec2) -> Needs {
        Needs {
            onsets: Some(OnsetLayout::bands(BANDS)),
            notes: false,
        }
    }

    fn stereo(&self) -> bool {
        true
    }

    fn hear(&mut self, sound: &Sound, size: Vec2) {
        self.beat.hear(sound);
        self.starts = sound.starts(BANDS);
        let rate = sound.clock.rate;
        let stereo = sound.last(N).filter(|(mid, _)| mid.len() == N && rate > 0).map(|(mid, side)| {
            self.analyzer.stereo_levels(mid, side, rate, BANDS)
        });
        self.feed(stereo.as_deref(), sound.clock.elapsed(), size);
    }

    fn paint(&mut self, painter: &Painter, rect: Rect) {
        LiquidMetal::paint(self, painter, rect);
    }

    fn active(&self) -> bool {
        LiquidMetal::active(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::analysis::{BeatInfo, Driven};

    impl Driven<LiquidMetal> {
        /// As the visualizer feeds it: the analysis's stand-in hears the
        /// louder channel of each band.
        fn feed(&mut self, stereo: Option<&[f32]>, dt: f32, size: Vec2) {
            if dt > 0.0 || stereo.is_none() {
                let levels = stereo.map(|s| {
                    let (l, r) = s.split_at(BANDS);
                    l.iter().zip(r).map(|(a, b)| a.max(*b)).collect::<Vec<_>>()
                });
                let (pulse, starts) = self.driver.hear(levels.as_deref(), dt, BANDS);
                self.scene.beat.pulse = pulse;
                self.scene.starts = starts;
            }
            self.scene.feed(stereo, dt, size);
        }
    }

    fn bass(left: f32, right: f32) -> [f32; BANDS * 2] {
        let mut spectrum = [0.1; BANDS * 2];
        spectrum[..4].fill(left);
        spectrum[BANDS..BANDS + 4].fill(right);
        spectrum
    }

    /// There is a continuous path of metal from top to bottom at x.
    fn connected(scene: &LiquidMetal, size: Vec2, x: f32) -> bool {
        let (w, h) = (size.x as usize, size.y as usize);
        let field = scene.field(&scene.profiles(w, h), h);
        field
            .chunks_exact(w)
            .all(|row| row[(x * w as f32) as usize] > 0.0)
    }

    #[test]
    fn a_hit_joins_the_banks_then_sheds_beads_even_on_a_held_note() {
        for size in [vec2(164.0, 36.0), vec2(760.0, 89.0)] {
            let mut scene = Driven::new(LiquidMetal::default());
            let loud = bass(0.9, 0.9);
            scene.feed(Some(&loud), 0.02, size);
            assert!(scene.bridges.is_empty());
            for _ in 0..30 {
                scene.feed(Some(&bass(0.1, 0.1)), 0.02, size);
            }
            scene.feed(Some(&loud), 0.02, size);
            assert_eq!(scene.bridges.len(), 1);
            let x = scene.bridges[0].x;
            assert!(connected(&scene, size, x));
            for _ in 0..7 {
                scene.feed(Some(&loud), 0.02, size);
            }
            assert!(!connected(&scene, size, x));
            assert_eq!(scene.drops.len(), 4);
            let pos = scene.drops[0].pos;
            scene.feed(Some(&loud), 0.0, size);
            assert_eq!(scene.drops[0].pos, pos);
            for _ in 0..30 {
                scene.feed(Some(&loud), 0.02, size);
                assert!(scene.bridges.iter().all(|b| b.age > PINCH));
            }
            assert!(scene.bridges.is_empty() && scene.drops.is_empty());
            assert!(scene.active());
            for _ in 0..25 {
                scene.feed(None, 0.02, size);
            }
            assert!(!scene.active());
        }
    }

    #[test]
    fn a_broad_hit_only_forms_a_second_bridge_in_a_wide_display() {
        for (size, count) in [(vec2(164.0, 36.0), 1), (vec2(760.0, 89.0), 2)] {
            let mut scene = Driven::new(LiquidMetal::default());
            scene.feed(Some(&[0.1; BANDS * 2]), 0.02, size);
            scene.feed(Some(&[0.9; BANDS * 2]), 0.02, size);
            assert_eq!(scene.bridges.len(), count);
            assert!(scene.bridges.iter().all(|b| connected(&scene, size, b.x)));
        }
    }

    #[test]
    fn beads_move_only_for_the_time_since_the_neck_broke() {
        let after = |steps| {
            let mut scene = LiquidMetal::default();
            scene.bridges.push(Bridge {
                x: 0.5,
                strength: 1.0,
                age: 0.0,
            });
            for _ in 0..steps {
                scene.advance(0.1 / steps as f32, 6.0);
            }
            scene.drops
        };
        let coarse = after(1);
        let fine = after(5);
        assert_eq!(coarse.len(), 4);
        assert_eq!(fine.len(), 4);
        for (a, b) in coarse.iter().zip(fine) {
            assert!((a.pos - b.pos).length() < 1e-5);
        }
    }

    #[test]
    fn each_channel_pulls_the_bridge_and_its_own_peaks_to_its_side() {
        let hit = |left, right| {
            let mut scene = Driven::new(LiquidMetal::default());
            let size = vec2(760.0, 89.0);
            scene.feed(Some(&bass(0.1, 0.1)), 0.02, size);
            scene.feed(Some(&bass(left, right)), 0.02, size);
            (scene.bridges[0].x, place(0, scene.bands[0].pan))
        };
        let left = hit(0.8, 0.0);
        let centre = hit(0.8, 0.8);
        let right = hit(0.0, 0.8);
        assert!(left.0 < centre.0 && centre.0 < right.0);
        assert!(left.1 < centre.1 && centre.1 < right.1);
    }

    #[test]
    fn a_treble_attack_raises_a_spike_without_a_bass_hit() {
        let mut scene = Driven::new(LiquidMetal::default());
        let size = vec2(760.0, 89.0);
        let mut levels = bass(0.1, 0.1);
        scene.feed(Some(&levels), 0.02, size);
        levels[20] = 0.9;
        scene.feed(Some(&levels), 0.02, size);
        assert!(scene.bridges.is_empty());
        assert!(scene.bands[20].attack > 0.8 && scene.bands[19].attack == 0.0);
        assert!(scene.profiles(760, 89).iter().any(|c| c.depth[0] > 0.18));
        assert_eq!(scene.drops.len(), 1);
    }

    #[test]
    fn the_tempo_sure_the_banks_lean_in_and_join_on_the_beats_of_the_bar() {
        let size = vec2(760.0, 89.0);
        let mut scene = LiquidMetal::default();
        let steady = [0.3; BANDS * 2];
        // The mean gap between the banks across the display.
        let gap = |scene: &LiquidMetal| {
            let c = scene.profiles(760, 89);
            c.iter().map(|c| 1.0 - c.depth[0] - c.depth[1]).sum::<f32>() / c.len() as f32
        };
        let (mut before, mut after) = (Vec::new(), Vec::new());
        // A beat every 25 frames (120 a minute), the phase running between.
        for frame in 0..200usize {
            let struck = frame % 25 == 0;
            scene.beat.rhythm = BeatInfo {
                bpm: 120.0,
                locked: true,
                phase: (frame % 25) as f32 / 25.0,
                count: (frame / 25) as u32,
                struck,
                hit: struck.then_some(0.9),
                ..BeatInfo::default()
            };
            scene.feed(Some(&steady), 0.02, size);
            let new = scene.bridges.iter().filter(|b| b.age == 0.0).count();
            if struck {
                // A bar's first beat closes two on a wide display.
                assert_eq!(new, if frame % 100 == 0 { 2 } else { 1 }, "{frame}");
            } else {
                assert_eq!(new, 0, "{frame}");
            }
            match frame % 25 {
                22 => before.push(gap(&scene)),
                12 => after.push(gap(&scene)),
                _ => {}
            }
        }
        // The banks are nearer just before a beat than halfway between.
        for (b, a) in before.iter().zip(&after) {
            assert!(b + 0.03 < *a, "{b} {a}");
        }
    }
}
