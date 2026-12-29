//! The game server's round-trip times, as the client keeps them.
//!
//! `StoC 13 PingResult {u32 ms}` hands its value to the client's ping
//! history: a value **at most 5000** shifts a ten-slot history down
//! one and stores it at slot 0; a larger one is dropped. The client's ping times
//! `(cur, avg)` answers slot 0 as the current ping and the integer mean of the
//! leading non-zero slots as the average (`0, 0` while slot 0 is 0). GWToolbox's
//! Latency widget reads exactly these two (the `DnStat` frame's `current_ping` /
//! `average_ping`, `LatencyWidget.cpp` 79–92; "the client checks last 10 pings
//! for avg", line 18).
//!
//! The server sends `13` after `12 PingRequest`, which the session already
//! answers (`CtoS 9`); nothing here sends anything.

/// The ping history's length.
pub const PING_SLOTS: usize = 10;

/// The largest value the history keeps.
pub const PING_MAX_MS: u32 = 5000;

/// The ten most recent kept round trips, newest first.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PingHistory {
    slots: [u32; PING_SLOTS],
}

impl PingHistory {
    /// The client's ping result `(ms)`.
    pub fn record(&mut self, ms: u32) {
        if ms > PING_MAX_MS {
            return;
        }
        self.slots.rotate_right(1);
        if let Some(newest) = self.slots.first_mut() {
            *newest = ms;
        }
    }

    /// The client's ping times: `(current, average)`.
    #[must_use]
    pub fn times(&self) -> (u32, u32) {
        let current = self.slots.first().copied().unwrap_or(0);
        if current == 0 {
            return (0, 0);
        }
        let mut sum = 0u32;
        let mut count = 0u32;
        for &slot in self.slots.iter().take_while(|&&s| s != 0) {
            sum = sum.wrapping_add(slot);
            count = count.saturating_add(1);
        }
        (current, sum.checked_div(count).unwrap_or(0))
    }
}

#[cfg(test)]
mod tests {
    use super::{PING_MAX_MS, PING_SLOTS, PingHistory};

    /// Catches a history that averages every slot (zeros included), keeps a
    /// value over 5000, or keeps more than ten.
    #[test]
    fn the_history_is_the_clients() {
        let mut h = PingHistory::default();
        assert_eq!(h.times(), (0, 0));
        h.record(100);
        h.record(200);
        assert_eq!(h.times(), (200, 150), "two kept: their mean");
        h.record(PING_MAX_MS + 1);
        assert_eq!(h.times(), (200, 150), "over 5000 is dropped");
        h.record(PING_MAX_MS);
        assert_eq!(h.times().0, PING_MAX_MS, "5000 is kept");
        for _ in 0..PING_SLOTS {
            h.record(30);
        }
        assert_eq!(h.times(), (30, 30), "only the newest ten count");
        h.record(61);
        assert_eq!(h.times(), (61, 33), "integer mean: 331 / 10");
    }
}
