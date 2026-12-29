//! GWToolbox's Nicholas section of the item
//! tooltip (`ItemTooltipModule.cpp` `AppendNicholasInfo` 179–245; its
//! settings `show_nicholas_info` (on) and `nicholas_color`
//! (`ColorItemUnique`), 560–566; GWToolbox `origin/dev` `e5189c58c`). It
//! reads the Daily Quests window's tables (`crate::daily_quests::data`) and
//! sends nothing.
//!
//! | here | GWToolbox |
//! |---|---|
//! | [`line()`] | `AppendNicholasInfo`: pre-Searing, Nicholas Sandford's item; else Nicholas the Traveler's item, or an ingredient of one, whichever he collects first; since GWToolbox `b45847e76` the count is the total for all 5 trades |
//! | [`INGREDIENTS`] | `DailyQuestsWindow.cpp` `GetNicholasIngredientInfo` 2031–2046 (names from `Constants/EncStrings.h`) |
//! | [`sandford_time`] | `GetTimestampFromNicholasSandford` 2048–2063: the soonest of every day holding the item |
//! | [`traveler_time`] | `GetNicholasItemInfo` 2004 (the first week holding it) and `GetTimestampFromNicholasTheTraveller` 2152–2163 |
//! | [`next_event_time`] | `GetNextEventTime` 652–672 |
//! | [`relative_in`] | `TextUtils::RelativeTimeW` 611–656 (`Full`) |
//!
//! The item is matched by its base coded name (GWCA's `name_enc`). **Eden's divergences**: the text
//! is in the shown language (GWToolbox's is English); no 60-second text cache (Eden composes a
//! tip's texts once per hovered owner); the ground items' name tags: [`super::item_tag`].
//!
//! Source: transcribed from GWToolbox++ `ItemTooltipModule.cpp`,
//! `DailyQuestsWindow.{h,cpp}`, `Utils/TextUtils.cpp` and
//! `Constants/EncStrings.h` (MIT). GWCA names are labels only.

use crate::daily_quests::commands::relative_in;
use crate::daily_quests::data::{self, enc};
use crate::daily_quests::{Name, SECONDS_PER_DAY, SECONDS_PER_WEEK};
use crate::eden_text::{EdenText, resolve, resolve_words, template};
use crate::ui_strings::Language;

/// `NICHOLAS_TRADES_PER_ROTATION`: both Nicholases trade 5 times a rotation.
pub const TRADES_PER_ROTATION: u32 = 5;
/// `NICHOLAS_SANDFORD_ITEMS_PER_TRADE`.
pub const SANDFORD_ITEMS_PER_TRADE: u32 = 5;
/// `NICHOLAS_POST_START_DATE`: the first Red Iris Flowers week.
const TRAVELER_START: i64 = 1_405_954_800;
/// `NICHOLAS_PRE_START_DATE`.
const SANDFORD_START: i64 = 1_239_260_400;

/// `GW::EncStrings::SkaleFins`.
const SKALE_FINS: &[u16] = &[0x8101, 0x4c7d, 0xad41, 0xfb45, 0x79a8];
/// `GW::EncStrings::ChunkOfDrakeFlesh`.
const CHUNK_OF_DRAKE_FLESH: &[u16] = &[0x8101, 0x583b, 0xde0b, 0xe373, 0x1070];
/// `GW::EncStrings::IbogaPetals`.
const IBOGA_PETALS: &[u16] = &[0x8101, 0x4c7c, 0xe7c2, 0xcddf, 0x4bf3];
/// `GW::EncStrings::MandragorRoot`.
const MANDRAGOR_ROOT: &[u16] = &[0x8101, 0x5842, 0xb18d, 0xe040, 0x1169];

/// `GetNicholasIngredientInfo`'s table: the ingredient, the Nicholas item
/// it crafts, how many make one.
pub const INGREDIENTS: [(&[u16], &[u16], u32); 6] = [
    (SKALE_FINS, enc::BOWLOF_SKALEFIN_SOUP, 2),
    (CHUNK_OF_DRAKE_FLESH, enc::DRAKE_KABOB, 1),
    (IBOGA_PETALS, enc::PAHNAI_SALAD, 2),
    (MANDRAGOR_ROOT, enc::MANDRAGOR_ROOT_CAKE, 3),
    (enc::BOG_SKALE_FINS, enc::HERRING, 5),
    (enc::SENTIENT_SPORES, enc::BOTTLEOF_VABBIAN_WINE, 5),
];

