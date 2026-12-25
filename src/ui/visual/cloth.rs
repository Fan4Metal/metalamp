//! Cloth: a sheet of silk stretched in a frame, seen in perspective from
//! above its near edge, which hangs down in folds; the frame's sides lie
//! outside the display. The sheet is a wave equation on a grid (each knot
//! pulled by its four neighbours, damped), so whatever moves it sends waves
//! across that reflect from the frame and pass through one another. Three
//! things move it: the spectrum pushes the near edge (the bass in the
//! middle, the treble at the sides, swelling slowly), so each change of the
//! sound sends a front away from the viewer; a beat drops a stone somewhere
//! on it, a ring of light running out from there with the wave; the treble
//! rains small drops on it.
//!
//! The silk is lit by two lamps, one behind it, whose sheen slides over the
//! waves as they pass, and one of a colour further across; it is lighter
//! where the spectrum is loud over it, and flares on the beat. Sequins are
//! sewn on it, each flashing as the wave under it turns it to the light.
//! The far rows fade. Paused, all stands; stopped, the waves die down and
//! the light goes.
//!
//! While the tempo is sure (`BeatInfo::locked`) the stones drop on the
//! beats of the bar (`BeatInfo::hit`), the light flaring with them, and the
//! near edge swells once a bar of four beats (`BeatInfo::bar`) instead of
//! at `SWELL_HZ`.

use std::f32::consts::TAU;

use egui::{Color32, Mesh, Painter, Rect, pos2};

use super::scene::{Beat, Scene, Sound};
use super::draw::{Rng, glow, level_at, smoothed, spot};
use crate::palette;
use crate::settings::Visual;

/// The bands of the levels fed.
pub const BANDS: usize = 32;
/// The knots across and from the far edge to the near one.
const COLS: usize = 128;
const ROWS: usize = 26;
/// The sheet moves in steps of `STEP_S`, at most `MOST_STEPS` a frame.
const STEP_S: f32 = 1.0 / 120.0;
const MOST_STEPS: usize = 16;
/// Waves run `SPEED` knots a second and die down by `DAMP` a second; a
/// knot goes no further than `LIMIT` either way.
const SPEED: f32 = 30.0;
const DAMP: f32 = 0.7;
const LIMIT: f32 = 3.0;
/// The near edge stands as high as the level at its place (over `FROM`,
/// raised to `POWER`), swelling by `SWELL` at `SWELL_HZ`, and follows it
/// within about `FOLLOW_S`.
const FROM: f32 = 0.3;
const POWER: f32 = 1.5;
const SWELL: f32 = 0.35;
const SWELL_HZ: f32 = 0.6;
const FOLLOW_S: f32 = 0.03;
/// A stone: a blow of `STONE` (at full strength) over `STONE_RADIUS`
/// knots. Rain: up to `RAIN` drops a second as the treble goes from
/// `RAIN_FROM` to full, each a blow of `DROP` over `DROP_RADIUS` knots (on
/// one knot alone it left the grid's own zigzag in the silk).
const STONE: f32 = 50.0;
const STONE_RADIUS: f32 = 2.2;
const RAIN: f32 = 24.0;
const RAIN_FROM: f32 = 0.4;
const DROP: f32 = 11.0;
const DROP_RADIUS: f32 = 1.15;
/// The far edge lies `HORIZON` of the height under the top and the near one
/// `HEM` over the bottom; the rows are at depths from `NEAR` to `FAR`, the
/// near one `SPAN` display widths wide, so that the far one still reaches
/// past the sides; a knot at 1 stands `HEIGHT` of the floor's height over
/// it.
const HORIZON: f32 = 0.08;
const HEM: f32 = 0.09;
const NEAR: f32 = 1.0;
const FAR: f32 = 2.2;
const SPAN: f32 = 2.3;
const HEIGHT: f32 = 0.36;
/// The silk is drawn in `FINE` rows to a knot's, a column every `PITCH`
/// points.
const FINE: usize = 3;
const PITCH: f32 = 4.0;
/// A stone's ring of light runs with its wave, `RING` knots thick, and
/// fades in `RING_S`.
const RING: f32 = 2.6;
const RING_S: f32 = 0.55;
/// The sequins sewn on the sheet.
const SEQUINS: usize = 420;
/// They are laid so many rows after their own.
const SEWN: f32 = 0.8;
/// The light comes in `COME_S` and goes in `GO_S`.
const COME_S: f32 = 0.35;
const GO_S: f32 = 1.6;

