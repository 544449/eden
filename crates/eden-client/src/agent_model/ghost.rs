//! The agent view's **ghosts**: free-standing,
//! animated models no agent owns — the walk-target marker, the effect
//! ghosts and the hero and party flags ([`super::world_flags`]).
//!
//! [`GhostList::create`], [`GhostList::advance`] (the trigger clock and the
//! animation), a ghost's destroy trigger and [`GhostList::destroy`] port the
//! client's ghost create and initialize, its trigger queue, its ghost render
//! (the model animate) and its ghost destroy.
//!
//! # The ghost's initialize `(sequence, duration)`
//!
//! ```text
//! index = the sequence's first index, else 0 (sequence count; count 0 -> index 0)
//! duration == 0 -> duration = the sequence's length (sequence data: f32(ticks) * 1e-5)
//!                   sequence-index set (model, index, 6) one-shot, no cross-fade
//! otherwise -> sequence-index set (model, index, 2) looping, no cross-fade
//! duration == INFINITY -> no trigger: the ghost lives until destroyed
//! otherwise -> trigger queue schedule (0xc, duration): destroy at clock + duration
//! ```
//!
//! **Its lifetime is the trigger queue's clock, not the animation's.** The
//! queue's clock is one global: the advance `(dt)` adds `dt`; the schedule stamps a
//! trigger `f32(f32(clock) + duration)`; a trigger fires once `time <= clock`.
//! The destroy trigger (`0xc`) calls the ghost's callback (the walk target's
//! destroy clears its slot), asks the model's stop-emitting for a tail —
//! taken as `0` (assumed) — and destroys it.
//!
//! # What is not here
//!
//! - Ghost creation flags other than the walk target's `2` (follow an agent
//!   `0x40`/`0x80`, face `0x100`, an arc agent, a scale): no producer of them
//!   exists in Eden yet.
//! - The list's insertion end (head or tail of the list) is not known; it
//!   decides only the draw order of ghosts in the same band. Assumed: creation
//!   order.
//! - The order of advancing the trigger queue and drawing the ghosts within a
//!   frame: here a ghost whose trigger fires is gone before it is drawn
//!   (assumed).
//! - **The queue walk.** The client's advance takes the priority queue's
//!   head and **stops at the first trigger not due**, so a
//!   NaN-time trigger at the head would starve every later one; here each
//!   ghost is tested on its own. The two agree for finite times.
//!
//! # Precision
//!
//! The advance rounds the clock's sum to `f32`; a NaN time never fires. The
//! schedule: `f32(f32(clock) + duration)`. The length: ticks times
//! `(double)1e-5f` → `f32`, [`super::AgentModel::sequence_seconds`]'s. The
//! initialize: `duration == 0` is exact (a NaN takes the looping arm), and so
//! is `== INFINITY` (a NaN schedules a trigger that never fires).
//!
//! A ghost casts no shadow.

/// The sequence a ghost plays ([`GhostList::create`]).
pub use eden_assets::model::Sequence;
use eden_assets::model::{SEQUENCE_FLAG_NO_CROSSFADE, SEQUENCE_FLAG_ONE_SHOT, SequencePlayback};
use eden_particles::clock::seconds_to_ticks;

use super::world_flags::{FlagModelLoad, WorldFlags};
use crate::maps::compass::flags::FLAG_SLOTS;

/// The initialize's install for a zero duration: one-shot, no
/// cross-fade (sequence-index set `(…, 6)`).
pub const GHOST_SEQUENCE_ONE_SHOT: u32 = SEQUENCE_FLAG_NO_CROSSFADE | SEQUENCE_FLAG_ONE_SHOT;

/// The initialize's install for any other duration: looping, no
/// cross-fade (sequence-index set `(…, 2)`).
pub const GHOST_SEQUENCE_LOOP: u32 = SEQUENCE_FLAG_NO_CROSSFADE;

