//! GWToolbox's Reroll window rules (`Windows/RerollWindow.cpp`,
//! `RerollWindow.h`, `origin/dev` `090f4ef59`), apart from the window and the
//! screens: what a reroll click keeps ([`plan`]) and what the world does after
//! the new character's first map ([`WorldSteps`]).
//!
//! | GWToolbox | Here |
//! |---|---|
//! | `Settings` (`RerollWindow.h`): `travel_to_same_location_after_rerolling` and `rejoin_party_after_rerolling` on, `return_on_fail` off | [`RerollPrefs`] |
//! | `Draw` 588–599 (the click's `_same_map` / `_same_party`), `Reroll` 334–374 (the leader forces `same_map`), `GetNextPartyLeader` 97–116 | [`plan`] |
//! | `IsInMap` 295–302 | [`Origin::is_here`] |
//! | `Update` `WaitForCharacterLoad` 711–782, `WaitForActiveDistrict` 783–797, `WaitForMapLoad` 798–816, `WaitForEmptyParty` 817–828 | [`WorldSteps::step`] |
//! | the stage timeouts (20 s, 3 s) and `RerollFailed` 312–331: the reroll stops; with `return_on_fail` a reroll back to the first character (`reverting_reroll`, no travel, no rejoin), its reason logged once there (`RerollSuccess` 302–308) | [`WorldSteps::step`], [`Step::RerollBack`], [`Plan::reverting`], [`Failure`] |
//! | `FindAvailableCharForProfession` 418–438 (`d67747b9b`), the roster's half | [`Choice::preferred`], then [`character_for`] |
//! | `Build::RerollAndLoad` and `Build::Update`'s pending reroll (`TeamBuild.cpp` `d67747b9b` 463–500) | [`Plan::load`], [`PendingLoad`] |
//! | `CmdReroll` 441–497, `RerollToProfession` 388–415, `IsExcludedFromReroll` 201–204 (`727a07bbb`) | [`command`], [`Choice`] |
//!
//! The excluded names and the preferred character per profession are two
//! Options lists (`crate::qol::lists`; GWToolbox draws the first in the
//! window, the second in its settings, and keys the second by account:
//! Eden keeps one per profile, a name typed rather than picked).
//!
//! **Not built:** the guild hall's `TravelGH`, the elite areas' scroll
//! (`GetScrollableOutpostForEliteArea`), the friend status restore
//! (`SetFriendListStatus`). **OURS:** the way back is kept only from an outpost
//! `IsValidOutpost` accepts (a guild hall, an explorable area or an elite area
//! would need what is not built); GWToolbox keeps any map.
//!
//! Nothing here sends: [`WorldSteps::step`] returns the step the composition
//! root sends, after the first map of the character the reroll played.
//!
//! Source: behaviour transcribed from GWToolbox++ (MIT).

use std::time::{Duration, Instant};

use crate::args::CharacterName;
use crate::eden_text::EdenText;
use crate::options::{EdenPref, OptionsPrefs, PrefId};
use crate::qol::lists::{Row, text_at};

/// `WaitForCharacterLoad`, `WaitForActiveDistrict`, `WaitForMapLoad`:
/// `TIMER_INIT + 20000`.
pub const STAGE_TIMEOUT: Duration = Duration::from_secs(20);
/// `WaitForEmptyParty`: `TIMER_INIT + 3000`.
pub const EMPTY_PARTY_TIMEOUT: Duration = Duration::from_secs(3);
/// `Build::Update` drops the pending reroll load
/// `TIMER_DIFF(pending_reroll_timer) > 10000` after the press.
pub const LOAD_WINDOW: Duration = Duration::from_secs(10);
/// `swprintf(L"invite %s", party_leader)` sent with `SendChat('/', ..)`.
pub const INVITE_COMMAND: &str = "/invite ";

/// The window's two follow-up switches (`RerollWindow::Settings`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RerollPrefs {
    /// `travel_to_same_location_after_rerolling` (on).
    pub travel_back: bool,
    /// `rejoin_party_after_rerolling` (on).
    pub rejoin_party: bool,
    /// `return_on_fail` (off).
    pub return_on_fail: bool,
}

impl RerollPrefs {
    /// The Options model's switches.
    #[must_use]
    pub fn from_prefs(prefs: &OptionsPrefs) -> Self {
        let on = |p| prefs.get(PrefId::Eden(p)) != 0;
        Self {
            travel_back: on(EdenPref::RerollTravelBack),
            rejoin_party: on(EdenPref::RerollRejoinParty),
            return_on_fail: on(EdenPref::RerollReturnOnFail),
        }
    }
}

