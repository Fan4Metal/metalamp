//! The Licenses window (from About, as metalmpv's): the program's own
//! licence and the notices of the Rust crates and fonts compiled into the
//! exe. The texts are embedded, so the exe carries them wherever it goes;
//! the installer and the portable archive ship them as files too. Long
//! lines are wrapped at words to the text's width beforehand ([`wrap`]):
//! the lines are shown with `show_rows`, which wants rows of one height.
//! A search over them (Ctrl+F) marks what it finds in the part shown and
//! goes from one match to the next (Enter, F3) and back (with Shift); it
//! looks within the wrapped lines, so words a wrap parts are not found.

use crate::ui::font;
use std::borrow::Cow;
use std::ops::Range;

use egui::{FontId, Key, Modifiers, Rect, RichText, Sense, pos2, vec2};

use crate::palette;
use crate::ui::icons::{self, Icon};

const METALAMP: &str = include_str!("../../LICENSE");
/// Written by tools/notices.py.
pub const NOTICES: &str = include_str!("../../licenses/THIRD_PARTY_NOTICES.txt");

/// The window's content size in points.
const SIZE: egui::Vec2 = vec2(860.0, 540.0);
/// The width of the list on the left.
const LIST: f32 = 200.0;
const ROW: f32 = 15.0;
/// The font of the texts.
const FONT: f32 = font::NOTE;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Part {
    #[default]
    Program,
    Crates,
}

impl Part {
    const ALL: [Part; 2] = [Part::Program, Part::Crates];

    fn title(self) -> &'static str {
        match self {
            Part::Program => tr!("MetalAMP: MIT", "MetalAMP: MIT"),
            Part::Crates => tr!("Libraries and fonts", "Библиотеки и шрифты"),
        }
    }

    fn text(self) -> &'static str {
        match self {
            Part::Program => METALAMP,
            Part::Crates => NOTICES,
        }
    }
}

#[derive(Default)]
pub struct LicensesView {
    /// The part shown: the program's own license by default.
    part: Part,
    /// The lines of the part shown, wrapped to `columns`.
    lines: Vec<Cow<'static, str>>,
    columns: usize,
    /// The search field's text.
    query: String,
    /// Where `query` is in `lines`: the row and the bytes of it, in order.
    found: Vec<(usize, Range<usize>)>,
    /// The query `found` was made for; `None` once the lines change.
    found_for: Option<String>,
    /// The match shown, an index into `found`.
    current: usize,
    /// Scroll the match shown into sight in the next frame.
    reveal: bool,
    /// The rows `show_rows` drew in the last frame.
    shown: Range<usize>,
    /// Put the focus on the search field (Ctrl+F).
    focus: bool,
}

impl LicensesView {
    /// Opened on the libraries' and fonts' licenses.
    pub fn third_party() -> LicensesView {
        LicensesView {
            part: Part::Crates,
            ..Default::default()
        }
    }

