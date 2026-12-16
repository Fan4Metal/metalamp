//! No visualization: the app icon and the name in the middle of the
//! display, "AMP" in the accent, over a faint glow of it. Now and then,
//! rarely, a gleam of light sweeps across the bolt and the name, slanted
//! as a reflection on metal, and the glow behind them flares and fades
//! with it.

use egui::{Color32, Mesh, Painter, Pos2, Rect, TextureHandle, Vec2, pos2, vec2};

use super::draw::Rng;
use super::scene::{Scene, Sound};
use crate::palette;

/// How long a gleam lasts: the flare of the glow, the sweep inside it.
const SHINE_S: f64 = 1.8;
/// Seconds from the logo's showing to the first gleam, and between the
/// gleams after it.
const FIRST_S: (f32, f32) = (30.0, 90.0);
const BETWEEN_S: (f32, f32) = (90.0, 240.0);
/// A gleam due while the logo was not painted (the window minimized,
/// another visualization shown) and found later than this: put off to
/// another time, not shown late.
const LATE_S: f64 = 1.0;

pub struct Logo {
    /// The app icon's texture, made at the first paint.
    icon: Option<TextureHandle>,
    /// The icon's silhouette in white, for the gleam over it; made at the
    /// first gleam.
    mask: Option<TextureHandle>,
    /// When the next gleam is due (the context's time); none before the
    /// first paint.
    next: Option<f64>,
    /// When the gleam going on started.
    shine: Option<f64>,
    /// `METALAMP_LOGO_SHINE=<seconds>`: a gleam that often, from the
    /// start, to look at it.
    every: Option<f32>,
    rng: Rng,
}

