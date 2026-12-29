//! The sound of the player's own pickup.
//!
//! - `345 {item, agent}` queues `{item, picker}`.
//! - At the picker's pickup animation trigger, the viewpoint agent's own pickup plays the item type's pickup sound at the item's position, then the item agent goes.
//! - The client's item-sound table has per item type a drop name
//!   and a pickup name; a type with no row takes the default pair. Each name
//!   is a two-unit `.dat` file name whose second unit is `0x0101`.
//!
//! **Eden's**: the sound plays on `345` itself, not at the picker's animation
//! trigger a moment later, and at the listener, not at the item's place (the
//! player stands at the item when it picks it up).

/// The sound effect's play flags.
pub const FLAGS: u32 = 0x41;

/// One item type's sounds, as the first unit of each two-unit file name.
#[derive(Clone, Copy)]
struct Sounds {
    drop: u16,
    pickup: u16,
}

/// The pair a type with no row takes.
const DEFAULT_SOUNDS: Sounds = Sounds {
    drop: 0x67d6,
    pickup: 0x67dd,
};

/// `(item type, sounds)`.
#[rustfmt::skip]
const SOUNDS: [(u8, Sounds); 15] = [
    (0, Sounds { drop: 0x67d1, pickup: 0x67d2 }),
    (2, Sounds { drop: 0x67db, pickup: 0x67dc }),
    (4, Sounds { drop: 0x67e0, pickup: 0x67e1 }),
    (5, Sounds { drop: 0x67e9, pickup: 0x67ea }),
    (7, Sounds { drop: 0x67d3, pickup: 0x67d4 }),
    (10, Sounds { drop: 0x67e2, pickup: 0x67e3 }),
    (13, Sounds { drop: 0x67e0, pickup: 0x67e1 }),
    (15, Sounds { drop: 0x67db, pickup: 0x67dc }),
    (16, Sounds { drop: 0x67db, pickup: 0x67dc }),
    (19, Sounds { drop: 0x67d1, pickup: 0x67d2 }),
    (20, Sounds { drop: 0x67d5, pickup: 0x67da }),
    (24, Sounds { drop: 0x67db, pickup: 0x67dc }),
    (26, Sounds { drop: 0x67e9, pickup: 0x67ea }),
    (27, Sounds { drop: 0x67e0, pickup: 0x67e1 }),
    (32, Sounds { drop: 0x67e0, pickup: 0x67e1 }),
];

/// The file id of the two-unit `.dat` name `{first, 0x0101}`: The archive's
/// name-to-id rule, `n0 - 0xff00ff + n1 * 0xff00`.
const fn file_id(first: u16) -> u32 {
    // `0x0101 * 0xff00` = `0x00ff_ff00`.
    (first as u32)
        .wrapping_sub(0x00ff_00ff)
        .wrapping_add(0x00ff_ff00)
}

/// The sounds of `item_type` (`None`: unknown, the default).
fn sounds(item_type: Option<u8>) -> Sounds {
    item_type
        .and_then(|t| SOUNDS.iter().find(|(r, _)| *r == t))
        .map_or(DEFAULT_SOUNDS, |&(_, s)| s)
}

/// The pickup sound's file id of an item of `item_type`.
#[must_use]
pub fn file(item_type: Option<u8>) -> u32 {
    file_id(sounds(item_type).pickup)
}

/// The drop sound's file id of an item of `item_type`: played at the item's
/// position for every item agent as its drop completes.
#[must_use]
pub fn drop_file(item_type: Option<u8>) -> u32 {
    file_id(sounds(item_type).drop)
}

#[cfg(test)]
mod tests {
    use super::{DEFAULT_SOUNDS, SOUNDS, drop_file, file, file_id};

    #[test]
    fn an_unlisted_type_gets_the_defaults() {
        for t in [None, Some(1), Some(3), Some(33), Some(255)] {
            assert_eq!(file(t), file_id(DEFAULT_SOUNDS.pickup), "{t:?}");
            assert_eq!(drop_file(t), file_id(DEFAULT_SOUNDS.drop), "{t:?}");
        }
    }

    #[test]
    fn a_listed_type_gets_its_row() {
        for (t, s) in SOUNDS {
            assert_eq!(file(Some(t)), file_id(s.pickup));
            assert_eq!(drop_file(Some(t)), file_id(s.drop));
        }
    }

    /// With a second unit of `0x0101` the rule adds `0x0101 * 0xff00 -
    /// 0xff00ff` = 65025 to the first unit.
    #[test]
    fn a_0101_name_is_its_first_unit_plus_65025() {
        assert_eq!(file_id(0x67d6), 0x67d6 + 65_025);
    }
}
