//! GWToolbox's dailies chat commands (`DailyQuestsWindow.cpp` 704-770 and
//! 1725-1770): `/zm`, `/zb`, `/zc`, `/zv`, `/vanguard`, `/wanted`,
//! `/nicholas` and `/weekly` print their rotation's entry as a local line
//! (`PrintDaily`); `tomorrow` after one prints the next entry and when it
//! starts; `take` or `travel` after a quest with a giver travels for it
//! (`Update` 1825-1837). `/today` (also `/daily`, `/dailies`) and
//! `/tomorrow` run the set of them for this side of the Searing.
//!
//! **Tomorrow** is the entry after the current one, `quest(rollover(now))`,
//! shown with `rollover(now)`, when it becomes available (GWToolbox
//! `6a711d4ca`), not the entry a day ahead with its own end.
//!
//! **OURS**: the names are not wiki links, and a date other than today's is
//! written `MM-DD` (`YYYY-MM-DD` in another year), as the window's dates.
//!
//! Source: transcribed from GWToolbox++ `DailyQuestsWindow.cpp` and
//! `Utils/TextUtils.cpp` (`RelativeTimeW`, `TimeToString`) at `79cf94cf7`.

use super::{Kind, Name, Quest, SECONDS_PER_DAY, civil, data, gift_name};
use crate::eden_text::{EdenText, template};
use crate::ui_strings::Language;

#[cfg(test)]
mod tests;

/// What one command names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rotation {
    /// One rotation (`/zm` ... `/wanted`, `/vanguard`).
    One(Kind),
    /// `/nicholas`: Nicholas Sandford before the Searing, else the Traveler.
    Nicholas,
    /// `/weekly`: the `PvE` then the `PvP` bonus.
    Weekly,
}

/// The word after the command (`argv[1]`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum When {
    /// None, or any other word: the current entry.
    Now,
    /// `tomorrow`: the next entry and its start.
    Tomorrow,
    /// `take` or `travel`: travel for the current quest, where it has a
    /// giver; otherwise the current entry is printed.
    Take,
}

/// A dailies command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DailyCommand {
    /// One rotation's command.
    One(Rotation, When),
    /// `/today`, `/daily`, `/dailies`.
    Today,
    /// `/tomorrow`.
    Tomorrow,
}

/// Command `name` (lowercased) with its words; `None` for any other.
/// The word compares as typed (`wcscmp`).
#[must_use]
pub fn parse(name: &str, args: &[String]) -> Option<DailyCommand> {
    let rotation = match name {
        "zm" => Rotation::One(Kind::ZaishenMission),
        "zb" => Rotation::One(Kind::ZaishenBounty),
        "zc" => Rotation::One(Kind::ZaishenCombat),
        "zv" => Rotation::One(Kind::ZaishenVanquish),
        "vanguard" => Rotation::One(Kind::Vanguard),
        "wanted" => Rotation::One(Kind::Wanted),
        "nicholas" => Rotation::Nicholas,
        "weekly" => Rotation::Weekly,
        "today" | "daily" | "dailies" => return Some(DailyCommand::Today),
        "tomorrow" => return Some(DailyCommand::Tomorrow),
        _ => return None,
    };
    let when = match args.first().map(String::as_str) {
        Some("tomorrow") => When::Tomorrow,
        Some("take" | "travel") => When::Take,
        _ => When::Now,
    };
    Some(DailyCommand::One(rotation, when))
}

/// Whether `take` travels for `kind` (`GetQuestGiverOutpost() !=
/// MapID::None`); otherwise it prints the current entry.
#[must_use]
pub const fn takes(kind: Kind) -> bool {
    kind.giver(true).is_some()
}

/// `rotation`'s rotations, `pre` before the Searing.
fn kinds(rotation: Rotation, pre: bool) -> Vec<Kind> {
    match rotation {
        Rotation::One(k) => vec![k],
        Rotation::Nicholas if pre => vec![Kind::Sandford],
        Rotation::Nicholas => vec![Kind::Nicholas],
        Rotation::Weekly => vec![Kind::WeeklyPve, Kind::WeeklyPvp],
    }
}

