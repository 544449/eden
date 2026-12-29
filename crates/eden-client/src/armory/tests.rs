#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    reason = "test fixtures"
)]

use eden_assets::composite::CompositeData;
use eden_assets::composite::layout::{CHAR_PROFESSIONS, COMPOSITE_TYPES};

use super::costume::fixture::{self, COSTUME, HAT};
use super::{
    ARMOR_FLAGS, Campaign, Catalog, CatalogError, CostumeSets, DyeColor, EQUIP_SLOTS, EquipSlot,
    Piece, PieceKind, campaign_of_race, dye_word, dyes_of_word, kind_of_composite_type,
    profession_of_flags,
};

/// The embedded table parses, row for row GWToolbox's (2,289 rows: its
/// 2,298 less the nine `No*` rows) and Eden's own 85 + 6 + 46 weapons after
/// them,
/// with GWToolbox's per-kind counts and professions only on armour.
#[test]
fn the_embedded_table_is_gwtoolboxs() {
    let catalog = Catalog::labelled().unwrap();
    let pieces = catalog.pieces();
    assert_eq!(pieces.len(), 2289 + 85 + 6 + 46);
    let count = |kind| pieces.iter().filter(|p| p.kind == kind).count();
    assert_eq!(count(PieceKind::Head), 269);
    assert_eq!(count(PieceKind::Chest), 243);
    assert_eq!(count(PieceKind::Gloves), 288);
    assert_eq!(count(PieceKind::Legs), 243);
    assert_eq!(count(PieceKind::Boots), 243);
    assert_eq!(count(PieceKind::Costume), 19);
    assert_eq!(count(PieceKind::CostumeHead), 57);
    assert_eq!(
        pieces.iter().filter(|p| p.kind.is_weapon()).count(),
        927 + 85 + 6 + 46
    );
    for p in pieces {
        let armour =
            !p.kind.is_weapon() && !matches!(p.kind, PieceKind::Costume | PieceKind::CostumeHead);
        assert_eq!(armour, p.profession != 0, "{p:?}");
        assert!(p.label.as_deref().is_some_and(|l| !l.is_empty()));
    }
    let obsidian = &pieces[0];
    assert_eq!(obsidian.label.as_deref(), Some("Obsidian Helm"));
    assert_eq!(
        (obsidian.kind, obsidian.profession, obsidian.campaign),
        (PieceKind::Head, 1, Campaign::Core)
    );
    assert_eq!((obsidian.material, obsidian.model), (3, 0x20d));
    assert_eq!(obsidian.flags, ARMOR_FLAGS);
}

/// GWToolbox's 603 (and Eden's own 81 + 27) "Discovered" weapons marked `//
/// guess` carry a type guessed from a rig hash eight weapon types share; the
/// table marks them, so the window lists them apart. The other weapons (324 +
/// 4 + 6 + 19) are known: hand-labelled, `rig-pure`, or typed by the client's
/// `PvP` item table; every guessed piece keeps GWToolbox's kind (its slot and
/// stance). Fails when a guessed row reads as known, or a known one as guessed.
#[test]
fn gwtoolboxs_guessed_weapon_types_are_marked() {
    let catalog = Catalog::labelled().unwrap();
    let weapons: Vec<_> = catalog
        .pieces()
        .iter()
        .filter(|p| p.kind.is_weapon())
        .collect();
    let guessed = weapons.iter().filter(|p| catalog.type_guessed(p)).count();
    assert_eq!((weapons.len(), guessed), (927 + 85 + 6 + 46, 603 + 81 + 27));
    let chaos = catalog.find(0, "Chaos Axe").unwrap();
    assert!(!catalog.type_guessed(chaos), "hand-labelled");
    let discovered = catalog.find(0, "0x2B0AA").unwrap();
    assert_eq!(discovered.kind, PieceKind::Axe);
    assert!(catalog.type_guessed(discovered), "// guess rig=0x9E84D766");
    let pure = catalog.find(0, "0x2AEF4").unwrap();
    assert!(!catalog.type_guessed(pure), "// rig-pure");
    assert!(
        catalog
            .pieces()
            .iter()
            .filter(|p| !p.kind.is_weapon())
            .all(|p| !catalog.type_guessed(p))
    );
}

/// Eden's own 85 weapons (GWToolbox's `e54e277d5` "Discovered" rows its
/// `02c01a0b3` dropped for having no icon) follow GWToolbox's, in that list's
/// order, typed as GWToolbox typed them: the two `rig-pure` ones and the two
/// of the client's `PvP` item table known, the rest guessed. Fails when a row is lost, moved into
/// GWToolbox's part, or its type mark is flipped.
#[test]
fn edens_own_85_weapons_follow_gwtoolboxs() {
    let catalog = Catalog::labelled().unwrap();
    let pieces = catalog.pieces();
    let own = &pieces[2289..2289 + 85];
    assert_eq!(own.len(), 85);
    assert!(own.iter().all(|p| p.kind.is_weapon() && p.profession == 0));
    assert_eq!(own.iter().filter(|p| catalog.type_guessed(p)).count(), 81);
    let row = |p: &Piece| (p.kind, p.model, p.label.as_deref().map(str::to_owned));
    assert_eq!(
        row(&own[0]),
        (PieceKind::Axe, 0x38444, Some("0x38444".to_owned()))
    );
    assert_eq!(
        row(&own[84]),
        (PieceKind::Wand, 0x49eb5, Some("0x49EB5".to_owned()))
    );
    let bow = catalog.find(0, "0x25818").unwrap();
    assert_eq!(bow.kind, PieceKind::Bow);
    assert!(!catalog.type_guessed(bow), "// rig-pure rig=0xC02810C9");
    let shield = catalog.find(0, "0x5A2CC").unwrap();
    assert_eq!(shield.kind, PieceKind::Shield);
    assert!(!catalog.type_guessed(shield), "// rig-pure rig=0x781953BF");
    let sword = catalog.find(0, "0x4215").unwrap();
    assert_eq!(
        (sword.kind, sword.model, sword.flags),
        (PieceKind::Sword, 0x4215, 0x2000_0000)
    );
    assert!(catalog.type_guessed(sword));
}