/// The trigger clock, seconds (about 9 h), at which the next advance starts it
/// again from zero: its f32 step there is 3.9 ms, so a 500 fps frame still
/// moves it; at twice that a 300 fps frame no longer would.
const GHOST_CLOCK_REBASE_SECONDS: f32 = 32_768.0;

/// The duration that means "the sequence's own length, played once".
pub const DURATION_SEQUENCE: f32 = 0.0;

/// The duration that means "until destroyed" (no trigger; a flag's).
pub const DURATION_FOREVER: f32 = f32::INFINITY;

/// A new ghost's facing, `(1, 0)`.
pub const GHOST_DIRECTION: [f32; 2] = [1.0, 0.0];

/// A linked model's world transform, three rows of a 3x4: the parent's
/// action-point frame (`AgentScene::point_frame`).
pub type LinkFrame = [[f32; 4]; 3];

/// How far above the water surface a water ghost
/// stands. The ghost's position update, with the ghost's
/// flag `8`: `z = water level - 0.5` after the agent's position is copied (the
/// game's up is `-Z`).
pub const WATER_SURFACE_LIFT: f32 = 0.5;

/// A frame's translation.
const fn frame_origin(frame: &LinkFrame) -> [f32; 3] {
    [frame[0][3], frame[1][3], frame[2][3]]
}

/// A ghost's frame at `at`, as the agent view draws
/// a ghost: facing `turned` (a [`GhostList::set_direction`]), else `+y`
/// (the identity rotation), at scale 1 ([`super::Placement::root`]).
#[must_use]
pub fn ghost_frame(at: [f32; 3], turned: Option<[f32; 2]>) -> LinkFrame {
    super::Placement {
        position: at,
        facing: turned.unwrap_or([0.0, 1.0]),
        scale: 1.0,
    }
    .root()
    .rows
}

/// One ghost's handle; never reused within a list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GhostId(pub u32);

/// The tick a sequence that will not play holds: a local one-frame window
/// (`start == end`) poses at its one frame.
fn held_tick(sequence: Option<&Sequence>, playback: Option<&SequencePlayback>) -> Option<i32> {
    let s = sequence.filter(|s| playback.is_none() && s.is_local())?;
    (s.start() == s.end()).then_some(s.start())
}

/// One ghost.
#[derive(Debug, Clone, PartialEq)]
pub struct Ghost {
    /// The model's `.dat` file id.
    pub model_file_id: u32,
    /// Where it stands, fixed at create (only a following ghost moves).
    pub position: [f32; 3],
    /// Its facing: `(1, 0)` at create.
    pub direction: [f32; 2],
    /// [`GHOST_SEQUENCE_ONE_SHOT`] or [`GHOST_SEQUENCE_LOOP`].
    pub sequence_flags: u32,
    /// The sequence it plays (its placed sounds' window,
    /// [`GhostList::sound_windows`]).
    sequence: Option<Sequence>,
    /// The sequence clock, or `None` when the model has no playable
    /// sequence (it then draws its rest pose).
    playback: Option<SequencePlayback>,
    /// A one-frame sequence's tick (`start == end`, which
    /// [`SequencePlayback::start`] refuses): the model holds that frame. The
    /// arrow's flight sequence `0xf60d3909` (file 8502) is one, at 6666; its
    /// rest pose points the arrow backwards.
    held: Option<i32>,
    /// The destroy trigger's time on the list's clock; `None`: no trigger.
    destroy_at: Option<f32>,
    /// The destroy started: the trigger at [`Ghost::destroy_at`] is `0xb`
    /// (destroy final), not `0xc` (destroy start).
    stopping: bool,
    /// The ghost's follow-agent `(agent)`, with Eden's
    /// stand-in for a model link at a point ([`GhostList::follow`]).
    follow: Option<(u32, Option<u32>)>,
    /// Followed at a point: the frame the model is drawn under in place of
    /// `position` and `direction` (the model link: the point's frame, or the
    /// parent's by the child's skeleton class flags, `link::child_frame`).
    frame: Option<LinkFrame>,
    /// The ghost's flag `8` ([`GhostList::set_water`]):
    /// a following ghost stands [`WATER_SURFACE_LIFT`] above the water.
    water: bool,
    /// Set by [`GhostList::set_direction`]: the ghost's render then turns the
    /// model to `direction`.
    directed: bool,
}

