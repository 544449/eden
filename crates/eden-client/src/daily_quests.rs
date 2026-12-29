//! GWToolbox's Daily Quests window
//! (`Windows/DailyQuestsWindow.cpp`): the Zaishen mission, bounty, combat and
//! vanquish, Wanted by the Shining Blade, Nicholas the Traveler and the
//! weekly `PvE` and `PvP` bonuses (pre-Searing: the Vanguard quest and Nicholas
//! Sandford) of each day, from GWToolbox's rotation tables and epochs
//! ([`data`]). **OURS** in Eden (an Eden feature ported from GWToolbox).
//!
//! | Here | GWToolbox (`origin/dev` `090f4ef59`) |
//! |---|---|
//! | [`Kind::epoch`], [`Kind::period`], [`Kind::count`], [`Kind::index`] | the `Get…Idx` functions 580–628 and the getters' `EPOCH`/`PERIOD` 2030–2108 |
//! | [`Kind::rollover`] | `GetNextRotationTime` 636–639 |
//! | [`Kind::quest`] | `GetZaishenMission` … `GetWeeklyPvPBonus` 2030–2108 |
//! | [`Kind::location`] | `quest_location_enc`, set in `Initialize` 1646–1675 |
//! | [`Kind::giver`] | `GetQuestGiverOutpost` 1271–1286 and 1964–1967 |
//! | [`columns`] | `Draw` 1357–1439 (the columns and their order) |
//! | [`Kind::width_px`], [`DATE_PX`] | `Draw` 1299–1309 |
//! | [`targets`] | `OnDailyQuestContextMenu` 887–926, `OnNicholasContextMenu` 855–885 (the travel buttons), `IsQuestAvailable` 791–796 |
//! | [`zm_alert`] | `OnMapLoaded_CheckZaishenMission` 980–1009, `IsZaishenMissionOutpost` 962–978 |
//! | [`gift_name`] | `NicholasCycleData::Decode` 1955–1962 |
//! | [`wiki_name`] | `QuestData::GetWikiName` (the "Guild Wars Wiki" buttons' search) |
//! | [`commands`] | the chat commands, `PrintDaily` / `CmdDaily` 704–770 (`79cf94cf7`) |
//! | [`is_pre_searing`] | GWToolbox `IsPreSearing` (`ToolboxUtils.cpp` 195–205): the region |
//!
//! The defaults are GWToolbox's (`DailyQuestsWindow.h` `Settings`): the
//! window hidden (a window's `visible`), all eight post-Searing columns on,
//! the other side of the Searing off, the Zaishen Mission outpost alert on,
//! 90 days (`daily_quest_window_count`).
//!
//! **Nothing here sends.** A click is GWToolbox's context-menu travel
//! ([`targets`]); the composition root sends the client's own `CtoS 177`
//! for it, only on the player's click (`crate::qol::travel`).
//!
//! **Not ported:** the subscriptions (a left click toggles one; the start-up
//! "is the Zaishen Mission today" lines), the "you have this quest" marker (its
//! nearest-outpost travel is [`quest_in_log`], by coded name), the completion
//! colours (the character's NM/HM bits), Nicholas's collected count and his
//! "withdraw for N gifts", the Zaishen coin reward line. Divergence:
//! GWToolbox's `IsPreSearing` also counts the three pre-Searing Forsaken
//! Tunnels levels; Eden counts the region only.
//!
//! Source: transcribed from GWToolbox++ `DailyQuestsWindow.cpp`
//! (`origin/dev` `090f4ef59`), `Constants/EncStrings.h`, `ToolboxUtils.cpp`;
//! the map ids from GWCA `Constants/Maps.h`. Map ids match the client's mission table
//! (`client_ids`). The region value is GWCA's.

pub mod commands;
pub mod data;

#[cfg(test)]
mod retail;
#[cfg(test)]
mod tests;

