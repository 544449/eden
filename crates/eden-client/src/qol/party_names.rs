//! GWToolbox's party window names and removals
//! (`PartyWindowModule.cpp` checkboxes 1035–1037, `origin/dev` `e5189c58c`;
//! each default off, `PartyWindowModule.h` 22–24). Local display only;
//! nothing is sent.
//!
//! | here | GWToolbox |
//! |---|---|
//! | [`numbered`], [`is_pvp_region`] | "Add player numbers to party window": `PlayerJoinInstance` (`StoC 89`) in an explorable area and not `IsPvP` (190–208, the region types of [`PVP_REGIONS`]) → `SetPlayerNumber` (158–165): the name becomes `"%ls (%d)"` with the player number |
//! | [`summon_elite`], [`SUMMON_ELITES`] | "Rename Tengu and Imperial Guard Ally summons to their respective elite skill": an `AgentName` whose `name_enc` is in `summon_elites` (42–63; the Angchu Elementalist has none) → the agent is named `UInt32ToEncStr(skill->name)` (`Update` 864–883) |
//! | [`is_imperial`] | "Remove dead imperial guard allies": `AgentRemove` of a dead agent whose `player_number` is one of the four `SummoningStone::Imperial*` models → its party row goes (906–921) |
//!
//! **Eden's divergences:** the names apply to the party window's bars only,
//! each frame (GWToolbox rewrites the agent's name through an emulated packet,
//! so its name tag changes too, and only for players who join / summons that
//! spawn after the switch is on). A player's name with a guild tag is not
//! numbered ([`numbered`] reads the plain coded name).
//!
//! Source: behaviour, the name table and the ids transcribed from
//! GWToolbox++ `PartyWindowModule.cpp` and GWCA `Constants/Skills.h`,
//! `AgentIDs.h`, `Map.h` (`RegionType`).

use eden_text::TERM_FINAL;

use crate::agent_text::names;
use crate::qol::special_npcs::NPC_TAG;
use crate::ui_strings::WireText;
use crate::vendor::guild_faction::plain_player_name;

/// The three switches (each default off).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools, reason = "three independent switches")]
pub struct PartyNamePrefs {
    /// `add_player_numbers_to_party_window`.
    pub player_numbers: bool,
    /// `add_elite_skill_to_summons`.
    pub elite_summons: bool,
    /// `remove_dead_imperials`.
    pub remove_dead_imperials: bool,
}

/// GWCA `RegionType`s `IsPvP` names: `AllianceBattle`, `Arena`,
/// `GuildBattleArea`, `CompetitiveMission`, `ZaishenBattle`, `HeroesAscent`,
/// `HeroBattleArea`.
pub const PVP_REGIONS: [u32; 7] = [0, 1, 3, 7, 11, 12, 16];

/// `IsPvP`: the map's region type is a `PvP` one; `None` (no row) is not.
#[must_use]
pub fn is_pvp_region(region_type: Option<u32>) -> bool {
    region_type.is_some_and(|t| PVP_REGIONS.contains(&t))
}

/// `SetPlayerNumber(name, player)`: the coded player name `name`
/// (`names::player_name`) as `"<name> (<player>)"`; `None` for another
/// shape or a result that does not validate.
#[must_use]
pub fn numbered(name: &WireText, player: u32) -> Option<WireText> {
    let mut text = plain_player_name(name)?;
    text.extend(format!(" ({player})").encode_utf16());
    names::player_name(&text)
}

/// GWCA `SkillID`s (`Constants/Skills.h`) of `summon_elites`.
mod skill {
    pub(super) const PANIC: u32 = 52;
    pub(super) const FEVERED_DREAMS: u32 = 55;
    pub(super) const AURA_OF_THE_LICH: u32 = 114;
    pub(super) const SPITEFUL_SPIRIT: u32 = 121;
    pub(super) const PEACE_AND_HARMONY: u32 = 266;
    pub(super) const HUNDRED_BLADES: u32 = 381;
    pub(super) const BARRAGE: u32 = 395;
    pub(super) const DEFIANT_WAS_XINRAE: u32 = 812;
    pub(super) const PRIMAL_RAGE: u32 = 831;
    pub(super) const QUIVERING_BLADE: u32 = 892;
    pub(super) const TRIPLE_CHOP: u32 = 992;
    pub(super) const PALM_STRIKE: u32 = 1045;
    pub(super) const LIFE_SHEATH: u32 = 1123;
    pub(super) const BROAD_HEAD_ARROW: u32 = 1198;
    pub(super) const GLASS_ARROWS: u32 = 1199;
    pub(super) const PRESERVATION: u32 = 1250;
    pub(super) const SANDSTORM: u32 = 1372;
    pub(super) const CRIPPLING_SLASH: u32 = 1415;
    pub(super) const WAY_OF_THE_ASSASSIN: u32 = 1649;
}

