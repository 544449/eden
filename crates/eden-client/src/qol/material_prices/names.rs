//! The quoted items' names as the game writes them, by price id: a material's
//! coded name is its string and the key that opens it; a rune's, an
//! insignia's or a dye's is built ([`upgrades`]). The game decodes them in its
//! own language, so no name is Eden's.
//!
//! Source: `GWToolbox`'s `EncStrings.h`.

use eden_text::TERM_FINAL;

use crate::inventory::naming::counted;
use crate::ui_strings::WireText;

mod upgrades;

/// The materials: `(price id, coded name)`, sorted by id.
#[rustfmt::skip]
const NAMES: [(&str, [u16; 4]); 36] = [
    ("0b0399", [0x22d0, 0xbeb5, 0xc462, 0x64b5]), // Bone
    ("0b039a", [0x22d1, 0xde2a, 0xed03, 0x2625]), // Lump of Charcoal
    ("0b039b", [0x22d2, 0xcdc6, 0xefc8, 0x3c99]), // Monstrous Claw
    ("0b039d", [0x22d4, 0x888e, 0x9089, 0x6ec8]), // Bolt of Cloth
    ("0b039e", [0x22d5, 0x8371, 0x8ed5, 0x56b4]), // Bolt of Linen
    ("0b039f", [0x22d6, 0xf04c, 0xf1e5, 0x5699]), // Bolt of Damask
    ("0b03a0", [0x22d7, 0xfd2a, 0xc85b, 0x58b3]), // Bolt of Silk
    ("0b03a1", [0x22d8, 0xa4a4, 0xed0d, 0x4304]), // Pile of Glittering Dust
    ("0b03a2", [0x22d9, 0xe7b8, 0xe9dd, 0x2322]), // Glob of Ectoplasm
    ("0b03a3", [0x22da, 0x9059, 0xd163, 0x2187]), // Monstrous Eye
    ("0b03a4", [0x22db, 0x8dce, 0xc3fa, 0x4a26]), // Monstrous Fang
    ("0b03a5", [0x22dc, 0x8209, 0xad29, 0x0bbd]), // Feather
    ("0b03a6", [0x22dd, 0xac69, 0xdea5, 0x73c5]), // Plant Fiber
    ("0b03a7", [0x22de, 0xbb93, 0xabd4, 0x5439]), // Diamond
    ("0b03a8", [0x22df, 0xd425, 0xc093, 0x1cf4]), // Onyx Gemstone
    ("0b03a9", [0x22e0, 0x93cc, 0x939c, 0x5286]), // Ruby
    ("0b03aa", [0x22e1, 0xb785, 0x866c, 0x34f6]), // Sapphire
    ("0b03ab", [0x22e2, 0xce9b, 0x8771, 0x7dc7]), // Tempered Glass Vial
    ("0b03ac", [0x22e3, 0xd3a9, 0xc22c, 0x285a]), // Tanned Hide Square
    ("0b03ad", [0x22e4, 0xe5f4, 0xbbef, 0x5a25]), // Fur Square
    ("0b03ae", [0x22e5, 0x9758, 0xc5dd, 0x0727]), // Leather Square
    ("0b03af", [0x22e6, 0xe8f4, 0xa898, 0x75cb]), // Elonian Leather Square
    ("0b03b0", [0x22e7, 0xc1da, 0xf2c1, 0x452a]), // Vial of Ink
    ("0b03b1", [0x22ea, 0xfda9, 0xde53, 0x2d16]), // Obsidian Shard
    ("0b03b2", [0x22e8, 0xe46d, 0x8fe4, 0x5f8b]), // Wood Plank
    ("0b03b4", [0x22eb, 0xc6b0, 0xbd46, 0x2dad]), // Iron Ingot
    ("0b03b5", [0x22ec, 0xf12d, 0x87a7, 0x6460]), // Steel Ingot
    ("0b03b6", [0x22ed, 0xb873, 0x85a4, 0x074b]), // Deldrimor Steel Ingot
    ("0b03b7", [0x22ee, 0xf65a, 0x86e6, 0x1c6c]), // Roll of Parchment
    ("0b03b8", [0x22ef, 0xc588, 0x861d, 0x5bd3]), // Roll of Vellum
    ("0b03b9", [0x22f0, 0x832c, 0xd6a3, 0x1382]), // Scale
    ("0b03ba", [0x22f1, 0x9156, 0x8692, 0x497d]), // Chitin Fragment
    ("0b03bb", [0x22f2, 0xa623, 0xfae8, 0x0e5a]), // Granite Slab
    ("0b03bc", [0x22f3, 0xa11c, 0xc924, 0x5e15]), // Spiritwood Plank
    ("0b1984", [0x55d0, 0xf8b7, 0xb108, 0x6018]), // Amber Chunk
    ("0b1985", [0x55d1, 0xd189, 0x845a, 0x7164]), // Jadeite Shard
];