/// The Zodiac set's six other weapons follow Eden's 85, of known kind, and
/// `/armory` finds each by its name. Fails when a row is lost or of the wrong
/// kind.
#[test]
fn the_rest_of_the_zodiac_set_is_listed() {
    let catalog = Catalog::labelled().unwrap();
    let set = [
        (PieceKind::Axe, 0x2b0b4, "Zodiac Axe"),
        (PieceKind::Bow, 0x2b0dd, "Zodiac Bow"),
        (PieceKind::Daggers, 0x2b115, "Zodiac Daggers"),
        (PieceKind::Hammer, 0x2b179, "Zodiac Hammer"),
        (PieceKind::Staff, 0x28428, "Zodiac Staff"),
        (PieceKind::Sword, 0x2b2b3, "Zodiac Sword"),
    ];
    let own = &catalog.pieces()[2289 + 85..];
    for (piece, (kind, model, name)) in own.iter().zip(set) {
        assert_eq!((piece.kind, piece.model), (kind, model), "{name}");
        assert!(!catalog.type_guessed(piece), "{name}");
        assert_eq!(catalog.find(0, name), Some(piece));
    }
}

/// The 46 weapons GWToolbox lacks close the table: 35 named by kind and
/// number (27 of guessed kind), 11 by the client's PvP item table, whose
/// kinds are known. Fails when a row is lost, or a guess reads as known.
#[test]
fn the_weapons_gwtoolbox_lacks_close_the_table() {
    let catalog = Catalog::labelled().unwrap();
    let own = &catalog.pieces()[2289 + 85 + 6..];
    assert_eq!(own.len(), 46);
    assert_eq!(own.iter().filter(|p| catalog.type_guessed(p)).count(), 27);
    let label = |p: &Piece| p.label.as_deref().unwrap().to_owned();
    let (named, numbered): (Vec<_>, Vec<_>) =
        own.iter().partition(|p| label(p).starts_with("PvP "));
    assert_eq!(named.len(), 11);
    for piece in named {
        assert!(!catalog.type_guessed(piece), "{}", label(piece));
        assert_eq!(catalog.find(0, &label(piece)), Some(piece));
    }
    for piece in numbered {
        let number = format!(" 0x{:X}", piece.model);
        assert!(piece.kind.is_weapon(), "{}", label(piece));
        assert!(label(piece).ends_with(&number), "{}", label(piece));
    }
}

/// The rows whose guessed (one: known) kind the client's `PvP` item table
/// contradicts, with that table's item type.
const CORRECTED: [(u32, u32); 18] = [
    (0x9b55, 15),
    (0xa047, 12),
    (0x154f1, 12),
    (0x15504, 26),
    (0x15dbb, 12),
    (0x2adc0, 32),
    (0x2aec4, 26),
    (0x2aec9, 26),
    (0x2aece, 26),
    (0x2aed3, 26),
    (0x32480, 35),
    (0x38411, 22),
    (0x387e1, 26),
    (0x458e3, 2),
    (0x458e6, 12),
    (0x458e9, 12),
    (0x458eb, 15),
    (0x458ff, 27),
];

/// The corrected rows carry the client's kind and are no guess. Fails when a
/// row is taken over from GWToolbox again with its rig guess.
#[test]
fn the_clients_item_types_outrank_the_rig_guesses() {
    let catalog = Catalog::labelled().unwrap();
    for (model, item_type) in CORRECTED {
        let row = catalog.find(0, &format!("{model:#x}")).unwrap();
        assert_eq!(u32::from(row.kind.item_type()), item_type, "{model:#x}");
        assert!(!catalog.type_guessed(row), "{model:#x}");
    }
}

/// Every weapon of the client's `PvP` item table that the Armory lists under
/// the same model file has the table's item type and is no guess.
#[test]
#[ignore = "requires the Gw.exe beside EDEN_GAME_DAT"]
fn retail_the_kinds_are_the_clients() {
    let Some(table) = crate::pvp_catalogue::tests::live_catalogue() else {
        return;
    };
    let catalog = Catalog::labelled().unwrap();
    let weapons = || catalog.pieces().iter().filter(|p| p.kind.is_weapon());
    let mut checked = 0;
    for item in (0..).map_while(|i| table.item(i)) {
        for row in weapons().filter(|p| p.model == item.model_file) {
            let label = row.label.as_deref().unwrap_or_default();
            assert_eq!(u32::from(row.kind.item_type()), item.item_type, "{label}");
            assert!(!catalog.type_guessed(row), "{label}");
            checked += 1;
        }
    }
    assert!(checked >= 68, "{checked} rows");
}

/// `/armory`'s lookup: case-insensitive, the player's profession first,
/// then costumes, costume heads, weapons; another profession's armour is
/// not found.
#[test]
fn find_follows_gwtoolboxs_order() {
    let catalog = Catalog::labelled().unwrap();
    let warrior = 1;
    let monk = 3;
    assert_eq!(catalog.find(warrior, "obsidian HELM").unwrap().model, 0x20d);
    assert!(catalog.find(monk, "Obsidian Helm").is_none());
    assert_eq!(
        catalog.find(monk, "Dapper Tuxedo").unwrap().kind,
        PieceKind::Costume
    );
    assert_eq!(
        catalog.find(monk, "Yule Cap").unwrap().kind,
        PieceKind::CostumeHead
    );
    assert_eq!(catalog.find(0, "Chaos Axe").unwrap().model, 0x213b9);
    assert!(
        catalog.find(warrior, "NoHead").is_none(),
        "a slot, not a piece"
    );
    // OURS: `0x<model>`, in the same order.
    assert_eq!(
        catalog
            .find(warrior, "0X20D")
            .and_then(|p| p.label.as_deref()),
        Some("Obsidian Helm")
    );
    assert!(catalog.find(monk, "0x20d").is_none(), "a Warrior's helm");
    assert!(catalog.find(warrior, "0xnothex").is_none());
}

