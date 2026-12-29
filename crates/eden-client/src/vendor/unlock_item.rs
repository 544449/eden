//! The Priest of Balthazar's item unlock page: the upgrade components offered
//! for the checked item type, grouped by profession, which the account has
//! unlocked, the Balthazar faction cost, and the Buy order.
//!
//! | Here | Client |
//! |---|---|
//! | [`TYPE_BUTTONS`] | one button per item type; type 0 checked at open |
//! | [`type_cell`] | the type button's background cell (pushed: the next) |
//! | [`UnlockItemPage::check_type`] | the list cleared, the cost hidden, the detail cleared, the interact response `0x0f000000 \| type & 0xffffff` |
//! | [`UnlockItemPage::finalize`] | `133` for transaction 15: one row per item |
//! | [`group_of`] | a row's group: component target 0 → the item's profession (`0xb` → 0), else 0 |
//! | [`group_open`] | the group header `0xd30` with the profession's name, or `0xf146`; open when `p == 0` or `p` is the controlled agent's primary |
//! | [`reward_cost`] | the item's values for code `0x266`, default 0 |
//! | [`name_flags`] | the name flags: cost 0 clears bit 0 |
//! | [`component_target`] | type 8 → the item's value for code `0x25b` (default `0x2e`), else `0x2e` |
//! | [`cost_type`] | for the selection: cost 0 → type 4 (hidden); a component by its target (0 → 0, the weapons → 1, mask `0x3f90d409025`); else 4 |
//! | [`UnlockItemPage::buy_enabled`] | nothing pending, a selection, cost ≠ 0 and affordable |
//! | [`UnlockItemPage::buy`] | the transact order for one item, pending |
//!
//! Assumed: success and error act as on the skill page. The rows' sort is not
//! ported: Eden keeps arrival order; groups by profession id.

use crate::agent_model::wield::{find_rval2, find_rvals};
use crate::inventory::NO_PROFESSION;

use super::unlock_skill::TYPE_NONE;

/// The item unlock transaction.
pub const SERVICE: u8 = super::unlock_skill::UNLOCK_ITEM;

/// The client strings.
pub mod text {
    /// Buy ("Unlock").
    pub const BUY: u32 = 0x430;
    /// The help, a multi-line text.
    pub const HELP: u32 = 0x431;
    /// A row's tag: "(Unlocked)".
    pub const UNLOCKED: u32 = 0x434;
    /// Group 0's header.
    pub const COMMON: u32 = 0xf146;
}

/// The item-type buttons left to right: armor, sword, axe, hammer, bow, staff,
/// daggers, scythe, spear, offhand, wand, inscription (`0x28`).
pub const TYPE_BUTTONS: [u8; 12] = [0, 0x1b, 2, 0xf, 5, 0x1a, 0x20, 0x23, 0x24, 0xc, 0x16, 0x28];
/// The type checked at open.
pub const DEFAULT_TYPE: u8 = 0;
/// Item type 8, the only type the list takes.
pub const COMPONENT: u8 = 8;
/// Item code opcode `0x266`: the reward-point cost.
pub const COST_OPCODE: u32 = 0x266;
/// Item code opcode `0x25b`: a component's target type.
pub const TARGET_OPCODE: u32 = 0x25b;
/// The component target type when there is none.
pub const TARGET_NONE: u32 = 0x2e;
/// The interact response bits of a type request.
const REQUEST: u32 = 0x0f00_0000;
const TYPE_MASK: u32 = 0x00ff_ffff;
/// The valid targets (bit per target).
const TARGET_MASK: u64 = 0x3f9_0d40_9025;

/// An item type's idle cell in the 32-cell sheet
/// (the pushed cell is the next).
#[must_use]
pub const fn type_cell(item_type: u8) -> u32 {
    match item_type {
        0x1b => 2,
        2 => 4,
        0xf => 6,
        5 => 8,
        0x1a => 0xa,
        0x20 => 0xc,
        0x23 => 0xe,
        0x24 => 0x10,
        0xc => 0x14,
        0x16 => 0x16,
        0x28 => 0x12,
        0 => 0,
        _ => 0x18,
    }
}

