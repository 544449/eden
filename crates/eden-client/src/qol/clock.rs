//! GWToolbox's Clock widget (`Widgets/ClockWidget.cpp` `Draw`) and its chat
//! timestamp format (`ChatSettings.cpp` 544–556, applied by GWCA's
//! `ChatMgr.cpp` 130–153 `ChatMessageWithTimestamp`).
//!
//! **The zone**: GWToolbox reads the local time (`GetLocalTime`,
//! `FileTimeToLocalFileTime`); Eden takes the OS's offset from
//! `eden_platform::utc_offset_seconds` and shifts its UTC time by it
//! ([`local_filetime`]).
//!
//! Source: transcribed from GWToolbox++ `ClockWidget.cpp`,
//! `ChatSettings.cpp` (`origin/dev` `090f4ef59`) and GWCA `ChatMgr.cpp`.

use crate::player_stats::TimeFlags;

/// 100 ns ticks per second.
const TICKS_PER_SECOND: u64 = 10_000_000;
/// Seconds per day.
const SECONDS_PER_DAY: u64 = 86_400;

/// `ClockWidget::Settings`, and its shown switch.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ClockPrefs {
    /// Shown (`ToolboxUIElement::visible`).
    pub shown: bool,
    /// `use_24h_clock`.
    pub h24: bool,
    /// `show_seconds`.
    pub seconds: bool,
}

/// `ChatSettings`' two timestamp switches.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StampPrefs {
    /// `show_timestamp_24h`.
    pub h24: bool,
    /// `show_timestamp_seconds`.
    pub seconds: bool,
}

impl StampPrefs {
    /// The chat log's timestamp flags: GWCA's `%02d` hour (padded), 24 h or
    /// 12 h without an AM/PM word, and the seconds.
    #[must_use]
    pub const fn flags(&self) -> TimeFlags {
        let mut flags = TimeFlags::PAD;
        if self.h24 {
            flags |= TimeFlags::H24;
        }
        if self.seconds {
            flags |= TimeFlags::SECONDS;
        }
        TimeFlags(flags)
    }
}

/// The time of day of `filetime` (100 ns since 1601), `(hour, minute,
/// second)`.
#[must_use]
pub fn time_of_day(filetime: u64) -> (u64, u64, u64) {
    let second_of_day = filetime
        .checked_div(TICKS_PER_SECOND)
        .and_then(|s| s.checked_rem(SECONDS_PER_DAY))
        .unwrap_or(0);
    let div = |a: u64, b: u64| a.checked_div(b).unwrap_or(0);
    let rem = |a: u64, b: u64| a.checked_rem(b).unwrap_or(0);
    (
        div(second_of_day, 3600),
        rem(div(second_of_day, 60), 60),
        rem(second_of_day, 60),
    )
}

/// `utc` (a `FILETIME`) in a zone `offset_seconds` east of UTC
/// (`eden_platform::utc_offset_seconds`; GWToolbox's `GetLocalTime`).
#[must_use]
pub fn local_filetime(utc: u64, offset_seconds: i64) -> u64 {
    let ticks = offset_seconds.saturating_mul(i64::try_from(TICKS_PER_SECOND).unwrap_or(0));
    utc.saturating_add_signed(ticks)
}

/// The second of the minute of `filetime` (the chat's `:ss`).
#[must_use]
pub fn second_of(filetime: u64) -> u64 {
    time_of_day(filetime).2
}

/// `ClockWidget::Draw`'s text: `HH:MM[:SS]` in 24 h, else `h:MM[:SS] am`
/// with the hour 1–12 and `am_pm` the morning / afternoon word.
#[must_use]
pub fn clock_text(time: (u64, u64, u64), prefs: ClockPrefs, am_pm: [&str; 2]) -> String {
    let (hour, minute, second) = time;
    let seconds = |s: String| {
        if prefs.seconds {
            format!("{s}:{second:02}")
        } else {
            s
        }
    };
    if prefs.h24 {
        return seconds(format!("{hour:02}:{minute:02}"));
    }
    let twelve = match hour % 12 {
        0 => 12,
        h => h,
    };
    let [am, pm] = am_pm;
    let word = if hour >= 12 { pm } else { am };
    format!("{} {word}", seconds(format!("{twelve}:{minute:02}")))
}
