//! The hero and party flags in the world: each placed flag of the compass's
//! eight slots ([`crate::maps::compass::flags::FlagSlots`]) is a standing
//! ghost of its slot's model, at the flag's `(x, y)` on the map's height,
//! facing the ghost default at scale 1 and looping its model's first
//! sequence for as long as it stands ([`DURATION_FOREVER`]).
//!
//! A flag that moves loses its ghost and gets a new one at the new place (it
//! is not moved in place); a flag cleared (`(+∞, +∞)`) loses its ghost. A new
//! instance clears the compass's slots and so every flag here; the list's
//! teardown ([`GhostList::clear`]) drops them with every other ghost.

use super::ghost::{DURATION_FOREVER, GhostId, GhostList, Sequence};
use crate::maps::compass::flags::FLAG_SLOTS;

/// The party flag's model (slot 0).
pub const PARTY_FLAG_MODEL: u32 = 0x3E2E2;

/// Hero 1's flag model, also worn by heroes 4 to 7.
pub const HERO_1_FLAG_MODEL: u32 = 0x3E2E7;

/// Hero 2's flag model.
pub const HERO_2_FLAG_MODEL: u32 = 0x3E2E8;

/// Hero 3's flag model.
pub const HERO_3_FLAG_MODEL: u32 = 0x3E2E9;

/// The model of flag slot `slot`: 0 the party, 1 to 3 their heroes' own,
/// 4 to 7 hero 1's.
#[must_use]
pub const fn flag_model(slot: usize) -> u32 {
    match slot {
        0 => PARTY_FLAG_MODEL,
        2 => HERO_2_FLAG_MODEL,
        3 => HERO_3_FLAG_MODEL,
        _ => HERO_1_FLAG_MODEL,
    }
}

/// A flag model's state when a flag wants it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FlagModelLoad {
    /// Still loading: the flag waits and is tried again on the next sync.
    Loading,
    /// Loaded: its first sequence (looped) and that sequence's length.
    Loaded {
        /// The model's sequence at index 0, if it has one.
        sequence: Option<Sequence>,
        /// That sequence's length, seconds.
        length: f32,
    },
    /// The model would not load: the flag stands with no ghost.
    Refused,
}

/// One slot's flag as drawn: its point and its ghost.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Held {
    point: [f32; 2],
    ghost: Option<GhostId>,
}

/// The eight flag slots' ghosts.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WorldFlags {
    slots: [Option<Held>; FLAG_SLOTS],
}

impl WorldFlags {
    /// Brings the ghosts to `points` (each slot's placed flag, `None` when it
    /// shows none): a slot whose point changed loses its ghost, and a placed
    /// one gets a new ghost of [`flag_model`] at `(x, y, altitude(x, y))`.
    /// `model` answers a flag model's load.
    pub fn sync(
        &mut self,
        ghosts: &mut GhostList,
        points: &[Option<[f32; 2]>; FLAG_SLOTS],
        altitude: impl Fn([f32; 2]) -> f32,
        mut model: impl FnMut(u32) -> FlagModelLoad,
    ) {
        for (slot, (held, want)) in self.slots.iter_mut().zip(points).enumerate() {
            #[allow(clippy::float_cmp, reason = "a flag moved is any other point")]
            if held.map(|h| h.point) == *want {
                continue;
            }
            if let Some(old) = held.take().and_then(|h| h.ghost) {
                ghosts.destroy(old);
            }
            let Some(point) = *want else {
                continue;
            };
            let file = flag_model(slot);
            let ghost = match model(file) {
                FlagModelLoad::Loading => continue,
                FlagModelLoad::Refused => None,
                FlagModelLoad::Loaded { sequence, length } => Some(ghosts.create(
                    file,
                    [point[0], point[1], altitude(point)],
                    DURATION_FOREVER,
                    sequence.as_ref(),
                    length,
                )),
            };
            *held = Some(Held { point, ghost });
        }
    }

    /// Every slot's ghost goes (a new instance).
    pub fn clear(&mut self, ghosts: &mut GhostList) {
        for held in &mut self.slots {
            if let Some(old) = held.take().and_then(|h| h.ghost) {
                ghosts.destroy(old);
            }
        }
    }

    /// Slot `slot`'s ghost, if its flag stands with one.
    #[must_use]
    pub fn ghost(&self, slot: usize) -> Option<GhostId> {
        self.slots
            .get(slot)
            .copied()
            .flatten()
            .and_then(|h| h.ghost)
    }
}

#[cfg(test)]
mod tests;
