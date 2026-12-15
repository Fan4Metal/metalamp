//! No visualization: the app icon and the name in the middle of the
//! display, "AMP" in the accent, over a faint glow of it.

use egui::{Color32, Mesh, Painter, Rect, Vec2, pos2};

use super::scene::{Scene, Sound};
use crate::palette;

#[derive(Default)]
pub struct Logo {
    /// The app icon's texture, made at the first paint.
    icon: Option<egui::TextureHandle>,
}

impl Logo {
    /// Off: the app icon and the name in the middle of the display,
    /// "AMP" in the accent, over a faint glow of it; the icon alone when
    /// the name does not fit.
    pub fn paint(&mut self, painter: &Painter, rect: Rect) {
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
        // The glow: the accent fading out from behind the logo to the
        // display's ends.
        let glow = palette::accent().gamma_multiply(0.10);
        let clear = glow.gamma_multiply(0.0);
        let mut mesh = Mesh::default();
        let (cx, half) = (rect.center().x, (width * 0.9).max(rect.height()));
        for (x0, x1, c0, c1) in [(cx - half, cx, clear, glow), (cx, cx + half, glow, clear)] {
            let (x0, x1) = (x0.max(rect.left()), x1.min(rect.right()));
            let i = mesh.vertices.len() as u32;
            mesh.colored_vertex(pos2(x0, rect.top()), c0);
            mesh.colored_vertex(pos2(x1, rect.top()), c1);
            mesh.colored_vertex(pos2(x1, rect.bottom()), c1);
            mesh.colored_vertex(pos2(x0, rect.bottom()), c0);
            mesh.add_triangle(i, i + 1, i + 2);
            mesh.add_triangle(i, i + 2, i + 3);
        }
        painter.add(mesh);
        let icon = crate::ui::app_icon(painter.ctx(), side, &mut self.icon);
        let icon_rect = Rect::from_min_size(
            pos2(left, rect.center().y - side / 2.0),
            egui::vec2(side, side),
        );
        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        painter.image(icon.id(), icon_rect, uv, Color32::WHITE);
        if with_name {
            let pos = pos2(
                icon_rect.right() + gap,
                rect.center().y - galley.size().y / 2.0,
            );
            painter.galley(pos, galley, palette::text_bright());
        }
    }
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
