//! The player's server stats and the two HUD widgets that read them:
//! the experience bar (the level progress) and the
//! in-game clock (the game clock).
//!
//! | Here | What it is |
//! |---|---|
//! | [`PlayerStats::init`] | `233 StatInit`: both copies set; a change is reported only when the old displayed value was non-zero and differs |
//! | [`PlayerStats::update`] | `238 StatUpdate` : `pending[stat] += delta`, stat ≤ 14 |
//! | [`PlayerStats::flush`] | `pending → displayed`, one change per stat |
//! | [`level_start`], [`level_range`] | The level's experience range |
//! | [`xp_bar`] | The level progress bar: `(hi − lo, xp − lo)`, or `(1, 1)` out of range |
//! | [`level_up_points`], [`level_up_line`] | the level-up chat line `0x149ba` and its `{num2}`: 5 below 11, 10 to 15, 15 from 16 |
//! | [`xp_label`] | **GWToolbox's**, not the client's: `GameSettings::SetXpBarLabel` (commit `df4d30ba3`), the "cur / max xp" label |
//! | [`ClockMode`], [`clock_reading`] | The clock and the time format |
//! | [`TimeFlags::from_format`] | The local time format flags over `LOCALE_STIMEFORMAT` |
//!
//! `238` is a delta, and `405 LoadMap` carries the server's UTC `FILETIME`.
//!
//! Source: [`xp_label`]'s rule and its string ids (`0x7a1e`, `0x308`) are transcribed from
//! GWToolbox `GameSettings.cpp` (`df4d30ba3`).

/// The character stat count.
pub const STATS: usize = 15;
/// Character stat 0: experience.
pub const STAT_EXPERIENCE: usize = 0;
/// Character stat 9: level.
pub const STAT_LEVEL: usize = 9;

/// The two copies the client keeps.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PlayerStats {
    pending: [i32; STATS],
    displayed: [i32; STATS],
}

/// A `u32` wire value as the client's `i32`.
const fn as_i32(v: u32) -> i32 {
    v.cast_signed()
}

impl PlayerStats {
    /// `233`: both copies set. Returns the stats whose shown value changed
    /// (the old displayed value non-zero and different).
    pub fn init(&mut self, values: &[u32; STATS]) -> Vec<usize> {
        let mut changed = Vec::new();
        let slots = self.pending.iter_mut().zip(self.displayed.iter_mut());
        for (i, (&v, (pending, displayed))) in values.iter().zip(slots).enumerate() {
            let v = as_i32(v);
            if *displayed != 0 && *displayed != v {
                changed.push(i);
            }
            *pending = v;
            *displayed = v;
        }
        changed
    }

    /// `238`: a delta into `pending` (wrapping); a stat past 14 is refused
    /// (`false`).
    pub fn update(&mut self, stat: u32, delta: i32) -> bool {
        let Some(p) = usize::try_from(stat)
            .ok()
            .and_then(|s| self.pending.get_mut(s))
        else {
            return false;
        };
        *p = p.wrapping_add(delta);
        true
    }

    /// The flush: every stat whose `pending` differs is copied; returns them.
    pub fn flush(&mut self) -> Vec<usize> {
        let mut changed = Vec::new();
        let slots = self.pending.iter().zip(self.displayed.iter_mut());
        for (i, (&pending, displayed)) in slots.enumerate() {
            if pending != *displayed {
                *displayed = pending;
                changed.push(i);
            }
        }
        changed
    }

    /// The displayed value of `stat`.
    #[must_use]
    pub fn get(&self, stat: usize) -> u32 {
        self.displayed.get(stat).map_or(0, |v| v.cast_unsigned())
    }
}

/// The level whose quadratic and linear starts meet.
const LINEAR_FROM: u32 = 22;
/// The experience at which level 22 starts.
pub const LINEAR_START: u32 = 182_600;

/// The experience at which level `L` starts: `(300L + 1700)L` below 22,
/// `15000L − 147400` from 22 (saturating).
#[must_use]
pub const fn level_start(level: u32) -> u32 {
    if level < LINEAR_FROM {
        // At most (21·300 + 1700)·21 = 168 000: no overflow.
        level
            .wrapping_mul(300)
            .wrapping_add(1700)
            .wrapping_mul(level)
    } else {
        level.saturating_mul(15_000).saturating_sub(147_400)
    }
}