/// The type button's interact response option.
#[must_use]
pub const fn request(item_type: u8) -> u32 {
    REQUEST | (item_type as u32 & TYPE_MASK)
}

/// The item's reward-point cost: 0 is unlocked.
#[must_use]
pub fn reward_cost(codes: &[u32]) -> u32 {
    find_rvals(codes, COST_OPCODE, 0)
}

/// A row's and the detail's name flags: [`super::NAME_FLAGS`] with bit 0
/// cleared at cost 0.
#[must_use]
pub const fn name_flags(cost: u32) -> u32 {
    if cost == 0 {
        super::NAME_FLAGS & !1
    } else {
        super::NAME_FLAGS
    }
}

/// The item's component target type.
#[must_use]
pub fn component_target(item_type: u8, codes: &[u32]) -> u32 {
    if item_type == COMPONENT {
        find_rval2(codes, TARGET_OPCODE, TARGET_NONE)
    } else {
        TARGET_NONE
    }
}

/// A row's group: a component with target 0 (armor) by its profession
/// ([`NO_PROFESSION`] → 0), anything else 0.
#[must_use]
pub fn group_of(item_type: u8, codes: &[u32], profession: u8) -> u8 {
    if component_target(item_type, codes) != 0 || profession == NO_PROFESSION {
        0
    } else {
        profession
    }
}

/// A group's header opens when it is 0 or the primary's.
#[must_use]
pub fn group_open(group: u8, primary: Option<u8>) -> bool {
    group == 0 || Some(group) == primary
}

/// A group's header text: the profession's name, or [`text::COMMON`].
#[must_use]
pub fn group_name(group: u8) -> u32 {
    if group == 0 {
        return text::COMMON;
    }
    crate::labels::profession_string_id(group).unwrap_or(text::COMMON)
}

/// The cost display's type for a selected item: 4 ([`TYPE_NONE`], hidden) when
/// unlocked or not a component; a component's target 0 → 0, a weapon target →
/// 1; `None` for a target outside the table.
#[must_use]
pub fn cost_type(item_type: u8, codes: &[u32]) -> Option<u32> {
    if reward_cost(codes) == 0 || item_type != COMPONENT {
        return Some(TYPE_NONE);
    }
    let target = component_target(item_type, codes);
    if target >= 64 || TARGET_MASK >> target & 1 == 0 {
        return None;
    }
    Some(u32::from(target != 0))
}

/// What the page reads of one listed item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ItemFacts {
    /// The item type.
    pub item_type: u8,
    /// The reward-point cost ([`reward_cost`]).
    pub cost: u32,
    /// The cost display's type ([`cost_type`]).
    pub cost_type: Option<u32>,
}

/// The page's state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnlockItemPage {
    item_type: u8,
    /// The listed items, in arrival order.
    items: Vec<u32>,
    /// `132`'s ids until the finalize.
    gather: Vec<u32>,
    selected: Option<u32>,
    pending: bool,
}

impl Default for UnlockItemPage {
    fn default() -> Self {
        Self::new()
    }
}

