//! The observable games and what the observer window derives from them.
//!
//! | Here | What it is |
//! |---|---|
//! | [`ObserveTable::add`] / [`ObserveTable::finalize`] | new games wait in a pending list; the finalize makes them the table, in arrival order |
//! | [`ObserveTable::query`] | the list query: `CtoS 143` unless the last went out under 15 000 ms ago, then the window only re-reads the table |
//! | [`ui_category`] | the list category of a game |
//! | [`category_name`] | a category's heading |
//! | [`event_name`] | an event's name |
//! | [`game_name`] | a game's name |
//! | [`card_tabards`] / [`card_teams`] / [`card_time`] | the game card: the tabards, the team names (in [`team_text_colour`]) and the elapsed time |
//! | [`CardClock`] | the game card's clock |
//! | [`team_colour`] | the tint of the observed party windows |
//! | [`ObserverMode`] | a non-zero `409` observer byte sets observing; zero stores the last unobserved mission |
//! | [`ObserverMode::exit`] | yes on the leave prompt: the last unobserved mission, unless it is the "none" sentinel, as a mission `{district 0, language −1, territory −3, kind 1}` |
//!
//! Source: GWCA names, as labels only.

use eden_text::TERM_FINAL;

use crate::guild_window::{Arg, coded};
use crate::maps::world_map::district::{District, LANGUAGE_ANY, TERRITORY_CURRENT};
use crate::tabard::TeamTabard;

/// The list query's throttle (`0x3a98` ms).
pub const QUERY_INTERVAL_MS: u64 = 15_000;
/// The category names (observe categories 0–9).
pub const CATEGORY_NAMES: [u32; 10] = [
    0xa67, 0xa68, 0xa69, 0xa6a, 0xa6b, 0xa6c, 0xa6d, 0xffae, 0x1_0def, 0x1_0df0,
];
/// The event names: events 1–24.
pub const EVENT_NAMES: [u32; 24] = [
    0xa7c, 0xa7d, 0xa7e, 0xa7f, 0xa80, 0xa81, 0xa82, 0xa83, // events 1..=8
    0xa84, 0xa85, 0xa86, 0xa87, 0xa88, 0x8699, 0xea39, 0xea38, // events 9..=16
    0xea37, 0xea36, 0xea35, 0xea3e, 0xea3d, 0xea3c, 0xea3b, 0xea3a, // events 17..=24
];
/// … and its second: events 100–102.
pub const EVENT_NAMES_100: [u32; 3] = [0xa89, 0xa8a, 0x7bff];
/// An unnamed event's heading: the encoding `(0xa6e, 1 event)`.
pub const EVENT_NUMBER: u32 = 0xa6e;
/// A game's name: the encoding `(0x343, 10 team 1, 11 team 2)`.
pub const VERSUS: u32 = 0x343;
/// The second team of a one-team game (the encoding `(0x342)`).
pub const NO_OPPONENT: u32 = 0x342;
/// A game with neither one nor two teams (the encoding `(3)`).
pub const NO_GAME_NAME: u32 = 3;

/// The icon cell for events 1–14.
pub const EVENT_ICON_CELLS: [u32; 14] = [22, 23, 24, 4, 5, 6, 7, 8, 9, 10, 11, 12, 29, 28];
/// `Icon`'s cell for a zone of kind 3.
pub const ICON_KIND_3: u32 = 0;
/// … of kind 16.
pub const ICON_KIND_16: u32 = 0x1e;
/// … for mission `0x4b`.
pub const ICON_MISSION_4B: u32 = 3;
/// … for a zone whose chronology is above 6.
pub const ICON_LATE: u32 = 2;
/// … for a zone whose chronology is 1–6.
pub const ICON_EARLY: u32 = 1;
/// The mission with its own cell.
const MISSION_4B: u16 = 0x4b;
/// The zone kinds with their own cells.
const KIND_3: u32 = 3;
const KIND_16: u32 = 0x10;
/// The chronology split between [`ICON_EARLY`] and [`ICON_LATE`].
const LATE_FROM: u32 = 7;

