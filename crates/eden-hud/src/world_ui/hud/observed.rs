//! The observer's parties HUD: the
//! team-party table (`428`–`430` on the item feed,
//! `eden_client::observed_parties::TeamPartyTable`), the team order
//! the hud teams update makes every 5 s, and the panels
//! (`eden_ui::game::observed_parties`), each a party roster of the party
//! feed's bars.
//!
//! Only while observing: `ObservedPartiesHud` replaces the own-character HUD.
//! The table is cleared at every map load. While the pointer is over the HUD a
//! new order is not taken, so the panels do not move under it. Nothing is sent.
//!
//! Assumed: `430`'s rank is its first value, as `428`'s is.
//!
//! Eden-original glue; the rules are `eden_client::observed_parties`'.

use eden_client::observed_parties::{
    HudInputs, TeamPartyTable, TeamPartyUpdate, UPDATE_MS, hud_teams,
};
use eden_client::ui_strings::{StringKey, StringService};
use eden_link::game::{ItemMessage, MiscMessage};
use eden_ui::game::observed_parties::{ObservedPartiesHud, PanelView};
use eden_ui::game::party::BarView;
use eden_ui::game::{Notify, Tree};

use super::wire_pool::WirePool;

/// One team's first party for the switch ([`ObservedHost::team_parties`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TeamPartyRow {
    pub party: u32,
    /// The team-party table's header.
    pub header: Option<Vec<u16>>,
    /// The party colour.
    pub colour: u32,
    /// The party tabard.
    pub tabard: Option<eden_client::tabard::GuildTabard>,
}

/// The table, the HUD and its party list.
#[derive(Debug, Default)]
pub(crate) struct ObservedHost {
    table: TeamPartyTable,
    hud: Option<ObservedPartiesHud>,
    /// The teams as first parties.
    parties: Vec<u32>,
    /// The panels' headers by party ([`Self::header_key`]).
    headers: Vec<(u32, StringKey)>,
    /// When the hud teams update runs next (host ms).
    next_ms: Option<u64>,
    wires: WirePool,
}

/// One team-party message as the table's input.
fn update(m: &MiscMessage) -> Option<TeamPartyUpdate> {
    Some(match m {
        MiscMessage::TeamPartyBase {
            a,
            b,
            c,
            color,
            name,
            ..
        } => TeamPartyUpdate::Create {
            party: u32::from(*a),
            token: *b,
            flags: u32::from(*c),
            colour: u32::from(*color),
            name: name.0.clone(),
        },
        MiscMessage::TeamPartyAccount {
            a,
            values: [rank, _],
            name,
        } => TeamPartyUpdate::Account {
            party: u32::from(*a),
            rank: *rank,
            name: name.0.clone(),
        },
        MiscMessage::TeamPartyGuild {
            a,
            tabard: (bytes, emblem, dye),
            values: [rank, _],
            name,
            tag,
        } => {
            // The cape's seven words, narrowed on the wire (as `413`'s,
            // `tabard::TeamTabard::from_observe_team`).
            let [
                background_colour,
                pattern_colour,
                emblem_colour,
                background,
                pattern,
            ] = bytes.map(u32::from);
            TeamPartyUpdate::Guild {
                party: u32::from(*a),
                rank: *rank,
                name: name.0.clone(),
                tag: tag.0.clone(),
                tabard: eden_client::tabard::GuildTabard {
                    background_colour,
                    pattern_colour,
                    emblem_colour,
                    background,
                    pattern,
                    emblem: u32::from(*emblem),
                    dye: u32::from(*dye),
                },
            }
        }
        _ => return None,
    })
}

impl ObservedHost {
    /// One item-feed message: the team-party table's.
    pub(crate) fn pump(&mut self, m: &ItemMessage) {
        if let ItemMessage::TeamParty(misc) = m
            && let Some(u) = update(misc)
        {
            self.table.apply(u);
        }
    }

    /// A map load: the table goes.
    pub(crate) fn reset(&mut self) {
        self.table.clear();
        self.parties.clear();
        self.headers.clear();
        self.next_ms = None;
    }

    /// A press on a panel's section header; `true` when taken.
    pub(crate) fn on_notify(&mut self, tree: &mut Tree, notify: Notify) -> bool {
        self.hud
            .as_mut()
            .is_some_and(|hud| hud.on_notify(tree, notify))
    }