/// `GetNextEventTime(start, now, index, count, interval)`: when entry
/// `index` of a `count`-long rotation of `interval`-second entries next
/// starts; `now` while it runs.
#[must_use]
#[allow(
    clippy::arithmetic_side_effects,
    reason = "unix seconds and table sizes, far inside i64"
)]
pub fn next_event_time(start: i64, now: i64, index: usize, count: usize, interval: i64) -> i64 {
    let count = i64::try_from(count).unwrap_or(1).max(1);
    let index = i64::try_from(index).unwrap_or(0);
    let cycle = interval * count;
    // GWToolbox divides truncating; `now` is past `start`.
    let cycle_start = start + (now - start).checked_div(cycle).unwrap_or(0) * cycle;
    let next = cycle_start + index * interval;
    if next >= now {
        next
    } else if next + interval < now {
        next + cycle
    } else {
        now
    }
}

/// `GetTimestampFromNicholasSandford`: the soonest day of the 52 that
/// holds `item`; `None` when none does.
#[must_use]
pub fn sandford_time(item: &[u16], now: i64) -> Option<i64> {
    let count = data::NICHOLAS_SANDFORD.len();
    data::NICHOLAS_SANDFORD
        .iter()
        .enumerate()
        .filter(|(_, q)| matches!(q.name, Name::Coded(n) if n == item))
        .map(|(i, _)| next_event_time(SANDFORD_START, now, i, count, SECONDS_PER_DAY))
        .min()
}

/// `GetNicholasItemInfo` + `GetTimestampFromNicholasTheTraveller`: the
/// first week holding `item`, its quantity per gift and that week's next
/// start.
#[must_use]
pub fn traveler_time(item: &[u16], now: i64) -> Option<(u32, i64)> {
    let count = data::NICHOLAS.len();
    let (i, n) = data::NICHOLAS
        .iter()
        .enumerate()
        .find(|(_, n)| n.item == item)?;
    Some((
        n.quantity,
        next_event_time(TRAVELER_START, now, i, count, SECONDS_PER_WEEK),
    ))
}

/// [`line()`] for `item` by its base coded name (GWCA's `name_enc`); `None`
/// before its high detail.
#[must_use]
pub fn item_line(
    item: &crate::inventory::Item,
    now: i64,
    pre_searing: bool,
    language: Language,
) -> Option<String> {
    line(base_name(item)?, now, pre_searing, language)
}

/// The item's base coded name, unterminated.
fn base_name(item: &crate::inventory::Item) -> Option<&[u16]> {
    let units = item.high.as_ref()?.name.as_ref()?.units();
    Some(match units.split_last() {
        Some((&eden_text::TERM_FINAL, rest)) => rest,
        _ => units,
    })
}

/// `DailyQuests::IsNicholasItem` (2026-2028):
/// Nicholas the Traveler takes it (`GetNicholasItemInfo`) or it is one of
/// his ingredients (`GetNicholasIngredientInfo`), by its base coded name.
#[must_use]
pub fn is_nicholas_item(item: &crate::inventory::Item) -> bool {
    base_name(item).is_some_and(|units| {
        data::NICHOLAS.iter().any(|n| n.item == units)
            || INGREDIENTS.iter().any(|(i, _, _)| *i == units)
    })
}