/// Where the player is: `GetMapID`, `GetInstanceType == Outpost`,
/// `GetRegion`, `GetLanguage`, `GetDistrict`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Here {
    /// The map id.
    pub mission: u32,
    /// An outpost instance.
    pub outpost: bool,
    /// The current territory.
    pub region: i32,
    /// The instance's language.
    pub language: u32,
    /// The instance's district number.
    pub district: u32,
}

/// The map a reroll goes back to (`map_id`, `region_id`, `language_id`,
/// `district_id`, kept at the click).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Origin {
    /// The map id.
    pub mission: u32,
    /// The territory.
    pub region: i32,
    /// The language.
    pub language: u32,
    /// The district number; 0 = any.
    pub district: u32,
}

impl Origin {
    /// The origin of `here`.
    #[must_use]
    pub const fn of(here: Here) -> Self {
        Self {
            mission: here.mission,
            region: here.region,
            language: here.language,
            district: here.district,
        }
    }

    /// `IsInMap(include_district)`: the map, the region and the language,
    /// and the district too unless it is 0 or not asked.
    #[must_use]
    pub fn is_here(&self, here: Here, include_district: bool) -> bool {
        here.mission == self.mission
            && (!include_district || self.district == 0 || here.district == self.district)
            && here.region == self.region
            && here.language == self.language
    }
}

/// What a reroll click keeps for after the new character's first map.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Plan {
    /// `same_map`: the map to go back to.
    pub back: Option<Origin>,
    /// `same_party && party_leader[0]`: the leader to `/invite` after the
    /// party is left (UTF-16; sent, never logged).
    pub leader: Option<Vec<u16>>,
    /// The Hero Builds' "Reroll to \<name\> and load build" press
    /// (`Build::RerollAndLoad`): the build to load once the reroll is over.
    pub load: Option<PendingLoad>,
    /// With `return_on_fail`, the roster card of
    /// the character the reroll left (`initial_player_name`): a failure
    /// rerolls back to it, once (`reverting_reroll`).
    pub revert: Option<usize>,
    /// A reroll back: why the first one failed
    /// (`failed_message`), logged in its world.
    pub failed: Option<Failure>,
}

/// Why a reroll failed (`RerollFailed`'s
/// reasons that Eden can meet).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    /// A stage past its timeout (`Update` 668-671, "Reroll timed out").
    TimedOut,
    /// No card has the character's name (`PendingLogout` 680-683).
    NoCharacter,
    /// The play was refused (`NavigateToCharname` 707-711, "Failed to select
    /// character to play").
    NotPlayed,
    /// The map to go back to is locked (`WaitForCharacterLoad` 733-737).
    MapLocked,
}

impl Failure {
    /// GWToolbox's message.
    #[must_use]
    pub const fn text(self) -> EdenText {
        match self {
            Self::TimedOut => EdenText::RerollFailTimedOut,
            Self::NoCharacter => EdenText::RerollFailNoCharacter,
            Self::NotPlayed => EdenText::RerollFailNotPlayed,
            Self::MapLocked => EdenText::RerollFailMapLocked,
        }
    }
}

impl Plan {
    /// `RerollFailed`'s reroll back
    /// (`same_map = false`, `same_party = true`: nothing to travel to, no
    /// leader; `reverting_reroll`: no reroll back from it).
    #[must_use]
    pub fn reverting(failed: Failure) -> Self {
        Self {
            failed: Some(failed),
            ..Self::default()
        }
    }
}

/// `pending_reroll_build` and `pending_reroll_timer`: a build to load
/// on the rerolled character.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingLoad {
    /// The player build (its code and pcons).
    pub build: crate::qol::builds::Build,
    /// The window's start: the press (`TIMER_INIT`), moved to each frame
    /// of a load in progress, so the window runs from the
    /// load's end.
    pub at: Instant,
}

/// What a [`PendingLoad`] does this frame (`Build::Update`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoadDue {
    /// The reroll is still running (`RerollWindow::IsRerolling`), or a
    /// character switch / map load is.
    Wait,
    /// The reroll is over: `pending_reroll_build->Load`.
    Load,
    /// More than [`LOAD_WINDOW`] since the press, or since the last load
    /// ended: dropped.
    Drop,
}