/// A stone dropped: where, how strong, how long ago.
struct Stone {
    i: f32,
    j: f32,
    strength: f32,
    age: f32,
}

/// A sequin: where it is sewn, how it is tilted, its size.
struct Sequin {
    i: f32,
    j: f32,
    tilt: [f32; 2],
    size: f32,
}

pub struct Cloth {
    /// The knots' heights and speeds, a row after another from the far
    /// edge.
    u: Vec<f32>,
    v: Vec<f32>,
    levels: Vec<f32>,
    /// The sound heard, in seconds: the swell's clock.
    time: f32,
    /// Steps and drops owed (fractions carried on).
    owed: f32,
    rain: f32,
    /// The beat heard and the tempo (`scene::Beat`), set before each feed.
    pub beat: Beat,
    rng: Rng,
    stones: Vec<Stone>,
    /// From the far edge to the near one.
    sequins: Vec<Sequin>,
    /// Something was heard since the sheet last went.
    shown: bool,
    /// The light on it (0 to 1).
    lit: f32,
}

impl Default for Cloth {
    fn default() -> Self {
        Self::new()
    }
}

impl Cloth {
    pub fn new() -> Cloth {
        Cloth {
            u: vec![0.0; COLS * ROWS],
            v: vec![0.0; COLS * ROWS],
            levels: vec![0.0; BANDS],
            time: 0.0,
            owed: 0.0,
            rain: 0.0,
            beat: Beat::new(),
            rng: Rng::default(),
            stones: Vec::new(),
            sequins: sewn(),
            shown: false,
            lit: 0.0,
        }
    }

    /// Moves on with `heard`: the levels heard now (`BANDS`) and the
    /// seconds of sound heard since the frame before (0: paused, all
    /// stands); `None`: nothing is heard, and the waves die down for `dt`
    /// seconds.
    pub fn feed(&mut self, heard: Option<(&[f32], f32)>, dt: f32) {
        match heard {
            Some((levels, seconds)) => {
                if seconds <= 0.0 {
                    return;
                }
                self.shown = true;
                self.lit = (self.lit + seconds / COME_S).min(1.0);
                self.levels.clear();
                self.levels.extend_from_slice(levels);
                self.run(seconds);
            }
            None if self.shown => {
                self.levels.fill(0.0);
                self.run(dt);
                self.lit -= dt / GO_S;
                if self.lit <= 0.0 {
                    *self = Cloth::new();
                }
            }
            None => {}
        }
    }

    fn run(&mut self, seconds: f32) {
        self.time += seconds;
        self.beat.follow(self.levels.iter().any(|&l| l > 0.0), seconds);
        for stone in &mut self.stones {
            stone.age += seconds;
        }
        self.stones.retain(|s| s.age < 4.0 * RING_S);
        if let Some(strength) = self.beat.struck() {
            let j = self.rng.between(0.3, 0.85) * (ROWS - 1) as f32;
            let i = self.seen(j, 0.75);
            self.blow(i, j, STONE * strength, STONE_RADIUS);
            self.stones.push(Stone { i, j, strength, age: 0.0 });
        }
        let n = self.levels.len();
        let treble = if n > 0 {
            let top = &self.levels[n - n / 3..];
            top.iter().sum::<f32>() / top.len().max(1) as f32
        } else {
            0.0
        };
        self.rain += RAIN * ((treble - RAIN_FROM) / (1.0 - RAIN_FROM)).clamp(0.0, 1.0) * seconds;
        while self.rain >= 1.0 {
            self.rain -= 1.0;
            let j = self.rng.between(0.1, 0.9) * (ROWS - 1) as f32;
            let i = self.seen(j, 0.95);
            self.blow(i, j, DROP, DROP_RADIUS);
        }
        self.owed += seconds / STEP_S;
        let steps = self.owed as usize;
        self.owed -= steps as f32;
        for _ in 0..steps.min(MOST_STEPS) {
            self.step();
        }
    }

