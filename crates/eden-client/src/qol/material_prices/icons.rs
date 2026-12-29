//! The viewer's icons by price id, as the server's `ITEM_GENERAL_INFO` (`StoC 353`) names them:
//! each quoted item (a material, type 11; a dye, 10), keyed by its [`super::PRICE_INFO`] id as
//! `TraderQuotes::price_by_item` keys it, with the icon file, colour word, flags and material it
//! carries. The vials of dye share file 9383 and carry their `DyeColor` as the colour word, so
//! Black's is `0xa`. The dev switch ([`super::LEARN_ENV`]) writes rows in this form to paste here.

use super::ItemIcon;

const fn icon(file: u32, color: u16, flags: u32, material: u8) -> ItemIcon {
    ItemIcon {
        file,
        color,
        flags,
        material,
    }
}

/// `(price id, icon)`, sorted by id.
#[rustfmt::skip]
#[allow(clippy::unreadable_literal, reason = "rows as the dev switch writes them, to paste")]
pub const ICONS: [(&str, ItemIcon); 47] = [
    ("0a009224d00201", icon(9383, 0x2, 0x21080041, 0)), // Vial of Dye [Blue]
    ("0a009224d00301", icon(9383, 0x3, 0x21080041, 0)), // Vial of Dye [Green]
    ("0a009224d00401", icon(9383, 0x4, 0x21080041, 0)), // Vial of Dye [Purple]
    ("0a009224d00501", icon(9383, 0x5, 0x21080041, 0)), // Vial of Dye [Red]
    ("0a009224d00601", icon(9383, 0x6, 0x21080041, 0)), // Vial of Dye [Yellow]
    ("0a009224d00701", icon(9383, 0x7, 0x21080041, 0)), // Vial of Dye [Brown]
    ("0a009224d00801", icon(9383, 0x8, 0x21080041, 0)), // Vial of Dye [Orange]
    ("0a009224d00901", icon(9383, 0x9, 0x21080041, 0)), // Vial of Dye [Silver]
    ("0a009224d00a01", icon(9383, 0xa, 0x21080041, 0)), // Vial of Dye [Black]
    ("0a009224d00c01", icon(9383, 0xc, 0x21080041, 0)), // Vial of Dye [White]
    ("0a009224d00d01", icon(9383, 0xd, 0x21080041, 0)), // Vial of Dye [Pink]
    ("0b0399", icon(19658, 0x0, 0x20080221, 0)), // Bone
    ("0b039a", icon(86518, 0x0, 0x20080201, 0)), // Lump of Charcoal
    ("0b039b", icon(86519, 0x0, 0x20080201, 0)), // Monstrous Claw
    ("0b039d", icon(19661, 0x0, 0x20080221, 0)), // Bolt of Cloth
    ("0b039e", icon(144545, 0x0, 0x20080201, 0)), // Bolt of Linen
    ("0b039f", icon(152691, 0x0, 0x20080201, 0)), // Bolt of Damask
    ("0b03a0", icon(144548, 0x0, 0x20080201, 0)), // Bolt of Silk
    ("0b03a1", icon(86521, 0x0, 0x20080221, 0)), // Pile of Glittering Dust
    ("0b03a2", icon(86522, 0x0, 0x20080201, 0)), // Glob of Ectoplasm
    ("0b03a3", icon(86523, 0x0, 0x20080201, 0)), // Monstrous Eye
    ("0b03a4", icon(86524, 0x0, 0x20080201, 0)), // Monstrous Fang
    ("0b03a5", icon(86525, 0x0, 0x20080221, 0)), // Feather
    ("0b03a6", icon(86526, 0xe038, 0x00080221, 0)), // Plant Fiber
    ("0b03a7", icon(86527, 0x0, 0x20080201, 0)), // Diamond
    ("0b03a8", icon(86528, 0x0, 0x20080201, 0)), // Onyx Gemstone
    ("0b03a9", icon(86529, 0x0, 0x20080201, 0)), // Ruby
    ("0b03aa", icon(86530, 0x0, 0x20080201, 0)), // Sapphire
    ("0b03ab", icon(196999, 0x0, 0x20080201, 0)), // Tempered Glass Vial
    ("0b03ac", icon(123468, 0x0, 0x20080221, 0)), // Tanned Hide Square
    ("0b03ad", icon(144552, 0x0, 0x20080201, 0)), // Fur Square
    ("0b03ae", icon(144555, 0x0, 0x20080201, 0)), // Leather Square
    ("0b03af", icon(152695, 0x0, 0x20080201, 0)), // Elonian Leather Square
    ("0b03b0", icon(152696, 0x0, 0x20080201, 0)), // Vial of Ink
    ("0b03b1", icon(152697, 0x0, 0x20080201, 0)), // Obsidian Shard
    ("0b03b2", icon(19669, 0x0, 0x20080221, 0)), // Wood Plank
    ("0b03b4", icon(19672, 0x0, 0x20080221, 0)), // Iron Ingot
    ("0b03b5", icon(144558, 0x0, 0x20080201, 0)), // Steel Ingot
    ("0b03b6", icon(152698, 0x0, 0x20080201, 0)), // Deldrimor Steel Ingot
    ("0b03b7", icon(86533, 0x0, 0x20080201, 0)), // Roll of Parchment
    ("0b03b8", icon(152702, 0x0, 0x20080201, 0)), // Roll of Vellum
    ("0b03b9", icon(23701, 0x0, 0x20080221, 0)), // Scale
    ("0b03ba", icon(23704, 0x0, 0x20080221, 0)), // Chitin Fragment
    ("0b03bb", icon(19675, 0x0, 0x20080221, 0)), // Granite Slab
    ("0b03bc", icon(152705, 0x0, 0x20080201, 0)), // Spiritwood Plank
    ("0b1984", icon(175553, 0x0, 0x20080201, 0)), // Amber Chunk
    ("0b1985", icon(175554, 0x0, 0x20080201, 0)), // Jadeite Shard
];

