use super::{CharacterSummary, CharacterSummaryError, Guid, PieceDye, V8_LEN, VERSION};

/// Builds a summary from the field table in the module docs, byte by
/// byte.
///
/// ⚠ **This is the only way a summary enters these tests.** A real blob is an
/// account fingerprint and holds leftover memory.
///
/// `padding` is the byte both padding regions are filled with, so a test can
/// prove the decode is indifferent to them.
fn summary(
    version: u16,
    last_outpost: u16,
    appearance: u32,
    guild: [u8; 16],
    flags: u16,
    piece_count: u8,
    padding: u8,
) -> Vec<u8> {
    let mut out = version.to_le_bytes().to_vec();
    out.extend_from_slice(&last_outpost.to_le_bytes());
    out.extend_from_slice(&0x1234_5678u32.to_le_bytes()); // lastTimePlayed
    out.extend_from_slice(&appearance.to_le_bytes());
    out.extend_from_slice(&guild);
    out.extend_from_slice(&flags.to_le_bytes());
    out.extend_from_slice(&[padding; 2]); // +0x1e
    out.push(piece_count);
    out.extend_from_slice(&[padding; 4]); // +0x21
    out.extend_from_slice(&[0u8; 25]); // pieces[5], 5 bytes each
    assert_eq!(out.len(), V8_LEN, "the field table must come out at 62");
    out
}

/// Where `pieces[]` starts, from the field table in the module docs.
const PIECES_AT: usize = 0x25;

/// Replaces a built summary's five `pieces[]` slots with `ids`, each
/// element `{u16 compositeId, u16 color, u8 material}`.
///
/// `cosmetic` fills the three bytes after the id as raw bytes, so a test
/// can prove the decode reads the id and its dye at the right boundary:
/// with fill `0xEE` the colour must be `0xEEEE` and the material `0xEE`,
/// and any other split of those three bytes gives different numbers.
fn with_pieces(mut bytes: Vec<u8>, ids: &[u16], cosmetic: u8) -> Vec<u8> {
    bytes.truncate(PIECES_AT);
    for id in ids {
        bytes.extend_from_slice(&id.to_le_bytes());
        bytes.extend_from_slice(&[cosmetic; 3]);
    }
    assert_eq!(bytes.len(), V8_LEN, "five slots is what makes it 62");
    bytes
}

/// Replaces the five slots with `(id, color, material)` triples, each
/// field written at its own offset.
fn with_dyed_pieces(mut bytes: Vec<u8>, pieces: &[(u16, u16, u8)]) -> Vec<u8> {
    bytes.truncate(PIECES_AT);
    for &(id, color, material) in pieces {
        bytes.extend_from_slice(&id.to_le_bytes());
        bytes.extend_from_slice(&color.to_le_bytes());
        bytes.push(material);
    }
    assert_eq!(bytes.len(), V8_LEN, "five slots is what makes it 62");
    bytes
}

/// The default shape: Prophecies, level 20, not `PvP`, no guild,
/// Warrior/Monk.
fn flags(campaign: u16, level: u16, is_pvp: u16, secondary: u16, helm: u16) -> u16 {
    campaign | (level << 4) | (is_pvp << 9) | (secondary << 10) | (helm << 14)
}

/// Every field lands in the right place at once.
///
/// Each value is distinct from every other, so a field reading its neighbour's
/// bits fails. The profession bit positions rest on GWCA and Headquarter.
#[test]
fn a_well_formed_version_8_summary_decodes_every_field() {
    let bytes = summary(
        VERSION,
        449,
        1 << 20, // primaryProfession = 1
        [0u8; 16],
        flags(1, 20, 0, 3, 0),
        5,
        0,
    );

    let s = CharacterSummary::parse(&bytes).expect("a 62-byte version-8 summary must decode");

    assert_eq!(s.version, VERSION);
    assert_eq!(s.last_outpost, 449);
    assert_eq!(s.campaign, 1, "Prophecies");
    assert_eq!(s.level, 20);
    assert!(!s.is_pvp);
    assert!(!s.has_guild);
    assert_eq!(s.piece_count, 5);
    assert_eq!(s.primary_profession, 1);
    assert_eq!(s.secondary_profession, 3);
}

