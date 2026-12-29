//! A card's dye reaching the composited atlas, and which atlases bind.

// --- The dye fixture ---------------------------------------------------
//
// Everything below exists to answer ONE question the fixtures above cannot:
// does a card's `dye` reach the texels? The base-body fixture serves no
// source images at all, so `build_atlases` composites nothing for it and a
// dye would have nowhere to show.

use eden_assets::composite::{COMPOSITE_DATA_FILE_ID, PieceDye};

use super::super::{CharacterAtlas, PREGAME_CTOR_FLAGS, load_character};
use super::fixtures::{
    FakeSource, PART_FILE_IDS, RESOLVED_TYPES, WORN_FILE_IDS, composite_data, item, model_file,
};
use crate::args::CharacterName;
use crate::pregame::CharacterCard;
use crate::session::transcript::tests::ARMOURED_APPEARANCE;

/// The one worn item the dye test dresses its card in — item id `6`, the
/// first record after the five base parts.
const DYED_ITEM_ID: u16 = 6;

/// `.dat` file id of that item's pair-**A** colour image.
const DYE_COLOUR_FILE_ID: u32 = 3001;

/// `.dat` file id of that item's pair-**A** dye mask.
const DYE_MASK_FILE_ID: u32 = 3002;

/// The composite type the dyeable item's flags word declares.
///
/// The made-up component table (`eden_assets::composite::use_test_components`,
/// which each test using this fixture installs) gives type 17 component `2`,
/// and the armour layout profession 1 / sex 1 selects gives component `2`
/// **three rects** — so the piece has somewhere to composite. Several
/// components are genuinely absent from several layouts and `blt_rects`
/// returns an empty slice for them, which is normal; a type chosen without
/// checking that produces an empty plan, no atlas, and a test that fails
/// saying nothing was written.
///
/// It is a worn type (not a face or hair type, which the plan treats as the
/// body's own), and at or above `CompositeItem::mask_a_enabled`'s threshold,
/// so the mask is enabled because the record names one.
const DYED_COMPOSITE_TYPE: u32 = 17;

/// The dye colour Blue, as an index into the shipped palette. Blue and Green are chosen for
/// their hue angles: applied to one source colour they land on different faces of the RGB
/// cube.
const DYE_BLUE: u16 = 2;

/// The dye colour Green. See [`DYE_BLUE`].
const DYE_GREEN: u16 = 3;

/// Material id `1` — the first row that is a **palette** row.
///
/// Material `0` selects the other encoding entirely: `color` is then a
/// packed `ColorShift` and no palette is consulted, so a dye index there
/// would silently mean something else.
const DYE_MATERIAL: u8 = 1;

/// The source image's colour, RGB565: **pure red**.
///
/// Saturated on purpose. A hue rotation turns about the grey diagonal and
/// a **grey source is a fixed point of it** — dye a grey image any colour
/// and it stays grey — so a neutral fixture would have made the whole test
/// pass for the wrong reason.
const DYE_SOURCE_RED: u16 = 0xF800;

/// The dye mask's colour, RGB565: white. Only its **alpha** matters, and
/// [`atex_dxt1`] makes every texel opaque.
const DYE_MASK_WHITE: u16 = 0xFFFF;

/// Both source images are this square, large enough to cover any component's bounding box
/// (the largest slot is `512 x 512`).
const DYE_SOURCE_EXTENT: u16 = 512;

/// A `DXT1` `ATEX` image, `extent` square, every texel exactly `rgb565` and opaque.
///
/// One block repeated: `c1 = c0 - 1` picks the opaque mode and index `0` selects `c0`. The
/// payload is planar (word 0 of every block, then word 1 of every block), not a run of 8-byte
/// blocks.
///
/// `pub(crate)` so [`crate::scene::geometry`]'s tests can serve the same bytes.
pub(crate) fn atex_dxt1(extent: u16, rgb565: u16) -> Vec<u8> {
    assert!(rgb565 > 0, "c1 = c0 - 1 needs a non-zero c0");
    let across = usize::from(extent).div_ceil(4);
    let blocks = across * across;

    // Word 0 of a `DXT1` block is `c0 | (c1 << 16)`, little-endian; word 1
    // is the sixteen 2-bit indices, all `0`, which selects `c0`.
    let colour = u32::from(rgb565) | (u32::from(rgb565 - 1) << 16);
    let mut payload = Vec::with_capacity(blocks * 8);
    for _ in 0..blocks {
        payload.extend_from_slice(&colour.to_le_bytes());
    }
    payload.resize(blocks * 8, 0);

    let mut out = Vec::new();
    out.extend_from_slice(b"ATEX");
    out.extend_from_slice(b"DXT1");
    out.extend_from_slice(&extent.to_le_bytes());
    out.extend_from_slice(&extent.to_le_bytes());
    out.extend_from_slice(&((payload.len() + 8) as u32).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&payload);
    out
}

