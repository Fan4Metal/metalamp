//! The look: a base theme (`Theme`: the grounds, lines and text) and an
//! accent (`Accent`: the controls, the selection, the track playing),
//! both chosen on the settings' Appearance page and applied at once (`set`,
//! then `apply`). Every colour of the interface comes from here as a
//! function of the palette in use, not as literals scattered about.
//!
//! The default accent is the theme's own (`Accent::Theme`, `Theme::accent`:
//! the graphite dark theme, the default, has the amber of the icon's bolt,
//! every other theme a colour of its own that suits it, the user's wish);
//! the ready ones are amber and metalmpv's (blue, teal, green, orange,
//! red, pink, purple, graphite). Every accent's shades (the hover, the
//! selection's ground, the track playing, the spectrum) are mixed from its
//! colour alike, so the look is of one hue (the slate selection and light
//! blue track amber had at first looked out of place, the user found).

use std::cell::Cell;
use std::sync::RwLock;

use egui::Color32;
use serde::{Deserialize, Serialize};

use crate::settings::Visual;

const fn rgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

const fn hex(c: u32) -> Color32 {
    rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

/// `a` moved towards `b` by `t`.
fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let c = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * t).round() as u8;
    rgb(c(a.r(), b.r()), c(a.g(), b.g()), c(a.b(), b.b()))
}

/// The contrast ratio of two colours (WCAG).
fn contrast(a: Color32, b: Color32) -> f32 {
    let (x, y) = (luminance(a), luminance(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

/// The relative luminance (sRGB, 0 to 1).
fn luminance(c: Color32) -> f32 {
    let lin = |v: u8| {
        let v = f32::from(v) / 255.0;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(c.r()) + 0.7152 * lin(c.g()) + 0.0722 * lin(c.b())
}

/// What the palette is made of: the settings `theme`, `accent`,
/// `selection`, `playing`, `visual_colours` and `visual_scheme`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Look {
    pub theme: Theme,
    pub accent: Accent,
    pub selection: Tint,
    pub playing: Tint,
    pub visual: VisualColours,
    pub scheme: VisualScheme,
}

impl Look {
    /// The look of the player's display, where the visualizations are: a
    /// screen is dark whatever its case (the user's wish), so in a light
    /// theme it is the graphite one's with the light theme's own accent
    /// made to show there; in a dark one the look itself.
    pub fn of_screen(self) -> Look {
        let accent = match (self.theme, self.accent) {
            (Theme::Light, Accent::Theme) => Accent::Custom(0x4aa3f5),
            (Theme::Sepia, Accent::Theme) => Accent::Custom(0xe2905c),
            (Theme::Lavender, Accent::Theme) => Accent::Custom(0xb794f6),
            (_, accent) => accent,
        };
        if self.theme.is_dark() {
            self
        } else {
            Look { theme: Theme::Dark, accent, ..self }
        }
    }
}

/// The visualization's colours, apart from the theme's: each
/// visualization's own (`Own`, the default: `scheme`), the accent's
/// shades, a rainbow across the frequencies, Winamp's green to red by the
/// level, fire by the level, the colours of the cover of the track playing
/// (`set_cover`) across the frequencies, or the user's own scheme
/// (`VisualScheme`). Kept by name, `rainbow`; an own colour of an older
/// version, `#12AB9F`, reads as the scheme (`Settings::from_json` makes it
/// the scheme's three colours).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub enum VisualColours {
    /// Colours chosen for each visualization (`scheme`), the same in any
    /// theme.
    #[default]
    Own,
    Accent,
    Rainbow,
    Winamp,
    Fire,
    /// Up to three colours of the cover heard, across the place as the
    /// rainbow's; the accent's shades while there is no cover.
    Cover,
    /// The user's own scheme (`VisualScheme`, the setting `visual_scheme`),
    /// laid out as each visualization's own colours are (`layout_of`).
    Scheme,
}

/// The user's own colours for the visualizations: the low one (the bass,
/// the left edge, the quiet), the middle, the high one (the treble, the
/// right edge, the loud) and the light (the peaks, sparks, flashes; none:
/// worked out from the other three). Each as chosen shows where the
/// visualization is loudest; under it, the colour darkens to the floor.
/// How the three lie in a visualization follows its own colours
/// (`SchemeLayout`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "SchemeFile", into = "SchemeFile")]
pub struct VisualScheme {
    pub low: u32,
    pub middle: u32,
    pub high: u32,
    pub peak: Option<u32>,
}

impl Default for VisualScheme {
    /// A neon of pink, violet and cyan.
    fn default() -> Self {
        VisualScheme {
            low: 0xff3d8b,
            middle: 0x8a5cff,
            high: 0x2ee6ff,
            peak: None,
        }
    }
}

/// `VisualScheme` as kept: `#RRGGBB` each, the light `auto` when worked
/// out; a colour that cannot be read is the default's.
#[derive(Serialize, Deserialize)]
#[serde(default)]
struct SchemeFile {
    low: String,
    middle: String,
    high: String,
    peak: String,
}

impl Default for SchemeFile {
    fn default() -> Self {
        VisualScheme::default().into()
    }
}

fn hex_name(c: u32) -> String {
    format!("#{:06X}", c & 0xffffff)
}

fn hex_value(name: &str) -> Option<u32> {
    parse_hex(name).map(|[r, g, b]| u32::from_be_bytes([0, r, g, b]))
}

impl From<VisualScheme> for SchemeFile {
    fn from(s: VisualScheme) -> Self {
        SchemeFile {
            low: hex_name(s.low),
            middle: hex_name(s.middle),
            high: hex_name(s.high),
            peak: s.peak.map_or_else(|| "auto".to_owned(), hex_name),
        }
    }
}

impl From<SchemeFile> for VisualScheme {
    fn from(f: SchemeFile) -> Self {
        let d = VisualScheme::default();
        VisualScheme {
            low: hex_value(&f.low).unwrap_or(d.low),
            middle: hex_value(&f.middle).unwrap_or(d.middle),
            high: hex_value(&f.high).unwrap_or(d.high),
            peak: hex_value(&f.peak),
        }
    }
}

impl VisualScheme {
    /// One colour as the three (an older version's own colour).
    pub fn of_one(c: u32) -> VisualScheme {
        VisualScheme {
            low: c,
            middle: c,
            high: c,
            peak: None,
        }
    }

    /// The three colours, low first.
    pub fn three(self) -> [u32; 3] {
        [self.low, self.middle, self.high]
    }

    /// The low and the high swapped.
    pub fn swapped(self) -> VisualScheme {
        VisualScheme {
            low: self.high,
            high: self.low,
            ..self
        }
    }

    /// `visual`'s own colours as a scheme: each colour read where this
    /// layout puts it (`SchemeLayout::pins`), the light its peaks'.
    pub fn of_own(visual: Visual) -> VisualScheme {
        let own = OwnShades::of(visual);
        let [a, b, c] = layout_of(visual).pins().map(|(level, place)| own.at(level, place));
        VisualScheme {
            low: value(a),
            middle: value(b),
            high: value(c),
            peak: Some(value(own.peak(0.5))),
        }
    }

    /// The cover's `colours` as a scheme, as a dark ground shows them
    /// (`vivid_readable`).
    pub fn of_colours(colours: [Color32; 3]) -> VisualScheme {
        let [a, b, c] = colours.map(|c| value(vivid_readable(c)));
        VisualScheme {
            low: a,
            middle: b,
            high: c,
            peak: None,
        }
    }

    /// The accent's colour's shades as a scheme: deeper, as it is, lighter.
    pub fn of_accent(base: Color32) -> VisualScheme {
        VisualScheme {
            low: value(mix(base, Color32::BLACK, 0.35)),
            middle: value(base),
            high: value(mix(base, Color32::WHITE, 0.45)),
            peak: None,
        }
    }

    /// The light as shown, at `place`: the chosen one, else worked out
    /// from the colour there (a pale tint of it).
    fn light(self, colour_there: Color32) -> Color32 {
        match self.peak {
            Some(p) => hex(p),
            None => mix(colour_there, Color32::WHITE, AUTO_LIGHT),
        }
    }

    /// The light as its slot shows it: the chosen one, else the one worked
    /// out from the middle colour.
    pub fn light_shown(self) -> u32 {
        self.peak
            .unwrap_or_else(|| value(self.light(hex(self.middle))))
    }

    /// The three colours as the display shows them: one too dark for it
    /// lightened (`LEAST_LIGHT`).
    pub fn shown(self) -> [Color32; 3] {
        self.three().map(|c| {
            if VisualScheme::too_dark(c) {
                lightened(hex(c), LEAST_LIGHT)
            } else {
                hex(c)
            }
        })
    }

    /// A colour that would hardly show on a dark ground (it is lightened
    /// there: `LEAST_LIGHT`).
    pub fn too_dark(c: u32) -> bool {
        luminance(hex(c)) < LEAST_LIGHT
    }
}

/// `c` as `0xRRGGBB`.
fn value(c: Color32) -> u32 {
    u32::from_be_bytes([0, c.r(), c.g(), c.b()])
}

/// How far a worked out light is mixed towards white from the colour.
const AUTO_LIGHT: f32 = 0.75;
/// How dark the floor is of a scheme's colour (as the own schemes' floors:
/// the same hue at about a quarter of its brightness).
const SCHEME_FLOOR: f32 = 0.72;
/// The luminances a cover's colours are brought between, to be read on the
/// display (`vivid_readable`).
const READABLE: (f32, f32) = (0.16, 0.55);
/// The least luminance a scheme's colour is shown at on a dark ground.
const LEAST_LIGHT: f32 = 0.1;

/// How the user's three colours lie in a visualization, following its own
/// colours (`layout_of`): across the place (the bass to the treble, the
/// left edge to the right), by the level (the quiet to the loud: their own
/// colours tell the level), symmetric (the ends the low colour, the middle
/// the middle one, the top the high one: synthwave's grid and sun, the
/// lightning's arcs and channel), or round a ring (the stave's twelve
/// notes, B going on into C).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SchemeLayout {
    Across,
    Level,
    Symmetric,
    Ring,
}

impl SchemeLayout {
    pub fn label(self) -> &'static str {
        match self {
            SchemeLayout::Across => tr!(
                "low to high across the frequencies",
                "от низа к верху по частотам"
            ),
            SchemeLayout::Level => tr!(
                "low to high by the loudness",
                "от низа к верху по громкости"
            ),
            SchemeLayout::Symmetric => tr!(
                "the low at the edges, the high at the top",
                "низ по краям, верх наверху"
            ),
            SchemeLayout::Ring => tr!(
                "round the twelve notes, closed into a ring",
                "по кругу двенадцати нот, замкнутым кольцом"
            ),
        }
    }

    /// Where (level, place) each of the three colours is shown as it is.
    fn pins(self) -> [(f32, f32); 3] {
        match self {
            SchemeLayout::Across => [(1.0, 0.0), (1.0, 0.5), (1.0, 1.0)],
            SchemeLayout::Level => [(LEVEL_STOPS[1], 0.5), (LEVEL_STOPS[2], 0.5), (1.0, 0.5)],
            SchemeLayout::Symmetric => [(SYMMETRIC_TOP, 0.0), (SYMMETRIC_TOP, 0.5), (1.0, 0.0)],
            // The ring's places: note n of 12 at n / 11 (`ui/visual/staff.rs`).
            SchemeLayout::Ring => [(1.0, 0.0), (1.0, 4.0 / 11.0), (1.0, 8.0 / 11.0)],
        }
    }
}

/// The levels of a scheme laid out by the level: the floor (the low colour
/// darkened), the low, the middle and the high colour.
const LEVEL_STOPS: [f32; 4] = [0.0, 0.35, 0.7, 1.0];
/// A symmetric layout's level where its low and middle colours are shown
/// as they are; over it they go on to the high one at the top.
const SYMMETRIC_TOP: f32 = 0.85;

/// How the user's scheme lies in `visual`: as its own colours do (by the
/// level when they tell it; symmetric when their ends are alike), the
/// stave's notes round their ring.
pub fn layout_of(visual: Visual) -> SchemeLayout {
    if visual == Visual::Chroma {
        return SchemeLayout::Ring;
    }
    let s = scheme(visual);
    if s.by_level {
        return SchemeLayout::Level;
    }
    let symmetric = s
        .rows
        .iter()
        .any(|(_, across)| across.len() >= 3 && across.first() == across.last())
        && s.rows
            .iter()
            .all(|(_, across)| across.len() < 3 || across.first() == across.last());
    if symmetric {
        SchemeLayout::Symmetric
    } else {
        SchemeLayout::Across
    }
}

impl From<String> for VisualColours {
    fn from(name: String) -> Self {
        VisualColours::from_name(&name).unwrap_or_default()
    }
}

impl From<VisualColours> for String {
    fn from(colours: VisualColours) -> Self {
        colours.name()
    }
}

impl VisualColours {
    /// The ready ones (not the user's own).
    pub const ALL: [VisualColours; 6] = [
        VisualColours::Own,
        VisualColours::Accent,
        VisualColours::Rainbow,
        VisualColours::Winamp,
        VisualColours::Fire,
        VisualColours::Cover,
    ];

    pub fn name(self) -> String {
        let name = match self {
            VisualColours::Own => "own",
            VisualColours::Accent => "accent",
            VisualColours::Rainbow => "rainbow",
            VisualColours::Winamp => "winamp",
            VisualColours::Fire => "fire",
            VisualColours::Cover => "cover",
            VisualColours::Scheme => "scheme",
        };
        name.to_owned()
    }

    pub fn from_name(name: &str) -> Option<Self> {
        // An older version's own colour: the scheme now.
        if name == "scheme" || parse_hex(name).is_some() {
            return Some(VisualColours::Scheme);
        }
        Self::ALL.into_iter().find(|c| c.name() == name)
    }

    pub fn label(self) -> &'static str {
        match self {
            VisualColours::Own => tr!(
                "Each visualization's own",
                "Свои у каждой визуализации"
            ),
            VisualColours::Accent => tr!("Of the accent", "Из цвета акцента"),
            VisualColours::Rainbow => tr!("Rainbow", "Радуга"),
            VisualColours::Winamp => tr!("Winamp", "Как в Winamp"),
            VisualColours::Fire => tr!("Fire", "Огонь"),
            VisualColours::Cover => tr!("Of the cover", "Из обложки"),
            VisualColours::Scheme => tr!("Your own scheme", "Своя схема"),
        }
    }
}

/// Winamp's spectrum, by the level: green, yellow, red.
const WINAMP_STOPS: [(f32, u32); 3] = [(0.0, 0x1c9e2a), (0.55, 0xd9cf26), (1.0, 0xe2311d)];
/// Fire, by the level: a dark red, orange, yellow.
const FIRE_STOPS: [(f32, u32); 3] = [(0.0, 0x5e0b02), (0.5, 0xe2520c), (1.0, 0xffdc55)];

/// A visualization's own colours: rows at levels from the floor (0) to the
/// top (1), each a gradient across the place (the bass or the left edge
/// first), and the peaks' across; `by_level` as `VisualPalette::by_level`.
struct Scheme {
    rows: &'static [(f32, &'static [u32])],
    peak: &'static [u32],
    by_level: bool,
}

/// The most rows and colours across a scheme may have.
const MOST_ROWS: usize = 16;
const MOST_ACROSS: usize = 7;