impl Ghost {
    /// Its facing once [`GhostList::set_direction`] turned it; `None`: the
    /// model as it was created (no rotation).
    #[must_use]
    pub const fn turned(&self) -> Option<[f32; 2]> {
        if self.directed {
            Some(self.direction)
        } else {
            None
        }
    }

    /// The frame it is drawn under when linked at a point.
    #[must_use]
    pub const fn link_frame(&self) -> Option<LinkFrame> {
        self.frame
    }

    /// The agent it follows and the point on it, if any.
    #[must_use]
    pub const fn following(&self) -> Option<(u32, Option<u32>)> {
        self.follow
    }

    /// The tick to pose it at (`None`: the rest pose).
    #[must_use]
    pub fn tick(&self) -> Option<i32> {
        self.playback.map(|play| play.tick()).or(self.held)
    }

    /// The sequence it plays, if any.
    #[must_use]
    pub const fn sequence(&self) -> Option<&Sequence> {
        self.sequence.as_ref()
    }

    /// The destroy trigger's time, if it has one.
    #[must_use]
    pub const fn destroy_at(&self) -> Option<f32> {
        self.destroy_at
    }
}

/// The agent view's ghost list and the trigger queue's clock.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct GhostList {
    ghosts: Vec<(GhostId, Ghost)>,
    created: u32,
    /// The trigger queue's clock, seconds; started again from zero past
    /// [`GHOST_CLOCK_REBASE_SECONDS`].
    clock: f32,
    /// The last [`GhostList::advance`]'s sound windows.
    sound_windows: Vec<(GhostId, i32, i32)>,
    /// The flag slots' ghosts ([`GhostList::sync_flags`]).
    flags: WorldFlags,
}

impl GhostList {
    /// Creates a ghost `(model, …, duration, position)`, with its
    /// initialization (module docs): `sequence` is the model's sequence the
    /// ghost plays — its first of the requested id, else index 0, as the caller
    /// resolved it — and `length_s` that sequence's length
    /// ([`super::AgentModel::sequence_seconds`], `0.0` when the model has none:
    /// the ghost then goes on the next advance).
    pub fn create(
        &mut self,
        model_file_id: u32,
        position: [f32; 3],
        duration: f32,
        sequence: Option<&Sequence>,
        length_s: f32,
    ) -> GhostId {
        #[allow(clippy::float_cmp, reason = "the client's exact equality")]
        let one_shot = duration == DURATION_SEQUENCE;
        let (duration, sequence_flags) = if one_shot {
            (length_s, GHOST_SEQUENCE_ONE_SHOT)
        } else {
            (duration, GHOST_SEQUENCE_LOOP)
        };
        let playback = sequence.and_then(|s| SequencePlayback::start(s, sequence_flags));
        let held = held_tick(sequence, playback.as_ref());
        #[allow(clippy::float_cmp, reason = "the client's exact equality")]
        let destroy_at = (duration != DURATION_FOREVER).then_some(self.clock + duration);
        self.created = self.created.wrapping_add(1);
        let id = GhostId(self.created);
        self.ghosts.push((
            id,
            Ghost {
                model_file_id,
                position,
                direction: GHOST_DIRECTION,
                sequence_flags,
                sequence: sequence.copied(),
                playback,
                held,
                destroy_at,
                stopping: false,
                follow: None,
                frame: None,
                water: false,
                directed: false,
            },
        ));
        id
    }

