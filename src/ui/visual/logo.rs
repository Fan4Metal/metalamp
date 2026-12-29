//! No visualization: the app icon and the name in the middle of the
//! display, "AMP" in the accent, over a faint glow of it. Now and then,
//! rarely, something happens to them, one of four at random: a searchlight
//! in the dark (`spotlight`), a discharge (`discharge`), they melt
//! (`quicksilver`), or a gleam of light that sweeps across the bolt and the name, slanted
//! as a reflection on metal and broken into colours as by a prism: azure
//! before it, white in it, violet and rose cooling behind. A soft light
//! goes behind it, sparks fly off where it passes (`sparks`), and a star
//! glints on the last letter when it is gone.

use egui::{Color32, Mesh, Painter, Pos2, Rect, TextureHandle, Vec2, pos2, vec2};

use super::draw::{Rng, ellipse, glow, lerp, smoothstep, spot};
use super::scene::{Scene, Sound};
use super::discharge::{self, Discharge};
use super::quicksilver::{self, Quicksilver};
use super::relief::{self, Glyph, Relief, Shapes};
use super::spotlight::{self, Spotlight};
use crate::palette;

/// How long a gleam lasts, and the part of it the band takes to cross.
const SHINE_S: f64 = 2.6;
const CROSS: (f32, f32) = (0.06, 0.70);
/// The sparks a gleam strikes off.
const SPARKS: usize = 44;
/// Seconds from the logo's showing to the first effect, and between the
/// effects after it.
const FIRST_S: (f32, f32) = (30.0, 90.0);
const BETWEEN_S: (f32, f32) = (90.0, 240.0);
/// An effect due while the logo was not painted (the window minimized,
/// another visualization shown) and found later than this: put off to
/// another time, not shown late.
const LATE_S: f64 = 1.0;

/// What happens to the logo.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Effect {
    Gleam,
    Spotlight,
    Discharge,
    Quicksilver,
}

impl Effect {
    const ALL: [Effect; 4] = [Effect::Gleam, Effect::Spotlight, Effect::Discharge, Effect::Quicksilver];

    fn lasts(self) -> f64 {
        match self {
            Effect::Gleam => SHINE_S,
            Effect::Spotlight => spotlight::LASTS_S,
            Effect::Discharge => discharge::LASTS_S,
            Effect::Quicksilver => quicksilver::LASTS_S,
        }
    }

    /// The one after it: any of the others, at random.
    fn next(self, rng: &mut Rng) -> Effect {
        let others = Effect::ALL.len() - 1;
        let on = 1 + rng.next() as usize % others;
        Effect::ALL[(self as usize + on) % Effect::ALL.len()]
    }
}

/// The logo made ready for the effect that goes on in its place.
enum Stage {
    Spotlight(Spotlight),
    Discharge(Discharge),
    Quicksilver(Quicksilver),
}

impl Stage {
    fn relief(&self) -> &Relief {
        match self {
            Stage::Spotlight(s) => s.relief(),
            Stage::Discharge(d) => d.relief(),
            Stage::Quicksilver(q) => q.relief(),
        }
    }
}

pub struct Logo {
    /// The app icon's texture, made at the first paint.
    icon: Option<TextureHandle>,
    /// The icon's silhouette in white, for the gleam over it; made at the
    /// first gleam.
    mask: Option<TextureHandle>,
    /// When the next effect is due (the context's time); none before the
    /// first paint.
    next: Option<f64>,
    /// When the effect going on started.
    shine: Option<f64>,
    /// The effect going on, else the last one; the first at random.
    effect: Effect,
    /// The logo made ready for the effect that takes its place, while
    /// it goes on.
    stage: Option<Stage>,
    /// `METALAMP_LOGO_SHINE=<seconds>`: an effect that often, from the
    /// start, to look at them.
    every: Option<f32>,
    /// What the sparks and the dust of the effect going on are drawn from.
    seed: f32,
    rng: Rng,
}

impl Default for Logo {
    fn default() -> Self {
        let mut rng = Rng::from_clock();
        Logo {
            icon: None,
            mask: None,
            next: None,
            shine: None,
            effect: Effect::ALL[rng.next() as usize % Effect::ALL.len()],
            stage: None,
            every: std::env::var("METALAMP_LOGO_SHINE")
                .ok()
                .and_then(|s| s.trim().parse::<f32>().ok())
                .filter(|s| s.is_finite() && *s > 0.0),
            seed: 0.0,
            rng,
        }
    }
}