impl PendingLoad {
    /// `Build::Update`'s checks in order: the 10 s window first, then the
    /// reroll's end. The character check (`pending_reroll_character !=
    /// GetCurrentPlayerName`) is the caller's: Eden hands the plan only to
    /// the world of the character the reroll played.
    ///
    /// **OURS**: while `loading` (a character switch or a map
    /// load Eden knows is in progress) it waits and restarts the window, so
    /// a slow load does not drop it; GWToolbox counts 10 s from the press
    /// whatever happens.
    #[must_use]
    pub fn due(&mut self, rerolling: bool, loading: bool, now: Instant) -> LoadDue {
        if loading {
            self.at = now;
            return LoadDue::Wait;
        }
        if now.saturating_duration_since(self.at) > LOAD_WINDOW {
            LoadDue::Drop
        } else if rerolling {
            LoadDue::Wait
        } else {
            LoadDue::Load
        }
    }
}

/// One roster card for `/reroll`: its primary and name.
#[derive(Clone, Copy, Debug)]
pub struct Card<'a> {
    /// `primary()`.
    pub primary: u8,
    /// `player_name` (compared, never read).
    pub name: &'a CharacterName,
}

/// The Reroll lists as keys: the excluded names
/// ([`crate::args::folded_name_key`]) and the preferred character per
/// profession (profession, [`crate::args::typed_name_key`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Choice {
    /// `exclude_charnames_from_reroll_cmd`.
    pub excluded: Vec<u64>,
    /// `preferred_chars_per_account`'s (one profile's) rows, first first.
    pub preferred: Vec<(u8, u64)>,
}

impl Choice {
    /// From the Options lists' rows.
    #[must_use]
    pub fn from_lists(excluded: &[Row], preferred: &[Row]) -> Self {
        Self {
            excluded: excluded
                .iter()
                .map(|r| text_at(r, 0))
                .filter(|n| !n.is_empty())
                .map(crate::args::folded_name_key)
                .collect(),
            preferred: preferred
                .iter()
                .filter_map(|r| {
                    let index = u8::try_from(crate::qol::lists::number_at(r, 0)).ok()?;
                    let name = text_at(r, 1);
                    (!name.is_empty())
                        .then(|| (index.saturating_add(1), crate::args::typed_name_key(name)))
                })
                .collect(),
        }
    }

    /// `IsExcludedFromReroll`.
    #[must_use]
    pub fn excluded(&self, name: &CharacterName) -> bool {
        self.excluded.contains(&name.folded_key())
    }