impl UnlockItemPage {
    /// A page with [`DEFAULT_TYPE`] checked and nothing listed.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            item_type: DEFAULT_TYPE,
            items: Vec::new(),
            gather: Vec::new(),
            selected: None,
            pending: false,
        }
    }

    /// The checked type.
    #[must_use]
    pub const fn item_type(&self) -> u8 {
        self.item_type
    }

    /// The listed items.
    #[must_use]
    pub fn items(&self) -> &[u32] {
        &self.items
    }

    /// The selected item.
    #[must_use]
    pub const fn selected(&self) -> Option<u32> {
        self.selected
    }

    /// `132 ItemList`: the ids gather.
    pub fn gather(&mut self, ids: &[u32]) {
        self.gather.extend_from_slice(ids);
    }

    /// `133 ItemListFinalize` for `transaction`: the gathered ids become the
    /// list (only 15's); `true` when it did.
    pub fn finalize(&mut self, transaction: u8) -> bool {
        let ids = std::mem::take(&mut self.gather);
        if transaction != SERVICE {
            return false;
        }
        self.items = ids;
        self.selected = self.selected.filter(|s| self.items.contains(s));
        true
    }

    /// `206 ServiceUnlockUpdate {old, new}`: the listed `old` goes and `new`
    /// takes its place, and the selection with it; 0 only removes. `true` when
    /// `old` was listed.
    pub fn replace(&mut self, old: u32, new: u32) -> bool {
        let Some(at) = self.items.iter().position(|&i| i == old) else {
            return false;
        };
        let new = (new != 0).then_some(new);
        self.items.splice(at..=at, new);
        if self.selected == Some(old) {
            self.selected = new;
        }
        true
    }

    /// A type button checked: the list and the selection go, and the
    /// interact response option asks for the type's list.
    pub fn check_type(&mut self, item_type: u8) -> u32 {
        self.items.clear();
        self.selected = None;
        self.item_type = item_type;
        request(item_type)
    }

    /// A row picked.
    pub fn select(&mut self, item: u32) {
        if self.items.contains(&item) {
            self.selected = Some(item);
        }
    }

    /// The Buy gate for the selection's `facts`, at `balance` and the
    /// account's `uses`.
    #[must_use]
    pub fn buy_enabled(
        &self,
        facts: Option<ItemFacts>,
        balance: u32,
        uses: impl Fn(u32) -> u32,
    ) -> bool {
        !self.pending
            && self.selected.is_some()
            && facts.is_some_and(|f| {
                f.cost != 0
                    && f.cost_type.is_some_and(|t| {
                        super::unlock_skill::can_afford(t, f.cost, balance, uses).1
                    })
            })
    }

    /// Buy while enabled: the item to receive, and the page waits.
    pub fn buy(
        &mut self,
        facts: Option<ItemFacts>,
        balance: u32,
        uses: impl Fn(u32) -> u32,
    ) -> Option<u32> {
        if !self.buy_enabled(facts, balance, uses) {
            return None;
        }
        self.pending = true;
        self.selected
    }

    /// Success for `transaction`: the success sound while a Buy waits.
    pub fn on_success(&mut self, transaction: u8) -> Option<u32> {
        if transaction != SERVICE || !self.pending {
            return None;
        }
        self.pending = false;
        Some(super::unlock_skill::SOUND_SUCCESS)
    }

    /// An error for `transaction`: the error box's text while a Buy waits.
    pub fn on_error(&mut self, transaction: u8, error: u32) -> Option<u32> {
        if transaction != SERVICE || !self.pending {
            return None;
        }
        self.pending = false;
        Some(super::error_text(SERVICE, error))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An insignia's codes (`25b80000` target 0, `26680000` cost 0).
    const UNLOCKED_INSIGNIA: [u32; 5] = [
        0x25b8_0000,
        0x2408_01e6,
        0x2530_03cc,
        0x26d8_0500,
        0x2668_0000,
    ];

    /// Cost 0 is "(Unlocked)" (tag shown, Buy off);
    /// a priced armor component costs type 0, a weapon one type 1, any
    /// other item type 4.
    #[test]
    fn the_cost_code_marks_unlocked_and_types_the_cost() {
        assert_eq!(reward_cost(&UNLOCKED_INSIGNIA), 0);
        assert_eq!(name_flags(0), 0x4c);
        assert_eq!(name_flags(250), 0x4d);
        assert_eq!(cost_type(COMPONENT, &UNLOCKED_INSIGNIA), Some(TYPE_NONE));
        let priced = [0x25b8_0000, 0x2660_00fa];
        assert_eq!(reward_cost(&priced), 0xfa);
        assert_eq!(cost_type(COMPONENT, &priced), Some(0));
        let sword = [0x25b8_1b00, 0x2660_00fa];
        assert_eq!(component_target(COMPONENT, &sword), 0x1b);
        assert_eq!(cost_type(COMPONENT, &sword), Some(1));
        assert_eq!(cost_type(2, &priced), Some(TYPE_NONE));
        let odd = [0x25b8_0100, 0x2660_00fa];
        assert_eq!(cost_type(COMPONENT, &odd), None);
    }

    /// Groups: armor components group by profession (none → 0),
    /// the rest in 0; 0 and the primary's open.
    #[test]
    fn components_group_by_profession_and_open_common_and_primary() {
        assert_eq!(group_of(COMPONENT, &UNLOCKED_INSIGNIA, NO_PROFESSION), 0);
        assert_eq!(group_of(COMPONENT, &UNLOCKED_INSIGNIA, 5), 5);
        assert_eq!(group_of(COMPONENT, &[0x25b8_1b00], 5), 0);
        assert!(group_open(0, Some(3)));
        assert!(group_open(3, Some(3)));
        assert!(!group_open(5, Some(3)));
        assert_eq!(group_name(0), text::COMMON);
    }

    /// `206`: the new item takes the old one's row and its selection; an item
    /// not listed changes nothing; 0 removes the row.
    #[test]
    fn a_replaced_item_keeps_its_row_and_the_selection() {
        let mut p = UnlockItemPage::new();
        p.gather(&[7, 8, 9]);
        assert!(p.finalize(SERVICE));
        p.select(8);
        assert!(!p.replace(5, 6));
        assert!(p.replace(8, 20));
        assert_eq!((p.items(), p.selected()), (&[7, 20, 9][..], Some(20)));
        assert!(p.replace(7, 21));
        assert_eq!((p.items(), p.selected()), (&[21, 20, 9][..], Some(20)));
        assert!(p.replace(20, 0));
        assert_eq!((p.items(), p.selected()), (&[21, 9][..], None));
    }

    /// The type buttons ask for their lists; the finalize for 15 lists the
    /// gathered ids; Buy waits for a priced, affordable selection and sends
    /// the item; the answer ends the wait.
    #[test]
    fn a_type_asks_its_list_and_buy_waits_for_a_priced_row() {
        let mut p = UnlockItemPage::new();
        assert_eq!(p.item_type(), 0);
        assert_eq!(p.check_type(0x1b), 0x0f00_001b);
        p.gather(&[7, 8]);
        assert!(!p.finalize(16));
        assert_eq!(p.items(), Vec::<u32>::new());
        p.gather(&[7, 8]);
        assert!(p.finalize(SERVICE));
        assert_eq!(p.items(), [7, 8]);
        p.select(8);
        let none = |_| 0;
        let unlocked = ItemFacts {
            item_type: COMPONENT,
            cost: 0,
            cost_type: Some(TYPE_NONE),
        };
        assert!(!p.buy_enabled(Some(unlocked), 10_000, none));
        let priced = ItemFacts {
            cost: 250,
            cost_type: Some(1),
            ..unlocked
        };
        assert!(!p.buy_enabled(Some(priced), 100, none));
        assert_eq!(p.buy(Some(priced), 1_000, none), Some(8));
        assert!(!p.buy_enabled(Some(priced), 1_000, none));
        assert_eq!(p.on_success(16), None);
        assert!(p.on_success(SERVICE).is_some());
        assert!(p.buy_enabled(Some(priced), 1_000, none));
        assert_eq!(p.check_type(0), 0x0f00_0000);
        assert_eq!(p.selected(), None);
    }

    /// The type cells: the buttons' cells run 0, 2, … 22 left to
    /// right except offhand (20) and wand (22) before inscription (18).
    #[test]
    fn the_type_buttons_draw_their_cells() {
        let cells: Vec<u32> = TYPE_BUTTONS.iter().map(|&t| type_cell(t)).collect();
        assert_eq!(cells, [0, 2, 4, 6, 8, 10, 12, 14, 16, 20, 22, 18]);
    }
}
