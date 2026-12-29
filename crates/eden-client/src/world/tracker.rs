//! The drawn replica's frame clock: how much of a frame's elapsed time it
//! actually advances by, and when the client tells the server it has stalled.
//!
//! The client's elapsed-time adjust, run before the view queue advances. Its
//! state: ms of frame time since the last `30 Advance`, the drift `sync − view`
//! the last `Advance` measured, a fixed-point remainder, and the previous
//! frame's ms.
//!
//! The rate is in 32nds: normally `32`, `31` when the view has run ahead of the
//! server clock by more than 50 ms, `33` when it has fallen behind by 251 ms or
//! more. With no `Advance` for 1250 ms of frame time the rate ramps down
//! linearly, reaching `0` — the view freezes — at 3250 ms. Crossing 1250 ms
//! either way makes the client send a four-byte message: `CtoS 12` going into
//! the stall, `CtoS 13` coming out.

/// Frame time without an `Advance` at which the client reports a stall.
pub const STALL_MS: u32 = 1250;

/// Frame time without an `Advance` at which the view stops.
pub const FREEZE_MS: u32 = 3250;

/// Real time in the rate's units: the rate is in 32nds.
pub const RATE_ONE: u32 = 32;

/// `log2(RATE_ONE)`: the scaled time is `acc >> 5`, the remainder `acc & 0x1f`.
const RATE_SHIFT: u32 = 5;

/// Drift (`sync − view`) at or above which the view runs fast, `RATE_ONE + 1`.
pub const DRIFT_BEHIND_MS: i32 = 251;

/// Drift at or below which the view runs slow, `RATE_ONE − 1` (the client
/// tests `> −51`).
pub const DRIFT_AHEAD_MS: i32 = -51;

/// The ramp between [`STALL_MS`] and [`FREEZE_MS`]: `RATE_ONE − (since·RATE_ONE
/// − RAMP_OFFSET) / RAMP_SPAN`, `RAMP_OFFSET = RATE_ONE · STALL_MS`
/// (`40000`) and `RAMP_SPAN = FREEZE_MS − STALL_MS` (`2000`).
const RAMP_OFFSET: u32 = RATE_ONE * STALL_MS;
const RAMP_SPAN: u32 = FREEZE_MS - STALL_MS;

/// What the client sends the game server when the view clock crosses
/// [`STALL_MS`]. The world has no socket: the caller sends it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StallNotice {
    /// No `Advance` for [`STALL_MS`] of frame time: `CtoS` opcode 12.
    Stalled,
    /// An `Advance` arrived after a stall: `CtoS` opcode 13.
    Resumed,
}

impl StallNotice {
    /// The `CtoS` opcode the client sends; the message has no fields.
    #[must_use]
    pub const fn opcode(self) -> u16 {
        match self {
            Self::Stalled => 12,
            Self::Resumed => 13,
        }
    }
}

/// The fields the adjust reads and writes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameClock {
    /// Frame ms since the last `Advance`.
    pub since_advance: u32,
    /// `sync − view` as the last `Advance` measured it; zeroed when that
    /// `Advance` pulled the view forward.
    pub drift: i32,
    /// The 1/32 ms remainder carried between frames.
    pub remainder: u32,
    /// The previous frame's `since_advance`.
    pub previous: u32,
}

impl FrameClock {
    /// `30 Advance` measured `drift`, and restarts the stall count.
    pub(super) fn on_advance(&mut self, drift: i32) {
        self.since_advance = 0;
        self.drift = drift;
    }

    /// The rate for this frame, in 32nds.
    #[allow(clippy::integer_division, reason = "the client's unsigned `/ 2000`")]
    fn rate(&self) -> u32 {
        let since = self.since_advance;
        if since >= FREEZE_MS {
            0
        } else if since >= STALL_MS {
            // `0x20 − (since·0x20 − 40000) / 2000`, unsigned; the client
            // asserts the result is at most 33, which the range guarantees.
            RATE_ONE
                .saturating_sub(since.wrapping_mul(RATE_ONE).wrapping_sub(RAMP_OFFSET) / RAMP_SPAN)
        } else if self.drift >= DRIFT_BEHIND_MS {
            RATE_ONE + 1
        } else if self.drift > DRIFT_AHEAD_MS {
            RATE_ONE
        } else {
            RATE_ONE - 1
        }
    }

    /// The adjust `(&elapsed)`: the scaled elapsed time, and the
    /// notice to send if the stall threshold was crossed.
    pub(super) fn scale(&mut self, elapsed: u32) -> (u32, Option<StallNotice>) {
        self.since_advance = self.since_advance.wrapping_add(elapsed);
        let acc = elapsed
            .wrapping_mul(self.rate())
            .wrapping_add(self.remainder);
        self.remainder = acc & (RATE_ONE - 1);
        let notice = match (self.since_advance >= STALL_MS, self.previous >= STALL_MS) {
            (true, false) => Some(StallNotice::Stalled),
            (false, true) => Some(StallNotice::Resumed),
            _ => None,
        };
        self.previous = self.since_advance;
        (acc >> RATE_SHIFT, notice)
    }
}

#[cfg(test)]
mod tests {
    use super::{FrameClock, StallNotice};

    #[test]
    fn the_rate_is_32nds_trimmed_by_drift_and_carries_its_remainder() {
        let mut c = FrameClock::default();
        assert_eq!(c.scale(16), (16, None));
        c.on_advance(-51); // the view is 51 ms ahead: 31/32
        assert_eq!(c.scale(16), (15, None)); // 496 / 32, remainder 16
        assert_eq!(c.scale(16), (16, None)); // 496 + 16 = 512
        c.on_advance(251); // 251 ms behind: 33/32
        assert_eq!(c.scale(32), (33, None));
        c.on_advance(250);
        assert_eq!(c.scale(32), (32, None));
    }

    #[test]
    fn a_stall_ramps_the_view_down_to_a_stop_and_is_reported_both_ways() {
        let mut c = FrameClock::default();
        assert_eq!(c.scale(1249), (1249, None));
        // 1250 ms: the rate falls to 32 − 0 = 32 and the stall is reported.
        assert_eq!(c.scale(1), (1, Some(StallNotice::Stalled)));
        // 2250 ms: 32 − 32000/2000 = 16, half speed.
        let (out, notice) = c.scale(1000);
        assert_eq!((out, notice), (500, None));
        c.scale(1000); // 3250: frozen
        assert_eq!(c.scale(100), (0, None));
        c.on_advance(0);
        assert_eq!(c.scale(16).1, Some(StallNotice::Resumed));
        assert_eq!(StallNotice::Stalled.opcode(), 12);
        assert_eq!(StallNotice::Resumed.opcode(), 13);
    }
}