/// The appearance word arrives whole and the five pieces decode as
/// composite item ids, dye bytes and all stepped over.
///
/// This is what armour rests on: `composite::resolve` takes exactly these two
/// values.
///
/// Fails on a word read at the wrong offset or masked on the way out, a piece
/// stride other than five, or a piece's cosmetic bytes read into its id, which
/// `0xEE` fill would turn into `0xEE__`. The five ids are distinct and none is
/// a permutation of another, so a slot read from its neighbour fails too.
#[test]
fn the_appearance_word_and_the_worn_item_ids_decode() {
    let appearance = 0x8765_4321;
    let ids = [0x0111u16, 0x0222, 0x0333, 0x0444, 0x0555];
    let bytes = with_pieces(
        summary(
            VERSION,
            449,
            appearance,
            [0u8; 16],
            flags(1, 20, 0, 3, 0),
            5,
            0xDD,
        ),
        &ids,
        0xEE,
    );

    let s = CharacterSummary::parse(&bytes).expect("a 62-byte version-8 summary must decode");

    assert_eq!(s.appearance_word, appearance, "carried whole, not masked");
    assert_eq!(s.pieces, ids);
    assert_eq!(s.worn(), &ids[..]);
    // The three bytes after each id are `{u16 color, u8 material}`, not
    // `{u8, u8, u8}`: a 0xEE fill must land as 0xEEEE and 0xEE.
    assert_eq!(
        s.dyes,
        [PieceDye {
            color: 0xEEEE,
            material: 0xEE
        }; 5]
    );
    // The professions still come out of the same word.
    assert_eq!(u32::from(s.primary_profession), (appearance >> 20) & 0xF);
}

/// Each piece's three cosmetic bytes split `{u16 color, u8 material}`,
/// and every slot keeps its own pair.
///
/// The values tell this layout apart from GWCA's `DyeInfo`, which would read the
/// same fifteen bytes as `{u8 tint, u8 c1:4 c2:4, u8 c3:4 c4:4}` per slot.
///
/// Fails on a colour read as one byte or three, a material read at `+0x03`, a
/// slot stride other than five, or the two halves of the colour swapped, which
/// the asymmetric `0x1234` catches.
#[test]
fn each_piece_carries_a_colour_word_and_a_material_byte() {
    let pieces = [
        (0x0111u16, 0x1234u16, 0x07u8),
        (0x0222, 0x0005, 0x01),
        (0x0333, 0xE038, 0x00),
        (0x0444, 0x0000, 0x00),
        (0x0555, 0xFFFF, 0x31),
    ];
    let bytes = with_dyed_pieces(
        summary(VERSION, 0, 0, [0u8; 16], flags(1, 20, 0, 0, 0), 5, 0xDD),
        &pieces,
    );

    let s = CharacterSummary::parse(&bytes).expect("a 62-byte version-8 summary must decode");

    for (i, &(id, color, material)) in pieces.iter().enumerate() {
        assert_eq!(s.pieces[i], id, "slot {i} id");
        assert_eq!(s.dyes[i], PieceDye { color, material }, "slot {i} dye");
    }
    assert_eq!(s.worn().len(), 5);
    assert_eq!(s.worn_dyes().len(), 5);
    assert_eq!(s.worn_dyes()[0].color, 0x1234);
}

/// `worn` is the prefix `pieceCount` declares, a count past the five slots
/// yields the five that exist rather than an error (nothing shows that five is
/// the only value), and `worn_dyes` stays index-for-index with it.
///
/// Fails when `worn` returns the whole array whatever the count, or panics on a
/// count of 9.
#[test]
fn worn_and_worn_dyes_are_the_prefix_the_count_declares() {
    let pieces = [
        (1u16, 0x0002u16, 1u8),
        (2, 0x0003, 1),
        (3, 0x0004, 1),
        (4, 0x0005, 1),
        (5, 0x0006, 1),
    ];
    let ids = pieces.map(|p| p.0);
    for (count, expected) in [(0u8, 0usize), (1, 1), (3, 3), (5, 5), (9, 5), (255, 5)] {
        let bytes = with_dyed_pieces(
            summary(VERSION, 0, 0, [0u8; 16], flags(1, 20, 0, 0, 0), count, 0),
            &pieces,
        );
        let s = CharacterSummary::parse(&bytes).expect("the layout is unchanged by the count");

        assert_eq!(s.worn().len(), expected, "count {count}");
        assert_eq!(s.worn(), ids.get(..expected).expect("expected <= 5"));
        assert_eq!(s.worn_dyes().len(), expected, "count {count}");
        for (i, dye) in s.worn_dyes().iter().enumerate() {
            assert_eq!(dye.color, pieces[i].1, "count {count}, slot {i}");
        }
    }
}