/// Seconds per day (the daily rotations' period).
pub const SECONDS_PER_DAY: i64 = 86_400;
/// `SECONDSINAWEEK` (the weekly rotations' period).
pub const SECONDS_PER_WEEK: i64 = 604_800;
/// The Date column's width, px (`short_text_width`, 120).
pub const DATE_PX: u32 = 120;
/// `daily_quest_window_count`: the days the window lists (90).
pub const DEFAULT_DAYS: u32 = 90;
/// The fewest days the Options slider allows (**OURS**: GWToolbox's input
/// box has no bounds).
pub const MIN_DAYS: u32 = 1;
/// The most (**OURS**).
pub const MAX_DAYS: u32 = 365;
/// `nicholas_withdraw_gott_count` (`DailyQuestsWindow.h` 36): the gifts the
/// Nicholas menu's withdraw is for.
pub const DEFAULT_GOTTS: u32 = 5;
/// Its top (**OURS**: GWToolbox's input box has no bounds; a move is at
/// most a `u16`).
pub const MAX_GOTTS: u32 = 65_535;

/// `OnNicholasContextMenu`'s `withdraw_amount`: `quantity * gotts`.
#[must_use]
pub const fn withdraw_amount(quantity: u32, gotts: u32) -> u32 {
    quantity.saturating_mul(gotts)
}

/// GWCA `MapID`s the rules name.
pub mod map {
    /// `Great_Temple_of_Balthazar_outpost`: the Zaishen quests' giver once
    /// unlocked.
    pub const GREAT_TEMPLE_OF_BALTHAZAR: u32 = 248;
    /// `Embark_Beach`: the Zaishen quests' giver otherwise, and the
    /// vanquishes' always.
    pub const EMBARK_BEACH: u32 = 857;
    /// `Lions_Arch_outpost`: the Wanted quests' giver.
    pub const LIONS_ARCH: u32 = 55;
    /// `Vizunah_Square_mission`, a Factions joint mission.
    pub const VIZUNAH_SQUARE_MISSION: u32 = 215;
    /// `Vizunah_Square_Local_Quarter_outpost`.
    pub const VIZUNAH_LOCAL: u32 = 291;
    /// `Vizunah_Square_Foreign_Quarter_outpost`.
    pub const VIZUNAH_FOREIGN: u32 = 292;
    /// `Unwaking_Waters_mission`, the other joint mission.
    pub const UNWAKING_WATERS_MISSION: u32 = 204;
    /// `Cavalon_outpost`.
    pub const CAVALON: u32 = 193;
    /// `House_zu_Heltzer_outpost`.
    pub const HOUSE_ZU_HELTZER: u32 = 77;
}

/// GWCA `Region_Presearing` (`Map.h`).
pub const REGION_PRESEARING: u32 = 7;

/// One daily (or weekly) rotation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// Zaishen Mission.
    ZaishenMission,
    /// Zaishen Bounty.
    ZaishenBounty,
    /// Zaishen Combat.
    ZaishenCombat,
    /// Zaishen Vanquish.
    ZaishenVanquish,
    /// Wanted by the Shining Blade.
    Wanted,
    /// Nicholas the Traveler (weekly).
    Nicholas,
    /// The weekly `PvE` bonus.
    WeeklyPve,
    /// The weekly `PvP` bonus.
    WeeklyPvp,
    /// The pre-Searing Vanguard quest.
    Vanguard,
    /// Nicholas Sandford (pre-Searing).
    Sandford,
}

/// A rotation entry's name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Name {
    /// The map's own name (`map_info->name_id`, `QuestData::Decode` 1890–1896).
    Map,
    /// A coded string (GWToolbox's `enc_name`), without its terminator.
    Coded(&'static [u16]),
    /// A literal (GWToolbox wraps these `\x108\x107…\x1`).
    Literal(&'static str),
    /// Nicholas's "`quantity` `item`" ([`gift_name`]).
    Gift {
        /// The item's coded name.
        item: &'static [u16],
        /// How many make one gift.
        quantity: u32,
    },
}

/// One rotation entry: its map (0 = `MapID::None`) and its name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Quest {
    /// The GWCA `MapID` (0 = none).
    pub map: u32,
    /// The name.
    pub name: Name,
}

impl Quest {
    /// An entry named by its map.
    #[must_use]
    pub const fn map(map: u32) -> Self {
        Self {
            map,
            name: Name::Map,
        }
    }

    /// An entry with a coded name.
    #[must_use]
    pub const fn coded(map: u32, name: &'static [u16]) -> Self {
        Self {
            map,
            name: Name::Coded(name),
        }
    }

    /// An entry with a literal name.
    #[must_use]
    pub const fn literal(map: u32, name: &'static str) -> Self {
        Self {
            map,
            name: Name::Literal(name),
        }
    }
}