/// A worn item record that can actually be dyed: geometry, a pair-**A**
/// colour image and a pair-**A** dye mask, for both sexes.
/// Presence bits `0, 1, 2` are sex 0's `geometry, colour_a, mask_a` and bits `5, 6, 7` are
/// sex 1's (`CompositeItem::from_words` maps bit `i` to word `i + 1`), so the fields are
/// listed in ascending bit order.
fn dyeable_item() -> (u32, Vec<u32>) {
    let presence = (1 << 0) | (1 << 1) | (1 << 2) | (1 << 5) | (1 << 6) | (1 << 7);
    let flags = (DYED_COMPOSITE_TYPE << 22) | presence;
    (
        flags,
        vec![
            WORN_FILE_IDS[0],
            DYE_COLOUR_FILE_ID,
            DYE_MASK_FILE_ID,
            WORN_FILE_IDS[0],
            DYE_COLOUR_FILE_ID,
            DYE_MASK_FILE_ID,
        ],
    )
}

/// [`resolvable_composite_data`] with item `6` replaced by
/// [`dyeable_item`].
fn dyeable_composite_data() -> Vec<u8> {
    let lists: Vec<((usize, usize, usize), &[u16])> = RESOLVED_TYPES
        .iter()
        .enumerate()
        .map(|(slot, &composite_type)| {
            let id: &'static [u16] = match slot {
                0 => &[1],
                1 => &[2],
                2 => &[3],
                3 => &[4],
                _ => &[5],
            };
            ((0usize, 1usize, composite_type), id)
        })
        .collect();

    let mut items: Vec<(u32, Vec<u32>)> = vec![(0u32, Vec::new())];
    items.extend(PART_FILE_IDS.iter().map(|&file_id| item(file_id)));
    items.push(dyeable_item());
    let records: Vec<(u32, &[u32])> = items
        .iter()
        .map(|(flags, fields)| (*flags, fields.as_slice()))
        .collect();

    composite_data(1, &lists, &records)
}

/// A source serving everything [`dyeable_composite_data`] names, plus the
/// two `ATEX` images the dyeable item's record points at.
fn dye_source() -> FakeSource {
    let mut source = FakeSource::default().with(COMPOSITE_DATA_FILE_ID, dyeable_composite_data());
    for file_id in PART_FILE_IDS.iter().chain(WORN_FILE_IDS.iter()) {
        source = source.with(*file_id, model_file());
    }
    source
        .with(
            DYE_COLOUR_FILE_ID,
            atex_dxt1(DYE_SOURCE_EXTENT, DYE_SOURCE_RED),
        )
        .with(
            DYE_MASK_FILE_ID,
            atex_dxt1(DYE_SOURCE_EXTENT, DYE_MASK_WHITE),
        )
}

/// A card wearing exactly [`DYED_ITEM_ID`], dyed as given.
fn card(dye: Option<PieceDye>) -> CharacterCard {
    CharacterCard {
        name: CharacterName::new("Synthetic Dye".to_owned()),
        error: 0,
        last_outpost: 449,
        campaign: 1,
        level: 20,
        is_pvp: false,
        helm_shown: true,
        has_guild: false,
        primary_profession: 1,
        secondary_profession: 3,
        appearance_word: ARMOURED_APPEARANCE,
        worn: vec![DYED_ITEM_ID],
        dye: dye.into_iter().collect(),
        beta_modes: crate::qol::beta_modes::BetaModes::NONE,
    }
}

/// The atlases a card wearing exactly [`DYED_ITEM_ID`], dyed as given,
/// composites to — through the whole production path.
///
/// Built as a [`CharacterCard`] and pushed through [`super::super::appearance_of`], because
/// the join is what this tests.
fn dyed_atlases(dye: Option<PieceDye>) -> Vec<CharacterAtlas> {
    let (appearance, worn) = super::super::appearance_of(Some(&card(dye)));
    load_character(&dye_source(), appearance, worn, PREGAME_CTOR_FLAGS)
        .expect("the dye fixture resolves and decodes")
        .atlases
}

