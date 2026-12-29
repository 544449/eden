//! GWToolbox's Faction Leaderboard window's host
//! (`eden_ui::game::faction_leaderboard_window`, `EdenPref::
//! FactionLeaderboardWindow`, off). The rows are the capture table's
//! (`StoC 282` / `283`, `eden_client::qol::faction_leaderboard`); the outpost
//! is the mission's client name string; "Wiki" opens the guild's page
//! through the maps' wiki opener. The close box clears the switch.
//!
//! Eden-original wiring; the window's rules are GWToolbox's (see the model).

use eden_client::options::{EdenPref, PrefId};
use eden_client::qol::faction_leaderboard::{Entry, Leaderboard, wire_text};
use eden_ui::game::Tree;
use eden_ui::game::faction_leaderboard_window::{
    LeaderboardAction, LeaderboardRow, LeaderboardWindow,
};

/// The table, the window and its presses since the last frame.
#[derive(Debug, Default)]
pub(crate) struct FactionHost {
    pub(super) table: Leaderboard,
    window: Option<LeaderboardWindow>,
    actions: Vec<LeaderboardAction>,
}

impl FactionHost {
    /// `282 Capture`'s entry (the capture table's add: rank, allegiance,
    /// faction, the guild's name (32) and tag (5)).
    pub(super) fn add(
        &mut self,
        mission: u16,
        [rank, allegiance]: [u8; 2],
        faction: u32,
        (name, tag): (&[u16], &[u16]),
    ) {
        self.table.add(Entry {
            rank: u32::from(rank),
            allegiance: u32::from(allegiance),
            faction,
            mission: u32::from(mission),
            name: wire_text(name, 32),
            tag: wire_text(tag, 5),
        });
    }

    /// A notify of the window's; `true` when it took it.
    pub(super) fn notify(&mut self, n: eden_ui::game::Notify) -> bool {
        let Some(action) = self.window.as_ref().and_then(|w| w.notify(n)) else {
            return false;
        };
        self.actions.push(action);
        true
    }
}

/// An entry as the window's row (`Draw` 38-49).
fn row(e: &Entry) -> LeaderboardRow {
    let outpost = u16::try_from(e.mission)
        .ok()
        .and_then(|m| eden_base::game_tables::exe_tables().0.name_id(m))
        .ok_or_else(|| format!("Map {}", e.mission));
    LeaderboardRow {
        rank: e.rank.to_string(),
        allegiance: e.allegiance_name(),
        faction: e.faction.to_string(),
        outpost,
        guild: e.guild(),
    }
}

impl super::MapsHud {
    /// Each frame: the window by its switch, its presses applied.
    pub(super) fn faction_frame(&mut self, tree: &mut Tree, res: &mut eden_ui::game::Resources) {
        let host = &mut self.faction;
        let actions = std::mem::take(&mut host.actions);
        let mut closed = false;
        for action in actions {
            match action {
                LeaderboardAction::Closed => closed = true,
                LeaderboardAction::Wiki(i) => {
                    if let Some(e) = host.table.entries().get(i) {
                        self.wiki.open(&e.wiki_url());
                    }
                }
            }
        }
        if closed {
            self.pref_writes
                .push((PrefId::Eden(EdenPref::FactionLeaderboardWindow), 0));
        }
        let shown = self.prefs.faction_leaderboard && !closed;
        if !shown {
            if let Some(w) = host.window.take() {
                w.close(tree);
            }
            return;
        }
        let rows: Vec<LeaderboardRow> = host.table.entries().iter().map(row).collect();
        match host.window.as_mut() {
            Some(w) => {
                // The columns wide enough for their heads.
                w.measure(tree, res);
                w.update(tree, &rows);
            }
            None => host.window = Some(LeaderboardWindow::open(tree, &rows)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::FactionHost;

    /// `282`'s entry keeps its rank, allegiance, faction and the texts
    /// up to their NUL; a `283` then a new `282` starts a new table.
    #[test]
    fn faction_leaderboard_host_reads_the_capture_entry() {
        let mut host = FactionHost::default();
        let units = |t: &str| t.encode_utf16().chain([0, 0x41]).collect::<Vec<u16>>();
        host.add(214, [3, 1], 12_345, (&units("A Guild"), &units("AG")));
        let e = &host.table.entries()[0];
        assert_eq!(
            (e.rank, e.allegiance, e.faction, e.mission),
            (3, 1, 12_345, 214)
        );
        assert_eq!(e.guild(), "A Guild [AG]");
        let r = super::row(e);
        assert_eq!((r.rank.as_str(), r.faction.as_str()), ("3", "12345"));
        assert_eq!(r.allegiance, 27_710, "the client's \"Luxon\"");
        host.table.finalize();
        host.add(215, [1, 0], 1, (&units("B"), &units("B")));
        assert_eq!(host.table.entries().len(), 1);
    }
}
