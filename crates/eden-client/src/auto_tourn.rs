//! The auto-tournament catalog and a viewed
//! tournament's standings, as the client's Tournament Information window
//! reads them.
//!
//! **How the window opens**: the Tournament NPC's "View Tournaments" answer is
//! `StoC 131 InteractUi` kind 1 `{agent}`. The window (the same one the status
//! notification and the battle guide open) is titled with the agent's coded
//! name (else text [`text::TITLE`]) and lists the tournaments; a pick shows the
//! parties and asks for them (`CtoS 150 {tournament, group, the group's stored
//! byte}`), again on a 5 s timer.
//!
//! **The fields**:
//! - A tournament (`369`/`372`, [`TournEntry::values`]): `values[0]` the type
//!   (0 players, 1 guilds), `values[1]` the name, `values[4]` the start,
//!   `values[9..=11]` the round, the round kind and the rounds, `values[14]`,
//!   `values[15]` the group size range, `values[17]` the qualifier points,
//!   `values[19]`, `values[18]` the cost and its ticket, `values[21]` the state
//!   (0 `0xe9d5` "Registration begins at %time(values[4])% on
//!   %date(values[4])%. Tournament begins at %time(values[5])%.", 1 `0xe9d6`
//!   "Registration ends at %time(values[6])% on %date(values[6])%.", 2 / 3
//!   `0x11f26` in progress, 4 `0x11f27` intermission, 5 `0xe9e7` ended),
//!   `values[2]` the rules' template. The coded description: a players'
//!   tournament (`values[0] == 0`) fills it with `0x12c47`, `0x12c49`,
//!   `0x12c4b`; a guilds' one by the month of `values[5]`
//!   ([`text::MONTH_MAPS`]: one as `%str1%`, `0x157f9` "%1, %2, %3" over the
//!   next three as `%str2%`, the last as `%str3%`: the maps of the month). The
//!   detail lines: qualifier `0xf7dc {num1}`, cost `0x1113a {num1, str1 = the
//!   ticket name}`, size `0xe9d0` (players) / `0xf134` (guilds) `{num1, num2}`,
//!   status `0xf401 {str1}` over `0x11f26` in progress / `0x11f27` intermission
//!   `{str1 = the coded round}` or `0xe9e7` ended; the coded round by the round
//!   kind, `{num1 round, num2 rounds}`; the standings' heading `0x11f21 {str1 =
//!   the round}` (states 2..4), else `0xe9d2` (state 1) / `0xe9d4`; the Guild
//!   column's head `0xe9c9` for type 1, else `0xe9ca` "Player". The coded name:
//!   the encoding `(0xf13c, 10, values[1], 11, the short date of values[4]
//!   seconds since 2001)`. The party list mode: state 1 → 0; else 0 rounds → 1;
//!   else round <= rounds → 3, else 2.
//! - A party (`376`, [`TournParty::values`]): for a party of list mode 1, wins
//!   `values[10] + values[7]`, losses `values[8]`, draws `values[9]`, points
//!   `values[11]`.`values[12]` (as `%03u`); any other mode, `values[4] +
//!   values[1]`, `values[2]`, `values[3]`, `values[5]`.`values[6]`; the status
//!   `values[16]` through [`text::STATUS`]; the rank, its place in its group
//!   (`377` numbers them from 1); the guild's rank `values[13]` (`0xf13d
//!   {num}`, 0 → `0xfd69` "N/A"); its opponent `values[0]` (`-1` past
//!   `0xfffe`): two parties naming each other are listed together, in one
//!   bracket.
//!
//! Each time is in seconds since 2001, shown in the local zone as the time
//! (AM/PM: `crate::player_stats::clock_reading`, template `0x662`, "am" / "pm"
//! `0x660` / `0x661`) and the short date (template `0x65e`, `%num2%` day,
//! `%num3%` month, `%num4%` year: `crate::guild_window::DATE_SHORT`): "6:00 pm
//! on 11/22/2026" ([`TournEntry::details`]' `offset`).
//!
//! Assumed: a party row's mode is its tournament's list mode; an opponent is
//! named by its place (from 1); the name's date (the coded name's short date,
//! `M/D`) is in UTC. **OURS**: the row texts are composed here (the client's
//! own templates `0xa5e` / `0xf13d` / `0xe9d1` / `0xe9cf` give the same
//! shapes), and the group list holds the groups that arrived.

mod waiting;

pub use waiting::{WaitFacts, Waiting};

use std::collections::BTreeMap;

use eden_text::{TERM_FINAL, TERM_INTERMEDIATE, encode_u32};

use crate::chat::line::valid;
use crate::ui_strings::WireText;

/// `369`'s integers after the id.
pub const ENTRY_VALUES: usize = 22;
/// `376`'s integers after the tag.
pub const PARTY_VALUES: usize = 17;

/// The window's client strings.
pub mod text {
    use crate::ui_strings::NO_STRING;