/// `summon_elites`: a summon's coded name → its elite skill (`None`: the
/// Angchu Elementalist, which has none).
pub const SUMMON_ELITES: [([u16; 2], Option<u32>); 20] = [
    ([0x8103, 0x70d], Some(skill::AURA_OF_THE_LICH)),
    ([0x8103, 0x705], Some(skill::SPITEFUL_SPIRIT)),
    ([0x8103, 0x70e], Some(skill::DEFIANT_WAS_XINRAE)),
    ([0x8103, 0x706], Some(skill::PRESERVATION)),
    ([0x8103, 0x6ff], Some(skill::HUNDRED_BLADES)),
    ([0x8103, 0x707], Some(skill::PRIMAL_RAGE)),
    ([0x8103, 0x704], Some(skill::FEVERED_DREAMS)),
    ([0x8103, 0x70c], Some(skill::PANIC)),
    ([0x8103, 0x709], Some(skill::WAY_OF_THE_ASSASSIN)),
    ([0x8103, 0x701], Some(skill::PALM_STRIKE)),
    ([0x8103, 0x70a], Some(skill::PEACE_AND_HARMONY)),
    ([0x8103, 0x702], Some(skill::LIFE_SHEATH)),
    ([0x8103, 0x703], None),
    ([0x8103, 0x70b], Some(skill::SANDSTORM)),
    ([0x8103, 0x708], Some(skill::GLASS_ARROWS)),
    ([0x8103, 0x700], Some(skill::BROAD_HEAD_ARROW)),
    ([0x8103, 0x6fe], Some(skill::QUIVERING_BLADE)),
    ([0x8103, 0x6fc], Some(skill::TRIPLE_CHOP)),
    ([0x8103, 0x6fb], Some(skill::CRIPPLING_SLASH)),
    ([0x8103, 0x6fd], Some(skill::BARRAGE)),
];

/// `summon_elites.find(name_enc)`: the elite skill of a summon named
/// `name` (its terminator aside); `None` for another name or the summon
/// without one.
#[must_use]
pub fn summon_elite(name: &WireText) -> Option<u32> {
    let units = name.units();
    let units = units.strip_suffix(&[TERM_FINAL]).unwrap_or(units);
    SUMMON_ELITES
        .iter()
        .find(|(coded, _)| coded.as_slice() == units)
        .and_then(|&(_, skill)| skill)
}

/// `UInt32ToEncStr(skill->name)`: the skill's coded name from its name
/// string id (`SkillRow::name`).
#[must_use]
pub fn skill_name(name_id: u32) -> Option<WireText> {
    names::hero_name(name_id)
}

/// The party bar's name for an agent named `name`, `None` to keep it: a
/// player's (`player`, the agent's player id) [`numbered`] when the switch is
/// on and `numbers_here` (an explorable area, not [`is_pvp_region`]); a
/// non-player summon's elite skill's ([`summon_elite`]), `skill_name_id`
/// giving a skill's name string id (`SkillRow::name`).
#[must_use]
pub fn bar_name(
    prefs: PartyNamePrefs,
    numbers_here: bool,
    player: Option<u32>,
    name: &WireText,
    skill_name_id: impl FnOnce(u32) -> Option<u32>,
) -> Option<WireText> {
    if let Some(player) = player {
        return if prefs.player_numbers && numbers_here {
            numbered(name, player)
        } else {
            None
        };
    }
    if !prefs.elite_summons {
        return None;
    }
    skill_name(skill_name_id(summon_elite(name)?)?)
}

/// GWCA `ModelID::SummoningStone::ImperialCripplingSlash` …
/// `ImperialQuiveringBlade`: the four Imperial Guard summons.
pub const IMPERIAL_SUMMONS: [u32; 4] = [9268, 9269, 9270, 9271];

