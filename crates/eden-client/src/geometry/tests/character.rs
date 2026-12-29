//! A whole character from served bytes: armour, face and hair, pose and textures.

use eden_assets::composite::COMPOSITE_DATA_FILE_ID;
use eden_assets::material::GEOMETRY_CHUNK_ID;
use eden_assets::model::{SKELETON_CHUNK_ID, TEXTURE_TABLE_CHUNK_ID};

use super::super::runtime_form::DOWNLOAD_SKELETON_CHUNK_ID;
use super::super::{
    CharacterGeometry, GeometryError, PREGAME_APPEARANCE_WORD, PREGAME_CTOR_FLAGS, load_character,
};
use super::dye::atex_dxt1;
use super::fixtures::{
    FakeSource, FixtureLayer, PART_FILE_IDS, STRIDE, TRIANGLE, ffna, full_source,
    geometry_chunk_with_materials, geoset_record_for_material, model_file,
    model_file_with_base_textures, one_bone_bb9, resolvable_composite_data, texture_table,
};
use crate::session::transcript::tests::{ARMOURED_APPEARANCE, ARMOURED_WORN, armoured_login_log};

pub(super) fn load(source: &FakeSource) -> Result<CharacterGeometry, GeometryError> {
    load_character(
        source,
        PREGAME_APPEARANCE_WORD,
        Vec::new(),
        PREGAME_CTOR_FLAGS,
    )
}

/// A replayed character draws its armour: more parts than the base body has.
///
/// A synthetic capture is replayed through the session machine's own decode, and the card it
/// produces supplies the appearance word and the worn composite item ids. The base body is
/// five parts (a skeleton plus composite types 3, 4, 5, 6); with three worn items, eight. The
/// same source without a card draws the five-part default, so the difference is the card.
///
/// Fails on a loader that keeps the default appearance and an empty worn list, or worn ids
/// passed to `resolve` as `.dat` file ids rather than composite item ids.
#[test]
fn a_replayed_character_draws_its_armour() {
    let transcript = crate::replay_login(&armoured_login_log()).expect("it replays");
    let pregame = transcript.pregame.expect("the transaction completed");
    let card = pregame.characters().first().expect("one card");

    let (appearance, worn) = super::super::appearance_of(Some(card));
    assert_eq!(
        appearance, ARMOURED_APPEARANCE,
        "the card's word, not the default"
    );
    let ids: Vec<u16> = worn.iter().map(|piece| piece.item_id).collect();
    assert_eq!(ids, &ARMOURED_WORN[..]);

    let source = full_source();
    let armoured = load_character(&source, appearance, worn, PREGAME_CTOR_FLAGS)
        .expect("the fixture resolves and decodes");
    let bare = load_character(
        &source,
        super::super::appearance_of(None).0,
        Vec::new(),
        PREGAME_CTOR_FLAGS,
    )
    .expect("the developer default resolves too");

    assert_eq!(bare.len(), 5, "skeleton plus the four base composite types");
    assert_eq!(
        armoured.len(),
        bare.len().saturating_add(ARMOURED_WORN.len()),
        "one more part per worn item -- this is armour appearing"
    );
    assert_eq!(armoured.skipped(), 0);
}