/// Where the logo's parts are in the display.
struct Layout {
    icon: Rect,
    /// The name's galley and where it goes (on whole pixels, as egui puts
    /// text), when it fits.
    name: Option<(std::sync::Arc<egui::Galley>, Pos2)>,
    /// From the icon's left to the name's right.
    width: f32,
}

impl Layout {
    /// The name's glyphs as painted: a rectangle each
    /// (`Mesh::add_rect_with_uv`: four vertices; the galley's UVs in the
    /// font atlas's texels).
    fn glyphs(&self, painter: &Painter) -> Vec<Glyph> {
        let Some((galley, at)) = &self.name else {
            return Vec::new();
        };
        let [w, h] = painter.fonts(|f| f.font_image_size());
        let texel = vec2(1.0 / w as f32, 1.0 / h as f32);
        let mut glyphs = Vec::new();
        for row in &galley.rows {
            let offset = at.to_vec2() + row.pos.to_vec2();
            let range = row.visuals.glyph_vertex_range.clone();
            for quad in row.visuals.mesh.vertices[range].as_chunks::<4>().0 {
                let (mut place, mut uv) = (Rect::NOTHING, Rect::NOTHING);
                for v in quad {
                    place.extend_with(v.pos + offset);
                    uv.extend_with(pos2(v.uv.x * texel.x, v.uv.y * texel.y));
                }
                glyphs.push(Glyph { place, uv, colour: quad[0].color });
            }
        }
        glyphs
    }
}

/// How far the accent's glow behind the logo goes.
fn glow_reach(layout: &Layout, rect: Rect) -> Vec2 {
    vec2((layout.width * 0.9).max(rect.height()), rect.height() * 0.66)
}

impl Logo {
    /// Off: the app icon and the name in the middle of the display,
    /// "AMP" in the accent, over a faint glow of it; the icon alone when
    /// the name does not fit. Light passes over it now and then.
    pub fn paint(&mut self, painter: &Painter, rect: Rect) {
        let ctx = painter.ctx().clone();
        let now = ctx.input(|i| i.time);
        let phase = self.step(now);
        self.draw(painter, rect, phase);
        match (phase, self.next) {
            (Some(_), _) => ctx.request_repaint(),
            (None, Some(at)) => {
                ctx.request_repaint_after(std::time::Duration::from_secs_f64((at - now).max(0.0)))
            }
            (None, None) => {}
        }
    }

    /// The effect at `now` (seconds): its phase from 0 to 1 while one goes
    /// on, else none; the next one planned when it is over.
    fn step(&mut self, now: f64) -> Option<f32> {
        if let Some(start) = self.shine {
            let t = (now - start) / self.effect.lasts();
            if (0.0..1.0).contains(&t) {
                return Some(t as f32);
            }
            self.shine = None;
            self.next = Some(now + self.pause(BETWEEN_S));
        }
        match self.next {
            None => self.next = Some(now + self.pause(FIRST_S)),
            Some(at) if now >= at => {
                if now - at <= LATE_S {
                    self.shine = Some(now);
                    self.effect = self.effect.next(&mut self.rng);
                    self.stage = None;
                    self.seed = self.rng.between(0.0, 1000.0);
                    return Some(0.0);
                }
                self.next = Some(now + self.pause(BETWEEN_S));
            }
            Some(_) => {}
        }
        None
    }

    /// Seconds to wait, at random in `range` (or as asked for).
    fn pause(&mut self, range: (f32, f32)) -> f64 {
        f64::from(self.every.unwrap_or_else(|| self.rng.between(range.0, range.1)))
    }

    fn layout(&mut self, painter: &Painter, rect: Rect) -> Layout {
        let side = (rect.height() * 0.62).clamp(16.0, 64.0);
        let size = (side * 0.52).max(12.0);
        let mut job = egui::text::LayoutJob::default();
        let (name, amp) = crate::APP_NAME.split_at(crate::APP_NAME.len() - 3);
        for (text, colour) in [(name, palette::text_bright()), (amp, palette::accent())] {
            job.append(
                text,
                0.0,
                egui::TextFormat::simple(egui::FontId::proportional(size), colour),
            );
        }
        let galley = painter.layout_job(job);
        let gap = side * 0.22;
        let with_name = side + gap + galley.size().x <= rect.width() - 16.0;
        let width = if with_name {
            side + gap + galley.size().x
        } else {
            side
        };
        let left = rect.center().x - width / 2.0;
        let icon = Rect::from_min_size(pos2(left, rect.center().y - side / 2.0), vec2(side, side));
        let name = with_name.then(|| {
            let ppp = painter.ctx().pixels_per_point();
            let at = pos2(icon.right() + gap, rect.center().y - galley.size().y / 2.0);
            let at = pos2((at.x * ppp).round() / ppp, (at.y * ppp).round() / ppp);
            (galley, at)
        });
        Layout { icon, name, width }
    }

