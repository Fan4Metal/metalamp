//! What the scenes share in drawing: a small random generator (xorshift,
//! no dependency), levels between bands (`level_at`) and the lights
//! and shapes the scenes paint with (`glow`, `ribbon`, `haze`, `ellipse`, `spot`,
//! `ring`, `blob`, `quad`).

use egui::{Color32, Mesh, Pos2, Vec2, vec2};
use std::f32::consts::TAU;

/// `levels` each averaged with its neighbours (1 2 3 2 1), so a ridge
/// is a range of hills, not a saw.
pub fn smoothed(levels: &[f32]) -> Vec<f32> {
    const KERNEL: [f32; 5] = [1.0, 2.0, 3.0, 2.0, 1.0];
    let n = levels.len() as isize;
    (0..n)
        .map(|i| {
            let (mut sum, mut weight) = (0.0, 0.0);
            for (k, w) in KERNEL.iter().enumerate() {
                let j = i + k as isize - 2;
                if (0..n).contains(&j) {
                    sum += levels[j as usize] * w;
                    weight += w;
                }
            }
            sum / weight
        })
        .collect()
}

/// How many columns of `pitch` points fit in `width`.
pub fn columns(width: f32, pitch: f32) -> usize {
    ((width / pitch) as usize).clamp(8, 2048)
}

/// Xorshift64: enough for flames and sparks.
pub struct Rng(u64);

impl Default for Rng {
    fn default() -> Self {
        Rng(0x9e37_79b9_7f4a_7c15)
    }
}

impl Rng {
    /// Seeded from the clock: another sequence each time (the default's
    /// is always the same).
    pub fn from_clock() -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos() as u64);
        // Xorshift stays at 0 from 0.
        let mut rng = Rng((nanos ^ 0x9e37_79b9_7f4a_7c15) | 1);
        rng.next();
        rng
    }

    /// The sequence of `seed`, the same each time.
    pub fn of(seed: u64) -> Self {
        let mut rng = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
        rng.next();
        rng.next();
        rng
    }

    /// `items` in a random order (Fisher-Yates).
    pub fn shuffle<T>(&mut self, items: &mut [T]) {
        for i in (1..items.len()).rev() {
            let j = (self.next() % (i as u64 + 1)) as usize;
            items.swap(i, j);
        }
    }

    pub fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    /// A number in 0..1.
    pub fn unit(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }

    /// A number in `from..to`.
    pub fn between(&mut self, from: f32, to: f32) -> f32 {
        from + (to - from) * self.unit()
    }
}

