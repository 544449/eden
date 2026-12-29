//! GWToolbox's "Add special NPCs to party window" (`Modules/
//! PartyWindowModule.cpp`): in an explorable area, a living NPC that is
//! not an enemy and whose NPC id is on the list (for its map, or for any)
//! joins the party window's Allies section, as an ally the server added
//! would (GWToolbox emulates `StoC 170 NotifyTeamDisplay {agent, 'play',
//! 0x20000000 | npc}`, GWCA's `PartyAllyAdd`; `eden_ui::game::party::allies`
//! then sorts it).
//!
//! | here | `PartyWindowModule.cpp` (`origin/dev` `090f4ef59`) |
//! |---|---|
//! | [`DEFAULTS`] | `LoadDefaults` 239–267 (GWCA `AgentIDs.h`, `Maps.h` for the ids) |
//! | [`SpecialNpcs::listed`] | `ShouldAddAgentToPartyWindow(agent_type)` 276–294: an NPC's tag, an explorable area, on the list, its map `None` or the current one |
//! | [`SpecialNpcs::allies`] | `ShouldAddAgentToPartyWindow(agent)` 296–309 (not dead, not an enemy, not added yet) over `CheckMap`'s agents 313–348; a dead or turned agent goes (`ShouldRemoveAgentFromPartyWindow` 350–364, the `AgentState` 16 and `AgentRemove` callbacks), and everything on a map change (`InstanceLoadInfo`) or with the switch off (`ClearAddedAllies`) |
//! | the switch | `Settings::add_npcs_to_party_window = true` (`PartyWindowModule.h` 21) |
//!
//! **OURS**: the set is recomputed from the session's agents every frame,
//! so the 100 ms add delay (`pending_add`'s `TIMER_DIFF < 100`) and the one
//! add per frame are not kept, and the rows come in agent-id order.
//! The list is the Options list editor's (GWToolbox's defaults
//! until edited, [`SpecialNpcs::from_rows`]); GWToolbox's editor adds
//! through a form that refuses a model under 1, a map past the last and an
//! empty or repeated name, Eden's edits in place and skips a row without a
//! model.
//!
//! Source: behaviour and defaults transcribed from GWToolbox++
//! `PartyWindowModule.cpp` / `.h` and its GWCA `Constants/AgentIDs.h`,
//! `Constants/Maps.h` (`origin/dev` `090f4ef59`). The agent model ids are
//! GWCA's.

/// An agent model id's NPC tag (`agent_type & 0x20000000`).
pub const NPC_TAG: u32 = 0x2000_0000;
/// The tag bits of a model id.
pub const TAG_MASK: u32 = 0xf000_0000;

/// The NPC ids of the defaults (GWCA `GW::Constants::ModelID`).
pub mod npc {
    /// `UW::TorturedSpirit1` ("friendly, during quest").
    pub const TORTURED_SPIRIT_1: u32 = 2404;
    /// `UW::PitsSoul1`.
    pub const PITS_SOUL_1: u32 = 2413;
    /// `UW::PitsSoul2`.
    pub const PITS_SOUL_2: u32 = 2414;
    /// `UW::PitsSoul3`.
    pub const PITS_SOUL_3: u32 = 2415;
    /// `UW::PitsSoul4`.
    pub const PITS_SOUL_4: u32 = 2416;
    /// `FoW::Griffons`.
    pub const FOW_GRIFFONS: u32 = 2878;
    /// `FoW::Forgemaster`.
    pub const FOW_FORGEMASTER: u32 = 2880;
    /// `PolymockSummon::MursaatElementalist`.
    pub const POLYMOCK_MURSAAT_ELEMENTALIST: u32 = 5898;
    /// `PolymockSummon::FlameDjinn`.
    pub const POLYMOCK_FLAME_DJINN: u32 = 5899;
    /// `PolymockSummon::IceImp`.
    pub const POLYMOCK_ICE_IMP: u32 = 5900;
    /// `PolymockSummon::NagaShaman`.
    pub const POLYMOCK_NAGA_SHAMAN: u32 = 5901;
    /// `EbonVanguardAssassin`.
    pub const EBON_VANGUARD_ASSASSIN: u32 = 5903;
    /// Ben Wolfson, pre-Searing (a literal in `LoadDefaults`).
    pub const BEN_WOLFSON: u32 = 1512;
    /// The Gyala Hatchery siege turtle (literal).
    pub const SIEGE_TURTLE: u32 = 3582;
    /// Rornak Stonesledge, a bonus NPC (literal).
    pub const RORNAK_STONESLEDGE: u32 = 1559;
    /// Oink, a bonus NPC (literal).
    pub const OINK: u32 = 1710;
    /// The Restless Spirit, a bonus NPC (literal).
    pub const RESTLESS_SPIRIT: u32 = 1965;
    /// Captain Besuz, a bonus NPC (literal).
    pub const CAPTAIN_BESUZ: u32 = 5271;
}

