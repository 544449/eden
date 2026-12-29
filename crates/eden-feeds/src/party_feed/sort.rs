//! GWToolbox's party sort in the party window (`eden_client::party::sort`):
//! local only (nothing is sent), off unless `EdenPref::PartySort` is on.
//! GWToolbox overrides the sort order of the player list
//! (`OverridePartySortOrder` :520) and re-picks the rule at a map load, a party
//! add or remove and a member's profession change (`OnPostUIMessage`
//! :550-:573); Eden sorts every projection of the window, which covers each of
//! those.
//!
//! The rules are the Options list editor's party sort
//! list (`eden_client::qol::lists`, `eden_client::party::sort::
//! rules_from_rows`), read live; GWToolbox's editor is :640-:840. The rules
//! file the option read before it, [`RULES_FILE`] in Eden's local data
//! directory (`map_id party_size p/s p/s …` per line,
//! `eden_client::party::sort::parse`), is taken into the list once
//! ([`read_rules_file`], `crate::options::lists`).

use eden_client::party::sort::{PartySorting, choose, parse, sort_players};

/// The rules file in Eden's local data directory
/// (`eden_base::profile`).
const RULES_FILE: &str = "party-sort.txt";

/// The option, its rules and the map the rule is picked for.
#[derive(Debug, Default)]
pub(super) struct PartySort {
    /// `EdenPref::PartySort`.
    on: bool,
    /// The list's rules.
    rules: Vec<PartySorting>,
    /// The map's id, once the shell named it; 0 (any-map rules only) until
    /// then.
    map: Option<u32>,
}

impl PartySort {
    /// Switches the sort; `true` when it changed.
    pub(super) fn set_on(&mut self, on: bool) -> bool {
        std::mem::replace(&mut self.on, on) != on
    }

    /// The list's rules; `true` when they changed while the
    /// sort is on.
    pub(super) fn set_rules(&mut self, rules: Vec<PartySorting>) -> bool {
        if self.rules == rules {
            return false;
        }
        self.rules = rules;
        self.on
    }

    /// The map's id; `true` when it changed while the sort is on.
    pub(super) fn set_map(&mut self, id: u32) -> bool {
        self.map.replace(id) != Some(id) && self.on
    }

    /// On, with `rules` on `map` (a test never reads the rules file).
    #[cfg(test)]
    pub(super) fn with_rules(rules: Vec<PartySorting>, map: u32) -> Self {
        Self {
            on: true,
            rules,
            map: Some(map),
        }
    }

    /// Reorders the local party's player rows by the rule for this map and
    /// player count (`RefreshPartySortHandler` :526-:545, `GetPartyPlayerCount`);
    /// off, or with no rule, the client's order stays.
    pub(super) fn apply<T>(&self, players: &mut [T], professions: impl Fn(&T) -> Option<(u8, u8)>) {
        if !self.on {
            return;
        }
        let size = u32::try_from(players.len()).unwrap_or(u32::MAX);
        if let Some(rule) = choose(&self.rules, self.map.unwrap_or(0), size) {
            sort_players(players, rule, professions);
        }
    }
}

/// The rules file's rules; none in a test build (a test never reads the
/// user's file), without a file, or when it cannot be read. Unread lines
/// are reported.
pub fn read_rules_file() -> Vec<PartySorting> {
    if cfg!(any(test, feature = "test-support")) {
        return Vec::new();
    }
    let Some(path) = eden_base::profile::data_file(RULES_FILE) else {
        return Vec::new();
    };
    let Ok(text) = std::fs::read_to_string(&path) else {
        tracing::info!("party sort: no rules file");
        return Vec::new();
    };
    let (rules, skipped) = parse(&text);
    if skipped > 0 {
        eden_base::report(&format_args!(
            "{}: {skipped} party sort lines not read",
            path.display()
        ));
    }
    rules
}

#[cfg(test)]
mod tests {
    use super::PartySort;
    use eden_client::party::sort::{ANY, PartySorting};

    const WARRIOR: u8 = 1;
    const MONK: u8 = 3;
    const ELEMENTALIST: u8 = 6;

    /// Monks first, then elementalists, on map 7 only.
    fn sort(on: bool) -> PartySort {
        PartySort {
            on,
            rules: vec![PartySorting {
                map_id: 7,
                party_size: 0,
                order: vec![(MONK, ANY), (ELEMENTALIST, ANY)],
            }],
            map: Some(7),
        }
    }

    /// (player, professions) in the client's order.
    const PARTY: [(u32, (u8, u8)); 3] = [
        (1, (ELEMENTALIST, ANY)),
        (2, (WARRIOR, ANY)),
        (3, (MONK, ANY)),
    ];

    fn sorted(sort: &PartySort) -> Vec<u32> {
        let mut players = PARTY.to_vec();
        sort.apply(&mut players, |p| Some(p.1));
        players.into_iter().map(|p| p.0).collect()
    }

    #[test]
    fn only_the_maps_own_rule_sorts_while_on() {
        assert_eq!(sorted(&sort(false)), [1, 2, 3], "off: the client's order");
        assert_eq!(sorted(&sort(true)), [3, 2, 1], "the map's rule");
        let mut on = sort(true);
        assert!(on.set_map(8));
        assert_eq!(sorted(&on), [1, 2, 3], "another map has no rule");
        let mut off = sort(false);
        assert!(!off.set_map(8), "off: a map change shows nothing new");
    }

    /// The rules are the list's as it changes (no file
    /// read): a new list re-sorts at once, the same list again changes
    /// nothing. Fails if `set_rules` does not keep the rules.
    #[test]
    fn the_rules_follow_the_list() {
        let mut s = sort(true);
        let warriors = vec![PartySorting {
            map_id: 0,
            party_size: 0,
            order: vec![(WARRIOR, ANY)],
        }];
        assert!(s.set_rules(warriors.clone()));
        assert_eq!(sorted(&s), [2, 1, 3]);
        assert!(!s.set_rules(warriors));
    }
}