/// The colours chosen for each visualization (`VisualColours::Own`), for a
/// dark ground.
fn scheme(visual: Visual) -> Scheme {
    match visual {
        // Dusk: rose at the bass, violet, blue at the treble, out of an
        // indigo floor, paler up the bar (the user's choice of eight, two of
        // them in one: gold and yellow are not to their taste; found wanting
        // before: Winamp's own, a hot neon of pink, orange and gold, a deck's
        // VFD from emerald to cyan, the sky at dawn from amber to blue).
        Visual::Spectrum | Visual::Off => Scheme {
            rows: &[
                (0.0, &[0x3a1e88, 0x3c1e90, 0x2c2498, 0x162c90]),
                (0.3, &[0x9a2c8c, 0x8a30b4, 0x5a40d0, 0x2458c4]),
                (0.6, &[0xff4a6c, 0xf04cb0, 0x9a66ff, 0x3a9cff]),
                (1.0, &[0xffac96, 0xffb0e0, 0xd0bcff, 0xa8e4ff]),
            ],
            peak: &[0xffe0d6, 0xffe0f4, 0xeae0ff, 0xdcf2ff],
            by_level: false,
        },
        // Northern lights from the middle line out: a light periwinkle seam,
        // indigo, teal, emerald, pale mint at the tips (Viridis with its
        // yellow tips before; the seam the user chose then, its dark violet
        // having been too dark; Winamp's, then a sunset before that).
        Visual::Mirror => Scheme {
            rows: &[
                (0.0, &[0x9aaeff]),
                (0.14, &[0x4a50d0]),
                (0.38, &[0x1890b8]),
                (0.62, &[0x1ed8a4]),
                (1.0, &[0xc4ffe4]),
            ],
            peak: &[0xe0fff4],
            by_level: true,
        },
        // A deck's display: azure to pale ice, and red from the 0 dB line
        // up (a meter's green, yellow, orange and red before it).
        Visual::Led => Scheme {
            rows: &[
                (0.0, &[0x1a5cff]),
                (0.4, &[0x1cb4ff]),
                (0.7, &[0x74e6ff]),
                (0.72, &[0xff4a7c]),
                (1.0, &[0xff1f44]),
            ],
            peak: &[0xf0fbff],
            by_level: true,
        },
        // Neon tubes: coral at the bass, pink, violet, blue, cyan, mint at
        // the treble (green, lime, yellow, orange, pink, violet and blue
        // before: the yellow's fill was a muddy olive; the sea's turquoise
        // and azure alone, then amber alone, were found out of place).
        Visual::Curve => Scheme {
            rows: &[
                (0.0, &[0x5a1420, 0x5a0a3c, 0x380e6a, 0x14246e, 0x063e5a, 0x065040]),
                (1.0, &[0xff5a5a, 0xff3fa4, 0xb450ff, 0x5a80ff, 0x2ed0ff, 0x36ffb8]),
            ],
            peak: &[0xffe0dc, 0xffdcf0, 0xf0dcff, 0xdce4ff, 0xd8f6ff, 0xdcfff0],
            by_level: false,
        },
        // Turquoise at the bass, mint, fresh green at the treble. (An acid
        // neon of mint, lime and lemon before, which the user had come back
        // to after moonlit ice, embers and a neon of coral to violet; its
        // lemon end, dim on the quiet treble, was a muddy olive.)
        Visual::Ridges => Scheme {
            rows: &[
                (0.0, &[0x06404a, 0x0a4a3a, 0x1e5a14]),
                (1.0, &[0x2ee6ff, 0x3dffb0, 0xa0ff5a]),
            ],
            peak: &[0xe0fbff, 0xe0fff4, 0xf0ffe0],
            by_level: false,
        },
        // Silk: coral bass in front, magenta, violet at the back (coral,
        // orange and gold before; the gold, dim at the back, was olive).
        Visual::Strata => Scheme {
            rows: &[
                (0.0, &[0x4a0e26, 0x4a0e46, 0x2a1460]),
                (1.0, &[0xff5a6e, 0xff4fae, 0xaa7aff]),
            ],
            peak: &[0xffe0e4, 0xffdcf0, 0xeee4ff],
            by_level: false,
        },
        // Wings at dusk: azure along the leading edge, indigo, violet, rose
        // at the short feathers inside.
        Visual::Wings => Scheme {
            rows: &[
                (0.0, &[0x0c2e66, 0x1a2070, 0x34145e, 0x4c0e3e]),
                (1.0, &[0x46b8ff, 0x6f7dff, 0xb866ff, 0xff5cae]),
            ],
            peak: &[0xe2f4ff, 0xe6e8ff, 0xf2e4ff, 0xffe2f0],
            by_level: false,
        },
        // Dusk by the level: midnight, blue, violet, rose, near white (a
        // thermal camera's before: violet, crimson, orange, pale yellow).
        Visual::Spectrogram => Scheme {
            rows: &[
                (0.0, &[0x121648]),
                (0.28, &[0x3438c4]),
                (0.52, &[0x9a48ee]),
                (0.78, &[0xff62b0]),
                (1.0, &[0xfff0f4]),
            ],
            peak: &[0xffffff],
            by_level: true,
        },
        // Outrun: the sun from yellow to hot pink, the grid cyan at the
        // sides and magenta in the middle.
        Visual::Synthwave => Scheme {
            rows: &[
                (0.0, &[0x2a0a5a, 0x3a0a4a, 0x2a0a5a]),
                (0.45, &[0xff2a8a, 0xff2a8a, 0xff2a8a]),
                (0.85, &[0x3ad8ff, 0xff3cd0, 0x3ad8ff]),
                (1.0, &[0xffe45c, 0xffb04a, 0xffe45c]),
            ],
            peak: &[0xfff2c8],
            by_level: false,
        },
        // Hyperspace: blue at the bottom (the bass), cyan to the sides,
        // violet and rose at the top (the treble), the heads white (paler
        // before, azure, ice and lilac, and near to grey).
        Visual::Hyperspace => Scheme {
            rows: &[
                (0.0, &[0x081a58, 0x083a5c, 0x26145e, 0x4a1048]),
                (1.0, &[0x3a7dff, 0x4fdcff, 0x9a7cff, 0xff7ad2]),
            ],
            peak: &[0xe4f0ff, 0xf0fcff, 0xf0e8ff, 0xffeaf8],
            by_level: false,
        },
        // Space battle: the bolts' colours, red for the bass, orange, green,
        // blue, violet for the treble.
        Visual::Battle => Scheme {
            rows: &[
                (0.0, &[0x5a0808, 0x5a2a06, 0x0a4a14, 0x0a285a, 0x380a5a]),
                (1.0, &[0xff2a2a, 0xff9a2a, 0x3dff4a, 0x2f8cff, 0xc04dff]),
            ],
            peak: &[0xffe4e0, 0xfff0dc, 0xe4ffe4, 0xe0eeff, 0xf4e4ff],
            by_level: false,
        },
        // Star gate: the film's dyes, of which a part is seen at a time:
        // red, orange, yellow, green, cyan, blue, magenta.
        Visual::StarGate => Scheme {
            rows: &[
                (
                    0.0,
                    &[0x5a0610, 0x5a2204, 0x5a4606, 0x06481e, 0x06405a, 0x0e145e, 0x4a0650],
                ),
                (
                    1.0,
                    &[0xff2a2a, 0xff8420, 0xffe23c, 0x3cff78, 0x2ad4ff, 0x3f5cff, 0xf03cff],
                ),
            ],
            peak: &[0xffe8d8, 0xfff8e0, 0xe8fff4, 0xe0f0ff, 0xffe4ff],
            by_level: false,
        },
        // An electric arc: cyan at the ends, violet at the core.
        Visual::Lightning => Scheme {
            rows: &[
                (0.0, &[0x10306a, 0x2a1a6a, 0x10306a]),
                (1.0, &[0x5fdcff, 0xb08cff, 0x5fdcff]),
            ],
            peak: &[0xf0f6ff],
            by_level: false,
        },
        // Psychedelic: rose, violet, blue, aqua.
        Visual::Vortex => Scheme {
            rows: &[
                (0.0, &[0x4a0a30, 0x2c1260, 0x10225e, 0x063a4a]),
                (1.0, &[0xff4f9e, 0xb45cff, 0x4f74ff, 0x48ccff]),
            ],
            peak: &[0xffffff],
            by_level: false,
        },
        // Flames: embers, red, orange, yellow, white-hot.
        Visual::Fire => Scheme {
            rows: &[
                (0.0, &[0x2a0802]),
                (0.3, &[0x9e1e04]),
                (0.55, &[0xe85a0a]),
                (0.8, &[0xffb22a]),
                (1.0, &[0xfff2b0]),
            ],
            peak: &[0xfff8e6],
            by_level: true,
        },
        // A firework's salts, the pinks and blues of them: strontium's rose,
        // coral, violet, copper's blue, aqua (a rainbow with sodium's gold
        // and barium's green before).
        Visual::Fireworks => Scheme {
            rows: &[
                (0.0, &[0x5a0a18, 0x5a1c10, 0x4a0a4a, 0x260a5a, 0x0a1c5a, 0x063c52]),
                (1.0, &[0xff3b5f, 0xff7a5a, 0xff4fc8, 0xa45cff, 0x4a86ff, 0x4fe0ff]),
            ],
            peak: &[0xffe2e6, 0xfff2d2, 0xe0ffea, 0xdcefff, 0xf2e0ff],
            by_level: false,
        },
        // The aurora's own: green, teal, violet and rose higher up.
        Visual::Aurora => Scheme {
            rows: &[
                (0.0, &[0x0a4a2a, 0x0a4646, 0x2a1660, 0x4a1040]),
                (1.0, &[0x48ff9c, 0x38ecdc, 0x9a78ff, 0xff64c0]),
            ],
            peak: &[0xdcffe9, 0xd9fffa, 0xe8e0ff, 0xffdcf0],
            by_level: false,
        },
        // A garland's lamps: berry red, pink, violet, blue, ice, mint.
        Visual::NewYear => Scheme {
            rows: &[
                (0.0, &[0x5a0a1a, 0x560c3a, 0x2c145e, 0x0e2262, 0x083c58, 0x0a4a3a]),
                (1.0, &[0xff3348, 0xff5cb8, 0x9d6bff, 0x4a8cff, 0x52e0ff, 0x4dffb0]),
            ],
            peak: &[0xfff0e2, 0xffe2f2, 0xece2ff, 0xdfeaff, 0xe2faff, 0xe2fff2],
            by_level: false,
        },
        // A dance floor's lamps: rose, magenta, violet, blue, cyan.
        Visual::Disco => Scheme {
            rows: &[
                (0.0, &[0x4a0c38, 0x46105a, 0x2c1468, 0x141c6a, 0x0a3060]),
                (1.0, &[0xff3c7c, 0xff4cc8, 0xa65cff, 0x4c7cff, 0x36ccff]),
            ],
            peak: &[0xffe2ec, 0xffe4f8, 0xf0e6ff, 0xe2eaff, 0xe0f8ff],
            by_level: false,
        },
        // Cherry blossom: rose, pink, lilac.
        Visual::Spring => Scheme {
            rows: &[
                (0.0, &[0x5a1440, 0x5a1a50, 0x3e1c62, 0x2a2264]),
                (1.0, &[0xff6f9f, 0xff8cc2, 0xf08cf0, 0xb79aff]),
            ],
            peak: &[0xffeaf0, 0xfff0f8, 0xfbeaff, 0xf0ecff],
            by_level: false,
        },
        // Wild flowers: poppy, rose, mallow, violet, cornflower, sky.
        Visual::Summer => Scheme {
            rows: &[
                (0.0, &[0x5a1024, 0x5a1440, 0x421a64, 0x1c2a70, 0x0c3c6a]),
                (1.0, &[0xff4f6a, 0xff6ab8, 0xb878ff, 0x5a7cff, 0x58c4ff]),
            ],
            peak: &[0xffe6ea, 0xffe8f6, 0xf2e8ff, 0xe4eaff, 0xe4f6ff],
            by_level: false,
        },
        // Turning leaves: crimson, vermilion, orange, coral, rose, plum.
        Visual::Autumn => Scheme {
            rows: &[
                (0.0, &[0x5a0c2c, 0x64142a, 0x6a1c26, 0x641434, 0x561044, 0x3c1660]),
                (1.0, &[0xff3a48, 0xff5a2c, 0xff8a2e, 0xff6e52, 0xff5088, 0xc86ce8]),
            ],
            peak: &[0xffe0da, 0xffe4d2, 0xffecd8, 0xffe4dc, 0xffe0ec, 0xf6e4ff],
            by_level: false,
        },
        // Silk: rose in the middle (the bass), violet, blue at the sides.
        Visual::Cloth => Scheme {
            rows: &[
                (0.0, &[0x4a1040, 0x2a1a5e, 0x0c2c56]),
                (1.0, &[0xff4fae, 0x9268ff, 0x3f9cff]),
            ],
            peak: &[0xffe0f2, 0xece6ff, 0xdceeff],
            by_level: false,
        },
        // A pond at night: blue on the bass, azure, violet, rose on the
        // treble.
        Visual::Ripples => Scheme {
            rows: &[
                (0.0, &[0x0a1c4a, 0x0a2c50, 0x221a55, 0x3a1040]),
                (1.0, &[0x3a80ff, 0x4cc4ff, 0xa488ff, 0xff78c4]),
            ],
            peak: &[0xe0ebff, 0xe4f6ff, 0xeee8ff, 0xffe2f2],
            by_level: false,
        },
        // Marbling paints: a deep ultramarine, violet and plum,
        // cornflower, lilac and orchid, a pale lavender, white veins.
        Visual::Marble => Scheme {
            rows: &[
                (0.0, &[0x0e1048, 0x1e0c4a, 0x340a40]),
                (0.3, &[0x2236c8, 0x5a22c0, 0x9a1ea8]),
                (0.65, &[0x6a8cff, 0xb07cff, 0xe878e0]),
                (1.0, &[0xdde4ff, 0xf0e0ff, 0xffe0f6]),
            ],
            peak: &[0xffffff],
            by_level: false,
        },
        // Sand from copper at the ends to gold in the centre, on a plate
        // that glows violet and teal where it swings (the lowest levels).
        Visual::Sand => Scheme {
            rows: &[
                (0.0, &[0x4a1a6e, 0x2a2a8c, 0x4a1a6e]),
                (0.24, &[0x7a1a52, 0x0a6a78, 0x7a1a52]),
                (0.45, &[0x9a4424, 0xa5701c, 0x9a4424]),
                (1.0, &[0xff854e, 0xffdc84, 0xff854e]),
            ],
            peak: &[0xffecd4, 0xfff9df, 0xffecd4],
            by_level: false,
        },
        // Satin ribbons: rose for the bass, orchid, violet, blue, azure for
        // the treble.
        Visual::Ribbons => Scheme {
            rows: &[
                (0.0, &[0x3c0a2c, 0x34104a, 0x1e1450, 0x0e1c52, 0x082c4c]),
                (0.5, &[0xc42a72, 0x9a36c4, 0x6246d2, 0x2f5cd8, 0x1f86c8]),
                (1.0, &[0xff5fa0, 0xe078ff, 0xa184ff, 0x6a9cff, 0x5cd8ff]),
            ],
            peak: &[0xffe4f0, 0xfbe6ff, 0xf0eaff, 0xe4eeff, 0xe0f8ff],
            by_level: false,
        },
        // Light in three bands: an electric blue bass, a hot coral middle,
        // a treble of pale ice.
        Visual::Waveform => Scheme {
            rows: &[
                (0.0, &[0x141c6e, 0x5e1230, 0x1c5a66]),
                (1.0, &[0x3a5cff, 0xff5a5f, 0x9af4ff]),
            ],
            peak: &[0xd0dcff, 0xffe2c8, 0xffffff],
            by_level: false,
        },
        // An oscilloscope's green phosphor, brighter as it swings.
        Visual::Scope => Scheme {
            rows: &[(0.0, &[0x0a7a3c]), (0.55, &[0x2ee87e]), (1.0, &[0xa8ffc8])],
            peak: &[0xf0fff6],
            by_level: true,
        },
        // The left channel azure, the right rose, what is of both violet.
        Visual::Goniometer => Scheme {
            rows: &[
                (0.0, &[0x0a4a86, 0x4a2a9a, 0x86205e]),
                (0.55, &[0x2a9cff, 0x9a6cff, 0xff4f9a]),
                (1.0, &[0x8ad8ff, 0xd0b8ff, 0xffa0cc]),
            ],
            peak: &[0xe6f6ff, 0xf6f0ff, 0xffe8f2],
            by_level: false,
        },
        // A colour wheel round the twelve notes.
        Visual::Chroma => Scheme {
            rows: &[
                (
                    0.0,
                    &[0x591b1b, 0x59401b, 0x40541b, 0x1b5438, 0x1b4659, 0x2a2559, 0x512059],
                ),
                (
                    1.0,
                    &[0xff4d4d, 0xffb84d, 0xb8f04d, 0x4df0a0, 0x4dc8ff, 0x7a6bff, 0xe85dff],
                ),
            ],
            peak: &[0xffffff],
            by_level: false,
        },
        // Stage light on the keys: cyan, blue, orchid up the keyboard.
        Visual::Piano => Scheme {
            rows: &[
                (0.0, &[0x0e3e58, 0x22285e, 0x44205a]),
                (1.0, &[0x3ddcff, 0x7a84ff, 0xdc72ff]),
            ],
            peak: &[0xffffff],
            by_level: false,
        },
        // The harp: rose at the bass through violet to azure (copper and
        // gold before, which the user did not care for).
        Visual::Harp => Scheme {
            rows: &[
                (0.0, &[0x5a1838, 0x451c5c, 0x2a2668, 0x123e60]),
                (1.0, &[0xff5e98, 0xd66cff, 0x8a86ff, 0x4ed2ff]),
            ],
            peak: &[0xffe6f0, 0xf6eaff, 0xe6f6ff],
            by_level: false,
        },
        // The strings: bronze wound ones, then gold, the plain steel ones.
        Visual::Strings => Scheme {
            rows: &[
                (0.0, &[0x5a2a08, 0x5a400a, 0x3e4450]),
                (1.0, &[0xff9a3c, 0xffd36b, 0xe4eeff]),
            ],
            peak: &[0xfff6e0],
            by_level: false,
        },
    }
}

/// A scheme's colours as shown, laid out to be looked up fast.
#[derive(Clone, Copy, Debug, PartialEq)]
struct OwnShades {
    levels: [f32; MOST_ROWS],
    rows: [[Color32; MOST_ACROSS]; MOST_ROWS],
    across: [usize; MOST_ROWS],
    count: usize,
    peak: [Color32; MOST_ACROSS],
    peaks: usize,
    by_level: bool,
}

impl OwnShades {
    fn of(visual: Visual) -> OwnShades {
        let s = scheme(visual);
        let mut o = OwnShades {
            levels: [0.0; MOST_ROWS],
            rows: [[Color32::BLACK; MOST_ACROSS]; MOST_ROWS],
            across: [1; MOST_ROWS],
            count: s.rows.len().min(MOST_ROWS),
            peak: [Color32::BLACK; MOST_ACROSS],
            peaks: s.peak.len().clamp(1, MOST_ACROSS),
            by_level: s.by_level,
        };
        for (i, (level, colours)) in s.rows.iter().take(MOST_ROWS).enumerate() {
            o.levels[i] = *level;
            o.across[i] = colours.len().clamp(1, MOST_ACROSS);
            for (j, &c) in colours.iter().take(MOST_ACROSS).enumerate() {
                o.rows[i][j] = hex(c);
            }
        }
        for (j, &c) in s.peak.iter().take(MOST_ACROSS).enumerate() {
            o.peak[j] = hex(c);
        }
        o
    }