/// The mean `R`, `G`, `B` over every texel the atlases actually wrote.
///
/// Transparent texels are excluded: an atlas is mostly the rects nobody
/// blitted into, and averaging those in would drag every channel toward
/// zero *together* — the one direction that cannot change a channel order,
/// but which does make a failure message unreadable.
fn mean_rgb(atlases: &[CharacterAtlas]) -> [f64; 3] {
    let mut sums = [0f64; 3];
    let mut count = 0f64;
    for atlas in atlases {
        for texel in atlas.pixels().as_chunks::<4>().0 {
            if texel[3] == 0 {
                continue;
            }
            count += 1.0;
            for channel in 0..3 {
                sums[channel] += f64::from(texel[channel]);
            }
        }
    }
    assert!(
        count > 0.0,
        "no atlas texel was written, so there is nothing to compare"
    );
    sums.map(|sum| sum / count)
}

/// Which channel is largest: `0` red, `1` green, `2` blue.
fn dominant(mean: [f64; 3]) -> usize {
    let mut best = 0;
    for channel in 1..3 {
        if mean[channel] > mean[best] {
            best = channel;
        }
    }
    best
}

/// A card's dye reaches the composited atlas, shown by which channel is largest.
///
/// One worn piece over a flat red source image, three runs: undyed (red), Blue (blue), Green
/// (green). Brightness and contrast cannot reorder R, G and B, so only a hue rotation that
/// reached the pixels can move the largest channel. The palette is a made-up test one
/// (`use_test_item_colours`).
///
/// Fails when the card's dye is dropped anywhere on the way: in `appearance_of`, in
/// `build_atlases`, or by calling `resolve` rather than `resolve_dyed`.
#[test]
fn a_cards_dye_reaches_the_composited_atlas() {
    eden_assets::composite::use_test_components();
    eden_assets::composite::use_test_profession_chapters();
    eden_assets::composite::use_test_item_colours();
    let undyed = mean_rgb(&dyed_atlases(None));
    let blue = mean_rgb(&dyed_atlases(Some(PieceDye {
        color: DYE_BLUE,
        material: DYE_MATERIAL,
    })));
    let green = mean_rgb(&dyed_atlases(Some(PieceDye {
        color: DYE_GREEN,
        material: DYE_MATERIAL,
    })));

    assert_eq!(
        dominant(undyed),
        0,
        "the undyed atlas must still be the source's own red: {undyed:?}; the fixture is wrong"
    );
    assert_eq!(
        dominant(blue),
        2,
        "the blue-dyed atlas is {blue:?}, whose largest channel is not \
         blue. Undyed was {undyed:?}; if the two are equal the dye never \
         reached the pixels, and if they differ while the ORDER did not \
         move then something other than the requested hue did it"
    );
    assert_eq!(
        dominant(green),
        1,
        "the green-dyed atlas is {green:?}, whose largest channel is not \
         green. Undyed was {undyed:?}, blue-dyed {blue:?}"
    );
}

/// A slot whose atlas took no blit is not bound, so the part falls through to its own
/// texture, as the game's empty slot does. A bound empty atlas would draw opaque black.
///
/// A partially written atlas still binds.
#[test]
fn an_atlas_no_blit_filled_is_not_bound_at_all() {
    eden_assets::composite::use_test_components();
    eden_assets::composite::use_test_profession_chapters();
    let (appearance, worn) = super::super::appearance_of(Some(&card(None)));

    // The control, in the same test: with its source images present the
    // same fixture DOES composite. Without it, "no atlas" would also be
    // satisfied by a plan that never named a slot, and the assertion below
    // would pass against the very defect it exists to catch.
    let composited = load_character(&dye_source(), appearance, worn.clone(), PREGAME_CTOR_FLAGS)
        .expect("the dye fixture resolves and decodes");
    assert!(
        !composited.atlases().is_empty(),
        "the CONTROL: this plan does name a slot and does fill it"
    );

    // The same fixture with the two `ATEX` images withheld, so every blit's
    // source refuses and nothing lands.
    let mut starved = dye_source();
    for file_id in [DYE_COLOUR_FILE_ID, DYE_MASK_FILE_ID] {
        assert!(
            starved.files.remove(&file_id).is_some(),
            "{file_id} was served"
        );
    }

    let geometry = load_character(&starved, appearance, worn, PREGAME_CTOR_FLAGS)
        .expect("a refused source image is not a whole-character failure");
    assert_eq!(
        geometry.len(),
        composited.len(),
        "the geometry is unaffected: this is a texture failure, not a mesh one"
    );
    assert!(
        geometry.atlases().is_empty(),
        "an atlas no blit reached must not be bound -- binding it draws the part \
         OPAQUE BLACK, where the client's null slot falls through to the base textures. \
         Got {:?}",
        geometry
            .atlases()
            .iter()
            .map(CharacterAtlas::slot)
            .collect::<Vec<usize>>()
    );
}
