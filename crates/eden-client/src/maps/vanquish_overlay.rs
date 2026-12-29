//! The Vanquish overlay's model (a mod, GWToolbox++'s
//! `VanquishMapOverlayWidget`): the foe tracker.
//!
//! Every update (the caller's, at most 30 a second as GWToolbox; in every
//! explorable area, the overlay on or off - **OURS**):
//!
//! | here | `VanquishMapOverlayWidget.cpp` (`upstream/dev` `9d5777f14`) |
//! |---|---|
//! | a new map load empties the tracker ([`VanquishTracker::update`]'s `load`) | `:695-700` keys on (map id, instance type); a per-load generation is **OURS** |
//! | nothing updates while the player is dead, nor on the first update alive again | `:706-709` (`Allies` = agent type test mask `0x901`) |
//! | a present agent the `Enemies` mask (`0x2008`, the client's agent type test) rejects, or a spirit (`0x4000`) / minion (`0x100`), is dropped | `:727-736` (GWCA `NPC::IsSpirit` / `IsMinion`) |
//! | a present foe with a position not finite keeps its last state | `:738` (`isnan`; Eden also skips `±Inf`, the game's invalid position, **OURS**) |
//! | a present foe is `Alive` at its position and facing | `:739-742` |
//! | an absent `Alive` foe turns `Stale` once the player is within 4500 of its last position, tested every update | `:716-725`, `:744-754` |
//! | the nearest tracked foe (alive or stale) by straight distance | `NavigateToClosestEnemy` `:653-672` |
//!
//! Source: rules transcribed from GWToolbox++
//! `Widgets/VanquishMapOverlayWidget.cpp` (MIT). The agent type test masks are the
//! client's; the spirit (`0x4000`) and minion (`0x100`) bits remain GWCA
//! `NPC::IsSpirit` / `IsMinion` values.

use std::collections::{BTreeMap, BTreeSet};

use crate::agent_text::filter::{CharType, char_test_type, show_mask};
use crate::target_bar::class_flag;

pub mod draw;
pub mod grid;
pub mod nav;
#[cfg(test)]
mod tests;

/// `GW::Constants::Range::Compass`.
pub const COMPASS_RANGE: f32 = 5000.0;
/// `STALE_CHECK_RANGE`: an absent foe turns stale once the player is this
/// close to its last position.
pub const STALE_RANGE: f32 = COMPASS_RANGE * 0.9;
/// `TargetFilter::Enemies` (`Include_Enemy | Exclude_DeadEnemy`) as a
/// An agent type test mask.
pub const ENEMIES_MASK: u32 = show_mask::FOES_EXPLORABLE;
/// `TargetFilter::Allies` (`Include_Ally | Accept_Player | Exclude_DeadAlly`).
pub const ALLIES_MASK: u32 = 0x901;
/// The class flags GWToolbox does not track: spirits and minions.
pub const NOT_TRACKED: u32 = class_flag::SPIRIT | class_flag::MINION;

/// One agent of the session world at this update.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FoeSample {
    /// The agent id.
    pub id: u32,
    /// Its game position.
    pub pos: [f32; 2],
    /// Its facing, radians (`rotation_angle`).
    pub facing: f32,
    /// Its agent type test inputs.
    pub ty: CharType,
}

/// A tracked foe's state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FoeState {
    /// Present, or absent while the player was never near its last place.
    Alive,
    /// Absent, its last place seen by the player: last known.
    Stale,
}

/// One tracked foe.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TrackedFoe {
    /// Its last game position.
    pub pos: [f32; 2],
    /// Its last facing, radians.
    pub facing: f32,
    /// Alive or stale.
    pub state: FoeState,
}

/// The player is dead: its character fails the `Allies` mask.
#[must_use]
pub const fn player_dead(own: &CharType) -> bool {
    !char_test_type(ALLIES_MASK, own)
}

/// The foes seen in this instance.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VanquishTracker {
    foes: BTreeMap<u32, TrackedFoe>,
    load: Option<u64>,
    was_dead: bool,
}