    /// The logo with the effect at `phase` (none: at rest).
    fn draw(&mut self, painter: &Painter, rect: Rect, phase: Option<f32>) {
        let painter = &painter.with_clip_rect(rect.intersect(painter.clip_rect()));
        let layout = self.layout(painter, rect);
        match (self.effect, phase) {
            (Effect::Gleam, _) | (_, None) => {
                self.stage = None;
                self.draw_gleam(painter, rect, &layout, phase);
            }
            (_, Some(t)) => self.draw_stage(painter, rect, &layout, t),
        }
    }

    /// An effect in the logo's place at `t` of it.
    fn draw_stage(&mut self, painter: &Painter, rect: Rect, layout: &Layout, t: f32) {
        let mut mesh = Mesh::default();
        let down = match self.effect {
            Effect::Discharge => discharge::down(t),
            Effect::Quicksilver => quicksilver::down(t),
            _ => spotlight::down(t),
        };
        let glow = 0.11 * (1.0 - down);
        soft(&mut mesh, rect.center(), glow_reach(layout, rect), palette::accent(), glow);
        painter.add(mesh);
        let side = layout.icon.height();
        let icon = crate::ui::app_icon(painter.ctx(), side, &mut self.icon);
        if relief::swapped(t) < 1.0 {
            let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            painter.image(icon.id(), layout.icon, uv, Color32::WHITE);
            if let Some((galley, at)) = &layout.name {
                painter.galley(*at, galley.clone(), palette::text_bright());
            }
        }
        let shapes = Shapes { display: rect, icon: layout.icon, glyphs: layout.glyphs(painter) };
        let ppp = painter.ctx().pixels_per_point();
        if self.stage.as_ref().is_none_or(|s| !s.relief().fits(&shapes, ppp)) {
            let pixels = crate::embedded_icon(icon.size()[0] as u32);
            let relief = |past: f32| Relief::new(painter, shapes, pixels, past);
            self.stage = Some(match self.effect {
                Effect::Discharge => Stage::Discharge(Discharge::new(relief(discharge::PAST), self.seed)),
                Effect::Quicksilver => Stage::Quicksilver(Quicksilver::new(relief(quicksilver::PAST), self.seed)),
                _ => Stage::Spotlight(Spotlight::new(relief(spotlight::PAST), self.seed)),
            });
        }
        match &mut self.stage {
            Some(Stage::Spotlight(s)) => s.paint(painter, t),
            Some(Stage::Discharge(d)) => d.paint(painter, t),
            Some(Stage::Quicksilver(q)) => q.paint(painter, t),
            None => {}
        }
    }

