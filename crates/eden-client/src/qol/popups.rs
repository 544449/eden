//! GWToolbox's popup switches (each its own switch, default off), the ones
//! whose window Eden draws.
//!
//! | here | GWToolbox `origin/dev` `090f4ef59` | what happens |
//! |---|---|---|
//! | [`sell_asks`] | `GameSettings.cpp` 1473–1474 (`gold_confirm_patch`), 1712, 1889 | a merchant sale asks first for a customized or equipped item, a flag in `0x20010` or a market cost — each its own test; the switch drops the flag's |
//! | [`clears_chat_draft`] | `ChatSettings.cpp` 369–372, 577 | the typed message goes when the chat window closes (`eden_ui::game::chat::ChatState`) |
//!
//! Not built, no Eden surface: the area's full-screen message at a map load,
//! the faction donation's name input and the hint popups.
//!
//! Nothing here sends.
//!
//! Source: GWToolbox++ for the switches; the rule is the game's.

use crate::vendor::FLAG_SELL_CONFIRM;

/// The merchant's sell click with GWToolbox's `disable_gold_selling_confirmation`:
/// the sale asks first for a customized item, an equipped one, one with a
/// market cost, and — unless `skip_flagged` — one flagged `0x20010` (the
/// gold and green items).
#[must_use]
pub const fn sell_asks(
    flags: u32,
    equipped: bool,
    customized: bool,
    market_cost: u32,
    skip_flagged: bool,
) -> bool {
    customized || equipped || (!skip_flagged && flags & FLAG_SELL_CONFIRM != 0) || market_cost != 0
}

/// `clear_chat_message_when_hiding_chat`: the typed message goes when the
/// chat window's state becomes closed (`was_closed` → `now_closed`), with
/// the switch `on`; a window that opens closed is no change.
#[must_use]
pub const fn clears_chat_draft(on: bool, was_closed: Option<bool>, now_closed: bool) -> bool {
    on && now_closed && matches!(was_closed, Some(false))
}

#[cfg(test)]
mod tests {
    use super::{clears_chat_draft, sell_asks};

    /// The switch drops the flag's test only. Catches the switch also skipping
    /// an equipped or customized item's confirm (GWToolbox patches one branch),
    /// or not skipping the flagged one.
    #[test]
    fn the_switch_skips_only_the_flagged_confirm() {
        for flags in [0x10, 0x2_0000, 0x2_0010] {
            assert!(sell_asks(flags, false, false, 0, false), "{flags:#x} off");
            assert!(!sell_asks(flags, false, false, 0, true), "{flags:#x} on");
        }
        assert!(sell_asks(0, true, false, 0, true), "equipped");
        assert!(sell_asks(0, false, true, 0, true), "customized");
        assert!(sell_asks(0, false, false, 5, true), "market cost");
        assert!(!sell_asks(0, false, false, 0, false), "a plain item");
    }

    /// Off: never; on: only a change to closed. Catches the draft cleared while
    /// off, on every closed frame, or for a window that opens closed.
    #[test]
    fn the_draft_clears_only_on_a_change_to_closed() {
        assert!(!clears_chat_draft(false, Some(false), true));
        assert!(clears_chat_draft(true, Some(false), true));
        assert!(!clears_chat_draft(true, Some(true), true), "already closed");
        assert!(!clears_chat_draft(true, None, true), "opened closed");
        assert!(!clears_chat_draft(true, Some(true), false), "opening");
    }
}