/// `(model id, icon file)` of the runes, sorted: one icon for each
/// profession and grade. The files are those of the game's own unlock table
/// (`the_upgrades_icons_are_the_clients`).
#[rustfmt::skip]
#[allow(clippy::unreadable_literal, reason = "ids as the item packets carry them")]
const RUNES: [(u32, u32); 33] = [
    (898, 151852), // Attunement, Vitae, Minor Vigor
    (899, 23671), // Mesmer Minor
    (900, 23676), // Necromancer Minor
    (901, 23681), // Elementalist Minor
    (902, 23686), // Monk Minor
    (903, 23691), // Warrior Minor
    (904, 23696), // Ranger Minor
    (3612, 151859), // Mesmer Major
    (5549, 151860), // Mesmer Superior
    (5550, 151853), // Recovery, Restoration, Clarity, Purity, Major Vigor
    (5551, 151854), // Superior Vigor
    (5552, 151865), // Necromancer Major
    (5553, 151866), // Necromancer Superior
    (5554, 151871), // Elementalist Major
    (5555, 151872), // Elementalist Superior
    (5556, 151877), // Monk Major
    (5557, 151878), // Monk Superior
    (5558, 151883), // Warrior Major
    (5559, 151884), // Warrior Superior
    (5560, 151889), // Ranger Major
    (5561, 151890), // Ranger Superior
    (6324, 164842), // Assassin Minor
    (6325, 164843), // Assassin Major
    (6326, 164844), // Assassin Superior
    (6327, 164849), // Ritualist Minor
    (6328, 164850), // Ritualist Major
    (6329, 164851), // Ritualist Superior
    (15545, 205901), // Dervish Minor
    (15546, 205906), // Dervish Major
    (15547, 205907), // Dervish Superior
    (15548, 205908), // Paragon Minor
    (15549, 205909), // Paragon Major
    (15550, 205910), // Paragon Superior
];

/// The insignias' model ids; their icon files run on in the same order from
/// [`INSIGNIA_FILE`].
const INSIGNIAS: std::ops::RangeInclusive<u32> = 19_124..=19_168;
/// The first insignia's icon file.
const INSIGNIA_FILE: u32 = 265_839;
/// The colour word is a dye's, 0 none.
const DYE_WORD: u32 = 0x2000_0000;

/// An upgrade's icon by its price id, `08` and four digits of model id before
/// the modifier.
pub(super) fn upgrade_icon(id: &str) -> Option<ItemIcon> {
    let model = u32::from_str_radix(id.strip_prefix("08")?.get(..4)?, 16).ok()?;
    let file = if INSIGNIAS.contains(&model) {
        INSIGNIA_FILE.checked_add(model.checked_sub(*INSIGNIAS.start())?)?
    } else {
        let i = RUNES.binary_search_by_key(&model, |&(m, _)| m).ok()?;
        RUNES.get(i)?.1
    };
    Some(icon(file, 0, DYE_WORD, 0))
}
