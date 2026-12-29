//! The clocks a scrolling texture reads.
//!
//! The client times each texture-animation channel by one of two clocks:
//!
//! * **bit 27 set** -- the global model clock modulo the
//!   channel's period. It gains `(int)(dt * 100000)` once a frame, for every
//!   model alike ([`UvClocks::global_ticks`]).
//! * **bit 27 clear** -- the time of the instance's current sequence, **the same
//!   one the bone tracks read**, unwrapped. It starts at the sequence's start,
//!   then advances and loops (`eden_assets::model::SequencePlayback`). A new
//!   sequence restarts it at that sequence's start ([`UvClocks::restart`]). The
//!   cross-fade needs a second sequence, which a placed prop does not get until
//!   the server sends one.
//!
//! Each placed instance's `dt` is scaled by a fixed jitter table **before** it
//! is truncated to ticks (`(long)(dt * 100000.0f)`), so the instances drift
//! apart (`eden_particles::clock`, the one copy):
//!
//! * a map prop: `prop_jitter(frame, prop index)`, the 7-entry table;
//! * a scattered prop: `foliage_jitter(frame, ordinal)`, the 4-entry table, the
//!   ordinal counting the props advanced this frame.
//!
//! Only props in the client's working set are advanced, so a culled prop's
//! sequence time pauses. The caller's `kept` decides it: for a map prop,
//! eden-cli passes the client's own set (the client's culling step,
//! `crate::map_content::vis::MapVis::working_cells`); for a scattered prop, Eden's box against
//! the frustum stands in for the chunk culling (its chunk's plane bit, footprint mask), which is
//! not wired here. Eden's foliage ordinal walks its clocks in placement order; the client walks
//! its chunk working set, whose order Eden does not reproduce, so the entry each scattered prop
//! gets on a frame is the client's rule over a different list.
//!
//! A prop the map viewer poses per frame (`crate::props::animation`) keeps its
//! own `SequencePlayback`, and the caller reads that one instead.

use std::collections::BTreeMap;

use eden_assets::model::{PROP_DEFAULT_FLAGS, SequencePlayback};
use eden_particles::clock::{foliage_jitter, prop_jitter, seconds_to_ticks};

use crate::part_stages::{NO_SEQUENCE_TICK, model_clock_ticks};
use crate::props::animation::Bounds;

/// What a clock belongs to: a placed instance, by its index in its list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Placed {
    /// A map prop: its index in the map's prop array (the jitter phase).
    Prop(usize),
    /// A scattered (zone) prop: its index in the scatter placement list.
    Foliage(usize),
    /// A pregame scene model, by its ordinal in the chapter's
    /// models. The client animates it by the frame's own `dt`, unjittered, so
    /// its sequence-time channels (Chapter 3's cloud dome) run.
    Scene(usize),
}

/// One placed instance's sequence clock.
#[derive(Debug, Clone, Copy, PartialEq)]
struct InstanceClock {
    placed: Placed,
    playback: Option<SequencePlayback>,
    /// Advanced from the frame after its first (`crate::props::animation`'s
    /// rule: the clock starts on the frame after the first pose).
    started: bool,
    bounds: Bounds,
    /// What its animation `dt` is multiplied by ([`UvClocks::set_rate`]); `1.0`
    /// unless set.
    rate: f32,
}

/// The global model clock and every placed instance's sequence clock.
#[derive(Debug, Clone, Default)]
pub struct UvClocks {
    global: u64,
    frame: u64,
    clocks: Vec<InstanceClock>,
    by_placed: BTreeMap<Placed, usize>,
    /// The seconds the last frame was held at; `None` when it was not.
    held: Option<f32>,
}

impl UvClocks {
    /// The clock of `placed`, made at `seed` (its model's
    /// [`crate::part_stages::UvAnims::seed`]) the first time it is named;
    /// `bounds` grows its culling box. Returns its handle.
    pub fn clock_for(
        &mut self,
        placed: Placed,
        seed: Option<SequencePlayback>,
        bounds: Bounds,
    ) -> usize {
        if let Some(&at) = self.by_placed.get(&placed) {
            if let Some(clock) = self.clocks.get_mut(at) {
                grow(&mut clock.bounds, bounds);
            }
            return at;
        }
        let at = self.clocks.len();
        self.clocks.push(InstanceClock {
            placed,
            playback: seed,
            started: false,
            bounds,
            rate: 1.0,
        });
        self.by_placed.insert(placed, at);
        at
    }