/// `level` is five bits, not GWCA's six.
///
/// This is the regression test for the one place the reference projects
/// are known wrong: with `isPvP` set, a 6-bit mask reads level 20 as
/// **52**.
#[test]
fn a_pvp_character_is_not_level_52() {
    let bytes = summary(VERSION, 0, 0, [0u8; 16], flags(0, 20, 1, 0, 0), 5, 0);

    let s = CharacterSummary::parse(&bytes).expect("must decode");

    assert_eq!(s.level, 20, "6-bit mask would give 52");
    assert!(s.is_pvp);
    assert_eq!(s.campaign, 0, "campaign == 0 iff isPvP");
}

/// Each bitfield is isolated: setting every one to its maximum leaves
/// each reading its own width, and `helmStatus` — which this module does
/// not surface — cannot bleed into `secondaryProfession`.
#[test]
fn a_saturated_flags_word_does_not_bleed_between_bitfields() {
    let bytes = summary(
        VERSION,
        u16::MAX,
        u32::MAX,
        [0xFF; 16],
        flags(0xF, 0x1F, 1, 0xF, 0x3),
        u8::MAX,
        0,
    );

    let s = CharacterSummary::parse(&bytes).expect("must decode");

    assert_eq!(s.campaign, 0xF);
    assert_eq!(s.level, 0x1F, "five bits, so 31 is the ceiling");
    assert!(s.is_pvp);
    assert_eq!(s.secondary_profession, 0xF);
    assert_eq!(s.primary_profession, 0xF);
    assert_eq!(s.piece_count, u8::MAX, "surfaced, not validated");
}

/// A non-zero guild-hall GUID becomes a boolean and nothing else.
///
/// The assertion that the GUID is absent is structural — there is no
/// field to hold it — so what this proves is only that the validity test
/// reads the right 16 bytes.
#[test]
fn a_guild_hall_guid_is_reduced_to_a_boolean() {
    let mut guid = [0u8; 16];
    guid[15] = 1;
    let bytes = summary(VERSION, 0, 0, guid, flags(1, 20, 0, 0, 0), 5, 0);
    assert!(
        CharacterSummary::parse(&bytes)
            .expect("must decode")
            .has_guild
    );

    let bytes = summary(VERSION, 0, 0, [0u8; 16], flags(1, 20, 0, 0, 0), 5, 0);
    assert!(
        !CharacterSummary::parse(&bytes)
            .expect("must decode")
            .has_guild
    );
}

/// The padding regions reach no field.
///
/// Both are filled with a `0xDD` fill, and the decode is compared against the
/// same summary with zeroed padding. Two values are not a proof that *every*
/// fill is ignored, but a decode that read either region into a field would
/// differ here.
#[test]
fn heap_fill_in_the_padding_changes_nothing() {
    let args = |pad| {
        summary(
            VERSION,
            449,
            1 << 20,
            [0u8; 16],
            flags(1, 20, 0, 3, 0),
            5,
            pad,
        )
    };

    let zeroed = CharacterSummary::parse(&args(0x00)).expect("must decode");
    // `+0x1e`'s two low bits are fields; the fill keeps them clear.
    let mut filled = args(0xDD);
    filled[BETA_AT] &= !0x3;
    let filled = CharacterSummary::parse(&filled).expect("must decode");

    assert_eq!(zeroed, filled);
}

/// Where the Reforged / Melandru byte is.
const BETA_AT: usize = 0x1e;