    /// The user's `scheme` laid out as `layout` says, a colour too dark for
    /// the display lightened (`LEAST_LIGHT`).
    fn of_user(scheme: VisualScheme, layout: SchemeLayout) -> OwnShades {
        let [low, middle, high] = scheme.shown();
        let floor = |c: Color32| mix(c, Color32::BLACK, SCHEME_FLOOR);
        let mut o = OwnShades {
            levels: [0.0; MOST_ROWS],
            rows: [[Color32::BLACK; MOST_ACROSS]; MOST_ROWS],
            across: [1; MOST_ROWS],
            count: 0,
            peak: [Color32::BLACK; MOST_ACROSS],
            peaks: 1,
            by_level: layout == SchemeLayout::Level,
        };
        let mut row = |level: f32, colours: &[Color32]| {
            let i = o.count;
            o.levels[i] = level;
            o.across[i] = colours.len();
            o.rows[i][..colours.len()].copy_from_slice(colours);
            o.count += 1;
        };
        // The lights: the chosen one, else each colour's pale tint across.
        let mut lights = [Color32::BLACK; MOST_ACROSS];
        let mut put = |shades: &[Color32]| {
            for (to, &c) in lights.iter_mut().zip(shades) {
                *to = scheme.light(c);
            }
            shades.len().min(MOST_ACROSS)
        };
        let peaks = match layout {
            SchemeLayout::Across => {
                let top = [low, middle, high];
                row(0.0, &top.map(floor));
                row(1.0, &top);
                put(&top)
            }
            SchemeLayout::Level => {
                row(LEVEL_STOPS[0], &[floor(low)]);
                row(LEVEL_STOPS[1], &[low]);
                row(LEVEL_STOPS[2], &[middle]);
                row(LEVEL_STOPS[3], &[high]);
                put(&[high])
            }
            SchemeLayout::Symmetric => {
                let sides = [low, middle, low];
                row(0.0, &sides.map(floor));
                row(SYMMETRIC_TOP, &sides);
                row(1.0, &[high, mix(middle, high, 0.5), high]);
                put(&[high, middle, high])
            }
            SchemeLayout::Ring => {
                // Note n of 12 at n / 11 across: the place is first made the
                // way round the ring (B 11/12 of it), then sampled at as
                // many points as a row holds.
                let ring = [low, middle, high, low];
                let top: [Color32; MOST_ACROSS] = std::array::from_fn(|j| {
                    let place = j as f32 / (MOST_ACROSS - 1) as f32;
                    along_colours(&ring, place * 11.0 / 12.0)
                });
                row(0.0, &top.map(floor));
                row(1.0, &top);
                put(&top)
            }
        };
        o.peaks = peaks.max(1);
        o.peak = lights;
        o
    }

    fn at(&self, level: f32, place: f32) -> Color32 {
        let row = |i: usize| along_colours(&self.rows[i][..self.across[i]], place);
        let n = self.count;
        if n < 2 {
            return row(0);
        }
        let i = (0..n - 1)
            .position(|i| level <= self.levels[i + 1])
            .unwrap_or(n - 2);
        let (a, b) = (self.levels[i], self.levels[i + 1]);
        mix(row(i), row(i + 1), ((level - a) / (b - a).max(1e-6)).clamp(0.0, 1.0))
    }

    fn peak(&self, place: f32) -> Color32 {
        along_colours(&self.peak[..self.peaks], place)
    }
}

/// The colour at `place` (0 to 1) of a gradient through `colours`, evenly
/// spaced.
fn along_colours(colours: &[Color32], place: f32) -> Color32 {
    let n = colours.len();
    if n < 2 {
        return colours.first().copied().unwrap_or(Color32::BLACK);
    }
    let x = place.clamp(0.0, 1.0) * (n - 1) as f32;
    let i = (x as usize).min(n - 2);
    mix(colours[i], colours[i + 1], x - i as f32)
}

/// The visualization's colours in use: a colour for a height and a place
/// across (`at`), and the peaks' (`peak`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VisualPalette {
    pub colours: VisualColours,
    /// The shades of the accent: the floor, the top, the peaks.
    low: Color32,
    high: Color32,
    peak: Color32,
    /// The cover's colours made readable on the ground (`Cover`; none: no
    /// cover, the accent's shades).
    cover: Option<[Color32; 3]>,
    /// The visualization's own colours or the user's scheme laid out for
    /// it (`Own`, `Scheme`: `with_own`; none: the accent's shades).
    own: Option<OwnShades>,
    /// The user's scheme (`Scheme`).
    scheme: VisualScheme,
}

impl VisualPalette {
    /// The colours tell the level (Winamp's, fire), not only the height:
    /// a waveform's column, a scope's line are coloured by their loudness.
    pub fn by_level(self) -> bool {
        match self.colours {
            VisualColours::Winamp | VisualColours::Fire => true,
            VisualColours::Own | VisualColours::Scheme => self.own.is_some_and(|o| o.by_level),
            _ => false,
        }
    }

    /// The colour at `level` (0: the floor, 1: the top) and `place`
    /// across (0: the lowest band or the left edge, 1: the highest or the
    /// right edge).
    pub fn at(self, level: f32, place: f32) -> Color32 {
        let level = level.clamp(0.0, 1.0);
        match self.colours {
            VisualColours::Own | VisualColours::Scheme => match &self.own {
                Some(own) => own.at(level, place),
                None => mix(self.low, self.high, level),
            },
            VisualColours::Accent => mix(self.low, self.high, level),
            VisualColours::Rainbow => {
                let hue = rainbow(place);
                mix(
                    mix(hue, Color32::BLACK, 0.3),
                    mix(hue, Color32::WHITE, 0.2),
                    level,
                )
            }
            VisualColours::Winamp => along(&WINAMP_STOPS, level),
            VisualColours::Fire => along(&FIRE_STOPS, level),
            // The cover's colours as they are at the top (mixed with white
            // there too, they had looked pale).
            VisualColours::Cover => match self.cover {
                Some(colours) => {
                    let hue = across(colours, place);
                    mix(mix(hue, Color32::BLACK, 0.35), hue, level)
                }
                None => mix(self.low, self.high, level),
            },
        }
    }

    /// The peaks' colour at `place`.
    pub fn peak(self, place: f32) -> Color32 {
        match self.colours {
            VisualColours::Own | VisualColours::Scheme => match &self.own {
                Some(own) => own.peak(place),
                None => self.peak,
            },
            VisualColours::Accent => self.peak,
            VisualColours::Cover => match self.cover {
                Some(colours) => mix(across(colours, place), Color32::WHITE, 0.55),
                None => self.peak,
            },
            VisualColours::Rainbow => mix(rainbow(place), Color32::WHITE, 0.55),
            VisualColours::Winamp => hex(0xd8d8d8),
            VisualColours::Fire => hex(0xfff0c0),
        }
    }
}

/// The rainbow's colour at `place` (0: red, 1: violet).
fn rainbow(place: f32) -> Color32 {
    let hue = place.clamp(0.0, 1.0) * 280.0;
    // HSV at a saturation of 0.8 and full value.
    let (s, v) = (0.8, 1.0);
    let c = v * s;
    let x = c * (1.0 - ((hue / 60.0) % 2.0 - 1.0).abs());
    let (r, g, b) = match (hue / 60.0) as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = v - c;
    let to = |u: f32| ((u + m) * 255.0).round() as u8;
    rgb(to(r), to(g), to(b))
}

/// The colour at `place` (0 to 1) of a gradient through `colours`, each
/// held a while about its own place: two far apart on the wheel have a grey
/// between them, which is kept narrow.
fn across(colours: [Color32; 3], place: f32) -> Color32 {
    let place = place.clamp(0.0, 1.0) * 2.0;
    let (a, b, t) = if place <= 1.0 {
        (colours[0], colours[1], place)
    } else {
        (colours[1], colours[2], place - 1.0)
    };
    mix(a, b, smooth((t - 0.5) * 1.6 + 0.5))
}

/// The colour at `t` (0 to 1) of a gradient of `stops`.
fn along(stops: &[(f32, u32)], t: f32) -> Color32 {
    let i = stops
        .windows(2)
        .position(|w| t <= w[1].0)
        .unwrap_or(stops.len() - 2);
    let ((a, ca), (b, cb)) = (stops[i], stops[i + 1]);
    mix(hex(ca), hex(cb), ((t - a) / (b - a)).clamp(0.0, 1.0))
}

/// A view's icon in `own` colour (none: the accent in use), a shade
/// deeper on a light ground as the accent is.
pub fn icon_colour(own: Option<Accent>) -> Color32 {
    match own {
        None => accent(),
        Some(a) => {
            let p = current();
            let base = a.base(p.theme);
            if p.dark {
                base
            } else {
                mix(base, Color32::BLACK, 0.12)
            }
        }
    }
}

/// The colours of `visual` in use: the cover's (`set_cover`) or the
/// visualization's own (`scheme`) when they are chosen.
pub fn visual_for(visual: Visual) -> VisualPalette {
    let mut v = with_own(current().visual, visual);
    if v.colours == VisualColours::Cover {
        v.cover = cover().map(|c| c.map(vivid_readable));
    }
    v
}

/// `v` with `visual`'s own colours, or the user's scheme laid out for
/// it, when they are chosen (also for the settings' swatch).
pub fn with_own(mut v: VisualPalette, visual: Visual) -> VisualPalette {
    match v.colours {
        VisualColours::Own => v.own = Some(OwnShades::of(visual)),
        VisualColours::Scheme => {
            v.own = Some(OwnShades::of_user(v.scheme, layout_of(visual)));
        }
        _ => {}
    }
    v
}

/// The cover's colours as `visual` would show them, for the settings'
/// swatch: with no cover heard, a sample of three.
pub fn with_cover(mut v: VisualPalette) -> VisualPalette {
    const SAMPLE: [Color32; 3] = [hex(0xd0487a), hex(0x7a5cf0), hex(0x2fb2c4)];
    v.cover = Some(cover().unwrap_or(SAMPLE).map(vivid_readable));
    v
}

/// The colours of the cover heard, as `cover_colours` found them (none:
/// no cover).
static COVER: RwLock<Option<[Color32; 3]>> = RwLock::new(None);

/// The cover heard has these colours from now on (`CoverFade` moves them).
pub fn set_cover(colours: Option<[Color32; 3]>) {
    if let Ok(mut cover) = COVER.write() {
        *cover = colours;
    }
}

fn cover() -> Option<[Color32; 3]> {
    COVER.read().ok().and_then(|c| *c)
}

/// The colours of the cover heard as they are now (none: no cover), for
/// the scheme taken from them.
pub fn cover_heard() -> Option<[Color32; 3]> {
    cover()
}

/// `c` mixed with white as little as brings its luminance to `bound`.
fn lightened(c: Color32, bound: f32) -> Color32 {
    let (mut a, mut b) = (0.0f32, 1.0f32);
    for _ in 0..14 {
        let t = (a + b) / 2.0;
        if luminance(mix(c, Color32::WHITE, t)) >= bound {
            b = t;
        } else {
            a = t;
        }
    }
    mix(c, Color32::WHITE, b)
}

/// Three colours that stand for a cover of `pixels`: its dominant colour,
/// then two accents, which may be small (a title, a lamp, an eye). Greys are
/// left out while the cover has a colour: a cover's ground is mostly near
/// black, and the display is dark already; lightened to be read there, it
/// was the grey the user saw in place of the cover's colours.
///
/// In Oklch, each pixel by its chroma as the display would show it
/// (`shown_chroma`), near black ones counting less (`seen`):
/// - the dominant colour is the hue whose neighbourhood (`HUE_NEAR`) holds
///   the most colour: its area first, its chroma less (`Hues::dominant`);
/// - an accent is another hue, at least `HUE_APART` from those taken, by
///   its vividness first and its area little (`AREA_POWER`), from
///   `LEAST_ACCENT` of the picture up;
/// - each is the mean of the most vivid quarter of its hue (`Family`), not
///   of all of it: the mean of a gold with its shadows is a mud.
///
/// An accent missing is a lighter shade of the dominant colour. A cover with
/// hardly any colour (`LEAST_COLOUR`) has its light grey, cast and all, as
/// the dominant one, and what colour there is as the accents. None for a
/// picture without pixels (transparent).
///
/// The ways before: means of RGB buckets mixed with white (grey on most
/// covers); the hue wheel's peaks made vivid whatever they were (three
/// golds for a dark grey cover with a gold title); k-means clusters, the
/// ground and the light among the three (two greys of three).
pub fn cover_colours(pixels: &[Color32]) -> Option<[Color32; 3]> {
    const SAMPLES: usize = 8192;
    // An odd step: an even one reads the same columns of every row.
    let step = (pixels.len() / SAMPLES) | 1;
    let points: Vec<Oklch> = pixels
        .iter()
        .step_by(step)
        .filter(|p| p.a() >= 128)
        .map(|&p| Oklch::of(p))
        .collect();
    if points.is_empty() {
        return None;
    }
    let hues = Hues::of(&points);
    let mut taken: Vec<Oklch> = Vec::with_capacity(3);
    let dominant = hues.dominant();
    if hues.coloured < LEAST_COLOUR || dominant.is_none() {
        taken.push(light_grey(&points));
    } else if let Some(d) = dominant {
        taken.push(d.colour);
    }
    let grey = taken[0].c < GREY;
    let mut accents: Vec<Oklch> = Vec::with_capacity(2);
    while accents.len() < 2 {
        let others: Vec<f32> = taken
            .iter()
            .filter(|_| !grey)
            .chain(&accents)
            .map(|c| c.h)
            .collect();
        match hues.accent(&others) {
            Some(a) => accents.push(a.colour),
            None => break,
        }
    }
    let base = taken[0];
    let lighter = |by: f32| {
        let l = (base.l.max(SHOWN_L) + by).min(0.95);
        // As light falls on things: a red goes to orange, a blue to cyan,
        // rather than to pink and lilac.
        let h = match base.h {
            h if !(100.0..330.0).contains(&h) => h + by * 120.0,
            h if h > 215.0 => h - by * 120.0,
            h => h,
        };
        Oklch { l, c: shown_chroma(base) * (1.0 - by), h }
    };
    let three = match accents[..] {
        [] => [base, lighter(0.1), lighter(0.2)],
        [a] => [base, lighter(0.12), a],
        // The nearer hue in the middle: a smoother way across.
        [a, b, ..] if grey || hue_apart(a.h, base.h) <= hue_apart(b.h, base.h) => [base, a, b],
        [a, b, ..] => [base, b, a],
    };
    Some(three.map(|c| named(c).rgb()))
}

/// Oklab's lightness of a grey at the darkest the display shows a cover's
/// colour (`READABLE`).
const SHOWN_L: f32 = 0.543;
/// Under this chroma, as shown, a colour is a grey.
const GREY: f32 = 0.014;
/// The bins of the hue wheel.
const HUE_BINS: usize = 72;
/// How far from its middle a hue's neighbourhood goes, in degrees.
const HUE_NEAR: f32 = 18.0;
/// How far apart two colours taken are, in degrees.
const HUE_APART: f32 = 32.0;
/// The least share of the picture an accent takes: under it, a JPEG's
/// specks.
const LEAST_ACCENT: f32 = 0.003;
/// The least share of coloured pixels for the dominant colour to be one of
/// them, not grey.
const LEAST_COLOUR: f32 = 0.05;
/// How little an accent's area counts beside its vividness.
const AREA_POWER: f32 = 0.3;

/// The chroma `p` has once light enough for the display: lightened as by
/// more light falling on it, Oklab's three scaled alike.
fn shown_chroma(p: Oklch) -> f32 {
    p.c * (SHOWN_L / p.l.max(0.05)).max(1.0)
}

/// `c` with a pale colour made plainer: a large pale sky is called blue, a
/// small patch of its very colour looks grey. Greys and vivid colours stay.
fn named(c: Oklch) -> Oklch {
    const PLAIN: f32 = 0.11;
    if c.c < GREY || c.c >= PLAIN {
        return c;
    }
    let t = ((c.c - GREY) / 0.012).min(1.0);
    let plain = PLAIN * (c.c / PLAIN).sqrt();
    Oklch { c: c.c + (plain - c.c) * t, ..c }
}

/// How much a pixel counts as coloured, by its chroma as shown. The darker
/// it is, the more chroma it takes: a pale sky is seen as blue, a dark grey
/// with as much of it is not (counted whole, the large ground of a gold
/// title took the first place, a grey again).
fn tinted(p: Oklch) -> f32 {
    let dark = (1.0 - p.l / SHOWN_L).max(0.0);
    smooth((shown_chroma(p) - GREY - 0.026 * dark) / (0.012 + 0.05 * dark))
}

/// 0 to 1 with soft ends, held out of them.
fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// How much of a pixel's colour is seen: none of a near black one's (what
/// a JPEG makes of it is noise), all from a dark one up.
fn seen(p: Oklch) -> f32 {
    smooth((p.l - 0.12) / 0.23)
}

/// A hue of a cover: its colour (the mean of its most vivid quarter) and
/// its share of the picture.
struct Family {
    colour: Oklch,
    share: f32,
    vivid: f32,
}