/// One of Nicholas the Traveler's weeks (`NicholasCycleData`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Nicholas {
    /// The item's coded name.
    pub item: &'static [u16],
    /// How many make one gift.
    pub quantity: u32,
    /// Where it drops.
    pub map: u32,
}

impl Nicholas {
    /// A week.
    #[must_use]
    pub const fn new(item: &'static [u16], quantity: u32, map: u32) -> Self {
        Self {
            item,
            quantity,
            map,
        }
    }
}

impl Kind {
    /// Every rotation.
    pub const ALL: [Self; 10] = [
        Self::ZaishenMission,
        Self::ZaishenBounty,
        Self::ZaishenCombat,
        Self::ZaishenVanquish,
        Self::Wanted,
        Self::Nicholas,
        Self::WeeklyPve,
        Self::WeeklyPvp,
        Self::Vanguard,
        Self::Sandford,
    ];

    /// The rotation's first entry's start, unix seconds (the getters'
    /// `EPOCH`).
    #[must_use]
    pub const fn epoch(self) -> i64 {
        match self {
            Self::ZaishenMission | Self::ZaishenVanquish | Self::Vanguard => 1_299_168_000,
            Self::ZaishenBounty => 1_244_736_000,
            Self::ZaishenCombat => 1_256_227_200,
            Self::Wanted => 1_276_012_800,
            Self::Nicholas => 1_323_097_200,
            Self::WeeklyPve | Self::WeeklyPvp => 1_368_457_200,
            Self::Sandford => 1_239_260_400,
        }
    }

    /// The rotation's period (`PERIOD`): a day, or a week for Nicholas the
    /// Traveler and the weekly bonuses.
    #[must_use]
    pub const fn period(self) -> i64 {
        match self {
            Self::Nicholas | Self::WeeklyPve | Self::WeeklyPvp => SECONDS_PER_WEEK,
            _ => SECONDS_PER_DAY,
        }
    }

    /// The rotation's length (`ZAISHEN_BOUNTY_COUNT` … 32–41).
    #[must_use]
    pub const fn count(self) -> usize {
        match self {
            Self::ZaishenMission => data::ZAISHEN_MISSION.len(),
            Self::ZaishenBounty => data::ZAISHEN_BOUNTY.len(),
            Self::ZaishenCombat => data::ZAISHEN_COMBAT.len(),
            Self::ZaishenVanquish => data::ZAISHEN_VANQUISH.len(),
            Self::Wanted => data::WANTED.len(),
            Self::Nicholas => data::NICHOLAS.len(),
            Self::WeeklyPve => data::WEEKLY_BONUS_PVE.len(),
            Self::WeeklyPvp => data::WEEKLY_BONUS_PVP.len(),
            Self::Vanguard => data::VANGUARD.len(),
            Self::Sandford => data::NICHOLAS_SANDFORD.len(),
        }
    }