    /// A place across row `j` seen in the display, within `share` of it.
    fn seen(&mut self, j: f32, share: f32) -> f32 {
        let half = share * (1.0 / (SPAN * scale(j))).min(0.95);
        (0.5 + 0.5 * self.rng.between(-half, half)) * (COLS - 1) as f32
    }

    /// A blow down at knot (`i`, `j`) of `strength`, spread over `radius`
    /// knots.
    fn blow(&mut self, i: f32, j: f32, strength: f32, radius: f32) {
        let reach = (radius * 2.5).ceil() as isize;
        let (ci, cj) = (i.round() as isize, j.round() as isize);
        for dj in -reach..=reach {
            for di in -reach..=reach {
                let (x, y) = (ci + di, cj + dj);
                if x < 1 || y < 1 || x >= COLS as isize - 1 || y >= ROWS as isize - 1 {
                    continue;
                }
                let d2 = ((x as f32 - i).powi(2) + (y as f32 - j).powi(2)) / (radius * radius);
                self.v[y as usize * COLS + x as usize] -= strength * (-d2).exp();
            }
        }
    }

    /// The near edge's height at knot `i`: the level at its place, the
    /// bass in the middle, the treble at the display's sides, swelling.
    fn edge(&self, i: usize) -> f32 {
        let place = ((i as f32 / (COLS - 1) as f32 * 2.0 - 1.0).abs() * SPAN).min(1.0);
        let level = ((level_at(&self.levels, place) - FROM) / (1.0 - FROM)).clamp(0.0, 1.0);
        let turn = if self.beat.locked() { self.beat.rhythm.bar() } else { SWELL_HZ * self.time };
        let swell = 1.0 + SWELL * (TAU * (turn + place * 1.3)).sin();
        level.powf(POWER) * swell
    }

    fn step(&mut self) {
        let near = (ROWS - 1) * COLS;
        let follow = 1.0 - (-STEP_S / FOLLOW_S).exp();
        for i in 0..COLS {
            let wanted = self.edge(i);
            self.u[near + i] += (wanted - self.u[near + i]) * follow;
        }
        let pull = SPEED * SPEED * STEP_S;
        let damp = 1.0 - DAMP * STEP_S;
        for j in 1..ROWS - 1 {
            for i in 1..COLS - 1 {
                let k = j * COLS + i;
                let u = &self.u;
                let lap = u[k - 1] + u[k + 1] + u[k - COLS] + u[k + COLS] - 4.0 * u[k];
                self.v[k] = (self.v[k] + pull * lap) * damp;
            }
        }
        for j in 1..ROWS - 1 {
            for i in 1..COLS - 1 {
                let k = j * COLS + i;
                self.u[k] = (self.u[k] + self.v[k] * STEP_S).clamp(-LIMIT, LIMIT);
            }
        }
    }

    /// Something still shows: keep repainting.
    pub fn active(&self) -> bool {
        self.shown
    }

    /// The heights along the row `j` (between knots' rows, smoothly), and how
    /// they change from row to row there.
    fn row(&self, j: f32) -> (Vec<f32>, Vec<f32>) {
        let at = (j as usize).min(ROWS - 2);
        let (w, d) = spline(j - at as f32);
        let rows = [at.saturating_sub(1), at, at + 1, (at + 2).min(ROWS - 1)];
        (0..COLS)
            .map(|i| {
                let u = rows.map(|r| self.u[r * COLS + i]);
                (dot(u, w), dot(u, d))
            })
            .unzip()
    }

