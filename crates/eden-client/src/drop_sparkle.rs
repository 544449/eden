//! A dropped item's sparkle and GWToolbox's "Block sparkle effect on dropped
//! items".
//!
//! | Client | Here |
//! |---|---|
//! | A drop that has landed, with item flag `0x2000` clear, gets the sparkle model at its place | [`sparkles`], [`SPARKLE_FILE_NAME`] |
//! | the name: `39 5b 00 01 00 00` | [`SPARKLE_FILE_ID`] (as a file id: 23098) |
//! | A drop already lying sparkles at once; a new drop when its flip ends | decided once, when the drop is first drawn |
//! | The sparkle is animated only while the item draws | the sparkle follows its item |
//! | The sparkle ends with its item | it goes with its item |
//!
//! GWToolbox (`GameSettings.cpp` `origin/dev` `090f4ef59`, `:2242-2250`): on
//! `AgentAdd` type 4 it sets the item's `interaction |= 0x2000`, the same bit;
//! the switch (`:1884`) is `block_sparkly_drops_effect`, default off
//! (`GameSettings.h:131`), and "applies to drops that appear after this setting
//! has been changed". The sparkle is file 23098, a cloud (particle) model.
//!
//! **Not here:** the drop sound (a per-type table, else the file 91607) and the
//! flip model (file 84584) a new drop's sparkle waits for: Eden draws no flip,
//! so the sparkle starts with the drop.
//!
//! Source: GWToolbox++ (MIT); GWCA names are labels only.

/// The sparkle's model name: a two-unit file id.
pub const SPARKLE_FILE_NAME: [u16; 2] = [0x5B39, 0x0100];

/// [`SPARKLE_FILE_NAME`] as a `.dat` file id.
pub const SPARKLE_FILE_ID: u32 = 23_098;

/// The item flag (`ItemData.flags`) that keeps the sparkle off.
pub const ITEM_FLAG_NO_SPARKLE: u32 = 0x2000;

/// Whether a drop with item `flags` gets the sparkle: the client's test, with
/// GWToolbox's `block` setting the bit first.
#[must_use]
pub const fn sparkles(block: bool, flags: u32) -> bool {
    !block && flags & ITEM_FLAG_NO_SPARKLE == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The name decodes to the file the constant names
    /// (the file id conversion). **Fails if** the id or the units drift.
    #[test]
    fn the_sparkle_name_is_file_23098() {
        assert_eq!(
            eden_assets::animation::merge::file_id_from_name(&SPARKLE_FILE_NAME),
            Some(SPARKLE_FILE_ID)
        );
    }

    /// A drop sparkles unless its flag is set, and GWToolbox's switch stops
    /// every drop's. **Fails if** the bit or the switch is lost.
    #[test]
    fn a_drop_sparkles_unless_flagged_or_blocked() {
        assert!(sparkles(false, 0));
        assert!(sparkles(false, 0x10 | 0x4));
        assert!(!sparkles(false, ITEM_FLAG_NO_SPARKLE));
        assert!(!sparkles(true, 0));
        assert!(!sparkles(true, ITEM_FLAG_NO_SPARKLE));
    }
}