    /// `Get…Idx(unix)`: `(unix − epoch) / period % count`. GWToolbox divides
    /// signed and truncating; Eden floors, the same from the epoch on.
    #[must_use]
    #[allow(
        clippy::arithmetic_side_effects,
        reason = "unix seconds of a clock and a 2000s epoch, far inside i64"
    )]
    pub fn index(self, unix: i64) -> usize {
        let periods = (unix - self.epoch()).div_euclid(self.period());
        let count = i64::try_from(self.count()).unwrap_or(1);
        usize::try_from(periods.rem_euclid(count)).unwrap_or(0)
    }

    /// `GetNextRotationTime(unix, epoch, period)`: when the entry of `unix`
    /// gives way to the next.
    #[must_use]
    #[allow(
        clippy::arithmetic_side_effects,
        reason = "unix seconds of a clock and a 2000s epoch, far inside i64"
    )]
    pub fn rollover(self, unix: i64) -> i64 {
        let (epoch, period) = (self.epoch(), self.period());
        epoch + ((unix - epoch).div_euclid(period) + 1) * period
    }

    /// The entry of `unix`.
    #[must_use]
    pub fn quest(self, unix: i64) -> Quest {
        let i = self.index(unix);
        let table: &[Quest] = match self {
            Self::ZaishenMission => &data::ZAISHEN_MISSION,
            Self::ZaishenBounty => &data::ZAISHEN_BOUNTY,
            Self::ZaishenCombat => &data::ZAISHEN_COMBAT,
            Self::ZaishenVanquish => &data::ZAISHEN_VANQUISH,
            Self::Wanted => &data::WANTED,
            Self::WeeklyPve => &data::WEEKLY_BONUS_PVE,
            Self::WeeklyPvp => &data::WEEKLY_BONUS_PVP,
            Self::Vanguard => &data::VANGUARD,
            Self::Sandford => &data::NICHOLAS_SANDFORD,
            Self::Nicholas => {
                let n = data::NICHOLAS.get(i).copied().unwrap_or(data::NICHOLAS[0]);
                return Quest {
                    map: n.map,
                    name: Name::Gift {
                        item: n.item,
                        quantity: n.quantity,
                    },
                };
            }
        };
        table.get(i).copied().unwrap_or(Quest::map(0))
    }

    /// The quest log's location of the rotation's quests
    /// (`quest_location_enc`); `None` for the rest.
    #[must_use]
    pub const fn location(self) -> Option<&'static [u16]> {
        match self {
            Self::ZaishenMission => Some(data::enc::ZAISHEN_MISSION),
            Self::ZaishenBounty => Some(data::enc::ZAISHEN_BOUNTY),
            Self::ZaishenCombat => Some(data::enc::ZAISHEN_COMBAT),
            Self::ZaishenVanquish => Some(data::enc::ZAISHEN_VANQUISH),
            Self::Wanted => Some(data::enc::WANTED_BY_THE_SHINING_BLADE),
            _ => None,
        }
    }

    /// `GetQuestGiverOutpost`: the Zaishen mission, bounty and combat at
    /// the Great Temple of Balthazar once unlocked, else Embark Beach; the
    /// vanquishes at Embark Beach; Wanted at Lion's Arch; the rest none.
    #[must_use]
    pub const fn giver(self, gtob_unlocked: bool) -> Option<u32> {
        match self {
            Self::ZaishenMission | Self::ZaishenBounty | Self::ZaishenCombat => {
                Some(if gtob_unlocked {
                    map::GREAT_TEMPLE_OF_BALTHAZAR
                } else {
                    map::EMBARK_BEACH
                })
            }
            Self::ZaishenVanquish => Some(map::EMBARK_BEACH),
            Self::Wanted => Some(map::LIONS_ARCH),
            _ => None,
        }
    }

    /// The column's width, px (`Draw` 1299–1309; the `PvP` bonus is
    /// `text_width`, 200).
    #[must_use]
    pub const fn width_px(self) -> u32 {
        match self {
            Self::ZaishenMission => 170,
            Self::ZaishenBounty => 185,
            Self::ZaishenCombat => 135,
            Self::ZaishenVanquish | Self::WeeklyPvp | Self::Sandford => 200,
            Self::Wanted | Self::Nicholas | Self::Vanguard => 180,
            Self::WeeklyPve => 145,
        }
    }
}

/// The window's eight column switches (`show_…_in_window`, all on).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent switches, as GWToolbox's settings keep them"
)]
pub struct Shown {
    /// `show_zaishen_missions_in_window`.
    pub mission: bool,
    /// `show_zaishen_bounty_in_window`.
    pub bounty: bool,
    /// `show_zaishen_combat_in_window`.
    pub combat: bool,
    /// `show_zaishen_vanquishes_in_window`.
    pub vanquish: bool,
    /// `show_wanted_quests_in_window`.
    pub wanted: bool,
    /// `show_nicholas_in_window`.
    pub nicholas: bool,
    /// `show_weekly_bonus_pve_in_window`.
    pub weekly_pve: bool,
    /// `show_weekly_bonus_pvp_in_window`.
    pub weekly_pvp: bool,
}

impl Default for Shown {
    fn default() -> Self {
        Self {
            mission: true,
            bounty: true,
            combat: true,
            vanquish: true,
            wanted: true,
            nicholas: true,
            weekly_pve: true,
            weekly_pvp: true,
        }
    }
}

