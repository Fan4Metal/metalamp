//! The years of the library's left column (`Browse::Years`): the decades
//! with their albums and tracks, each unfolding to its years; the pane is
//! the genres' (`ui::genres::pane`).

use std::collections::BTreeMap;

use crate::library::Library;
use crate::ui::genres::{Group, Pick, Row};
use crate::ui::table::Sort;

/// A year's name; 0: without one.
pub fn year_name(year: u16) -> String {
    match year {
        0 => tr!("Without a year", "Без года").to_owned(),
        _ => year.to_string(),
    }
}

/// The name of the decade that begins with `decade`; 0: without a year.
pub fn decade_name(decade: u16) -> String {
    match decade {
        0 => year_name(0),
        _ => tr!(format!("{decade}s"), format!("{decade}-е")),
    }
}

/// The decades with tracks among those `shown`, and their years: by `sort`
/// (a column of the pane), else the newest first; the albums without a year
/// always last. By the albums' years: an album is in one, whatever its
/// tracks' tags say.
pub fn decades(library: &Library, shown: &[bool], sort: Option<Sort>) -> Vec<Group> {
    // Each year's albums and tracks.
    let mut years: BTreeMap<u16, (u32, u32)> = BTreeMap::new();
    for album in &library.albums {
        let tracks = album.tracks.iter().filter(|&&t| shown[t as usize]).count() as u32;
        if tracks > 0 {
            let n = years.entry(album.year).or_default();
            n.0 += 1;
            n.1 += tracks;
        }
    }
    let mut out: Vec<(u16, Group)> = Vec::new();
    for (&year, &(albums, tracks)) in years.iter().rev() {
        let decade = year / 10 * 10;
        if out.last().is_none_or(|(d, _)| *d != decade) {
            let row = Row {
                pick: Pick::Decade(decade),
                name: decade_name(decade),
                albums: 0,
                tracks: 0,
            };
            out.push((decade, Group { row, items: Vec::new() }));
        }
        let (_, group) = out.last_mut().expect("the decade's");
        group.row.albums += albums;
        group.row.tracks += tracks;
        if year > 0 {
            group.items.push(Row {
                pick: Pick::Year(year),
                name: year_name(year),
                albums,
                tracks,
            });
        }
    }
    if let Some(sort) = sort {
        out.sort_by(|(d, a), (e, b)| {
            (*d == 0)
                .cmp(&(*e == 0))
                .then_with(|| a.row.by_column(&b.row, sort))
        });
        for (_, group) in &mut out {
            group.items.sort_by(|a, b| a.by_column(b, sort));
        }
    }
    out.into_iter().map(|(_, group)| group).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::{Track, TrackId};

    fn lib() -> Library {
        let t = |album: &str, n: u16, year: u16| Track {
            path: format!("{album}/{n}.mp3").into(),
            artist: "One".into(),
            album: album.into(),
            track: n,
            year,
            ..Track::default()
        };
        Library::new(vec![
            t("Old", 1, 1987),
            t("Nineties", 1, 1990),
            t("Nineties", 2, 1990),
            t("Late", 1, 1999),
            // A track of a year of its own: the album's is the earliest.
            t("Late", 2, 2004),
            t("New", 1, 2021),
            t("Lost", 1, 0),
        ])
    }

    fn told(groups: &[Group]) -> Vec<String> {
        groups
            .iter()
            .map(|g| {
                let of = |r: &Row| match r.pick {
                    Pick::Decade(y) | Pick::Year(y) => format!("{y} {}/{}", r.albums, r.tracks),
                    _ => panic!("{r:?}"),
                };
                let years: Vec<String> = g.items.iter().map(of).collect();
                format!("{}: {}", of(&g.row), years.join(", "))
            })
            .collect()
    }

    #[test]
    fn decades_newest_first_with_their_years() {
        let lib = lib();
        let all = vec![true; lib.tracks.len()];
        assert_eq!(
            told(&decades(&lib, &all, None)),
            [
                "2020 1/1: 2021 1/1",
                "1990 2/4: 1999 1/2, 1990 1/2",
                "1980 1/1: 1987 1/1",
                "0 1/1: ",
            ]
        );
        // By the name, the oldest first: those without a year stay last.
        let sort = Sort { column: 0, descending: false };
        let rows = told(&decades(&lib, &all, Some(sort)));
        assert_eq!(rows[0], "1980 1/1: 1987 1/1");
        assert_eq!(rows[1], "1990 2/4: 1990 1/2, 1999 1/2");
        assert_eq!(rows[3], "0 1/1: ");
        // Only what is shown.
        let shown: Vec<bool> = lib.tracks.iter().map(|t| t.album == "Old").collect();
        assert_eq!(told(&decades(&lib, &shown, None)), ["1980 1/1: 1987 1/1"]);
    }

    #[test]
    fn a_year_holds_its_albums_whole() {
        let lib = lib();
        let held = |p: Pick| {
            (0..lib.tracks.len() as TrackId)
                .filter(|&t| p.holds(&lib, None, t))
                .count()
        };
        assert_eq!(held(Pick::Decade(1990)), 4);
        assert_eq!(held(Pick::Year(1999)), 2);
        assert_eq!(held(Pick::Year(2004)), 0);
        assert_eq!(held(Pick::Decade(0)), 1);
    }
}
