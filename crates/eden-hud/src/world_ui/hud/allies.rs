//! The party window's pets and allies
//! (`eden_ui::game::party::allies`) and GWToolbox's special NPCs
//! (`eden_client::qol::special_npcs`) on the world UI.
//!
//! - `178 PetAdd` / `179 PetRemove` keep the pets; a map load drops them
//!   (assumed: the agents go with the map).
//! - Each frame after the name tags, the local party's team agents get
//!   their class flags from the session's records, and the special NPCs are
//!   picked from the session's agents: an NPC model, not dead
//!   (`agent_stats::STATUS_DEAD`), not an enemy (the relation read
//!   over the player's team token), on the list for this map, in an
//!   explorable area, with [`EdenPref::PartySpecialNpcs`] on.
//!
//! Source: GWToolbox++
//! `PartyWindowModule.cpp` (`origin/dev` `090f4ef59`).
//!
//! [`EdenPref::PartySpecialNpcs`]: eden_client::options::EdenPref::PartySpecialNpcs

use std::collections::BTreeSet;

use eden_client::agent_text::filter::{MissionMap, Relation};
use eden_client::qol::party_names::{self, PartyNamePrefs};
use eden_client::qol::special_npcs::{Seen, SpecialNpcs};
use eden_link::game::{CharacterMisc, ItemMessage};
use eden_ui::game::Tree;

use super::super::WorldUi;
use eden_feeds::party_feed::RosterExtras;

/// One message on the party's team agents, kept in wire
/// order until the team-party table of the same frame is pumped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TeamAgent {
    /// `170 NotifyTeamDisplay {agent, token, class}`.
    Display { agent: u32, token: u32, class: u32 },
    /// `62 BlankAgent`.
    Blank { agent: u32 },
    /// `90 ClassPlayerBlank`: the player's agent.
    PlayerBlank { player: u32 },
}

/// `170`'s class word's tag bits and the monster class's tag.
const TEAM_CLASS_MASK: u32 = 0xf000_0000;
/// See [`TEAM_CLASS_MASK`].
const TEAM_CLASS_MONSTER: u32 = 0x2000_0000;

/// The pets and the map.
#[derive(Debug, Default)]
pub(super) struct AlliesHost {
    /// The pets.
    pets: BTreeSet<u32>,
    /// `GW::Map::GetMapID()`.
    mission: Option<u32>,
    /// This frame's team-agent messages, in wire order.
    team: Vec<TeamAgent>,
    /// Owner → its pet's record (`178`, `98`, `99`).
    pet_of: std::collections::BTreeMap<u32, eden_client::qol::pet_hotkey::Pet>,
    /// Pet → its coded name (`178`'s).
    pet_names: std::collections::BTreeMap<u32, Vec<u16>>,
    /// Player → `calledTargetId` (`52`; 0 none).
    called: std::collections::BTreeMap<u32, u32>,
    /// The dead Imperial Guard summons seen last frame.
    dead_imperials: BTreeSet<u32>,
}