/// A malformed row refuses the file and names its line.
#[test]
fn a_malformed_row_names_its_line() {
    const GOOD: &str = "head\twarrior\tcore\t3\t0x20d\t0x20000006\tObsidian Helm";
    for (bad, why) in [
        (
            "head\twarrior\tcore\t3\t0x20d\t0x20000006",
            "not seven tab-separated columns",
        ),
        (
            "hat\twarrior\tcore\t3\t0x20d\t0x20000006\tX",
            "an unknown kind",
        ),
        (
            "head\tpaladin\tcore\t3\t0x20d\t0x20000006\tX",
            "an unknown profession",
        ),
        (
            "head\twarrior\tcore\t300\t0x20d\t0x20000006\tX",
            "a material that is not a u8",
        ),
        (
            "head\twarrior\tcore\t3\t20d\t0x20000006\tX",
            "a model that is not 0x hex",
        ),
        (
            "head\twarrior\tcore\t3\t0x20d\t0x20000006\t ",
            "an empty label",
        ),
        (
            "head?\twarrior\tcore\t3\t0x20d\t0x20000006\tX",
            "a guessed kind that is not a weapon",
        ),
    ] {
        let text = format!("# comment\n{GOOD}\n\n{bad}\n");
        assert_eq!(
            Catalog::parse(&text),
            Err(CatalogError::Row { line: 4, why }),
            "{bad}"
        );
    }
    assert_eq!(Catalog::parse(GOOD).unwrap().pieces().len(), 1);
}

/// The colour word: `dye1` in the low nibble; four none pack as Gray; the
/// inverse reads the nibbles back.
#[test]
fn dyes_pack_into_the_colour_word() {
    use DyeColor::{Black, Blue, Gray, Green, None, Pink};
    assert_eq!(dye_word([Blue, Green, None, Pink]), 0xD032);
    assert_eq!(dye_word([None; 4]), 0x000B);
    assert_eq!(dyes_of_word(0xD032), [Blue, Green, None, Pink]);
    assert_eq!(
        dyes_of_word(dye_word([Gray, Black, Pink, Blue])),
        [Gray, Black, Pink, Blue]
    );
    assert_eq!(dyes_of_word(0x0001), [None; 4], "1 is not a dye");
    assert_eq!(DyeColor::from_value(0), Some(None));
    assert_eq!(DyeColor::from_value(1), Option::None);
    assert_eq!(DyeColor::from_value(14), Option::None);
    assert_eq!(
        DyeColor::DYES.map(DyeColor::value),
        [2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13]
    );
}

/// **A weapon with no dye picked is shown undyed**: Gray lifts black, so it drew
/// a rectangle round a glowing axe. A picked Gray is Gray, and armour with none
/// keeps Gray. Every weapon that takes dyes reads its word as dyes, where 0 is
/// no recolouring.
///
/// Fails when `dye_word` serves every kind.
#[test]
fn a_weapon_with_no_dye_picked_is_undyed() {
    use crate::agent_model::ground_item::ItemDye;
    use DyeColor::{Gray, None};
    let catalog = Catalog::labelled().unwrap();
    let (mut weapons, mut armour) = (0, 0);
    for piece in catalog.pieces().iter().filter(|p| p.material != 0) {
        let undyed = |dyes| {
            let d = super::piece_data(piece, dyes);
            let dye = ItemDye {
                color: d.color,
                flags: d.flags,
                material: d.material,
            };
            dye.is_identity()
        };
        let weapon = piece.kind.is_weapon();
        assert_eq!(undyed([None; 4]), weapon, "{}", piece.command_name());
        assert!(
            !undyed([Gray, None, None, None]),
            "{}",
            piece.command_name()
        );
        weapons += u32::from(weapon);
        armour += u32::from(!weapon);
    }
    assert!(weapons > 900 && armour > 900, "{weapons} {armour}");
}

/// Slots, item types and the two-hand rule (GWToolbox
/// `GetSlotFromItemType`, `IsBothHands`).
#[test]
fn kinds_map_to_slots_and_item_types() {
    assert_eq!(PieceKind::Shield.slot(), EquipSlot::LeftHand);
    assert_eq!(PieceKind::Offhand.slot(), EquipSlot::LeftHand);
    assert_eq!(PieceKind::Daggers.slot(), EquipSlot::RightHand);
    assert_eq!(PieceKind::Costume.slot(), EquipSlot::CostumeBody);
    assert_eq!(PieceKind::CostumeHead.slot(), EquipSlot::CostumeHead);
    let two: Vec<PieceKind> = PieceKind::ALL
        .into_iter()
        .filter(|k| k.is_two_handed())
        .collect();
    assert_eq!(
        two,
        [
            PieceKind::Bow,
            PieceKind::Hammer,
            PieceKind::Scythe,
            PieceKind::Staff
        ]
    );
    for kind in PieceKind::ALL {
        assert_eq!(PieceKind::from_item_type(kind.item_type()), Some(kind));
        assert_eq!(PieceKind::from_tsv_name(kind.tsv_name()), Some(kind));
    }
    assert_eq!(PieceKind::Costume.item_type(), 44);
    assert_eq!(PieceKind::Legs.item_type(), 19);
    for (index, slot) in EquipSlot::ALL.into_iter().enumerate() {
        assert_eq!(slot.index(), index);
        assert_eq!(EquipSlot::from_index(index), Some(slot));
    }
    assert_eq!(EquipSlot::from_index(EQUIP_SLOTS), Option::None);
}

