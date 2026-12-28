//! The statistics' pictures made of covers: the slanted wall behind the
//! headline (`hero`), the albums by year stacked of their covers
//! (`years`), the shelf of albums not heard yet (`shelf`) and the lists of
//! tracks and artists with their covers (`list`).

use crate::ui::font;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::PathBuf;

use egui::epaint::RectShape;
use egui::{
    Align2, Color32, CornerRadius, CursorIcon, FontId, Id, Mesh, Pos2, Rect, Sense, Stroke, Ui,
    Vec2, pos2, vec2,
};

use super::atlas::{Atlas, side_for};
use super::charts::{hover_band, tip};
use super::{Cx, Go, albums, plays, tracks};
use crate::library::covers::Covers;
use crate::library::summary::Summary;
use crate::library::{Album, AlbumId, Library};
use crate::palette;
use crate::ui::elided;

/// The covers on the wall behind the headline at most.
const HERO_COVERS: usize = 90;
/// A cover's side on that wall and the gap between two, in points.
const HERO_CELL: f32 = 74.0;
const HERO_GAP: f32 = 6.0;
/// How far the wall leans, in radians.
const HERO_LEAN: f32 = -0.17;
/// The years' covers: the tallest pile, the largest cover, and the
/// smallest worth drawing (columns are drawn then).
const YEARS_ROOM: f32 = 430.0;
const YEARS_LARGEST: f32 = 40.0;
const YEARS_LEAST: f32 = 7.0;
/// Over the piles (their counts) and under them (the years).
const YEARS_TOP: f32 = 16.0;
const YEARS_FOOT: f32 = 20.0;
/// The shelf's covers: about this wide, this far apart, and the room for
/// the titles under them.
const SHELF_COVER: f32 = 108.0;
const SHELF_GAP: f32 = 14.0;
const SHELF_TEXT: f32 = 38.0;
/// A row of a list with covers, and its cover.
pub const LIST_ROW: f32 = 37.0;
const LIST_COVER: f32 = 29.0;

/// The pictures the window holds while it is open.
#[derive(Default)]
pub struct Pictures {
    /// Of the library they were made for.
    generation: Option<u64>,
    /// Where the thumbnails are kept.
    pub(super) dir: Option<PathBuf>,
    hero: Vec<AlbumId>,
    /// The albums in the shelf's order, and the times it was shuffled.
    order: Vec<AlbumId>,
    pub shuffled: u64,
    ordered: Option<u64>,
    hero_covers: Option<Atlas>,
    year_covers: Option<Atlas>,
    list_covers: Option<Atlas>,
    shelf_covers: Option<Atlas>,
    pub(super) month_covers: Option<Atlas>,
    pub(super) best_covers: Option<Atlas>,
}

impl Pictures {
    /// None yet; the thumbnails are kept in `dir`.
    pub fn new(dir: Option<PathBuf>) -> Pictures {
        Pictures {
            dir,
            ..Pictures::default()
        }
    }

    /// Made for `library` anew when it is another one; `day` changes the
    /// shelf's order.
    pub fn follow(&mut self, library: &Library, s: &Summary, day: u64) {
        if self.generation != Some(library.generation) {
            *self = Pictures {
                generation: Some(library.generation),
                dir: self.dir.take(),
                shuffled: self.shuffled,
                ..Pictures::default()
            };
            self.hero = hero_albums(library, s);
        }
        if self.ordered != Some(self.shuffled) {
            self.ordered = Some(self.shuffled);
            let seed = (day, self.shuffled);
            self.order = (0..library.albums.len() as AlbumId).collect();
            self.order
                .sort_by_cached_key(|&a| scattered(&library.albums[a as usize], seed));
        }
    }

    /// Whether every cover asked for has been read (tests).
    #[cfg(test)]
    pub fn ready(&self) -> bool {
        [
            &self.hero_covers,
            &self.year_covers,
            &self.list_covers,
            &self.shelf_covers,
            &self.month_covers,
            &self.best_covers,
        ]
        .into_iter()
        .flatten()
        .all(Atlas::ready)
    }
}

