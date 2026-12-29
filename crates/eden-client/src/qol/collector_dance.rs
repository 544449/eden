//! GWToolbox's "Apply Collector's Edition animations on player
//! dance" (`Modules/GameSettings.cpp` `OnAgentLoopingAnimation` 2273–2299,
//! hooked on `GenericValue` 28 at 1537–1539; setting 1836,
//! `GameSettings.h` 124 `collectors_edition_emotes` **on**).
//!
//! As written: on a `GenericValue` (`StoC 159`, a character notify) with value
//! id 28 (`0x1C`, the looping emote) for the controlled character, it first
//! emulates value id 23 (`0x17`, the emote flags latch) on the same agent, with
//! the emote's own id as the flags word — or `14` when the emote is `/dancenew`
//! (`0x43394f1d`) and the character's primary is an Assassin, Ritualist,
//! Dervish or Paragon. The client then plays the emote with those flags
//! (`crate::agent_model::emote_effects`): `14` is flags `2 | 4 | 8`.
//!
//! Nothing here sends: the latch is local, the client's own notify table.
//!
//! **OURS**: the `0x1C` taken is a dword (not a float) without a source agent,
//! which is how Eden's `AgentNotify` carries a 159.
//!
//! Source: behaviour transcribed from GWToolbox++ `GameSettings.cpp`
//! (`origin/dev`).

use crate::agent_model::emote_effects::{ASSASSIN, DANCE_NEW, DERVISH, PARAGON, RITUALIST};
use crate::casting::notify;

/// `pak2.value = 14` (`GameSettings.cpp` 2289): the Nightfall and Factions
/// flags (`2 | 4 | 8`).
pub const COLLECTOR_FLAGS: u32 = 14;

/// What `OnAgentLoopingAnimation` reads: the switch, the controlled agent
/// and its primary profession.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CollectorDance {
    /// `collectors_edition_emotes`.
    pub on: bool,
    /// `GetControlledCharacterId`.
    pub controlled: Option<u32>,
    /// `GetControlledCharacter->primary`.
    pub primary: Option<u8>,
}

impl CollectorDance {
    /// The `0x17` value to emulate before this notify, if any.
    #[must_use]
    pub fn latch(&self, id: u32, agent: u32, src: u32, value: u32, float: bool) -> Option<u32> {
        if !self.on || float || src != 0 || id != notify::EMOTE_LOOP {
            return None;
        }
        if self.controlled != Some(agent) {
            return None;
        }
        let collector = matches!(self.primary, Some(ASSASSIN | RITUALIST | DERVISH | PARAGON));
        Some(if value == DANCE_NEW && collector {
            COLLECTOR_FLAGS
        } else {
            value
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ME: u32 = 7;
    const WARRIOR: u8 = 1;

    fn on(primary: u8) -> CollectorDance {
        CollectorDance {
            on: true,
            controlled: Some(ME),
            primary: Some(primary),
        }
    }

    /// **YOUR LOOPING EMOTE GETS ITS OWN ID AS THE FLAGS**, `/dancenew` of
    /// the four campaign classes `14`; any other notify, agent or a switch
    /// off gets nothing.
    ///
    /// Fails when the `controlled` test is dropped.
    #[test]
    fn your_looping_emote_latches_its_flags_first() {
        let loop_id = notify::EMOTE_LOOP;
        assert_eq!(
            on(WARRIOR).latch(loop_id, ME, 0, 0x3193_9cbb, false),
            Some(0x3193_9cbb)
        );
        assert_eq!(
            on(WARRIOR).latch(loop_id, ME, 0, DANCE_NEW, false),
            Some(DANCE_NEW)
        );
        for p in [ASSASSIN, RITUALIST, DERVISH, PARAGON] {
            assert_eq!(on(p).latch(loop_id, ME, 0, DANCE_NEW, false), Some(14));
        }
        assert_eq!(
            on(PARAGON).latch(loop_id, ME + 1, 0, DANCE_NEW, false),
            None
        );
        assert_eq!(
            on(PARAGON).latch(notify::EMOTE, ME, 0, DANCE_NEW, false),
            None
        );
        assert_eq!(on(PARAGON).latch(loop_id, ME, 0, DANCE_NEW, true), None);
        let off = CollectorDance {
            on: false,
            ..on(PARAGON)
        };
        assert_eq!(off.latch(loop_id, ME, 0, DANCE_NEW, false), None);
    }
}
