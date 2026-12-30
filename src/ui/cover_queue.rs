//! The column of the cover search (`ui::cover_search`) that lists the
//! library's albums without a cover, or with one smaller than a side, to go
//! through them one after another: a click or the up and down keys go to an
//! album, a cover saved or an album passed over goes to the next. The list
//! is made once, as the window opens: an album done stays where it was,
//! ticked, so that nothing moves under the pointer.

use std::sync::Arc;

use egui::{Align2, FontId, Rect, RichText, Sense, Ui, pos2, vec2};

use crate::library::cover_sizes::{Covered, Look};
use crate::library::{Library, unknown_artist};
use crate::settings::{CoverPriority, Settings};
use crate::ui::font;
use crate::ui::icons::{self, Icon};
use crate::ui::settings::LevelCombo;
use crate::{i18n, palette};

/// An album's two lines.
const ROW: f32 = 40.0;
const PAD: f32 = 8.0;
/// The sides a small cover may be told by, in pixels.
const SIDES: [u32; 4] = [300, 500, 600, 1000];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    ToDo,
    Saved,
    PassedOver,
}

struct Entry {
    album: Covered,
    mark: Mark,
}

/// The albums, and the one the window is on.
#[derive(Default)]
pub struct Queue {
    look: Option<Look>,
    all: Vec<Entry>,
    at: Option<usize>,
    /// Those with a small cover, not those without one.
    small: bool,
    /// The one the window is on is brought into sight.
    scroll: bool,
}

impl Queue {
    pub fn start(ctx: &egui::Context, library: &Arc<Library>, priority: CoverPriority) -> Queue {
        Queue {
            look: Some(Look::start(ctx, library, priority)),
            ..Default::default()
        }
    }

    /// Takes the list in once it is made: true in that frame.
    pub fn poll(&mut self, side: u32) -> bool {
        let Some(all) = self.look.as_ref().and_then(Look::poll) else {
            return false;
        };
        self.look = None;
        self.take(all, side);
        true
    }

    /// The albums; the small covers are shown at once when every album has
    /// one.
    fn take(&mut self, all: Vec<Covered>, side: u32) {
        self.all = all
            .into_iter()
            .map(|album| Entry {
                album,
                mark: Mark::ToDo,
            })
            .collect();
        self.small = self.listed(false, side).is_empty() && !self.listed(true, side).is_empty();
    }

    /// The albums looked at so far and all of them, while they are.
    pub fn looking(&self) -> Option<(usize, usize)> {
        self.look.as_ref().map(|l| (l.done(), l.total))
    }

    /// The albums of the list shown, by their places in `all`; `side`: what
    /// a small cover is less than.
    fn listed(&self, small: bool, side: u32) -> Vec<usize> {
        let in_it = |a: &Covered| if small { a.is_small(side) } else { a.size.is_none() };
        let all = self.all.iter().enumerate();
        all.filter(|(_, e)| in_it(&e.album)).map(|(i, _)| i).collect()
    }

    pub fn is_empty(&self, side: u32) -> bool {
        self.listed(self.small, side).is_empty()
    }

    pub fn shows_small(&self) -> bool {
        self.small
    }

    /// The next album to do after the one the window is on, round the
    /// list's end; none: all were done.
    pub fn next(&self, side: u32) -> Option<usize> {
        let listed = self.listed(self.small, side);
        let after = self.at.map_or(0, |at| listed.partition_point(|&i| i <= at));
        let (before, rest) = listed.split_at(after);
        rest.iter().chain(before).copied().find(|&i| self.all[i].mark == Mark::ToDo)
    }

    /// The album above (`down` false) or below in the list, done or not.
    pub fn beside(&self, down: bool, side: u32) -> Option<usize> {
        let listed = self.listed(self.small, side);
        let Some(at) = self.at else {
            return listed.first().copied();
        };
        if down {
            listed.iter().copied().find(|&i| i > at)
        } else {
            listed.iter().rev().copied().find(|&i| i < at)
        }
    }

    /// The window goes to the album at `i` (none: to no album).
    pub fn go(&mut self, i: Option<usize>) -> Option<&Covered> {
        self.at = i;
        self.scroll = true;
        self.all.get(i?).map(|e| &e.album)
    }