    /// `placed`'s sequence clock steps by `rate × dt`, its caller
    /// handing in a scaled `dt` (Chapter 1's sky at `0.05`,
    /// `crate::scene::pregame_time_scale`); the global model clock is not
    /// touched. `false` when `placed` has no clock.
    pub fn set_rate(&mut self, placed: Placed, rate: f32) -> bool {
        let Some(clock) = self
            .by_placed
            .get(&placed)
            .and_then(|&at| self.clocks.get_mut(at))
        else {
            return false;
        };
        clock.rate = rate;
        true
    }

    /// The global model clock, in ticks.
    #[must_use]
    pub const fn global_ticks(&self) -> u64 {
        self.global
    }

    /// Clock `clock`'s sequence time, or [`NO_SEQUENCE_TICK`] for a model with
    /// no playable sequence.
    #[must_use]
    pub fn sequence_tick(&self, clock: usize) -> i32 {
        self.clocks
            .get(clock)
            .and_then(|c| c.playback)
            .map_or(NO_SEQUENCE_TICK, |play| play.tick())
    }

    /// One frame of `dt` seconds: the global clock advances; each instance
    /// clock `kept(what it belongs to, its box)` keeps advances by its
    /// jittered, truncated step.
    pub fn advance(&mut self, dt: f32, mut kept: impl FnMut(Placed, Bounds) -> bool) {
        self.held = None;
        self.global = self.global.saturating_add(model_clock_ticks(dt));
        let frame = self.frame;
        self.frame = self.frame.wrapping_add(1);
        let mut ordinal = 0_usize;
        for clock in &mut self.clocks {
            if !kept(clock.placed, clock.bounds) {
                continue;
            }
            // Counted whether or not it steps: the client advances it.
            let scale = jitter(clock.placed, frame, &mut ordinal) * clock.rate;
            if clock.started {
                step(clock, dt, scale);
            }
            clock.started = true;
        }
    }

    /// Every clock `seconds` from its start, in 60 Hz frames, culling
    /// nothing: the headless shot's `EDEN_ANIM_T`, as
    /// `PropAnimation::prime` steps the posed props. Held there already, only
    /// the clocks made since are stepped.
    pub fn hold(&mut self, seconds: f32) {
        let again = self.held.replace(seconds) == Some(seconds);
        let made: Vec<bool> = self.clocks.iter().map(|clock| !clock.started).collect();
        if again && !made.contains(&true) {
            return;
        }
        self.global = model_clock_ticks(seconds);
        // Counted frames: an f32 remainder past 2^19 s never shrank.
        for dt in crate::props::animation::prime_steps(seconds) {
            let frame = self.frame;
            self.frame = self.frame.wrapping_add(1);
            let mut ordinal = 0_usize;
            for (clock, &made) in self.clocks.iter_mut().zip(&made) {
                let scale = jitter(clock.placed, frame, &mut ordinal) * clock.rate;
                if again && !made {
                    continue;
                }
                step(clock, dt, scale);
                clock.started = true;
            }
        }
    }

    /// `placed` starts a new sequence: its clock restarts at `playback`.
    pub fn restart(&mut self, placed: Placed, playback: Option<SequencePlayback>) {
        if let Some(clock) = self
            .by_placed
            .get(&placed)
            .and_then(|&at| self.clocks.get_mut(at))
        {
            clock.playback = playback;
        }
    }
}

/// The jitter a clock's `dt` is scaled by on `frame`. `ordinal` counts the
/// scattered props advanced so far this frame (pre-incremented, as the
/// client's counter is).
fn jitter(placed: Placed, frame: u64, ordinal: &mut usize) -> f32 {
    match placed {
        Placed::Prop(index) => prop_jitter(frame, index),
        Placed::Foliage(_) => {
            *ordinal = ordinal.saturating_add(1);
            foliage_jitter(frame, *ordinal)
        }
        Placed::Scene(_) => 1.0,
    }
}

/// Steps the sequence time by one jittered frame: `(long)(dt * jitter *
/// 100000.0f)`.
fn step(clock: &mut InstanceClock, dt: f32, scale: f32) {
    if let Some(play) = clock.playback.as_mut() {
        let ticks = seconds_to_ticks(dt * scale);
        let ticks = i32::try_from(ticks).unwrap_or(if ticks < 0 { i32::MIN } else { i32::MAX });
        play.advance(ticks, PROP_DEFAULT_FLAGS);
    }
}

fn grow((min, max): &mut Bounds, (lo, hi): Bounds) {
    for ((m, x), (l, h)) in min
        .iter_mut()
        .zip(max.iter_mut())
        .zip(lo.into_iter().zip(hi))
    {
        *m = m.min(l);
        *x = x.max(h);
    }
}

#[cfg(test)]
mod tests;