    /// At rest, or with the gleam at `phase`.
    fn draw_gleam(&mut self, painter: &Painter, rect: Rect, layout: &Layout, phase: Option<f32>) {
        // The flare: up and down over the whole gleam.
        let flare = phase.map_or(0.0, |t| (std::f32::consts::PI * t).sin().powi(2));
        let side = layout.icon.height();
        let sweep = Sweep::new(layout, rect.center().y);
        let band = phase.map(|t| sweep.band(t));

        // The glow: the accent fading out from behind the logo; dimmed
        // while the gleam's own light goes there, as the two mixed turn
        // grey.
        let mut mesh = Mesh::default();
        let light = 0.11 * (1.0 - 0.75 * flare);
        soft(&mut mesh, rect.center(), glow_reach(layout, rect), palette::accent(), light);
        // And a soft light behind the gleam, going with it, of the colour
        // the prism throws there.
        if let Some(b) = &band {
            let light = (std::f32::consts::PI * sweep.along(b.x)).sin().max(0.0).sqrt() * b.fade;
            let at = pos2(b.x - 0.5 * side, rect.center().y);
            let colour = prism(sweep.along(at.x));
            soft(&mut mesh, at, vec2(2.3 * side, rect.height() * 0.62), colour, 0.26 * light);
        }
        painter.add(mesh);

        let icon = crate::ui::app_icon(painter.ctx(), side, &mut self.icon);
        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        // The gleam's light falls on the icon's silhouette and on each
        // glyph's rectangle.
        let band = band.map(|band| {
            let bolt = Band { white: BOLT_LIGHT, cast: 0.35, ..band };
            (band, bolt, layout.glyphs(painter), self.mask(painter.ctx(), &icon))
        });
        // Behind them, a halo where the band passes: the shapes again,
        // shifted round about, faint, so the white letters flare too.
        if let Some((band, bolt, glyphs, mask)) = &band {
            let mut bolt_halo = Mesh::with_texture(mask.id());
            let mut letters_halo = Mesh::default();
            // The further out, the more of them, else they show apart.
            for (radius, copies, peak) in [(0.022, 8, 0.12), (0.048, 14, 0.045), (0.080, 22, 0.018)] {
                for k in 0..copies {
                    let angle = (k as f32 + 0.5) * std::f32::consts::TAU / copies as f32;
                    let shift = Vec2::angled(angle) * radius * side;
                    bolt.strip(&mut bolt_halo, layout.icon.translate(shift), uv, peak, true);
                    for g in glyphs {
                        band.strip(&mut letters_halo, g.place.translate(shift), g.uv, peak, true);
                    }
                }
            }
            painter.add(bolt_halo);
            painter.add(letters_halo);
        }
        painter.image(icon.id(), layout.icon, uv, Color32::WHITE);
        if let Some((galley, at)) = &layout.name {
            painter.galley(*at, galley.clone(), palette::text_bright());
        }
        // Over them, the gleam itself.
        if let Some((band, bolt, glyphs, mask)) = &band {
            let mut gleam = Mesh::with_texture(mask.id());
            bolt.strip(&mut gleam, layout.icon, uv, 0.9, false);
            painter.add(gleam);
            let mut letters = Mesh::default();
            for g in glyphs {
                band.strip(&mut letters, g.place, g.uv, 1.0, false);
            }
            painter.add(letters);

            let t = phase.unwrap_or(0.0);
            let mut over = Mesh::default();
            self.sparks(&mut over, layout, &sweep, t);
            // A glint on the bolt as the light comes, and one on the last
            // letter as it goes.
            let last = glyphs.last().map_or(layout.icon.right_top(), |g| {
                pos2(lerp(g.place.left(), g.place.right(), 0.80), lerp(g.place.top(), g.place.bottom(), 0.12))
            });
            let first = layout.icon.min + vec2(0.62, 0.07) * side;
            for (at, from, long, size, colour) in [
                (first, 0.17, 0.17, 0.75, BOLT_LIGHT),
                (last, 0.62, 0.30, 1.0, Color32::WHITE),
            ] {
                let s = (t - from) / long;
                if (0.0..1.0).contains(&s) {
                    star(&mut over, at, side * size, (std::f32::consts::PI * s).sin().powi(2), colour);
                }
            }
            painter.add(over);
        }
    }

    /// The sparks at `t` of the gleam: each struck off as the band passes
    /// its place, thrown up and on, falling and going out. All follows
    /// from `seed`, so nothing is kept between the frames.
    fn sparks(&self, mesh: &mut Mesh, layout: &Layout, sweep: &Sweep, t: f32) {
        let side = layout.icon.height();
        let any = |i: usize, k: usize| {
            let x = (self.seed + i as f32 * 12.9898 + k as f32 * 78.233).sin() * 43_758.547;
            x - x.floor()
        };
        for i in 0..SPARKS {
            // More of them off the bolt.
            let along = if i % 3 == 0 { any(i, 0) * side / layout.width } else { any(i, 0) };
            let from = pos2(
                layout.icon.left() + layout.width * along,
                layout.icon.center().y + (any(i, 1) - 0.5) * side * 0.6,
            );
            let life = 0.45 + 0.75 * any(i, 2);
            let age = (t - sweep.time(from)) * SHINE_S as f32;
            if !(0.0..life).contains(&age) {
                continue;
            }
            let speed = vec2(0.15 + 0.9 * any(i, 3), -0.95 + 0.8 * any(i, 4)) * side;
            // Slowed by the air, drawn down.
            let gone = 0.45 * (1.0 - (-age / 0.45).exp());
            let at = from + speed * gone + vec2(0.0, 0.42 * side * age * age);
            let left = 1.0 - age / life;
            let light = left * (0.7 + 0.3 * (age * (20.0 + 25.0 * any(i, 5))).sin());
            let colour = prism(along);
            let r = side * (0.012 + 0.014 * any(i, 6)) * (0.5 + 0.5 * left);
            spot(mesh, at, 4.5 * r, glow(colour, 0.45 * light));
            let core = colour.lerp_to_gamma(Color32::WHITE, 0.6);
            spot(mesh, at, 1.7 * r, core.gamma_multiply(light));
        }
    }

