//! The Hero Builds editor's hero selector order
//! (GWToolbox `Utils/TeamBuild.cpp` `SortedHeroIDs` 281–309, `HeroSortByName`
//! / `HeroSortByProfession` 266–279; `HeroBuildsWindow::sort_by_profession`,
//! `HeroBuildsWindow.cpp` 654, `e5189c58c`): every hero but "no hero",
//! by name (case-insensitive), or by profession (None last) then name.
//! The editor that shows it is [`super::edit`]; this is its hero rule.
//!
//! Source: GWToolbox++ `TeamBuild.cpp`; hero ids and default professions from GWCA `Constants.h`
//! (`HeroID`, `HeroProfs`). The default professions are GWCA's; a hero's professions reach the
//! client from the server.

/// `HeroIndexToID` without `NoHero`: the selector's heroes, GWToolbox's
/// list order (GWCA `HeroID` numbers).
pub const HEROES: [u32; 39] = [
    2, 6, 18, 5, 12, 19, 3, 7, 27, 4, 14, 21, 1, 15, 24, 8, 10, 26, 13, 20, 36, 25, 37, 11, 17, 22,
    9, 16, 23, 28, 29, 30, 31, 32, 33, 34, 35, 38, 39,
];

/// GWCA `HeroProfs` by `HeroID` (0 `None`; the mercenaries' are their
/// Eden's choice, read at run time).
pub const DEFAULT_PROFESSIONS: [u8; 40] = [
    0, 5, 1, 3, 4, 2, 1, 3, 6, 10, 6, 9, 2, 7, 4, 0, 10, 9, 1, 2, 7, 4, 9, 10, 5, 8, 6, 3, 0, 0, 0,
    0, 0, 0, 0, 0, 7, 8, 1, 5,
];

/// `SortedHeroIDs`: [`HEROES`] ordered by `name` (case-insensitive), or
/// with `by_profession` by `profession` first (0, none, last) then name.
/// A hero without a name sorts as an empty one (GWToolbox retries until
/// every name decoded).
#[must_use]
pub fn sorted_heroes(
    by_profession: bool,
    name: impl Fn(u32) -> Option<String>,
    profession: impl Fn(u32) -> u8,
) -> Vec<u32> {
    let mut keyed: Vec<(u8, String, u32)> = HEROES
        .iter()
        .map(|&h| {
            let p = if by_profession { profession(h) } else { 0 };
            // None after every profession.
            let rank = if p == 0 { u8::MAX } else { p };
            (rank, name(h).unwrap_or_default().to_lowercase(), h)
        })
        .collect();
    keyed.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    keyed.into_iter().map(|(_, _, h)| h).collect()
}

#[cfg(test)]
mod tests {
    use super::{DEFAULT_PROFESSIONS, HEROES, sorted_heroes};

    fn name(h: u32) -> String {
        format!("Hero {h:02}")
    }

    fn prof(h: u32) -> u8 {
        DEFAULT_PROFESSIONS
            .get(usize::try_from(h).unwrap_or(0))
            .copied()
            .unwrap_or(0)
    }

    /// By name: alphabetical, every hero once, no "no hero"; by
    /// profession: Warriors (1) first, the professionless (Razah, the
    /// mercenaries) last, by name within. Fails when None is not last.
    #[test]
    fn heroes_sort_by_name_or_profession() {
        let by_name = sorted_heroes(false, |h| Some(name(h)), prof);
        assert_eq!(by_name.len(), HEROES.len());
        assert_eq!(by_name[..3], [1, 2, 3]);
        assert!(!by_name.contains(&0));
        let by_prof = sorted_heroes(true, |h| Some(name(h)), prof);
        assert_eq!(by_prof[..4], [2, 6, 18, 38], "the Warriors, by name");
        assert_eq!(prof(*by_prof.last().unwrap_or(&0)), 0, "None last");
        assert!(by_prof.ends_with(&[15, 28, 29, 30, 31, 32, 33, 34, 35]));
    }
}