/// The flags word's fields: the Obsidian Helm's record,
/// `0x044400e7`, is a type-17 Warrior piece.
#[test]
fn the_flags_word_names_type_and_profession() {
    const OBSIDIAN_HELM: u32 = 0x0444_00e7;
    assert_eq!(profession_of_flags(OBSIDIAN_HELM), 1);
    assert_eq!(
        kind_of_composite_type(super::composite_type_of_flags(OBSIDIAN_HELM)),
        Some(PieceKind::Head)
    );
    assert_eq!(kind_of_composite_type(19), Some(PieceKind::Head));
    assert_eq!(kind_of_composite_type(14), Some(PieceKind::Boots));
    assert_eq!(kind_of_composite_type(13), Option::None, "hair");
    assert_eq!(campaign_of_race(3), Some(Campaign::EyeOfTheNorth));
    assert_eq!(campaign_of_race(4), Option::None);
}

/// The composite data file in its on-disk shape (`data.rs`): one race,
/// `lists` as `(profession, type, ids)`, then a presence-less record per
/// flags word.
fn composite(lists: &[(usize, usize, &[u16])], flags: &[u32]) -> CompositeData {
    let mut out = vec![1u8];
    for profession in 0..CHAR_PROFESSIONS {
        for composite_type in 0..COMPOSITE_TYPES {
            let ids: &[u16] = lists
                .iter()
                .find(|(p, t, _)| (*p, *t) == (profession, composite_type))
                .map_or(&[], |(_, _, ids)| ids);
            out.extend_from_slice(&(ids.len() as u16).to_le_bytes());
            for id in ids {
                out.extend_from_slice(&id.to_le_bytes());
            }
        }
    }
    for &f in flags {
        // Presence bits off: each record is its flags word alone.
        out.extend_from_slice(&(f & !eden_assets::composite::PRESENCE_MASK).to_le_bytes());
    }
    CompositeData::parse(&out).unwrap()
}

/// A flags word of composite `ty` for `profession`.
const fn flags(ty: u32, profession: u32) -> u32 {
    ty << 22 | profession << 18
}

/// Derived pieces: unnamed armour of its flags' type and profession and its
/// race's campaign, in that profession and campaign's commonest labelled
/// material; the Warrior-row costume and hat become costumes of no
/// profession; labelled ids, hair and profession-less items are skipped.
#[test]
fn derived_pieces_come_from_the_flags_and_the_lists() {
    let costume = COSTUME as usize;
    let hat = HAT as usize;
    let mut words = vec![0u32; costume + 1];
    words[1] = flags(15, 1);
    words[2] = flags(18, 2);
    words[3] = flags(12, 2);
    words[4] = flags(14, 0);
    words[costume] = flags(15, 1);
    words[hat] = flags(17, 1);
    let data = composite(
        &[
            (1, 15, &[1, COSTUME as u16]),
            (2, 18, &[2]),
            (2, 12, &[3]),
            (1, 17, &[HAT as u16]),
        ],
        &words,
    );
    let labelled = Catalog::parse(
        "chest\twarrior\tcore\t3\t0x1\t0x20000006\tKnown\n\
         legs\tranger\tprophecies\t7\t0x100\t0x20000006\tA\n\
         legs\tranger\tnightfall\t9\t0x101\t0x20000006\tB\n\
         boots\tranger\tnightfall\t9\t0x102\t0x20000006\tC",
    )
    .unwrap();
    let named = labelled.pieces().len();
    let catalog = labelled.with_derived(&data, &fixture::sets());
    let derived: Vec<_> = catalog.pieces()[named..]
        .iter()
        .map(|p| (p.model, p.kind, p.profession, p.campaign, p.label.clone()))
        .collect();
    assert_eq!(
        derived,
        [
            (2, PieceKind::Legs, 2, Campaign::Prophecies, Option::None),
            (
                HAT,
                PieceKind::CostumeHead,
                0,
                Campaign::Prophecies,
                Option::None
            ),
            (
                COSTUME,
                PieceKind::Costume,
                0,
                Campaign::Prophecies,
                Option::None
            ),
        ]
    );
    let legs = &catalog.pieces()[named];
    assert_eq!(legs.caption(), "0x2", "no word: the header says Unnamed");
    // `/armory 0x<model>` finds an unnamed piece (its right-click copy).
    assert_eq!(legs.command_name(), "0x2");
    assert_eq!(catalog.find(2, "0x2").map(|p| p.model), Some(2));
    // The Ranger's Prophecies material, not its commoner Nightfall one.
    assert_eq!(legs.material, 7, "its profession and campaign's");
    let costume = &catalog.pieces()[named + 2];
    assert_eq!(costume.material, 0, "no labelled costume: undyed");
}