/// The maps of the defaults (GWCA `GW::Constants::MapID`).
pub mod map {
    /// `Gates_of_Kryta`.
    pub const GATES_OF_KRYTA: u32 = 14;
    /// `Sanctum_Cay`.
    pub const SANCTUM_CAY: u32 = 19;
    /// `The_Frost_Gate`.
    pub const THE_FROST_GATE: u32 = 21;
    /// `The_Fissure_of_Woe`.
    pub const THE_FISSURE_OF_WOE: u32 = 34;
    /// `The_Underworld`.
    pub const THE_UNDERWORLD: u32 = 72;
    /// `Gyala_Hatchery_outpost_mission`.
    pub const GYALA_HATCHERY: u32 = 224;
    /// `Blacktide_Den`.
    pub const BLACKTIDE_DEN: u32 = 492;
}

/// One listed NPC (`SpecialNPCToAdd`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpecialNpc {
    /// GWToolbox's alias (its settings list; not shown in the party window).
    pub alias: &'static str,
    /// The NPC id (`player_number`).
    pub npc: u32,
    /// The map it is added on; `None`: any (`MapID::None`).
    pub map: Option<u32>,
}

const fn special(alias: &'static str, npc: u32, map: Option<u32>) -> SpecialNpc {
    SpecialNpc { alias, npc, map }
}

/// `LoadDefaults`, in its order.
pub const DEFAULTS: [SpecialNpc; 19] = [
    special(
        "Vale friendly spirit 1",
        npc::TORTURED_SPIRIT_1,
        Some(map::THE_UNDERWORLD),
    ),
    special(
        "Vale friendly spirit 2",
        npc::TORTURED_SPIRIT_1 + 1,
        Some(map::THE_UNDERWORLD),
    ),
    special(
        "Pits friendly spirit 1",
        npc::PITS_SOUL_1,
        Some(map::THE_UNDERWORLD),
    ),
    special(
        "Pits friendly spirit 2",
        npc::PITS_SOUL_2,
        Some(map::THE_UNDERWORLD),
    ),
    special(
        "Pits friendly spirit 3",
        npc::PITS_SOUL_3,
        Some(map::THE_UNDERWORLD),
    ),
    special(
        "Pits friendly spirit 4",
        npc::PITS_SOUL_4,
        Some(map::THE_UNDERWORLD),
    ),
    special(
        "FoW Griffs",
        npc::FOW_GRIFFONS,
        Some(map::THE_FISSURE_OF_WOE),
    ),
    special(
        "FoW Forgemaster",
        npc::FOW_FORGEMASTER,
        Some(map::THE_FISSURE_OF_WOE),
    ),
    special(
        "Mursaat Elementalist (Polymock)",
        npc::POLYMOCK_MURSAAT_ELEMENTALIST,
        None,
    ),
    special("Flame Djinn (Polymock)", npc::POLYMOCK_FLAME_DJINN, None),
    special("Ice Imp (Polymock)", npc::POLYMOCK_ICE_IMP, None),
    special("Naga Shaman (Polymock)", npc::POLYMOCK_NAGA_SHAMAN, None),
    special("Ebon Vanguard Assassin", npc::EBON_VANGUARD_ASSASSIN, None),
    special("Ben Wolfson Pre-Searing", npc::BEN_WOLFSON, None),
    special(
        "Gyala Hatchery siege turtle",
        npc::SIEGE_TURTLE,
        Some(map::GYALA_HATCHERY),
    ),
    special(
        "Rornak Stonesledge (Bonus NPC)",
        npc::RORNAK_STONESLEDGE,
        Some(map::THE_FROST_GATE),
    ),
    special("Oink (Bonus NPC)", npc::OINK, Some(map::GATES_OF_KRYTA)),
    special(
        "Restless Spirit (Bonus NPC)",
        npc::RESTLESS_SPIRIT,
        Some(map::SANCTUM_CAY),
    ),
    special(
        "Captain Besuz (Bonus NPC)",
        npc::CAPTAIN_BESUZ,
        Some(map::BLACKTIDE_DEN),
    ),
];