    /// A model placed by its owner each frame ([`GhostList::place`]): its
    /// `sequence` played once (sequence set `(…, 6)`), no destroy trigger
    /// (the projectile's model; the owner destroys it).
    pub fn create_placed(
        &mut self,
        model_file_id: u32,
        frame: LinkFrame,
        sequence: Option<&Sequence>,
    ) -> GhostId {
        let id = self.create(
            model_file_id,
            frame_origin(&frame),
            DURATION_FOREVER,
            sequence,
            0.0,
        );
        if let Some((_, ghost)) = self.ghosts.iter_mut().find(|(held, _)| *held == id) {
            ghost.sequence_flags = GHOST_SEQUENCE_ONE_SHOT;
            ghost.playback =
                sequence.and_then(|s| SequencePlayback::start(s, GHOST_SEQUENCE_ONE_SHOT));
            ghost.held = held_tick(sequence, ghost.playback.as_ref());
        }
        self.place(id, frame);
        id
    }

    /// Ghost `id` is drawn under `frame` from now on.
    pub fn place(&mut self, id: GhostId, frame: LinkFrame) {
        if let Some((_, ghost)) = self.ghosts.iter_mut().find(|(held, _)| *held == id) {
            ghost.position = frame_origin(&frame);
            ghost.frame = Some(frame);
        }
    }

    /// The ghost's set-direction (the next render turns the model).
    pub fn set_direction(&mut self, id: GhostId, direction: [f32; 2]) {
        if let Some((_, ghost)) = self.ghosts.iter_mut().find(|(held, _)| *held == id) {
            ghost.direction = direction;
            ghost.directed = true;
        }
    }

    /// Ghost `id` follows `agent` (at its action point `point` when given):
    /// [`GhostList::follow`] moves it each frame.
    pub fn set_follow(&mut self, id: GhostId, agent: u32, point: Option<u32>) {
        if let Some((_, ghost)) = self.ghosts.iter_mut().find(|(held, _)| *held == id) {
            ghost.follow = Some((agent, point));
        }
    }

    /// Ghost `id` stands on the water while it follows
    /// (the ghost's flag `8`, [`WATER_SURFACE_LIFT`]).
    pub fn set_water(&mut self, id: GhostId) {
        if let Some((_, ghost)) = self.ghosts.iter_mut().find(|(held, _)| *held == id) {
            ghost.water = true;
        }
    }

    /// The ghost's position update for every following ghost: `locate(agent,
    /// point, model file)` is where it stands now and, at a point, the frame
    /// it is drawn under; `None` (the agent gone) keeps the last.
    ///
    /// One on the agent (no point) is framed at its
    /// position ([`ghost_frame`]): drawn under its own placement, its model
    /// animates at its own sequence (the ghost's render → the model animate;
    /// `AgentScene::set_placed`, its particles carried), not as an agent
    /// whose idle plays the wading effect's first clip (the moving one: it
    /// ripples standing still). A water ghost's
    /// height is then the surface's, `water_level` ([`WATER_SURFACE_LIFT`]
    /// above it; no water: as located).
    pub fn follow(
        &mut self,
        water_level: Option<f32>,
        locate: impl Fn(u32, Option<u32>, u32) -> Option<([f32; 3], Option<LinkFrame>)>,
    ) {
        for (_, ghost) in &mut self.ghosts {
            if let Some((agent, point)) = ghost.follow
                && let Some((mut at, mut frame)) = locate(agent, point, ghost.model_file_id)
            {
                if point.is_none() && frame.is_none() {
                    frame = Some(ghost_frame(at, ghost.turned()));
                }
                if let (true, Some(level)) = (ghost.water, water_level) {
                    at[2] = level - WATER_SURFACE_LIFT;
                    if let Some(rows) = frame.as_mut() {
                        rows[2][3] = at[2];
                    }
                }
                ghost.position = at;
                ghost.frame = frame;
            }
        }
    }

