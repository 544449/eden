//! The in-game clock: `405`'s server time into the clock's offset.
//!
//! `ClockMode` is the Options window's value `0x27` (General → "In-Game Clock:",
//! `eden_feeds::options`; the client's default 0, off, from the account defaults),
//! unless the user set `EDEN_CLOCK_MODE` (0/1/2), which wins for the run. Until
//! the first frame hands the pref over, the mode is the server's UTC (2). The time
//! format is `EDEN_TIME_FORMAT` (a `LOCALE_STIMEFORMAT` pattern, default `HH:mm`:
//! Eden does not read the OS locale); mode 1 shows the local time, the OS's zone
//! offset from `eden_platform::utc_offset_seconds` (UTC when the OS will not say).
//!
//! Eden-original glue; the rules are `eden_client::player_stats`'.

use eden_client::player_stats::{
    ClockMode, ClockReading, TimeFlags, clock_reading, filetime_now, server_offset,
};
use eden_ui::game::Tree;
use eden_ui::game::game_clock::ClockWindow;

/// The clock's mode switch.
const CLOCK_MODE_ENV: &str = "EDEN_CLOCK_MODE";
/// The time pattern (until the OS locale is read).
const TIME_FORMAT_ENV: &str = "EDEN_TIME_FORMAT";
/// The default pattern: 24 h, padded.
const DEFAULT_TIME_FORMAT: &str = "HH:mm";
/// The default mode: the server's clock.
const DEFAULT_CLOCK_MODE: u32 = 2;

/// The stand-in for the client's local time format: `EDEN_TIME_FORMAT`'s pattern,
/// else `HH:mm`, read once. The clock and the chat's timestamps share it.
pub(crate) fn time_flags() -> TimeFlags {
    static FLAGS: std::sync::OnceLock<TimeFlags> = std::sync::OnceLock::new();
    *FLAGS.get_or_init(|| {
        let format =
            std::env::var(TIME_FORMAT_ENV).unwrap_or_else(|_| DEFAULT_TIME_FORMAT.to_owned());
        TimeFlags::from_format(&format)
    })
}

/// The clock and its state.
#[derive(Debug)]
pub(crate) struct GameClockHost {
    clock: Option<ClockWindow>,
    /// The server time's offset, 100 ns.
    offset: Option<i64>,
    mode: ClockMode,
    /// `EDEN_CLOCK_MODE` was set: the pref does not move [`Self::mode`].
    mode_from_env: bool,
    flags: TimeFlags,
    /// The reading on screen (`None`: hidden).
    shown: Option<ClockReading>,
}

impl Default for GameClockHost {
    fn default() -> Self {
        let from_env = std::env::var(CLOCK_MODE_ENV)
            .ok()
            .and_then(|v| v.trim().parse().ok());
        let mode = from_env.unwrap_or(DEFAULT_CLOCK_MODE);
        Self {
            clock: None,
            offset: None,
            mode: ClockMode::from_pref(mode),
            mode_from_env: from_env.is_some(),
            flags: time_flags(),
            shown: None,
        }
    }
}

impl GameClockHost {
    /// The Options window's `ClockMode` (value `0x27`), unless
    /// `EDEN_CLOCK_MODE` fixed the mode for the run.
    pub(crate) fn set_pref_mode(&mut self, value: u32) {
        if !self.mode_from_env {
            self.mode = ClockMode::from_pref(value);
        }
    }

    /// `405`'s server time: the clock's offset.
    pub(crate) fn server_time(&mut self, filetime: u64) {
        self.offset = Some(server_offset(filetime, filetime_now()));
    }

    /// One frame: the clock.
    pub(crate) fn frame(&mut self, tree: &mut Tree) {
        let now = filetime_now();
        let reading = match self.mode {
            ClockMode::Off => None,
            // The OS's zone (`eden_platform::utc_offset_seconds`).
            ClockMode::Local => {
                let offset = eden_platform::utc_offset_seconds(now).unwrap_or(0);
                let local = eden_client::qol::clock::local_filetime(now, offset);
                Some(clock_reading(local, self.flags))
            }
            ClockMode::Server => {
                let t = now.wrapping_add_signed(self.offset.unwrap_or(0));
                Some(clock_reading(
                    t,
                    TimeFlags(self.flags.0 | TimeFlags::NO_ZONE),
                ))
            }
        };
        let fresh = self.clock.is_none();
        let clock = self.clock.get_or_insert_with(|| ClockWindow::open(tree));
        if fresh || self.shown != reading {
            clock.set(tree, reading.as_ref());
            self.shown = reading;
        }
    }
}