/// The costume override: a costume body gives each body slot the profession's piece of its
/// set, a festival hat the head; no costume, no profession, a non-body slot, or a placeholder
/// set: none.
#[test]
fn the_costume_override_is_the_clients() {
    let sets = fixture::sets();
    assert_eq!(sets.counts(), (2, 1));
    let warrior = 1;
    let monk = 3;
    let dervish = 10;
    assert_eq!(
        sets.override_for(EquipSlot::Chest, warrior, COSTUME, 0),
        Some(COSTUME)
    );
    assert_eq!(
        sets.override_for(EquipSlot::Legs, monk, COSTUME, 0),
        Some(0x1000 + 2 * 0x10 + 1)
    );
    assert_eq!(
        sets.override_for(EquipSlot::Boots, monk, COSTUME, 0),
        Some(0x1020)
    );
    assert_eq!(
        sets.override_for(EquipSlot::Gloves, dervish, COSTUME, 0),
        Some(0x1000 + 9 * 0x10 + 2)
    );
    assert_eq!(
        sets.override_for(EquipSlot::Head, dervish, 0, HAT),
        Some(0x2009)
    );
    assert_eq!(
        sets.override_for(EquipSlot::Head, monk, COSTUME, 0),
        Option::None
    );
    assert_eq!(
        sets.override_for(EquipSlot::Chest, monk, 0, HAT),
        Option::None
    );
    assert_eq!(
        sets.override_for(EquipSlot::Chest, 0, COSTUME, 0),
        Option::None
    );
    assert_eq!(
        sets.override_for(EquipSlot::Chest, 11, COSTUME, 0),
        Option::None
    );
    assert_eq!(
        sets.override_for(EquipSlot::RightHand, monk, COSTUME, HAT),
        Option::None
    );
    // Only the Warrior row names a set: a Monk piece of it is no costume.
    assert_eq!(sets.body_set(0x1023), Option::None);
    assert_eq!(sets.body_set(COSTUME), Some(0));
    assert_eq!(sets.body_set(0), Option::None, "the placeholder set");
    assert_eq!(
        CostumeSets::default().override_for(EquipSlot::Chest, monk, COSTUME, 0),
        Option::None
    );
}

/// Retail: every labelled armour and costume row whose model is a composite
/// item agrees with the item's flags (type → slot, profession; a costume is
/// a Warrior chest, a costume head a Warrior headpiece), every costume is
/// a set of the exe's tables, and the derived catalog adds the unnamed
/// rest (3,803 items). Skips without `EDEN_GAME_DAT` (and its sibling the game
/// executable).
#[test]
#[ignore = "needs the retail Gw.dat and Gw.exe; set EDEN_GAME_DAT"]
fn retail_labels_agree_with_the_composite_table() {
    let Some(dat) = crate::retail_dat::game_dat() else {
        return;
    };
    let mut archive = eden_container::legacy::LegacyArchive::open_path(&dat).unwrap();
    let bytes = archive
        .read_plain(eden_assets::composite::COMPOSITE_DATA_FILE_ID)
        .unwrap();
    let data = CompositeData::parse(&bytes).unwrap();
    let sets = CostumeSets::client();
    let labelled = Catalog::labelled().unwrap();
    let mut checked = 0usize;
    for p in labelled.pieces().iter().filter(|p| !p.kind.is_weapon()) {
        let Some(item) = data.item(p.model) else {
            continue;
        };
        let kind = kind_of_composite_type(super::composite_type_of_flags(item.flags));
        let profession = profession_of_flags(item.flags);
        let (want_kind, want_profession) = match p.kind {
            PieceKind::Costume => {
                assert!(sets.body_set(p.model).is_some(), "{p:?}");
                (PieceKind::Chest, 1)
            }
            PieceKind::CostumeHead => {
                assert!(sets.hat_set(p.model).is_some(), "{p:?}");
                (PieceKind::Head, 1)
            }
            other => (other, p.profession),
        };
        assert_eq!(
            (kind, profession),
            (Some(want_kind), want_profession),
            "{p:?}"
        );
        checked += 1;
    }
    let full = labelled.clone().with_derived(&data, &sets);
    let unnamed = full.pieces().len() - labelled.pieces().len();
    println!(
        "{checked} labelled composite rows agree; {unnamed} unnamed pieces derived; {:?} costume sets",
        sets.counts()
    );
    assert_eq!(
        checked, 1351,
        "GWTB's composite rows: all but the 11 auras/eyes"
    );
    assert!(unnamed > 1000);
}

/// The dye record (which pieces take dyes): every
/// unnamed piece's icon drawn in Red and in Blue (its derived material); a
/// piece whose two icons differ takes dyes. Prints the counts per kind and
/// one `NODYE` line per piece that does not (or has no material); asserts
/// only that most dye, as the labelled ones do.
#[test]
#[ignore = "needs the retail Gw.dat; set EDEN_GAME_DAT"]
fn retail_unnamed_pieces_take_dyes() {
    use crate::ui_art::{ItemDye, UiArt};
    use DyeColor::{Blue, None, Red};
    /// The record's columns.
    const TAKES: usize = 0;
    const NO_DYE: usize = 1;
    const NO_MATERIAL: usize = 2;
    /// A white icon: no UI geometry.
    const NO_ICON: usize = 3;
    let Some(dat) = crate::retail_dat::game_dat() else {
        return;
    };
    let sets = CostumeSets::client();
    let labelled = Catalog::labelled().unwrap();
    let named = labelled.pieces().len();
    let full = labelled.with_archive(&dat, &sets).unwrap();
    let mut art = UiArt::open(&dat).unwrap();
    let mut counts = std::collections::BTreeMap::<String, [usize; 4]>::new();
    // The labelled armour too, as the measure's calibration ("named").
    let armour = full
        .pieces()
        .iter()
        .enumerate()
        .filter(|(_, p)| !p.kind.is_weapon());
    for (i, p) in armour {
        let unnamed = i >= named;
        let icon = |art: &mut UiArt, dye| {
            let data = super::piece_data(p, [dye, None, None, None]);
            let dye = ItemDye {
                flags: data.flags,
                color: data.color,
                material: data.material,
            };
            art.item_icon(p.model, dye)
                .ok()
                .filter(|i| i.width > 1)
                .map(|i| i.rgba.clone())
        };
        let red = icon(&mut art, Red);
        let at = if p.material == 0 {
            NO_MATERIAL
        } else if red.is_none() {
            NO_ICON
        } else if red != icon(&mut art, Blue) {
            TAKES
        } else {
            NO_DYE
        };
        if at != TAKES && unnamed {
            println!(
                "NODYE {:?} p{} {:?} m{} {:#x}",
                p.kind, p.profession, p.campaign, p.material, p.model
            );
        }
        let group = if unnamed { "unnamed" } else { "named" };
        let row = counts.entry(format!("{group} {:?}", p.kind)).or_default();
        row[at] += 1;
    }
    let mut total = [0usize; 4];
    for (kind, row) in &counts {
        println!(
            "DYE {kind}: {} take, {} do not, {} no material, {} no icon",
            row[TAKES], row[NO_DYE], row[NO_MATERIAL], row[NO_ICON]
        );
        if kind.starts_with("unnamed") {
            for (t, r) in total.iter_mut().zip(row) {
                *t += r;
            }
        }
    }
    println!("DYE unnamed all: {total:?}");
    assert!(
        total[TAKES] > total[NO_DYE] + total[NO_MATERIAL],
        "most unnamed pieces take dyes"
    );
}