/// A number that puts albums in an order without one.
fn scattered(album: &Album, seed: impl Hash) -> u64 {
    let mut h = DefaultHasher::new();
    (seed, &album.key).hash(&mut h);
    h.finish()
}

/// The albums on the wall: those heard most, then others, mixed.
fn hero_albums(library: &Library, s: &Summary) -> Vec<AlbumId> {
    let mut all: Vec<AlbumId> = (0..library.albums.len() as AlbumId).collect();
    let mixed = |a: &AlbumId| scattered(&library.albums[*a as usize], 0u8);
    all.sort_by_cached_key(|a| (std::cmp::Reverse(s.album_plays[*a as usize]), mixed(a)));
    all.truncate(HERO_COVERS);
    all.sort_by_cached_key(mixed);
    all
}

/// The atlas in `slot` for `albums` at `side` pixels, made when it is not
/// for them, with what was read since.
pub(super) fn held<'a>(
    slot: &'a mut Option<Atlas>,
    ui: &Ui,
    (library, covers, dir): (&Library, &Covers, &Option<PathBuf>),
    wanted: &[AlbumId],
    side: usize,
) -> &'a Atlas {
    let ctx = ui.ctx();
    if slot
        .as_ref()
        .is_none_or(|a| a.side != side || a.albums != wanted)
    {
        // The old one goes first: its threads stop.
        *slot = None;
    }
    let atlas = slot.get_or_insert_with(|| {
        Atlas::new(ctx, library, covers, dir.clone(), wanted.to_vec(), side)
    });
    atlas.poll(ctx.input(|i| i.time));
    atlas
}

/// The ground of a cover not there (yet).
pub(super) fn blank() -> Color32 {
    palette::card_bg().lerp_to_gamma(palette::text_weak(), 0.16)
}

/// `rect` on the screen's pixels.
fn snapped(ui: &Ui, rect: Rect) -> Rect {
    let ppp = ui.ctx().pixels_per_point();
    let on = |p: Pos2| pos2((p.x * ppp).round() / ppp, (p.y * ppp).round() / ppp);
    Rect::from_min_max(on(rect.min), on(rect.max))
}

/// The cover of `album` with round corners, or its place.
pub(super) fn cover(ui: &Ui, atlas: &Atlas, album: AlbumId, rect: Rect, radius: f32) {
    let rect = snapped(ui, rect);
    let found = atlas.cover(ui.ctx(), album);
    if found.is_none_or(|(_, t)| t < 1.0) {
        ui.painter().rect_filled(rect, radius, blank());
    }
    if let Some((uv, t)) = found {
        let tint = Color32::WHITE.gamma_multiply(t);
        ui.painter()
            .add(RectShape::filled(rect, radius, tint).with_texture(atlas.id(), uv));
    }
}

/// The titles of an album: its own and its artist's.
fn titles(album: &Album) -> (String, String) {
    let or = |text: &str, unknown: &str| {
        if text.trim().is_empty() {
            unknown.to_owned()
        } else {
            text.trim().to_owned()
        }
    };
    (
        or(&album.title, tr!("Unknown album", "Неизвестный альбом")),
        or(&album.artist, crate::library::unknown_artist()),
    )
}

/// A cover in an atlas: its texture and where it is there.
type Small = (egui::TextureId, Rect);