/// The whole path over bytes this test wrote: composite table, appearance, five model files,
/// geoset arrays, five uploadable parts. No archive, container or GPU.
#[test]
fn the_whole_path_decodes_a_character_from_bytes_a_source_served() {
    let geometry = load(&full_source()).expect("the fixture resolves and decodes");

    assert_eq!(geometry.len(), 5, "one geoset per resolved part");
    assert_eq!(geometry.skipped(), 0);
    assert!(!geometry.is_empty());

    let (desc, vertices, indices, min, max, slot, texture) =
        geometry.part(0).expect("the first part is present");
    assert_eq!(
        slot, None,
        "the fixture's chunk declares no materials, so no layer names a slot"
    );
    assert_eq!(
        texture, None,
        "and none names a texture either, so this part draws flat on BOTH branches"
    );
    assert_eq!(desc.vertex_count, 3);
    assert_eq!(usize::from(desc.stride.get()), STRIDE);
    assert_eq!(desc.position_offset, 0);
    assert_eq!(desc.normal_offset.map(std::num::NonZeroU16::get), Some(16));
    assert_eq!(desc.index_count, 3);
    assert_eq!(desc.index_width, 2);
    assert_eq!(vertices.len(), 3 * STRIDE);
    assert_eq!(indices.len(), 3 * 2);

    // The box is the fixture's own extremes, in game world space, unconverted.
    assert_eq!(min, [-4.0, 0.0, -3.0]);
    assert_eq!(max, [1.0, 5.0, 6.0]);

    assert!(geometry.part(5).is_none(), "there is no sixth part");
}

/// A card served from stream 0 is posed like the same card served from the head stream. In
/// stream 0 a character's skeleton file is `0x0BB9` with no `0x0BB8`.
///
/// Palettes are not compared: both forms come out of the same `bloat_animation` call.
///
/// Fails on a skeleton read without the skeleton-only expansion, or a skeleton part that stops
/// being skipped.
#[test]
fn a_character_from_stream_zero_is_posed_like_one_from_the_head_stream() {
    let bb9 = one_bone_bb9();
    let head = ffna(&[(
        SKELETON_CHUNK_ID,
        eden_assets::animation::bloat::bloat_animation(&bb9).expect("one keyless bone"),
    )]);
    let stream_zero = ffna(&[(DOWNLOAD_SKELETON_CHUNK_ID, bb9)]);

    for (form, skeleton) in [("head", head), ("stream 0", stream_zero)] {
        let source = full_source().with(PART_FILE_IDS[0], skeleton);
        let geometry = load(&source).expect("the fixture resolves and decodes");
        assert_eq!(geometry.len(), 4, "{form}: the four base parts");
        assert_eq!(
            geometry.skipped(),
            0,
            "{form}: the skeleton has no mesh, passed over uncounted"
        );
        assert_eq!(
            geometry.posed(),
            geometry.len(),
            "{form}: every part posed against the one skeleton"
        );
    }
}

/// A texture only one character part names.
const NPC_TEXTURE: u32 = 5_101;

/// A texture TWO character parts name, so a decode keyed on the part rather
/// than on the id would decode and upload it twice.
const SHARED_NPC_TEXTURE: u32 = 5_102;

/// An id the table encodes and the source answers with bytes that are not an ATEX.
const NOT_AN_NPC_TEXTURE: u32 = 5_103;