/// The rotations `command` answers, in order, each with its word: `/today`
/// re-sends `/vanguard` and `/nicholas` before the Searing, else `/zm`
/// `/zb` `/zc` `/zv` `/wanted` `/nicholas` `/weekly`; `/tomorrow` the same
/// with `tomorrow`, without `/weekly`. A `take` the rotation has no giver
/// for, and Nicholas's, prints the current entry.
#[must_use]
pub fn expand(command: DailyCommand, pre: bool) -> Vec<(Kind, When)> {
    use Rotation::{Nicholas, One, Weekly};
    const PRE: [Rotation; 2] = [One(Kind::Vanguard), Nicholas];
    const POST: [Rotation; 6] = [
        One(Kind::ZaishenMission),
        One(Kind::ZaishenBounty),
        One(Kind::ZaishenCombat),
        One(Kind::ZaishenVanquish),
        One(Kind::Wanted),
        Nicholas,
    ];
    let (rotations, when): (Vec<Rotation>, When) = match command {
        DailyCommand::One(r, w) => (vec![r], w),
        DailyCommand::Today if pre => (PRE.to_vec(), When::Now),
        DailyCommand::Today => (POST.iter().copied().chain([Weekly]).collect(), When::Now),
        DailyCommand::Tomorrow if pre => (PRE.to_vec(), When::Tomorrow),
        DailyCommand::Tomorrow => (POST.to_vec(), When::Tomorrow),
    };
    rotations
        .into_iter()
        .flat_map(|r| kinds(r, pre))
        .map(|k| match when {
            When::Take if !takes(k) => (k, When::Now),
            w => (k, w),
        })
        .collect()
}

/// The entry a command prints at `now`, and from when it is available
/// (`None` for the current one): `tomorrow`, the entry after the current
/// one, from the current one's rollover.
#[must_use]
pub fn entry(kind: Kind, tomorrow: bool, now: i64) -> (Quest, Option<i64>) {
    if tomorrow {
        let from = kind.rollover(now);
        (kind.quest(from), Some(from))
    } else {
        (kind.quest(now), None)
    }
}

/// `RelativeTimeW` for a time `ahead` seconds from now (at least 1): the
/// text ("in %num1% hours") and its number. Seconds under a minute,
/// minutes under an hour, hours under 2 days, days under 2 weeks, weeks
/// under 3 months (30-day months), months under 2 years (365-day years),
/// else years.
#[must_use]
pub fn relative_in(ahead: i64) -> (EdenText, u32) {
    const MINUTE: i64 = 60;
    const HOUR: i64 = 60 * MINUTE;
    const DAY: i64 = 24 * HOUR;
    const WEEK: i64 = 7 * DAY;
    const MONTH: i64 = 30 * DAY;
    const YEAR: i64 = 365 * DAY;
    // (below this, divisor, one, many)
    const UNITS: [(i64, i64, EdenText, EdenText); 7] = [
        (MINUTE, 1, EdenText::DailyInSecond, EdenText::DailyInSeconds),
        (
            HOUR,
            MINUTE,
            EdenText::DailyInMinute,
            EdenText::DailyInMinutes,
        ),
        (2 * DAY, HOUR, EdenText::DailyInHour, EdenText::DailyInHours),
        (2 * WEEK, DAY, EdenText::DailyInDay, EdenText::DailyInDays),
        (
            3 * MONTH,
            WEEK,
            EdenText::DailyInWeek,
            EdenText::DailyInWeeks,
        ),
        (
            2 * YEAR,
            MONTH,
            EdenText::DailyInMonth,
            EdenText::DailyInMonths,
        ),
        (
            i64::MAX,
            YEAR,
            EdenText::DailyInYear,
            EdenText::DailyInYears,
        ),
    ];
    let ahead = ahead.max(0);
    let (_, divisor, one, many) = UNITS
        .iter()
        .copied()
        .find(|&(below, ..)| ahead < below)
        .unwrap_or(UNITS[6]);
    let n = ahead.checked_div(divisor).unwrap_or(0);
    (
        if n == 1 { one } else { many },
        u32::try_from(n).unwrap_or(u32::MAX),
    )
}

/// `TimeToString` of local time `at` seen at local time `now`: `HH:MM`, after
/// `MM-DD ` on another day and `YYYY-` in another year.
#[must_use]
#[allow(
    clippy::integer_division,
    reason = "whole hours and minutes of the day"
)]
pub fn time_text(at: i64, now: i64) -> String {
    let (day, seconds) = (
        at.div_euclid(SECONDS_PER_DAY),
        at.rem_euclid(SECONDS_PER_DAY),
    );
    let (hh, mm) = (seconds / 3600, seconds % 3600 / 60);
    let (year, month, d) = civil(day);
    let (now_year, ..) = civil(now.div_euclid(SECONDS_PER_DAY));
    if day == now.div_euclid(SECONDS_PER_DAY) {
        format!("{hh:02}:{mm:02}")
    } else if year == now_year {
        format!("{month:02}-{d:02} {hh:02}:{mm:02}")
    } else {
        format!("{year:04}-{month:02}-{d:02} {hh:02}:{mm:02}")
    }
}