impl Default for Logo {
    fn default() -> Self {
        Logo {
            icon: None,
            mask: None,
            next: None,
            shine: None,
            every: std::env::var("METALAMP_LOGO_SHINE")
                .ok()
                .and_then(|s| s.trim().parse::<f32>().ok())
                .filter(|s| s.is_finite() && *s > 0.0),
            rng: Rng::from_clock(),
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

impl Logo {
    /// Off: the app icon and the name in the middle of the display,
    /// "AMP" in the accent, over a faint glow of it; the icon alone when
    /// the name does not fit. A gleam now and then.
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

    /// The gleam at `now` (seconds): its phase from 0 to 1 while one goes
    /// on, else none; the next one planned when it is over.
    fn step(&mut self, now: f64) -> Option<f32> {
        if let Some(start) = self.shine {
            let t = (now - start) / SHINE_S;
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

    /// The logo with the gleam at `phase` (none: no gleam).
    fn draw(&mut self, painter: &Painter, rect: Rect, phase: Option<f32>) {
        let layout = self.layout(painter, rect);
        // The flare: up and down over the whole gleam.
        let flare = phase.map_or(0.0, |t| (std::f32::consts::PI * t).sin().powi(2));
        let side = layout.icon.height();
        // The gleam's band: slanted as `/`, crossing from before the icon
        // to past the name over the middle of the flare.
        let half = side * 0.42;
        let slant = 0.45;
        let (from, to) = (
            layout.icon.left() - half - slant * side,
            layout.icon.left() + layout.width + half + slant * side,
        );
        let band = phase.map(|t| {
            let s = ((t - 0.12) / 0.70).clamp(0.0, 1.0);
            let s = s * s * (3.0 - 2.0 * s);
            Band {
                x: from + (to - from) * s,
                y: rect.center().y,
                half,
                slant,
                light: letters_light(),
            }
        });

        // The glow: the accent fading out from behind the logo to the
        // display's ends, stronger in the flare.
        let glow = palette::accent().gamma_multiply(0.10 + 0.20 * flare);
        let clear = glow.gamma_multiply(0.0);
        let mut mesh = Mesh::default();
        let (cx, reach) = (rect.center().x, (layout.width * 0.9).max(rect.height()));
        for (x0, x1, c0, c1) in [(cx - reach, cx, clear, glow), (cx, cx + reach, glow, clear)] {
            column(&mut mesh, rect, x0, x1, c0, c1);
        }
        // And a soft light behind the gleam, going with it.
        if let Some(b) = &band {
            const STEPS: usize = 12;
            let light = palette::accent().gamma_multiply(0.28 * flare);
            let wide = side * 1.4;
            let at = |i: usize| {
                let d = i as f32 / STEPS as f32 * 2.0 - 1.0;
                let x = b.x + wide * d;
                (x, light.gamma_multiply((std::f32::consts::FRAC_PI_2 * d).cos().powi(2)))
            };
            for i in 0..STEPS {
                let ((x0, c0), (x1, c1)) = (at(i), at(i + 1));
                column(&mut mesh, rect, x0, x1, c0, c1);
            }
        }
        painter.add(mesh);

        let icon = crate::ui::app_icon(painter.ctx(), side, &mut self.icon);
        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        // The gleam's light falls on the icon's silhouette and on each
        // glyph's rectangle (`Mesh::add_rect_with_uv`: four vertices; the
        // galley's UVs in the font atlas's texels).
        let band = band.map(|band| {
            let mut glyphs = Vec::new();
            if let Some((galley, at)) = &layout.name {
                let [w, h] = painter.fonts(|f| f.font_image_size());
                let texel = vec2(1.0 / w as f32, 1.0 / h as f32);
                for row in &galley.rows {
                    let offset = at.to_vec2() + row.pos.to_vec2();
                    let range = row.visuals.glyph_vertex_range.clone();
                    for quad in row.visuals.mesh.vertices[range].as_chunks::<4>().0 {
                        let (mut place, mut uv) = (Rect::NOTHING, Rect::NOTHING);
                        for v in quad {
                            place.extend_with(v.pos + offset);
                            uv.extend_with(pos2(v.uv.x * texel.x, v.uv.y * texel.y));
                        }
                        glyphs.push((place, uv));
                    }
                }
            }
            let bolt = Band {
                light: BOLT_LIGHT,
                ..band
            };
            (band, bolt, glyphs, self.mask(painter.ctx(), &icon))
        });
        // Behind them, a halo where the band passes: the shapes again,
        // shifted round about, faint, so the white letters flare too. Not
        // on a light ground: light does not show on it, and the dark
        // letters only blur.
        if let Some((band, bolt, glyphs, mask)) = &band
            && palette::current().dark
        {
            let size = side * 0.04;
            let mut bolt_halo = Mesh::with_texture(mask.id());
            let mut letters_halo = Mesh::default();
            for (radius, peak) in [(size, 0.16), (size * 2.2, 0.08)] {
                for k in 0..8 {
                    let angle = k as f32 * std::f32::consts::FRAC_PI_4;
                    let shift = Vec2::angled(angle) * radius;
                    bolt.strip(&mut bolt_halo, layout.icon.translate(shift), uv, peak);
                    for (place, uv) in glyphs {
                        band.strip(&mut letters_halo, place.translate(shift), *uv, peak);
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
            bolt.strip(&mut gleam, layout.icon, uv, 0.95);
            painter.add(gleam);
            let mut letters = Mesh::default();
            for (place, uv) in glyphs {
                band.strip(&mut letters, *place, *uv, 1.0);
            }
            painter.add(letters);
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

/// A slanted band of light: its middle at `x` on the line `y`, leaning
/// right by `slant` of each point upwards, of the colour `light`.
struct Band {
    x: f32,
    y: f32,
    half: f32,
    slant: f32,
    light: Color32,
}

/// The gleam over the bolt: a warm white, of the bolt's own gold in any
/// theme.
const BOLT_LIGHT: Color32 = Color32::from_rgb(255, 244, 214);

/// The gleam over the letters: on a dark ground white with a cast of the
/// accent, so that it shows over the white letters too; on a light one
/// the accent a little lighter, as white over dark letters only fades
/// them.
fn letters_light() -> Color32 {
    // How much of the accent is kept against white.
    let share = if palette::current().dark { 0.3 } else { 0.75 };
    let [r, g, b, _] = palette::accent().to_array();
    let mix = |c: u8| (255.0 + (f32::from(c) - 255.0) * share).round() as u8;
    Color32::from_rgb(mix(r), mix(g), mix(b))
}

impl Band {
    /// How strong the light is at `p`, from 0 to 1.
    fn at(&self, p: Pos2) -> f32 {
        let d = (p.x - self.x - self.slant * (self.y - p.y)) / self.half;
        let s = (1.0 - d * d).max(0.0);
        s * s
    }

    /// The light over `place` (textured as `uv`), at most `peak`: the
    /// place cut into narrow columns so the band keeps its shape inside a
    /// letter; nothing where the band does not reach.
    fn strip(&self, mesh: &mut Mesh, place: Rect, uv: Rect, peak: f32) {
        let reach = self.half + self.slant * place.height().max((self.y - place.top()).abs());
        if !place.is_positive()
            || place.right() < self.x - reach * 2.0
            || place.left() > self.x + reach * 2.0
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
                    color: self.light.gamma_multiply(self.at(pos2(x, y)) * peak),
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

/// A gradient over the display's height from `c0` at `x0` to `c1` at
/// `x1`, cut to the display.
fn column(mesh: &mut Mesh, rect: Rect, x0: f32, x1: f32, c0: Color32, c1: Color32) {
    let (x0, x1) = (x0.max(rect.left()), x1.min(rect.right()));
    if x1 <= x0 {
        return;
    }
    let i = mesh.vertices.len() as u32;
    mesh.colored_vertex(pos2(x0, rect.top()), c0);
    mesh.colored_vertex(pos2(x1, rect.top()), c1);
    mesh.colored_vertex(pos2(x1, rect.bottom()), c1);
    mesh.colored_vertex(pos2(x0, rect.bottom()), c0);
    mesh.add_triangle(i, i + 1, i + 2);
    mesh.add_triangle(i, i + 2, i + 3);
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
            ..Logo::default()
        };
        assert_eq!(logo.step(10.0), None);
        let first = logo.next.unwrap() - 10.0;
        assert!((f64::from(FIRST_S.0)..=f64::from(FIRST_S.1)).contains(&first), "{first}");
        let at = logo.next.unwrap();
        assert_eq!(logo.step(at - 0.1), None);
        assert_eq!(logo.step(at + 0.02), Some(0.0));
        let mid = logo.step(at + 0.02 + SHINE_S / 2.0).unwrap();
        assert!((mid - 0.5).abs() < 1e-3, "{mid}");
        // Over: the next one minutes away.
        let over = at + 0.03 + SHINE_S;
        assert_eq!(logo.step(over), None);
        let between = logo.next.unwrap() - over;
        assert!((f64::from(BETWEEN_S.0)..=f64::from(BETWEEN_S.1)).contains(&between), "{between}");
        // Due while not painted, found long after: put off, not shown.
        let late = logo.next.unwrap() + 30.0;
        assert_eq!(logo.step(late), None);
        assert!(logo.next.unwrap() >= late + f64::from(BETWEEN_S.0));
    }

    #[test]
    fn a_gleam_paints_in_any_display() {
        let ctx = egui::Context::default();
        for size in [vec2(1.0, 1.0), vec2(40.0, 12.0), vec2(164.0, 36.0), vec2(760.0, 118.0)] {
            let rect = Rect::from_min_size(pos2(3.0, 3.0), size);
            let mut logo = Logo::default();
            for phase in [None, Some(0.0), Some(0.3), Some(0.5), Some(0.99)] {
                let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                    logo.draw(ui.painter(), rect, phase);
                });
                out.textures_delta.clear();
                ctx.tessellate(out.shapes, out.pixels_per_point);
            }
        }
    }

    /// Frames of a gleam, drawn by hand into a PNG sheet to look at:
    /// `METALAMP_FRAMES=<file.png> cargo test --release logo_gleam_frames
    /// -- --ignored` (`METALAMP_THEME=light` for the light theme,
    /// `METALAMP_DISPLAY=narrow` for the narrow display).
    #[test]
    #[ignore]
    fn logo_gleam_frames() {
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
        let mut renderer = crate::ui::raster::Renderer::new(2.0);
        let mut logo = Logo::default();
        let frames: Vec<_> = [None, Some(0.15), Some(0.3), Some(0.42), Some(0.5), Some(0.6), Some(0.75), Some(0.9)]
            .into_iter()
            .map(|phase| renderer.frame(rect, palette::list_bg(), |p| logo.draw(p, rect, phase)))
            .collect();
        crate::ui::raster::save(&out, &frames, renderer.pixels(size));
    }
}
