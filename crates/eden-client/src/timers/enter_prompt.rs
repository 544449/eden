//! GWToolbox's "Prompt if entering a mission you've
//! already completed" (`GameSettings.cpp` 905–937, the setting 1912,
//! default on, `GameSettings.h:70`) and the completion it reads
//! (`CompletionWindow::IsAreaComplete`, `CompletionWindow.cpp` 3046–3078).
//! An Eden feature ported from GWToolbox. The rules only; the world UI asks
//! them when the party window's Enter Mission is pressed.
//!
//! | Here | GWToolbox (`origin/dev` `090f4ef59`) |
//! |---|---|
//! | [`area_complete`] | `IsAreaComplete(map, check)` 3046–3078 |
//! | [`prompt`] | `CheckPromptBeforeEnterMission` 910–937 |
//! | [`Answer::orders`] | its `on_enter_mission_prompt` 918–926: yes toggles the party's hard mode, then the entry goes ahead |
//!
//! The bits: GWToolbox reads GWCA's `WorldContext` `missions_completed`,
//! `missions_bonus`, `missions_completed_hm`, `missions_bonus_hm`; they are
//! `StoC 148 MissionBitsInit`'s first four arrays in that order (primary,
//! secondary, hard primary, hard secondary: `world_map::icons`; the medal is
//! `primary << 1 | secondary`, so primary is the mission and secondary its
//! bonus).
//!
//! Eden's divergence: GWToolbox lets the client start the entry and then
//! cancels it (`kShowCancelEnterMissionBtn` → `CancelEnterChallenge`, or
//! blocks `kSendDialog` of the "We are ready" NPC choice); Eden holds the
//! Enter Mission order back before it is sent, so nothing goes out until the
//! answer. The NPC dialog's "We are ready" path is not intercepted.
//!
//! Source: transcribed from GWToolbox++ `GameSettings.cpp` and
//! `CompletionWindow.cpp`; the enum values from GWCA `GameEntities/Map.h`,
//! `Constants/Constants.h`.

/// GWCA `MapID::Tomb_of_the_Primeval_Kings`: always complete ("Topk special
/// case").
pub const TOMB_OF_THE_PRIMEVAL_KINGS: u32 = 82;

/// GWCA `RegionType` values (`AreaInfo::type`).
pub mod region_type {
    /// `ExplorableZone`.
    pub const EXPLORABLE_ZONE: u32 = 2;
    /// `MissionOutpost`.
    pub const MISSION_OUTPOST: u32 = 5;
    /// `EliteMission`.
    pub const ELITE_MISSION: u32 = 8;
}

/// GWCA `Continent::BattleIsles`: `FoW`, `UW`.
pub const CONTINENT_BATTLE_ISLES: u32 = 3;
/// GWCA `Campaign::EyeOfTheNorth`: its missions have no bonus.
pub const CAMPAIGN_EYE_OF_THE_NORTH: u32 = 4;

/// The map's table columns [`area_complete`] reads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AreaInfo {
    /// The campaign.
    pub campaign: u32,
    /// The continent.
    pub continent: u32,
    /// The region type.
    pub kind: u32,
}

/// One map's four mission bits (`StoC 148`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "the four mission bits, as the client keeps them"
)]
pub struct Bits {
    /// `missions_completed` (primary).
    pub completed: bool,
    /// `missions_bonus` (secondary).
    pub bonus: bool,
    /// `missions_completed_hm` (hard primary).
    pub completed_hm: bool,
    /// `missions_bonus_hm` (hard secondary).
    pub bonus_hm: bool,
}

/// `CompletionCheck`: which mode [`area_complete`] asks about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// `NormalMode`.
    Normal,
    /// `HardMode`.
    Hard,
}

/// `IsAreaComplete(map, check)` on the current map: map 0 and the Tomb are
/// complete; an elite mission is; an explorable zone is complete on the Battle
/// Isles, else when `vanquished` (GWToolbox: or when it is not on the world
/// map, not read here); otherwise the mode's completed bit, and its bonus bit
/// outside the Eye of the North. `None` info (no table) is not complete.
#[must_use]
pub fn area_complete(
    map: u32,
    info: Option<AreaInfo>,
    bits: Bits,
    vanquished: bool,
    mode: Mode,
) -> bool {
    if map == 0 || map == TOMB_OF_THE_PRIMEVAL_KINGS {
        return true;
    }
    let Some(info) = info else {
        return false;
    };
    match info.kind {
        region_type::ELITE_MISSION => return true,
        region_type::EXPLORABLE_ZONE => {
            return info.continent == CONTINENT_BATTLE_ISLES || vanquished;
        }
        _ => {}
    }
    let (completed, bonus) = match mode {
        Mode::Normal => (bits.completed, bits.bonus),
        Mode::Hard => (bits.completed_hm, bits.bonus_hm),
    };
    if !completed {
        return false;
    }
    info.campaign == CAMPAIGN_EYE_OF_THE_NORTH || bonus
}

/// Which way the prompt offers to switch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Prompt {
    /// "You're about to enter a mission in Hard Mode, but you've already
    /// completed it … switch to Normal Mode?"
    ToNormal,
    /// "… in Normal Mode … switch to Hard Mode?"
    ToHard,
}

/// What [`prompt`] reads at the press.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent inputs, as GWToolbox reads them"
)]
pub struct EnterInputs {
    /// `check_and_prompt_if_mission_already_completed` (on).
    pub on: bool,
    /// `mission_prompted`: already answered since the map loaded.
    pub prompted: bool,
    /// `GetPartyPlayerCount`: the party's players.
    pub players: u32,
    /// The current map.
    pub map: u32,
    /// Its table columns.
    pub info: Option<AreaInfo>,
    /// Its mission bits.
    pub bits: Bits,
    /// Its vanquish bit.
    pub vanquished: bool,
    /// `GetIsPartyInHardMode`.
    pub hard: bool,
    /// `GetIsHardModeUnlocked`.
    pub hard_unlocked: bool,
}

/// `CheckPromptBeforeEnterMission`: nothing when off, already answered, or
/// with another player in the party; in hard mode with hard mode complete
/// and normal not, the switch to normal; in normal mode (hard mode
/// unlocked) with normal complete and hard not, the switch to hard.
#[must_use]
pub fn prompt(i: &EnterInputs) -> Option<Prompt> {
    if !i.on || i.prompted || i.players > 1 {
        return None;
    }
    let done = |mode| area_complete(i.map, i.info, i.bits, i.vanquished, mode);
    let (nm, hm) = (done(Mode::Normal), done(Mode::Hard));
    if i.hard && hm && !nm {
        return Some(Prompt::ToNormal);
    }
    if !i.hard && i.hard_unlocked && nm && !hm {
        return Some(Prompt::ToHard);
    }
    None
}

/// The prompt's answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    /// Yes: switch the mode, then enter.
    Yes,
    /// No: enter as is.
    No,
}

/// One order the answer sends, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
    /// `SetHardMode(on)` (`CtoS 155`).
    HardMode(bool),
    /// The entry (`CtoS 165 {1}`, the party window's Enter Mission).
    Enter,
}

impl Answer {
    /// `on_enter_mission_prompt(result)`: yes toggles the party's mode
    /// (`hard` now), then either answer enters.
    #[must_use]
    pub fn orders(self, hard: bool) -> Vec<Order> {
        match self {
            Self::Yes => vec![Order::HardMode(!hard), Order::Enter],
            Self::No => vec![Order::Enter],
        }
    }
}

#[cfg(test)]
mod retail;
#[cfg(test)]
mod tests;