/// The `(lo, hi)` experience range of the level `xp` is in.
#[must_use]
pub fn level_range(xp: u32) -> (u32, u32) {
    let level = if xp < LINEAR_START {
        (0..LINEAR_FROM)
            .rev()
            .find(|&l| level_start(l) <= xp)
            .unwrap_or(0)
    } else {
        xp.saturating_add(147_400).checked_div(15_000).unwrap_or(0)
    };
    (level_start(level), level_start(level.saturating_add(1)))
}

/// The experience bar's `(max, curr)`.
#[must_use]
pub fn xp_bar(xp: u32) -> (u32, u32) {
    let (lo, hi) = level_range(xp);
    match (hi.checked_sub(lo), xp.checked_sub(lo)) {
        (Some(span), Some(into)) if span > 0 && into <= span => (span, into),
        _ => (1, 1),
    }
}

/// The attribute points a new `level` grants (the chat line's `{num2}`).
#[must_use]
pub const fn level_up_points(level: u32) -> u32 {
    if level < 11 {
        5
    } else if level <= 15 {
        10
    } else {
        15
    }
}

/// The client's top level (the label's clamp).
pub const MAX_LEVEL: u32 = 20;

/// What the bar's label shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum XpLabel {
    /// "Level: N" (`0x335`), the client's own label.
    Level(u32),
    /// GWToolbox's "cur / max xp" (`0x7a1e` + `0x308`): the bar's
    /// `(curr, max)`.
    Progress {
        /// XP into the span.
        curr: u32,
        /// The span.
        max: u32,
    },
}

/// GWToolbox's `SetXpBarLabel` (`GameSettings.cpp`, `df4d30ba3`): with the
/// pref on and `LevelFromXp(xp) > 20` — XP at or past the level start `(20)`, so
/// the first span after level 20 still reads "Level: 20" (their threshold,
/// kept) — the span's progress; else the level, clamped to 20.
#[must_use]
pub fn xp_label(xp: u32, level: u32, progress: bool) -> XpLabel {
    if progress && xp >= level_start(MAX_LEVEL) {
        let (max, curr) = xp_bar(xp);
        XpLabel::Progress { curr, max }
    } else {
        XpLabel::Level(level.min(MAX_LEVEL))
    }
}

/// The level-up line (string `0x149ba` with the level and the points),
/// unterminated; it posts on chat channel 10.
#[must_use]
pub fn level_up_line(level: u32) -> Vec<u16> {
    /// The string encoder's `%num1%` / `%num2%` parameter words.
    const NUM: [u16; 2] = [0x101, 0x102];
    let mut out = eden_text::encode_u32(text::LEVEL_UP_LINE);
    for (param, value) in NUM.into_iter().zip([level, level_up_points(level)]) {
        out.push(param);
        out.extend(eden_text::encode_u32(value));
    }
    out
}

/// String ids the two widgets use.
pub mod text {
    /// "Level: {num1}" (the bar's label).
    pub const LEVEL: u32 = 0x335;
    /// "%num1% / %num2%" (GWToolbox's progress label).
    pub const XP_PROGRESS: u32 = 0x7a1e;
    /// " xp", catenated after [`XP_PROGRESS`].
    pub const XP_SUFFIX: u32 = 0x308;
    /// "Spend Attribute Points" (the level-up button).
    pub const SPEND_POINTS: u32 = 0x336;
    /// "You are now level {num1}! You gained {num2} attribute points!"
    pub const LEVEL_UP_LINE: u32 = 0x149ba;
    /// "am", "pm".
    pub const AM_PM: [u32; 2] = [0x660, 0x661];
    /// The clock's templates: `0x662` "%str1%:%str2% %str3%" (hour, minute,
    /// AM/PM) and `0x18_7b3` "%str1%:%str2%" (no AM/PM slot). Decoded as
    /// [`AM_PM`]; `eden_ui::game::game_clock::ClockFrame` composes the same text.
    pub const CLOCK_TEMPLATES: [u32; 2] = [0x662, 0x18_7b3];
    /// The XP bar's tooltips: "You will gain your next level after earning
    /// {num} more experience." and "You will gain a skill point after
    /// earning {num} more experience.".
    pub const XP_TIPS: [u32; 2] = [0x306, 0x307];
}