/// The tip of an album: its cover large (until it is read, the `small` one
/// drawn that large), its titles, year, tracks, plays.
pub(super) fn album_tip(ui: &mut Ui, cx: &mut Cx<'_>, album: AlbumId, small: Option<Small>) {
    let a = &cx.library.albums[album as usize];
    let (title, artist) = titles(a);
    let side = Vec2::splat(170.0);
    ui.set_max_width(side.x);
    match cx.covers.get(ui.ctx(), cx.library, a) {
        Some(texture) => {
            let size = texture.size_vec2();
            let size = size * (side.x / size.x.max(size.y).max(1.0));
            let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
            let uv = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
            ui.painter()
                .add(RectShape::filled(rect, 4.0, Color32::WHITE).with_texture(texture.id(), uv));
        }
        None => {
            let (rect, _) = ui.allocate_exact_size(side, Sense::hover());
            match small {
                Some((id, uv)) => {
                    ui.painter()
                        .add(RectShape::filled(rect, 4.0, Color32::WHITE).with_texture(id, uv));
                }
                None => crate::ui::no_cover(ui.painter(), rect, 4.0),
            }
        }
    }
    ui.label(egui::RichText::new(title).color(palette::text_bright()));
    ui.label(if a.year > 0 {
        format!("{artist} · {}", a.year)
    } else {
        artist
    });
    let n = cx.s.album_plays[album as usize];
    let heard = if n > 0 {
        plays(n)
    } else {
        tr!("not heard", "не прослушан").to_owned()
    };
    ui.label(
        egui::RichText::new(format!("{} · {heard}", tracks(a.tracks.len() as u64)))
            .color(palette::text_weak()),
    );
}

/// What the headline says.
pub struct Headline {
    /// Over the length, the length, and under it.
    pub over: String,
    pub length: String,
    pub under: String,
    /// The library's numbers, each over its word.
    pub numbers: Vec<(String, String)>,
}

/// The headline: how much music there is, over a slanted wall of the
/// covers heard most that comes out of the card's ground to the right.
pub fn hero(ui: &Ui, cx: &mut Cx<'_>, rect: Rect, text: &Headline) {
    let ground = palette::card_bg();
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    painter.rect_filled(rect, 0.0, ground);

    let side = side_for(HERO_CELL * ui.ctx().pixels_per_point());
    let p = &mut *cx.pictures;
    let atlas = held(
        &mut p.hero_covers,
        ui,
        (cx.library, cx.covers, &p.dir),
        &p.hero,
        side,
    );
    if !p.hero.is_empty() {
        let mut mesh = atlas.mesh();
        let along = Vec2::angled(HERO_LEAN);
        let down = vec2(-along.y, along.x);
        let centre = pos2(rect.right() - rect.width() * 0.3, rect.center().y);
        let step = HERO_CELL + HERO_GAP;
        let half = (HERO_CELL / 2.0) * (along + down);
        let reach = half.abs().max(vec2(half.y.abs(), half.x.abs())) * 1.2;
        let seen = Rect::from_min_max(
            pos2(rect.left() + rect.width() * 0.3, rect.top()),
            rect.max,
        )
        .expand2(reach);
        let columns = (rect.width() / step) as i32 + 2;
        let rows = (rect.height() / step) as i32 + 4;
        let mut n = 0;
        for i in -columns..=columns {
            // Every other column half a cover lower, as bricks.
            let lower = if i.rem_euclid(2) == 0 { 0.0 } else { 0.5 };
            for j in -rows..=rows {
                let at = centre
                    + along * (i as f32 * step)
                    + down * ((j as f32 + lower) * step);
                if !seen.contains(at) {
                    continue;
                }
                let album = p.hero[n % p.hero.len()];
                n += 1;
                if let Some((uv, t)) = atlas.cover(ui.ctx(), album) {
                    let tint = Color32::WHITE.gamma_multiply(t);
                    let feather = 1.0 / ui.ctx().pixels_per_point();
                    slanted(&mut mesh, at, (along, down), HERO_CELL / 2.0, uv, tint, feather);
                }
            }
        }
        painter.add(mesh);
    }

    let left = rect.left() + 26.0;
    let room = rect.width() - 52.0;
    let large = (room / 13.0).clamp(24.0, 42.0);
    let words = painter
        .layout_no_wrap(
            text.length.clone(),
            FontId::proportional(large),
            Color32::WHITE,
        )
        .size()
        .x;
    // The ground over it: whole under the text, thinner to the right.
    let from = ((words + 26.0) / rect.width()).clamp(0.46, 0.8);
    const STEPS: u32 = 40;
    let mut veil = Mesh::default();
    for k in 0..=STEPS {
        let t = k as f32 / STEPS as f32;
        let x = egui::lerp(rect.x_range(), t);
        let clear = ((t - from) / (0.88 - from).max(0.2)).clamp(0.0, 1.0);
        let clear = clear * clear * (3.0 - 2.0 * clear);
        let c = ground.gamma_multiply(1.0 - 0.86 * clear);
        veil.colored_vertex(pos2(x, rect.top()), c);
        veil.colored_vertex(pos2(x, rect.bottom()), c);
        if k > 0 {
            let j = 2 * k;
            veil.add_triangle(j - 2, j - 1, j);
            veil.add_triangle(j - 1, j + 1, j);
        }
    }
    painter.add(veil);
    round_corners(&painter, rect, 12.0, palette::panel_bg());

    let line = |y: f32, text: &str, size: f32, colour: Color32| {
        let g = elided(
            &painter,
            text.to_owned(),
            FontId::proportional(size),
            colour,
            room,
        );
        painter.galley(pos2(left, y), g, colour);
    };
    line(rect.top() + 22.0, &text.over, 13.0, palette::text_weak());
    line(rect.top() + 38.0, &text.length, large, palette::text_bright());
    line(
        rect.top() + 42.0 + large * 1.2,
        &text.under,
        13.0,
        palette::text_weak(),
    );
    let n = text.numbers.len().max(1) as f32;
    let step = (room / n).min(116.0);
    for (i, (value, name)) in text.numbers.iter().enumerate() {
        let at = |y: f32, text: &str, size: f32, colour: Color32| {
            let g = elided(
                &painter,
                text.to_owned(),
                FontId::proportional(size),
                colour,
                step - 8.0,
            );
            painter.galley(pos2(left + i as f32 * step, y), g, colour);
        };
        at(rect.bottom() - 62.0, value, 20.0, palette::text_bright());
        at(rect.bottom() - 36.0, name, 12.0, palette::text_weak());
    }
}

