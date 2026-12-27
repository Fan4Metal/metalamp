//! Numbers as the interface shows them: track times, the length and size
//! of the whole library, bit rates. The `_in` variants take the language,
//! so that tests do not depend on the global one.

use crate::i18n::{Lang, lang};
use std::cmp::Ordering;

/// A track's time: `4:07`, `1:02:03` past an hour.
pub fn time(ms: u64) -> String {
    let s = ms / 1000;
    let (h, m, s) = (s / 3600, s / 60 % 60, s % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// A day as the tables show it, in local time: `2026-10-19` in English,
/// `19.10.2026` in Russian.
pub fn date(unix_secs: u64) -> String {
    let (y, m, d) = crate::win::local_date(unix_secs);
    match lang() {
        Lang::En => format!("{y}-{m:02}-{d:02}"),
        Lang::Ru => format!("{d:02}.{m:02}.{y}"),
    }
}

/// The length of many tracks to the second, for a tooltip:
/// `16:40:20`, `15 d 16:40:20` / `15 дн. 16:40:20`.
pub fn long_duration_in(lang: Lang, ms: u64) -> String {
    let s = ms / 1000;
    let (d, h, m, s) = (s / 86_400, s / 3600 % 24, s / 60 % 60, s % 60);
    let clock = format!("{h}:{m:02}:{s:02}");
    if d == 0 {
        return clock;
    }
    match lang {
        Lang::En => format!("{d} d {clock}"),
        Lang::Ru => format!("{d} дн. {clock}"),
    }
}

pub fn long_duration(ms: u64) -> String {
    long_duration_in(lang(), ms)
}

/// The length of many tracks, as the status line and the playlist show it:
/// `16:40:20`, and from a day on in days and hours, as the statistics:
/// `15 d 16 h` / `15 дн. 16 ч`.
pub fn total_duration_in(lang: Lang, ms: u64) -> String {
    let hours = ms / 3_600_000;
    let (d, h) = (hours / 24, hours % 24);
    match lang {
        _ if d == 0 => long_duration_in(lang, ms),
        Lang::En => format!("{d} d {h} h"),
        Lang::Ru => format!("{d} дн. {h} ч"),
    }
}

pub fn total_duration(ms: u64) -> String {
    total_duration_in(lang(), ms)
}

/// A number's text with the decimal comma of Russian: `0.1` / `0,1`.
pub fn decimal_in(lang: Lang, text: &str) -> String {
    match lang {
        Lang::En => text.to_owned(),
        Lang::Ru => text.replace('.', ","),
    }
}

pub fn decimal(text: &str) -> String {
    decimal_in(lang(), text)
}

/// A size in binary units with two decimals past a kilobyte, as Windows
/// shows it: `49.02 GB` / `49,02 ГБ`.
pub fn size_in(lang: Lang, bytes: u64) -> String {
    let units: [&str; 5] = match lang {
        Lang::En => ["bytes", "KB", "MB", "GB", "TB"],
        Lang::Ru => ["байт", "КБ", "МБ", "ГБ", "ТБ"],
    };
    if bytes < 1024 {
        return format!("{bytes} {}", units[0]);
    }
    let mut value = bytes as f64;
    let mut unit = 0;
    // Rounded as shown: 1023.996 KB is 1.00 MB, not 1024.00 KB.
    while (value * 100.0).round() >= 102_400.0 && unit < units.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    let number = format!("{value:.2}");
    let number = match lang {
        Lang::En => number,
        Lang::Ru => number.replace('.', ","),
    };
    format!("{number} {}", units[unit])
}

pub fn size(bytes: u64) -> String {
    size_in(lang(), bytes)
}

/// A count with its thousands apart: `4,942` / `4 942` (a no-break space).
pub fn number_in(lang: Lang, n: u64) -> String {
    let digits = n.to_string();
    let sep = match lang {
        Lang::En => ",",
        Lang::Ru => "\u{a0}",
    };
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push_str(sep);
        }
        out.push(c);
    }
    out
}

pub fn number(n: u64) -> String {
    number_in(lang(), n)
}