/// One labelled piece's item data, undyed.
fn piece(label: &str, profession: u8) -> crate::inventory::ItemData {
    let catalog = Catalog::labelled().unwrap();
    super::piece_data(
        catalog.find(profession, label).unwrap(),
        [DyeColor::None; 4],
    )
}

/// **GWTOOLBOX'S CLEARING RULES** (`SetArmorItem`): a two-handed weapon
/// empties the off-hand; an off-hand over a two-handed weapon empties the
/// weapon hand; a headpiece empties the costume head; a body piece empties
/// the costume body unless it is a costume set's piece; file id 0 empties
/// the slot. Reset and a real change drop overrides; the effective slots
/// are the real ones under them.
#[test]
fn the_preview_keeps_gwtoolboxs_clearing_rules() {
    use super::{Preview, Slots};
    use crate::inventory::ItemData;
    let sets = fixture::sets();
    let warrior = 1;
    let real_shield = ItemData {
        file_id: 0x5555,
        item_type: PieceKind::Shield.item_type(),
        ..ItemData::default()
    };
    let mut real: Slots = [None; EQUIP_SLOTS];
    real[EquipSlot::LeftHand.index()] = Some(real_shield);
    let mut preview = Preview::default();
    assert!(!preview.is_active());

    let axe = piece("Chaos Axe", 0);
    assert!(preview.apply(axe, &preview.effective(&real), &sets));
    assert_eq!(
        preview.effective(&real)[1],
        Some(real_shield),
        "an axe keeps the shield"
    );
    let bow = piece("Eternal Bow", 0);
    preview.apply(bow, &preview.effective(&real), &sets);
    assert_eq!(preview.effective(&real)[0].unwrap().file_id, bow.file_id);
    assert_eq!(
        preview.effective(&real)[1],
        Option::None,
        "a bow empties the off-hand"
    );
    let focus = piece("Bone Idol", 0);
    preview.apply(focus, &preview.effective(&real), &sets);
    assert_eq!(
        preview.effective(&real)[0],
        Option::None,
        "a focus empties the bow's hand"
    );
    assert_eq!(preview.effective(&real)[1].unwrap().file_id, focus.file_id);

    let hat = piece("Yule Cap", 0);
    preview.apply(hat, &preview.effective(&real), &sets);
    assert!(preview.effective(&real)[EquipSlot::CostumeHead.index()].is_some());
    preview.apply(
        piece("Obsidian Helm", warrior),
        &preview.effective(&real),
        &sets,
    );
    assert_eq!(
        preview.effective(&real)[EquipSlot::CostumeHead.index()],
        Option::None
    );

    let costume = crate::inventory::ItemData {
        file_id: COSTUME,
        item_type: PieceKind::Costume.item_type(),
        ..ItemData::default()
    };
    preview.apply(costume, &preview.effective(&real), &sets);
    let set_piece = ItemData {
        file_id: 0x1021,
        item_type: PieceKind::Legs.item_type(),
        ..ItemData::default()
    };
    preview.apply(set_piece, &preview.effective(&real), &sets);
    assert!(
        preview.effective(&real)[EquipSlot::CostumeBody.index()].is_some(),
        "a costume set's piece keeps the costume"
    );
    preview.apply(
        piece("Obsidian Cuirass", warrior),
        &preview.effective(&real),
        &sets,
    );
    assert_eq!(
        preview.effective(&real)[EquipSlot::CostumeBody.index()],
        Option::None
    );

    let none = ItemData {
        file_id: 0,
        item_type: PieceKind::Chest.item_type(),
        ..ItemData::default()
    };
    preview.apply(none, &preview.effective(&real), &sets);
    assert_eq!(
        preview.effective(&real)[EquipSlot::Chest.index()],
        Option::None
    );
    assert!(
        !preview.apply(ItemData::default(), &real, &sets),
        "type 0 is no piece"
    );

    preview.real_changed(EquipSlot::LeftHand);
    assert_eq!(
        preview.effective(&real)[1],
        Some(real_shield),
        "the real equip shows"
    );
    preview.reset();
    assert!(!preview.is_active());
    assert_eq!(preview.effective(&real), real);
}

/// A labelled piece previews with its material and the chosen dyes; a
/// derived one (no material) with the packed identity colour, undyed.
#[test]
fn a_piece_without_a_material_previews_undyed() {
    use DyeColor::{Blue, None};
    let catalog = Catalog::labelled().unwrap();
    let helm = catalog.find(1, "Obsidian Helm").unwrap();
    let data = super::piece_data(helm, [Blue, None, None, None]);
    assert_eq!(
        (data.material, data.color, data.flags),
        (3, 0x2, ARMOR_FLAGS)
    );
    let unnamed = super::Piece {
        label: Option::None,
        material: 0,
        ..helm.clone()
    };
    let data = super::piece_data(&unnamed, [Blue, None, None, None]);
    assert_eq!(data.color, eden_assets::composite::ITEM_COLOR_IDENTITY);
}