/// A cover's coloured pixels by hue.
struct Hues {
    /// Each bin's pixels: the colour, its chroma as shown, how much it is
    /// seen.
    bins: Vec<Vec<(Oklch, f32, f32)>>,
    /// All the pixels, the grey ones too.
    total: f32,
    /// The share of the coloured ones.
    coloured: f32,
}

impl Hues {
    fn of(points: &[Oklch]) -> Hues {
        let mut bins = vec![Vec::new(); HUE_BINS];
        let mut coloured = 0.0;
        for &p in points {
            let chroma = shown_chroma(p);
            let seen = seen(p) * tinted(p);
            if seen <= 0.0 {
                continue;
            }
            let bin = (p.h / 360.0 * HUE_BINS as f32) as usize % HUE_BINS;
            bins[bin].push((p, chroma, seen));
            coloured += seen;
        }
        let total = points.len() as f32;
        Hues { bins, total, coloured: coloured / total }
    }

    /// The middle of a bin, in degrees.
    fn middle(bin: usize) -> f32 {
        (bin as f32 + 0.5) * 360.0 / HUE_BINS as f32
    }

    /// The pixels about `hue`, none nearer to one of `others` than half
    /// the least way between two.
    fn about(&self, hue: f32, others: &[f32]) -> impl Iterator<Item = &(Oklch, f32, f32)> {
        self.bins
            .iter()
            .enumerate()
            .filter(move |&(i, _)| {
                let h = Self::middle(i);
                hue_apart(h, hue) <= HUE_NEAR
                    && others.iter().all(|&o| hue_apart(h, o) >= HUE_APART * 0.7)
            })
            .flat_map(|(_, b)| b)
    }

    fn family(&self, hue: f32, others: &[f32]) -> Option<Family> {
        let mut all: Vec<&(Oklch, f32, f32)> = self.about(hue, others).collect();
        if all.is_empty() {
            return None;
        }
        let area: f32 = all.iter().map(|p| p.2).sum();
        all.sort_by(|a, b| (b.1 * b.2).total_cmp(&(a.1 * a.2)));
        let (mut sum, mut weight, mut vivid) = ([0.0f32; 3], 0.0f32, 0.0f32);
        for (p, chroma, seen) in all {
            for (s, v) in sum.iter_mut().zip(p.lab()) {
                *s += v * seen;
            }
            vivid += chroma * seen;
            weight += seen;
            if weight >= area * 0.25 {
                break;
            }
        }
        Some(Family {
            colour: Oklch::from_lab(sum.map(|s| s / weight)),
            share: area / self.total,
            vivid: vivid / weight,
        })
    }

    /// The hue taking the most of the picture, its area weighed by the square
    /// root of its chroma: by the chroma itself, an olive dragon won over
    /// the pale blue sky all round it.
    fn dominant(&self) -> Option<Family> {
        let mass = |hue: f32| self.about(hue, &[]).map(|p| p.1.sqrt() * p.2).sum::<f32>();
        let (hue, most) = (0..HUE_BINS)
            .map(|i| (Self::middle(i), mass(Self::middle(i))))
            .max_by(|a, b| a.1.total_cmp(&b.1))?;
        if most <= 0.0 { None } else { self.family(hue, &[]) }
    }

    /// The most vivid hue apart from `others`, by its chroma on the cover
    /// itself as much as by that shown: lightened for the display, a black
    /// jacket with a scan's green cast (`#0D170B`) was a rich green on a
    /// blue cover.
    fn accent(&self, others: &[f32]) -> Option<Family> {
        const LEAST_VIVID: f32 = 0.06;
        const LEAST_SEEN: f32 = 0.04;
        let score = |f: &Family| {
            let apart = others.iter().map(|&o| hue_apart(f.colour.h, o)).fold(90.0, f32::min);
            (f.vivid * f.colour.c).sqrt() * f.share.powf(AREA_POWER) * (0.5 + apart / 180.0)
        };
        (0..HUE_BINS)
            .filter_map(|i| self.family(Self::middle(i), others))
            .filter(|f| f.share >= LEAST_ACCENT && f.vivid >= LEAST_VIVID && f.colour.c >= LEAST_SEEN)
            .filter(|f| others.iter().all(|&o| hue_apart(f.colour.h, o) >= HUE_APART))
            .max_by(|a, b| score(a).total_cmp(&score(b)))
    }
}

/// The light grey of a cover without colour: the mean of its lightest
/// fifth, with the cast it has.
fn light_grey(points: &[Oklch]) -> Oklch {
    let mut by_light = points.to_vec();
    by_light.sort_by(|a, b| b.l.total_cmp(&a.l));
    let lightest = &by_light[..by_light.len().div_ceil(5)];
    let mut sum = [0.0f32; 3];
    for p in lightest {
        for (s, v) in sum.iter_mut().zip(p.lab()) {
            *s += v;
        }
    }
    Oklch::from_lab(sum.map(|s| s / lightest.len() as f32))
}

/// How far apart two hues are round the wheel, 0 to 180 degrees.
fn hue_apart(a: f32, b: f32) -> f32 {
    let d = (a - b).rem_euclid(360.0);
    d.min(360.0 - d)
}

/// A colour in Oklch: Oklab's lightness (0 to 1), chroma and hue (degrees).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Oklch {
    l: f32,
    c: f32,
    h: f32,
}

impl Oklch {
    /// As Oklab: lightness, a, b.
    fn lab(self) -> [f32; 3] {
        let h = self.h.to_radians();
        [self.l, self.c * h.cos(), self.c * h.sin()]
    }

    fn from_lab([l, a, b]: [f32; 3]) -> Oklch {
        Oklch {
            l,
            c: a.hypot(b),
            h: b.atan2(a).to_degrees().rem_euclid(360.0),
        }
    }

    fn of(c: Color32) -> Oklch {
        let lin = |v: u8| {
            let v = f32::from(v) / 255.0;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        let (r, g, b) = (lin(c.r()), lin(c.g()), lin(c.b()));
        let l = (0.412_221_47 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
        let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
        let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
        let ok_l = 0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s;
        let ok_a = 1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s;
        let ok_b = 0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s;
        Oklch {
            l: ok_l,
            c: ok_a.hypot(ok_b),
            h: ok_b.atan2(ok_a).to_degrees().rem_euclid(360.0),
        }
    }

    /// Linear RGB, out of 0..1 when the colour is out of the gamut.
    fn linear(self) -> [f32; 3] {
        let (a, b) = (self.c * self.h.to_radians().cos(), self.c * self.h.to_radians().sin());
        let l = (self.l + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
        let m = (self.l - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
        let s = (self.l - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
        [
            4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s,
            -1.268_438 * l + 2.609_757_4 * m - 0.341_319_38 * s,
            -0.004_196_086_3 * l - 0.703_418_6 * m + 1.707_614_7 * s,
        ]
    }

    /// As sRGB, the chroma lessened as far as it takes to be within the
    /// gamut (the hue and the lightness kept).
    fn rgb(self) -> Color32 {
        let inside = |c: Oklch| c.linear().iter().all(|v| (-1e-4..=1.0 + 1e-4).contains(v));
        let mut c = Oklch {
            l: self.l.clamp(0.0, 1.0),
            ..self
        };
        if !inside(c) {
            let (mut lo, mut hi) = (0.0f32, c.c);
            for _ in 0..16 {
                let mid = (lo + hi) / 2.0;
                if inside(Oklch { c: mid, ..c }) {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            c.c = lo;
        }
        let gamma = |v: f32| {
            let v = v.clamp(0.0, 1.0);
            let s = if v <= 0.003_130_8 {
                12.92 * v
            } else {
                1.055 * v.powf(1.0 / 2.4) - 0.055
            };
            (s * 255.0).round() as u8
        };
        let [r, g, b] = c.linear();
        rgb(gamma(r), gamma(g), gamma(b))
    }
}

/// `c` brought to a luminance that reads on the display's dark ground, its
/// hue kept. A dark one is lightened as by more light falling on it, its
/// chroma growing with its lightness (Oklab's three scaled alike): with the
/// chroma kept as it was, a dark brown came out a grey, and mixed with
/// white, a pastel one. A light one is darkened with its chroma kept.
fn vivid_readable(c: Color32) -> Color32 {
    let (lo, hi) = READABLE;
    let lum = luminance(c);
    if (lo..=hi).contains(&lum) {
        return c;
    }
    let bound = if lum < lo { lo } else { hi };
    let base = Oklch::of(c);
    let at = |l: f32| Oklch {
        l,
        c: if lum < lo { base.c * l / base.l.max(0.05) } else { base.c },
        ..base
    };
    let (mut a, mut b) = (0.0f32, 1.0f32);
    for _ in 0..16 {
        let l = (a + b) / 2.0;
        if luminance(at(l).rgb()) < bound {
            a = l;
        } else {
            b = l;
        }
    }
    at(if lum < lo { b } else { a }).rgb()
}

/// How far apart two colours look: RGB weighed by the red's mean
/// (redmean), 0 to about 765.
#[cfg(test)]
fn distance(a: Color32, b: Color32) -> f32 {
    let mean = (f32::from(a.r()) + f32::from(b.r())) / 2.0;
    let d = |x: u8, y: u8| f32::from(x) - f32::from(y);
    let (dr, dg, db) = (d(a.r(), b.r()), d(a.g(), b.g()), d(a.b(), b.b()));
    ((2.0 + mean / 256.0) * dr * dr + 4.0 * dg * dg + (2.0 + (255.0 - mean) / 256.0) * db * db)
        .sqrt()
}

/// The cover's colours moving to the next cover's over `FADE_S`, rather
/// than at once, and to the accent's when a track has none.
pub struct CoverFade {
    from: [Color32; 3],
    to: Option<[Color32; 3]>,
    shown: Option<[Color32; 3]>,
    since: std::time::Instant,
}

impl Default for CoverFade {
    fn default() -> Self {
        CoverFade {
            from: [accent(); 3],
            to: None,
            shown: None,
            // At rest: no way under way.
            since: std::time::Instant::now()
                .checked_sub(std::time::Duration::from_secs(1))
                .unwrap_or_else(std::time::Instant::now),
        }
    }
}

impl CoverFade {
    const FADE_S: f32 = 0.6;

    /// Moves on towards `target` (`Some(None)`: no cover; `None`: not
    /// known yet, the way goes on as it was) and hands the colours to
    /// `set_cover`; true while they are still moving.
    pub fn follow(&mut self, target: Option<Option<[Color32; 3]>>) -> bool {
        if let Some(target) = target
            && target != self.to
        {
            self.from = self.shown.unwrap_or([accent(); 3]);
            self.to = target;
            self.since = std::time::Instant::now();
        }
        let t = (self.since.elapsed().as_secs_f32() / Self::FADE_S).min(1.0);
        let shown = if t >= 1.0 {
            self.to
        } else {
            let ease = t * t * (3.0 - 2.0 * t);
            let to = self.to.unwrap_or([accent(); 3]);
            Some(std::array::from_fn(|i| mix(self.from[i], to[i], ease)))
        };
        if shown != self.shown {
            self.shown = shown;
            set_cover(shown);
        }
        t < 1.0
    }
}

/// The base of the look.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    /// Black lists and panels (for OLED screens and dark rooms).
    Black,
    /// Dark with a blue cast.
    Midnight,
    /// Dark greys with a touch of violet (metalmpv's).
    Plum,
    /// Deep green greys (metalmpv's).
    Forest,
    /// The night of the New Year's visualization: the violet of its sky over
    /// the snow, the title row lit by the garlands.
    #[serde(alias = "newyear")]
    Winter,
    /// A spring sky: blue, the title row lit pink by blossom.
    Spring,
    /// A summer meadow: green, the title row the sky's blue.
    Summer,
    /// Autumn leaves: orange all through.
    Autumn,
    /// A cherry in blossom: pink, with the green of young leaves.
    Sakura,
    /// Warm dark browns (metalmpv's).
    Espresso,
    /// Dark greys with a touch of rose.
    Rose,
    /// Graphite greys.
    #[default]
    Dark,
    /// Black lists with steel-blue text, light grey text around them, a
    /// steel frame whose title row shines.
    Steel,
    /// Indigo, the title row lit rose as the sky after sunset.
    Dusk,
    /// Softer greys with a cool cast, lighter than graphite.
    Dimmed,
    /// Warm paper.
    Sepia,
    /// Pale lilac.
    Lavender,
    Light,
}

impl Theme {
    /// As the list shows them: from the darkest to the lightest (a test
    /// holds the order), but the seasons (`SEASONS`) in a group of their
    /// own between the dark ones and the light.
    pub const ALL: [Theme; 18] = [
        Theme::Black,
        Theme::Midnight,
        Theme::Dusk,
        Theme::Plum,
        Theme::Forest,
        Theme::Espresso,
        Theme::Rose,
        Theme::Sakura,
        Theme::Dark,
        Theme::Steel,
        Theme::Dimmed,
        Theme::Winter,
        Theme::Spring,
        Theme::Summer,
        Theme::Autumn,
        Theme::Sepia,
        Theme::Lavender,
        Theme::Light,
    ];

    /// The seasons, as the year goes.
    pub const SEASONS: [Theme; 4] = [Theme::Winter, Theme::Spring, Theme::Summer, Theme::Autumn];

    pub fn label(self) -> &'static str {
        match self {
            Theme::Black => tr!("Black", "Чёрная"),
            Theme::Midnight => tr!("Midnight blue", "Тёмно-синяя"),
            Theme::Plum => tr!("Plum", "Сливовая"),
            Theme::Forest => tr!("Forest green", "Тёмно-зелёная"),
            Theme::Winter => tr!("Winter", "Зимняя"),
            Theme::Spring => tr!("Spring", "Весенняя"),
            Theme::Summer => tr!("Summer", "Летняя"),
            Theme::Autumn => tr!("Autumn", "Осенняя"),
            Theme::Sakura => tr!("Sakura", "Сакура"),
            Theme::Espresso => tr!("Espresso", "Кофейная"),
            Theme::Rose => tr!("Rose", "Розовая"),
            Theme::Dark => tr!("Dark", "Тёмная"),
            Theme::Steel => tr!("Steel", "Стальная"),
            Theme::Dusk => tr!("Dusk", "Сумерки"),
            Theme::Lavender => tr!("Lavender", "Лавандовая"),
            Theme::Dimmed => tr!("Dimmed", "Приглушённая"),
            Theme::Sepia => tr!("Sepia", "Сепия"),
            Theme::Light => tr!("Light", "Светлая"),
        }
    }

    pub fn is_dark(self) -> bool {
        !matches!(self, Theme::Sepia | Theme::Lavender | Theme::Light)
    }

    /// The theme's own accent (`Accent::Theme`), `0xRRGGBB`: the colour
    /// that suits it best, each theme's another; the graphite dark
    /// theme's the amber of the icon's bolt, as before.
    pub const fn accent(self) -> u32 {
        match self {
            // Electric cyan on black.
            Theme::Black => 0x22b8de,
            // Moonlit azure on the blue cast.
            Theme::Midnight => 0x58a6ff,
            // Orchid on the violet greys.
            Theme::Plum => 0xc084fc,
            // Emerald mint on the green greys.
            Theme::Forest => 0x34d399,
            // A garland's pink lamps on the violet night.
            Theme::Winter => 0xff70bc,
            // Blossom on the blue sky.
            Theme::Spring => 0xff9ccb,
            // Young grass on the green.
            Theme::Summer => 0x9be05c,
            // Orange leaves on the orange browns.
            Theme::Autumn => 0xff8a2b,
            // Young leaves on the pink.
            Theme::Sakura => 0x8fdc8a,
            // Caramel on the browns.
            Theme::Espresso => 0xd99a5b,
            // A rose pink on the rose greys.
            Theme::Rose => 0xec7f9f,
            Theme::Dark => 0xf5a623,
            // A brighter steel blue than the lists' text.
            Theme::Steel => 0x6fa3c0,
            // The sunset's rose on indigo.
            Theme::Dusk => 0xff7aa8,
            // Violet on lilac.
            Theme::Lavender => 0x7c4dcc,
            // Periwinkle on the soft cool greys.
            Theme::Dimmed => 0x7aa2f7,
            // Burnt sienna on paper.
            Theme::Sepia => 0xc0622f,
            // Windows' blue on white.
            Theme::Light => 0x0067c0,
        }
    }
}

/// The colour of the controls; kept in the settings by name (`theme`,
/// `amber`, `#12AB9F`), an unknown one read as the default.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub enum Accent {
    /// The theme's own (`Theme::accent`), following the theme: the first
    /// swatch.
    #[default]
    Theme,
    /// The amber of the icon's bolt.
    Amber,
    Blue,
    Teal,
    Green,
    Orange,
    Red,
    Pink,
    Purple,
    Graphite,
    /// The user's own, `0xRRGGBB`.
    Custom(u32),
}

impl From<String> for Accent {
    fn from(name: String) -> Self {
        Accent::from_name(&name).unwrap_or_default()
    }
}

impl From<Accent> for String {
    fn from(accent: Accent) -> Self {
        accent.name()
    }
}

impl Accent {
    /// The ready ones (not the theme's nor the user's own).
    pub const ALL: [Accent; 9] = [
        Accent::Amber,
        Accent::Blue,
        Accent::Teal,
        Accent::Green,
        Accent::Orange,
        Accent::Red,
        Accent::Pink,
        Accent::Purple,
        Accent::Graphite,
    ];

    /// The name in the settings: a ready one's, or `#RRGGBB`.
    pub fn name(self) -> String {
        let name = match self {
            Accent::Theme => "theme",
            Accent::Amber => "amber",
            Accent::Blue => "blue",
            Accent::Teal => "teal",
            Accent::Green => "green",
            Accent::Orange => "orange",
            Accent::Red => "red",
            Accent::Pink => "pink",
            Accent::Purple => "purple",
            Accent::Graphite => "graphite",
            Accent::Custom(c) => return format!("#{:06X}", c & 0xffffff),
        };
        name.to_owned()
    }

    pub fn from_name(name: &str) -> Option<Self> {
        if let Some([r, g, b]) = parse_hex(name) {
            return Some(Accent::Custom(u32::from_be_bytes([0, r, g, b])));
        }
        if name == "theme" {
            return Some(Accent::Theme);
        }
        Self::ALL.into_iter().find(|a| a.name() == name)
    }

    /// A colour as typed in its field: `#RRGGBB` or `#RGB` (the `#` may
    /// be left out), `RGB(r, g, b)` or `r, g, b`, `HSL(h, s%, l%)`; spaces
    /// around it ignored.
    pub fn typed(text: &str) -> Option<Self> {
        let text = text.trim();
        let [r, g, b] = hex_typed(text)
            .or_else(|| rgb_typed(text))
            .or_else(|| hsl_typed(text))?;
        Some(Accent::Custom(u32::from_be_bytes([0, r, g, b])))
    }

    pub fn label(self) -> &'static str {
        match self {
            Accent::Custom(_) => tr!("Your own colour", "Свой цвет"),
            Accent::Theme => tr!("The theme's colour", "Цвет темы"),
            Accent::Amber => tr!("Amber", "Янтарный"),
            Accent::Blue => tr!("Blue", "Синий"),
            Accent::Teal => tr!("Teal", "Бирюзовый"),
            Accent::Green => tr!("Green", "Зелёный"),
            Accent::Orange => tr!("Orange", "Оранжевый"),
            Accent::Red => tr!("Red", "Красный"),
            Accent::Pink => tr!("Pink", "Розовый"),
            Accent::Purple => tr!("Purple", "Фиолетовый"),
            Accent::Graphite => tr!("Graphite", "Графитовый"),
        }
    }

    /// The colour itself in `theme`, as its swatch shows it.
    pub fn base(self, theme: Theme) -> Color32 {
        hex(match self {
            Accent::Theme => theme.accent(),
            Accent::Amber => 0xf5a623,
            Accent::Blue => 0x2f7cf0,
            Accent::Teal => 0x0d9488,
            Accent::Green => 0x16a34a,
            Accent::Orange => 0xea580c,
            Accent::Red => 0xdc2626,
            Accent::Pink => 0xdb2777,
            Accent::Purple => 0x7c3aed,
            Accent::Graphite => 0x6b7280,
            Accent::Custom(c) => c & 0xffffff,
        })
    }
}

/// Where a shade comes from: the selected rows' ground (`Look::selection`)
/// and the track playing's text (`Look::playing`) are mixed from the
/// accent (the default), from a colour of their own, or are the user's
/// colour as it is. Amber over a dark ground mixes to a brown the user
/// found dirty; this lets them go their own way. Kept in the settings by
/// name (`accent`, `grey`, `#2B3442`), an unknown one read as the
/// default.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub enum Tint {
    #[default]
    Accent,
    /// The theme's brightest text (white on a dark ground, black on a
    /// light one): the track playing read best. Not a selection's.
    Bright,
    Grey,
    Slate,
    Blue,
    Teal,
    Purple,
    /// The user's own, `0xRRGGBB`, used as it is.
    Custom(u32),
}

impl From<String> for Tint {
    fn from(name: String) -> Self {
        Tint::from_name(&name).unwrap_or_default()
    }
}

impl From<Tint> for String {
    fn from(selection: Tint) -> Self {
        selection.name()
    }
}

impl Tint {
    /// The ready ones (not the user's own).
    pub const ALL: [Tint; 7] = [
        Tint::Accent,
        Tint::Bright,
        Tint::Grey,
        Tint::Slate,
        Tint::Blue,
        Tint::Teal,
        Tint::Purple,
    ];
    /// Those offered for the selection's ground and for the track
    /// playing.
    pub const SELECTION: [Tint; 6] = [
        Tint::Accent,
        Tint::Grey,
        Tint::Slate,
        Tint::Blue,
        Tint::Teal,
        Tint::Purple,
    ];
    pub const PLAYING: [Tint; 7] = Tint::ALL;

    pub fn name(self) -> String {
        let name = match self {
            Tint::Accent => "accent",
            Tint::Bright => "bright",
            Tint::Grey => "grey",
            Tint::Slate => "slate",
            Tint::Blue => "blue",
            Tint::Teal => "teal",
            Tint::Purple => "purple",
            Tint::Custom(c) => return format!("#{:06X}", c & 0xffffff),
        };
        name.to_owned()
    }

    pub fn from_name(name: &str) -> Option<Self> {
        if let Some([r, g, b]) = parse_hex(name) {
            return Some(Tint::Custom(u32::from_be_bytes([0, r, g, b])));
        }
        Self::ALL.into_iter().find(|s| s.name() == name)
    }

    pub fn label(self) -> &'static str {
        match self {
            Tint::Accent => tr!("Of the colour above", "Из цвета выше"),
            Tint::Bright => tr!("Bright", "Яркий"),
            Tint::Grey => tr!("Grey", "Серый"),
            Tint::Slate => tr!("Slate", "Сланцевый"),
            Tint::Blue => tr!("Blue", "Синий"),
            Tint::Teal => tr!("Teal", "Бирюзовый"),
            Tint::Purple => tr!("Purple", "Фиолетовый"),
            Tint::Custom(_) => tr!("Your own colour", "Свой цвет"),
        }
    }

    /// The colour the shade is mixed from (`None`: the accent's; the
    /// user's own is not mixed).
    fn base(self) -> Option<Color32> {
        Some(hex(match self {
            Tint::Accent | Tint::Bright | Tint::Custom(_) => return None,
            Tint::Grey => 0x8b919c,
            Tint::Slate => 0x5a7aa6,
            Tint::Blue => 0x2f7cf0,
            Tint::Teal => 0x0d9488,
            Tint::Purple => 0x7c3aed,
        }))
    }
}

/// `#RRGGBB` (the `#` required, six hex digits).
pub fn parse_hex(text: &str) -> Option<[u8; 3]> {
    let digits = text.strip_prefix('#')?;
    if digits.len() != 6 || !digits.is_ascii() {
        return None;
    }
    let byte = |i: usize| u8::from_str_radix(&digits[i..i + 2], 16).ok();
    Some([byte(0)?, byte(2)?, byte(4)?])
}

/// How the own colour's code is shown: `#RRGGBB`, `RGB(r, g, b)` or
/// `HSL(h, s%, l%)`; any of them is read back (`Accent::typed`)
/// (metalmpv's).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ColourText {
    #[default]
    Hex,
    Rgb,
    Hsl,
}

