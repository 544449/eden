//! GWToolbox's faction warning: in a challenge or elite-mission
//! outpost of the Luxons or the Kurzicks, a chat warning when the earned
//! faction reaches N % of its cap, or when the other side's is larger.
//! **OURS** in Eden: local only, nothing is sent.
//!
//! | Here | GWToolbox (`origin/dev` `090f4ef59`, `GameSettings.cpp`) |
//! |---|---|
//! | [`DEFAULT_PERCENT`], the switch | `Settings::faction_warn_percent = true`, `faction_warn_percent_amount = 75` (`GameSettings.h:120`–`:121`); the row `:1934`–`:1941` |
//! | [`FactionWarn::check`] | `FactionEarnedCheckAndWarn` `:2018`–`:2071`, called each frame (`:2099`) |
//! | [`LUXON_MAPS`], [`KURZICK_MAPS`] | `luxon_maps` / `kurzick_maps` `:2039`–`:2040` |
//!
//! The rule: off → nothing. Not in an outpost → forget the check (a later
//! outpost checks again). Once per outpost: wait until the caps and the
//! Kurzick total are known (`!max_luxon || !total_earned_kurzick` returns
//! and retries), clamp N to 0..=100, and in a Luxon (Kurzick) map compare
//! `100 × current / max` with N: at or above → "earned is X of Y"; else, if
//! the other side's current is over 4999 and over this side's → "the other
//! is greater".
//!
//! The values (the same as the Hero window's Factions page,
//! `eden_ui::game::hero_window::pages`): current Kurzick is character stat 1,
//! current Luxon 3, the earned Kurzick total 2; the caps are stats `234`
//! (Kurzick) and `235` (Luxon), the page's rows 0 and 1. The map ids are GWCA's
//! `MapID`s (checked by `faction_warn::retail`).
//!
//! Source: transcribed from GWToolbox++ `GameSettings.{h,cpp}`
//! (`origin/dev` `090f4ef59`).

#[cfg(test)]
mod retail;
#[cfg(test)]
mod tests;

/// `faction_warn_percent_amount`'s default.
pub const DEFAULT_PERCENT: u32 = 75;
/// The setting's bound (`std::clamp(…, 0, 100)`).
pub const MAX_PERCENT: u32 = 100;
/// "Greater" needs more than this much of the other faction (`> 4999`).
const OTHER_FLOOR: u32 = 4999;

/// The character stats the rule reads.
pub mod stat {
    /// Current Kurzick faction.
    pub const KURZICK: usize = 1;
    /// The Kurzick total earned.
    pub const KURZICK_TOTAL: usize = 2;
    /// Current Luxon faction.
    pub const LUXON: usize = 3;
}

/// Maps of the Luxon side (`The_Deep`, `The_Jade_Quarry_Luxon_outpost`,
/// `Fort_Aspenwood_Luxon_outpost`, `Zos_Shivros_Channel`, `The_Aurios_Mines`).
pub const LUXON_MAPS: [u32; 5] = [307, 295, 293, 273, 234];
/// …of the Kurzick side (`Urgozs_Warren`, `The_Jade_Quarry_Kurzick_outpost`,
/// `Fort_Aspenwood_Kurzick_outpost`, `Altrumm_Ruins`, `Amatz_Basin`).
pub const KURZICK_MAPS: [u32; 5] = [266, 296, 294, 272, 230];

/// A faction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// Kurzick.
    Kurzick,
    /// Luxon.
    Luxon,
}

/// What the rule reads this frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FactionState {
    /// In an outpost (`InstanceType::Outpost`).
    pub outpost: bool,
    /// The map (`GetMapID`).
    pub map: Option<u32>,
    /// Current Kurzick, current Luxon (stats 1 and 3).
    pub current: [u32; 2],
    /// The Kurzick total earned (stat 2).
    pub kurzick_total: u32,
    /// The caps: Kurzick (`234`), Luxon (`235`); 0 unknown.
    pub max: [u32; 2],
}

/// A warning to print.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Warning {
    /// `"%s faction earned is %d of %d"`.
    Earned {
        /// The map's side.
        side: Side,
        /// Its current faction.
        current: u32,
        /// Its cap.
        max: u32,
    },
    /// `"%s faction earned is greater than %s"`: the other side's.
    Greater {
        /// The side whose faction is greater.
        other: Side,
    },
}

/// The check's state (`faction_checked`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FactionWarn {
    checked: bool,
}

/// `pair`'s value for `side` (`[Kurzick, Luxon]`).
const fn of(pair: [u32; 2], side: Side) -> u32 {
    let [kurzick, luxon] = pair;
    match side {
        Side::Kurzick => kurzick,
        Side::Luxon => luxon,
    }
}

impl FactionWarn {
    /// `FactionEarnedCheckAndWarn` with the switch `on` and N `percent`.
    pub fn check(&mut self, on: bool, percent: u32, s: &FactionState) -> Option<Warning> {
        if !on {
            return None;
        }
        if !s.outpost {
            self.checked = false;
            return None;
        }
        if self.checked {
            return None;
        }
        self.checked = true;
        if of(s.max, Side::Luxon) == 0 || s.kurzick_total == 0 {
            self.checked = false;
            return None;
        }
        let percent = percent.min(MAX_PERCENT);
        let map = s.map?;
        let (side, other) = if LUXON_MAPS.contains(&map) {
            (Side::Luxon, Side::Kurzick)
        } else if KURZICK_MAPS.contains(&map) {
            (Side::Kurzick, Side::Luxon)
        } else {
            return None;
        };
        let current = of(s.current, side);
        let max = of(s.max, side);
        let other_current = of(s.current, other);
        // `100.0f * current / max >= amount`, in floats as GWToolbox's (a
        // zero cap is infinity or NaN there: at or above any N, or never).
        #[allow(clippy::cast_precision_loss, reason = "GWToolbox's own float math")]
        let pct = 100.0_f32 * current as f32 / max as f32;
        #[allow(clippy::cast_precision_loss, reason = "0..=100")]
        if pct >= percent as f32 {
            Some(Warning::Earned { side, current, max })
        } else if other_current > OTHER_FLOOR && other_current > current {
            Some(Warning::Greater { other })
        } else {
            None
        }
    }
}