/// `Draw`'s columns, in order: pre-Searing the Vanguard quest and Nicholas
/// Sandford (then the post-Searing ones with `other`); post-Searing the
/// shown ones of the eight (then the two pre-Searing ones with `other`).
/// The pre-Searing columns have no switches.
#[must_use]
pub fn columns(shown: &Shown, pre: bool, other: bool) -> Vec<Kind> {
    let pre_cols = [Kind::Vanguard, Kind::Sandford];
    let post_cols = [
        (shown.mission, Kind::ZaishenMission),
        (shown.bounty, Kind::ZaishenBounty),
        (shown.combat, Kind::ZaishenCombat),
        (shown.vanquish, Kind::ZaishenVanquish),
        (shown.wanted, Kind::Wanted),
        (shown.nicholas, Kind::Nicholas),
        (shown.weekly_pve, Kind::WeeklyPve),
        (shown.weekly_pvp, Kind::WeeklyPvp),
    ]
    .into_iter()
    .filter_map(|(on, k)| on.then_some(k));
    let mut out = Vec::new();
    if pre {
        out.extend(pre_cols);
        if other {
            out.extend(post_cols);
        }
    } else {
        out.extend(post_cols);
        if other {
            out.extend(pre_cols);
        }
    }
    out
}

/// `IsPreSearing`: the map's region is `Region_Presearing`.
#[must_use]
pub const fn is_pre_searing(region: Option<u32>) -> bool {
    matches!(region, Some(REGION_PRESEARING))
}

/// `units` without a trailing terminator.
fn unterminated(units: &[u16]) -> &[u16] {
    match units.split_last() {
        Some((&eden_text::TERM_FINAL, rest)) => rest,
        _ => units,
    }
}

/// The coded name `quest` carries in the quest log, as this
/// crate can spell it: a coded or literal name's units; a map-named entry
/// the map's name (`map_name`: its `name_id`) encoded; `None` otherwise.
fn log_name(quest: Quest, map_name: &dyn Fn(u32) -> Option<u32>) -> Option<Vec<u16>> {
    match quest.name {
        Name::Map => map_name(quest.map).map(eden_text::encode_u32),
        other => coded_name(other).map(|u| unterminated(&u).to_vec()),
    }
}

/// `GetQuestByName(GetQuestName, quest_location_enc)`
/// (`DailyQuestsWindow.cpp` 835–847): `kind`'s rotation entry `quest` in the
/// quest `log`. GWToolbox compares the names decoded in English; Eden
/// compares the coded forms: an entry at `kind`'s location
/// (`IsDailyQuest` + `location_enc`) whose name is `quest`'s coded name,
/// else (**OURS**, a fallback) one at that location whose
/// `map_to` is `quest`'s map. `None` for a rotation with no location
/// (Nicholas, the bonuses, the pre-Searing rows).
///
/// The log's name is the server's `73 ChallengeAdd` string, and GWToolbox
/// compares DECODED texts (the log's English decode against `GetQuestName`),
/// never codes. A literal-named entry (the bounties, `\x108\x107…\x1`, a
/// client-side literal) can never equal a server string, so those always take
/// the `map_to` fallback; a map-named one matches only if the server names the
/// quest by the map's own string. The fallback holds while the quest's marker
/// points at its map; a completed quest's `map_to` is the reward giver's, so it
/// is not found and the giver is travelled to.
#[must_use]
pub fn quest_in_log<'a>(
    kind: Kind,
    quest: Quest,
    log: &'a [crate::quest_log::Quest],
    map_name: &dyn Fn(u32) -> Option<u32>,
) -> Option<&'a crate::quest_log::Quest> {
    let location = kind.location()?;
    let mut at = log
        .iter()
        .filter(|q| !q.name.is_empty() && unterminated(&q.location) == location);
    let want = log_name(quest, map_name);
    let by_name = want
        .as_deref()
        .and_then(|want| at.clone().find(|q| unterminated(&q.name) == want));
    by_name.or_else(|| {
        (quest.map != 0)
            .then(|| at.find(|q| u32::from(q.map_to) == quest.map))
            .flatten()
    })
}

/// `Update` 1826–1829: the outpost a `/zv`-style travel goes near for a
/// quest in the log: its `map_to`, Embark Beach swapped for the Great
/// Temple of Balthazar ("Quest rewards are easier to get from gtob");
/// `None` without a `map_to`.
#[must_use]
pub const fn log_travel_map(map_to: u16) -> Option<u32> {
    match map_to {
        0 => None,
        m if m as u32 == map::EMBARK_BEACH => Some(map::GREAT_TEMPLE_OF_BALTHAZAR),
        m => Some(m as u32),
    }
}

