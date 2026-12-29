//! GWToolbox's Favor of the Gods overlay (`FavorTracker.cpp`): the
//! minutes of favor left, or the achievements still needed, read from the
//! server's own chat lines. **OURS** in Eden. With "Enable Favor Tracking"
//! (`Settings::enabled`, on) it **sends** `/favor` every 30 s once a map is
//! loaded and hides the answer that comes within 3 s ([`Poll`]: `Update`,
//! `CheckFavor`, `OnPreUIMessage`); "Check Now" sends it at once.
//!
//! | Here | GWToolbox (`origin/dev` `090f4ef59`, `Widgets/FavorTracker.cpp`) |
//! |---|---|
//! | [`Favor::parse`] | `ParseFavorMessage` `:111`, `IsRequestedFavorMessage` `:95` (by the coded line's first two words) |
//! | [`value_after_num`] | `ExtractEncodedValue` `:56` (the value chain after the first `0x101`) |
//! | the state | `SetFavorActive` `:67`: the achievements are kept only while no minutes run |
//! | [`Favor::shown`] | `Update` `:244`–`:249`: minutes as `TimeToEncString(minutes × 60)`, else `"{20 − needed}/20"` |
//! | [`FAVOR_SKILL`] | the label, `GetSkillName(Favor_of_the_Gods)` `:210` |
//! | [`Favor::message`] | `GetFavorMessage` `:310`, the line beside "Check Now" `:289` |
//! | [`is_mp3`] | `isMp3` `:36`, the "Sound File ID" check `:269`-`:278` |
//!
//! The two `/favor` answer lines, the time units and the skill id are checked
//! by their English text in the retail archive (`favor::retail`); the template
//! and units are GWToolbox's `TimeToEncString` (`ToolboxUtils.cpp` `:940`). The
//! two broadcast lines are not parsed: the archive holds them encrypted (their
//! key comes with the live message).
//!
//! Source: transcribed from GWToolbox++ `FavorTracker.cpp` (`origin/dev`
//! `090f4ef59`).

#[cfg(test)]
mod retail;
#[cfg(test)]
mod tests;

use crate::elapsed_time;

/// `SkillID::Favor_of_the_Gods`.
pub const FAVOR_SKILL: u32 = 1064;
/// `MAX_ACHIEVEMENTS_NEEDED_FOR_FAVOR`.
pub const MAX_ACHIEVEMENTS: u32 = 20;
/// `poll_interval_ms`.
pub const POLL_MS: u64 = 30_000;
/// A requested answer this soon after the send is hidden (`pending_favor`).
pub const HIDE_MS: u64 = 3_000;
/// No favor sound this soon after the first loaded map (`initialised_at`).
pub const QUIET_MS: u64 = 3_000;
/// `default_favor_sound_file_id`.
pub const DEFAULT_SOUND_FILE: u32 = 111_073;
/// `SendChat('/', L"favor")`, as typed.
pub const COMMAND: &str = "/favor";

/// `isMp3` (`:36`): a file of at least four bytes whose first two are an
/// MPEG audio frame sync (`FF`, then `0xE6`-masked `0xE2`).
#[must_use]
pub fn is_mp3(file: &[u8]) -> bool {
    matches!(file, [0xFF, b, _, _, ..] if b & 0xE6 == 0xE2)
}

/// The coded lines' first two words.
pub mod line {
    /// "x minutes of favor of the gods remaining" (`/favor`'s answer).
    pub const REPLY_MINUTES: [u16; 2] = [0x8102, 0x223f];
    /// "x more achievements must be performed…" (`/favor`'s answer).
    pub const REPLY_NEEDED: [u16; 2] = [0x8102, 0x2240];
    /// The minutes line, broadcast (GWToolbox's; not parsed: the archive holds
    /// it encrypted, so its text cannot be read offline).
    pub const BROADCAST_MINUTES: [u16; 2] = [0x8101, 0x7b91];
    /// The achievements line, broadcast (not parsed, as above).
    pub const BROADCAST_NEEDED: [u16; 2] = [0x8101, 0x7b92];
    /// The lines parsed, with whether each carries minutes: the two `/favor`
    /// answers.
    pub const ALL: [([u16; 2], bool); 2] = [(REPLY_MINUTES, true), (REPLY_NEEDED, false)];
}