    /// Draws the window; whether it is to close (the cross, Esc, a click
    /// outside).
    pub fn show(&mut self, ctx: &egui::Context) -> bool {
        let modal = egui::Modal::new(egui::Id::new("licenses")).show(ctx, |ui| {
            let size = super::modal_size(ctx, SIZE, 24.0);
            let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
            let list = Rect::from_min_size(rect.min, vec2(LIST, rect.height()));
            let mut list_ui = ui.new_child(egui::UiBuilder::new().max_rect(list));
            list_ui.label(
                RichText::new(tr!("Licenses", "Лицензии"))
                    .size(18.0)
                    .strong()
                    .color(palette::text_bright()),
            );
            list_ui.add_space(8.0);
            for part in Part::ALL {
                if list_ui
                    .selectable_label(self.part == part, part.title())
                    .clicked()
                    && self.part != part
                {
                    self.part = part;
                    self.lines.clear();
                    self.shown = 0..0;
                }
            }
            list_ui.add_space(12.0);
            list_ui.label(
                RichText::new(tr!(
                    "MetalAMP is under the MIT License, without any warranty. The libraries compiled into it and the fonts of its interface keep their own licences, reproduced here.",
                    "MetalAMP распространяется под лицензией MIT, без каких-либо гарантий. Библиотеки, вошедшие в него, и шрифты интерфейса сохраняют свои лицензии, приведённые здесь."
                ))
                .size(font::NOTE)
                .color(palette::text_weak()),
            );

            let text = Rect::from_min_max(pos2(list.right() + 12.0, rect.top() + 28.0), rect.max);
            let cross = Rect::from_min_size(pos2(rect.right() - 24.0, rect.top()), vec2(24.0, 24.0));
            let closed = super::close_cross(&mut ui.new_child(egui::UiBuilder::new().max_rect(cross)));
            ui.painter().rect_filled(text, 4.0, palette::list_bg());
            let inner = text.shrink(6.0);
            // As many characters as fit beside the scroll bar.
            let font = FontId::monospace(FONT);
            let glyph = ui.fonts_mut(|f| f.glyph_width(&font, 'M'));
            let room = inner.width() - ui.spacing().scroll.bar_width - 8.0;
            let columns = ((room / glyph).floor() as usize).max(20);
            if self.lines.is_empty() || columns != self.columns {
                self.columns = columns;
                self.split();
            }
            let bar = Rect::from_min_max(
                pos2(text.left(), rect.top()),
                pos2(cross.left() - 8.0, text.top() - 4.0),
            );
            self.search_bar(&mut ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(bar)
                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
            ));

            let mut text_ui = ui.new_child(egui::UiBuilder::new().max_rect(inner));
            let mut scroll = egui::ScrollArea::vertical()
                .id_salt(("licenses_text", self.part as u8))
                .auto_shrink([false, false]);
            if std::mem::take(&mut self.reveal)
                && let Some((row, _)) = self.found.get(self.current)
            {
                // Into the middle, unless it is in sight already (the rows
                // drawn take one more at either end).
                let (row, shown) = (*row, &self.shown);
                if !(row > shown.start && row + 2 < shown.end) {
                    let h = ROW + text_ui.spacing().item_spacing.y;
                    let y = row as f32 * h - (inner.height() - h) / 2.0;
                    scroll = scroll.vertical_scroll_offset(y.max(0.0));
                }
            }
            let plain = egui::TextFormat::simple(font.clone(), palette::text());
            let mut shown = 0..0;
            scroll.show_rows(&mut text_ui, ROW, self.lines.len(), |ui, rows| {
                shown = rows.clone();
                for row in rows {
                    let line = self.lines[row].as_ref();
                    let first = self.found.partition_point(|(r, _)| *r < row);
                    let last = self.found.partition_point(|(r, _)| *r <= row);
                    if first == last {
                        ui.add(
                            egui::Label::new(
                                RichText::new(line).font(font.clone()).color(palette::text()),
                            )
                            .extend(),
                        );
                        continue;
                    }
                    let mut job = egui::text::LayoutJob::default();
                    let mut at = 0;
                    for k in first..last {
                        let range = self.found[k].1.clone();
                        job.append(&line[at..range.start], 0.0, plain.clone());
                        let (color, background) = if k == self.current {
                            (palette::on_accent(), palette::accent())
                        } else {
                            (palette::selected_text(), palette::selected_bg())
                        };
                        at = range.end;
                        job.append(
                            &line[range],
                            0.0,
                            egui::TextFormat {
                                color,
                                background,
                                ..plain.clone()
                            },
                        );
                    }
                    job.append(&line[at..], 0.0, plain.clone());
                    ui.add(egui::Label::new(job).extend());
                }
            });
            self.shown = shown;
            closed
        });
        modal.inner || modal.should_close() || ctx.input(|i| i.key_pressed(Key::Escape))
    }

    fn split(&mut self) {
        self.lines.clear();
        for line in self.part.text().lines() {
            wrap(line.trim_end_matches('\r'), self.columns, &mut self.lines);
        }
        self.found_for = None;
    }

    /// The search field, the count of matches and the arrows between them,
    /// in `ui`'s row; Ctrl+F and F3 for the whole window.
    fn search_bar(&mut self, ui: &mut egui::Ui) {
        if ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::F)) {
            self.focus = true;
        }
        // Shift+F3 first: F3 without modifiers takes it with Shift too.
        if ui.input_mut(|i| i.consume_key(Modifiers::SHIFT, Key::F3)) {
            self.step(true);
        } else if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::F3)) {
            self.step(false);
        }

        let (r, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
        icons::paint(
            ui.painter(),
            Icon::Search,
            r.center(),
            icons::SIZE,
            palette::text_weak(),
            ui.visuals().window_fill,
        );
        let resp = ui.add(
            egui::TextEdit::singleline(&mut self.query)
                .hint_text(tr!("Search", "Поиск"))
                .desired_width(260.0)
                .id(egui::Id::new("licenses_search")),
        );
        if std::mem::take(&mut self.focus) {
            resp.request_focus();
        }
        // The field lets the focus go at Enter (with Shift too) and Esc
        // before it is drawn. Enter goes to the next match and keeps the
        // field; Esc clears it, and closes the window once it is empty.
        let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        let escape =
            (resp.has_focus() || resp.lost_focus()) && ui.input(|i| i.key_pressed(Key::Escape));
        if enter {
            let back = ui.input_mut(|i| {
                i.consume_key(Modifiers::NONE, Key::Enter);
                i.modifiers.shift
            });
            self.step(back);
            resp.request_focus();
        }
        if escape && !self.query.is_empty() {
            ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
            self.query.clear();
            resp.surrender_focus();
        }
        if !self.query.is_empty()
            && super::icon_button(ui, Icon::Clear, false, tr!("Clear the search", "Очистить поиск"))
                .clicked()
        {
            self.query.clear();
        }
        if self.found_for.as_deref() != Some(self.query.as_str()) {
            self.search();
        }
        if self.query.trim().is_empty() {
            return;
        }
        let any = !self.found.is_empty();
        ui.add_enabled_ui(any, |ui| {
            if super::icon_button(
                ui,
                Icon::Up,
                false,
                tr!(
                    "The previous match (Shift+Enter, Shift+F3)",
                    "Предыдущее совпадение (Shift+Enter, Shift+F3)"
                ),
            )
            .clicked()
            {
                self.step(true);
            }
            if super::icon_button(
                ui,
                Icon::Down,
                false,
                tr!("The next match (Enter, F3)", "Следующее совпадение (Enter, F3)"),
            )
            .clicked()
            {
                self.step(false);
            }
        });
        let count = if any {
            format!("{} / {}", self.current + 1, self.found.len())
        } else {
            tr!("Not found", "Не найдено").to_owned()
        };
        ui.label(RichText::new(count).size(font::NOTE).color(palette::text_weak()));
    }

    /// `found` for `query` in the lines shown; the match shown is the first
    /// from the rows in sight on.
    fn search(&mut self) {
        self.found.clear();
        if !self.query.trim().is_empty() {
            let query: Vec<char> = self.query.chars().collect();
            for (row, line) in self.lines.iter().enumerate() {
                self.found
                    .extend(matches(line, &query).into_iter().map(|r| (row, r)));
            }
        }
        self.current = self
            .found
            .iter()
            .position(|(row, _)| *row >= self.shown.start)
            .unwrap_or(0);
        self.reveal = !self.found.is_empty();
        self.found_for = Some(self.query.clone());
    }

    /// To the next match, or back to the one before; round from the end.
    fn step(&mut self, back: bool) {
        let n = self.found.len();
        if n == 0 {
            return;
        }
        self.current = if back {
            (self.current + n - 1) % n
        } else {
            (self.current + 1) % n
        };
        self.reveal = true;
    }
}

