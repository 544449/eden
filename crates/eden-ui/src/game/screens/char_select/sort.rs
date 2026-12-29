//! The cards' order: the `Sort` choice and the `SlotOrder` slots.

use eden_client::pregame::{CharacterCard, PregameCharacters};

/// The `Sort` droplist's items. Item `i` is [`SortOrder`] value `i`.
pub const SORT_ITEMS: [u32; 3] = [0x846d, 0x846f, 0x87cf];

/// Preference-enum id `0` `CharSortOrder`, the `Sort` item index: how
/// the cards are ordered after the character list sorted them by name.
///
/// **Held in memory, per screen build.** The client saves it at once, but Eden has
/// no local pref store, so a new build starts at [`SortOrder::None`], the client's
/// default with nothing saved.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SortOrder {
    /// `0x846d`, and any value but 1 or 2: the `SlotOrder` pref's positions
    /// (`PregameModel::slot_order`; the demo's is a fixture, and a live run has
    /// none). Without one every card takes the lowest free position in name order:
    /// name order.
    #[default]
    None,
    /// `0x846f`: no further sort, name order.
    Alphabetize,
    /// `0x87cf`: `PvP` (prebuilt) characters first, then name order.
    PvpFirst,
}

impl SortOrder {
    /// The order at droplist item `index`.
    #[must_use]
    pub fn from_index(index: usize) -> Self {
        match index {
            1 => Self::Alphabetize,
            2 => Self::PvpFirst,
            _ => Self::None,
        }
    }

    /// The droplist item.
    #[must_use]
    pub fn index(self) -> usize {
        match self {
            Self::None => 0,
            Self::Alphabetize => 1,
            Self::PvpFirst => 2,
        }
    }

    /// The display order of the ring's cards: position → card. A card below
    /// the roster's length is that roster slot; the rest, up to
    /// [`slot_total`], are the empty slots.
    ///
    /// Names compare as the string compare (ordinal UTF-16 units,
    /// case-sensitive), through `CharacterName::sorts_at_or_before`, so no
    /// name leaves its type. `PvpFirst`
    /// is `less(a, b) = a.pvp == b.pvp ? name(a) <= name(b) : a.pvp`, and an
    /// empty entry never compares less, so under `Alphabetize` and `PvpFirst`
    /// the empty slots come last. Under "None" they take positions like the
    /// characters ([`slot_positions`]), so one can sit between characters. The
    /// client's sorts are unstable, but every key is unique on an account, so
    /// this stable sort gives the same order.
    ///
    /// `slot_order` is the `SlotOrder` pref's bytes and `slots` the list's
    /// length with its empty padding; only "None" reads the bytes.
    #[must_use]
    pub fn order(self, roster: &PregameCharacters, slot_order: &[u8], slots: usize) -> Vec<usize> {
        // The character list: name order first, whatever the mode.
        let mut cards: Vec<(usize, &CharacterCard)> =
            roster.characters().iter().enumerate().collect();
        cards.sort_by(|(_, a), (_, b)| by_name(a, b));
        let named = cards.len();
        let total = slot_total(named, slots);
        match self {
            Self::Alphabetize => {}
            // Stable: each group keeps its name order.
            Self::PvpFirst => cards.sort_by_key(|(_, c)| !c.is_pvp),
            Self::None => {
                // List entry `k` is the `k`-th name, then the padding: an
                // empty card keeps its own index.
                let entry = |k: usize| cards.get(k).map_or(k, |&(slot, _)| slot);
                let mut placed: Vec<(usize, usize)> = slot_positions(slot_order, named, slots)
                    .into_iter()
                    .enumerate()
                    .map(|(k, position)| (position, entry(k)))
                    .collect();
                placed.sort_by_key(|&(position, _)| position);
                return placed.into_iter().map(|(_, card)| card).collect();
            }
        }
        cards
            .into_iter()
            .map(|(slot, _)| slot)
            .chain(named..total)
            .collect()
    }
}