    /// The icon's silhouette in white, the size of `icon`.
    fn mask(&mut self, ctx: &egui::Context, icon: &TextureHandle) -> TextureHandle {
        let [n, _] = icon.size();
        if self.mask.as_ref().is_none_or(|m| m.size() != [n, n]) {
            let white: Vec<u8> = crate::embedded_icon(n as u32)
                .as_chunks::<4>()
                .0
                .iter()
                .flat_map(|p| [255, 255, 255, p[3]])
                .collect();
            let image = egui::ColorImage::from_rgba_unmultiplied([n, n], &white);
            let options = egui::TextureOptions::LINEAR
                .with_mipmap_mode(Some(egui::TextureFilter::Linear));
            self.mask = Some(ctx.load_texture(format!("app_icon_mask_{n}"), image, options));
        }
        self.mask.clone().expect("set above")
    }
}

/// The band's way over the logo.
struct Sweep {
    from: f32,
    to: f32,
    /// The logo's ends.
    left: f32,
    right: f32,
    y: f32,
    half: f32,
}

/// The band leans right by so much of each point upwards.
const SLANT: f32 = 0.45;

impl Sweep {
    fn new(layout: &Layout, y: f32) -> Sweep {
        let side = layout.icon.height();
        let half = side * 0.30;
        let (left, right) = (layout.icon.left(), layout.icon.left() + layout.width);
        let over = LEAD * half + SLANT * side * 0.5;
        Sweep { from: left - over, to: right + over, left, right, y, half }
    }

    /// The band at `t` of the gleam: crossing in `CROSS`, then its tail
    /// going out.
    fn band(&self, t: f32) -> Band {
        let s = smoothstep((t - CROSS.0) / (CROSS.1 - CROSS.0));
        Band {
            x: lerp(self.from, self.to, s),
            y: self.y,
            half: self.half,
            fade: 1.0 - smoothstep((t - CROSS.1 + 0.06) / 0.30),
            white: letters_light(),
            cast: 1.0,
        }
    }

    /// Where `x` is along the logo, 0 to 1.
    fn along(&self, x: f32) -> f32 {
        ((x - self.left) / (self.right - self.left).max(1.0)).clamp(0.0, 1.0)
    }

    /// When the band's middle passes `p`.
    fn time(&self, p: Pos2) -> f32 {
        let x = p.x - SLANT * (self.y - p.y);
        let s = ((x - self.from) / (self.to - self.from).max(1.0)).clamp(0.0, 1.0);
        // `smoothstep` turned round.
        let t = 0.5 - ((1.0 - 2.0 * s).asin() / 3.0).sin();
        lerp(CROSS.0, CROSS.1, t)
    }
}

/// How far the light goes before the band's middle and how far it cools
/// behind it, in its half widths.
const LEAD: f32 = 1.4;
const TAIL: f32 = 5.0;

/// A slanted band of light: its middle at `x` on the line `y`, `white`
/// there, `fade` of it left, `cast` of its colours laid on (the bolt keeps
/// more of its gold).
#[derive(Clone, Copy)]
struct Band {
    x: f32,
    y: f32,
    half: f32,
    fade: f32,
    white: Color32,
    cast: f32,
}

/// The gleam over the bolt: a warm white, of the bolt's own gold in any
/// theme.
const BOLT_LIGHT: Color32 = Color32::from_rgb(255, 244, 214);

/// The gleam over the letters: white with a cast of the accent.
fn letters_light() -> Color32 {
    // How much of the accent is kept against white.
    const SHARE: f32 = 0.1;
    let [r, g, b, _] = palette::accent().to_array();
    let mix = |c: u8| (255.0 + (f32::from(c) - 255.0) * SHARE).round() as u8;
    Color32::from_rgb(mix(r), mix(g), mix(b))
}

/// The prism's colours, rose to violet to azure (0 to 1).
fn prism(t: f32) -> Color32 {
    let [a, b, c] = [0xff6aa8, 0xa87cff, 0x52d0ff].map(|c: u32| Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8));
    let t = t.clamp(0.0, 1.0) * 2.0;
    if t < 1.0 { a.lerp_to_gamma(b, t) } else { b.lerp_to_gamma(c, t - 1.0) }
}

impl Band {
    /// The light at `p`: its colour and how strong it is, from 0 to 1.
    fn at(&self, p: Pos2) -> (Color32, f32) {
        let d = (p.x - self.x - SLANT * (self.y - p.y)) / self.half;
        if !(-TAIL..LEAD).contains(&d) {
            return (Color32::TRANSPARENT, 0.0);
        }
        let core = |wide: f32| (1.0 - (d / wide).powi(2)).max(0.0).powi(2);
        let strong = if d > 0.0 {
            core(LEAD)
        } else {
            core(1.5).max(0.85 * smoothstep(1.0 + d / TAIL))
        };
        // White in the middle; azure runs before it, violet and then rose
        // cool behind it.
        let hue = if d > 0.0 { 1.0 } else { 0.72 + 0.9 * d / TAIL };
        let white = (-(d / 0.75).powi(2)).exp();
        (prism(hue).lerp_to_gamma(self.white, white), strong * self.fade * lerp(self.cast, 1.0, white))
    }