/// A square cover turned to `along` and `down` about `at`, its edges
/// feathered over a pixel (a mesh is drawn as it is).
fn slanted(
    mesh: &mut Mesh,
    at: Pos2,
    (along, down): (Vec2, Vec2),
    half: f32,
    uv: Rect,
    tint: Color32,
    feather: f32,
) {
    let base = mesh.vertices.len() as u32;
    for (r, colour) in [(half - feather, tint), (half, Color32::TRANSPARENT)] {
        for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            mesh.vertices.push(egui::epaint::Vertex {
                pos: at + along * (x * r) + down * (y * r),
                uv: uv.lerp_inside(vec2((x + 1.0) / 2.0, (y + 1.0) / 2.0)),
                color: colour,
            });
        }
    }
    mesh.add_triangle(base, base + 1, base + 2);
    mesh.add_triangle(base, base + 2, base + 3);
    for k in 0..4 {
        let next = (k + 1) % 4;
        mesh.add_triangle(base + k, base + next, base + 4 + k);
        mesh.add_triangle(base + next, base + 4 + next, base + 4 + k);
    }
}

/// The corners of `rect` covered with the `ground` round it: what is
/// painted in it may be cut only straight.
fn round_corners(painter: &egui::Painter, rect: Rect, radius: f32, ground: Color32) {
    const STEPS: usize = 10;
    let feather = 0.5 / painter.pixels_per_point();
    for (corner, sx, sy) in [
        (rect.left_top(), 1.0, 1.0),
        (rect.right_top(), -1.0, 1.0),
        (rect.right_bottom(), -1.0, -1.0),
        (rect.left_bottom(), 1.0, -1.0),
    ] {
        let centre = corner + vec2(sx * radius, sy * radius);
        let mut mesh = Mesh::default();
        mesh.colored_vertex(corner, ground);
        for k in 0..=STEPS {
            let a = k as f32 / STEPS as f32 * std::f32::consts::FRAC_PI_2;
            let way = vec2(-sx * a.cos(), -sy * a.sin());
            mesh.colored_vertex(centre + way * (radius + feather), ground);
            mesh.colored_vertex(centre + way * (radius - feather), Color32::TRANSPARENT);
            if k > 0 {
                let j = 1 + 2 * k as u32;
                mesh.add_triangle(0, j - 2, j);
                mesh.add_triangle(j - 2, j - 1, j);
                mesh.add_triangle(j - 1, j + 1, j);
            }
        }
        painter.add(mesh);
    }
}

