//! GWToolbox's `FlagHero` hotkey kind
//! (`Windows/Hotkeys/HotkeyFlagHero.cpp` `Execute` 67–130, settings 14–60):
//! in an explorable area, hero `n` (1-based; 0 = all) is unflagged when its
//! flag is placed, else flagged at the player's position plus `distance`
//! at `degree` off the reference direction — toward the selected living
//! target, or the player's facing without one.
//!
//! The orders go through [`crate::maps::compass::flags::FlagContext::order`]
//! (`CtoS 26` / `27`; `(+∞, +∞)` removes a flag), the compass's own path.
//!
//! As written, kept: the party flag counts as placed only when both its
//! coordinates are non-zero and one is finite (`allflag.x != 0 &&
//! allflag.y != 0 && (!isinf(x) || !isinf(y))`); a hero's when one is
//! finite; the reference angle is `atan(dx == 0 ? dy : dy / dx)`, plus π
//! for `dx < 0`, plus 2π for `dx > 0 && dy < 0`; the point is `player +
//! distance · (cos(ref − deg), sin(ref − deg))`. A hero number past the
//! heroes sends nothing.
//!
//! Source: behaviour transcribed from GWToolbox++.

use std::f32::consts::PI;

use crate::maps::compass::flags::{FlagContext, FlagOrder, NO_POINT};

/// `HotkeyFlagHero`'s hero bound (`DrawSettings` clamps to 0..=11).
pub const MAX_HERO: u32 = 11;

/// The reference direction, radians: toward `target` from `player` when
/// there is one, else `facing`.
#[must_use]
pub fn reference(player: [f32; 2], facing: f32, target: Option<[f32; 2]>) -> f32 {
    let Some([tx, ty]) = target else {
        return facing;
    };
    let (dx, dy) = (tx - player[0], ty - player[1]);
    let mut r = (if dx == 0.0 { dy } else { dy / dx }).atan();
    if dx < 0.0 {
        r += PI;
    } else if dx > 0.0 && dy < 0.0 {
        r += 2.0 * PI;
    }
    r
}

/// `Execute`'s orders for `hero` (0 all, 1.. a hero), the player at
/// `player` facing `facing` (radians), the selection's living `target`
/// (`None` without one, or when it is the player), `degree` and
/// `distance`. Empty outside an explorable area ([`FlagContext::order`]).
#[must_use]
pub fn orders(
    ctx: &FlagContext<'_>,
    hero: u32,
    (player, facing, target): ([f32; 2], f32, Option<[f32; 2]>),
    degree: f32,
    distance: f32,
) -> Vec<FlagOrder> {
    let Ok(slot) = u8::try_from(hero) else {
        return Vec::new();
    };
    if hero == 0 {
        let p = ctx.party;
        if p.x != 0.0 && p.y != 0.0 && (!p.x.is_infinite() || !p.y.is_infinite()) {
            return ctx.order(0, NO_POINT).into_iter().collect();
        }
    } else {
        if usize::from(slot) > ctx.heroes.len() {
            return Vec::new();
        }
        let p = ctx.point(slot);
        if !p.x.is_infinite() || !p.y.is_infinite() {
            return ctx.order(slot, NO_POINT).into_iter().collect();
        }
    }
    let r = reference(player, facing, target) - degree * PI / 180.0;
    let pos = crate::maps::transform::GamePos {
        x: player[0] + distance * r.cos(),
        y: player[1] + distance * r.sin(),
    };
    ctx.order(slot, pos).into_iter().collect()
}

#[cfg(test)]
mod tests;