/// One of the four Imperial Guard summons, by its tagged model id.
#[must_use]
pub fn is_imperial(model_id: u32) -> bool {
    IMPERIAL_SUMMONS
        .iter()
        .any(|&npc| model_id == NPC_TAG | npc)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used, reason = "test fixtures")]

    use super::{
        IMPERIAL_SUMMONS, PartyNamePrefs, bar_name, is_imperial, is_pvp_region, numbered, skill,
        summon_elite,
    };
    use crate::agent_text::names::player_name;
    use crate::qol::special_npcs::NPC_TAG;
    use crate::ui_strings::WireText;
    use crate::vendor::guild_faction::plain_player_name;

    /// A player's name gets " (N)"; a non-player name does not; `PvP`
    /// regions are `IsPvP`'s. Fails when the number is dropped.
    #[test]
    fn a_player_name_takes_its_number_outside_pvp() {
        let name = player_name(&"Ann Example".encode_utf16().collect::<Vec<_>>()).expect("a name");
        let got = numbered(&name, 7).expect("numbered");
        let plain = plain_player_name(&got).expect("plain");
        assert_eq!(String::from_utf16_lossy(&plain), "Ann Example (7)");
        let npc = WireText::from_wire(vec![0x8103, 0x70d, 0]);
        assert_eq!(numbered(&npc, 7), None);
        assert!(is_pvp_region(Some(12)) && is_pvp_region(Some(0)));
        assert!(!is_pvp_region(Some(2)) && !is_pvp_region(None));
    }

    /// A summon's coded name gives its elite, with or without the
    /// terminator; the Angchu Elementalist and another name give none; the
    /// Imperial models are the four. Fails when the terminator is kept.
    #[test]
    fn summons_are_named_by_their_elite_and_imperials_are_four() {
        /// GWCA `SummoningStone::TenguHundredBlades`.
        const TENGU: u32 = 9272;
        let hundred = WireText::from_wire(vec![0x8103, 0x6ff, 0]);
        assert_eq!(summon_elite(&hundred), Some(skill::HUNDRED_BLADES));
        let barrage = WireText::from_wire(vec![0x8103, 0x6fd]);
        assert_eq!(summon_elite(&barrage), Some(skill::BARRAGE));
        assert_eq!(
            summon_elite(&WireText::from_wire(vec![0x8103, 0x703, 0])),
            None
        );
        assert_eq!(
            summon_elite(&WireText::from_wire(vec![0x8103, 0x710, 0])),
            None
        );
        assert!(IMPERIAL_SUMMONS.iter().all(|&m| is_imperial(NPC_TAG | m)));
        assert!(
            !IMPERIAL_SUMMONS.iter().any(|&m| is_imperial(m)),
            "untagged"
        );
        assert!(!is_imperial(NPC_TAG | TENGU));
    }

    /// The bar's name: a player numbered only with the switch and
    /// `numbers_here`; a summon named by its elite's name string only with
    /// its switch; a player is never renamed as a summon. Fails when the
    /// `numbers_here` gate is dropped.
    #[test]
    fn the_bar_name_follows_each_switch() {
        let on = PartyNamePrefs {
            player_numbers: true,
            elite_summons: true,
            remove_dead_imperials: false,
        };
        let ann = player_name(&"Ann".encode_utf16().collect::<Vec<_>>()).expect("a name");
        let rows = |skill| (skill == skill::HUNDRED_BLADES).then_some(0x1234);
        assert!(bar_name(on, true, Some(3), &ann, rows).is_some());
        assert_eq!(bar_name(on, false, Some(3), &ann, rows), None, "PvP");
        let off = PartyNamePrefs::default();
        assert_eq!(bar_name(off, true, Some(3), &ann, rows), None);
        let tengu = WireText::from_wire(vec![0x8103, 0x6ff, 0]);
        assert_eq!(
            bar_name(on, true, None, &tengu, rows),
            crate::agent_text::names::hero_name(0x1234)
        );
        assert_eq!(bar_name(off, true, None, &tengu, rows), None);
        assert_eq!(bar_name(on, true, Some(3), &tengu, rows), None);
    }
}
