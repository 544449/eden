//! The collector page (service 2): the
//! Zaishen coin reward traders and every "turn in N of one trophy, pick one
//! reward" NPC:
//!
//! | Here | Client |
//! |---|---|
//! | the page | `197 ServiceCollect {trans, text}`; the gathered `132` list's first id is the trophy, the rest the rewards |
//! | [`need`] | the trophy's item count (the sample's quantity), shown as string `4` with argument 1 = need |
//! | [`remaining`] | need less the matching stacks' counts, floored at 0; string `0x3c9` (1 remaining, 10 the trophy's coded name) shown while it is not 0 |
//! | [`action_enabled`] | Exchange needs remaining 0 and a reward chosen |
//! | [`exchange_order`] | the stacks sorted by count ascending, each giving `min(count, still needed)` until the need is met; one transact order; no confirm |
//! | [`SOUND_SUCCESS`] | the success sound |
//!
//! Assumed: the trophy's matching stacks are the basic bags' items with the
//! trophy's model and type (the client compares the item definition, which
//! Eden's `Item` does not carry).

use super::craft::MAX_GIVE_STACKS;

/// The collector page's transaction id.
pub const SERVICE: u8 = 2;
/// The tab's caption.
pub const TAB: u32 = 0x3c8;
/// The Exchange button with a trophy.
pub const EXCHANGE: u32 = 0x3ca;
/// The same button with no trophy (the reward is free).
pub const EXCHANGE_FREE: u32 = 0x3cb;
/// String `0x3c9` (1 remaining, 10 trophy name), "you need N more …".
pub const NEED_MORE: u32 = 0x3c9;
/// The count line's text style.
pub const COUNT_STYLE: u32 = 9;
/// The need line's text style.
pub const NEED_STYLE: u32 = 2;
/// The success sound.
pub const SOUND_SUCCESS: u32 = 144_760;

/// The trophy's item count: how many to turn in (0 without a trophy).
#[must_use]
pub fn need(trophy_quantity: Option<u16>) -> u32 {
    trophy_quantity.map_or(0, u32::from)
}

/// `need` less the stacks' counts, floored at 0.
#[must_use]
pub fn remaining(need: u32, stacks: &[u16]) -> u32 {
    stacks
        .iter()
        .fold(need, |left, &c| left.saturating_sub(u32::from(c)))
}

/// Exchange is enabled: nothing still needed and a reward chosen.
#[must_use]
pub const fn action_enabled(remaining: u32, chosen: bool) -> bool {
    remaining == 0 && chosen
}

/// The give side of the exchange: the stacks `(id, count)` sorted by count
/// ascending, each giving `min(count, still needed)` until `need` is met.
/// `None` when they do not cover it, or need more than
/// [`MAX_GIVE_STACKS`] stacks. A need of 0 gives nothing.
#[must_use]
pub fn exchange_order(need: u32, stacks: &[(u32, u16)]) -> Option<Vec<(u32, u8)>> {
    let mut sorted = stacks.to_vec();
    sorted.sort_by_key(|&(id, count)| (count, id));
    let mut left = need;
    let mut give = Vec::new();
    for (id, count) in sorted {
        if left == 0 {
            break;
        }
        let take = u32::from(count).min(left);
        if take == 0 {
            continue;
        }
        give.push((id, u8::try_from(take).ok()?));
        left = left.saturating_sub(take);
    }
    (left == 0 && give.len() <= MAX_GIVE_STACKS).then_some(give)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The count needed floors at 0; Exchange waits for it and a choice.
    #[test]
    fn the_need_counts_down_and_gates_the_exchange() {
        assert_eq!(need(Some(5)), 5);
        assert_eq!(need(None), 0);
        assert_eq!(remaining(5, &[2]), 3);
        assert_eq!(remaining(5, &[2, 4]), 0);
        assert!(!action_enabled(3, true));
        assert!(!action_enabled(0, false));
        assert!(action_enabled(0, true));
    }

    /// Exchange: the smallest stacks go first, the last only as
    /// much as is still needed; short or zero-need cases.
    #[test]
    fn the_exchange_gives_the_smallest_stacks_first() {
        let stacks = [(10, 4), (11, 1), (12, 3)];
        assert_eq!(
            exchange_order(5, &stacks),
            Some(vec![(11, 1), (12, 3), (10, 1)])
        );
        assert_eq!(exchange_order(9, &stacks), None, "short");
        assert_eq!(exchange_order(0, &stacks), Some(Vec::new()), "free");
    }
}