/// The rotation's name in the line: the quest log's coded location for the
/// Zaishen quests and Wanted, the client's "Nicholas the Traveler", else
/// GWToolbox's literal ("Vanguard Quest", "Nicholas Sandford", "Weekly
/// Bonus `PvE`" / "`PvP`").
#[must_use]
pub fn type_units(kind: Kind, language: Language) -> Option<Vec<u16>> {
    let literal = |text| crate::qol::lines::literal_body(template(text, language));
    match kind {
        Kind::Nicholas => Some(data::enc::NICHOLAS_THE_TRAVELLER.to_vec()),
        Kind::Vanguard => literal(EdenText::DailyVanguard),
        Kind::Sandford => literal(EdenText::DailySandford),
        Kind::WeeklyPve => literal(EdenText::DailyWeeklyPve),
        Kind::WeeklyPvp => literal(EdenText::DailyWeeklyPvp),
        k => k.location().map(<[u16]>::to_vec),
    }
}

/// One coded segment of `name` (`map`'s name from `map_name`, the exe's
/// `name_id`).
fn segment(name: Name, map: u32, map_name: &dyn Fn(u32) -> Option<u32>) -> Option<Vec<u16>> {
    match name {
        Name::Map => map_name(map).map(eden_text::encode_u32),
        Name::Coded(units) => Some(units.to_vec()),
        Name::Literal(text) => crate::qol::lines::literal_body(text),
        Name::Gift { item, quantity } => {
            let mut units = gift_name(item, quantity);
            units.pop();
            Some(units)
        }
    }
}

/// `units` joined by the coded-string concatenation.
fn join(parts: &[Vec<u16>]) -> Vec<u16> {
    let mut out = Vec::new();
    for (i, part) in parts.iter().enumerate() {
        if i > 0 {
            out.push(eden_text::CONCAT_CODED);
        }
        out.extend_from_slice(part);
    }
    out
}

/// The entry's name in the line: Nicholas the Traveler's gift with
/// " (map)" after it, Nicholas Sandford's quest after "5 " (`CmdNicholas`),
/// else the quest's name.
#[must_use]
pub fn name_units(
    kind: Kind,
    quest: Quest,
    map_name: &dyn Fn(u32) -> Option<u32>,
) -> Option<Vec<u16>> {
    let literal = crate::qol::lines::literal_body;
    let name = segment(quest.name, quest.map, map_name)?;
    Some(match kind {
        Kind::Nicholas => {
            let map = map_name(quest.map).map(eden_text::encode_u32)?;
            join(&[name, literal(" (")?, map, literal(")")?])
        }
        Kind::Sandford => join(&[literal("5 ")?, name]),
        _ => name,
    })
}

/// `PrintDaily`'s line: `template` with `%str1%` the rotation's name and
/// `%str2%` the entry's, the rest literal; `None` when a literal is refused.
#[must_use]
pub fn line(template: &str, kind_units: Vec<u16>, name_units: Vec<u16>) -> Option<Vec<u16>> {
    let mut parts = Vec::new();
    let mut rest = template;
    let mut coded = [Some(kind_units), Some(name_units)];
    loop {
        let next = ["%str1%", "%str2%"]
            .iter()
            .enumerate()
            .filter_map(|(i, tag)| rest.find(tag).map(|at| (at, i, tag.len())))
            .min();
        let Some((at, i, len)) = next else {
            if !rest.is_empty() {
                parts.push(crate::qol::lines::literal_body(rest)?);
            }
            break;
        };
        let (before, after) = rest.split_at(at);
        if !before.is_empty() {
            parts.push(crate::qol::lines::literal_body(before)?);
        }
        parts.push(coded.get_mut(i)?.take()?);
        rest = after.get(len..)?;
    }
    Some(join(&parts))
}

/// The whole line for `kind` at `clock` (UTC now, the zone's offset):
/// "Type: Name", or for `tomorrow` "Type, in N hours @ HH:MM: Name".
#[must_use]
pub fn print_line(
    kind: Kind,
    tomorrow: bool,
    (now, offset): (i64, i64),
    language: Language,
    map_name: &dyn Fn(u32) -> Option<u32>,
) -> Option<Vec<u16>> {
    let (quest, from) = entry(kind, tomorrow, now);
    let text = match from {
        None => template(EdenText::DailyCmdLine, language).to_owned(),
        Some(from) => {
            let (unit, n) = relative_in(from.saturating_sub(now));
            let relative = template(unit, language).replace("%num1%", &n.to_string());
            let at = time_text(from.saturating_add(offset), now.saturating_add(offset));
            template(EdenText::DailyCmdLineFrom, language)
                .replace("%1", &relative)
                .replace("%2", &at)
        }
    };
    line(
        &text,
        type_units(kind, language)?,
        name_units(kind, quest, map_name)?,
    )
}