impl ColourText {
    pub fn next(self) -> Self {
        match self {
            ColourText::Hex => ColourText::Rgb,
            ColourText::Rgb => ColourText::Hsl,
            ColourText::Hsl => ColourText::Hex,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            ColourText::Hex => "HEX",
            ColourText::Rgb => "RGB",
            ColourText::Hsl => "HSL",
        }
    }

    pub fn show(self, [r, g, b]: [u8; 3]) -> String {
        match self {
            ColourText::Hex => format!("#{r:02X}{g:02X}{b:02X}"),
            ColourText::Rgb => format!("RGB({r}, {g}, {b})"),
            ColourText::Hsl => {
                let [h, s, l] = hsl_of([r, g, b]);
                format!(
                    "HSL({:.0}, {:.0}%, {:.0}%)",
                    h.round() % 360.0,
                    s * 100.0,
                    l * 100.0
                )
            }
        }
    }
}

/// Six or three hex digits, `#` before them or not.
fn hex_typed(text: &str) -> Option<[u8; 3]> {
    let digits = text.strip_prefix('#').unwrap_or(text);
    let six = match digits.len() {
        3 => digits.chars().flat_map(|c| [c, c]).collect(),
        6 => digits.to_owned(),
        _ => return None,
    };
    parse_hex(&format!("#{six}"))
}

/// The three numbers inside `name(…)` (any case), or the text itself
/// when it has no such name but commas; units after them are the caller's.
fn parts<'a>(text: &'a str, name: &str) -> Option<Vec<&'a str>> {
    let inner = match text.get(..name.len()) {
        Some(head) if head.eq_ignore_ascii_case(name) => text[name.len()..]
            .trim()
            .strip_prefix('(')?
            .strip_suffix(')')?,
        _ if text.contains(',') && !text.contains('(') => text,
        _ => return None,
    };
    let parts: Vec<&str> = inner.split(',').map(str::trim).collect();
    (parts.len() == 3).then_some(parts)
}

/// `RGB(r, g, b)` or `r, g, b`, each 0–255.
fn rgb_typed(text: &str) -> Option<[u8; 3]> {
    let parts = parts(text, "rgb")?;
    let mut rgb = [0; 3];
    for (value, part) in rgb.iter_mut().zip(parts) {
        *value = part.parse().ok()?;
    }
    Some(rgb)
}

/// `HSL(h, s%, l%)`: the hue in degrees (`deg` or `°` after it allowed),
/// the others in per cent (`%` optional), 0–100.
fn hsl_typed(text: &str) -> Option<[u8; 3]> {
    let parts = parts(text, "hsl")?;
    let number = |part: &str, units: &[&str]| {
        let part = units
            .iter()
            .fold(part, |p, u| p.strip_suffix(u).unwrap_or(p))
            .trim();
        part.parse::<f32>().ok().filter(|v| v.is_finite())
    };
    let h = number(parts[0], &["deg", "°"])?;
    let s = number(parts[1], &["%"]).filter(|v| (0.0..=100.0).contains(v))?;
    let l = number(parts[2], &["%"]).filter(|v| (0.0..=100.0).contains(v))?;
    Some(rgb_of_hsl(h.rem_euclid(360.0), s / 100.0, l / 100.0))
}

/// Hue in degrees, saturation and lightness 0–1.
fn hsl_of([r, g, b]: [u8; 3]) -> [f32; 3] {
    let [r, g, b] = [r, g, b].map(|c| f32::from(c) / 255.0);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let l = (max + min) / 2.0;
    let d = max - min;
    if d == 0.0 {
        return [0.0, 0.0, l];
    }
    let s = d / (1.0 - (2.0 * l - 1.0).abs());
    let h = if max == r {
        60.0 * ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    [h, s, l]
}

fn rgb_of_hsl(h: f32, s: f32, l: f32) -> [u8; 3] {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h / 60.0).rem_euclid(2.0) - 1.0).abs());
    let (r, g, b) = match (h / 60.0) as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = l - c / 2.0;
    [r, g, b].map(|v| ((v + m) * 255.0).round().clamp(0.0, 255.0) as u8)
}

/// Every colour of the interface.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    /// The theme it was made of.
    pub theme: Theme,
    pub dark: bool,
    /// The title row, and its top edge, from which it falls off to the
    /// former (the same unless the theme says otherwise).
    pub title_bg: Color32,
    pub title_top: Color32,
    /// The settings window's column of pages (the title row's ground
    /// unless the theme says otherwise).
    pub sidebar_bg: Color32,
    /// The player bar under the title row.
    pub bar_bg: Color32,
    /// Panels around the lists.
    pub panel_bg: Color32,
    /// The lists and tables themselves.
    pub list_bg: Color32,
    /// Every other row of a table.
    pub list_stripe: Color32,
    /// Column headers.
    pub header_bg: Color32,
    /// A placeholder for a cover not loaded yet; the settings' cards.
    pub card_bg: Color32,
    /// Lines between parts.
    pub line: Color32,
    pub text: Color32,
    /// The rows of the lists and tables (`text` unless the theme says
    /// otherwise), and the column headers (`text_weak` unless so).
    pub list_text: Color32,
    pub header_text: Color32,
    pub text_weak: Color32,
    pub text_bright: Color32,
    /// A hovered flat button's or row's background.
    pub hover: Color32,
    pub pressed: Color32,
    /// The rest of the seek bar and of the volume slider.
    pub track: Color32,
    /// A scroll bar's handle, under the pointer, dragged.
    pub scroll_handle: Color32,
    pub scroll_handle_hover: Color32,
    pub scroll_handle_drag: Color32,
    /// The close button of the title row under the pointer.
    pub close_hover: Color32,
    pub error: Color32,
    /// The controls (the Play button, the seek bar, the toggles on).
    pub accent: Color32,
    pub accent_hover: Color32,
    /// What is drawn on the accent (the Play button's glyph).
    pub on_accent: Color32,
    /// The text of the track playing in the lists.
    pub playing: Color32,
    /// The background of selected rows, and their text.
    pub selected_bg: Color32,
    pub selected_text: Color32,
    /// The display's visualizations (`Look::of_screen`: dark in any theme).
    pub visual: VisualPalette,
}