/// The icon cell for `game`: events 1–14 by [`EVENT_ICON_CELLS`]; else by the
/// mission's row, `zone = (kind, chronology)` (GWCA
/// `AreaInfo::ha_map_chronology`): kind 3, kind 16, mission `0x4b`, then
/// chronology above 6 or 1–6; `None` (no icon) when the chronology is 0 or
/// there is no row.
#[must_use]
pub fn icon_cell(game: &ObserveGame, zone: Option<(u32, u32)>) -> Option<u32> {
    let event = usize::from(game.event);
    if let Some(&cell) = event.checked_sub(1).and_then(|i| EVENT_ICON_CELLS.get(i)) {
        return Some(cell);
    }
    let (kind, chronology) = zone?;
    match (kind, chronology) {
        (KIND_3, _) => Some(ICON_KIND_3),
        (KIND_16, _) => Some(ICON_KIND_16),
        _ if game.mission == MISSION_4B => Some(ICON_MISSION_4B),
        (_, 0) => None,
        (_, c) if c >= LATE_FROM => Some(ICON_LATE),
        _ => Some(ICON_EARLY),
    }
}

/// The leave-observer prompt: action `0xc2` while observing, and Start menu item 11, open it.
/// Otherwise `0xc2` toggles the Observe dialog.
pub mod leave {
    /// The body (string `0x33e`).
    pub const TEXT: u32 = 0x33e;
    /// The yes button.
    pub const YES: u32 = 0x19;
    /// The no button.
    pub const NO: u32 = 0x1a;
    /// The box's code.
    pub const FRAME_CODE: u32 = 100;
    /// The last unobserved mission's "none": leaving then does nothing.
    pub const NO_MISSION: u32 = 0x382;
}

/// The observer state, from each `409 MapData` / `420`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ObserverMode {
    observing: bool,
    last_unobserved: Option<u32>,
}

impl ObserverMode {
    /// Assumed: observing is set only here and cleared at each join, so each instance's `409`
    /// decides it.
    pub fn on_map_data(&mut self, mission: u32, observer: u8) {
        self.observing = observer != 0;
        if observer == 0 {
            self.last_unobserved = Some(mission);
        }
    }

    /// Whether observing.
    #[must_use]
    pub const fn is_observer(&self) -> bool {
        self.observing
    }

    /// Yes on the leave prompt: where the player goes, or `None` with no unobserved mission
    /// ([`leave::NO_MISSION`]).
    #[must_use]
    pub fn exit(&self) -> Option<District> {
        let mission = self.last_unobserved.filter(|&m| m != leave::NO_MISSION)?;
        Some(District {
            mission,
            territory: TERRITORY_CURRENT,
            language: LANGUAGE_ANY.cast_unsigned(),
            district: 0,
        })
    }
}

/// One observable game.
#[derive(Clone, PartialEq, Eq)]
pub struct ObserveGame {
    /// Its id (`CtoS 142`'s).
    pub id: u32,
    /// The mission.
    pub mission: u16,
    /// The sort key: the game's minutes (the card's time, [`card_time`]).
    pub sort: u16,
    /// The observe category.
    pub category: u8,
    /// The event.
    pub event: u8,
    /// The teams' coded names, at most two.
    pub teams: Vec<Vec<u16>>,
    /// The teams' colours and capes, as many as [`Self::teams`]
    /// (`crate::tabard::TeamTabard::from_observe_team`).
    pub tabards: Vec<TeamTabard>,
    /// The teams' colours as sent (0: none), as many as
    /// [`Self::teams`]: the card's name colours ([`card_teams`]).
    pub colours: Vec<u32>,
}

/// The team colours 1–7 as text colours, ARGB, by colour id − 1 (an id past
/// 7 reads 7; 0 is no row).
pub const TEAM_TEXT_COLOURS: [u32; 7] = [
    0xff99_ccff,
    0xffff_9999,
    0xffff_ff99,
    0xff99_ffff,
    0xffff_99ff,
    0xff99_ff99,
    0xffcc_cccc,
];
/// The card's text colour for a team without one, and for
/// [`NO_OPPONENT`] (`0xfff0f0f0`).
pub const CARD_TEXT_COLOUR: u32 = 0xfff0_f0f0;
/// The card's time template: the encoding `(0x33d, 10 elapsed)`.
pub const CARD_TIME: u32 = 0x33d;
/// The card's clock re-arms at 30 s.
pub const CARD_TIMER_SECONDS: f64 = 30.0;
/// … and counts a minute only once 60 000 ms have passed since its stamp.
const MINUTE_MS: u64 = 60_000;
/// Seconds in a minute.
const MINUTE_SECONDS: u32 = 60;

/// The team colours 1–7 as fill colours, ARGB, by colour id − 1 (an id past
/// 7 reads 7; 0 is no row).
pub const TEAM_COLOURS: [u32; 7] = [
    0xff00_00ff,
    0xffff_0000,
    0xffff_ff00,
    0xff00_ffff,
    0xffff_00ff,
    0xff00_ff00,
    0xff60_6060,
];