impl VanquishTracker {
    /// One update: `load` the map load's generation, `player` its position
    /// (`None`: no player, nothing changes), `player_dead`
    /// ([`player_dead`]), `samples` every agent present.
    pub fn update(
        &mut self,
        load: u64,
        player: Option<[f32; 2]>,
        player_dead: bool,
        samples: &[FoeSample],
    ) {
        if self.load != Some(load) {
            self.foes.clear();
            self.load = Some(load);
            self.was_dead = false;
        }
        let Some(player) = player else {
            return;
        };
        if player_dead {
            self.was_dead = true;
            return;
        }
        if std::mem::take(&mut self.was_dead) {
            return;
        }
        let mut present = BTreeSet::new();
        for s in samples {
            present.insert(s.id);
            let tracked =
                char_test_type(ENEMIES_MASK, &s.ty) && s.ty.class_flags & NOT_TRACKED == 0;
            if !tracked {
                self.foes.remove(&s.id);
                continue;
            }
            if !(s.pos[0].is_finite() && s.pos[1].is_finite()) {
                continue;
            }
            self.foes.insert(
                s.id,
                TrackedFoe {
                    pos: s.pos,
                    facing: s.facing,
                    state: FoeState::Alive,
                },
            );
        }
        for (id, foe) in &mut self.foes {
            if foe.state == FoeState::Alive
                && !present.contains(id)
                && distance_sq(player, foe.pos) < STALE_RANGE * STALE_RANGE
            {
                foe.state = FoeState::Stale;
            }
        }
    }

    /// The tracked foes by agent id.
    #[must_use]
    pub const fn foes(&self) -> &BTreeMap<u32, TrackedFoe> {
        &self.foes
    }

    /// `(alive, stale)`.
    #[must_use]
    pub fn counts(&self) -> (usize, usize) {
        let alive = self
            .foes
            .values()
            .filter(|f| f.state == FoeState::Alive)
            .count();
        (alive, self.foes.len().saturating_sub(alive))
    }

    /// The tracked foe (alive or stale) nearest `player` by straight
    /// distance; `None` with none.
    #[must_use]
    pub fn nearest(&self, player: [f32; 2]) -> Option<[f32; 2]> {
        self.foes
            .values()
            .map(|f| (distance_sq(player, f.pos), f.pos))
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, pos)| pos)
    }
}

/// The squared distance from `a` to `b`.
fn distance_sq(a: [f32; 2], b: [f32; 2]) -> f32 {
    let (dx, dy) = (a[0] - b[0], a[1] - b[1]);
    dx * dx + dy * dy
}

/// The mission map's count label (`DrawEnemyCountLabel` `:785-827`):
/// `alive`, ` (+stale?)` when any are stale, ` / N remaining` when the map
/// has vanquish data (`killed > 0 || to_kill > 0`); `N remaining` alone with
/// no foe located; `None` with nothing to say. The template and its three
/// numbers (`%num1%` alive, `%num2%` stale, `%num3%` remaining).
#[must_use]
pub fn label(
    (alive, stale): (usize, usize),
    (killed, to_kill): (u32, u32),
) -> Option<(crate::eden_text::EdenText, [u32; 3])> {
    use crate::eden_text::EdenText as T;
    let has_data = to_kill > 0 || killed > 0;
    let nums = [
        u32::try_from(alive).unwrap_or(u32::MAX),
        u32::try_from(stale).unwrap_or(u32::MAX),
        to_kill,
    ];
    let text = match (alive > 0 || stale > 0, stale > 0, has_data) {
        (true, false, false) => T::VanquishLabelAlive,
        (true, true, false) => T::VanquishLabelStale,
        (true, false, true) => T::VanquishLabelAliveRemaining,
        (true, true, true) => T::VanquishLabelStaleRemaining,
        (false, _, true) if to_kill > 0 => T::VanquishLabelRemaining,
        _ => return None,
    };
    Some((text, nums))
}