    /// The height of the silk at knot (`i`, `j`).
    fn height(&self, i: f32, j: f32) -> f32 {
        let (row, _) = self.row(j);
        let at = (i as usize).min(COLS - 2);
        let near = [at.saturating_sub(1), at, at + 1, (at + 2).min(COLS - 1)];
        dot(near.map(|k| row[k]), spline(i - at as f32).0)
    }

    /// The light of the stones' rings at knot (`i`, `j`).
    fn rings(&self, i: f32, j: f32) -> f32 {
        self.stones
            .iter()
            .map(|s| {
                let r = ((i - s.i).powi(2) + (j - s.j).powi(2)).sqrt();
                let d = (r - SPEED * s.age) / RING;
                if d.abs() > 2.5 { 0.0 } else { s.strength * (-s.age / RING_S - d * d).exp() }
            })
            .sum::<f32>()
            .min(1.0)
    }

    /// The sheet from the far row to the near one, each strip hiding what is
    /// behind it, the sequins among them; then the near edge hanging down.
    pub fn paint(&self, painter: &Painter, rect: Rect) {
        if !self.shown || rect.width() < 16.0 || rect.height() < 16.0 {
            return;
        }
        let painter = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
        let silk = Silk::new(self, rect);
        let (w, h) = (rect.width(), rect.height());
        let top = rect.top() + h * HORIZON;
        let floor = h * (1.0 - HORIZON - HEM);
        let half = w * SPAN / 2.0;
        let far = scale(0.0);
        let columns = (w / PITCH).ceil() as usize;
        let rows = (ROWS - 1) * FINE;
        // How many knots' widths a knot at 1 stands high.
        let steep = HEIGHT * floor / (2.0 * half / (COLS - 1) as f32);

        let mut mesh = Mesh::default();
        let mut sequins = self.sequins.iter().peekable();
        let across = (columns + 1) as u32;
        let mut hem = Vec::new();
        // Where the row before begins in the mesh.
        let mut before = 0;
        for r in 0..=rows {
            let j = r as f32 / FINE as f32;
            let s = scale(j);
            let nearness = (s - far) / (1.0 - far);
            let base = top + floor * nearness;
            let fog = (1.15 * nearness.powf(0.55)).min(1.0);
            let (heights, slopes) = self.row(j);
            let knot = |x: f32| (((x - rect.center().x) / (half * s)) * 0.5 + 0.5) * (COLS - 1) as f32;
            let read = |i: f32| {
                let i = i.clamp(0.0, (COLS - 1) as f32);
                let at = (i as usize).min(COLS - 2);
                let (value, slope) = spline(i - at as f32);
                let near = [at.saturating_sub(1), at, at + 1, (at + 2).min(COLS - 1)];
                let u = near.map(|k| heights[k]);
                let down = dot(near.map(|k| slopes[k]), value);
                (dot(u, value), normal(dot(u, slope) * steep, down * steep))
            };
            let first = mesh.vertices.len() as u32;
            for c in 0..=columns {
                let x = rect.left() + w * c as f32 / columns as f32;
                let i = knot(x);
                let (u, n) = read(i);
                let y = base - u * HEIGHT * floor * s;
                let colour = silk.shade(c, n, self.rings(i, j), fog);
                mesh.colored_vertex(pos2(x, y), colour);
                if r == rows {
                    hem.push((pos2(x, y), u, colour));
                }
            }
            let back = std::mem::replace(&mut before, first);
            if r == 0 {
                continue;
            }
            for c in 0..across - 1 {
                let (a, b) = (back + c, first + c);
                // Cut along the sheen, not across it, which would show as teeth.
                let light = |v: u32| {
                    let c = mesh.vertices[v as usize].color;
                    c.r() as i32 + c.g() as i32 + c.b() as i32
                };
                if (light(a + 1) - light(b)).abs() <= (light(a) - light(b + 1)).abs() {
                    mesh.add_triangle(a, b, a + 1);
                    mesh.add_triangle(a + 1, b, b + 1);
                } else {
                    mesh.add_triangle(a, b, b + 1);
                    mesh.add_triangle(a, b + 1, a + 1);
                }
            }
            // The sequins a little behind the strip just laid, so that the next
            // ones do not cut them, unless it stands before them.
            while let Some(q) = sequins.next_if(|q| q.j + SEWN <= j) {
                let s = scale(q.j);
                let x = rect.center().x + (q.i / (COLS - 1) as f32 * 2.0 - 1.0) * half * s;
                if !rect.x_range().contains(x) {
                    continue;
                }
                let (_, n) = read(q.i);
                let light = silk.flash(n, q.tilt) * fog;
                if light > 0.03 {
                    let u = self.height(q.i, q.j);
                    let y = top + floor * (s - far) / (1.0 - far) - u * HEIGHT * floor * s;
                    let c = ((x - rect.left()) / w * columns as f32) as u32;
                    if mesh.vertices[(first + c) as usize].pos.y < y {
                        continue;
                    }
                    let at = pos2(x, y);
                    let place = ((x - rect.center().x) / (0.5 * w)).abs();
                    let c = glow(silk.colours.peak(place), light, silk.dark);
                    spot(&mut mesh, at, q.size * s * (0.7 + 0.8 * light), c);
                }
            }
        }
        // The near edge hangs over the frame in folds that sway with it.
        let first = mesh.vertices.len() as u32;
        for (c, &(at, u, colour)) in hem.iter().enumerate() {
            let p = at.x - rect.center().x;
            let fold = (p * 0.12 + 2.6 * (p * 0.019).sin() + 1.7 * (p * 0.043).cos() + 2.2 * u).sin();
            let light = 0.55 + 0.28 * fold + 0.17 * (p * 0.29 + 2.0 * (p * 0.031).sin() - 1.5 * u).sin();
            let place = (p / (0.5 * w)).abs();
            let hung = silk.cloth(silk.colours.at(0.8, place), 0.08 + 0.5 * light * silk.lamps[c]);
            let deep = silk.cloth(silk.colours.at(0.8, place), 0.05 + 0.22 * light);
            mesh.colored_vertex(at, colour.lerp_to_gamma(silk.colours.peak(place), 0.25 * silk.lit));
            mesh.colored_vertex(at + egui::vec2(0.0, 2.0), hung);
            mesh.colored_vertex(pos2(at.x, rect.bottom() + 1.0), deep);
            if c > 0 {
                let b = first + 3 * c as u32;
                for k in 0..2 {
                    mesh.add_triangle(b - 3 + k, b + k, b - 2 + k);
                    mesh.add_triangle(b - 2 + k, b + k, b + 1 + k);
                }
            }
        }
        painter.add(mesh);
    }
}