impl Palette {
    pub fn of(look: Look) -> Palette {
        let Look {
            theme,
            accent,
            selection,
            playing,
            visual,
            scheme,
        } = look;
        let mut p = match theme {
            Theme::Dark => Palette {
                dark: true,
                title_bg: hex(0x18191d),
                bar_bg: hex(0x1d1f24),
                panel_bg: hex(0x222429),
                list_bg: hex(0x16171a),
                list_stripe: hex(0x1a1b1f),
                header_bg: hex(0x26282e),
                card_bg: hex(0x2a2d33),
                line: hex(0x30333a),
                text: hex(0xd6d8dc),
                text_weak: hex(0x8c919a),
                text_bright: hex(0xffffff),
                hover: hex(0x252931),
                pressed: hex(0x373b43),
                track: hex(0x3a3e46),
                scroll_handle: hex(0x4c5059),
                scroll_handle_hover: hex(0x666b76),
                scroll_handle_drag: hex(0x808590),
                close_hover: hex(0xc42b1c),
                error: hex(0xff8a80),
                ..Palette::BLANK
            },
            Theme::Midnight => Palette {
                dark: true,
                title_bg: hex(0x11151d),
                bar_bg: hex(0x151a23),
                panel_bg: hex(0x1a2029),
                list_bg: hex(0x0e1218),
                list_stripe: hex(0x12171e),
                header_bg: hex(0x1e2530),
                card_bg: hex(0x232b37),
                line: hex(0x2a3341),
                text: hex(0xd5dbe5),
                text_weak: hex(0x8792a5),
                text_bright: hex(0xffffff),
                hover: hex(0x1f2734),
                pressed: hex(0x2d3747),
                track: hex(0x354052),
                scroll_handle: hex(0x465266),
                scroll_handle_hover: hex(0x5d6a80),
                scroll_handle_drag: hex(0x77849a),
                close_hover: hex(0xc42b1c),
                error: hex(0xff8a80),
                ..Palette::BLANK
            },
            Theme::Plum => Palette {
                dark: true,
                title_bg: hex(0x1a161f),
                bar_bg: hex(0x1f1a25),
                panel_bg: hex(0x241e2b),
                list_bg: hex(0x17131b),
                list_stripe: hex(0x1b171f),
                header_bg: hex(0x29222f),
                card_bg: hex(0x2e2736),
                line: hex(0x342c3d),
                text: hex(0xdcd6e3),
                text_weak: hex(0x9a91a8),
                text_bright: hex(0xffffff),
                hover: hex(0x2a2332),
                pressed: hex(0x3d3447),
                track: hex(0x443b50),
                scroll_handle: hex(0x564b63),
                scroll_handle_hover: hex(0x6f637e),
                scroll_handle_drag: hex(0x8a7d99),
                close_hover: hex(0xc42b1c),
                error: hex(0xff8a80),
                ..Palette::BLANK
            },
            Theme::Forest => Palette {
                dark: true,
                title_bg: hex(0x111a16),
                bar_bg: hex(0x15201b),
                panel_bg: hex(0x1a2520),
                list_bg: hex(0x0e1612),
                list_stripe: hex(0x121a16),
                header_bg: hex(0x1e2a24),
                card_bg: hex(0x23302a),
                line: hex(0x2a3832),
                text: hex(0xd3e0d9),
                text_weak: hex(0x8a9c92),
                text_bright: hex(0xffffff),
                hover: hex(0x1e2a25),
                pressed: hex(0x2d3d35),
                track: hex(0x34463d),
                scroll_handle: hex(0x45584e),
                scroll_handle_hover: hex(0x5c7066),
                scroll_handle_drag: hex(0x768a80),
                close_hover: hex(0xc42b1c),
                error: hex(0xff8a80),
                ..Palette::BLANK
            },
            Theme::Winter => Palette {
                dark: true,
                title_top: hex(0x6a3688),
                title_bg: hex(0x1d1840),
                bar_bg: hex(0x1d1840),
                panel_bg: hex(0x241e4c),
                list_bg: hex(0x130f2d),
                list_stripe: hex(0x181436),
                header_bg: hex(0x2e2760),
                card_bg: hex(0x332c6a),
                line: hex(0x40387f),
                text: hex(0xece6ff),
                text_weak: hex(0xa9a0d8),
                text_bright: hex(0xffffff),
                hover: hex(0x282254),
                pressed: hex(0x463d88),
                track: hex(0x4e4596),
                scroll_handle: hex(0x6459b0),
                scroll_handle_hover: hex(0x7c71c6),
                scroll_handle_drag: hex(0x968cd8),
                close_hover: hex(0xc42b1c),
                error: hex(0xffa27a),
                ..Palette::BLANK
            },
            Theme::Spring => Palette {
                dark: true,
                title_top: hex(0xb8608e),
                title_bg: hex(0x042232),
                bar_bg: hex(0x042232),
                panel_bg: hex(0x072a3c),
                list_bg: hex(0x031722),
                list_stripe: hex(0x041d2a),
                header_bg: hex(0x09364c),
                card_bg: hex(0x0b3c54),
                line: hex(0x144a65),
                text: hex(0xddedf7),
                text_weak: hex(0x8baec4),
                text_bright: hex(0xffffff),
                hover: hex(0x082f42),
                pressed: hex(0x17506d),
                track: hex(0x1d5a79),
                scroll_handle: hex(0x316f91),
                scroll_handle_hover: hex(0x4d87a7),
                scroll_handle_drag: hex(0x6d9fbd),
                close_hover: hex(0xc42b1c),
                error: hex(0xffb27a),
                ..Palette::BLANK
            },
            Theme::Summer => Palette {
                dark: true,
                title_top: hex(0x2a7fa6),
                title_bg: hex(0x122510),
                bar_bg: hex(0x122510),
                panel_bg: hex(0x172d15),
                list_bg: hex(0x0b1909),
                list_stripe: hex(0x0f1f0d),
                header_bg: hex(0x1e391c),
                card_bg: hex(0x22401f),
                line: hex(0x2d4e29),
                text: hex(0xe3eee1),
                text_weak: hex(0x97b194),
                text_bright: hex(0xffffff),
                hover: hex(0x1a3218),
                pressed: hex(0x31552e),
                track: hex(0x385e34),
                scroll_handle: hex(0x4c7447),
                scroll_handle_hover: hex(0x648b5f),
                scroll_handle_drag: hex(0x80a37c),
                close_hover: hex(0xc42b1c),
                error: hex(0xffb27a),
                ..Palette::BLANK
            },
            Theme::Autumn => Palette {
                dark: true,
                title_top: hex(0xb8541a),
                title_bg: hex(0x31180b),
                bar_bg: hex(0x31180b),
                panel_bg: hex(0x3a1e0f),
                list_bg: hex(0x210f06),
                list_stripe: hex(0x291409),
                header_bg: hex(0x4a2714),
                card_bg: hex(0x522c17),
                line: hex(0x633820),
                text: hex(0xf7e6de),
                text_weak: hex(0xc4a08e),
                text_bright: hex(0xffffff),
                hover: hex(0x412211),
                pressed: hex(0x6b3d24),
                track: hex(0x77452a),
                scroll_handle: hex(0x8f593c),
                scroll_handle_hover: hex(0xa67155),
                scroll_handle_drag: hex(0xbc8b73),
                close_hover: hex(0xc42b1c),
                error: hex(0xff9fb4),
                ..Palette::BLANK
            },
            Theme::Sakura => Palette {
                dark: true,
                title_top: hex(0xb04f80),
                title_bg: hex(0x2e1720),
                bar_bg: hex(0x2e1720),
                panel_bg: hex(0x371d27),
                list_bg: hex(0x1f0f15),
                list_stripe: hex(0x26131b),
                header_bg: hex(0x462633),
                card_bg: hex(0x4d2b39),
                line: hex(0x5e3746),
                text: hex(0xf5e6eb),
                text_weak: hex(0xbf9eaa),
                text_bright: hex(0xffffff),
                hover: hex(0x3d212c),
                pressed: hex(0x653c4c),
                track: hex(0x704355),
                scroll_handle: hex(0x88576a),
                scroll_handle_hover: hex(0x9f6f81),
                scroll_handle_drag: hex(0xb68a9a),
                close_hover: hex(0xc42b1c),
                error: hex(0xffb27a),
                ..Palette::BLANK
            },
            Theme::Espresso => Palette {
                dark: true,
                title_bg: hex(0x1b1714),
                bar_bg: hex(0x211c18),
                panel_bg: hex(0x26211d),
                list_bg: hex(0x181512),
                list_stripe: hex(0x1c1916),
                header_bg: hex(0x2b2521),
                card_bg: hex(0x302a25),
                line: hex(0x362f29),
                text: hex(0xdfd7cd),
                text_weak: hex(0x9c9184),
                text_bright: hex(0xffffff),
                hover: hex(0x2c2621),
                pressed: hex(0x3f3731),
                track: hex(0x463d36),
                scroll_handle: hex(0x584e45),
                scroll_handle_hover: hex(0x72675d),
                scroll_handle_drag: hex(0x8c8177),
                close_hover: hex(0xc42b1c),
                error: hex(0xff8a80),
                ..Palette::BLANK
            },
            Theme::Rose => Palette {
                dark: true,
                title_bg: hex(0x1f171a),
                bar_bg: hex(0x251b1f),
                panel_bg: hex(0x2a2024),
                list_bg: hex(0x1a1316),
                list_stripe: hex(0x1e171a),
                header_bg: hex(0x2f2429),
                card_bg: hex(0x35292e),
                line: hex(0x3c2f35),
                text: hex(0xe3d6db),
                text_weak: hex(0xa8929b),
                text_bright: hex(0xffffff),
                hover: hex(0x30252a),
                pressed: hex(0x45363d),
                track: hex(0x4d3c44),
                scroll_handle: hex(0x5f4b54),
                scroll_handle_hover: hex(0x7a646e),
                scroll_handle_drag: hex(0x958089),
                close_hover: hex(0xc42b1c),
                error: hex(0xff8a80),
                ..Palette::BLANK
            },
            Theme::Black => Palette {
                dark: true,
                title_bg: hex(0x000000),
                bar_bg: hex(0x0a0a0a),
                panel_bg: hex(0x0e0e0e),
                list_bg: hex(0x000000),
                list_stripe: hex(0x080808),
                header_bg: hex(0x141414),
                card_bg: hex(0x1a1a1a),
                line: hex(0x242424),
                text: hex(0xd8d8d8),
                text_weak: hex(0x8a8a8a),
                text_bright: hex(0xffffff),
                hover: hex(0x1a1a1a),
                pressed: hex(0x2a2a2a),
                track: hex(0x303030),
                scroll_handle: hex(0x3c3c3c),
                scroll_handle_hover: hex(0x555555),
                scroll_handle_drag: hex(0x707070),
                close_hover: hex(0xc42b1c),
                error: hex(0xff8a80),
                ..Palette::BLANK
            },
            Theme::Steel => Palette {
                dark: true,
                // One steel hue throughout: the title row's sheen falls off
                // into the player bar (it was a violet slab over a black
                // bar and greenish panels).
                title_top: hex(0x414b53),
                title_bg: hex(0x1c2124),
                bar_bg: hex(0x1c2124),
                panel_bg: hex(0x2c3338),
                list_bg: hex(0x090b0c),
                list_stripe: hex(0x0e1113),
                header_bg: hex(0x3d464d),
                card_bg: hex(0x21272b),
                line: hex(0x3e474e),
                // Steel blue in the lists, light grey around them and on
                // the column headers.
                text: hex(0xd3d7da),
                list_text: hex(0x97b1bf),
                header_text: hex(0xd3d7da),
                text_weak: hex(0x9ba5ac),
                text_bright: hex(0xf4f6f7),
                hover: hex(0x1b2227),
                pressed: hex(0x39434a),
                track: hex(0x414c54),
                scroll_handle: hex(0x4b565e),
                scroll_handle_hover: hex(0x65727b),
                scroll_handle_drag: hex(0x7f8c95),
                close_hover: hex(0xc42b1c),
                error: hex(0xff8a80),
                ..Palette::BLANK
            },
            Theme::Dusk => Palette {
                dark: true,
                title_top: hex(0x44264f),
                title_bg: hex(0x181430),
                bar_bg: hex(0x1a1634),
                panel_bg: hex(0x201b3e),
                list_bg: hex(0x120f24),
                list_stripe: hex(0x16132b),
                header_bg: hex(0x262048),
                card_bg: hex(0x2a2450),
                line: hex(0x332c5d),
                text: hex(0xdcd8ee),
                text_weak: hex(0x9b94c0),
                text_bright: hex(0xffffff),
                hover: hex(0x241f45),
                pressed: hex(0x3b3368),
                track: hex(0x443b74),
                scroll_handle: hex(0x554b89),
                scroll_handle_hover: hex(0x6e63a4),
                scroll_handle_drag: hex(0x897ebe),
                close_hover: hex(0xc42b1c),
                error: hex(0xff8a80),
                ..Palette::BLANK
            },
            Theme::Dimmed => Palette {
                dark: true,
                title_bg: hex(0x25292f),
                bar_bg: hex(0x2a2f36),
                panel_bg: hex(0x30353d),
                list_bg: hex(0x22272e),
                list_stripe: hex(0x262b33),
                header_bg: hex(0x343a43),
                card_bg: hex(0x383e48),
                line: hex(0x414852),
                text: hex(0xd8dde3),
                text_weak: hex(0x959ca6),
                text_bright: hex(0xffffff),
                hover: hex(0x333943),
                pressed: hex(0x434a55),
                track: hex(0x4a515c),
                scroll_handle: hex(0x5a626e),
                scroll_handle_hover: hex(0x737b88),
                scroll_handle_drag: hex(0x8c94a0),
                close_hover: hex(0xc42b1c),
                error: hex(0xff8a80),
                ..Palette::BLANK
            },
            Theme::Sepia => Palette {
                dark: false,
                title_bg: hex(0xe9e0cc),
                bar_bg: hex(0xefe7d5),
                panel_bg: hex(0xebe3d0),
                list_bg: hex(0xf8f3e6),
                list_stripe: hex(0xf2ecdc),
                header_bg: hex(0xe4dac4),
                card_bg: hex(0xdfd4bc),
                line: hex(0xcfc3a8),
                text: hex(0x3b3125),
                text_weak: hex(0x6e6250),
                text_bright: hex(0x1a140c),
                hover: hex(0xe2d8c2),
                pressed: hex(0xd6cab0),
                track: hex(0xcbbea2),
                scroll_handle: hex(0xb9ab8e),
                scroll_handle_hover: hex(0xa29475),
                scroll_handle_drag: hex(0x8a7c5f),
                close_hover: hex(0xc42b1c),
                error: hex(0xb3261e),
                ..Palette::BLANK
            },
            Theme::Lavender => Palette {
                dark: false,
                title_bg: hex(0xe2dcf0),
                bar_bg: hex(0xeeeaf7),
                panel_bg: hex(0xe7e2f3),
                list_bg: hex(0xfcfbff),
                list_stripe: hex(0xf5f2fb),
                header_bg: hex(0xded7ed),
                card_bg: hex(0xdad3ea),
                line: hex(0xc8bfdd),
                text: hex(0x2a2438),
                text_weak: hex(0x625a78),
                text_bright: hex(0x120c1f),
                hover: hex(0xe0daef),
                pressed: hex(0xcdc4e2),
                track: hex(0xc2b8da),
                scroll_handle: hex(0xb2a6cd),
                scroll_handle_hover: hex(0x988bb6),
                scroll_handle_drag: hex(0x7e709f),
                close_hover: hex(0xc42b1c),
                error: hex(0xb3261e),
                ..Palette::BLANK
            },
            Theme::Light => Palette {
                dark: false,
                title_bg: hex(0xe6e8ec),
                bar_bg: hex(0xeff1f4),
                panel_bg: hex(0xe9ecf0),
                list_bg: hex(0xffffff),
                list_stripe: hex(0xf5f6f8),
                header_bg: hex(0xe1e4e9),
                card_bg: hex(0xdde1e7),
                line: hex(0xcbd0d8),
                text: hex(0x1f2328),
                text_weak: hex(0x5d6570),
                text_bright: hex(0x000000),
                hover: hex(0xdfe3e9),
                pressed: hex(0xcdd3dc),
                track: hex(0xc3c9d3),
                scroll_handle: hex(0xb0b7c2),
                scroll_handle_hover: hex(0x959daa),
                scroll_handle_drag: hex(0x7b8492),
                close_hover: hex(0xc42b1c),
                error: hex(0xc62828),
                ..Palette::BLANK
            },
        };
        // What a theme leaves out follows the others.
        if p.title_top == Color32::TRANSPARENT {
            p.title_top = p.title_bg;
        }
        if p.sidebar_bg == Color32::TRANSPARENT {
            p.sidebar_bg = p.title_bg;
        }
        if p.list_text == Color32::TRANSPARENT {
            p.list_text = p.text;
        }
        if p.header_text == Color32::TRANSPARENT {
            p.header_text = p.text_weak;
        }
        p.theme = theme;
        let base = accent.base(theme);
        let (white, black) = (Color32::WHITE, Color32::BLACK);
        if p.dark {
            p.accent = base;
            p.accent_hover = mix(base, white, 0.16);
            p.playing = mix(base, white, 0.45);
            p.selected_bg = mix(p.list_bg, base, 0.26);
        } else {
            // On white the accent is a shade deeper, to be read.
            let deep = mix(base, black, 0.12);
            p.accent = deep;
            p.accent_hover = mix(deep, black, 0.12);
            p.playing = mix(base, black, 0.3);
            p.selected_bg = mix(p.list_bg, base, 0.2);
        }
        // The visualization's shades: the accent's (also for the scheme
        // and the cover until they are laid out, `with_own`, `visual_for`).
        // They are shown on the display, dark in any theme.
        p.visual = if p.dark {
            VisualPalette {
                colours: visual,
                low: mix(base, black, 0.22),
                high: mix(base, white, 0.45),
                peak: mix(p.text, base, 0.1),
                cover: None,
                own: None,
                scheme,
            }
        } else {
            Palette::of(look.of_screen()).visual
        };
        p.on_accent = if luminance(p.accent) > 0.32 {
            hex(0x1a1b1f)
        } else {
            white
        };
        if let Tint::Custom(c) = selection {
            p.selected_bg = hex(c & 0xffffff);
        } else if let Some(base) = selection.base() {
            p.selected_bg = if p.dark {
                mix(p.list_bg, base, 0.26)
            } else {
                mix(p.list_bg, base, 0.2)
            };
        }
        // The track playing's text, as the accent's is mixed.
        if let Tint::Custom(c) = playing {
            p.playing = hex(c & 0xffffff);
        } else if playing == Tint::Bright {
            p.playing = p.text_bright;
        } else if let Some(base) = playing.base() {
            p.playing = if p.dark {
                mix(base, white, 0.45)
            } else {
                mix(base, black, 0.3)
            };
        }
        // The theme's bright text, unless the user's own colour is too
        // light (or dark) for it: then black or white, whichever reads.
        p.selected_text = [p.text_bright, black, white]
            .into_iter()
            .find(|&t| contrast(t, p.selected_bg) >= 4.5)
            .unwrap_or(if luminance(p.selected_bg) > 0.18 {
                black
            } else {
                white
            });
        p
    }

    const BLANK: Palette = Palette {
        theme: Theme::Dark,
        dark: true,
        title_bg: Color32::BLACK,
        title_top: Color32::TRANSPARENT,
        sidebar_bg: Color32::TRANSPARENT,
        bar_bg: Color32::BLACK,
        panel_bg: Color32::BLACK,
        list_bg: Color32::BLACK,
        list_stripe: Color32::BLACK,
        header_bg: Color32::BLACK,
        card_bg: Color32::BLACK,
        line: Color32::BLACK,
        text: Color32::WHITE,
        list_text: Color32::TRANSPARENT,
        header_text: Color32::TRANSPARENT,
        text_weak: Color32::WHITE,
        text_bright: Color32::WHITE,
        hover: Color32::BLACK,
        pressed: Color32::BLACK,
        track: Color32::BLACK,
        scroll_handle: Color32::BLACK,
        scroll_handle_hover: Color32::BLACK,
        scroll_handle_drag: Color32::BLACK,
        close_hover: Color32::BLACK,
        error: Color32::BLACK,
        accent: Color32::BLACK,
        accent_hover: Color32::BLACK,
        on_accent: Color32::BLACK,
        playing: Color32::BLACK,
        selected_bg: Color32::BLACK,
        selected_text: Color32::WHITE,
        visual: VisualPalette {
            colours: VisualColours::Accent,
            low: Color32::BLACK,
            high: Color32::BLACK,
            peak: Color32::BLACK,
            cover: None,
            own: None,
            scheme: VisualScheme {
                low: 0,
                middle: 0,
                high: 0,
                peak: None,
            },
        },
    };
}

/// The palette in use, and the display's (`Look::of_screen`).
static CURRENT: RwLock<Option<[Palette; 2]>> = RwLock::new(None);

thread_local! {
    /// The colours asked for are the display's (`on_screen`).
    static ON_SCREEN: Cell<bool> = const { Cell::new(false) };
}

/// Runs `paint` with the display's palette in place of the window's:
/// `current` and every colour's function give the screen's.
pub fn on_screen<T>(paint: impl FnOnce() -> T) -> T {
    /// Puts the palette back, also when `paint` panics.
    struct Back(bool);
    impl Drop for Back {
        fn drop(&mut self) {
            ON_SCREEN.set(self.0);
        }
    }
    let _back = Back(ON_SCREEN.replace(true));
    paint()
}

/// Use `look` from now on (then `apply` for egui's own).
pub fn set(look: Look) {
    let both = [Palette::of(look), Palette::of(look.of_screen())];
    if let Ok(mut current) = CURRENT.write() {
        *current = Some(both);
    }
}