    /// The album the window is on is saved or passed over; one saved
    /// before stays so.
    pub fn mark(&mut self, mark: Mark) {
        if let Some(entry) = self.at.and_then(|at| self.all.get_mut(at))
            && entry.mark != Mark::Saved
        {
            entry.mark = mark;
        }
    }

    /// Draws the column. The album clicked, or the first of the other list
    /// once it is switched to (`Some(None)`: it has none to do).
    pub fn column(&mut self, ui: &mut Ui, rect: Rect, settings: &mut Settings, changed: &mut bool) -> Option<Option<usize>> {
        let mut to = None;
        ui.painter().rect_filled(rect, 8.0, palette::list_bg());
        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink(PAD)));
        ui.spacing_mut().item_spacing = vec2(4.0, 6.0);
        if self.look.is_some() {
            ui.label(RichText::new(tr!("Albums", "Альбомы")).size(font::LIST).color(palette::text_weak()));
            return None;
        }
        let side = settings.cover_small_side;
        ui.horizontal(|ui| {
            ui.spacing_mut().button_padding = vec2(7.0, 4.0);
            for small in [false, true] {
                let n = self.listed(small, side).len();
                let text = if small {
                    tr!(format!("Small: {n}"), format!("Мелкие: {n}"))
                } else {
                    tr!(format!("No cover: {n}"), format!("Без обложки: {n}"))
                };
                if ui.selectable_label(self.small == small, text).clicked() && self.small != small {
                    self.small = small;
                    self.at = None;
                    to = Some(self.next(side));
                }
            }
        });
        if self.small {
            let label = |side: u32| tr!(format!("smaller than {side} px"), format!("меньше {side} пикс."));
            egui::ComboBox::from_id_salt("cover_small_side")
                .width(ui.available_width())
                .selected_text(label(side))
                .show_level(&mut ui, |ui| {
                    for s in SIDES {
                        ui.selectable_value(&mut settings.cover_small_side, s, label(s));
                    }
                });
            if settings.cover_small_side != side {
                *changed = true;
                // The album the window is on may have left the list.
                let listed = self.listed(true, settings.cover_small_side);
                if self.at.is_none_or(|at| !listed.contains(&at)) {
                    self.at = None;
                    to = Some(self.next(settings.cover_small_side));
                }
            }
        }
        let listed = self.listed(self.small, settings.cover_small_side);
        const FOOT: f32 = 20.0;
        let height = (ui.available_height() - FOOT).max(ROW);
        let scroll = std::mem::take(&mut self.scroll);
        egui::ScrollArea::vertical()
            .id_salt(("cover_queue", self.small))
            .max_height(height)
            .auto_shrink([false, false])
            .show(&mut ui, |ui| {
                let size = vec2(ui.available_width(), ROW * listed.len() as f32);
                let (all, _) = ui.allocate_exact_size(size, Sense::hover());
                let seen = ui.clip_rect();
                for (n, &i) in listed.iter().enumerate() {
                    let row = Rect::from_min_size(all.min + vec2(0.0, ROW * n as f32), vec2(all.width(), ROW));
                    if scroll && self.at == Some(i) {
                        ui.scroll_to_rect(row, None);
                    }
                    if row.intersects(seen) && self.row(ui, row, i) {
                        to = Some(Some(i));
                    }
                }
            });
        let left = listed.iter().filter(|&&i| self.all[i].mark == Mark::ToDo).count();
        let saved = self.all.iter().filter(|e| e.mark == Mark::Saved).count();
        let text = tr!(
            format!("Left: {left} · saved: {saved}"),
            format!("Осталось: {left} · сохранено: {saved}")
        );
        ui.label(RichText::new(text).size(font::NOTE).color(palette::text_weak()));
        to
    }

    /// An album's row; whether it was clicked to go to.
    fn row(&self, ui: &Ui, rect: Rect, i: usize) -> bool {
        let Entry { album, mark } = &self.all[i];
        let resp = ui.interact(rect, egui::Id::new(("cover_queue", i)), Sense::click());
        let here = self.at == Some(i);
        let painter = ui.painter();
        if here {
            painter.rect_filled(rect, 5.0, palette::selected_bg());
        } else if resp.hovered() {
            painter.rect_filled(rect, 5.0, palette::hover());
        }
        let done = *mark != Mark::ToDo;
        let mut width = rect.width() - 2.0 * PAD;
        if done {
            // Saved: a tick; passed over: an arrow on.
            let (icon, colour) = match mark {
                Mark::Saved => (Icon::Check, palette::accent()),
                _ => (Icon::Next, palette::text_weak()),
            };
            let at = pos2(rect.right() - PAD - icons::SIZE / 2.0, rect.center().y);
            icons::paint(painter, icon, at, icons::SIZE, colour, palette::list_bg());
            width -= icons::SIZE + 4.0;
        }
        let name = |name: &str, unknown: &str| if name.trim().is_empty() { unknown.to_owned() } else { name.to_owned() };
        let title = name(&album.title, crate::ui::library::unknown_album());
        let mut under = name(&album.artist, unknown_artist());
        if let Some((w, h)) = album.size {
            under += &format!(" · {w}×{h}");
        } else if album.year > 0 {
            under += &format!(" · {}", album.year);
        }
        let ink = if done && !here { palette::text_weak() } else { palette::text() };
        let mut cut = false;
        for (text, size, colour, y) in [
            (&title, font::TEXT, ink, 12.0),
            (&under, font::NOTE, palette::text_weak(), 28.0),
        ] {
            let galley = super::elided(painter, text.clone(), FontId::proportional(size), colour, width);
            cut |= galley.elided;
            let at = Align2::LEFT_CENTER.anchor_size(pos2(rect.left() + PAD, rect.top() + y), galley.size());
            painter.galley(at.min, galley, colour);
        }
        let clicked = resp.clicked() && !here;
        if cut {
            let n = i18n::count(album.paths.len() as u64, ["track", "tracks"], ["трек", "трека", "треков"]);
            resp.on_hover_text(format!("{title}\n{under}\n{n}"));
        }
        clicked
    }

    /// The list waited for (the pictures of `app/frames.rs`).
    #[cfg(test)]
    pub fn wait(&mut self, side: u32) {
        while !self.poll(side) {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn queue() -> Queue {
        let album = |title: &str, size| Entry {
            album: Covered {
                title: title.into(),
                size,
                ..Default::default()
            },
            mark: Mark::ToDo,
        };
        Queue {
            all: vec![
                album("a", None),
                album("b", Some((300, 300))),
                album("c", None),
                album("d", Some((900, 900))),
                album("e", None),
            ],
            ..Default::default()
        }
    }

    #[test]
    fn goes_through_the_albums_to_do() {
        let mut q = queue();
        assert_eq!(q.next(500), Some(0));
        q.go(Some(2));
        q.mark(Mark::Saved);
        assert_eq!(q.next(500), Some(4));
        q.go(Some(4));
        q.mark(Mark::PassedOver);
        // Round the end, to the one left out before.
        assert_eq!(q.next(500), Some(0));
        q.go(Some(0));
        q.mark(Mark::Saved);
        q.mark(Mark::PassedOver);
        assert_eq!(q.all[0].mark, Mark::Saved);
        assert_eq!(q.next(500), None);
        assert!(!q.is_empty(500));
        // The keys go to those done too.
        q.go(Some(2));
        assert_eq!((q.beside(false, 500), q.beside(true, 500)), (Some(0), Some(4)));
        q.go(Some(4));
        assert_eq!(q.beside(true, 500), None);
    }

    #[test]
    fn the_small_ones_at_once_when_none_lacks_a_cover() {
        let album = |size| Covered {
            size,
            ..Default::default()
        };
        for (sizes, small) in [
            (vec![None, Some((300, 300))], false),
            (vec![Some((900, 900)), Some((300, 300))], true),
            (vec![Some((900, 900))], false),
            (vec![], false),
        ] {
            let mut q = Queue::default();
            q.take(sizes.iter().map(|&s| album(s)).collect(), 500);
            assert_eq!(q.small, small, "{sizes:?}");
        }
    }

    #[test]
    fn the_small_ones_by_the_side() {
        let mut q = queue();
        q.small = true;
        assert_eq!(q.listed(true, 500), [1]);
        assert_eq!(q.listed(true, 1000), [1, 3]);
        assert!(q.is_empty(300));
        assert_eq!(q.next(500), Some(1));
        assert_eq!(q.next(300), None);
    }
}