/// How the years' piles are built: covers side by side in one, and a
/// cover's side in points; the largest covers that fit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Piles {
    across: usize,
    cell: f32,
    /// The rows of the highest pile.
    rows: usize,
}

impl Piles {
    /// For piles `slot` points apart, the largest of `most` albums; none
    /// when the covers would be too small to tell.
    fn of(slot: f32, most: usize) -> Option<Piles> {
        let mut best: Option<Piles> = None;
        for across in 1..=12 {
            let rows = most.div_ceil(across).max(1);
            let cell = ((slot - 2.0) / across as f32)
                .min(YEARS_ROOM / rows as f32)
                .min(YEARS_LARGEST);
            if best.is_none_or(|b| cell > b.cell + 0.5) {
                best = Some(Piles { across, cell, rows });
            }
        }
        best.filter(|b| b.cell >= YEARS_LEAST)
    }

    /// For the years of `s` in a chart `width` points wide.
    pub fn for_years(s: &Summary, width: f32) -> Option<Piles> {
        let most = s.year_albums.iter().map(Vec::len).max()?;
        Piles::of(width / s.year_albums.len().max(1) as f32, most)
    }

    pub fn height(self) -> f32 {
        YEARS_TOP + self.rows as f32 * self.cell + YEARS_FOOT
    }
}

/// The albums by year: a pile for each year of the covers of its albums,
/// those heard most at the bottom; with `cx.heard` the others are dimmed.
/// Under the pointer the cover comes forward with its tip; a click goes to
/// the album.
pub fn years(ui: &Ui, cx: &mut Cx<'_>, rect: Rect, id: Id, piles: Piles) {
    let painter = ui.painter();
    let Piles { across, cell, .. } = piles;
    let s = cx.s;
    let n = s.year_albums.len().max(1);
    let slot = rect.width() / n as f32;
    let foot = rect.bottom() - YEARS_FOOT;
    let ppp = ui.ctx().pixels_per_point();
    let place = |year: usize, i: usize| {
        let wide = across.min(s.year_albums[year].len()) as f32 * cell;
        let left = rect.left() + slot * (year as f32 + 0.5) - wide / 2.0;
        Rect::from_min_size(
            pos2(
                left + (i % across) as f32 * cell,
                foot - (i / across + 1) as f32 * cell,
            ),
            Vec2::splat(cell),
        )
    };
    let resp = ui.interact(rect, id, Sense::click());
    let under = resp.hover_pos().and_then(|at| {
        let year = ((at.x - rect.left()) / slot) as usize;
        let pile = s.year_albums.get(year)?;
        let i = (0..pile.len()).find(|&i| place(year, i).contains(at))?;
        Some((year, i, pile[i]))
    });

    painter.hline(
        rect.x_range(),
        foot + 0.5,
        Stroke::new(1.0, palette::line()),
    );
    let all: Vec<AlbumId> = s.year_albums.iter().flatten().copied().collect();
    let p = &mut *cx.pictures;
    let atlas = held(
        &mut p.year_covers,
        ui,
        (cx.library, cx.covers, &p.dir),
        &all,
        side_for(cell * ppp),
    );
    let mut mesh = atlas.mesh();
    let gap = if cell >= 12.0 { 1.0 } else { 0.5 } / 2.0;
    let dimmed = |album: AlbumId| *cx.heard && s.album_plays[album as usize] == 0;
    for (year, pile) in s.year_albums.iter().enumerate() {
        for (i, &album) in pile.iter().enumerate() {
            let at = snapped(ui, place(year, i).shrink(gap));
            let strength = if dimmed(album) { 0.13 } else { 1.0 };
            let found = atlas.cover(ui.ctx(), album);
            if found.is_none_or(|(_, t)| t < 1.0) {
                painter.rect_filled(at, 0.0, blank().gamma_multiply(strength));
            }
            if let Some((uv, t)) = found {
                mesh.add_rect_with_uv(at, uv, Color32::WHITE.gamma_multiply(t * strength));
            }
        }
    }
    painter.add(mesh);

    // The counts over the piles, the years under them.
    let font = FontId::proportional(font::MARK);
    let step = [1u16, 2, 5, 10, 20, 50]
        .into_iter()
        .find(|&k| slot * f32::from(k) >= 40.0)
        .unwrap_or(100);
    let hovered = under.map(|(year, ..)| year);
    for (year, (&(name, _), pile)) in s.years.iter().zip(&s.year_albums).enumerate() {
        let x = rect.left() + slot * (year as f32 + 0.5);
        let colour = if hovered == Some(year) {
            palette::text_bright()
        } else {
            palette::text_weak()
        };
        if name % step == 0 {
            painter.text(
                pos2(x, foot + 5.0),
                Align2::CENTER_TOP,
                name.to_string(),
                FontId::proportional(font::MARK),
                colour,
            );
        }
        if !pile.is_empty() && slot >= 17.0 {
            let top = place(year, pile.len() - 1).top();
            painter.text(
                pos2(x, top - 2.0),
                Align2::CENTER_BOTTOM,
                pile.len().to_string(),
                font.clone(),
                colour,
            );
        }
    }

    let Some((year, i, album)) = under else {
        return;
    };
    let grown = (cell * 1.5).max(26.0);
    let at = Rect::from_center_size(place(year, i).center(), Vec2::splat(grown));
    painter.rect_filled(at.expand(2.0), 3.0, palette::text_bright());
    cover(ui, atlas, album, at, 2.0);
    let small = atlas.cover(ui.ctx(), album).map(|(uv, _)| (atlas.id(), uv));
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    if resp.clicked() {
        cx.go.to = Some(Go::Album(album));
    }
    tip(&resp, |ui| album_tip(ui, cx, album, small));
}