    /// The ghost's sequence set `(ghost, id)`:
    /// the model's sequence set `(model, id, 0)`, the clip looping from its start
    /// (the cross-fade flag 0 asks for is not modelled); the caller resolved
    /// `sequence` (the first of the id). Its destroy trigger stays.
    pub fn set_sequence(&mut self, id: GhostId, sequence: Option<&Sequence>) {
        if let Some((_, ghost)) = self.ghosts.iter_mut().find(|(held, _)| *held == id) {
            ghost.sequence_flags = GHOST_SEQUENCE_LOOP;
            ghost.sequence = sequence.copied();
            ghost.playback = sequence.and_then(|s| SequencePlayback::start(s, GHOST_SEQUENCE_LOOP));
            ghost.held = held_tick(sequence, ghost.playback.as_ref());
        }
    }

    /// Destroys ghost `id`; `false` for a ghost already gone.
    pub fn destroy(&mut self, id: GhostId) -> bool {
        let before = self.ghosts.len();
        self.ghosts.retain(|(held, _)| *held != id);
        self.ghosts.len() != before
    }

    /// The ghost's destroy start
    /// for ghost `id`, whose emitters the caller stopped
    /// (the model's stop-emitting, `tail` = its longest particle life left). A
    /// `tail` of 0 destroys it now (the ghost's clear); otherwise it lives on
    /// for `tail` seconds of the list's clock (schedule `(0xb, tail)` →
    /// destroy final) so its last particles fade out. Returns whether it still
    /// lives.
    pub fn retire(&mut self, id: GhostId, tail: f32) -> bool {
        #[allow(clippy::float_cmp, reason = "the client's `!= 0.0`")]
        if tail == 0.0 {
            self.destroy(id);
            return false;
        }
        let clock = self.clock;
        let Some((_, ghost)) = self.ghosts.iter_mut().find(|(held, _)| *held == id) else {
            return false;
        };
        ghost.destroy_at = Some(clock + tail);
        ghost.stopping = true;
        true
    }

    /// One frame of `dt` seconds with no particles to wait for: every
    /// destroy start takes a tail of 0 ([`GhostList::advance_with`]).
    pub fn advance(&mut self, dt: f32) -> Vec<GhostId> {
        self.advance_with(dt, |_| 0.0)
    }

    /// One frame of `dt` seconds: the trigger clock moves and every due
    /// destroy trigger fires, then each survivor's sequence advances
    /// (the model animate).
    ///
    /// A timed ghost's trigger is `0xc` (scheduled at its creation as `(0xc,
    /// duration)`, the sequence's length for a one-shot), so its firing is the
    /// start of its destruction: the callback (its id is returned, in list
    /// order, after the ghosts whose tail ended), then the model stops emitting
    /// — `stop(id)`, the caller's, gives the longest particle life left — and
    /// [`GhostList::retire`] with that tail: 0 clears it now, else it lives on
    /// until its final destruction, when its last particles fade out. One rule
    /// for every ghost (the splash, the walk marker, a projectile's), as the
    /// client's.
    pub fn advance_with(&mut self, dt: f32, mut stop: impl FnMut(GhostId) -> f32) -> Vec<GhostId> {
        // An f32 clock grows coarse as it runs (after about 36 hours a frame's
        // `dt` no longer moves it): it starts again from zero, every trigger
        // kept the same time ahead.
        if self.clock >= GHOST_CLOCK_REBASE_SECONDS {
            let shift = self.clock;
            self.clock = 0.0;
            for (_, ghost) in &mut self.ghosts {
                if let Some(time) = ghost.destroy_at.as_mut() {
                    *time -= shift;
                }
            }
        }
        self.clock += dt;
        let clock = self.clock;
        let mut fired = Vec::new();
        // Fires on `time <= clock`; a NaN never does.
        let due = |g: &Ghost| g.destroy_at.is_some_and(|time| time <= clock);
        // Final destruction: the tail ran out (its id is returned too: a ghost
        // retired outside this call, the wading effect's, ends here).
        self.ghosts.retain(|(id, g)| {
            let end = g.stopping && due(g);
            if end {
                fired.push(*id);
            }
            !end
        });
        let starting: Vec<GhostId> = self
            .ghosts
            .iter()
            .filter(|(_, g)| !g.stopping && due(g))
            .map(|(id, _)| *id)
            .collect();
        for id in starting {
            fired.push(id);
            let tail = stop(id);
            self.retire(id, tail.max(0.0));
        }
        let ticks = i32::try_from(seconds_to_ticks(dt.max(0.0))).unwrap_or(i32::MAX);
        self.sound_windows.clear();
        for (id, ghost) in &mut self.ghosts {
            if let Some(play) = ghost.playback.as_mut() {
                let t0 = play.tick();
                play.advance(ticks, ghost.sequence_flags);
                if let Some(seq) = ghost.sequence {
                    push_sound_windows(&mut self.sound_windows, *id, &seq, t0, play.tick());
                }
            }
        }
        fired
    }

