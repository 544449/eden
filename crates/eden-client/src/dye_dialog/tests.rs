use super::*;

/// Dye items 1..=4 (one colour each: blue 2, purple 4, black 10, white 12),
/// 5 a two-colour dye word 0x42; counts per item; item 100 the piece.
struct Items {
    count: [u32; 6],
    worn: Option<(u32, u16)>,
}

impl DyeItems for Items {
    fn colour(&self, dye: u32) -> u32 {
        match dye {
            1 => 2,
            2 => 4,
            3 => 10,
            4 => 12,
            5 => 0x42,
            _ => 0,
        }
    }

    fn count(&self, dye: u32) -> u32 {
        usize::try_from(dye)
            .ok()
            .and_then(|i| self.count.get(i))
            .copied()
            .unwrap_or(0)
    }

    fn item(&self, item: u32) -> Option<(u32, u16)> {
        (item == 100).then_some(self.worn?)
    }
}

const ITEMS: Items = Items {
    count: [0, 5, 5, 5, 5, 5],
    worn: Some((0, 0)),
};

/// A dye's colour is its code `0x24e`'s low 18 bits.
/// Fails when code `0x24b` is read.
#[test]
fn a_dye_colour_is_its_code() {
    assert_eq!(dye_colour(&[0x24b << 20 | 7, 0x24e << 20 | 2]), 2);
    assert_eq!(dye_colour(&[0x24b << 20 | 7]), 0);
}

/// A slot's tip names the dye's colours from the lowest nibble, joined by
/// `, `, after the empty start; a colour past the names has none.
/// Fails when the nibbles are named from the highest, or the joiner is dropped.
#[test]
fn a_slot_tip_names_the_colours_lowest_first() {
    use crate::friends::cat;
    use crate::guild_window::{coded, seal};
    let id = |t: u32| coded(t, &[]).expect("coded");
    // Colour 0x52: Blue (2) then Red (5).
    let mut want = cat(&id(text::TIP_START), &id(0x86e));
    want = cat(&want, &id(text::TIP_JOIN));
    want = cat(&want, &id(0x871));
    assert_eq!(colour_tip(0x52), seal(want));
    assert_eq!(colour_tip(0), seal(id(text::TIP_START)));
    assert_eq!(colour_tip(0xe), None);
}

/// The mix shifts each filled slot's nibbles in after the word so far.
/// Fails when the nibble goes in without the shift.
#[test]
fn the_slots_mix_nibble_by_nibble() {
    let d = DyeDialog {
        dyes: [1, 0, 2, 0],
        item: 100,
    };
    assert_eq!(d.mix(&ITEMS), 0x24);
    let d = DyeDialog {
        dyes: [5, 1, 0, 0],
        item: 100,
    };
    // 0x42: nibble 2 then 4, then dye 1's 2.
    assert_eq!(d.mix(&ITEMS), 0x242);
    let d = DyeDialog {
        dyes: [1, 2, 3, 4],
        item: 100,
    };
    assert_eq!(d.mix(&ITEMS), 0x24ac);
}

/// The warning table, first match wins; none lets Apply go.
/// Fails without the one-colour walk (two blues pass).
#[test]
fn the_warning_is_the_first_that_holds() {
    let w = |dyes: [u32; 4], item: u32, items: &Items| DyeDialog { dyes, item }.warning(items);
    assert_eq!(w([1, 0, 0, 0], 0, &ITEMS), Some(text::NO_ITEM));
    assert_eq!(w([0, 0, 0, 0], 100, &ITEMS), Some(text::NO_COLOUR));
    assert_eq!(w([5, 1, 0, 0], 100, &ITEMS), Some(text::MIXED_KINDS));
    assert_eq!(w([1, 1, 0, 0], 100, &ITEMS), Some(text::ONE_COLOUR));
    assert_eq!(w([1, 0, 0, 0], 100, &ITEMS), None);
    assert_eq!(w([1, 2, 0, 0], 100, &ITEMS), None);
    // Already blue+purple (either order): the counts match.
    let dyed = Items {
        worn: Some((ITEM_DYED, 0x42)),
        ..ITEMS
    };
    assert_eq!(w([1, 2, 0, 0], 100, &dyed), Some(text::SAME_AS_ITEM));
    // Not flagged dyed: the word alone does not count.
    let plain = Items {
        worn: Some((0, 0x24)),
        ..ITEMS
    };
    assert_eq!(w([1, 2, 0, 0], 100, &plain), None);
}

/// A dye fills at most its stack count of slots; setting the same dye
/// again leaves the slots as they are.
/// Fails without the clamp (three slots of a two-stack).
#[test]
fn a_dye_fills_at_most_its_count() {
    let two = Items {
        count: [0, 2, 5, 5, 5, 5],
        ..ITEMS
    };
    let mut d = DyeDialog::new(1, 100);
    d.set_dye(1, 1, &two);
    assert_eq!(d.dyes, [1, 1, 0, 0]);
    d.set_dye(2, 1, &two);
    assert_eq!(d.dyes, [1, 0, 1, 0]);
    d.set_dye(2, 1, &two);
    assert_eq!(d.dyes, [1, 0, 1, 0]);
    d.set_dye(0, 0, &two);
    assert_eq!(d.dyes, [0, 0, 1, 0]);
    d.set_dye(9, 2, &two);
    assert_eq!(d.dyes, [0, 0, 1, 0]);
}

/// Apply sends the filled slots in order and their count.
/// Fails when the slots are sent as they stand.
#[test]
fn apply_sends_the_filled_slots_in_order() {
    let d = DyeDialog {
        dyes: [0, 3, 0, 1],
        item: 100,
    };
    assert_eq!(
        d.order(),
        Some(ItemOrder::Game(GameOrder::Dye {
            item: 100,
            count: 2,
            dyes: [3, 1, 0, 0],
        }))
    );
    assert_eq!(DyeDialog::new(0, 100).order(), None);
    assert_eq!(DyeDialog::new(1, 0).order(), None);
}