    /// The light over `place` (textured as `uv`), at most `peak`: the
    /// place cut into narrow columns so the band keeps its shape inside a
    /// letter; nothing where the band does not reach. `added`: added to
    /// what is under it, as light.
    fn strip(&self, mesh: &mut Mesh, place: Rect, uv: Rect, peak: f32, added: bool) {
        let lean = SLANT * (place.top() - self.y).abs().max((place.bottom() - self.y).abs());
        if !place.is_positive()
            || place.left() > self.x + LEAD * self.half + lean
            || place.right() < self.x - TAIL * self.half - lean
        {
            return;
        }
        let columns = (place.width() / 1.5).ceil().clamp(1.0, 64.0) as usize;
        let first = mesh.vertices.len() as u32;
        for i in 0..=columns {
            let f = i as f32 / columns as f32;
            let x = place.left() + place.width() * f;
            let u = uv.left() + uv.width() * f;
            for (y, v) in [(place.top(), uv.top()), (place.bottom(), uv.bottom())] {
                mesh.vertices.push(egui::epaint::Vertex {
                    pos: pos2(x, y),
                    uv: pos2(u, v),
                    color: {
                        let (colour, strong) = self.at(pos2(x, y));
                        let strong = strong * peak;
                        if added { glow(colour, strong) } else { colour.gamma_multiply(strong) }
                    },
                });
            }
        }
        for i in 0..columns as u32 {
            let k = first + i * 2;
            mesh.add_triangle(k, k + 2, k + 1);
            mesh.add_triangle(k + 1, k + 2, k + 3);
        }
    }
}

/// A soft round light at `centre`, falling off smoothly to nothing at
/// `radii`.
fn soft(mesh: &mut Mesh, centre: Pos2, radii: Vec2, colour: Color32, strong: f32) {
    const RINGS: u32 = 10;
    const SIDES: u32 = 40;
    if strong <= 0.0 {
        return;
    }
    let base = mesh.vertices.len() as u32;
    for r in 0..=RINGS {
        let out = r as f32 / RINGS as f32;
        let light = glow(colour, strong * (std::f32::consts::FRAC_PI_2 * out).cos().powi(2));
        for i in 0..SIDES {
            let way = Vec2::angled(std::f32::consts::TAU * i as f32 / SIDES as f32);
            mesh.colored_vertex(centre + way * radii * out, light);
        }
    }
    for r in 0..RINGS {
        for i in 0..SIDES {
            let (a, b) = (base + r * SIDES + i, base + r * SIDES + (i + 1) % SIDES);
            mesh.add_triangle(a, b, b + SIDES);
            mesh.add_triangle(a, b + SIDES, a + SIDES);
        }
    }
}

/// A star's glint at `at`: four rays and a glow, `light` (0 to 1) of it.
pub(super) fn star(mesh: &mut Mesh, at: Pos2, side: f32, light: f32, colour: Color32) {
    let long = side * (0.12 + 0.30 * light);
    let thin = (side * 0.016).max(0.6);
    ellipse(mesh, at, Vec2::splat(side * 0.22), glow(colour, 0.35 * light));
    ellipse(mesh, at, vec2(long, thin), glow(colour, light));
    ellipse(mesh, at, vec2(thin, long * 0.8), glow(colour, light));
    ellipse(mesh, at, Vec2::splat(side * 0.05), glow(colour, light));
}

impl Scene for Logo {
    fn hear(&mut self, _sound: &Sound, _size: Vec2) {}

    fn paint(&mut self, painter: &Painter, rect: Rect) {
        Logo::paint(self, painter, rect)
    }

