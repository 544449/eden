//! The characters' skin and hair colour tables, committed
//! (`eden_assets::composite::BodyColourTables::client`).

use std::path::Path;
use std::sync::LazyLock;

use eden_assets::composite::{Appearance, BodyColourTables, BodyColours};

/// The skin and hair tables.
static TABLES: LazyLock<BodyColourTables> = LazyLock::new(BodyColourTables::client);

/// The skin and hair tables, which are always there (`_game_exe` is not read
/// for them).
pub fn load_from_exe(_game_exe: &Path) -> Option<&'static BodyColourTables> {
    Some(&TABLES)
}

/// The base components' colours for appearance `word`, or none (a word that
/// does not unpack).
pub(crate) fn colours_for(word: u32) -> BodyColours {
    Appearance::from_word(word).map_or_else(|_| BodyColours::default(), |a| TABLES.colours(&a))
}

#[cfg(test)]
mod tests {
    use eden_assets::composite::{dye_color_shift, item_color_shift};

    /// Dyes decode through the client's palette with no exe read: blue (dye
    /// colour 2) on the swatch row a little past half a turn, red (5) on
    /// material 1.
    #[test]
    fn the_dye_palette_needs_no_exe() {
        let blue = dye_color_shift(2, 0).expect("blue");
        assert!(blue.hue > 3.0 && blue.hue < 4.0, "blue hue {}", blue.hue);
        assert!(item_color_shift(5, 1).is_some(), "red on material 1");
    }
}