    /// "Tournament Information" (no agent).
    pub const TITLE: u32 = 0xf690;
    /// `" "`: a tournament's name and its date (the coded name).
    pub const NAME: u32 = 0xf13c;
    /// The list's help.
    pub const LIST_HELP: u32 = 0xe97d;
    /// "View".
    pub const VIEW: u32 = 0xe97e;
    /// "Close".
    pub const CLOSE: u32 = 0x28;
    /// "< Back".
    pub const BACK: u32 = 0x1b;
    /// The standings' column heads: "Rank", "Pts.", "W / L / D", "Status".
    pub const RANK: u32 = 0xe9cb;
    /// See [`RANK`].
    pub const POINTS: u32 = 0xe9cd;
    /// See [`RANK`].
    pub const RECORD: u32 = 0xe9cc;
    /// See [`RANK`].
    pub const STATUS_HEAD: u32 = 0xf13a;
    /// A party's status, `values[16] - 1`: Bye, Done, Eliminated, Entering,
    /// Forfeit, Won by forfeit, Playing, Registered, Tied, Lost, `...`, Won,
    /// Unmatched.
    pub const STATUS: [u32; 13] = [
        0xf140, 0xf141, 0xf142, 0xf143, 0xf691, 0xf696, 0xf144, 0xf145, 0xf693, 0xf692, NO_STRING,
        0xf695, 0xf70f,
    ];
    /// Any other status value.
    pub const STATUS_OTHER: u32 = NO_STRING;
    /// The Guild column's head ("Guild", type 1); [`PLAYER_HEAD`] else.
    pub const GUILD_HEAD: u32 = 0xe9c9;
    /// "Player".
    pub const PLAYER_HEAD: u32 = 0xe9ca;
    /// "Group #%num1%".
    pub const GROUP: u32 = 0xf653;
    /// "Current Standings - %str1%".
    pub const HEADING_ROUND: u32 = 0x11f21;
    /// "Registrants" (state 1).
    pub const HEADING_REGISTRANTS: u32 = 0xe9d2;
    /// "Final Standings".
    pub const HEADING_FINAL: u32 = 0xe9d4;
    /// The round names by kind: "Swiss round %num1%/%num2%", "Playoffs
    /// round %num1%", Quarterfinals, Semifinals, Finals.
    pub const ROUNDS: [u32; 5] = [0x11f20, 0x11f1b, 0x11f1c, 0x11f1d, 0x11f19];
    /// "Qualifier Points: %num1% …".
    pub const QUALIFIER: u32 = 0xf7dc;
    /// "Registration Cost: %num1% %str1% required."
    pub const COST: u32 = 0x1113a;
    /// "Tournament Size: %num1% - %num2% players per group." (type 0).
    pub const SIZE_PLAYERS: u32 = 0xe9d0;
    /// The same, guilds.
    pub const SIZE_GUILDS: u32 = 0xf134;
    /// "Tournament Status: %str1%".
    pub const STATUS_LINE: u32 = 0xf401;
    /// "In progress (%str1%)."
    pub const IN_PROGRESS: u32 = 0x11f26;
    /// "Intermission (%str1%)."
    pub const INTERMISSION: u32 = 0x11f27;
    /// "Tournament has ended."
    pub const ENDED: u32 = 0xe9e7;
    /// "Registration begins at …".
    pub const REG_BEGINS: u32 = 0xe9d5;
    /// "Registration ends at …".
    pub const REG_ENDS: u32 = 0xe9d6;
    /// A players' tournament's rules' three parts.
    pub const PLAYER_RULES: [u32; 3] = [0x12c47, 0x12c49, 0x12c4b];
    /// "%str1%, %str2%, %str3%": the month's middle maps.
    pub const MAP_LIST: u32 = 0x157f9;
    /// A guilds' tournament's rules by month − 1: the part before the map
    /// list, the list's three maps ([`MAP_LIST`]), the part after it.
    pub const MONTH_MAPS: [[u32; 5]; 12] = [
        [0xa0c8, 0x9b34, 0x29c8, 0x29c2, 0x29aa],
        [0x9b3a, 0x5644, 0x5638, 0x563e, 0x29c8],
        [0x29a4, 0x29aa, 0xa25c, 0x9b34, 0x29c2],
        [0x29ce, 0xa25c, 0x563e, 0x5644, 0x9b3a],
        [0x9b3a, 0x563e, 0x5638, 0x29c2, 0x29aa],
        [0x5632, 0x5644, 0x29c2, 0x563e, 0x9b34],
        [0x29a4, 0x563e, 0x9b34, 0xa25c, 0x9b3a],
        [0x29ce, 0x29c2, 0x5638, 0x29aa, 0xa0c8],
        [0xa25c, 0x29c8, 0xa0c8, 0x5632, 0x9b34],
        [0x5638, 0x9b34, 0x5644, 0x29ce, 0xa25c],
        [0xa0c8, 0x563e, 0x29b6, 0x5638, 0x5644],
        [0x29a4, 0x29c8, 0x29c2, 0x29aa, 0x9b34],
    ];
}