/// A count on a chart's axis: in full under 10,000, else in thousands or
/// millions (`12K` / `12 тыс.`, `1.5M` / `1,5 млн`).
pub fn compact_in(lang: Lang, n: u64) -> String {
    if n < 10_000 {
        return number_in(lang, n);
    }
    let (value, en, ru) = if n < 1_000_000 {
        (n as f64 / 1000.0, "K", "\u{a0}тыс.")
    } else {
        (n as f64 / 1_000_000.0, "M", "\u{a0}млн")
    };
    let text = if value < 100.0 && value.fract() >= 0.05 {
        format!("{value:.1}")
    } else {
        format!("{value:.0}")
    };
    match lang {
        Lang::En => format!("{text}{en}"),
        Lang::Ru => format!("{}{ru}", text.replace('.', ",")),
    }
}

pub fn compact(n: u64) -> String {
    compact_in(lang(), n)
}

/// A share in whole percent (a no-break space before the sign), a small
/// one not shown as none and a nearly whole one not as whole: `0.4 %`,
/// `37 %`, `99 %`.
pub fn percent_in(lang: Lang, part: u64, whole: u64) -> String {
    if whole == 0 {
        return "0\u{a0}%".to_owned();
    }
    let p = part as f64 * 100.0 / whole as f64;
    let text = if part > 0 && p < 1.0 {
        format!("{p:.1}")
    } else if part < whole {
        format!("{:.0}", p.round().min(99.0))
    } else {
        "100".to_owned()
    };
    match lang {
        Lang::En => format!("{text}\u{a0}%"),
        Lang::Ru => format!("{}\u{a0}%", text.replace('.', ",")),
    }
}

pub fn percent(part: u64, whole: u64) -> String {
    percent_in(lang(), part, whole)
}

/// A short time in milliseconds with one decimal: `0.4 ms` / `0,4 мс`.
pub fn millis_in(lang: Lang, secs: f64) -> String {
    let text = format!("{:.1}", secs * 1000.0);
    match lang {
        Lang::En => format!("{text} ms"),
        Lang::Ru => format!("{} мс", text.replace('.', ",")),
    }
}

/// A sample rate: `44.1 kHz` / `44,1 кГц`, `48 kHz`, `22.05 kHz`.
pub fn sample_rate(hz: u32) -> String {
    let khz = khz(hz);
    tr!(
        format!("{khz} kHz"),
        format!("{} кГц", khz.replace('.', ","))
    )
}

/// Hertz as kilohertz, every digit it has: `44.1`, `48`, `22.05` (from
/// the integer: 22050 / 1000 in floats printed as `22.0`).
pub fn khz(hz: u32) -> String {
    let (whole, part) = (hz / 1000, hz % 1000);
    if part == 0 {
        whole.to_string()
    } else {
        format!("{whole}.{}", format!("{part:03}").trim_end_matches('0'))
    }
}

/// The channels in words; `None` for 0.
pub fn channels(n: u8) -> Option<String> {
    match n {
        0 => None,
        1 => Some(tr!("Mono", "Моно").to_owned()),
        2 => Some(tr!("Stereo", "Стерео").to_owned()),
        n => Some(tr!(format!("{n} channels"), format!("{n} кан."))),
    }
}

/// A bit rate in kilobits per second: `192 kbps` / `192 кбит/с`.
pub fn bitrate(kbps: u32) -> String {
    if kbps == 0 {
        return String::new();
    }
    tr!(format!("{kbps} kbps"), format!("{kbps} кбит/с"))
}

