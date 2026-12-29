//! Gadgets (agent view type `0x200`): flag stands, levers, obelisks — an agent whose
//! model is its class's file and whose sequence follows the server's state
//! word, not a character's animation states.
//!
//! | Here | What it is |
//! |---|---|
//! | `AgentKinds::insert_gadget` | the gadget class (`263`): class row = `{fileId, scale %}` |
//! | the model and its scale | the model of `class.fileId`, scaled by `byte · 0.01` unless 100 |
//! | [`GadgetClock::new`] | a new gadget: sequence `0x36f05e31`, at its end |
//! | [`GadgetClock::set_state`] | `277` → the gadget state: bit 0 → activate, else deactivate |
//!
//! Activate `(state)`: sequence `0x35e6ae29` (none: nothing changes), flags
//! `(state & 8 ? 0 : 4) | (state & 2 ? 0 : 3)`. Deactivate `(state)`: `0x36f05e31`, else id
//! `0`, flags `(state & 8 ? 0 : 4) | (state & 4 ? 0 : 3)`; neither found: nothing changes.
//! Flags: `1` start at the end, `2` no cross-fade, `4` one-shot
//! (`eden_assets::model::SEQUENCE_FLAG_*`).
//!
//! **Not here**: the random pick among several sequences of one id (Eden takes the first); the
//! activate trigger timed at the sequence's trigger offset; the state word's unselectable bit
//! `0x20`.
//!
//! No part is hidden by a state change: the clip's visibility tracks hide them
//! (`AgentScene::vis_latch`). `274` / `276` are [`GadgetPaint`]s
//! (`AgentKinds::gadget_colour`).

use eden_assets::model::{SequencePlayback, Skeleton};

/// The deactivated (idle) sequence id.
pub const SEQUENCE_DEACTIVATED: u32 = 0x36f0_5e31;
/// The activated sequence id (`Activate`).
pub const SEQUENCE_ACTIVATED: u32 = 0x35e6_ae29;
/// `Deactivate`'s second choice: sequence id `0`.
pub const SEQUENCE_ZERO: u32 = 0;
/// A new gadget's flags: start at the end, no cross-fade, one-shot.
pub const CREATE_FLAGS: u32 = 7;

/// The state word's bit 0 activates, clear deactivates.
pub const STATE_ACTIVE: u32 = 0x1;
/// `Activate`: set, the clip plays from its start (else flags `3`).
pub const STATE_PLAY_ACTIVATE: u32 = 0x2;
/// `Deactivate`: set, the clip plays from its start (else flags `3`).
pub const STATE_PLAY_DEACTIVATE: u32 = 0x4;
/// Set, the clip loops (else flags `4`, one-shot).
pub const STATE_LOOP: u32 = 0x8;
/// The flags a clear play bit adds: start at the end, no cross-fade.
const AT_END: u32 = 3;
/// The flag a clear loop bit adds: one-shot.
const ONE_SHOT: u32 = 4;

/// The sequence ids a state word installs, in order of preference, and its
/// flags.
#[must_use]
pub fn state_sequence(state: u32) -> (&'static [u32], u32) {
    let once = if state & STATE_LOOP == 0 { ONE_SHOT } else { 0 };
    if state & STATE_ACTIVE != 0 {
        let at_end = if state & STATE_PLAY_ACTIVATE == 0 {
            AT_END
        } else {
            0
        };
        (&[SEQUENCE_ACTIVATED], once | at_end)
    } else {
        let at_end = if state & STATE_PLAY_DEACTIVATE == 0 {
            AT_END
        } else {
            0
        };
        (&[SEQUENCE_DEACTIVATED, SEQUENCE_ZERO], once | at_end)
    }
}

/// The first of `ids` the table `table` holds, as its index (Eden takes the first of a run).
#[must_use]
pub fn find_sequence(table: &[u32], ids: &[u32]) -> Option<usize> {
    ids.iter()
        .find_map(|id| table.iter().position(|&s| s == *id))
}

/// A new gadget's sequence: the deactivated id, else the table's first.
#[must_use]
pub fn create_sequence(table: &[u32]) -> Option<usize> {
    super::link::link_sequence(table, Some(SEQUENCE_DEACTIVATED))
}

/// The last colour message on a gadget agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GadgetPaint {
    /// `274 SetColor`: the gadget's colour.
    Colour(u8),
    /// `276 SetTeam`: the gadget's team, by the team token.
    Team(u32),
}

/// One gadget's sequence clock.
#[derive(Debug, Clone, Default)]
pub struct GadgetClock {
    /// The state last applied.
    state: Option<u32>,
    flags: u32,
    play: Option<SequencePlayback>,
}

/// The skeleton's sequence ids in table order.
fn sequence_ids(skeleton: &Skeleton<'_>) -> Vec<u32> {
    (0..skeleton.sequence_count())
        .filter_map(|i| skeleton.sequence(i).map(eden_assets::model::Sequence::id))
        .collect()
}

impl GadgetClock {
    /// A new gadget's clock ([`CREATE_FLAGS`] on [`SEQUENCE_DEACTIVATED`]).
    #[must_use]
    pub fn new(skeleton: Option<&Skeleton<'_>>) -> Self {
        let mut clock = Self {
            flags: CREATE_FLAGS,
            ..Self::default()
        };
        if let Some(s) = skeleton {
            clock.install(s, create_sequence(&sequence_ids(s)), CREATE_FLAGS);
        }
        clock
    }

    /// A clock playing sequence `id` (else the table's first) under `flags` from the start, and
    /// no state: a ground item's pose (`super::ground_item::GROUND_SEQUENCE`).
    #[must_use]
    pub fn with_sequence(skeleton: Option<&Skeleton<'_>>, id: u32, flags: u32) -> Self {
        let mut clock = Self {
            flags,
            ..Self::default()
        };
        if let Some(s) = skeleton {
            let index = super::link::link_sequence(&sequence_ids(s), Some(id));
            clock.install(s, index, flags);
        }
        clock
    }

    fn install(&mut self, skeleton: &Skeleton<'_>, index: Option<usize>, flags: u32) {
        let Some(sequence) = index
            .and_then(|i| u32::try_from(i).ok())
            .and_then(|i| skeleton.sequence(i))
        else {
            return;
        };
        // A one-frame clip is held at its tick (the ground item's `0x303e5306`).
        if let Some(play) =
            SequencePlayback::start(sequence, flags).or_else(|| SequencePlayback::hold(sequence))
        {
            self.play = Some(play);
            self.flags = flags;
        }
    }

    /// Applies a state word: a new word (re)installs its sequence; the same word again changes
    /// nothing.
    pub fn set_state(&mut self, skeleton: Option<&Skeleton<'_>>, state: u32) {
        if self.state == Some(state) {
            return;
        }
        self.state = Some(state);
        let Some(s) = skeleton else {
            return;
        };
        let (ids, flags) = state_sequence(state);
        let index = find_sequence(&sequence_ids(s), ids);
        self.install(s, index, flags);
    }

    /// Advances by `dt_ticks` under the installed flags.
    pub fn advance(&mut self, dt_ticks: i32) {
        if let Some(play) = self.play.as_mut() {
            play.advance(dt_ticks, self.flags);
        }
    }

    /// The tick to pose at, `None` for the rest pose.
    #[must_use]
    pub fn tick(&self) -> Option<i32> {
        self.play.map(|play| play.tick())
    }
}

#[cfg(test)]
mod tests;