/// The silk's light and colours at a frame.
struct Silk {
    colours: palette::VisualPalette,
    dark: bool,
    ground: Color32,
    /// The colour of each column, that of the second lamp on it, its sheen's,
    /// and the light of the spectrum there.
    dyes: Vec<[Color32; 3]>,
    lamps: Vec<f32>,
    /// Half way between each lamp and the eye.
    half: [[f32; 3]; 2],
    lamp: [f32; 3],
    lit: f32,
}

impl Silk {
    fn new(cloth: &Cloth, rect: Rect) -> Silk {
        let colours = palette::visual_for(Visual::Cloth);
        let columns = (rect.width() / PITCH).ceil() as usize;
        let kick = cloth.beat.kick();
        let place = |c: usize| (2.0 * c as f32 / columns as f32 - 1.0).abs();
        let eye = [0.0, 0.62, 0.78];
        // The lamps wander, so the sheen moves on still silk as well.
        let t = cloth.time;
        let lamp = unit([-0.55 + 0.35 * (0.23 * t).sin(), 0.8, -0.5]);
        let other = unit([0.8 + 0.2 * (0.31 * t).cos(), 0.55, 0.1]);
        let between = |l: [f32; 3]| unit([l[0] + eye[0], l[1] + eye[1], l[2] + eye[2]]);
        Silk {
            colours,
            dark: colours.is_dark(),
            ground: palette::list_bg(),
            dyes: (0..=columns)
                .map(|c| {
                    let p = place(c);
                    let sheen = if colours.is_dark() { colours.peak(p) } else { Color32::WHITE };
                    [colours.at(1.0, p), colours.at(1.0, (p + 0.4).min(1.0)), sheen]
                })
                .collect(),
            lamps: (0..=columns)
                .map(|c| {
                    let level = ((level_at(&cloth.levels, place(c)) - FROM) / (1.0 - FROM)).max(0.0);
                    0.5 + 0.6 * level + 0.35 * kick
                })
                .collect(),
            half: [between(lamp), between(other)],
            lamp,
            lit: smooth(cloth.lit),
        }
    }