    /// The last [`GhostList::advance`]'s sound windows: each ghost whose
    /// clock moved, with `[from, to)` in ticks after its sequence window's
    /// start — what animating the ghost's model reaches in the model's sound
    /// windows, as `AgentAnimator::sound_windows` is for an agent.
    #[must_use]
    pub fn sound_windows(&self) -> &[(GhostId, i32, i32)] {
        &self.sound_windows
    }

    /// Ghost `id`, if it is alive.
    #[must_use]
    pub fn get(&self, id: GhostId) -> Option<&Ghost> {
        self.ghosts
            .iter()
            .find(|(held, _)| *held == id)
            .map(|(_, ghost)| ghost)
    }

    /// Every ghost, in draw order.
    pub fn iter(&self) -> impl Iterator<Item = (GhostId, &Ghost)> + '_ {
        self.ghosts.iter().map(|(id, ghost)| (*id, ghost))
    }

    /// How many are alive.
    #[must_use]
    pub fn len(&self) -> usize {
        self.ghosts.len()
    }

    /// Whether none are.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.ghosts.is_empty()
    }

    /// World teardown (the ghost clean-up): every ghost goes, the clock stays.
    pub fn clear(&mut self) {
        self.ghosts.clear();
        self.flags = WorldFlags::default();
    }

    /// The flags' ghosts brought to `points` ([`WorldFlags::sync`]).
    pub fn sync_flags(
        &mut self,
        points: &[Option<[f32; 2]>; FLAG_SLOTS],
        altitude: impl Fn([f32; 2]) -> f32,
        model: impl FnMut(u32) -> FlagModelLoad,
    ) {
        let mut flags = self.flags;
        flags.sync(self, points, altitude, model);
        self.flags = flags;
    }

    /// The flag slots' ghosts.
    #[must_use]
    pub const fn flags(&self) -> &WorldFlags {
        &self.flags
    }
}

/// The sequence time advance's sound windows for a clock that moved `t0 →
/// t1` in `seq`: `[t0, t1)`; a wrap plays `[t0, end)` then `[loop, t1)`; a
/// clock that did not move (a one-shot held at its end) plays nothing.
/// Ticks are taken from the window's start (`AgentAnimator`'s rule).
pub(super) fn push_sound_windows<K: Copy>(
    out: &mut Vec<(K, i32, i32)>,
    id: K,
    seq: &Sequence,
    t0: i32,
    t1: i32,
) {
    let rel = |t: i32| t.saturating_sub(seq.start());
    if t1 > t0 {
        out.push((id, rel(t0), rel(t1)));
    } else if t1 < t0 {
        out.push((id, rel(t0), rel(seq.end())));
        out.push((id, rel(seq.loop_point()), rel(t1)));
    }
}

#[cfg(test)]
mod tests;