/// A team colour's text colour; `None` for 0.
#[must_use]
pub fn team_text_colour(colour: u32) -> Option<u32> {
    team_table(&TEAM_TEXT_COLOURS, colour)
}

/// A team colour's fill colour; `None` for 0.
#[must_use]
pub fn team_colour(colour: u32) -> Option<u32> {
    team_table(&TEAM_COLOURS, colour)
}

/// Row `colour` of a 1-based team colour table, clamped to its last row.
fn team_table(table: &[u32; 7], colour: u32) -> Option<u32> {
    let last = table.len();
    let index = usize::try_from(colour).map_or(last, |c| c.min(last));
    index.checked_sub(1).and_then(|i| table.get(i)).copied()
}

/// One of the card's team names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardTeam {
    /// The coded name (the team's own, or the encoding `(0x342)`).
    pub name: Vec<u16>,
    /// Its colour, ARGB.
    pub colour: u32,
}

/// The card's two team names. Two teams: each name in its team colour, [`CARD_TEXT_COLOUR`] for
/// colour 0; one team: the second is [`NO_OPPONENT`] in [`CARD_TEXT_COLOUR`]; otherwise neither is
/// set (`None`).
#[must_use]
pub fn card_teams(game: &ObserveGame) -> Option<[CardTeam; 2]> {
    let team = |i: usize| -> Option<CardTeam> {
        let colour = game.colours.get(i).copied().unwrap_or(0);
        let mut name = game.teams.get(i)?.clone();
        // A name off the wire has no final terminator.
        if name.last() != Some(&TERM_FINAL) {
            name.push(TERM_FINAL);
        }
        Some(CardTeam {
            name,
            colour: team_text_colour(colour).unwrap_or(CARD_TEXT_COLOUR),
        })
    };
    match game.teams.len() {
        1 => Some([
            team(0)?,
            CardTeam {
                name: coded(NO_OPPONENT, &[])?,
                colour: CARD_TEXT_COLOUR,
            },
        ]),
        2 => Some([team(0)?, team(1)?]),
        _ => None,
    }
}

/// The card's time for `minutes`: the encoding `(0x33d, 10 elapsed time (minutes · 60))`, the
/// elapsed text being
#[must_use]
pub fn card_time(minutes: u32) -> Option<Vec<u16>> {
    use crate::guild_window::{ELAPSED, ELAPSED_UNITS, elapsed};
    let (unit, n) = elapsed(minutes.wrapping_mul(MINUTE_SECONDS));
    let elapsed = coded(
        ELAPSED,
        &[
            (1, Arg::Num(n)),
            (10, Arg::Table(*ELAPSED_UNITS.get(unit)?)),
        ],
    )?;
    coded(CARD_TIME, &[(10, Arg::Coded(&elapsed))])
}

/// The card's clock: set from the game's minutes and the current ms.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CardClock {
    minutes: u32,
    stamp_ms: u64,
}

impl CardClock {
    /// The chosen game's minutes at `now_ms`.
    #[must_use]
    pub const fn new(minutes: u32, now_ms: u64) -> Self {
        Self {
            minutes,
            stamp_ms: now_ms,
        }
    }

    /// The clock at `now_ms`: under a minute since the stamp changes nothing; else the whole
    /// minutes are added and the stamp is `now_ms` (the remainder dropped). `true` when the card's
    /// time is set again.
    pub fn tick(&mut self, now_ms: u64) -> bool {
        let delta = now_ms.wrapping_sub(self.stamp_ms) & u64::from(u32::MAX);
        if delta < MINUTE_MS {
            return false;
        }
        self.stamp_ms = now_ms;
        // `delta / 60000`, unsigned (the remainder dropped).
        let minutes = u32::try_from(delta.checked_div(MINUTE_MS).unwrap_or(0)).unwrap_or(u32::MAX);
        self.minutes = self.minutes.wrapping_add(minutes);
        true
    }

    /// The minutes the card shows.
    #[must_use]
    pub const fn minutes(&self) -> u32 {
        self.minutes
    }
}

/// The card's two tabards. One team: its tabard and the default `{7, none}`; two: both; otherwise
/// neither is set (`None`).
#[must_use]
pub fn card_tabards(game: &ObserveGame) -> Option<[TeamTabard; 2]> {
    let default = TeamTabard {
        colour: crate::tabard::DEFAULT_TEAM_COLOUR,
        tabard: None,
    };
    match game.tabards[..] {
        [one] => Some([one, default]),
        [one, two] => Some([one, two]),
        _ => None,
    }
}