/// The client's ticket name string ids, one per ticket type.
const TICKETS: [u32; 32] = [
    0xe6ff,
    0x0001_26f2,
    0x0001_3fe4,
    0x0001_3fe5,
    0x0001_3fe6,
    0x0001_3fe7,
    0x0001_3fe8,
    0x0001_3fe9,
    0x0001_3fea,
    0x0001_3feb,
    0x0001_3fec,
    0x0001_3fed,
    0x0001_3fee,
    0x0001_3fef,
    0x0001_3ff0,
    0x0001_3ff1,
    0x0001_3ff2,
    0x0001_3ff3,
    0x0001_3ff4,
    0x0001_3ff5,
    0x0001_3ff6,
    0x0001_3ff7,
    0x0001_3ff8,
    0x0001_3ff9,
    0x0001_3ffa,
    0x0001_3ffb,
    0x0001_3ffc,
    0x0001_3ffd,
    0x0001_3ffe,
    0x0001_3fff,
    0x0001_4000,
    0x0001_4001,
];

thread_local! {
    /// A test's made-up ticket names ([`use_test_tickets`]), this thread only.
    static TEST_TICKETS: std::cell::Cell<Option<&'static [u32]>> =
        const { std::cell::Cell::new(None) };
}

/// The ticket name string ids, by ticket type: this thread's test ids, else
/// the client's.
#[must_use]
pub fn tickets() -> &'static [u32] {
    TEST_TICKETS.get().unwrap_or(&TICKETS)
}

/// Makes made-up ticket names this thread's: for tests (here and in other
/// crates), which read no exe. Not the client's ids: `0x7000 + type`, four
/// types.
#[doc(hidden)]
pub fn use_test_tickets() {
    static MADE_UP: [u32; 4] = [0x7000, 0x7001, 0x7002, 0x7003];
    TEST_TICKETS.set(Some(&MADE_UP));
}

/// `%num1%` / `%str1%`.. in a coded string.
const NUM1: u16 = 0x101;
/// `%str1%` as a literal.
const STR1_LITERAL: u16 = 0x107;

/// A coded string of `id`, its numbers and an optional nested `%str1%`.
fn coded(id: u32, nums: &[u32], str1: Option<&[u16]>) -> Option<WireText> {
    let nested: Vec<&[u16]> = str1.into_iter().collect();
    coded_strs(id, nums, &nested)
}

/// A coded string of `id`, its numbers (`%num1%`..`%num4%`) and nested
/// `%str1%`.. segments.
fn coded_strs(id: u32, nums: &[u32], strs: &[&[u16]]) -> Option<WireText> {
    let mut units = encode_u32(id);
    for (marker, &n) in (NUM1..).take(4).zip(nums) {
        units.push(marker);
        units.extend(encode_u32(n));
    }
    for (marker, inner) in (eden_text::PARAM_SEGMENT_FIRST..).zip(strs) {
        units.push(marker);
        units.extend_from_slice(inner);
        units.push(TERM_INTERMEDIATE);
    }
    units.push(TERM_FINAL);
    valid(&units).then(|| WireText::from_wire(units))
}

/// A literal as a nested segment's units (the encoding `(8, 7, text)`).
fn literal_units(text: &str) -> Option<Vec<u16>> {
    let mut units = encode_u32(crate::agent_text::names::LITERAL_TEMPLATE);
    units.push(STR1_LITERAL);
    units.extend(text.encode_utf16());
    units.extend([TERM_INTERMEDIATE, TERM_FINAL]);
    valid(&units).then(|| inner(units))
}

/// `id` alone as a nested segment's units.
fn id_units(id: u32) -> Option<Vec<u16>> {
    coded(id, &[], None).map(|w| inner(w.units().to_vec()))
}

/// `FILETIME` ticks from 1601-01-01 to 2001-01-01.
const TICKS_2001: u64 = 126_227_808_000_000_000;

/// `seconds` since 2001 (UTC) moved `offset` seconds east.
fn local_seconds(seconds: u32, offset: i64) -> i64 {
    i64::from(seconds).saturating_add(offset)
}

/// The time with AM/PM as a nested segment: `0x662` "%str1%:%str2% %str3%" with
/// the hour, the minute and "am" / "pm", in the zone `offset` seconds east of
/// UTC.
fn time_units(seconds: u32, offset: i64) -> Option<Vec<u16>> {
    use crate::player_stats::{TimeFlags, clock_reading, text as clock};
    let local = u64::try_from(local_seconds(seconds, offset)).ok()?;
    let ticks = TICKS_2001.checked_add(local.checked_mul(10_000_000)?)?;
    let r = clock_reading(ticks, TimeFlags(TimeFlags::AM_PM));
    let parts = [
        literal_units(&r.hour)?,
        literal_units(&r.minute)?,
        id_units(r.am_pm?)?,
    ];
    let strs: Vec<&[u16]> = parts.iter().map(Vec::as_slice).collect();
    let [template, _] = clock::CLOCK_TEMPLATES;
    coded_strs(template, &[], &strs).map(|w| inner(w.units().to_vec()))
}

