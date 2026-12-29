//! GWToolbox's custom party sort (`PartyWindowModule.cpp`, `upstream/dev`):
//! the party
//! window's players reordered by a profession list picked per map and party
//! size. **OURS** in Eden: local only, nothing is sent, and off unless the
//! Eden option is on (`crate::options::EdenPref::PartySort`).
//!
//! | Here | GWToolbox |
//! |---|---|
//! | [`PartySorting`] | `struct PartySorting` :437 (`sorting_by_profession` packs `primary << 8 \| secondary`) |
//! | [`choose`] | `RefreshPartySortHandler` :526 |
//! | [`rank`] | `PartySortHandler`'s `CalcSortPos` :467 |
//! | [`sort_players`] | `PartySortHandler` :447, installed by `OverridePartySortOrder` :520 on the health bars' player list |
//! | [`parse`] | `LoadSettings`' `party_sortings` :1139 (an empty order is dropped) |
//!
//! GWToolbox breaks a full tie on the players' encoded names (:512, though
//! its comment says "maintain original order"); Eden keeps the client's
//! order there (a stable sort).

/// A profession byte that matches nothing (`ProfessionByte::None`): an
/// order entry's "Any".
pub const ANY: u8 = 0;

/// One sort rule (`struct PartySorting`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PartySorting {
    /// The map it applies to; 0 any (`MapID::None`).
    pub map_id: u32,
    /// The party's player count it applies to; 0 any.
    pub party_size: u32,
    /// (primary, secondary) profession bytes, first first; [`ANY`] matches
    /// nothing on its side.
    pub order: Vec<(u8, u8)>,
}

/// The rule for this map and player count (`RefreshPartySortHandler` :532):
/// of the rules whose map and size fit, the last one that is not less
/// specific than the best so far — an any-map rule never replaces a map
/// rule, an any-size rule never replaces a size rule (:539-:540).
#[must_use]
pub fn choose(rules: &[PartySorting], map_id: u32, party_size: u32) -> Option<&PartySorting> {
    let mut best: Option<&PartySorting> = None;
    for rule in rules {
        if rule.map_id != 0 && rule.map_id != map_id {
            continue;
        }
        if rule.party_size != 0 && rule.party_size != party_size {
            continue;
        }
        if let Some(b) = best {
            if rule.map_id == 0 && b.map_id != 0 {
                continue;
            }
            if rule.party_size == 0 && b.party_size != 0 {
                continue;
            }
        }
        best = Some(rule);
    }
    best
}

/// A player's place in `order` and how well it matched (`CalcSortPos`:
/// 467-:485): each entry scores one for a primary match and one for a
/// secondary match ([`ANY`] scores nothing); the best score wins, the
/// earlier entry on a tie. The score starts below zero (:487), so any
/// non-empty order places every player — a player matching nothing lands on
/// entry 0 with score 0. `None` only for an empty order.
#[must_use]
pub fn rank(order: &[(u8, u8)], professions: (u8, u8)) -> Option<(usize, usize)> {
    let (primary, secondary) = professions;
    let mut best: Option<(usize, usize)> = None;
    for (i, &(p, s)) in order.iter().enumerate() {
        let quality = [p != ANY && p == primary, s != ANY && s == secondary]
            .into_iter()
            .filter(|&m| m)
            .count();
        // Strictly better: `i` only grows, so the earlier entry keeps a tie.
        if best.is_none_or(|(_, q)| quality > q) {
            best = Some((i, quality));
        }
    }
    best
}

/// Reorders `players` by `rule` (`PartySortHandler` :494-:512): a lower
/// place first, then a higher score; an unplaced player last. Equal players
/// keep their order. `professions` gives a player's (primary, secondary);
/// `None` (no `166` yet) ranks as two [`ANY`] bytes (Assumed: the client
/// agent's zeroed bytes; GWToolbox leaves a pair with a missing agent
/// unordered, :463).
pub fn sort_players<T>(
    players: &mut [T],
    rule: &PartySorting,
    professions: impl Fn(&T) -> Option<(u8, u8)>,
) {
    players.sort_by_cached_key(|p| {
        let rank = rank(&rule.order, professions(p).unwrap_or((ANY, ANY)));
        rank.map_or((usize::MAX, std::cmp::Reverse(0)), |(place, quality)| {
            (place, std::cmp::Reverse(quality))
        })
    });
}