    /// The cloth dyed `dye` in the light `light`, as it comes or goes: from
    /// the dark up on a dark ground, in shadows of the dye on a light one.
    fn cloth(&self, dye: Color32, light: f32) -> Color32 {
        let c = if self.dark {
            Color32::BLACK.lerp_to_gamma(dye, light.min(1.0))
        } else {
            dye.lerp_to_gamma(Color32::WHITE, (0.12 + 0.95 * light).min(1.0))
        };
        self.ground.lerp_to_gamma(c, self.lit)
    }

    /// The colour of the silk in column `c`, facing `n`, a stone's ring of
    /// light on it and so much of it seen through the haze.
    fn shade(&self, c: usize, n: [f32; 3], ring: f32, fog: f32) -> Color32 {
        let [dye, second, sheen] = self.dyes[c];
        let lamp = self.lamps[c];
        let facing = |v: [f32; 3]| dot3(n, v).max(0.0);
        let (a, b) = (facing(self.half[0]), facing(self.half[1]));
        let broad = a.powi(6);
        let light = 0.05 + (0.1 * facing(self.lamp) + 0.8 * broad * a * a) * lamp + 0.45 * ring;
        let mut colour = self.cloth(dye, light);
        colour = colour.lerp_to_gamma(second, (0.5 * b.powi(9) * lamp).min(1.0) * self.lit);
        let gloss = (0.6 * a.powi(90) * lamp + 0.4 * ring * broad).min(1.0);
        colour = colour.lerp_to_gamma(sheen, gloss * self.lit);
        self.ground.lerp_to_gamma(colour, fog)
    }

    /// How brightly a sequin tilted by `tilt` flashes on silk facing `n`.
    fn flash(&self, n: [f32; 3], tilt: [f32; 2]) -> f32 {
        let n = unit([n[0] + tilt[0], n[1], n[2] + tilt[1]]);
        dot3(n, self.half[0]).max(0.0).powi(90) * self.lit
    }
}

/// The scale of the row `j`, 1 at the near edge.
fn scale(j: f32) -> f32 {
    NEAR / (NEAR + (FAR - NEAR) * (1.0 - j / (ROWS - 1) as f32))
}

/// The sequins, the same at every start, from the far edge to the near one.
fn sewn() -> Vec<Sequin> {
    let mut rng = Rng::default();
    let mut sequins: Vec<Sequin> = (0..SEQUINS)
        .map(|_| Sequin {
            i: rng.between(0.0, (COLS - 1) as f32),
            j: rng.between(1.0, (ROWS - 1) as f32),
            tilt: [rng.between(-0.5, 0.5), rng.between(-0.5, 0.5)],
            size: rng.between(1.4, 2.6),
        })
        .collect();
    sequins.sort_by(|a, b| a.j.total_cmp(&b.j));
    sequins
}