/// One session agent as [`SpecialNpcs::allies`] reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seen {
    /// The agent.
    pub agent: u32,
    /// Its type-tagged model id (`0x20000000 | npc` for an NPC).
    pub model_id: u32,
    /// Dead (`GetIsDead` / `GetIsDeadByTypeMap`).
    pub dead: bool,
    /// `allegiance == Enemy`.
    pub enemy: bool,
}

/// The module's switch and list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpecialNpcs {
    /// `add_npcs_to_party_window`.
    pub enabled: bool,
    /// `user_defined_npcs`.
    pub list: Vec<SpecialNpc>,
}

impl Default for SpecialNpcs {
    fn default() -> Self {
        Self {
            enabled: true,
            list: DEFAULTS.to_vec(),
        }
    }
}

impl SpecialNpcs {
    /// The switch over the user's list (name, model id,
    /// map id; Options' list editor). A row without a model is skipped
    /// (`DrawCustomNPCSettings` 591: `if (!npc->model_id) continue`); map 0
    /// is any map. The names stay in the list (the party window never shows
    /// them), so each entry's `alias` is empty.
    #[must_use]
    pub fn from_rows(enabled: bool, rows: &[crate::qol::lists::Row]) -> Self {
        use crate::qol::lists::number_at;
        let list = rows
            .iter()
            .filter_map(|r| {
                let npc = u32::try_from(number_at(r, 1)).ok().filter(|&n| n != 0)?;
                let map = u32::try_from(number_at(r, 2)).ok().filter(|&m| m != 0);
                Some(special("", npc, map))
            })
            .collect();
        Self { enabled, list }
    }

    /// `ShouldAddAgentToPartyWindow(agent_type)`: an NPC's model in an
    /// explorable area, listed for `map` or for any map.
    #[must_use]
    pub fn listed(&self, model_id: u32, explorable: bool, map: Option<u32>) -> bool {
        if model_id & TAG_MASK != NPC_TAG || !explorable {
            return false;
        }
        let npc = model_id ^ NPC_TAG;
        self.list
            .iter()
            .find(|n| n.npc == npc)
            .is_some_and(|n| n.map.is_none() || n.map == map)
    }