/// `TimeToEncString`'s template ([`elapsed_time::TEMPLATE`]), with
/// `%num1%` the count and `%str1%` the unit.
pub use crate::elapsed_time::TEMPLATE as TIME_TEMPLATE;

/// `TimeToEncString`'s units, largest first: `(seconds per unit, its name
/// string)` for week, day, hour, minute and second, from [`elapsed_time`].
/// GWToolbox switches to hours from three hours but also DIVIDES by three
/// hours (6 h reads "2 hour"); Eden divides by the hour (**OURS**, a
/// correction), from three hours.
pub const TIME_UNITS: [(u32, u32); 5] = {
    use elapsed_time::{DAY, HOUR, MINUTE, SECOND, UNIT_NAMES, UNIT_SECONDS, WEEK};
    [
        (UNIT_SECONDS[WEEK], UNIT_NAMES[WEEK]),
        (UNIT_SECONDS[DAY], UNIT_NAMES[DAY]),
        (UNIT_SECONDS[HOUR], UNIT_NAMES[HOUR]),
        (UNIT_SECONDS[MINUTE], UNIT_NAMES[MINUTE]),
        (UNIT_SECONDS[SECOND], UNIT_NAMES[SECOND]),
    ]
};
/// From how many seconds the hour unit is used (GWToolbox's third divisor).
pub const HOURS_FROM: u32 = 3 * 60 * 60;
/// The hour unit's string id.
const HOUR_UNIT: u32 = elapsed_time::UNIT_NAMES[elapsed_time::HOUR];

/// The value-chain word base and its "more" bit (`eden_text`).
const VALUE_BASE: u16 = eden_text::WORD_VALUE_BASE;
const MORE: u16 = eden_text::WORD_BIT_MORE;
/// A parameter-1 number marker (`0x101`).
const NUM1: u16 = 0x101;
/// The longest value chain a `u32` takes.
const MAX_CHAIN: usize = 3;

/// `ExtractEncodedValue`: the value chain after the first `0x101` that is
/// followed by a value word; 0 with none.
#[must_use]
pub fn value_after_num(coded: &[u16]) -> u32 {
    let Some(at) = coded
        .windows(2)
        .position(|w| matches!(w, [NUM1, next] if *next >= VALUE_BASE))
    else {
        return 0;
    };
    let mut value: u32 = 0;
    for &word in coded.iter().skip(at.saturating_add(1)).take(MAX_CHAIN) {
        let digit = (word & !MORE).saturating_sub(VALUE_BASE);
        value = value
            .wrapping_mul(eden_text::value::VALUE_RADIX)
            .wrapping_add(u32::from(digit));
        if word & MORE == 0 {
            break;
        }
    }
    value
}

/// What the overlay's big text says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shown {
    /// Favor runs: this many seconds, as `TimeToEncString` writes them —
    /// `count` of the unit string `unit` ([`TIME_TEMPLATE`]).
    Time {
        /// The number.
        count: u32,
        /// The unit's string id.
        unit: u32,
    },
    /// No favor: achievements done of [`MAX_ACHIEVEMENTS`].
    Achievements {
        /// `20 − needed`.
        done: u32,
    },
}

/// The tracker's state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Favor {
    minutes: u32,
    needed: u32,
}

impl Favor {
    /// The state after a "`minutes` of favor remaining" line (a shot's).
    #[must_use]
    pub const fn active(minutes: u32) -> Self {
        let mut f = Self {
            minutes: 0,
            needed: 0,
        };
        f.set(minutes, 0);
        f
    }

    /// Minutes of favor left (0: none).
    #[must_use]
    pub const fn minutes(&self) -> u32 {
        self.minutes
    }

    /// Achievements still needed (0 while favor runs).
    #[must_use]
    pub const fn needed(&self) -> u32 {
        self.needed
    }