/// `/armory`'s parse (GWToolbox `CmdArmory`): the quoted label and up to
/// four dyes; `reset`; no argument or a bad dye is the syntax line; any
/// other command is not ours.
#[test]
fn the_armory_command_parses_like_gwtoolboxs() {
    use super::{ArmoryCommand, ArmoryCommandError, parse_command};
    use DyeColor::{Blue, Pink};
    assert_eq!(
        parse_command("/armory reset"),
        Some(Ok(ArmoryCommand::Reset))
    );
    assert_eq!(
        parse_command("/armory \"Elite Sunspear Raiment\"  2 13"),
        Some(Ok(ArmoryCommand::Preview {
            label: "Elite Sunspear Raiment".to_owned(),
            dyes: [Some(Blue), Some(Pink), Option::None, Option::None],
        }))
    );
    assert_eq!(
        parse_command("/armory NoHead"),
        Some(Ok(ArmoryCommand::Preview {
            label: "NoHead".to_owned(),
            dyes: [Option::None; 4],
        }))
    );
    assert_eq!(
        parse_command("/armory"),
        Some(Err(ArmoryCommandError::Syntax))
    );
    for bad in ["/armory X 1", "/armory X 14", "/armory X red"] {
        assert_eq!(
            parse_command(bad),
            Some(Err(ArmoryCommandError::Syntax)),
            "{bad}"
        );
    }
    assert_eq!(parse_command("/age"), Option::None);
    assert_eq!(parse_command("armory reset"), Option::None);
}

/// `/armory`'s resolve: a piece starts from the slot's dyes and each given
/// dye replaces one; `No…` empties its slot; an unknown label is GWToolbox's
/// warning; a piece without material stays undyed.
#[test]
fn the_armory_command_resolves_against_the_slot() {
    use super::{ArmoryAction, ArmoryCommandError, Slots, parse_command};
    use crate::inventory::ItemData;
    let catalog = Catalog::labelled().unwrap();
    let warrior = 1;
    let mut drawn: Slots = [Option::None; EQUIP_SLOTS];
    drawn[EquipSlot::Head.index()] = Some(ItemData {
        file_id: 0x35,
        item_type: PieceKind::Head.item_type(),
        material: 3,
        color: 0xBA92,
        value: 0,
        flags: ARMOR_FLAGS,
    });
    let resolve = |line: &str| {
        parse_command(line)
            .unwrap()
            .unwrap()
            .resolve(&catalog, warrior, &drawn)
    };
    let Ok(ArmoryAction::Apply(helm)) = resolve("/armory \"obsidian helm\" 5") else {
        panic!("a helm");
    };
    assert_eq!(
        (helm.file_id, helm.material, helm.color),
        (0x20d, 3, 0xBA95)
    );
    assert_eq!(
        resolve("/armory 0x20d 5"),
        Ok(ArmoryAction::Apply(helm)),
        "by model"
    );
    assert_eq!(
        resolve("/armory nochest"),
        Ok(ArmoryAction::Clear(EquipSlot::Chest))
    );
    assert_eq!(resolve("/armory reset"), Ok(ArmoryAction::Reset));
    assert_eq!(
        resolve("/armory \"Monk Thing\""),
        Err(ArmoryCommandError::NotFound("Monk Thing".to_owned()))
    );
    let Ok(ArmoryAction::Apply(axe)) = resolve("/armory \"Chaos Axe\" 2") else {
        panic!("an axe");
    };
    assert_eq!(
        (axe.color, axe.material),
        (0x2, 3),
        "no axe worn: from none"
    );
}

/// A section's tree header "Kind (n)": a client caption inside the guild
/// window's category header `0x839c` with the count, an Eden caption in its
/// counted row. Catches a header that drops the count or the client's caption.
#[test]
fn a_section_header_counts_in_the_caption_s_own_table() {
    use crate::eden_text::EdenText;
    use crate::ui_strings::StringKey;
    let head = PieceKind::Head.caption();
    assert_eq!(head.key(), StringKey::Id(0x181));
    assert_eq!(
        head.counted(41),
        StringKey::nested_numbered(0x839c, &[0x181], 41).expect("one id")
    );
    let axes = PieceKind::Axe.caption();
    assert_eq!(
        axes.counted(2),
        StringKey::Eden {
            text: EdenText::ArmoryAxesCount,
            num: Some(2)
        }
    );
    assert_eq!(
        axes.key(),
        StringKey::Eden {
            text: EdenText::ArmoryAxes,
            num: None
        }
    );
}

/// A doll's worn pieces show their costume sets' auras: any profession's piece
/// of a body set (the doll holds the overridden pieces), a hat of a hat set,
/// each once; a set with no aura and a plain piece show none. Catches matching
/// the Warrior row only, or the costume item alone.
#[test]
fn a_dolls_worn_costume_pieces_show_their_auras() {
    use eden_exedata::idiom::{CostumeAuras, NO_COSTUME_AURA};
    let sets = fixture::sets().with_auras(CostumeAuras {
        body: vec![41, NO_COSTUME_AURA],
        hats: vec![42],
    });
    // A Ranger's (row 1) costume legs and boots, and a Monk's (row 4) hat.
    assert_eq!(sets.worn_auras([0x1011, 0x1010, 0x2004]), [41, 42]);
    assert_eq!(sets.worn_auras([COSTUME]), [41]);
    assert_eq!(sets.worn_auras([HAT, 7]), [42]);
    assert_eq!(sets.worn_auras([7, 0]), Vec::<u32>::new());
}