/// Where one click on a cell travels to, in GWToolbox's order of tries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    /// `TravelNearest(map)`: the nearest unlocked outpost to the map.
    Nearest(u32),
    /// `Travel(map)`: the quest giver's outpost.
    Giver(u32),
}

/// The travel a click on `kind`'s cell for `row` (unix seconds) asks for,
/// in order (the next is tried when one fails, as GWToolbox's context menu
/// does): with the quest in the log, the nearest outpost to its map; else,
/// when it is today's quest and has a giver, the giver's outpost; Nicholas,
/// the nearest outpost to his map. Nothing for the bonuses and the
/// pre-Searing rows (GWToolbox's menu has no travel button for them).
#[must_use]
pub fn targets(
    kind: Kind,
    row: i64,
    now: i64,
    has_quest: bool,
    gtob_unlocked: bool,
) -> Vec<Target> {
    let quest = kind.quest(row);
    if kind == Kind::Nicholas {
        return vec![Target::Nearest(quest.map)];
    }
    // `IsQuestAvailable`: today's entry of a rotation with a giver.
    let available = kind.index(row) == kind.index(now)
        && matches!(
            kind,
            Kind::ZaishenMission
                | Kind::ZaishenBounty
                | Kind::ZaishenCombat
                | Kind::ZaishenVanquish
                | Kind::Wanted
                | Kind::Vanguard
        );
    let mut out = Vec::new();
    if has_quest && quest.map != 0 {
        out.push(Target::Nearest(quest.map));
    }
    if available && let Some(giver) = kind.giver(gtob_unlocked) {
        out.push(Target::Giver(giver));
    }
    out
}

/// `IsZaishenMissionOutpost(current, zm)`: the mission's own map, or for
/// the two Factions joint missions their entry outposts.
#[must_use]
pub const fn is_zm_outpost(current: u32, zm: u32) -> bool {
    if current == zm {
        return true;
    }
    match zm {
        map::VIZUNAH_SQUARE_MISSION => {
            current == map::VIZUNAH_LOCAL || current == map::VIZUNAH_FOREIGN
        }
        map::UNWAKING_WATERS_MISSION => current == map::CAVALON || current == map::HOUSE_ZU_HELTZER,
        _ => false,
    }
}

/// `OnMapLoaded_CheckZaishenMission`: on a map load with the alert on, in
/// an outpost, not pre-Searing, at today's Zaishen Mission (`now`): that
/// mission's map, for the "This is today's Zaishen Mission" line.
#[must_use]
pub fn zm_alert(on: bool, outpost: bool, pre: bool, current: u32, now: i64) -> Option<u32> {
    let zm = Kind::ZaishenMission.quest(now).map;
    (on && outpost && !pre && is_zm_outpost(current, zm)).then_some(zm)
}

/// The Nicholas name GWToolbox decodes: string `0xa35` with `%num1%` =
/// `quantity` and `%str1%` = the item (`\xa35\x101{q+0x100}\x10a{item}\x1`),
/// terminated.
#[must_use]
pub fn gift_name(item: &[u16], quantity: u32) -> Vec<u16> {
    /// The "`n` `item`" template's word.
    const GIFT_TEMPLATE: u16 = 0x0a35;
    /// `%num1%`'s tag.
    const NUM1: u16 = 0x0101;
    /// A one-word number's base.
    const NUMBER_BASE: u16 = 0x0100;
    /// `%str1%`'s tag.
    const STR1: u16 = 0x010a;
    let q = u16::try_from(quantity)
        .ok()
        .and_then(|q| q.checked_add(NUMBER_BASE))
        .unwrap_or(NUMBER_BASE);
    let mut units = vec![GIFT_TEMPLATE, NUM1, q, STR1];
    units.extend_from_slice(item);
    units.extend([eden_text::TERM_INTERMEDIATE, eden_text::TERM_FINAL]);
    units
}

/// `name` as a terminated coded string; `None` for [`Name::Map`] (the
/// caller names the map by its `name_id`) and for a literal the client's
/// validation refuses.
#[must_use]
pub fn coded_name(name: Name) -> Option<Vec<u16>> {
    match name {
        Name::Map => None,
        Name::Coded(units) => {
            let mut u = units.to_vec();
            u.push(eden_text::TERM_FINAL);
            Some(u)
        }
        Name::Literal(text) => {
            let mut u = crate::qol::lines::literal_body(text)?;
            u.push(eden_text::TERM_FINAL);
            Some(u)
        }
        Name::Gift { item, quantity } => Some(gift_name(item, quantity)),
    }
}