/// The list's length, characters and empty slots: `slots`, at least `named`.
/// `slots` comes from the capacity, which is not yet bounded by its source, so
/// Eden stops at `named + 128`. Assumed: no account has that many free slots,
/// and no `SlotOrder` byte can name a position past 126.
#[must_use]
pub fn slot_total(named: usize, slots: usize) -> usize {
    slots.max(named).min(named.saturating_add(128))
}

/// The display position of each list entry: the `named` characters in name order, then the
/// empty padding, up to [`slot_total`] entries:
/// - Byte `i` of `slot_order`, for `i < min(strlen, entries)`, is 1 + entry
///   `i`'s position. The byte is a signed `char`, so `0x80` and up are out of
///   range, as is anything past the entries; so is a position already taken.
///   A bad byte leaves its entry unplaced and the read goes on. Bytes past
///   the characters place padding entries.
/// - Then every unplaced entry, in list order, takes the first free position
///   at or after a cursor that starts at 0 and moves past each one taken.
#[must_use]
pub fn slot_positions(slot_order: &[u8], named: usize, slots: usize) -> Vec<usize> {
    let slots = slot_total(named, slots);
    let mut used = vec![false; slots];
    let mut positions: Vec<Option<usize>> = vec![None; slots];
    let bytes = slot_order.iter().take_while(|&&b| b != 0).take(slots);
    for (i, &byte) in bytes.enumerate() {
        let at = usize::from(byte).wrapping_sub(1);
        let valid = byte < 0x80 && at < slots && !used.get(at).copied().unwrap_or(true);
        if valid {
            if let Some(u) = used.get_mut(at) {
                *u = true;
            }
            if let Some(p) = positions.get_mut(i) {
                *p = Some(at);
            }
        }
    }
    let mut cursor = 0;
    positions
        .into_iter()
        .map(|position| {
            position.unwrap_or_else(|| {
                while used.get(cursor).copied().unwrap_or(false) {
                    cursor = cursor.saturating_add(1);
                }
                let at = cursor;
                cursor = cursor.saturating_add(1);
                at
            })
        })
        .collect()
}

/// The `SlotOrder` bytes the select frame's delete character
/// saves after roster slot `deleted` of `roster` (the list
/// BEFORE the delete) is gone, so every other character keeps its display
/// position and the freed one becomes an empty card:
/// - it places the old list, the deleted name included, by `slot_order`
///   ([`slot_positions`], with `slots` as the padding length);
/// - it drops the deleted entry and runs the slot-order save:
///   1 + the position of each remaining character, in name order.
///
/// A position past 254 ends the string: each entry is stored as slot + 1 in one
/// byte, so a slot of 255 would write 0, a terminator (the list is bounded well
/// below that).
#[must_use]
pub fn slot_order_after_delete(
    roster: &PregameCharacters,
    slot_order: &[u8],
    slots: usize,
    deleted: usize,
) -> Vec<u8> {
    let mut names: Vec<(usize, &CharacterCard)> = roster.characters().iter().enumerate().collect();
    names.sort_by(|(_, a), (_, b)| by_name(a, b));
    let positions = slot_positions(slot_order, names.len(), slots);
    names
        .iter()
        .zip(positions)
        .filter(|&(&(slot, _), _)| slot != deleted)
        .map_while(|(_, position)| u8::try_from(position.saturating_add(1)).ok())
        .collect()
}

/// The string compare `(name(a), name(b))` as an ordering.
fn by_name(a: &CharacterCard, b: &CharacterCard) -> std::cmp::Ordering {
    match (
        a.name.sorts_at_or_before(&b.name),
        b.name.sorts_at_or_before(&a.name),
    ) {
        (true, true) => std::cmp::Ordering::Equal,
        (true, false) => std::cmp::Ordering::Less,
        (false, _) => std::cmp::Ordering::Greater,
    }
}