    /// One chat line's coded text; `true` when it was a favor line.
    pub fn parse(&mut self, coded: &[u16]) -> bool {
        let Some(&(_, minutes)) = line::ALL.iter().find(|(head, _)| coded.starts_with(head)) else {
            return false;
        };
        let value = value_after_num(coded);
        if minutes {
            self.set(value, 0);
        } else {
            self.set(0, value);
        }
        true
    }

    /// `SetFavorActive`.
    const fn set(&mut self, minutes: u32, needed: u32) {
        self.minutes = minutes;
        self.needed = if minutes == 0 { needed } else { 0 };
    }

    /// `Update`'s text.
    #[must_use]
    pub fn shown(&self) -> Shown {
        if self.minutes == 0 {
            return Shown::Achievements {
                done: MAX_ACHIEVEMENTS.saturating_sub(self.needed),
            };
        }
        let seconds = self.minutes.saturating_mul(60);
        TIME_UNITS
            .iter()
            .find(|&&(per, unit)| {
                let from = if unit == HOUR_UNIT { HOURS_FROM } else { per };
                seconds >= from
            })
            .map_or(Shown::Achievements { done: 0 }, |&(per, unit)| {
                Shown::Time {
                    // Whole units, as GWToolbox's.
                    count: seconds.checked_div(per).unwrap_or(0),
                    unit,
                }
            })
    }

    /// The settings' favor message (`GetFavorMessage`, `SetFavorActive`
    /// `:79`-`:91`): the `/favor` answer for the minutes left, else for the
    /// achievements needed; `None` with neither (an empty line).
    #[must_use]
    pub fn message(&self) -> Option<crate::ui_strings::StringKey> {
        let (head, n) = if self.minutes > 0 {
            (line::REPLY_MINUTES, self.minutes)
        } else if self.needed > 0 {
            (line::REPLY_NEEDED, self.needed)
        } else {
            return None;
        };
        crate::ui_strings::StringKey::numbered(crate::spirit_track::name_id(&head)?, &[n])
    }

    /// [`Self::parse`], and whether favor started with it (`SetFavorActive`'s
    /// `is_active && !was_active`, the sound's test).
    pub fn parse_started(&mut self, coded: &[u16]) -> (bool, bool) {
        let was = self.minutes > 0;
        let parsed = self.parse(coded);
        (parsed, parsed && !was && self.minutes > 0)
    }
}

/// Whether `coded` is one of `/favor`'s answers (`IsRequestedFavorMessage`).
#[must_use]
pub fn is_requested(coded: &[u16]) -> bool {
    line::ALL.iter().any(|(head, _)| coded.starts_with(head))
}

/// The automatic `/favor`: times in ms on the host's clock.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Poll {
    /// `last_poll_time` (`None`: never; the first loaded frame sends).
    last: Option<u64>,
    /// `pending_favor`.
    pending: Option<u64>,
    /// `initialised_at`: the first loaded frame with tracking on.
    init: Option<u64>,
}

impl Poll {
    /// `Update` with tracking on and the map loaded: `true` when `/favor` is
    /// due (it counts as sent).
    pub fn due(&mut self, now: u64) -> bool {
        let _ = self.init.get_or_insert(now);
        let due = self.last.is_none_or(|t| now.saturating_sub(t) >= POLL_MS);
        if due {
            self.sent(now);
        }
        due
    }

    /// `CheckFavor` (also "Check Now"): sent at `now`.
    pub const fn sent(&mut self, now: u64) {
        self.last = Some(now);
        self.pending = Some(now);
    }

    /// `OnPreUIMessage`: whether the line `coded` is hidden: an answer
    /// within [`HIDE_MS`] of a send, once per send.
    pub fn hides(&mut self, coded: &[u16], now: u64) -> bool {
        let hide = is_requested(coded)
            && self
                .pending
                .is_some_and(|t| now.saturating_sub(t) < HIDE_MS);
        if hide {
            self.pending = None;
        }
        hide
    }

    /// Whether the favor sound may play at `now`
    /// (`TIMER_DIFF(initialised_at) > 3000`; never set with tracking off, so it may).
    #[must_use]
    pub fn sound_allowed(&self, now: u64) -> bool {
        self.init.is_none_or(|t| now.saturating_sub(t) > QUIET_MS)
    }
}
