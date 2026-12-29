//! The Sell page's bag selector and bag groups.
//!
//! | Here | Client |
//! |---|---|
//! | [`ORDER`] | per bag a header (id [`header_id`]) and an item list, equipped first; then each bag shown or hidden by its selector button, in the same order |
//! | [`bag_pref`] | bags 0–4 have a pref each, the equipped group none |
//! | [`initially_checked`] | equipped checked by the selector's setting; a bag checked by its pref; a bag without its item disabled and left unchecked |
//! | [`toggle`] | a press sets the pref (show) or clears it (hide); the equipped button writes no pref |
//! | [`header_text`] | the bag item's coded name ([`EQUIPPED_NAME`] for equipped); with no item shown under it, [`EMPTY_BAG`] with the name as argument 10; no bag item, no text |

use crate::ui_strings::WireText;

/// The bag slot of the equipped items.
pub const EQUIPPED: u8 = 0x15;

/// The groups in list order (the order the page shows them): equipped, then
/// the five carried bags.
pub const ORDER: [u8; 6] = [EQUIPPED, 0, 1, 2, 3, 4];

/// The bag prefs' table: bag 0–4's pref flag,
/// each 1 by default (the account defaults).
pub const BAG_PREFS: [u8; 5] = crate::options::flag::VENDOR_BAGS;

/// "Equipped Items": the equipped group's name (string `0x412`).
pub const EQUIPPED_NAME: u32 = 0x412;

/// A bag header with nothing shown under it: `%str1%` is the bag's name.
pub const EMPTY_BAG: u32 = 0x411;

/// The bag item's coded-name flags: the bag's name flags.
pub const BAG_NAME_FLAGS: u32 = 2;

/// The pref that keeps bag `bag` shown; `None`
/// for the equipped group (it keeps no pref).
#[must_use]
pub fn bag_pref(bag: u8) -> Option<u8> {
    BAG_PREFS.get(usize::from(bag)).copied()
}

/// The group's header id in the list: equipped 0, bag `n` → `n + 1`.
#[must_use]
pub const fn header_id(bag: u8) -> u8 {
    if bag == EQUIPPED {
        0
    } else {
        bag.saturating_add(1)
    }
}

/// The button's initial check: the equipped group by `equipped_style`
/// (assumed: the Sell page does not set it), a bag by its pref, and a missing
/// bag never.
#[must_use]
pub fn initially_checked(
    bag: u8,
    present: bool,
    equipped_style: bool,
    flag: impl Fn(u8) -> bool,
) -> bool {
    if bag == EQUIPPED {
        return equipped_style;
    }
    present && bag_pref(bag).is_some_and(flag)
}

/// A press on bag `bag`'s button, now `on`: the pref write, if the bag has a
/// pref.
#[must_use]
pub fn toggle(bag: u8, on: bool) -> Option<(u8, bool)> {
    bag_pref(bag).map(|pref| (pref, on))
}

/// The bag header's text: `None` without a name (no bag item), the name with
/// rows under it, else [`EMPTY_BAG`] around the name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeaderText {
    /// No text (the header is left unset).
    None,
    /// The name alone.
    Name,
    /// [`EMPTY_BAG`] with the name as argument 10.
    Empty,
}

/// The equipped group's name as a coded string (string `0x412`), for
/// [`empty_header`].
#[must_use]
pub fn equipped_name() -> Option<WireText> {
    crate::agent_text::names::wire_name(&eden_text::encode_u32(EQUIPPED_NAME))
}

/// [`EMPTY_BAG`] with the name as argument 10.
#[must_use]
pub fn empty_header(name: &WireText) -> Option<WireText> {
    crate::agent_text::names::naming(EMPTY_BAG, name, None)
}

/// [`HeaderText`] for a group with `named` (a name was composed) and
/// `shown` rows.
#[must_use]
pub const fn header_text(named: bool, shown: usize) -> HeaderText {
    match (named, shown) {
        (false, _) => HeaderText::None,
        (true, 0) => HeaderText::Empty,
        (true, _) => HeaderText::Name,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// No pref past bag 4 and for equipped.
    #[test]
    fn prefs_follow_the_table() {
        assert_eq!(bag_pref(0), Some(0x3d));
        assert_eq!(bag_pref(4), Some(0x4f));
        assert_eq!(bag_pref(5), None);
        assert_eq!(bag_pref(EQUIPPED), None);
        assert_eq!(toggle(1, false), Some((0x3e, false)));
        assert_eq!(toggle(EQUIPPED, true), None);
    }

    /// Equipped by its setting, a bag by its pref, a missing bag never.
    #[test]
    fn checks_follow_style_and_bag_prefs() {
        assert!(!initially_checked(EQUIPPED, true, false, |_| true));
        assert!(initially_checked(EQUIPPED, false, true, |_| false));
        assert!(initially_checked(2, true, false, |p| p == 0x3f));
        assert!(!initially_checked(2, false, false, |_| true));
        assert!(!initially_checked(3, true, false, |_| false));
    }

    /// Header and list ids, and the header's three texts.
    #[test]
    fn headers_have_their_ids_and_texts() {
        assert_eq!(header_id(EQUIPPED), 0);
        assert_eq!(header_id(4), 5);
        assert_eq!(header_text(false, 3), HeaderText::None);
        assert_eq!(header_text(true, 0), HeaderText::Empty);
        assert_eq!(header_text(true, 2), HeaderText::Name);
        let name = equipped_name().expect("0x412 encodes");
        assert!(empty_header(&name).is_some());
    }
}
