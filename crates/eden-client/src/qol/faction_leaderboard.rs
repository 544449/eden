//!GWToolbox's Faction Leaderboard window
//!(`Windows/FactionLeaderboardWindow.cpp`, d67747b9b) lists GWCA's
//!`GuildContext::factions_outpost_guilds`, the client's guild capture table,
//!which `StoC 282 Capture` fills and `283 CaptureFinalize` closes
//!(`world_map::capture`).
//!
//! | Rule | Source |
//! |---|---|
//! | An entry is rank, allegiance (the faction id), faction points, name (32 units), tag (5) and the mission | GWCA `TownAlliance` |
//! | An add after a finalize first empties the table | `Add` |
//! | A row: rank, "Luxon" for allegiance 1 else "Kurzick", faction, the outpost's name, `name [tag]` | `FactionLeaderboardWindow::Draw` 36-55 |
//! | No rows: "Enter a Canthan outpost to see data" | `Draw` 57-61 |
//!
//! Source: rules from GWToolbox++ `FactionLeaderboardWindow.cpp` (MIT).

/// "Luxon" and "Kurzick" in the client's string table.
const LUXON: u32 = 27_710;
const KURZICK: u32 = 27_709;

/// One table entry.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Entry {
    /// `rank`.
    pub rank: u32,
    /// `allegiance` (the faction id; 1 Luxon).
    pub allegiance: u32,
    /// `faction` (points).
    pub faction: u32,
    /// The outpost (`EMission`).
    pub mission: u32,
    /// The guild's name.
    pub name: String,
    /// Its tag.
    pub tag: String,
}

impl Entry {
    /// `Draw`'s allegiance text, as the client's string id.
    #[must_use]
    pub const fn allegiance_name(&self) -> u32 {
        if self.allegiance == 1 { LUXON } else { KURZICK }
    }

    /// `Draw`'s guild column: `name [tag]`.
    #[must_use]
    pub fn guild(&self) -> String {
        format!("{} [{}]", self.name, self.tag)
    }

    /// The guild's wiki page (`GuiUtils::OpenWiki(L"Guild:" + name)`,
    /// through `WikiUrl`: `quest_path::qol::page_url`).
    #[must_use]
    pub fn wiki_url(&self) -> String {
        crate::quest_path::qol::page_url(&format!("Guild:{}", self.name))
    }
}

/// The text of a wire string: up to its first NUL, at most `max` units.
#[must_use]
pub fn wire_text(units: &[u16], max: usize) -> String {
    let end = units
        .iter()
        .take(max)
        .position(|&c| c == 0)
        .unwrap_or_else(|| units.len().min(max));
    String::from_utf16_lossy(units.get(..end).unwrap_or_default())
}

/// The capture table's entries in arrival order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Leaderboard {
    entries: Vec<Entry>,
    finalized: bool,
}

impl Leaderboard {
    /// `282 Capture` (`Add`): an add after a finalize starts a new table.
    pub fn add(&mut self, entry: Entry) {
        if self.finalized {
            self.entries.clear();
            self.finalized = false;
        }
        self.entries.push(entry);
    }

    /// `283 CaptureFinalize`.
    pub const fn finalize(&mut self) {
        self.finalized = true;
    }

    /// The entries, in arrival order (GWToolbox draws the array as kept).
    #[must_use]
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }
}

#[cfg(test)]
mod tests {
    use super::{Entry, Leaderboard, wire_text};

    /// The table keeps arrival order, a batch after a finalize replaces
    /// it, and a row reads as GWToolbox draws it. Fails when `add` does not
    /// clear after a finalize.
    #[test]
    fn faction_leaderboard_rows_follow_the_town_table() {
        let row = |rank, allegiance, name: &str| Entry {
            rank,
            allegiance,
            faction: 1000 * rank,
            mission: 77,
            name: name.to_owned(),
            tag: "TAG".to_owned(),
        };
        let mut t = Leaderboard::default();
        t.add(row(1, 1, "First Guild"));
        t.add(row(2, 0, "Second"));
        t.finalize();
        assert_eq!(t.entries().len(), 2);
        let first = &t.entries()[0];
        assert_eq!(
            (first.allegiance_name(), first.guild()),
            (super::LUXON, "First Guild [TAG]".to_owned())
        );
        assert_eq!(t.entries()[1].allegiance_name(), super::KURZICK);
        assert_eq!(
            first.wiki_url(),
            crate::quest_path::qol::page_url("Guild:First Guild")
        );
        assert!(crate::quest_path::qol::is_wiki_url(&first.wiki_url()));
        t.add(row(5, 1, "Next"));
        assert_eq!(t.entries().len(), 1, "a new batch");
        let units: Vec<u16> = "Ab\0zz".encode_utf16().collect();
        assert_eq!(wire_text(&units, 32), "Ab");
        assert_eq!(wire_text(&units, 1), "A");
    }
}