/// Dhuum's Covenant is `+0x1c` bit 15, Reforged Mode and Melandru's Accord
/// `+0x1e` bits 0 and 1; the byte's other bits are heap and read nothing.
/// Catches GWToolbox's `props[7]` bits 16/17 swapped, bit 15 taken for the
/// helm, or the whole `0xDD`-filled byte read as flags.
#[test]
fn the_beta_modes_are_bit_15_and_the_two_low_bits_of_0x1e() {
    let read = |helm_and_dhuum: u16, byte: u8| {
        let mut bytes = summary(VERSION, 0, 0, [0; 16], flags(1, 20, 0, 0, 0), 5, 0);
        bytes[0x1c..0x1e].copy_from_slice(&(flags(1, 20, 0, 0, 0) | helm_and_dhuum).to_le_bytes());
        bytes[BETA_AT] = byte;
        let s = CharacterSummary::parse(&bytes).expect("must decode");
        (
            s.dhuums_covenant,
            s.reforged,
            s.melandrus_accord,
            s.helm_shown,
        )
    };
    assert_eq!(read(0, 0), (false, false, false, false));
    assert_eq!(read(1 << 15, 0), (true, false, false, false));
    assert_eq!(
        read(1 << 14, 0),
        (false, false, false, true),
        "bit 14 is the helm"
    );
    assert_eq!(read(0, 0x1), (false, true, false, false));
    assert_eq!(read(0, 0x2), (false, false, true, false));
    assert_eq!(read(1 << 15, 0xDF), (true, true, true, false));
    assert_eq!(read(0, 0xDC), (false, false, false, false), "heap bits");
}

/// Any version but 3 to 8 is refused (3–7 are upgraded, below), and the version
/// is checked before the length, so the error names the layout rather than the
/// size. Fails when version 2 is upgraded.
#[test]
fn an_unknown_version_is_refused_before_the_length_is_looked_at() {
    for version in [0, 1, 2, 9, u16::MAX] {
        let mut bytes = summary(VERSION, 0, 0, [0u8; 16], 0, 5, 0);
        bytes[..2].copy_from_slice(&version.to_le_bytes());
        assert_eq!(
            CharacterSummary::parse(&bytes),
            Err(CharacterSummaryError::UnknownVersion { version }),
            "version {version} must not decode as version 8"
        );

        // Two bytes: enough for the version word, nothing else. The
        // version still wins over the length.
        assert_eq!(
            CharacterSummary::parse(&version.to_le_bytes()),
            Err(CharacterSummaryError::UnknownVersion { version })
        );
    }
}

/// A version-6 record decodes upgraded: every field at its version-8 place,
/// flags bit 15 (Dhuum) and the `+0x1e` modes cleared; a version-7 record keeps
/// both; fewer pieces than five are enough; more than five, or a record shorter
/// than its pieces, is refused. Fails when version 6 is not upgraded.
#[test]
fn versions_six_and_seven_decode_as_the_client_upgrades_them() {
    let v8 = summary(
        VERSION,
        449,
        3 << 20,
        [7u8; 16],
        flags(3, 20, 0, 4, 0) | 1 << 15,
        5,
        0,
    );
    let mut v8 = with_pieces(v8, &[10, 11, 12, 13, 14], 0);
    v8[0x1e] = 1;
    let want = CharacterSummary::parse(&v8).expect("v8");
    let as_version = |version: u16| {
        let mut b = v8.clone();
        b[..2].copy_from_slice(&version.to_le_bytes());
        b
    };
    let seven = CharacterSummary::parse(&as_version(7)).expect("v7");
    assert_eq!(seven, want, "7 keeps every field");
    let six = CharacterSummary::parse(&as_version(6)).expect("v6");
    assert_eq!(six.version, VERSION);
    assert_eq!(
        (six.last_outpost, six.level, six.campaign, six.worn()),
        (449, 20, 3, &[10, 11, 12, 13, 14][..])
    );
    assert!(!six.dhuums_covenant, "bit 15 cleared");
    assert!(!six.reforged, "+0x1e cleared");
    // Two pieces: 0x25 + 10 bytes are enough.
    let mut short = as_version(6);
    short[0x20] = 2;
    short.truncate(0x25 + 10);
    assert_eq!(
        CharacterSummary::parse(&short).expect("short").worn(),
        &[10, 11]
    );
    short.truncate(0x25 + 9);
    assert!(matches!(
        CharacterSummary::parse(&short),
        Err(CharacterSummaryError::BadLength { .. })
    ));
    let mut six_pieces = as_version(6);
    six_pieces[0x20] = 6;
    assert!(matches!(
        CharacterSummary::parse(&six_pieces),
        Err(CharacterSummaryError::BadLength { .. })
    ));
}