/// `count` of the item with price id `id`, as the game writes it (one: the
/// bare name; more: "10 Bones"); `None` for another item, and for a rune, an
/// insignia or a dye before the game's item tables are there.
#[must_use]
pub fn game_name(id: &str, count: u32) -> Option<WireText> {
    let Ok(i) = NAMES.binary_search_by(|(k, _)| (*k).cmp(id)) else {
        return upgrades::name(id);
    };
    let (_, words) = NAMES.get(i)?;
    let mut units = words.to_vec();
    units.push(TERM_FINAL);
    counted(&WireText::from_wire(units), count)
}

/// What a list of shown names sorts by: the letters without case or accent,
/// then the name itself. Other scripts keep their characters' order.
#[must_use]
pub fn name_order(shown: &str) -> (String, String) {
    let mut key = String::with_capacity(shown.len());
    for c in shown.chars().flat_map(char::to_lowercase) {
        key.push_str(match c {
            'à'..='å' | 'ą' => "a",
            'æ' => "ae",
            'ç' | 'ć' => "c",
            'è'..='ë' | 'ę' => "e",
            'ì'..='ï' => "i",
            'ł' => "l",
            'ñ' | 'ń' => "n",
            'ò'..='ö' | 'ø' => "o",
            'œ' => "oe",
            'ś' => "s",
            'ß' => "ss",
            'ù'..='ü' => "u",
            'ý' | 'ÿ' => "y",
            'ź' | 'ż' => "z",
            _ => {
                key.push(c);
                continue;
            }
        });
    }
    (key, shown.to_owned())
}

#[cfg(test)]
mod tests {
    use super::super::{TABS, Tab, entries};
    use super::*;
    use crate::ui_strings::{Language, StringKey, StringService};

    /// Every material of the lists has its name, a common one in tens. Catches a row out of order
    /// (the search misses it) or a material left out.
    #[test]
    fn every_material_has_the_games_name() {
        for tab in [Tab::Common, Tab::Rare] {
            for e in entries(tab) {
                let name = game_name(e.info.id, e.per);
                assert!(name.is_some(), "{}", e.info.name);
                assert_eq!(name == game_name(e.info.id, 1), e.per == 1);
            }
        }
    }

    /// Each coded name opens, in English as the site names it, and in every
    /// language of the archive. Catches a wrong word or key: another name, or
    /// none.
    #[test]
    #[ignore = "requires a real Gw.exe + Gw.dat (EDEN_GAME_DAT); set EDEN_REQUIRE_GAME_DAT=1 to make a skip a failure"]
    fn the_names_open_in_the_retail_archive() {
        let Some(dat) = crate::retail_dat::game_dat() else {
            return;
        };
        let exe = dat.with_file_name("Gw.exe");
        let mut s = StringService::open(&dat, &exe, Language::ENGLISH).expect("string service");
        s.set_skills(crate::skill::SkillData::from_exe(&exe).expect("the exe's tables"));
        let mut wrong = Vec::new();
        for language in s.languages().to_vec() {
            s.set_language(language);
            for tab in TABS {
                for e in entries(tab) {
                    let mut read = |count| {
                        let h = s.submit_wire(game_name(e.info.id, count).expect("a name"));
                        let landed = crate::retail_dat::one(&mut s, StringKey::Wire(h));
                        s.release(h);
                        landed.map_or_else(
                            |error| format!("<{error}>"),
                            |t| crate::retail_dat::with_slots(&t, |_| "#".to_owned()),
                        )
                    };
                    let (one, many) = (read(1), read(e.per));
                    println!("{language:?} {}: {one:?} {many:?}", e.info.name);
                    let bad = one.is_empty() || one.starts_with('<') || many.starts_with('<');
                    if bad || language == Language::ENGLISH && one != e.info.name {
                        wrong.push((language, e.info.name, one));
                    }
                }
            }
        }
        assert!(wrong.is_empty(), "differs: {wrong:?}");
    }

    /// Accents and case do not move a name to the end of the list.
    /// Catches a Polish or French list with its accented names last.
    #[test]
    fn accented_names_stand_with_their_letter() {
        let mut names = ["Rubin", "Łuska", "écaille", "Kula", "Pióro", "Ecu", "Zafir"];
        names.sort_by_key(|n| name_order(n));
        assert_eq!(
            names,
            ["écaille", "Ecu", "Kula", "Łuska", "Pióro", "Rubin", "Zafir"]
        );
    }
}