/// How many albums the shelf holds in `width`, and their covers' side.
fn shelf_fit(width: f32) -> (usize, f32) {
    let n = (((width + SHELF_GAP) / (SHELF_COVER + SHELF_GAP)).round() as usize).max(2);
    (n, (width + SHELF_GAP) / n as f32 - SHELF_GAP)
}

/// The shelf's height in `width`.
pub fn shelf_height(width: f32) -> f32 {
    shelf_fit(width).1 + SHELF_TEXT
}

/// Some of the albums never heard, their covers large with their titles
/// under them; a click goes to the album.
pub fn shelf(ui: &Ui, cx: &mut Cx<'_>, rect: Rect, id: Id) {
    let (n, side) = shelf_fit(rect.width());
    let s = cx.s;
    let p = &mut *cx.pictures;
    let shown: Vec<AlbumId> = p
        .order
        .iter()
        .copied()
        .filter(|&a| s.album_plays[a as usize] == 0)
        .take(n)
        .collect();
    let atlas = held(
        &mut p.shelf_covers,
        ui,
        (cx.library, cx.covers, &p.dir),
        &shown,
        side_for(side * ui.ctx().pixels_per_point()),
    );
    let mut under = None;
    for (i, &album) in shown.iter().enumerate() {
        let left = rect.left() + i as f32 * (side + SHELF_GAP);
        let at = Rect::from_min_size(pos2(left, rect.top()), Vec2::splat(side));
        let whole = Rect::from_min_size(at.min, vec2(side, side + SHELF_TEXT));
        let resp = ui
            .interact(whole, id.with(i), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        let hovered = resp.hovered();
        cover(ui, atlas, album, at, 6.0);
        if hovered {
            ui.painter().rect_stroke(
                at,
                6.0,
                Stroke::new(2.0, palette::accent()),
                egui::StrokeKind::Outside,
            );
        }
        let (title, artist) = titles(&cx.library.albums[album as usize]);
        let bright = if hovered {
            palette::text_bright()
        } else {
            palette::text()
        };
        for (y, text, size, colour) in [
            (6.0, title, font::NOTE, bright),
            (22.0, artist, font::NOTE, palette::text_weak()),
        ] {
            let g = elided(ui.painter(), text, FontId::proportional(size), colour, side);
            ui.painter().galley(pos2(left, at.bottom() + y), g, colour);
        }
        if resp.clicked() {
            cx.go.to = Some(Go::Album(album));
        }
        if hovered {
            let small = atlas.cover(ui.ctx(), album).map(|(uv, _)| (atlas.id(), uv));
            under = Some((resp, album, small));
        }
    }
    if let Some((resp, album, small)) = under {
        tip(&resp, |ui| album_tip(ui, cx, album, small));
    }
}

/// A row of a list with covers.
pub struct Item {
    pub album: AlbumId,
    pub title: String,
    pub note: String,
    pub value: u64,
    pub tip: String,
    pub go: Option<Go>,
}

/// A ranked list: the rank, the cover, the title over its note, and a bar
/// from a common start with its value. `every`: the albums of all the
/// lists, whose covers are in one texture. A click goes where the row
/// leads.
pub fn list(ui: &Ui, cx: &mut Cx<'_>, rect: Rect, id: Id, items: &[Item], every: &[AlbumId]) {
    const RANK: f32 = 22.0;
    let painter = ui.painter();
    let p = &mut *cx.pictures;
    let atlas = held(
        &mut p.list_covers,
        ui,
        (cx.library, cx.covers, &p.dir),
        every,
        side_for(LIST_COVER * ui.ctx().pixels_per_point()),
    );
    let row_h = (rect.height() / items.len().max(1) as f32).min(LIST_ROW);
    let most = items.iter().map(|i| i.value).max().unwrap_or(1).max(1);
    let text_left = rect.left() + RANK + LIST_COVER + 10.0;
    let value_w = 38.0;
    let text_w = (rect.right() - text_left) * 0.62;
    let bar_left = text_left + text_w + 12.0;
    let room = (rect.right() - value_w - bar_left).max(10.0);
    for (i, item) in items.iter().enumerate() {
        let row = Rect::from_min_size(
            pos2(rect.left(), rect.top() + i as f32 * row_h),
            vec2(rect.width(), row_h),
        );
        let area = row.expand2(vec2(8.0, 0.0));
        let resp = ui.interact(area, id.with(i), Sense::click());
        let hovered = resp.hovered();
        if hovered {
            painter.rect_filled(area, 5.0, hover_band());
        }
        let y = row.center().y;
        painter.text(
            pos2(row.left() + RANK - 9.0, y),
            Align2::RIGHT_CENTER,
            (i + 1).to_string(),
            FontId::proportional(font::NOTE),
            if i < 3 {
                palette::accent()
            } else {
                palette::text_weak()
            },
        );
        let at = Rect::from_min_size(
            pos2(row.left() + RANK, y - LIST_COVER / 2.0),
            Vec2::splat(LIST_COVER),
        );
        cover(ui, atlas, item.album, at, 4.0);
        for (dy, text, size, colour) in [
            (-15.5, &item.title, font::TEXT, palette::text()),
            (1.5, &item.note, font::NOTE, palette::text_weak()),
        ] {
            let g = elided(
                painter,
                text.clone(),
                FontId::proportional(size),
                colour,
                text_w,
            );
            painter.galley(pos2(text_left, y + dy), g, colour);
        }
        let w = (item.value as f32 / most as f32 * room).max(3.0);
        let bar = Rect::from_min_size(pos2(bar_left, y - 4.0), vec2(w, 8.0));
        let colour = if hovered {
            palette::accent_hover()
        } else {
            palette::accent()
        };
        painter.rect_filled(bar, CornerRadius::same(((w / 2.0) as u8).min(4)), colour);
        painter.text(
            pos2(bar.right() + 6.0, y),
            Align2::LEFT_CENTER,
            crate::format::number(item.value),
            FontId::proportional(font::NOTE),
            if hovered {
                palette::text()
            } else {
                palette::text_weak()
            },
        );
        tip(&resp, |ui| {
            ui.label(&item.tip);
        });
        if let Some(go) = item.go {
            if resp.clicked() {
                cx.go.to = Some(go);
            }
            resp.on_hover_cursor(CursorIcon::PointingHand);
        }
    }
}

/// The note of the years' card: how many of the albums were heard.
pub fn heard_note(s: &Summary) -> String {
    let heard = s.album_plays.iter().filter(|p| **p > 0).count() as u64;
    let all = crate::format::percent(heard, s.albums);
    tr!(
        format!("Heard: {} ({all})", albums(heard)),
        format!("Прослушано: {} ({all})", albums(heard))
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::Track;
    use crate::library::stats::Stats;

    /// A click on a cover in the years' piles goes to its album: those
    /// heard most are at the bottom.
    #[test]
    fn a_click_on_a_pile_goes_to_the_album() {
        let track = |album: &str, year: u16| Track {
            path: PathBuf::from(format!(r"Z:\none\{album}\1.mp3")),
            artist: "A".into(),
            album: album.into(),
            year,
            ..Track::default()
        };
        let library = Library::new(vec![track("One", 2001), track("Two", 2001), track("Three", 2003)]);
        let mut stats = Stats::default();
        stats.played(&PathBuf::from(r"Z:\none\Two\1.mp3"), 5);
        let s = Summary::of(&library, &stats, 1_700_000_000);
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(300.0, 200.0));
        let piles = Piles::for_years(&s, rect.width()).unwrap();
        assert_eq!((piles.across, piles.cell, piles.rows), (1, YEARS_LARGEST, 2));
        let mut renderer = crate::ui::raster::Renderer::new(1.0);
        let mut covers = Covers::new(&renderer.ctx);
        let mut pictures = Pictures::new(None);
        pictures.follow(&library, &s, 0);
        let mut click = |at: Pos2| {
            let mut to = None;
            let button = |pressed| egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            for events in [vec![], vec![egui::Event::PointerMoved(at)], vec![button(true)], vec![button(false)]] {
                renderer.events = events;
                let mut cx = Cx {
                    s: &s,
                    library: &library,
                    families: &Default::default(),
                    now: 0,
                    pictures: &mut pictures,
                    covers: &mut covers,
                    heard: &mut false,
                    d: &Default::default(),
                    period: &mut Default::default(),
                    go: super::super::Going { to: None },
                };
                renderer.frame_ui(rect, Color32::BLACK, |ui| {
                    years(ui, &mut cx, rect, Id::new("years"), piles);
                });
                to = to.or(cx.go.to);
            }
            to.map(|go| match go {
                Go::Album(a) => library.albums[a as usize].title.clone(),
                _ => panic!("not an album"),
            })
        };
        // The middles of the first and the last of three years.
        let foot = rect.bottom() - YEARS_FOOT;
        assert_eq!(click(pos2(50.0, foot - 10.0)).as_deref(), Some("Two"));
        assert_eq!(click(pos2(50.0, foot - 50.0)).as_deref(), Some("One"));
        assert_eq!(click(pos2(250.0, foot - 10.0)).as_deref(), Some("Three"));
        assert_eq!(click(pos2(150.0, foot - 10.0)), None);
    }

    #[test]
    fn piles_take_the_largest_covers_that_fit() {
        // Few years: the largest covers, side by side only when they must.
        let p = Piles::of(200.0, 5).unwrap();
        assert_eq!((p.across, p.cell), (1, YEARS_LARGEST));
        // A usual library: one across, held by the height.
        let p = Piles::of(21.0, 25).unwrap();
        assert_eq!(p.across, 1);
        assert!((p.cell - YEARS_ROOM / 25.0).abs() < 0.01);
        // Hundreds in a year: several across.
        let p = Piles::of(60.0, 200).unwrap();
        assert!(p.across > 1 && p.rows as f32 * p.cell <= YEARS_ROOM + 0.1);
        assert!(p.across as f32 * p.cell <= 60.0);
        // Too many to tell apart.
        assert_eq!(Piles::of(8.0, 900), None);
    }

    #[test]
    fn the_shelf_fills_its_width() {
        for width in [300.0, 640.0, 980.0] {
            let (n, side) = shelf_fit(width);
            assert!((n as f32 * (side + SHELF_GAP) - SHELF_GAP - width).abs() < 0.1);
            assert!((80.0..170.0).contains(&side), "{width}: {side}");
        }
    }
}