/// The short date as a nested segment: `0x65e` with the day, month and year
/// (`%num2%`..`%num4%`), in the zone `offset` seconds east of UTC.
fn date_units(seconds: u32, offset: i64) -> Option<Vec<u16>> {
    let local = u32::try_from(local_seconds(seconds, offset)).ok()?;
    let (year, month, day) = ymd(local);
    coded(
        crate::guild_window::DATE_SHORT,
        &[0, day, month, year],
        None,
    )
    .map(|w| inner(w.units().to_vec()))
}

/// `units` without its final terminator (a nested segment).
fn inner(units: Vec<u16>) -> Vec<u16> {
    let mut units = units;
    if units.last() == Some(&TERM_FINAL) {
        units.pop();
    }
    units
}

/// One tournament (`369`/`372`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TournEntry {
    /// The tournament id.
    pub id: u32,
    /// The other 22 words, wire order.
    pub values: [u32; ENTRY_VALUES],
}

impl TournEntry {
    /// The name's string id.
    #[must_use]
    pub const fn name_id(&self) -> u32 {
        self.values[1]
    }

    /// The start, seconds UTC.
    #[must_use]
    pub const fn start(&self) -> u32 {
        self.values[4]
    }

    /// The state.
    #[must_use]
    pub const fn state(&self) -> u32 {
        self.values[21]
    }

    /// What registering costs, in tickets of type [`Self::ticket`].
    #[must_use]
    pub const fn cost(&self) -> u32 {
        self.values[19]
    }

    /// The ticket type of the cost.
    #[must_use]
    pub const fn ticket(&self) -> u32 {
        self.values[18]
    }

    /// The qualifier points a party needs.
    #[must_use]
    pub const fn qualifier(&self) -> u32 {
        self.values[17]
    }

    /// Guilds (1) or players (0).
    #[must_use]
    pub const fn kind(&self) -> u32 {
        self.values[0]
    }

    /// The coded round's units (unterminated), `None` past
    /// the table.
    fn round_units(&self) -> Option<Vec<u16>> {
        let id = *text::ROUNDS.get(usize::try_from(self.values[10]).ok()?)?;
        let w = coded(id, &[self.values[9], self.values[11]], None)?;
        Some(inner(w.units().to_vec()))
    }

    /// The standings' heading.
    #[must_use]
    pub fn heading(&self) -> Option<WireText> {
        match self.state() {
            2..=4 => coded(text::HEADING_ROUND, &[], Some(&self.round_units()?)),
            1 => coded(text::HEADING_REGISTRANTS, &[], None),
            _ => coded(text::HEADING_FINAL, &[], None),
        }
    }

    /// The status, by state, as a nested segment's units; times in the zone
    /// `offset` seconds east of UTC.
    fn status_units(&self, offset: i64) -> Option<Vec<u16>> {
        let v = &self.values;
        let w = match self.state() {
            0 => {
                let parts = [
                    time_units(v[4], offset)?,
                    date_units(v[4], offset)?,
                    time_units(v[5], offset)?,
                ];
                let strs: Vec<&[u16]> = parts.iter().map(Vec::as_slice).collect();
                coded_strs(text::REG_BEGINS, &[], &strs)?
            }
            1 => {
                let parts = [time_units(v[6], offset)?, date_units(v[6], offset)?];
                let strs: Vec<&[u16]> = parts.iter().map(Vec::as_slice).collect();
                coded_strs(text::REG_ENDS, &[], &strs)?
            }
            2 | 3 => coded(text::IN_PROGRESS, &[], Some(&self.round_units()?))?,
            4 => coded(text::INTERMISSION, &[], Some(&self.round_units()?))?,
            _ => coded(text::ENDED, &[], None)?,
        };
        Some(inner(w.units().to_vec()))
    }

    /// The coded description: the rules paragraph.
    #[must_use]
    pub fn rules(&self) -> Option<WireText> {
        let template = self.values[2];
        let parts: Vec<Vec<u16>> = if self.kind() == 0 {
            text::PLAYER_RULES
                .iter()
                .map(|&id| id_units(id))
                .collect::<Option<_>>()?
        } else {
            let (month, _) = month_day(self.values[5]);
            let i = usize::try_from(month.checked_sub(1)?).ok()?;
            let &[before, first, second, third, after] = text::MONTH_MAPS.get(i)?;
            let maps = [id_units(first)?, id_units(second)?, id_units(third)?];
            let strs: Vec<&[u16]> = maps.iter().map(Vec::as_slice).collect();
            let list = inner(coded_strs(text::MAP_LIST, &[], &strs)?.units().to_vec());
            vec![id_units(before)?, list, id_units(after)?]
        };
        let strs: Vec<&[u16]> = parts.iter().map(Vec::as_slice).collect();
        coded_strs(template, &[], &strs)
    }