    /// The preferred character for `profession`, if its card is there with
    /// that primary (`RerollToProfession` 395–403).
    #[must_use]
    pub fn preferred(&self, cards: &[Card<'_>], profession: u8) -> Option<usize> {
        let &(_, key) = self.preferred.iter().find(|(p, _)| *p == profession)?;
        cards
            .iter()
            .position(|c| c.name.name_key() == key)
            .filter(|&i| cards.get(i).is_some_and(|c| c.primary == profession))
    }

    /// `RerollToProfession`: the preferred character, else the first one
    /// not excluded with that primary.
    #[must_use]
    pub fn for_profession(&self, cards: &[Card<'_>], profession: u8) -> Option<usize> {
        self.preferred(cards, profession).or_else(|| {
            cards
                .iter()
                .position(|c| !self.excluded(c.name) && c.primary == profession)
        })
    }
}

/// Why `/reroll` did nothing (`CmdReroll`'s errors).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandError {
    /// `Incorrect syntax: /reroll [profession|character_name]`.
    Syntax,
    /// "Failed to get available characters".
    NoCharacters,
    /// "No available character found for that profession".
    NoProfession,
    /// "Failed to match profession or character name for command".
    NoMatch,
}

impl CommandError {
    /// Its chat line.
    #[must_use]
    pub const fn text(self) -> EdenText {
        match self {
            Self::Syntax => EdenText::RerollCmdSyntax,
            Self::NoCharacters => EdenText::RerollCmdNoCharacters,
            Self::NoProfession => EdenText::RerollCmdNoProfession,
            Self::NoMatch => EdenText::RerollCmdNoMatch,
        }
    }
}

/// `/reroll`'s card: (roster index, found by profession).
pub type CommandCard = (usize, bool);

/// `CmdReroll` 441–497: `arg` is the rest of the line, lowercased (`None`
/// without one); a profession whose name contains it rerolls to
/// [`Choice::for_profession`]; else the first character, not excluded,
/// whose lowercased name contains it. `cards`: `None` without a roster.
///
/// # Errors
/// The command's error line.
pub fn command(
    arg: Option<&str>,
    cards: Option<&[Card<'_>]>,
    choice: &Choice,
) -> Result<CommandCard, CommandError> {
    let arg = arg.ok_or(CommandError::Syntax)?;
    let cards = cards.ok_or(CommandError::NoCharacters)?;
    let words = crate::qol::party_add::PROFESSION_NAMES;
    if let Some(profession) = words
        .iter()
        .skip(1)
        .position(|w| w.contains(arg))
        .and_then(|i| u8::try_from(i.saturating_add(1)).ok())
    {
        return choice
            .for_profession(cards, profession)
            .map(|i| (i, true))
            .ok_or(CommandError::NoProfession);
    }
    // The first substring match (its exact test only ends the loop).
    cards
        .iter()
        .position(|c| !choice.excluded(c.name) && c.name.search_lowercase(arg).is_some())
        .map(|i| (i, false))
        .ok_or(CommandError::NoMatch)
}

/// The names `/reroll` takes ([`command`]), for the chat's suggestions: each
/// character its whole name finds, but the one played (`current`).
#[must_use]
pub fn values(
    cards: &[Card<'_>],
    choice: &Choice,
    current: Option<usize>,
) -> Vec<crate::qol::command_list::Value> {
    cards
        .iter()
        .enumerate()
        .filter(|&(i, _)| Some(i) != current)
        .map(|(i, card)| (i, card.name.suggested()))
        .filter(|(i, name)| {
            let typed = name.word().to_lowercase();
            command(Some(&typed), Some(cards), choice) == Ok((*i, false))
        })
        .map(|(_, name)| name)
        .collect()
}

/// `FindAvailableCharForProfession`'s fallback (no preferred
/// character): the first character in roster order whose primary
/// profession is `profession`; `None` for no profession (0) or none.
#[must_use]
pub fn character_for(primaries: impl IntoIterator<Item = u8>, profession: u8) -> Option<usize> {
    if profession == 0 {
        return None;
    }
    primaries.into_iter().position(|p| p == profession)
}

/// The leader's name stays out (sent, never logged).
impl std::fmt::Debug for Plan {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Plan")
            .field("back", &self.back)
            .field("leader", &self.leader.as_ref().map(|_| "[redacted]"))
            .field("load", &self.load.is_some())
            .field("revert", &self.revert)
            .field("failed", &self.failed)
            .finish()
    }
}

/// The click's plan (`Draw` 588–599, then `Reroll`):
/// - `_same_party` = travel back and rejoin, or rejoin with more than one
///   player in the party;
/// - `same_map` = travel back or `_same_party` (`Reroll` forces it when a
///   leader is found and the party is rejoined);
/// - the leader is `GetNextPartyLeader`: the party's first other player.
///
/// `here`: where the click was (`None`: no map). `valid_outpost`: the map
/// is one `IsValidOutpost` accepts (module docs, OURS). `players`: the
/// party's player count. `leader`: the first other player's name.
#[must_use]
pub fn plan(
    prefs: RerollPrefs,
    here: Option<Here>,
    valid_outpost: bool,
    players: usize,
    leader: Option<Vec<u16>>,
) -> Plan {
    let same_party = prefs.rejoin_party && (prefs.travel_back || players > 1);
    let same_map = prefs.travel_back || same_party;
    let back = here
        .filter(|h| same_map && h.outpost && valid_outpost)
        .map(Origin::of);
    Plan {
        back,
        leader: leader.filter(|l| same_party && !l.is_empty()),
        load: None,
        revert: None,
        failed: None,
    }
}

/// One send the world makes for the reroll (the invite's line is the
/// leader's name: never logged).
#[derive(Clone, PartialEq, Eq)]
pub enum Step {
    /// `GW::Map::Travel(map, region, district, language)`: `CtoS 177`.
    Travel(Origin),
    /// `GW::PartyMgr::LeaveParty`.
    LeaveParty,
    /// `SendChat('/', L"invite <leader>")`: the typed line, UTF-16.
    Invite(Vec<u16>),
    /// `RerollFailed` with `return_on_fail`: a
    /// reroll to roster card `slot` (the first character) with `plan`
    /// ([`Plan::reverting`]).
    RerollBack {
        /// The card.
        slot: usize,
        /// The reroll back's plan.
        plan: Plan,
    },
}

impl std::fmt::Debug for Step {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Travel(o) => f.debug_tuple("Travel").field(o).finish(),
            Self::LeaveParty => f.write_str("LeaveParty"),
            Self::Invite(_) => f.write_str("Invite([redacted])"),
            Self::RerollBack { slot, plan } => f
                .debug_struct("RerollBack")
                .field("slot", slot)
                .field("plan", plan)
                .finish(),
        }
    }
}

/// `RerollStage` after the character select.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// The first outpost of the new character.
    WaitForCharacterLoad,
    /// The travel back went out with district 0.
    WaitForActiveDistrict,
    /// In the map (or its district travel went out).
    WaitForMapLoad,
    /// The party was left (when it had more than one member).
    WaitForEmptyParty,
    /// `RerollSuccess` or `RerollFailed`: nothing more.
    Done,
}