impl AlliesHost {
    /// `178` / `179`; `170` / `62` / `90` kept for `qol_team_agents`.
    fn pump(&mut self, m: &ItemMessage) {
        match m {
            ItemMessage::Service(CharacterMisc::PetAdd {
                pet,
                owner,
                name,
                mode,
                ..
            }) => {
                self.pets.insert(*pet);
                self.pet_names.insert(*pet, name.0.clone());
                self.pet_of.insert(
                    *owner,
                    eden_client::qol::pet_hotkey::Pet {
                        agent: *pet,
                        mode: (*mode),
                        target: 0,
                    },
                );
            }
            // A pet's rename: its name, when it has one.
            ItemMessage::Service(CharacterMisc::PetRename { agent, name }) => {
                if let Some(n) = self.pet_names.get_mut(agent) {
                    n.clone_from(&name.0);
                }
            }
            ItemMessage::Service(CharacterMisc::PetRemove { agent }) => {
                self.pets.remove(agent);
                self.pet_names.remove(agent);
                self.pet_of.retain(|_, p| p.agent != *agent);
            }
            // A pet's AI mode / priority target.
            ItemMessage::HeroAiMode { agent, mode } => {
                if let Some(p) = self.pet_of.values_mut().find(|p| p.agent == *agent) {
                    p.mode = *mode;
                }
            }
            ItemMessage::HeroPriorityTarget { agent, target } => {
                if let Some(p) = self.pet_of.values_mut().find(|p| p.agent == *agent) {
                    p.target = *target;
                }
            }
            ItemMessage::Service(CharacterMisc::TeamDisplay {
                agent,
                values: [token, class],
            }) => self.team.push(TeamAgent::Display {
                agent: *agent,
                token: *token,
                class: *class,
            }),
            ItemMessage::BlankAgent { agent } => {
                self.team.push(TeamAgent::Blank { agent: *agent });
            }
            ItemMessage::ClassPlayerBlank { player } => {
                self.team.push(TeamAgent::PlayerBlank { player: *player });
            }
            _ => {}
        }
    }

    /// A map load, the same map's too (another district): the pets, the
    /// calls and the dead summons were the last instance's.
    pub(super) fn map_loaded(&mut self) {
        self.pets.clear();
        self.pet_names.clear();
        self.pet_of.clear();
        self.called.clear();
        self.dead_imperials.clear();
    }
}

impl super::HudHost {
    /// A player's called target `(player, target)`.
    pub(in crate::world_ui) fn qol_allies_called(&mut self, player: u32, target: u32) {
        self.allies.called.insert(player, target);
    }
}

impl WorldUi {
    /// One item message: the pets.
    pub(in crate::world_ui) fn qol_allies_item(&mut self, m: &ItemMessage) {
        self.hud.allies.pump(m);
    }

    /// `player`'s called target (0 none).
    pub(in crate::world_ui) fn qol_called_target(&self, player: u32) -> u32 {
        self.hud.allies.called.get(&player).copied().unwrap_or(0)
    }

    /// `owner`'s pet record (`GetPetInfo(owner)`).
    pub(in crate::world_ui) fn qol_pet_of(
        &self,
        owner: u32,
    ) -> Option<eden_client::qol::pet_hotkey::Pet> {
        self.hud.allies.pet_of.get(&owner).copied()
    }

    /// `pet`'s coded name (`178`'s), if it has one.
    pub(in crate::world_ui) fn qol_pet_name(&self, pet: u32) -> Option<&[u16]> {
        self.hud.allies.pet_names.get(&pet).map(Vec::as_slice)
    }

    /// The session's map (`set_mission`).
    pub(in crate::world_ui) fn qol_allies_mission(&mut self, mission: Option<u32>) {
        self.hud.allies.mission = mission;
    }

    /// The party bars' name switches, and whether players are
    /// numbered here (`PlayerJoinInstance`'s gate: an explorable area, not
    /// `IsPvP()` by the map's region type).
    pub(in crate::world_ui) fn party_name_switches(&self) -> (PartyNamePrefs, bool) {
        let prefs = eden_client::qol::QolPrefs::from_prefs(self.options.prefs()).party_names;
        let explorable = self.name_context.map == Some(MissionMap::Explorable);
        let region = self
            .hud
            .allies
            .mission
            .and_then(|m| eden_maps::maps_hud::map_tables().zone_kinds().kind(m));
        (prefs, explorable && !party_names::is_pvp_region(region))
    }