impl std::fmt::Debug for ObserveGame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ObserveGame")
            .field("id", &self.id)
            .field("mission", &self.mission)
            .field("category", &self.category)
            .field("event", &self.event)
            .field("teams", &self.teams.len())
            .finish_non_exhaustive()
    }
}

/// The table of observable games.
#[derive(Clone, Debug, Default)]
pub struct ObserveTable {
    pending: Vec<ObserveGame>,
    games: Vec<ObserveGame>,
    /// The last query's time, ms.
    last_query: Option<u64>,
    generation: u64,
}

impl ObserveTable {
    /// One `413`, held until the finalize.
    pub fn add(&mut self, game: ObserveGame) {
        // Eden's bound on a flood (the client's list is unbounded).
        if self.pending.len() < usize::from(u16::MAX) {
            self.pending.push(game);
        }
    }

    /// `414`: the pending games are the table.
    pub fn finalize(&mut self) {
        self.games = std::mem::take(&mut self.pending);
        self.generation = self.generation.wrapping_add(1);
    }

    /// The list query at `now_ms`: `true` when `CtoS 143` goes out (else the window re-reads the
    /// table it has).
    pub fn query(&mut self, now_ms: u64) -> bool {
        if self
            .last_query
            .is_some_and(|t| t != 0 && now_ms.saturating_sub(t) < QUERY_INTERVAL_MS)
        {
            return false;
        }
        self.last_query = Some(now_ms);
        true
    }

    /// The games, in table order.
    pub fn games(&self) -> &[ObserveGame] {
        &self.games
    }

    /// The game of `id`.
    #[must_use]
    pub fn find(&self, id: u32) -> Option<&ObserveGame> {
        self.games.iter().find(|g| g.id == id)
    }

    /// The change counter.
    #[must_use]
    pub const fn generation(&self) -> u64 {
        self.generation
    }
}

/// The list category of `game`.
#[must_use]
pub fn ui_category(game: &ObserveGame) -> u32 {
    let event = u32::from(game.event);
    match game.category {
        0 if (1..=24).contains(&event) => 0,
        0 => event.saturating_add(10).min(12),
        1 => 7,
        2 => 3,
        3 => 4,
        4 => 5,
        5 => 8,
        6 => 9,
        7 => 6,
        8 => 2,
        9 => 1,
        _ => 13,
    }
}

/// The event's name id, or the "no string" id ([`crate::ui_strings::NO_STRING`]).
#[must_use]
pub fn event_name_id(event: u32) -> u32 {
    let no_text = crate::ui_strings::NO_STRING;
    let at = |table: &[u32], i: u32| {
        usize::try_from(i)
            .ok()
            .and_then(|i| table.get(i).copied())
            .unwrap_or(no_text)
    };
    match event {
        1..=24 => at(&EVENT_NAMES, event.saturating_sub(1)),
        100..=102 => at(&EVENT_NAMES_100, event.saturating_sub(100)),
        _ => no_text,
    }
}

/// A category's heading for `game`.
#[must_use]
pub fn category_name(category: u32, game: &ObserveGame) -> Option<Vec<u16>> {
    if category == 0 {
        return coded(CATEGORY_NAMES[0], &[]);
    }
    if (10..13).contains(&category) {
        let event = u32::from(game.event);
        let id = event_name_id(event);
        return if id == crate::ui_strings::NO_STRING {
            coded(EVENT_NUMBER, &[(1, Arg::Num(event))])
        } else {
            coded(id, &[])
        };
    }
    let name = CATEGORY_NAMES.get(usize::from(game.category))?;
    coded(*name, &[])
}

/// The game's event name.
#[must_use]
pub fn event_name(game: &ObserveGame) -> Option<Vec<u16>> {
    coded(event_name_id(u32::from(game.event)), &[])
}