/// What the world sees each frame.
#[derive(Clone, Copy)]
pub struct Seen<'a> {
    /// Where the player is once the map is ready (`GetIsMapReady`: loaded,
    /// a controlled character); `None` before.
    pub here: Option<Here>,
    /// `GetIsMapUnlocked(m)`.
    pub unlocked: &'a dyn Fn(u32) -> bool,
    /// `GetPartySize` of the player's party.
    pub party_size: usize,
}

impl std::fmt::Debug for Seen<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Seen")
            .field("here", &self.here)
            .field("party_size", &self.party_size)
            .finish_non_exhaustive()
    }
}

/// The world's half of `Update` for one reroll.
#[derive(Clone, Debug)]
pub struct WorldSteps {
    plan: Plan,
    stage: Stage,
    deadline: Instant,
}

impl WorldSteps {
    /// The new character's world is up: `WaitForCharacterLoad`, its
    /// timeout from `now`.
    #[must_use]
    #[allow(
        clippy::arithmetic_side_effects,
        reason = "a clock reading plus a seconds-long timeout"
    )]
    pub fn new(plan: Plan, now: Instant) -> Self {
        Self {
            plan,
            stage: Stage::WaitForCharacterLoad,
            deadline: now + STAGE_TIMEOUT,
        }
    }

    /// The stage now.
    #[must_use]
    pub const fn stage(&self) -> Stage {
        self.stage
    }

    #[allow(
        clippy::arithmetic_side_effects,
        reason = "a clock reading plus a seconds-long timeout"
    )]
    fn next(&mut self, stage: Stage, now: Instant, timeout: Duration) {
        self.stage = stage;
        self.deadline = now + timeout;
    }

    /// `RerollFailed(failure)`: the reroll ends; with `return_on_fail` (a
    /// [`Plan::revert`]) the reroll back to the first character.
    fn fail(&mut self, failure: Failure) -> Option<Step> {
        self.stage = Stage::Done;
        let slot = self.plan.revert.take();
        tracing::info!(?failure, back = slot.is_some(), "reroll: failed, stopped");
        slot.map(|slot| Step::RerollBack {
            slot,
            plan: Plan::reverting(failure),
        })
    }

    /// One frame: the send due now, if any. A stage past its timeout or a
    /// locked map ends the reroll (`Self::fail`).
    pub fn step(&mut self, seen: Seen<'_>, now: Instant) -> Option<Step> {
        if self.stage == Stage::Done {
            return None;
        }
        if now > self.deadline {
            return self.fail(Failure::TimedOut);
        }
        match self.stage {
            Stage::WaitForCharacterLoad => {
                let here = seen.here.filter(|h| h.outpost)?;
                let Some(back) = self.plan.back else {
                    self.stage = Stage::Done;
                    return None;
                };
                if back.is_here(here, true) {
                    self.next(Stage::WaitForMapLoad, now, STAGE_TIMEOUT);
                    return None;
                }
                if !(seen.unlocked)(back.mission) {
                    return self.fail(Failure::MapLocked);
                }
                self.next(Stage::WaitForActiveDistrict, now, STAGE_TIMEOUT);
                Some(Step::Travel(Origin {
                    district: 0,
                    ..back
                }))
            }
            Stage::WaitForActiveDistrict => {
                let back = self.plan.back?;
                let here = seen.here.filter(|h| h.outpost && back.is_here(*h, false))?;
                self.next(Stage::WaitForMapLoad, now, STAGE_TIMEOUT);
                (!back.is_here(here, true)).then_some(Step::Travel(back))
            }
            Stage::WaitForMapLoad => {
                let back = self.plan.back?;
                seen.here.filter(|h| h.outpost && back.is_here(*h, true))?;
                if self.plan.leader.is_none() {
                    self.stage = Stage::Done;
                    return None;
                }
                self.next(Stage::WaitForEmptyParty, now, EMPTY_PARTY_TIMEOUT);
                (seen.party_size > 1).then_some(Step::LeaveParty)
            }
            Stage::WaitForEmptyParty => {
                if seen.party_size > 1 {
                    return None;
                }
                self.stage = Stage::Done;
                let leader = self.plan.leader.take()?;
                let mut line: Vec<u16> = INVITE_COMMAND.encode_utf16().collect();
                line.extend(leader);
                Some(Step::Invite(line))
            }
            Stage::Done => None,
        }
    }
}

#[cfg(test)]
mod tests;