    /// The detail lines: status, size, qualifier points, cost; the status's
    /// times in the zone `offset` seconds east of UTC.
    #[must_use]
    pub fn details(&self, offset: i64) -> Vec<WireText> {
        let v = &self.values;
        let status = self.status_units(offset);
        let size = if self.kind() == 0 {
            text::SIZE_PLAYERS
        } else {
            text::SIZE_GUILDS
        };
        let ticket = usize::try_from(v[18])
            .ok()
            .and_then(|i| tickets().get(i))
            .and_then(|&t| coded(t, &[], None))
            .map(|w| inner(w.units().to_vec()));
        [
            status.and_then(|s| coded(text::STATUS_LINE, &[], Some(&s))),
            coded(size, &[v[14], v[15]], None),
            coded(text::QUALIFIER, &[v[17]], None),
            ticket.and_then(|t| coded(text::COST, &[v[19]], Some(&t))),
        ]
        .into_iter()
        .flatten()
        .collect()
    }

    /// The party list mode.
    #[must_use]
    pub const fn list_mode(&self) -> u32 {
        let (round, rounds) = (self.values[9], self.values[11]);
        // Registration (state 1) lists the registrants.
        if self.state() == 1 {
            0
        } else if rounds == 0 {
            1
        } else if round <= rounds {
            3
        } else {
            2
        }
    }

    /// Whether the standings offer the sort button:
    /// The list mode is not 0 and `values[13]` ([`Self::group_bound`]) is set.
    #[must_use]
    pub const fn sortable(&self) -> bool {
        self.list_mode() != 0 && self.values[13] != 0
    }

    /// `values[13]`: the groups' bound; a group id is kept only while it is
    /// below it.
    #[must_use]
    pub const fn group_bound(&self) -> u32 {
        self.values[13]
    }

    /// Assumed: the round and the rounds.
    #[must_use]
    pub const fn round(&self) -> (u32, u32) {
        (self.values[9], self.values[11])
    }

    /// Its coded name, the encoding `(0xf13c, 10, name, 11, date)`; `None` when
    /// it does not validate.
    #[must_use]
    pub fn coded_name(&self) -> Option<WireText> {
        let (month, day) = month_day(self.start());
        let date: Vec<u16> = format!("{month}/{day}").encode_utf16().collect();
        let name = crate::agent_text::names::hero_name(self.name_id())?;
        let date = literal(&date)?;
        crate::agent_text::names::naming_two(text::NAME, &name, &date)
    }
}

/// The encoding `(8, 7, text)`: a literal as a coded string.
fn literal(text: &[u16]) -> Option<WireText> {
    /// `%str1%`, a literal.
    const STR1_LITERAL: u16 = 0x107;
    let mut units = encode_u32(crate::agent_text::names::LITERAL_TEMPLATE);
    units.push(STR1_LITERAL);
    units.extend_from_slice(text);
    units.extend([TERM_INTERMEDIATE, TERM_FINAL]);
    valid(&units).then(|| WireText::from_wire(units))
}

/// The month and day (UTC) of `seconds`.
#[must_use]
pub fn month_day(seconds: u32) -> (u32, u32) {
    let (_, month, day) = ymd(seconds);
    (month, day)
}

/// The year, month and day (UTC) of `seconds`.
#[must_use]
#[allow(
    clippy::arithmetic_side_effects,
    clippy::integer_division,
    reason = "Hinnant's days-to-civil: exact integer arithmetic on bounded inputs (a u32 of seconds)"
)]
pub fn ymd(seconds: u32) -> (u32, u32, u32) {
    // Days, then the civil date (Howard Hinnant's
    // days-to-civil, shifted to 0000-03-01).
    let days = i64::from(seconds / 86_400) + 11_323 + 719_468;
    let era = days.div_euclid(146_097);
    let doe = days - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    (
        u32::try_from(year).unwrap_or(2001),
        u32::try_from(month).unwrap_or(1),
        u32::try_from(day).unwrap_or(1),
    )
}

/// One party (`376`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TournParty {
    /// The first word.
    pub party: u16,
    /// The guild's name (plain units, 32 kept).
    pub name: Vec<u16>,
    /// Its tag (5 kept).
    pub tag: Vec<u16>,
    /// The 17 words, wire order.
    pub values: [u32; PARTY_VALUES],
}

/// One standings row, as the party frame shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StandingRow {
    /// Its place in the group, from 1.
    pub rank: u32,
    /// "Name \[TAG\] (#n)" (or "(N/A)").
    pub guild: String,
    /// Match points, "int.%03u".
    pub points: String,
    /// "W / L / D".
    pub record: String,
    /// The status' string id ([`text::STATUS`]).
    pub status: u32,
    /// Its place in a bracket of two.
    pub bracket: Bracket,
}