/// An NPC's own textures reach the character seam: its materials name no composited slot, so
/// there is no atlas to bind.
///
/// Fails when the textures are not carried, when a shared id is decoded twice, when an
/// undecodable id (`NOT_AN_NPC_TEXTURE`) removes the part, fails the load or renumbers the
/// others, or when a part's seventh value is not a file id.
#[test]
fn a_characters_base_textures_reach_the_seam_and_the_hole_stays_a_hole() {
    let mut source =
        FakeSource::default().with(COMPOSITE_DATA_FILE_ID, resolvable_composite_data());
    for (slot, file_id) in PART_FILE_IDS.iter().enumerate() {
        let bytes = match slot {
            0 => model_file_with_base_textures(&[Some(NPC_TEXTURE)], &[0]),
            1 | 2 => model_file_with_base_textures(&[Some(SHARED_NPC_TEXTURE)], &[0]),
            3 => model_file_with_base_textures(&[Some(NOT_AN_NPC_TEXTURE)], &[0]),
            // No table entries at all: the part names no texture and draws
            // untextured, which must not disturb the four that do.
            _ => model_file(),
        };
        source = source.with(*file_id, bytes);
    }
    let source = source
        .with(NPC_TEXTURE, atex_dxt1(64, 0xF800))
        .with(SHARED_NPC_TEXTURE, atex_dxt1(32, 0x07E0))
        .with(NOT_AN_NPC_TEXTURE, b"not a texture at all".to_vec());

    let geometry = load(&source).expect("the fixture resolves and decodes");
    assert_eq!(
        geometry.len(),
        5,
        "one geoset per resolved part: an unresolvable texture must not cost a part"
    );

    let keys: Vec<Option<u32>> = (0..geometry.len())
        .map(|index| geometry.part(index).expect("index < len").6)
        .collect();
    assert_eq!(
        keys,
        vec![
            Some(NPC_TEXTURE),
            Some(SHARED_NPC_TEXTURE),
            Some(SHARED_NPC_TEXTURE),
            Some(NOT_AN_NPC_TEXTURE),
            None,
        ],
        "each part names the id its own material's layer 0 selects"
    );

    let decoded: Vec<u32> = geometry
        .textures()
        .iter()
        .map(crate::SceneTexture::file_id)
        .collect();
    assert_eq!(
        decoded,
        vec![NPC_TEXTURE, SHARED_NPC_TEXTURE],
        "one entry per DISTINCT id that decoded, in first-named order"
    );

    let first = &geometry.textures()[0];
    assert_eq!((first.width(), first.height()), (64, 64));
    assert_eq!(
        first.pixels().len(),
        4 * 64 * 64,
        "straight R8G8B8A8, four bytes a texel"
    );
    assert_eq!(
        geometry.textures()[1].width(),
        32,
        "the second texture is its own image, not a second copy of the first"
    );

    assert!(
        !geometry
            .textures()
            .iter()
            .any(|texture| texture.file_id() == NOT_AN_NPC_TEXTURE),
        "an id that does not resolve to a decodable ATEX contributes no texture; \
         the part naming it draws untextured"
    );
}

/// A layer naming a composite slot reports its base texture as well, because the client takes
/// the slot's texture only when the slot is filled, else the geometry's own, else white. The
/// caller applies that order; `ScenePart` documents the same contract.
///
/// Fails when `base_texture` is zeroed once a slot is named, or `atlas_slot` is dropped.
#[test]
fn a_layer_naming_a_composite_slot_still_reports_its_base_texture() {
    let materials: Vec<&[FixtureLayer]> = vec![&[(1, 0, 0)]];
    let geosets = vec![geoset_record_for_material(0, &TRIANGLE)];
    let file = ffna(&[
        (TEXTURE_TABLE_CHUNK_ID, texture_table(&[Some(NPC_TEXTURE)])),
        (
            GEOMETRY_CHUNK_ID,
            geometry_chunk_with_materials(&materials, &geosets),
        ),
    ]);
    let mut source =
        FakeSource::default().with(COMPOSITE_DATA_FILE_ID, resolvable_composite_data());
    source = source.with(PART_FILE_IDS[0], file);
    for file_id in PART_FILE_IDS.iter().skip(1) {
        source = source.with(*file_id, model_file());
    }
    let source = source.with(NPC_TEXTURE, atex_dxt1(64, 0xF800));

    let geometry = load(&source).expect("the fixture resolves and decodes");
    let (_, _, _, _, _, slot, texture) = geometry.part(0).expect("the first part is present");

    assert_eq!(
        slot,
        Some(0),
        "disk combine 1 is the SKIN atlas, slot 0 -- the composite branch is unchanged"
    );
    assert_eq!(
        texture,
        Some(NPC_TEXTURE),
        "and the model's own texture crosses alongside it, because the client falls \
         through to it when that slot is not filled"
    );
    assert_eq!(
        geometry
            .textures()
            .iter()
            .map(crate::SceneTexture::file_id)
            .collect::<Vec<u32>>(),
        vec![NPC_TEXTURE],
        "and its texels are decoded, so the caller has something to fall through TO"
    );
}
