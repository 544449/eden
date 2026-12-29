//! GWToolbox's "Gather Inventories"
//! (`Windows/AccountInventoryWindow.cpp`, `origin/dev` `090f4ef59`): the
//! scan that plays every character of the account once so the Account
//! Inventory (`super`) holds each one's bags.
//!
//! | GWToolbox | Here |
//! |---|---|
//! | `InventoryScanner` 500–536: `Begin` only from `None`, `Set` restarts the stage clock only on a change | [`Gather`] |
//! | `Update` `Start` 1600–1614: the playing character first in the queue, then every available one but a `PvP` character or one in a map `ShouldDisableToolbox` refuses; popped from the back | [`Gather::begin`] |
//! | `ShouldDisableToolbox` (`GWToolbox.cpp` 777–781): `GetIsPvP \|\| GetIsGuildHall` (GWCA `Map.h` 130–131: `flags & 0x40001`, `flags & 0x800000`) | [`toolbox_disabled`] |
//! | `NextCharacter` 1615–1630: an empty queue ends it (`SaveToFiles`, "Inventory scan completed"); else `Reroll(name, false, false, true, false)` | [`Gather::step`]: [`Step::Done`], [`Step::Switch`] |
//! | `WaitForCharacterLoad` 1631–1645: the current player is the one asked | [`Gather::step`] with [`Seen`] |
//! | `TIMER_DIFF(stage_set_at) > 10000` → `Cancel` 1592–1595 | [`STAGE_TIMEOUT`], [`Step::TimedOut`] |
//!
//! **Not built:** the heroes' pass (`WaitForEmptyParty`, `WaitForHeroLoad`,
//! `DoRestoreHeroes` 1646–1683: leave the party, add each unlocked hero, kick
//! them, add the old ones back): Eden's snapshot has no hero bags, so the scan
//! sends no party message.
//!
//! **OURS:**
//! - a character already playing is not played again (GWToolbox's
//!   `ignore_current_character` logs out and back in): its snapshot is the
//!   world's;
//! - the stage clock restarts when the asked character's world is shown
//!   ([`Gather::arrived`]; GWToolbox's runs from the `Reroll` call, through
//!   character select and the load), as Eden's reroll does;
//! - the character is "loaded" once the world read its inventory
//!   ([`Seen::captured`]): GWToolbox's next character waits on the heroes'
//!   pass, Eden's on the snapshot.
//!
//! Nothing here sends: [`Step::Switch`] is the composition root's reroll
//! (the logout dialog's Character Select, `CtoS 8`, then the screens' Play,
//! the character select order), asked only after the player's own press.
//!
//! Source: behaviour transcribed from GWToolbox++ (MIT) and GWCA. The two area masks are
//! GWCA `Map.h` values.

use std::time::{Duration, Instant};

use crate::pregame::CharacterCard;

#[cfg(test)]
mod tests;

/// `TIMER_DIFF(stage_set_at) > 10000`.
pub const STAGE_TIMEOUT: Duration = Duration::from_secs(10);
/// GWCA `AreaInfo::GetIsPvP`: `flags & 0x40001`.
pub const AREA_PVP: u32 = 0x4_0001;
/// GWCA `AreaInfo::GetIsGuildHall`: `flags & 0x800000`.
pub const AREA_GUILD_HALL: u32 = 0x80_0000;

/// `ShouldDisableToolbox(map)`: the zone row's flags say `PvP` or a guild
/// hall; `None` (no row) is not refused (`m && …`).
#[must_use]
pub const fn toolbox_disabled(area_flags: Option<u32>) -> bool {
    match area_flags {
        Some(f) => f & AREA_PVP != 0 || f & AREA_GUILD_HALL != 0,
        None => false,
    }
}

/// `InventoryScanner::Stage` past `Start` (the heroes' stages not built).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// The next character, or the end.
    NextCharacter,
    /// The asked character's world and snapshot.
    WaitForCharacterLoad,
}

/// What the world sees this frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Seen {
    /// `GetIsMapLoaded && !IsLoadingScreenShown`.
    pub ready: bool,
    /// The playing character's card in the scan's roster.
    pub playing: Option<usize>,
    /// The world read the playing character's inventory into the snapshot.
    pub captured: bool,
}

/// What the scan asks now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Play this card of the roster (`Reroll`, no travel back, no rejoin).
    Switch(usize),
    /// The queue is empty: save, "Inventory scan completed".
    Done,
    /// A stage outlived [`STAGE_TIMEOUT`]: the scan stops.
    TimedOut,
}

/// One scan: the cards still to play (popped from the back), the card
/// asked, the stage and its clock. Card indices only: no name is kept or
/// logged.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gather {
    queue: Vec<usize>,
    current: Option<usize>,
    stage: Stage,
    set_at: Instant,
}

impl Gather {
    /// `Start`: `playing` first, then every other card of `cards` that is
    /// not a `PvP` character and whose map `area_flags` does not refuse;
    /// `None` when `playing` is not a card.
    #[must_use]
    pub fn begin(
        cards: &[CharacterCard],
        playing: usize,
        area_flags: &dyn Fn(u16) -> Option<u32>,
        now: Instant,
    ) -> Option<Self> {
        if playing >= cards.len() {
            return None;
        }
        let mut queue = vec![playing];
        queue.extend(cards.iter().enumerate().filter_map(|(i, c)| {
            let skip = toolbox_disabled(area_flags(c.last_outpost)) || c.is_pvp;
            (i != playing && !skip).then_some(i)
        }));
        Some(Self {
            queue,
            current: None,
            stage: Stage::NextCharacter,
            set_at: now,
        })
    }

    /// `Set(stage)`: the clock restarts only on a change.
    fn set(&mut self, stage: Stage, now: Instant) {
        if self.stage != stage {
            self.stage = stage;
            self.set_at = now;
        }
    }

    /// The stage.
    #[must_use]
    pub const fn stage(&self) -> Stage {
        self.stage
    }

    /// The card asked last.
    #[must_use]
    pub const fn current(&self) -> Option<usize> {
        self.current
    }

    /// The cards still to play.
    #[must_use]
    pub fn remaining(&self) -> usize {
        self.queue.len()
    }

    /// The asked character's world is shown: the stage clock restarts
    /// (module docs, OURS).
    pub fn arrived(&mut self, now: Instant) {
        self.set_at = now;
    }

    /// `Update` for one frame: the timeout first (even while loading), then
    /// nothing until the map is ready; the next card, or the end; the asked
    /// card's snapshot, then the next.
    pub fn step(&mut self, seen: Seen, now: Instant) -> Option<Step> {
        if now.saturating_duration_since(self.set_at) > STAGE_TIMEOUT {
            return Some(Step::TimedOut);
        }
        if !seen.ready {
            return None;
        }
        match self.stage {
            Stage::NextCharacter => {
                let Some(next) = self.queue.pop() else {
                    return Some(Step::Done);
                };
                self.current = Some(next);
                self.set(Stage::WaitForCharacterLoad, now);
                (seen.playing != Some(next)).then_some(Step::Switch(next))
            }
            Stage::WaitForCharacterLoad => {
                if seen.playing == self.current && seen.captured {
                    self.set(Stage::NextCharacter, now);
                }
                None
            }
        }
    }
}