/// The shares of four points in the smooth line through the middle two, `t`
/// of the way between those, and in its slope there: a B-spline, which goes
/// near the points, not through them, and so smooths the grid's own ripple
/// of a knot away.
fn spline(t: f32) -> ([f32; 4], [f32; 4]) {
    let (t2, t3) = (t * t, t * t * t);
    (
        [
            (1.0 - t).powi(3) / 6.0,
            (3.0 * t3 - 6.0 * t2 + 4.0) / 6.0,
            (-3.0 * t3 + 3.0 * t2 + 3.0 * t + 1.0) / 6.0,
            t3 / 6.0,
        ],
        [
            -0.5 * (1.0 - t).powi(2),
            1.5 * t2 - 2.0 * t,
            -1.5 * t2 + t + 0.5,
            0.5 * t2,
        ],
    )
}

fn dot(a: [f32; 4], b: [f32; 4]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2] + a[3] * b[3]
}

fn dot3(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn unit(v: [f32; 3]) -> [f32; 3] {
    let long = dot3(v, v).sqrt().max(1e-6);
    v.map(|x| x / long)
}

/// The way the silk faces where it rises by `right` to the right and `near`
/// towards the viewer (right, up, towards the viewer).
fn normal(right: f32, near: f32) -> [f32; 3] {
    unit([-right, 1.0, -near])
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

impl Scene for Cloth {
    fn hear(&mut self, sound: &Sound, size: egui::Vec2) {
        let _ = size;
        self.beat.hear(sound);
        let levels = sound.levels_heard(BANDS).map(|(l, t)| (smoothed(&l), t));
        let heard = levels.as_ref().map(|(l, seconds)| (l.as_slice(), *seconds));
        self.feed(heard, sound.clock.dt);
    }

    fn paint(&mut self, painter: &Painter, rect: Rect) {
        Cloth::paint(self, painter, rect);
    }

    fn active(&self) -> bool {
        Cloth::active(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::analysis::BeatInfo;

    fn most(c: &Cloth) -> f32 {
        c.u.iter().fold(0.0f32, |m, u| m.max(u.abs()))
    }

    #[test]
    fn a_stone_sends_rings_that_die_down() {
        let mut c = Cloth::new();
        c.shown = true;
        c.lit = 1.0;
        c.blow(36.0, 13.0, STONE, STONE_RADIUS);
        for _ in 0..30 {
            c.feed(Some((&[0.0; BANDS], 1.0 / 60.0)), 1.0 / 60.0);
        }
        // Half a second: the ring has gone out and left the middle.
        let at = |c: &Cloth, i: usize, j: usize| c.u[j * COLS + i];
        assert!(most(&c) > 0.15, "{}", most(&c));
        assert!(at(&c, 36 + 12, 13).abs() > 0.01 || at(&c, 36 - 12, 13).abs() > 0.01);
        // Stopped: it dies down and goes.
        for _ in 0..2000 {
            c.feed(None, 0.05);
        }
        assert!(!c.active());
    }

    #[test]
    fn a_stones_light_runs_with_its_wave_and_the_sheet_goes_dark() {
        let mut c = Cloth::new();
        let quiet = [0.0; BANDS];
        c.beat.pulse = crate::audio::analysis::Pulse::beat(0.9);
        c.feed(Some((&quiet, 0.02)), 0.02);
        c.beat.pulse = crate::audio::analysis::Pulse::default();
        assert_eq!(c.stones.len(), 1);
        let (i, j) = (c.stones[0].i, c.stones[0].j);
        // Where it fell, in the display.
        assert!(((i / (COLS - 1) as f32 * 2.0 - 1.0) * SPAN * scale(j)).abs() < 1.0, "{i} {j}");
        assert!(c.rings(i, j) > 0.7);
        for _ in 0..15 {
            c.feed(Some((&quiet, 0.02)), 0.02);
        }
        let out = SPEED * 0.3;
        assert!(c.rings(i + out, j) > 0.3 && c.rings(i, j) < 0.01);
        assert_eq!(c.lit, 0.32 / COME_S);
        for _ in 0..200 {
            c.feed(Some((&quiet, 0.02)), 0.02);
        }
        assert!(c.stones.is_empty());
        // Stopped, the light goes in a while, and the sheet with it.
        c.feed(None, 0.5 * GO_S);
        assert!(c.active() && (c.lit - 0.5).abs() < 0.01, "{}", c.lit);
        c.feed(None, 0.6 * GO_S);
        assert!(!c.active());
    }

    #[test]
    fn the_silk_lies_smoothly_between_the_knots() {
        for t in [0.0, 0.3, 0.8, 1.0] {
            let (w, d) = spline(t);
            assert!((w.iter().sum::<f32>() - 1.0).abs() < 1e-5);
            // Along an even slope: the slope.
            assert!((dot([0.0, 1.0, 2.0, 3.0], d) - 1.0).abs() < 1e-5);
            assert!((dot([0.0, 1.0, 2.0, 3.0], w) - 1.0 - t).abs() < 1e-5);
        }
        // Flat silk looks up; the far row still reaches past the sides.
        assert_eq!(normal(0.0, 0.0), [0.0, 1.0, 0.0]);
        assert!(SPAN * scale(0.0) > 1.0);
    }

    #[test]
    fn the_near_edge_stands_with_the_bass_in_the_middle() {
        let mut c = Cloth::new();
        let mut levels = vec![0.2; BANDS];
        levels[..4].fill(1.0);
        for _ in 0..30 {
            c.feed(Some((&levels, 0.02)), 0.02);
        }
        let near = (ROWS - 1) * COLS;
        assert!(c.u[near + COLS / 2] > 0.5, "{}", c.u[near + COLS / 2]);
        assert!(c.u[near] < 0.05);
        // Paused: all stands.
        let before = c.u.clone();
        c.feed(Some((&levels, 0.0)), 0.5);
        assert_eq!(c.u, before);
    }

    #[test]
    fn the_stones_and_the_swell_keep_to_the_beats_of_the_bar() {
        let mut c = Cloth::new();
        let levels = [0.7; BANDS];
        let mut swells = Vec::new();
        // A beat every 25 frames (120 a minute), the phase running between.
        for frame in 0..200usize {
            let struck = frame % 25 == 0;
            let rhythm = BeatInfo {
                bpm: 120.0,
                locked: true,
                phase: (frame % 25) as f32 / 25.0,
                count: (frame / 25) as u32,
                struck,
                hit: struck.then_some(0.9),
                ..BeatInfo::default()
            };
            c.beat.rhythm = rhythm;
            let v = c.v.clone();
            c.feed(Some((&levels, 0.02)), 0.02);
            // A stone only on a beat: a blow far greater than a step's
            // once the near edge has risen.
            let blow = c.v.iter().zip(&v).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
            if frame >= 25 {
                assert_eq!(blow > 30.0, struck, "{frame}: {blow}");
            }
            if struck {
                assert!(c.beat.kick() >= 0.9);
            }
            swells.push(c.edge(COLS / 2));
        }
        // The middle of the near edge swells once a bar of four beats.
        let bar = |b: usize| &swells[b * 100..(b + 1) * 100];
        let top = |s: &[f32]| s.iter().enumerate().fold((0, 0.0), |m, (i, &v)| if v > m.1 { (i, v) } else { m }).0;
        assert_eq!(top(bar(0)), top(bar(1)));
        let (lo, hi) = bar(0).iter().fold((f32::MAX, 0.0f32), |(l, h), &v| (l.min(v), h.max(v)));
        assert!(hi > lo * 1.5, "{lo} {hi}");
    }

    #[test]
    fn loud_music_keeps_it_within_bounds() {
        let mut c = Cloth::new();
        let mut rng = Rng::default();
        for k in 0..3000 {
            // Beats every half second, noise between.
            let mut levels: Vec<f32> = (0..BANDS).map(|_| rng.between(0.4, 0.95)).collect();
            if k % 25 == 0 {
                levels[..6].fill(1.0);
            } else {
                levels[..6].fill(0.4);
            }
            c.feed(Some((&levels, 0.02)), 0.02);
            assert!(c.u.iter().chain(&c.v).all(|x| x.is_finite()));
        }
        assert!(most(&c) < LIMIT, "{}", most(&c));
        assert!(most(&c) > 0.1);
    }
}