/// An old record, byte by byte: four-byte `{u16 compositeId, u16 color}` pieces
/// from `+0x21` (version 3) or `+0x25` (4, 5); version 3 has no flags word and
/// keeps its guild GUID at `+0x10`. Piece `i` is id `ids[i]`, colour
/// `0xC000 | ids[i]`. Bytes a filter drops or never reads are `0xA5`, and
/// `+0x1e` carries both beta-mode bits, so a decode reading any of them shows.
fn old_record(version: u16, appearance: u32, guild: [u8; 16], flags: u16, ids: &[u16]) -> Vec<u8> {
    let mut out = version.to_le_bytes().to_vec();
    out.extend_from_slice(&449u16.to_le_bytes());
    out.extend_from_slice(&0x1234_5678u32.to_le_bytes());
    out.extend_from_slice(&appearance.to_le_bytes());
    if version == 3 {
        out.extend_from_slice(&[0xA5; 4]); // +0x0c, dropped
        out.extend_from_slice(&guild); // +0x10
    } else {
        out.extend_from_slice(&guild); // +0x0c
        out.extend_from_slice(&flags.to_le_bytes()); // +0x1c
        out.extend_from_slice(&[0x03, 0xA5]); // +0x1e, +0x1f
    }
    out.push(u8::try_from(ids.len()).expect("a few pieces"));
    if version != 3 {
        out.extend_from_slice(&[0xA5; 4]); // +0x21
    }
    for &id in ids {
        out.extend_from_slice(&id.to_le_bytes());
        out.extend_from_slice(&(0xC000 | id).to_le_bytes());
    }
    out
}

/// The dyes [`old_record`] writes: colour `0xC000 | id`, material 0.
fn old_dyes(ids: &[u16]) -> Vec<PieceDye> {
    ids.iter()
        .map(|&id| PieceDye {
            color: 0xC000 | id,
            material: 0,
        })
        .collect()
}

/// A version-3 record decodes upgraded. The GUID moves up from `+0x10` (the
/// fixture's `+0x0c..+0x10` is `0xA5` and its GUID ends in `0xFF` where version
/// 8 has flags); the flags word is new: Factions for an Assassin or a
/// Ritualist, Prophecies otherwise, level/`PvP`/secondary 0, the helm on; the
/// pieces move from `+0x21`. Fails when the GUID is read from `+0x0c`.
#[test]
fn version_three_decodes_as_the_client_upgrades_it() {
    let guild = [
        0x31, 0x32, 0x33, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3a, 0x3b, 0x3c, 0xFF, 0xFF, 0xFF,
        0xFF,
    ];
    let ids = [0x0111, 0x0222, 0x0333];
    let assassin = (7 << 20) | 0x000A_BCDE;
    let s = CharacterSummary::parse(&old_record(3, assassin, guild, 0, &ids)).expect("v3");
    assert_eq!(s.guild_guid, Guid::new(guild), "GUID from +0x10");
    assert_eq!((s.version, s.last_outpost), (VERSION, 449));
    assert_eq!((s.appearance_word, s.piece_count), (assassin, 3));
    assert_eq!(
        (s.campaign, s.level, s.is_pvp, s.secondary_profession),
        (2, 0, false, 0),
        "a new flags word: Factions for an Assassin"
    );
    assert!(s.helm_shown, "Version4 sets the helm");
    assert!(!s.dhuums_covenant && !s.reforged && !s.melandrus_accord);
    assert_eq!(s.worn(), &ids[..]);
    assert_eq!(s.worn_dyes(), &old_dyes(&ids)[..]);
    // Factions for 7 and 8 only.
    for (profession, campaign) in [(1, 1), (6, 1), (7, 2), (8, 2), (9, 1), (10, 1)] {
        let s =
            CharacterSummary::parse(&old_record(3, profession << 20, guild, 0, &[1])).expect("v3");
        assert_eq!(s.campaign, campaign, "profession {profession}");
    }
}