    /// The frame's `170` / `62` / `90`, in wire order (which matters for a
    /// `170` and a `62` for one agent in one frame), after the team-party table
    /// of the same frame:
    /// - `170 NotifyTeamDisplay` on an explorable map: the agent joins its
    ///   team's parties.
    /// - `62 BlankAgent`: a recorded team agent leaves the parties of its
    ///   recorded team on an explorable map, so a despawned ally or pet loses
    ///   its row before the map changes; its record goes on any map.
    /// - `90 ClassPlayerBlank`: the player's agent (`89`'s) goes the same way.
    pub(in crate::world_ui) fn qol_team_agents(&mut self, tree: &mut Tree) {
        let explorable = self.name_context.map == Some(MissionMap::Explorable);
        for event in std::mem::take(&mut self.hud.allies.team) {
            let agent = match event {
                TeamAgent::Display {
                    agent,
                    token,
                    class,
                } => {
                    // Only a monster class (`class & 0xf0000000 == 0x20000000`)
                    // gets a row.
                    if class & TEAM_CLASS_MASK != TEAM_CLASS_MONSTER {
                        tracing::debug!(agent, class, "170: not a monster class, no ally row");
                        continue;
                    }
                    if explorable {
                        let parties = self.hud.team_parties_of(token);
                        self.party_host.team_display(tree, agent, token, &parties);
                    }
                    continue;
                }
                TeamAgent::Blank { agent } => agent,
                TeamAgent::PlayerBlank { player } => {
                    let Some(agent) = self.party_host.agent_of(player) else {
                        continue;
                    };
                    agent
                }
            };
            let Some(token) = self.party_host.team_record(agent) else {
                continue;
            };
            let parties = if explorable {
                self.hud.team_parties_of(token)
            } else {
                Vec::new()
            };
            self.party_host.blank_agent(tree, agent, &parties);
        }
    }