/// The rules in `text`, one per line: `map_id party_size p/s p/s …` with
/// the game's profession bytes (0 any, at most [`crate::armory::MAX_PROFESSION`]);
/// `#` starts a comment; a leading UTF-8 BOM (Notepad's "UTF-8 with BOM") is
/// dropped. A line that does not read, or has no order, is skipped and
/// counted (the second value).
#[must_use]
pub fn parse(text: &str) -> (Vec<PartySorting>, usize) {
    let mut rules = Vec::new();
    let mut skipped = 0;
    let text = text.strip_prefix(BOM).unwrap_or(text);
    for line in text.lines() {
        let line = line.split_once('#').map_or(line, |(l, _)| l).trim();
        if line.is_empty() {
            continue;
        }
        match parse_line(line) {
            Some(rule) => rules.push(rule),
            None => skipped = usize::saturating_add(skipped, 1),
        }
    }
    (rules, skipped)
}

/// The byte-order mark `std::fs::read_to_string` keeps.
const BOM: char = '\u{feff}';
/// The last profession byte (`ProfessionByte` 10, Dervish).
const MAX_PROFESSION: u8 = crate::armory::MAX_PROFESSION;

/// One [`parse`] line.
fn parse_line(line: &str) -> Option<PartySorting> {
    let mut words = line.split_whitespace();
    let map_id = words.next()?.parse().ok()?;
    let party_size = words.next()?.parse().ok()?;
    let order = words
        .map(|w| {
            let (p, s) = w.split_once('/')?;
            let byte = |v: &str| v.parse().ok().filter(|&b: &u8| b <= MAX_PROFESSION);
            Some((byte(p)?, byte(s)?))
        })
        .collect::<Option<Vec<_>>>()?;
    (!order.is_empty()).then_some(PartySorting {
        map_id,
        party_size,
        order,
    })
}

/// The profession words of the order cell, as
/// `ToolboxUtils::GetProfessionAcronym` names them (`PartyWindowModule.cpp`
/// 685–690 shows each pair as `acronym/acronym`), index = the byte. "Any"
/// is Eden's word for byte 0 (no profession).
const ACRONYMS: [&str; 11] = ["Any", "W", "R", "Mo", "N", "Me", "E", "A", "Rt", "P", "D"];

/// One order word's byte: an acronym ([`ACRONYMS`], any case) or the
/// number.
fn profession(word: &str) -> Option<u8> {
    match ACRONYMS.iter().position(|a| a.eq_ignore_ascii_case(word)) {
        Some(i) => u8::try_from(i).ok(),
        None => word.parse().ok().filter(|&b: &u8| b <= MAX_PROFESSION),
    }
}

/// The party sort list's rows (map, party size, order) as rules; a row
/// whose order does not read or is empty is dropped (`Add Sorting` refuses
/// an empty order, 829: "At least one profession entry is required").
#[must_use]
pub fn rules_from_rows(rows: &[crate::qol::lists::Row]) -> Vec<PartySorting> {
    use crate::qol::lists::{number_at, text_at};
    rows.iter()
        .filter_map(|r| {
            let order = text_at(r, 2)
                .split_whitespace()
                .map(|w| {
                    let (p, s) = w.split_once('/')?;
                    Some((profession(p)?, profession(s)?))
                })
                .collect::<Option<Vec<_>>>()?;
            (!order.is_empty()).then(|| PartySorting {
                map_id: u32::try_from(number_at(r, 0)).unwrap_or(0),
                party_size: u32::try_from(number_at(r, 1)).unwrap_or(0),
                order,
            })
        })
        .collect()
}

/// The rules of a `party-sort.txt` (the file the option read before the
/// list editor) as the list's rows, for a one-time import.
#[must_use]
pub fn rows_from_rules(rules: &[PartySorting]) -> Vec<crate::qol::lists::Row> {
    rules
        .iter()
        .map(|r| {
            let order: Vec<String> = r
                .order
                .iter()
                .map(|&(p, s)| {
                    let word = |b: u8| ACRONYMS.get(usize::from(b)).copied().unwrap_or("Any");
                    format!("{}/{}", word(p), word(s))
                })
                .collect();
            vec![
                r.map_id.to_string(),
                r.party_size.to_string(),
                order.join(" "),
            ]
        })
        .collect()
}

#[cfg(test)]
mod tests;