/// A row's place in its pair's bracket.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bracket {
    /// Not paired.
    None,
    /// The pair's first row.
    First,
    /// Its second.
    Second,
}

impl TournParty {
    /// Its row in a tournament of list mode `mode`, at place `rank`.
    #[must_use]
    pub fn row(&self, mode: u32, rank: u32) -> StandingRow {
        let v = &self.values;
        let (wins, losses, draws, whole, part) = if mode == 1 {
            (v[10].saturating_add(v[7]), v[8], v[9], v[11], v[12])
        } else {
            (v[4].saturating_add(v[1]), v[2], v[3], v[5], v[6])
        };
        let name = String::from_utf16_lossy(&self.name);
        let tag = String::from_utf16_lossy(&self.tag);
        let tagged = if tag.is_empty() {
            name
        } else {
            format!("{name} [{tag}]")
        };
        let guild = if v[13] == 0 {
            format!("{tagged} (N/A)")
        } else {
            format!("{tagged} (#{})", v[13])
        };
        let status = v[16]
            .checked_sub(1)
            .and_then(|i| text::STATUS.get(usize::try_from(i).ok()?))
            .copied()
            .unwrap_or(text::STATUS_OTHER);
        StandingRow {
            rank,
            guild,
            points: format!("{whole}.{:03}", part % 1000),
            record: format!("{wins} / {losses} / {draws}"),
            status,
            bracket: Bracket::None,
        }
    }
}

/// One message of the catalog or a viewed tournament's parties.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TournUpdate {
    /// `369` / `372`.
    Entry(TournEntry),
    /// `370`.
    Remove(u32),
    /// `371`: its groups freed.
    Reset(u32),
    /// `373` / `375` (`update`): the player's party takes part.
    TakesPart {
        /// The tournament.
        id: u32,
        /// The group it plays in (0: none).
        group: u16,
        /// `375`: only a known participation changes.
        update: bool,
        /// How far the party is in it.
        state: u8,
        /// The name of the other side, for the waiting clock.
        name: Vec<u16>,
    },
    /// `374`: it no longer does.
    LeavesOff {
        /// The tournament.
        id: u32,
        /// The group it leaves (0: any).
        group: u16,
    },
    /// `376`: a party, pending the next finalize.
    Party(TournParty),
    /// `377`: the pending parties become group `group` of `id`; `value` is
    /// sent back with the next request for it.
    Finalize {
        /// The tournament.
        id: u32,
        /// The group.
        group: u16,
        /// The stored byte.
        value: u8,
    },
}

/// The catalog and the groups that arrived (the client's tournament table).
#[derive(Clone, Debug, Default)]
pub struct TournBook {
    catalog: BTreeMap<u32, TournEntry>,
    pending: Vec<TournParty>,
    groups: BTreeMap<(u32, u16), (Vec<TournParty>, u8)>,
    /// The player's party, by tournament.
    taking_part: BTreeMap<u32, Participation>,
    /// Goes on with each message.
    revision: u32,
    /// The caller's clock, ms.
    now_ms: u64,
    /// When each tournament's record arrived, on that clock.
    heard: BTreeMap<u32, u64>,
}

/// The player's party in a tournament.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Participation {
    /// The group it plays in (0: none).
    group: u16,
    state: u8,
    name: Vec<u16>,
}

impl TournBook {
    /// The caller's clock, before what happens at `now_ms`.
    pub const fn set_now(&mut self, now_ms: u64) {
        self.now_ms = now_ms;
    }

    /// Applies one message; `true` when what the window shows may change.
    pub fn apply(&mut self, update: TournUpdate) -> bool {
        self.revision = self.revision.wrapping_add(1);
        match update {
            TournUpdate::Entry(e) => {
                self.heard.insert(e.id, self.now_ms);
                self.catalog.insert(e.id, e);
            }
            TournUpdate::Remove(id) => {
                self.catalog.remove(&id);
                self.heard.remove(&id);
                self.groups.retain(|&(t, _), _| t != id);
                self.taking_part.remove(&id);
            }
            TournUpdate::TakesPart {
                id,
                group,
                update,
                state,
                name,
            } => {
                if !update || self.taking_part.contains_key(&id) {
                    self.taking_part
                        .insert(id, Participation { group, state, name });
                }
                return false;
            }
            TournUpdate::LeavesOff { id, group } => {
                if group == 0 || self.taking_part.get(&id).is_some_and(|p| p.group == group) {
                    self.taking_part.remove(&id);
                }
                return false;
            }
            TournUpdate::Reset(id) => self.groups.retain(|&(t, _), _| t != id),
            TournUpdate::Party(p) => {
                self.pending.push(p);
                return false;
            }
            TournUpdate::Finalize { id, group, value } => {
                let parties = std::mem::take(&mut self.pending);
                self.groups.insert((id, group), (parties, value));
            }
        }
        true
    }