/// A version-4 record: every field in place; the helm forced on (bit 14 clear
/// in the fixture); Dhuum's bit and both beta modes dropped (all set in the
/// fixture); four-byte pieces, material 0. Fails when version 4 does not set
/// the helm.
#[test]
fn version_four_decodes_as_the_client_upgrades_it() {
    let ids = [0x0111, 0x0222, 0x0333, 0x0444, 0x0555];
    let word = flags(3, 20, 1, 4, 0) | 1 << 15;
    let s = CharacterSummary::parse(&old_record(4, 5 << 20, [7; 16], word, &ids)).expect("v4");
    assert!(s.helm_shown, "Version4 sets bit 14");
    assert!(!s.dhuums_covenant, "bit 15 does not survive");
    assert!(!s.reforged && !s.melandrus_accord, "+0x1e dropped");
    assert_eq!((s.version, s.last_outpost), (VERSION, 449));
    assert_eq!((s.campaign, s.level, s.is_pvp), (3, 20, true));
    assert_eq!((s.primary_profession, s.secondary_profession), (5, 4));
    assert_eq!(s.guild_guid, Guid::new([7; 16]));
    assert_eq!(s.worn(), &ids[..]);
    assert_eq!(s.worn_dyes(), &old_dyes(&ids)[..]);
}

/// A version-5 record keeps its helm bit as sent, both
/// ways; loses Dhuum's bit and the beta modes; and its four-byte pieces
/// are widened to five with material 0. Read five wide, the fixture's
/// slot 1 would be id `0x2202`. Fails when version 5 reads five-byte pieces.
#[test]
fn version_five_decodes_as_the_client_upgrades_it() {
    let ids = [0x0111, 0x0222, 0x0333, 0x0444, 0x0555];
    for helm in [0, 1] {
        let word = flags(2, 15, 0, 6, helm) | 1 << 15;
        let s = CharacterSummary::parse(&old_record(5, 0, [0; 16], word, &ids)).expect("v5");
        assert_eq!(s.worn(), &ids[..], "four bytes a piece");
        assert_eq!(s.worn_dyes(), &old_dyes(&ids)[..], "material 0");
        assert_eq!(s.helm_shown, helm == 1, "bit 14 kept");
        assert!(!s.dhuums_covenant && !s.reforged && !s.melandrus_accord);
        assert_eq!(
            (s.version, s.campaign, s.level, s.secondary_profession),
            (VERSION, 2, 15, 6)
        );
    }
}

/// An old record is long enough when it holds its pieces (`0x25` bytes at
/// least, and `0x21 + 4n` for version 3, `0x25 + 4n` for 4 and 5, `0x25 + 5n`
/// for 6 and 7), and one byte less, more than five pieces, more than the
/// 64-byte reserve, or a bare version word is `BadLength`, never a panic. A
/// short 4–7 record is Eden's refusal. Fails when the length check is removed.
#[test]
#[allow(clippy::arithmetic_side_effects, reason = "test fixture lengths")]
fn an_old_record_shorter_than_its_pieces_is_refused() {
    for version in 3..=7u16 {
        let (first, width) = match version {
            3 => (0x21, 4),
            4 | 5 => (0x25, 4),
            _ => (0x25, 5),
        };
        let mut bytes = vec![0u8; 64];
        bytes[..2].copy_from_slice(&version.to_le_bytes());
        for count in 0..=5u8 {
            bytes[0x20] = count;
            let need = (first + width * usize::from(count)).max(0x25);
            assert!(
                CharacterSummary::parse(&bytes[..need]).is_ok(),
                "v{version}, {count} pieces, {need} bytes"
            );
            assert_eq!(
                CharacterSummary::parse(&bytes[..need - 1]),
                Err(CharacterSummaryError::BadLength { len: need - 1 }),
                "v{version}, {count} pieces, one byte short"
            );
        }
        bytes.push(0);
        assert_eq!(
            CharacterSummary::parse(&bytes),
            Err(CharacterSummaryError::BadLength { len: 65 }),
            "v{version} over the reserve"
        );
        bytes.pop();
        bytes[0x20] = 6;
        assert_eq!(
            CharacterSummary::parse(&bytes),
            Err(CharacterSummaryError::BadLength { len: 64 }),
            "v{version} with six pieces"
        );
        assert_eq!(
            CharacterSummary::parse(&version.to_le_bytes()),
            Err(CharacterSummaryError::BadLength { len: 2 }),
            "v{version}, a bare version word"
        );
    }
}