/// From `a` to `b` by `t`, also past either.
pub fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// `t` held within 0..1, leaving 0 and reaching 1 smoothly.
pub fn smoothstep(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// `levels` read at `place` (0: the first, 1: the last), between the two
/// about it.
pub fn level_at(levels: &[f32], place: f32) -> f32 {
    match levels.len() {
        0 => 0.0,
        1 => levels[0],
        n => {
            let f = place.clamp(0.0, 1.0) * (n - 1) as f32;
            let i = (f as usize).min(n - 2);
            let t = f - i as f32;
            levels[i] * (1.0 - t) + levels[i + 1] * t
        }
    }
}

/// A colour added to what is under it (premultiplied with no coverage):
/// light on the display's dark ground.
pub fn glow(colour: egui::Color32, alpha: f32) -> egui::Color32 {
    let c = colour.gamma_multiply(alpha.clamp(0.0, 1.0));
    egui::Color32::from_rgba_premultiplied(c.r(), c.g(), c.b(), 0)
}

/// A line through `points`, `half(i)` of its width either side of point
/// `i`, `colour(i, p)` along its middle: fading to nothing at its sides
/// (`soft`), else solid with an edge of `FEATHER` fading out.
pub fn ribbon(
    mesh: &mut Mesh,
    points: &[Pos2],
    half: impl Fn(usize) -> f32,
    colour: impl Fn(usize, Pos2) -> Color32,
    soft: bool,
) {
    const FEATHER: f32 = 0.7;
    let n = points.len();
    if n < 2 {
        return;
    }
    let across = if soft { 3 } else { 4 };
    let base = mesh.vertices.len() as u32;
    for (i, &p) in points.iter().enumerate() {
        let way = points[(i + 1).min(n - 1)] - points[i.saturating_sub(1)];
        let normal = if way.length() > 1e-3 {
            way.normalized().rot90()
        } else {
            vec2(0.0, 1.0)
        };
        let h = half(i).max(0.05);
        let c = colour(i, p);
        if soft {
            mesh.colored_vertex(p - normal * h, Color32::TRANSPARENT);
            mesh.colored_vertex(p, c);
            mesh.colored_vertex(p + normal * h, Color32::TRANSPARENT);
        } else {
            mesh.colored_vertex(p - normal * (h + FEATHER), Color32::TRANSPARENT);
            mesh.colored_vertex(p - normal * h, c);
            mesh.colored_vertex(p + normal * h, c);
            mesh.colored_vertex(p + normal * (h + FEATHER), Color32::TRANSPARENT);
        }
    }
    for i in 0..n as u32 - 1 {
        let a = base + across * i;
        let b = a + across;
        for k in 0..across - 1 {
            mesh.add_triangle(a + k, a + k + 1, b + k + 1);
            mesh.add_triangle(a + k, b + k + 1, b + k);
        }
    }
}

/// A jagged path from `a` to `b`: its spans halved `depth` times, each
/// middle moved across its span by up to `roughness` of it; within
/// `height`, moved the other way where it would leave it.
pub fn jagged(
    rng: &mut Rng,
    a: Pos2,
    b: Pos2,
    depth: u32,
    roughness: f32,
    height: Option<f32>,
) -> Vec<Pos2> {
    let mut points = vec![a, b];
    for _ in 0..depth {
        let mut next = Vec::with_capacity(points.len() * 2);
        for w in points.windows(2) {
            let (p, q) = (w[0], w[1]);
            let span = q - p;
            let across = vec2(-span.y, span.x);
            let shift = (rng.unit() * 2.0 - 1.0) * roughness;
            let mut middle = p + span / 2.0 + across * shift;
            if let Some(h) = height
                && !(h * 0.03..=h * 0.97).contains(&middle.y)
            {
                middle = p + span / 2.0 - across * shift;
                middle.y = middle.y.clamp(0.0, h.max(0.0));
            }
            next.push(p);
            next.push(middle);
        }
        next.push(b);
        points = next;
    }
    points
}

/// A soft light `half` points above and below a line running to the right:
/// a `ribbon` that wide folds over itself at the line's sharp turns and
/// leaves bright spurs there.
pub fn haze(mesh: &mut Mesh, line: &[Pos2], half: f32, colour: impl Fn(usize, Pos2) -> Color32) {
    let base = mesh.vertices.len() as u32;
    let last = line.len().saturating_sub(1);
    for (i, &p) in line.iter().enumerate() {
        let way = line[(i + 1).min(last)] - line[i.saturating_sub(1)];
        // As thick across a steep piece as across a level one, to a point.
        let tall = half * (way.length() / way.x.max(1e-3)).min(2.0);
        mesh.colored_vertex(p - vec2(0.0, tall), Color32::TRANSPARENT);
        mesh.colored_vertex(p, colour(i, p));
        mesh.colored_vertex(p + vec2(0.0, tall), Color32::TRANSPARENT);
    }
    for i in 0..last as u32 {
        let (a, b) = (base + 3 * i, base + 3 * (i + 1));
        for k in 0..2 {
            mesh.add_triangle(a + k, a + k + 1, b + k + 1);
            mesh.add_triangle(a + k, b + k + 1, b + k);
        }
    }
}

/// A soft light at `centre`, `colour` there fading to nothing at `radii`.
pub fn ellipse(mesh: &mut Mesh, centre: Pos2, radii: Vec2, colour: Color32) {
    const SIDES: u32 = 24;
    if radii.min_elem() < 0.5 || colour == Color32::TRANSPARENT {
        return;
    }
    let base = mesh.vertices.len() as u32;
    mesh.colored_vertex(centre, colour);
    for i in 0..SIDES {
        let a = TAU * i as f32 / SIDES as f32;
        mesh.colored_vertex(
            centre + vec2(a.cos() * radii.x, a.sin() * radii.y),
            Color32::TRANSPARENT,
        );
        mesh.add_triangle(base, base + 1 + i, base + 1 + (i + 1) % SIDES);
    }
}

/// A small round light: an `ellipse` of fewer sides, for the many stars.
pub fn spot(mesh: &mut Mesh, centre: Pos2, radius: f32, colour: Color32) {
    const SIDES: u32 = 8;
    if colour == Color32::TRANSPARENT {
        return;
    }
    let radius = radius.max(0.8);
    let base = mesh.vertices.len() as u32;
    mesh.colored_vertex(centre, colour);
    for i in 0..SIDES {
        let way = Vec2::angled(TAU * i as f32 / SIDES as f32);
        mesh.colored_vertex(centre + way * radius, Color32::TRANSPARENT);
        mesh.add_triangle(base, base + 1 + i, base + 1 + (i + 1) % SIDES);
    }
}

/// A soft ring about `centre`, `radius` to its middle, `colour` there
/// fading to nothing `half` inside and outside it.
pub fn ring(mesh: &mut Mesh, centre: Pos2, radius: f32, half: f32, colour: Color32) {
    const SIDES: u32 = 48;
    if radius < 0.5 || half < 0.1 || colour == Color32::TRANSPARENT {
        return;
    }
    let base = mesh.vertices.len() as u32;
    for i in 0..SIDES {
        let a = TAU * i as f32 / SIDES as f32;
        let way = vec2(a.cos(), a.sin());
        mesh.colored_vertex(centre + way * (radius - half).max(0.0), Color32::TRANSPARENT);
        mesh.colored_vertex(centre + way * radius, colour);
        mesh.colored_vertex(centre + way * (radius + half), Color32::TRANSPARENT);
    }
    for i in 0..SIDES {
        let a = base + 3 * i;
        let b = base + 3 * ((i + 1) % SIDES);
        for k in 0..2 {
            mesh.add_triangle(a + k, a + k + 1, b + k + 1);
            mesh.add_triangle(a + k, b + k + 1, b + k);
        }
    }
}

/// A solid ellipse turned by `angle`, its edge a little soft.
pub fn blob(mesh: &mut Mesh, centre: Pos2, radii: Vec2, angle: f32, colour: Color32) {
    // Enough of them for the edge to look round.
    let sides = (radii.max_elem() * 1.2).clamp(18.0, 72.0) as u32;
    let (along, across) = (Vec2::angled(angle), Vec2::angled(angle).rot90());
    let base = mesh.vertices.len() as u32;
    mesh.colored_vertex(centre, colour);
    for i in 0..sides {
        let (sin, cos) = (TAU * i as f32 / sides as f32).sin_cos();
        let edge = |r: Vec2| centre + along * (cos * r.x) + across * (sin * r.y);
        mesh.colored_vertex(edge(radii), colour);
        mesh.colored_vertex(edge(radii + Vec2::splat(0.7)), Color32::TRANSPARENT);
        let (a, b) = (base + 1 + 2 * i, base + 1 + 2 * ((i + 1) % sides));
        mesh.add_triangle(base, a, b);
        mesh.add_triangle(a, a + 1, b + 1);
        mesh.add_triangle(a, b + 1, b);
    }
}

/// Four corners in turn, each its own colour, blended between.
pub fn quad(mesh: &mut Mesh, corners: [Pos2; 4], colours: [Color32; 4]) {
    let base = mesh.vertices.len() as u32;
    for (p, c) in corners.into_iter().zip(colours) {
        mesh.colored_vertex(p, c);
    }
    mesh.add_triangle(base, base + 1, base + 2);
    mesh.add_triangle(base, base + 2, base + 3);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_between_bands() {
        assert_eq!(level_at(&[], 0.5), 0.0);
        assert_eq!(level_at(&[0.0, 1.0], 0.25), 0.25);
        assert_eq!(level_at(&[0.0, 1.0, 0.0], 1.0), 0.0);
        assert_eq!(level_at(&[0.2, 0.4], 7.0), 0.4);
        let mut rng = Rng::default();
        assert!((0..1000).all(|_| (0.0..1.0).contains(&rng.unit())));
    }
}
