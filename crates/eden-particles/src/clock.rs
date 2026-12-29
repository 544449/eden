//! The clock a particle cloud actually runs on — which is not the frame delta.
//!
//! An implementation with a perfect integrator and the wrong clock disagrees
//! with the client within about a second. There are four layers between the
//! renderer's `dt` and a cloud's `Advance`, and every one of them changes the
//! number:
//!
//! ```text
//! prop animate(props, dtSeconds, frameId, ...)
//!     dtJittered = dtSeconds * JITTER[(frameId + propIndex) % 7]     <- +3% mean, per-prop phase
//!     (dtJittered = 0 if this prop was already animated this frameId)
//!   -> model animate(model, dtJittered, ...)
//!         ticks = (long)(dtJittered * 100000.0f)                     <- 10us, TRUNCATED
//!      -> instance model animate emitters(ticks)
//!            accum += ticks;  if (accum < 500) return;               <- 5ms GATE, <=200 Hz
//!            dt = (float)accum * 1e-5f;  accum = 0;
//!         -> cloud advance(dt, ...)
//! ```
//!
//! All four — the `1e-5` tick, the `500`-tick gate, the seven jitter entries
//! and the `(frameId + propIndex) % 7` index — are the client's.
//!
//! There is **no upper clamp anywhere on this path**. A two-second hitch
//! delivers `dt = 2.0` in a single step. The only thing bounded on a stall is
//! the *spawn count* (`super::Emitter`'s accumulator clamp); the integration
//! step is not.

/// Seconds per model-animation tick: **10 microseconds**. The emitter
/// advance turns its accumulated ticks back into seconds with this factor.
pub const TICK_SECONDS: f32 = f32::from_bits(0x3727_c5ac);

/// Ticks per second: the model animate turns seconds into ticks with this
/// factor, truncating.
pub const TICKS_PER_SECOND: f32 = 100_000.0;

/// Emitters do not advance at all until this many ticks — **5 milliseconds** —
/// have accumulated on the model instance.
///
/// Below the gate the emitter advance returns before it touches any cloud;
/// at or above it, it steps every cloud with the whole accumulated interval
/// and resets the accumulator. The consequence is that the particle system
/// runs at **at most 200 Hz**: above 200 fps, clouds are stepped on some
/// frames and not others, with a `dt` equal to the whole accumulated interval
/// rather than one frame.
///
/// Omitting the gate is not a rounding difference; it changes how many spawn
/// periods fall inside one step.
pub const ADVANCE_GATE_TICKS: i64 = 500;

/// The per-prop animation-rate jitter table: seven factors the prop clock
/// cycles through (each the `f32` nearest its decimal; a test pins the bits).
///
/// Its purpose is de-phasing: neighbouring props get different multipliers on
/// the same frame, so identical props do not emit in lockstep. Its side
/// effect is that **every prop's clock runs about 3 % fast** (the mean is
/// `1.03`). Dropping the table costs both: 3 % slow, and every torch in a row
/// smoking in perfect unison.
pub const PROP_JITTER: [f32; 7] = [1.0, 1.04, 1.01, 1.05, 1.02, 1.06, 1.03];

/// The jitter multiplier for prop `prop_index` on frame `frame_id`.
///
/// It is **not** a per-prop constant and **not** a hash: the prop animate
/// starts a rolling index at `frame_id % 7` and advances it by one per prop,
/// which comes to `(frame_id + prop_index) % 7`. The index advances even for a
/// prop that was skipped because it had already been animated this frame.
///
/// For a fixed prop the index advances by exactly one per frame, so with a
/// constant `dt` every prop accumulates the same total over any seven frames
/// and there is no long-term drift. With a variable `dt` they do drift apart,
/// because each weights a different frame's `dt` by a different factor.
#[must_use]
pub fn prop_jitter(frame_id: u64, prop_index: usize) -> f32 {
    let index = frame_id
        .wrapping_add(prop_index as u64)
        .checked_rem(PROP_JITTER.len() as u64)
        .unwrap_or(0);
    // `index < 7` by construction; the fallback can never be reached.
    PROP_JITTER
        .get(usize::try_from(index).unwrap_or(0))
        .copied()
        .unwrap_or(1.0)
}

/// The scattered-foliage animation-rate jitter table: four factors, a
/// **different** table from [`PROP_JITTER`], for the props the map manager's
/// animate drives (each the `f32` nearest its decimal; a test pins the bits).
pub const FOLIAGE_JITTER: [f32; 4] = [1.0, 1.01, 0.99, 1.005];