/// Every truncation of a valid summary is rejected, and rejected as a
/// length rather than as a bad version.
///
/// The two shortest prefixes cannot carry a version word and are
/// [`CharacterSummaryError::Cursor`]; every longer one is
/// [`CharacterSummaryError::BadLength`]. What this does **not** prove is
/// anything about a *different* valid summary: the layout is fixed, so one is
/// representative of the length behaviour and of nothing else. The exception is
/// the 8-byte prefix, which imports as an appearance word alone
/// (`an_eight_byte_summary_is_its_appearance_word_alone`).
#[test]
fn every_truncation_is_rejected() {
    let full = summary(
        VERSION,
        449,
        1 << 20,
        [0u8; 16],
        flags(1, 20, 0, 3, 0),
        5,
        0,
    );

    for n in (0..V8_LEN).filter(|&n| n != 8) {
        let err = CharacterSummary::parse(&full[..n]).expect_err("a short summary must fail");
        if n < 2 {
            assert!(
                matches!(err, CharacterSummaryError::Cursor(_)),
                "prefix of {n} bytes gave {err:?}"
            );
        } else {
            assert_eq!(err, CharacterSummaryError::BadLength { len: n });
        }
    }

    assert!(CharacterSummary::parse(&full).is_ok());
}

/// A version-8 record holding fewer than five pieces carries only those:
/// four pieces are `0x25 + 4 · 5 = 57` bytes, and decode with the fifth
/// slot empty. One byte less, or a count past the bytes, is `BadLength`.
#[test]
fn a_version_8_record_with_four_pieces_is_57_bytes() {
    let mut full = summary(
        VERSION,
        449,
        1 << 20,
        [0u8; 16],
        flags(1, 20, 0, 3, 0),
        4,
        0,
    );
    full.truncate(0x25 + 4 * 5);
    assert_eq!(full.len(), 57);
    let parsed = CharacterSummary::parse(&full).expect("57-byte summary");
    assert_eq!(parsed.piece_count, 4);
    assert_eq!(parsed.worn().len(), 4);
    assert_eq!(parsed.appearance_word, 1 << 20);
    assert_eq!(
        CharacterSummary::parse(&full[..56]),
        Err(CharacterSummaryError::BadLength { len: 56 })
    );
    full[0x20] = 5;
    assert_eq!(
        CharacterSummary::parse(&full),
        Err(CharacterSummaryError::BadLength { len: 57 })
    );
}

/// An 8-byte record is accepted before any version is read: the leading `u32`
/// is the appearance word, the other four bytes are not known, campaign is 1
/// and everything else 0. The low halves 8 and 6 are what a version word would
/// say, so the length must win over them. The 7- and 9-byte neighbours stay
/// refused. Synthetic bytes. Fails when the length case is removed from
/// `parse`.
#[test]
fn an_eight_byte_summary_is_its_appearance_word_alone() {
    for (appearance, primary) in [(0x0058_0008u32, 5u8), (0x0031_0006, 3), (u32::MAX, 15)] {
        for tail in [[0u8; 4], [0xDD; 4]] {
            let mut bytes = appearance.to_le_bytes().to_vec();
            bytes.extend_from_slice(&tail);
            let s = CharacterSummary::parse(&bytes).expect("an 8-byte summary imports");
            assert_eq!(
                (s.appearance_word, s.primary_profession, s.campaign),
                (appearance, primary, 1),
                "{appearance:#x}"
            );
            assert_eq!((s.version, s.last_outpost, s.level), (VERSION, 0, 0));
            assert_eq!(s.secondary_profession, 0);
            assert!(!s.has_guild && !s.is_pvp && !s.helm_shown);
            assert!(!s.dhuums_covenant && !s.reforged && !s.melandrus_accord);
            assert!(s.worn().is_empty() && s.worn_dyes().is_empty());
        }
    }
    for len in [7, 9] {
        let mut bytes = vec![0u8; len];
        bytes[0] = 8;
        assert!(CharacterSummary::parse(&bytes).is_err(), "{len} bytes");
    }
}