/// [`coded_name`] as the string service's wire text.
#[must_use]
pub fn wire_name(name: Name) -> Option<crate::ui_strings::WireText> {
    coded_name(name).map(crate::ui_strings::WireText::from_wire)
}

/// What the wiki is searched for ([`wiki_name`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WikiName {
    /// English text.
    Text(&'static str),
    /// A coded string, to be decoded in English.
    Coded(crate::ui_strings::WireText),
}

/// `GetWikiName`: `name`'s English name; a map's is its `name_id`'s string
/// (`None` without one), Nicholas's the item alone (**OURS**: GWToolbox
/// searches for "`n` `item`").
#[must_use]
pub fn wiki_name(name: Name, name_id: Option<u32>) -> Option<WikiName> {
    let mut units = match name {
        Name::Literal(text) => return Some(WikiName::Text(text)),
        Name::Map => eden_text::encode_u32(name_id?),
        Name::Coded(units) | Name::Gift { item: units, .. } => units.to_vec(),
    };
    units.push(eden_text::TERM_FINAL);
    Some(WikiName::Coded(crate::ui_strings::WireText::from_wire(
        units,
    )))
}

/// The alert's chat body: `template`'s text around `%str1%`, the map's
/// name (`name_id`) coded between (literals joined by `0x2`, as GWToolbox
/// joins its encoded parts); `None` when a literal is refused.
#[must_use]
pub fn alert_line(template: &str, name_id: u32) -> Option<Vec<u16>> {
    /// The template's map slot.
    const STR1: &str = "%str1%";
    let (before, after) = template.split_once(STR1).unwrap_or((template, ""));
    let mut units = Vec::new();
    if !before.is_empty() {
        units.extend(crate::qol::lines::literal_body(before)?);
        units.push(eden_text::CONCAT_CODED);
    }
    units.extend(eden_text::encode_u32(name_id));
    if !after.is_empty() {
        units.push(eden_text::CONCAT_CODED);
        units.extend(crate::qol::lines::literal_body(after)?);
    }
    Some(units)
}

/// A row's day label.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Day {
    /// "Today" (row 0).
    Today,
    /// "Tomorrow" (row 1).
    Tomorrow,
    /// Later rows: the local date (GWToolbox's `strftime("%a %d %b")`;
    /// Eden writes it `YYYY-MM-DD`, language-neutral).
    Date {
        /// The year.
        year: i64,
        /// The month, 1..=12.
        month: u32,
        /// The day, 1..=31.
        day: u32,
    },
}

/// Row `i`'s label; `local` is the row's local time (unix seconds shifted
/// by the zone offset).
#[must_use]
pub fn day(i: u32, local: i64) -> Day {
    match i {
        0 => Day::Today,
        1 => Day::Tomorrow,
        _ => {
            let (year, month, day) = civil(local.div_euclid(SECONDS_PER_DAY));
            Day::Date { year, month, day }
        }
    }
}

/// The proleptic Gregorian date of `days` since 1970-01-01 (H. Hinnant's
/// `civil_from_days`).
#[must_use]
#[allow(
    clippy::integer_division,
    clippy::arithmetic_side_effects,
    reason = "the algorithm's whole eras, years and months; a day count of an i64 clock (seconds / 86 400) keeps every term inside i64"
)]
pub fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (
        if m <= 2 { y + 1 } else { y },
        u32::try_from(m).unwrap_or(1),
        u32::try_from(d).unwrap_or(1),
    )
}

/// Windows FILETIME ticks (100 ns since 1601) to unix seconds.
#[must_use]
#[allow(clippy::integer_division, reason = "whole seconds")]
pub fn unix_of_filetime(filetime: u64) -> i64 {
    /// Seconds from 1601-01-01 to 1970-01-01.
    const EPOCH_DIFF: i64 = 11_644_473_600;
    /// FILETIME ticks per second.
    const TICKS: u64 = 10_000_000;
    // At most `u64::MAX / TICKS` (~1.8e12) less the difference: no overflow.
    i64::try_from(filetime / TICKS)
        .unwrap_or(0)
        .saturating_sub(EPOCH_DIFF)
}