/// The jitter multiplier for the `ordinal`-th scattered prop
/// the map manager's animate advances on frame `frame_id`, counting from
/// 1.
///
/// Not [`prop_jitter`]'s rule. The function seeds a counter with the frame
/// id and **pre-increments** it for each prop it actually advances -- one not
/// already stamped with this frame and, in the main view, inside the keep
/// radius -- then reads `table[counter & 3]`. A skipped prop does not move
/// the counter (`prop_jitter`'s index moves for every prop).
#[must_use]
pub fn foliage_jitter(frame_id: u64, ordinal: usize) -> f32 {
    let index = frame_id.wrapping_add(ordinal as u64) & 3;
    FOLIAGE_JITTER
        .get(usize::try_from(index).unwrap_or(0))
        .copied()
        .unwrap_or(1.0)
}

/// The model animate's seconds-to-ticks conversion: `(long)(seconds * 100000.0f)`,
/// **truncated toward zero**, not rounded.
///
/// The truncation discards up to 10 microseconds per model per frame — about
/// 0.06 % at 60 fps — which partly cancels the jitter table's +3 %, netting
/// roughly +2.9 % fast. Rounding instead of truncating is a silent drift, and
/// getting the scale wrong is a 100x error.
///
/// Rust's `as i64` saturates where C's cast is undefined; that divergence is
/// only reachable with a `dt` above ~92 000 seconds, and saturating is the
/// better failure.
#[must_use]
pub fn seconds_to_ticks(seconds: f32) -> i64 {
    #[allow(
        clippy::cast_possible_truncation,
        reason = "truncation toward zero IS the client's conversion; see the doc comment"
    )]
    let ticks = (seconds * TICKS_PER_SECOND) as i64;
    ticks
}

/// One model instance's emitter clock: an integer 10-microsecond accumulator
/// with a 5-millisecond release gate.
///
/// The clock is **per model instance**, not global, so two models can sit
/// indefinitely out of phase with each other. That is behaviour to reproduce,
/// not an artefact to smooth over.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct ModelClock {
    accumulated_ticks: i64,
}

impl ModelClock {
    /// A clock at rest.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            accumulated_ticks: 0,
        }
    }

    /// Ticks banked but not yet released.
    #[must_use]
    pub const fn accumulated_ticks(self) -> i64 {
        self.accumulated_ticks
    }

    /// Banks `ticks` and returns the `dt` in seconds to advance the model's
    /// clouds with — or `None` if the gate has not opened, in which case
    /// **nothing** about any cloud changes this frame.
    ///
    /// On release the accumulator resets to zero: the client does not carry a
    /// remainder forward, so the released `dt` is the whole banked interval.
    pub fn advance(&mut self, ticks: i64) -> Option<f32> {
        self.accumulated_ticks = self.accumulated_ticks.saturating_add(ticks);
        if self.accumulated_ticks < ADVANCE_GATE_TICKS {
            return None;
        }
        #[allow(
            clippy::cast_precision_loss,
            reason = "the client's own (float)accum conversion; a tick count large enough to lose precision is already a multi-hour stall"
        )]
        let dt = self.accumulated_ticks as f32 * TICK_SECONDS;
        self.accumulated_ticks = 0;
        Some(dt)
    }

    /// The whole prop path in one call: jitter the frame delta, quantise it,
    /// bank it, and return the released `dt` if the gate opened.
    ///
    /// Feeding `dt_seconds == 0.0` is a **clean, fully state-preserving
    /// pause**: `ticks` is zero, the accumulator does not move, and even if
    /// the gate were already open the cloud's own `advance` exact-compares
    /// `dt == 0.0` and returns untouched. Use that for loading screens rather
    /// than inventing a pause flag.
    pub fn advance_prop(
        &mut self,
        dt_seconds: f32,
        frame_id: u64,
        prop_index: usize,
    ) -> Option<f32> {
        let jittered = dt_seconds * prop_jitter(frame_id, prop_index);
        self.advance(seconds_to_ticks(jittered))
    }
}

#[cfg(test)]
// Every float compared here is a stated constant or an exact product of one.
// Exactness is the assertion.
#[allow(clippy::float_cmp)]
mod tests {
    use super::{
        ADVANCE_GATE_TICKS, FOLIAGE_JITTER, ModelClock, PROP_JITTER, TICK_SECONDS,
        TICKS_PER_SECOND, foliage_jitter, prop_jitter, seconds_to_ticks,
    };

    /// The decimals in [`PROP_JITTER`] round to exactly these `f32` bits: a
    /// retyped decimal that rounds elsewhere fails here.
    #[test]
    fn the_prop_jitter_decimals_are_the_stated_bits() {
        let bits = PROP_JITTER.map(f32::to_bits);
        assert_eq!(
            bits,
            [
                0x3f80_0000,
                0x3f85_1eb8,
                0x3f81_47ae,
                0x3f86_6666,
                0x3f82_8f5c,
                0x3f87_ae14,
                0x3f83_d70a,
            ]
        );
    }