    fn active(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gleams_come_rarely_and_are_not_shown_late() {
        let mut logo = Logo {
            every: None,
            effect: Effect::Quicksilver,
            ..Logo::default()
        };
        assert_eq!(logo.step(10.0), None);
        let first = logo.next.unwrap() - 10.0;
        assert!((f64::from(FIRST_S.0)..=f64::from(FIRST_S.1)).contains(&first), "{first}");
        let at = logo.next.unwrap();
        assert_eq!(logo.step(at - 0.1), None);
        assert_eq!(logo.step(at + 0.02), Some(0.0));
        let lasts = logo.effect.lasts();
        let mid = logo.step(at + 0.02 + lasts / 2.0).unwrap();
        assert!((mid - 0.5).abs() < 1e-3, "{mid}");
        // Over: the next one minutes away.
        let over = at + 0.03 + lasts;
        assert_eq!(logo.step(over), None);
        let between = logo.next.unwrap() - over;
        assert!((f64::from(BETWEEN_S.0)..=f64::from(BETWEEN_S.1)).contains(&between), "{between}");
        // Another one then, for as long as it lasts.
        let first = logo.effect;
        let at = logo.next.unwrap();
        assert_eq!(logo.step(at), Some(0.0));
        assert_ne!(logo.effect, first);
        let lasts = logo.effect.lasts();
        assert!(logo.step(at + lasts - 0.01).is_some());
        assert_eq!(logo.step(at + lasts + 0.01), None);
        // Due while not painted, found long after: put off, not shown.
        let late = logo.next.unwrap() + 30.0;
        assert_eq!(logo.step(late), None);
        assert!(logo.next.unwrap() >= late + f64::from(BETWEEN_S.0));
    }

    #[test]
    fn any_other_effect_comes_after_one() {
        let mut rng = Rng::of(1);
        for effect in Effect::ALL {
            let after: Vec<Effect> = (0..300).map(|_| effect.next(&mut rng)).collect();
            for other in Effect::ALL {
                let times = after.iter().filter(|&&e| e == other).count();
                let expected = if other == effect { 0..=0 } else { 60..=140 };
                assert!(expected.contains(&times), "{effect:?} {other:?}: {times}");
            }
        }
    }

    #[test]
    fn the_effects_paint_in_any_display() {
        let ctx = egui::Context::default();
        let sizes = [vec2(1.0, 1.0), vec2(40.0, 12.0), vec2(164.0, 36.0), vec2(760.0, 118.0)];
        for (size, effect) in sizes.iter().flat_map(|&s| Effect::ALL.map(|e| (s, e))) {
            let rect = Rect::from_min_size(pos2(3.0, 3.0), size);
            let mut logo = Logo { effect, ..Logo::default() };
            for phase in [None, Some(0.0), Some(0.2), Some(0.3), Some(0.33), Some(0.42), Some(0.5), Some(0.68), Some(0.99)] {
                let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                    logo.draw(ui.painter(), rect, phase);
                });
                out.textures_delta.clear();
                ctx.tessellate(out.shapes, out.pixels_per_point);
            }
        }
    }

    #[test]
    fn the_band_passes_a_place_when_its_sparks_are_struck() {
        let sweep = Sweep { from: 10.0, to: 210.0, left: 20.0, right: 200.0, y: 50.0, half: 12.0 };
        for x in [15.0, 40.0, 110.0, 180.0, 205.0] {
            for y in [30.0, 50.0, 65.0] {
                let p = pos2(x, y);
                let t = sweep.time(p);
                let band = sweep.band(t);
                let x = p.x - SLANT * (50.0 - y);
                assert!((band.x - x.clamp(10.0, 210.0)).abs() < 0.1, "{p:?}: {}", band.x);
            }
        }
        // Light at its middle, some behind, none before; none at the end.
        let band = sweep.band(0.4);
        let at = |d: f32| band.at(pos2(band.x + d * band.half, 50.0)).1;
        assert!(at(0.0) > 0.99 && at(-2.0) > 0.3 && at(LEAD) == 0.0 && at(-TAIL - 0.1) == 0.0);
        assert_eq!(sweep.band(1.0).fade, 0.0);
    }

    /// The effects' picture of the logo, in its place before the
    /// lights go down and after they come up, is the logo's own.
    #[test]
    fn the_relief_takes_the_logos_place_unseen() {
        let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 118.0));
        let scales = [1.0, 1.5, 2.0];
        let staged = [Effect::Spotlight, Effect::Discharge, Effect::Quicksilver];
        for (scale, effect) in scales.iter().flat_map(|&s| staged.map(|e| (s, e))) {
            let mut renderer = crate::ui::raster::Renderer::new(scale);
            renderer.smooth = true;
            let mut logo = Logo { effect, ..Logo::default() };
            let ground = palette::list_bg();
            let rest = renderer.frame(rect, ground, |p| logo.draw(p, rect, None));
            for t in [0.0, 0.015, 0.03, 0.985, 1.0] {
                let lit = renderer.frame(rect, ground, |p| logo.draw(p, rect, Some(t)));
                let apart = |(a, b): (&[f32; 3], &[f32; 3])| {
                    (0..3).map(|k| (a[k] - b[k]).abs()).fold(0.0, f32::max)
                };
                let most = rest.iter().zip(&lit).map(apart).fold(0.0, f32::max);
                let mean = rest.iter().zip(&lit).map(apart).sum::<f32>() / rest.len() as f32;
                assert!(most < 0.25 && mean < 0.002, "{effect:?} {scale} {t}: {most} {mean}");
            }
        }
    }

    /// What an effect takes: made ready, then a frame.
    #[test]
    #[ignore]
    fn logo_costs() {
        let ctx = egui::Context::default();
        let displays = [(vec2(760.0, 118.0), 1.0), (vec2(1400.0, 118.0), 2.0)];
        for ((size, scale), effect) in displays.iter().flat_map(|&d| Effect::ALL.map(|e| (d, e))) {
            let rect = Rect::from_min_size(pos2(0.0, 0.0), size);
            let mut logo = Logo { effect, ..Logo::default() };
            let mut took = Vec::new();
            for i in 0..60 {
                let mut input = egui::RawInput::default();
                input.viewports.entry(egui::ViewportId::ROOT).or_default().native_pixels_per_point = Some(scale);
                let mut ms = 0.0;
                let mut out = ctx.run_ui(input, |ui| {
                    let start = std::time::Instant::now();
                    logo.draw(ui.painter(), rect, Some(0.2 + 0.01 * i as f32));
                    ms = start.elapsed().as_secs_f64() * 1000.0;
                });
                out.textures_delta.clear();
                took.push(ms);
            }
            let first = took.remove(0);
            took.sort_by(f64::total_cmp);
            println!("{effect:?} in {size:?} at {scale}: ready in {first:.2} ms, a frame {:.2} ms, at most {:.2}", took[29], took[58]);
        }
    }

    /// Frames of a gleam, drawn by hand into a PNG sheet to look at:
    /// `METALAMP_FRAMES=<file.png> cargo test --release logo_gleam_frames
    /// -- --ignored` (`METALAMP_THEME=light` for the light theme,
    /// `METALAMP_DISPLAY=narrow` for the narrow display).
    #[test]
    #[ignore]
    fn logo_gleam_frames() {
        frames(Effect::Gleam, &[0.22, 0.32, 0.40, 0.48, 0.58, 0.75, 0.88]);
    }

    /// Likewise of the searchlight.
    #[test]
    #[ignore]
    fn logo_spotlight_frames() {
        frames(Effect::Spotlight, &[0.10, 0.24, 0.34, 0.42, 0.50, 0.58, 0.68, 0.78, 0.92]);
    }

    /// Likewise of the discharge.
    #[test]
    #[ignore]
    fn logo_discharge_frames() {
        frames(Effect::Discharge, &[0.16, 0.23, 0.29, 0.302, 0.32, 0.345, 0.38, 0.42, 0.47, 0.55, 0.65, 0.8]);
    }

    /// Likewise of the quicksilver.
    #[test]
    #[ignore]
    fn logo_quicksilver_frames() {
        frames(Effect::Quicksilver, &[0.09, 0.17, 0.22, 0.26, 0.30, 0.35, 0.43, 0.49, 0.53, 0.58, 0.64, 0.70, 0.73, 0.76, 0.85, 0.92]);
    }

    fn frames(effect: Effect, phases: &[f32]) {
        let out = std::env::var("METALAMP_FRAMES").expect("METALAMP_FRAMES=<file.png>");
        if std::env::var("METALAMP_THEME").is_ok_and(|t| t == "light") {
            palette::set(palette::Look {
                theme: palette::Theme::Light,
                ..Default::default()
            });
        }
        let size = match std::env::var("METALAMP_DISPLAY").as_deref() {
            Ok("narrow") => vec2(164.0, 36.0),
            _ => vec2(760.0, 118.0),
        };
        let rect = Rect::from_min_size(pos2(0.0, 0.0), size);
        let scale = std::env::var("METALAMP_SCALE").ok().and_then(|s| s.parse().ok()).unwrap_or(2.0);
        let mut renderer = crate::ui::raster::Renderer::new(scale);
        renderer.smooth = true;
        let mut logo = Logo { effect, ..Logo::default() };
        let frames: Vec<_> = std::iter::once(None)
            .chain(phases.iter().copied().map(Some))
            .map(|phase| palette::on_screen(|| renderer.frame(rect, palette::list_bg(), |p| logo.draw(p, rect, phase))))
            .collect();
        crate::ui::raster::save(&out, &frames, renderer.pixels(size));
    }
}
