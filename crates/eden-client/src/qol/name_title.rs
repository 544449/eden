//! The name tag's title line: the client's rule, and GWToolbox's lockpick line
//! over it.
//!
//! - **The client** (only for a hovered tag): a **player** with a non-zero
//!   displayed title tier (the player's title tier, `244 TitleTierSelected`),
//!   **in an outpost only**, shows the title tier's coded name `(tier, sex, 1)`
//!   (`crate::titles::TitleBook::tier_title`), coloured with the consider
//!   colour's RGB × 3/4, alpha kept. Gadgets and items have no title.
//! - **GWToolbox** (`GameSettings::OnAgentNameTag`, `GameSettings.cpp`
//!   2497–2504): on the tag message, when the switch is on, the name is the
//!   locked chest's and the tag is not hovered (`!tag->underline`), the
//!   title text becomes "You have N Lockpicks" ([`super::lockpicks`]); the
//!   title colour is left as the message had it (a gadget's: none, so the
//!   line takes the style's colour — assumed: the title line takes its colour
//!   only with a non-zero alpha, as the name does).
//!
//! Source: the lockpick hook is transcribed from GWToolbox++ `GameSettings.cpp` (`origin/dev`
//! `090f4ef59`).

use super::lockpicks;
use crate::ui_strings::WireText;

/// The title colour's RGB scale, `× 3 / 4`.
const TITLE_SHADE: [u32; 2] = [3, 4];

/// The client's title rule: a player's displayed tier, while hovered, in an
/// outpost.
#[must_use]
pub const fn shows_player_title(player: bool, tier: u32, hovered: bool, outpost: bool) -> bool {
    player && tier != 0 && hovered && outpost
}

/// The title colour: the consider colour's RGB × 3/4, its alpha kept
/// (`0xAARRGGBB`).
#[must_use]
pub fn title_colour(consider: u32) -> u32 {
    let [a, r, g, b] = consider.to_be_bytes();
    let [num, den] = TITLE_SHADE;
    let shade = |c: u8| -> u8 {
        let scaled = u32::from(c)
            .saturating_mul(num)
            .checked_div(den)
            .unwrap_or(0);
        u8::try_from(scaled).unwrap_or(u8::MAX)
    };
    u32::from_be_bytes([a, shade(r), shade(g), shade(b)])
}

/// GWToolbox's lockpick condition: its switch, a locked chest's coded name,
/// and a tag that is not hovered.
#[must_use]
pub fn shows_lockpicks(enabled: bool, name: Option<&WireText>, hovered: bool) -> bool {
    enabled && !hovered && name.is_some_and(lockpicks::is_locked_chest_name)
}