/// Every weapon row names a model file of the archive (not a texture, as
/// GWToolbox's Zodiac Shield row does).
#[test]
#[ignore = "needs the retail Gw.dat; set EDEN_GAME_DAT"]
fn retail_every_weapon_row_names_a_model_file() {
    let Some(dat) = crate::retail_dat::game_dat() else {
        return;
    };
    let mut archive = eden_container::legacy::LegacyArchive::open_path(&dat).unwrap();
    let catalog = Catalog::labelled().unwrap();
    let weapons = catalog.pieces().iter().filter(|p| p.kind.is_weapon());
    let models: std::collections::BTreeSet<u32> = weapons.map(|p| p.model).collect();
    let not_models: Vec<String> = models
        .iter()
        .filter(|&&model| {
            let plain = archive.read_plain(model).unwrap_or_default();
            // The container's magic, then its type: a model's is 2.
            !plain.starts_with(b"ffna\x02")
        })
        .map(|model| format!("{model:#x}"))
        .collect();
    assert_eq!(not_models, [""; 0], "of {}", models.len());
    assert_eq!(models.len(), 1012 + 6 + 46);
}

/// Survey, for after a game update: the item models that may be weapons the
/// table lacks. Prints id, rig and shape hash of every model file with an
/// icon that is no copy (geometry and texture names) of a listed weapon or
/// of one already printed, on a rig few unlisted models share; armour and
/// plain props sit on rigs hundreds share. Draws their icons to
/// `EDEN_SCAN_OUT`, sixteen to a row in the printed order. The kind and
/// whether it is a weapon at all are for the eye.
///
/// ```text
/// EDEN_GAME_DAT=<archive> EDEN_SCAN_OUT=<sheet.ppm> cargo test -p eden-client --lib -- --ignored --nocapture survey_the_item_models_the_armory_lacks
/// ```
#[test]
#[ignore = "a survey over the whole archive; needs EDEN_GAME_DAT"]
#[expect(
    clippy::integer_division,
    reason = "a sheet's pixel to its icon, and a blend in whole 255ths"
)]
fn survey_the_item_models_the_armory_lacks() {
    use crate::ui_art::{ItemDye, UiArt};
    use std::collections::{BTreeMap, BTreeSet};
    /// Unlisted models a rig may have here (armour's have hundreds, the
    /// weapons' at most twenty).
    const RARE: usize = 40;
    /// The geometry chunk, its rig hash, and the texture names.
    const GEOMETRY: u32 = 0xFA0;
    const RIG: usize = 0x0C;
    const TEXTURES: u32 = 0xFA5;
    let Some(dat) = crate::retail_dat::game_dat() else {
        return;
    };
    let mut archive = eden_container::legacy::LegacyArchive::open_path(&dat).unwrap();
    let ids: BTreeSet<u32> = archive.directory_records().map(|r| r.file_id).collect();
    // The rig and what makes two models copies.
    let mut model = |id: u32| {
        let raw = archive.read_head_raw(id).ok()?;
        let head = raw.plain_prefix(id, 5).ok()?;
        let plain = head
            .starts_with(b"ffna\x02")
            .then(|| raw.into_plain(id).ok())??;
        let chunks = eden_assets::map::MapChunks::parse(&plain).ok()?;
        let chunk = |kind| chunks.iter().find(|c| c.id.raw() == kind).map(|c| c.bytes);
        let geometry = chunk(GEOMETRY)?;
        let rig = u32::from_le_bytes(geometry.get(RIG..RIG + 4)?.try_into().ok()?);
        let mut shape = std::hash::DefaultHasher::new();
        std::hash::Hash::hash(&(geometry, chunk(TEXTURES)), &mut shape);
        Some((rig, std::hash::Hasher::finish(&shape)))
    };
    let catalog = Catalog::labelled().unwrap();
    let listed = catalog.pieces().iter().filter(|p| p.kind.is_weapon());
    let mut seen: BTreeSet<_> = listed.filter_map(|p| model(p.model)).collect();
    let mut rigs: BTreeMap<u32, Vec<(u32, u64)>> = BTreeMap::new();
    for id in ids {
        if let Some((rig, shape)) = model(id).filter(|&m| seen.insert(m)) {
            rigs.entry(rig).or_default().push((id, shape));
        }
    }
    let mut art = UiArt::open(&dat).unwrap();
    let dye = ItemDye {
        flags: 0x2000_0000,
        color: 0,
        material: 0,
    };
    // A file that is no model has the icon a model without one gets.
    let none = art.item_icon(0x2b1b6, dye).unwrap();
    let mut icons = Vec::new();
    for (rig, models) in rigs.iter().filter(|(_, models)| models.len() <= RARE) {
        for &(id, shape) in models {
            let icon = art.item_icon(id, dye).ok();
            if let Some(icon) = icon.filter(|i| i.rgba != none.rgba) {
                println!("{id:#x}\trig {rig:#010x}\tshape {shape:016x}");
                icons.push(icon);
            }
        }
    }
    println!("{} models", icons.len());
    if let Some(out) = std::env::var_os("EDEN_SCAN_OUT") {
        let side = 64;
        let rows = icons.len().div_ceil(16);
        let mut sheet = format!("P6 {} {} 255\n", 16 * side, rows * side).into_bytes();
        for (y, x) in (0..rows * side).flat_map(|y| (0..16 * side).map(move |x| (y, x))) {
            let icon = icons.get(y / side * 16 + x / side);
            let at = (y % side * side + x % side) * 4;
            let texel = icon.and_then(|i| i.rgba.get(at..at + 4));
            let &[r, g, b, a] = texel.unwrap_or(&[0; 4]) else {
                unreachable!("four bytes")
            };
            let over = |c: u8| (u32::from(c) * u32::from(a) + 80 * (255 - u32::from(a))) / 255;
            sheet.extend([r, g, b].map(|c| u8::try_from(over(c)).unwrap()));
        }
        std::fs::write(out, sheet).unwrap();
    }
}