/// The palette in use, the display's within `on_screen` (the default
/// before `set`).
pub fn current() -> Palette {
    CURRENT
        .read()
        .ok()
        .and_then(|p| p.map(|[window, screen]| if ON_SCREEN.get() { screen } else { window }))
        .unwrap_or_else(|| Palette::of(Look::default()))
}

macro_rules! colours {
    ($($name:ident),* $(,)?) => {
        $(
            #[inline]
            pub fn $name() -> Color32 {
                current().$name
            }
        )*
    };
}

colours!(
    title_bg,
    title_top,
    sidebar_bg,
    list_text,
    header_text,
    bar_bg,
    panel_bg,
    list_bg,
    list_stripe,
    header_bg,
    card_bg,
    line,
    text,
    text_weak,
    text_bright,
    hover,
    pressed,
    track,
    close_hover,
    error,
    accent,
    accent_hover,
    on_accent,
    playing,
    selected_bg,
    selected_text,
);

/// egui's visuals in the palette in use: egui's dark or light visuals as
/// the base, its colours over them.
pub fn apply(ctx: &egui::Context) {
    let p = current();
    let theme = if p.dark {
        egui::Theme::Dark
    } else {
        egui::Theme::Light
    };
    ctx.set_theme(theme);
    ctx.style_mut_of(theme, |s| {
        s.visuals = if p.dark {
            egui::Visuals::dark()
        } else {
            egui::Visuals::light()
        };
        let v = &mut s.visuals;
        v.panel_fill = p.panel_bg;
        v.window_fill = p.panel_bg;
        v.extreme_bg_color = p.list_bg;
        v.faint_bg_color = p.list_stripe;
        v.window_stroke = egui::Stroke::new(1.0, p.line);
        v.widgets.noninteractive.fg_stroke.color = p.text;
        v.widgets.noninteractive.bg_stroke.color = p.line;
        v.widgets.inactive.fg_stroke.color = p.text;
        v.selection.bg_fill = p.selected_bg;
        v.selection.stroke.color = p.selected_text;
        v.hyperlink_color = p.accent;
        s.spacing.item_spacing = egui::vec2(6.0, 4.0);
        // Scroll bars always seen (egui's float in only under the pointer):
        // 6 points wide, as much as is kept for them, 10 under the pointer.
        s.spacing.scroll = egui::style::ScrollStyle {
            floating_width: 6.0,
            ..egui::style::ScrollStyle::thin()
        };
        // The buttons of the theme's own cast: egui's greys were a dirty
        // brown on the dark themes' cards and the ground's own on the
        // light ones.
        v.widgets.inactive.weak_bg_fill = p.pressed;
        v.widgets.open.weak_bg_fill = p.pressed;
        v.widgets.hovered.weak_bg_fill = p.track;
        v.widgets.active.weak_bg_fill = p.scroll_handle;
        // The handle's colours (egui's are hardly seen on the lists).
        v.widgets.inactive.bg_fill = p.scroll_handle;
        v.widgets.hovered.bg_fill = p.scroll_handle_hover;
        v.widgets.active.bg_fill = p.scroll_handle_drag;
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visual_colours() {
        for c in VisualColours::ALL.into_iter().chain([VisualColours::Scheme]) {
            assert_eq!(VisualColours::from_name(&c.name()), Some(c));
        }
        assert_eq!(VisualColours::from(String::from("plaid")), VisualColours::Own);
        // An older version's own colour is the scheme.
        assert_eq!(VisualColours::from_name("#12AB9F"), Some(VisualColours::Scheme));
        let of = |visual| Palette::of(Look { visual, ..Look::default() }).visual;
        // The rainbow: red at the bass, violet at the top; the place
        // matters, not for the others.
        let rainbow = of(VisualColours::Rainbow);
        let (bass, top) = (rainbow.at(1.0, 0.0), rainbow.at(1.0, 1.0));
        assert!(bass.r() > bass.g() && bass.r() > bass.b(), "{bass:?}");
        assert!(top.b() > top.g() && top.r() > top.g(), "{top:?}");
        // Winamp's: green at the floor, red at the top, by the level.
        let winamp = of(VisualColours::Winamp);
        assert!(winamp.by_level() && !rainbow.by_level());
        let (floor, loud) = (winamp.at(0.0, 0.3), winamp.at(1.0, 0.3));
        assert!(floor.g() > floor.r() && loud.r() > loud.g());
        assert_eq!(winamp.at(0.5, 0.0), winamp.at(0.5, 1.0));
        // The accent's: its shades, darker at the floor, paler at the top.
        let accent = of(VisualColours::Accent);
        let p = Palette::of(Look::default());
        assert_eq!(accent.at(0.0, 0.5), mix(p.accent, Color32::BLACK, 0.22));
        assert_eq!(accent.at(1.0, 0.5), mix(p.accent, Color32::WHITE, 0.45));
        // The cover's: the accent's shades without a cover, its colours
        // across the place with one.
        let mut cover = of(VisualColours::Cover);
        assert_eq!(cover.at(1.0, 0.5), accent.at(1.0, 0.5));
        cover.cover = Some([hex(0xc03030), hex(0x30c030), hex(0x3030c0)]);
        let (bass, top) = (cover.at(1.0, 0.0), cover.at(1.0, 1.0));
        assert!(bass.r() > bass.b() && top.b() > top.r(), "{bass:?} {top:?}");
        assert!(!cover.by_level());
    }

    /// The user's scheme: kept as `#RRGGBB` and `auto`; laid out as each
    /// visualization's own colours (by the level, symmetric, round the
    /// chromagram's ring, else across); each colour shown as chosen where
    /// that layout puts it on a dark ground, a dark one lightened, all
    /// readable on a light ground.
    #[test]
    fn the_users_scheme() {
        let s = VisualScheme {
            low: 0xd02040,
            middle: 0x20c060,
            high: 0x3050e0,
            peak: None,
        };
        let json = serde_json::to_string(&s).unwrap();
        assert_eq!(
            json,
            r##"{"low":"#D02040","middle":"#20C060","high":"#3050E0","peak":"auto"}"##
        );
        assert_eq!(serde_json::from_str::<VisualScheme>(&json).unwrap(), s);
        let lit = VisualScheme {
            peak: Some(0xfff0e0),
            ..s
        };
        let back: VisualScheme =
            serde_json::from_str(&serde_json::to_string(&lit).unwrap()).unwrap();
        assert_eq!(back, lit);
        // What cannot be read is the default's; a light not read is auto.
        let odd: VisualScheme = serde_json::from_str(r#"{"low":"plaid","peak":"x"}"#).unwrap();
        assert_eq!(odd, VisualScheme::default());

        assert_eq!(layout_of(Visual::Fire), SchemeLayout::Level);
        assert_eq!(layout_of(Visual::Spectrum), SchemeLayout::Across);
        assert_eq!(layout_of(Visual::Scope), SchemeLayout::Level);
        assert_eq!(layout_of(Visual::Synthwave), SchemeLayout::Symmetric);
        assert_eq!(layout_of(Visual::Lightning), SchemeLayout::Symmetric);
        assert_eq!(layout_of(Visual::Chroma), SchemeLayout::Ring);
        assert_eq!(layout_of(Visual::Waveform), SchemeLayout::Across);
        assert_eq!(layout_of(Visual::Goniometer), SchemeLayout::Across);

        let look = |theme| Look {
            theme,
            visual: VisualColours::Scheme,
            scheme: s,
            ..Look::default()
        };
        let dark = Palette::of(look(Theme::Dark)).visual;
        for v in Visual::ALL {
            let shades = with_own(dark, v);
            let layout = layout_of(v);
            assert_eq!(shades.by_level(), layout == SchemeLayout::Level, "{v:?}");
            let pins = layout.pins();
            if layout != SchemeLayout::Ring {
                for (&(level, place), c) in pins.iter().zip(s.three()) {
                    assert_eq!(shades.at(level, place), hex(c), "{v:?} at {level} {place}");
                }
            }
            // The floor is darker than the top.
            let (floor, top) = (shades.at(0.0, 0.5), shades.at(1.0, 0.5));
            assert!(luminance(floor) < luminance(top), "{v:?}");
            // The light is lighter than the colour under it.
            let light = shades.peak(0.0);
            assert!(luminance(light) > luminance(shades.at(1.0, 0.0)), "{v:?}");
        }
        // The ring: C is the low colour, B on the way back to it, closer to
        // it than to the high one.
        let ring = with_own(dark, Visual::Chroma);
        let (c, b) = (ring.at(1.0, 0.0), ring.at(1.0, 1.0));
        assert_eq!(c, hex(s.low));
        assert!(distance(b, hex(s.low)) < distance(b, hex(s.high)), "{b:?}");
        // A chosen light is used as it is.
        let lit = with_own(
            Palette::of(Look {
                scheme: lit,
                ..look(Theme::Dark)
            })
            .visual,
            Visual::Ripples,
        );
        assert_eq!(lit.peak(0.3), hex(0xfff0e0));
        // A colour too dark for a dark ground is lightened.
        let black = with_own(
            Palette::of(Look {
                scheme: VisualScheme::of_one(0x000000),
                ..look(Theme::Dark)
            })
            .visual,
            Visual::Ridges,
        );
        assert!(luminance(black.at(1.0, 0.5)) >= LEAST_LIGHT - 0.005);
        // The display is dark in a light theme too.
        let [light, dark] = [Theme::Light, Theme::Dark].map(|t| Palette::of(look(t)).visual);
        for v in Visual::ALL {
            assert_eq!(with_own(light, v).own, with_own(dark, v).own, "{v:?}");
        }
        // A visualization's own colours as a scheme are where its layout
        // puts them.
        let fire = VisualScheme::of_own(Visual::Fire);
        let own = OwnShades::of(Visual::Fire);
        assert_eq!(hex(fire.high), own.at(1.0, 0.5));
        assert_eq!(VisualScheme::default().swapped().low, VisualScheme::default().high);
    }
    #[test]
    fn the_display_is_dark_in_any_theme() {
        for theme in Theme::ALL {
            let look = Look { theme, ..Look::default() };
            let (window, screen) = (Palette::of(look), Palette::of(look.of_screen()));
            assert!(screen.dark && luminance(screen.list_bg) < 0.02, "{theme:?}");
            assert!(contrast(screen.accent, screen.list_bg) > 4.5, "{theme:?}");
            assert_eq!(window == screen, window.dark, "{theme:?}");
            assert_eq!(window.visual, screen.visual, "{theme:?}");
        }
        // An accent chosen stays the same on it.
        let teal = Look { theme: Theme::Light, accent: Accent::Teal, ..Look::default() };
        assert_eq!(teal.of_screen().accent, Accent::Teal);
        // Within `on_screen` alone, however it is left.
        assert!(!ON_SCREEN.get());
        on_screen(|| assert!(ON_SCREEN.get()));
        let _ = std::panic::catch_unwind(|| on_screen(|| panic!("a scene's")));
        assert!(!ON_SCREEN.get());
    }

    /// Each visualization's own colours: a well-formed scheme, its own
    /// (no two alike), as written; the fire and the spectrogram by the
    /// level.
    #[test]
    fn own_colours() {
        let dark = Palette::of(Look::default()).visual;
        assert_eq!(dark.colours, VisualColours::Own);
        let mut seen = Vec::new();
        for v in Visual::ALL {
            let s = scheme(v);
            assert!((2..=MOST_ROWS).contains(&s.rows.len()), "{v:?}");
            assert_eq!(s.rows[0].0, 0.0, "{v:?}");
            assert_eq!(s.rows[s.rows.len() - 1].0, 1.0, "{v:?}");
            assert!(s.rows.windows(2).all(|w| w[0].0 < w[1].0), "{v:?}");
            assert!(s.rows.iter().all(|r| (1..=MOST_ACROSS).contains(&r.1.len())));
            assert!((1..=MOST_ACROSS).contains(&s.peak.len()));
            let own = with_own(dark, v);
            let top = own.at(1.0, 0.0);
            assert_eq!(top, hex(s.rows[s.rows.len() - 1].1[0]), "{v:?}");
            // "No visualization" shares the spectrum's.
            if v != Visual::Off {
                let shades: Vec<_> = (0..=4).map(|i| own.at(i as f32 / 4.0, 0.3)).collect();
                assert!(!seen.contains(&shades), "{v:?} is like another");
                seen.push(shades);
            }
        }
        assert!(with_own(dark, Visual::Fire).by_level());
        assert!(with_own(dark, Visual::Spectrogram).by_level());
        assert!(!with_own(dark, Visual::Curve).by_level());
        // The spectrum's dusk: rose at the bass, blue at the treble, paler
        // up the bar; the mirrored one's seam lighter than what follows it.
        let dusk = with_own(dark, Visual::Spectrum);
        assert_ne!(dusk, with_own(dark, Visual::Mirror));
        assert_eq!(dusk.at(0.6, 0.0), hex(0xff4a6c));
        assert_eq!(dusk.at(0.6, 1.0), hex(0x3a9cff));
        assert!(luminance(dusk.at(1.0, 0.5)) > luminance(dusk.at(0.6, 0.5)));
        let mirror = with_own(dark, Visual::Mirror);
        assert!(luminance(mirror.at(0.0, 0.5)) > luminance(mirror.at(0.12, 0.5)));
        // Between rows and across: the LED's red from its 0 dB line, the
        // notes' wheel red at C and violet towards B.
        let led = with_own(dark, Visual::Led);
        assert_eq!(led.at(0.7, 0.1), hex(0x74e6ff));
        assert_eq!(led.at(0.72, 0.9), hex(0xff4a7c));
        let notes = with_own(dark, Visual::Chroma);
        let (c, b) = (notes.at(1.0, 0.0), notes.at(1.0, 1.0));
        assert!(c.r() > c.g() && c.r() > c.b() && b.b() > b.g(), "{c:?} {b:?}");
        // Without a visualization named, the accent's shades.
        assert_eq!(dark.at(1.0, 0.5), mix(Palette::of(Look::default()).accent, Color32::WHITE, 0.45));
    }

    /// The colours of the covers of a folder of thumbnails (by default the
    /// library's, `%APPDATA%\MetalAMP\config\covers`), each cover beside
    /// them as the display shows them, into a PNG to look at: `METALAMP_FRAMES=<file.png> cargo test --release
    /// colours_of_real_covers -- --ignored` (`METALAMP_COVERS=<folder>`).
    /// A transparent cover shows a dark grey (the accent's then).
    #[test]
    #[ignore]
    fn colours_of_real_covers() {
        let out = std::env::var("METALAMP_FRAMES").expect("METALAMP_FRAMES=<file.png>");
        let folder = std::env::var("METALAMP_COVERS").unwrap_or_else(|_| {
            format!("{}\\MetalAMP\\config\\covers", std::env::var("APPDATA").unwrap())
        });
        let mut files: Vec<_> = std::fs::read_dir(&folder)
            .unwrap()
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|e| e == "jpg" || e == "png"))
            .collect();
        files.sort();
        const SHOWN: usize = 60;
        let every = (files.len() / SHOWN).max(1);
        let files: Vec<_> = files.into_iter().step_by(every).take(SHOWN).collect();
        const SIDE: u32 = 64;
        const SWATCH: u32 = 40;
        const GAP: u32 = 8;
        let cell = SIDE + GAP + 3 * SWATCH + 2 * GAP;
        let (columns, rows) = (4u32, (files.len() as u32).div_ceil(4));
        let (w, h) = (columns * cell, rows * (SIDE + GAP));
        let mut sheet = image::RgbImage::from_pixel(w, h, image::Rgb([0x16, 0x17, 0x1a]));
        let mut fill = |x0: u32, y0: u32, ww: u32, hh: u32, c: Color32| {
            for y in y0..y0 + hh {
                for x in x0..x0 + ww {
                    sheet.put_pixel(x, y, image::Rgb([c.r(), c.g(), c.b()]));
                }
            }
        };
        let mut covers = Vec::new();
        for (i, path) in files.iter().enumerate() {
            let picture = image::open(path).unwrap().to_rgba8();
            let pixels: Vec<Color32> = picture
                .pixels()
                .map(|p| Color32::from_rgba_unmultiplied(p[0], p[1], p[2], p[3]))
                .collect();
            let (x, y) = ((i as u32 % columns) * cell, (i as u32 / columns) * (SIDE + GAP));
            let small = image::imageops::thumbnail(&picture, SIDE, SIDE);
            covers.push((x, y, small));
            let found = cover_colours(&pixels);
            let shown = found.map(|c| c.map(vivid_readable));
            let shown = shown.unwrap_or([hex(0x333333); 3]);
            for (k, c) in shown.into_iter().enumerate() {
                fill(x + SIDE + GAP + k as u32 * SWATCH, y, SWATCH, SIDE / 2, c);
            }
            // Under them, as they go across the display.
            for i in 0..3 * SWATCH {
                let c = across(shown, i as f32 / (3 * SWATCH - 1) as f32);
                fill(x + SIDE + GAP + i, y + SIDE / 2, 1, SIDE / 2, c);
            }
        }
        for (x, y, small) in covers {
            for (px, py, p) in small.enumerate_pixels() {
                sheet.put_pixel(x + px, y + py, image::Rgb([p[0], p[1], p[2]]));
            }
        }
        sheet.save(&out).unwrap();
    }
    /// A cover's colours: the dominant one, then two accents however small,
    /// and no grey while there is a colour; one colour with its lighter
    /// shades; a grey cover greys; a transparent one none.
    #[test]
    fn colours_of_a_cover() {
        let picture = |parts: &[(u32, usize)]| -> Vec<Color32> {
            parts.iter().flat_map(|&(c, n)| vec![hex(c); n * 10]).collect()
        };
        let hue_near = |a: Color32, b: u32| {
            let (a, b) = (Oklch::of(a), Oklch::of(hex(b)));
            a.c > 0.05 && hue_apart(a.h, b.h) < 15.0
        };
        let has = |found: [Color32; 3], c: u32| found.iter().any(|&f| hue_near(f, c));
        // The user's own case: a pale blue sky, an olive dragon in it more
        // vivid than the sky, a small red title (the colours of that cover).
        // Blue first, then the two.
        let dragon = picture(&[
            (0xa2a7be, 160),
            (0x9192a5, 130),
            (0xaeb2c3, 120),
            (0xc2c5c8, 50),
            (0x0e130a, 130),
            (0x2e2d1d, 100),
            (0x504b34, 90),
            (0x666356, 50),
            (0x7d7430, 95),
            (0x886f5a, 60),
            (0xc83020, 15),
        ]);
        let found = cover_colours(&dragon).unwrap();
        assert!(hue_near(found[0], 0xa2a7be), "{found:?}");
        assert!(has(found, 0x7d7430) && has(found, 0xc83020), "{found:?}");
        // A dark grey picture with a gold title and light mist: the gold and
        // its shades, no grey.
        let gold = picture(&[(0x212229, 600), (0x0f1015, 100), (0xc5c6cf, 200), (0xa3875b, 100)]);
        let found = cover_colours(&gold).unwrap();
        assert!(hue_near(found[0], 0xa3875b), "{found:?}");
        assert!(found.iter().all(|&c| Oklch::of(c).c > 0.05), "{found:?}");
        // Two colours on a dark ground: both, the larger one first.
        let two = picture(&[(0x202020, 600), (0xd02020, 250), (0x2050e0, 150)]);
        let found = cover_colours(&two).unwrap();
        assert!(hue_near(found[0], 0xd02020) && has(found, 0x2050e0), "{found:?}");
        // One colour: itself, then lighter.
        let one = cover_colours(&picture(&[(0x8a4a2a, 100)])).unwrap();
        assert!(distance(one[0], hex(0x8a4a2a)) < 30.0, "{one:?}");
        let l = one.map(|c| Oklch::of(c).l);
        assert!(l[0] < l[1] && l[1] < l[2], "{one:?}");
        // Specks under `LEAST_ACCENT` are no accent.
        let specks = picture(&[(0x2050e0, 999), (0xd02020, 1)]);
        assert!(!has(cover_colours(&specks).unwrap(), 0xd02020));
        // A black with a scan's green cast is black, not a green accent (the
        // user's case: a black jacket on a blue cover, a face, a red frame).
        let jacket = picture(&[(0x258ed5, 700), (0x0d170b, 150), (0xf4f6f8, 130), (0xb35e35, 14), (0xba7090, 6)]);
        let found = cover_colours(&jacket).unwrap();
        assert!(hue_near(found[0], 0x258ed5) && has(found, 0xb35e35), "{found:?}");
        assert!(!has(found, 0x0d170b) && !has(found, 0x318015), "{found:?}");
        // Greys stay greys; a small colour on them is the accent.
        for grey in [&[(0x808080, 100)][..], &[(0xf8f8f8, 50), (0x080808, 50)]] {
            let found = cover_colours(&picture(grey)).unwrap();
            assert!(found.iter().all(|&c| Oklch::of(c).c < 0.01), "{found:?}");
        }
        let lamp = cover_colours(&picture(&[(0x808080, 980), (0xd02020, 20)])).unwrap();
        assert!(Oklch::of(lamp[0]).c < 0.01 && has(lamp, 0xd02020), "{lamp:?}");
        // The same picture, the same colours.
        assert_eq!(cover_colours(&dragon), cover_colours(&dragon));
        assert_eq!(cover_colours(&vec![Color32::TRANSPARENT; 100]), None);
        assert_eq!(cover_colours(&[]), None);
    }

    /// A dark colour lightened for the display keeps its saturation: a dark
    /// brown is a brown there, not a grey.
    #[test]
    fn a_dark_cover_colour_stays_a_colour() {
        let brown = hex(0x2e1c10);
        let shown = Oklch::of(vivid_readable(brown));
        let was = Oklch::of(brown);
        assert!(shown.c > was.c * 1.5, "{was:?} {shown:?}");
        assert!(hue_apart(shown.h, was.h) < 5.0, "{was:?} {shown:?}");
    }

    /// Oklch there and back gives the colour; one out of the gamut is
    /// brought into it with its hue kept.
    #[test]
    fn oklch_round_trip() {
        for c in [0x000000, 0xffffff, 0xd02020, 0x2050e0, 0x7a6a5a, 0xffd21e] {
            let back = Oklch::of(hex(c)).rgb();
            assert!(distance(back, hex(c)) < 3.0, "#{c:06x}: {back:?}");
        }
        let wide = Oklch {
            l: 0.6,
            c: 0.5,
            h: 30.0,
        }
        .rgb();
        assert!(hue_apart(Oklch::of(wide).h, 30.0) < 3.0, "{wide:?}");
    }

    /// Whatever the cover, its colours are brought to what reads on the
    /// display in every theme, the lightness alone changed.
    #[test]
    fn cover_colours_read_on_every_theme() {
        for theme in Theme::ALL {
            let look = Look { theme, ..Look::default() };
            let p = Palette::of(look.of_screen());
            // One already within is kept.
            let fine = hex(0x4080d0);
            assert_eq!(vivid_readable(fine), fine);
            for c in [0x000000, 0xffffff, 0xffff40, 0x101060, 0x808080, 0xe03030, 0x3a0a0a] {
                let r = vivid_readable(hex(c));
                let l = luminance(r);
                let (lo, hi) = READABLE;
                assert!(l >= lo - 0.01 && l <= hi + 0.01, "{theme:?} #{c:06x}: {l}");
                assert!(contrast(r, p.list_bg) >= 2.5, "{theme:?} #{c:06x}");
            }
            // A deep red stays red rather than going pink.
            let red = Oklch::of(vivid_readable(hex(0x5a0808)));
            assert!(red.c > 0.1 && hue_apart(red.h, Oklch::of(hex(0x5a0808)).h) < 8.0, "{red:?}");
        }
    }

    #[test]
    fn cover_fade_moves_to_the_next_cover() {
        let mut fade = CoverFade::default();
        let red = [hex(0xd02020); 3];
        // Not known yet: nothing to move to.
        assert!(!fade.follow(None));
        assert!(fade.follow(Some(Some(red))));
        fade.since -= std::time::Duration::from_secs(1);
        assert!(!fade.follow(Some(Some(red))));
        assert_eq!(fade.shown, Some(red));
        // A track without a cover: back to the accent's, then none.
        assert!(fade.follow(Some(None)));
        fade.since -= std::time::Duration::from_secs(1);
        assert!(!fade.follow(None));
        assert_eq!(fade.shown, None);
    }

    #[test]
    fn the_default_is_dark_amber_its_shades_amber_too() {
        let p = Palette::of(Look {
            theme: Theme::Dark,
            accent: Accent::Amber,
            selection: Tint::Accent,
            playing: Tint::Accent,
            visual: VisualColours::Accent,
            scheme: VisualScheme::default(),
        });
        assert_eq!(p.accent, hex(0xf5a623));
        assert_eq!(p.list_bg, hex(0x16171a));
        assert_eq!(p.on_accent, hex(0x1a1b1f));
        // The selection and the track playing in the accent's own hue,
        // as with every other accent (red over blue).
        assert!(p.selected_bg.r() > p.selected_bg.b());
        assert!(p.playing.r() > p.playing.b());
    }

    #[test]
    fn the_winter_theme_reads_its_first_name() {
        for name in ["\"winter\"", "\"newyear\""] {
            assert_eq!(serde_json::from_str::<Theme>(name).unwrap(), Theme::Winter);
        }
        assert_eq!(serde_json::to_string(&Theme::Winter).unwrap(), "\"winter\"");
    }

    #[test]
    fn themes_go_from_the_darkest_to_the_lightest() {
        // The window's mean luminance: the lists take most of it, then
        // the panels around them, then the player bar.
        let light = |t: Theme| {
            let p = Palette::of(Look {
                theme: t,
                ..Look::default()
            });
            assert_eq!(p.dark, t.is_dark(), "{t:?}");
            0.6 * luminance(p.list_bg) + 0.25 * luminance(p.panel_bg) + 0.15 * luminance(p.bar_bg)
        };
        let others: Vec<Theme> = Theme::ALL.into_iter().filter(|t| !Theme::SEASONS.contains(t)).collect();
        for pair in others.windows(2) {
            assert!(
                light(pair[0]) < light(pair[1]),
                "{:?} before {:?}",
                pair[0],
                pair[1]
            );
        }
        assert_eq!(Theme::default(), Theme::Dark);
        // Dark as they say they are too (`light` checks it).
        assert!(Theme::SEASONS.into_iter().all(|t| light(t) < 0.1));
        // The seasons together, after the dark ones and before the light.
        let first = Theme::ALL.iter().position(|&t| t == Theme::SEASONS[0]).unwrap();
        assert_eq!(Theme::ALL[first..first + 4], Theme::SEASONS);
        assert!(Theme::ALL[..first].iter().all(|t| t.is_dark()));
        assert!(Theme::ALL[first + 4..].iter().all(|t| !t.is_dark()));
    }

    #[test]
    fn every_selection_can_be_read() {
        let own = [0xffffff, 0x000000, 0x777777, 0xffd700, 0x2b3442, 0x00ff00];
        for theme in Theme::ALL {
            for selection in Tint::SELECTION.into_iter().chain(own.map(Tint::Custom)) {
                let p = Palette::of(Look {
                    theme,
                    accent: Accent::Amber,
                    selection,
                    playing: Tint::Accent,
                    visual: VisualColours::Accent,
                    scheme: VisualScheme::default(),
                });
                let what = format!("{theme:?} {selection:?}");
                assert!(
                    contrast(p.selected_text, p.selected_bg) >= 4.5,
                    "{what}: selected text"
                );
                if !matches!(selection, Tint::Custom(_)) {
                    assert!(contrast(p.text, p.selected_bg) >= 4.5, "{what}: text");
                }
            }
        }
        // Grey is grey whatever the accent; the user's own is as chosen.
        let grey = Palette::of(Look {
            theme: Theme::Dark,
            accent: Accent::Amber,
            selection: Tint::Grey,
            playing: Tint::Accent,
            visual: VisualColours::Accent,
            scheme: VisualScheme::default(),
        })
        .selected_bg;
        assert_eq!(
            grey,
            Palette::of(Look {
                theme: Theme::Dark,
                accent: Accent::Red,
                selection: Tint::Grey,
                playing: Tint::Accent,
                visual: VisualColours::Accent,
                scheme: VisualScheme::default(),
            })
            .selected_bg
        );
        assert_eq!(
            Palette::of(Look {
                theme: Theme::Light,
                accent: Accent::Amber,
                selection: Tint::Custom(0x2b3442),
                playing: Tint::Accent,
                visual: VisualColours::Accent,
                scheme: VisualScheme::default(),
            })
            .selected_bg,
            hex(0x2b3442)
        );
        assert_eq!(Tint::from_name("grey"), Some(Tint::Grey));
        assert_eq!(
            serde_json::to_string(&Tint::Custom(0x2b3442)).unwrap(),
            "\"#2B3442\""
        );
        assert_eq!(
            serde_json::from_str::<Tint>("\"pink\"").unwrap(),
            Tint::Accent
        );
    }

    #[test]
    fn the_track_playing_can_be_read() {
        for theme in Theme::ALL {
            for playing in Tint::PLAYING {
                let p = Palette::of(Look {
                    theme,
                    playing,
                    ..Look::default()
                });
                assert!(
                    contrast(p.playing, p.list_bg) >= 3.0,
                    "{theme:?} {playing:?}"
                );
            }
        }
        // The user's own as it is; the selection does not move it.
        let own = Look {
            playing: Tint::Custom(0x8fc3ff),
            selection: Tint::Grey,
            ..Look::default()
        };
        assert_eq!(Palette::of(own).playing, hex(0x8fc3ff));
        let bright = |theme| {
            Palette::of(Look {
                theme,
                playing: Tint::Bright,
                ..Look::default()
            })
            .playing
        };
        assert_eq!(bright(Theme::Dark), Color32::WHITE);
        assert_eq!(bright(Theme::Light), Color32::BLACK);
    }

    #[test]
    fn colour_texts() {
        let teal = [0x44, 0x99, 0x99];
        assert_eq!(ColourText::Hex.show(teal), "#449999");
        assert_eq!(ColourText::Rgb.show(teal), "RGB(68, 153, 153)");
        assert_eq!(ColourText::Hsl.show(teal), "HSL(180, 38%, 43%)");
        for mode in [ColourText::Hex, ColourText::Rgb] {
            assert_eq!(
                Accent::typed(&mode.show(teal)),
                Some(Accent::Custom(0x449999))
            );
        }
        // HSL in whole numbers comes back within a step of each part.
        let Some(Accent::Custom(c)) = Accent::typed(&ColourText::Hsl.show(teal)) else {
            panic!("HSL not read");
        };
        let [_, r, g, b] = c.to_be_bytes();
        for (got, was) in [r, g, b].into_iter().zip(teal) {
            assert!(got.abs_diff(was) <= 2, "{got} for {was}");
        }
        assert_eq!(
            Accent::typed("rgb( 255 ,0, 10 )"),
            Some(Accent::Custom(0xff000a))
        );
        assert_eq!(Accent::typed("255, 0, 10"), Some(Accent::Custom(0xff000a)));
        assert_eq!(Accent::typed("RGB(256, 0, 0)"), None);
        assert_eq!(Accent::typed("RGB(1, 2)"), None);
        assert_eq!(
            Accent::typed("hsl(0, 100%, 50%)"),
            Some(Accent::Custom(0xff0000))
        );
        assert_eq!(
            Accent::typed("HSL(120deg, 100, 25)"),
            Some(Accent::Custom(0x008000))
        );
        assert_eq!(Accent::typed("hsl(0, 120%, 50%)"), None);
        assert_eq!(ColourText::Hex.next().next().next(), ColourText::Hex);
    }

    #[test]
    fn accent_names() {
        for a in Accent::ALL {
            assert_eq!(Accent::from_name(&a.name()), Some(a));
        }
        assert_eq!(Accent::from_name("cyan"), None);
        let own = Accent::Custom(0x12ab9f);
        assert_eq!(own.name(), "#12AB9F");
        assert_eq!(Accent::from_name("#12AB9F"), Some(own));
        assert_eq!(Accent::typed(" #12AB9F\n"), Some(own));
        assert_eq!(Accent::typed("1a9"), Some(Accent::Custom(0x11aa99)));
        assert_eq!(Accent::typed("#12ab9"), None);
        assert_eq!(Accent::typed("#ЖЖЖ"), None);
        // Kept in the settings by name; an unknown one is the default.
        assert_eq!(serde_json::to_string(&own).unwrap(), "\"#12AB9F\"");
        assert_eq!(
            serde_json::from_str::<Accent>("\"teal\"").unwrap(),
            Accent::Teal
        );
        assert_eq!(serde_json::from_str::<Accent>("\"#12ab9f\"").unwrap(), own);
        assert_eq!(
            serde_json::from_str::<Accent>("\"cyan\"").unwrap(),
            Accent::Theme
        );
        assert_eq!(Accent::from_name("theme"), Some(Accent::Theme));
        assert_eq!(Accent::Theme.name(), "theme");
    }

    #[test]
    fn every_palette_can_be_read() {
        for theme in Theme::ALL {
            for accent in std::iter::once(Accent::Theme).chain(Accent::ALL) {
                let p = Palette::of(Look {
                    theme,
                    accent,
                    selection: Tint::Accent,
                    playing: Tint::Accent,
                    visual: VisualColours::Accent,
                    scheme: VisualScheme::default(),
                });
                let what = format!("{theme:?} {accent:?}");
                assert!(contrast(p.text, p.list_bg) >= 7.0, "{what}: text");
                assert!(contrast(p.list_text, p.list_bg) >= 7.0, "{what}: lists");
                assert!(contrast(p.text_weak, p.list_bg) >= 4.0, "{what}: weak text");
                // The settings' cards and the column headers too.
                assert!(contrast(p.text, p.card_bg) >= 7.0, "{what}: text on a card");
                assert!(
                    contrast(p.text_weak, p.card_bg) >= 3.5,
                    "{what}: weak text on a card"
                );
                assert!(
                    contrast(p.text_weak, p.panel_bg) >= 3.5,
                    "{what}: weak text on a panel"
                );
                assert!(
                    contrast(p.header_text, p.header_bg) >= 4.0,
                    "{what}: headers"
                );
                assert!(contrast(p.text, p.selected_bg) >= 4.5, "{what}: selected");
                assert!(contrast(p.playing, p.list_bg) >= 3.0, "{what}: playing");
                assert!(
                    contrast(p.on_accent, p.accent) >= 2.5,
                    "{what}: on the accent"
                );
                assert!(contrast(p.accent, p.bar_bg) >= 1.8, "{what}: the accent");
            }
        }
    }
}