/// Where `query` is in `line`, case ignored: the bytes of `line`, without
/// overlaps.
fn matches(line: &str, query: &[char]) -> Vec<Range<usize>> {
    let same = |a: char, b: char| a == b || a.to_lowercase().eq(b.to_lowercase());
    let chars: Vec<(usize, char)> = line.char_indices().collect();
    let mut found = Vec::new();
    let mut i = 0;
    while !query.is_empty() && i + query.len() <= chars.len() {
        let piece = &chars[i..i + query.len()];
        if piece.iter().zip(query).all(|(&(_, c), &q)| same(c, q)) {
            let end = chars.get(i + query.len()).map_or(line.len(), |&(b, _)| b);
            found.push(chars[i].0..end);
            i += query.len();
        } else {
            i += 1;
        }
    }
    found
}

/// `line` in pieces of at most `columns` characters, broken after spaces
/// where it can be (else inside a word); the pieces after the first keep
/// the line's indent.
fn wrap(line: &'static str, columns: usize, out: &mut Vec<Cow<'static, str>>) {
    if line.chars().count() <= columns {
        out.push(Cow::Borrowed(line));
        return;
    }
    let indent = line
        .chars()
        .take_while(|c| *c == ' ')
        .count()
        .min(columns / 2);
    let mut rest = line;
    let mut first = true;
    while !rest.is_empty() {
        let room = if first { columns } else { columns - indent };
        // The byte where the piece of `room` characters ends.
        let end = rest.char_indices().nth(room).map_or(rest.len(), |(i, _)| i);
        let cut = if end == rest.len() {
            end
        } else {
            // After the last space, if it leaves something on the line.
            match rest[..end].rfind(' ') {
                Some(space) if !rest[..space].trim().is_empty() => space + 1,
                _ => end,
            }
        };
        let piece = rest[..cut].trim_end();
        out.push(if first {
            Cow::Borrowed(piece)
        } else {
            Cow::Owned(format!("{}{piece}", " ".repeat(indent)))
        });
        rest = rest[cut..].trim_start_matches(' ');
        first = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// tools/notices.py's hash of Cargo.lock: without carriage returns and
    /// without this package's own version (a release changes it).
    fn lock_hash(lock: &str) -> String {
        let lock = lock.replace('\r', "");
        let lines: Vec<&str> = lock.split('\n').collect();
        let kept: Vec<&str> = lines
            .iter()
            .enumerate()
            .filter(|&(i, line)| {
                !(i > 0 && lines[i - 1] == "name = \"metalamp\"" && line.starts_with("version = "))
            })
            .map(|(_, line)| *line)
            .collect();
        let mut h: u64 = 0xCBF2_9CE4_8422_2325;
        for b in kept.join("\n").bytes() {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0000_0100_0000_01B3);
        }
        format!("{h:016x}")
    }

    #[test]
    fn notices_follow_cargo_lock() {
        let lock =
            std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.lock")).unwrap();
        let hash = lock_hash(&lock);
        assert!(
            NOTICES.contains(&format!("Cargo.lock FNV-1a 64: {hash}")),
            "licenses/THIRD_PARTY_NOTICES.txt is older than Cargo.lock: run python tools/notices.py"
        );
    }

    #[test]
    fn own_version_leaves_the_hash() {
        let lock = |v: &str| format!("[[package]]\r\nname = \"metalamp\"\r\nversion = \"{v}\"\r\n");
        assert_eq!(lock_hash(&lock("0.1.0-dev")), lock_hash(&lock("0.1.0")));
        let other = |v: &str| format!("[[package]]\nname = \"egui\"\nversion = \"{v}\"\n");
        assert_ne!(lock_hash(&other("0.36.1")), lock_hash(&other("0.36.2")));
    }

    #[test]
    fn long_lines_wrap_at_words() {
        let mut out = Vec::new();
        wrap("short", 10, &mut out);
        wrap("  one two three four", 10, &mut out);
        wrap("abcdefghijklmnop", 6, &mut out);
        assert_eq!(
            out,
            [
                "short",
                "  one two",
                "  three",
                "  four",
                "abcdef",
                "ghijkl",
                "mnop"
            ]
        );
        // Every line of the texts fits.
        let mut all = Vec::new();
        for text in [METALAMP, NOTICES] {
            for line in text.lines() {
                wrap(line.trim_end_matches('\r'), 80, &mut all);
            }
        }
        assert!(all.iter().all(|l| l.chars().count() <= 80));
    }

    #[test]
    fn search_ignores_case() {
        let q = |s: &str| s.chars().collect::<Vec<_>>();
        assert_eq!(matches("MIT or mit, Mitten", &q("mit")), [0..3, 7..10, 12..15]);
        assert_eq!(matches("aaaa", &q("aa")), [0..2, 2..4]);
        assert_eq!(matches("Лицензия MIT", &q("лиц")), vec![0..6]);
        assert_eq!(matches("Ёж", &q("ёЖ")), vec![0..4]);
        assert!(matches("abc", &q("abcd")).is_empty());
        assert!(matches("abc", &[]).is_empty());
    }

    #[test]
    fn search_finds_and_steps() {
        let mut view = LicensesView {
            part: Part::Crates,
            columns: 80,
            query: "apache".into(),
            ..Default::default()
        };
        view.split();
        view.search();
        let n = view.found.len();
        assert!(n > 10);
        assert_eq!(view.current, 0);
        assert!(view.reveal);
        view.step(true);
        assert_eq!(view.current, n - 1);
        view.step(false);
        assert_eq!(view.current, 0);
        // A wider window wraps the lines anew: the search is made again.
        view.columns = 100;
        view.split();
        assert!(view.found_for.is_none());
    }

    /// The window with a search drawn by hand into a PNG to look at:
    /// `METALAMP_FRAMES=<file.png> cargo test licenses_frames -- --ignored`
    /// (`METALAMP_THEME=light`); the second frame after a step, the third
    /// with a query found near the end (scrolled to it).
    #[test]
    #[ignore]
    fn licenses_frames() {
        let out = std::env::var("METALAMP_FRAMES").expect("METALAMP_FRAMES=<file.png>");
        let mut look = palette::Look::default();
        if std::env::var("METALAMP_THEME").is_ok_and(|t| t == "light") {
            look.theme = palette::Theme::Light;
        }
        palette::set(look);
        let size = vec2(920.0, 600.0);
        let rect = Rect::from_min_size(pos2(0.0, 0.0), size);
        let mut renderer = crate::ui::raster::Renderer::new(2.0);
        palette::apply(&renderer.ctx);
        let mut view = LicensesView {
            part: Part::Crates,
            query: "apache".into(),
            ..Default::default()
        };
        let mut frames = Vec::new();
        for case in 0..3 {
            match case {
                1 => view.step(false),
                2 => view.query = "Reserved Font Name".into(),
                _ => {}
            }
            // A few: the first lays the fonts out, the next scroll.
            let mut last = None;
            for _ in 0..4 {
                last = Some(renderer.frame_ui(rect, palette::bar_bg(), |ui| {
                    view.show(ui.ctx());
                }));
            }
            frames.extend(last);
        }
        crate::ui::raster::save(&out, &frames, renderer.pixels(size));
    }

    #[test]
    fn texts_are_there() {
        assert!(METALAMP.contains("MIT License"));
        assert!(NOTICES.contains("egui") && NOTICES.contains("OFL"));
    }
}