    /// The agents the Allies section gets this frame: with the switch on,
    /// in an explorable area, each living listed NPC that is not an enemy.
    #[must_use]
    pub fn allies(&self, explorable: bool, map: Option<u32>, seen: &[Seen]) -> Vec<u32> {
        if !self.enabled {
            return Vec::new();
        }
        seen.iter()
            .filter(|s| !s.dead && !s.enemy && self.listed(s.model_id, explorable, map))
            .map(|s| s.agent)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(agent: u32, npc: u32) -> Seen {
        Seen {
            agent,
            model_id: NPC_TAG | npc,
            dead: false,
            enemy: false,
        }
    }

    /// `ShouldAddAgentToPartyWindow`: a listed NPC joins on its own map (or
    /// any map for a `None` row) in an explorable area only; a player's
    /// model never does. Fails when the map test is dropped (the `FoW` row
    /// joins in the Underworld) or the explorable test is. The user's list
    /// decides — a new row joins on any map (0), a removed default no more, a
    /// row without a model is skipped. Fails when `from_rows` keeps the
    /// defaults.
    #[test]
    fn the_users_list_decides() {
        let rows: Vec<crate::qol::lists::Row> = [["Mine", "4242", "0"], ["Blank", "0", "0"]]
            .iter()
            .map(|r| r.iter().map(|&c| c.to_owned()).collect())
            .collect();
        let npcs = SpecialNpcs::from_rows(true, &rows);
        assert_eq!(npcs.list.len(), 1);
        assert_eq!(npcs.allies(true, Some(7), &[seen(5, 4242)]), [5]);
        let fow = Some(map::THE_FISSURE_OF_WOE);
        assert!(
            npcs.allies(true, fow, &[seen(6, npc::FOW_GRIFFONS)])
                .is_empty(),
            "expected none"
        );
    }

    #[test]
    fn a_listed_npc_joins_on_its_map_in_an_explorable_area() {
        let npcs = SpecialNpcs::default();
        let uw = Some(map::THE_UNDERWORLD);
        assert!(npcs.listed(NPC_TAG | npc::PITS_SOUL_2, true, uw));
        assert!(!npcs.listed(NPC_TAG | npc::FOW_GRIFFONS, true, uw));
        assert!(npcs.listed(
            NPC_TAG | npc::FOW_GRIFFONS,
            true,
            Some(map::THE_FISSURE_OF_WOE)
        ));
        // `MapID::None`: any map.
        assert!(npcs.listed(NPC_TAG | npc::EBON_VANGUARD_ASSASSIN, true, uw));
        assert!(!npcs.listed(NPC_TAG | npc::PITS_SOUL_2, false, uw));
        assert!(!npcs.listed(0x3000_0000 | npc::PITS_SOUL_2, true, uw));
        assert!(!npcs.listed(NPC_TAG | 7, true, uw));
    }

    /// `ShouldAddAgentToPartyWindow(agent)` and the removals: a dead or an
    /// enemy listed NPC is not an ally; the switch off clears them all.
    /// Fails when the dead are kept or the switch is ignored.
    #[test]
    fn dead_enemies_and_the_switch_keep_listed_npcs_out() {
        let mut npcs = SpecialNpcs::default();
        let uw = Some(map::THE_UNDERWORLD);
        let all = [
            seen(5, npc::PITS_SOUL_1),
            Seen {
                dead: true,
                ..seen(6, npc::PITS_SOUL_3)
            },
            Seen {
                enemy: true,
                ..seen(7, npc::PITS_SOUL_4)
            },
            seen(8, 99),
            seen(9, npc::TORTURED_SPIRIT_1 + 1),
        ];
        assert_eq!(npcs.allies(true, uw, &all), vec![5, 9]);
        npcs.enabled = false;
        assert!(npcs.allies(true, uw, &all).is_empty(), "expected none");
    }

    /// `LoadDefaults`: nineteen rows, the switch on.
    #[test]
    fn the_defaults_are_gwtoolboxs() {
        let npcs = SpecialNpcs::default();
        assert!(npcs.enabled);
        assert_eq!(npcs.list.len(), 19);
        assert_eq!(npcs.list.first().map(|n| n.npc), Some(2404));
        assert_eq!(
            npcs.list.last().map(|n| (n.npc, n.map)),
            Some((5271, Some(492)))
        );
    }
}