/// The game's name: the two teams, or the one against [`NO_OPPONENT`].
#[must_use]
pub fn game_name(game: &ObserveGame) -> Option<Vec<u16>> {
    match game.teams.as_slice() {
        [one] => {
            let none = coded(NO_OPPONENT, &[])?;
            coded(VERSUS, &[(10, Arg::Coded(one)), (11, Arg::Coded(&none))])
        }
        [one, two] => coded(VERSUS, &[(10, Arg::Coded(one)), (11, Arg::Coded(two))]),
        _ => coded(NO_GAME_NAME, &[]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An unnamed event is the "no string" id,
    /// and its category heading falls back to the encoding `(0xa6e, 1 event)`.
    #[test]
    fn an_unnamed_event_is_no_string() {
        let no_text = crate::ui_strings::NO_STRING;
        assert_eq!(event_name_id(0), no_text);
        assert_eq!(event_name_id(25), no_text);
        assert_eq!(event_name_id(1), EVENT_NAMES[0]);
        assert_eq!(event_name_id(24), EVENT_NAMES[23]);
        assert_eq!(event_name_id(99), no_text);
        assert_eq!(event_name_id(100), EVENT_NAMES_100[0]);
        assert_eq!(event_name_id(102), EVENT_NAMES_100[2]);
        assert_eq!(event_name_id(103), no_text);
        assert_eq!(
            category_name(10, &game(10, 25)),
            coded(EVENT_NUMBER, &[(1, Arg::Num(25))])
        );
        assert_eq!(category_name(10, &game(10, 1)), coded(EVENT_NAMES[0], &[]));
    }

    fn game(category: u8, event: u8) -> ObserveGame {
        ObserveGame {
            id: 1,
            mission: 0,
            sort: 0,
            category,
            event,
            teams: Vec::new(),
            tabards: Vec::new(),
            colours: Vec::new(),
        }
    }

    /// Team text colours: ids 1–7 from the table, past 7 reads 7, 0 none.
    #[test]
    fn team_text_colours_clamp_to_the_last() {
        assert_eq!(team_text_colour(0), None);
        assert_eq!(team_text_colour(1), Some(0xff99_ccff));
        assert_eq!(team_text_colour(7), Some(0xffcc_cccc));
        assert_eq!(team_text_colour(200), Some(0xffcc_cccc));
    }

    /// Team fill colours: the same clamp over its own table (blue first).
    #[test]
    fn team_colours_clamp_to_the_last() {
        assert_eq!(team_colour(0), None);
        assert_eq!(team_colour(1), Some(0xff00_00ff));
        assert_eq!(team_colour(2), Some(0xffff_0000));
        assert_eq!(team_colour(9), Some(0xff60_6060));
    }

    /// Two teams: their names in their colours (0 → `0xfff0f0f0`); one:
    /// `0x342` second; none or three: nothing.
    #[test]
    fn the_card_names_its_teams_by_count() {
        let blue = coded(EVENT_NAMES[0], &[]).expect("coded");
        let red = coded(EVENT_NAMES[1], &[]).expect("coded");
        let mut g = game(0, 0);
        assert_eq!(card_teams(&g), None);
        g.teams = vec![blue.clone()];
        g.colours = vec![2];
        let [one, two] = card_teams(&g).expect("one team");
        assert_eq!((one.name, one.colour), (blue.clone(), 0xffff_9999));
        assert_eq!(two.name, coded(NO_OPPONENT, &[]).expect("coded"));
        assert_eq!(two.colour, CARD_TEXT_COLOUR);
        g.teams.push(red.clone());
        g.colours.push(0);
        let [_, two] = card_teams(&g).expect("two teams");
        assert_eq!((two.name, two.colour), (red.clone(), CARD_TEXT_COLOUR));
        g.teams.push(red);
        assert_eq!(card_teams(&g), None);
    }

    /// A team name as the server sends it, with no terminator, reads as a text
    /// of its own on the card. **Fails if** the card takes it unterminated: the
    /// list shows the name, the card nothing.
    #[test]
    fn a_name_off_the_wire_reads_on_the_card() {
        use crate::guild_window::seal;
        let name = vec![0x108, 0x107, 0x41, 0x1];
        assert!(seal(name.clone()).is_none(), "unterminated");
        let mut g = game(0, 0);
        g.teams = vec![name.clone(), name];
        g.colours = vec![1, 2];
        for team in card_teams(&g).expect("two teams") {
            assert!(seal(team.name).is_some());
        }
    }

    /// The card's time: `0x33d` around `0x663 {n, unit}` of the minutes · 60.
    #[test]
    fn the_card_time_nests_the_elapsed_text() {
        use crate::guild_window::{ELAPSED, ELAPSED_UNITS};
        let elapsed = coded(
            ELAPSED,
            &[(1, Arg::Num(5)), (10, Arg::Table(ELAPSED_UNITS[1]))],
        )
        .expect("coded");
        assert_eq!(
            card_time(5),
            coded(CARD_TIME, &[(10, Arg::Coded(&elapsed))])
        );
        let hours = coded(
            ELAPSED,
            &[(1, Arg::Num(2)), (10, Arg::Table(ELAPSED_UNITS[2]))],
        )
        .expect("coded");
        assert_eq!(
            card_time(150),
            coded(CARD_TIME, &[(10, Arg::Coded(&hours))])
        );
    }

    /// The card's clock: nothing under a minute; then the whole minutes, the stamp moved to now
    /// (the remainder dropped).
    #[test]
    fn the_card_clock_counts_whole_minutes_from_its_stamp() {
        let mut c = CardClock::new(10, 1_000);
        assert!(!c.tick(30_999));
        assert!(!c.tick(60_999));
        assert!(c.tick(61_000));
        assert_eq!(c.minutes(), 11);
        assert!(!c.tick(120_999), "the stamp moved to 61 000");
        assert!(c.tick(61_000 + 150_000));
        assert_eq!(c.minutes(), 13);
    }

    /// One team: its tabard and the default `{7, none}`; two: both; none
    /// or three: nothing is set.
    #[test]
    fn the_card_tells_its_tabards_by_team_count() {
        let caped = TeamTabard {
            colour: 2,
            tabard: Some(crate::tabard::TeamTabard::from_observe_team(
                &[2, 2, 1, 1, 1, 1, 1],
                1,
                0,
            ))
            .and_then(|t| t.tabard),
        };
        let plain = TeamTabard {
            colour: 3,
            tabard: None,
        };
        let mut g = game(0, 0);
        assert_eq!(card_tabards(&g), None);
        g.tabards = vec![caped];
        let default = TeamTabard {
            colour: crate::tabard::DEFAULT_TEAM_COLOUR,
            tabard: None,
        };
        assert_eq!(card_tabards(&g), Some([caped, default]));
        g.tabards = vec![caped, plain];
        assert_eq!(card_tabards(&g), Some([caped, plain]));
        g.tabards = vec![caped, plain, plain];
        assert_eq!(card_tabards(&g), None);
    }

    #[test]
    fn categories_follow_the_map() {
        assert_eq!(ui_category(&game(0, 5)), 0);
        assert_eq!(ui_category(&game(0, 0)), 10);
        assert_eq!(ui_category(&game(0, 100)), 12);
        assert_eq!(ui_category(&game(9, 0)), 1);
        assert_eq!(ui_category(&game(42, 0)), 13);
    }

    #[test]
    fn observing_follows_map_data_and_exits_to_the_last_unobserved() {
        let mut m = ObserverMode::default();
        assert!(!m.is_observer());
        assert_eq!(m.exit(), None);
        m.on_map_data(248, 0);
        assert!(!m.is_observer());
        m.on_map_data(449, 1);
        assert!(m.is_observer());
        let exit = m.exit().expect("an unobserved mission");
        assert_eq!(exit.mission, 248);
        assert_eq!(exit.territory, TERRITORY_CURRENT);
        assert_eq!(exit.language, u32::MAX);
        assert_eq!(exit.district, 0);
        m.on_map_data(leave::NO_MISSION, 0);
        assert_eq!(m.exit(), None);
    }

    #[test]
    fn the_icon_follows_the_event_then_the_zone() {
        let mut g = game(0, 1);
        assert_eq!(icon_cell(&g, None), Some(22));
        g.event = 14;
        assert_eq!(icon_cell(&g, None), Some(28));
        g.event = 15;
        assert_eq!(icon_cell(&g, None), None, "no row");
        g.event = 0;
        assert_eq!(icon_cell(&g, Some((3, 0))), Some(ICON_KIND_3));
        assert_eq!(icon_cell(&g, Some((16, 9))), Some(ICON_KIND_16));
        assert_eq!(icon_cell(&g, Some((6, 0))), None, "chronology 0");
        assert_eq!(icon_cell(&g, Some((6, 6))), Some(ICON_EARLY));
        assert_eq!(icon_cell(&g, Some((6, 7))), Some(ICON_LATE));
        g.mission = 0x4b;
        assert_eq!(icon_cell(&g, Some((6, 0))), Some(ICON_MISSION_4B));
    }

    #[test]
    fn the_query_is_throttled() {
        let mut t = ObserveTable::default();
        assert!(t.query(1000));
        assert!(!t.query(15_999));
        assert!(t.query(16_000));
    }
}