    /// Each frame: the roster's sorting inputs and the special NPCs into
    /// the party window.
    pub(in crate::world_ui) fn qol_allies(&mut self, tree: &mut Tree) {
        let identities = std::rc::Rc::clone(&self.name_context.identities);
        let classes = self
            .party_host
            .team_agents()
            .into_iter()
            .filter_map(|a| identities.get(&a).map(|i| (a, i.class_flags)))
            .collect();
        // The list is the Options special NPC list's.
        let prefs = eden_client::qol::QolPrefs::from_prefs(self.options.prefs());
        let enabled = prefs.special_npcs;
        let npcs = SpecialNpcs::from_rows(
            enabled,
            self.options
                .lists()
                .get(eden_client::qol::lists::ListId::SpecialNpcs),
        );
        let own = self.name_context.own.map(|o| o.team_token);
        // The controlled record's token is the
        // override (`WorldUi::name_identity`).
        let over = self.own_token_override();
        let stats = self.party_host.stats();
        let seen: Vec<Seen> = identities
            .iter()
            .map(|(&agent, i)| Seen {
                agent,
                model_id: i.model_id,
                dead: stats
                    .get(agent)
                    .is_some_and(|h| h.status & eden_client::agent_stats::STATUS_DEAD != 0),
                enemy: own.is_some_and(|own| {
                    let token = match over {
                        Some((id, token)) if id == agent => token,
                        _ => i.team_token,
                    };
                    eden_client::target_bar::relation(token, own, i.model_id, i.class_flags)
                        == Relation::Enemy
                }),
            })
            .collect();
        self.party_host.set_other_teams(
            identities
                .iter()
                .filter(|(_, i)| {
                    i.model_id & 0xF000_0000 == 0x3000_0000
                        && own.is_some_and(|own| own != i.team_token)
                })
                .map(|(&agent, _)| agent)
                .collect(),
        );
        let explorable = self.name_context.map == Some(MissionMap::Explorable);
        let special = npcs.allies(explorable, self.hud.allies.mission, &seen);
        // "Remove dead imperial guard allies" (`AgentRemove`
        // of a dead Imperial summon, `PartyWindowModule.cpp` 906–921): one
        // seen dead last frame whose agent left loses its team row.
        let dead: BTreeSet<u32> = seen
            .iter()
            .filter(|s| s.dead && party_names::is_imperial(s.model_id))
            .map(|s| s.agent)
            .collect();
        let gone: Vec<u32> = if prefs.party_names.remove_dead_imperials {
            self.hud
                .allies
                .dead_imperials
                .iter()
                .filter(|a| !identities.contains_key(a))
                .copied()
                .collect()
        } else {
            Vec::new()
        };
        self.hud.allies.dead_imperials = dead;
        for agent in gone {
            let Some(token) = self.party_host.team_record(agent) else {
                continue;
            };
            let parties = if explorable {
                self.hud.team_parties_of(token)
            } else {
                Vec::new()
            };
            self.party_host.blank_agent(tree, agent, &parties);
        }
        // No session's agents (offline): nobody is known to be out of view.
        let absent = if identities.is_empty() {
            BTreeSet::new()
        } else {
            self.party_host
                .roster_agents()
                .filter(|a| !identities.contains_key(a))
                .collect()
        };
        let roster = RosterExtras {
            pets: self.hud.allies.pets.clone(),
            classes,
            special,
            absent,
        };
        self.party_host.set_roster(tree, roster);
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used, reason = "test fixtures")]

    use eden_client::agent_text::filter::MissionMap;
    use eden_client::options::{EdenPref, PrefId};
    use eden_client::qol::special_npcs::{NPC_TAG, map, npc};
    use eden_client::session::flow::mock::MOCK_PARTY;
    use eden_client::world::AgentKind;
    use eden_link::game::{CharacterMisc, ItemMessage};
    use eden_ui::game::Tree;

    use crate::world_ui::WorldUi;
    use eden_world::agent_view::hud::Identity;

    use crate::world_ui::test_support::stepped_1280x800 as tree;
    use eden_base::world_types::NameContext;

    /// The player's team token (invented).
    const OWN: u32 = 0x0102_0304;
    /// A foe's (invented).
    const FOE: u32 = 0x0506_0708;

    fn npc_identity(npc: u32, team_token: u32) -> Identity {
        Identity {
            model_id: NPC_TAG | npc,
            kind: AgentKind::Living,
            team_token,
            class_flags: 0,
            primary: 0,
        }
    }

    /// The world UI's glue: `178 PetAdd` marks a team agent as a pet; in the
    /// Underworld (explorable) a friendly Pits soul joins the allies, a foe's
    /// one and the Fissure's griffons do not; the switch off drops them; a
    /// map load, the same map's too, drops the pets. Fails when
    /// `qol_allies_item` is not called from `pump_items`, or the enemy test is
    /// dropped.
    #[test]
    fn the_world_ui_feeds_pets_and_special_npcs_to_the_party() {
        let mut tree = tree();
        let mut ui = WorldUi::default();
        ui.pump_party(eden_feeds::party_feed::mock_party(7), None, &mut tree);
        ui.set_mission(Some(map::THE_UNDERWORLD));
        ui.set_name_context(NameContext {
            map: Some(MissionMap::Explorable),
            identities: std::rc::Rc::new(
                [
                    (20, npc_identity(npc::PITS_SOUL_1, OWN)),
                    (22, npc_identity(npc::PITS_SOUL_4, FOE)),
                    (23, npc_identity(npc::FOW_GRIFFONS, OWN)),
                ]
                .into(),
            ),
            own: Some(npc_identity(0, OWN)),
            ..NameContext::default()
        });
        ui.party_host
            .team_display(&mut tree, 30, OWN, &[u32::from(MOCK_PARTY)]);
        ui.pump_items(
            vec![ItemMessage::Service(CharacterMisc::PetAdd {
                owner: 7,
                pet: 30,
                name: eden_link::guild::EncodedText(Vec::new()),
                values: [0, 0],
                mode: 0,
            })],
            &mut tree,
        );
        ui.qol_allies(&mut tree);
        let roster = ui.party_host.roster();
        assert!(roster.pets.contains(&30));
        assert_eq!(roster.special, [20]);
        assert!(roster.absent.contains(&7), "my agent is not in view");
        ui.set_option_pref(PrefId::Eden(EdenPref::PartySpecialNpcs), 0);
        ui.qol_allies(&mut tree);
        assert!(ui.party_host.roster().special.is_empty(), "switched off");
        let load = eden_feeds::party_feed::PartyFeedItem::ServerTime { filetime: 0 };
        ui.pump_party(vec![load], None, &mut tree);
        ui.qol_allies(&mut tree);
        assert!(ui.party_host.roster().pets.is_empty(), "a new instance");
    }

    /// The special NPCs are the Options list's, read
    /// live — a user's NPC (any map) joins, a default dropped from the list
    /// no more. Fails when `qol_allies` reads the built-in list.
    #[test]
    fn the_special_npcs_are_the_lists() {
        use eden_client::qol::lists::ListId;
        let mut tree = tree();
        let mut ui = WorldUi::default();
        ui.pump_party(eden_feeds::party_feed::mock_party(7), None, &mut tree);
        ui.set_mission(Some(map::THE_UNDERWORLD));
        ui.set_name_context(NameContext {
            map: Some(MissionMap::Explorable),
            identities: std::rc::Rc::new(
                [
                    (20, npc_identity(npc::PITS_SOUL_1, OWN)),
                    (21, npc_identity(4242, OWN)),
                ]
                .into(),
            ),
            own: Some(npc_identity(0, OWN)),
            ..NameContext::default()
        });
        ui.options.set_list(
            ListId::SpecialNpcs,
            vec![vec!["Mine".to_owned(), "4242".to_owned(), "0".to_owned()]],
        );
        ui.qol_allies(&mut tree);
        assert_eq!(ui.party_host.roster().special, [21]);
    }

    /// `62 BlankAgent` takes a `170` team agent out of its recorded team's
    /// parties on an explorable map, and drops its record (a later `170` adds
    /// it again); a second `170` for a recorded agent adds nothing;
    /// off an explorable map the blank drops only the
    /// record; the map load drops every record. Fails when the blank is not
    /// applied, `remove_team_agent` is a no-op, or the explorable gate or the
    /// record check in `team_display` is dropped.
    #[test]
    fn a_blanked_team_agent_leaves_its_teams_parties() {
        use eden_link::game::MiscMessage;

        use eden_feeds::party_feed::PartyFeedItem;
        const TOKEN: u32 = 0x6174_7431;
        const OTHER_TOKEN: u32 = 0x6174_7432;
        const PARTY: u16 = 4;
        const OTHER_PARTY: u16 = 5;
        const ALLY: u32 = 77;
        const PET: u32 = 78;
        let mut tree = tree();
        let mut ui = WorldUi::default();
        let base = |party: u16, token: u32| {
            ItemMessage::TeamParty(MiscMessage::TeamPartyBase {
                a: party,
                b: token,
                c: 6,
                color: 1,
                territory: 1,
                name: eden_link::guild::EncodedText("Team".encode_utf16().collect()),
            })
        };
        let display = |agent: u32, token: u32| {
            ItemMessage::Service(CharacterMisc::TeamDisplay {
                agent,
                values: [token, 0x2000_0000], // a monster's class
            })
        };
        let has = |ui: &WorldUi, party: u16, agent: u32| {
            ui.party_host
                .party_roster(u32::from(party))
                .is_some_and(|(_, team)| team.iter().flatten().any(|b| b.agent == Some(agent)))
        };
        let blank = |ui: &mut WorldUi, tree: &mut Tree, agent: u32| {
            ui.pump_items(vec![ItemMessage::BlankAgent { agent }], tree);
        };
        let set_map = |ui: &mut WorldUi, map: MissionMap| {
            ui.set_name_context(NameContext {
                map: Some(map),
                ..NameContext::default()
            });
        };
        set_map(&mut ui, MissionMap::Explorable);
        ui.pump_items(
            vec![
                base(PARTY, TOKEN),
                base(OTHER_PARTY, OTHER_TOKEN),
                display(ALLY, TOKEN),
                display(PET, TOKEN),
            ],
            &mut tree,
        );
        assert!(has(&ui, PARTY, ALLY) && has(&ui, PARTY, PET));
        ui.pump_items(vec![display(ALLY, OTHER_TOKEN)], &mut tree);
        assert!(
            !has(&ui, OTHER_PARTY, ALLY),
            "a recorded agent adds nothing"
        );
        blank(&mut ui, &mut tree, ALLY);
        assert!(!has(&ui, PARTY, ALLY), "the blanked ally's row goes");
        assert!(has(&ui, PARTY, PET), "the other team agent stays");
        assert_eq!(ui.party_host.team_record(ALLY), None);
        ui.pump_items(vec![display(ALLY, TOKEN)], &mut tree);
        assert!(has(&ui, PARTY, ALLY), "a new record joins again");
        set_map(&mut ui, MissionMap::Outpost);
        blank(&mut ui, &mut tree, PET);
        assert!(has(&ui, PARTY, PET), "off an explorable map no row goes");
        assert_eq!(ui.party_host.team_record(PET), None, "the record goes");
        ui.pump_party(
            vec![PartyFeedItem::ServerTime { filetime: 0 }],
            None,
            &mut tree,
        );
        assert_eq!(ui.party_host.team_record(ALLY), None, "a map load");
    }

    /// In one frame, a `170` then a `62` for one agent
    /// leave it out of its team's parties, and a `62` then a `170` leave it
    /// in (wire order); `90 ClassPlayerBlank` blanks the player's agent
    /// (`89`'s) as `62` does. Fails when the frame's blanks apply before its
    /// `170`s, or the `90` arm is dropped.
    #[test]
    fn team_agents_follow_the_wire_order_and_90_blanks_the_players_agent() {
        use eden_link::game::MiscMessage;

        use eden_feeds::party_feed::PartyFeedItem;
        const TOKEN: u32 = 0x6174_7431;
        const PARTY: u16 = 4;
        const ALLY: u32 = 77;
        const PLAYER_AGENT: u32 = 80;
        const PLAYER: u32 = 6;
        let mut tree = tree();
        let mut ui = WorldUi::default();
        ui.set_name_context(NameContext {
            map: Some(MissionMap::Explorable),
            ..NameContext::default()
        });
        let display = |agent: u32| {
            ItemMessage::Service(CharacterMisc::TeamDisplay {
                agent,
                values: [TOKEN, 0x2000_0000], // a monster's class
            })
        };
        let has = |ui: &WorldUi, agent: u32| {
            ui.party_host
                .party_roster(u32::from(PARTY))
                .is_some_and(|(_, team)| team.iter().flatten().any(|b| b.agent == Some(agent)))
        };
        ui.pump_items(
            vec![ItemMessage::TeamParty(MiscMessage::TeamPartyBase {
                a: PARTY,
                b: TOKEN,
                c: 6,
                color: 1,
                territory: 1,
                name: eden_link::guild::EncodedText("Team".encode_utf16().collect()),
            })],
            &mut tree,
        );
        ui.pump_items(
            vec![display(ALLY), ItemMessage::BlankAgent { agent: ALLY }],
            &mut tree,
        );
        assert!(!has(&ui, ALLY), "170 then 62: out");
        assert_eq!(ui.party_host.team_record(ALLY), None);
        ui.pump_items(
            vec![ItemMessage::BlankAgent { agent: ALLY }, display(ALLY)],
            &mut tree,
        );
        assert!(has(&ui, ALLY), "62 then 170: in");
        assert_eq!(ui.party_host.team_record(ALLY), Some(TOKEN));

        ui.pump_party(
            vec![PartyFeedItem::PlayerAgent {
                player: PLAYER,
                agent: PLAYER_AGENT,
            }],
            None,
            &mut tree,
        );
        ui.pump_items(vec![display(PLAYER_AGENT)], &mut tree);
        assert!(has(&ui, PLAYER_AGENT));
        ui.pump_items(
            vec![ItemMessage::ClassPlayerBlank { player: PLAYER }],
            &mut tree,
        );
        assert!(!has(&ui, PLAYER_AGENT), "90 blanks the player's agent");
        assert_eq!(ui.party_host.team_record(PLAYER_AGENT), None);
        assert!(has(&ui, ALLY), "the other team agent stays");
    }
}