/// `AppendNicholasInfo`'s text for an item of base coded name `item`
/// (unterminated) at `now`, pre-Searing or not, in `language`; `None` when
/// neither Nicholas wants it.
#[must_use]
pub fn line(item: &[u16], now: i64, pre_searing: bool, language: Language) -> Option<String> {
    let when = |t: i64| {
        if t <= now {
            template(EdenText::NicholasNow, language).to_owned()
        } else {
            let (unit, n) = relative_in(t.saturating_sub(now));
            resolve(unit, Some(n), language)
        }
    };
    let collects = |who, total, t| {
        resolve_words(
            EdenText::NicholasCollects,
            [total, 0, 0],
            [template(who, language), &when(t)],
            language,
        )
    };
    if pre_searing {
        let t = sandford_time(item, now)?;
        let total = SANDFORD_ITEMS_PER_TRADE.saturating_mul(TRADES_PER_ROTATION);
        return Some(collects(EdenText::DailySandford, total, t));
    }
    let info = traveler_time(item, now);
    let ingredient = INGREDIENTS.iter().find(|(i, _, _)| *i == item);
    let crafted = ingredient.and_then(|&(_, nick, qty)| Some((qty, traveler_time(nick, now)?)));
    let info_time = info.map_or(i64::MAX, |(_, t)| t);
    let crafted_time = crafted.map_or(i64::MAX, |(_, (_, t))| t);
    if let Some((quantity, t)) = info.filter(|_| info_time <= crafted_time) {
        let total = quantity.saturating_mul(TRADES_PER_ROTATION);
        return Some(collects(EdenText::DailyNicholas, total, t));
    }
    let (per, (quantity, t)) = crafted?;
    let gifts = quantity.saturating_mul(TRADES_PER_ROTATION);
    let total = per.saturating_mul(gifts);
    Some(resolve_words(
        EdenText::NicholasCraft,
        [total, gifts, 0],
        [&when(t), ""],
        language,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(item: &[u16], now: i64, pre_searing: bool) -> Option<String> {
        super::line(item, now, pre_searing, Language::ENGLISH)
    }

    const DAY: i64 = SECONDS_PER_DAY;
    const WEEK: i64 = SECONDS_PER_WEEK;

    /// GWToolbox's rotation sums. Red Iris Flowers is the first
    /// Traveler week (3 a gift: 15 for 5 trades) and the 11th Sandford day
    /// (5 a trade: 25); Skale Fins, an ingredient only, asks 2 per crafted
    /// Skalefin Soup. **Fails if** the totals, the rotation start, the ongoing
    /// week or the language are wrong.
    #[test]
    fn nicholas_lines_follow_the_rotations() {
        let iris = enc::RED_IRIS_FLOWERS;
        // In the first week, 1 day in: ongoing.
        let now = TRAVELER_START + DAY;
        assert_eq!(traveler_time(iris, now), Some((3, now)));
        assert_eq!(
            line(iris, now, false).as_deref(),
            Some("Nicholas the Traveler collects 15 of these right now!")
        );
        // The week after: a whole rotation less a week ahead.
        let later = TRAVELER_START + WEEK + DAY;
        let next = TRAVELER_START + 137 * WEEK;
        assert_eq!(traveler_time(iris, later), Some((3, next)));
        assert_eq!(
            line(iris, later, false).as_deref(),
            Some("Nicholas the Traveler collects 15 of these in 2 years!")
        );
        assert_eq!(
            super::line(iris, later, false, Language(3)).as_deref(),
            Some("Nicholas der Reisende sammelt in 2 Jahren 15 davon!")
        );
        // Sandford: the soonest of the days that hold it.
        let day10 = SANDFORD_START + 10 * DAY;
        assert_eq!(sandford_time(iris, day10), Some(day10));
        assert_eq!(
            line(iris, day10 + 60, true).as_deref(),
            Some("Nicholas Sandford collects 25 of these right now!")
        );
        assert_eq!(line(&[0x1234], now, false), None);
        assert_eq!(line(&[0x1234], now, true), None);
        // An ingredient alone (Skale Fins: 2 for one Skalefin Soup).
        let soup = traveler_time(enc::BOWLOF_SKALEFIN_SOUP, now).expect("a week");
        let fins = line(SKALE_FINS, now, false).expect("an ingredient");
        let gifts = soup.0 * TRADES_PER_ROTATION;
        assert!(
            fins.starts_with(&format!("Collect {} of these to craft {gifts} ", 2 * gifts)),
            "{fins}"
        );
    }
}