    /// The tournaments, by id.
    pub fn tournaments(&self) -> impl Iterator<Item = &TournEntry> {
        self.catalog.values()
    }

    /// Tournament `id`.
    #[must_use]
    pub fn tournament(&self, id: u32) -> Option<&TournEntry> {
        self.catalog.get(&id)
    }

    /// The player's party is registered for tournament `id`.
    #[must_use]
    pub fn takes_part(&self, id: u32) -> bool {
        self.taking_part.get(&id).is_some_and(|p| p.group != 0)
    }

    /// A map load: the server says again where the party takes part.
    pub fn forget_participation(&mut self) {
        self.taking_part.clear();
        self.revision = self.revision.wrapping_add(1);
    }

    /// Another number after each message, for a view that follows the book.
    #[must_use]
    pub const fn revision(&self) -> u32 {
        self.revision
    }

    /// The groups of `id` that arrived.
    pub fn groups_of(&self, id: u32) -> impl Iterator<Item = u16> + '_ {
        self.groups
            .keys()
            .filter(move |(t, _)| *t == id)
            .map(|&(_, g)| g)
    }

    /// The `CtoS 150` byte for `(id, group)`: the one `377` stored, 0 before.
    #[must_use]
    pub fn request_byte(&self, id: u32, group: u16) -> u8 {
        self.groups.get(&(id, group)).map_or(0, |(_, v)| *v)
    }

    /// Group `group` of `id`'s rows, ranked in arrival order. Sorted by
    /// pairing, two parties naming each other as opponents (by place) are
    /// listed together in one bracket, at the first one's place, the unpaired
    /// after them; `by_rank` keeps the arrival order, unpaired.
    #[must_use]
    pub fn standings(&self, id: u32, group: u16, by_rank: bool) -> Vec<StandingRow> {
        let mode = self.catalog.get(&id).map_or(0, TournEntry::list_mode);
        let Some((parties, _)) = self.groups.get(&(id, group)) else {
            return Vec::new();
        };
        let rows: Vec<StandingRow> = (1u32..)
            .zip(parties)
            .map(|(rank, p)| p.row(mode, rank))
            .collect();
        if by_rank {
            return rows;
        }
        let opponent = |i: usize| -> Option<usize> {
            let o = parties.get(i)?.values[0];
            let o = usize::try_from(o).ok()?.checked_sub(1)?;
            (o != i && o < parties.len()).then_some(o)
        };
        let mut used = vec![false; rows.len()];
        let is_used = |used: &[bool], k: usize| used.get(k).copied().unwrap_or(true);
        let mut out = Vec::with_capacity(rows.len());
        for i in 0..rows.len() {
            if is_used(&used, i) {
                continue;
            }
            if let Some(o) = opponent(i).filter(|&o| !is_used(&used, o) && opponent(o) == Some(i)) {
                for k in [i, o] {
                    if let Some(u) = used.get_mut(k) {
                        *u = true;
                    }
                }
                for (j, b) in [(i, Bracket::First), (o, Bracket::Second)] {
                    if let Some(r) = rows.get(j) {
                        out.push(StandingRow {
                            bracket: b,
                            ..r.clone()
                        });
                    }
                }
            }
        }
        for (r, &u) in rows.iter().zip(&used) {
            if !u {
                out.push(r.clone());
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn party(name: &str, tag: &str, values: [u32; PARTY_VALUES]) -> TournParty {
        TournParty {
            party: 1,
            name: name.encode_utf16().collect(),
            tag: tag.encode_utf16().collect(),
            values,
        }
    }

    /// The rows read their words by mode, the status through the table, the
    /// rank in arrival order; a finalize takes the pending parties; the date is
    /// the start's.
    #[test]
    #[allow(
        clippy::too_many_lines,
        clippy::many_single_char_names,
        reason = "one scenario, in order; a/b are the two parties"
    )]
    fn a_finalized_group_reads_as_the_client_reads_it() {
        super::use_test_tickets();
        let mut book = TournBook::default();
        let mut values = [0; ENTRY_VALUES];
        values[1] = 0x1234;
        values[4] = 659_145_600; // 2021-11-21 00:00 UTC.
        values[9] = 5;
        values[11] = 5;
        book.apply(TournUpdate::Entry(TournEntry { id: 7, values }));
        let e = book.tournament(7).expect("listed");
        assert_eq!(e.list_mode(), 3);
        assert_eq!(month_day(e.start()), (11, 21));
        assert!(e.coded_name().is_some());
        let mut a = [0; PARTY_VALUES];
        a[13] = 6;
        (a[1], a[2], a[3], a[4], a[5], a[6]) = (2, 0, 0, 3, 15, 301);
        a[16] = 12; // Won.
        let mut b = [0; PARTY_VALUES];
        b[0] = 0xffff_ffff;
        (b[1], b[2], b[3], b[5], b[6]) = (3, 2, 0, 9, 563);
        b[16] = 10; // Lost.
        assert!(!book.apply(TournUpdate::Party(party("Guild A", "AA", a))));
        book.apply(TournUpdate::Party(party("Guild B", "", b)));
        book.apply(TournUpdate::Finalize {
            id: 7,
            group: 1,
            value: 4,
        });
        let rows = book.standings(7, 1, false);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].guild, "Guild A [AA] (#6)");
        assert_eq!(
            (rows[0].points.as_str(), rows[0].record.as_str()),
            ("15.301", "5 / 0 / 0")
        );
        assert_eq!(rows[0].status, 0xf695);
        assert_eq!((rows[1].rank, rows[1].guild.as_str()), (2, "Guild B (N/A)"));
        assert_eq!(rows[1].status, 0xf692);
        assert_eq!(book.request_byte(7, 1), 4);
        // Two parties naming each other (by place) share a bracket, ahead
        // of the unpaired.
        let mut c = [0; PARTY_VALUES];
        (c[0], c[16]) = (3, 7);
        let mut d = [0; PARTY_VALUES];
        (d[0], d[16]) = (2, 7);
        let e3 = [0xffff_ffff; PARTY_VALUES];
        book.apply(TournUpdate::Party(party("Guild E", "EE", e3)));
        book.apply(TournUpdate::Party(party("Guild C", "CC", c)));
        book.apply(TournUpdate::Party(party("Guild D", "DD", d)));
        book.apply(TournUpdate::Finalize {
            id: 7,
            group: 2,
            value: 0,
        });
        let order = |by_rank| -> Vec<(u32, Bracket)> {
            book.standings(7, 2, by_rank)
                .iter()
                .map(|r| (r.rank, r.bracket))
                .collect()
        };
        assert_eq!(
            order(false),
            [
                (2, Bracket::First),
                (3, Bracket::Second),
                (1, Bracket::None)
            ]
        );
        // "Sort by rank": the arrival order, no brackets.
        assert_eq!(
            order(true),
            [(1, Bracket::None), (2, Bracket::None), (3, Bracket::None)]
        );
        let mut tv = [0; ENTRY_VALUES];
        (
            tv[0], tv[9], tv[10], tv[11], tv[14], tv[15], tv[17], tv[18], tv[19], tv[21],
        ) = (1, 5, 0, 5, 8, 128, 20, 2, 5, 2);
        let t = TournEntry { id: 3, values: tv };
        assert!(!t.sortable(), "no sort button while the groups' bound is 0");
        assert!(t.heading().is_some());
        assert_eq!(t.details(0).len(), 4, "status, size, qualifier, cost");
        // The rules: a guilds' template over the month's tables (the
        // November row), a players' one over its fixed parts.
        let mut gv = tv;
        (gv[2], gv[5]) = (0xe97d, 659_145_600);
        assert!(TournEntry { id: 4, values: gv }.rules().is_some());
        gv[0] = 0;
        assert!(TournEntry { id: 4, values: gv }.rules().is_some());
        // Before registration: "Registration begins at …".
        let mut pre = tv;
        (pre[21], pre[4], pre[5]) = (0, 659_145_600 + 17 * 3600, 659_145_600 + 18 * 3600);
        let pre = TournEntry { id: 5, values: pre };
        assert_eq!(pre.details(0).len(), 4);
        // The times in the local zone (here an hour east): 17:00 UTC is "6:00
        // pm" (`0x662`, "pm" `0x661`) on `0x65e` {day 21, month 11, year 2021}.
        let six_pm = coded_strs(
            0x662,
            &[],
            &[
                &literal_units("6").expect("6"),
                &literal_units("00").expect("00"),
                &id_units(0x661).expect("pm"),
            ],
        )
        .map(|w| inner(w.units().to_vec()));
        assert_eq!(time_units(659_145_600 + 17 * 3600, 3600), six_pm);
        assert_eq!(ymd(659_145_600), (2021, 11, 21));
        let date = coded(0x65e, &[0, 21, 11, 2021], None).map(|w| inner(w.units().to_vec()));
        assert_eq!(date_units(659_145_600 + 17 * 3600, 3600), date);
        assert_eq!(month_day(659_145_600), (11, 21));
        assert_eq!(book.groups_of(7).collect::<Vec<_>>(), [1, 2]);
    }

    /// Without test names the client's 32 ticket ids stand: types 2 and up
    /// name consecutive strings.
    #[test]
    fn the_client_tickets_stand_without_test_names() {
        let ids = tickets();
        assert_eq!(ids.len(), 32);
        assert_eq!(ids.first(), Some(&0xe6ff));
        for pair in ids.get(2..).unwrap_or(&[]).windows(2) {
            assert_eq!(pair.get(1).copied(), pair.first().map(|id| id + 1));
        }
    }
}