/// A record of one **zero** byte is an empty summary (appearance 0, campaign
/// 1), while any other single byte goes on to the full import and fails (the
/// import needs 2 bytes), as does an empty record. Synthetic bytes. Fails when
/// the length case is removed.
#[test]
fn a_single_zero_byte_is_an_empty_summary_and_any_other_byte_is_refused() {
    let s = CharacterSummary::parse(&[0]).expect("one zero byte imports");
    assert_eq!(
        (s.appearance_word, s.primary_profession, s.campaign),
        (0, 0, 1)
    );
    assert_eq!((s.version, s.last_outpost, s.level), (VERSION, 0, 0));
    assert!(!s.has_guild && s.worn().is_empty());
    for byte in 1..=u8::MAX {
        assert!(
            matches!(
                CharacterSummary::parse(&[byte]),
                Err(CharacterSummaryError::Cursor(_))
            ),
            "byte {byte:#x}"
        );
    }
    assert!(matches!(
        CharacterSummary::parse(&[]),
        Err(CharacterSummaryError::Cursor(_))
    ));
}

/// A summary that fills the whole 64-byte wire reserve is refused.
///
/// This is the 62-vs-64 distinction as a test: 64 is what the descriptor
/// reserves, 62 is what version 8 occupies, and the two spare bytes
/// belong to no field.
#[test]
fn a_64_byte_summary_is_not_a_version_8_summary() {
    let mut bytes = summary(VERSION, 449, 0, [0u8; 16], flags(1, 20, 0, 0, 0), 5, 0);
    bytes.extend_from_slice(&[0u8; 2]);
    assert_eq!(bytes.len(), 64);

    assert_eq!(
        CharacterSummary::parse(&bytes),
        Err(CharacterSummaryError::BadLength { len: 64 })
    );
}

mod properties {
    use super::super::{CharacterSummary, V8_LEN};

    /// The shortest version-8 record, a character without armour: the header
    /// alone parses, a byte less does not; a full record parses whatever count
    /// it declares, a cut one not. The random inputs rarely make one.
    #[test]
    fn a_version_8_header_without_pieces_passes_the_gates() {
        let mut bytes = vec![0; 0x25];
        bytes[0] = 8;
        assert!(CharacterSummary::parse(&bytes).is_ok_and(|s| s.piece_count == 0));
        assert!(qc_gates(&bytes));
        bytes.pop();
        assert!(CharacterSummary::parse(&bytes).is_err());
        bytes.resize(V8_LEN, 0);
        bytes[0x20] = 6;
        assert!(CharacterSummary::parse(&bytes).is_ok_and(|s| s.worn().len() == 5));
        assert!(qc_gates(&bytes));
        bytes.pop();
        assert!(CharacterSummary::parse(&bytes).is_err());
    }

    /// The gates of `qc_success_implies_the_version_and_length_gates`.
    fn qc_gates(bytes: &[u8]) -> bool {
        if bytes.len() == 8 || bytes == [0] {
            return CharacterSummary::parse(bytes).is_ok_and(|s| s.version == 8);
        }
        match (CharacterSummary::parse(bytes), bytes.get(..2)) {
            (Ok(s), Some(&[lo, hi])) => {
                let version = u16::from_le_bytes([lo, hi]);
                let count = bytes.get(0x20).map_or(usize::MAX, |&n| usize::from(n));
                let used = count.saturating_mul(5).saturating_add(0x25);
                s.version == 8
                    && ((version == 8
                        && (bytes.len() == V8_LEN || (used..V8_LEN).contains(&bytes.len())))
                        || ((3..8).contains(&version) && bytes.len() <= 64))
            }
            (Ok(_), _) => false,
            (Err(_), _) => true,
        }
    }

    quickcheck::quickcheck! {
        /// The decoder never panics, whatever a server sends. The
        /// property a fuzz target would check, run as a quickcheck so it
        /// is on stable and in CI.
        fn qc_parse_never_panics(bytes: Vec<u8>) -> bool {
            #[allow(
                clippy::let_underscore_must_use,
                reason = "the property under test is 'does not panic', not the Result"
            )]
            let _ = CharacterSummary::parse(&bytes);
            true
        }

        /// A successful parse implies the gates held: a version word of
        /// 8 out, and in either 62 bytes of version 8, or fewer that still
        /// hold the pieces it declares, or
        /// a version 3–7 record of at most 64 — or
        /// one of the two short forms taken first, 8 bytes or a single
        /// zero byte. Stated as a property because it is the invariant every
        /// downstream consumer relies on -- there is no other way to obtain a
        /// `CharacterSummary`.
        fn qc_success_implies_the_version_and_length_gates(bytes: Vec<u8>) -> bool {
            qc_gates(&bytes)
        }
    }
}
