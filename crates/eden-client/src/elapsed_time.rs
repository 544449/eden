//! The client's elapsed-time units: one table that the guild window's member
//! status and the favor overlay both read.
//!
//! A time is shown as [`TEMPLATE`] with `%num1%` the count and `%str1%` the
//! unit's name. The unit index runs from second (0) to year (6).

/// The elapsed-time template, "%num1% %str1%".
pub const TEMPLATE: u32 = 0x663;

/// A unit's index: second.
pub const SECOND: usize = 0;
/// Minute.
pub const MINUTE: usize = 1;
/// Hour.
pub const HOUR: usize = 2;
/// Day.
pub const DAY: usize = 3;
/// Week.
pub const WEEK: usize = 4;
/// Month.
pub const MONTH: usize = 5;
/// Year.
pub const YEAR: usize = 6;

/// Each unit's name string, by unit index.
pub const UNIT_NAMES: [u32; 7] = [
    0x664, // second
    0x665, // minute
    0x666, // hour
    0x667, // day
    0x668, // week
    0x669, // month
    0x66a, // year
];

/// Each unit's length in seconds, by unit index. Second to week are the
/// arithmetic; month and year are the client's own rounded calendar
/// averages.
pub const UNIT_SECONDS: [u32; 7] = {
    const MINUTE_S: u32 = 60;
    const HOUR_S: u32 = 60 * MINUTE_S;
    const DAY_S: u32 = 24 * HOUR_S;
    [1, MINUTE_S, HOUR_S, DAY_S, 7 * DAY_S, 2_629_744, 31_556_926]
};

/// The name string of unit `unit`; `None` past the table.
#[must_use]
pub fn unit_name(unit: usize) -> Option<u32> {
    UNIT_NAMES.get(unit).copied()
}