    /// One frame at `now_ms`: shut unless `observing`; else the team order
    /// when due (`inputs`, read only then), and the panels with each
    /// party's header and `bars`.
    pub(crate) fn frame(
        &mut self,
        tree: &mut Tree,
        service: &mut StringService,
        now_ms: u64,
        observing: bool,
        inputs: impl FnOnce(&mut dyn FnMut(&HudInputs<'_>)),
        bars: impl Fn(u32) -> Option<(Vec<BarView>, [Vec<BarView>; 2])>,
    ) {
        if !observing {
            if let Some(hud) = self.hud.take() {
                hud.close(tree);
            }
            self.parties.clear();
            self.headers.clear();
            self.next_ms = None;
            return;
        }
        let hud = self
            .hud
            .get_or_insert_with(|| ObservedPartiesHud::open(tree));
        if self.next_ms.is_none_or(|t| now_ms >= t) {
            self.next_ms = Some(now_ms.saturating_add(UPDATE_MS));
            if !hud.hovered(tree) {
                let table = &self.table;
                let parties = &mut self.parties;
                inputs(&mut |i| {
                    *parties = hud_teams(i)
                        .into_iter()
                        .filter_map(|token| table.party_of(token, 0))
                        .collect();
                });
            }
        }
        let wires = &mut self.wires;
        let views: Vec<PanelView> = self
            .parties
            .iter()
            .map(|&party| {
                // The team agents under their headers.
                let (bars, sections) = bars(party).unwrap_or_default();
                PanelView {
                    party,
                    header: wires.key(service, self.table.header(party)),
                    colour: self.table.colour(party),
                    bars,
                    sections,
                }
            })
            .collect();
        wires.sweep(service);
        self.headers = views
            .iter()
            .filter_map(|v| Some((v.party, v.header?)))
            .collect();
        hud.sync(tree, &views);
    }

    /// The manual target on the HUD's panels.
    pub(crate) fn set_selected(&self, tree: &mut Tree, agent: Option<u32>) {
        if let Some(hud) = &self.hud {
            hud.set_selected(tree, agent);
        }
    }

    /// The teams' first parties in id order, each with its header, colour
    /// and cape: the party window's switch while observing
    /// (`super::observe_switch`).
    pub(crate) fn team_parties(&self) -> Vec<TeamPartyRow> {
        let mut parties = self.parties.clone();
        parties.sort_unstable();
        parties
            .into_iter()
            .map(|party| TeamPartyRow {
                party,
                header: self.table.header(party),
                colour: self.table.colour(party),
                tabard: self.table.tabard(party),
            })
            .collect()
    }

    /// `party`'s header as its panel shows it, while it has one.
    pub(crate) fn header_key(&self, party: u32) -> Option<StringKey> {
        self.headers
            .iter()
            .find_map(|&(p, key)| (p == party).then_some(key))
    }

    /// The party's guild `(name, tag)` (`430`), if any.
    pub(crate) fn guild(&self, party: u32) -> Option<(String, String)> {
        self.table
            .guild(party)
            .map(|(n, t)| (String::from_utf16_lossy(n), String::from_utf16_lossy(t)))
    }

    /// Every party of the team `token` (the team's party id `(token,
    /// i)` until 0).
    pub(crate) fn parties_of(&self, token: u32) -> Vec<u32> {
        self.table.parties_of(token)
    }

    /// The team's first party in the table (tests).
    #[cfg(test)]
    pub(crate) fn party_of(&self, token: u32) -> Option<u32> {
        self.table.party_of(token, 0)
    }

    /// The HUD's parties, left to right (tests).
    #[cfg(test)]
    pub(crate) fn shown(&self) -> Vec<u32> {
        self.hud
            .as_ref()
            .map_or_default(ObservedPartiesHud::parties)
    }
}

#[cfg(test)]
mod tests {
    use eden_client::observed_parties::ScoredAgent;
    use eden_client::ui_strings::StringService;
    use eden_link::game::{ItemMessage, MiscMessage};

    use super::ObservedHost;
    use crate::world_ui::test_support::stepped_1024x768 as tree;

    const RED: u32 = 0x11;
    const BLUE: u32 = 0x22;

    fn base(party: u16, token: u32) -> ItemMessage {
        ItemMessage::TeamParty(MiscMessage::TeamPartyBase {
            a: party,
            b: token,
            c: 0,
            color: 0,
            territory: 0,
            name: eden_link::guild::EncodedText("Team".encode_utf16().collect()),
        })
    }

    /// `429` maps the teams to parties; the viewpoint's team comes first;
    /// not observing closes the HUD; a map load forgets the table.
    #[test]
    fn the_hud_shows_the_teams_first_parties_while_observing() {
        let mut tree = tree();
        let mut service = StringService::unavailable();
        let mut host = ObservedHost::default();
        host.pump(&base(5, RED));
        host.pump(&base(9, BLUE));
        let agents = [
            ScoredAgent {
                agent: 1,
                token: RED,
                position: [0.0, 0.0],
            },
            ScoredAgent {
                agent: 2,
                token: BLUE,
                position: [0.0, 0.0],
            },
        ];
        let mut frame = |host: &mut ObservedHost, now, observing, viewpoint| {
            host.frame(
                &mut tree,
                &mut service,
                now,
                observing,
                |take| {
                    take(&eden_client::observed_parties::HudInputs {
                        player_tokens: &[RED, BLUE],
                        agents: &agents,
                        viewpoint,
                        manual: None,
                    });
                },
                |_| Some(Default::default()),
            );
        };
        frame(&mut host, 0, true, Some((2, [0.0, 0.0])));
        assert_eq!(host.shown(), [9, 5], "BLUE holds the viewpoint");
        assert!(host.header_key(9).is_some(), "its panel's header");
        frame(&mut host, 1_000, true, Some((1, [0.0, 0.0])));
        assert_eq!(host.shown(), [9, 5], "not due for 5 s");
        frame(&mut host, 5_000, true, Some((1, [0.0, 0.0])));
        assert_eq!(host.shown(), [5, 9], "the next update");
        frame(&mut host, 6_000, false, None);
        assert_eq!(host.shown(), Vec::<u32>::new(), "closed");
        assert_eq!(host.header_key(9), None, "no panel, no header");
        host.reset();
        frame(&mut host, 7_000, true, Some((1, [0.0, 0.0])));
        assert_eq!(host.shown(), Vec::<u32>::new(), "no table, no parties");
    }
}