/// The clock pref.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClockMode {
    /// 0: the text hidden.
    Off,
    /// 1: the local wall clock.
    Local,
    /// 2: the server clock (no zone).
    Server,
}

impl ClockMode {
    /// A stored value: above 2 clamps to 0.
    #[must_use]
    pub const fn from_pref(v: u32) -> Self {
        match v {
            1 => Self::Local,
            2 => Self::Server,
            _ => Self::Off,
        }
    }
}

/// The local time format flags' bits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TimeFlags(pub u32);

impl TimeFlags {
    /// 24-hour.
    pub const H24: u32 = 1;
    /// AM/PM shown.
    pub const AM_PM: u32 = 2;
    /// The hour zero-padded.
    pub const PAD: u32 = 4;
    /// No zone conversion (mode 2).
    pub const NO_ZONE: u32 = 8;
    /// **OURS**: the seconds after the minutes,
    /// GWToolbox's `show_timestamp_seconds` (`crate::qol::clock`).
    pub const SECONDS: u32 = 0x10;

    /// From a `LOCALE_STIMEFORMAT` pattern: `hh` (any case) pads; `H` (case
    /// sensitive) is 24 h and ends the read; else `t` adds AM/PM.
    #[must_use]
    pub fn from_format(format: &str) -> Self {
        let mut flags = if format.to_ascii_lowercase().contains("hh") {
            Self::PAD
        } else {
            0
        };
        if format.contains('H') {
            return Self(flags | Self::H24);
        }
        if format.contains('t') {
            flags |= Self::AM_PM;
        }
        Self(flags)
    }
}

/// 100 ns ticks per minute.
const TICKS_PER_MINUTE: u64 = 600_000_000;
/// Minutes per day.
const MINUTES_PER_DAY: u64 = 1440;

/// What the clock shows: the hour and minute digits, and the AM/PM string
/// id when the flags ask for it. `filetime` is already in the zone shown
/// (mode 2 shows the server's UTC; mode 1 the caller's local time).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClockReading {
    /// The hour, padded or not.
    pub hour: String,
    /// The minute, two digits.
    pub minute: String,
    /// `0x660` / `0x661` with `AM_PM`.
    pub am_pm: Option<u32>,
}

/// `filetime` as the clock shows it, at minute resolution.
#[must_use]
pub fn clock_reading(filetime: u64, flags: TimeFlags) -> ClockReading {
    let div = |a: u64, b: u64| a.checked_div(b).unwrap_or(0);
    let rem = |a: u64, b: u64| a.checked_rem(b).unwrap_or(0);
    let minute_of_day = rem(div(filetime, TICKS_PER_MINUTE), MINUTES_PER_DAY);
    let (h24, minute) = (div(minute_of_day, 60), rem(minute_of_day, 60));
    let hour = if flags.0 & TimeFlags::H24 != 0 {
        h24
    } else if rem(h24, 12) == 0 {
        12
    } else {
        rem(h24, 12)
    };
    let [am, pm] = text::AM_PM;
    ClockReading {
        hour: if flags.0 & TimeFlags::PAD != 0 {
            format!("{hour:02}")
        } else {
            hour.to_string()
        },
        minute: format!("{minute:02}"),
        am_pm: (flags.0 & TimeFlags::AM_PM != 0 && flags.0 & TimeFlags::H24 == 0)
            .then_some(if h24 >= 12 { pm } else { am }),
    }
}

/// The server time's offset: the server's `FILETIME` at the load
/// minus the local UTC `FILETIME` then.
#[must_use]
pub fn server_offset(server_filetime: u64, local_filetime: u64) -> i64 {
    server_filetime.wrapping_sub(local_filetime).cast_signed()
}

/// `std::time::SystemTime::now` as a `FILETIME` (100 ns since 1601, UTC).
#[must_use]
pub fn filetime_now() -> u64 {
    /// 100 ns ticks from 1601-01-01 to 1970-01-01.
    const UNIX_EPOCH_TICKS: u64 = 116_444_736_000_000_000;
    let since = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    let ticks = u64::try_from(since.as_nanos().checked_div(100).unwrap_or(0)).unwrap_or(u64::MAX);
    UNIX_EPOCH_TICKS.saturating_add(ticks)
}

#[cfg(test)]
mod tests;