    /// **The foliage table is its own** (four entries, bits pinned), and it is
    /// indexed by a counter seeded with the frame and bumped before each
    /// advanced prop: not the prop table, not `% 7`, not counted from 0.
    #[test]
    fn the_foliage_jitter_is_its_own_four_entry_table() {
        let bits = FOLIAGE_JITTER.map(f32::to_bits);
        assert_eq!(bits, [0x3f80_0000, 0x3f81_47ae, 0x3f7d_70a4, 0x3f80_a3d7]);
        // Frame 0: the first advanced prop reads entry 1, the fourth entry 0.
        assert_eq!(foliage_jitter(0, 1), FOLIAGE_JITTER[1]);
        assert_eq!(foliage_jitter(0, 4), FOLIAGE_JITTER[0]);
        assert_eq!(foliage_jitter(6, 1), FOLIAGE_JITTER[3], "(6 + 1) & 3 = 3");
        let _ = foliage_jitter(u64::MAX, usize::MAX);
    }

    #[test]
    fn the_jitter_index_rolls_by_frame_plus_prop_not_by_prop_alone() {
        // The mechanism, stated as a test: neighbouring props on one frame
        // get *different* multipliers (that is the de-phasing), and one prop
        // across frames cycles with period 7 (that is why there is no drift).
        assert_ne!(prop_jitter(0, 0).to_bits(), prop_jitter(0, 1).to_bits());
        assert_eq!(prop_jitter(0, 1).to_bits(), prop_jitter(1, 0).to_bits());
        for prop in 0..3 {
            assert_eq!(
                prop_jitter(0, prop).to_bits(),
                prop_jitter(7, prop).to_bits()
            );
        }
        // And it never panics at the wrapping edges.
        let _ = prop_jitter(u64::MAX, usize::MAX);
    }

    #[test]
    fn seconds_to_ticks_truncates_toward_zero_at_ten_microseconds() {
        assert_eq!(TICKS_PER_SECOND, 100_000.0);
        assert_eq!(seconds_to_ticks(1.0), 100_000);
        assert_eq!(seconds_to_ticks(0.016_666_6), 1666);
        // 1.99 ticks truncates to 1, it does not round to 2.
        assert_eq!(seconds_to_ticks(1.99e-5), 1);
        assert_eq!(seconds_to_ticks(0.0), 0);
        assert_eq!(seconds_to_ticks(-1.99e-5), -1, "truncation is toward zero");
    }

    #[test]
    fn the_gate_holds_everything_below_five_milliseconds() {
        assert_eq!(ADVANCE_GATE_TICKS, 500);
        let mut clock = ModelClock::new();
        // 4.99 ms: banked, not released.
        assert_eq!(clock.advance(499), None);
        assert_eq!(clock.accumulated_ticks(), 499);
        // One more tick opens it, and the released dt is the WHOLE bank.
        let dt = clock.advance(1).unwrap();
        assert_eq!(dt.to_bits(), (500.0_f32 * TICK_SECONDS).to_bits());
        assert_eq!(clock.accumulated_ticks(), 0, "no remainder is carried");
    }

    #[test]
    fn at_two_hundred_hertz_the_gate_opens_every_frame_and_below_it_does_not() {
        // 200 fps: exactly 500 ticks per frame, so every frame releases.
        let mut clock = ModelClock::new();
        for _ in 0..10 {
            assert!(clock.advance(seconds_to_ticks(1.0 / 200.0)).is_some());
        }
        // 400 fps: 250 ticks per frame, so every OTHER frame releases.
        let mut clock = ModelClock::new();
        let released: Vec<bool> = (0..10)
            .map(|_| clock.advance(seconds_to_ticks(1.0 / 400.0)).is_some())
            .collect();
        assert_eq!(
            released,
            vec![
                false, true, false, true, false, true, false, true, false, true
            ]
        );
    }

    #[test]
    fn a_zero_delta_is_a_state_preserving_pause() {
        let mut clock = ModelClock::new();
        assert!(clock.advance_prop(0.004, 0, 0).is_none());
        let banked = clock.accumulated_ticks();
        assert!(banked > 0);
        for frame in 0..100 {
            assert!(clock.advance_prop(0.0, frame, 0).is_none());
        }
        assert_eq!(
            clock.accumulated_ticks(),
            banked,
            "a zero delta must not move the accumulator at all"
        );
    }

    #[test]
    fn the_prop_path_runs_about_three_percent_fast() {
        // Jitter (+3%) minus the tick truncation (-0.06% at 60 fps) nets to
        // roughly +2.9%. This is the number a "clean" implementation without
        // the table would be missing.
        let frame_dt = 1.0_f32 / 60.0;
        let mut clock = ModelClock::new();
        let mut total = 0.0_f32;
        let frames = 700_u64;
        for frame in 0..frames {
            if let Some(dt) = clock.advance_prop(frame_dt, frame, 0) {
                total += dt;
            }
        }
        #[allow(clippy::cast_precision_loss, reason = "700 is exact in f32")]
        let wall = frame_dt * frames as f32;
        let ratio = total / wall;
        assert!(
            (1.025..=1.031).contains(&ratio),
            "expected ~1.029x wall clock, got {ratio}"
        );
    }
}