/// Compare as Explorer does, ignoring case: runs of digits by their value,
/// the rest by character (metalmpv's `natural_cmp`, made case-blind for
/// names of artists and albums).
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let lower = |s: &str| {
        s.chars()
            .flat_map(char::to_lowercase)
            .collect::<Vec<char>>()
    };
    let (a, b) = (lower(a), lower(b));
    let (mut i, mut j) = (0, 0);
    loop {
        match (a.get(i).copied(), b.get(j).copied()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let start = (i, j);
                while a.get(i).is_some_and(char::is_ascii_digit) {
                    i += 1;
                }
                while b.get(j).is_some_and(char::is_ascii_digit) {
                    j += 1;
                }
                let da: String = a[start.0..i].iter().collect();
                let db: String = b[start.1..j].iter().collect();
                let (ta, tb) = (da.trim_start_matches('0'), db.trim_start_matches('0'));
                let order = ta
                    .len()
                    .cmp(&tb.len())
                    .then_with(|| ta.cmp(tb))
                    .then_with(|| da.len().cmp(&db.len()));
                if order != Ordering::Equal {
                    return order;
                }
            }
            (Some(x), Some(y)) => {
                if x != y {
                    return x.cmp(&y);
                }
                i += 1;
                j += 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn track_times() {
        assert_eq!(time(0), "0:00");
        assert_eq!(time(247_900), "4:07");
        assert_eq!(time(3_723_000), "1:02:03");
    }

    #[test]
    fn library_length_in_both_languages() {
        let ms = ((15 * 86_400 + 16 * 3600 + 40 * 60 + 20) * 1000) as u64;
        assert_eq!(long_duration_in(Lang::En, ms), "15 d 16:40:20");
        assert_eq!(long_duration_in(Lang::Ru, ms), "15 дн. 16:40:20");
        assert_eq!(long_duration_in(Lang::En, 60_000), "0:01:00");
        assert_eq!(total_duration_in(Lang::En, ms), "15 d 16 h");
        assert_eq!(total_duration_in(Lang::Ru, ms), "15 дн. 16 ч");
        assert_eq!(total_duration_in(Lang::Ru, 86_399_000), "23:59:59");
    }

    #[test]
    fn sizes_in_both_languages() {
        let bytes = (49.02 * 1024.0 * 1024.0 * 1024.0) as u64;
        assert_eq!(size_in(Lang::En, bytes), "49.02 GB");
        assert_eq!(size_in(Lang::Ru, bytes), "49,02 ГБ");
        assert_eq!(size_in(Lang::En, 512), "512 bytes");
        assert_eq!(size_in(Lang::En, 1536), "1.50 KB");
        assert_eq!(millis_in(Lang::Ru, 0.00042), "0,4 мс");
        assert_eq!(millis_in(Lang::En, 0.036), "36.0 ms");
    }

    #[test]
    fn counts_and_shares() {
        assert_eq!(number_in(Lang::En, 4942), "4,942");
        assert_eq!(number_in(Lang::Ru, 1_234_567), "1\u{a0}234\u{a0}567");
        assert_eq!(number_in(Lang::En, 999), "999");
        assert_eq!(compact_in(Lang::En, 9999), "9,999");
        assert_eq!(compact_in(Lang::En, 12_000), "12K");
        assert_eq!(compact_in(Lang::En, 12_500), "12.5K");
        assert_eq!(compact_in(Lang::Ru, 1_500_000), "1,5\u{a0}млн");
        assert_eq!(percent_in(Lang::En, 1, 3), "33\u{a0}%");
        assert_eq!(percent_in(Lang::Ru, 1, 300), "0,3\u{a0}%");
        assert_eq!(percent_in(Lang::En, 999, 1000), "99\u{a0}%");
        assert_eq!(percent_in(Lang::En, 5, 5), "100\u{a0}%");
        assert_eq!(percent_in(Lang::En, 0, 0), "0\u{a0}%");
    }

    #[test]
    fn rates_and_rounded_sizes() {
        assert_eq!(khz(44_100), "44.1");
        assert_eq!(khz(48_000), "48");
        assert_eq!(khz(22_050), "22.05");
        assert_eq!(khz(11_025), "11.025");
        assert_eq!(size_in(Lang::En, 1_048_575), "1.00 MB");
        assert_eq!(size_in(Lang::En, 1_048_000), "1023.44 KB");
        assert_eq!(size_in(Lang::En, 2048), "2.00 KB");
    }

    #[test]
    fn natural_order_ignores_case() {
        assert_eq!(natural_cmp("ep2", "ep10"), Ordering::Less);
        assert_eq!(natural_cmp("abba", "ABBA"), Ordering::Equal);
        assert_eq!(natural_cmp("ac/dc", "Accept"), Ordering::Less);
        assert_eq!(natural_cmp("Ария", "ария"), Ordering::Equal);
        assert_eq!(natural_cmp("a1", "a01"), Ordering::Less);
        assert_eq!(natural_cmp("ab", "abc"), Ordering::Less);
    }
}
