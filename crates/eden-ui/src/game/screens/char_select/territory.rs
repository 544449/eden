//! `CurrTerritory`: which territories an account may pick, and its items.

use crate::game::strings::TextSlot;
use crate::game::text::LabelText;
use eden_client::ui_strings::StringKey;

/// Territory name strings: territory 0..=4, then 5 (and 6).
pub const TERRITORY_NAMES: [u32; 6] = [0xa10, 0xa14, 0xa12, 0xa15, 0xa13, 0xa11];

/// International's name string.
pub const TERRITORY_NAME_INTL: u32 = 0xa0f;

/// Territory id `-2`, International.
pub const TERRITORY_INTL: u32 = 0xffff_fffe;

/// `CurrTerritory`'s candidate order: 0, 2, 1, 4, 3, 6, 5, International.
pub const TERRITORY_ORDER: [u32; 8] = [0, 2, 1, 4, 3, 6, 5, TERRITORY_INTL];

/// Each territory's region group: 0–4 share one.
const TERRITORY_GROUP: [u32; 7] = [0, 0, 0, 0, 0, 6, 7];

/// Whether `account` may pick `t`: a territory of its
/// region group, or International unless the account is in 5 or 6.
pub fn territory_available(account: u32, t: u32) -> bool {
    let group = |x: u32| {
        usize::try_from(x)
            .ok()
            .and_then(|i| TERRITORY_GROUP.get(i))
            .copied()
    };
    match group(account) {
        None => false,
        Some(_) if t == TERRITORY_INTL => account != 5 && account != 6,
        Some(g) => group(t) == Some(g),
    }
}

/// `CurrTerritory`'s items for an account territory, in the client's order,
/// as `(name string id, territory)`. The closest territory's item is wrapped
/// in [`CLOSEST`] ([`territory_choice`]).
pub fn territory_items(account: u32) -> Vec<(u32, u32)> {
    TERRITORY_ORDER
        .iter()
        .filter(|&&t| territory_available(account, t))
        .map(|&t| {
            let name = if t == TERRITORY_INTL {
                TERRITORY_NAME_INTL
            } else {
                let i = usize::try_from(t).unwrap_or(usize::MAX);
                TERRITORY_NAMES
                    .get(i)
                    .or(TERRITORY_NAMES.last())
                    .copied()
                    .unwrap_or(TERRITORY_NAME_INTL)
            };
            (name, t)
        })
        .collect()
}

/// `"%str1% (Closest)"`: the closest territory's item.
pub const CLOSEST: u32 = 0x13b76;

/// What `CurrTerritory` shows: its items
/// as `(territory, closest)`, the selected one, and whether the build writes
/// preferences 4/3.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TerritoryChoice {
    /// [`territory_items`]' territories, each with its closest mark.
    pub items: Vec<(u32, bool)>,
    /// The selected item (the chosen territory's, when listed).
    pub selected: Option<usize>,
    /// The territory chosen: preference 4's, else the closest.
    pub chosen: u32,
    /// The closest replaced an unusable preference: the build writes
    /// preferences 4 (the territory) and 3 (the outpost language).
    pub write: bool,
}

/// The client's territory pick for the account's `home` territory, preference 4's value
/// `pref` and the geo lookup's `closest` territory (`None`
/// until known, which in Eden is always: it makes no geo lookup). A preference is usable when it is
/// a territory (`< 7` or International) that [`territory_available`] admits; otherwise
/// the closest is chosen and written; with neither, `None`: the list is
/// hidden.
#[must_use]
pub fn territory_choice(home: u32, pref: u32, closest: Option<u32>) -> Option<TerritoryChoice> {
    let usable = (pref < 7 || pref == TERRITORY_INTL) && territory_available(home, pref);
    let (chosen, write) = if usable {
        (pref, false)
    } else {
        (closest?, true)
    };
    let items: Vec<(u32, bool)> = territory_items(home)
        .into_iter()
        .map(|(_, t)| (t, Some(t) == closest))
        .collect();
    let selected = items.iter().position(|&(t, _)| t == chosen);
    Some(TerritoryChoice {
        items,
        selected,
        chosen,
        write,
    })
}

/// Preference 3 for a `CurrTerritory` pick of `territory`: the UI language in
/// Europe when Europe has it, else 0. Assumed: the client's language `0` is the
/// text language.
#[must_use]
pub fn territory_language(territory: u32, ui_language: u32) -> u32 {
    eden_client::maps::world_map::district::outpost_language(territory.cast_signed(), ui_language)
}

/// One `CurrTerritory` item's text: its name, wrapped in [`CLOSEST`] for the
/// closest territory.
pub(super) fn territory_label(home: u32, territory: u32, closest: bool) -> LabelText {
    let name = territory_items(home)
        .into_iter()
        .find(|&(_, t)| t == territory)
        .map_or(TERRITORY_NAME_INTL, |(id, _)| id);
    if closest && let Some(key) = StringKey::nested(CLOSEST, &[name]) {
        return LabelText::Client(TextSlot::new(key));
    }
    LabelText::client(name)
}
